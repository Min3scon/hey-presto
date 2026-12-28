//! The two see-through windows on a Mac: the bar, and the pointer that shows where Presto is working.
use super::{Pt, mac::{ask_permission, corners, data_dir, room}};
use crate::ui::{Hit, Painted, icon, pointer};
use anyhow::{Result, anyhow};
use dispatch2::{DispatchQueue, DispatchTime};
use objc2::{AnyThread, MainThreadMarker, MainThreadOnly, define_class, msg_send, rc::Retained, runtime::AnyObject, sel};
use objc2_app_kit::*;
use objc2_core_foundation::{CFData, CFRetained, CGPoint};
use objc2_core_graphics::*;
use objc2_foundation::{NSData, NSPoint, NSRect, NSSize, NSString};
use objc2_quartz_core::{CALayer, CATransaction};
use std::{cell::{Cell, OnceCell, RefCell}, ffi::c_void, ptr::null_mut, sync::atomic::{AtomicBool, Ordering::Relaxed}, sync::Mutex, time::Duration};

pub struct Hooks {
    /// Given the scale and the height of the screen.
    pub paint: Box<dyn Fn(f32, f32) -> Painted>,
    pub click: Box<dyn Fn(Hit)>,
    /// Middle and top of the bar, kept between runs.
    pub place: Box<dyn Fn(Option<Pt>) -> Option<Pt>>,
}

struct State {
    hooks: Hooks,
    bar: Retained<NSPanel>,
    face: Retained<CALayer>,
    arrow: Retained<NSPanel>,
    hits: RefCell<Vec<([f32; 4], Hit)>>,
    at: Cell<[f64; 2]>,
    /// While the bar is dragged, where it is from the pointer.
    held: Cell<Option<[f64; 2]>>,
    /// What's been drawn on the screen.
    marks: RefCell<Vec<Retained<NSPanel>>>,
    /// The icon in the menu bar, and whether it's showing on or off.
    item: Retained<NSStatusItem>,
    lit: Cell<Option<bool>>,
    /// Counts the times the pointer moved, so only the last one hides it.
    moves: Cell<u64>,
}

thread_local!(static STATE: OnceCell<State> = const { OnceCell::new() });
static UP: AtomicBool = AtomicBool::new(false);
static WAITING: AtomicBool = AtomicBool::new(false);
/// Where the bar is, for the reader, which runs on another thread and may not ask the window.
static BAR: Mutex<[i32; 4]> = Mutex::new([0; 4]);

fn state(f: impl FnOnce(&State)) { STATE.with(|s| if let Some(s) = s.get() { f(s) }) }

/// Windows may only be touched on the main thread.
fn on_main(f: impl FnOnce(&State) + Send + 'static) { if UP.load(Relaxed) { DispatchQueue::main().exec_async(move || state(f)) } }

pub fn repaint() {
    // Several changes may be waiting; draw once for all of them.
    if UP.load(Relaxed) && !WAITING.swap(true, Relaxed) { on_main(|s| { WAITING.store(false, Relaxed); redraw(s) }) }
}

pub fn point(p: Pt) {
    on_main(move |s| {
        s.arrow.setFrameOrigin(frame(p[0] as f64 - 8.0, p[1] as f64 - 5.0, 40.0, 40.0).origin);
        s.arrow.orderFrontRegardless();
        let n = s.moves.get() + 1;
        s.moves.set(n);
        let _ = DispatchQueue::main().after(DispatchTime::try_from(Duration::from_millis(900)).unwrap(), move || state(|s| if s.moves.get() == n { s.arrow.orderOut(None) }));
    })
}

/// Picture dots for each unit of screen distance.
pub const SHARP: f32 = 2.0;
/// Leaves a picture on the screen that clicks go through, until `unmark`.
pub fn mark(pix: tiny_skia::Pixmap, at: Pt) {
    on_main(move |s| {
        let (p, face) = panel(s.bar.mtm(), &NSView::new(s.bar.mtm()));
        p.setIgnoresMouseEvents(true);
        p.setFrame_display(frame(at[0] as f64, at[1] as f64, pix.width() as f64 / SHARP as f64, pix.height() as f64 / SHARP as f64), false);
        show(&face, &pix);
        p.orderFrontRegardless();
        s.marks.borrow_mut().push(p);
    })
}
pub fn unmark() { on_main(|s| for p in s.marks.take() { p.orderOut(None) }) }

pub fn quit() {
    on_main(|s| {
        let app = NSApplication::sharedApplication(s.bar.mtm());
        app.stop(None);
        // Stopping only takes effect once another event arrives.
        if let Some(e) = NSEvent::otherEventWithType_location_modifierFlags_timestamp_windowNumber_context_subtype_data1_data2(NSEventType::ApplicationDefined, NSPoint::ZERO, NSEventModifierFlags(0), 0.0, 0, None, 0, 0, 0) { app.postEvent_atStart(&e, true) }
    })
}

pub fn bar_rect() -> [i32; 4] { *BAR.lock().unwrap() }

fn keep(bar: &NSPanel) {
    let z = bar.frame();
    // Flipping is the same sum both ways.
    *BAR.lock().unwrap() = corners(frame(z.origin.x, z.origin.y, z.size.width, z.size.height));
}

/// AppKit measures up from the bottom of the main screen; everything else here measures down from its top.
fn frame(x: f64, y: f64, w: f64, h: f64) -> NSRect {
    NSRect::new(NSPoint::new(x, CGDisplayBounds(CGMainDisplayID()).size.height - y - h), NSSize::new(w, h))
}

fn show(face: &CALayer, pix: &tiny_skia::Pixmap) {
    let (w, h) = (pix.width() as usize, pix.height() as usize);
    let data = CGDataProvider::with_cf_data(Some(&CFData::from_bytes(pix.data())));
    let rgb = CGColorSpace::with_name(Some(unsafe { kCGColorSpaceSRGB }));
    let img: Option<CFRetained<CGImage>> = unsafe { CGImage::new(w, h, 8, 32, w * 4, rgb.as_deref(), CGBitmapInfo(CGImageAlphaInfo::PremultipliedLast.0), data.as_deref(), std::ptr::null(), false, CGColorRenderingIntent::RenderingIntentDefault) };
    if let Some(i) = img { unsafe { face.setContents(Some(i.as_ref())) } }
}

fn redraw(s: &State) {
    let [x, y] = s.at.get();
    // The screen it's on without the menu bar and Dock, or the main one if that screen was unplugged.
    let r = room([x as i32, y as i32 + 10, x as i32, y as i32 + 10]).map(f64::from);
    let k = s.bar.backingScaleFactor();
    let p = (s.hooks.paint)(k as f32, ((r[3] - r[1]) * k) as f32);
    let (w, h) = (p.pix.width() as f64 / k, p.pix.height() as f64 / k);
    // Size and picture change together, without the Mac's usual fade.
    CATransaction::begin();
    CATransaction::setDisableActions(true);
    s.bar.setFrame_display(frame((x - w / 2.0).min(r[2] - w).max(r[0]), y.min(r[3] - h).max(r[1]), w, h), false);
    keep(&s.bar);
    show(&s.face, &p.pix);
    CATransaction::commit();
    s.hits.replace(p.hits);
    if s.lit.replace(Some(p.on)) != Some(p.on) {
        let img = icon(36, p.on).encode_png().ok().and_then(|d| NSImage::initWithData(NSImage::alloc(), &NSData::with_bytes(&d)));
        if let (Some(i), Some(b)) = (img, s.item.button(s.bar.mtm())) { i.setSize(NSSize::new(18.0, 18.0)); b.setImage(Some(&i)) }
        if let Some(m) = s.item.menu(s.bar.mtm()).and_then(|m| m.itemAtIndex(0)) { m.setTitle(&NSString::from_str(if p.on { "Turn Off" } else { "Turn On" })) }
    }
}

define_class!(
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[name = "PrestoBar"]
    struct Bar;

    impl Bar {
        #[unsafe(method(acceptsFirstMouse:))]
        fn first_mouse(&self, _: Option<&NSEvent>) -> bool { true }

        #[unsafe(method(mouseDown:))]
        fn down(&self, e: &NSEvent) {
            state(|s| {
                let (p, k) = (e.locationInWindow(), s.bar.backingScaleFactor());
                let (x, y) = ((p.x * k) as f32, ((self.bounds().size.height - p.y) * k) as f32);
                let hit = s.hits.borrow().iter().rev().find(|(r, _)| x >= r[0] && x < r[2] && y >= r[1] && y < r[3]).map(|h| h.1);
                match hit {
                    Some(h) => (s.hooks.click)(h),
                    None => {
                        let (z, c) = (s.bar.frame(), spot(e));
                        s.held.set(Some([z.origin.x + z.size.width / 2.0 - c.x, frame(0.0, z.origin.y, 0.0, z.size.height).origin.y - c.y]))
                    }
                }
            })
        }

        #[unsafe(method(mouseDragged:))]
        fn dragged(&self, e: &NSEvent) {
            state(|s| if let Some(held) = s.held.get() {
                let c = spot(e);
                s.at.set([c.x + held[0], c.y + held[1]]);
                let z = s.bar.frame().size;
                s.bar.setFrameOrigin(frame(s.at.get()[0] - z.width / 2.0, s.at.get()[1], z.width, z.height).origin);
                keep(&s.bar);
            })
        }

        #[unsafe(method(mouseUp:))]
        fn up(&self, _: &NSEvent) {
            state(|s| if s.held.take().is_some() { (s.hooks.place)(Some(s.at.get().map(|v| v.round() as i32))); })
        }

        #[unsafe(method(power:))]
        fn power(&self, _: Option<&AnyObject>) { state(|s| (s.hooks.click)(Hit::Power)) }

        #[unsafe(method(settings:))]
        fn settings(&self, _: Option<&AnyObject>) { state(|s| (s.hooks.click)(Hit::Settings)) }

        #[unsafe(method(leave:))]
        fn leave(&self, _: Option<&AnyObject>) { state(|s| (s.hooks.click)(Hit::Quit)) }

        /// Moved to a sharper or plainer screen.
        #[unsafe(method(viewDidChangeBackingProperties))]
        fn sharpness(&self) { repaint() }
    }
);

/// Where on the screens an event happened. The window it belongs to may have moved since.
fn spot(e: &NSEvent) -> CGPoint { CGEvent::location(e.CGEvent().as_deref()) }

fn home() -> [f64; 2] {
    let r = room([0; 4]);
    [(r[0] + r[2]) as f64 / 2.0, r[1] as f64 + 4.0]
}

fn panel(mtm: MainThreadMarker, view: &NSView) -> (Retained<NSPanel>, Retained<CALayer>) {
    let p = NSPanel::initWithContentRect_styleMask_backing_defer(NSPanel::alloc(mtm), frame(0.0, 0.0, 40.0, 40.0), NSWindowStyleMask::Borderless | NSWindowStyleMask::NonactivatingPanel, NSBackingStoreType::Buffered, false);
    p.setLevel(NSScreenSaverWindowLevel);
    p.setCollectionBehavior(NSWindowCollectionBehavior::CanJoinAllSpaces | NSWindowCollectionBehavior::FullScreenAuxiliary | NSWindowCollectionBehavior::Stationary | NSWindowCollectionBehavior::IgnoresCycle);
    p.setHidesOnDeactivate(false);
    p.setOpaque(false);
    p.setBackgroundColor(Some(&NSColor::clearColor()));
    p.setHasShadow(false);
    let face = CALayer::new();
    view.setLayer(Some(&face));
    view.setWantsLayer(true);
    p.setContentView(Some(view));
    (p, face)
}

/// Control + Option + Space switches listening on and off, whichever app is in front.
fn shortcut() {
    #[repr(C)]
    struct Pair(u32, u32);
    #[link(name = "Carbon", kind = "framework")]
    unsafe extern "C" {
        fn GetApplicationEventTarget() -> *mut c_void;
        fn InstallEventHandler(to: *mut c_void, f: extern "C" fn(*mut c_void, *mut c_void, *mut c_void) -> i32, n: usize, kinds: *const Pair, data: *mut c_void, out: *mut c_void) -> i32;
        fn RegisterEventHotKey(key: u32, with: u32, id: Pair, to: *mut c_void, options: u32, out: *mut *mut c_void) -> i32;
    }
    extern "C" fn pressed(_: *mut c_void, _: *mut c_void, _: *mut c_void) -> i32 { state(|s| (s.hooks.click)(Hit::Power)); 0 }
    let mut key = null_mut();
    unsafe {
        InstallEventHandler(GetApplicationEventTarget(), pressed, 1, &Pair(u32::from_be_bytes(*b"keyb"), 5), null_mut(), null_mut());
        RegisterEventHotKey(49, 0x1000 | 0x800, Pair(u32::from_be_bytes(*b"PRST"), 1), GetApplicationEventTarget(), 0, &mut key);
    }
}

/// Shows the bar and runs until the app is closed.
pub fn run(hooks: Hooks) -> Result<()> {
    let mtm = MainThreadMarker::new().ok_or_else(|| anyhow!("The bar has to start on the main thread"))?;
    let app = NSApplication::sharedApplication(mtm);
    app.setActivationPolicy(NSApplicationActivationPolicy::Accessory);
    let view: Retained<Bar> = unsafe { msg_send![Bar::alloc(mtm), initWithFrame: NSRect::ZERO] };
    let (bar, face) = panel(mtm, &view);
    let (arrow, tip) = panel(mtm, &NSView::new(mtm));
    arrow.setIgnoresMouseEvents(true);
    show(&tip, &pointer(2.0));
    let (item, menu) = (NSStatusBar::systemStatusBar().statusItemWithLength(NSSquareStatusItemLength), NSMenu::new(mtm));
    for (name, what) in [("Turn Off", sel!(power:)), ("Settings", sel!(settings:)), ("Quit Hey Presto", sel!(leave:))] {
        let i = NSMenuItem::new(mtm);
        i.setTitle(&NSString::from_str(name));
        unsafe { i.setTarget(Some(&view)); i.setAction(Some(what)) }
        menu.addItem(&i);
    }
    item.setMenu(Some(&menu));
    let at = (hooks.place)(None).map_or_else(home, |p| p.map(f64::from));
    STATE.with(|s| { let _ = s.set(State { hooks, bar, face, arrow, hits: RefCell::default(), at: Cell::new(at), held: Cell::new(None), item, lit: Cell::new(None), moves: Cell::new(0), marks: RefCell::default() }); });
    UP.store(true, Relaxed);
    state(|s| { redraw(s); s.bar.orderFrontRegardless() });
    shortcut();
    ask_permission();
    app.run();
    UP.store(false, Relaxed);
    Ok(())
}

/// False if Hey Presto is already running.
pub fn only_one() -> bool {
    let _ = std::fs::create_dir_all(data_dir());
    let Ok(f) = std::fs::File::create(data_dir().join("running")) else { return true };
    let mine = f.try_lock().is_ok();
    std::mem::forget(f); // the lock lasts until this app ends, however it ends
    mine
}
