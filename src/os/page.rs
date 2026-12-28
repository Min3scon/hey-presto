//! Only for tests, and never in a normal build: a hidden browser page stands in for the screen, mouse and keyboard, so whole jobs can be timed without touching anybody's desktop.
use super::{Element, Handle, Pt, Screen, Win};
use anyhow::{Result, bail};
use std::{io::{BufRead, BufReader, Read, Write}, net::TcpStream, sync::Mutex, time::Duration};

static LINE: Mutex<Option<BufReader<TcpStream>>> = Mutex::new(None);

/// One line out, one line back, then as many bytes as that line's first number says.
fn ask(q: String) -> (String, Vec<u8>) {
    let mut l = LINE.lock().unwrap();
    let s = l.get_or_insert_with(|| BufReader::new(TcpStream::connect(std::env::var("PRESTO_PAGE").expect("PRESTO_PAGE isn't set")).expect("the page isn't running")));
    s.get_mut().write_all(format!("{q}\n").as_bytes()).unwrap();
    let mut head = String::new();
    s.read_line(&mut head).unwrap();
    let mut b = vec![0; head.split(' ').next().and_then(|n| n.trim().parse().ok()).unwrap_or(0)];
    s.read_exact(&mut b).unwrap();
    (head.trim().split_once(' ').unwrap_or_default().1.into(), b)
}

pub fn pixels(a: [i32; 4], w: i32) -> Option<(i32, i32, Vec<u8>)> {
    let (size, b) = ask(format!("pixels {} {} {} {} {w}", a[0], a[1], a[2], a[3]));
    let (w, h) = size.split_once(' ')?;
    Some((w.parse().ok()?, h.parse().ok()?, b))
}
pub fn windows() -> Vec<Win> { vec![Win { title: format!("{} - Google Chrome", ask("title".into()).0), app: "chrome".into(), front: true, rect: [0, 0, 1280, 720] }] }
pub fn look() -> Screen { Screen { area: [0, 0, 1280, 720], windows: windows(), elements: vec![] } }
pub fn beside(_: [i32; 4]) -> Vec<Element> { vec![] }
pub fn screens() -> Vec<[i32; 4]> { vec![[0, 0, 1280, 720]] }
pub fn tap(p: Pt) { ask(format!("tap {} {}", p[0], p[1])); }
pub fn click(p: Pt, count: u8, _: bool) { for _ in 0..count { tap(p) } std::thread::sleep(Duration::from_millis(35)) }
pub fn stroke(p: &[Pt], _: impl FnMut(Pt) -> bool) -> Result<()> { let (a, b) = (p[0], p[p.len() - 1]); ask(format!("drag {} {} {} {}", a[0], a[1], b[0], b[1])); Ok(()) }
pub fn type_text(t: &str) { ask(format!("type {t}")); }
pub fn keys(k: &str) -> Result<()> { ask(format!("key {k}")); Ok(()) }
pub fn to(_: Pt) {}
pub fn cursor() -> Pt { [900, 500] }
pub fn bar_rect() -> [i32; 4] { [0; 4] }
pub fn in_front() -> (String, bool) { ("chrome".into(), false) }
pub fn answering() -> bool { true }
pub fn esc_down() -> bool { false }
pub fn password_focused() -> bool { false }
pub fn focused_name() -> String { String::new() }
pub fn read_text(_: [i32; 4]) -> Vec<(String, [i32; 4])> { vec![] }
pub fn press(_: &Handle) -> bool { false }
pub fn focus_element(_: &Handle) -> bool { false }
pub fn scroll(_: i32) {}
fn no() -> Result<()> { bail!("Only the page can be used in this test") }
pub fn focus(_: &str) -> Result<()> { Ok(()) }
pub fn close_window(_: Option<&str>) -> Result<()> { no() }
pub fn close_tab(_: &Handle) -> Result<()> { no() }
pub fn show(_: &str) -> Result<()> { no() }
pub fn blank_page() -> Result<()> { no() }
pub fn open_app(_: &str) -> Result<()> { no() }
pub fn open_url(_: &str) -> Result<()> { no() }
pub fn volume(_: Option<i32>, _: i32) -> Result<i32> { no().map(|_| 0) }
