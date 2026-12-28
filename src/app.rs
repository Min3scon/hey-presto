//! Joins it together: words come in, get sorted, and turn into actions.
use crate::{
    act::{Action, Doer, Next, View, asked_for, said_send, read},
    brain::{self, Account, Brain, everyone},
    ears::{self, Heard},
    instant, os,
    ui::{Hit, Mode, Painted, Row, Ui, paint_all},
};
use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::{
    path::PathBuf,
    sync::{Arc, Mutex, atomic::{AtomicBool, AtomicU64, Ordering::Relaxed}, mpsc::{Receiver, RecvTimeoutError, Sender, channel}},
    thread,
    time::{Duration, Instant},
};

#[derive(Serialize, Deserialize, Clone)]
#[serde(default)]
pub struct Config { accounts: Vec<Account>, size: f32, name_only: bool, mic: String, place: Option<os::Pt> }

impl Default for Config {
    fn default() -> Self { Self { accounts: everyone(), size: 1.0, name_only: false, mic: String::new(), place: None } }
}

fn config_file() -> PathBuf { os::data_dir().join("settings.json") }

impl Config {
    fn load() -> Self {
        let mut c: Self = std::fs::read(config_file()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        for a in everyone() { if !c.accounts.iter().any(|x| x.label() == a.label()) { c.accounts.push(a) } }
        c
    }
    fn save(&self) {
        let _ = std::fs::create_dir_all(os::data_dir());
        let _ = std::fs::write(config_file(), serde_json::to_vec_pretty(self).unwrap_or_default());
    }
}

/// One request. It may start before the user has clearly finished, but it may not act until it's settled.
#[derive(Clone)]
struct Job { text: String, plan: Option<Vec<Action>>, ended: Instant, settled: Arc<AtomicBool>, stop: Arc<AtomicBool>, yes: bool }

pub struct App {
    cfg: Mutex<Config>,
    ui: Mutex<Ui>,
    brain: Mutex<Brain>,
    jobs: Sender<Job>,
    now: Mutex<Option<Job>>,
    /// The request waiting for a yes or no.
    asking: Mutex<Option<String>>,
    last: Mutex<Instant>,
    /// Somebody has started talking again, and it may be the rest of the request.
    more: AtomicBool,
    /// What the last check said about each account.
    known: Mutex<Vec<(String, String)>>,
    view: Mutex<Option<(Instant, Arc<View>)>>,
    mic: Mutex<Option<Sender<()>>>,
    turn: AtomicU64,
    /// Prints what happens, for testing from a terminal.
    pub talk: bool,
    /// Says what it would do without doing it, also for testing.
    dry: bool,
}

fn seconds(d: Duration) -> String { format!("{:.1} s", d.as_secs_f32().max(0.1)) }

pub fn model_dir() -> PathBuf {
    let here = std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.to_path_buf())).unwrap_or_default();
    [here.join("speech"), here.join("../Resources/speech")].into_iter().find(|d| d.join("tokens.txt").exists()).unwrap_or(here.join("speech"))
}

impl App {
    pub fn new(talk: bool) -> Result<Arc<Self>> {
        let cfg = Config::load();
        let brain = Brain::new(&os::data_dir(), cfg.accounts.clone())?;
        let (tx, rx) = channel();
        let ui = Ui { on: false, loading: false, mode: Mode::Idle, text: String::new(), note: String::new(), level: 0.0, panel: false, rows: vec![], size: cfg.size, name_only: cfg.name_only, mic: cfg.mic.clone() };
        let long_ago = Instant::now().checked_sub(Duration::from_secs(60)).unwrap_or_else(Instant::now);
        let a = Arc::new(Self { cfg: Mutex::new(cfg), ui: Mutex::new(ui), brain: Mutex::new(brain), jobs: tx, now: Mutex::new(None), asking: Mutex::new(None), last: Mutex::new(long_ago), more: AtomicBool::new(false), known: Mutex::default(), view: Mutex::new(None), mic: Mutex::new(None), turn: AtomicU64::new(0), talk, dry: talk && std::env::var_os("PRESTO_DRY").is_some() });
        let b = a.clone();
        thread::Builder::new().name("hands".into()).spawn(move || b.work(rx))?;
        thread::spawn(os::load_apps);
        Ok(a)
    }

    // ---------- screen ----------

    fn show(&self, f: impl FnOnce(&mut Ui)) {
        f(&mut self.ui.lock().unwrap());
        os::repaint();
    }

    fn say(self: &Arc<Self>, mode: Mode, text: &str, note: &str) {
        if self.talk { println!("{:>6} ms  [{mode:?}] {text} {note}", self.now.lock().unwrap().as_ref().map_or(0, |j| j.ended.elapsed().as_millis())) }
        self.show(|u| { u.mode = mode; u.text = text.into(); u.note = note.into() });
        if matches!(mode, Mode::Done | Mode::Problem | Mode::Ask) {
            // Clear it once there's been time to read it, unless something newer is showing.
            // A question lapses too, so a "yeah" said to someone else later can't set it off.
            let (me, n) = (self.clone(), self.turn.fetch_add(1, Relaxed) + 1);
            let hold = Duration::from_millis(if mode == Mode::Ask { 20_000 } else { 2600 + 45 * text.len() as u64 });
            thread::spawn(move || {
                thread::sleep(hold);
                if me.turn.load(Relaxed) != n { return }
                *me.asking.lock().unwrap() = None;
                me.show(|u| if matches!(u.mode, Mode::Done | Mode::Problem | Mode::Ask) { u.mode = Mode::Idle })
            });
        } else { self.turn.fetch_add(1, Relaxed); }
    }

    pub fn paint(&self, k: f32, room: f32) -> Painted { let u = self.ui.lock().unwrap().clone(); paint_all(&u, k, room) }

    pub fn place(&self, p: Option<os::Pt>) -> Option<os::Pt> {
        let mut c = self.cfg.lock().unwrap();
        if p.is_some() { c.place = p; c.save() }
        c.place
    }

    fn rows(self: &Arc<Self>) {
        let me = self.clone();
        // Looking for installed apps touches the disk, so not on the drawing thread.
        thread::spawn(move || {
            let accounts = me.cfg.lock().unwrap().accounts.clone();
            let resting = me.brain.try_lock().map(|b| b.resting()).unwrap_or_default();
            let rows = accounts.iter().map(|a| {
                let ready = a.ready();
                let rest = resting.iter().find(|r| r.0 == a.label()).map(|r| r.1.clone());
                let key = a.kind == "key";
                let known = me.known.lock().unwrap().iter().find(|k| k.0 == a.label()).map(|k| k.1.clone());
                let state = match rest.or(known) { Some(r) => sentence(&r), None if ready && !a.on => "Off".into(), None if ready => "Checking".into(), None if key => "No key yet".into(), None => "Not installed".into() };
                let button = if key { "Paste key" } else if !ready { "Get it" } else if state == "Needs signing in" { "Sign in" } else { "" };
                Row { name: a.label().into(), state, on: a.on, ready, button }
            }).collect();
            me.show(|u| u.rows = rows);
        });
    }

    /// Try each account that hasn't been tried yet, so a dead one is known about before it's needed.
    fn check_accounts(self: &Arc<Self>, one_by_one: bool) {
        let me = self.clone();
        thread::spawn(move || {
            let dir = me.brain.lock().unwrap().dir.clone();
            let all = me.cfg.lock().unwrap().accounts.clone();
            let todo = all.into_iter().filter(|a| a.on && a.ready()).filter(|a| { let mut k = me.known.lock().unwrap(); let new = !k.iter().any(|k| k.0 == a.label()); if new { k.push((a.label().into(), "Checking".into())) } new });
            let mut running = vec![];
            for a in todo.collect::<Vec<_>>() {
                let (me, dir) = (me.clone(), dir.clone());
                let t = thread::spawn(move || {
                    let state = match brain::check(&a, &dir) { Ok(s) => s, Err(e) => me.brain.lock().unwrap().rest(a.label(), &e.to_string()).into() };
                    if let Some(k) = me.known.lock().unwrap().iter_mut().find(|k| k.0 == a.label()) { k.1 = state }
                    if me.ui.lock().unwrap().panel { me.rows() }
                });
                if one_by_one { let _ = t.join(); } else { running.push(t) }
            }
            for t in running { let _ = t.join(); }
        });
    }

    pub fn click(self: &Arc<Self>, h: Hit) {
        match h {
            Hit::Power => if self.ui.lock().unwrap().on { self.off() } else { self.on() },
            Hit::Settings => { self.show(|u| u.panel = !u.panel); self.rows(); if self.ui.lock().unwrap().panel { self.check_accounts(false) } }
            Hit::Yes => self.answer(true),
            Hit::No => self.answer(false),
            Hit::Stop => self.stop(),
            Hit::Quit => os::quit(),
            Hit::Bigger | Hit::Smaller => self.change(|c| c.size = (c.size + if h == Hit::Bigger { 0.15 } else { -0.15 }).clamp(0.7, 2.2)),
            Hit::NameOnly => self.change(|c| c.name_only = !c.name_only),
            Hit::Mic => {
                let me = self.clone();
                thread::spawn(move || {
                    let all = ears::microphones();
                    if all.is_empty() { return me.say(Mode::Problem, "No microphone found", "") }
                    let i = all.iter().position(|m| *m == me.cfg.lock().unwrap().mic).map_or(0, |i| (i + 1) % all.len());
                    me.change(|c| c.mic = all[i].clone());
                    if me.ui.lock().unwrap().on { me.off(); me.on() }
                });
            }
            Hit::Account(i) => self.change(|c| if let Some(a) = c.accounts.get_mut(i) { a.on = !a.on }),
            Hit::First(i) => self.change(|c| if i < c.accounts.len() { let a = c.accounts.remove(i); c.accounts.insert(0, a) }),
            Hit::Connect(i) => {
                let Some(a) = self.cfg.lock().unwrap().accounts.get(i).cloned() else { return };
                if a.kind == "key" {
                    match os::clipboard().map(|k| k.trim().to_string()).filter(|k| k.len() > 15 && k.len() < 400 && !k.contains(char::is_whitespace)) {
                        Some(k) => match os::set_secret(a.label(), &k) { Ok(()) => { self.forget_rest(); self.say(Mode::Done, &format!("{} key saved", a.label()), "") } Err(e) => self.say(Mode::Problem, &e.to_string(), "") },
                        None => { let _ = os::open_url(key_page(a.label())); self.say(Mode::Problem, "Copy your key, then press Paste key again", "") }
                    }
                } else if a.ready() {
                    self.forget_rest();
                    if let Err(e) = os::terminal(a.sign_in().unwrap_or("")) { self.say(Mode::Problem, &e.to_string(), "") }
                } else { let _ = os::open_url(get_page(&a.kind)); }
                self.rows();
            }
        }
    }

    fn forget_rest(&self) { if let Ok(mut b) = self.brain.try_lock() { let a = self.cfg.lock().unwrap().accounts.clone(); b.set(vec![]); b.set(a) } self.known.lock().unwrap().clear() }

    fn change(self: &Arc<Self>, f: impl FnOnce(&mut Config)) {
        let c = { let mut c = self.cfg.lock().unwrap(); f(&mut c); c.save(); c.clone() };
        self.show(|u| { u.size = c.size; u.name_only = c.name_only; u.mic = c.mic.clone() });
        let me = self.clone();
        thread::spawn(move || { me.brain.lock().unwrap().set(c.accounts); me.rows(); me.check_accounts(false) });
    }

    // ---------- listening ----------

    pub fn on(self: &Arc<Self>) {
        let (tx, rx) = channel::<()>();
        if self.mic.lock().unwrap().replace(tx).is_some() { return }
        self.show(|u| { u.on = true; u.loading = true });
        let me = self.clone();
        thread::spawn(move || {
            if let Ok(b) = me.brain.try_lock() { b.warm_up() }
            let mic = me.cfg.lock().unwrap().mic.clone();
            let (a, b, c) = (me.clone(), me.clone(), me.clone());
            let r = ears::listen(&model_dir(), &mic, move |t| a.quick(t), move |h| b.heard(h), move |e| { c.off(); c.say(Mode::Problem, &format!("The microphone stopped: {e}"), "") });
            match r {
                Ok(_listening) => { me.show(|u| u.loading = false); 
                    let mut first = true;
                    while rx.recv_timeout(Duration::from_secs(20)) == Err(RecvTimeoutError::Timeout) {
                        if std::mem::take(&mut first) { me.check_accounts(true) }
                        // The waiting AI helper is most of the memory used, so let it go after ten quiet minutes.
                        if me.last.lock().unwrap().elapsed() > Duration::from_secs(600) && me.now.lock().unwrap().is_none() { if let Ok(b) = me.brain.try_lock() { b.cool_down() } }
                    }
                }
                Err(e) => { me.off(); me.say(Mode::Problem, &e.to_string(), "") }
            }
        });
    }

    pub fn off(self: &Arc<Self>) {
        self.stop();
        *self.mic.lock().unwrap() = None; // the listening thread ends when this goes
        if let Ok(b) = self.brain.try_lock() { b.cool_down() }
        self.show(|u| { u.on = false; u.loading = false; u.mode = Mode::Idle });
    }

    pub fn quick(&self, t: &str) -> bool {
        instant::stop(t) || instant::parse(t).is_some() || (instant::yes_no(t).is_some() && self.asking.lock().unwrap().is_some())
    }

    fn for_us(&self, t: &str) -> bool {
        let named = instant::clean(t).0;
        if self.cfg.lock().unwrap().name_only && !named { return false }
        let recent = self.now.lock().unwrap().is_some() || self.last.lock().unwrap().elapsed() < Duration::from_secs(12);
        named || instant::for_us(t, recent)
    }

    pub fn heard(self: &Arc<Self>, h: Heard) {
        match h {
            Heard::Start => {
                self.more.store(true, Relaxed);
                // Look at the screen while the user is still talking.
                let me = self.clone();
                thread::spawn(move || {
                    if me.now.lock().unwrap().is_none() { let v = View::now(); *me.view.lock().unwrap() = Some((Instant::now(), Arc::new(v))) }
                });
            }
            Heard::Level(l) => { let show = { let mut u = self.ui.lock().unwrap(); u.level = l; u.mode == Mode::Hearing }; if show { os::repaint() } }
            // Other people's words are never shown, only what looks meant for the computer.
            Heard::Partial(t) => { if !instant::joins(&t) { self.more.store(false, Relaxed) } if self.for_us(&t) || instant::parse(&t).is_some() { if let Ok(b) = self.brain.try_lock() { b.warm_up() } self.show(|u| if !matches!(u.mode, Mode::Working | Mode::Ask) { u.mode = Mode::Hearing; u.text = sentence(&instant::clean(&t).1); u.note.clear() }) } }
            Heard::Pause(t, ended) => if instant::parse(&t).is_none() && self.for_us(&t) && self.now.lock().unwrap().is_none() { self.begin(&t, None, ended, false) },
            Heard::Final(t, ended) => { if !t.is_empty() { self.said(&t, ended) } self.more.store(false, Relaxed) }
        }
    }

    /// The user has finished a phrase.
    pub fn said(self: &Arc<Self>, t: &str, ended: Instant) {
        if self.talk { println!("heard: {t}") }
        // "Close every tab" ... "except this one" is one request with a breath in it.
        let before = self.now.lock().unwrap().as_ref().filter(|j| j.settled.load(Relaxed) && j.plan.is_none() && !j.yes).map(|j| j.text.clone());
        if let Some(b) = before.filter(|_| instant::joins(t) && !instant::stop(t)) { return self.begin(&format!("{}, {}", b.trim_end_matches(['.', '?', ',']), instant::clean(t).1), None, ended, true) }
        // Already working on exactly this from the pause a moment ago: let it act.
        if let Some(j) = self.now.lock().unwrap().as_ref().filter(|j| j.text == t && !j.settled.load(Relaxed)) { j.settled.store(true, Relaxed); return }
        if let Some(j) = self.now.lock().unwrap().as_ref().filter(|j| !j.settled.load(Relaxed)) { j.stop.store(true, Relaxed) }
        if instant::stop(t) { return self.stop() }
        if self.asking.lock().unwrap().is_some() { if let Some(y) = instant::yes_no(t) { return self.answer(y) } }
        let named = instant::clean(t).0;
        if self.cfg.lock().unwrap().name_only && !named { return self.quiet() }
        if let Some(p) = instant::parse(t) { return self.begin(t, Some(p), ended, true) }
        if self.for_us(t) { return self.begin(t, None, ended, true) }
        self.quiet()
    }

    fn quiet(&self) { self.show(|u| if u.mode == Mode::Hearing { u.mode = Mode::Idle }) }

    fn begin(self: &Arc<Self>, text: &str, plan: Option<Vec<Action>>, ended: Instant, settled: bool) {
        let j = Job { text: text.into(), plan, ended, settled: Arc::new(AtomicBool::new(settled)), stop: Arc::default(), yes: false };
        self.queue(j);
    }

    fn queue(self: &Arc<Self>, j: Job) {
        *self.asking.lock().unwrap() = None; // moving on is not a yes
        if let Some(old) = self.now.lock().unwrap().replace(j.clone()) { old.stop.store(true, Relaxed) }
        let _ = self.jobs.send(j);
    }

    pub fn stop(self: &Arc<Self>) {
        let was = self.now.lock().unwrap().take();
        *self.asking.lock().unwrap() = None;
        match was { Some(j) => { j.stop.store(true, Relaxed); self.say(Mode::Done, "Stopped", "") } None => self.show(|u| u.mode = Mode::Idle) }
    }

    fn answer(self: &Arc<Self>, yes: bool) {
        let Some(q) = self.asking.lock().unwrap().take() else { return };
        if !yes { return self.say(Mode::Done, "OK, I won't", "") }
        self.queue(Job { text: format!("Yes to \"{q}\". Carry on."), plan: None, ended: Instant::now(), settled: Arc::new(AtomicBool::new(true)), stop: Arc::default(), yes: true });
    }

    // ---------- doing ----------

    fn work(self: Arc<Self>, rx: Receiver<Job>) {
        while let Ok(j) = rx.recv() {
            if j.stop.load(Relaxed) { continue }
            let done = AtomicBool::new(false);
            thread::scope(|s| {
                // Esc stops the job. Presto's own Esc presses are short, so ask for it to be held a moment.
                s.spawn(|| { let mut n = 0; while !done.load(Relaxed) { n = if os::esc_down() { n + 1 } else { 0 }; if n == 3 && !j.stop.load(Relaxed) { self.stop() } thread::sleep(Duration::from_millis(20)) } });
                if j.plan.is_some() { self.do_plan(&j) } else { self.think(&j) }
                done.store(true, Relaxed);
            });
            let mut now = self.now.lock().unwrap();
            if now.as_ref().is_some_and(|n| Arc::ptr_eq(&n.stop, &j.stop)) { *now = None }
            drop(now);
            *self.last.lock().unwrap() = Instant::now();
        }
    }

    fn do_plan(self: &Arc<Self>, j: &Job) {
        let v = View { screen: os::Screen { area: [0, 0, 1280, 720], windows: vec![], elements: vec![] }, scale: 1.0 };
        let mut d = Doer { view: &v, stop: &j.stop, point: &os::point, allowed: true, canvas: None, pen: String::new(), tools: None, playing: String::new() };
        let mut end = String::new();
        for a in j.plan.as_ref().unwrap() {
            self.say(Mode::Working, &label(a, None, false), "");
            match if self.dry { Ok(Next::Go) } else { d.run(a) } { Ok(Next::Done(s)) => end = s, Ok(_) => end = if d.playing.is_empty() { label(a, None, true) } else { std::mem::take(&mut d.playing) }, Err(e) => return self.say(Mode::Problem, &e.to_string(), "") }
        }
        self.say(Mode::Done, &end, &seconds(j.ended.elapsed()));
    }

    fn think(self: &Arc<Self>, j: &Job) {
        let fresh = self.view.lock().unwrap().take().filter(|v| v.0.elapsed() < Duration::from_secs(6) && !j.yes).map(|v| v.1);
        let mut view = fresh.unwrap_or_else(|| Arc::new(View::now()));
        let low = format!(" {} ", j.text.to_lowercase());
        // A picture costs time, so send one only when the words point at the screen.
        let mut picture = [" this ", " that ", " here ", " see ", " screen ", " picture ", " image ", " looking at "].iter().any(|w| low.contains(w)) || view.screen.elements.len() < 4;
        let mut ask = format!("{}\nUSER SAID: {}", view.describe(instant::refers(&j.text)), instant::clean(&j.text).1);
        let (mut problems, mut first, mut did, mut opened) = (0, None::<Duration>, 0, false);
        // Every drawing starts by opening Paint, so do that while the AI is still thinking.
        let words = instant::clean(&j.text).1;
        if cfg!(windows) && !self.dry && ["draw ", "sketch "].iter().any(|w| words.starts_with(w)) && words.split(' ').count() < 16
            && !words.split(' ').any(|w| matches!(w, "it" | "that" | "this" | "next" | "above" | "below" | "beside" | "another" | "in" | "on" | "around" | "over" | "under")) {
            ask += "\n(A blank page in Paint is open, in front and ready. Start drawing.)";
            let (me, j) = (self.clone(), j.clone());
            thread::spawn(move || {
                while !j.settled.load(Relaxed) && !j.stop.load(Relaxed) { thread::sleep(Duration::from_millis(5)) }
                if !j.stop.load(Relaxed) && os::blank_page().is_ok() && me.talk { println!("{:>6} ms  Paint is up", j.ended.elapsed().as_millis()) }
            });
        }
        for round in 0..10 {
            let shot = if picture { view.picture() } else { None };
            let (mut buf, mut end, mut failed) = (String::new(), None::<Next>, None::<String>);
            let r = {
                let mut brain = self.brain.lock().unwrap();
                let mut d = Doer { view: &view, stop: &j.stop, point: &os::point, allowed: j.yes, canvas: None, pen: String::new(), tools: None, playing: String::new() };
                let mut line = |l: &str| {
                    if end.is_some() || failed.is_some() || j.stop.load(Relaxed) { return }
                    let Some(a) = read(l) else { return };
                    let more = || did == 0 && self.more.load(Relaxed) && j.ended.elapsed() < Duration::from_secs(5);
                    while (!j.settled.load(Relaxed) || more()) && !j.stop.load(Relaxed) { thread::sleep(Duration::from_millis(5)) }
                    if j.stop.load(Relaxed) { return }
                    if self.talk { println!("{:>6} ms  {}", j.ended.elapsed().as_millis(), l.trim()) }
                    let name = match &a { Action::Click { id: Some(i), .. } | Action::Close { id: Some(i), .. } => view.screen.elements.iter().find(|e| e.id == *i).map(|e| e.name.clone()), Action::Click { name, .. } => name.clone(), _ => None };
                    if !matches!(a, Action::Look | Action::Done { .. } | Action::Ignore | Action::Ask { .. } | Action::Wait { .. }) {
                        first.get_or_insert_with(|| j.ended.elapsed());
                        did += 1;
                        opened |= matches!(a, Action::Url { .. });
                        self.say(Mode::Working, &label(&a, name.as_deref(), false), "");
                    }
                    d.allowed = j.yes || match name.as_deref() { Some(n) => asked_for(&j.text, n), None => matches!(a, Action::Type { .. } | Action::Key { .. }) && said_send(&j.text) };
                    match if self.dry && !matches!(a, Action::Done { .. } | Action::Ask { .. } | Action::Ignore) { Ok(Next::Go) } else { d.run(&a) } {
                        Ok(Next::Go) => {}
                        // Say it's finished now; the AI's own sign-off can take another second.
                        Ok(Next::Done(s)) => { self.say(Mode::Done, if s.is_empty() { "Done" } else { &s }, &seconds(first.filter(|_| did == 1).unwrap_or(j.ended.elapsed()))); end = Some(Next::Done(s)) }
                        Ok(n) => end = Some(n),
                        Err(e) => failed = Some(e.to_string()),
                    }
                };
                if round == 0 { self.show(|u| { u.mode = Mode::Working; u.text = sentence(&instant::clean(&j.text).1); u.note.clear() }) }
                let r = brain.ask(&ask, shot.as_deref(), &j.stop, &mut |t| {
                    buf.push_str(t);
                    while let Some(i) = buf.find('\n') { let l: String = buf.drain(..=i).collect(); line(&l) }
                    // Act the moment an action is complete rather than waiting for the next line to begin.
                    if buf.trim_end().ends_with('}') && read(&buf).is_some() { line(&std::mem::take(&mut buf)) }
                });
                line(&buf);
                r
            };
            if j.stop.load(Relaxed) { return }
            if let Err(e) = r { return self.say(Mode::Problem, &e.to_string(), "") }
            if let Some(e) = failed {
                problems += 1;
                if problems > 2 { return self.say(Mode::Problem, &e, "") }
                view = Arc::new(View::now());
                picture = true;
                ask = format!("That step failed: {e}\nThe screen now:\n{}\nCarry on, or finish with done if it can't be done.", view.describe(true));
                continue;
            }
            match end {
                Some(Next::Look) => {
                    view = Arc::new(settle(&j.stop, opened));
                    opened = false;
                    picture = true;
                    ask = format!("The screen now:\n{}\nCarry on.", view.describe(true));
                }
                Some(Next::Ask(q)) => { *self.asking.lock().unwrap() = Some(q.clone()); return self.say(Mode::Ask, &q, "") }
                Some(Next::Ignore) => return self.show(|u| u.mode = Mode::Idle),
                Some(Next::Done(_)) => return,
                _ => return self.say(Mode::Done, "Done", &seconds(j.ended.elapsed())),
            }
        }
        self.say(Mode::Problem, "That took too many steps, so I stopped", "")
    }

    pub fn warm(&self) { let b = self.brain.lock().unwrap(); b.warm_up(); thread::sleep(Duration::from_millis(100)); b.wait_until_warm() }

    pub fn wait(&self) { while self.now.lock().unwrap().is_some() { thread::sleep(Duration::from_millis(20)) } }

    /// Runs one typed request and waits for it, for testing.
    pub fn run_once(self: &Arc<Self>, text: &str) {
        thread::sleep(Duration::from_millis(500));
        let v = View::now();
        *self.view.lock().unwrap() = Some((Instant::now(), Arc::new(v)));
        self.warm();
        let t = Instant::now();
        self.said(text, t);
        self.wait();
        println!("finished in {} ms, using {}", t.elapsed().as_millis(), self.brain.lock().unwrap().used);
    }
}

/// Wait for the screen to stop changing before looking at it again.
fn settle(stop: &AtomicBool, page: bool) -> View {
    let begun = Instant::now();
    thread::sleep(Duration::from_millis(if page { 500 } else { 200 }));
    let mark = |v: &View| (v.screen.windows.iter().find(|w| w.front).map(|w| w.title.clone()), v.screen.elements.len() / 4);
    let mut v = View::now();
    loop {
        let old = mark(&v);
        if stop.load(Relaxed) || begun.elapsed() > Duration::from_secs(5) { return v }
        thread::sleep(Duration::from_millis(120));
        v = View::now();
        // A page that has only drawn its frame has links nowhere yet.
        if mark(&v) == old && (!page || v.screen.elements.iter().filter(|e| e.kind == "link").count() > 6 || begun.elapsed() > Duration::from_secs(3)) { return v }
    }
}

fn sentence(s: &str) -> String {
    let mut c = s.chars();
    c.next().map(|f| f.to_uppercase().to_string() + c.as_str()).unwrap_or_default()
}

/// Plain words for what's happening, or what happened.
fn label(a: &Action, name: Option<&str>, past: bool) -> String {
    let p = |now: &str, then: &str| if past { then.to_string() } else { now.to_string() };
    let short = |s: &str| if s.chars().count() > 44 { s.chars().take(43).collect::<String>() + "…" } else { s.to_string() };
    match a {
        Action::Open { app } => format!("{} {app}", p("Opening", "Opened")),
        Action::Url { url } => {
            let host = url.split('/').nth(2).unwrap_or("").trim_start_matches("www.");
            if url.contains("search") { format!("{} {}", p("Searching", "Searched"), if host.contains("youtube") { "YouTube" } else { "Google" }) } else { format!("{} {host}", p("Opening", "Opened")) }
        }
        Action::Play { channel, search } => format!("{} {}", p("Finding", "Playing"), short(channel.as_deref().or(search.as_deref()).unwrap_or(""))),
        Action::Focus { window } => format!("{} {}", p("Switching to", "Switched to"), short(window)),
        Action::Click { .. } => format!("{} {}", p("Clicking", "Clicked"), name.map(short).unwrap_or_default()),
        Action::Type { .. } => p("Typing", "Typed it"),
        Action::Key { keys } => match keys.as_str() { "playpause" => "Play / pause".into(), "mute" => "Mute".into(), "nexttrack" => "Next".into(), "previoustrack" => "Previous".into(), k => sentence(&k.replace('+', " + ")) },
        Action::Draw { .. } => p("Drawing", "Drew it"),
        Action::Drag { .. } => p("Dragging", "Dragged it"),
        Action::Scroll { .. } => p("Scrolling", "Scrolled"),
        Action::Close { window, .. } => {
            // "(3) A video - YouTube - Memory usage" is just "A video" to a person.
            let n = name.or(window.as_deref()).unwrap_or("it").split(" - ").next().unwrap_or("it");
            format!("{} {}", p("Closing", "Closed"), short(n.strip_prefix('(').and_then(|r| r.split_once(") ")).map_or(n, |r| r.1)))
        }
        Action::Window { how } => sentence(how),
        Action::Volume { .. } => "Volume".into(),
        _ => p("Working", "Done"),
    }
}

fn key_page(name: &str) -> &'static str {
    match name { "Groq" => "https://console.groq.com/keys", "Gemini" => "https://aistudio.google.com/apikey", "OpenRouter" => "https://openrouter.ai/settings/keys", _ => "https://platform.deepseek.com/api_keys" }
}

fn get_page(kind: &str) -> &'static str {
    match kind { "claude" => "https://code.claude.com/docs/en/setup", "chatgpt" => "https://developers.openai.com/codex/cli", "grok" => "https://x.ai/cli", "kimi" => "https://www.kimi.com/code", _ => "https://qwen.ai/qwencode" }
}
