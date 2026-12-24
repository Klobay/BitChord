//! Listens to songs ahead of time, to know how they are best mixed.
use crate::decode::Decoder;
use crate::dsp::Converter;
use bcore::model::Song;
use bcore::stream::Stream;
use bcore::{log, Res};
use mix::measure::{self, Beats};
use mix::{store, Analysis, Known};
use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering::*};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Gives a copy of a song to measure.
pub type Listen = Arc<dyn Fn(&Song) -> Res<Stream> + Send + Sync>;
/// One that couldn't be measured is left alone for so long.
const AGAIN: Duration = Duration::from_secs(60);
/// Of a longer song only the beginning is measured.
const MOST: usize = 20 * 60 * measure::RATE as usize;
const KEPT: usize = 24;

#[derive(Default)]
struct Inner {
    /// What is known of songs, and which of them there is nothing kept of.
    known: HashMap<String, Option<Arc<Analysis>>>,
    asked: VecDeque<String>,
    todo: VecDeque<(Song, f64)>,
    /// The one being measured, and all that wait.
    busy: Vec<String>,
    failed: HashMap<String, Instant>,
    running: bool,
    threads: usize,
}
struct Shared { dir: PathBuf, listen: Listen, m: Mutex<Inner>, stopped: Arc<AtomicBool>, changed: Box<dyn Fn() + Send + Sync> }
#[derive(Clone)]
pub struct Study { sh: Arc<Shared> }
impl Study {
    pub fn new(dir: PathBuf, listen: Listen, changed: impl Fn() + Send + Sync + 'static) -> Study {
        Study { sh: Arc::new(Shared { dir, listen, m: Mutex::new(Inner { threads: 2, ..Default::default() }), stopped: Default::default(), changed: Box::new(changed) }) }
    }
    /// How many cores it may use. With only one, it also keeps out of the way.
    pub fn threads(&self, n: usize) { self.sh.m.lock().unwrap().threads = n.max(1) }
    /// Nothing is measured while this is so.
    pub fn stop(&self, on: bool) { self.sh.stopped.store(on, Relaxed) }
    /// What was measured of a song, now or earlier.
    pub fn of(&self, id: &str) -> Option<Arc<Analysis>> {
        let mut i = self.sh.m.lock().unwrap();
        if let Some(a) = i.known.get(id) { return a.clone() }
        if id.trim().is_empty() { return None }
        let a = store::load(&self.sh.dir, id).map(Arc::new);
        i.keep(id, a.clone());
        a
    }
    pub fn known(&self, id: &str) -> Known {
        let done = self.of(id);
        let i = self.sh.m.lock().unwrap();
        let busy = i.busy.iter().any(|b| b == id);
        match done {
            Some(a) if a.usable() => if busy { Known::Refining } else { Known::Analysed },
            _ if busy => Known::Analysing,
            Some(_) => Known::Failed,
            None => if i.failed.contains_key(id) { Known::Failed } else { Known::Waiting },
        }
    }
    /// Has a song measured, if it wasn't yet.
    pub fn ask(&self, song: &Song, seconds: f64) {
        if song.id.trim().is_empty() || !(seconds > 0.0) || self.sh.stopped.load(Relaxed) || self.of(&song.id).is_some() { return }
        let mut i = self.sh.m.lock().unwrap();
        if i.busy.contains(&song.id) || i.failed.get(&song.id).is_some_and(|t| t.elapsed() < AGAIN) { return }
        i.failed.remove(&song.id);
        i.busy.push(song.id.clone());
        i.todo.push_back((song.clone(), seconds));
        if std::mem::replace(&mut i.running, true) { return }
        let sh = self.sh.clone();
        std::thread::Builder::new().name("listener".into()).stack_size(16 << 20).spawn(move || work(&sh)).unwrap();
    }
}
/// How loud the low, middle and high notes of a part of a song are, moment by moment.
#[derive(Clone, Default, Debug)]
pub struct Waves { pub from: f64, pub to: f64, pub bands: [Vec<f32>; 3] }
impl Study {
    /// Reads a part of a song to be drawn. Takes a while.
    pub fn waves(&self, song: &Song, from: f64, to: f64) -> Res<Waves> {
        let bins = (((to - from) * 40.0) as usize).clamp(64, 3000);
        let mut bands = [(); 3].map(|_| vec![0f32; bins]);
        let mut d = Decoder::open(&(self.sh.listen)(song)?, Arc::default())?;
        let begin = (from - 0.05).max(0.0);
        d.seek(begin)?;
        let rate = d.rate as f64;
        let per = |hz: f64| (1.0 - (-std::f64::consts::TAU * hz / rate).exp()) as f32;
        let (low, high) = (per(200.0), per(2500.0));
        let (mut l, mut h) = ([0f32; 2], [0f32; 2]);
        let (mut raw, mut n) = (vec![], 0u64);
        'all: loop {
            raw.clear();
            if !d.next(&mut raw)? { break }
            for f in raw.chunks_exact(2) {
                let x = (f[0] + f[1]) * 0.5;
                let bin = (begin + n as f64 / rate - from) * bins as f64 / (to - from);
                n += 1;
                l[0] += low * (x - l[0]);
                l[1] += low * (l[0] - l[1]);
                h[0] += high * (x - h[0]);
                h[1] += high * (h[0] - h[1]);
                if bin < 0.0 { continue }
                if bin as usize >= bins { break 'all }
                for (b, v) in bands.iter_mut().zip([l[1], h[1] - l[1], x - h[1]]) { b[bin as usize] = b[bin as usize].max(v.abs()) }
            }
        }
        for (b, top) in bands.iter_mut().zip([1.0, 0.82, 0.5]) {
            let mut all: Vec<f32> = b.iter().copied().filter(|v| *v > 0.0).collect();
            all.sort_by(f32::total_cmp);
            let Some(most) = all.get((all.len() as f64 * 0.97) as usize).or(all.last()).filter(|v| **v > 1e-6) else { continue };
            for v in b.iter_mut() { *v = (*v / most * top).min(top * 1.08) }
        }
        Ok(Waves { from, to, bands })
    }
}
impl Inner {
    fn keep(&mut self, id: &str, a: Option<Arc<Analysis>>) {
        if self.known.insert(id.into(), a).is_none() { self.asked.push_back(id.into()) }
        if self.asked.len() > KEPT { if let Some(old) = self.asked.pop_front() { self.known.remove(&old); } }
    }
}
fn work(sh: &Shared) {
    let mut beats: Option<Beats> = None;
    loop {
        let (song, seconds, threads) = {
            let mut i = sh.m.lock().unwrap();
            // The model is let go of when there is nothing left to do.
            let Some((s, n)) = i.todo.pop_front() else { i.running = false; return };
            (s, n, i.threads)
        };
        calm(threads == 1);
        let start = Instant::now();
        let got = if sh.stopped.load(Relaxed) { Ok(None) } else {
            log!("automix: measuring '{}'", song.title);
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| (sh.listen)(&song).and_then(|s| measured(sh, &s, seconds, threads, &mut beats)))).unwrap_or_else(|_| Err("it can't be read".into()))
        };
        let mut i = sh.m.lock().unwrap();
        i.busy.retain(|b| *b != song.id);
        match got {
            Ok(Some(a)) => {
                log!("automix: '{}' has {:.1} bpm, {} bars, {} ({} ms)", song.title, a.bpm, a.downbeats.len(), if a.key.is_empty() { "no key" } else { &a.key }, start.elapsed().as_millis());
                store::save(&sh.dir, &song.id, &a);
                i.keep(&song.id, Some(Arc::new(a)));
            }
            Err(e) => { log!("automix: '{}' could not be measured: {e}", song.title); i.failed.insert(song.id.clone(), Instant::now()); }
            Ok(None) => {}
        }
        drop(i);
        (sh.changed)();
    }
}
fn measured(sh: &Shared, from: &Stream, seconds: f64, threads: usize, beats: &mut Option<Beats>) -> Res<Option<Analysis>> {
    let stop = || sh.stopped.load(Relaxed);
    let (low, high) = {
        let mut d = Decoder::open(from, sh.stopped.clone())?;
        // Both rates at once, so that the song is read only once.
        let mut to = [measure::RATE, measure::BEAT_RATE].map(|r| (Converter::new(d.rate, r, 1), Vec::<f32>::new()));
        let (mut raw, mut one, mut part) = (vec![], vec![], vec![]);
        while to[0].1.len() < MOST {
            if stop() { return Ok(None) }
            raw.clear();
            if !d.next(&mut raw)? { break }
            one.clear();
            one.extend(raw.chunks_exact(2).map(|s| (s[0] + s[1]) * 0.5));
            for (c, all) in &mut to { if all.len() < MOST { c.process(&one, &mut part); all.extend_from_slice(&part) } }
        }
        let [a, b] = to;
        (a.1, b.1)
    };
    let mut a = measure::features(&low, seconds).ok_or("there is nothing in it")?;
    drop(low);
    if stop() { return Ok(None) }
    if beats.as_ref().is_none_or(|b| b.threads() != threads) { *beats = Beats::new(threads) }
    if let Some(g) = beats.as_ref().and_then(|b| b.track(&high, &stop)) { g.onto(&mut a) }
    Ok((!stop()).then_some(a))
}
/// Lets everything else go first.
#[cfg(windows)]
fn calm(on: bool) {
    #[link(name = "kernel32")]
    extern "system" { fn GetCurrentThread() -> isize; fn SetThreadPriority(t: isize, p: i32) -> i32; }
    unsafe { SetThreadPriority(GetCurrentThread(), if on { -2 } else { 0 }); }
}
#[cfg(not(windows))]
fn calm(_: bool) {}

#[cfg(test)]
mod tests {
    use super::*;
    /// Someone hitting a drum, a little harder on every fourth.
    fn drums(bpm: f64, seconds: f64) -> String {
        let (rate, n) = (44100u32, (seconds * 44100.0) as u32);
        let mut b = [b"RIFF", &(36 + n * 4).to_le_bytes()[..], b"WAVEfmt ", &16u32.to_le_bytes(), &[1, 0, 2, 0], &rate.to_le_bytes(), &(rate * 4).to_le_bytes(), &[4, 0, 16, 0], b"data", &(n * 4).to_le_bytes()].concat();
        for i in 0..n {
            let t = i as f64 / rate as f64 * bpm / 60.0;
            let since = t.fract() * 60.0 / bpm;
            let v = (since * 55.0 * std::f64::consts::TAU * (1.0 + (-since * 40.0).exp())).sin() * (-since * 12.0).exp() * if t as u64 % 4 == 0 { 24000.0 } else { 15000.0 };
            for _ in 0..2 { b.extend((v as i16).to_le_bytes()) }
        }
        let p = std::env::temp_dir().join(format!("bitchord-study-{bpm}.wav"));
        std::fs::write(&p, b).unwrap();
        p.to_string_lossy().into()
    }
    #[test]
    fn measures_a_song_once() {
        let dir = std::env::temp_dir().join(format!("bitchord-study-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let count = Arc::new(Mutex::new(0));
        let n = count.clone();
        let listen: Listen = Arc::new(move |s| { *n.lock().unwrap() += 1; if s.id == "gone" { return Err("not there".into()) } Ok(Stream { url: s.id.clone(), ..Default::default() }) });
        let s = Study::new(dir.clone(), listen.clone(), || {});
        let song = Song { id: drums(124.0, 25.0), ..Default::default() };
        assert_eq!(s.known(&song.id), Known::Waiting);
        s.ask(&song, 25.0);
        s.ask(&song, 25.0);
        s.ask(&Song { id: "gone".into(), ..Default::default() }, 100.0);
        assert_eq!(s.known(&song.id), Known::Analysing);
        let t = Instant::now();
        while s.known("gone") != Known::Failed { assert!(t.elapsed().as_secs() < 50); std::thread::sleep(Duration::from_millis(20)) }
        assert_eq!(s.known(&song.id), Known::Analysed);
        let a = s.of(&song.id).unwrap();
        assert!((a.bpm - 124.0).abs() < 1.0, "{}", a.bpm);
        s.ask(&Song { id: "gone".into(), ..Default::default() }, 100.0);
        assert_eq!(*count.lock().unwrap(), 2);
        // A drum is low, and only heard at its beats.
        let w = s.waves(&song, 5.0, 15.0).unwrap();
        assert_eq!(w.bands[0].len(), 400);
        let loud = w.bands[0].iter().filter(|v| **v > 0.5).count();
        assert!((40..260).contains(&loud) && w.bands[0].iter().all(|v| *v <= 1.081), "{loud}");
        // Another time it is only read.
        let s = Study::new(dir.clone(), listen, || {});
        assert_eq!(s.known(&song.id), Known::Analysed);
        s.stop(true);
        s.ask(&Song { id: "another".into(), ..Default::default() }, 100.0);
        assert_eq!(s.known("another"), Known::Waiting);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
