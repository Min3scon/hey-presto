//! Talks to whichever AI account is working, and moves to the next one when a limit is reached.
use crate::{act::View, gpt::{self, Gpt}, instant, local, marks, os, services};
use anyhow::{Result, anyhow, bail};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    io::{BufRead, BufReader, Read, Write},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{Arc, Mutex, OnceLock, atomic::{AtomicBool, Ordering}, mpsc::{Receiver, RecvTimeoutError, Sender, channel}},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

pub const PROMPT: &str = include_str!("prompt.txt");
/// Free models need a few more words to choose the right first step.
const EXTRA: &str = include_str!("extra.txt");

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Account {
    /// claude, chatgpt, grok, qwen, kimi, key for a service reached with an API key, or here for the model on the Mac itself.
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
        Some(match self.kind.as_str() { "claude" => "claude", "grok" => "grok", "qwen" => "qwen", "kimi" => "kimi", _ => return None })
    }
    pub fn sign_in(&self) -> Option<&'static str> {
        Some(match self.kind.as_str() { "claude" => "claude auth login", "grok" => "grok login", "qwen" => "qwen auth", "kimi" => "kimi login", _ => return None })
    }
    pub fn ready(&self) -> bool {
        if self.kind == "here" { return local::ready() }
        if self.kind == "chatgpt" { return gpt::there() }
        match self.program() { Some(p) => find(p).is_some(), None => self.wants().is_none() }
    }
    /// The account ID and key somebody pasted. Only Cloudflare needs the ID, and the two are kept together as "ID key".
    fn saved(&self) -> (String, String) {
        let s = secret(&self.name).unwrap_or_default();
        match s.split_once(' ') { Some((id, key)) => (id.into(), key.into()), None => (String::new(), s) }
    }
    /// What still has to be pasted before it can be used.
    pub fn wants(&self) -> Option<&'static str> {
        if self.url.contains("//localhost") || self.url.contains("//127.0.0.1") { return None }
        let (id, key) = self.saved();
        match (self.url.contains("{id}") && id.is_empty(), key.is_empty()) {
            (false, false) => None,
            (true, false) => Some("still needs the account ID"),
            (false, true) if !id.is_empty() => Some("still needs the token"),
            _ => Some("no key yet"),
        }
    }
    /// Whether this looks like a key, and not just whatever was copied last.
    pub fn fits(&self, t: &str) -> bool {
        let cloudflare = self.url.contains("{id}");
        let least = if cloudflare { 40 } else { 16 };
        t.len() < 400 && (cloudflare && !t.contains(char::is_whitespace) && account_id(t).is_some()
            || t.len() >= least && t.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b)))
    }
    /// Saves what was copied. Cloudflare's two halves can come in either order, and its token may be able to tell us the ID.
    pub fn keep(&self, copied: &str) -> Result<()> {
        let Some((accounts, _)) = self.url.split_once("/{id}") else { return os::set_secret(&self.name, copied) };
        let (id, key) = join(self.saved(), copied, || own_id(accounts, copied));
        os::set_secret(&self.name, &format!("{id} {key}"))
    }
}

/// The tests never touch the real keys.
fn secret(name: &str) -> Option<String> {
    if !cfg!(test) { return os::secret(name) }
    Some(match name { "Cloudflare" => "0123456789abcdef0123456789abcdef a-token", "Half" => " a-token", "Other half" => "0123456789abcdef0123456789abcdef ", "Groq" => "a-key", _ => return None }.into())
}

/// Cloudflare's account ID is 32 letters and numbers. It's also in the address of every page there, so copying that works too.
fn account_id(t: &str) -> Option<String> {
    t.split(|c: char| !c.is_ascii_alphanumeric()).find(|w| w.len() == 32 && w.bytes().all(|b| b.is_ascii_hexdigit())).map(Into::into)
}

/// Puts what was copied with the half already there. A new token may belong to another account, so its own ID wins.
fn join((id, key): (String, String), copied: &str, own: impl FnOnce() -> Option<String>) -> (String, String) {
    match account_id(copied) { Some(i) => (i, key), None => (own().unwrap_or(id), copied.into()) }
}

/// Asks Cloudflare which account a token belongs to. Not every token is allowed to say, and it could be more than one.
fn own_id(accounts: &str, token: &str) -> Option<String> {
    let v: Value = client().get(accounts).header("Authorization", format!("Bearer {token}")).call().ok()?.body_mut().read_json().ok()?;
    match v["result"].as_array()?.as_slice() { [one] => account_id(one["id"].as_str()?), _ => None }
}

pub fn everyone() -> Vec<Account> {
    let mut all: Vec<_> = ["claude", "chatgpt", "grok", "kimi", "qwen"].map(Account::cli).into();
    all.extend(services::offered());
    // Last, for when none of the others can answer.
    if local::offered() { all.push(Account { name: local::NAME.into(), ..Account::cli("here") }) }
    all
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
        if name == "qwen" { v.push(home.join("AppData/Local/qwen-code/bin/qwen.cmd")); v.push(home.join("AppData/Roaming/npm/qwen.cmd")) }
    } else {
        for d in ["/opt/homebrew/bin", "/usr/local/bin"] { v.push(Path::new(d).join(&file)) }
    }
    v.into_iter().find(|p| p.is_file())
}

/// What signs somebody in to Claude in a Mac's Terminal, getting Anthropic's own program for it first if it's missing. The full path, because a new install isn't on the PATH yet.
pub fn claude_setup(there: Option<&Path>) -> String {
    match there {
        Some(p) => format!("'{}' auth login", p.display().to_string().replace('\'', r"'\''")),
        None => r#"set -o pipefail; curl -fsSL https://claude.ai/install.sh | bash && "$HOME/.local/bin/claude" auth login"#.into(),
    }
}

pub fn command(p: &Path, dir: &Path) -> Command {
    let mut c = Command::new(p);
    c.current_dir(dir).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    os::quiet(&mut c);
    c
}

/// Claude Code, started once and kept ready so each request skips the start-up wait.
/// `owed` means the last answer was complete but its closing line is still to come. `told` means it knows what was said before it started.
struct Warm { child: Child, input: Sender<String>, lines: Receiver<String>, turns: u32, owed: u32, told: bool, model: String, smart: String, shown: Option<Arc<View>> }

impl Drop for Warm { fn drop(&mut self) { let _ = self.child.kill(); let _ = self.child.wait(); } }

/// Writing to a program that has stopped reading waits for ever, so it happens on a thread of its own.
pub fn writer(mut w: impl Write + Send + 'static) -> Sender<String> {
    let (tx, rx) = channel::<String>();
    std::thread::spawn(move || for l in rx { if writeln!(w, "{l}").and_then(|_| w.flush()).is_err() { break } });
    tx
}

pub fn reader(r: impl Read + Send + 'static) -> Receiver<String> {
    let (tx, rx) = channel();
    std::thread::spawn(move || for l in BufReader::new(r).lines() { let Ok(l) = l else { break }; if tx.send(l).is_err() { break } });
    rx
}

/// Only said when nothing at all came back, so asking again can't do anything twice.
const SILENT: &str = "Claude took too long to answer";

/// Opus got all 29 test screens right and Sonnet 27, and it was as quick. It uses more of the allowance, and Pro has the smallest one.
/// Haiku is quicker still, and just as good at a plain question.
fn smart(plan: &str) -> &'static str { if matches!(plan, "" | "pro") { "claude-sonnet-5-6" } else { "claude-opus-5-6" } }
const QUICK: &str = "claude-haiku-5-5";

/// The Claude plan that's signed in, such as "max". Gives an error if nobody is.
pub fn claude_plan(dir: &Path) -> Result<String> {
    // Claude can say which plan it's on without being asked anything.
    let p = find("claude").ok_or_else(|| anyhow!("not installed"))?;
    let mut c = command(&p, dir);
    c.args(["auth", "status"]).stdin(Stdio::null());
    let v: Value = serde_json::from_slice(&c.output()?.stdout)?;
    if v["loggedIn"].as_bool() != Some(true) { bail!("needs login") }
    let plan = v["subscriptionType"].as_str().unwrap_or("").to_string();
    *PLAN.lock().unwrap() = plan.clone();
    Ok(plan)
}
/// Kept, so a Claude that has to be replaced starts sooner.
static PLAN: Mutex<String> = Mutex::new(String::new());

impl Warm {
    /// The first request on a fresh start is the slow one, so spend it now.
    fn ready(dir: &Path, a: &Account) -> Option<Self> {
        let mut w = Self::start(dir, a).ok()?;
        w.ask("Warm-up. Reply only {\"do\":\"ignore\"}", &[], &AtomicBool::new(false), &mut |_| {}).ok()?;
        Some(w)
    }

    fn start(dir: &Path, a: &Account) -> Result<Self> {
        let p = find("claude").ok_or_else(|| anyhow!("Claude Code isn't installed"))?;
        let smart = if a.model.is_empty() { smart(&{ let p = PLAN.lock().unwrap().clone(); if p.is_empty() { claude_plan(dir).unwrap_or_default() } else { p } }) } else { &a.model };
        let mut c = command(&p, dir);
        c.args(["-p", "--input-format", "stream-json", "--output-format", "stream-json", "--verbose", "--include-partial-messages", "--tools", "", "--strict-mcp-config",
            "--disable-slash-commands", "--no-session-persistence", "--effort", "low", "--model", smart, "--system-prompt", &system()]);
        c.stderr(Stdio::null());
        let mut child = c.spawn()?;
        os::tie(&child);
        let input = writer(child.stdin.take().unwrap());
        let lines = reader(child.stdout.take().unwrap());
        Ok(Self { child, input, lines, turns: 0, owed: 0, told: false, model: smart.into(), smart: smart.into(), shown: None })
    }

    fn send(&mut self, v: Value) -> Result<()> {
        self.input.send(v.to_string()).map_err(|_| anyhow!("Claude Code closed"))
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
            if !spoke && begun.elapsed() > Duration::from_secs(if self.turns == 1 { 30 } else { 12 }) { bail!("{SILENT}") }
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

pub fn system() -> String {
    let mac = "\nThis is a Mac. Shortcuts use cmd, not ctrl. There is no Paint: to draw, open https://jspaint.app first, then draw. Drawings there are black outlines only, so leave out \"color\" and \"fill\" and never promise colours. When an Apple app such as TextEdit or Pages asks about a file that was never saved, its \"Don't Save\" button is called \"Delete\".";
    format!("{PROMPT}{}\nThe user's region is {}, so use that country's sites.", if cfg!(target_os = "macos") { mac } else { "\nThis is a Windows PC. To draw, open Paint first." }, os::region())
}

/// What a web service is told. Free models mark things on the screen whatever was asked, so they only hear about marking when it's wanted.
fn told(said: &str) -> String {
    let all = system() + "\n" + EXTRA;
    if instant::shown(said) || marks::any() { return all }
    all.lines().filter(|l| !l.split(|c: char| !c.is_alphanumeric()).any(|w| matches!(w, "mark" | "unmark"))).collect::<Vec<_>>().join("\n")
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

/// Web requests through the system's own security, waiting at most this many seconds for an answer to begin or go on.
pub fn web_client(secs: u64) -> ureq::Agent {
    use ureq::tls::{RootCerts, TlsConfig, TlsProvider};
    // A lost connection says nothing, so each wait for more of an answer has the same limit. Cloudflare closes a quiet connection after 400 seconds.
    ureq::Agent::config_builder().timeout_connect(Some(Duration::from_secs(6))).timeout_recv_response(Some(Duration::from_secs(secs))).timeout_per_read(Some(Duration::from_secs(secs)))
        .max_idle_age(Duration::from_secs(300)).http_status_as_error(false)
        .tls_config(TlsConfig::builder().provider(TlsProvider::NativeTls).root_certs(RootCerts::PlatformVerifier).build()).build().into()
}

/// One client for every AI request, so its connection stays open between the steps of a job.
fn client() -> &'static ureq::Agent {
    static C: OnceLock<ureq::Agent> = OnceLock::new();
    C.get_or_init(|| web_client(40))
}

/// Any service that speaks the common chat format: the ones in services.rs, or a model on this computer.
fn web(a: &Account, past: &[(String, String)], ask: &str, pictures: &[Vec<u8>], stop: &AtomicBool, say: &mut dyn FnMut(&str)) -> Result<()> {
    let here = a.kind == "here";
    let mut messages = if here { local::messages() } else { vec![json!({"role":"system","content":told(said(ask))})] };
    let short = if here { local::trim(ask) } else { String::new() };
    if here && ask.starts_with("That step failed") { say(r#"{"do":"done","say":"That didn't work. Try saying it another way"}"#); return Ok(()) }
    let (ask, pictures, past) = if here { (short.as_str(), &[][..], &[][..]) } else { (ask, pictures, past) };
    for (u, r) in past { messages.push(json!({"role":"user","content":u})); messages.push(json!({"role":"assistant","content":r})) }
    messages.push(if pictures.is_empty() { json!({"role":"user","content":ask}) } else {
        let mut c = vec![json!({"type":"text","text":ask})];
        // Free allowances are small, so they only get the screen in use.
        c.extend(pictures.iter().take(1).map(|p| json!({"type":"image_url","image_url":{"url":format!("data:image/jpeg;base64,{}", base64(p))}})));
        json!({"role":"user","content":c})
    });
    let mut body = json!({"model":a.model,"messages":messages,"stream":true});
    // Thinking first would make every step slower.
    match a.name.as_str() {
        "Groq" => body["reasoning_effort"] = json!("none"),
        "OpenRouter" => body["reasoning"] = json!({"effort":"none"}),
        // It passes requests on to other companies, so only to ones that don't train on them.
        "Vercel" => body["providerOptions"] = json!({"gateway":{"disallowPromptTraining":true}}),
        // It doesn't say how short an answer is cut if nobody asks for a length, and a drawing is long.
        "Cloudflare" => { body["chat_template_kwargs"] = json!({"enable_thinking":false}); body["max_completion_tokens"] = json!(4000); body["temperature"] = json!(0) }
        local::NAME => { body["chat_template_kwargs"] = json!({"enable_thinking":false}); body["max_tokens"] = json!(500); body["temperature"] = json!(0); body["grammar"] = json!(local::GRAMMAR) }
        _ => {}
    }
    // Nothing can interrupt a wait for the network, so it happens on its own thread, and "stop" just walks away from it.
    let (tx, rx) = channel();
    let a = a.clone();
    let name = a.label().to_string();
    std::thread::spawn(move || if let Err(e) = fetch(&a, body, |l| tx.send(Ok(l)).is_ok()) { let _ = tx.send(Err(e)); });
    let (mut last, mut begun) = (Instant::now(), false);
    let mut steps = local::Steps::new(ask);
    loop {
        if stop.load(Ordering::Relaxed) { return Ok(()) }
        let l = match rx.recv_timeout(Duration::from_millis(30)) {
            Ok(l) => l?,
            Err(RecvTimeoutError::Timeout) if begun && last.elapsed() > Duration::from_secs(15) => bail!("{name} went quiet"),
            Err(RecvTimeoutError::Timeout) => continue,
            Err(RecvTimeoutError::Disconnected) => return Ok(()),
        };
        let v = l.strip_prefix("data:").and_then(|d| serde_json::from_str::<Value>(d.trim()).ok()).unwrap_or_default();
        // Some say they've reached a limit in the middle of an answer that began well.
        if let Some(e) = v["error"]["message"].as_str() { bail!("{} {e}", v["error"]["code"]) }
        if let Some(t) = v["choices"][0]["delta"]["content"].as_str() {
            if here { let new = steps.more(t); if !new.is_empty() { say(&new) } } else { say(t) }
        }
        // The step it asked for is carried out inside `say`, which may take a while, so the quiet starts after it.
        (last, begun) = (Instant::now(), true);
    }
}

/// Sends a request and hands over the answer line by line, for as long as `line` wants more.
fn fetch(a: &Account, mut body: Value, line: impl Fn(String) -> bool) -> Result<()> {
    let (id, key) = if a.kind == "here" { local::up()? } else { a.saved() };
    let at = format!("{}/chat/completions", if a.kind == "here" { id + "/v1" } else { a.url.trim_end_matches('/').replace("{id}", &id) });
    let send = |b: &Value| client().post(&at).header("Authorization", format!("Bearer {key}")).send_json(b);
    loop {
        // The service may have closed the connection that was kept. No answer has begun, so asking once more is safe.
        let mut r = send(&body).or_else(|e| if closed(&e) { send(&body) } else { Err(e) })?;
        let code = r.status().as_u16();
        if code < 400 {
            for l in BufReader::new(r.body_mut().as_reader()).lines() { let l = l?; if !line(if key.is_empty() { l } else { l.replace(&key, "(the key)") }) { break } }
            return Ok(());
        }
        let back = if code == 429 { back_in(|h| r.headers().get(h)?.to_str().ok()) } else { None };
        let v: Value = r.body_mut().read_json().unwrap_or_default();
        // Many free models can only read. The list of controls is usually enough for them.
        let ask = &mut body["messages"].as_array_mut().unwrap().last_mut().unwrap()["content"];
        if ask.is_array() && matches!(code, 400 | 404 | 413 | 415 | 422) { *ask = ask[0]["text"].take(); continue }
        let why = v["error"]["message"].as_str().or(v[0]["error"]["message"].as_str()).or(v["errors"][0]["message"].as_str()).unwrap_or("no reason given");
        // Some services repeat the key they were given.
        let why = if key.is_empty() { why.into() } else { why.replace(&key, "(the key)") };
        if code == 401 || code == 403 && ["authentic", "token", "key"].iter().any(|w| why.to_lowercase().contains(w)) { bail!("{} didn't accept the key", a.label()) }
        bail!("{} said no ({code}{}{}): {why}", a.label(), if code == 429 { ", limit reached" } else { "" }, back.map(|s| format!("{BACK}{s}")).unwrap_or_default())
    }
}

const BACK: &str = ", back in seconds: ";

/// How many seconds until a limit ends, if the reply's headers say. OpenRouter gives the time itself, in thousandths of a second.
/// shortcut: a Retry-After that's a date is passed over and the usual wait is used. Vercel says it may send one; read dates if that turns out to matter.
fn back_in<'a>(header: impl Fn(&str) -> Option<&'a str>) -> Option<u64> {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).ok()?.as_secs_f64();
    let wait = header("retry-after").and_then(|h| h.trim().parse::<f64>().ok())
        .or_else(|| header("x-ratelimit-reset")?.trim().parse::<f64>().ok().filter(|t| *t > 1e12).map(|t| t / 1000.0 - now))?;
    // A nonsense time must not shut an account out for ever, or have it asked again without a pause.
    wait.is_finite().then(|| wait.ceil().clamp(1.0, 86400.0) as u64)
}

fn closed(e: &ureq::Error) -> bool {
    use std::io::ErrorKind::*;
    matches!(e, ureq::Error::Io(e) if matches!(e.kind(), UnexpectedEof | ConnectionReset | ConnectionAborted | BrokenPipe | NotConnected))
}

/// How many seconds to leave an account alone after an error, and why in plain words.
fn trouble(e: &str) -> (u64, &'static str) {
    let low = e.to_lowercase();
    let says = |w: &[&str]| w.iter().any(|w| low.contains(w));
    if says(&["didn't accept the key"]) { return (86400, "wrong key") }
    if says(&["credit card", "payment method"]) { return (86400, "needs a card added") }
    // OpenRouter's free models may be trained on, and its privacy page has a switch for that.
    if says(&["data policy"]) { return (86400, "allow free models") }
    if let Some(s) = low.split_once(BACK).and_then(|(_, s)| s.split(')').next()?.parse().ok()) { return (s, if s <= 120 { "busy" } else if s > 3600 && says(&["per-day", "per day", "daily"]) { "used up for today" } else { "limit reached" }) }
    // Cloudflare and OpenRouter both count by the day in UTC.
    if says(&["daily free allocation", "free-models-per-day"]) { return (86400 - SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |t| t.as_secs() % 86400), "used up for today") }
    if says(&["temporarily", "per-min", "per minute"]) { return (60, "busy") }
    if says(&["limit", "quota", "429", "credit", "usage", "exceeded"]) { return (30 * 60, "limit reached") }
    if says(&["log in", "login", "sign in", "401", "token", "authenticat", "unauthorized", "api key"]) { return (86400, "needs signing in") }
    (60, SLOW)
}

const SLOW: &str = "not answering";

/// Finds out whether an account really works, by asking it something tiny. Gives its state in a word or two.
pub fn check(a: &Account, dir: &Path) -> Result<String> {
    if a.kind == "chatgpt" { return gpt::check() }
    if a.kind == "claude" {
        let plan = claude_plan(dir)?;
        return Ok(if plan.is_empty() { "Ready".into() } else { format!("{}{} plan", plan[..1].to_uppercase(), &plan[1..]) });
    }
    // Its file was checked when it came, and trying it would fill the memory for nothing.
    if a.kind == "here" { return Ok("Ready".into()) }
    let (ask, go) = ("Test. Reply only {\"do\":\"ignore\"}", AtomicBool::new(false));
    if a.kind == "key" { web(a, &[], ask, &[], &go, &mut |_| {})? } else { once(a, dir, ask, &[], &go, &mut |_| {})? }
    Ok("Ready".into())
}

pub struct Brain {
    /// The screen being asked about, and how to ask if the AI has already been shown it.
    pub view: Option<(Arc<View>, String)>,
    /// In the middle of a game, where a fresh start would forget the position.
    pub long: bool,
    pub dir: PathBuf,
    accounts: Vec<Account>,
    warm: Arc<Mutex<Option<Warm>>>,
    gpt: Arc<Mutex<Option<Gpt>>>,
    /// Accounts to leave alone until a time, after a limit or a failure.
    resting: Vec<(String, SystemTime, String)>,
    past: Vec<(String, String)>,
    renewing: Arc<AtomicBool>,
    /// The web service last reached, and when.
    reached: Mutex<Option<(String, Instant)>>,
    pub used: String,
    /// The AI that has just taken over from another one, for the bar to say.
    pub who: Arc<Mutex<Option<String>>>,
}

impl Brain {
    pub fn new(data: &Path, accounts: Vec<Account>) -> Result<Self> {
        let dir = data.join("ai");
        std::fs::create_dir_all(dir.join(".claude"))?;
        // Coding plugins the user may have would slow Claude down and change how it answers here.
        std::fs::write(dir.join(".claude/settings.json"), json!({"enabledPlugins": plugins().into_iter().filter(|p| !p.starts_with("project-boundary")).map(|p| (p, false)).collect::<std::collections::BTreeMap<_, _>>()}).to_string())?;
        Ok(Self { dir, accounts, warm: Arc::default(), gpt: Arc::default(), resting: vec![], past: vec![], renewing: Arc::default(), reached: Mutex::default(), used: String::new(), who: Arc::default(), view: None, long: false })
    }

    pub fn set(&mut self, a: Vec<Account>) {
        if self.accounts != a { self.accounts = a; self.resting.clear(); *self.warm.lock().unwrap() = None; *self.gpt.lock().unwrap() = None }
    }

    /// Whether an account is ready takes a look at the disk, so it's only asked of as many as are needed.
    fn usable(&self) -> impl Iterator<Item = &Account> {
        let now = SystemTime::now();
        self.accounts.iter().filter(move |a| a.on && !self.resting.iter().any(|r| r.0 == a.label() && r.1 > now) && a.ready())
    }

    fn order(&self) -> Vec<Account> { self.usable().cloned().collect() }

    /// Leave this account alone for a while, so later requests don't wait for it to fail again.
    pub fn rest(&mut self, label: &str, why: &str) -> &'static str {
        let (secs, note) = trouble(why);
        self.resting.retain(|r| r.0 != label);
        // By the clock on the wall, because the other kind stands still while a Mac sleeps.
        self.resting.push((label.into(), SystemTime::now() + Duration::from_secs(secs), note.into()));
        note
    }

    pub fn resting(&self) -> Vec<(String, String)> {
        self.resting.iter().filter(|r| r.1 > SystemTime::now()).map(|r| (r.0.clone(), r.2.clone())).collect()
    }

    /// Start Claude in the background if it's next in line, or open the connection to a web service, so it's ready by the time the user finishes speaking.
    pub fn warm_up(&self) {
        let Some(a) = self.usable().next().cloned() else { return };
        if a.kind == "key" { return self.reach(&a) }
        if a.kind == "chatgpt" {
            let g = self.gpt.clone();
            std::thread::spawn(move || { let mut g = g.lock().unwrap(); if g.as_mut().is_none_or(Gpt::gone) { *g = None; *g = Gpt::ready(&a).ok() } });
            return
        }
        if a.kind != "claude" { return }
        let (w, dir) = (self.warm.clone(), self.dir.clone());
        std::thread::spawn(move || {
            let mut w = w.lock().unwrap();
            if w.as_mut().is_some_and(|w| w.child.try_wait().ok().flatten().is_none()) { return }
            *w = Warm::ready(&dir, &a);
        });
    }

    /// Opens the connection, or finds out whether the one left idle still works. It sends no key, so it uses none of the allowance.
    fn reach(&self, a: &Account) {
        let mut r = self.reached.lock().unwrap();
        if r.as_ref().is_some_and(|r| r.0 == a.label() && r.1.elapsed() < Duration::from_secs(20)) { return }
        *r = Some((a.label().into(), Instant::now()));
        let at = a.url.split("/{id}").next().unwrap_or_default().to_string();
        std::thread::spawn(move || { let _ = client().head(at).config().timeout_global(Some(Duration::from_secs(5))).build().call(); });
    }

    pub fn wait_until_warm(&self) { drop((self.warm.lock(), self.gpt.lock())) }

    /// Lets the model on the Mac read the screen before it's asked, if it's the one that will be.
    pub fn early(&self, screen: impl FnOnce() -> String) { if self.usable().next().is_some_and(|a| a.kind == "here") { local::early(screen()) } }

    pub fn cool_down(&self) {
        if local::offered() { local::stop() }
        if let Ok(mut w) = self.warm.try_lock() { *w = None }
        if let Ok(mut g) = self.gpt.try_lock() { *g = None }
    }

    /// Sends one request and passes back the reply as it arrives. Tries each account in turn.
    /// Whether the AI that's next in line can see pictures.
    pub fn sees(&self) -> bool { self.usable().next().is_some_and(|a| matches!(a.kind.as_str(), "claude" | "chatgpt")) }

    /// Whether asking again as more is heard is free. With Claude it is, near enough, but it would use up a small daily allowance.
    pub fn eager(&self) -> bool { self.usable().next().is_some_and(|a| a.kind == "claude") }

    /// `plain` is for a question that has nothing to do with the screen.
    pub fn ask(&mut self, text: &str, pictures: &[Vec<u8>], plain: bool, stop: &AtomicBool, say: &mut dyn FnMut(&str)) -> Result<()> {
        let mut why = String::new();
        for a in self.order() {
            let mut got = String::new();
            let mut tell = |t: &str| {
                // Known from its first word, because the bar may say it's done before the answer has ended.
                if self.used != a.label() { self.used = a.label().into(); *self.who.lock().unwrap() = Some(self.used.clone()) }
                got.push_str(t);
                say(t)
            };
            let r = match a.kind.as_str() {
                "claude" => {
                    let mut w = self.warm.lock().unwrap();
                    let mut r = Err(anyhow!("Claude Code didn't start"));
                    // One that has gone silent is replaced and asked again, once.
                    for _ in 0..2 {
                        if w.as_mut().is_none_or(|w| w.child.try_wait().ok().flatten().is_some()) { *w = Warm::start(&self.dir, &a).ok() }
                        let Some(c) = w.as_mut() else { break };
                        let before = if std::mem::replace(&mut c.told, true) { String::new() } else { earlier(&self.past) };
                        let model = if plain { QUICK.into() } else { c.smart.clone() };
                        // It has this very screen already, from when the request was only half said, so the words alone are enough.
                        let had = self.view.as_ref().filter(|v| c.shown.as_ref().is_some_and(|s| Arc::ptr_eq(s, &v.0)));
                        let (text, pictures) = had.map_or((text, pictures), |v| (v.1.as_str(), &[][..]));
                        if !pictures.is_empty() { c.shown = self.view.as_ref().map(|v| v.0.clone()) }
                        r = if a.model.is_empty() { c.switch(&model) } else { Ok(()) }.and_then(|_| c.ask(&format!("{before}{text}"), pictures, stop, &mut tell));
                        if r.is_err() { *w = None }
                        if !r.as_ref().is_err_and(|e| e.to_string() == SILENT) || stop.load(Ordering::Relaxed) { break }
                    }
                    // Every answer makes the next one slower, so get a fresh start ready while nobody is waiting.
                    if w.as_ref().is_some_and(|w| w.turns > 8) && !self.long && !self.renewing.swap(true, Ordering::Relaxed) {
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
                "chatgpt" => {
                    let mut g = self.gpt.lock().unwrap();
                    let r = (|| {
                        if g.as_mut().is_none_or(Gpt::gone) { *g = None; *g = Some(Gpt::ready(&a)?) }
                        let c = g.as_mut().unwrap();
                        let before = if std::mem::replace(&mut c.told, true) { String::new() } else { earlier(&self.past) };
                        c.ask(&format!("{before}{text}"), pictures, plain, stop, &mut tell)
                    })();
                    if r.is_err() || g.as_mut().is_some_and(|c| c.long() && c.fresh().is_err()) { *g = None }
                    r
                }
                "key" | "here" => web(&a, &self.past[self.past.len().saturating_sub(6)..], text, pictures, stop, &mut tell),
                _ => {
                    let before = self.past.last().map(|p| format!("(Last request: {} You did: {})\n", said(&p.0), p.1.replace('\n', " "))).unwrap_or_default();
                    once(&a, &self.dir, &format!("{before}{text}"), pictures, stop, &mut tell)
                }
            };
            match r {
                Ok(()) => {
                    self.used = a.label().into();
                    if a.kind == "key" { *self.reached.lock().unwrap() = Some((self.used.clone(), Instant::now())) }
                    // One that was stopped part way, because more was said, has nothing to remember.
                    if stop.load(Ordering::Relaxed) { return Ok(()) }
                    self.past.push((format!("USER SAID: {}", said(text)), got));
                    if self.past.len() > 20 { self.past.remove(0); }
                    return Ok(());
                }
                // Part of the job may already be done, so another AI must not start it again. Nor may one that was told to stop.
                Err(e) if !got.is_empty() || stop.load(Ordering::Relaxed) => return Err(e),
                Err(e) => {
                    let e = e.to_string();
                    // With nobody else to ask, leaving it alone would only turn the next request away.
                    let note = if trouble(&e).1 == SLOW && self.usable().count() < 2 { SLOW } else { self.rest(a.label(), &e) };
                    // A web service's own words are for programmers.
                    why = if a.kind == "key" && note != SLOW { format!("{}: {note}", a.label()) } else { e };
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

    #[test]
    fn claude_is_installed_only_when_missing() {
        assert_eq!(claude_setup(Some(Path::new("/Users/o'neil/claude"))), r"'/Users/o'\''neil/claude' auth login");
        let new = claude_setup(None);
        assert!(new.contains("https://claude.ai/install.sh") && new.ends_with("&& \"$HOME/.local/bin/claude\" auth login"));
    }

    #[test]
    fn the_biggest_plans_get_the_smartest_model() {
        for p in ["max", "team", "enterprise"] { assert!(smart(p).contains("opus"), "{p}") }
        for p in ["pro", ""] { assert!(smart(p).contains("sonnet"), "{p}") }
    }
    use std::net::TcpListener;

    /// The real thing, on a Mac: gets the model, asks it things, sees it go when it's unused, and leaves it running for the caller to see it stop with this program.
    #[cfg(target_os = "macos")]
    #[test]
    #[ignore = "downloads 2.6 GB"]
    fn runs_on_the_mac_itself() {
        let a = Account { name: local::NAME.into(), ..Account::cli("here") };
        let running = || Command::new("pgrep").args(["-x", "llama-server"]).output().unwrap().status.success();
        let secs = |t: Instant| t.elapsed().as_secs_f32();
        let t = Instant::now();
        if !a.ready() { local::get(&|_| {}).unwrap(); println!("downloaded and checked in {:.0} s", secs(t)) }
        assert!(a.ready() && !running());
        let t = Instant::now();
        local::up().unwrap();
        println!("qwen3.5-4b app: reading the instructions the first time took {:.1} s", secs(t));
        let ask = |ask: &str| {
            let (screen, said) = ask.rsplit_once("\nUSER SAID: ").unwrap();
            let t = Instant::now();
            local::early(screen.into());
            while *local::READ.lock().unwrap() != screen { assert!(secs(t) < 120.0); std::thread::sleep(Duration::from_millis(20)) }
            let (early, t, mut first, mut got) = (secs(t), Instant::now(), None, String::new());
            web(&a, &[], ask, &[], &AtomicBool::new(false), &mut |s| { got += s; if got.contains('}') { first.get_or_insert(secs(t)); } }).unwrap();
            println!("ok     {:.2}s read - at -/s wrote - at -/s | {said} -> {got:?}\n   screen read beforehand in {early:.1} s, all of it in {:.1} s", first.unwrap_or(0.0), secs(t));
        };
        let all: Vec<String> = serde_json::from_str(&std::fs::read_to_string(std::env::var("PRESTO_ASKS").unwrap()).unwrap()).unwrap();
        for a in &all { ask(a) }
        // Stop has to free it straight away, even in the middle of reading.
        let stop = Arc::new(AtomicBool::new(false));
        let s = stop.clone();
        let said = std::thread::spawn(move || { std::thread::sleep(Duration::from_millis(300)); s.store(true, Ordering::Relaxed); Instant::now() });
        web(&a, &[], &all[0].replace("SCREEN", "SCREEN NOW"), &[], &stop, &mut |_| {}).unwrap();
        let t = said.join().unwrap();
        println!("stopped in {:.3} s", secs(t));
        assert!(secs(t) < 0.3);
        local::REST.store(1, Ordering::Relaxed);
        let t = Instant::now();
        while running() { assert!(secs(t) < 40.0); std::thread::sleep(Duration::from_millis(200)) }
        println!("unloaded");
        local::REST.store(600, Ordering::Relaxed);
        let t = Instant::now();
        ask(&all[0]);
        println!("and back in {:.1} s", secs(t));
        assert!(running());
        if std::env::var_os("PRESTO_STAY").is_some() { println!("staying"); std::thread::sleep(Duration::from_secs(600)) }
    }

    #[test]
    fn only_hears_about_marking_when_it_is_wanted() {
        for s in ["circle the cheapest one", "where do I click to change the font", "write hello on my screen", "how do I print this"] { let t = told(s); assert!(t.contains(r#"{"do":"mark""#) && t.contains(r#"{"do":"unmark""#), "{s}") }
        for s in ["which is the cheapest", "write an email to sam", "how much is it", "open the one about the lighthouse"] {
            let t = told(s);
            assert!(!t.contains("mark\"") && !t.contains("with mark"), "{s}");
            // Nothing else goes missing with it.
            assert_eq!(system().lines().count() + EXTRA.lines().count() - t.lines().count(), 5, "{s}");
        }
    }

    fn reply(status: &str, body: &str) -> String { format!("HTTP/1.1 {status}\r\nContent-Length: {}\r\n\r\n{body}", body.len()) }

    /// A stand-in AI service. `answer` gets the number of the connection and the request, and gives back what to send and whether to stay connected.
    fn serve(answer: impl Fn(usize, &str) -> (String, bool) + Send + Sync + 'static) -> String {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let at = format!("http://{}/v1", l.local_addr().unwrap());
        let answer = Arc::new(answer);
        std::thread::spawn(move || for (n, s) in l.incoming().enumerate() {
            let (mut s, answer) = (s.unwrap(), answer.clone());
            std::thread::spawn(move || {
                let mut r = BufReader::new(s.try_clone().unwrap());
                loop {
                    let (mut all, mut len) = (String::new(), 0);
                    loop {
                        let mut h = String::new();
                        if r.read_line(&mut h).unwrap_or(0) == 0 { return }
                        if let Some(n) = h.to_lowercase().strip_prefix("content-length:") { len = n.trim().parse().unwrap() }
                        all += &h;
                        if h == "\r\n" { break }
                    }
                    let mut body = vec![0; len];
                    r.read_exact(&mut body).unwrap();
                    all += &String::from_utf8_lossy(&body);
                    let (say, stay) = answer(n, &all);
                    let _ = s.write_all(say.as_bytes());
                    if !stay { let _ = s.shutdown(std::net::Shutdown::Both); return }
                }
            });
        });
        at
    }

    /// One that gives the same reply to every request, and hangs up. The shared client only keeps ten connections for all the tests.
    fn fake(status: &'static str, body: &'static str) -> String { serve(move |_, _| (reply(status, body).replacen("\r\n", "\r\nConnection: close\r\n", 1), false)) }

    fn run(b: &mut Brain) -> (Result<()>, String) {
        let mut got = String::new();
        let r = b.ask("USER SAID: hi", &[], false, &AtomicBool::new(false), &mut |s| got += s);
        (r, got)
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
        client(); // the first one takes a while to make, and that isn't what's being timed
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
        let at = serve(|_, r| (if r.contains("image_url") { reply("400 Bad Request", "{}") } else { reply("200 OK", GOOD) }, true));
        let mut got = String::new();
        web(&Account::key("Reader", &at, "m"), &[], "hi", &[vec![1, 2, 3]], &AtomicBool::new(false), &mut |t| got.push_str(t)).unwrap();
        assert_eq!(got, "{\"do\":\"ignore\"}");
    }

    #[test]
    fn cloudflare_gets_its_id_its_token_the_picture_and_no_thinking() {
        let (tx, rx) = channel();
        let at = serve(move |_, r| { tx.send(r.to_string()).unwrap(); (reply("200 OK", GOOD), true) });
        web(&Account::key("Cloudflare", &format!("{at}/accounts/{{id}}/ai/v1"), "m"), &[], "hi", &[b"Man".to_vec()], &AtomicBool::new(false), &mut |_| {}).unwrap();
        let r = rx.recv().unwrap();
        assert!(r.starts_with("POST /v1/accounts/0123456789abcdef0123456789abcdef/ai/v1/chat/completions "), "{r}");
        assert!(r.contains("Bearer a-token\r\n"), "{r}");
        let v: Value = serde_json::from_str(r.split_once("\r\n\r\n").unwrap().1).unwrap();
        assert_eq!(v["chat_template_kwargs"]["enable_thinking"], false);
        assert_eq!(v["messages"][1]["content"][1]["image_url"]["url"], "data:image/jpeg;base64,TWFu");
        assert!(v["messages"][0]["content"].as_str().unwrap().contains("CHOOSING THE FIRST ACTION") && !system().contains("CHOOSING THE FIRST ACTION"));
    }

    #[test]
    fn knows_used_up_from_busy_from_a_wrong_key() {
        for (status, body, note, most) in [
            ("403 Forbidden", r#"{"error":{"message":"AI Gateway requires a valid credit card on file to service requests.","type":"customer_verification_required"}}"#, "needs a card added", 86400),
            ("404 Not Found", r#"{"error":{"message":"No endpoints found matching your data policy (Free model training).","code":404}}"#, "allow free models", 86400),
            ("429 Too Many Requests", r#"{"success":false,"errors":[{"code":3036,"message":"You have used up your daily free allocation of 10,000 neurons."}]}"#, "used up for today", 86400),
            ("429 Too Many Requests", r#"{"success":false,"errors":[{"code":3040,"message":"Capacity temporarily exceeded, please try again."}]}"#, "busy", 60),
            ("401 Unauthorized", r#"{"success":false,"errors":[{"code":10000,"message":"Authentication error"}]}"#, "wrong key", 86400),
            ("403 Forbidden", r#"{"success":false,"errors":[{"code":9109,"message":"Invalid access token"}]}"#, "wrong key", 86400),
        ] {
            let mut b = brain(vec![Account::key("First", &fake(status, body), "m")]);
            let e = run(&mut b).0.unwrap_err().to_string();
            assert_eq!(e, format!("First: {note}"));
            let end = b.resting[0].1;
            assert!(end <= SystemTime::now() + Duration::from_secs(most) && end > SystemTime::now(), "{note}");
            if note == "used up for today" { assert!((end.duration_since(UNIX_EPOCH).unwrap().as_secs() + 5) % 86400 < 10, "not midnight") }
            // The next account answers instead.
            b.set(vec![Account::key("First", &fake(status, body), "m"), Account::key("Second", &fake("200 OK", GOOD), "m")]);
            assert_eq!((run(&mut b).1.as_str(), b.used.as_str()), (r#"{"do":"ignore"}"#, "Second"));
        }
    }

    #[test]
    fn comes_back_when_the_reply_says_the_limit_ends() {
        let soon = (SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs() + 7200) * 1000;
        for (header, note, secs) in [("Retry-After: 7".to_string(), "busy", 7), ("retry-after: 600".into(), "limit reached", 600), (format!("X-RateLimit-Reset: {soon}"), "used up for today", 7200), ("Retry-After: 99999999".into(), "used up for today", 86400), ("Retry-After: soon".into(), "used up for today", 86400)] {
            let full = reply("429 Too Many Requests", r#"{"error":{"message":"Rate limit exceeded: free-models-per-day"}}"#).replacen("\r\n", &format!("\r\n{header}\r\nConnection: close\r\n"), 1);
            let mut b = brain(vec![Account::key("Full", &serve(move |_, _| (full.clone(), false)), "m"), Account::key("Next", &fake("200 OK", GOOD), "m")]);
            assert_eq!((run(&mut b).1.as_str(), b.used.as_str()), (r#"{"do":"ignore"}"#, "Next"));
            assert_eq!(b.resting(), vec![("Full".to_string(), note.to_string())], "{header}");
            let left = b.resting[0].1.duration_since(SystemTime::now()).unwrap().as_secs();
            assert!(left <= secs && (header.contains("soon") || left + 10 > secs), "{header}: {left}");
        }
    }

    #[test]
    fn says_which_ai_it_is_only_when_that_changes() {
        let mut b = brain(vec![Account::key("One", &fake("200 OK", GOOD), "m"), Account::key("Two", &fake("200 OK", GOOD), "m")]);
        let who = |b: &mut Brain| { run(b).0.unwrap(); b.who.lock().unwrap().take() };
        assert_eq!((who(&mut b).as_deref(), who(&mut b)), (Some("One"), None));
        b.rest("One", "limit");
        assert_eq!((who(&mut b).as_deref(), who(&mut b)), (Some("Two"), None));
    }

    #[test]
    fn a_key_never_shows_in_an_error() {
        // "Groq" has a key in the tests, and this service repeats it.
        let e = web(&Account::key("Groq", &fake("500 Oops", r#"{"error":{"message":"bad: a-key"}}"#), "m"), &[], "hi", &[], &AtomicBool::new(false), &mut |_| {}).unwrap_err().to_string();
        assert!(e.contains("(the key)") && !e.contains("a-key"), "{e}");
    }

    #[test]
    fn vercel_is_told_not_to_pass_it_to_anybody_who_trains_on_it() {
        let (tx, rx) = channel();
        let at = serve(move |_, r| { tx.send(r.to_string()).unwrap(); (reply("200 OK", GOOD), true) });
        web(&Account::key("Vercel", &at, "m"), &[], "hi", &[], &AtomicBool::new(false), &mut |_| {}).unwrap();
        let r = rx.recv().unwrap();
        let v: Value = serde_json::from_str(r.split_once("\r\n\r\n").unwrap().1).unwrap();
        assert_eq!(v["providerOptions"], json!({"gateway":{"disallowPromptTraining":true}}), "{}", r.chars().take(300).collect::<String>());
    }

    #[test]
    fn keeps_one_connection_open_and_opens_it_early() {
        let (tx, rx) = channel();
        let at = serve(move |n, r| { tx.send((n, r.split(' ').next().unwrap().to_string())).unwrap(); (if r.starts_with("HEAD") { reply("404 Not Found", "") } else { reply("200 OK", GOOD) }, true) });
        let mut b = brain(vec![Account::key("Kept", &at, "m")]);
        b.warm_up();
        assert_eq!(rx.recv_timeout(Duration::from_secs(20)).unwrap(), (0, "HEAD".into()));
        std::thread::sleep(Duration::from_millis(200));
        for _ in 0..3 { run(&mut b).0.unwrap(); b.warm_up() }
        assert_eq!(rx.try_iter().collect::<Vec<_>>(), vec![(0, "POST".to_string()); 3]);
    }

    #[test]
    fn asks_once_more_if_the_connection_had_closed_but_never_after_a_word() {
        let count = |answer: fn(usize) -> (String, bool)| {
            let n = Arc::new(Mutex::new(0));
            let m = n.clone();
            let mut b = brain(vec![Account::key("Shut", &serve(move |_, _| { let mut n = m.lock().unwrap(); *n += 1; answer(*n) }), "m")]);
            let (r, got) = run(&mut b);
            (r.is_ok(), got, *n.lock().unwrap())
        };
        assert_eq!(count(|n| if n == 1 { (String::new(), false) } else { (reply("200 OK", GOOD), true) }), (true, r#"{"do":"ignore"}"#.into(), 2));
        assert_eq!(count(|_| (String::new(), false)), (false, String::new(), 2));
        assert_eq!(count(|_| (reply("200 OK", GOOD).split_inclusive("\n\n").next().unwrap().into(), false)), (false, r#"{"do":"ig"#.into(), 1));
    }

    #[test]
    fn stop_ends_the_wait_at_once() {
        // One never answers, the other goes quiet halfway.
        for half in [false, true] {
            let at = serve(move |_, _| { if !half { std::thread::sleep(Duration::from_secs(5)) } (reply("200 OK", GOOD).split_inclusive("\n\n").next().unwrap().into(), true) });
            let stop = Arc::new(AtomicBool::new(false));
            let s = stop.clone();
            let (tx, rx) = channel();
            std::thread::spawn(move || { std::thread::sleep(Duration::from_millis(400)); let t = Instant::now(); s.store(true, Ordering::Relaxed); tx.send(t).unwrap() });
            web(&Account::key("Slow", &at, "m"), &[], "hi", &[], &stop, &mut |_| {}).unwrap();
            let t = rx.recv().unwrap().elapsed();
            assert!(t < Duration::from_millis(250), "took {t:?}");
        }
    }

    #[test]
    fn cloudflares_two_halves_come_in_either_order() {
        let (id, other) = ("0123456789abcdef0123456789abcdef", "fedcba9876543210fedcba9876543210");
        let token = "cfut_Abcdefghijklmnopqrstuvwxyz0123456789ABCD";
        let both = (id.to_string(), token.to_string());
        let none = || (String::new(), String::new());
        assert_eq!(join(join(none(), token, || None), id, || panic!()), both);
        assert_eq!(join(join(none(), id, || None), token, || None), both);
        assert_eq!(join(none(), &format!("https://dash.cloudflare.com/{id}/ai/workers-ai"), || None).0, id);
        assert_eq!(join((other.into(), "old".into()), token, || Some(id.into())), both, "the token knows best");
        let at = |n| Account::key(n, "https://x.test/accounts/{id}/ai/v1", "m");
        assert_eq!(["Cloudflare", "Half", "Other half", "None"].map(|n| at(n).wants()), [None, Some("still needs the account ID"), Some("still needs the token"), Some("no key yet")]);
        let other = Account::key("Other", "https://x.test/v1", "m");
        assert!(other.fits("sk-or-v1-0123456789abcdef") && !other.fits("https://example.com/a/page") && !other.fits("short") && !other.fits("hunter2!hunter2!hunter2!"));
        assert!(at("Half").fits(token) && at("Half").fits(id) && !at("Half").fits("https://example.com/a/long/address/that/isnt/a/key") && !at("Half").fits("two words that were copied last, whatever they were"));
    }

    #[test]
    fn a_token_can_tell_us_its_account() {
        let ids = |body| own_id(&fake("200 OK", body), "t");
        assert_eq!(ids(r#"{"result":[{"id":"0123456789abcdef0123456789abcdef","name":"Me"}]}"#).as_deref(), Some("0123456789abcdef0123456789abcdef"));
        assert_eq!(ids(r#"{"result":[{"id":"0123456789abcdef0123456789abcdef"},{"id":"fedcba9876543210fedcba9876543210"}]}"#), None);
        assert_eq!(own_id(&fake("403 Forbidden", r#"{"result":null}"#), "t"), None);
    }

    /// Asks Cloudflare for something it refuses, ten times each on new connections and on the kept one. Run by hand: it needs the internet.
    #[test]
    #[ignore]
    fn times_a_new_and_a_kept_connection() {
        let middle = |f: &dyn Fn()| { let mut v: Vec<u128> = (0..10).map(|_| { let t = Instant::now(); f(); t.elapsed().as_millis() }).collect(); v.sort(); (v[5], v[9]) };
        let at = "https://api.cloudflare.com/client/v4/accounts/00000000000000000000000000000000/ai/v1/chat/completions";
        let ask = |c: &ureq::Agent| assert_eq!(c.post(at).send_json(json!({"stream":true})).unwrap().body_mut().read_to_string().map(|s| s.contains("errors")).unwrap(), true);
        let t = Instant::now();
        client();
        println!("making the client {} ms", t.elapsed().as_millis());
        println!("new connection, median and slowest ms: {:?}", middle(&|| ask(&web_client(40))));
        ask(client());
        println!("kept connection, median and slowest ms: {:?}", middle(&|| ask(client())));
    }

    #[test]
    fn encodes_pictures() { assert_eq!((base64(b"Man"), base64(b"Ma"), base64(b"M")), ("TWFu".into(), "TWE=".into(), "TQ==".into())) }
}
