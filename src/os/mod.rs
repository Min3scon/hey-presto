//! What the rest of the app may ask the computer to do. One file per system, same functions in both.
#[cfg(windows)]
mod windows;
#[cfg(windows)]
mod windows_ui;
#[cfg(feature = "page")]
mod page;
#[cfg(feature = "page")]
pub use page::{pixels, windows, look, beside, screens, tap, click, stroke, type_text, keys, to, cursor, bar_rect, in_front, answering, esc_down, password_focused, focused_name, read_text, press, focus_element, scroll, focus, close_window, close_tab, show, blank_page, open_app, open_url, volume};
#[cfg(all(windows, not(feature = "page")))]
pub use self::windows_ui::bar_rect;
#[cfg(windows)]
pub use self::{windows::*, windows_ui::{Hooks, SHARP, mark, only_one, point, quit, repaint, run, unmark}};
#[cfg(target_os = "macos")]
mod mac;
#[cfg(target_os = "macos")]
mod mac_ui;
#[cfg(target_os = "macos")]
pub use self::{mac::*, mac_ui::{Hooks, SHARP, bar_rect, mark, only_one, point, quit, repaint, run, unmark}};

pub type Pt = [i32; 2];

/// Is this name in the title, starting where a word starts? "Word" isn't in "Crossword".
fn has_words(title: &str, name: &str) -> bool {
    let clean = |s: &str| s.to_lowercase().split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ");
    let n = clean(name);
    !n.is_empty() && format!(" {}", clean(title)).contains(&format!(" {n}"))
}

#[derive(Clone)]
pub struct Win { pub title: String, pub app: String, pub front: bool, pub rect: [i32; 4] }

#[derive(Clone)]
pub struct Element {
    pub id: String,
    pub kind: &'static str,
    pub name: String,
    pub value: String,
    pub selected: bool,
    pub rect: [i32; 4],
    pub handle: Handle,
}

#[derive(Clone)]
pub struct Screen { pub area: [i32; 4], pub windows: Vec<Win>, pub elements: Vec<Element> }

/// The app the user most likely meant. Speech splits and joins words, so spaces don't count.
pub fn best_match(want: &str, names: &[&str]) -> Option<usize> {
    let squash = |s: &str| s.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect::<String>();
    let w = squash(want);
    if w.len() < 2 { return None }
    let score = |n: &str| {
        let s = squash(n);
        if s == w { return 0 }
        let words: Vec<String> = n.split_whitespace().map(squash).collect();
        if words.last() == Some(&w) { return 1 } // "chrome" is "Google Chrome"
        if words.contains(&w) || w.len() > 3 && (s.starts_with(&w) || words.iter().any(|x| x.starts_with(&w))) { return 2 }
        99
    };
    names.iter().enumerate().map(|(i, n)| (score(n), n.len(), i)).filter(|x| x.0 < 99).min().map(|x| x.2)
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_name_has_to_start_where_a_word_does() {
        for (t, n) in [("Document1 - Word", "word"), ("(3) Lofi beats - YouTube - Google Chrome", "youtube"), ("notes.txt - Notepad", "Notes"), ("Quiz: part 2", "quiz part")] { assert!(super::has_words(t, n), "{n}") }
        for (t, n) in [("Daily Crossword - Google Chrome", "word"), ("Notepad", ""), ("Discord", "cord")] { assert!(!super::has_words(t, n), "{n}") }
    }
}
