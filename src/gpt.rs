//! Uses somebody's own ChatGPT account, free or paid, through the program OpenAI makes for connecting accounts to other apps.
//! It keeps the sign-in itself, in this app's own folder, so it never touches the settings of somebody who also uses Codex.

use crate::{brain::{Account, base64, command, reader, system, writer}, local::{self, File}, os};
use anyhow::{Result, anyhow, bail};
use serde_json::{Value, json};
use std::{
    fs,
    path::PathBuf,
    process::{Child, Command, Stdio},
    sync::{atomic::{AtomicBool, Ordering::Relaxed}, mpsc::{Receiver, RecvTimeoutError, Sender}},
    time::{Duration, Instant},
};

/// One fixed version, checked against its SHA-256 before it's used.
#[cfg(windows)]
const PROGRAM: File = File {
    name: "codex.zip",
    url: "https://github.com/openai/codex/releases/download/rust-v0.180.0/codex-app-server-x86_64-pc-windows-msvc.exe.zip",
    size: 101_984_942,
    sha: "a2ec36b3639631678caed46f9e8f389ba7448499659b0a66ca0059e1e81d6092",
};
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
const PROGRAM: File = File {
    name: "codex.tar.gz",
    url: "https://github.com/openai/codex/releases/download/rust-v0.180.0/codex-app-server-aarch64-apple-darwin.tar.gz",
    size: 92_134_505,
    sha: "a3e24bf28f46ec8f3db82a2a3aa64d1325da4134091a47f7b1c09fe12be28e5e",
};
#[cfg(all(target_os = "macos", not(target_arch = "aarch64")))]
const PROGRAM: File = File {
    name: "codex.tar.gz",
    url: "https://github.com/openai/codex/releases/download/rust-v0.180.0/codex-app-server-x86_64-apple-darwin.tar.gz",
    size: 99_750_090,
    sha: "3feef37932dac756babee8fd44d63cbf497d3d79de472a18e2c4d6b722c74f99",
};

/// It's made for writing code, so everything it could do by itself is off. It only answers.
const OFF: [&str; 15] = [
    "web_search=\"disabled\"", "notify=[]", "skills.include_instructions=false", "include_permissions_instructions=false", "tools.experimental_request_user_input.enabled=false",
    "features.shell_tool=false", "features.apps=false", "features.plugins=false", "features.hooks=false", "features.multi_agent=false", "features.goals=false", "features.memories=false",
    "features.view_image=false", "features.image_generation=false", "features.sleep_tool=false",
];

const SIGN_IN: &str = "ChatGPT needs login";

fn home() -> PathBuf { os::data_dir().join("chatgpt") }
fn program() -> PathBuf { home().join(if cfg!(windows) { "codex-app-server.exe" } else { "codex-app-server" }) }
pub fn there() -> bool { program().exists() }

/// OpenAI's program, kept running so a request skips its start-up. `told` means it knows what was said before it started.
pub struct Gpt { child: Child, input: Sender<String>, lines: Receiver<String>, id: u64, thread: String, turns: u32, pub told: bool, smart: String, quick: String }

impl Drop for Gpt { fn drop(&mut self) { let _ = self.child.kill(); let _ = self.child.wait(); } }

impl Gpt {
    fn open(home: PathBuf, program: PathBuf) -> Result<Self> {
        fs::create_dir_all(&home)?;
        let mut c = command(&program, &home);
        // Somebody's own key would cost them money, so only a ChatGPT sign-in counts.
        c.args(["--forced-login-method", "chatgpt"]).args(OFF.iter().flat_map(|s| ["-c", s])).env("CODEX_HOME", &home).env_remove("OPENAI_API_KEY").env_remove("CODEX_API_KEY").stderr(Stdio::null());
        let mut child = c.spawn()?;
        os::tie(&child);
        let (input, lines) = (writer(child.stdin.take().unwrap()), reader(child.stdout.take().unwrap()));
        let mut g = Self { child, input, lines, id: 0, thread: String::new(), turns: 0, told: false, smart: String::new(), quick: String::new() };
        g.call("initialize", json!({"clientInfo":{"name":"hey_presto","title":"Hey Presto","version":env!("CARGO_PKG_VERSION")},"capabilities":{"experimentalApi":true}}))?;
        g.input.send(json!({"method":"initialized","params":{}}).to_string())?;
        Ok(g)
    }

    /// Signed in, with its instructions read, so the next request starts at once.
    pub fn ready(a: &Account) -> Result<Self> {
        if !there() { bail!("{SIGN_IN}") }
        Self::ready_in(home(), program(), a)
    }

    fn ready_in(home: PathBuf, program: PathBuf, a: &Account) -> Result<Self> {
        let mut g = Self::open(home, program)?;
        let plan = g.plan()?;
        let list = g.call("model/list", json!({}))?;
        (g.smart, g.quick) = if a.model.is_empty() { pick(&list["data"], &plan) } else { (a.model.clone(), a.model.clone()) };
        g.fresh()?;
        Ok(g)
    }

    pub fn gone(&mut self) -> bool { self.child.try_wait().ok().flatten().is_some() }

    /// Every answer makes the next one slower and uses more of the allowance, so a conversation is only so long.
    pub fn long(&self) -> bool { self.turns > 8 }

    /// Begins a new conversation.
    pub fn fresh(&mut self) -> Result<()> {
        let v = self.call("thread/start", json!({"model":self.smart,"ephemeral":true,"sandbox":"read-only","approvalPolicy":"never","environments":[],
            "baseInstructions":system(),"developerInstructions":"","config":{"agents":{"enabled":false}}}))?;
        (self.turns, self.told) = (0, false);
        self.thread = v["thread"]["id"].as_str().ok_or_else(|| anyhow!("ChatGPT didn't start"))?.into();
        Ok(())
    }

    fn request(&mut self, method: &str, params: Value) -> Result<u64> {
        self.id += 1;
        self.input.send(json!({"id":self.id,"method":method,"params":params}).to_string()).map_err(|_| anyhow!("ChatGPT closed"))?;
        Ok(self.id)
    }

    fn next(&self, wait: Duration) -> Result<Option<Value>> {
        match self.lines.recv_timeout(wait) {
            Ok(l) => Ok(serde_json::from_str(&l).ok()),
            Err(RecvTimeoutError::Timeout) => Ok(None),
            Err(RecvTimeoutError::Disconnected) => bail!("ChatGPT closed"),
        }
    }

    fn call(&mut self, method: &str, params: Value) -> Result<Value> {
        let (id, begun) = (self.request(method, params)?, Instant::now());
        while begun.elapsed() < Duration::from_secs(20) {
            let Some(mut v) = self.next(Duration::from_millis(100))? else { continue };
            if v["id"] != id || v["method"].is_string() { continue }
            if let Some(e) = v["error"]["message"].as_str() { bail!("{e}") }
            return Ok(v["result"].take());
        }
        bail!("ChatGPT took too long to answer")
    }

    /// The plan it's signed in to, such as "free".
    fn plan(&mut self) -> Result<String> {
        let v = self.call("account/read", json!({"refreshToken":false}))?;
        if v["account"].is_null() && v["requiresOpenaiAuth"] != false { bail!("{SIGN_IN}") }
        Ok(v["account"]["planType"].as_str().unwrap_or_default().into())
    }

    /// `plain` is for a question that has nothing to do with the screen.
    pub fn ask(&mut self, text: &str, pictures: &[Vec<u8>], plain: bool, stop: &AtomicBool, say: &mut dyn FnMut(&str)) -> Result<()> {
        self.turns += 1;
        let mut input: Vec<Value> = pictures.iter().map(|p| json!({"type":"image","url":format!("data:image/jpeg;base64,{}", base64(p))})).collect();
        input.push(json!({"type":"text","text":text}));
        let id = self.request("turn/start", json!({"threadId":self.thread,"input":input,"model":if plain { &self.quick } else { &self.smart },"effort":"low"}))?;
        let (mut turn, mut last, mut stopped) = (String::new(), Instant::now(), None::<Instant>);
        loop {
            if stop.load(Relaxed) && stopped.is_none() {
                stopped = Some(Instant::now());
                if !turn.is_empty() { self.request("turn/interrupt", json!({"threadId":self.thread,"turnId":turn}))?; }
            }
            if stopped.is_some_and(|t| t.elapsed() > Duration::from_secs(3)) { bail!("ChatGPT didn't stop in time") }
            if last.elapsed() > Duration::from_secs(20) { bail!("ChatGPT took too long to answer") }
            let Some(v) = self.next(Duration::from_millis(30))? else { continue };
            last = Instant::now();
            if v["id"] == id && !v["method"].is_string() {
                if let Some(e) = v["error"]["message"].as_str() { bail!("{e}") }
                turn = v["result"]["turn"]["id"].as_str().unwrap_or_default().into();
                if stopped.is_some() { self.request("turn/interrupt", json!({"threadId":self.thread,"turnId":turn}))?; }
                continue
            }
            let p = &v["params"];
            match v["method"].as_str() {
                // The step it asked for is carried out inside `say`, which may take a while, so the quiet starts after it.
                Some("item/agentMessage/delta") if stopped.is_none() => { if let Some(t) = p["delta"].as_str() { say(t) } last = Instant::now() }
                // It would try a lapsed sign-in five times before saying so.
                Some("error") if p["error"].to_string().contains("\"httpStatusCode\":401") => bail!("{SIGN_IN}"),
                Some("turn/completed") => match p["turn"]["error"]["message"].as_str() { Some(e) if stopped.is_none() => bail!("{e}"), _ => return Ok(()) },
                _ => {}
            }
        }
    }
}

/// The models for screens and for plain questions. Free accounts only get the small one, which is also the quick one.
fn pick(list: &Value, plan: &str) -> (String, String) {
    let all: Vec<&Value> = list.as_array().into_iter().flatten().filter(|m| m["hidden"] != true && m["inputModalities"].as_array().is_none_or(|i| i.iter().any(|i| i == "image"))).collect();
    let name = |m: Option<&&Value>| m.and_then(|m| m["model"].as_str()).unwrap_or("gpt-6-luna").to_string();
    let quick = name(all.iter().find(|m| m["model"].as_str().is_some_and(|n| n.contains("luna"))).or(all.first()));
    let smart = if matches!(plan, "free" | "go") { quick.clone() } else { name(all.iter().find(|m| m["isDefault"] == true).or(all.first())) };
    (smart, quick)
}

fn plan_words(p: &str) -> String { p.get(..1).map_or("Ready".into(), |f| format!("{}{} plan", f.to_uppercase(), &p[1..])) }

/// Which plan it's signed in to, without using any of the allowance.
pub fn check() -> Result<String> { Ok(plan_words(&Gpt::open(home(), program())?.plan()?)) }

/// Gets OpenAI's program if it isn't here yet, then lets somebody sign in on OpenAI's own page. Gives the plan.
pub fn sign_in(tell: &dyn Fn(&str)) -> Result<String> {
    static BUSY: AtomicBool = AtomicBool::new(false);
    if BUSY.swap(true, Relaxed) { bail!("ChatGPT is already being set up. Look for its page in your browser") }
    let r = (|| {
        if !there() { get(tell)? }
        let mut g = Gpt::open(home(), program())?;
        let v = g.call("account/login/start", json!({"type":"chatgpt","useHostedLoginSuccessPage":true,"appBrand":"chatgpt"}))?;
        os::open_url(v["authUrl"].as_str().filter(|u| ours(u)).ok_or_else(|| anyhow!("ChatGPT gave no sign-in page"))?)?;
        tell("Sign in to ChatGPT in your browser. A free account is fine");
        let begun = Instant::now();
        while begun.elapsed() < Duration::from_secs(300) {
            let Some(v) = g.next(Duration::from_millis(200))? else { continue };
            if v["method"] != "account/login/completed" { continue }
            if v["params"]["success"] != true { bail!("ChatGPT didn't sign in: {}", v["params"]["error"].as_str().unwrap_or("no reason given")) }
            return Ok(plan_words(&g.plan()?));
        }
        bail!("Nobody signed in to ChatGPT, so it stopped waiting")
    })();
    BUSY.store(false, Relaxed);
    r
}

fn ours(url: &str) -> bool { ["https://auth.openai.com/", "https://chatgpt.com/"].iter().any(|h| url.starts_with(h)) }

fn get(tell: &dyn Fn(&str)) -> Result<()> {
    let dir = home();
    fs::create_dir_all(&dir)?;
    let so_far = std::cell::Cell::new(u64::MAX);
    let packed = local::fetch(&dir, &PROGRAM, &|n| { let n = n * 100 / PROGRAM.size; if so_far.replace(n) != n { tell(&format!("Getting OpenAI's connector, {n}%")) } })?;
    let new = dir.join("new");
    let _ = fs::remove_dir_all(&new);
    fs::create_dir_all(&new)?;
    let mut c = Command::new(if cfg!(windows) { PathBuf::from(std::env::var_os("SystemRoot").unwrap_or_default()).join("System32/tar.exe") } else { "/usr/bin/tar".into() });
    c.arg("-xf").arg(&packed).arg("-C").arg(&new);
    os::quiet(&mut c);
    if !c.status()?.success() { bail!("Couldn't unpack it") }
    let one = fs::read_dir(&new)?.flatten().next().ok_or_else(|| anyhow!("The download was empty"))?.path();
    fs::rename(one, program())?;
    let _ = (fs::remove_dir_all(new), fs::remove_file(packed));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_free_account_gets_the_model_it_may_use() {
        let l = json!([{"model":"gpt-9-astra","isDefault":true,"inputModalities":["text","image"]}, {"model":"words-luna","inputModalities":["text"]}, {"model":"old-luna","hidden":true}, {"model":"gpt-9-luna"}]);
        let two = |a: &str, b: &str| (a.to_string(), b.to_string());
        assert_eq!(pick(&l, "free"), two("gpt-9-luna", "gpt-9-luna"));
        assert_eq!(pick(&l, "plus"), two("gpt-9-astra", "gpt-9-luna"));
        assert_eq!(pick(&Value::Null, "free"), two("gpt-6-luna", "gpt-6-luna"));
        assert_eq!([plan_words("free"), plan_words("")], ["Free plan", "Ready"]);
    }

    #[test]
    fn it_only_opens_openais_own_sign_in_page() {
        assert!(ours("https://auth.openai.com/oauth/authorize?x=1"));
        for u in ["http://auth.openai.com/", "https://auth.openai.com.evil.test/", "file:///c:/x", "https://evil.test/?https://chatgpt.com/"] { assert!(!ours(u), "{u}") }
    }

    /// Downloads 100 MB. Set LOCALAPPDATA (or HOME on a Mac) to an empty folder first, so it isn't put with the real one.
    #[test]
    #[ignore]
    fn its_program_is_fetched_and_starts() {
        let last = std::cell::RefCell::new(String::new());
        get(&|s| *last.borrow_mut() = s.into()).unwrap();
        assert!(last.borrow().contains("100%"), "{}", last.borrow());
        assert!(there() && fs::read_dir(home()).unwrap().count() == 1);
        assert_eq!(check().unwrap_err().to_string(), SIGN_IN);
    }

    /// Needs OpenAI's program, and PRESTO_CODEX set to where it is. A stand-in on this computer plays the part of the AI.
    #[test]
    #[ignore]
    fn it_answers_stops_and_says_when_the_limit_is_reached() {
        use std::{io::{Read, Write}, net::TcpListener, sync::{Arc, Mutex}};
        let Some(exe) = std::env::var_os("PRESTO_CODEX").map(PathBuf::from) else { return };
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let (port, seen) = (l.local_addr().unwrap().port(), Arc::new(Mutex::new(vec![])));
        let heard = seen.clone();
        std::thread::spawn(move || for s in l.incoming().flatten() { let heard = heard.clone(); std::thread::spawn(move || {
            let (mut s, mut b, mut buf) = (s, vec![], [0; 65536]);
            loop {
                let n = s.read(&mut buf).unwrap_or(0); if n == 0 { return }
                b.extend(&buf[..n]);
                let t = String::from_utf8_lossy(&b).into_owned();
                let Some((head, body)) = t.split_once("\r\n\r\n") else { continue };
                let len = head.lines().find_map(|l| l.to_lowercase().strip_prefix("content-length: ").and_then(|n| n.trim().parse::<usize>().ok())).unwrap_or(0);
                if body.len() >= len { heard.lock().unwrap().push(body.to_string()); break }
            }
            let last = heard.lock().unwrap().last().unwrap().clone();
            if last.contains("LIMIT") { let e = "{\"error\":{\"type\":\"usage_limit_reached\",\"message\":\"The usage limit has been reached\"}}"; let _ = write!(s, "HTTP/1.1 429 Too Many Requests\r\ncontent-type: application/json\r\ncontent-length: {}\r\n\r\n{e}", e.len()); return }
            let _ = write!(s, "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\nconnection: close\r\n\r\n");
            let mut ev = |v: Value| { let _ = write!(s, "event: {}\ndata: {v}\n\n", v["type"].as_str().unwrap()); let _ = s.flush(); };
            ev(json!({"type":"response.created","response":{"id":"r1"}}));
            ev(json!({"type":"response.output_item.added","output_index":0,"item":{"type":"message","role":"assistant","id":"m1","content":[]}}));
            for d in ["{\"do\":", "\"look\"}"] { ev(json!({"type":"response.output_text.delta","item_id":"m1","output_index":0,"content_index":0,"delta":d})); }
            if last.contains("SLOWLY") { std::thread::sleep(Duration::from_secs(8)) }
            ev(json!({"type":"response.output_item.done","output_index":0,"item":{"type":"message","role":"assistant","id":"m1","content":[{"type":"output_text","text":"{\"do\":\"look\"}"}]}}));
            ev(json!({"type":"response.completed","response":{"id":"r1","usage":{"input_tokens":1,"output_tokens":1,"total_tokens":2}}}));
        }); });
        let home = std::env::temp_dir().join(format!("presto-gpt-{port}"));
        fs::create_dir_all(&home).unwrap();
        fs::write(home.join("config.toml"), format!("model_provider = \"fake\"\n[model_providers.fake]\nname = \"fake\"\nbase_url = \"http://127.0.0.1:{port}/v1\"\nwire_api = \"responses\"\nrequest_max_retries = 0\nstream_max_retries = 0\n")).unwrap();
        let begun = Instant::now();
        let mut g = Gpt::ready_in(home.clone(), exe, &Account::cli("chatgpt")).unwrap();
        println!("ready in {:?}", begun.elapsed());
        let go = AtomicBool::new(false);
        let mut got = String::new();
        let begun = Instant::now();
        let mut picture = vec![];
        image::codecs::jpeg::JpegEncoder::new(&mut picture).encode(&[200; 64 * 64 * 3], 64, 64, image::ExtendedColorType::Rgb8).unwrap();
        g.ask("USER SAID: hello", &[picture], false, &go, &mut |t| got += t).unwrap();
        println!("answered in {:?}", begun.elapsed());
        assert_eq!(got, "{\"do\":\"look\"}");
        let sent = seen.lock().unwrap().last().unwrap().clone();
        for w in ["USER SAID: hello", "data:image/", "Hey Presto", "\"effort\":\"low\""] { assert!(sent.contains(w), "{w} missing") }
        println!("tools offered: {}", serde_json::from_str::<Value>(&sent).unwrap()["tools"]);
        // "Stop" is said half-way through an answer.
        let begun = Instant::now();
        g.ask("USER SAID: SLOWLY", &[], true, &go, &mut |_| go.store(true, Relaxed)).unwrap();
        assert!(begun.elapsed() < Duration::from_secs(2), "{:?}", begun.elapsed());
        go.store(false, Relaxed);
        g.fresh().unwrap();
        let e = g.ask("USER SAID: LIMIT", &[], true, &go, &mut |_| {}).unwrap_err().to_string();
        println!("at the limit: {e}");
        assert!(e.to_lowercase().contains("limit"), "{e}");
        drop(g);
        let _ = fs::remove_dir_all(home);
    }
}
