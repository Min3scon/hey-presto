//! Many moves at once on anything made of equal squares, and noticing what the other side does.
//! It knows nothing about any game. The AI does the thinking; this only finds squares, presses them and sees which ones changed.
use crate::os::{self, Pt};
use anyhow::{Result, anyhow, bail};
use std::{collections::BTreeMap, sync::Mutex, thread::sleep, time::{Duration, Instant}};

/// How each square looks, very small. One under Presto's own bar is left empty, and never counts as changed.
type Look = Vec<Vec<u8>>;

#[derive(Clone)]
pub struct Board {
    at: [i32; 4],
    size: [usize; 2],
    /// What the top left square is called: a1 unless the AI says otherwise. On a chess board it's a8, or h1 from Black's side.
    first: [i32; 2],
    /// After our last move, so an answer shows.
    was: Look,
    mine: Vec<usize>,
    /// This one wants pieces dragged.
    drags: bool,
    /// It's somebody else's turn.
    theirs: bool,
}

/// The one being played on, kept from one of the AI's replies to the next.
pub static BOARD: Mutex<Option<Board>> = Mutex::new(None);

/// More squares than this changing at once isn't a move. It's a new board, or something else in front of it.
const MOST: usize = 6;

#[derive(Debug, PartialEq, Clone)]
enum Step { Tap(usize), Put(usize, String), Move(usize, usize), Answer(Option<[usize; 2]>) }

pub enum End { Fine, Told(String), Lost }

/// A letter for the column and a number for the row, both from 1.
fn split(s: &str) -> Option<[i32; 2]> {
    let mut c = s.trim().chars();
    let col = c.next()?.to_ascii_lowercase();
    Some([col.is_ascii_lowercase().then_some(col as i32 - 96)?, c.as_str().parse().ok()?])
}

fn changed(a: &Look, b: &Look) -> Vec<usize> {
    a.iter().zip(b).enumerate().filter(|(_, (x, y))| !x.is_empty() && x.len() == y.len() && x.iter().zip(*y).map(|(p, q)| p.abs_diff(*q) as usize).sum::<usize>() > 3 * x.len()).map(|(i, _)| i).collect()
}

impl Board {
    pub fn new(at: [i32; 4], size: [usize; 2], first: &str) -> Result<Self> {
        if !(1..=26).contains(&size[0]) || !(1..=60).contains(&size[1]) || at[2] - at[0] < 8 * size[0] as i32 || at[3] - at[1] < 8 * size[1] as i32 { bail!("That isn't a grid") }
        let mut b = Self { at, size, first: split(first).unwrap_or([1, 1]), was: vec![], mine: vec![], drags: false, theirs: false };
        b.was = b.look();
        Ok(b)
    }

    /// The same squares as before, give or take a few pixels, so what was seen on them still counts.
    pub fn same(&self, at: [i32; 4], size: [usize; 2]) -> bool { self.size == size && self.at.iter().zip(at).all(|(a, b)| (a - b).abs() < 16) }

    fn square(&self, s: &str) -> Result<usize> {
        let along = |v: i32, first: i32| if first > 1 { first - v } else { v - first };
        split(s).map(|p| [along(p[0], self.first[0]), along(p[1], self.first[1])]).filter(|p| (0..self.size[0] as i32).contains(&p[0]) && (0..self.size[1] as i32).contains(&p[1]))
            .map(|p| p[1] as usize * self.size[0] + p[0] as usize).ok_or_else(|| anyhow!("There's no square \"{s}\" on that grid"))
    }

    fn name(&self, i: usize) -> String {
        let back = |v: i32, first: i32| if first > 1 { first - v } else { v + first };
        format!("{}{}", (96 + back((i % self.size[0]) as i32, self.first[0])) as u8 as char, back((i / self.size[0]) as i32, self.first[1]))
    }

    fn pair(&self, s: &str) -> Result<[usize; 2]> {
        let (a, b) = s.split_once('>').ok_or_else(|| anyhow!("\"{s}\" isn't a move"))?;
        Ok([self.square(a)?, self.square(b)?])
    }

    fn steps(&self, go: &str) -> Result<Vec<Step>> {
        let mut v = vec![];
        for t in go.replace(" > ", ">").replace(',', " ").split_whitespace() {
            if let Some(a) = t.strip_prefix('(') { v.push(Step::Answer(self.pair(a.trim_end_matches(')')).ok())); continue }
            let (at, put) = t.split_once('=').map_or((t, None), |p| (p.0, Some(p.1)));
            if at.contains('>') {
                let [a, b] = self.pair(at)?;
                v.push(Step::Move(a, b));
                // A pawn that gets to the end brings up a choice, with the queen on the square itself.
                if put.is_some() { v.push(Step::Tap(b)) }
            } else { let i = self.square(at)?; v.push(put.map_or(Step::Tap(i), |p| Step::Put(i, p.into()))) }
        }
        Ok(v)
    }

    fn rect(&self, i: usize) -> [i32; 4] {
        let (c, r, w, h) = ((i % self.size[0]) as i32, (i / self.size[0]) as i32, self.at[2] - self.at[0], self.at[3] - self.at[1]);
        [self.at[0] + c * w / self.size[0] as i32, self.at[1] + r * h / self.size[1] as i32, self.at[0] + (c + 1) * w / self.size[0] as i32, self.at[1] + (r + 1) * h / self.size[1] as i32]
    }

    fn centre(&self, i: usize) -> Pt { let r = self.rect(i); [(r[0] + r[2]) / 2, (r[1] + r[3]) / 2] }

    /// Everywhere these moves would press.
    pub fn points(&self, go: &str) -> Result<Vec<Pt>> {
        Ok(self.steps(go)?.iter().flat_map(|s| match s { Step::Tap(a) | Step::Put(a, _) => vec![*a], Step::Move(a, b) => vec![*a, *b], Step::Answer(_) => vec![] }).map(|i| self.centre(i)).collect())
    }

    fn look(&self) -> Look {
        let (cols, rows) = (self.size[0], self.size[1]);
        let Some((w, h, px)) = os::pixels(self.at, cols as i32 * 10) else { return vec![] };
        let (w, h, bar) = (w as usize, h as usize, os::bar_rect());
        (0..cols * rows).map(|i| {
            let (c, r, s) = (i % cols, i / cols, self.rect(i));
            if s[0] < bar[2] && bar[0] < s[2] && s[1] < bar[3] && bar[1] < s[3] { return vec![] }
            let mut v = vec![];
            // Not the very edge, where the next square shows.
            for y in r * h / rows + 1..((r + 1) * h / rows).saturating_sub(1) { for x in c * w / cols + 1..((c + 1) * w / cols).saturating_sub(1) { v.extend_from_slice(&px[(y * w + x) * 4..][..3]) } }
            v
        }).collect()
    }

    /// Waits until all of these look different from before and everything has stopped moving.
    fn settled(&self, before: &Look, want: &[usize], ms: u64) -> Option<Look> {
        let (t, mut last) = (Instant::now(), vec![]);
        loop {
            let now = self.look();
            let c = changed(before, &now);
            if want.iter().all(|w| c.contains(w) || before.get(*w).is_none_or(Vec::is_empty)) && !last.is_empty() && changed(&last, &now).is_empty() { return Some(now) }
            if t.elapsed() > Duration::from_millis(ms) { return None }
            last = now;
            sleep(Duration::from_millis(15));
        }
    }

    fn touch(&self, s: &Step, wait: u64) {
        if let Step::Tap(i) | Step::Put(i, _) = s { os::tap(self.centre(*i)); sleep(Duration::from_millis(wait)) }
        if let Step::Put(_, t) = s { os::type_text(t); sleep(Duration::from_millis(wait)) }
    }

    fn shift(&mut self, a: usize, b: usize) -> Result<()> {
        let before = self.look();
        let seen = |me: &mut Self, l: Look| { me.was = l; me.mine = vec![a, b]; me.theirs = true };
        if !self.drags {
            os::tap(self.centre(a));
            self.settled(&before, &[a], 60);
            os::tap(self.centre(b));
            if let Some(l) = self.settled(&before, &[a, b], 600) { seen(self, l); return Ok(()) }
        }
        os::stroke(&[self.centre(a), self.centre(b)], |_| true)?;
        if let Some(l) = self.settled(&before, &[a, b], 700) { seen(self, l); self.drags = true; return Ok(()) }
        bail!("Moving {} to {} did nothing", self.name(a), self.name(b))
    }

    /// The squares that changed when the other side moved.
    fn answer(&mut self, stop: &dyn Fn() -> bool, secs: u64) -> Result<Option<Vec<usize>>> {
        let (t, mut last) = (Instant::now(), vec![]);
        while t.elapsed() < Duration::from_secs(secs) {
            if stop() { bail!("Stopped") }
            let now = self.look();
            let c = changed(&self.was, &now);
            if c.iter().any(|i| !self.mine.contains(i)) && !last.is_empty() && changed(&last, &now).is_empty() { self.was = now; return Ok(Some(c)) }
            last = now;
            sleep(Duration::from_millis(20));
        }
        Ok(None)
    }

    fn run(&mut self, steps: &[Step], stop: &dyn Fn() -> bool) -> Result<End> {
        // Nothing to play, so how the board looked after our last move still stands. They may have answered already.
        if steps.is_empty() { return Ok(End::Fine) }
        let own: Vec<usize> = steps.iter().filter_map(|s| match s { Step::Tap(i) | Step::Put(i, _) => Some(*i), _ => None }).collect();
        // Moves that don't depend on each other go at full speed, and any that didn't take are done again.
        if own.len() == steps.len() && own.iter().enumerate().all(|(n, i)| !own[..n].contains(i)) {
            let before = self.look();
            for s in steps { if stop() { bail!("Stopped") } self.touch(s, 3) }
            for _ in 0..2 {
                let now = self.settled(&before, &own, 350).unwrap_or_else(|| self.look());
                let c = changed(&before, &now);
                let left: Vec<&Step> = steps.iter().zip(&own).filter(|(_, i)| !c.contains(i) && before.get(**i).is_some_and(|b| !b.is_empty())).map(|s| s.0).collect();
                if steps.len() > 1 && left.len() + 1 >= steps.len() && steps.iter().all(|s| matches!(s, Step::Put(..))) { bail!("Typing put nothing in the squares") }
                // When most show no change, pressing them just doesn't show, as on a calculator.
                if left.is_empty() || left.len() * 2 >= steps.len() { break }
                for s in left { if stop() { bail!("Stopped") } self.touch(s, 60) }
            }
            (self.mine, self.theirs) = (own, false);
            self.was = self.look();
            return Ok(End::Fine)
        }
        let mut shows = true;
        for s in steps {
            if stop() { bail!("Stopped") }
            match s {
                Step::Move(a, b) => self.shift(*a, *b)?,
                Step::Answer(want) => match self.answer(stop, 8)? {
                    None => return Ok(End::Lost),
                    Some(c) => if c.len() > MOST || want.is_some_and(|w| !w.iter().all(|i| c.contains(i))) { return Ok(self.other(&c)) }
                },
                _ => {
                    let before = self.look();
                    self.touch(s, 8);
                    if let (true, Step::Tap(i) | Step::Put(i, _)) = (shows, s) { shows = self.settled(&before, &[*i], 350).is_some() }
                    self.was = self.look();
                    self.mine.clear();
                    self.theirs = false;
                }
            }
        }
        Ok(End::Fine)
    }

    fn other(&self, c: &[usize]) -> End {
        // So much at once is a new board or something over it, which needs a proper look.
        if c.len() > MOST { return End::Lost }
        End::Told(format!("They answered with something you hadn't prepared for. Squares that look different since your last move: {}. Work out what they did, then give one grid line with your next move, another with \"then\", and look.", c.iter().map(|i| self.name(*i)).collect::<Vec<_>>().join(" ")))
    }

    /// Makes the moves, then waits for the other side and plays the reply prepared for it.
    pub fn play(&mut self, go: &str, then: &BTreeMap<String, String>, stop: &dyn Fn() -> bool, tell: &dyn Fn(&str)) -> Result<End> {
        let steps = self.steps(go)?;
        let n = steps.iter().filter(|s| !matches!(s, Step::Answer(_))).count();
        if n > 0 { tell(&if n > 1 { format!("Making {n} moves") } else { format!("Playing {}", go.replace('>', " to ").replace('=', ": ")) }) }
        let home = os::cursor();
        let r = self.run(&steps, stop);
        if n > 0 { os::to(home) }
        match r? { End::Fine if !then.is_empty() => self.replies(then, stop, tell), e => Ok(e) }
    }

    fn replies(&mut self, then: &BTreeMap<String, String>, stop: &dyn Fn() -> bool, tell: &dyn Fn(&str)) -> Result<End> {
        tell("Waiting for their move");
        // shortcut: an answer that came while our own tap was still settling is missed, so a tapping game soon has another look. Remember the board from before the tap if that proves slow.
        let Some(c) = self.answer(stop, if self.theirs { 30 } else { 4 })? else { return Ok(End::Lost) };
        // Anything could be on screen by now, so nothing prepared may be pressed.
        if c.len() > MOST { return Ok(End::Lost) }
        let Some((k, v)) = then.iter().find(|(k, _)| self.pair(k.trim_matches(['(', ')'])).is_ok_and(|p| p.iter().all(|i| c.contains(i)))) else { return Ok(self.other(&c)) };
        tell(&format!("Playing {}", v.replace('>', " to ")));
        let (steps, home) = (self.steps(v)?, os::cursor());
        let r = self.run(&steps, stop);
        os::to(home);
        match r? { End::Fine => {} e => return Ok(e) }
        Ok(End::Told(format!("They played {k}, and you have already answered {v} from your list. It's their turn. Give one grid line with only \"then\", ready for what they're likeliest to do next, and look.")))
    }

    /// After a move with nothing prepared: what the other side did.
    pub fn wait(&mut self, stop: &dyn Fn() -> bool) -> Result<End> { Ok(match self.answer(stop, 8)? { Some(c) => self.other(&c), None => End::Lost }) }

    /// Is somebody else expected to move now?
    pub fn moved(&self) -> bool { self.theirs }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn board(cols: usize, rows: usize, first: &str) -> Board { Board { at: [100, 50, 900, 850], size: [cols, rows], first: split(first).unwrap(), was: vec![], mine: vec![], drags: false, theirs: false } }

    #[test]
    fn squares_are_found_from_any_side() {
        for (first, name, at) in [("a1", "a1", [150, 100]), ("a1", "c2", [350, 200]), ("a8", "a8", [150, 100]), ("a8", "e2", [550, 700]), ("h1", "h1", [150, 100]), ("h1", "e7", [450, 700])] {
            let b = board(8, 8, first);
            let i = b.square(name).unwrap();
            assert_eq!((b.centre(i), b.name(i)), (at, name.to_string()), "{first} {name}");
        }
        for s in ["j1", "a9", "a0", "", "11", "a"] { assert!(board(8, 8, "a1").square(s).is_err(), "{s}") }
    }

    #[test]
    fn moves_are_read() {
        let b = board(8, 8, "a8");
        assert_eq!(b.steps("d5>f6 (g7>f6) c4>f7").unwrap(), [Step::Move(27, 21), Step::Answer(Some([14, 21])), Step::Move(34, 13)]);
        assert_eq!(b.steps("e7>e8=Q").unwrap(), [Step::Move(12, 4), Step::Tap(4)]);
        let b = board(9, 9, "a1");
        assert_eq!(b.steps("a1=5, b1=12 c9").unwrap(), [Step::Put(0, "5".into()), Step::Put(1, "12".into()), Step::Tap(74)]);
        assert!(b.steps("a1=5 z4=2").is_err());
    }

    #[test]
    fn only_real_changes_count() {
        let a = vec![vec![10; 30], vec![200; 30], vec![], vec![90; 30]];
        let mut b = a.clone();
        b[0][3] = 40; // a speck
        b[1] = vec![120; 30];
        b[2] = vec![7; 30]; // was under the bar
        assert_eq!(changed(&a, &b), [1]);
    }

    #[test]
    fn a_whole_new_screen_needs_a_look() {
        let b = board(8, 8, "a8");
        assert!(matches!(b.other(&[12, 28]), End::Told(t) if t.contains("e7 e5")));
        assert!(matches!(b.other(&[1, 2, 3, 4, 5, 6, 7]), End::Lost));
    }
}
