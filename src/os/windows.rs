//! Everything Hey Presto does on Windows: see windows and controls, press them, type, draw.
use super::{Element, Pt, Screen, Win};
use anyhow::{Result, anyhow, bail};
use std::{cell::RefCell, sync::Mutex, thread::sleep, time::{Duration, Instant}};
use windows::{
    Win32::{
        Foundation::*,
        Graphics::{Dwm::*, Gdi::*},
        Media::Audio::{Endpoints::*, *},
        System::{Com::*, Threading::*, Variant::VARIANT},
        UI::{Accessibility::*, HiDpi::*, Input::KeyboardAndMouse::*, Shell::*, WindowsAndMessaging::*},
    },
    core::*,
};

pub const MOD: &str = "ctrl";

/// A control's live handle. UI Automation objects are free-threaded once COM is in multithreaded mode.
#[derive(Clone)]
pub struct Handle(IUIAutomationElement);
unsafe impl Send for Handle {}
unsafe impl Sync for Handle {}

thread_local!(static UIA: RefCell<Option<IUIAutomation>> = const { RefCell::new(None) });

pub fn init() {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
}

fn com() {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }
}

fn uia() -> Result<IUIAutomation> {
    UIA.with(|u| {
        if let Some(a) = u.borrow().as_ref() {
            return Ok(a.clone());
        }
        com();
        let a: IUIAutomation = unsafe { CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER)? };
        if let Ok(a2) = a.cast::<IUIAutomation2>() {
            unsafe {
                let _ = a2.SetConnectionTimeout(700);
                let _ = a2.SetTransactionTimeout(700);
            }
        }
        *u.borrow_mut() = Some(a.clone());
        Ok(a)
    })
}

/// Runs `f` and keeps the memory it needs from being moved to the disk while the room is quiet.
/// Windows does that to the speech model within minutes on a busy PC, and the first words afterwards then take up to three seconds.
pub fn keep<T>(f: impl FnOnce() -> T) -> T {
    use windows::Win32::System::{Memory::*, SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX}};
    unsafe {
        // A PC with 8 GB needs it for other things more than this needs a quick first word.
        let mut m = MEMORYSTATUSEX { dwLength: size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
        if GlobalMemoryStatusEx(&mut m).is_err() || m.ullTotalPhys < 11 << 30 { return f() }
        let me = GetCurrentProcess();
        // Give everything back first, so that only what `f` really uses returns, not what loading left behind.
        let _ = SetProcessWorkingSetSizeEx(me, usize::MAX, usize::MAX, SETPROCESSWORKINGSETSIZEEX_FLAGS(0));
        let r = f();
        // Measured: reading a phrase uses 125 MB, nearly all of it the model. The most is only a hint.
        let _ = SetProcessWorkingSetSizeEx(me, 150 << 20, 1 << 30, QUOTA_LIMITS_HARDWS_MIN_ENABLE);
        r
    }
}

// ---------- windows ----------

fn title(h: HWND) -> String {
    let mut b = [0u16; 512];
    let n = unsafe { GetWindowTextW(h, &mut b) } as usize;
    String::from_utf16_lossy(&b[..n])
}

fn pid(h: HWND) -> u32 {
    let mut p = 0;
    unsafe { GetWindowThreadProcessId(h, Some(&mut p)) };
    p
}

fn exe(h: HWND) -> String {
    unsafe {
        let Ok(p) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid(h)) else { return String::new() };
        let (mut b, mut n) = ([0u16; 512], 512u32);
        let ok = QueryFullProcessImageNameW(p, PROCESS_NAME_WIN32, PWSTR(b.as_mut_ptr()), &mut n).is_ok();
        let _ = CloseHandle(p);
        if !ok { return String::new() }
        let path = String::from_utf16_lossy(&b[..n as usize]);
        path.rsplit('\\').next().unwrap_or("").trim_end_matches(".exe").trim_end_matches(".EXE").to_lowercase()
    }
}

fn real_window(h: HWND) -> bool {
    unsafe {
        if !IsWindowVisible(h).as_bool() || pid(h) == GetCurrentProcessId() { return false }
        if GetWindowLongW(h, GWL_EXSTYLE) as u32 & WS_EX_TOOLWINDOW.0 != 0 { return false }
        let mut cloaked = 0u32;
        let _ = DwmGetWindowAttribute(h, DWMWA_CLOAKED, &mut cloaked as *mut _ as _, 4);
        cloaked == 0 && !matches!(title(h).as_str(), "" | "Program Manager")
    }
}

/// Real windows, front to back.
fn list() -> Vec<HWND> {
    unsafe extern "system" fn each(h: HWND, out: LPARAM) -> BOOL {
        if real_window(h) { unsafe { (*(out.0 as *mut Vec<HWND>)).push(h) } }
        true.into()
    }
    let mut v: Vec<HWND> = vec![];
    unsafe { let _ = EnumWindows(Some(each), LPARAM(&mut v as *mut _ as isize)); }
    v
}

fn bounds(h: HWND) -> [i32; 4] {
    let mut r = RECT::default();
    unsafe { let _ = GetWindowRect(h, &mut r); }
    [r.left, r.top, r.right, r.bottom]
}

/// Every monitor.
pub fn screens() -> Vec<[i32; 4]> {
    unsafe extern "system" fn each(_: HMONITOR, _: HDC, r: *mut RECT, out: LPARAM) -> BOOL {
        unsafe { let r = *r; (*(out.0 as *mut Vec<[i32; 4]>)).push([r.left, r.top, r.right, r.bottom]) }
        true.into()
    }
    let mut v = vec![];
    unsafe { let _ = EnumDisplayMonitors(None, None, Some(each), LPARAM(&mut v as *mut _ as isize)); }
    v
}

/// Such as "en-GB".
pub fn region() -> String {
    let mut b = [0u16; 85];
    let n = unsafe { windows::Win32::Globalization::GetUserDefaultLocaleName(&mut b) }.max(1) as usize - 1;
    String::from_utf16_lossy(&b[..n])
}

/// The time of day, for the log.
pub fn clock() -> String {
    let t = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
    format!("{:02}:{:02}:{:02}.{:03}", t.wHour, t.wMinute, t.wSecond, t.wMilliseconds)
}

/// How long since the mouse or keyboard was last used.
pub fn idle() -> Duration {
    let mut i = LASTINPUTINFO { cbSize: size_of::<LASTINPUTINFO>() as u32, dwTime: 0 };
    unsafe { let _ = GetLastInputInfo(&mut i); }
    Duration::from_millis(unsafe { windows::Win32::System::SystemInformation::GetTickCount() }.wrapping_sub(i.dwTime) as u64)
}

/// The front window's title, and whether it fills the whole screen like a game or a film.
pub fn in_front() -> (String, bool) {
    front().map(|h| { let (m, b) = (monitor(Some(h)), bounds(h)); (title(h), b == [m.left, m.top, m.right, m.bottom]) }).unwrap_or_default()
}

/// A program starts with the low priority of whatever started it, and passes it on to the AI and the browser. Then everything else goes first.
pub fn full_speed() { unsafe { let _ = SetPriorityClass(GetCurrentProcess(), NORMAL_PRIORITY_CLASS); } }

/// Lets everything else on the computer go before this thread.
pub fn give_way() { unsafe { let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_LOWEST); } }

/// The words anywhere on a screen, even inside pictures, and where they are. Uses the reader built into Windows.
pub fn read_text(area: [i32; 4]) -> Vec<(String, [i32; 4])> {
    use windows::{Graphics::Imaging::{BitmapPixelFormat, SoftwareBitmap}, Media::Ocr::OcrEngine, Storage::Streams::DataWriter};
    com();
    let go = || -> Result<Vec<(String, [i32; 4])>> {
        let (w, h, px) = pixels(area, area[2] - area[0]).ok_or_else(|| anyhow!("no picture"))?;
        let d = DataWriter::new()?;
        d.WriteBytes(&px)?;
        let b = SoftwareBitmap::CreateCopyFromBuffer(&d.DetachBuffer()?, BitmapPixelFormat::Bgra8, w, h)?;
        let mut out = vec![];
        for l in OcrEngine::TryCreateFromUserProfileLanguages()?.RecognizeAsync(&b)?.join()?.Lines()? {
            for w in l.Words()? {
                let r = w.BoundingRect()?;
                let (x, y) = (area[0] + r.X as i32, area[1] + r.Y as i32);
                out.push((w.Text()?.to_string(), [x, y, x + r.Width as i32, y + r.Height as i32]));
            }
        }
        Ok(out)
    };
    // Presto's own bar shows what was just said, so its words would always match.
    let bar = super::windows_ui::bar_rect();
    go().unwrap_or_default().into_iter().filter(|(_, r)| !(r[0] < bar[2] && r[2] > bar[0] && r[1] < bar[3] && r[3] > bar[1])).collect()
}

/// After a click on the taskbar or the tray, keys would go there instead of to the app in front.
fn ready() {
    let mut c = [0u16; 64];
    let n = unsafe { GetClassNameW(GetForegroundWindow(), &mut c) }.max(0) as usize;
    if matches!(String::from_utf16_lossy(&c[..n]).as_str(), "Shell_TrayWnd" | "Shell_SecondaryTrayWnd" | "NotifyIconOverflowWindow" | "TopLevelWindowForOverflowPopup") { if let Some(h) = front() { let _ = raise(h); } }
}

fn front() -> Option<HWND> {
    let h = unsafe { GetForegroundWindow() };
    if real_window(h) { return Some(h) }
    list().into_iter().find(|h| unsafe { !IsIconic(*h).as_bool() })
}

pub fn windows() -> Vec<Win> {
    let f = front();
    list().into_iter().map(|h| Win { title: title(h), app: exe(h), front: Some(h) == f, rect: bounds(h) }).collect()
}

fn raise(h: HWND) -> Result<()> {
    unsafe {
        if IsIconic(h).as_bool() { let _ = ShowWindow(h, SW_RESTORE); }
        // Windows only lets the program that sent the last input change the front window, so send an empty one.
        SendInput(&[INPUT { r#type: INPUT_MOUSE, ..Default::default() }], size_of::<INPUT>() as i32);
        if !SetForegroundWindow(h).as_bool() || GetForegroundWindow() != h {
            let (me, other) = (GetCurrentThreadId(), GetWindowThreadProcessId(GetForegroundWindow(), None));
            let _ = AttachThreadInput(me, other, true);
            let _ = BringWindowToTop(h);
            let _ = SetForegroundWindow(h);
            let _ = AttachThreadInput(me, other, false);
        }
    }
    until(600, || unsafe { GetForegroundWindow() } == h).then_some(()).ok_or_else(|| anyhow!("Windows would not bring \"{}\" to the front", title(h)))
}

fn until(ms: u64, mut f: impl FnMut() -> bool) -> bool {
    let end = Instant::now() + Duration::from_millis(ms);
    loop {
        if f() { return true }
        if Instant::now() > end { return false }
        sleep(Duration::from_millis(8));
    }
}

fn by_title(name: &str) -> Option<HWND> {
    let n = name.to_lowercase();
    // A window that's waiting on its own question box can't take part.
    let all: Vec<HWND> = list().into_iter().filter(|h| unsafe { IsWindowEnabled(*h).as_bool() }).collect();
    all.iter().copied().find(|h| title(*h).to_lowercase() == n)
        .or_else(|| of_app(name).filter(|h| all.contains(h)))
        .or_else(|| all.iter().copied().find(|h| super::has_words(&title(*h), name)))
}

pub fn focus(name: &str) -> Result<()> {
    raise(by_title(name).ok_or_else(|| anyhow!("No window called \"{name}\""))?)
}

pub fn close_window(name: Option<&str>) -> Result<()> {
    let h = match name { Some(n) => by_title(n), None => front() }.ok_or_else(|| anyhow!("Couldn't find that window"))?;
    // In front first, so that a "Save changes?" box comes up where the next step can reach it.
    let _ = raise(h);
    unsafe { PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0))? };
    until(700, || unsafe { !IsWindow(Some(h)).as_bool() || !IsWindowVisible(h).as_bool() || !IsWindowEnabled(h).as_bool() });
    Ok(())
}

pub fn show(how: &str) -> Result<()> {
    let h = front().ok_or_else(|| anyhow!("No window is open"))?;
    unsafe { let _ = ShowWindow(h, if how == "minimise" { SW_MINIMIZE } else { SW_MAXIMIZE }); }
    Ok(())
}

// ---------- apps ----------

struct App { name: String, id: String }
static APPS: Mutex<Vec<App>> = Mutex::new(vec![]);

/// Everything in the Start menu's app list, including Store apps.
pub fn load_apps() {
    com();
    let found = (|| -> Result<Vec<App>> {
        let mut v = vec![];
        unsafe {
            let folder: IShellItem = SHCreateItemFromParsingName(w!("shell:AppsFolder"), None)?;
            let items: IEnumShellItems = folder.BindToHandler(None, &BHID_EnumItems)?;
            loop {
                let mut one = [None];
                let mut n = 0;
                if items.Next(&mut one, Some(&mut n)).is_err() || n == 0 { break }
                let Some(it) = one[0].take() else { break };
                let text = |kind| it.GetDisplayName(kind).ok().and_then(|p| { let s = p.to_string().ok(); CoTaskMemFree(Some(p.0 as _)); s });
                if let (Some(name), Some(id)) = (text(SIGDN_NORMALDISPLAY), text(SIGDN_PARENTRELATIVEPARSING)) {
                    // Chrome's own shortcut to a site is slower than the site's address, and opens a tab instead of a window.
                    let shortcut = id.contains("_crx_") && crate::instant::site(&name).is_some();
                    if !shortcut && !name.to_lowercase().contains("uninstall") { v.push(App { name, id }) }
                }
            }
        }
        Ok(v)
    })();
    if let Ok(v) = found { *APPS.lock().unwrap() = v }
}

pub fn app_names() -> Vec<String> {
    APPS.lock().unwrap().iter().map(|a| a.name.clone()).collect()
}

fn squash(s: &str) -> String {
    s.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

fn of_app(name: &str) -> Option<HWND> {
    let n = squash(name);
    if n.is_empty() { return None }
    list().into_iter().find(|h| {
        let e = squash(&exe(*h));
        let t = title(*h);
        (!e.is_empty() && (e == n || (e.len() > 3 && n.ends_with(&e)))) || squash(t.rsplit(" - ").next().unwrap_or("")) == n
    })
}

/// A clean page to draw on. A drawing that's already there is left alone in its own window.
pub fn blank_page() -> Result<()> {
    if let Some(h) = of_app("Paint") {
        raise(h)?;
        sleep(Duration::from_millis(30));
        if canvas().and_then(|c| pixels(c, 300)).is_some_and(|(_, _, px)| px.chunks_exact(4).filter(|p| p[0] < 200 || p[1] < 200 || p[2] < 200).count() < 8) { return Ok(()) }
    }
    open("Paint", true)
}

/// Bring an app to the front, starting it if it isn't running. Returns once its window is ready.
pub fn open_app(name: &str) -> Result<()> { open(name, false) }

fn open(name: &str, another: bool) -> Result<()> {
    com();
    let (label, id) = {
        let apps = APPS.lock().unwrap();
        let i = super::best_match(name, &apps.iter().map(|a| a.name.as_str()).collect::<Vec<_>>());
        match i { Some(i) => (apps[i].name.clone(), Some(apps[i].id.clone())), None => (name.to_string(), None) }
    };
    if let Some(h) = of_app(&label).filter(|_| !another) { return raise(h) }
    let id = id.ok_or_else(|| anyhow!("{name} isn't installed on this PC"))?;
    let (before, was) = (list(), unsafe { GetForegroundWindow() });
    unsafe {
        SendInput(&[INPUT { r#type: INPUT_MOUSE, ..Default::default() }], size_of::<INPUT>() as i32);
        let r = ShellExecuteW(None, w!("open"), &HSTRING::from(format!("shell:AppsFolder\\{id}")), None, None, SW_SHOWNORMAL);
        if r.0 as isize <= 32 { bail!("Windows couldn't start {label}") }
    }
    let mut new = None;
    until(10_000, || { new = of_app(&label).filter(|h| !before.contains(h)).or_else(|| list().into_iter().find(|h| !before.contains(h)))
        // Some come back in a window they already had.
        .or_else(|| Some(unsafe { GetForegroundWindow() }).filter(|h| *h != was && real_window(*h))); new.is_some() });
    let h = new.ok_or_else(|| anyhow!("{label} didn't open a window"))?;
    unsafe { WaitForInputIdleOf(h) };
    if unsafe { GetForegroundWindow() } != h { let _ = raise(h); }
    Ok(())
}

#[allow(non_snake_case)]
unsafe fn WaitForInputIdleOf(h: HWND) {
    unsafe {
        if let Ok(p) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE, false, pid(h)) {
            WaitForInputIdle(p, 2000);
            let _ = CloseHandle(p);
        }
    }
}

pub fn open_url(url: &str) -> Result<()> {
    unsafe {
        SendInput(&[INPUT { r#type: INPUT_MOUSE, ..Default::default() }], size_of::<INPUT>() as i32);
        let r = ShellExecuteW(None, w!("open"), &HSTRING::from(url), None, None, SW_SHOWNORMAL);
        if r.0 as isize <= 32 { bail!("Couldn't open the browser") }
    }
    Ok(())
}

// ---------- seeing ----------

fn monitor(h: Option<HWND>) -> RECT {
    unsafe {
        let m = MonitorFromWindow(h.unwrap_or_default(), if h.is_some() { MONITOR_DEFAULTTONEAREST } else { MONITOR_DEFAULTTOPRIMARY });
        let mut i = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        let _ = GetMonitorInfoW(m, &mut i);
        i.rcMonitor
    }
}

fn kind(t: UIA_CONTROLTYPE_ID) -> &'static str {
    #[allow(non_upper_case_globals)]
    match t {
        UIA_ButtonControlTypeId | UIA_SplitButtonControlTypeId => "button",
        UIA_EditControlTypeId => "edit",
        UIA_HyperlinkControlTypeId => "link",
        UIA_TabItemControlTypeId => "tab",
        UIA_ListItemControlTypeId | UIA_TreeItemControlTypeId | UIA_DataItemControlTypeId => "item",
        UIA_MenuItemControlTypeId => "menu",
        UIA_CheckBoxControlTypeId => "checkbox",
        UIA_RadioButtonControlTypeId => "radio",
        UIA_ComboBoxControlTypeId => "combo",
        UIA_SliderControlTypeId => "slider",
        UIA_DocumentControlTypeId => "document",
        _ => "",
    }
}

const KINDS: [UIA_CONTROLTYPE_ID; 14] = [
    UIA_ButtonControlTypeId, UIA_SplitButtonControlTypeId, UIA_EditControlTypeId, UIA_HyperlinkControlTypeId,
    UIA_TabItemControlTypeId, UIA_ListItemControlTypeId, UIA_TreeItemControlTypeId, UIA_DataItemControlTypeId,
    UIA_MenuItemControlTypeId, UIA_CheckBoxControlTypeId, UIA_RadioButtonControlTypeId, UIA_ComboBoxControlTypeId,
    UIA_SliderControlTypeId, UIA_DocumentControlTypeId,
];

/// Whether a window is keeping up. Giving up on a read doesn't end it: the program carries on with it, and can do nothing else until
/// it's done. Asking for another meanwhile makes the wait longer each time, which has frozen Chrome for minutes.
fn answers(h: HWND) -> bool {
    unsafe { SendMessageTimeoutW(h, WM_NULL, WPARAM(0), LPARAM(0), SMTO_ABORTIFHUNG, 150, None).0 != 0 || GetLastError() == ERROR_ACCESS_DENIED }
}

/// Whether the window in front is keeping up, so that what's typed doesn't arrive later, somewhere else.
pub fn answering() -> bool { front().is_none_or(answers) }

fn elements(h: HWND, area: RECT) -> Result<Vec<Element>> {
    if !answers(h) { bail!("That window isn't answering") }
    let a = uia()?;
    unsafe {
        let mut any: Option<IUIAutomationCondition> = None;
        for k in KINDS {
            let c = a.CreatePropertyCondition(UIA_ControlTypePropertyId, &VARIANT::from(k.0))?;
            any = Some(match any { None => c, Some(o) => a.CreateOrCondition(&o, &c)? });
        }
        let cache = a.CreateCacheRequest()?;
        for p in [UIA_NamePropertyId, UIA_ControlTypePropertyId, UIA_BoundingRectanglePropertyId, UIA_IsOffscreenPropertyId, UIA_ValueValuePropertyId, UIA_SelectionItemIsSelectedPropertyId] {
            cache.AddProperty(p)?;
        }
        // Leaving out what's scrolled away saves half the time. Tabs count even when they don't fit.
        let shown = a.CreatePropertyCondition(UIA_IsOffscreenPropertyId, &VARIANT::from(false))?;
        let tab = a.CreatePropertyCondition(UIA_ControlTypePropertyId, &VARIANT::from(UIA_TabItemControlTypeId.0))?;
        let want = a.CreateOrCondition(&a.CreateAndCondition(&shown, &any.unwrap())?, &tab)?;
        let find = |e: &IUIAutomationElement, scope, cond: &IUIAutomationCondition| -> Result<Vec<IUIAutomationElement>> {
            let f = e.FindAllBuildCache(scope, cond, &cache)?;
            Ok((0..f.Length()?).filter_map(|i| f.GetElement(i).ok()).collect())
        };
        let top = a.ElementFromHandle(h)?;
        let mut class = [0u16; 32];
        let n = GetClassNameW(h, &mut class).max(0) as usize;
        let found = if String::from_utf16_lossy(&class[..n]).starts_with("Chrome_WidgetWin") {
            // With a bubble open ("Restore pages?"), Chrome lists its main view inside itself, and one search of
            // the window goes round and round. So search its parts, leaving out any that's already listed above.
            let all = a.CreateTrueCondition()?;
            let parts = find(&top, TreeScope_Children, &all)?;
            let mut v = vec![];
            for p in &parts {
                let (again, rest): (Vec<_>, Vec<_>) = find(p, TreeScope_Children, &all).unwrap_or_default().into_iter()
                    .partition(|k| parts.iter().any(|t| a.CompareElements(k, t).is_ok_and(|b| b.as_bool())));
                for e in if again.is_empty() { std::slice::from_ref(p) } else { &rest[..] } {
                    v.extend(find(e, TreeScope_Subtree, &want).unwrap_or_default());
                }
            }
            v
        } else {
            find(&top, TreeScope_Descendants, &want)?
        };
        let (mut out, mut seen) = (vec![], std::collections::HashSet::new());
        for e in found {
            let k = kind(e.CachedControlType().unwrap_or_default());
            let r = e.CachedBoundingRectangle().unwrap_or_default();
            let off = e.CachedIsOffscreen().map(|b| b.as_bool()).unwrap_or(false);
            let on_screen = r.right > r.left && r.bottom > r.top && r.left < area.right && r.right > area.left && r.top < area.bottom && r.bottom > area.top;
            if k != "tab" && (off || !on_screen) { continue }
            let name = e.CachedName().map(|s| s.to_string()).unwrap_or_default();
            let get = |p| e.GetCachedPropertyValue(p).ok();
            let value = if matches!(k, "edit" | "combo") { get(UIA_ValueValuePropertyId).and_then(|v| BSTR::try_from(&v).ok()).map(|s| s.to_string()).unwrap_or_default() } else { String::new() };
            if name.trim().is_empty() && !matches!(k, "edit" | "document") { continue }
            if !seen.insert((k, name.clone(), [r.left, r.top, r.right, r.bottom])) { continue }
            let selected = k == "tab" && get(UIA_SelectionItemIsSelectedPropertyId).and_then(|v| bool::try_from(&v).ok()).unwrap_or(false);
            out.push(Element { id: String::new(), kind: k, name, value, selected, rect: [r.left, r.top, r.right, r.bottom], handle: Handle(e) });
        }
        Ok(out)
    }
}

/// The address of a web page, and whether it's still loading.
pub fn address(h: &Handle) -> Option<(String, bool)> {
    let get = |p| unsafe { h.0.GetCurrentPropertyValue(p) }.ok().and_then(|v| BSTR::try_from(&v).ok()).map(|s| s.to_string());
    Some((get(UIA_ValueValuePropertyId)?, get(UIA_AriaPropertiesPropertyId).is_some_and(|s| s.contains("busy=true"))))
}

pub fn look() -> Screen {
    let f = front();
    let area = monitor(f);
    let elements = f.and_then(|h| elements(h, area).ok()).unwrap_or_default();
    Screen { area: [area.left, area.top, area.right, area.bottom], windows: windows(), elements }
}

/// The controls in the top window on every other monitor.
pub fn beside(area: [i32; 4]) -> Vec<Element> {
    let all: Vec<HWND> = list().into_iter().filter(|h| unsafe { !IsIconic(*h).as_bool() }).collect();
    screens().into_iter().filter(|s| *s != area).filter_map(|s| {
        let m = RECT { left: s[0], top: s[1], right: s[2], bottom: s[3] };
        elements(*all.iter().find(|h| monitor(Some(**h)) == m)?, m).ok()
    }).flatten().collect()
}

/// The screen holding the front window, as BGRA pixels scaled to `w` wide.
pub fn pixels(area: [i32; 4], w: i32) -> Option<(i32, i32, Vec<u8>)> {
    let (sw, sh) = (area[2] - area[0], area[3] - area[1]);
    let h = sh * w / sw;
    unsafe {
        let screen = GetDC(None);
        let dc = CreateCompatibleDC(Some(screen));
        let bmp = CreateCompatibleBitmap(screen, w, h);
        let old = SelectObject(dc, bmp.into());
        SetStretchBltMode(dc, HALFTONE);
        let ok = StretchBlt(dc, 0, 0, w, h, Some(screen), area[0], area[1], sw, sh, SRCCOPY);
        let mut info = BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: -h, biPlanes: 1, biBitCount: 32, ..Default::default() }, ..Default::default() };
        let mut px = vec![0u8; (w * h * 4) as usize];
        GetDIBits(dc, bmp, 0, h as u32, Some(px.as_mut_ptr() as _), &mut info, DIB_RGB_COLORS);
        SelectObject(dc, old);
        let _ = DeleteObject(bmp.into());
        let _ = DeleteDC(dc);
        ReleaseDC(None, screen);
        ok.as_bool().then_some((w, h, px))
    }
}

/// Where a drawing should go: the front window's canvas if it has one, else the middle of the window.
pub fn canvas() -> Option<[i32; 4]> {
    let h = front()?;
    let mut w = RECT::default();
    unsafe { GetWindowRect(h, &mut w).ok()? };
    let found = (|| -> Result<RECT> {
        let a = uia()?;
        unsafe {
            let root = a.ElementFromHandle(h)?;
            for (id, value) in [(UIA_AutomationIdPropertyId, "image"), (UIA_AutomationIdPropertyId, "canvas"), (UIA_ClassNamePropertyId, "MSPaintView")] {
                let c = a.CreatePropertyCondition(id, &VARIANT::from(value))?;
                if let Ok(e) = root.FindFirst(TreeScope_Descendants, &c) {
                    let r = e.CurrentBoundingRectangle()?;
                    if r.right - r.left > 100 && r.bottom - r.top > 100 { return Ok(r) }
                }
            }
        }
        bail!("no canvas")
    })();
    let (ww, wh) = (w.right - w.left, w.bottom - w.top);
    let mut r = found.unwrap_or(RECT { left: w.left + ww / 5, top: w.top + wh / 4, right: w.right - ww / 5, bottom: w.bottom - wh / 8 });
    // Only the part on this screen can be drawn on.
    let m = monitor(Some(h));
    r = RECT { left: r.left.max(m.left).max(w.left), top: r.top.max(m.top).max(w.top), right: r.right.min(m.right).min(w.right), bottom: r.bottom.min(m.bottom).min(w.bottom) };
    Some([r.left, r.top, r.right, r.bottom])
}

// ---------- doing ----------

/// The name of the box that typing goes into.
pub fn focused_name() -> String { uia().and_then(|a| unsafe { Ok(a.GetFocusedElement()?.CurrentName()?.to_string()) }).unwrap_or_default() }

pub fn password_focused() -> bool {
    uia().and_then(|a| unsafe { Ok(a.GetFocusedElement()?.CurrentIsPassword()?.as_bool()) }).unwrap_or(false)
}

/// Press a control through Windows itself, so the user's mouse stays where it is. False if it can't be pressed that way.
pub fn press(e: &Handle) -> bool {
    unsafe {
        if let Ok(p) = e.0.GetCurrentPatternAs::<IUIAutomationInvokePattern>(UIA_InvokePatternId) { if p.Invoke().is_ok() { return true } }
        if let Ok(p) = e.0.GetCurrentPatternAs::<IUIAutomationSelectionItemPattern>(UIA_SelectionItemPatternId) { if p.Select().is_ok() { return true } }
        if let Ok(p) = e.0.GetCurrentPatternAs::<IUIAutomationTogglePattern>(UIA_TogglePatternId) { if p.Toggle().is_ok() { return true } }
        if let Ok(p) = e.0.GetCurrentPatternAs::<IUIAutomationExpandCollapsePattern>(UIA_ExpandCollapsePatternId) { if p.Expand().is_ok() { return true } }
    }
    false
}

/// Where a control is now, if it's still there.
pub fn place_of(e: &Handle) -> Option<[i32; 4]> {
    let r = unsafe { e.0.CurrentBoundingRectangle().ok()? };
    (r.right > r.left && r.bottom > r.top).then_some([r.left, r.top, r.right, r.bottom])
}

/// A stand-in for tests.
#[cfg(test)]
pub fn nothing() -> Handle { static ONE: Mutex<()> = Mutex::new(()); let _one = ONE.lock(); uia().map(|a| unsafe { Handle(a.GetRootElement().unwrap()) }).unwrap() }

pub fn focus_element(e: &Handle) -> bool {
    unsafe { e.0.SetFocus().is_ok() }
}

pub fn close_tab(e: &Handle) -> Result<()> {
    let a = uia()?;
    unsafe {
        let c = a.CreatePropertyCondition(UIA_ControlTypePropertyId, &VARIANT::from(UIA_ButtonControlTypeId.0))?;
        // The last button is the cross. A tab that's playing sound has a mute button before it, and a narrow tab may have only that.
        if let Ok(all) = e.0.FindAll(TreeScope_Descendants, &c) {
            if let Ok(b) = all.GetElement(all.Length().unwrap_or(0) - 1) {
                if !b.CurrentName().unwrap_or_default().to_string().to_lowercase().contains("mute") && press(&Handle(b)) { return Ok(()) }
            }
        }
    }
    if !press(e) { bail!("Couldn't reach that tab") }
    sleep(Duration::from_millis(60));
    keys("ctrl+w")
}

fn send(v: &[INPUT]) {
    unsafe { SendInput(v, size_of::<INPUT>() as i32) };
}

fn mouse(flags: MOUSE_EVENT_FLAGS, x: i32, y: i32, data: i32) -> INPUT {
    let (vx, vy, vw, vh) = unsafe { (GetSystemMetrics(SM_XVIRTUALSCREEN), GetSystemMetrics(SM_YVIRTUALSCREEN), GetSystemMetrics(SM_CXVIRTUALSCREEN), GetSystemMetrics(SM_CYVIRTUALSCREEN)) };
    let dx = ((x - vx) as i64 * 65536 / vw as i64 + 1) as i32;
    let dy = ((y - vy) as i64 * 65536 / vh as i64 + 1) as i32;
    INPUT { r#type: INPUT_MOUSE, Anonymous: INPUT_0 { mi: MOUSEINPUT { dx, dy, mouseData: data as u32, dwFlags: flags | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK, time: 0, dwExtraInfo: 0 } } }
}

pub fn cursor() -> Pt {
    let mut p = POINT::default();
    unsafe { let _ = GetCursorPos(&mut p); }
    [p.x, p.y]
}

pub fn click(at: Pt, count: u8, right: bool) {
    super::windows_ui::unshield();
    let home = cursor();
    let (down, up) = if right { (MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP) } else { (MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP) };
    let mut v = vec![mouse(MOUSEEVENTF_MOVE, at[0], at[1], 0)];
    for _ in 0..count { v.push(mouse(down | MOUSEEVENTF_MOVE, at[0], at[1], 0)); v.push(mouse(up | MOUSEEVENTF_MOVE, at[0], at[1], 0)); }
    send(&v);
    sleep(Duration::from_millis(35)); // apps read the pointer position while handling the click
    send(&[mouse(MOUSEEVENTF_MOVE, home[0], home[1], 0)]);
}

/// One quick press, leaving the pointer there for the next. `to` puts it back.
pub fn tap(at: Pt) {
    super::windows_ui::unshield();
    send(&[mouse(MOUSEEVENTF_MOVE, at[0], at[1], 0), mouse(MOUSEEVENTF_LEFTDOWN | MOUSEEVENTF_MOVE, at[0], at[1], 0), mouse(MOUSEEVENTF_LEFTUP | MOUSEEVENTF_MOVE, at[0], at[1], 0)]);
}

pub fn to(p: Pt) { send(&[mouse(MOUSEEVENTF_MOVE, p[0], p[1], 0)]) }

pub fn scroll(by: i32) {
    let Some(h) = front() else { return };
    let mut r = RECT::default();
    unsafe { let _ = GetWindowRect(h, &mut r); }
    let home = cursor();
    let c = [(r.left + r.right) / 2, (r.top + r.bottom) / 2];
    send(&[mouse(MOUSEEVENTF_MOVE, c[0], c[1], 0), mouse(MOUSEEVENTF_WHEEL | MOUSEEVENTF_MOVE, c[0], c[1], by * WHEEL_DELTA as i32)]);
    sleep(Duration::from_millis(35));
    send(&[mouse(MOUSEEVENTF_MOVE, home[0], home[1], 0)]);
}

/// The part of a window under a point, if that window takes strokes handed straight to it.
/// Then no pointer moves at all and the user can keep using their mouse.
fn direct(at: Pt) -> Option<HWND> {
    let mut h = front().filter(|h| exe(*h) == "mspaint")?;
    loop {
        let mut c = POINT { x: at[0], y: at[1] };
        let k = unsafe { let _ = ScreenToClient(h, &mut c); ChildWindowFromPointEx(h, c, CWP_SKIPINVISIBLE | CWP_SKIPTRANSPARENT) };
        if k.is_invalid() || k == h { return Some(h) }
        h = k;
    }
}

/// The part of Paint with its colours in, above the drawing.
pub fn toolbox(canvas: [i32; 4]) -> Option<[i32; 4]> {
    let h = front().filter(|h| exe(*h) == "mspaint")?;
    let mut r = RECT::default();
    unsafe { GetWindowRect(h, &mut r).ok()? };
    (canvas[1] > r.top + 20).then_some([r.left, r.top, r.right, canvas[1]])
}

/// Press, move through every point and let go.
pub fn stroke(points: &[Pt], mut each: impl FnMut(Pt) -> bool) -> Result<()> {
    let Some(&start) = points.first() else { return Ok(()) };
    let (to, home) = (direct(start), cursor());
    let put = |msg: u32, flags: MOUSE_EVENT_FLAGS, down: usize, p: Pt| match to {
        Some(h) => unsafe {
            let mut c = POINT { x: p[0], y: p[1] };
            let _ = ScreenToClient(h, &mut c);
            let _ = PostMessageW(Some(h), msg, WPARAM(down), LPARAM((c.y as isize) << 16 | (c.x as isize & 0xffff)));
        },
        None => send(&[mouse(flags | MOUSEEVENTF_MOVE, p[0], p[1], 0)]),
    };
    // An app that's mid-stroke also follows the real mouse, so keep the real mouse off its window.
    if let Some(h) = to {
        let mut r = RECT::default();
        unsafe { let _ = GetWindowRect(GetAncestor(h, GA_ROOT), &mut r); }
        super::windows_ui::shield(r);
        // Paint also puts a dot under the real pointer at the start of each stroke, so move it off the page.
        unsafe {
            let _ = GetWindowRect(h, &mut r);
            if home[0] >= r.left && home[0] < r.right && home[1] >= r.top && home[1] < r.bottom && start[1] >= r.top { let _ = SetCursorPos(home[0], r.top - 4); }
        }
    }
    let gap = Duration::from_micros(if to.is_some() { 1200 } else { 2500 });
    put(WM_MOUSEMOVE, MOUSEEVENTF_MOVE, 0, start);
    sleep(gap);
    put(WM_LBUTTONDOWN, MOUSEEVENTF_LEFTDOWN, 1, start);
    let (mut go_on, mut last) = (true, start);
    'all: for p in points {
        // Move in short steps so apps draw a solid line, not a few dots.
        let n = (p[0] - last[0]).abs().max((p[1] - last[1]).abs()) / 24 + 1;
        for i in 1..=n {
            let q = [last[0] + (p[0] - last[0]) * i / n, last[1] + (p[1] - last[1]) * i / n];
            put(WM_MOUSEMOVE, MOUSEEVENTF_MOVE, 1, q);
            go_on = each(q);
            if !go_on { break 'all }
            sleep(gap);
        }
        last = *p;
    }
    put(WM_LBUTTONUP, MOUSEEVENTF_LEFTUP, 0, last);
    if to.is_none() { sleep(Duration::from_millis(8)); send(&[mouse(MOUSEEVENTF_MOVE, home[0], home[1], 0)]) }
    if go_on { Ok(()) } else { bail!("Stopped") }
}

fn key(vk: VIRTUAL_KEY, up: bool) -> INPUT {
    let ext = matches!(vk, VK_LEFT | VK_RIGHT | VK_UP | VK_DOWN | VK_HOME | VK_END | VK_PRIOR | VK_NEXT | VK_INSERT | VK_DELETE | VK_LWIN);
    let mut f = KEYBD_EVENT_FLAGS(0);
    if up { f |= KEYEVENTF_KEYUP }
    if ext { f |= KEYEVENTF_EXTENDEDKEY }
    INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: vk, wScan: unsafe { MapVirtualKeyW(vk.0 as u32, MAPVK_VK_TO_VSC) } as u16, dwFlags: f, time: 0, dwExtraInfo: 0 } } }
}

fn vk(name: &str) -> Option<VIRTUAL_KEY> {
    Some(match name {
        "ctrl" | "control" | "cmd" => VK_CONTROL, "shift" => VK_SHIFT, "alt" | "option" => VK_MENU, "win" | "super" | "meta" => VK_LWIN,
        "enter" | "return" => VK_RETURN, "esc" | "escape" => VK_ESCAPE, "tab" => VK_TAB, "space" => VK_SPACE, "backspace" => VK_BACK,
        "delete" | "del" => VK_DELETE, "home" => VK_HOME, "end" => VK_END, "pageup" => VK_PRIOR, "pagedown" => VK_NEXT,
        "up" => VK_UP, "down" => VK_DOWN, "left" => VK_LEFT, "right" => VK_RIGHT, "insert" => VK_INSERT, "printscreen" => VK_SNAPSHOT,
        "playpause" => VK_MEDIA_PLAY_PAUSE, "nexttrack" => VK_MEDIA_NEXT_TRACK, "previoustrack" => VK_MEDIA_PREV_TRACK, "mute" => VK_VOLUME_MUTE,
        "plus" => VK_OEM_PLUS, "minus" => VK_OEM_MINUS,
        _ => {
            if let Some(n) = name.strip_prefix('f').and_then(|n| n.parse::<u16>().ok()).filter(|n| (1..=24).contains(n)) { return Some(VIRTUAL_KEY(VK_F1.0 + n - 1)) }
            let mut c = name.chars();
            let (Some(ch), None) = (c.next(), c.next()) else { return None };
            let r = unsafe { VkKeyScanW(ch as u16) };
            if r == -1 { return None }
            VIRTUAL_KEY((r & 0xff) as u16)
        }
    })
}

pub fn keys(combo: &str) -> Result<()> {
    ready();
    for part in combo.split_whitespace() {
        let v = part.to_lowercase().split('+').map(|k| vk(k).ok_or_else(|| anyhow!("Unknown key \"{k}\""))).collect::<Result<Vec<_>>>()?;
        send(&v.iter().map(|k| key(*k, false)).chain(v.iter().rev().map(|k| key(*k, true))).collect::<Vec<_>>());
        sleep(Duration::from_millis(15));
    }
    Ok(())
}

pub fn type_text(text: &str) {
    ready();
    let mut v = vec![];
    for u in text.replace("\r\n", "\n").encode_utf16() {
        if u == 10 { v.push(key(VK_RETURN, false)); v.push(key(VK_RETURN, true)); continue }
        for up in [KEYBD_EVENT_FLAGS(0), KEYEVENTF_KEYUP] {
            v.push(INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: VIRTUAL_KEY(0), wScan: u, dwFlags: KEYEVENTF_UNICODE | up, time: 0, dwExtraInfo: 0 } } });
        }
    }
    for c in v.chunks(60) { send(c); sleep(Duration::from_millis(4)); }
}

fn speaker() -> Result<IMMDevice> {
    com();
    unsafe { let e: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?; Ok(e.GetDefaultAudioEndpoint(eRender, eMultimedia)?) }
}

pub fn volume(to: Option<i32>, by: i32) -> Result<i32> {
    unsafe {
        let v: IAudioEndpointVolume = speaker()?.Activate(CLSCTX_ALL, None)?;
        let now = (v.GetMasterVolumeLevelScalar()? * 100.0).round() as i32;
        let new = (to.unwrap_or(now) + by).clamp(0, 100);
        v.SetMasterVolumeLevelScalar(new as f32 / 100.0, std::ptr::null())?;
        if new > 0 { v.SetMute(false, std::ptr::null())?; }
        Ok(new)
    }
}

pub fn esc_down() -> bool {
    unsafe { GetAsyncKeyState(VK_ESCAPE.0 as i32) as u16 & 0x8000 != 0 }
}

// ---------- programs and secrets ----------

/// No console window for helper programs.
pub fn quiet(c: &mut std::process::Command) {
    use std::os::windows::process::CommandExt;
    c.creation_flags(CREATE_NO_WINDOW.0);
}

/// Make sure a helper can never outlive this app, even if the app crashes.
pub fn tie(child: &std::process::Child) {
    use std::os::windows::io::AsRawHandle;
    use windows::Win32::System::JobObjects::*;
    static JOB: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    unsafe {
        let job = *JOB.get_or_init(|| {
            let Ok(j) = CreateJobObjectW(None, None) else { return 0 };
            let mut i = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
            i.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            let _ = SetInformationJobObject(j, JobObjectExtendedLimitInformation, &i as *const _ as _, size_of_val(&i) as u32);
            j.0 as usize
        });
        if job != 0 { let _ = AssignProcessToJobObject(HANDLE(job as _), HANDLE(child.as_raw_handle())); }
    }
}

/// API keys live in Windows Credential Manager, never in a file.
pub fn secret(name: &str) -> Option<String> {
    use windows::Win32::Security::Credentials::*;
    unsafe {
        let mut c = std::ptr::null_mut();
        CredReadW(&HSTRING::from(format!("Hey Presto/{name}")), CRED_TYPE_GENERIC, None, &mut c).ok()?;
        let s = String::from_utf8(std::slice::from_raw_parts((*c).CredentialBlob, (*c).CredentialBlobSize as usize).to_vec()).ok();
        CredFree(c as _);
        s.filter(|s| !s.is_empty())
    }
}

pub fn set_secret(name: &str, value: &str) -> Result<()> {
    use windows::Win32::Security::Credentials::*;
    let mut n: Vec<u16> = format!("Hey Presto/{name}").encode_utf16().chain([0]).collect();
    let mut u: Vec<u16> = "Hey Presto\0".encode_utf16().collect();
    let mut b = value.as_bytes().to_vec();
    let c = CREDENTIALW { Type: CRED_TYPE_GENERIC, TargetName: PWSTR(n.as_mut_ptr()), UserName: PWSTR(u.as_mut_ptr()), CredentialBlob: b.as_mut_ptr(), CredentialBlobSize: b.len() as u32, Persist: CRED_PERSIST_LOCAL_MACHINE, ..Default::default() };
    unsafe { Ok(CredWriteW(&c, 0)?) }
}

pub fn clipboard() -> Option<String> {
    use windows::Win32::System::{DataExchange::*, Memory::*};
    unsafe {
        OpenClipboard(None).ok()?;
        let s = GetClipboardData(13).ok().and_then(|h| {
            let g = HGLOBAL(h.0);
            let p = GlobalLock(g) as *const u16;
            if p.is_null() { return None }
            let t = PCWSTR(p).to_string().ok();
            let _ = GlobalUnlock(g);
            t
        });
        let _ = CloseClipboard();
        s
    }
}

/// Opens a normal terminal so the user can sign in to an AI company's own app.
pub fn terminal(command: &str) -> Result<()> {
    std::process::Command::new("cmd").args(["/c", "start", "Sign in", "cmd", "/k", command]).spawn()?;
    Ok(())
}

pub fn data_dir() -> std::path::PathBuf {
    std::path::PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap_or_default()).join("Hey Presto")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stuck_window_is_left_alone() {
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || unsafe {
            let h = CreateWindowExW(Default::default(), w!("STATIC"), w!("stuck"), WS_POPUP, 0, 0, 9, 9, None, None, None, None).unwrap();
            tx.send(h.0 as isize).unwrap();
            // It's stuck for a second, then keeps up again.
            sleep(Duration::from_millis(1000));
            let mut m = MSG::default();
            while GetMessageW(&mut m, None, 0, 0).as_bool() { DispatchMessageW(&m); }
        });
        let h = HWND(rx.recv().unwrap() as _);
        let t = Instant::now();
        assert!(!answers(h));
        assert!(elements(h, RECT::default()).is_err());
        assert!(t.elapsed() < Duration::from_millis(700), "took {:?}", t.elapsed());
        assert!(until(5000, || answers(h)));
    }
}
