//! A small AI on the Mac itself, for when the online ones are used up or there's no internet. What it's asked never leaves the computer.
//! The model is Qwen 3.5 4B, made by Alibaba and packed small by Unsloth. llama.cpp runs it.

use crate::{act::{Action, read}, brain::web_client, os};
use anyhow::{Result, anyhow, bail};
use serde_json::{Value, json};
use std::{
    fs,
    hash::{DefaultHasher, Hash, Hasher},
    io::{Read, Seek, SeekFrom, Write},
    net::TcpListener,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{
        Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering::Relaxed},
    },
    time::{Duration, Instant},
};

pub const NAME: &str = "On this Mac";

pub struct File { pub name: &'static str, pub url: &'static str, pub size: u64, pub sha: &'static str }

/// Each is one fixed version, checked against its SHA-256 before it's used.
const ENGINE: File = File {
    name: "llama.tar.gz",
    url: "https://github.com/ggml-org/llama.cpp/releases/download/b13753/llama-b13753-bin-macos-arm64.tar.gz",
    size: 17_926_802,
    sha: "5e08aa00d5271ac2382b47a6da26da26665672712fa42141ba4cf475a6e723b1",
};
const MODEL: File = File {
    name: "model.gguf",
    url: "https://huggingface.co/unsloth/Qwen3.5-4B-GGUF/resolve/e87f176479d0855a907a41277aca2f8ee7a09523/Qwen3.5-4B-Q4_0.gguf",
    size: 2_583_221_408,
    sha: "298fcb5fe7a77ccc79745ae24751560c5ac56874caff4bb39b1f2055bd72b8bb",
};
/// A Mac with less room than this needs it for other things.
const ROOM: u64 = 8_000_000_000;
/// It takes 3 GB of memory, so it goes after this many seconds unused.
pub static REST: AtomicU64 = AtomicU64::new(600);

/// Its own short instructions, then worked examples, each a request and its answer.
const TOLD: &str = include_str!("local.txt");

/// It can only write actions the app knows, up to six of them.
pub const GRAMMAR: &str = r#"root ::= line ("\n" line){0,5}
line ::= "{\"do\":" act "}"
act ::= "\"open\",\"app\":" str | "\"url\",\"url\":" str | "\"play\"," ("\"search\":" | "\"channel\":") str | "\"focus\",\"window\":" str | "\"click\",\"id\":" id | "\"click\",\"name\":" str | "\"click\",\"x\":" num ",\"y\":" num | "\"type\",\"text\":" str (",\"enter\":true")? (",\"id\":" id)? | "\"key\",\"keys\":" str | "\"scroll\",\"by\":" "-"? num | "\"close\",\"id\":" id | "\"close\",\"window\":" str | "\"volume\",\"to\":" num | "\"look\"" | "\"ask\",\"text\":" str | "\"done\",\"say\":" str | "\"ignore\""
id ::= "\"e" [0-9]{1,3} "\""
num ::= [0-9]{1,4}
str ::= "\"" ([^"\\\x00-\x1F] | "\\" ["\\/nt]){1,240} "\""
"#;

/// Only the Macs with Apple's own chips are quick enough.
pub fn offered() -> bool { cfg!(all(target_os = "macos", target_arch = "aarch64")) }
fn home() -> PathBuf { os::data_dir().join("local") }
fn engine() -> PathBuf { home().join("llama/llama-server") }
pub fn ready() -> bool { offered() && engine().exists() && home().join(MODEL.name).exists() }

// ---------- getting it ----------

/// Downloads everything, telling how far it is out of a hundred. A download that was cut short goes on from where it stopped.
pub fn get(tell: &dyn Fn(u64)) -> Result<()> {
    static BUSY: AtomicBool = AtomicBool::new(false);
    if BUSY.swap(true, Relaxed) { bail!("It's already downloading") }
    let r = (|| {
        let dir = home();
        fs::create_dir_all(&dir)?;
        let part = fs::metadata(part(&dir, &MODEL)).map_or(0, |m| m.len());
        let free = room(&dir)?;
        if free + part < ROOM { bail!("It needs 8 GB free on this Mac, and there's {:.1} GB", free as f64 / 1e9) }
        if !engine().exists() {
            let (packed, new) = (fetch(&dir, &ENGINE, &|_| {})?, dir.join("llama.new"));
            let _ = fs::remove_dir_all(&new);
            fs::create_dir_all(&new)?;
            if !Command::new("/usr/bin/tar").arg("-xzf").arg(&packed).arg("-C").arg(&new).args(["--strip-components", "1"]).status()?.success() { bail!("Couldn't unpack it") }
            // Better to find out before the big download.
            if !Command::new(new.join("llama-server")).arg("--version").stdout(Stdio::null()).stderr(Stdio::null()).status().is_ok_and(|s| s.success()) { bail!("It needs a newer version of macOS") }
            fs::rename(&new, dir.join("llama"))?;
            fs::remove_file(packed)?;
        }
        let model = fetch(&dir, &MODEL, &|n| tell(n * 100 / MODEL.size))?;
        Ok(fs::rename(model, dir.join(MODEL.name))?)
    })();
    BUSY.store(false, Relaxed);
    r
}

/// Takes it off the Mac again.
pub fn remove() -> Result<()> {
    *SERVER.lock().unwrap() = None;
    Ok(fs::remove_dir_all(home())?)
}

fn part(dir: &Path, f: &File) -> PathBuf { dir.join(format!("{}.part", f.name)) }

/// Bytes free on the disk this folder is on.
fn room(dir: &Path) -> Result<u64> {
    let o = Command::new("/bin/df").arg("-Pk").arg(dir).output()?;
    let t = String::from_utf8_lossy(&o.stdout).into_owned();
    t.lines().nth(1).and_then(|l| l.split_whitespace().nth(3)?.parse::<u64>().ok()).map(|k| k * 1024).ok_or_else(|| anyhow!("Couldn't tell how much room there is"))
}

fn sha(p: &Path) -> Result<String> {
    let mut c = if cfg!(windows) { let mut c = Command::new(Path::new(&std::env::var_os("SystemRoot").unwrap_or_default()).join("System32/certutil.exe")); c.arg("-hashfile").arg(p).arg("SHA256"); c }
        else { let mut c = Command::new("/usr/bin/shasum"); c.args(["-a", "256"]).arg(p); c };
    os::quiet(&mut c);
    // Windows puts a sentence on the lines around it, in the user's language.
    Ok(String::from_utf8_lossy(&c.output()?.stdout).split_whitespace().find(|w| w.len() == 64 && w.bytes().all(|b| b.is_ascii_hexdigit())).unwrap_or_default().to_lowercase())
}

/// Fetches one file, and only keeps it if it's exactly the one expected.
pub fn fetch(dir: &Path, f: &File, tell: &dyn Fn(u64)) -> Result<PathBuf> {
    let at = part(dir, f);
    let mut to = fs::OpenOptions::new().create(true).write(true).truncate(false).open(&at)?;
    let mut have = to.seek(SeekFrom::End(0))?;
    let mut tries = 0;
    while have < f.size {
        let before = have;
        let r = more(f, &mut to, &mut have, tell);
        // A few tries in a row that bring nothing mean the internet is really gone.
        tries = if have > before { 0 } else { tries + 1 };
        if tries > 4 { return Err(r.err().unwrap_or_else(|| anyhow!("The download stopped"))) }
        if have < f.size { std::thread::sleep(Duration::from_secs(tries)) }
    }
    drop(to);
    if have != f.size || sha(&at)? != f.sha {
        fs::remove_file(&at)?;
        bail!("The download was damaged, so it was thrown away. Try again")
    }
    Ok(at)
}

/// Adds what's still missing to the end of the file, for as long as the connection lasts.
fn more(f: &File, to: &mut fs::File, have: &mut u64, tell: &dyn Fn(u64)) -> Result<()> {
    let mut r = web_client(40).get(f.url).config().https_only(f.url.starts_with("https:")).build().header("Range", format!("bytes={have}-")).call()?;
    match r.status().as_u16() {
        206 => {}
        200 => { to.set_len(0)?; to.rewind()?; *have = 0 }
        n => bail!("The download page said no ({n})"),
    }
    let (mut from, mut b) = (r.body_mut().as_reader(), vec![0; 1 << 18]);
    while *have <= f.size {
        let n = from.read(&mut b)?;
        if n == 0 { break }
        to.write_all(&b[..n])?;
        *have += n as u64;
        tell(*have);
    }
    Ok(())
}

// ---------- running it ----------

struct Server { child: Child, url: String, key: String, used: Instant }

/// Closing its input is what stops it, so it also stops if this app crashes.
impl Drop for Server { fn drop(&mut self) { drop(self.child.stdin.take()); let _ = self.child.wait(); } }

static SERVER: Mutex<Option<Server>> = Mutex::new(None);
/// The screen it has read already, ahead of being asked.
pub static READ: Mutex<String> = Mutex::new(String::new());

/// Its address and key, once it's running. Nothing else on the Mac can use it without the key.
pub fn up() -> Result<(String, String)> {
    let mut s = SERVER.lock().unwrap();
    if s.as_mut().is_some_and(|s| s.child.try_wait().ok().flatten().is_some()) { *s = None }
    if s.is_none() {
        *s = Some(start()?);
        std::thread::spawn(|| loop {
            std::thread::sleep(Duration::from_secs(20));
            let mut s = SERVER.lock().unwrap();
            if s.as_ref().is_some_and(|s| s.used.elapsed().as_secs() >= REST.load(Relaxed)) { *s = None }
            if s.is_none() { return }
        });
    }
    let s = s.as_mut().unwrap();
    s.used = Instant::now();
    READ.lock().unwrap().clear();
    Ok((s.url.clone(), s.key.clone()))
}

/// Gives its memory back. It may still be starting, so this doesn't wait.
pub fn stop() { std::thread::spawn(|| *SERVER.lock().unwrap() = None); }

fn start() -> Result<Server> {
    let port = TcpListener::bind("127.0.0.1:0")?.local_addr()?.port();
    let mut b = [0; 16];
    fs::File::open("/dev/urandom")?.read_exact(&mut b)?;
    let key: String = b.iter().map(|b| format!("{b:02x}")).collect();
    let kept = home().join("read");
    fs::create_dir_all(&kept)?;
    let mut c = Command::new("/bin/sh");
    // The shell waits for the model, and stops it once our end of the pipe closes, however that happens.
    c.args(["-c", r#"exec 3<&0; "$@" < /dev/null & p=$!; { cat > /dev/null; kill -9 $p; } <&3 & wait $p"#, "sh"]).arg(engine()).arg("-m").arg(home().join(MODEL.name));
    c.args(["-c", "6144", "-np", "1", "--cache-ram", "0", "--jinja", "--reasoning-budget", "0", "--host", "127.0.0.1", "--port", &port.to_string()]).arg("--slot-save-path").arg(&kept);
    c.env("LLAMA_API_KEY", &key).stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null());
    let mut s = Server { child: c.spawn()?, url: format!("http://127.0.0.1:{port}"), key, used: Instant::now() };
    let web = web_client(2);
    while !web.get(format!("{}/health", s.url)).call().is_ok_and(|r| r.status() == 200) {
        if s.used.elapsed() > Duration::from_secs(120) || s.child.try_wait()?.is_some() { bail!("The AI on this Mac didn't start") }
        std::thread::sleep(Duration::from_millis(50));
    }
    // Its instructions take it 10 seconds to read, so what it made of them is kept on disk for next time, under a name that changes when they do.
    let name = { let mut h = DefaultHasher::new(); TOLD.hash(&mut h); format!("{:x}", h.finish()) };
    let there = kept.join(&name).exists();
    let slot = |how: &str| post(&s.url, &s.key, &format!("/slots/0?action={how}"), json!({"filename":name}));
    if there { let _ = slot("restore"); }
    take_in(&s.url, &s.key, "")?;
    if !there { fs::remove_dir_all(&kept)?; fs::create_dir_all(&kept)?; let _ = slot("save"); }
    Ok(s)
}

fn post(url: &str, key: &str, to: &str, b: Value) -> Result<Value> {
    Ok(web_client(120).post(format!("{url}{to}")).header("Authorization", format!("Bearer {key}")).send_json(b)?.body_mut().read_json()?)
}

/// Has it read everything that comes before the user's words, and write nothing.
fn take_in(url: &str, key: &str, screen: &str) -> Result<()> {
    let mut m = messages();
    m.push(json!({"role":"user","content":format!("{screen}@@")}));
    let p = post(url, key, "/apply-template", json!({"messages":m,"chat_template_kwargs":{"enable_thinking":false}}))?;
    let p = p["prompt"].as_str().and_then(|p| p.rsplit_once("@@")).ok_or_else(|| anyhow!("The AI on this Mac gave no answer"))?.0;
    post(url, key, "/completion", json!({"prompt":p,"n_predict":0,"cache_prompt":true}))?;
    Ok(())
}

/// It reads slowly, so give it the screen while the user is still talking.
pub fn early(screen: String) {
    static BUSY: AtomicBool = AtomicBool::new(false);
    if *READ.lock().unwrap() == screen || BUSY.swap(true, Relaxed) { return }
    std::thread::spawn(move || {
        if let Ok((url, key)) = up() && take_in(&url, &key, trim(&format!("{screen}\nUSER SAID: ")).trim_end()).is_ok() { *READ.lock().unwrap() = screen }
        BUSY.store(false, Relaxed);
    });
}

/// What it's told before each request.
pub fn messages() -> Vec<Value> {
    TOLD.trim_end().split("\n---\n").enumerate().map(|(i, t)| json!({"role":match i { 0 => "system", i if i % 2 == 1 => "user", _ => "assistant" },"content":t})).collect()
}

/// What it writes, passed on one whole step at a time and only if it can be trusted with it.
pub struct Steps { held: String, done: Vec<String>, acted: bool, changed: bool }

impl Steps {
    pub fn new(ask: &str) -> Self {
        let done: Vec<String> = ask.split_once("Done so far for this:\n").map(|(_, d)| d.lines().take_while(|l| l.starts_with('{')).map(Into::into).collect()).unwrap_or_default();
        Self { held: String::new(), acted: !done.is_empty(), done, changed: false }
    }

    /// A model this small may start a job again from the top, and nobody wants a message sent twice, so a step that was done before is left out.
    /// It also clicks something needless if it looks again after a job is finished, so it may only look at what it has just opened.
    /// And it may say "I've done it" when it has done nothing, which is worse than not managing.
    pub fn more(&mut self, t: &str) -> String {
        self.held += t;
        if !self.held.trim_end().ends_with('}') || !self.held.trim().lines().all(|l| read(l).is_some()) { return String::new() }
        let mut new = String::new();
        for l in std::mem::take(&mut self.held).trim().lines().filter(|l| !self.done.iter().any(|d| l.starts_with(d.as_str()))) {
            match read(l) {
                Some(Action::Look) if self.changed => new += "{\"do\":\"done\",\"say\":\"Done. If there's more, say it now\"}\n",
                Some(Action::Done { say: Some(s) }) if !self.acted && ["I've ", "I have "].iter().any(|w| s.starts_with(w)) => new += "{\"do\":\"done\",\"say\":\"I couldn't do that. Try saying it another way\"}\n",
                a => {
                    self.acted = true;
                    self.changed |= !matches!(a, Some(Action::Open { .. } | Action::Url { .. } | Action::Focus { .. } | Action::Look));
                    new += l;
                    new.push('\n')
                }
            }
        }
        new
    }
}

/// The first controls on the screen, then any further down that share a word with what was said. More than that takes it too long to read.
pub fn trim(ask: &str) -> String {
    let Some((screen, said)) = ask.rsplit_once("USER SAID: ") else { return ask.into() };
    let words = |t: &str| -> Vec<String> { t.to_lowercase().split(|c: char| !c.is_alphanumeric()).filter(|w| w.len() > 2 && !matches!(*w, "the" | "and" | "for" | "this" | "that" | "one" | "open" | "you")).map(|w| w.trim_end_matches('s').to_string()).collect() };
    let want = words(said);
    let control = |l: &str| l.strip_prefix('e').is_some_and(|l| l.starts_with(|c: char| c.is_ascii_digit()));
    let (mut seen, mut keep, mut also) = (0, String::new(), vec![]);
    for l in screen.lines() {
        seen += control(l) as usize;
        if !control(l) || seen <= 30 { keep += l; keep.push('\n') } else if words(l).iter().any(|w| want.contains(w)) { also.push(l) }
    }
    if !also.is_empty() { keep += "FURTHER DOWN:\n"; for l in also.iter().take(10) { keep += l; keep.push('\n') } }
    format!("{keep}USER SAID: {said}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn its_examples_are_ones_the_app_can_do() {
        let m = messages();
        assert_eq!(m[0]["role"], "system");
        assert_eq!(m.last().unwrap()["role"], "assistant");
        for m in m.iter().filter(|m| m["role"] == "assistant") { for l in m["content"].as_str().unwrap().lines() { assert!(read(l).is_some(), "{l}") } }
    }

    #[test]
    fn reads_the_top_of_the_screen_and_what_was_named() {
        let list: String = (1..60).map(|i| format!("e{i} link \"Story {i}{}\" @5,{i}\n", if i == 50 { " Lighthouses" } else { "" })).collect();
        let t = trim(&format!("SCREEN 1x1\nCONTROLS in the front window:\n{list}\nUSER SAID: open the lighthouse one"));
        assert!(t.contains("e30 link") && !t.contains("e31 link") && !t.contains("e59 link"));
        assert!(t.ends_with("FURTHER DOWN:\ne50 link \"Story 50 Lighthouses\" @5,50\nUSER SAID: open the lighthouse one"), "{t}");
        // What it reads early is how the real request begins.
        let early = trim(&format!("SCREEN 1x1\nCONTROLS in the front window:\n{list}\nUSER SAID: "));
        assert!(t.starts_with(early.trim_end().trim_end_matches("USER SAID:").trim_end()));
        assert_eq!(trim("SCREEN 1x1\n\nUSER SAID: hi"), "SCREEN 1x1\n\nUSER SAID: hi");
    }

    #[test]
    fn never_does_a_step_twice_or_goes_on_guessing() {
        let run = |done: &str, all: &str| { let mut s = Steps::new(&format!("Done so far for this:\n{done}Carry on until it's finished.\nUSER SAID: x")); all.chars().map(|c| s.more(&c.to_string())).collect::<String>() };
        let (one, two, open, look) = (r#"{"do":"click","id":"e1"}"#, r#"{"do":"click","id":"e12"}"#, r#"{"do":"open","app":"Notes"}"#, r#"{"do":"look"}"#);
        assert_eq!(run("", &format!("{one}\n{two}")), format!("{one}\n{two}\n"));
        assert_eq!(run(&format!("{one}\n"), &format!("{one}\n{two}\n")), format!("{two}\n"));
        assert_eq!(run("", &format!("{open}\n{look}")), format!("{open}\n{look}\n"));
        assert!(run("", &format!("{one}\n{look}")).starts_with(&format!("{one}\n{{\"do\":\"done\"")));
        let claim = r#"{"do":"done","say":"I've opened it."}"#;
        assert!(run("", claim).contains("couldn't") && run("", &format!("{one}\n{claim}")).ends_with(&format!("{claim}\n")) && run(&format!("{one}\n"), claim) == format!("{claim}\n"));
        // A bracket inside the words isn't the end of the step.
        let say = r#"{"do":"done","say":"a } b"}"#;
        assert_eq!(run("", say), format!("{say}\n"));
    }

    /// A download page that sends at most `cut` bytes at a time.
    #[cfg(target_os = "macos")]
    fn page(all: &'static [u8], cut: usize) -> &'static str {
        use std::io::{BufRead, BufReader};
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let at = format!("http://{}/f", l.local_addr().unwrap());
        std::thread::spawn(move || for s in l.incoming() {
            let mut s = s.unwrap();
            let from = BufReader::new(s.try_clone().unwrap()).lines().map(|l| l.unwrap()).take_while(|l| !l.is_empty()).filter_map(|l| l.to_lowercase().strip_prefix("range: bytes=").and_then(|r| r.trim_end_matches('-').parse::<usize>().ok())).last().unwrap();
            let rest = &all[from..];
            let _ = write!(s, "HTTP/1.1 206 Partial Content\r\nContent-Length: {}\r\n\r\n", rest.len());
            let _ = s.write_all(&rest[..rest.len().min(cut)]);
        });
        Box::leak(at.into_boxed_str())
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn a_download_goes_on_after_a_cut_and_a_wrong_one_is_thrown_away() {
        let dir = std::env::temp_dir().join(format!("presto-get-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let mut f = File { name: "abc", url: page(b"abc", 1), size: 3, sha: "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad" };
        assert_eq!(fs::read(fetch(&dir, &f, &|_| {}).unwrap()).unwrap(), b"abc");
        fs::remove_file(part(&dir, &f)).unwrap();
        f.sha = "0";
        assert!(fetch(&dir, &f, &|_| {}).unwrap_err().to_string().contains("damaged") && !part(&dir, &f).exists());
        assert!(room(&dir).unwrap() > 1_000_000);
        fs::remove_dir_all(dir).unwrap();
    }
}
