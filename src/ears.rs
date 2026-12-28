//! Listens and turns speech into words on this computer. Sleeps while the room is quiet.
#![allow(deprecated)] // name() is the only name cpal gives that matches the ones already saved in settings
use anyhow::{Result, anyhow};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use sherpa_onnx::{OnlineRecognizer, OnlineRecognizerConfig, OnlineStream};
use std::{collections::VecDeque, path::Path, sync::mpsc::{Receiver, channel}, time::{Duration, Instant}};

pub enum Heard {
    /// Somebody started talking.
    Start,
    /// Microphone level, 0 to 1, while somebody talks.
    Level(f32),
    Partial(String),
    /// A short silence: probably finished. Comes with the moment the talking stopped.
    Pause(String, Instant),
    /// Empty when it was only a noise.
    Final(String, Instant),
}

pub struct Recogniser { rec: OnlineRecognizer, stream: OnlineStream }

impl Recogniser {
    pub fn new(dir: &Path) -> Result<Self> {
        let find = |part: &str| -> Option<String> {
            let mut v: Vec<_> = std::fs::read_dir(dir).ok()?.flatten().map(|f| f.path()).filter(|p| p.file_name().is_some_and(|n| n.to_string_lossy().starts_with(part))).collect();
            v.sort_by_key(|p| !p.to_string_lossy().contains("int8"));
            v.first().map(|p| p.to_string_lossy().into_owned())
        };
        let mut c = OnlineRecognizerConfig::default();
        c.model_config.transducer.encoder = find("encoder");
        c.model_config.transducer.decoder = find("decoder");
        c.model_config.transducer.joiner = find("joiner");
        c.model_config.tokens = find("tokens");
        c.model_config.num_threads = 1;
        c.enable_endpoint = false;
        c.decoding_method = Some("greedy_search".into());
        let rec = OnlineRecognizer::create(&c).ok_or_else(|| anyhow!("The speech files in {} are missing or damaged", dir.display()))?;
        let stream = rec.create_stream();
        Ok(Self { rec, stream })
    }

    /// Words so far. The model works in blocks of about a second, so the newest words are still inside it.
    fn feed(&self, rate: i32, s: &[f32]) -> String {
        self.stream.accept_waveform(rate, s);
        while self.rec.is_ready(&self.stream) { self.rec.decode(&self.stream) }
        self.rec.get_result(&self.stream).map(|r| r.text.trim().to_lowercase()).unwrap_or_default()
    }

    /// Every word so far. Silence pushes the last ones out: one second can fall short of filling a block, two never does.
    fn finish(&self, rate: i32) -> String { self.feed(rate, &vec![0.0; rate as usize * 2]) }

    fn reset(&mut self) { self.stream = self.rec.create_stream() }
}

/// Decides when somebody is talking, so the recogniser only runs then.
struct Gate { floor: f32, loud: u32, quiet: u32, open: bool }

impl Gate {
    fn hear(&mut self, rms: f32) {
        // Track the room's own noise: drop to it at once, creep up slowly.
        self.floor = if rms < self.floor { rms.max(0.00005) } else { (self.floor * 1.004).min(0.03) };
        let speech = rms > (self.floor * if self.open { 2.2 } else { 3.5 }).max(0.0007);
        if speech { self.loud += 1; self.quiet = 0 } else { self.quiet += 1; if !self.open { self.loud = 0 } }
        if !self.open && self.loud >= 3 { self.open = true }
    }
}

const FRAME: f32 = 0.02;

/// Runs until the sender of audio goes away. `quick` says whether words so far are already a complete command.
fn work(audio: Receiver<Vec<f32>>, rate: i32, mut rec: Recogniser, quick: impl Fn(&str) -> bool, mut out: impl FnMut(Heard)) {
    let n = (rate as f32 * FRAME) as usize;
    let mut buf: Vec<f32> = vec![];
    let mut before: VecDeque<f32> = VecDeque::new();
    // How loud this person comes through, so a quiet microphone can be turned up to what the model expects.
    let mut voice = 0.0f32;
    let trace = std::env::var_os("PRESTO_TRACE").is_some();
    let mut heard = (0, 0f32, 1f32);
    let mut gate = Gate { floor: 0.01, loud: 0, quiet: 0, open: false };
    let (mut last, mut phrase, mut said) = (String::new(), Vec::<f32>::new(), None::<String>);
    let mut fed = 0;
    while let Ok(chunk) = audio.recv() {
        buf.extend(chunk);
        while buf.len() >= n {
            let frame: Vec<f32> = buf.drain(..n).collect();
            let rms = (frame.iter().map(|x| x * x).sum::<f32>() / n as f32).sqrt();
            if trace {
                // Loudest and quietest moment in each half second, to tell a dead microphone from a quiet room.
                heard = (heard.0 + 1, heard.1.max(rms), heard.2.min(rms));
                if heard.0 == 25 { println!("mic: loudest {:.5} quietest {:.5} floor {:.5}", heard.1, heard.2, gate.floor); heard = (0, 0.0, 1.0) }
            }
            let was = gate.open;
            gate.hear(rms);
            if !gate.open {
                before.extend(frame);
                while before.len() > rate as usize * 2 / 5 { before.pop_front(); }
                continue;
            }
            voice = (voice * 0.9995).max(rms);
            let up = (0.15 / voice).clamp(1.0, 100.0);
            if !was {
                out(Heard::Start);
                phrase.extend(before.drain(..));
            }
            phrase.extend(&frame);
            // They hadn't finished after all, so start again without the silence that was added.
            if gate.quiet == 0 && said.take().is_some() { rec.reset(); fed = 0; }
            // Hold the first moment back until it's clear how loud they are.
            let mut text = String::new();
            if said.is_none() && (phrase.len() > rate as usize * 7 / 10 || gate.quiet >= 10) {
                let new: Vec<f32> = phrase[fed..].iter().map(|x| x * up).collect();
                fed = phrase.len();
                text = rec.feed(rate, &new);
            }
            if gate.quiet == 0 { out(Heard::Level((rms * up * 3.0).min(1.0))) }
            if text != last && !text.is_empty() { last = text.clone(); out(Heard::Partial(text)) }
            let ended = Instant::now() - Duration::from_secs_f32(gate.quiet as f32 * FRAME);
            let mut over = gate.quiet >= 35 || phrase.len() > rate as usize * 40;
            if gate.quiet == 10 || (over && said.is_none()) {
                let t = rec.finish(rate);
                // A complete command needs no more waiting. Anything else gets time for a breath.
                if quick(&t) { over = true } else if !over && !t.is_empty() { out(Heard::Pause(t.clone(), ended)) }
                said = Some(t);
            }
            if over {
                out(Heard::Final(said.take().unwrap_or_default(), ended));
                gate = Gate { floor: gate.floor, loud: 0, quiet: 0, open: false };
                last.clear();
                phrase.clear();
                fed = 0;
                rec.reset();
            }
        }
    }
}

pub fn microphones() -> Vec<String> {
    cpal::default_host().input_devices().map(|d| d.filter_map(|d| d.name().ok()).collect()).unwrap_or_default()
}

/// Listening lasts as long as this value does.
pub struct Listening { _stream: cpal::Stream }

pub fn listen(model: &Path, mic: &str, quick: impl Fn(&str) -> bool + Send + 'static, out: impl FnMut(Heard) + Send + 'static, lost: impl Fn(String) + Send + 'static) -> Result<Listening> {
    let host = cpal::default_host();
    let dev = host.input_devices()?.find(|d| !mic.is_empty() && d.name().is_ok_and(|n| n == mic)).or_else(|| host.default_input_device()).ok_or_else(|| anyhow!("No microphone found"))?;
    let conf = dev.default_input_config()?;
    let (rate, ch) = (conf.sample_rate() as i32, conf.channels() as usize);
    let rec = Recogniser::new(model)?;
    let (tx, rx) = channel::<Vec<f32>>();
    std::thread::Builder::new().name("ears".into()).spawn(move || work(rx, rate, rec, quick, out))?;
    let push = move |s: &mut dyn Iterator<Item = f32>| {
        let all: Vec<f32> = s.collect();
        // On a two-input interface the mic is often on one side only, so use the louder side.
        let best = (0..ch).max_by(|a, b| {
            let e = |c: usize| all.iter().skip(c).step_by(ch).map(|x| x * x).sum::<f32>();
            e(*a).total_cmp(&e(*b))
        }).unwrap_or(0);
        let _ = tx.send(all.iter().skip(best).step_by(ch).copied().collect());
    };
    let err = move |e: cpal::StreamError| lost(e.to_string());
    let c = conf.config();
    let stream = match conf.sample_format() {
        cpal::SampleFormat::F32 => dev.build_input_stream(&c, move |d: &[f32], _: &_| push(&mut d.iter().copied()), err, None)?,
        cpal::SampleFormat::I16 => dev.build_input_stream(&c, move |d: &[i16], _: &_| push(&mut d.iter().map(|x| *x as f32 / 32768.0)), err, None)?,
        cpal::SampleFormat::I32 => dev.build_input_stream(&c, move |d: &[i32], _: &_| push(&mut d.iter().map(|x| *x as f32 / 2147483648.0)), err, None)?,
        f => return Err(anyhow!("This microphone's format ({f:?}) isn't supported")),
    };
    stream.play()?;
    Ok(Listening { _stream: stream })
}

/// Plays a recording through exactly the same path as the microphone, at real speed.
pub fn replay(wav: &Path, model: &Path, quick: impl Fn(&str) -> bool + Send + 'static, out: impl FnMut(Heard) + Send + 'static) -> Result<()> {
    let w = sherpa_onnx::Wave::read(&wav.to_string_lossy()).ok_or_else(|| anyhow!("Can't read {}", wav.display()))?;
    let rate = w.sample_rate();
    let rec = Recogniser::new(model)?;
    let (tx, rx) = channel();
    let t = std::thread::spawn(move || work(rx, rate, rec, quick, out));
    let mut s = vec![0.0005; rate as usize / 2];
    s.extend_from_slice(w.samples());
    s.extend(vec![0.0005; rate as usize]);
    let begun = Instant::now();
    for (i, c) in s.chunks(rate as usize / 100).enumerate() { tx.send(c.to_vec())?; std::thread::sleep(Duration::from_millis(i as u64 * 10).saturating_sub(begun.elapsed())) }
    drop(tx);
    t.join().map_err(|_| anyhow!("The recogniser crashed"))
}
