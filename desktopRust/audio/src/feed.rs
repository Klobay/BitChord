//! Reads a song ahead of when it is heard, on a thread of its own.
use crate::decode::Decoder;
use bcore::model::Song;
use bcore::stream::{Format, Stream};
use bcore::{log, Res};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering::*};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

/// How a song is to be looked for.
#[derive(Clone, Default, Debug)]
pub struct Ask {
    /// What was given before didn't work, so it shouldn't be given again.
    pub again: bool,
    /// Where it came from then.
    pub not: Vec<String>,
}
pub type Find = Arc<dyn Fn(&Song, &Ask) -> Res<Stream> + Send + Sync>;
/// How far ahead a song is read, in seconds.
const AHEAD: usize = 8;

#[derive(Default)]
struct Inner {
    q: VecDeque<f32>,
    ready: bool,
    rate: u32,
    seconds: Option<f64>,
    format: Format,
    source: Option<String>,
    end: bool,
    failed: Option<String>,
    seek: Option<f64>,
}
#[derive(Default)]
struct Shared { m: Mutex<Inner>, cv: Condvar, closed: Arc<AtomicBool> }
/// Closed when dropped.
pub struct Feed { sh: Arc<Shared> }
impl Drop for Feed { fn drop(&mut self) { self.sh.closed.store(true, Relaxed); self.sh.cv.notify_all() } }

pub enum Got { Some, Wait, End, Failed(String) }
/// What is known of a song once it is open.
#[derive(Clone, Default)]
pub struct About { pub rate: u32, pub seconds: Option<f64>, pub format: Format, pub source: Option<String> }

impl Feed {
    pub fn open(song: Arc<Song>, find: Find, at: f64) -> Feed {
        let sh = Arc::new(Shared::default());
        let me = sh.clone();
        std::thread::Builder::new().name("reader".into()).stack_size(1 << 20).spawn(move || read(&me, &song, &find, at)).unwrap();
        Feed { sh }
    }
    pub fn about(&self) -> Option<About> {
        let i = self.sh.m.lock().unwrap();
        i.ready.then(|| About { rate: i.rate, seconds: i.seconds, format: i.format.clone(), source: i.source.clone() })
    }
    /// Seconds read ahead, and whether that is all there is.
    pub fn held(&self) -> (f64, bool) {
        let i = self.sh.m.lock().unwrap();
        (i.q.len() as f64 / 2.0 / i.rate.max(1) as f64, i.end || i.failed.is_some())
    }
    pub fn failed(&self) -> Option<String> { self.sh.m.lock().unwrap().failed.clone() }
    /// Up to so many frames, added to `out`.
    pub fn take(&self, frames: usize, out: &mut Vec<f32>) -> Got {
        let mut i = self.sh.m.lock().unwrap();
        let n = (frames * 2).min(i.q.len());
        if n > 0 {
            out.extend(i.q.drain(..n));
            drop(i);
            self.sh.cv.notify_all();
            return Got::Some;
        }
        if i.seek.is_some() { return Got::Wait }
        if let Some(e) = &i.failed { return Got::Failed(e.clone()) }
        if i.end { Got::End } else { Got::Wait }
    }
    /// Goes to a moment. `from` is the moment of the next sample held.
    pub fn seek(&self, to: f64, from: f64) {
        let mut i = self.sh.m.lock().unwrap();
        let skip = ((to - from) * i.rate as f64).round();
        if i.ready && i.seek.is_none() && skip >= 0.0 && (skip as usize) * 2 < i.q.len() { i.q.drain(..skip as usize * 2); }
        else { i.q.clear(); i.end = false; i.seek = Some(to.max(0.0)) }
        drop(i);
        self.sh.cv.notify_all();
    }
}
fn read(sh: &Shared, song: &Song, find: &Find, start: f64) {
    let closed = || sh.closed.load(Relaxed);
    let (mut at, mut ask, mut tries) = (start, Ask::default(), 0);
    let mut buf = vec![];
    'open: loop {
        let opened = find(song, &ask).and_then(|s| {
            if closed() { return Err("closed".into()) }
            let mut d = Decoder::open(&s.url, &s.headers, s.window, sh.closed.clone())?;
            // Someone may have moved it while it was being found.
            if let Some(t) = sh.m.lock().unwrap().seek.take() { at = t }
            if at > 0.0 { d.seek(at)? }
            Ok((s, d))
        });
        if closed() { return }
        let (s, mut d) = match opened {
            Ok(o) => o,
            Err(e) => {
                log!("'{}' would not open: {e}", song.title);
                tries += 1;
                if tries < 3 && !ask.again { ask.again = true; continue }
                let mut i = sh.m.lock().unwrap();
                i.failed = Some(e);
                // It may be tried once more if someone moves it.
                while i.seek.is_none() { if closed() { return } i = sh.cv.wait(i).unwrap() }
                (i.failed, tries, ask) = (None, 0, Ask::default());
                continue;
            }
        };
        {
            let mut i = sh.m.lock().unwrap();
            let f = &d.format;
            i.format = Format { kbps: s.format.kbps.or(f.kbps), codec: f.codec.clone(), rate: f.rate, bits: f.bits.or(s.format.bits), channels: f.channels };
            // The rate it began with is what the rest is counted in.
            if !i.ready { i.rate = d.rate } else if i.rate != d.rate { i.failed = Some("The song changed on the way".into()); return }
            i.seconds = s.seconds.filter(|_| s.source.is_some()).or(d.seconds);
            (i.source, i.ready, i.end) = (s.source.clone(), true, false);
        }
        let room = d.rate as usize * 2 * AHEAD;
        loop {
            {
                let mut i = sh.m.lock().unwrap();
                while !closed() && i.seek.is_none() && (i.end || i.q.len() >= room) { i = sh.cv.wait_timeout(i, Duration::from_secs(5)).unwrap().0 }
                if closed() { return }
                if let Some(t) = i.seek.take() {
                    i.end = false;
                    // While this is so, nothing held is of the old place.
                    drop(i);
                    at = t;
                    if let Err(e) = d.seek(t) {
                        log!("'{}' would not move to {t:.1}: {e}", song.title);
                        tries += 1;
                        if tries < 4 { ask.again = true; continue 'open }
                        sh.m.lock().unwrap().failed = Some(e);
                        return;
                    }
                }
            }
            match d.next(&mut buf) {
                Ok(more) => {
                    let mut i = sh.m.lock().unwrap();
                    if i.seek.is_some() { continue }
                    if !more { i.end = true; continue }
                    at += buf.len() as f64 / 2.0 / d.rate as f64;
                    i.q.extend(buf.iter());
                }
                Err(e) if closed() => { let _ = e; return }
                Err(e) => {
                    log!("'{}' broke at {at:.1}: {e}", song.title);
                    tries += 1;
                    if tries >= 4 { sh.m.lock().unwrap().failed = Some(e); return }
                    ask.again = true;
                    if let Some(s) = &s.source { ask.not.push(s.clone()) }
                    continue 'open;
                }
            }
        }
    }
}
