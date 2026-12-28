//! The short list of things Presto can do, and doing them safely.
use crate::{grid::{BOARD, Board, End}, os::{self, Element, Pt, Screen}};
use anyhow::{Result, anyhow, bail};
use serde::Deserialize;
use std::{sync::atomic::{AtomicBool, Ordering}, thread::sleep, time::{Duration, Instant}};

fn one() -> u8 { 1 }

/// The page that was showing before the last one was opened, and the site being opened.
pub static LEFT: std::sync::Mutex<(String, String)> = std::sync::Mutex::new((String::new(), String::new()));

#[derive(Deserialize, Debug, Clone)]
#[serde(tag = "do", rename_all = "lowercase")]
pub enum Action {
    Open { app: String },
    Url { url: String },
    Focus { window: String },
    Play { channel: Option<String>, about: Option<String>, search: Option<String>, video: Option<String> },
    Click { id: Option<String>, name: Option<String>, x: Option<f64>, y: Option<f64>, #[serde(default = "one")] count: u8, #[serde(default)] right: bool },
    Type { text: String, #[serde(default)] enter: bool, id: Option<String> },
    Key { keys: String },
    Draw { line: Vec<[f64; 2]>, color: Option<String>, fill: Option<String> },
    Drag { from: [f64; 2], to: [f64; 2] },
    /// Moves on anything made of equal squares.
    Grid { at: Option<[f64; 4]>, size: Option<[usize; 2]>, #[serde(default)] go: String, first: Option<String>, #[serde(default)] then: std::collections::BTreeMap<String, String> },
    /// Drawing or writing over the screen itself.
    Mark { shape: Option<String>, id: Option<String>, at: Option<Vec<f64>>, line: Option<Vec<[f64; 2]>>, text: Option<String>, color: Option<String> },
    Unmark,
    Scroll { by: i32 },
    Close { id: Option<String>, window: Option<String> },
    Window { how: String },
    Volume { to: Option<i32>, #[serde(default)] by: i32 },
    Wait { r#for: Option<String>, ms: Option<u64> },
    Look,
    Ask { text: String },
    Done { say: Option<String> },
    Ignore,
}

/// What the AI is told about the screen. Its coordinates are pixels of a picture whose longer side is 1280.
pub struct View {
    pub screen: Screen,
    pub scale: f64,
    /// How many of the controls are in the front window. The rest are on other monitors.
    main: usize,
    pub others: Vec<[i32; 4]>,
    /// Made once, because a request is often sent again as more of it is heard.
    shots: std::sync::OnceLock<Vec<Vec<u8>>>,
}

const LONG: i32 = 1280;

fn wide(a: [i32; 4], long: i32) -> i32 { let (w, h) = ((a[2] - a[0]).max(1), (a[3] - a[1]).max(1)); if w >= h { long } else { long * w / h } }

fn jpeg(area: [i32; 4], long: i32) -> Option<Vec<u8>> {
    let (w, h, px) = os::pixels(area, wide(area, long))?;
    let rgb: Vec<u8> = px.chunks_exact(4).flat_map(|p| [p[2], p[1], p[0]]).collect();
    let mut out = vec![];
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 70).encode(&rgb, w as u32, h as u32, image::ExtendedColorType::Rgb8).ok()?;
    Some(out)
}

fn middle(r: [i32; 4]) -> Pt { [(r[0] + r[2]) / 2, (r[1] + r[3]) / 2] }
fn holds(r: [i32; 4], p: Pt) -> bool { r[0] <= p[0] && p[0] < r[2] && r[1] <= p[1] && p[1] < r[3] }

fn number(all: &mut [Element]) {
    for (i, e) in all.iter_mut().enumerate() {
        e.id = format!("e{}", i + 1);
        // Chrome adds "Memory usage - 108 MB" to its tabs' names.
        if e.kind == "tab" && let Some(n) = [" - Memory usage - ", " - High memory usage - "].iter().find_map(|m| e.name.find(m)) { e.name.truncate(n) }
    }
}

impl View {
    /// Every monitor.
    pub fn now() -> Self {
        let mut v = Self::front();
        v.screen.elements.extend(os::beside(v.screen.area));
        number(&mut v.screen.elements);
        v
    }

    /// Only the window in use, which is quicker.
    pub fn front() -> Self {
        let mut screen = os::look();
        let scale = (screen.area[2] - screen.area[0]) as f64 / wide(screen.area, LONG) as f64;
        number(&mut screen.elements);
        // A monitor showing only the desktop has nothing to say, and every picture slows the AI down.
        let others = os::screens().into_iter().filter(|s| *s != screen.area && screen.windows.iter().any(|w| holds(*s, middle(w.rect)))).collect();
        Self { main: screen.elements.len(), screen, scale, others, shots: Default::default() }
    }

    pub fn blank() -> Self { Self { screen: Screen { area: [0, 0, 1280, 720], windows: vec![], elements: vec![] }, scale: 1.0, main: 0, others: vec![], shots: Default::default() } }

    /// Every monitor, the one in use first.
    pub fn areas(&self) -> Vec<[i32; 4]> { std::iter::once(self.screen.area).chain(self.others.iter().copied()).collect() }

    /// A real place on screen, as the AI's coordinates.
    pub fn told(&self, p: Pt) -> [f64; 2] { [(p[0] - self.screen.area[0]) as f64 / self.scale, (p[1] - self.screen.area[1]) as f64 / self.scale] }

    /// What the user named, unless clicking it might do something that can't be undone. Those go to the AI, which asks first.
    fn named(said: &str) -> Option<crate::instant::Target> { crate::instant::target(said).filter(|t| !t.words.iter().any(|w| RISKY.contains(&w.as_str()))) }

    /// The one control the user named, if there's no doubt which. Needs no AI, so it's instant.
    pub fn pick(&self, said: &str) -> Option<&Element> {
        let t = Self::named(said)?;
        let (front, rest) = self.screen.elements.split_at(self.main.min(self.screen.elements.len()));
        // The window in use comes first. Look further only if nothing there fits at all.
        Self::pick_from(&t, front).or_else(|| Self::pick_from(&t, rest)).flatten()
    }

    /// None if nothing fits. Something that fits more than one thing gives `Some(None)`.
    fn pick_from<'e>(t: &crate::instant::Target, from: &'e [Element]) -> Option<Option<&'e Element>> {
        let all: Vec<&Element> = from.iter().filter(|e| matches!(e.kind, "link" | "button" | "tab" | "item" | "menu" | "checkbox" | "radio") && !careful(e) && !crate::app::skips(e)).collect();
        let words = |e: &Element| plain(&e.name).split(' ').map(str::to_string).collect::<Vec<_>>();
        let hits: Vec<&Element> = all.into_iter().filter(|e| { let n = words(e); t.words.iter().all(|w| n.iter().any(|x| crate::instant::same(w, x))) }).collect();
        if hits.is_empty() || (!t.sure && t.words.len() < 2 && !hits.iter().any(|e| words(e).len() == 1)) { return None }
        let exact: Vec<&Element> = hits.iter().copied().filter(|e| words(e).len() == t.words.len()).collect();
        // A video's title, picture and menu often share a name, and one is as good as another. Two different things aren't.
        let one = |v: &[&'_ Element]| -> Option<usize> {
            let first = v.iter().enumerate().max_by_key(|(_, e)| (e.rect[2] - e.rect[0]).max(0) as i64 * (e.rect[3] - e.rect[1]).max(0) as i64)?;
            let n = plain(&first.1.name);
            v.iter().all(|e| { let m = plain(&e.name); n.contains(&m) || m.contains(&n) || holds(first.1.rect, middle(e.rect)) }).then_some(first.0)
        };
        if !exact.is_empty() && !t.watch { return Some(if exact.len() == 1 { Some(exact[0]) } else { one(&exact).filter(|_| exact.iter().all(|e| (e.rect[1] - exact[0].rect[1]).abs() < 4 && (e.rect[0] - exact[0].rect[0]).abs() < 4)).map(|i| exact[i]) }) }
        Some(if !t.sure && t.words.len() < 2 { None } else { one(&hits).map(|i| hits[i]) })
    }

    /// The same for words inside pictures: the middle of them, if they're together in exactly one place. One list of words for each monitor.
    pub fn spot(&self, said: &str, text: &[Vec<(String, [i32; 4])>]) -> Option<Pt> {
        let t = Self::named(said).filter(|t| t.sure || t.words.len() > 1)?;
        text.iter().map(|x| self.places(&t, x)).find(|p| !p.is_empty()).filter(|p| p.len() == 1).map(|p| p[0])
            .filter(|p| !self.screen.elements.iter().any(|e| careful(e) && holds(e.rect, *p)))
    }

    fn places(&self, t: &crate::instant::Target, text: &[(String, [i32; 4])]) -> Vec<Pt> {
        let near = (self.screen.area[2] - self.screen.area[0]) as f64 * 0.13;
        let gap = |a: Pt, b: Pt| ((a[0] - b[0]) as f64).hypot((a[1] - b[1]) as f64);
        let at = |w: &str| text.iter().filter(|x| crate::instant::same(w, &plain(&x.0))).map(|x| middle(x.1)).collect::<Vec<_>>();
        let mut found: Vec<Pt> = vec![];
        'next: for a in at(&t.words[0]) {
            let (mut sum, mut n) = (a, 1);
            for w in &t.words[1..] {
                let Some(b) = at(w).into_iter().min_by(|x, y| gap(a, *x).total_cmp(&gap(a, *y))).filter(|b| gap(a, *b) < near) else { continue 'next };
                sum = [sum[0] + b[0], sum[1] + b[1]];
                n += 1;
            }
            let c = [sum[0] / n, sum[1] / n];
            if !found.iter().any(|f| gap(*f, c) < near) { found.push(c) }
        }
        found
    }

    /// The button at this place on the picture, if it can do something that can't be undone.
    pub fn risk(&self, x: f64, y: f64) -> Option<String> { let p = self.real(x, y); self.screen.elements.iter().find(|e| careful(e) && holds(e.rect, p)).map(|e| e.name.clone()) }

    fn real(&self, x: f64, y: f64) -> Pt {
        [self.screen.area[0] + (x * self.scale) as i32, self.screen.area[1] + (y * self.scale) as i32]
    }

    /// The web pages in view, so they can be brought back later. Private windows are left out.
    pub fn pages(&self) -> Vec<Page> {
        let e = &self.screen.elements;
        let has = |s: &str, l: &[&str]| { let s = s.to_lowercase(); l.iter().any(|p| s.contains(p)) };
        const PRIVATE: &[&str] = &["incognito", "inprivate", "private browsing", "(private", "private window"];
        if e.iter().any(|e| matches!(e.kind, "button" | "combo") && has(&e.name, PRIVATE)) { return vec![] }
        e.iter().filter(|e| e.kind == "edit" && has(&e.name, &["address and search", "enter address", "address field"])).filter_map(|b| {
            let w = self.screen.windows.iter().find(|w| crate::instant::browser(&w.app) && holds(w.rect, middle(b.rect)))?;
            let v = b.value.trim();
            if has(&w.title, PRIVATE) || v.len() > 2000 { return None }
            let v = &safe(v).filter(|v| v.len() <= 300)?;
            // Half an address, or a search being typed, isn't a page.
            if v.contains(' ') || !v.trim_start_matches("https://").trim_start_matches("http://").split('/').next()?.contains('.') { return None }
            let t = w.title.rsplit_once(" - ").map_or(w.title.as_str(), |t| t.0);
            let title = t.strip_prefix('(').and_then(|r| r.split_once(") ")).map_or(t, |r| r.1).to_string();
            let also = e.iter().filter(|e| w.front && e.kind == "link" && e.name.len() <= 30).take(80).map(|e| e.name.to_lowercase()).collect::<Vec<_>>().join("\n");
            Some(Page { title, url: if v.contains("://") { v.into() } else { format!("https://{v}") }, also })
        }).collect()
    }

    /// `all` lists the front window's controls too. They slow the AI down by about half a second, so leave them out when they can't matter.
    /// With `said`, only the ones likeliest to be meant, for an AI that can see the rest in the picture.
    pub fn describe(&self, all: bool, said: &str) -> String {
        let short = |s: &str, n: usize| s.replace(['\n', '\r', '"'], " ").chars().take(n).collect::<String>();
        let a = self.screen.area;
        let mut t = format!("SCREEN {}x{}\nWINDOWS (* is in front, then the most recently used first):\n", wide(a, LONG), ((a[3] - a[1]) as f64 / self.scale) as i32);
        let on = |r: [i32; 4]| self.others.iter().position(|o| holds(*o, middle(r))).map(|i| format!(" on screen {}", i + 2)).unwrap_or_default();
        for w in self.screen.windows.iter().take(14) { t += &format!("{}\"{}\" ({}){}\n", if w.front { "*" } else { "" }, short(&w.title, 90), w.app, on(w.rect)) }
        let c = os::cursor();
        let at = self.told(c);
        t += &if holds(a, c) { format!("The user's mouse is at {:.0},{:.0}\n", at[0], at[1]) } else { format!("The user's mouse is{}\n", on([c[0], c[1], c[0], c[1]])) };
        if all && !self.others.is_empty() { t += "The first picture is this screen. The smaller ones after it are screens 2 and up, in order.\n" }
        if !all { return t + "(Controls left out. Use \"look\" if you need them.)\n" }
        t += "CONTROLS in the front window:\n";
        let mut tab = [0; 4];
        // The nearest things matter most; a long page would only slow the AI down.
        let (list, left) = likely(&self.screen.elements[..self.main], said);
        for e in list {
            let r = e.rect;
            // A tab's own close and mute buttons say nothing the tab doesn't.
            if matches!(e.name.as_str(), "Minimise" | "Minimize" | "Restore" | "Maximise" | "Maximize") { continue }
            if e.kind == "tab" { tab = r } else if e.kind == "button" && r[0] >= tab[0] && r[1] >= tab[1] && r[2] <= tab[2] && r[3] <= tab[3] { continue }
            let c = [(((r[0] + r[2]) / 2 - a[0]) as f64 / self.scale) as i32, (((r[1] + r[3]) / 2 - a[1]) as f64 / self.scale) as i32];
            t += &format!("{} {} \"{}\"", e.id, e.kind, short(&e.name, 80));
            if !e.value.is_empty() { t += &format!(" value \"{}\"", short(&e.value, 60)) }
            if e.selected { t += " selected" }
            if e.kind != "tab" { t += &format!(" @{},{}", c[0], c[1]) }
            t.push('\n');
        }
        if left > 0 { t += &format!("({left} more left out. Click those by x and y from the picture.)\n") }
        let rest = &self.screen.elements[self.main..];
        if !rest.is_empty() { t += "CONTROLS on the other screens, by id only:\n" }
        for e in rest.iter().filter(|e| matches!(e.kind, "link" | "button" | "tab" | "edit")).take(50) { t += &format!("{} {} \"{}\"\n", e.id, e.kind, short(&e.name, 70)) }
        t
    }

    /// This screen as a JPEG, in the same pixels the AI is told about, then a small one of each other screen.
    pub fn pictures(&self) -> &[Vec<u8>] {
        self.shots.get_or_init(|| std::thread::scope(|s| {
            let rest: Vec<_> = self.others.iter().map(|a| s.spawn(|| jpeg(*a, LONG / 2))).collect();
            let mut v: Vec<_> = jpeg(self.screen.area, LONG).into_iter().collect();
            for r in rest { if let Ok(Some(p)) = r.join() && !v.is_empty() { v.push(p) } }
            v
        }))
    }

    pub fn find(&self, id: &str) -> Result<&Element> {
        self.screen.elements.iter().find(|e| e.id == id).ok_or_else(|| anyhow!("That control is no longer there"))
    }
}

/// An address that's safe to remember: None if it could let somebody into an account, and without any long keys after its question mark.
fn safe(url: &str) -> Option<String> {
    let u = url.to_lowercase();
    if ["token", "code=", "key=", "auth=", "oauth", "/auth/", "/auth?", "password", "session", "sig=", "signature", "ticket=", "secret=", "jwt", "otp=", "/reset", "/verify", "/confirm", "/invite", "/magic", "signin", "login", "logon", "unsubscribe"].iter().any(|w| u.contains(w)) { return None }
    let Some((page, q)) = url.split_once('?') else { return Some(url.into()) };
    // A YouTube playlist is the one long mix of letters and numbers that's worth keeping.
    let key = |p: &&str| p.split_once('=').is_some_and(|(k, v)| k != "list" && v.len() >= 24 && !v.contains(['+', '%']) && v.contains(|c: char| c.is_ascii_digit()) && v.contains(|c: char| c.is_ascii_alphabetic()));
    let q: Vec<&str> = q.split('&').filter(|p| !key(p)).collect();
    Some(if q.is_empty() { page.into() } else { format!("{page}?{}", q.join("&")) })
}

/// A web page that has been on screen. Kept in memory only.
#[derive(Clone)]
pub struct Page { pub title: String, pub url: String, pub also: String }

#[derive(Debug, PartialEq)]
/// `Told` is news for the AI that needs no new picture.
pub enum Next { Go, Told(String), Look, Ask(String), Done(String), Ignore, List(String) }

pub struct Doer<'a> {
    pub view: &'a View,
    pub stop: &'a AtomicBool,
    /// Where the action is happening, for the on-screen pointer.
    pub point: &'a dyn Fn(Pt),
    /// Puts what's happening on the bar.
    pub tell: &'a dyn Fn(&str),
    /// The user has said yes to the risky step, or asked for it in plain words.
    pub allowed: bool,
    /// The question they said yes to, or nothing.
    pub asked: &'a str,
    /// May a command be run in a terminal?
    pub run: bool,
    pub canvas: Option<[i32; 4]>,
    /// The colour the pen has now, and where the fill tool and the brush are.
    pub pen: String,
    pub tools: Option<[Pt; 2]>,
    /// The site whose front page was opened while the AI was thinking. A better page there takes its place.
    pub home: Option<String>,
    /// Something is still opening, and looking waits for it anyway.
    pub loading: bool,
    /// Title of the video just put on.
    pub playing: String,
}

const RISKY: &[&str] = &["send", "post", "pay", "buy", "purchase", "order", "delete", "publish", "transfer", "checkout", "submit", "unsubscribe", "remove", "empty", "tweet", "book", "donate", "erase", "format", "payment", "wipe"];

/// Buttons whose names start or end with one of these words can't be undone.
pub fn risky(name: &str) -> bool {
    let n = name.to_lowercase();
    let w: Vec<&str> = n.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect();
    w.len() <= 6 && (w.first().is_some_and(|x| RISKY.contains(x)) || w.last().is_some_and(|x| RISKY.contains(x)) || n.contains("place order") || n.contains("place your order"))
}

/// A control that can do something that can't be undone. A link's name is often a title, so only a button's whole name counts.
fn careful(e: &Element) -> bool {
    let n = e.name.to_lowercase();
    // A page isn't a button, whatever its title ends in.
    e.kind != "document" && (risky(&n) || (!matches!(e.kind, "link" | "tab" | "item" | "edit") && (grave(&n) || admits(&n))))
}

/// Each one makes the AI a little slower.
const MOST: usize = 40;

/// The controls worth telling the AI about, in the order they're on screen, and how many were left out.
fn likely<'a>(all: &'a [Element], said: &str) -> (Vec<&'a Element>, usize) {
    const DULL: &str = " the a an that this one ones it its he she they his her of on in to with where who and no other play open put go click press video says my i ";
    let words = |t: &str| -> Vec<String> { t.to_lowercase().split(|c: char| !c.is_alphanumeric()).filter(|w| w.len() > 1 && !DULL.contains(&format!(" {w} "))).map(|w| w.trim_end_matches('s').to_string()).collect() };
    let want = words(said);
    let many = want.iter().any(|w| matches!(w.as_str(), "tab" | "all" | "every" | "everything" | "each"));
    if said.is_empty() || many || all.len() <= MOST { return (all.iter().take(160).collect(), 0) }
    let size = |r: [i32; 4]| (r[2] - r[0]) as i64 * (r[3] - r[1]) as i64;
    let page = all.iter().filter(|e| e.kind == "document").map(|e| e.rect).max_by_key(|r| size(*r));
    let mut v: Vec<(usize, &Element)> = all.iter().enumerate().collect();
    // Named by the user first, then boxes to type in, then what's on the page itself, where the things people want have longer names than the menus.
    v.sort_by_cached_key(|(_, e)| { let n = words(&e.name); (std::cmp::Reverse(want.iter().filter(|w| n.contains(w)).count()), match e.kind { "edit" => 0, "tab" => 2, _ => 1 }, page.is_some_and(|p| !holds(p, middle(e.rect))), e.name.chars().count() < 12, e.rect[1]) });
    v.truncate(MOST);
    v.sort_by_key(|x| x.0);
    (v.into_iter().map(|x| x.1).collect(), all.len() - MOST)
}

/// Any risky word in a name short enough to be a button's.
pub fn grave(name: &str) -> bool {
    let n = name.to_lowercase();
    let w: Vec<&str> = n.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect();
    risky(&n) || (w.len() <= 8 && w.iter().any(|x| RISKY.contains(x)))
}

/// A name without the things that vary: case, curly quotes, menu dots and shortcut marks.
pub fn plain(s: &str) -> String { s.to_lowercase().replace('’', "'").chars().filter(|c| c.is_alphanumeric() || matches!(c, ' ' | '\'')).collect::<String>().split_whitespace().collect::<Vec<_>>().join(" ") }

/// How well a control's name fits the one asked for. Lower is better, and 0 is exact.
fn fit(want: &str, name: &str) -> Option<usize> {
    let (w, n) = (plain(want), plain(name));
    if w.is_empty() || n.is_empty() { return None }
    if w == n { return Some(0) }
    format!(" {n} ").contains(&format!(" {w} ")).then(|| n.len() + if n.starts_with(&w) { 0 } else { 100 })
}

/// The same control after its page was drawn again: the same kind and name, nearest to where it was.
fn same(e: &Element, all: Vec<Element>) -> Option<Element> {
    let (a, b) = (middle(e.rect), |n: &Element| middle(n.rect));
    all.into_iter().filter(|n| n.kind == e.kind && n.name == e.name && !n.name.trim().is_empty()).min_by_key(|n| (b(n)[0] - a[0]).abs() + (b(n)[1] - a[1]).abs())
}

fn named(want: &str, all: Vec<Element>) -> Option<Element> {
    all.into_iter().filter_map(|e| Some((fit(want, &e.name)?, e))).min_by_key(|x| x.0).map(|x| x.1)
}

/// Money and deleting for good.
const SERIOUS: &[&str] = &["pay", "pays", "paying", "payment", "buy", "buying", "purchase", "order", "transfer", "checkout", "donate", "book", "money", "invoice", "spend", "refund", "delete", "deleting", "erase", "format", "empty", "wipe", "command"];
/// Letting somebody or something in.
const ACCESS: &[&str] = &["allow", "grant", "authorise", "authorize", "permission", "permissions", "access"];

/// Something a yes to anything else doesn't cover.
pub fn serious(text: &str) -> bool {
    let n = text.to_lowercase();
    let w: Vec<&str> = n.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect();
    // Cookie notices are allowed all day long.
    n.contains(['£', '$', '€']) || w.iter().any(|x| SERIOUS.contains(x)) || w.iter().any(|x| ACCESS.contains(x)) && !w.iter().any(|x| x.starts_with("cookie"))
}

/// Is this a button that lets somebody or something in?
fn admits(name: &str) -> bool { let n = name.to_lowercase(); n.split_whitespace().count() <= 12 && serious(&n) && n.split(|c: char| !c.is_alphanumeric()).any(|x| ACCESS.contains(&x)) }

/// Does a yes to this question cover pressing this? One yes is enough for the whole job, except for something serious that wasn't in the question.
pub fn agreed(question: &str, name: &str) -> bool { !serious(name) || names(question, name) }

/// Is this button named in the question? Only as whole words, or "Facebook" would name "Book".
fn names(question: &str, name: &str) -> bool { let n = plain(name); !n.is_empty() && format!(" {} ", plain(question)).contains(&format!(" {n} ")) }

/// Did the user's own words ask for this kind of step?
pub fn asked_for(said: &str, name: &str) -> bool {
    let said = said.to_lowercase();
    let n = name.to_lowercase();
    RISKY.iter().chain(&["allow", "grant", "authorise", "authorize"]).any(|r| n.contains(r) && said.split(|c: char| !c.is_alphanumeric()).any(|w| w == *r)) && !["pay", "buy", "purchase", "order", "transfer", "checkout", "donate", "book"].iter().any(|m| n.contains(m))
}

/// Does this shortcut press Enter?
pub fn enters(keys: &str) -> bool { keys.to_lowercase().split_whitespace().any(|k| k.ends_with("enter") || k.ends_with("return")) }

/// Is this somewhere that pressing Enter sends a message to people?
fn messaging(title: &str, app: &str) -> bool {
    let t = format!("{} {}", title, app).to_lowercase();
    ["whatsapp", "discord", "messenger", "telegram", "slack", "teams", "signal", "imessage", "messages", "instagram", "gmail", "outlook", "snapchat"].iter().any(|n| t.split(|c: char| !c.is_alphanumeric()).any(|w| w == *n))
}

/// Is this a box whose words go out to other people?
fn sends(name: &str) -> bool {
    let n = name.to_lowercase();
    // Talking to an AI isn't telling anybody.
    if ["search", "chatgpt", "claude", "gemini", "copilot", "grok", "prompt"].iter().any(|w| n.contains(w)) { return false }
    ["what's happening", "what's on your mind"].iter().any(|w| n.contains(w)) || n.split(|c: char| !c.is_alphanumeric()).any(|w| ["comment", "comments", "reply", "message", "post", "tweet"].contains(&w))
}

/// Somewhere that Enter runs what's been typed.
fn terminal(app: &str) -> bool {
    let a = app.to_lowercase();
    ["windowsterminal", "cmd", "powershell", "pwsh", "conhost", "openconsole", "wsl", "ubuntu", "mintty", "terminal", "iterm", "iterm2", "warp", "ghostty", "kitty", "alacritty", "wezterm-gui"].iter().any(|t| a.trim_end_matches(".exe") == *t)
}

/// Does this shortcut open the Run box, or the menu with a terminal in it?
fn runs(keys: &str) -> bool {
    keys.to_lowercase().split_whitespace().any(|c| { let k: Vec<&str> = c.split('+').collect(); k.iter().any(|k| matches!(*k, "win" | "super" | "meta")) && k.iter().any(|k| matches!(*k, "r" | "x")) })
}

/// Did the user plainly say to run something in a terminal?
pub fn said_run(said: &str) -> bool {
    said.to_lowercase().split(|c: char| !c.is_alphanumeric()).any(|w| ["run", "terminal", "command", "powershell", "install", "execute"].contains(&w))
}

/// Did the user plainly say to send something?
pub fn said_send(said: &str) -> bool {
    said.to_lowercase().split(|c: char| !c.is_alphanumeric()).any(|w| ["send", "message", "text", "tell", "reply", "post", "email"].contains(&w))
}

/// The colours in Paint, by the names the AI is given.
const COLOURS: &[(&str, [u8; 3])] = &[
    ("black", [0, 0, 0]), ("grey", [127, 127, 127]), ("dark red", [136, 0, 21]), ("red", [237, 28, 36]), ("orange", [255, 127, 39]), ("yellow", [255, 242, 0]),
    ("green", [34, 177, 76]), ("sky blue", [0, 162, 232]), ("blue", [63, 72, 204]), ("purple", [163, 73, 164]), ("light grey", [195, 195, 195]), ("brown", [185, 122, 87]),
    ("pink", [255, 174, 201]), ("gold", [255, 201, 14]), ("cream", [239, 228, 176]), ("lime", [181, 230, 29]), ("light blue", [153, 217, 234]), ("lavender", [200, 191, 231]),
];

/// Finds a solid patch of a colour in a picture. The palette is right of the box showing the current colour,
/// so the first from the right is the one to press, and one further left means it's already chosen.
fn patch(w: i32, h: i32, bgra: &[u8], [r, g, b]: [u8; 3], from_right: bool) -> Option<Pt> {
    const N: i32 = 8;
    let is = |x: i32, y: i32| { let i = ((y * w + x) * 4) as usize; bgra[i..i + 3].iter().zip([b, g, r]).all(|(p, c)| p.abs_diff(c) < 6) };
    let at = |x: i32| (0..=h - N).step_by(2).find(|&y| (0..N * N).all(|i| is(x + i % N, y + i / N))).map(|y| [x + N / 2, y + N / 2]);
    let mut xs = (0..=(w - N) / 2).map(|x| x * 2);
    if from_right { xs.rev().find_map(at) } else { xs.find_map(at) }
}

/// The point inside a closed shape that is furthest from its edges.
fn inside(pts: &[Pt]) -> Option<Pt> {
    let span = |i: usize| (pts.iter().map(|p| p[i]).min().unwrap_or(0), pts.iter().map(|p| p[i]).max().unwrap_or(0));
    let ((l, r), (t, b)) = (span(0), span(1));
    let gap = |x: f64, y: f64| {
        let (mut odd, mut near) = (false, f64::MAX);
        for e in pts.windows(2) {
            let ([ax, ay], [bx, by]) = (e[0].map(|v| v as f64), e[1].map(|v| v as f64));
            if (ay > y) != (by > y) && x < (bx - ax) * (y - ay) / (by - ay) + ax { odd = !odd }
            let k = (((x - ax) * (bx - ax) + (y - ay) * (by - ay)) / ((bx - ax).powi(2) + (by - ay).powi(2)).max(1.0)).clamp(0.0, 1.0);
            near = near.min((ax + k * (bx - ax) - x).hypot(ay + k * (by - ay) - y));
        }
        if odd { near } else { 0.0 }
    };
    let grid = (1..24).flat_map(|i| (1..24).map(move |j| [l + (r - l) * i / 24, t + (b - t) * j / 24]));
    grid.map(|p| (gap(p[0] as f64, p[1] as f64), p)).filter(|x| x.0 > 4.0).max_by(|a, b| a.0.total_cmp(&b.0)).map(|x| x.1)
}

impl Doer<'_> {
    /// Gives the pen a colour. False if there's no such colour here.
    fn pick(&mut self, name: &str, canvas: [i32; 4]) -> bool {
        let name = name.to_lowercase().replace("gray", "grey");
        if self.pen == name { return true }
        let Some(rgb) = COLOURS.iter().find(|c| c.0 == name).map(|c| c.1) else { return false };
        let Some(a) = os::toolbox(canvas) else { return false };
        // Where to press for this colour, and whether it's the one in use.
        let state = || {
            let (w, h, px) = os::pixels(a, a[2] - a[0])?;
            let p = patch(w, h, &px, rgb, true)?;
            Some((p, patch(w, h, &px, rgb, false)?[0] < p[0] - 20))
        };
        let Some((p, mut on)) = state() else { return false };
        if !on {
            // Paint's palette only listens to the real pointer. This puts it back afterwards.
            os::click([a[0] + p[0], a[1] + p[1]], 1, false);
            self.wait(500, || { on = state().is_some_and(|s| s.1); on });
        }
        if on { self.pen = name }
        on
    }

    fn stopped(&self) -> bool { self.stop.load(Ordering::Relaxed) }

    fn wait(&self, ms: u64, mut f: impl FnMut() -> bool) -> bool {
        let end = Instant::now() + Duration::from_millis(ms);
        while Instant::now() < end && !self.stopped() {
            if f() { return true }
            sleep(Duration::from_millis(40));
        }
        false
    }

    fn press(&self, e: &Element, count: u8, right: bool) -> Result<()> {
        (self.point)(middle(e.rect));
        if !right && count < 2 && !matches!(e.kind, "edit" | "document") && os::press(&e.handle) { return Ok(()) }
        // It may have moved since it was seen, or the page may have drawn it again.
        let r = match os::place_of(&e.handle) {
            Some(r) => r,
            None => {
                let n = same(e, os::look().elements).ok_or_else(|| anyhow!("\"{}\" is no longer there", e.name))?;
                if !right && count < 2 && !matches!(n.kind, "edit" | "document") && os::press(&n.handle) { return Ok(()) }
                n.rect
            }
        };
        os::click(middle(r), count, right);
        Ok(())
    }

    /// Opens a page, in the tab this job has just made if it's the same site.
    fn go(&mut self, url: &str) -> Result<()> {
        if self.stopped() { bail!("Stopped") } // looking up a video can take a while
        let was = self.view.screen.elements.iter().find(|e| e.kind == "document").and_then(|e| os::address(&e.handle));
        *LEFT.lock().unwrap() = (was.map(|w| w.0).unwrap_or_default(), crate::instant::host(url).into());
        if let Some(h) = self.home.take().filter(|h| crate::instant::host(url).ends_with(h)) && os::windows().iter().any(|w| w.front && crate::instant::browser(&w.app)) {
            let bar = os::look().elements.into_iter().find(|e| e.kind == "edit" && ["address and search", "enter address", "address field"].iter().any(|n| e.name.to_lowercase().contains(n)));
            // Until the new tab is up, that's still the address of a page of theirs.
            if bar.is_some_and(|b| b.value.contains(&h) && os::focus_element(&b.handle)) {
                os::keys(&format!("{}+a", os::MOD))?;
                os::type_text(url);
                return os::keys("delete enter") // delete, or the browser may finish the address its own way
            }
        }
        os::open_url(url)
    }

    pub fn run(&mut self, a: &Action) -> Result<Next> {
        let r = self.act(a);
        if !matches!(a, Action::Wait { .. }) { self.loading = matches!(a, Action::Url { .. } | Action::Play { .. }) }
        r
    }

    fn act(&mut self, a: &Action) -> Result<Next> {
        if self.stopped() { bail!("Stopped") }
        if matches!(a, Action::Type { .. } | Action::Key { .. } | Action::Click { .. }) && !self.wait(3000, os::answering) { bail!("The window in front isn't answering") }
        // In a chat or an email, Enter can send something that can't be taken back.
        let enter = match a { Action::Type { enter, .. } => *enter, Action::Key { keys } => enters(keys), _ => false };
        let chat = (enter || matches!(a, Action::Type { text, .. } if text.contains('\n'))) && os::windows().iter().any(|w| w.front && messaging(&w.title, &w.app));
        // A page could talk the AI into running something, so a terminal needs the user's own word.
        let lines = enter || matches!(a, Action::Type { text, .. } if text.contains('\n'));
        if lines && !self.run && os::windows().iter().any(|w| w.front && terminal(&w.app)) {
            if let Action::Type { text, id, .. } = a && !text.contains('\n') { self.act(&Action::Type { text: text.clone(), id: id.clone(), enter: false })?; }
            return Ok(Next::Ask("Run that command?".into()));
        }
        // Enter presses whatever button is selected.
        if enter && matches!(a, Action::Key { .. }) && let f = os::focused_name() && serious(&f) && !names(self.asked, &f) && self.view.screen.elements.iter().any(|e| e.kind != "edit" && e.name == f && careful(e)) { return Ok(Next::Ask(format!("Press \"{f}\"?"))) }
        // Comments and posts go out with Enter on other sites too, so there it depends on the box.
        let posts = || match a { Action::Type { id: Some(i), .. } => self.view.find(i).is_ok_and(|e| sends(&e.name)), _ => sends(&os::focused_name()) };
        if enter && !self.allowed && (chat || posts()) {
            if let Action::Type { text, id, .. } = a { self.act(&Action::Type { text: text.clone(), id: id.clone(), enter: false })?; }
            return Ok(Next::Ask("Send it?".into()));
        }
        match a {
            Action::Open { app } => { self.canvas = None; os::open_app(app)? }
            Action::Url { url } => {
                if !(url.starts_with("https://") || url.starts_with("http://")) || url.contains(char::is_whitespace) { bail!("That isn't a web address") }
                self.go(url)?
            }
            Action::Play { video: Some(id), .. } => { let u = crate::tube::address(id)?; self.go(&u)? }
            Action::Play { channel: Some(c), about, .. } => {
                let ch = crate::tube::channel(c)?;
                // Titles often don't say what kind of video it is, so that takes some understanding.
                let extra = ch.extra(c);
                if about.as_deref().is_some_and(|a| !a.trim().is_empty()) || !extra.is_empty() && extra.len() < c.split_whitespace().count() { return Ok(Next::List(ch.list())) }
                let v = ch.newest().ok_or_else(|| anyhow!("{} has no videos", ch.name))?;
                self.go(&crate::tube::address(v.id())?)?;
                self.playing = v.title.clone()
            }
            Action::Play { search: Some(s), .. } => { let u = crate::tube::top(s)?; self.go(&u)? }
            Action::Play { .. } => bail!("The AI didn't say what to play"),
            Action::Focus { window } => { self.canvas = None; os::focus(window)? }
            Action::Click { id: Some(id), count, right, .. } => {
                let e = self.view.find(id)?;
                if !self.allowed && careful(e) { return Ok(Next::Ask(format!("Press \"{}\"?", e.name))) }
                self.press(e, *count, *right)?
            }
            Action::Click { name: Some(want), count, right, .. } => {
                let mut found = None;
                self.wait(4000, || { found = named(want, os::look().elements); found.is_some() });
                let e = found.ok_or_else(|| anyhow!("There's nothing called \"{want}\" on screen"))?;
                // Being allowed to press "Send" doesn't stretch to "Send payment".
                if careful(&e) && !(self.allowed && (plain(&e.name) == plain(want) || !self.asked.is_empty()) && (self.asked.is_empty() || agreed(self.asked, &e.name))) { return Ok(Next::Ask(format!("Press \"{}\"?", e.name))) }
                self.press(&e, *count, *right)?
            }
            Action::Click { x: Some(x), y: Some(y), count, right, .. } => {
                let p = self.view.real(*x, *y);
                if let Some(e) = self.view.screen.elements.iter().find(|e| careful(e) && holds(e.rect, p)) {
                    if !self.allowed { return Ok(Next::Ask(format!("Press \"{}\"?", e.name))) }
                }
                (self.point)(p);
                os::click(p, *count, *right)
            }
            Action::Click { .. } => bail!("The AI didn't say where to click"),
            Action::Type { text, enter, id } => {
                if let Some(id) = id {
                    let e = self.view.find(id)?;
                    let c = [(e.rect[0] + e.rect[2]) / 2, (e.rect[1] + e.rect[3]) / 2];
                    (self.point)(c);
                    if !os::focus_element(&e.handle) { os::click(c, 1, false) }
                    if !e.value.is_empty() && e.kind != "document" { os::keys(&format!("{}+a", os::MOD))? }
                }
                if os::password_focused() { bail!("That's a password box, so you'll need to type it yourself") }
                // A new line in a chat would send what's been typed so far.
                for (i, l) in if chat { text.split('\n').collect() } else { vec![text.as_str()] }.into_iter().enumerate() {
                    if i > 0 { os::keys("shift+enter")? }
                    os::type_text(l)
                }
                if *enter { os::keys("enter")? }
            }
            Action::Key { keys } => {
                // The Run box and similar would let text on a web page turn into a program.
                if runs(keys) { bail!("That shortcut is blocked") }
                os::keys(keys)?
            }
            Action::Draw { line, color, fill } => {
                let mut b = self.canvas;
                if b.is_none() { self.wait(6000, || { b = os::canvas(); b.is_some() }); self.canvas = b; }
                let b = b.ok_or_else(|| anyhow!("Couldn't find anywhere to draw"))?;
                let mut pts = place(line, b);
                if fill.is_some() { pts.extend(pts.first().copied()) } // an open shape would let the colour out
                self.pick(color.as_ref().or(fill.as_ref()).map_or("black", |c| c), b);
                os::stroke(&pts, |p| { (self.point)(p); !self.stopped() })?;
                if let (Some(f), Some(p)) = (fill, inside(&pts)) {
                    if self.pick(f, b) {
                        if self.tools.is_none() {
                            let all = os::look().elements;
                            let at = |w: &str| all.iter().find(|e| e.name.to_lowercase().starts_with(w)).map(|e| [(e.rect[0] + e.rect[2]) / 2, (e.rect[1] + e.rect[3]) / 2]);
                            self.tools = at("fill with").zip(at("brush")).map(|(f, b)| [f, b]);
                        }
                        if let Some([bucket, brush]) = self.tools { for p in [bucket, p, brush] { os::stroke(&[p], |_| !self.stopped())? } }
                    }
                }
            }
            Action::Drag { from, to } => {
                let pts = [self.view.real(from[0], from[1]), self.view.real(to[0], to[1])];
                os::stroke(&pts, |p| { (self.point)(p); !self.stopped() })?
            }
            Action::Mark { shape, id, at, line, text, color } => {
                let line: Vec<Pt> = line.iter().flatten().map(|p| self.view.real(p[0], p[1])).collect();
                let ends = |p: &[Pt]| p.iter().fold([i32::MAX, i32::MAX, i32::MIN, i32::MIN], |r, p| [r[0].min(p[0]), r[1].min(p[1]), r[2].max(p[0]), r[3].max(p[1])]);
                let on = match (id, at.as_deref()) {
                    (Some(id), _) => self.view.find(id)?.rect,
                    (_, Some([x, y])) => ends(&[self.view.real(*x, *y)]),
                    (_, Some([x, y, u, v])) => ends(&[self.view.real(*x, *y), self.view.real(*u, *v)]),
                    _ if !line.is_empty() => ends(&line),
                    _ => bail!("The AI didn't say where to draw"),
                };
                let mid = middle(on);
                (self.point)(mid);
                let area = os::screens().into_iter().find(|s| holds(*s, mid)).unwrap_or(self.view.screen.area);
                crate::marks::draw(shape.as_deref().unwrap_or(""), on, &line, text.as_deref().unwrap_or(""), color.as_deref().unwrap_or(""), area)
            }
            Action::Unmark => crate::marks::clear(),
            Action::Scroll { by } => os::scroll((*by).clamp(-40, 40)),
            Action::Close { id: Some(id), .. } => {
                let e = self.view.find(id)?;
                (self.point)([(e.rect[0] + e.rect[2]) / 2, (e.rect[1] + e.rect[3]) / 2]);
                if !self.allowed && careful(e) { return Ok(Next::Ask(format!("Press \"{}\"?", e.name))) }
                if e.kind == "tab" { os::close_tab(&e.handle)? } else if !os::press(&e.handle) { os::click([(e.rect[0] + e.rect[2]) / 2, (e.rect[1] + e.rect[3]) / 2], 1, false) }
            }
            Action::Close { window, .. } => os::close_window(window.as_deref())?,
            Action::Window { how } => os::show(how)?,
            Action::Volume { to, by } => { os::volume(*to, *by)?; }
            Action::Wait { r#for: Some(text), ms } => {
                let t = text.to_lowercase();
                let mut read = Instant::now();
                self.wait(ms.unwrap_or(4000).min(15_000), || {
                    let s = os::look();
                    let front = s.windows.iter().find(|w| w.front);
                    if front.is_some_and(|w| w.title.to_lowercase().contains(&t)) || s.elements.iter().any(|e| e.name.to_lowercase().contains(&t)) { return true }
                    // A price or a heading isn't a control, so every so often read the words off the picture too.
                    if read.elapsed() < Duration::from_millis(600) { return false }
                    let r = front.map_or(s.area, |w| w.rect);
                    let words = os::read_text([r[0].max(s.area[0]), r[1].max(s.area[1]), r[2].min(s.area[2]), r[3].min(s.area[3])]);
                    read = Instant::now();
                    words.iter().map(|w| w.0.as_str()).collect::<Vec<_>>().join(" ").to_lowercase().contains(&t)
                });
            }
            Action::Wait { ms, .. } => if !self.loading { self.wait(ms.unwrap_or(300).min(1000), || false); },
            Action::Grid { at, size, go, first, then } => {
                let mut kept = BOARD.lock().unwrap();
                if let (Some(at), Some(size)) = (at, size) {
                    let (a, b) = (self.view.real(at[0], at[1]), self.view.real(at[2], at[3]));
                    let r = [a[0], a[1], b[0], b[1]];
                    if !kept.as_ref().is_some_and(|k| k.same(r, *size)) { *kept = Some(Board::new(r, *size, first.as_deref().unwrap_or("a1"))?) }
                }
                let b = kept.as_mut().ok_or_else(|| anyhow!("Say where the grid is, with \"at\" and \"size\""))?;
                // Moves aren't button presses, so a yes to something else never covers a button under one. The ones waiting in "then" count too.
                for p in b.points(go)?.into_iter().chain(then.values().filter_map(|v| b.points(v).ok()).flatten()) {
                    if let Some(e) = self.view.screen.elements.iter().find(|e| careful(e) && holds(e.rect, p) && !names(self.asked, &e.name)) { return Ok(Next::Ask(format!("Press \"{}\"?", e.name))) }
                }
                return b.play(go, then, &|| self.stopped(), self.tell).map(news)
            }
            Action::Look => {
                // In a game there's nothing to look at until the other side has moved, and then only a square or two is new.
                let mut b = BOARD.lock().unwrap();
                if let Some(b) = b.as_mut().filter(|b| b.moved()) { (self.tell)("Waiting for their move"); return b.wait(&|| self.stopped()).map(news) }
                return Ok(Next::Look)
            }
            Action::Ask { text } => return Ok(Next::Ask(text.clone())),
            Action::Done { say } => return Ok(Next::Done(say.clone().unwrap_or_default())),
            Action::Ignore => return Ok(Next::Ignore),
        }
        Ok(Next::Go)
    }
}

fn news(e: End) -> Next { match e { End::Fine => Next::Go, End::Told(t) => Next::Told(t), End::Lost => Next::Look } }

/// Fit a 0-1000 drawing into the canvas without squashing it.
fn place(line: &[[f64; 2]], b: [i32; 4]) -> Vec<Pt> {
    let (w, h) = ((b[2] - b[0]) as f64, (b[3] - b[1]) as f64);
    let k = w.min(h) * 0.94 / 1000.0;
    let (ox, oy) = (b[0] as f64 + (w - 1000.0 * k) / 2.0, b[1] as f64 + (h - 1000.0 * k) / 2.0);
    line.iter().map(|p| [(ox + p[0].clamp(0.0, 1000.0) * k) as i32, (oy + p[1].clamp(0.0, 1000.0) * k) as i32]).collect()
}

/// Reads one line of the AI's reply. Anything that isn't an action is skipped.
pub fn read(line: &str) -> Option<Action> {
    let l = line.trim().trim_start_matches("```json").trim_start_matches("```").trim_end_matches("```").trim().trim_end_matches(',');
    let l = l.get(l.find('{')?..=l.rfind('}')?)?;
    serde_json::from_str(l).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_yes_is_enough_except_for_something_serious() {
        // Said yes to sending: everything ordinary that follows is covered.
        for n in ["Send", "Post", "Submit", "Remove from list", "Unsubscribe", "Publish", "Continue", "Don't Save"] { assert!(agreed("Yes to \"Send it to Sam?\". Carry on.", n), "{n}") }
        // Money, deleting for good and letting something in are asked about again.
        for n in ["Pay now", "Buy", "Place order", "Delete account", "Allow", "Grant access", "Authorize Spotify", "Allow this app to access your files"] { assert!(!agreed("Yes to \"Send it to Sam?\". Carry on.", n), "{n}") }
        // Unless that was the question.
        assert!(agreed("Yes to \"Press \"Allow\"?\". Carry on.", "Allow") && agreed("Yes to \"Delete the old photos?\". Carry on.", "Delete"));
        for q in ["Shall I pay the £240 invoice to Acme with the Visa card that's saved on this computer now?", "Send £50 to Sam?", "Send money to Sam?", "Empty the Recycle Bin?", "Order the cookies from Tesco?", "Run that command?"] { assert!(serious(q), "{q}") }
        for (q, b) in [("Post it on Facebook?", "Book"), ("Send Sam your PayPal address?", "Pay"), ("Send it to Sam?", "Pay now")] { assert!(!agreed(q, b), "{q} {b}") }
        assert!(agreed("Press \"Pay now\"?", "Pay now") && risky("Confirm payment") && risky("Wipe device"));
        assert!(serious("Give Zoom permission to use the camera?") && !serious("Send it to Sam?") && !serious("Allow all cookies"));
        assert!(admits("Allow") && !admits("Buy") && asked_for("click allow", "Allow") && !asked_for("open the camera page", "Allow"));
    }

    #[test]
    fn reads_moves_on_a_grid() {
        assert!(matches!(read(r#"{"do":"grid","at":[91,93,641,643],"size":[9,9],"go":"c1=4 d1=6"}"#), Some(Action::Grid { at: Some(_), size: Some([9, 9]), .. })));
        assert!(matches!(read(r#"{"do":"grid","then":{"e7>e5":"g1>f3"}}"#), Some(Action::Grid { at: None, then, .. }) if then.len() == 1));
    }

    #[test]
    fn reads_what_the_ai_writes() {
        assert!(matches!(read(r#"{"do":"open","app":"Paint"}"#), Some(Action::Open { .. })));
        assert!(matches!(read(r#"  - {"do":"click","id":"e4"},"#), Some(Action::Click { count: 1, .. })));
        assert!(matches!(read(r#"{"do":"look"}"#), Some(Action::Look)));
        assert!(matches!(read(r#"{"do":"draw","line":[[1,2],[3.5,4]]}"#), Some(Action::Draw { .. })));
        assert!(matches!(read(r#"{"do":"mark","shape":"circle","id":"e4","text":"here"}"#), Some(Action::Mark { .. })));
        assert!(matches!(read(r#"{"do":"mark","text":"hello","at":[100,200,500,300]}"#), Some(Action::Mark { .. })));
        assert!(matches!(read(r#"{"do":"unmark"}"#), Some(Action::Unmark)));
        assert!(read("hint: it is already open").is_none() && read("} {").is_none() && read(r#"{"do":"format disk"}"#).is_none());
    }

    #[test]
    fn asks_before_enter_sends_or_runs_something() {
        for n in ["Add a comment…", "Write a reply", "What's on your mind, Sam?", "Post text", "Message #general"] { assert!(sends(n), "{n}") }
        for n in ["Search messages", "Enter your postcode", "Message ChatGPT", "Address and search bar", "Title", ""] { assert!(!sends(n), "{n}") }
        for a in ["WindowsTerminal", "cmd.exe", "powershell", "Terminal", "iTerm2"] { assert!(terminal(a), "{a}") }
        for a in ["chrome", "notepad", "Commander"] { assert!(!terminal(a), "{a}") }
        for k in ["win+r", "Super+R", "esc win+x", "meta+r"] { assert!(runs(k), "{k}") }
        for k in ["ctrl+r", "win+d", "r", "win+shift+s", "enter"] { assert!(!runs(k), "{k}") }
        assert!(said_run("run npm start in the terminal") && !said_run("show me the running shoes"));
    }

    #[test]
    fn a_yes_covers_only_what_was_asked() {
        assert!(agreed("Yes to \"Press \"Delete file\"?\". Carry on.", "Delete file") && agreed("Yes to \"Send it?\". Carry on.", "Next"));
        assert!(!agreed("Yes to \"Send it?\". Carry on.", "Delete") && !agreed("Yes to \"Press \"Send\"?\". Carry on.", "Send payment to Sam"));
    }

    #[test]
    fn remembers_no_address_that_opens_an_account() {
        for u in ["https://a.com/reset/Ab12", "https://a.com/x?auth=1", "https://a.com/login?next=/", "https://a.com/f?sig=9f", "https://a.com/?ticket=1"] { assert_eq!(safe(u), None, "{u}") }
        for u in ["https://www.youtube.com/watch?v=GoPu6nkS-Qs&list=PLrAXtmErZgOeiKm4sgNOknGvNjby9efdf", "https://a.com/author/sam", "https://www.ticketmaster.co.uk/event", "https://a.com/find?q=a+very+long+search+with+42+words"] { assert_eq!(safe(u).as_deref(), Some(u)) }
        assert_eq!(safe("https://www.google.com/search?q=cats&ei=AbC123dEf456GhI789jKl0mN").as_deref(), Some("https://www.google.com/search?q=cats"));
        assert_eq!(safe("https://a.com/x?s=AbC123dEf456GhI789jKl0mN").as_deref(), Some("https://a.com/x"));
    }

    #[test]
    fn finds_words_inside_pictures() {
        let mut v = View::blank();
        v.screen.area = [0, 0, 1920, 1080];
        let w = |s: &str, x: i32, y: i32| (s.to_string(), [x, y, x + 60, y + 30]);
        let text = [w("PRICELESS", 1600, 400), w("10", 1150, 420), w("MINUTE", 1150, 480), w("PASTA", 1160, 530), w("PASTA", 1150, 900), w("RECIPE", 1165, 560), w("GORDON", 1100, 290), w("GORDON", 1100, 690)];
        let text = [vec![w("SUBSCRIBE", 300, 300)], text.to_vec()];
        let p = v.spot("play the video that says priceless", &text).unwrap();
        assert!((p[0] - 1630).abs() < 40 && (p[1] - 415).abs() < 40, "{p:?}");
        let p = v.spot("click on the ten minute pasta recipe", &text).unwrap();
        assert!((1100..1250).contains(&p[0]) && (400..600).contains(&p[1]), "{p:?}");
        // Two places say it, so the AI has to choose.
        assert_eq!(v.spot("play the video that says gordon", &text), None);
        assert_eq!(v.spot("play the red one", &text), None);
        // Nothing that can't be undone is clicked without the AI asking first.
        assert_eq!(v.spot("click buy now", &[vec![w("Buy", 400, 400), w("now", 470, 400)]]), None);
    }

    #[test]
    fn asks_before_the_things_you_cannot_undo() {
        for n in ["Send", "Send (Ctrl+Enter)", "Delete", "Place your order", "Buy now", "Post"] { assert!(risky(n), "{n}") }
        for n in ["Blog post about trains and how they work in the snow", "Close", "Address and search bar", "Search"] { assert!(!risky(n), "{n}") }
        let e = |kind, name: &str| Element { id: String::new(), kind, name: name.into(), value: String::new(), selected: false, rect: [0; 4], handle: os::nothing() };
        for n in ["Confirm and pay £20", "Yes, delete it", "Send message"] { assert!(careful(&e("button", n)), "{n}") }
        assert!(!careful(&e("item", "Train order form.pdf")) && careful(&e("item", "Delete")) && grave("Confirm and pay £20"));
        assert!(!careful(&e("link", "Why I had to delete my channel")) && !careful(&e("button", "Play video")));
        for k in ["enter", "ctrl+return", "Tab Enter", "numpadenter"] { assert!(enters(k), "{k}") }
        assert!(!enters("ctrl+s") && !enters("tab"));
        assert!(asked_for("send it to sam", "Send") && !asked_for("write to sam", "Send") && !asked_for("buy it", "Buy now"));
    }

    #[test]
    fn tells_the_ai_about_the_likeliest_controls() {
        let e = |i: usize, kind, name: &str| Element { id: format!("e{i}"), kind, name: name.into(), value: String::new(), selected: false, rect: [0, i as i32 * 10, 50, i as i32 * 10 + 8], handle: os::nothing() };
        let mut all: Vec<Element> = (0..60).map(|i| e(i, "link", "Something")).collect();
        all.push(e(60, "link", "Peru travel guide"));
        all.push(e(61, "edit", "Message"));
        let (v, left) = likely(&all, "play the peru one");
        assert_eq!((v.len(), left), (40, 22));
        assert!(v.iter().any(|e| e.id == "e60") && v.iter().any(|e| e.id == "e61") && v[0].id == "e0");
        assert_eq!(likely(&all, "close all tabs but this").1, 0);
        assert_eq!(likely(&all, "").0.len(), 62);
    }

    #[test]
    fn finds_controls_by_name() {
        assert_eq!(fit("Don't save", "Don’t Save"), Some(0));
        assert!(fit("Save", "Save as...") < fit("Save", "Do not save") && fit("Save", "Unsaved").is_none() && fit("", "Save").is_none());
        assert!(matches!(read(r#"{"do":"click","name":"Don't Save"}"#), Some(Action::Click { name: Some(_), id: None, .. })));
    }

    #[test]
    fn knows_where_enter_sends() {
        assert!(messaging("Sam - WhatsApp", "chrome") && messaging("general", "Discord") && !messaging("Untitled - Notepad", "notepad"));
        assert!(said_send("tell sam I'm on my way") && !said_send("write a note to sam"));
    }

    #[test]
    fn finds_colours_and_the_middle_of_shapes() {
        // A big box of the current colour on the left, the palette's own on the right.
        let (w, h) = (100, 40);
        let mut px = vec![255u8; (w * h * 4) as usize];
        for (l, r) in [(5, 25), (70, 82)] { for y in 10..30 { for x in l..r { let i = ((y * w + x) * 4) as usize; px[i..i + 3].copy_from_slice(&[36, 28, 237]) } } }
        let p = patch(w, h, &px, [237, 28, 36], true).unwrap();
        assert!((70..82).contains(&p[0]) && (10..30).contains(&p[1]), "{p:?}");
        assert!(patch(w, h, &px, [237, 28, 36], false).unwrap()[0] < 25);
        assert_eq!(patch(w, h, &px, [0, 162, 232], true), None);
        // The middle of this L is outside it.
        let l = [[0, 0], [30, 0], [30, 170], [200, 170], [200, 200], [0, 200], [0, 0]];
        let [x, y] = inside(&l).unwrap();
        assert!(x < 30 || y > 170, "{x} {y}");
        assert_eq!(inside(&[[0, 0], [50, 50], [0, 0]]), None);
    }

    #[test]
    fn drawings_keep_their_shape() {
        let p = place(&[[0.0, 0.0], [1000.0, 1000.0]], [100, 100, 1100, 600]);
        assert_eq!(p[1][0] - p[0][0], p[1][1] - p[0][1]);
        assert!(p[0][0] >= 100 && p[1][0] <= 1100 && p[0][1] >= 100 && p[1][1] <= 600);
    }
}
