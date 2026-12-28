//! The two see-through windows on Windows: the bar, and the pointer that shows where Presto is working.
use super::Pt;
use crate::ui::{Hit, Painted, icon, pointer};
use anyhow::Result;
use std::sync::atomic::{AtomicIsize, AtomicU32, Ordering};
use windows::{
    Win32::{Foundation::*, Graphics::Gdi::*, System::LibraryLoader::GetModuleHandleW, UI::{HiDpi::*, Input::KeyboardAndMouse::*, Shell::*, WindowsAndMessaging::*}},
    core::*,
};

static BAR: AtomicIsize = AtomicIsize::new(0);
static ARROW: AtomicIsize = AtomicIsize::new(0);
static SHEET: AtomicIsize = AtomicIsize::new(0);
const REDRAW: u32 = WM_APP + 1;
const POINT: u32 = WM_APP + 2;
const SHIELD: u32 = WM_APP + 3;
const TRAY: u32 = WM_APP + 4;
const MARK: u32 = WM_APP + 5;
/// What Windows sends when the taskbar has restarted and forgotten its icons.
static TASKBAR: AtomicU32 = AtomicU32::new(0);

pub struct Hooks {
    /// Given the scale and the height of the screen.
    pub paint: Box<dyn Fn(f32, f32) -> Painted>,
    pub click: Box<dyn Fn(Hit)>,
    /// Middle and top of the bar, kept between runs.
    pub place: Box<dyn Fn(Option<Pt>) -> Option<Pt>>,
}
struct State {
    hooks: Hooks,
    hits: Vec<([f32; 4], Hit)>,
    at: Pt,
    scale: f32,
    /// What's been drawn on the screen.
    marks: Vec<HWND>,
    /// Whether the tray icon is showing on or off.
    tray: Option<bool>,
    /// When the tray icon was last clicked, so a double click doesn't switch it on and off again.
    clicked: Option<std::time::Instant>,
}

fn hwnd(a: &AtomicIsize) -> Option<HWND> {
    let v = a.load(Ordering::Relaxed);
    (v != 0).then_some(HWND(v as _))
}

pub fn bar_rect() -> [i32; 4] {
    let mut r = RECT::default();
    if let Some(h) = hwnd(&BAR) { unsafe { let _ = GetWindowRect(h, &mut r); } }
    [r.left, r.top, r.right, r.bottom]
}
pub fn repaint() { if let Some(h) = hwnd(&BAR) { unsafe { let _ = PostMessageW(Some(h), REDRAW, WPARAM(0), LPARAM(0)); } } }
pub fn point(p: Pt) { if let Some(h) = hwnd(&BAR) { unsafe { let _ = PostMessageW(Some(h), POINT, WPARAM(p[0] as usize), LPARAM(p[1] as isize)); } } }
/// Picture dots for each unit of screen distance.
pub const SHARP: f32 = 1.0;
/// Leaves a picture on the screen that clicks go through, until `unmark`.
pub fn mark(pix: tiny_skia::Pixmap, at: Pt) {
    let Some(h) = hwnd(&BAR) else { return };
    let p = Box::into_raw(Box::new((pix, at)));
    if unsafe { PostMessageW(Some(h), MARK, WPARAM(0), LPARAM(p as isize)) }.is_err() { drop(unsafe { Box::from_raw(p) }) }
}
pub fn unmark() { if let Some(h) = hwnd(&BAR) { unsafe { let _ = PostMessageW(Some(h), MARK, WPARAM(0), LPARAM(0)); } } }
pub fn quit() { if let Some(h) = hwnd(&BAR) { unsafe { let _ = PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0)); } } }

/// Lays an invisible sheet over part of the screen that catches the real mouse. It lifts itself soon after the last call.
pub fn shield(r: RECT) {
    let Some(h) = hwnd(&BAR) else { return };
    // A new sheet catches nothing until it has been drawn, and mouse moves may already be on their way.
    if unsafe { SendMessageW(h, SHIELD, None, Some(LPARAM(&r as *const _ as isize))) }.0 == 1 { std::thread::sleep(std::time::Duration::from_millis(60)) }
}

/// Lifts the sheet now, so a real click gets through.
pub fn unshield() { if let Some(s) = hwnd(&SHEET) { unsafe { let _ = ShowWindow(s, SW_HIDE); } } }

/// Puts a picture with real transparency on screen.
fn show(h: HWND, pix: &tiny_skia::Pixmap, x: i32, y: i32) {
    let (w, ht) = (pix.width() as i32, pix.height() as i32);
    unsafe {
        let screen = GetDC(None);
        let dc = CreateCompatibleDC(Some(screen));
        let info = BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: -ht, biPlanes: 1, biBitCount: 32, ..Default::default() }, ..Default::default() };
        let mut bits = std::ptr::null_mut();
        if let Ok(b) = CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0) {
            let out = std::slice::from_raw_parts_mut(bits as *mut u8, (w * ht * 4) as usize);
            for (o, i) in out.chunks_exact_mut(4).zip(pix.data().chunks_exact(4)) { o.copy_from_slice(&[i[2], i[1], i[0], i[3]]) }
            let old = SelectObject(dc, b.into());
            let blend = BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, SourceConstantAlpha: 255, AlphaFormat: AC_SRC_ALPHA as u8, ..Default::default() };
            let _ = UpdateLayeredWindow(h, Some(screen), Some(&POINT_ { x, y }), Some(&SIZE { cx: w, cy: ht }), Some(dc), Some(&POINT_::default()), COLORREF(0), Some(&blend), ULW_ALPHA);
            SelectObject(dc, old);
            let _ = DeleteObject(b.into());
        }
        let _ = DeleteDC(dc);
        ReleaseDC(None, screen);
    }
}
use windows::Win32::Foundation::POINT as POINT_;

/// Puts the icon by the clock, or changes it to match.
fn tray(h: HWND, on: bool) {
    unsafe {
        let size = GetSystemMetrics(SM_CXSMICON).max(16);
        let png = icon(size as u32, on).encode_png().unwrap_or_default();
        let Ok(i) = CreateIconFromResourceEx(&png, true, 0x30000, size, size, LR_DEFAULTCOLOR) else { return };
        let mut d = NOTIFYICONDATAW { cbSize: size_of::<NOTIFYICONDATAW>() as u32, hWnd: h, uID: 1, uFlags: NIF_ICON | NIF_TIP | NIF_MESSAGE, uCallbackMessage: TRAY, hIcon: i, ..Default::default() };
        for (a, b) in d.szTip.iter_mut().zip(if on { "Hey Presto is listening. Click to turn off" } else { "Hey Presto is off. Click to turn on" }.encode_utf16()) { *a = b }
        if !Shell_NotifyIconW(NIM_MODIFY, &d).as_bool() { let _ = Shell_NotifyIconW(NIM_ADD, &d); }
        let _ = DestroyIcon(i);
    }
}

/// The menu for a right click on the tray icon.
fn menu(h: HWND, on: bool) -> Option<Hit> {
    unsafe {
        let m = CreatePopupMenu().ok()?;
        for (i, t) in [(1, if on { w!("Turn off") } else { w!("Turn on") }), (2, w!("Settings")), (3, w!("Quit Hey Presto"))] { let _ = AppendMenuW(m, MF_STRING, i, t); }
        let mut p = POINT_::default();
        let _ = GetCursorPos(&mut p);
        let _ = SetForegroundWindow(h); // or the menu stays open when you click elsewhere
        let n = TrackPopupMenu(m, TPM_RETURNCMD | TPM_NONOTIFY | TPM_BOTTOMALIGN, p.x, p.y, None, h, None);
        let _ = DestroyMenu(m);
        [Hit::Power, Hit::Settings, Hit::Quit].get((n.0 as usize).checked_sub(1)?).copied()
    }
}

fn redraw(h: HWND, s: &mut State) {
    let mut m = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    unsafe { let _ = GetMonitorInfoW(MonitorFromPoint(POINT_ { x: s.at[0], y: s.at[1] + 10 }, MONITOR_DEFAULTTONEAREST), &mut m); }
    let r = m.rcWork;
    let p = (s.hooks.paint)(s.scale, (r.bottom - r.top) as f32);
    s.hits = p.hits;
    if s.tray != Some(p.on) { s.tray = Some(p.on); tray(h, p.on) }
    let (w, ht) = (p.pix.width() as i32, p.pix.height() as i32);
    show(h, &p.pix, (s.at[0] - w / 2).min(r.right - w).max(r.left), s.at[1].min(r.bottom - ht).max(r.top));
}

unsafe extern "system" fn bar(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe {
        let s = GetWindowLongPtrW(h, GWLP_USERDATA) as *mut State;
        if s.is_null() { return DefWindowProcW(h, m, w, l) }
        let s = &mut *s;
        match m {
            REDRAW => {
                // Several changes may be waiting; draw once for all of them.
                let mut x = MSG::default();
                while PeekMessageW(&mut x, Some(h), REDRAW, REDRAW, PM_REMOVE).as_bool() {}
                redraw(h, s)
            }
            POINT => if let Some(a) = hwnd(&ARROW) {
                let (x, y) = (w.0 as i32, l.0 as i32);
                let _ = SetWindowPos(a, Some(HWND_TOPMOST), x - (8.0 * s.scale) as i32, y - (5.0 * s.scale) as i32, 0, 0, SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW);
                SetTimer(Some(h), 1, 900, None);
            },
            SHIELD => if let Some(s) = hwnd(&SHEET) {
                let r = *(l.0 as *const RECT);
                let new = !IsWindowVisible(s).as_bool();
                let _ = SetWindowPos(s, Some(HWND_TOPMOST), r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOACTIVATE | SWP_SHOWWINDOW);
                let _ = UpdateWindow(s);
                SetTimer(Some(h), 2, 1200, None);
                return LRESULT(new as isize);
            },
            MARK if l.0 == 0 => for x in s.marks.drain(..) { let _ = DestroyWindow(x); },
            MARK => {
                let (pix, at) = *Box::from_raw(l.0 as *mut (tiny_skia::Pixmap, Pt));
                let me = GetModuleHandleW(None).map(HINSTANCE::from).ok();
                if let Ok(x) = CreateWindowExW(LAYER | WS_EX_TRANSPARENT, w!("HeyPrestoPointer"), w!(""), WS_POPUP, at[0], at[1], 1, 1, None, None, me, None) {
                    show(x, &pix, at[0], at[1]);
                    let _ = ShowWindow(x, SW_SHOWNOACTIVATE);
                    s.marks.push(x);
                }
            }
            WM_TIMER => { let _ = KillTimer(Some(h), w.0); if let Some(a) = hwnd(if w.0 == 1 { &ARROW } else { &SHEET }) { let _ = ShowWindow(a, SW_HIDE); } }
            WM_HOTKEY => (s.hooks.click)(Hit::Power),
            TRAY => match l.0 as u32 {
                WM_LBUTTONUP => {
                    let again = s.clicked.replace(std::time::Instant::now()).is_some_and(|t| t.elapsed().as_millis() < GetDoubleClickTime() as u128);
                    if !again { (s.hooks.click)(Hit::Power) }
                }
                WM_RBUTTONUP => if let Some(hit) = menu(h, s.tray == Some(true)) { (s.hooks.click)(hit) },
                _ => {}
            },
            _ if m == TASKBAR.load(Ordering::Relaxed) => { s.tray = None; redraw(h, s) }
            WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
            WM_LBUTTONDOWN => {
                let (x, y) = ((l.0 & 0xffff) as i16 as f32, (l.0 >> 16 & 0xffff) as i16 as f32);
                let found = s.hits.iter().rev().find(|(r, _)| x >= r[0] && x < r[2] && y >= r[1] && y < r[3]).map(|x| x.1);
                match found {
                    Some(hit) => (s.hooks.click)(hit),
                    None => {
                        let _ = ReleaseCapture();
                        SendMessageW(h, WM_NCLBUTTONDOWN, Some(WPARAM(HTCAPTION as usize)), Some(LPARAM(0)));
                        let mut r = RECT::default();
                        let _ = GetWindowRect(h, &mut r);
                        s.at = [(r.left + r.right) / 2, r.top];
                        (s.hooks.place)(Some(s.at));
                    }
                }
            }
            WM_SETCURSOR => { let _ = SetCursor(LoadCursorW(None, IDC_ARROW).ok()); return LRESULT(1) }
            WM_DPICHANGED => { s.scale = (w.0 & 0xffff) as f32 / 96.0; redraw(h, s) }
            WM_DISPLAYCHANGE => { s.at = home(s.scale); redraw(h, s) }
            WM_CLOSE => {
                let _ = Shell_NotifyIconW(NIM_DELETE, &NOTIFYICONDATAW { cbSize: size_of::<NOTIFYICONDATAW>() as u32, hWnd: h, uID: 1, ..Default::default() });
                let _ = DestroyWindow(h);
            }
            WM_DESTROY => PostQuitMessage(0),
            _ => return DefWindowProcW(h, m, w, l),
        }
        LRESULT(0)
    }
}

unsafe extern "system" fn plain(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT { unsafe { DefWindowProcW(h, m, w, l) } }

fn home(_scale: f32) -> Pt { [unsafe { GetSystemMetrics(SM_CXSCREEN) } / 2, 4] }

const LAYER: WINDOW_EX_STYLE = WINDOW_EX_STYLE(WS_EX_LAYERED.0 | WS_EX_TOPMOST.0 | WS_EX_TOOLWINDOW.0 | WS_EX_NOACTIVATE.0);

/// Shows the bar and runs until the app is closed.
pub fn run(hooks: Hooks) -> Result<()> {
    unsafe {
        let me: HINSTANCE = GetModuleHandleW(None)?.into();
        for (name, f) in [(w!("HeyPresto"), bar as unsafe extern "system" fn(_, _, _, _) -> _), (w!("HeyPrestoPointer"), plain)] {
            RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(f), hInstance: me, lpszClassName: name, ..Default::default() });
        }
        let h = CreateWindowExW(LAYER, w!("HeyPresto"), w!("Hey Presto"), WS_POPUP, 0, 0, 1, 1, None, None, Some(me), None)?;
        let a = CreateWindowExW(LAYER | WS_EX_TRANSPARENT, w!("HeyPrestoPointer"), w!(""), WS_POPUP, 0, 0, 1, 1, None, None, Some(me), None)?;
        let sheet = CreateWindowExW(LAYER, w!("HeyPrestoPointer"), w!(""), WS_POPUP, 0, 0, 1, 1, None, None, Some(me), None)?;
        let _ = SetLayeredWindowAttributes(sheet, COLORREF(0), 1, LWA_ALPHA);
        SHEET.store(sheet.0 as isize, Ordering::Relaxed);
        let scale = GetDpiForWindow(h) as f32 / 96.0;
        let saved = (hooks.place)(None).filter(|p| !MonitorFromPoint(POINT_ { x: p[0], y: p[1] + 10 }, MONITOR_DEFAULTTONULL).is_invalid());
        let mut s = Box::new(State { hooks, hits: vec![], at: saved.unwrap_or(home(scale)), scale, marks: vec![], tray: None, clicked: None });
        TASKBAR.store(RegisterWindowMessageW(w!("TaskbarCreated")), Ordering::Relaxed);
        SetWindowLongPtrW(h, GWLP_USERDATA, &mut *s as *mut _ as isize);
        redraw(h, &mut s);
        show(a, &pointer(scale), -200, -200);
        BAR.store(h.0 as isize, Ordering::Relaxed);
        ARROW.store(a.0 as isize, Ordering::Relaxed);
        let _ = RegisterHotKey(Some(h), 1, MOD_CONTROL | MOD_ALT | MOD_NOREPEAT, VK_SPACE.0 as u32);
        let _ = ShowWindow(h, SW_SHOWNOACTIVATE);
        let mut m = MSG::default();
        while GetMessageW(&mut m, None, 0, 0).as_bool() { DispatchMessageW(&m); }
        BAR.store(0, Ordering::Relaxed);
        SetWindowLongPtrW(h, GWLP_USERDATA, 0);
    }
    Ok(())
}

/// False if Hey Presto is already running.
pub fn only_one() -> bool {
    unsafe {
        let _ = windows::Win32::System::Threading::CreateMutexW(None, false, w!("HeyPresto-one"));
        GetLastError() != ERROR_ALREADY_EXISTS
    }
}
