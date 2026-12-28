//! Everything Hey Presto does on a Mac: see windows and controls, press them, type, draw.
//! Positions are points from the top left of the main screen, as the Accessibility and event systems use.
use super::{Element, Pt, Screen, Win};
use anyhow::{Result, anyhow, bail};
use objc2::rc::autoreleasepool;
use objc2_app_kit::{NSEvent, NSEventModifierFlags, NSEventType, NSPasteboard, NSPasteboardTypeString, NSRunningApplication, NSScreen, NSWorkspace, NSWorkspaceOpenConfiguration};
use objc2_application_services::{AXCopyMultipleAttributeOptions, AXError, AXIsProcessTrusted, AXIsProcessTrustedWithOptions, AXUIElement, AXValue, AXValueType, kAXTrustedCheckOptionPrompt};
use objc2_core_audio::{AudioObjectGetPropertyData, AudioObjectPropertyAddress, AudioObjectSetPropertyData};
use objc2_core_foundation::{CFArray, CFBoolean, CFData, CFDictionary, CFNumber, CFRetained, CFString, CFType, CFURL, CGPoint, CGRect, CGSize, ConcreteType};
use objc2_core_graphics::*;
use objc2_foundation::{MainThreadMarker, NSPoint, NSString, NSURL};
use std::{collections::VecDeque, path::{Path, PathBuf}, ptr::{NonNull, null}, sync::{Mutex, atomic::{AtomicBool, Ordering::Relaxed}}, thread::sleep, time::{Duration, Instant}};

pub const MOD: &str = "cmd";
type Rect = [i32; 4];
type Ax = CFRetained<AXUIElement>;

/// A control's live handle. Accessibility calls are messages to the other app, so any thread may send them.
#[derive(Clone)]
pub struct Handle(Ax);
unsafe impl Send for Handle {}
unsafe impl Sync for Handle {}

pub fn init() {
    // For every call this app makes: an app that has frozen must not freeze Presto too.
    unsafe { AXUIElement::new_system_wide().set_messaging_timeout(0.25) };
}

/// Windows only so far. After running short of memory, the first words took 0.7 s on an Apple test machine and 2.8 s on an Intel one.
pub fn keep<T>(f: impl FnOnce() -> T) -> T { f() }

// ---------- permission ----------

/// Shows the Mac's own questions, only for what hasn't been allowed yet.
pub(super) fn ask_permission() {
    unsafe { AXIsProcessTrustedWithOptions(Some(CFDictionary::from_slices(&[kAXTrustedCheckOptionPrompt], &[CFBoolean::new(true)]).as_opaque())) };
    if !CGPreflightScreenCaptureAccess() { CGRequestScreenCaptureAccess(); }
}

fn hands() -> Result<()> {
    if unsafe { AXIsProcessTrusted() } { return Ok(()) }
    bail!("Hey Presto isn't allowed to press or type yet. In System Settings, open Privacy & Security, then Accessibility, and switch on Hey Presto")
}

/// Clicks and typing can't report a problem, so open the page that fixes it instead.
fn may_act() -> bool {
    let ok = hands().is_ok();
    if !ok { let _ = open_url("x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility"); }
    ok
}

// ---------- accessibility ----------

fn app(pid: i32) -> Ax { unsafe { AXUIElement::new_application(pid) } }

fn ax<T: ConcreteType>(e: &AXUIElement, name: &str) -> Option<CFRetained<T>> {
    let mut v = null::<CFType>();
    let r = unsafe { e.copy_attribute_value(&CFString::from_str(name), NonNull::from(&mut v)) };
    let v = NonNull::new(v.cast_mut()).filter(|_| r == AXError::Success)?;
    unsafe { CFRetained::from_raw(v) }.downcast().ok()
}

fn set(e: &AXUIElement, name: &str, v: &CFType) -> bool {
    unsafe { e.set_attribute_value(&CFString::from_str(name), v) == AXError::Success }
}

fn act(e: &AXUIElement, name: &str) -> bool {
    // A press that opens a menu or a question doesn't return until that closes, so running out of time means it worked.
    matches!(unsafe { e.perform_action(&CFString::from_str(name)) }, AXError::Success | AXError::CannotComplete)
}

fn strings(s: &[&str]) -> CFRetained<CFArray<CFString>> {
    CFArray::from_retained_objects(&s.iter().map(|s| CFString::from_str(s)).collect::<Vec<_>>())
}

/// Very long lists are cut short: what's on screen comes well before this.
fn each(a: CFRetained<CFArray>) -> Vec<Ax> {
    let a: CFRetained<CFArray<CFType>> = unsafe { CFRetained::cast_unchecked(a) };
    a.iter().take(400).filter_map(|x| x.downcast().ok()).collect()
}

fn list_of(e: &AXUIElement, name: &str) -> Vec<Ax> { ax(e, name).map(each).unwrap_or_default() }

fn text(v: &CFType) -> String { v.downcast_ref::<CFString>().map(|s| s.to_string()).unwrap_or_default() }

fn yes(v: &CFType) -> bool {
    v.downcast_ref::<CFBoolean>().map(|b| b.as_bool()).or_else(|| Some(v.downcast_ref::<CFNumber>()?.as_i32()? == 1)).unwrap_or(false)
}

fn unpack<T: Default>(v: &CFType, kind: AXValueType) -> Option<T> {
    let mut t = T::default();
    unsafe { v.downcast_ref::<AXValue>()?.value(kind, NonNull::from(&mut t).cast()) }.then_some(t)
}

fn pack<T>(mut v: T, kind: AXValueType) -> CFRetained<AXValue> { unsafe { AXValue::new(kind, NonNull::from(&mut v).cast()).unwrap() } }

fn rect(pos: &CFType, size: &CFType) -> Rect {
    let (p, s): (CGPoint, CGSize) = (unpack(pos, AXValueType::CGPoint).unwrap_or_default(), unpack(size, AXValueType::CGSize).unwrap_or_default());
    corners(CGRect::new(p, s))
}

pub(super) fn corners(r: CGRect) -> Rect {
    [r.origin.x, r.origin.y, r.origin.x + r.size.width, r.origin.y + r.size.height].map(|v| v.round() as i32)
}

fn overlap(a: Rect, b: Rect) -> Rect { [a[0].max(b[0]), a[1].max(b[1]), a[2].min(b[2]), a[3].min(b[3])] }
fn empty(r: Rect) -> bool { r[2] <= r[0] || r[3] <= r[1] }

// ---------- windows ----------

struct W { id: i32, pid: i32, app: String, title: String, rect: Rect }

/// Real windows on screen, front to back.
fn list() -> Vec<W> {
    fn get<T: ConcreteType>(d: &CFDictionary<CFString, CFType>, k: &CFString) -> Option<CFRetained<T>> { d.get(k)?.downcast().ok() }
    let Some(all) = CGWindowListCopyWindowInfo(CGWindowListOption::OptionOnScreenOnly | CGWindowListOption::ExcludeDesktopElements, 0) else { return vec![] };
    let all: CFRetained<CFArray<CFDictionary<CFString, CFType>>> = unsafe { CFRetained::cast_unchecked(all) };
    let me = std::process::id() as i32;
    all.iter().filter_map(|d| unsafe {
        let n = |k| get::<CFNumber>(&d, k)?.as_i32();
        let mut r = CGRect::default();
        CGRectMakeWithDictionaryRepresentation(get::<CFDictionary>(&d, kCGWindowBounds).as_deref(), &mut r);
        let clear = get::<CFNumber>(&d, kCGWindowAlpha).and_then(|a| a.as_f64()) == Some(0.0);
        let pid = n(kCGWindowOwnerPID)?;
        // Layer 0 is ordinary windows. Browsers also put little hint strips there.
        if n(kCGWindowLayer)? != 0 || pid == me || clear || r.size.width < 100.0 || r.size.height < 50.0 { return None }
        let app = get::<CFString>(&d, kCGWindowOwnerName).map(|s| s.to_string()).unwrap_or_default();
        // Titles stay hidden until Screen Recording is allowed.
        let title = get::<CFString>(&d, kCGWindowName).map(|s| s.to_string()).filter(|s| !s.is_empty()).unwrap_or_else(|| app.clone());
        Some(W { id: n(kCGWindowNumber)?, pid, app, title, rect: corners(r) })
    }).collect()
}

fn front() -> Option<W> { list().into_iter().next() }

/// Every monitor.
pub fn screens() -> Vec<[i32; 4]> {
    let (mut ids, mut n) = ([0; 16], 0);
    unsafe { CGGetActiveDisplayList(16, ids.as_mut_ptr(), &mut n) };
    ids[..n as usize].iter().map(|i| corners(CGDisplayBounds(*i))).collect()
}

/// Such as "en_GB".
pub fn region() -> String {
    static IT: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    IT.get_or_init(|| std::process::Command::new("defaults").args(["read", "-g", "AppleLocale"]).output().ok().map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string()).filter(|s| !s.is_empty()).unwrap_or_else(|| "unknown".into())).clone()
}

/// The time in UTC, for the log.
pub fn clock() -> String {
    let s = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
    let d = s.as_secs() % 86400;
    format!("{:02}:{:02}:{:02}.{:03}", d / 3600, d / 60 % 60, d % 60, s.subsec_millis())
}

/// How long since the mouse or keyboard was last used.
pub fn idle() -> Duration {
    Duration::from_secs_f64(CGEventSource::seconds_since_last_event_type(CGEventSourceStateID::CombinedSessionState, CGEventType(u32::MAX)).max(0.0))
}

/// The front window's title, and whether it fills the whole screen like a game or a film.
pub fn in_front() -> (String, bool) {
    front().map(|w| { let d = display(w.rect).1; (w.title, w.rect == d) }).unwrap_or_default()
}

/// Frozen apps are dealt with by the time limit on every call.
pub fn answering() -> bool { true }

/// A Mac app always starts at the usual priority.
pub fn full_speed() {}

/// Lets everything else on the computer go before this thread.
pub fn give_way() {
    unsafe extern "C" { fn pthread_set_qos_class_self_np(class: u32, priority: i32) -> i32; }
    unsafe { pthread_set_qos_class_self_np(0x11, 0) }; // utility
}

/// The words anywhere on a screen, even inside pictures, and where they are. Uses the reader built into the Mac.
pub fn read_text(area: [i32; 4]) -> Vec<(String, [i32; 4])> {
    use objc2::AnyThread;
    use objc2_foundation::{NSArray, NSDictionary, NSRange};
    use objc2_vision::{VNImageRequestHandler, VNRecognizeTextRequest, VNRequest, VNRequestTextRecognitionLevel};
    if empty(area) { return vec![] }
    let go = || {
        let (aw, ah) = (area[2] - area[0], area[3] - area[1]);
        // Three dots for each point. With two, the quick reader made "longer" into "loThJer" on a screen that isn't Retina.
        let (w, h, px) = pixels(area, aw * 3)?;
        let (w, h, aw, ah) = (w as usize, h as usize, aw as f64, ah as f64);
        let (data, rgb) = (CGDataProvider::with_cf_data(Some(&CFData::from_bytes(&px))), CGColorSpace::new_device_rgb());
        let img = unsafe { CGImage::new(w, h, 8, 32, w * 4, rgb.as_deref(), CGBitmapInfo(CGImageAlphaInfo::PremultipliedFirst.0 | CGImageByteOrderInfo::Order32Little.0), data.as_deref(), null(), false, CGColorRenderingIntent::RenderingIntentDefault) }?;
        let ask = VNRecognizeTextRequest::new();
        ask.setRecognitionLevel(VNRequestTextRecognitionLevel::Fast);
        ask.setUsesLanguageCorrection(false);
        // Left alone it skips anything under a 32nd of the picture's height, which is most of the words on a screen.
        ask.setMinimumTextHeight(6.0 / ah as f32);
        unsafe { VNImageRequestHandler::initWithCGImage_options(VNImageRequestHandler::alloc(), &img, &NSDictionary::new()) }.performRequests_error(&NSArray::<VNRequest>::from_slice(&[&ask])).ok()?;
        let mut out = vec![];
        for line in ask.results()? {
            let Some(t) = line.topCandidates(1).firstObject() else { continue };
            let mut at = 0;
            for word in t.string().to_string().split(char::is_whitespace) {
                let n = word.encode_utf16().count();
                if n > 0 && let Ok(b) = unsafe { t.boundingBoxForRange_error(NSRange::new(at, n)) } {
                    // In parts of the picture, measured up from the bottom.
                    let b = unsafe { b.boundingBox() };
                    let top = CGPoint::new(area[0] as f64 + b.origin.x * aw, area[1] as f64 + (1.0 - b.origin.y - b.size.height) * ah);
                    out.push((word.to_string(), corners(CGRect::new(top, CGSize::new(b.size.width * aw, b.size.height * ah)))));
                }
                at += n + 1;
            }
        }
        Some(out)
    };
    // Presto's own bar shows what was just said, so its words would always match.
    let bar = super::mac_ui::bar_rect();
    autoreleasepool(|_| go()).unwrap_or_default().into_iter().filter(|(_, r)| empty(overlap(*r, bar))).collect()
}

pub fn windows() -> Vec<Win> {
    list().into_iter().enumerate().map(|(i, w)| Win { title: w.title, app: w.app, front: i == 0, rect: w.rect }).collect()
}

/// The same window as Accessibility knows it.
fn control(w: &W) -> Option<Ax> {
    let a = app(w.pid);
    let same = |x: &Ax| Some(rect(&*ax::<AXValue>(x, "AXPosition")?, &*ax::<AXValue>(x, "AXSize")?).iter().zip(w.rect).all(|(a, b)| (a - b).abs() < 3));
    list_of(&a, "AXWindows").into_iter().find(|x| same(x) == Some(true)).or_else(|| ax(&a, "AXFocusedWindow"))
}

fn until(ms: u64, mut f: impl FnMut() -> bool) -> bool {
    let end = Instant::now() + Duration::from_millis(ms);
    loop {
        if f() { return true }
        if Instant::now() > end { return false }
        sleep(Duration::from_millis(8));
    }
}

fn raise(w: &W) -> Result<()> {
    hands()?;
    if let Some(c) = control(w) { act(&c, "AXRaise"); }
    set(&app(w.pid), "AXFrontmost", CFBoolean::new(true));
    if until(600, || front().is_some_and(|f| f.id == w.id)) { Ok(()) } else { bail!("The Mac would not bring \"{}\" to the front", w.title) }
}

fn squash(s: &str) -> String {
    s.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

fn by_title(name: &str) -> Option<W> {
    let n = name.to_lowercase();
    let mut all = list();
    let i = all.iter().position(|w| w.title.to_lowercase() == n)
        // "Word" is Microsoft Word, and "Chrome" is Google Chrome.
        .or_else(|| { let n = squash(name); all.iter().position(|w| squash(&w.app) == n).or_else(|| all.iter().position(|w| n.len() > 2 && squash(&w.app).ends_with(&n))) })
        .or_else(|| all.iter().position(|w| super::has_words(&w.title, name)))?;
    Some(all.swap_remove(i))
}

pub fn focus(name: &str) -> Result<()> {
    match by_title(name) {
        Some(w) => raise(&w),
        // It may be minimised or on another desktop, which opening the app also brings back.
        None => open_app(name).map_err(|_| anyhow!("No window called \"{name}\"")),
    }
}

pub fn close_window(name: Option<&str>) -> Result<()> {
    hands()?;
    let w = match name { Some(n) => by_title(n), None => front() }.ok_or_else(|| anyhow!("Couldn't find that window"))?;
    // In front first, so that a "Save changes?" box comes up where the next step can reach it.
    let _ = raise(&w);
    let b = control(&w).and_then(|c| ax::<AXUIElement>(&c, "AXCloseButton"));
    if !b.is_some_and(|b| act(&b, "AXPress")) { bail!("\"{}\" can't be closed that way", w.title) }
    until(700, || front().is_none_or(|f| f.id != w.id));
    Ok(())
}

pub fn show(how: &str) -> Result<()> {
    hands()?;
    let c = front().and_then(|w| control(&w)).ok_or_else(|| anyhow!("No window is open"))?;
    if how == "minimise" { set(&c, "AXMinimized", CFBoolean::new(true)); return Ok(()) }
    let r = room(rect(&*ax::<AXValue>(&c, "AXPosition").ok_or_else(|| anyhow!("That window can't be moved"))?, CFBoolean::new(false)));
    set(&c, "AXPosition", &pack(CGPoint::new(r[0] as f64, r[1] as f64), AXValueType::CGPoint));
    set(&c, "AXSize", &pack(CGSize::new((r[2] - r[0]) as f64, (r[3] - r[1]) as f64), AXValueType::CGSize));
    Ok(())
}

/// The part of a window's screen that the menu bar and Dock leave free.
pub(super) fn room(at: Rect) -> Rect {
    // SAFETY: reading screen sizes is all this does. The main thread may be busy, or not running at all in the test commands.
    let mtm = unsafe { MainThreadMarker::new_unchecked() };
    let main = CGDisplayBounds(CGMainDisplayID());
    let want = display(at).1;
    autoreleasepool(|_| {
        // AppKit measures up from the bottom of the main screen.
        let flip = |r: CGRect| corners(CGRect::new(CGPoint::new(r.origin.x, main.size.height - r.origin.y - r.size.height), r.size));
        NSScreen::screens(mtm).iter().find(|s| flip(s.frame()) == want).map(|s| flip(s.visibleFrame())).unwrap_or(want)
    })
}

// ---------- apps ----------

struct App { name: String, path: String }
static APPS: Mutex<Vec<App>> = Mutex::new(vec![]);

/// Every app in the usual places, and one folder down, which is where Utilities and some big suites live.
pub fn load_apps() {
    let mut v = vec![App { name: "Finder".into(), path: "/System/Library/CoreServices/Finder.app".into() }];
    fn add(dir: &Path, deeper: bool, v: &mut Vec<App>) {
        for f in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let p = f.path();
            if p.extension().is_some_and(|e| e == "app") {
                let name = p.file_stem().unwrap_or_default().to_string_lossy().into_owned();
                if !name.to_lowercase().contains("uninstall") { v.push(App { name, path: p.to_string_lossy().into_owned() }) }
            } else if deeper && p.is_dir() { add(&p, false, v) }
        }
    }
    // Safari's real home; /Applications only pretends to hold it.
    for d in ["/Applications", "/System/Applications", "/System/Cryptexes/App/System/Applications"] { add(Path::new(d), true, &mut v) }
    add(&home().join("Applications"), true, &mut v);
    *APPS.lock().unwrap() = v;
    list().iter().for_each(wake);
}

pub fn app_names() -> Vec<String> {
    APPS.lock().unwrap().iter().map(|a| a.name.clone()).collect()
}

/// Bring an app to the front, starting it if it isn't running. Returns once its window is ready.
pub fn open_app(name: &str) -> Result<()> {
    let (label, path) = {
        let apps = APPS.lock().unwrap();
        let i = super::best_match(name, &apps.iter().map(|a| a.name.as_str()).collect::<Vec<_>>()).ok_or_else(|| anyhow!("{name} isn't installed on this Mac"))?;
        (apps[i].name.clone(), apps[i].path.clone())
    };
    let file = path.rsplit('/').next().unwrap_or("");
    let ours = |w: &W| autoreleasepool(|_| NSRunningApplication::runningApplicationWithProcessIdentifier(w.pid).and_then(|a| a.bundleURL()?.lastPathComponent()).is_some_and(|n| n.to_string() == file));
    autoreleasepool(|_| NSWorkspace::sharedWorkspace().openApplicationAtURL_configuration_completionHandler(&NSURL::fileURLWithPath(&NSString::from_str(&path)), &NSWorkspaceOpenConfiguration::configuration(), None));
    let mut found = None;
    until(10_000, || { found = list().into_iter().find(ours); found.is_some() });
    let w = found.ok_or_else(|| anyhow!("{label} didn't open a window"))?;
    wake(&w);
    if !until(500, || front().is_some_and(|f| ours(&f))) { raise(&w)? }
    // Answering a question means it has finished starting and will take clicks and keys.
    if hands().is_ok() { until(2000, || ax::<AXUIElement>(&app(w.pid), "AXFocusedWindow").is_some()); }
    Ok(())
}

pub fn open_url(url: &str) -> Result<()> {
    let ok = autoreleasepool(|_| NSURL::URLWithString(&NSString::from_str(url)).is_some_and(|u| NSWorkspace::sharedWorkspace().openURL(&u)));
    if ok { Ok(()) } else { bail!("Couldn't open the browser") }
}

/// A clean page to draw on. A Mac has no Paint, so this is the same thing on the web.
pub fn blank_page() -> Result<()> { open_url("https://jspaint.app") }

// ---------- seeing ----------

/// The screen that holds the middle of `r`, or the main one.
fn display(r: Rect) -> (CGDirectDisplayID, Rect) {
    let (mut ids, mut n) = ([0; 16], 0);
    unsafe { CGGetActiveDisplayList(16, ids.as_mut_ptr(), &mut n) };
    let c = [(r[0] + r[2]) / 2, (r[1] + r[3]) / 2];
    ids[..n as usize].iter().map(|i| (*i, corners(CGDisplayBounds(*i))))
        .find(|(_, d)| d[0] <= c[0] && c[0] < d[2] && d[1] <= c[1] && c[1] < d[3])
        .unwrap_or_else(|| (CGMainDisplayID(), corners(CGDisplayBounds(CGMainDisplayID()))))
}

/// A web page's visible controls in one answer. Walking a big page one box at a time takes far too long.
fn page(e: &AXUIElement) -> Option<Vec<Ax>> {
    let keys = strings(&["AXControlSearchKey", "AXLinkSearchKey", "AXTextFieldSearchKey"]);
    let names = ["AXSearchKey", "AXDirection", "AXResultsLimit", "AXVisibleOnly", "AXImmediateDescendantsOnly"].map(CFString::from_static_str);
    let (next, most) = (CFString::from_static_str("AXDirectionNext"), CFNumber::new_i32(200));
    let ask = CFDictionary::<CFString, CFType>::from_slices(&names.each_ref().map(|n| &**n), &[keys.as_opaque(), &next, &most, CFBoolean::new(true), CFBoolean::new(false)]);
    let mut v = null::<CFType>();
    unsafe { e.copy_parameterized_attribute_value(&CFString::from_static_str("AXUIElementsForSearchPredicate"), ask.as_opaque(), NonNull::from(&mut v)) };
    let v = unsafe { CFRetained::from_raw(NonNull::new(v.cast_mut())?) }.downcast().ok().map(each)?;
    (!v.is_empty()).then_some(v)
}

const BROWSERS: [&str; 7] = ["Safari", "Firefox", "Chrome", "Edge", "Brave", "Opera", "Vivaldi"];

/// Chrome, and apps built from it, only describe what's inside them once asked to. It takes Chrome two seconds, and asking again starts that over.
fn wake(w: &W) {
    static AWAKE: Mutex<Vec<i32>> = Mutex::new(vec![]);
    let mut awake = AWAKE.lock().unwrap();
    if awake.contains(&w.pid) || hands().is_err() { return }
    awake.push(w.pid);
    let chrome = BROWSERS[2..].iter().any(|n| w.app.contains(n));
    // They act on this even when they answer with an error.
    set(&app(w.pid), if chrome { "AXEnhancedUserInterface" } else { "AXManualAccessibility" }, CFBoolean::new(true));
}

/// Several facts about a control in one question.
fn many(e: &AXUIElement, want: &CFArray<CFString>) -> Option<Vec<CFRetained<CFType>>> {
    let mut v = null::<CFArray>();
    unsafe { e.copy_multiple_attribute_values(want.as_opaque(), AXCopyMultipleAttributeOptions(0), NonNull::from(&mut v)) };
    Some(unsafe { CFRetained::cast_unchecked::<CFArray<CFType>>(CFRetained::from_raw(NonNull::new(v.cast_mut())?)) }.to_vec())
}

/// The controls in a window, nearest the top first. Stops at 200 or a quarter of a second, whichever is sooner.
fn scan(w: &W) -> Vec<Element> {
    let end = Instant::now() + Duration::from_millis(250);
    let want = strings(&["AXRole", "AXSubrole", "AXTitle", "AXDescription", "AXValue", "AXPosition", "AXSize", "AXSelected", "AXChildren"]);
    let a = app(w.pid);
    wake(w);
    let mut out: Vec<Element> = vec![];
    // Each with the area it can be seen through, whether it is in a web page or a tab bar, and the control still waiting for a name.
    let mut todo: VecDeque<(Ax, Rect, bool, bool, Option<usize>)> = VecDeque::new();
    if let Some(c) = control(w) { todo.push_back((c, w.rect, false, false, None)) }
    if let Some(c) = ax(&a, "AXMenuBar") { todo.push_back((c, display(w.rect).1, false, false, None)) }
    while let Some((e, clip, web, tabs, owner)) = todo.pop_front() {
        if out.len() >= 200 || Instant::now() > end { break }
        let Some(v) = many(&e, &want) else { continue };
        let (role, sub) = (text(&v[0]), text(&v[1]));
        let (role, sub, r, on) = (role.as_str(), sub.as_str(), rect(&v[5], &v[6]), yes(&v[7]));
        let kind = match role {
            "AXButton" | "AXMenuButton" | "AXDisclosureTriangle" => "button",
            "AXTextField" => "edit",
            "AXTextArea" if web => "edit",
            "AXTextArea" | "AXWebArea" => "document",
            "AXLink" => "link",
            "AXRadioButton" => if tabs || sub == "AXTabButton" { "tab" } else { "radio" },
            "AXRow" => "item",
            "AXMenuBarItem" | "AXMenuItem" => "menu",
            "AXCheckBox" => "checkbox",
            "AXComboBox" | "AXPopUpButton" => "combo",
            "AXSlider" => "slider",
            _ => "",
        };
        let value = if sub == "AXSecureTextField" { String::new() } else { text(&v[4]) };
        let mut name = [text(&v[2]), text(&v[3])].into_iter().find(|s| !s.trim().is_empty()).unwrap_or_default();
        let says = if name.is_empty() { &value } else { &name };
        // Rows and many links have no name of their own, only words inside them.
        if let Some(o) = owner.and_then(|o| out.get_mut(o)).filter(|o| o.name.is_empty() && kind != "button") { o.name = says.trim().into() }
        if kind == "combo" { name = says.clone() }
        let named = !name.trim().is_empty();
        let mut mine = owner;
        if !kind.is_empty() && (kind == "tab" || !empty(overlap(r, clip))) {
            if !named { mine = Some(out.len()) }
            let value = if matches!(kind, "edit" | "combo") { value } else { String::new() };
            out.push(Element { id: String::new(), kind, name, value, selected: kind == "tab" && (on || yes(&v[4])), rect: r, handle: Handle(e.clone()) });
        }
        let whole = match kind { "" | "document" | "item" => false, "menu" => !on, "edit" => true, _ => named };
        if whole { continue }
        let kids = match role {
            "AXWebArea" => page(&e),
            "AXTable" | "AXOutline" => Some(list_of(&e, "AXVisibleRows")).filter(|v| !v.is_empty()),
            _ => None,
        }.unwrap_or_else(|| v[8].clone().downcast().map(each).unwrap_or_default());
        let clip = if matches!(role, "AXScrollArea" | "AXWebArea") { overlap(clip, r) } else { clip };
        todo.extend(kids.into_iter().map(|k| (k, clip, web || role == "AXWebArea", role == "AXTabGroup", mine)));
    }
    out.retain(|e| !e.name.is_empty() || matches!(e.kind, "edit" | "document"));
    out
}

/// The address of a web page, and whether it's still loading.
pub fn address(h: &Handle) -> Option<(String, bool)> {
    let u = ax::<CFURL>(&h.0, "AXURL")?;
    Some((u.string().to_string(), !ax::<CFBoolean>(&h.0, "AXLoaded").is_none_or(|b| b.as_bool())))
}

pub fn look() -> Screen {
    let f = front();
    let mut elements = f.as_ref().map(scan).unwrap_or_default();
    // Safari starts describing its page when first asked, so ask once more.
    if let Some(w) = f.as_ref().filter(|w| w.app == "Safari") {
        if !elements.iter().any(|e| e.kind == "document") { sleep(Duration::from_millis(100)); elements = scan(w) }
    }
    Screen { area: display(f.map_or([0; 4], |w| w.rect)).1, windows: windows(), elements }
}

/// The controls in the top window on every other monitor.
pub fn beside(area: [i32; 4]) -> Vec<Element> {
    let all = list();
    screens().into_iter().filter(|s| *s != area).filter_map(|s| all.iter().find(|w| display(w.rect).1 == s).map(scan)).flatten().collect()
}

/// The screen holding the front window, as BGRA pixels scaled to `w` wide.
pub fn pixels(area: [i32; 4], w: i32) -> Option<(i32, i32, Vec<u8>)> {
    // Without permission the Mac hands over a picture of the empty desktop, which would only mislead the AI.
    if !CGPreflightScreenCaptureAccess() { return None }
    let h = (area[3] - area[1]) * w / (area[2] - area[0]);
    let (id, d) = display(area);
    // shortcut: the old one-call capture. Move to ScreenCaptureKit if a future macOS removes it.
    #[allow(deprecated)]
    let shot = CGDisplayCreateImage(id)?;
    let mut px = vec![0u8; (w * h * 4) as usize];
    let rgb = CGColorSpace::new_device_rgb();
    let c = unsafe { CGBitmapContextCreate(px.as_mut_ptr().cast(), w as usize, h as usize, 8, w as usize * 4, rgb.as_deref(), CGImageAlphaInfo::PremultipliedFirst.0 | CGImageByteOrderInfo::Order32Little.0) }?;
    CGContext::set_interpolation_quality(Some(&c), CGInterpolationQuality::High);
    // The whole screen, placed so that the wanted part fills the picture. This measures up from the bottom.
    let k = w as f64 / (area[2] - area[0]) as f64;
    let at = CGPoint::new((d[0] - area[0]) as f64 * k, h as f64 - (d[3] - area[1]) as f64 * k);
    CGContext::draw_image(Some(&c), CGRect::new(at, CGSize::new((d[2] - d[0]) as f64 * k, (d[3] - d[1]) as f64 * k)), Some(&shot));
    drop(c);
    Some((w, h, px))
}

/// Where a drawing should go: the blank picture in a browser, else the middle of the window.
pub fn canvas() -> Option<[i32; 4]> {
    let w = front()?;
    let all = scan(&w);
    let r = match all.iter().find(|e| e.kind == "document") {
        // jspaint puts "untitled - Paint" in the title once it has started. Until then the white may be the tab before it.
        Some(page) if w.title.contains(" - Paint") => {
            let r = blank(overlap(page.rect, w.rect))?;
            sleep(Duration::from_millis(300)); // it shows a little before it's ready
            FRESH.store(true, Relaxed);
            r
        }
        // Still loading, so the caller tries again.
        _ if BROWSERS.iter().any(|b| w.app.contains(b)) => return None,
        _ => {
            let (ww, wh) = (w.rect[2] - w.rect[0], w.rect[3] - w.rect[1]);
            [w.rect[0] + ww / 5, w.rect[1] + wh / 4, w.rect[2] - ww / 5, w.rect[3] - wh / 8]
        }
    };
    Some(overlap(overlap(r, w.rect), display(w.rect).1)).filter(|r| !empty(*r))
}

/// Set when a picture is found, until something is drawn on it.
static FRESH: AtomicBool = AtomicBool::new(false);

/// The white picture in jspaint, found by its colour because browsers don't describe it. None while the page loads.
/// shortcut: looks where jspaint puts it. Other drawing sites need their own spot.
fn blank(page: Rect) -> Option<Rect> {
    let d = display(page).1;
    let (w, h, px) = pixels(d, d[2] - d[0])?;
    let run = |x: i32, y: i32, dx: i32, dy: i32| (0..).find(|n| {
        let (x, y) = (x + dx * n - d[0], y + dy * n - d[1]);
        x < 0 || y < 0 || x >= w || y >= h || px[((y * w + x) * 4) as usize..][..3].iter().any(|c| *c < 250)
    }).unwrap();
    let at = [page[0] + 80, page[1] + 80];
    let (left, top) = (at[0] - run(at[0], at[1], -1, 0), at[1] - run(at[0], at[1], 0, -1));
    // Along its edges, where an earlier drawing isn't in the way.
    let r = overlap(page, [left, top, left + run(left + 3, top + 3, 1, 0), top + run(left + 3, top + 3, 0, 1)]);
    // jspaint has its tools on the left and its menu above. White right up to the edge is a page still loading.
    (left > page[0] + 20 && top > page[1] + 20 && r[2] - r[0] > 100 && r[3] - r[1] > 100).then_some(r)
}

// ---------- doing ----------

#[link(name = "Carbon", kind = "framework")]
unsafe extern "C" { fn IsSecureEventInputEnabled() -> u8; }

/// The name of the box that typing goes into.
pub fn focused_name() -> String {
    let Some(e) = front().and_then(|w| ax::<AXUIElement>(&app(w.pid), "AXFocusedUIElement")) else { return String::new() };
    ["AXTitle", "AXDescription", "AXPlaceholderValue"].iter().filter_map(|a| ax::<CFString>(&e, a)).map(|s| s.to_string()).collect::<Vec<_>>().join(" ")
}

pub fn password_focused() -> bool {
    match front().and_then(|w| ax::<AXUIElement>(&app(w.pid), "AXFocusedUIElement")) {
        Some(e) => ax::<CFString>(&e, "AXSubrole").is_some_and(|s| s.to_string() == "AXSecureTextField"),
        None => unsafe { IsSecureEventInputEnabled() != 0 },
    }
}

/// Press a control through the Mac itself, so the user's mouse stays where it is. False if it can't be pressed that way.
pub fn press(e: &Handle) -> bool {
    act(&e.0, "AXPress") || (ax::<CFString>(&e.0, "AXRole").is_some_and(|r| r.to_string() == "AXRow") && set(&e.0, "AXSelected", CFBoolean::new(true)))
}

/// Where a control is now, if it's still there.
pub fn place_of(e: &Handle) -> Option<[i32; 4]> { Some(rect(&*ax::<AXValue>(&e.0, "AXPosition")?, &*ax::<AXValue>(&e.0, "AXSize")?)).filter(|r| !empty(*r)) }

/// A stand-in for tests.
#[cfg(test)]
pub fn nothing() -> Handle { Handle(unsafe { AXUIElement::new_system_wide() }) }

pub fn focus_element(e: &Handle) -> bool {
    set(&e.0, "AXFocused", CFBoolean::new(true))
}

pub fn close_tab(e: &Handle) -> Result<()> {
    hands()?;
    let close = |b: &Ax| ["AXTitle", "AXDescription"].iter().any(|n| ax::<CFString>(b, n).is_some_and(|s| s.to_string().to_lowercase().contains("close")));
    if let Some(b) = list_of(&e.0, "AXChildren").into_iter().find(close) {
        // Safari answers with an error because the tab it was asked about has gone.
        if act(&b, "AXPress") || until(300, || ax::<CFString>(&e.0, "AXRole").is_none()) { return Ok(()) }
    }
    // Only once it's the one showing, or the shortcut would close another.
    let showing = || many(&e.0, &strings(&["AXValue", "AXSelected"])).is_some_and(|v| v.iter().any(|v| yes(v)));
    if !press(e) || !until(600, showing) { bail!("Couldn't reach that tab") }
    keys("cmd+w")
}

/// Events that carry only what Presto sets, not the keys the user happens to be holding.
fn source() -> Option<CFRetained<CGEventSource>> { CGEventSource::new(CGEventSourceStateID::Private) }

fn post(e: Option<CFRetained<CGEvent>>) { CGEvent::post(CGEventTapLocation::HIDEventTap, e.as_deref()) }

fn mouse(what: CGEventType, at: Pt, count: i64) {
    let b = if what == CGEventType::RightMouseDown || what == CGEventType::RightMouseUp { CGMouseButton::Right } else { CGMouseButton::Left };
    let e = CGEvent::new_mouse_event(source().as_deref(), what, CGPoint::new(at[0] as f64, at[1] as f64), b);
    CGEvent::set_integer_value_field(e.as_deref(), CGEventField::MouseEventClickState, count);
    post(e)
}

pub fn cursor() -> Pt {
    let p = CGEvent::location(CGEvent::new(None).as_deref());
    [p.x as i32, p.y as i32]
}

pub fn click(at: Pt, count: u8, right: bool) {
    if !may_act() { return }
    let home = cursor();
    let (down, up) = if right { (CGEventType::RightMouseDown, CGEventType::RightMouseUp) } else { (CGEventType::LeftMouseDown, CGEventType::LeftMouseUp) };
    mouse(CGEventType::MouseMoved, at, 0);
    for n in 1..=count as i64 { mouse(down, at, n); mouse(up, at, n) }
    sleep(Duration::from_millis(35)); // apps read the pointer position while handling the click
    mouse(CGEventType::MouseMoved, home, 0);
}

/// One quick press, leaving the pointer there for the next. `to` puts it back.
pub fn tap(at: Pt) {
    if !may_act() { return }
    mouse(CGEventType::MouseMoved, at, 0);
    mouse(CGEventType::LeftMouseDown, at, 1);
    mouse(CGEventType::LeftMouseUp, at, 1);
}

pub fn to(p: Pt) { if may_act() { mouse(CGEventType::MouseMoved, p, 0) } }

pub fn scroll(by: i32) {
    let Some(w) = front().filter(|_| may_act()) else { return };
    let home = cursor();
    mouse(CGEventType::MouseMoved, [(w.rect[0] + w.rect[2]) / 2, (w.rect[1] + w.rect[3]) / 2], 0);
    post(CGEvent::new_scroll_wheel_event2(source().as_deref(), CGScrollEventUnit::Line, 1, by * 3, 0, 0)); // one notch of a wheel is three lines
    sleep(Duration::from_millis(35));
    mouse(CGEventType::MouseMoved, home, 0);
}

/// shortcut: drawings on a Mac are black. Find jspaint's row of colours when they should be coloured.
pub fn toolbox(_: [i32; 4]) -> Option<[i32; 4]> { None }

/// Press and move through every point in one go.
pub fn stroke(points: &[Pt], mut each: impl FnMut(Pt) -> bool) -> Result<()> {
    hands()?;
    if points.is_empty() { return Ok(()) }
    let home = cursor();
    let gap = Duration::from_micros(2500);
    mouse(CGEventType::MouseMoved, points[0], 0);
    sleep(gap);
    mouse(CGEventType::LeftMouseDown, points[0], 1);
    // A page that has only just opened is busy for a moment after the first press, and misses the pen moving.
    if FRESH.swap(false, Relaxed) { sleep(Duration::from_millis(300)) }
    let mut go_on = true;
    let mut last = points[0];
    for p in points {
        // Move in short steps so apps draw a solid line, not a few dots.
        let n = (p[0] - last[0]).abs().max((p[1] - last[1]).abs()) / 24 + 1;
        for i in 1..=n {
            let q = [last[0] + (p[0] - last[0]) * i / n, last[1] + (p[1] - last[1]) * i / n];
            mouse(CGEventType::LeftMouseDragged, q, 1);
            go_on = each(q);
            sleep(gap);
        }
        last = *p;
        if !go_on { break }
        // A browser only looks where the pointer is each time it draws the page, so rest on every point or it gets cut off.
        sleep(Duration::from_millis(20));
    }
    mouse(CGEventType::LeftMouseUp, last, 1);
    sleep(gap);
    mouse(CGEventType::MouseMoved, home, 0);
    if go_on { Ok(()) } else { bail!("Stopped") }
}

/// Where each character sits is its key code.
/// shortcut: US and UK key positions. Ask the keyboard layout itself if someone uses a French or German Mac.
const CODES: &str = "asdfhgzxcv§bqweryt123465=97-80]ou[ip\nlj'k;\\,/nm.\t `";
const FKEYS: [u16; 12] = [122, 120, 99, 118, 96, 97, 98, 100, 101, 109, 103, 111];

/// A key's code, and what holding it down adds to the keys after it.
fn code(name: &str) -> Option<(u16, CGEventFlags)> {
    Some((match name {
        "cmd" | "win" | "super" | "meta" => return Some((55, CGEventFlags::MaskCommand)),
        "shift" => return Some((56, CGEventFlags::MaskShift)),
        "alt" | "option" => return Some((58, CGEventFlags::MaskAlternate)),
        "ctrl" | "control" => return Some((59, CGEventFlags::MaskControl)),
        "enter" | "return" => 36, "esc" | "escape" => 53, "tab" => 48, "space" => 49, "backspace" => 51, "delete" | "del" => 117,
        "home" => 115, "end" => 119, "pageup" => 116, "pagedown" => 121, "up" => 126, "down" => 125, "left" => 123, "right" => 124,
        "plus" => 24, "minus" => 27,
        _ => {
            if let Some(n) = name.strip_prefix('f').and_then(|n| n.parse::<usize>().ok()) { *FKEYS.get(n.checked_sub(1)?)? } else {
                let mut c = name.chars();
                let (Some(ch), None) = (c.next(), c.next()) else { return None };
                CODES.chars().position(|k| k == ch)? as u16
            }
        }
    }, CGEventFlags(0)))
}

fn key(code: u16, down: bool, held: CGEventFlags) {
    let e = CGEvent::new_keyboard_event(source().as_deref(), code, down);
    // Arrows and the like arrive with flags of their own that apps look for.
    CGEvent::set_flags(e.as_deref(), CGEvent::flags(e.as_deref()) | held);
    post(e)
}

/// Play, next and the rest aren't keys to a Mac but messages from the keyboard's top row.
fn media(k: isize) {
    for state in [0xa, 0xb] {
        let e = NSEvent::otherEventWithType_location_modifierFlags_timestamp_windowNumber_context_subtype_data1_data2(NSEventType::SystemDefined, NSPoint::ZERO, NSEventModifierFlags((state as usize) << 8), 0.0, 0, None, 8, k << 16 | state << 8, -1);
        if let Some(e) = e.and_then(|e| e.CGEvent()) { CGEvent::post(CGEventTapLocation::HIDEventTap, Some(&e)) }
    }
}

pub fn keys(combo: &str) -> Result<()> {
    hands()?;
    for part in combo.split_whitespace() {
        let part = part.to_lowercase();
        if let Some(k) = match part.as_str() { "playpause" => Some(16), "nexttrack" => Some(17), "previoustrack" => Some(18), "mute" => Some(7), _ => None } {
            autoreleasepool(|_| media(k));
            continue;
        }
        let v = part.split('+').map(|k| code(k).ok_or_else(|| anyhow!("Unknown key \"{k}\""))).collect::<Result<Vec<_>>>()?;
        let mut held = CGEventFlags(0);
        for (k, f) in &v { held |= *f; key(*k, true, held) }
        for (k, f) in v.iter().rev() { held &= !*f; key(*k, false, held) }
        sleep(Duration::from_millis(15));
    }
    Ok(())
}

pub fn type_text(text: &str) {
    if !may_act() { return }
    for (i, line) in text.replace("\r\n", "\n").split('\n').enumerate() {
        if i > 0 { for down in [true, false] { key(36, down, CGEventFlags(0)) } }
        // One key press can carry 20 units of text, and a character may take two.
        for c in line.chars().collect::<Vec<_>>().chunks(10) {
            let u: Vec<u16> = c.iter().collect::<String>().encode_utf16().collect();
            for down in [true, false] {
                let e = CGEvent::new_keyboard_event(source().as_deref(), 0, down);
                unsafe { CGEvent::keyboard_set_unicode_string(e.as_deref(), u.len() as _, u.as_ptr()) };
                post(e)
            }
            sleep(Duration::from_millis(4));
        }
    }
}

/// Reads one of the sound system's settings, or changes it to `new`.
fn sound<T: Copy + Default>(id: u32, what: &[u8; 4], scope: &[u8; 4], new: Option<T>) -> Option<T> {
    let mut a = AudioObjectPropertyAddress { mSelector: u32::from_be_bytes(*what), mScope: u32::from_be_bytes(*scope), mElement: 0 };
    let (mut v, mut n) = (new.unwrap_or_default(), size_of::<T>() as u32);
    let (at, p) = (NonNull::from(&mut a), NonNull::from(&mut v).cast());
    let r = unsafe { if new.is_some() { AudioObjectSetPropertyData(id, at, 0, null(), n, p) } else { AudioObjectGetPropertyData(id, at, 0, null(), NonNull::from(&mut n), p) } };
    (r == 0).then_some(v)
}

fn speaker() -> Option<u32> { sound(1, b"dOut", b"glob", None) }

pub fn volume(to: Option<i32>, by: i32) -> Result<i32> {
    let fixed = || anyhow!("The volume of these speakers can't be changed from the Mac");
    let id = speaker().ok_or_else(|| anyhow!("No speakers found"))?;
    let now = (sound::<f32>(id, b"vmvc", b"outp", None).ok_or_else(fixed)? * 100.0).round() as i32;
    let new = (to.unwrap_or(now) + by).clamp(0, 100);
    sound(id, b"vmvc", b"outp", Some(new as f32 / 100.0)).ok_or_else(fixed)?;
    if new > 0 { sound(id, b"mute", b"outp", Some(0u32)); }
    Ok(new)
}

pub fn esc_down() -> bool {
    CGEventSource::key_state(CGEventSourceStateID::CombinedSessionState, 53)
}

// ---------- programs and secrets ----------

/// An app opened from the Finder isn't told about these folders, and some AI companies' apps need Node from there.
pub fn quiet(c: &mut std::process::Command) {
    c.env("PATH", format!("/opt/homebrew/bin:/usr/local/bin:{}", std::env::var("PATH").unwrap_or_default()));
}

/// Nothing to do: if this app dies its end of a helper's input closes, and the helper stops when it sees that.
pub fn tie(_: &std::process::Child) {}

/// API keys live in the Keychain, never in a file.
pub fn secret(name: &str) -> Option<String> {
    let b = security_framework::passwords::get_generic_password("Hey Presto", name).ok()?;
    String::from_utf8(b).ok().filter(|s| !s.is_empty())
}

pub fn set_secret(name: &str, value: &str) -> Result<()> {
    Ok(security_framework::passwords::set_generic_password("Hey Presto", name, value.as_bytes())?)
}

pub fn clipboard() -> Option<String> {
    autoreleasepool(|_| Some(NSPasteboard::generalPasteboard().stringForType(unsafe { NSPasteboardTypeString })?.to_string()))
}

/// Opens a normal terminal so the user can sign in to an AI company's own app.
pub fn terminal(command: &str) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    // Opening a file needs no permission; telling Terminal what to type would.
    let f = data_dir().join("Sign in.command");
    std::fs::create_dir_all(data_dir())?;
    std::fs::write(&f, format!("#!/bin/zsh -li\n{command}\n"))?;
    std::fs::set_permissions(&f, std::fs::Permissions::from_mode(0o700))?;
    if !std::process::Command::new("/usr/bin/open").args(["-a", "Terminal"]).arg(&f).status()?.success() { bail!("Couldn't open Terminal") }
    Ok(())
}

fn home() -> PathBuf { PathBuf::from(std::env::var_os("HOME").unwrap_or_default()) }

pub fn data_dir() -> PathBuf { home().join("Library/Application Support/Hey Presto") }

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_have_the_right_codes() {
        for (k, n) in [("a", 0), ("w", 13), ("t", 17), ("=", 24), ("l", 37), ("m", 46), (".", 47), ("`", 50), ("f1", 122), ("f12", 111)] { assert_eq!(code(k).map(|c| c.0), Some(n), "{k}") }
        assert!(code("f13").is_none() && code("f0").is_none() && code("nope").is_none());
        assert_eq!(code("option").unwrap().1, CGEventFlags::MaskAlternate);
    }

    /// Needs a real desktop and both permissions, so it only runs when asked for: cargo test -- --ignored
    #[test]
    #[ignore]
    fn works_a_real_app() {
        init();
        load_apps();
        assert!(hands().is_ok(), "no Accessibility permission here");
        for n in ["Safari", "TextEdit", "Terminal", "Finder"] { assert!(app_names().iter().any(|a| a == n), "{n} not found") }
        set_secret("test", "one").unwrap();
        set_secret("test", "two").unwrap();
        assert_eq!(secret("test").as_deref(), Some("two"));
        println!("volume {:?}", volume(Some(40), 0));

        open_app("text edit").unwrap();
        keys("cmd+n").unwrap();
        sleep(Duration::from_secs(1));
        let here = cursor();
        let box_ = look().elements.into_iter().find(|e| e.kind == "document").expect("no text area");
        click([(box_.rect[0] + box_.rect[2]) / 2, (box_.rect[1] + box_.rect[3]) / 2], 1, false);
        sleep(Duration::from_millis(50));
        assert_eq!(cursor(), here);
        type_text("Héllo wörld, this is longer than one key press 🎉\nLine two");
        sleep(Duration::from_millis(400));
        assert_eq!(ax::<CFString>(&box_.handle.0, "AXValue").unwrap().to_string(), "Héllo wörld, this is longer than one key press 🎉\nLine two");
        let t = Instant::now();
        let words = read_text(look().area);
        println!("reading took {:?}: {words:?}", t.elapsed());
        assert!(words.iter().any(|(w, r)| w == "longer" && !empty(overlap(*r, box_.rect))), "couldn't read what was typed");
        keys("cmd+a").unwrap();
        keys("cmd+c").unwrap();
        sleep(Duration::from_millis(300));
        assert!(clipboard().unwrap().ends_with("Line two"));
        assert!(!password_focused());
        show("maximise").unwrap();
        sleep(Duration::from_millis(400));
        println!("window {:?} in {:?}", front().unwrap().rect, room(front().unwrap().rect));
        let t = Instant::now();
        let s = look();
        println!("look took {:?} for {} controls", t.elapsed(), s.elements.len());
        assert!(t.elapsed() < Duration::from_millis(450));
        let t = Instant::now();
        let (w, h, px) = pixels(s.area, 1280).expect("no Screen Recording permission here");
        println!("picture {w}x{h} took {:?}", t.elapsed());
        assert!(px.chunks(4).any(|p| p[..3] != px[..3]));

        let was = front().unwrap().id;
        let t = Instant::now();
        close_window(None).unwrap();
        println!("closing took {:?}, now in front: {:?}", t.elapsed(), windows().first().map(|w| (w.title.clone(), w.app.clone())));
        let s = look();
        for e in s.elements.iter().filter(|e| e.kind == "button") { println!("  button {:?} {:?}", e.name, e.rect) }
        let no = s.elements.iter().find(|e| matches!(e.name.as_str(), "Delete" | "Don’t Save" | "Don't Save")).expect("no way to say don't save");
        assert!(press(&no.handle));
        assert!(until(2000, || !list().iter().any(|w| w.id == was)), "still open");
    }

    /// Needs the app open and switched off, with its bar where it first appears.
    #[test]
    #[ignore]
    fn works_the_bar() {
        init();
        let shot = |name: &str| {
            sleep(Duration::from_secs(1));
            let _ = std::process::Command::new("/usr/sbin/screencapture").args(["-x", &format!("shots/bar-{name}.png")]).status();
            let (w, _, px) = pixels(display([0; 4]).1, 1024).unwrap();
            px[(w * 30 * 4) as usize..].to_vec() // without the menu bar's clock
        };
        let closed = shot("closed");
        click([580, 71], 1, false);
        assert!(shot("settings") != closed, "the settings button did nothing");
        click([580, 71], 1, false);
        assert!(shot("closed-again") == closed, "the settings didn't close");
        stroke(&[[535, 71], [535, 300]], |_| true).unwrap();
        let moved = shot("moved");
        assert!(moved != closed, "dragging did nothing");
        keys("ctrl+option+space").unwrap();
        assert!(shot("shortcut") != moved, "the shortcut did nothing");
    }

    /// Needs the internet as well.
    #[test]
    #[ignore]
    fn works_in_a_browser() {
        init();
        load_apps();
        for b in ["Safari", "Google Chrome"] {
            let go = |u: &str| if b == "Safari" { open_url(u).unwrap() } else {
                // Straight from its program, because the runner's copy has never been opened by hand.
                std::process::Command::new("/Applications/Google Chrome.app/Contents/MacOS/Google Chrome").args(["--no-first-run", "--no-default-browser-check", u]).stderr(std::process::Stdio::null()).spawn().unwrap();
            };
            go("https://en.wikipedia.org/wiki/Train");
            if b == "Safari" { open_app(b).unwrap() }
            until(20_000, || windows().iter().any(|w| w.front && w.title.contains("Train")));
            sleep(Duration::from_secs(3));
            let t = Instant::now();
            look();
            println!("\n{b}: first look took {:?}", t.elapsed());
            sleep(Duration::from_millis(2500));
            let t = Instant::now();
            let s = look();
            println!("{b}: next look took {:?} for {} controls", t.elapsed(), s.elements.len());
            for e in s.elements.iter().filter(|e| e.kind != "menu").take(40) { println!("  {} {:?} {:?} {} {:?}", e.kind, e.name, e.value, e.selected, e.rect) }
            assert!(s.elements.iter().any(|e| e.kind == "document") && s.elements.iter().filter(|e| e.kind == "link").count() > 5, "{b}: can't see the page");
            scroll(-5);
            sleep(Duration::from_secs(1));
            let place = |s: &Screen| s.elements.iter().filter(|e| e.kind == "link").map(|e| (e.name.clone(), e.rect)).collect::<Vec<_>>();
            assert!(place(&s) != place(&look()), "{b}: didn't scroll");

            let tabs = |s: &Screen| s.elements.iter().filter(|e| e.kind == "tab").map(|e| (e.name.clone(), e.selected)).collect::<Vec<_>>();
            go("https://jspaint.app");
            let mut found = None;
            let ready = until(20_000, || { found = canvas(); found.is_some() });
            println!("{b}: canvas {found:?}");
            if let Some(mut c) = found {
                // The first stroke on a fresh page is the one that used to lose corners. The last two go without the pause, to show what it's for.
                for page in 0..6 {
                    if page > 0 {
                        let n = tabs(&look()).len();
                        go("https://jspaint.app");
                        assert!(until(20_000, || tabs(&look()).len() > n), "{b}: no new tab");
                        assert!(until(20_000, || { found = canvas(); found.is_some() }), "{b}: no picture on page {page}");
                        c = found.unwrap();
                    }
                    if page > 3 { FRESH.store(false, Relaxed) }
                    let zig: Vec<Pt> = (0..13).map(|i| [c[0] + 30 + i * 50, c[1] + 150 + i % 2 * 30]).collect();
                    stroke(&zig, |_| true).unwrap();
                    sleep(Duration::from_millis(600));
                    let (w, _, px) = pixels(c, c[2] - c[0]).unwrap();
                    let inked = |p: &Pt| (-2..3).any(|y| (-2..3).any(|x| px[(((p[1] - c[1] + y) * w + p[0] - c[0] + x) * 4) as usize] < 128));
                    let kept: String = zig.iter().map(|p| if inked(p) { '#' } else { '.' }).collect();
                    println!("{b}: page {page}, {} the pause: {kept}", if page > 3 { "without" } else { "with" });
                    let _ = std::process::Command::new("/usr/sbin/screencapture").args(["-x", &format!("shots/{b} drawing {page}.png")]).status();
                    assert!(page > 0 || !kept.contains('.'), "{b}: corners cut off");
                    if kept.contains('.') { println!("KNOWN FAULT: {b} lost part of the first stroke on a page that had just opened") }
                    assert_eq!(canvas(), Some(c), "{b}: lost the picture once it was drawn on");
                }
            }
            if !ready { let _ = std::process::Command::new("/usr/sbin/screencapture").args(["-x", &format!("shots/{b}.png")]).status(); }
            let s = look();
            if !ready { println!("NOT CHECKED: drawing in {b}, because jspaint.app itself stops with an error there") }
            assert!(ready || b == "Safari" && s.elements.iter().any(|e| e.name == "Details"), "{b}: nowhere to draw");

            println!("{b}: tabs {:?}", tabs(&s));
            close_tab(&s.elements.iter().find(|e| e.kind == "tab" && e.name.contains("Train")).unwrap().handle).unwrap();
            sleep(Duration::from_secs(1));
            let left = tabs(&look());
            println!("{b}: after closing one {left:?}");
            assert!(!left.iter().any(|t| t.0.contains("Train")));
        }
    }
}
