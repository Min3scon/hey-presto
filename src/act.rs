//! The short list of things Presto can do, and doing them safely.
use crate::os::{self, Element, Pt, Screen};
use anyhow::{Result, anyhow, bail};
use serde::Deserialize;
use std::{sync::atomic::{AtomicBool, Ordering}, thread::sleep, time::{Duration, Instant}};

fn one() -> u8 { 1 }

#[derive(Deserialize, Debug, Clone)]
#[serde(tag = "do", rename_all = "lowercase")]
pub enum Action {
    Open { app: String },
    Url { url: String },
    Focus { window: String },
    Play { channel: Option<String>, search: Option<String> },
    Click { id: Option<String>, name: Option<String>, x: Option<f64>, y: Option<f64>, #[serde(default = "one")] count: u8, #[serde(default)] right: bool },
    Type { text: String, #[serde(default)] enter: bool, id: Option<String> },
    Key { keys: String },
    Draw { line: Vec<[f64; 2]> },
    Drag { from: [f64; 2], to: [f64; 2] },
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

/// What the AI is told about the screen. Its coordinates are pixels of a picture 1280 wide.
pub struct View { pub screen: Screen, pub scale: f64 }

pub const WIDE: i32 = 1280;

impl View {
    pub fn now() -> Self {
        let mut screen = os::look();
        let scale = (screen.area[2] - screen.area[0]) as f64 / WIDE as f64;
        // The nearest things matter most; a long page would only slow the AI down.
        screen.elements.truncate(160);
        for (i, e) in screen.elements.iter_mut().enumerate() { e.id = format!("e{}", i + 1) }
        Self { screen, scale }
    }

    fn real(&self, x: f64, y: f64) -> Pt {
        [self.screen.area[0] + (x * self.scale) as i32, self.screen.area[1] + (y * self.scale) as i32]
    }

    /// `all` lists the front window's controls too. They slow the AI down by about half a second, so leave them out when they can't matter.
    pub fn describe(&self, all: bool) -> String {
        let short = |s: &str, n: usize| s.replace(['\n', '\r', '"'], " ").chars().take(n).collect::<String>();
        let a = self.screen.area;
        let mut t = format!("SCREEN {}x{}\nWINDOWS (* is in front):\n", WIDE, ((a[3] - a[1]) as f64 / self.scale) as i32);
        for w in self.screen.windows.iter().take(14) { t += &format!("{}\"{}\" ({})\n", if w.front { "*" } else { "" }, short(&w.title, 90), w.app) }
        if !all { return t + "(Controls left out. Use \"look\" if you need them.)\n" }
        t += "CONTROLS in the front window:\n";
        let mut tab = [0; 4];
        for e in &self.screen.elements {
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
        t
    }

    /// The screen as a JPEG, in the same pixels the AI is told about.
    pub fn picture(&self) -> Option<Vec<u8>> {
        let (w, h, px) = os::pixels(self.screen.area, WIDE)?;
        let rgb: Vec<u8> = px.chunks_exact(4).flat_map(|p| [p[2], p[1], p[0]]).collect();
        let mut out = vec![];
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 70).encode(&rgb, w as u32, h as u32, image::ExtendedColorType::Rgb8).ok()?;
        Some(out)
    }

    fn find(&self, id: &str) -> Result<&Element> {
        self.screen.elements.iter().find(|e| e.id == id).ok_or_else(|| anyhow!("That control is no longer there"))
    }
}

#[derive(Debug, PartialEq)]
pub enum Next { Go, Look, Ask(String), Done(String), Ignore }

pub struct Doer<'a> {
    pub view: &'a View,
    pub stop: &'a AtomicBool,
    /// Where the action is happening, for the on-screen pointer.
    pub point: &'a dyn Fn(Pt),
    /// The user has said yes to the risky step, or asked for it in plain words.
    pub allowed: bool,
    pub canvas: Option<[i32; 4]>,
    /// Title of the video just put on.
    pub playing: String,
}

const RISKY: &[&str] = &["send", "post", "pay", "buy", "purchase", "order", "delete", "publish", "transfer", "checkout", "submit", "unsubscribe", "remove", "empty", "tweet", "book", "donate", "erase", "format"];

/// Buttons whose names start or end with one of these words can't be undone.
pub fn risky(name: &str) -> bool {
    let n = name.to_lowercase();
    let w: Vec<&str> = n.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect();
    w.len() <= 6 && (w.first().is_some_and(|x| RISKY.contains(x)) || w.last().is_some_and(|x| RISKY.contains(x)) || n.contains("place order") || n.contains("place your order"))
}

/// A name without the things that vary: case, curly quotes, menu dots and shortcut marks.
fn plain(s: &str) -> String { s.to_lowercase().replace('’', "'").chars().filter(|c| c.is_alphanumeric() || matches!(c, ' ' | '\'')).collect::<String>().split_whitespace().collect::<Vec<_>>().join(" ") }

/// How well a control's name fits the one asked for. Lower is better, and 0 is exact.
fn fit(want: &str, name: &str) -> Option<usize> {
    let (w, n) = (plain(want), plain(name));
    if w.is_empty() || n.is_empty() { return None }
    if w == n { return Some(0) }
    format!(" {n} ").contains(&format!(" {w} ")).then(|| n.len() + if n.starts_with(&w) { 0 } else { 100 })
}

fn named(want: &str, all: Vec<Element>) -> Option<Element> {
    all.into_iter().filter_map(|e| Some((fit(want, &e.name)?, e))).min_by_key(|x| x.0).map(|x| x.1)
}

/// Did the user's own words ask for this kind of step?
pub fn asked_for(said: &str, name: &str) -> bool {
    let said = said.to_lowercase();
    let n = name.to_lowercase();
    RISKY.iter().any(|r| n.contains(r) && said.split(|c: char| !c.is_alphanumeric()).any(|w| w == *r)) && !["pay", "buy", "purchase", "order", "transfer", "checkout", "donate", "book"].iter().any(|m| n.contains(m))
}

/// Is this somewhere that pressing Enter sends a message to people?
fn messaging(title: &str, app: &str) -> bool {
    let t = format!("{} {}", title, app).to_lowercase();
    ["whatsapp", "discord", "messenger", "telegram", "slack", "teams", "signal", "imessage", "messages", "instagram", "gmail", "outlook", "snapchat"].iter().any(|n| t.split(|c: char| !c.is_alphanumeric()).any(|w| w == *n))
}

/// Did the user plainly say to send something?
pub fn said_send(said: &str) -> bool {
    said.to_lowercase().split(|c: char| !c.is_alphanumeric()).any(|w| ["send", "message", "text", "tell", "reply", "post", "email"].contains(&w))
}

impl Doer<'_> {
    fn stopped(&self) -> bool { self.stop.load(Ordering::Relaxed) }

    fn wait(&self, ms: u64, mut f: impl FnMut() -> bool) -> bool {
        let end = Instant::now() + Duration::from_millis(ms);
        while Instant::now() < end && !self.stopped() {
            if f() { return true }
            sleep(Duration::from_millis(40));
        }
        false
    }

    pub fn run(&mut self, a: &Action) -> Result<Next> {
        if self.stopped() { bail!("Stopped") }
        // In a chat or an email, Enter can send something that can't be taken back.
        let enter = match a { Action::Type { enter, .. } => *enter, Action::Key { keys } => keys.to_lowercase().ends_with("enter"), _ => false };
        if enter && !self.allowed && os::windows().iter().any(|w| w.front && messaging(&w.title, &w.app)) {
            if let Action::Type { text, id, .. } = a { self.run(&Action::Type { text: text.clone(), id: id.clone(), enter: false })?; }
            return Ok(Next::Ask("Send it?".into()));
        }
        match a {
            Action::Open { app } => { self.canvas = None; os::open_app(app)? }
            Action::Url { url } => {
                if !(url.starts_with("https://") || url.starts_with("http://")) || url.contains(char::is_whitespace) { bail!("That isn't a web address") }
                os::open_url(url)?
            }
            Action::Play { channel: Some(c), .. } => { let (u, title) = crate::tube::latest(c)?; os::open_url(&u)?; self.playing = title }
            Action::Play { search: Some(s), .. } => os::open_url(&crate::tube::top(s)?)?,
            Action::Play { .. } => bail!("The AI didn't say what to play"),
            Action::Focus { window } => { self.canvas = None; os::focus(window)? }
            Action::Click { id: Some(id), count, right, .. } => {
                let e = self.view.find(id)?;
                if !self.allowed && risky(&e.name) { return Ok(Next::Ask(format!("Press \"{}\"?", e.name))) }
                let c = [(e.rect[0] + e.rect[2]) / 2, (e.rect[1] + e.rect[3]) / 2];
                (self.point)(c);
                if *right || *count > 1 || matches!(e.kind, "edit" | "document") || !os::press(&e.handle) { os::click(c, *count, *right) }
            }
            Action::Click { name: Some(want), count, right, .. } => {
                let mut found = None;
                self.wait(4000, || { found = named(want, os::look().elements); found.is_some() });
                let e = found.ok_or_else(|| anyhow!("There's nothing called \"{want}\" on screen"))?;
                // Being allowed to press "Send" doesn't stretch to "Send payment".
                if risky(&e.name) && !(self.allowed && plain(&e.name) == plain(want)) { return Ok(Next::Ask(format!("Press \"{}\"?", e.name))) }
                let c = [(e.rect[0] + e.rect[2]) / 2, (e.rect[1] + e.rect[3]) / 2];
                (self.point)(c);
                if *right || *count > 1 || matches!(e.kind, "edit" | "document") || !os::press(&e.handle) { os::click(c, *count, *right) }
            }
            Action::Click { x: Some(x), y: Some(y), count, right, .. } => {
                let p = self.view.real(*x, *y);
                if let Some(e) = self.view.screen.elements.iter().find(|e| risky(&e.name) && e.rect[0] <= p[0] && p[0] <= e.rect[2] && e.rect[1] <= p[1] && p[1] <= e.rect[3]) {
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
                os::type_text(text);
                if *enter { os::keys("enter")? }
            }
            Action::Key { keys } => {
                // The Run box and similar would let text on a web page turn into a program.
                if matches!(keys.to_lowercase().as_str(), "win+r" | "win+x") { bail!("That shortcut is blocked") }
                os::keys(keys)?
            }
            Action::Draw { line } => {
                let mut b = self.canvas;
                if b.is_none() { self.wait(6000, || { b = os::canvas(); b.is_some() }); self.canvas = b; }
                let b = b.ok_or_else(|| anyhow!("Couldn't find anywhere to draw"))?;
                let pts = place(line, b);
                os::stroke(&pts, |p| { (self.point)(p); !self.stopped() })?
            }
            Action::Drag { from, to } => {
                let pts = [self.view.real(from[0], from[1]), self.view.real(to[0], to[1])];
                os::stroke(&pts, |p| { (self.point)(p); !self.stopped() })?
            }
            Action::Scroll { by } => os::scroll((*by).clamp(-40, 40)),
            Action::Close { id: Some(id), .. } => {
                let e = self.view.find(id)?;
                (self.point)([(e.rect[0] + e.rect[2]) / 2, (e.rect[1] + e.rect[3]) / 2]);
                if e.kind == "tab" { os::close_tab(&e.handle)? } else if !os::press(&e.handle) { os::click([(e.rect[0] + e.rect[2]) / 2, (e.rect[1] + e.rect[3]) / 2], 1, false) }
            }
            Action::Close { window, .. } => os::close_window(window.as_deref())?,
            Action::Window { how } => os::show(how)?,
            Action::Volume { to, by } => { os::volume(*to, *by)?; }
            Action::Wait { r#for: Some(text), ms } => {
                let t = text.to_lowercase();
                self.wait(ms.unwrap_or(4000).min(15_000), || {
                    let s = os::look();
                    s.windows.iter().any(|w| w.front && w.title.to_lowercase().contains(&t)) || s.elements.iter().any(|e| e.name.to_lowercase().contains(&t))
                });
            }
            Action::Wait { ms, .. } => { self.wait(ms.unwrap_or(300).min(5000), || false); }
            Action::Look => return Ok(Next::Look),
            Action::Ask { text } => return Ok(Next::Ask(text.clone())),
            Action::Done { say } => return Ok(Next::Done(say.clone().unwrap_or_default())),
            Action::Ignore => return Ok(Next::Ignore),
        }
        Ok(Next::Go)
    }
}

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
    fn reads_what_the_ai_writes() {
        assert!(matches!(read(r#"{"do":"open","app":"Paint"}"#), Some(Action::Open { .. })));
        assert!(matches!(read(r#"  - {"do":"click","id":"e4"},"#), Some(Action::Click { count: 1, .. })));
        assert!(matches!(read(r#"{"do":"look"}"#), Some(Action::Look)));
        assert!(matches!(read(r#"{"do":"draw","line":[[1,2],[3.5,4]]}"#), Some(Action::Draw { .. })));
        assert!(read("hint: it is already open").is_none() && read("} {").is_none() && read(r#"{"do":"format disk"}"#).is_none());
    }

    #[test]
    fn asks_before_the_things_you_cannot_undo() {
        for n in ["Send", "Send (Ctrl+Enter)", "Delete", "Place your order", "Buy now", "Post"] { assert!(risky(n), "{n}") }
        for n in ["Blog post about trains and how they work in the snow", "Close", "Address and search bar", "Search"] { assert!(!risky(n), "{n}") }
        assert!(asked_for("send it to sam", "Send") && !asked_for("write to sam", "Send") && !asked_for("buy it", "Buy now"));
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
    fn drawings_keep_their_shape() {
        let p = place(&[[0.0, 0.0], [1000.0, 1000.0]], [100, 100, 1100, 600]);
        assert_eq!(p[1][0] - p[0][0], p[1][1] - p[0][1]);
        assert!(p[0][0] >= 100 && p[1][0] <= 1100 && p[0][1] >= 100 && p[1][1] <= 600);
    }
}
