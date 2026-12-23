//! The way out: a short store of finished sound, and the device that empties it.
use bcore::{log, Res};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{BufferSize, ErrorKind, FrameCount, SampleFormat, StreamConfig};
use rtrb::{Consumer, Producer, RingBuffer};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::*};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// How far ahead finished sound is kept.
pub const AHEAD_MS: u32 = 200;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind { Speaker, Headphones, Bluetooth, Usb, Display }
#[derive(Clone, PartialEq, Debug)]
pub struct Device { pub id: String, pub name: String, pub kind: Kind, pub usual: bool }
/// What a device most likely is, going by its name.
pub fn kind_of(name: &str) -> Kind {
    let n = name.to_lowercase();
    let has = |w: &[&str]| w.iter().any(|w| n.contains(w));
    if has(&["bluetooth", "airpods", "buds"]) { Kind::Bluetooth }
    else if has(&["usb", "dac"]) { Kind::Usb }
    else if has(&["hdmi", "display", "nvidia"]) { Kind::Display }
    else if has(&["headphone", "headset"]) { Kind::Headphones }
    else { Kind::Speaker }
}
fn name(d: &cpal::Device) -> String { d.description().map(|d| d.to_string()).unwrap_or_default() }
/// What the device was opened as.
#[derive(Clone, PartialEq, Debug)]
pub struct Way { pub name: String, pub rate: u32, pub channels: u16, pub bits: u32, pub float: bool, pub buffer: usize }
/// Everything sound can go to.
pub fn devices() -> Vec<Device> {
    let host = cpal::default_host();
    let usual = host.default_output_device().and_then(|d| d.id().ok()).map(|i| i.to_string());
    let Ok(all) = host.output_devices() else { return vec![] };
    all.filter_map(|d| {
        let (id, name) = (d.id().ok()?.to_string(), name(&d));
        (!name.is_empty()).then(|| Device { usual: Some(&id) == usual.as_ref(), kind: kind_of(&name), id, name })
    }).collect()
}

struct Shared {
    playing: AtomicBool,
    gain: AtomicU32,
    /// Frames before this one are thrown away.
    skip_to: AtomicU64,
    /// Frames taken so far, thrown away or heard.
    taken: AtomicU64,
    /// How long after it is taken sound is heard, in microseconds.
    delay: AtomicU64,
    lost: AtomicBool,
    starved: AtomicBool,
}
/// The device's side.
struct Voice { rx: Consumer<f32>, sh: Arc<Shared>, level: f32, step: f32, cut: bool }
impl Voice {
    /// Fills `out` with two channels.
    fn fill(&mut self, out: &mut [f32]) {
        let (sh, frames) = (self.sh.clone(), out.len() / 2);
        let mut i = 0;
        let mut taken = sh.taken.load(Relaxed);
        while i < frames {
            let to = sh.skip_to.load(Acquire);
            let playing = sh.playing.load(Relaxed);
            // Levels never jump, or it clicks: not when paused, and not when moved to another place.
            let leaving = taken < to;
            if leaving && self.level <= 0.0 {
                let n = ((to - taken) as usize).min(self.rx.slots() / 2);
                if n > 0 { if let Ok(c) = self.rx.read_chunk(n * 2) { c.commit_all() } taken += n as u64; }
                if n == 0 { break }
                continue;
            }
            let want = if leaving || !playing { 0.0 } else { f32::from_bits(sh.gain.load(Relaxed)) };
            if want == 0.0 && self.level <= 0.0 && !playing { break }
            let (Ok(l), Ok(r)) = (self.rx.pop(), self.rx.pop()) else {
                if leaving { self.level = 0.0; continue }
                if playing && !self.cut { self.cut = true; sh.starved.store(true, Relaxed) }
                break;
            };
            self.cut = false;
            taken += 1;
            self.level = if want > self.level { (self.level + self.step).min(want) } else { (self.level - self.step).max(want) };
            (out[i * 2], out[i * 2 + 1]) = (l * self.level, r * self.level);
            i += 1;
        }
        out[i * 2..].fill(0.0);
        sh.taken.store(taken, Release);
    }
}

pub struct Sink {
    tx: Producer<f32>,
    sh: Arc<Shared>,
    pub rate: u32,
    pub written: u64,
    out: Out,
    paused: Option<Instant>,
    asleep: bool,
    pub way: Option<Arc<Way>>,
}
enum Out {
    Device(cpal::Stream),
    /// Nothing is there to be heard on, but time passes all the same.
    Nowhere(Arc<AtomicBool>),
    #[cfg(test)]
    Test(Voice),
}
impl Drop for Sink { fn drop(&mut self) { if let Out::Nowhere(on) = &self.out { on.store(false, Relaxed) } } }

fn pair(rate: u32) -> (Producer<f32>, Voice) {
    let (tx, rx) = RingBuffer::new((rate * 2 * (AHEAD_MS + 50) / 1000) as usize);
    let sh = Arc::new(Shared { playing: false.into(), gain: 1f32.to_bits().into(), skip_to: 0.into(), taken: 0.into(), delay: 0.into(), lost: false.into(), starved: false.into() });
    (tx, Voice { rx, sh, level: 0.0, step: 1.0 / (rate as f32 * 0.012), cut: true })
}
impl Sink {
    fn new(tx: Producer<f32>, sh: Arc<Shared>, rate: u32, out: Out) -> Sink { Sink { tx, sh, rate, way: None, written: 0, out, paused: Some(Instant::now()), asleep: false } }
    /// Opens the device of that name, or the one everything else uses.
    pub fn open(device: Option<&str>, float: bool) -> Res<Sink> {
        let host = cpal::default_host();
        let found = device.and_then(|w| host.output_devices().ok()?.find(|d| d.id().is_ok_and(|i| i.to_string() == w)));
        let d = found.or_else(|| host.default_output_device()).ok_or("No sound device was found")?;
        let usual = d.default_output_config().map_err(|e| e.to_string())?;
        let (rate, ch) = (usual.sample_rate(), usual.channels().max(1));
        let mut tried = String::new();
        let formats = if float { [SampleFormat::F32, SampleFormat::I16, usual.sample_format()] } else { [SampleFormat::I16, SampleFormat::F32, usual.sample_format()] };
        // Two channels where possible, else as many as there are with sound in the first two.
        for (ch, format) in [2, ch].into_iter().flat_map(|c| formats.into_iter().map(move |f| (c, f))) {
            let (tx, voice) = pair(rate);
            let sh = voice.sh.clone();
            let cfg = StreamConfig { channels: ch, sample_rate: rate, buffer_size: BufferSize::Default };
            let made = match format {
                SampleFormat::F32 => start::<f32>(&d, cfg, voice, |s| s),
                SampleFormat::I16 => start::<i16>(&d, cfg, voice, |s| (s.clamp(-1.0, 1.0) * 32767.0).round() as i16),
                SampleFormat::I32 => start::<i32>(&d, cfg, voice, |s| (s.clamp(-1.0, 1.0) as f64 * 2147483647.0) as i32),
                _ => continue,
            };
            match made {
                Ok(st) => {
                    log!("sound goes to {} at {rate} Hz, {ch} channels, {format}", name(&d));
                    let (bits, float) = match format { SampleFormat::I16 => (16, false), SampleFormat::I32 => (32, false), _ => (32, true) };
                    let buffer = tx.buffer().capacity() * bits as usize / 8;
                    let way = Way { name: name(&d), rate, channels: ch, bits, float, buffer };
                    let mut sink = Sink::new(tx, sh, rate, Out::Device(st));
                    sink.way = Some(Arc::new(way));
                    return Ok(sink);
                }
                Err(e) => tried = e,
            }
        }
        Err(tried)
    }
    /// A device that isn't there, for running where there is none.
    pub fn nowhere(rate: u32) -> Sink {
        let (tx, mut voice) = pair(rate);
        let (sh, on) = (voice.sh.clone(), Arc::new(AtomicBool::new(true)));
        let go = on.clone();
        std::thread::spawn(move || {
            let (mut buf, start, mut done) = (vec![0f32; rate as usize / 50], Instant::now(), 0u64);
            while go.load(Relaxed) {
                voice.fill(&mut buf);
                done += buf.len() as u64 / 2;
                std::thread::sleep(Duration::from_secs_f64(done as f64 / rate as f64).saturating_sub(start.elapsed()));
            }
        });
        Sink::new(tx, sh, rate, Out::Nowhere(on))
    }
    #[cfg(test)]
    pub fn test(rate: u32) -> Sink { let (tx, v) = pair(rate); let sh = v.sh.clone(); Sink::new(tx, sh, rate, Out::Test(v)) }
    #[cfg(test)]
    pub fn hear(&mut self, frames: usize) -> Vec<f32> { let mut b = vec![0.0; frames * 2]; if let Out::Test(v) = &mut self.out { v.fill(&mut b) } b }

    /// Frames there is room for.
    pub fn room(&self) -> usize {
        let held = self.tx.buffer().capacity() - self.tx.slots();
        (self.rate as usize * AHEAD_MS as usize / 1000).saturating_sub(held / 2)
    }
    pub fn held(&self) -> usize { (self.tx.buffer().capacity() - self.tx.slots()) / 2 }
    pub fn push(&mut self, s: &[f32]) -> usize {
        let n = s.len().min(self.tx.slots()) / 2 * 2;
        let Ok(mut c) = self.tx.write_chunk(n) else { return 0 };
        let (a, b) = c.as_mut_slices();
        let k = a.len();
        a.copy_from_slice(&s[..k]);
        b.copy_from_slice(&s[k..n]);
        c.commit_all();
        self.written += n as u64 / 2;
        n / 2
    }
    /// Throws away what hasn't been heard.
    pub fn flush(&mut self) { self.sh.skip_to.store(self.written, Release) }
    pub fn play(&mut self, on: bool) {
        self.sh.playing.store(on, Relaxed);
        self.paused = if on { None } else { self.paused.or(Some(Instant::now())) };
        if on && self.asleep { self.asleep = false; if let Out::Device(s) = &self.out { if let Err(e) = s.play() { log!("the device would not start: {e}"); self.sh.lost.store(true, Relaxed) } } }
    }
    /// Lets the device rest once it has been quiet for a while.
    pub fn rest(&mut self) {
        if !self.asleep && self.paused.is_some_and(|p| p.elapsed() > Duration::from_secs(2)) { self.asleep = true; if let Out::Device(s) = &self.out { let _ = s.pause(); } }
    }
    pub fn asleep(&self) -> bool { self.asleep }
    pub fn gain(&self, g: f32) { self.sh.gain.store(g.to_bits(), Relaxed) }
    /// The frame being heard now.
    pub fn heard(&self) -> u64 {
        let (taken, late) = (self.sh.taken.load(Acquire), self.sh.delay.load(Relaxed) * self.rate as u64 / 1_000_000);
        taken.saturating_sub(late).max(self.sh.skip_to.load(Acquire).min(taken))
    }
    pub fn lost(&self) -> bool { self.sh.lost.load(Relaxed) }
    /// Whether it ran dry since last asked.
    pub fn starved(&self) -> bool { self.sh.starved.swap(false, Relaxed) }
}
fn start<T: cpal::SizedSample + Send + 'static>(d: &cpal::Device, cfg: StreamConfig, mut v: Voice, to: impl Fn(f32) -> T + Send + 'static) -> Res<cpal::Stream> {
    let (ch, sh, bad) = (cfg.channels as usize, v.sh.clone(), v.sh.clone());
    let mut buf = vec![0f32; cfg.sample_rate as usize / 2];
    let s = d.build_output_stream::<T, _, _>(cfg, move |out: &mut [T], info| {
        let t = info.timestamp();
        if let Some(late) = t.playback.checked_duration_since(t.callback) { sh.delay.store((late.as_micros() as u64).min(500_000), Relaxed) }
        for part in out.chunks_mut(buf.len() / 2 * ch) {
            let n = part.len() / ch;
            v.fill(&mut buf[..n * 2]);
            for (f, s) in part.chunks_mut(ch).zip(buf.chunks(2)) {
                match f { [a] => *a = to((s[0] + s[1]) * 0.5), [a, b, rest @ ..] => { (*a, *b) = (to(s[0]), to(s[1])); rest.fill(to(0.0)) } [] => {} }
            }
        }
    }, move |e| match e.kind() {
        ErrorKind::DeviceChanged => log!("sound moved to another device"),
        ErrorKind::DeviceNotAvailable | ErrorKind::HostUnavailable | ErrorKind::StreamInvalidated => { log!("the sound device went away: {e}"); bad.lost.store(true, Relaxed) }
        _ => log!("sound: {e}"),
    }, None).map_err(|e| e.to_string())?;
    s.play().map_err(|e| e.to_string())?;
    let _: Option<FrameCount> = s.buffer_size().ok();
    Ok(s)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn plays_pauses_and_jumps_without_clicks() {
        let mut s = Sink::test(48000);
        let one = vec![1f32; 48000];
        let put = |s: &mut Sink| { while s.room() > 0 { let n = s.room(); s.push(&one[..n * 2]); } };
        put(&mut s);
        assert_eq!(s.hear(100), vec![0.0; 200]);
        s.play(true);
        let a = s.hear(1000);
        assert!(a.windows(4).all(|w| (w[2] - w[0]).abs() < 0.01) && a[1999] == 1.0);
        assert_eq!(s.heard(), 1000);
        s.play(false);
        let b = s.hear(1000);
        assert!(b.windows(4).all(|w| (w[2] - w[0]).abs() < 0.01) && b[1999] == 0.0);
        let kept = s.heard();
        assert!(kept < 1700);
        s.hear(1000);
        assert_eq!(s.heard(), kept);
        s.play(true);
        s.hear(1000);
        s.flush();
        let at = s.written;
        s.push(&vec![-1f32; 4000]);
        let c = s.hear(2000);
        assert!(c.windows(4).all(|w| (w[2] - w[0]).abs() < 0.01), "it clicks");
        assert!(c[3000] == -1.0 && s.heard() > at);
        assert!(!s.starved());
        s.hear(2000);
        assert!(s.starved() && !s.starved());
    }
}
