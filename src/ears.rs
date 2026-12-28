//! Listens and turns speech into words on this computer. Sleeps while the room is quiet.
#![allow(deprecated)] // name() is the only name cpal gives that matches the ones already saved in settings
use crate::names::{hotwords, names};
use anyhow::{Result, anyhow};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use sherpa_onnx::{LinearResampler, OfflineRecognizer, OfflineRecognizerConfig, SileroVadModelConfig, VadModelConfig, VoiceActivityDetector};
use std::{collections::VecDeque, path::Path, sync::{Arc, mpsc::{Receiver, channel}}, time::{Duration, Instant}};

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

/// The file in `dir` whose name starts with `part`.
fn find(dir: &Path, part: &str) -> Option<String> {
    std::fs::read_dir(dir).ok()?.flatten().map(|f| f.path()).find(|p| p.file_name().is_some_and(|n| n.to_string_lossy().starts_with(part))).map(|p| p.to_string_lossy().into_owned())
}

/// And whether it can be told names to expect.
pub struct Recogniser(OfflineRecognizer, bool);

impl Recogniser {
    pub fn new(dir: &Path) -> Result<Self> {
        let mut c = OfflineRecognizerConfig::default();
        c.model_config.transducer.encoder = find(dir, "encoder");
        c.model_config.transducer.decoder = find(dir, "decoder");
        c.model_config.transducer.joiner = find(dir, "joiner");
        c.model_config.tokens = find(dir, "tokens");
        c.model_config.model_type = Some("nemo_transducer".into());
        c.model_config.num_threads = 2;
        c.decoding_method = Some("greedy_search".into());
        // onnxruntime's memory pool only ever grows, to fit the longest phrase so far, so do without it.
        let f = std::env::temp_dir().join("presto-ears.cfg");
        if std::fs::write(&f, "EnableCpuMemArena=0\n").is_ok() { c.model_config.provider = Some(format!("cpu:{}", f.display())) }
        // How the model's words are made up. It's needed for spelling names.
        let bpe = dir.join("bpe.vocab");
        let can = bpe.exists();
        if can {
            c.decoding_method = Some("modified_beam_search".into());
            c.max_active_paths = 4;
            c.hotwords_score = 2.0;
            c.model_config.modeling_unit = Some("bpe".into());
            c.model_config.bpe_vocab = Some(bpe.to_string_lossy().into_owned());
        }
        let r = Self(OfflineRecognizer::create(&c).ok_or_else(|| anyhow!("The speech files in {} are missing or damaged", dir.display()))?, can);
        crate::os::keep(|| r.words(16000, &vec![0.0; 16000], 1.0, &["Presto".into()])); // the first go is the slow one, so spend it now
        Ok(r)
    }

    /// The words in a phrase, made `up` times louder. `screen` is the names that might be in it.
    fn words(&self, rate: i32, phrase: &[f32], up: f32, screen: &[String]) -> String {
        let mut s: Vec<f32> = phrase.iter().map(|x| (x * up).clamp(-1.0, 1.0)).collect();
        s.resize(s.len() + rate as usize / 4, 0.0); // the last word is often lost without a little silence after it
        let expect = if self.1 { hotwords(screen) } else { String::new() };
        let st = if expect.is_empty() { self.0.create_stream() } else { self.0.create_stream_with_hotwords(&expect) };
        st.accept_waveform(rate, &s);
        self.0.decode(&st);
        let Some(r) = st.get_result() else { return String::new() };
        if !self.1 || screen.is_empty() || r.ys_log_probs.len() != r.tokens.len() { return r.text.trim().to_lowercase() }
        // Each word is as sure as the least sure of its pieces.
        let mut heard = Vec::<(String, f32)>::new();
        for (t, p) in r.tokens.iter().zip(&r.ys_log_probs) {
            if t.starts_with(' ') || heard.is_empty() { heard.push((String::new(), 1.0)) }
            let w = heard.last_mut().unwrap();
            w.0 += t.trim();
            if t.contains(char::is_alphanumeric) { w.1 = w.1.min(p.exp()) }
        }
        names(&heard, screen).to_lowercase()
    }
}

/// Tells talking from anything else that's loud, like music or a fan.
struct Ear { vad: VoiceActivityDetector, down: Option<LinearResampler>, warm: u32 }

impl Ear {
    /// Without its file, loudness alone decides.
    fn new(dir: &Path, rate: i32) -> Option<Self> {
        let silero_vad = SileroVadModelConfig { model: Some(find(dir, "silero")?), threshold: 0.5, min_silence_duration: 0.1, min_speech_duration: 0.1, window_size: 512, max_speech_duration: 30.0 };
        let vad = VoiceActivityDetector::create(&VadModelConfig { silero_vad, sample_rate: 16000, num_threads: 1, ..Default::default() }, 30.0)?;
        Some(Self { vad, down: if rate == 16000 { None } else { Some(LinearResampler::create(rate, 16000)?) }, warm: 0 })
    }

    fn feed<'a>(&self, sound: impl Iterator<Item = &'a f32>) {
        let mut s: Vec<f32> = sound.map(|x| (x * 8.0).clamp(-1.0, 1.0)).collect(); // it misses quiet voices otherwise
        if let Some(d) = &self.down { s = d.resample(&s, false) }
        self.vad.accept_waveform(&s);
        self.vad.clear(); // it saves up every phrase otherwise
    }

    /// Whether somebody is talking. Sleeps unless something is `loud` or was a moment ago.
    fn talking(&mut self, loud: bool, frame: &[f32], before: &VecDeque<f32>) -> bool {
        if !loud && self.warm == 0 { return false }
        if self.warm == 0 {
            self.vad.reset();
            if let Some(d) = &self.down { d.reset() }
            self.feed(before.iter().skip(before.len().saturating_sub(frame.len() * 10)));
        }
        self.feed(frame.iter());
        self.warm = if loud { WARM } else { self.warm - 1 };
        self.vad.detected()
    }
}

/// Decides when somebody is talking, so the recogniser only runs then.
/// Loudness alone decides, until it has taken a noise for somebody talking. Then the detector has to agree, until the noise stops.
#[derive(Default)]
struct Gate { floor: f32, loud: u32, quiet: u32, open: bool, silent: u32, noisy: bool }

impl Gate {
    /// `talking` is told whether there's anything to listen to, and says whether it's somebody talking.
    fn hear(&mut self, rms: f32, voice: f32, talking: impl FnOnce(bool) -> bool) {
        // Track the room's own noise: drop to it at once, creep up slowly.
        self.floor = if rms < self.floor { rms.max(0.00005) } else { (self.floor * 1.004).min(0.03) };
        // Once somebody is talking, anything far below their voice is a pause, even with a game or music playing.
        // The limit is for a bang, which is far louder than the talking after it.
        let loud = rms > (self.floor * if self.open { 2.2 } else { 2.5 }).max(0.0007).max(if self.open { (voice * 0.1).min(0.008) } else { 0.0 });
        let talking = talking(loud || self.open);
        if !self.open && self.quiet >= OVER { self.noisy = false }
        let sure = !self.noisy || talking;
        let speech = loud && (!self.open || sure);
        if speech { self.loud += 1 } else { self.loud = 0 }
        // After a real pause, a click or two isn't somebody carrying on.
        if speech && (!self.open || self.loud >= 3 || self.quiet < THINK) { self.quiet = 0 } else { self.quiet += 1 }
        self.silent = if talking || !self.open { 0 } else { self.silent + 1 };
        if self.silent >= NOISE { self.noisy = true }
        if !self.open && self.loud >= 3 && sure { self.open = true }
    }
}

const FRAME: f32 = 0.02;
/// Silences, in frames: long enough to read the words, to act on a complete command, to start thinking, and to be sure they've finished.
const READ: u32 = 4;
const ACT: u32 = 7;
const THINK: u32 = 10;
const OVER: u32 = 40;
/// Loud for this long without the detector hearing a voice is a noise. It can miss somebody talking for a second.
const NOISE: u32 = 60;
/// How long after the last loud moment the detector keeps listening, in frames.
const WARM: u32 = 25;

/// Runs until the sender of audio goes away. `expect` gives the names on screen, and `quick` says whether words so far are already a complete command.
fn work(audio: Receiver<Vec<f32>>, rate: i32, rec: Recogniser, mut ear: Option<Ear>, expect: impl Fn() -> Arc<Vec<String>>, quick: impl Fn(&str) -> bool, mut out: impl FnMut(Heard)) {
    let n = (rate as f32 * FRAME) as usize;
    let mut buf: Vec<f32> = vec![];
    let mut before: VecDeque<f32> = VecDeque::new();
    // How loud this person comes through, so a quiet microphone can be turned up to what the model expects.
    let mut voice = 0.0f32;
    let trace = std::env::var_os("PRESTO_TRACE").is_some();
    let mut heard = (0, 0f32, 1f32);
    let mut gate = Gate { floor: 0.01, ..Default::default() };
    let (mut phrase, mut text) = (Vec::<f32>::new(), String::new());
    // How much of the phrase the words cover, and how long working them out took.
    let (mut read, mut cost) = (0, Duration::ZERO);
    // Whether the words cover everything said so far.
    let mut fresh = false;
    while let Ok(chunk) = audio.recv() {
        buf.extend(chunk);
        while let Ok(more) = audio.try_recv() { buf.extend(more) }
        while buf.len() >= n {
            let frame: Vec<f32> = buf.drain(..n).collect();
            let rms = (frame.iter().map(|x| x * x).sum::<f32>() / n as f32).sqrt();
            if trace {
                // Loudest and quietest moment in each half second, to tell a dead microphone from a quiet room.
                heard = (heard.0 + 1, heard.1.max(rms), heard.2.min(rms));
                if heard.0 == 25 { println!("mic: loudest {:.5} quietest {:.5} floor {:.5}", heard.1, heard.2, gate.floor); heard = (0, 0.0, 1.0) }
            }
            let was = gate.open;
            gate.hear(rms, voice, |loud| ear.as_mut().is_none_or(|e| e.talking(loud, &frame, &before)));
            if !gate.open {
                before.extend(frame);
                // Back to where the noise began, so the first word isn't lost while the detector makes up its mind.
                let keep = if gate.noisy && gate.quiet <= WARM { rate as usize * 3 } else { rate as usize * 2 / 5 };
                while before.len() > keep { before.pop_front(); }
                continue;
            }
            // Measured afresh for each phrase, so one loud bang doesn't leave the next few too quiet to make out.
            voice = if was { (voice * 0.997).max(rms) } else { rms };
            let up = (0.15 / voice).clamp(1.0, 100.0);
            if !was {
                out(Heard::Start);
                phrase.extend(before.drain(..));
            }
            phrase.extend(&frame);
            if gate.quiet == 0 { fresh = false }
            if gate.quiet == 0 { out(Heard::Level((rms * up * 3.0).min(1.0))) }
            let long = phrase.len() / rate as usize;
            // A phrase takes longer to read the longer it is, so a very long one is taken in parts, at a pause if there is one.
            let over = gate.quiet >= OVER || gate.silent >= NOISE || (long > 15 && gate.quiet > READ) || long > 25;
            // Show words while they talk, but never spend more than a fifth of the time on it, and read the whole phrase once they stop.
            let due = Duration::from_secs_f32((phrase.len() - read) as f32 / rate as f32) > (cost * 5).max(Duration::from_millis(450));
            // On a slow computer, wait a little longer to be sure it's the end before reading it all again.
            let wait = (cost.as_millis() as u32 / 40).clamp(READ, THINK);
            let behind = buf.len() > n * 5;
            if (gate.quiet == 0 && due && !behind) || (!fresh && gate.quiet >= wait && (!behind || gate.quiet >= THINK)) || (over && !fresh) {
                let begun = Instant::now();
                // Words shown while they're still talking come sooner without the names.
                let screen = if gate.quiet > 0 || over { expect() } else { Arc::default() };
                let new = rec.words(rate, &phrase, up, &screen);
                (read, cost, fresh) = (phrase.len(), begun.elapsed(), gate.quiet > 0);
                if trace { println!("read {:.1} s in {} ms: {new}", read as f32 / rate as f32, cost.as_millis()) }
                if new != text { text = new; if !text.is_empty() { out(Heard::Partial(text.clone())) } }
            }
            let ended = Instant::now() - Duration::from_secs_f32(if gate.silent >= NOISE { gate.silent } else { gate.quiet } as f32 * FRAME + buf.len() as f32 / rate as f32);
            // A complete command needs no more waiting. Ask more than once, because the words on screen may still be being read. Anything else gets time for a breath.
            if over || (gate.quiet >= ACT && gate.quiet % 3 == ACT % 3 && fresh && quick(&text)) {
                out(Heard::Final(std::mem::take(&mut text), ended));
                gate = Gate { floor: gate.floor, noisy: gate.noisy, ..Default::default() };
                phrase.clear();
                read = 0;
            } else if gate.quiet == THINK && !text.is_empty() { out(Heard::Pause(text.clone(), ended)) }
        }
    }
}

pub fn microphones() -> Vec<String> {
    cpal::default_host().input_devices().map(|d| d.filter_map(|d| d.name().ok()).collect()).unwrap_or_default()
}

/// Listening lasts as long as this value does.
pub struct Listening { _stream: cpal::Stream }

pub fn listen(model: &Path, mic: &str, expect: impl Fn() -> Arc<Vec<String>> + Send + 'static, quick: impl Fn(&str) -> bool + Send + 'static, out: impl FnMut(Heard) + Send + 'static, lost: impl Fn(String) + Send + 'static) -> Result<Listening> {
    let host = cpal::default_host();
    let dev = host.input_devices()?.find(|d| !mic.is_empty() && d.name().is_ok_and(|n| n == mic)).or_else(|| host.default_input_device()).ok_or_else(|| anyhow!("No microphone found"))?;
    let conf = dev.default_input_config()?;
    let (rate, ch) = (conf.sample_rate() as i32, conf.channels() as usize);
    let (rec, ear) = (Recogniser::new(model)?, Ear::new(model, rate));
    let (tx, rx) = channel::<Vec<f32>>();
    std::thread::Builder::new().name("ears".into()).spawn(move || work(rx, rate, rec, ear, expect, quick, out))?;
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_click_or_a_bang_is_not_somebody_talking() {
        let mut g = Gate { floor: 0.0005, ..Default::default() };
        for _ in 0..20 { g.hear(0.02, 0.02, |_| true) }
        assert!(g.open && g.quiet == 0);
        for i in 0..40 { g.hear(if i > 0 && i % 12 == 0 { 0.05 } else { 0.0005 }, 0.02, |_| true) }
        assert_eq!(g.quiet, 40, "clicks after they finished don't start the wait again");
        for _ in 0..3 { g.hear(0.02, 0.02, |_| true) }
        assert_eq!(g.quiet, 0, "carrying on does");
        g.hear(0.02, 0.6, |_| true);
        assert_eq!(g.quiet, 0, "nor does a bang make ordinary talking count as silence");
    }

    #[test]
    fn music_is_not_somebody_talking() {
        let mut g = Gate { floor: 0.0005, ..Default::default() };
        for _ in 0..NOISE { g.hear(0.02, 0.02, |_| false) }
        assert!(g.open && g.quiet == 0 && !g.noisy, "loudness decides at first, whatever the detector says");
        for _ in 0..3 { g.hear(0.02, 0.02, |_| false) }
        assert!(g.noisy, "loud for long without a voice is a noise");
        g = Gate { floor: g.floor, noisy: true, ..Default::default() };
        for _ in 0..50 { g.hear(0.02, 0.02, |_| false) }
        assert!(!g.open, "which doesn't start another phrase");
        g.hear(0.02, 0.02, |_| true);
        assert!(g.open && g.quiet == 0, "talking over it does");
        for _ in 0..OVER { g.hear(0.02, 0.02, |_| false) }
        assert_eq!(g.quiet, OVER, "and the noise doesn't hold that open");
        g = Gate { floor: g.floor, noisy: true, ..Default::default() };
        for _ in 0..=OVER { g.hear(0.0005, 0.02, |_| false) }
        assert!(!g.noisy, "once it stops, loudness decides again");
    }
}

/// Plays a recording through exactly the same path as the microphone, at real speed.
pub fn replay(wav: &Path, model: &Path, expect: impl Fn() -> Arc<Vec<String>> + Send + 'static, quick: impl Fn(&str) -> bool + Send + 'static, out: impl FnMut(Heard) + Send + 'static) -> Result<()> {
    let w = sherpa_onnx::Wave::read(&wav.to_string_lossy()).ok_or_else(|| anyhow!("Can't read {}", wav.display()))?;
    let rate = w.sample_rate();
    let (rec, ear) = (Recogniser::new(model)?, Ear::new(model, rate));
    let (tx, rx) = channel();
    let t = std::thread::spawn(move || work(rx, rate, rec, ear, expect, quick, out));
    let mut s = vec![0.0005; rate as usize / 2];
    s.extend_from_slice(w.samples());
    s.extend(vec![0.0005; rate as usize]);
    let begun = Instant::now();
    for (i, c) in s.chunks(rate as usize / 100).enumerate() { tx.send(c.to_vec())?; std::thread::sleep(Duration::from_millis(i as u64 * 10).saturating_sub(begun.elapsed())) }
    drop(tx);
    t.join().map_err(|_| anyhow!("The recogniser crashed"))
}
