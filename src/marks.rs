//! Drawing and writing over whatever is on screen, like a friend with a marker pen. Clicks go straight through it.
use crate::{os::{self, Pt}, ui::{Pen, width, wrap}};
use std::{sync::Mutex, thread, time::Duration};

type P = (f32, f32);
type Rect = [i32; 4];

/// What's been drawn on and where, so writing doesn't land on top of it.
static TAKEN: Mutex<Vec<Rect>> = Mutex::new(vec![]);
/// The handwriting.
const HAND: usize = 2;
/// More than anyone would draw. Each one is a window.
const MOST: usize = 120;

pub fn any() -> bool { !TAKEN.lock().unwrap().is_empty() }
pub fn clear() { TAKEN.lock().unwrap().clear(); os::unmark() }

fn colour(name: &str) -> [u8; 3] {
    match name.to_lowercase().split(' ').next_back().unwrap_or("") {
        "blue" => [0x1E, 0x78, 0xF0], "green" => [0x12, 0x9A, 0x4C], "yellow" | "gold" => [0xFF, 0xC4, 0x00], "orange" => [0xFF, 0x73, 0x3C],
        "purple" => [0x8A, 0x3F, 0xD6], "pink" => [0xEE, 0x3D, 0x96], "black" => [0x17, 0x15, 0x12], "white" => [0xFF, 0xFF, 0xFF],
        _ => [0xE8, 0x26, 0x34],
    }
}

/// An edge that shows the ink up on any background.
fn edge(c: [u8; 3]) -> [u8; 3] { if c.iter().map(|v| *v as u32).sum::<u32>() > 440 { [0x17, 0x15, 0x12] } else { [0xFF; 3] } }

fn ring(r: Rect) -> Vec<P> {
    let ((cx, cy), a, b) = (middle(r), (r[2] - r[0]) as f32 * 0.54 + 14.0, (r[3] - r[1]) as f32 * 0.58 + 13.0);
    // Squarer than an oval, so it goes round the corners of words, and it ends a little past where it began, as a hand does.
    let bend = |v: f32| v.signum() * v.abs().powf(0.7);
    (0..=72).map(|i| { let t = i as f32 / 72.0; let (s, c) = (t * 6.8 - 2.2).sin_cos(); let k = 0.98 + 0.05 * t; (cx + a * k * bend(c), cy + b * k * bend(s)) }).collect()
}

fn frame(r: Rect) -> Vec<P> {
    let [x, y, u, v] = r.map(|n| n as f32);
    vec![(x - 7.0, y - 5.0), (u + 6.0, y - 7.0), (u + 7.0, v + 6.0), (x - 6.0, v + 7.0), (x - 6.0, y - 11.0)]
}

fn under(r: Rect) -> Vec<P> { (0..=24).map(|i| { let t = i as f32 / 24.0; (r[0] as f32 + (r[2] - r[0]) as f32 * t, r[3] as f32 + 5.0 + 2.5 * (t * 5.0).sin()) }).collect() }

/// The two short strokes at the end of a line that make it an arrow.
fn head(l: &[P], size: f32) -> Option<Vec<P>> {
    let end = *l.last()?;
    let from = l.iter().rev().find(|p| (p.0 - end.0).hypot(p.1 - end.1) > size * 0.3).or(l.first())?;
    let back = (from.1 - end.1).atan2(from.0 - end.0);
    let at = |d: f32| (end.0 + size * (back + d).cos(), end.1 + size * (back + d).sin());
    Some(vec![at(0.5), end, at(-0.5)])
}

/// A slightly bent line, as nobody draws a straight one by hand.
fn curve(a: P, b: P) -> Vec<P> {
    let m = ((a.0 + b.0) / 2.0 - (b.1 - a.1) * 0.14, (a.1 + b.1) / 2.0 + (b.0 - a.0) * 0.14);
    (0..=20).map(|i| { let t = i as f32 / 20.0; let u = 1.0 - t; (u * u * a.0 + 2.0 * u * t * m.0 + t * t * b.0, u * u * a.1 + 2.0 * u * t * m.1 + t * t * b.1) }).collect()
}

fn middle(r: Rect) -> P { ((r[0] + r[2]) as f32 / 2.0, (r[1] + r[3]) as f32 / 2.0) }
fn meet(a: Rect, b: Rect) -> bool { a[0] < b[2] && b[0] < a[2] && a[1] < b[3] && b[1] < a[3] }

#[cfg(not(test))]
use os::mark as show;
#[cfg(test)]
fn show(pix: tiny_skia::Pixmap, at: Pt) { let _ = os::mark; tests::SHOWN.lock().unwrap().push((pix, at)) }

/// Puts pen strokes on screen, in a see-through picture just big enough for them.
fn ink(lines: &[Vec<P>], w: f32, c: [u8; 3], area: Rect) {
    let a = area.map(|v| v as f32);
    let lines: Vec<Vec<P>> = lines.iter().map(|l| l.iter().map(|p| (p.0.clamp(a[0], a[2]), p.1.clamp(a[1], a[3]))).collect()).collect();
    let far = lines.iter().flatten().fold([f32::MAX, f32::MAX, f32::MIN, f32::MIN], |m, p| [m[0].min(p.0), m[1].min(p.1), m[2].max(p.0), m[3].max(p.1)]);
    if far[0] > far[2] { return }
    let (x, y) = ((far[0] - w - 4.0).floor(), (far[1] - w - 4.0).floor());
    let mut pen = Pen::new(far[2] + w + 4.0 - x, far[3] + w + 4.0 - y, os::SHARP);
    for (w, c) in [(w + 4.0, edge(c)), (w, c)] { for l in &lines { pen.line(&l.iter().map(|p| (p.0 - x, p.1 - y)).collect::<Vec<_>>(), w, c, 1.0) } }
    TAKEN.lock().unwrap().push([x as i32, y as i32, (far[2] + w) as i32, (far[3] + w) as i32]);
    show(pen.pix, [x as i32, y as i32]);
}

/// Words broken into lines, and how big they come out.
fn block(text: &str, size: f32, max: f32) -> (Vec<String>, i32, i32) {
    let l = wrap(text, size, HAND, max);
    let w = l.iter().map(|l| width(l, size, HAND)).fold(0.0, f32::max);
    let h = l.len() as f32 * size * 1.12;
    (l, w.ceil() as i32 + 8, h.ceil() as i32 + 8)
}

fn write(lines: &[String], size: f32, c: [u8; 3], r: Rect) {
    let mut pen = Pen::new((r[2] - r[0]) as f32, (r[3] - r[1]) as f32, os::SHARP);
    let put = |pen: &mut Pen, dx: f32, dy: f32, c| for (i, l) in lines.iter().enumerate() { pen.text(l, 4.0 + dx, 4.0 + size * (0.56 + 1.12 * i as f32) + dy, size, HAND, c); };
    for i in 0..12 { let (s, k) = (i as f32 * 0.5236).sin_cos(); put(&mut pen, k * 2.2, s * 2.2, edge(c)) }
    put(&mut pen, 0.0, 0.0, c);
    TAKEN.lock().unwrap().push(r);
    show(pen.pix, [r[0], r[1]]);
}

/// Somewhere beside `by` with room for a label, on nothing that's already drawn.
fn room(by: Rect, w: i32, h: i32, gap: i32, area: Rect) -> Rect {
    let (cx, cy) = ((by[0] + by[2] - w) / 2, (by[1] + by[3] - h) / 2);
    let along = |v: i32, size: i32, i: usize| v.min(area[i + 2] - size - 6).max(area[i] + 6);
    let all = [[along(cx, w, 0), by[3] + gap], [along(cx, w, 0), by[1] - gap - h], [by[2] + gap, along(cy, h, 1)], [by[0] - gap - w, along(cy, h, 1)]].map(|p| [p[0], p[1], p[0] + w, p[1] + h]);
    let mut taken = TAKEN.lock().unwrap().clone();
    // Hey Presto's own bar, which gets wider and taller when it answers.
    let b = os::bar_rect();
    if b[2] > b[0] { taken.push([b[0] - 260, b[1], b[2] + 260, b[3] + 60]) }
    let fits = |r: &&Rect| r[0] >= area[0] && r[1] >= area[1] && r[2] <= area[2] && r[3] <= area[3];
    let r = all.iter().filter(fits).find(|r| !taken.iter().any(|t| meet(**r, *t))).or_else(|| all.iter().find(fits)).copied();
    r.unwrap_or_else(|| { let (x, y) = (along(cx, w, 0), along(by[3] + gap, h, 1)); [x, y, x + w, y + h] })
}

/// Marks what's at `on`, or draws `line`, and writes `text` beside it. With no shape, the text is written in `on` itself.
pub fn draw(shape: &str, on: Rect, line: &[Pt], text: &str, color: &str, area: Rect) {
    if TAKEN.lock().unwrap().len() >= MOST { return }
    let first = !any();
    put(shape, on, line, text, color, area);
    if first && any() { watch() }
}

fn put(shape: &str, on: Rect, line: &[Pt], text: &str, color: &str, area: Rect) {
    let c = colour(color);
    let size = ((area[2] - area[0]).min(area[3] - area[1]) as f32 / 27.0).clamp(24.0, 80.0);
    let w = size / 8.0;
    let text = text.trim();
    if !line.is_empty() {
        let l: Vec<P> = line.iter().map(|p| (p[0] as f32, p[1] as f32)).collect();
        let tip = if shape == "arrow" { head(&l, size * 0.7) } else { None };
        ink(&std::iter::once(l).chain(tip).collect::<Vec<_>>(), w, c, area);
    } else if shape == "arrow" {
        TAKEN.lock().unwrap().push(on);
        let (l, tw, th) = if text.is_empty() { (vec![], 1, 1) } else { block(text, size, size * 13.0) };
        let r = room(on, tw, th, (size * 3.2) as i32, area);
        if !text.is_empty() { write(&l, size, c, r) }
        // From the nearest side of the words to the nearest side of the thing.
        let near = |r: Rect, p: P, out: f32| (p.0.clamp(r[0] as f32 - out, r[2] as f32 + out), p.1.clamp(r[1] as f32 - out, r[3] as f32 + out));
        let to = near(on, middle(r), 5.0);
        let l = curve(near(r, to, 4.0), to);
        ink(&std::iter::once(l.clone()).chain(head(&l, size * 0.7)).collect::<Vec<_>>(), w, c, area);
        return
    } else if shape.is_empty() || shape == "text" {
        if text.is_empty() { return }
        // As big as fits the space it was given. A single point has no size, so it's written from there at the usual size.
        let (bw, bh) = (on[2] - on[0], on[3] - on[1]);
        let some = bw > 20 && bh > 10;
        let max = if some { bw } else { (area[2] - on[0]).max(200) } as f32 - 8.0;
        let s = if some { [8.0, 6.0, 4.5, 3.5, 2.5, 2.0, 1.5, 1.2, 1.0, 0.8].into_iter().find(|k| { let b = block(text, size * k, max); b.1 <= bw && b.2 <= bh }).unwrap_or(0.65) } else { 1.0 } * size;
        let (l, tw, th) = block(text, s, max);
        let (x, y) = if some { (on[0] + (bw - tw) / 2, on[1] + (bh - th) / 2) } else { (on[0], on[1]) };
        return write(&l, s, c, [x, y, x + tw, y + th])
    } else {
        ink(&[match shape { "box" => frame(on), "underline" => under(on), _ => ring(on) }], w, c, area);
    }
    if !text.is_empty() {
        let around = TAKEN.lock().unwrap().last().copied().unwrap_or(on);
        let (l, tw, th) = block(text, size, size * 13.0);
        write(&l, size, c, room(around, tw, th, 6, area))
    }
}

/// While there's anything drawn, holding Esc a moment clears it.
fn watch() {
    thread::spawn(|| {
        thread::sleep(Duration::from_millis(300));
        let mut n = 0;
        while any() {
            n = if os::esc_down() { n + 1 } else { 0 };
            if n == 3 { return clear() }
            thread::sleep(Duration::from_millis(25));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    pub static SHOWN: Mutex<Vec<(tiny_skia::Pixmap, Pt)>> = Mutex::new(vec![]);

    #[test]
    fn marks_go_round_things_and_words_stay_clear_of_them() {
        let (on, area) = ([400, 300, 700, 340], [0, 0, 1920, 1080]);
        let r = ring(on);
        for (x, y) in [(400.0, 300.0), (700.0, 300.0), (700.0, 340.0), (400.0, 340.0)] {
            assert!(r.iter().any(|p| (p.0 < x) == (x < 500.0) && (p.1 < y) == (y < 320.0) && (p.0 - x).hypot(p.1 - y) < 40.0), "the ring misses a corner");
        }
        let h = head(&curve((0.0, 0.0), (100.0, 0.0)), 20.0).unwrap();
        assert!(h[1] == (100.0, 0.0) && h[0].0 < 100.0 && h[2].0 < 100.0);
        // In the middle, at every edge, and with the best place already used.
        for by in [on, [0, 0, 60, 30], [1860, 1050, 1920, 1080], [0, 1060, 1920, 1080]] {
            let l = room(by, 200, 60, 8, area);
            assert!(l[0] >= 0 && l[1] >= 0 && l[2] <= 1920 && l[3] <= 1080 && !meet(l, by), "{by:?} {l:?}");
        }
        assert!(meet(room([0, 0, 1920, 1080], 200, 60, 8, area), area), "something as big as the screen still gets its label on screen");

        // One of everything, on light and dark. Run with PRESTO_SHOTS set to a folder to see it.
        draw("circle", [200, 120, 520, 160], &[], "This is the one", "", area);
        draw("arrow", [1500, 200, 1640, 240], &[], "Click here to change it", "blue", area);
        draw("box", [200, 420, 640, 560], &[], "Your files are in here", "green", area);
        draw("underline", [1300, 500, 1700, 540], &[], "", "orange", area);
        draw("", [900, 620, 1400, 760], &[], "Hello there", "purple", area);
        draw("arrow", [0; 4], &[[300, 800], [500, 700], [800, 820]], "", "white", area);
        draw("text", [60, 900, 60, 900], &[], "Written from a point, and long enough that it might need another line to fit it all in", "", area);
        draw("circle", [1890, 1040, 1920, 1080], &[], "In the corner", "", area);
        draw("circle", [0, 0, 1920, 1080], &[], "The whole screen", "yellow", area);
        draw("arrow", [5, 5, 5, 5], &[], "", "", area);
        let all = std::mem::take(&mut *SHOWN.lock().unwrap());
        assert!(all.len() >= 14);
        let mut sheet = tiny_skia::Pixmap::new(1920, 1080).unwrap();
        sheet.fill(tiny_skia::Color::from_rgba8(250, 250, 250, 255));
        sheet.fill_rect(tiny_skia::Rect::from_xywh(960.0, 0.0, 960.0, 1080.0).unwrap(), &tiny_skia::Paint::default(), tiny_skia::Transform::identity(), None);
        for (p, at) in &all { sheet.draw_pixmap((at[0] as f32 * os::SHARP) as i32, (at[1] as f32 * os::SHARP) as i32, p.as_ref(), &tiny_skia::PixmapPaint::default(), tiny_skia::Transform::from_scale(1.0 / os::SHARP, 1.0 / os::SHARP), None) }
        if let Some(d) = std::env::var_os("PRESTO_SHOTS") { sheet.save_png(std::path::Path::new(&d).join("marks.png")).unwrap() }
        clear();
        assert!(!any());
    }
}
