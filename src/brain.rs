//! Talks to whichever AI account is working, and moves to the next one when a limit is reached.
use crate::os;
use anyhow::{Result, anyhow, bail};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    io::{BufRead, BufReader, Read, Write},
    path::{Path, PathBuf},
    process::{Child, ChildStdin, Command, Stdio},
    sync::{Arc, Mutex, atomic::{AtomicBool, Ordering}, mpsc::{Receiver, channel}},
    time::{Duration, Instant},
};

pub const PROMPT: &str = include_str!("prompt.txt");

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Account {
    /// claude, chatgpt, grok, qwen, kimi, or key for a service reached with an API key.
    pub kind: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub model: String,
    #[serde(default = "yes")]
    pub on: bool,
}
fn yes() -> bool { true }

impl Account {
    pub fn cli(kind: &str) -> Self { Self { kind: kind.into(), name: String::new(), url: String::new(), model: String::new(), on: true } }
    pub fn key(name: &str, url: &str, model: &str) -> Self { Self { kind: "key".into(), name: name.into(), url: url.into(), model: model.into(), on: true } }
    pub fn label(&self) -> &str {
        match self.kind.as_str() { "claude" => "Claude", "chatgpt" => "ChatGPT", "grok" => "Grok", "qwen" => "Qwen", "kimi" => "Kimi", _ => &self.name }
    }
    /// The official app that has to be installed for this account, if it uses one.
    fn program(&self) -> Option<&'static str> {
        Some(match self.kind.as_str() { "claude" => "claude", "chatgpt" => "codex", "grok" => "grok", "qwen" => "qwen", "kimi" => "kimi", _ => return None })
    }
    pub fn sign_in(&self) -> Option<&'static str> {
        Some(match self.kind.as_str() { "claude" => "claude auth login", "chatgpt" => "codex login", "grok" => "grok login", "qwen" => "qwen auth", "kimi" => "kimi login", _ => return None })
    }
    pub fn ready(&self) -> bool {
        match self.program() { Some(p) => find(p).is_some(), None => os::secret(&self.name).is_some() || self.url.contains("//localhost") || self.url.contains("//127.0.0.1") }
    }
}

pub fn everyone() -> Vec<Account> {
    vec![
        Account::cli("claude"), Account::cli("chatgpt"), Account::cli("grok"), Account::cli("kimi"), Account::cli("qwen"),
        Account::key("Groq", "https://api.groq.com/openai/v1", "qwen/qwen3.8-27b"),
        Account::key("Gemini", "https://generativelanguage.googleapis.com/v1beta/openai", "gemini-3.5-flash-lite"),
        Account::key("OpenRouter", "https://openrouter.ai/api/v1", "google/gemma-4-26b-a4b-it:free"),
        Account::key("DeepSeek", "https://api.deepseek.com/v1", "deepseek-flash"),
    ]
}

/// Finds an AI company's own command-line app without starting a shell.
pub fn find(name: &str) -> Option<PathBuf> {
    let home = PathBuf::from(std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" })?);
    let file = if cfg!(windows) { format!("{name}.exe") } else { name.to_string() };
    let mut v: Vec<PathBuf> = std::env::var_os("PATH").map(|p| std::env::split_paths(&p).map(|d| d.join(&file)).collect()).unwrap_or_default();
    for d in [".local/bin", ".claude/local", ".grok/bin", ".kimi-code/bin", ".codex/bin", ".npm-global/bin", "AppData/Roaming/npm"] { v.push(home.join(d).join(&file)) }
    if cfg!(windows) {
        let npm = home.join("AppData/Roaming/npm/node_modules");
        if name == "claude" { v.push(npm.join("@anthropic-ai/claude-code/bin/claude.exe")) }
        if name == "codex" {
            // The ChatGPT app keeps its own copy in a folder named after the version.
            if let Ok(d) = std::fs::read_dir(home.join("AppData/Local/OpenAI/Codex/bin")) { v.extend(d.flatten().map(|f| f.path().join("codex.exe"))) }
        }
        if name == "qwen" { v.push(home.join("AppData/Local/qwen-code/bin/qwen.cmd")); v.push(home.join("AppData/Roaming/npm/qwen.cmd")) }
    } else {
        for d in ["/opt/homebrew/bin", "/usr/local/bin"] { v.push(Path::new(d).join(&file)) }
        if name == "codex" { v.push("/Applications/ChatGPT.app/Contents/Resources/codex".into()); v.push("/Applications/Codex.app/Contents/Resources/codex".into()) }
    }
    v.into_iter().find(|p| p.is_file())
}

fn command(p: &Path, dir: &Path) -> Command {
    let mut c = Command::new(p);
    c.current_dir(dir).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    os::quiet(&mut c);
    c
}

/// Claude Code, started once and kept ready so each request skips the start-up wait.
/// `owed` means the last answer was complete but its closing line is still to come. `told` means it knows what was said before it started.
struct Warm { child: Child, input: ChildStdin, lines: Receiver<String>, turns: u32, owed: u32, told: bool, model: String }

impl Drop for Warm { fn drop(&mut self) { let _ = self.child.kill(); let _ = self.child.wait(); } }

fn reader(r: impl Read + Send + 'static) -> Receiver<String> {
    let (tx, rx) = channel();
    std::thread::spawn(move || for l in BufReader::new(r).lines() { let Ok(l) = l else { break }; if tx.send(l).is_err() { break } });
    rx
}

/// Sonnet gets screens right; Haiku is quicker, and just as good at a plain question.
const SMART: &str = "claude-sonnet-5-6";
const QUICK: &str = "claude-haiku-5-5";

impl Warm {
    /// The first request on a fresh start is the slow one, so spend it now.
    fn ready(dir: &Path, a: &Account) -> Option<Self> {
        let mut w = Self::start(dir, a).ok()?;
        w.ask("Warm-up. Reply only {\"do\":\"ignore\"}", &[], &AtomicBool::new(false), &mut |_| {}).ok()?;
        Some(w)
    }

    fn start(dir: &Path, a: &Account) -> Result<Self> {
        let p = find("claude").ok_or_else(|| anyhow!("Claude Code isn't installed"))?;
        let model = if a.model.is_empty() { SMART } else { &a.model };
        let mut c = command(&p, dir);
        c.args(["-p", "--input-format", "stream-json", "--output-format", "stream-json", "--verbose", "--include-partial-messages", "--tools", "", "--strict-mcp-config",
            "--disable-slash-commands", "--no-session-persistence", "--effort", "low", "--model", model, "--system-prompt", &system()]);
        c.stderr(Stdio::null());
        let mut child = c.spawn()?;
        os::tie(&child);
        let input = child.stdin.take().unwrap();
        let lines = reader(child.stdout.take().unwrap());
        Ok(Self { child, input, lines, turns: 0, owed: 0, told: false, model: model.into() })
    }

    fn send(&mut self, v: Value) -> Result<()> {
        writeln!(self.input, "{v}")?;
        Ok(self.input.flush()?)
    }

    /// Changing model takes a few milliseconds, where a second Claude kept ready would take another 400 MB.
    fn switch(&mut self, model: &str) -> Result<()> {
        if self.model == model { return Ok(()) }
        self.model = model.into();
        self.send(json!({"type":"control_request","request_id":format!("model{}", self.turns),"request":{"subtype":"set_model","model":model}}))
    }

    fn ask(&mut self, text: &str, pictures: &[Vec<u8>], stop: &AtomicBool, say: &mut dyn FnMut(&str)) -> Result<()> {
        self.turns += 1;
        let mut content = vec![];
        for p in pictures { content.push(json!({"type":"image","source":{"type":"base64","media_type":"image/jpeg","data":base64(p)}})) }
        content.push(json!({"type":"text","text":text}));
        let message = json!({"type":"user","message":{"role":"user","content":content}});
        self.send(message.clone())?;
        let (mut stopped, begun) = (None::<Instant>, Instant::now());
        let mut spoke = false;
        // Claude Code takes most of a second to close each answer, and there's no need to wait for that.
        let mut owed = std::mem::take(&mut self.owed);
        let (mut last, mut again, mut cut) = (Instant::now(), false, false);
        // The first answer of all has Claude Code itself to wait for.
        let quiet = Duration::from_secs(if self.turns == 1 { 10 } else { 3 });
        loop {
            if stop.load(Ordering::Relaxed) && stopped.is_none() {
                stopped = Some(Instant::now());
                self.send(json!({"type":"control_request","request_id":format!("stop{}", self.turns),"request":{"subtype":"interrupt"}}))?;
            }
            if stopped.is_some_and(|t| t.elapsed() > Duration::from_secs(3)) { bail!("Claude didn't stop in time") }
            if stopped.is_none() && last.elapsed() > quiet && (!again || spoke) {
                // It has gone quiet. Cut it off, then carry on from what it did or ask once more.
                self.send(json!({"type":"control_request","request_id":format!("quiet{}", self.turns),"request":{"subtype":"interrupt"}}))?;
                owed += 1;
                if spoke { self.owed = owed; say("\n{\"do\":\"look\"}\n"); return Ok(()) }
                again = true;
                self.send(message.clone())?;
            }
            if !spoke && begun.elapsed() > Duration::from_secs(30) { bail!("Claude took too long to answer") }
            let line = match self.lines.recv_timeout(Duration::from_millis(30)) {
                Ok(l) => l,
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => continue,
                Err(_) => bail!("Claude Code closed"),
            };
            let Ok(v) = serde_json::from_str::<Value>(&line) else { continue };
            match v["type"].as_str() {
                Some("result") if owed > 0 => { owed -= 1; last = Instant::now(); if stopped.is_some() { stopped = Some(last) } }
                _ if owed > 0 => {}
                // A stop sent while the last answer was still closing missed this one, so send it again now that it has begun.
                Some("stream_event") if stopped.is_some() && !cut => {
                    cut = true;
                    self.send(json!({"type":"control_request","request_id":format!("cut{}", self.turns),"request":{"subtype":"interrupt"}}))?;
                }
                Some("stream_event") if spoke && stopped.is_none() && v["event"]["type"] == "message_stop" => { self.owed = 1; return Ok(()) }
                // The step it asked for is carried out inside `say`, which may take a while, so the quiet starts after it.
                Some("stream_event") => { if let Some(t) = v["event"]["delta"]["text"].as_str() { spoke = true; if stopped.is_none() { say(t) } } last = Instant::now() }
                Some("result") => {
                    if stopped.is_some() { return Ok(()) }
                    if v["is_error"].as_bool() == Some(true) { bail!("{}", v["result"].as_str().or(v["errors"][0].as_str()).unwrap_or("Claude had a problem")) }
                    return Ok(());
                }
                _ => {}
            }
        }
    }
}

fn system() -> String {
    let mac = "\nThis is a Mac. Shortcuts use cmd, not ctrl. There is no Paint: to draw, open https://jspaint.app first, then draw. Drawings there are black outlines only, so leave out \"color\" and \"fill\" and never promise colours. When an Apple app such as TextEdit or Pages asks about a file that was never saved, its \"Don't Save\" button is called \"Delete\".";
    format!("{PROMPT}{}\nThe user's region is {}, so use that country's sites.", if cfg!(target_os = "macos") { mac } else { "\nThis is a Windows PC. To draw, open Paint first." }, os::region())
}

pub fn base64(b: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut s = String::with_capacity(b.len().div_ceil(3) * 4);
    for c in b.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        for i in 0..4 { s.push(if i <= c.len() { T[(n >> (18 - 6 * i) & 63) as usize] as char } else { '=' }) }
    }
    s
}

/// Grok opens a web page by itself when its sign-in has lapsed. It rewrites this file whenever it's used, so an old one means that would happen.
fn grok_lapsed() -> bool {
    let home = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).unwrap_or_default();
    std::fs::metadata(Path::new(&home).join(".grok/auth.json")).and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).is_none_or(|age| age > Duration::from_secs(30 * 86400))
}

/// The other companies' apps answer one request per start.
fn once(a: &Account, dir: &Path, ask: &str, pictures: &[Vec<u8>], stop: &AtomicBool, say: &mut dyn FnMut(&str)) -> Result<()> {
    let p = find(a.program().unwrap_or("")).ok_or_else(|| anyhow!("{} isn't installed", a.label()))?;
    let mut c = command(&p, dir);
    if a.kind == "grok" && grok_lapsed() { bail!("Grok needs login") }
    let shot = dir.join("screen.jpg");
    struct Gone<'a>(&'a Path);
    impl Drop for Gone<'_> { fn drop(&mut self) { let _ = std::fs::remove_file(self.0); } }
    let _gone = Gone(&shot);
    if let Some(p) = pictures.first() { std::fs::write(&shot, p)? }
    let full = format!("{}\n\n{ask}", system());
    let mut stdin = Some(full.clone());
    match a.kind.as_str() {
        "chatgpt" => {
            c.args(["exec", "--json", "--ephemeral", "--skip-git-repo-check", "--ignore-user-config", "-s", "read-only", "-c", "model_reasoning_effort=\"low\""]);
            if !pictures.is_empty() { c.arg("-i").arg(&shot); }
            c.arg("-");
        }
        "grok" => { c.args(["-p", &full, "--output-format", "streaming-json", "--effort", "low", "--disable-web-search"]); stdin = None }
        "kimi" => { c.args(["-p", &full, "--output-format", "stream-json"]); stdin = None }
        "qwen" => { c.args(["--output-format", "stream-json", "--include-partial-messages", "--approval-mode", "plan"]); }
        k => bail!("Unknown account type {k}"),
    }
    if !a.model.is_empty() { c.args(["-m", &a.model]); }
    let mut child = c.spawn()?;
    os::tie(&child);
    if let Some(t) = stdin { child.stdin.take().unwrap().write_all(t.as_bytes())? } else { drop(child.stdin.take()) }
    let errors = reader(child.stderr.take().unwrap());
    let lines = reader(child.stdout.take().unwrap());
    let begun = Instant::now();
    let (mut wrong, mut spoke) = (String::new(), false);
    loop {
        if stop.load(Ordering::Relaxed) || begun.elapsed() > Duration::from_secs(90) { let _ = child.kill(); let _ = child.wait(); if spoke || stop.load(Ordering::Relaxed) { return Ok(()) } bail!("{} took too long to answer", a.label()) }
        match lines.recv_timeout(Duration::from_millis(30)) {
            Ok(l) => {
                let Ok(v) = serde_json::from_str::<Value>(&l) else { continue };
                if let Some(e) = v["error"]["message"].as_str().or_else(|| (v["type"] == "error").then(|| v["message"].as_str()).flatten()) { wrong = e.into(); continue }
                // Each app words its stream differently; these are the places the reply text turns up.
                let t = v["event"]["delta"]["text"].as_str()
                    .or_else(|| (v["item"]["type"] == "agent_message").then(|| v["item"]["text"].as_str()).flatten())
                    .or_else(|| (v["type"] == "text").then(|| v["data"].as_str().or(v["text"].as_str())).flatten())
                    .or_else(|| (a.kind == "kimi" && v["role"] == "assistant").then(|| v["content"].as_str().or(v["content"][0]["text"].as_str())).flatten());
                if let Some(t) = t {
                    if t.contains("[API Error") { wrong = t.into(); continue }
                    spoke = true;
                    say(t);
                }
            }
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
            Err(_) => break,
        }
    }
    let ok = child.wait()?.success();
    if !wrong.is_empty() { bail!("{wrong}") }
    if !spoke {
        let said: Vec<String> = errors.try_iter().filter(|_| !ok).collect();
        bail!("{}", said.iter().find(|l| l.to_lowercase().contains("error")).or(said.last()).cloned().unwrap_or_else(|| format!("{} gave no answer", a.label())))
    }
    Ok(())
}

/// Web requests through the system's own security, waiting at most this many seconds for an answer to begin.
pub fn web_client(secs: u64) -> ureq::Agent {
    use ureq::tls::{RootCerts, TlsConfig, TlsProvider};
    ureq::Agent::config_builder().timeout_connect(Some(Duration::from_secs(6))).timeout_recv_response(Some(Duration::from_secs(secs))).http_status_as_error(false)
        .tls_config(TlsConfig::builder().provider(TlsProvider::NativeTls).root_certs(RootCerts::PlatformVerifier).build()).build().into()
}

/// Any service that speaks the common chat format: Groq, Gemini, OpenRouter, DeepSeek, or a model on this computer.
fn web(a: &Account, past: &[(String, String)], ask: &str, pictures: &[Vec<u8>], stop: &AtomicBool, say: &mut dyn FnMut(&str)) -> Result<()> {
    let mut messages = vec![json!({"role":"system","content":system()})];
    for (u, r) in past { messages.push(json!({"role":"user","content":u})); messages.push(json!({"role":"assistant","content":r})) }
    messages.push(if pictures.is_empty() { json!({"role":"user","content":ask}) } else {
        let mut c = vec![json!({"type":"text","text":ask})];
        // Free allowances are small, so they only get the screen in use.
        c.extend(pictures.iter().take(1).map(|p| json!({"type":"image_url","image_url":{"url":format!("data:image/jpeg;base64,{}", base64(p))}})));
        json!({"role":"user","content":c})
    });
    let mut body = json!({"model":a.model,"messages":messages,"stream":true});
    // Thinking first would make every step slower.
    match a.name.as_str() { "Groq" => body["reasoning_effort"] = json!("none"), "OpenRouter" => body["reasoning"] = json!({"effort":"none"}), _ => {} }
    let mut r = web_client(40).post(format!("{}/chat/completions", a.url.trim_end_matches('/'))).header("Authorization", format!("Bearer {}", os::secret(&a.name).unwrap_or_default())).send_json(body)?;
    if r.status().as_u16() >= 400 {
        let code = r.status().as_u16();
        // Many free models can only read. The list of controls is usually enough for them.
        if !pictures.is_empty() && matches!(code, 400 | 404 | 413 | 415 | 422) { return web(a, past, ask, &[], stop, say) }
        let v: Value = r.body_mut().read_json().unwrap_or_default();
        let why = v["error"]["message"].as_str().or(v[0]["error"]["message"].as_str()).unwrap_or("no reason given");
        bail!("{} said no ({code}{}): {why}", a.label(), if code == 429 { ", limit reached" } else { "" })
    }
    for l in BufReader::new(r.body_mut().as_reader()).lines() {
        if stop.load(Ordering::Relaxed) { return Ok(()) }
        let l = l?;
        let Some(d) = l.strip_prefix("data:") else { continue };
        if let Ok(v) = serde_json::from_str::<Value>(d.trim()) { if let Some(t) = v["choices"][0]["delta"]["content"].as_str() { say(t) } }
    }
    Ok(())
}

/// How long to leave an account alone after an error, and why in plain words.
fn trouble(e: &str) -> (u64, &'static str) {
    let low = e.to_lowercase();
    if ["limit", "quota", "429", "credit", "usage", "exceeded"].iter().any(|w| low.contains(w)) { return (30, "limit reached") }
    if ["log in", "login", "sign in", "401", "token", "authenticat", "unauthorized", "api key"].iter().any(|w| low.contains(w)) { return (24 * 60, "needs signing in") }
    (1, "not answering")
}

/// Finds out whether an account really works, by asking it something tiny. Gives its state in a word or two.
pub fn check(a: &Account, dir: &Path) -> Result<String> {
    if a.kind == "claude" {
        // Claude can say which plan it's on without being asked anything.
        let p = find("claude").ok_or_else(|| anyhow!("not installed"))?;
        let mut c = command(&p, dir);
        c.args(["auth", "status"]).stdin(Stdio::null());
        let v: Value = serde_json::from_slice(&c.output()?.stdout)?;
        if v["loggedIn"].as_bool() != Some(true) { bail!("needs login") }
        let plan = v["subscriptionType"].as_str().unwrap_or("");
        return Ok(if plan.is_empty() { "Ready".into() } else { format!("{}{} plan", plan[..1].to_uppercase(), &plan[1..]) });
    }
    let (ask, go) = ("Test. Reply only {\"do\":\"ignore\"}", AtomicBool::new(false));
    if a.kind == "key" { web(a, &[], ask, &[], &go, &mut |_| {})? } else { once(a, dir, ask, &[], &go, &mut |_| {})? }
    Ok("Ready".into())
}

pub struct Brain {
    pub dir: PathBuf,
    accounts: Vec<Account>,
    warm: Arc<Mutex<Option<Warm>>>,
    /// Accounts to leave alone until a time, after a limit or a failure.
    resting: Vec<(String, Instant, String)>,
    past: Vec<(String, String)>,
    renewing: Arc<AtomicBool>,
    pub used: String,
}

impl Brain {
    pub fn new(data: &Path, accounts: Vec<Account>) -> Result<Self> {
        let dir = data.join("ai");
        std::fs::create_dir_all(dir.join(".claude"))?;
        // Coding plugins the user may have would slow Claude down and change how it answers here.
        std::fs::write(dir.join(".claude/settings.json"), json!({"enabledPlugins": plugins().into_iter().filter(|p| !p.starts_with("project-boundary")).map(|p| (p, false)).collect::<std::collections::BTreeMap<_, _>>()}).to_string())?;
        Ok(Self { dir, accounts, warm: Arc::default(), resting: vec![], past: vec![], renewing: Arc::default(), used: String::new() })
    }

    pub fn set(&mut self, a: Vec<Account>) {
        if self.accounts != a { self.accounts = a; self.resting.clear(); *self.warm.lock().unwrap() = None }
    }

    /// Whether an account is ready takes a look at the disk, so it's only asked of as many as are needed.
    fn usable(&self) -> impl Iterator<Item = &Account> {
        let now = Instant::now();
        self.accounts.iter().filter(move |a| a.on && !self.resting.iter().any(|r| r.0 == a.label() && r.1 > now) && a.ready())
    }

    fn order(&self) -> Vec<Account> { self.usable().cloned().collect() }

    /// Leave this account alone for a while, so later requests don't wait for it to fail again.
    pub fn rest(&mut self, label: &str, why: &str) -> &'static str {
        let (mins, note) = trouble(why);
        self.resting.retain(|r| r.0 != label);
        self.resting.push((label.into(), Instant::now() + Duration::from_secs(mins * 60), note.into()));
        note
    }

    pub fn resting(&self) -> Vec<(String, String)> {
        self.resting.iter().filter(|r| r.1 > Instant::now()).map(|r| (r.0.clone(), r.2.clone())).collect()
    }

    /// Start Claude in the background if it's next in line, so it's ready by the time the user finishes speaking.
    pub fn warm_up(&self) {
        let Some(a) = self.usable().next().filter(|a| a.kind == "claude").cloned() else { return };
        let (w, dir) = (self.warm.clone(), self.dir.clone());
        std::thread::spawn(move || {
            let mut w = w.lock().unwrap();
            if w.as_mut().is_some_and(|w| w.child.try_wait().ok().flatten().is_none()) { return }
            *w = Warm::ready(&dir, &a);
        });
    }

    pub fn wait_until_warm(&self) { drop(self.warm.lock()) }

    pub fn cool_down(&self) { if let Ok(mut w) = self.warm.try_lock() { *w = None } }

    /// Sends one request and passes back the reply as it arrives. Tries each account in turn.
    /// Whether the AI that's next in line can see pictures.
    pub fn sees(&self) -> bool { self.usable().next().is_some_and(|a| a.kind == "claude") }

    /// `plain` is for a question that has nothing to do with the screen.
    pub fn ask(&mut self, text: &str, pictures: &[Vec<u8>], plain: bool, stop: &AtomicBool, say: &mut dyn FnMut(&str)) -> Result<()> {
        let mut why = String::new();
        for a in self.order() {
            let mut got = String::new();
            let mut tell = |t: &str| { got.push_str(t); say(t) };
            let r = match a.kind.as_str() {
                "claude" => {
                    let mut w = self.warm.lock().unwrap();
                    if w.as_mut().is_none_or(|w| w.child.try_wait().ok().flatten().is_some()) { *w = Warm::start(&self.dir, &a).ok() }
                    let r = match w.as_mut() {
                        Some(w) => {
                            let before = if std::mem::replace(&mut w.told, true) { String::new() } else { earlier(&self.past) };
                            let model = if plain { QUICK } else { SMART };
                            if a.model.is_empty() { w.switch(model) } else { Ok(()) }.and_then(|_| w.ask(&format!("{before}{text}"), pictures, stop, &mut tell))
                        }
                        None => Err(anyhow!("Claude Code didn't start")),
                    };
                    if r.is_err() { *w = None }
                    // Every answer makes the next one slower, so get a fresh start ready while nobody is waiting.
                    if w.as_ref().is_some_and(|w| w.turns > 8) && !self.renewing.swap(true, Ordering::Relaxed) {
                        let (w, dir, a, busy) = (self.warm.clone(), self.dir.clone(), a.clone(), self.renewing.clone());
                        std::thread::spawn(move || {
                            let new = Warm::ready(&dir, &a);
                            let mut w = w.lock().unwrap();
                            // It may have been switched off or replaced in the meantime.
                            if new.is_some() && w.as_ref().is_some_and(|w| w.turns > 8) { *w = new }
                            drop(w);
                            busy.store(false, Ordering::Relaxed);
                        });
                    }
                    r
                }
                "key" => web(&a, &self.past[self.past.len().saturating_sub(6)..], text, pictures, stop, &mut tell),
                _ => {
                    let before = self.past.last().map(|p| format!("(Last request: {} You did: {})\n", said(&p.0), p.1.replace('\n', " "))).unwrap_or_default();
                    once(&a, &self.dir, &format!("{before}{text}"), pictures, stop, &mut tell)
                }
            };
            match r {
                Ok(()) => {
                    self.used = a.label().into();
                    self.past.push((format!("USER SAID: {}", said(text)), got));
                    if self.past.len() > 20 { self.past.remove(0); }
                    return Ok(());
                }
                // Part of the job may already be done, so another AI must not start it again. Nor may one that was told to stop.
                Err(e) if !got.is_empty() || stop.load(Ordering::Relaxed) => return Err(e),
                Err(e) => {
                    why = e.to_string();
                    self.rest(a.label(), &why);
                }
            }
        }
        if why.is_empty() {
            if let Some(r) = self.resting().first() { bail!("{}: {}. Add another AI in settings.", r.0, r.1) }
            bail!("No AI is connected yet. Open settings to add one.")
        }
        bail!("{why}")
    }
}

/// The last few requests, for a conversation that has just begun.
fn earlier(past: &[(String, String)]) -> String {
    if past.is_empty() { return String::new() }
    let l: Vec<String> = past.iter().map(|(u, r)| format!("They said: {}\nYou did: {}", said(u), r.trim().replace('\n', " "))).collect();
    format!("Earlier, already dealt with:\n{}\n\nNow:\n", l.join("\n"))
}

fn said(t: &str) -> &str { t.rsplit("USER SAID: ").next().unwrap_or(t) }

/// Names of the Claude Code plugins this user has, so they can be left out here.
fn plugins() -> Vec<String> {
    let Some(home) = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }) else { return vec![] };
    std::fs::read_to_string(Path::new(&home).join(".claude/settings.json")).ok().and_then(|s| serde_json::from_str::<Value>(&s).ok())
        .and_then(|v| Some(v["enabledPlugins"].as_object()?.keys().cloned().collect())).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    /// A stand-in AI service that gives one fixed reply to every request.
    fn fake(status: &'static str, body: &'static str) -> String {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let at = format!("http://{}/v1", l.local_addr().unwrap());
        std::thread::spawn(move || for s in l.incoming() {
            let mut s = s.unwrap();
            let mut r = BufReader::new(s.try_clone().unwrap());
            let mut len = 0;
            loop {
                let mut h = String::new();
                r.read_line(&mut h).unwrap();
                if let Some(n) = h.to_lowercase().strip_prefix("content-length:") { len = n.trim().parse().unwrap() }
                if h == "\r\n" || h.is_empty() { break }
            }
            r.read_exact(&mut vec![0; len]).unwrap();
            write!(s, "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
        });
        at
    }

    fn brain(a: Vec<Account>) -> Brain {
        let d = std::env::temp_dir().join(format!("presto-test-{}-{}", std::process::id(), a.len()));
        Brain::new(&d, a).unwrap()
    }

    const GOOD: &str = "data: {\"choices\":[{\"delta\":{\"content\":\"{\\\"do\\\":\\\"ig\"}}]}\n\ndata: {\"choices\":[{\"delta\":{\"content\":\"nore\\\"}\"}}]}\n\ndata: [DONE]\n\n";

    #[test]
    fn a_fresh_start_knows_what_came_before() {
        assert_eq!(earlier(&[]), "");
        let e = earlier(&[("USER SAID: draw a house".into(), "{\"do\":\"draw\"}\n{\"do\":\"done\"}".into())]);
        assert!(e.contains("They said: draw a house\nYou did: {\"do\":\"draw\"} {\"do\":\"done\"}") && e.ends_with("Now:\n") && !e.contains("USER SAID"), "{e}");
    }

    #[test]
    fn moves_on_when_a_limit_is_reached_and_remembers() {
        let mut b = brain(vec![
            Account::key("Full", &fake("429 Too Many Requests", r#"{"error":{"message":"Rate limit reached"}}"#), "m"),
            Account::key("Fresh", &fake("200 OK", GOOD), "m"),
        ]);
        let mut got = String::new();
        let t = Instant::now();
        b.ask("USER SAID: hi", &[], false, &AtomicBool::new(false), &mut |s| got += s).unwrap();
        assert_eq!((got.as_str(), b.used.as_str()), (r#"{"do":"ignore"}"#, "Fresh"));
        assert!(t.elapsed() < Duration::from_secs(1), "switching took {:?}", t.elapsed());
        assert_eq!(b.resting(), vec![("Full".to_string(), "limit reached".to_string())]);
        assert_eq!(b.order().len(), 1);
    }

    #[test]
    fn says_so_when_every_account_is_used_up() {
        let mut b = brain(vec![Account::key("Full", &fake("429 Too Many Requests", "{}"), "m")]);
        let e = b.ask("USER SAID: hi", &[], false, &AtomicBool::new(false), &mut |_| {}).unwrap_err().to_string();
        assert!(e.contains("limit"), "{e}");
        let e = b.ask("USER SAID: hi", &[], false, &AtomicBool::new(false), &mut |_| {}).unwrap_err().to_string();
        assert!(e.contains("Full: limit reached"), "{e}");
    }

    /// A service that turns down anything with a picture in it, like a text-only model.
    #[test]
    fn asks_again_without_the_picture() {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let at = format!("http://{}/v1", l.local_addr().unwrap());
        std::thread::spawn(move || for s in l.incoming() {
            let mut s = s.unwrap();
            let mut r = BufReader::new(s.try_clone().unwrap());
            let mut len = 0;
            loop {
                let mut h = String::new();
                r.read_line(&mut h).unwrap();
                if let Some(n) = h.to_lowercase().strip_prefix("content-length:") { len = n.trim().parse().unwrap() }
                if h == "\r\n" || h.is_empty() { break }
            }
            let mut body = vec![0; len];
            r.read_exact(&mut body).unwrap();
            let (status, body) = if String::from_utf8_lossy(&body).contains("image_url") { ("400 Bad Request", "{}") } else { ("200 OK", GOOD) };
            write!(s, "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
        });
        let mut got = String::new();
        web(&Account::key("Reader", &at, "m"), &[], "hi", &[vec![1, 2, 3]], &AtomicBool::new(false), &mut |t| got.push_str(t)).unwrap();
        assert_eq!(got, "{\"do\":\"ignore\"}");
    }

    #[test]
    fn encodes_pictures() { assert_eq!((base64(b"Man"), base64(b"Ma"), base64(b"M")), ("TWFu".into(), "TWE=".into(), "TQ==".into())) }
}
