//! What Hey Presto looks like. Drawn by hand into a picture, so there is no UI toolkit to load.
use ab_glyph::{Font, FontRef, PxScale, ScaleFont};
use tiny_skia::{Color, FillRule, LineCap, Paint, PathBuilder, Pixmap, PremultipliedColorU8, Stroke, Transform};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Mode { Idle, Hearing, Working, Done, Ask, Problem }

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Hit { Power, Settings, Yes, No, Stop, Account(usize), Connect(usize), First(usize), More, Smaller, Bigger, NameOnly, Mic, Quit }

/// `at` is its place in the list of accounts.
#[derive(Clone, PartialEq)]
pub struct Row { pub at: usize, pub name: String, pub state: String, pub on: bool, pub ready: bool, pub button: &'static str }

#[derive(Clone)]
pub struct Ui {
    pub on: bool,
    pub loading: bool,
    pub mode: Mode,
    pub text: String,
    /// Small text on the right, such as how long it took.
    pub note: String,
    pub level: f32,
    pub panel: bool,
    /// The panel shows the AIs that could be added, in place of the ones that are set up.
    pub more: bool,
    pub rows: Vec<Row>,
    pub size: f32,
    pub name_only: bool,
    pub mic: String,
}

pub struct Painted { pub pix: Pixmap, pub hits: Vec<([f32; 4], Hit)>, pub on: bool }

const INK: [u8; 3] = [0x17, 0x15, 0x12];
const LIFT: [u8; 3] = [0x2B, 0x28, 0x23];
const PAPER: [u8; 3] = [0xF7, 0xF3, 0xEA];
const DIM: [u8; 3] = [0xA8, 0xA1, 0x94];
const FLAME: [u8; 3] = [0xFF, 0x73, 0x3C];

/// Plain, strong and handwriting.
fn fonts() -> &'static [FontRef<'static>; 3] {
    static F: std::sync::OnceLock<[FontRef; 3]> = std::sync::OnceLock::new();
    F.get_or_init(|| [&include_bytes!("../assets/text.ttf")[..], &include_bytes!("../assets/strong.ttf")[..], &include_bytes!("../assets/hand.ttf")[..]].map(|f| FontRef::try_from_slice(f).unwrap()))
}

pub struct Pen { pub pix: Pixmap, k: f32, hits: Vec<([f32; 4], Hit)> }

fn paint(c: [u8; 3], a: f32) -> Paint<'static> {
    let mut p = Paint { anti_alias: true, ..Default::default() };
    p.set_color(Color::from_rgba(c[0] as f32 / 255.0, c[1] as f32 / 255.0, c[2] as f32 / 255.0, a).unwrap());
    p
}

/// `face` is which font, or whether it's the strong one.
pub fn width(s: &str, size: f32, face: impl Into<usize>) -> f32 {
    let f = fonts()[face.into()].as_scaled(PxScale::from(size));
    let mut last = None;
    s.chars().map(|c| { let g = f.glyph_id(c); let w = f.h_advance(g) + last.map_or(0.0, |l| f.kern(l, g)); last = Some(g); w }).sum()
}

/// Breaks text into lines that fit.
pub fn wrap(s: &str, size: f32, strong: impl Into<usize> + Copy, max: f32) -> Vec<String> {
    let mut v: Vec<String> = vec![];
    for w in s.split_whitespace() {
        match v.last_mut() {
            Some(l) if width(&format!("{l} {w}"), size, strong) <= max => { l.push(' '); l.push_str(w) }
            _ => v.push(w.into()),
        }
    }
    if v.is_empty() { v.push(String::new()) }
    v
}

impl Pen {
    pub fn new(w: f32, h: f32, k: f32) -> Self {
        Self { pix: Pixmap::new((w * k).ceil() as u32, (h * k).ceil() as u32).unwrap(), k, hits: vec![] }
    }

    fn round(&mut self, x: f32, y: f32, w: f32, h: f32, r: f32, c: [u8; 3], a: f32) {
        let r = r.min(w / 2.0).min(h / 2.0);
        let q = r * 0.5523;
        let mut p = PathBuilder::new();
        p.move_to(x + r, y);
        p.line_to(x + w - r, y); p.cubic_to(x + w - r + q, y, x + w, y + r - q, x + w, y + r);
        p.line_to(x + w, y + h - r); p.cubic_to(x + w, y + h - r + q, x + w - r + q, y + h, x + w - r, y + h);
        p.line_to(x + r, y + h); p.cubic_to(x + r - q, y + h, x, y + h - r + q, x, y + h - r);
        p.line_to(x, y + r); p.cubic_to(x, y + r - q, x + r - q, y, x + r, y);
        p.close();
        if let Some(p) = p.finish() { self.pix.fill_path(&p, &paint(c, a), FillRule::Winding, Transform::from_scale(self.k, self.k), None); }
    }

    pub fn line(&mut self, pts: &[(f32, f32)], w: f32, c: [u8; 3], a: f32) {
        let mut p = PathBuilder::new();
        for (i, q) in pts.iter().enumerate() { if i == 0 { p.move_to(q.0, q.1) } else { p.line_to(q.0, q.1) } }
        if let Some(p) = p.finish() { self.pix.stroke_path(&p, &paint(c, a), &Stroke { width: w, line_cap: LineCap::Round, ..Default::default() }, Transform::from_scale(self.k, self.k), None); }
    }

    /// Draws one line of text with its middle at `cy`. Returns its width.
    pub fn text(&mut self, s: &str, x: f32, cy: f32, size: f32, face: impl Into<usize>, c: [u8; 3]) -> f32 {
        let face = &fonts()[face.into()];
        let f = face.as_scaled(PxScale::from(size * self.k));
        // Centre on the height of capital letters, which is what the eye lines up.
        let base = cy * self.k + f.ascent() * 0.36;
        let (mut at, mut last) = (x * self.k, None);
        let (w, h) = (self.pix.width() as i32, self.pix.height() as i32);
        for ch in s.chars() {
            let g = f.glyph_id(ch);
            if let Some(l) = last { at += f.kern(l, g) }
            last = Some(g);
            if let Some(o) = f.outline_glyph(g.with_scale_and_position(PxScale::from(size * self.k), ab_glyph::point(at, base))) {
                let b = o.px_bounds();
                let px = self.pix.pixels_mut();
                o.draw(|gx, gy, cov| {
                    let (ax, ay) = (b.min.x as i32 + gx as i32, b.min.y as i32 + gy as i32);
                    if ax < 0 || ay < 0 || ax >= w || ay >= h { return }
                    let d = &mut px[(ay * w + ax) as usize];
                    let a = cov.min(1.0);
                    let mix = |s: u8, d: u8| (s as f32 * a + d as f32 * (1.0 - a)).round() as u8;
                    let al = mix(255, d.alpha());
                    *d = PremultipliedColorU8::from_rgba(mix(c[0], d.red()).min(al), mix(c[1], d.green()).min(al), mix(c[2], d.blue()).min(al), al).unwrap();
                });
            }
            at += f.h_advance(g);
        }
        at / self.k - x
    }

    fn hit(&mut self, x: f32, y: f32, w: f32, h: f32, hit: Hit) {
        self.hits.push(([x * self.k, y * self.k, (x + w) * self.k, (y + h) * self.k], hit));
    }

    fn button(&mut self, s: &str, right: f32, cy: f32, size: f32, main: bool, hit: Hit) -> f32 {
        let w = width(s, size, true) + size * 1.5;
        let h = size * 2.1;
        self.round(right - w, cy - h / 2.0, w, h, h / 2.0, if main { FLAME } else { LIFT }, 1.0);
        self.text(s, right - w + size * 0.75, cy, size, true, if main { INK } else { PAPER });
        self.hit(right - w, cy - h / 2.0, w, h, hit);
        w
    }

    fn switch(&mut self, right: f32, cy: f32, on: bool, hit: Hit) {
        let (w, h) = (46.0, 26.0);
        self.round(right - w, cy - h / 2.0, w, h, h / 2.0, if on { FLAME } else { LIFT }, 1.0);
        self.round(if on { right - h + 3.0 } else { right - w + 3.0 }, cy - h / 2.0 + 3.0, h - 6.0, h - 6.0, h, if on { INK } else { DIM }, 1.0);
        self.hit(right - w - 6.0, cy - 20.0, w + 12.0, 40.0, hit);
    }
}

fn power(p: &mut Pen, cx: f32, cy: f32, r: f32, c: [u8; 3]) {
    let arc: Vec<_> = (0..=28).map(|i| { let a = (-55.0 + 290.0 * i as f32 / 28.0f32).to_radians(); (cx + r * a.cos(), cy + r * a.sin()) }).collect();
    p.line(&arc, r * 0.3, c, 1.0);
    p.line(&[(cx, cy - r * 1.12), (cx, cy - r * 0.15)], r * 0.3, c, 1.0);
}

pub const PANEL: f32 = 600.0;

const ROW: f32 = 44.0;

/// `k` is how many real pixels one design pixel takes on this screen, and `room` is how many the screen is high.
/// An answer rather than a label. It's set smaller, so it all fits.
pub fn long(text: &str) -> bool { text.len() > 90 }

pub fn paint_all(u: &Ui, k: f32, room: f32) -> Painted {
    let k = k * u.size;
    let big = 27.0;
    let calm = u.mode == Mode::Idle;
    let shown = match (u.on, u.loading, calm) {
        (_, true, _) => "Getting ready",
        (false, _, true) => "Off",
        (true, _, true) => "Listening",
        _ => &u.text,
    };
    let ask = u.mode == Mode::Ask;
    let max = 620.0;
    let answer = u.mode == Mode::Done && long(shown);
    let (big, bold, step, most) = if answer { (23.0, false, 30.0, 8) } else { (big, true, 33.0, 3) };
    let mut lines = wrap(shown, big, bold, max);
    if lines.len() > most { let n = lines.len() - most; if u.mode == Mode::Hearing { lines.drain(..n); } else { lines.truncate(most); lines[most - 1].push('…') } }
    let tw = lines.iter().map(|l| width(l, big, bold)).fold(0.0, f32::max);
    let note_w = if u.note.is_empty() || calm || answer { 0.0 } else { width(&u.note, 18.0, false) + 18.0 };
    let extra = if ask { width("Yes", 20.0, true) + width("No", 20.0, true) + 60.0 + 26.0 } else if u.mode == Mode::Working { 88.0 } else { 0.0 };
    let bar_h = 64.0 + (lines.len() as f32 - 1.0) * step;
    let bar_w = (66.0 + tw + note_w + extra + 58.0).max(196.0);
    let rows: Vec<&Row> = u.rows.iter().filter(|r| r.ready != u.more).collect();
    let panel_h = 76.0 + rows.len() as f32 * ROW + if u.more { 56.0 } else { ROW + 26.0 + 3.0 * ROW + 70.0 };
    let w = if u.panel { bar_w.max(PANEL) } else { bar_w } + 24.0;
    let h = bar_h + 24.0 + if u.panel { panel_h + 10.0 } else { 0.0 };
    // The settings shrink to fit a small screen, so Quit is always in reach.
    let k = if u.panel { k.min(room / h) } else { k };
    let mut p = Pen::new(w, h, k);

    // Soft edge so it reads on any background.
    let x = (w - bar_w) / 2.0;
    let shade = |p: &mut Pen, x: f32, y: f32, w: f32, h: f32, r: f32| for i in 0..14 { let g = i as f32 * 0.8; p.round(x - g, y - g + 2.0, w + g * 2.0, h + g * 2.0, r + g, [0, 0, 0], 0.022) };
    shade(&mut p, x, 10.0, bar_w, bar_h, 32.0);
    p.round(x, 10.0, bar_w, bar_h, 32.0, INK, 0.97);

    // Power button. It swells a little with your voice.
    let (cx, cy) = (x + 32.0, 10.0 + bar_h / 2.0);
    if u.on {
        let r = 19.0 + if u.mode == Mode::Hearing { u.level * 7.0 } else { 0.0 };
        if r > 19.5 { p.round(cx - r, cy - r, r * 2.0, r * 2.0, r, FLAME, 0.35) }
        p.round(cx - 19.0, cy - 19.0, 38.0, 38.0, 19.0, FLAME, 1.0);
        power(&mut p, cx, cy + 0.5, 8.5, INK);
    } else {
        p.round(cx - 19.0, cy - 19.0, 38.0, 38.0, 19.0, LIFT, 1.0);
        power(&mut p, cx, cy + 0.5, 8.5, PAPER);
    }
    p.hit(x, 10.0, 60.0, bar_h, Hit::Power);

    let top = cy - (lines.len() as f32 - 1.0) * step / 2.0;
    let tint = if calm { DIM } else if u.mode == Mode::Problem { FLAME } else { PAPER };
    for (i, l) in lines.iter().enumerate() { p.text(l, x + 64.0, top + i as f32 * step, big, bold, tint); }
    let mut right = x + bar_w - 20.0;
    // Settings: two sliders.
    for (dy, dot) in [(-5.0, 6.0), (5.0, -6.0)] {
        p.line(&[(right - 20.0, cy + dy), (right, cy + dy)], 2.4, DIM, 1.0);
        p.round(right - 10.0 + dot - 4.0, cy + dy - 4.0, 8.0, 8.0, 4.0, if u.panel { FLAME } else { PAPER }, 1.0);
    }
    p.hit(right - 32.0, 10.0, 52.0, bar_h, Hit::Settings);
    right -= 38.0;
    if ask {
        right -= p.button("No", right, cy, 20.0, false, Hit::No) + 8.0;
        p.button("Yes", right, cy, 20.0, true, Hit::Yes);
    } else if u.mode == Mode::Working {
        right -= p.button("Stop", right, cy, 18.0, false, Hit::Stop);
        if note_w > 0.0 { p.text(&u.note, right - note_w + 4.0, cy, 18.0, false, DIM); }
    } else if note_w > 0.0 {
        p.text(&u.note, right - note_w + 14.0, cy, 18.0, false, DIM);
    }

    if u.panel {
        let (px, mut y) = ((w - PANEL) / 2.0, bar_h + 20.0);
        shade(&mut p, px, y, PANEL, panel_h, 26.0);
        p.round(px, y, PANEL, panel_h, 26.0, INK, 0.98);
        let (l, r) = (px + 28.0, px + PANEL - 28.0);
        p.text(if u.more { "Add an AI" } else { "AI accounts" }, l, y + 36.0, 22.0, true, PAPER);
        let hint = "Used from the top down";
        if u.more { p.button("Back", r, y + 36.0, 16.0, false, Hit::More); } else { p.text(hint, r - width(hint, 16.0, false), y + 36.0, 16.0, false, DIM); }
        y += 64.0;
        for (i, row) in rows.iter().enumerate() {
            let c = y + ROW / 2.0;
            p.text(&row.name, l, c, 20.0, true, if row.on || u.more { PAPER } else { DIM });
            p.text(&row.state, l + 132.0, c, if u.more { 16.0 } else { 17.0 }, false, if row.state == "Ready" { PAPER } else { DIM });
            let mut at = r;
            if !u.more { p.switch(r, c, row.on, Hit::Account(row.at)); at -= 62.0 }
            if !row.button.is_empty() { at -= p.button(row.button, at, c, 16.0, false, Hit::Connect(row.at)) + 8.0 }
            if i > 0 && !u.more { p.button("Use first", at, c, 16.0, false, Hit::First(row.at)); }
            y += ROW;
        }
        if u.more {
            p.text("Whichever you use gets your words and a picture of your screens", l, y + 24.0, 16.0, false, DIM);
            return Painted { pix: p.pix, hits: p.hits, on: u.on }
        }
        p.text("Add a free AI", l, y + ROW / 2.0, 20.0, true, PAPER);
        p.button("Show", r, y + ROW / 2.0, 16.0, rows.is_empty(), Hit::More);
        y += ROW;
        p.line(&[(l, y + 13.0), (r, y + 13.0)], 1.0, LIFT, 1.0);
        y += 26.0;
        p.text("Text size", l, y + ROW / 2.0, 20.0, true, PAPER);
        let used = p.button("+", r, y + ROW / 2.0, 18.0, false, Hit::Bigger);
        p.button("−", r - used - 8.0, y + ROW / 2.0, 18.0, false, Hit::Smaller);
        y += ROW;
        p.text("Only answer to \"Presto\"", l, y + ROW / 2.0, 20.0, true, PAPER);
        p.switch(r, y + ROW / 2.0, u.name_only, Hit::NameOnly);
        y += ROW;
        p.text("Microphone", l, y + ROW / 2.0, 20.0, true, PAPER);
        let used = p.button("Change", r, y + ROW / 2.0, 16.0, false, Hit::Mic);
        let mut m = u.mic.clone();
        while width(&m, 16.0, false) > PANEL - 56.0 - 140.0 - used - 16.0 { m.pop(); }
        p.text(&m, l + 132.0, y + ROW / 2.0, 16.0, false, DIM);
        y += ROW;
        p.button("Quit Hey Presto", r, y + 36.0, 17.0, false, Hit::Quit);
        p.text("Say \"stop\" or press Esc to stop a job", l, y + 36.0, 16.0, false, DIM);
    }
    Painted { pix: p.pix, hits: p.hits, on: u.on }
}

/// The app's icon, from the same shapes as the bar. Grey when it isn't listening.
pub fn icon(n: u32, on: bool) -> Pixmap {
    let mut p = Pen::new(n as f32, n as f32, 1.0);
    let (m, w) = (n as f32 / 2.0, n as f32);
    // Too small for the dark tile to be anything but a smudge.
    let disc = if n > 48 { p.round(0.0, 0.0, w, w, w * 0.23, INK, 1.0); w * 0.34 } else { w * 0.5 };
    p.round(m - disc, m - disc, disc * 2.0, disc * 2.0, disc, if on { FLAME } else { DIM }, 1.0);
    power(&mut p, m, m + disc * 0.06, disc * 0.44, INK);
    p.pix
}

/// The pointer shown where Presto is working, so your own mouse stays yours.
pub fn pointer(k: f32) -> Pixmap {
    let mut p = Pen::new(40.0, 40.0, k);
    let shape = [(8.0, 5.0), (8.0, 29.0), (14.6, 23.4), (24.6, 22.6), (8.0, 5.0)];
    let mut b = PathBuilder::new();
    for (i, q) in shape.iter().enumerate() { if i == 0 { b.move_to(q.0, q.1) } else { b.line_to(q.0, q.1) } }
    b.close();
    p.line(&shape, 5.0, PAPER, 1.0);
    if let Some(b) = b.finish() { p.pix.fill_path(&b, &paint(FLAME, 1.0), FillRule::Winding, Transform::from_scale(k, k), None); }
    p.pix
}

#[cfg(test)]
mod tests {
    use super::*;

    pub fn sample(mode: Mode, text: &str, panel: bool) -> Ui {
        let row = |at, n: &str, s: &str, ready, button| Row { at, name: n.into(), state: s.into(), on: true, ready, button };
        let add = |at, n: &str, button| row(at, n, crate::services::about(n), false, button);
        Ui { on: true, loading: false, mode, text: text.into(), note: "ChatGPT, 0.3 s".into(), level: 0.7, panel, more: false, size: 1.0, name_only: false, mic: "Analogue 1 + 2 (Focusrite USB Audio)".into(),
            rows: vec![row(0, "Claude", "Ready", true, ""), row(1, "ChatGPT", "Needs signing in", true, "Sign in"), row(6, "Vercel", "Needs a card added", true, "New key"), row(5, "Cloudflare", "Still needs the account ID", false, "Paste key"), add(7, "OpenRouter", "Get a key"), add(9, "On this Mac", "Get 2.6 GB"), add(2, "Grok", "Get it"), add(3, "Kimi", "Get it"), add(4, "Qwen", "Get it"), add(8, "DeepSeek", "Get a key")] }
    }

    /// The most there can be of each: every AI set up, and none of them.
    #[test]
    fn the_panel_fits_a_small_screen_and_every_line_fits_beside_its_button() {
        let all: Vec<_> = crate::brain::everyone().iter().map(|a| a.label().to_string()).collect();
        for (more, ready) in [(false, true), (true, false)] {
            let u = Ui { more, rows: all.iter().enumerate().map(|(at, n)| Row { at, name: n.clone(), state: if ready { "Used up for today" } else { crate::services::about(n) }.into(), on: true, ready, button: if ready { "New key" } else { "Get a key" } }).collect(), ..sample(Mode::Idle, "", true) };
            let p = paint_all(&u, 1.0, 1e4);
            assert!(p.pix.height() < 900, "{more}: {}", p.pix.height());
            assert_eq!(p.hits.iter().filter(|h| h.1 == Hit::More).count(), 1);
            for i in 0..all.len() { assert_eq!(p.hits.iter().filter(|h| h.1 == Hit::Connect(i)).count(), 1) }
            if let Some(d) = std::env::var_os("PRESTO_SHOTS") { p.pix.save_png(std::path::Path::new(&d).join(format!("panel-{more}.png"))).unwrap() }
        }
        for n in &all { let s = crate::services::about(n); assert!(132.0 + width(s, 16.0, false) + 12.0 < PANEL - 56.0 - width("Get 2.6 GB", 16.0, true) - 24.0, "{s}") }
        assert!(width("Whichever you use gets your words and a picture of your screens", 16.0, false) < PANEL - 56.0);
    }

    #[test]
    fn what_a_key_still_needs_fits_beside_its_button() {
        let fits = |s: &str, button: &str| assert!(132.0 + width(s, 17.0, false) + 8.0 < PANEL - 56.0 - 62.0 - width(button, 16.0, true) - 32.0 - width("Use first", 16.0, true) - 24.0, "{s}");
        for s in ["Used up for today", "Needs a card added", "Allow free models"] { fits(s, "Paste key") }
        assert!(width("On this Mac", 20.0, true) + 12.0 < 132.0);
    }

    /// Run with PRESTO_ICON set to a folder to save the app's icon.
    #[test]
    fn icons() {
        for n in [16, 24, 32, 48, 64, 128, 256, 1024] {
            let pix = icon(n, true);
            assert!(pix.data() != icon(n, false).data());
            if let Some(d) = std::env::var_os("PRESTO_ICON") { pix.save_png(std::path::Path::new(&d).join(format!("icon{n}.png"))).unwrap() }
        }
    }

    #[test]
    fn every_state_draws_and_its_buttons_are_inside() {
        for (m, t) in [(Mode::Idle, ""), (Mode::Hearing, "close every tab except the crazy uncle one and the other one that has the really long name about trains in it please"), (Mode::Working, "Drawing"), (Mode::Done, "Opened Google Chrome"), (Mode::Ask, "Send it to Sam?"), (Mode::Problem, "Calculator isn't installed on this PC"),
            (Mode::Done, "Yes, it was a good one. You were two nil down at half time and still won three two, and the winner came in the last minute. The first half was poor though, because they kept getting in behind on the left.")] {
            for panel in [false, true] {
                let p = paint_all(&sample(m, t, panel), 1.5, 1e4);
                assert!(paint_all(&sample(m, t, true), 1.5, 700.0).pix.height() <= 701, "{m:?}: Quit is off the bottom");
                for (r, h) in &p.hits { assert!(r[0] >= 0.0 && r[1] >= 0.0 && r[2] <= p.pix.width() as f32 + 1.0 && r[3] <= p.pix.height() as f32 + 1.0, "{m:?} {h:?} {r:?}") }
                if let Some(d) = std::env::var_os("PRESTO_SHOTS") { p.pix.save_png(std::path::Path::new(&d).join(format!("{m:?}-{panel}.png"))).unwrap() }
            }
        }
    }
}
