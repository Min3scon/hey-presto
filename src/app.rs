//! Joins it together: words come in, get sorted, and turn into actions.
use crate::{tube::{self, Channel}, 
    act::{Action, Doer, Next, Page, View, agreed, asked_for, enters, read, said_run, said_send},
    brain::{self, Account, Brain, everyone},
    ears::{self, Heard},
    gpt, instant, local, names, os, services,
    ui::{self, Hit, Mode, Painted, Row, Ui, paint_all},
};
use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::{
    collections::VecDeque,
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
        c.renew();
        c
    }
    /// Brings saved accounts up to date, because companies retire models and change their terms.
    fn renew(&mut self) {
        let old = services::retired();
        self.accounts.retain(|a| a.ready() || !old.iter().any(|o| o.label() == a.label()));
        for a in old.iter().cloned().chain(everyone().into_iter().rev()) {
            match self.accounts.iter_mut().find(|x| x.label() == a.label()) {
                Some(x) => (x.url, x.model) = (a.url, a.model),
                None if old.contains(&a) => {}
                // New ones go above the other web services, and below the apps somebody already has.
                None if a.kind == "here" => self.accounts.push(a),
                None => { let i = self.accounts.iter().rposition(|x| !matches!(x.kind.as_str(), "key" | "here")).map_or(0, |i| i + 1); self.accounts.insert(i, a) }
            }
        }
    }
    fn save(&self) {
        let _ = std::fs::create_dir_all(os::data_dir());
        let _ = std::fs::write(config_file(), serde_json::to_vec_pretty(self).unwrap_or_default());
    }
}

/// One request. It may start before the user has clearly finished, but it may not act until it's settled.
#[derive(Clone)]
struct Job {
    text: String,
    /// Steps that need no AI, done first.
    plan: Vec<Action>,
    /// What's left for the AI. Empty if the plan was everything.
    rest: String,
    /// The screen the plan was made from.
    view: Option<Arc<View>>,
    ended: Instant,
    /// When they had really finished. It may have been started before that.
    over: Arc<Mutex<Instant>>,
    settled: Arc<AtomicBool>,
    stop: Arc<AtomicBool>,
    /// Something has been done, so starting again would do it twice.
    acted: Arc<AtomicBool>,
    yes: bool,
}

pub struct App {
    cfg: Mutex<Config>,
    ui: Mutex<Ui>,
    brain: Mutex<Brain>,
    jobs: Sender<Job>,
    now: Mutex<Option<Job>>,
    /// Said while something else was being done. There's no limit to how many.
    next: Mutex<VecDeque<Job>>,
    /// The request waiting for a yes or no.
    asking: Mutex<Option<String>>,
    last: Mutex<Instant>,
    /// Hold the first step until this moment, because the user may still be adding to the request.
    hold: Mutex<Instant>,
    /// What the last check said about each account.
    known: Mutex<Vec<(String, String)>>,
    /// The services whose key page has been opened, so what's copied next is meant to be a key.
    paged: Mutex<Vec<String>>,
    /// The AI that has just taken over from another one. The brain sets it, and can't be asked while it's thinking.
    who: Arc<Mutex<Option<String>>>,
    /// The screen as it was last seen, and when.
    view: Mutex<Option<(Instant, Arc<View>)>>,
    /// The words inside pictures on that screen, read only when somebody might be pointing at them.
    text: Mutex<Option<(Instant, Vec<Vec<(String, [i32; 4])>>)>>,
    /// The names on that screen, for the ears to expect. Nothing else is ever locked while this is.
    names: Mutex<Arc<Vec<String>>>,
    mic: Mutex<Option<Sender<()>>>,
    turn: AtomicU64,
    /// Counts the times it was switched on, so what an earlier time started knows to end.
    ons: AtomicU64,
    looking: Mutex<()>,
    /// The app and page the last request opened, and when. The window may not be there yet.
    went: Mutex<Option<(Instant, String, String)>>,
    /// Web pages that have been on screen, newest last.
    pages: Mutex<VecDeque<Page>>,
    /// YouTube channels looked up while somebody was asking for one, by the words used. None while it's still looking.
    channels: Mutex<Vec<(Instant, String, Option<Option<Arc<Channel>>>)>>,
    /// Something an instant step found that needs the AI to choose from.
    given: Mutex<Option<String>>,
    /// Only written if somebody has put a log.txt beside the app.
    log: Option<Mutex<std::fs::File>>,
    /// The last request turned out not to be for Presto.
    ignored: AtomicBool,
    /// The AI that's next can be asked again and again while somebody is talking.
    eager: AtomicBool,
    /// Prints what happens, for testing from a terminal.
    pub talk: bool,
    /// Says what it would do without doing it, also for testing.
    dry: bool,
}

fn rest(u: &mut Ui, busy: bool) { u.note.clear(); if busy { u.mode = Mode::Working; u.text = "Thinking".into() } else { u.mode = Mode::Idle } }

fn seconds(d: Duration) -> String { format!("{:.1} s", d.as_secs_f32().max(0.1)) }

pub fn model_dir() -> PathBuf {
    let here = std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.to_path_buf())).unwrap_or_default();
    [here.join("speech"), here.join("../Resources/speech")].into_iter().find(|d| d.join("tokens.txt").exists()).unwrap_or(here.join("speech"))
}

impl App {
    pub fn new(talk: bool) -> Result<Arc<Self>> {
        os::full_speed();
        let cfg = Config::load();
        let brain = Brain::new(&os::data_dir(), cfg.accounts.clone())?;
        let who = brain.who.clone();
        let (tx, rx) = channel();
        let ui = Ui { on: false, loading: false, mode: Mode::Idle, text: String::new(), note: String::new(), level: 0.0, panel: false, more: false, rows: vec![], size: cfg.size, name_only: cfg.name_only, mic: cfg.mic.clone() };
        let long_ago = Instant::now().checked_sub(Duration::from_secs(60)).unwrap_or_else(Instant::now);
        let a = Arc::new(Self { cfg: Mutex::new(cfg), ui: Mutex::new(ui), brain: Mutex::new(brain), jobs: tx, now: Mutex::new(None), next: Mutex::default(), asking: Mutex::new(None), last: Mutex::new(long_ago), hold: Mutex::new(long_ago), known: Mutex::default(), paged: Mutex::default(), who, view: Mutex::new(None), text: Mutex::new(None), names: Mutex::default(), mic: Mutex::new(None), turn: AtomicU64::new(0), ons: AtomicU64::new(0), looking: Mutex::new(()), went: Mutex::new(None), pages: Mutex::default(), channels: Mutex::default(), given: Mutex::default(), log: log_file(talk), ignored: AtomicBool::new(false), eager: AtomicBool::new(false), talk, dry: talk && std::env::var_os("PRESTO_DRY").is_some() });
        let b = a.clone();
        thread::Builder::new().name("hands".into()).spawn(move || b.work(rx))?;
        let c = a.clone();
        thread::spawn(move || { os::load_apps(); c.learn() });
        Ok(a)
    }

    // ---------- screen ----------

    /// Notes for finding out what happened, in the terminal or the log.
    fn note(&self, s: impl FnOnce() -> String) {
        if self.talk { println!("{}", s()) } else if let Some(f) = &self.log { use std::io::Write; let _ = writeln!(f.lock().unwrap(), "{} {}", os::clock(), s()); }
    }

    fn show(&self, f: impl FnOnce(&mut Ui)) {
        f(&mut self.ui.lock().unwrap());
        os::repaint();
    }

    fn say(self: &Arc<Self>, mode: Mode, text: &str, note: &str) {
        self.note(|| format!("{:>6} ms  [{mode:?}] {text} {note}", self.now.lock().unwrap().as_ref().map_or(0, |j| j.ended.elapsed().as_millis())));
        self.show(|u| { u.mode = mode; u.text = text.into(); u.note = if note.chars().count() > 30 { note.chars().take(29).collect::<String>() + "…" } else { note.into() } });
        if matches!(mode, Mode::Done | Mode::Problem | Mode::Ask) {
            // Clear it once there's been time to read it, unless something newer is showing.
            // A question lapses too, so a "yeah" said to someone else later can't set it off.
            let (me, n) = (self.clone(), self.turn.fetch_add(1, Relaxed) + 1);
            let hold = Duration::from_millis(if mode == Mode::Ask { 20_000 } else { 2600 + if ui::long(text) { 65 } else { 45 } * text.len() as u64 });
            thread::spawn(move || {
                thread::sleep(hold);
                if me.turn.load(Relaxed) != n { return }
                let unanswered = me.asking.lock().unwrap().take().is_some();
                // Whatever was waiting behind the question would come as a surprise by now.
                if unanswered && !std::mem::take(&mut *me.next.lock().unwrap()).is_empty() { return me.say(Mode::Done, "No answer, so I left the rest", "") }
                let busy = me.busy();
                me.show(|u| if matches!(u.mode, Mode::Done | Mode::Problem | Mode::Ask) { rest(u, busy) })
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
            let mut rows: Vec<Row> = accounts.iter().enumerate().map(|(at, a)| {
                let ready = a.ready();
                let rest = resting.iter().find(|r| r.0 == a.label()).map(|r| r.1.clone());
                let key = a.kind == "key";
                let known = me.known.lock().unwrap().iter().find(|k| k.0 == a.label()).map(|k| k.1.clone());
                let half = a.wants().filter(|w| key && w.starts_with("still"));
                let state = match rest.or(known) { Some(r) => sentence(&r), None if ready && !a.on => "Off".into(), None if ready => "Checking".into(), None => half.map_or(services::about(a.label()).into(), sentence) };
                let here = a.kind == "here";
                let gpt = a.kind == "chatgpt";
                let paste = half.is_some() || me.paged.lock().unwrap().iter().any(|p| p == a.label());
                let button = if here { if ready { "Remove" } else { "Get 2.6 GB" } } else if key { if paste { "Paste key" } else if ready { "New key" } else { "Get a key" } } else if gpt && !ready || state == "Needs signing in" { "Sign in" } else if !ready && cfg!(target_os = "macos") && a.kind == "claude" { "Set up" } else if !ready { "Get it" } else { "" };
                Row { at, name: a.label().into(), state, on: a.on, ready, button }
            }).collect();
            // The order only means something for the ones that are set up.
            rows.sort_by_key(|r| !r.ready && !services::free(&r.name));
            me.show(|u| u.rows = rows);
        });
    }

    /// Try each account that hasn't been tried yet, so a dead one is known about before it's needed.
    fn check_accounts(self: &Arc<Self>, one_by_one: bool) {
        let me = self.clone();
        thread::spawn(move || {
            let all = me.cfg.lock().unwrap().accounts.clone();
            let todo = all.into_iter().filter(|a| a.on && a.ready()).filter(|a| { let mut k = me.known.lock().unwrap(); let new = !k.iter().any(|k| k.0 == a.label()); if new { k.push((a.label().into(), "Checking".into())) } new });
            let mut running = vec![];
            for a in todo.collect::<Vec<_>>() {
                let me = me.clone();
                let t = thread::spawn(move || { let _ = me.try_out(&a); });
                if one_by_one { let _ = t.join(); } else { running.push(t) }
            }
            for t in running { let _ = t.join(); }
        });
    }

    /// Finds out whether an account works, and remembers the answer.
    fn try_out(self: &Arc<Self>, a: &Account) -> Result<(), &'static str> {
        let dir = self.brain.lock().unwrap().dir.clone();
        let r = brain::check(a, &dir).map_err(|e| self.brain.lock().unwrap().rest(a.label(), &e.to_string()));
        let state = r.clone().unwrap_or_else(Into::into);
        { let mut k = self.known.lock().unwrap(); k.retain(|k| k.0 != a.label()); k.push((a.label().into(), state)) }
        if self.ui.lock().unwrap().panel { self.rows() }
        r.map(|_| ())
    }

    /// Saves a key somebody copied, tries it, and says on the bar what's left to do.
    fn new_key(self: &Arc<Self>, a: &Account, key: &str) {
        let n = a.label();
        if let Err(e) = a.keep(key) { return self.say(Mode::Problem, &e.to_string(), "") }
        self.forget_rest();
        self.rows();
        if let Some(w) = a.wants() { return self.say(Mode::Done, &format!("{n} {w}. Copy it, then press Paste key"), "") }
        self.say(Mode::Working, &format!("Trying {n}"), "");
        match self.try_out(a) {
            Ok(()) => { self.paged.lock().unwrap().retain(|p| p != n); self.show(|u| u.more = false); self.rows(); self.say(Mode::Done, &format!("{n} is ready"), "") }
            Err("wrong key") => self.say(Mode::Problem, &format!("{n} didn't accept that. Copy it again, then press Paste key"), ""),
            Err(e) => self.say(Mode::Problem, &format!("{n}: {e}"), ""),
        }
        self.check_accounts(false);
    }

    /// Downloads the model that runs on the Mac, or takes it off again.
    fn model(self: &Arc<Self>) {
        if local::ready() {
            let r = local::remove();
            self.forget_rest();
            return match r { Ok(()) => self.say(Mode::Done, "Removed, and 2.6 GB is free again", ""), Err(e) => self.say(Mode::Problem, &e.to_string(), "") }
        }
        let state = |s: Option<String>| {
            { let mut k = self.known.lock().unwrap(); k.retain(|k| k.0 != local::NAME); k.extend(s.map(|s| (local::NAME.into(), s))) }
            if self.ui.lock().unwrap().panel { self.rows() }
        };
        self.say(Mode::Done, "Downloading in the background. You can carry on", "");
        let so_far = std::cell::Cell::new(u64::MAX);
        let r = local::get(&|n| if so_far.replace(n) != n { state(Some(format!("Downloading {n}%"))) });
        // A second press while it's downloading changes nothing.
        if r.as_ref().is_err_and(|e| e.to_string().contains("already")) { return self.say(Mode::Done, "It's still downloading", "") }
        state(None);
        match r { Ok(()) => { self.forget_rest(); self.say(Mode::Done, "The AI on this Mac is ready", "") } Err(e) => self.say(Mode::Problem, &e.to_string(), "") }
    }

    /// Signs in to ChatGPT on OpenAI's own page, and gets the program for it first if it's missing.
    fn chatgpt(self: &Arc<Self>) {
        match gpt::sign_in(&|t| self.say(Mode::Working, t, "")) {
            Ok(plan) => { self.forget_rest(); self.show(|u| u.more = false); self.say(Mode::Done, &format!("ChatGPT is ready: {plan}"), ""); self.check_accounts(false) }
            Err(e) => { self.rows(); self.say(Mode::Problem, &e.to_string(), "") }
        }
    }

    /// Sets up Claude and signs in, in a Terminal window, then notices by itself when that's done.
    fn claude(self: &Arc<Self>) {
        static WAITING: AtomicBool = AtomicBool::new(false);
        if let Err(e) = os::terminal(&brain::claude_setup(brain::find("claude").as_deref())) { return self.say(Mode::Problem, &e.to_string(), "") }
        self.say(Mode::Done, "Terminal is setting up Claude. Sign in when your browser opens", "");
        if WAITING.swap(true, Relaxed) { return }
        let dir = self.brain.lock().unwrap().dir.clone();
        let begun = Instant::now();
        while begun.elapsed() < Duration::from_secs(900) {
            thread::sleep(Duration::from_secs(2));
            if brain::claude_plan(&dir).is_ok() {
                self.forget_rest();
                self.say(Mode::Done, "Claude is ready", "");
                self.check_accounts(false);
                break
            }
        }
        WAITING.store(false, Relaxed);
    }

    /// Puts the AI somebody asked for by name at the top of the list. `names` are the ones they could mean.
    fn prefer(self: &Arc<Self>, names: &[&str]) {
        let all = self.cfg.lock().unwrap().accounts.clone();
        let Some(a) = names.iter().find_map(|n| all.iter().find(|a| a.label() == *n && a.ready())) else {
            let offered = all.iter().any(|a| a.label() == names[0]);
            return self.say(Mode::Problem, &if offered { format!("{} isn't set up yet. Press the sliders to add it", names[0]) } else { format!("{} isn't offered, because its free terms rule this out", names[0]) }, "")
        };
        self.change(|c| if let Some(i) = c.accounts.iter().position(|x| x.label() == a.label()) { let mut a = c.accounts.remove(i); a.on = true; c.accounts.insert(0, a) });
        self.say(Mode::Done, &format!("Using {} now", a.label()), "");
    }

    /// How long an answer took, with which AI gave it if that has changed. A long answer has no room beside it, so there it waits for the next one.
    fn by(&self, text: &str, took: Duration) -> String {
        match self.who.lock().unwrap().take_if(|_| !ui::long(text)) { Some(w) => format!("{w}, {}", seconds(took)), None => seconds(took) }
    }

    pub fn click(self: &Arc<Self>, h: Hit) {
        match h {
            Hit::Power => if self.ui.lock().unwrap().on { self.off() } else { self.on() },
            Hit::Settings => { self.show(|u| { u.panel = !u.panel; u.more = false }); self.rows(); if self.ui.lock().unwrap().panel { self.check_accounts(false) } }
            Hit::More => self.show(|u| u.more = !u.more),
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
            // Switching it off and on also tries it again.
            Hit::Account(i) => self.change(|c| if let Some(a) = c.accounts.get_mut(i) { a.on = !a.on; self.known.lock().unwrap().retain(|k| k.0 != a.label()) }),
            Hit::First(i) => self.change(|c| if i < c.accounts.len() { let a = c.accounts.remove(i); c.accounts.insert(0, a) }),
            Hit::Connect(i) => {
                let Some(a) = self.cfg.lock().unwrap().accounts.get(i).cloned() else { return };
                if a.kind == "here" { let me = self.clone(); thread::spawn(move || me.model()); return }
                if a.kind == "claude" && cfg!(target_os = "macos") { let me = self.clone(); thread::spawn(move || me.claude()); return }
                if a.kind == "chatgpt" { let me = self.clone(); thread::spawn(move || me.chatgpt()); return }
                if a.kind == "key" {
                    // What's on the clipboard is only looked at once the button says so.
                    let paste = a.wants().is_some_and(|w| w.starts_with("still")) || self.paged.lock().unwrap().iter().any(|p| p == a.label());
                    match paste.then(os::clipboard).flatten().map(|k| k.trim().to_string()).filter(|k| a.fits(k)) {
                        // Trying it goes over the web, so not on the drawing thread.
                        Some(k) => { let me = self.clone(); thread::spawn(move || me.new_key(&a, &k)); return }
                        None => {
                            if let Some(p) = services::key_page(a.label()) { let _ = os::open_url(p); }
                            if !paste { self.paged.lock().unwrap().push(a.label().into()) }
                            let how = match a.wants() {
                                Some(w) if w.starts_with("still") => format!("{} {w}. Copy it, then press Paste key", a.label()),
                                _ if a.label() == "Cloudflare" => "There, press Use REST API, make a token and copy it. Then press Paste key".into(),
                                _ => "Make a key there and copy it. Then press Paste key".into(),
                            };
                            self.say(Mode::Problem, &how, "");
                        }
                    }
                } else if a.ready() {
                    self.forget_rest();
                    if let Err(e) = os::terminal(a.sign_in().unwrap_or("")) { self.say(Mode::Problem, &e.to_string(), "") }
                } else { let _ = os::open_url(get_page(&a.kind)); }
                self.rows();
            }
        }
    }

    /// Setting the accounts waits for Claude if it's just starting, so it isn't done on the bar's own thread.
    fn forget_rest(self: &Arc<Self>) {
        self.known.lock().unwrap().clear();
        let me = self.clone();
        thread::spawn(move || {
            if let Ok(mut b) = me.brain.try_lock() { let a = me.cfg.lock().unwrap().accounts.clone(); b.set(vec![]); b.set(a) }
            me.rows();
        });
    }

    fn change(self: &Arc<Self>, f: impl FnOnce(&mut Config)) {
        let c = { let mut c = self.cfg.lock().unwrap(); f(&mut c); c.save(); c.clone() };
        self.show(|u| { u.size = c.size; u.name_only = c.name_only; u.mic = c.mic.clone() });
        let me = self.clone();
        thread::spawn(move || { me.brain.lock().unwrap().set(c.accounts); me.rows(); me.check_accounts(false) });
    }

    // ---------- looking ----------

    fn look(&self) -> Duration {
        let asked = Instant::now();
        let _one = self.looking.lock().unwrap();
        // Another look that began after this one was asked for will do.
        if self.view.lock().unwrap().as_ref().is_some_and(|v| v.0 >= asked) { return Duration::ZERO }
        let t = Instant::now();
        let v = View::now();
        for p in v.pages() {
            let mut all = self.pages.lock().unwrap();
            // An address that's still being typed sits over the last page's title.
            if all.iter().any(|x| x.title == p.title && instant::host(&x.url) != instant::host(&p.url)) { continue }
            all.retain(|x| x.url != p.url);
            all.push_back(p);
            if all.len() > 60 { all.pop_front(); }
        }
        *self.view.lock().unwrap() = Some((t, Arc::new(v)));
        self.learn();
        t.elapsed()
    }

    /// Works out which names to expect from the last look at the screen.
    fn learn(&self) {
        let v = self.view.lock().unwrap().clone();
        let seen = v.iter().flat_map(|v| {
            let s = &v.1.screen;
            s.windows.iter().map(|w| w.title.as_str()).chain(s.elements.iter().filter(|e| matches!(e.kind, "link" | "tab" | "item" | "button")).map(|e| e.name.as_str()))
        });
        let new = Arc::new(names::collect(seen, &os::app_names()));
        *self.names.lock().unwrap() = new;
    }

    /// The names to expect in what's said next.
    pub fn expect(&self) -> Arc<Vec<String>> { self.names.lock().unwrap().clone() }

    /// What's on screen, unless it has probably changed since it was seen.
    fn seen(&self) -> Option<(Instant, Arc<View>)> {
        self.view.lock().unwrap().clone().filter(|v| v.0.elapsed() < Duration::from_secs(6) || os::idle() > v.0.elapsed())
    }

    /// Keeps up with the screen while listening, so it's already known when somebody speaks. Nothing leaves the computer here.
    /// It only looks again after the mouse or keyboard was used, or the window changed, and never spends more than a fortieth of the time on it.
    fn watch(self: &Arc<Self>, on: u64) {
        let me = self.clone();
        thread::spawn(move || {
            os::give_way();
            let (mut cost, mut last) = (Duration::ZERO, String::new());
            loop {
                thread::sleep(Duration::from_millis(400));
                if me.mic.lock().unwrap().is_none() || me.ons.load(Relaxed) != on { return }
                if me.now.lock().unwrap().is_some() || me.cfg.lock().unwrap().name_only { continue }
                let since = me.view.lock().unwrap().as_ref().map_or(Duration::from_secs(3600), |v| v.0.elapsed());
                let (idle, (front, full)) = (os::idle(), os::in_front());
                // Wait for a pause in the typing or scrolling, and stay out of the way of games and films. A changing title with nobody there isn't worth a look.
                if (front == last && idle > since) || idle < Duration::from_millis(300) || idle > Duration::from_secs(60) || full || since < (cost * 40).max(Duration::from_millis(1200)) { continue }
                cost = me.look();
                last = front;
            }
        });
    }

    /// Starts looking up whose videos these words are about.
    fn fetch(self: &Arc<Self>, words: &str) {
        let mut c = self.channels.lock().unwrap();
        c.retain(|c| c.0.elapsed() < Duration::from_secs(60));
        if c.iter().any(|c| c.1 == words) || c.iter().filter(|c| c.2.is_none()).count() > 2 { return }
        c.push((Instant::now(), words.into(), None));
        let (me, w) = (self.clone(), words.to_string());
        thread::spawn(move || {
            let r = tube::channel(&w).ok().map(Arc::new);
            if let Some(c) = me.channels.lock().unwrap().iter_mut().find(|c| c.1 == w) { c.2 = Some(r) }
        });
    }

    /// Whose videos these words are about, once that's known.
    fn channel(self: &Arc<Self>, words: &str, stop: &AtomicBool) -> Option<Arc<Channel>> {
        let end = Instant::now() + Duration::from_millis(2500);
        while !stop.load(Relaxed) && Instant::now() < end {
            self.fetch(words);
            {
                let c = self.channels.lock().unwrap();
                if let Some(r) = c.iter().find(|c| c.1 == words).and_then(|c| c.2.clone()) { return r }
                // Found from the first half of the sentence.
                if let Some(r) = c.iter().filter_map(|c| c.2.clone().flatten()).find(|c| c.named_in(words)) { return Some(r) }
            }
            thread::sleep(Duration::from_millis(8));
        }
        None
    }

    /// Brings back a page that was open before: its tab if that's still there, otherwise its address.
    fn recall(&self, t: &str) -> Option<(Vec<Action>, Option<Arc<View>>)> {
        let words = instant::again(t)?;
        let (named, said) = instant::clean(t);
        let page = ["tab", "page", "video", "site"].iter().any(|w| said.contains(w));
        // "Let's get back to it" turns up in videos, and "open discord again" means the app.
        if !page && (!named && ["get ", "go ", "bring "].iter().any(|p| said.starts_with(p)) && !self.recent() || !words.is_empty() && instant::known(&words.join(" "))) { return None }
        let seen = self.seen().map(|s| s.1);
        // Only the browser knows what was closed last.
        if words.is_empty() {
            let w = &seen.as_ref()?.screen.windows;
            if w.iter().any(|w| w.front && instant::browser(&w.app)) { return Some((vec![Action::Key { keys: format!("{}+shift+t", os::MOD) }], None)) }
            // The whole browser was closed, so its shortcut has nowhere to go.
            if w.iter().any(|w| instant::browser(&w.app)) { return None }
            return self.pages.lock().unwrap().back().map(|p| (vec![Action::Url { url: p.url.clone() }], None))
        }
        let is = |name: &str, title: &str| !title.is_empty() && name.strip_prefix('(').and_then(|r| r.split_once(") ")).map_or(name, |r| r.1).strip_prefix(title).is_some_and(|r| r.is_empty() || r.starts_with(" - "));
        let here = |p: &Page| seen.as_ref().is_some_and(|v| v.screen.elements.iter().any(|e| e.kind == "tab" && e.selected && is(&e.name, &p.title)));
        let tab = |p: &Page| seen.as_ref().and_then(|v| v.screen.elements.iter().find(|e| e.kind == "tab" && is(&e.name, &p.title)).map(|e| e.id.clone()));
        let pages = self.pages.lock().unwrap();
        let p = {
            // The newest of the best.
            match pages.iter().map(|p| (instant::fits(&words, &p.title, if page { &p.also } else { "" }), p)).filter(|x| x.0 > 0 && !here(x.1)).max_by_key(|x| x.0) {
                Some(p) => p.1,
                // Not seen on screen yet, but it may be in another tab.
                None => {
                    let v = seen?;
                    let id = v.screen.elements.iter().filter(|e| e.kind == "tab").map(|e| (instant::fits(&words, &e.name, ""), e)).filter(|x| x.0 > 0).max_by_key(|x| x.0)?.1.id.clone();
                    return Some((vec![Action::Click { id: Some(id), name: None, x: None, y: None, count: 1, right: false }], Some(v)))
                }
            }
        };
        Some(match tab(p) {
            Some(id) => (vec![Action::Click { id: Some(id), name: None, x: None, y: None, count: 1, right: false }], seen.clone()),
            None => (vec![match seen.as_ref().and_then(|v| v.screen.windows.iter().find(|w| is(&w.title, &p.title))) {
                Some(w) => Action::Focus { window: w.title.clone() }, // open behind, so not a second copy
                None => Action::Url { url: p.url.clone() },
            }], None),
        })
    }


    /// Finds what the user named on screen, with no AI.
    fn pick(&self, t: &str) -> Option<(Vec<Action>, Arc<View>)> {
        let (at, v) = self.seen()?;
        let click = |id, x, y| Action::Click { id, name: None, x, y, count: 1, right: false };
        if let Some(e) = v.pick(t) { return Some((vec![click(Some(e.id.clone()), None, None)], v.clone())) }
        let text = self.text.lock().unwrap();
        let p = v.spot(t, text.as_ref().filter(|x| x.0 == at).map(|x| x.1.as_slice())?)?;
        let p = v.told(p);
        Some((vec![click(None, Some(p[0]), Some(p[1]))], v.clone()))
    }

    /// Reads the words inside pictures, if this could be about them.
    fn read(self: &Arc<Self>, t: &str) {
        if instant::target(t).is_none() || instant::parse(t).is_some() || self.pick(t).is_some() { return }
        let Some((at, v)) = self.seen() else { return };
        { let mut x = self.text.lock().unwrap(); if x.as_ref().is_some_and(|x| x.0 == at) { return } *x = Some((at, vec![])); }
        let me = self.clone();
        // One monitor at a time, the one in use first, so its words are ready soonest.
        thread::spawn(move || for a in v.areas() {
            let t = Instant::now();
            let r = os::read_text(a);
            me.note(|| format!("read {} words in {} ms", r.len(), t.elapsed().as_millis()));
            match me.text.lock().unwrap().as_mut().filter(|x| x.0 == at) { Some(x) => x.1.push(r), None => return }
        });
    }

    /// What can be done at once, what's left for the AI, and the screen it was decided from.
    fn plan(&self, t: &str) -> (Vec<Action>, String, Option<Arc<View>>) {
        // "Hit subscribe" and "enter" turn up in videos and chat, so only the AI or a request just before makes them real.
        let c = instant::clean(t);
        if !c.0 && (matches!(c.1.as_str(), "enter" | "back" | "down" | "forward" | "close the window") || ["hit ", "pick ", "choose "].iter().any(|p| c.1.starts_with(p))) && !self.recent() { return (vec![], t.into(), None) }
        let (first, more) = instant::cut(t);
        // "Circle the search bar" needs no AI if there's no doubt which one it is.
        if let Some((shape, what)) = instant::marks(&c.1).filter(|_| more.is_empty())
            && let Some((a, v)) = self.pick(&format!("click {what}")) && let [Action::Click { id: Some(id), .. }] = &a[..] {
            return (vec![Action::Mark { shape: Some(shape.into()), id: Some(id.clone()), at: None, line: None, text: None, color: None }], String::new(), Some(v))
        }
        if let Some((mut a, v)) = self.recall(&first) {
            let (b, rest) = instant::steps(&more);
            a.extend(b);
            return (a, rest, v)
        }
        let named = |t: &str| self.pick(t).map(|(a, v)| (a, String::new(), Some(v)));
        if instant::points(t) { if let Some(p) = named(t) { return p } }
        // "Search for cats" means wherever they are, if that has a search of its own.
        if c.1.starts_with("search for ") && !c.1.contains(" on ") {
            let went = self.went.lock().unwrap().clone().filter(|w| w.0.elapsed() < Duration::from_secs(8)).map(|w| (w.1, w.2));
            match went.or_else(|| os::windows().into_iter().find(|w| w.front).map(|w| (w.app, w.title))) {
                Some((_, title)) if title.to_lowercase().contains("youtube") => { let (a, rest) = instant::steps(&c.1.replacen("search for", "search youtube for", 1)); return (a, rest, None) }
                Some((app, title)) if instant::searches(&app, &title) => return (vec![], t.into(), None),
                _ => {}
            }
        }
        let (a, rest) = instant::steps(t);
        if a.is_empty() { if let Some(p) = named(t) { return p } }
        (a, rest, None)
    }

    // ---------- listening ----------

    pub fn on(self: &Arc<Self>) {
        let (tx, rx) = channel::<()>();
        if self.mic.lock().unwrap().replace(tx).is_some() { return }
        let on = self.ons.fetch_add(1, Relaxed) + 1;
        self.show(|u| { u.on = true; u.loading = true });
        let me = self.clone();
        thread::spawn(move || {
            if let Ok(b) = me.brain.try_lock() { b.warm_up() }
            let mic = me.cfg.lock().unwrap().mic.clone();
            let (a, b, c, d) = (me.clone(), me.clone(), me.clone(), me.clone());
            let r = ears::listen(&model_dir(), &mic, move || d.expect(), move |t| a.quick(t), move |h| b.heard(h), move |e| { c.off(); c.say(Mode::Problem, &format!("The microphone stopped: {e}"), "") });
            match r {
                Ok(_listening) => { me.show(|u| u.loading = false); me.watch(on);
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
        *self.mic.lock().unwrap() = None; // the listening thread ends when this goes, so nothing new can begin after the stop
        self.stop();
        crate::marks::clear();
        let me = self.clone();
        thread::spawn(move || { let b = me.brain.lock().unwrap(); b.wait_until_warm(); if me.mic.lock().unwrap().is_none() { b.cool_down() } });
        self.show(|u| { u.on = false; u.loading = false; u.mode = Mode::Idle });
    }

    pub fn quick(&self, t: &str) -> bool {
        instant::stop(t) || (!self.unnamed(t) && (services::asked(t).is_some() || self.plan(t).1.is_empty())) || (instant::yes_no(t).is_some() && self.asking.lock().unwrap().is_some())
    }

    /// Just after something was done or while an answer is showing, what's said next is probably for Presto too.
    fn recent(&self) -> bool {
        let answering = { let u = self.ui.lock().unwrap(); u.mode == Mode::Done && ui::long(&u.text) };
        answering || self.now.lock().unwrap().as_ref().is_some_and(|j| j.settled.load(Relaxed) && (j.acted.load(Relaxed) || j.yes || instant::for_us(&j.text, false))) || self.last.lock().unwrap().elapsed() < Duration::from_secs(12)
    }

    /// The user wants to be called by name first, and wasn't.
    fn unnamed(&self, t: &str) -> bool { self.cfg.lock().unwrap().name_only && !instant::clean(t).0 }

    pub fn heard(self: &Arc<Self>, h: Heard) {
        if !self.talk && self.mic.lock().unwrap().is_none() { return }
        match h {
            Heard::Start => {
                *self.hold.lock().unwrap() = Instant::now() + Duration::from_millis(900);
                // Look at the screen while the user is still talking.
                let me = self.clone();
                if self.now.lock().unwrap().is_none() && !self.cfg.lock().unwrap().name_only { thread::spawn(move || {
                    // The talking in a full-screen film or game would set this off all the time.
                    let new = me.seen().is_some_and(|v| v.0.elapsed() < Duration::from_secs(1));
                    if !new && (me.recent() || !os::in_front().1) { me.look(); }
                }); }
            }
            Heard::Level(l) => { let show = { let mut u = self.ui.lock().unwrap(); u.level = l; u.mode == Mode::Hearing }; if show { os::repaint() } }
            Heard::Partial(t) => {
                // Only words that carry on from the request are worth waiting for, not any noise.
                *self.hold.lock().unwrap() = Instant::now() + Duration::from_millis(if instant::joins(&t) { 1500 } else { 0 });
                if self.unnamed(&t) { return }
                if let Ok(b) = self.brain.try_lock() { b.warm_up(); self.eager.store(b.eager(), Relaxed) }
                if instant::for_us(&t, self.recent()) && self.now.lock().unwrap().is_none() && let (Ok(b), Some(v)) = (self.brain.try_lock(), self.seen()) { b.early(|| v.1.describe(true, "")) }
                self.read(&t);
                if let Some(w) = instant::newest(&t).filter(|w| w.contains(' ') && instant::for_us(&t, false)) { self.fetch(&w) }
                // Always show what was heard, so it's never a mystery whether it's listening.
                self.show(|u| if !matches!(u.mode, Mode::Working | Mode::Ask) { u.mode = Mode::Hearing; u.text = sentence(&instant::clean(&t).1); u.note.clear() });
                // Start on the first words that sound like a request, so the screen is already with the AI when they stop. Putting it right afterwards costs a hundredth of a second.
                if self.eager.load(Relaxed) && self.asking.lock().unwrap().is_none() && t.split_whitespace().count() > 2 && instant::for_us(&t, self.recent()) && self.now.lock().unwrap().is_none() && services::asked(&t).is_none() && self.plan(&t).0.is_empty() { self.begin(&t, Instant::now(), false) }
            }
            Heard::Pause(t, ended) => if !self.unnamed(&t) && services::asked(&t).is_none() && self.plan(&t).0.is_empty() && instant::for_us(&t, self.recent()) && self.now.lock().unwrap().as_ref().is_none_or(|j| self.eager.load(Relaxed) && !j.settled.load(Relaxed) && !alike(&j.text, &t)) { self.begin(&t, ended, false) },
            Heard::Final(t, ended) => if t.is_empty() {
                // It was only noise after all.
                if let Some(j) = self.now.lock().unwrap().as_ref().filter(|j| !j.settled.load(Relaxed)) { j.stop.store(true, Relaxed) }
                self.quiet()
            } else { self.said(&t, ended) },
        }
    }

    /// The user has finished a phrase.
    pub fn said(self: &Arc<Self>, t: &str, ended: Instant) {
        self.note(|| format!("heard: {t}"));
        // "Close every tab" ... "except this one" is one request with a breath in it.
        let before = self.now.lock().unwrap().as_ref().filter(|j| j.settled.load(Relaxed) && !j.acted.load(Relaxed) && j.plan.is_empty() && !j.yes).map(|j| (j.text.clone(), j.stop.clone()));
        if let Some((b, stop)) = before.filter(|_| instant::joins(t) && !instant::stop(t) && !self.unnamed(t)) {
            stop.store(true, Relaxed);
            *self.now.lock().unwrap() = None;
            return self.begin(&format!("{}, {}", b.trim_end_matches(['.', '?', ',']), instant::clean(t).1), ended, true)
        }
        // Worked out before `now` is locked, because working it out looks at `now` too.
        let quick = self.plan(t).1.is_empty();
        // Already working on exactly this from the pause a moment ago: let it act.
        let same = self.now.lock().unwrap().clone().filter(|j| alike(&j.text, t) && !j.settled.load(Relaxed) && !j.stop.load(Relaxed) && !quick);
        if let Some(j) = same { *j.over.lock().unwrap() = ended; j.settled.store(true, Relaxed); return self.stage(&j, "Thinking") }
        if let Some(j) = self.now.lock().unwrap().as_ref().filter(|j| !j.settled.load(Relaxed)) { j.stop.store(true, Relaxed) }
        if instant::stop(t) { return self.stop() }
        if self.asking.lock().unwrap().is_some() { if let Some(y) = instant::yes_no(t) { return self.answer(y) } }
        if self.unnamed(t) { return self.quiet() }
        if let Some(names) = services::asked(t) { return self.prefer(names) }
        // Sound can change while something else is being done, without getting in its way.
        if let Some(p) = instant::parse(t).filter(|p| p.iter().all(|a| matches!(a, Action::Volume { .. })) && self.now.lock().unwrap().is_some()) {
            for a in p { if let Action::Volume { to, by } = a { let _ = os::volume(to, by); } }
            return
        }
        if quick || instant::maybe(t, self.recent()) { return self.begin(t, ended, true) }
        self.quiet()
    }

    /// "Listening" is only for when that's all it's doing.
    fn quiet(&self) { let busy = self.busy(); self.show(|u| if u.mode == Mode::Hearing { rest(u, busy) }) }

    /// Is it working on something that was asked for?
    fn busy(&self) -> bool { self.now.lock().unwrap().as_ref().is_some_and(|j| j.settled.load(Relaxed) && !j.stop.load(Relaxed)) }

    /// What it's doing about these words, once they're all said. Until then the bar shows the words themselves.
    fn stage(self: &Arc<Self>, j: &Job, doing: &str) {
        if j.settled.load(Relaxed) && !j.stop.load(Relaxed) && self.ui.lock().unwrap().mode != Mode::Done { self.say(Mode::Working, doing, &if j.yes { String::new() } else { sentence(&instant::clean(&j.text).1) }) }
    }

    fn begin(self: &Arc<Self>, text: &str, ended: Instant, settled: bool) {
        let (plan, rest, view) = self.plan(text);
        if settled && let Some((app, page)) = instant::place(&plan) { *self.went.lock().unwrap() = Some((Instant::now(), app, page)) }
        self.queue(Job { text: text.into(), plan, rest, view, ended, over: Arc::new(Mutex::new(ended)), settled: Arc::new(AtomicBool::new(settled)), stop: Arc::default(), acted: Arc::default(), yes: false });
    }

    fn queue(self: &Arc<Self>, j: Job) {
        *self.asking.lock().unwrap() = None; // moving on is not a yes
        let mut now = self.now.lock().unwrap();
        // Busy, so this waits its turn. An AI job reads it at its next step, so it can also be a change of mind.
        if now.as_ref().is_some_and(|n| n.settled.load(Relaxed) && !n.stop.load(Relaxed)) {
            // Half a request can't wait in line, and the whole of it is on its way.
            if !j.settled.load(Relaxed) { return }
            return self.next.lock().unwrap().push_back(j)
        }
        if let Some(old) = now.replace(j.clone()) { old.stop.store(true, Relaxed) }
        let _ = self.jobs.send(j);
    }

    pub fn stop(self: &Arc<Self>) {
        let was = self.now.lock().unwrap().take();
        self.next.lock().unwrap().clear();
        *self.asking.lock().unwrap() = None;
        match was { Some(j) => { j.stop.store(true, Relaxed); self.say(Mode::Done, "Stopped", "") } None => self.show(|u| u.mode = Mode::Idle) }
    }

    fn answer(self: &Arc<Self>, yes: bool) {
        let Some(q) = self.asking.lock().unwrap().take() else { return };
        if !yes {
            self.say(Mode::Done, "OK, I won't", "");
            let me = self.clone();
            thread::spawn(move || me.go_on(None)); // it may have to wait for a page
            return
        }
        self.queue(Job { text: format!("Yes to \"{q}\". Carry on."), plan: vec![], rest: "yes".into(), view: None, ended: Instant::now(), over: Arc::new(Mutex::new(Instant::now())), settled: Arc::new(AtomicBool::new(true)), stop: Arc::default(), acted: Arc::default(), yes: true });
    }

    // ---------- doing ----------

    fn work(self: Arc<Self>, rx: Receiver<Job>) {
        while let Ok(j) = rx.recv() {
            if j.stop.load(Relaxed) { continue }
            let done = AtomicBool::new(false);
            thread::scope(|s| {
                // Esc stops the job. Presto's own Esc presses are short, so ask for it to be held a moment.
                s.spawn(|| { let mut n = 0; while !done.load(Relaxed) { n = if os::esc_down() { n + 1 } else { 0 }; if n == 3 && !j.stop.load(Relaxed) { self.stop() } thread::sleep(Duration::from_millis(20)) } });
                if self.do_plan(&j) && !j.rest.is_empty() { self.think(&j) }
                done.store(true, Relaxed);
            });
            self.go_on(Some(&j));
            let busy = self.busy();
            self.show(|u| if u.mode == Mode::Working && !busy { rest(u, false) });
            if !self.ignored.swap(false, Relaxed) && j.settled.load(Relaxed) { *self.last.lock().unwrap() = Instant::now() }
        }
    }

    /// After `done`, starts whatever was said next, unless a question is still waiting for its answer.
    fn go_on(self: &Arc<Self>, done: Option<&Job>) {
        // All in one go, so nothing said at this moment is left behind and "stop" still works.
        let n = {
            let mut now = self.now.lock().unwrap();
            if now.as_ref().is_some_and(|n| done.is_none_or(|d| !Arc::ptr_eq(&n.stop, &d.stop))) { return }
            *now = None;
            if self.asking.lock().unwrap().is_none() { *now = self.next.lock().unwrap().pop_front() }
            now.clone()
        };
        // What's on screen has changed since it was said, so decide again what it means.
        *self.view.lock().unwrap() = None;
        let Some(mut n) = n else { return };
        if !n.yes && (n.view.is_some() || instant::target(&n.text).is_some()) {
            *self.view.lock().unwrap() = Some((Instant::now(), Arc::new(settle(&n.stop, false))));
            (n.plan, n.rest, n.view) = self.plan(&n.text);
        }
        let _ = self.jobs.send(n);
    }

    /// The steps that need no AI. False if one went wrong.
    fn do_plan(self: &Arc<Self>, j: &Job) -> bool {
        if j.plan.is_empty() { return true }
        while !j.settled.load(Relaxed) && !j.stop.load(Relaxed) { thread::sleep(Duration::from_millis(5)) }
        if j.stop.load(Relaxed) { return false }
        j.acted.store(true, Relaxed);
        let v = j.view.clone().unwrap_or_else(|| Arc::new(View::blank()));
        let mut d = Doer { view: &v, stop: &j.stop, point: &os::point, tell: &|t| self.say(Mode::Working, t, ""), allowed: true, asked: "", run: true, canvas: None, pen: String::new(), tools: None, playing: String::new(), home: None, loading: false };
        let mut end = String::new();
        let page = |a: &Action| matches!(a, Action::Url { .. } | Action::Play { .. });
        for (i, a) in j.plan.iter().enumerate() {
            // Scrolling or typing has to wait for the page that was just opened.
            if i > 0 && page(&j.plan[i - 1]) && !page(a) && !matches!(a, Action::Open { .. } | Action::Volume { .. }) && !self.dry { settle(&j.stop, true); }
            if j.stop.load(Relaxed) { return false }
            let name = match a { Action::Click { id: Some(i), .. } => v.find(i).ok().map(|e| e.name.clone()), Action::Click { .. } => instant::target(&j.text).map(|t| t.words.join(" ")), _ => None };
            let next = j.plan.get(i + 1).map(|a| label(a, None, false)).or((!j.rest.is_empty()).then(|| "the rest".into()));
            self.say(Mode::Working, &label(a, name.as_deref(), false), &next.map(|n| format!("then {}", n.to_lowercase())).unwrap_or_default());
            match if self.dry { Ok(Next::Go) } else { d.run(a) } {
                Ok(Next::List(l)) => { *self.given.lock().unwrap() = Some(l); self.think(&Job { plan: vec![], rest: j.text.clone(), view: None, ..j.clone() }); return false }
                Ok(Next::Done(s)) => end = s, Ok(Next::Ask(q)) => { *self.asking.lock().unwrap() = Some(q.clone()); self.say(Mode::Ask, &q, ""); return false } Ok(_) => end = if d.playing.is_empty() { label(a, name.as_deref(), true) } else { std::mem::take(&mut d.playing) }, Err(e) => { self.say(Mode::Problem, &e.to_string(), ""); return false } }
        }
        if j.rest.is_empty() { self.say(Mode::Done, &end, &seconds(j.ended.elapsed())) }
        true
    }

    fn think(self: &Arc<Self>, j: &Job) {
        let given = self.given.lock().unwrap().take().or_else(|| {
            let w = instant::newest(&j.text)?;
            self.say(Mode::Working, "Looking through the newest videos", "");
            Some(self.channel(&w, &j.stop)?.list())
        });
        let fresh = self.seen().filter(|_| !j.yes && j.plan.is_empty()).map(|v| v.1);
        let page = matches!(j.plan.last(), Some(Action::Url { .. } | Action::Play { .. }));
        // The AI can often say what to do on a page before it has loaded, so don't wait for it.
        let opening = page || matches!(j.plan.last(), Some(Action::Open { .. }));
        *crate::grid::BOARD.lock().unwrap() = None;
        if fresh.is_none() { self.stage(j, "Reading the screen") }
        let mut view = fresh.unwrap_or_else(|| Arc::new(if j.plan.is_empty() || self.dry { View::now() } else if opening { View::front() } else { settle(&j.stop, page) }));
        // Seeing the screen costs time, so leave it out of the few requests that can't be about it.
        let mut plain = j.plan.is_empty() && !j.yes && instant::general(&j.text);
        let mut picture = !plain && !opening && given.is_none() && (instant::refers(&j.text) || !j.plan.is_empty()) && !instant::elsewhere(&j.text, view.screen.windows.iter().map(|w| w.title.as_str()));
        let sees = os::pixels([0, 0, 1, 1], 1).is_some() && self.brain.lock().unwrap().sees();
        let already = if j.plan.is_empty() { String::new() } else { format!("\n(Already done, don't repeat: {}.{} Do the rest.)", j.plan.iter().map(|a| label(a, None, true)).collect::<Vec<_>>().join(", "), if page { " It's still loading, so it isn't shown here. If you know a better address on that site for this, open it now and it takes its place. Otherwise look." } else { "" }) };
        let mut home = match j.plan.last() { Some(Action::Url { url }) if url.trim_end_matches('/').matches('/').count() == 2 => Some(instant::host(url).to_string()), _ => None };
        let mut wish = instant::clean(&j.text).1;
        let before = if instant::earlier(&wish) { let p = self.pages.lock().unwrap(); if p.is_empty() { String::new() } else { format!("PAGES OPEN EARLIER, newest first. Go back to one with url:\n{}\n", p.iter().rev().take(10).map(|p| format!("\"{}\" {}", p.title, p.url)).collect::<Vec<_>>().join("\n")) } } else { String::new() };
        let before = before + &given.map(|l| choose(&l)).unwrap_or_default();
        let mut ask = format!("{}\n{before}USER SAID: {wish}{already}", view.describe(picture, if sees { &wish } else { "" }));
        let mut short = Some(format!("(They hadn't finished talking. The picture is the same as before.)\n{ask}"));
        // Whether the next round is about a game that's under way.
        let mut game = false;
        let sure = j.yes || !j.plan.is_empty() || instant::for_us(&j.text, false);
        // Only words plainly said to Presto can give permission for something that can't be undone.
        // The words of a yes repeat the question, so they'd allow it again and again.
        let mut own = if sure && !j.yes { wish.clone() } else { String::new() };
        // One yes covers the rest of the job, apart from anything serious that wasn't in the question.
        let mut yes = j.yes;
        // A command is serious, so a yes is for that one only.
        let mut run = yes && j.text.contains("Run that command");
        // How often the AI has asked again after a yes, and whether the question was its own rather than Presto's.
        let (mut again, mut its) = (0, false);
        let mut began = j.ended;
        let (mut problems, mut first, mut did, mut opened) = (0, None::<Duration>, 0, page);
        // The last things done, so a long job can carry on even if the AI starts a new conversation.
        let mut log: VecDeque<String> = VecDeque::new();
        let mut still = 0;
        // What was just done, shown while the next step is worked out.
        let mut last = String::new();
        // Every drawing starts by opening Paint, so do that while the AI is still thinking.
        let words = instant::clean(&j.text).1;
        if cfg!(windows) && !self.dry && ["draw ", "sketch "].iter().any(|w| words.starts_with(w)) && words.split(' ').count() < 16
            && !words.split(' ').any(|w| matches!(w, "it" | "that" | "this" | "next" | "above" | "below" | "beside" | "another" | "in" | "on" | "around" | "over" | "under")) {
            ask += "\n(A blank page in Paint is open, in front and ready. Start drawing.)";
            let (me, j) = (self.clone(), j.clone());
            thread::spawn(move || {
                while !j.settled.load(Relaxed) && !j.stop.load(Relaxed) { thread::sleep(Duration::from_millis(5)) }
                if !j.stop.load(Relaxed) && os::blank_page().is_ok() { me.note(|| format!("{:>6} ms  Paint is up", j.ended.elapsed().as_millis())) }
            });
        }
        // As many rounds as the job takes. It ends when it's finished, stopped, or nothing is happening.
        for round in 0.. {
            if j.stop.load(Relaxed) { return }
            let t = Instant::now();
            let shots = if picture { view.pictures() } else { &[] };
            self.note(|| format!("{:>6} ms  asking, {} pictures in {} ms, {} characters", j.ended.elapsed().as_millis(), shots.len(), t.elapsed().as_millis(), ask.len()));
            if round == 0 { self.stage(j, "Thinking") } else if self.ui.lock().unwrap().mode != Mode::Done { self.say(Mode::Working, if game { "Thinking about the next move" } else { "Thinking about the next step" }, &last) }
            let (mut buf, mut end, mut failed) = (String::new(), None::<Next>, None::<String>);
            let r = {
                let mut brain = self.brain.lock().unwrap();
                brain.long = game;
                brain.view = short.take().filter(|_| !j.yes).map(|s| (view.clone(), s));
                let mut d = Doer { view: &view, stop: &j.stop, point: &os::point, tell: &|t| self.say(Mode::Working, t, ""), allowed: yes, asked: if yes { &j.text } else { "" }, run: run || said_run(&own), canvas: None, pen: String::new(), tools: None, playing: String::new(), home: home.take(), loading: opened };
                let mut line = |l: &str| {
                    if end.is_some() || failed.is_some() || j.stop.load(Relaxed) { return }
                    let Some(a) = read(l) else { if !l.trim().is_empty() { self.note(|| format!("not an action: {}", l.trim())) } return };
                    let more = || did == 0 && *self.hold.lock().unwrap() > Instant::now() && j.ended.elapsed() < Duration::from_secs(5);
                    while (!j.settled.load(Relaxed) || more()) && !j.stop.load(Relaxed) { thread::sleep(Duration::from_millis(5)) }
                    if j.stop.load(Relaxed) { return }
                    if round == 0 && did == 0 { began = *j.over.lock().unwrap() }
                    self.note(|| format!("{:>6} ms  {}", j.ended.elapsed().as_millis(), l.trim()));
                    let name = match &a { Action::Click { id: Some(i), .. } | Action::Close { id: Some(i), .. } => view.screen.elements.iter().find(|e| e.id == *i).map(|e| e.name.clone()), Action::Click { x: Some(x), y: Some(y), .. } => view.risk(*x, *y), Action::Click { name, .. } => name.clone(), _ => None };
                    its = matches!(a, Action::Ask { .. });
                    if !matches!(a, Action::Look | Action::Done { .. } | Action::Ignore | Action::Ask { .. } | Action::Wait { .. }) {
                        first.get_or_insert_with(|| began.elapsed());
                        did += 1;
                        still = 0;
                        j.acted.store(true, Relaxed);
                        log.push_back(l.trim().chars().take(160).collect());
                        if log.len() > 12 { log.pop_front(); }
                        opened |= matches!(a, Action::Url { .. });
                        self.say(Mode::Working, &label(&a, name.as_deref(), false), "");
                        last = label(&a, name.as_deref(), true);
                    }
                    d.allowed = yes && name.as_deref().is_none_or(|n| agreed(&j.text, n)) || match name.as_deref() { Some(n) => asked_for(&own, n), None => matches!(a, Action::Type { .. } | Action::Key { .. }) && said_send(&own) };
                    let enter = matches!(&a, Action::Type { enter, text, .. } if *enter || text.contains('\n')) || matches!(&a, Action::Key { keys } if enters(keys));
                    match if self.dry && !matches!(a, Action::Done { .. } | Action::Ask { .. } | Action::Ignore | Action::Look) { Ok(Next::Go) } else { d.run(&a) } {
                        Ok(Next::Go) => {}
                        // Say it's finished now; the AI's own sign-off can take another second.
                        Ok(Next::Done(s)) => { self.say(Mode::Done, if s.is_empty() { "Done" } else { &s }, &self.by(&s, first.filter(|_| did == 1).unwrap_or(began.elapsed()))); end = Some(Next::Done(s)) }
                        Ok(n) => end = Some(n),
                        Err(e) => failed = Some(e.to_string()),
                    }
                    if enter && end.is_none() { run = false; d.run = said_run(&own) }
                };
                let r = brain.ask(&ask, shots, std::mem::take(&mut plain), &j.stop, &mut |t| {
                    buf.push_str(t);
                    while let Some(i) = buf.find('\n') { let l: String = buf.drain(..=i).collect(); line(&l) }
                    // Act the moment an action is complete rather than waiting for the next line to begin.
                    if buf.trim_end().ends_with('}') && read(&buf).is_some() { line(&std::mem::take(&mut buf)) }
                    // An answer shows as it's written, not once it's finished.
                    if let Some(s) = saying(&buf).filter(|_| j.settled.load(Relaxed) && !j.acted.load(Relaxed) && !j.stop.load(Relaxed)) { self.show(|u| { u.mode = Mode::Done; u.text = s; u.note.clear() }) }
                });
                line(&buf);
                r
            };
            // Nothing is shown or decided until they've finished talking.
            while !j.settled.load(Relaxed) && !j.stop.load(Relaxed) { thread::sleep(Duration::from_millis(5)) }
            if j.stop.load(Relaxed) { return }
            if let Err(e) = r { return self.say(Mode::Problem, &e.to_string(), "") }
            // Anything said meanwhile goes in with the next step: another job, or a change of mind.
            let extra: Vec<Job> = if matches!(end, Some(Next::Ask(_))) { vec![] } else { self.next.lock().unwrap().drain(..).collect() };
            let new: Vec<String> = extra.iter().map(|n| instant::clean(&n.text).1).collect();
            let so_far = |log: &VecDeque<String>| if log.is_empty() { String::new() } else { format!("Done so far for this:\n{}\n", log.iter().cloned().collect::<Vec<_>>().join("\n")) };
            if !new.is_empty() {
                let over = matches!(end, Some(Next::Done(_) | Next::Ignore));
                view = Arc::new(settle(&j.stop, opened));
                (opened, picture, still) = (false, true, 0);
                // A yes was for the job it was said about.
                (yes, run) = (false, false);
                if over { own.clear(); did = 0; first = None; began = extra[0].ended }
                for n in extra.iter().filter(|n| instant::for_us(&n.text, false)) { own += " "; own += &instant::clean(&n.text).1 }
                let new = new.join(", then ");
                wish = if over { new.clone() } else { format!("{wish}, then: {new}") };
                ask = if over { log.clear(); format!("{}\nUSER SAID: {new}", view.describe(true, if sees { &wish } else { "" })) }
                    else { format!("The screen now:\n{}\n{}The user has just added something. If it changes the job, follow it now. If it's another job, do it after this one. If it wasn't for you, carry on.\nUSER SAID: {wish}", view.describe(true, if sees { &wish } else { "" }), so_far(&log)) };
                continue;
            }
            if let Some(e) = failed {
                problems += 1;
                self.note(|| format!("{:>6} ms  that failed: {e}", j.ended.elapsed().as_millis()));
                if problems > 3 { return self.say(Mode::Problem, &e, "") }
                view = Arc::new(View::now());
                picture = true;
                ask = format!("That step failed: {e}\nThe screen now:\n{}\n{}Try another way, or finish with done if it can't be done.\nUSER SAID: {wish}", view.describe(true, if sees { &wish } else { "" }), so_far(&log));
                continue;
            }
            match end {
                Some(Next::Look) => {
                    self.say(Mode::Working, "Checking the screen", &last);
                    // Looking again and again without doing anything means it's stuck.
                    still += 1;
                    if still > 12 { return self.say(Mode::Problem, "Nothing was changing, so I stopped", "") }
                    problems = 0;
                    view = Arc::new(settle(&j.stop, opened));
                    opened = false;
                    picture = true;
                    ask = format!("The screen now:\n{}\n{}Carry on until it's finished.\nUSER SAID: {wish}", view.describe(true, if sees { &wish } else { "" }), so_far(&log));
                }
                Some(Next::List(l)) => {
                    still += 1;
                    if still > 4 { return self.say(Mode::Problem, "Couldn't find a video like that", "") }
                    self.say(Mode::Working, "Looking through the newest videos", "");
                    picture = false;
                    ask = format!("{}{}USER SAID: {wish}", so_far(&log), choose(&l));
                }
                Some(Next::Ask(q)) if yes && its && again < 3 && !crate::act::serious(&q) => {
                    again += 1;
                    picture = false;
                    ask = format!("They've already said yes, and that covers this too. Carry on without asking.\n{}USER SAID: {wish}", so_far(&log));
                }
                Some(Next::Told(t)) => {
                    (still, problems) = (0, 0);
                    // An AI that can't remember the board needs to see it again.
                    game = sees;
                    if !sees { view = Arc::new(View::now()) }
                    picture = !sees;
                    ask = if sees { format!("{t}\nUSER SAID: {wish}") } else { format!("The screen now:\n{}\n{t}\nUSER SAID: {wish}", view.describe(true, "")) };
                }
                Some(Next::Ask(q)) => { *self.asking.lock().unwrap() = Some(q.clone()); return self.say(Mode::Ask, &q, "") }
                Some(Next::Ignore) => { self.ignored.store(!j.acted.load(Relaxed), Relaxed); return self.show(|u| u.mode = Mode::Idle) }
                Some(Next::Done(_)) => return,
                _ => return self.say(Mode::Done, "Done", &self.by("", began.elapsed())),
            }
        }
    }

    pub fn warm(&self) { let b = self.brain.lock().unwrap(); b.warm_up(); thread::sleep(Duration::from_millis(100)); b.wait_until_warm() }

    pub fn wait(&self) { while self.now.lock().unwrap().is_some() { thread::sleep(Duration::from_millis(20)) } }

    /// Runs one typed request and waits for it, for testing.
    pub fn run_once(self: &Arc<Self>, text: &str) {
        thread::sleep(Duration::from_millis(500));
        self.look();
        self.read(text);
        self.warm();
        thread::sleep(Duration::from_millis(600)); // the words on screen are read while somebody is still talking
        let t = Instant::now();
        self.said(text, t);
        self.wait();
        println!("finished in {} ms, using {}", t.elapsed().as_millis(), self.brain.lock().unwrap().used);
    }
}

/// Wait for the screen to stop changing before looking at it again.
fn settle(stop: &AtomicBool, page: bool) -> View {
    let begun = Instant::now();
    let (was, site) = if page { crate::act::LEFT.lock().unwrap().clone() } else { Default::default() };
    // Without knowing the old page, give it time to go.
    thread::sleep(Duration::from_millis(match (page, was.is_empty()) { (false, _) => 200, (_, true) => 500, _ => 50 }));
    let mark = |v: &View| (v.screen.windows.iter().find(|w| w.front).map(|w| w.title.clone()), v.screen.elements.len() / 4);
    let (mut old, mut since) = (None, begun);
    loop {
        let t = Instant::now();
        let mut v = View::front();
        // After opening something, the other screens would only slow the AI down.
        if page { v.others.clear() }
        let now = Some(mark(&v));
        let same = now == old;
        old = now;
        if !same { since = t }
        // Asking the AI about a half-loaded page costs more than waiting for it. Some pages never keep still, though.
        let most = match page { false => 1200, true if t - since < Duration::from_millis(1500) => 9000, true => 5000 };
        if stop.load(Relaxed) || begun.elapsed() > Duration::from_millis(most) || !page && same { return v }
        if page {
            let e = &v.screen.elements;
            let doc = e.iter().filter(|e| e.kind == "document").max_by_key(|e| (e.rect[2] - e.rect[0]) as i64 * (e.rect[3] - e.rect[1]) as i64);
            let ready = match doc.and_then(|d| Some((os::address(&d.handle)?, d.rect))) {
                // Some sites send you to another address first.
                Some(((at, busy), p)) => (instant::host(&at) == site || begun.elapsed() > Duration::from_millis(1500)) && {
                    // An empty frame has links along the top and side, but nothing lower down.
                    let low = e.iter().filter(|e| matches!(e.kind, "link" | "item" | "button") && e.rect[2] > p[0] + (p[2] - p[0]) * 3 / 10 && (e.rect[1] + e.rect[3]) / 2 > p[1] + (p[3] - p[1]) * 6 / 10).count();
                    low >= 3 && at != was || !busy && t - since >= Duration::from_millis(1500)
                },
                None => t - since >= Duration::from_secs(3),
            };
            if ready { return v }
        }
        thread::sleep(Duration::from_millis(if page { 25 } else { 120 }));
    }
}

/// Part of the window itself or its tabs' own buttons, not something on the page.
pub fn skips(e: &os::Element) -> bool { matches!(e.name.as_str(), "Minimise" | "Minimize" | "Restore" | "Maximise" | "Maximize" | "Close") }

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
        Action::Play { video: Some(_), .. } => p("Opening the video", "Opened the video"),
        Action::Play { channel, search, .. } => format!("{} {}", p("Finding", "Playing"), short(channel.as_deref().or(search.as_deref()).unwrap_or(""))),
        Action::Focus { window } => format!("{} {}", p("Switching to", "Switched to"), short(window)),
        Action::Click { .. } => format!("{} {}", p("Clicking", "Clicked"), name.map(short).unwrap_or_default()),
        Action::Type { .. } => p("Typing", "Typed it"),
        Action::Key { keys } => match keys.as_str() { "playpause" => "Play / pause".into(), "mute" => "Mute".into(), "nexttrack" => "Next".into(), "previoustrack" => "Previous".into(), k => sentence(&k.replace('+', " + ")) },
        Action::Draw { .. } => p("Drawing", "Drew it"),
        Action::Drag { .. } => p("Dragging", "Dragged it"),
        Action::Grid { go, .. } => if go.is_empty() { p("Getting the next reply ready", "Got a reply ready") } else { p("Playing it", "Played it") },
        Action::Mark { .. } => p("Drawing on your screen", "Drew it"),
        Action::Unmark => p("Clearing the drawings", "Cleared"),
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

/// What to do with a list of videos.
fn choose(list: &str) -> String {
    format!("{list}Read what each one really is, then play the newest that is truly what was asked for, with {{\"do\":\"play\",\"video\":\"its id\"}}. A title rarely says it's a reaction, but a description that credits the original video does. If it's the wrong person's channel, or none of them fit, look for the right one.\n")
}

fn log_file(talk: bool) -> Option<Mutex<std::fs::File>> {
    if talk { return None }
    std::fs::OpenOptions::new().append(true).open(std::env::current_exe().ok()?.with_file_name("log.txt")).ok().map(Mutex::new)
}

/// The same words, whatever the capitals and full stops. The first try at hearing something has fewer of them.
fn alike(a: &str, b: &str) -> bool { let w = |s: &str| instant::clean(s).1; w(a) == w(b) }

/// The words so far of an answer that's still being written, up to the last whole one.
fn saying(line: &str) -> Option<String> {
    let (head, s) = line.split_once("\"say\"")?;
    if !head.contains("\"done\"") { return None }
    let s = s.trim_start_matches([':', ' ']).strip_prefix('"')?;
    let s = &s[..s.rfind(' ')?];
    Some(s.replace("\\n", " ").replace("\\\"", "\"").trim_end_matches('\\').into())
}

fn get_page(kind: &str) -> &'static str {
    match kind { "claude" => "https://code.claude.com/docs/en/setup", "grok" => "https://x.ai/cli", "kimi" => "https://www.kimi.com/code", _ => "https://qwen.ai/qwencode" }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_same_words_heard_twice_are_one_request() {
        assert!(alike("solve this puzzle", "Solve this puzzle.") && alike("Hey Presto, open that", "open that"));
        assert!(!alike("close the tab", "Close the tab next to it.") && !alike("play the one", "don't play the one"));
    }

    #[test]
    fn it_only_says_listening_when_nothing_is_going_on() {
        let mut u = Ui { on: true, loading: false, mode: Mode::Hearing, text: String::new(), note: "x".into(), level: 0.0, panel: false, rows: vec![], size: 1.0, name_only: false, mic: String::new(), more: false };
        rest(&mut u, true);
        assert!(u.mode == Mode::Working && u.text == "Thinking");
        rest(&mut u, false);
        assert!(u.mode == Mode::Idle);
    }

    #[test]
    fn an_answer_shows_while_it_is_written() {
        assert_eq!(saying(r#"{"do":"done","say":"It was \"clo"#).as_deref(), Some("It was"));
        assert_eq!(saying(r#"{"do":"done","say":"It was \"close\" at the"#).as_deref(), Some("It was \"close\" at"));
        assert_eq!(saying(r#"{"do": "done", "say": "Not bad at"#).as_deref(), Some("Not bad"));
        for s in [r#"{"do":"done","say":"Yes"#, r#"{"do":"open","app":"Paint an"#, ""] { assert_eq!(saying(s), None, "{s}") }
    }

    #[test]
    fn saved_accounts_are_brought_up_to_date() {
        let old = |n: &str| Account::key(n, "https://old.test", "old");
        let mine = Account::key("Mine", "http://localhost:1/v1", "m");
        let mut c = Config { accounts: vec![old("OpenRouter"), Account::cli("claude"), Account::cli("chatgpt"), old("Groq"), old("Gemini"), old("DeepSeek"), mine.clone()], ..Config::default() };
        c.renew();
        // Groq has a key here, and Gemini doesn't.
        // The model on the Mac itself comes after everything, where there is one.
        if local::offered() { assert_eq!(c.accounts.pop().unwrap().kind, "here") }
        let names: Vec<_> = c.accounts.iter().map(Account::label).collect();
        assert_eq!(names[..3], ["OpenRouter", "Claude", "ChatGPT"]);
        assert_eq!(names[names.len() - 5..], ["Cloudflare", "Vercel", "Groq", "DeepSeek", "Mine"]);
        assert!(c.accounts.iter().all(|a| a.model != "old") && c.accounts.contains(&mine));
        let free: Vec<_> = everyone().into_iter().filter(|a| a.kind == "key").map(|a| a.name).collect();
        assert_eq!(free, ["Cloudflare", "Vercel", "OpenRouter", "DeepSeek"]);
    }
}
