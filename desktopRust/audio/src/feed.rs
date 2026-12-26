//! Reads a song ahead of when it is heard, on a thread of its own.
use bcore::Held as _;
use crate::decode::Decoder;
use crate::dsp::Converter;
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
    /// Where it came from then, once for each time it didn't.
    pub not: Vec<String>,
    /// Something is playing already, and may go on until this is found.
    pub other: bool,
}
/// Goes on looking for a better copy than the one of this kind, until it is found or the song is over.
pub type Better = Box<dyn FnOnce(&Format, &AtomicBool) -> Option<Stream> + Send>;
#[derive(Default)]
pub struct Found { pub stream: Stream, pub better: Option<Better> }
impl From<Stream> for Found { fn from(stream: Stream) -> Found { Found { stream, better: None } } }
pub type Find = Arc<dyn Fn(&Song, &Ask) -> Res<Found> + Send + Sync>;
/// How far ahead a song is read, in seconds.
const AHEAD: usize = 8;
/// How soon another copy takes over once it is ready, and how long the one becomes the other.
const SOON: f64 = 2.0;
const BLEND: f64 = 0.03;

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
    /// Another copy that is to take over, and which search it may come from.
    fresh: Option<Box<(Stream, Decoder)>>,
    search: u64,
    searching: bool,
    /// How often what is known of it changed.
    told: u64,
}
#[derive(Default)]
struct Shared { m: Mutex<Inner>, cv: Condvar, closed: Arc<AtomicBool> }
impl Shared { fn fail(&self, why: &str) { let mut i = self.m.held(); (i.seek, i.failed) = (None, Some(why.into())); i.told += 1 } }
/// Closed when dropped.
pub struct Feed { sh: Arc<Shared>, song: Arc<Song>, find: Find }
impl Drop for Feed { fn drop(&mut self) { self.sh.closed.store(true, Relaxed); self.sh.cv.notify_all() } }

pub enum Got { Some, Wait, End, Failed(String) }
/// What is known of a song once it is open.
#[derive(Clone, Default)]
pub struct About { pub rate: u32, pub seconds: Option<f64>, pub format: Format, pub source: Option<String>,
    /// A better copy is being looked for.
    pub searching: bool, told: u64 }

impl Feed {
    pub fn open(song: Arc<Song>, find: Find, at: f64) -> Feed {
        let sh = Arc::new(Shared::default());
        let (me, s, f) = (sh.clone(), song.clone(), find.clone());
        std::thread::Builder::new().name("reader".into()).stack_size(1 << 20).spawn(move || {
            // Whatever is wrong with a file is wrong with that song only.
            let done = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| read(&me, &s, &f, at)));
            if done.is_err() { me.fail("it can't be read") }
        }).unwrap_or_else(|e| { sh.fail(&e.to_string()); std::thread::spawn(|| {}) });
        Feed { sh, song, find }
    }
    /// Looks for the song again, and goes over to what is found without stopping.
    pub fn change(&self) {
        let (song, find) = (self.song.clone(), self.find.clone());
        look(&self.sh, self.song.clone(), true, move |_| find(&song, &Ask { other: true, ..Ask::default() }).map_err(|e| log!("could not re-open '{}': {e}", song.title)).ok().map(|f| f.stream));
    }
    /// Whether anything is known that `about` didn't say.
    pub fn news(&self, about: &About) -> bool { self.sh.m.held().told != about.told }
    pub fn about(&self) -> Option<About> {
        let i = self.sh.m.held();
        i.ready.then(|| About { rate: i.rate, seconds: i.seconds, format: i.format.clone(), source: i.source.clone(), searching: i.searching, told: i.told })
    }
    /// Seconds read ahead, and whether that is all there is.
    pub fn held(&self) -> (f64, bool) {
        let i = self.sh.m.held();
        (i.q.len() as f64 / 2.0 / i.rate.max(1) as f64, i.end || i.failed.is_some())
    }
    pub fn failed(&self) -> Option<String> { self.sh.m.held().failed.clone() }
    /// Up to so many frames, added to `out`.
    pub fn take(&self, frames: usize, out: &mut Vec<f32>) -> Got {
        let mut i = self.sh.m.held();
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
        let mut i = self.sh.m.held();
        let skip = ((to - from) * i.rate as f64).round();
        if i.ready && i.seek.is_none() && skip >= 0.0 && (skip as usize) * 2 < i.q.len() { i.q.drain(..skip as usize * 2); }
        else { i.q.clear(); i.end = false; i.seek = Some(to.max(0.0)) }
        drop(i);
        self.sh.cv.notify_all();
    }
}
/// Looks for another copy while the song plays, and hands it over ready to be read.
fn look(sh: &Arc<Shared>, song: Arc<Song>, asked: bool, find: impl FnOnce(&AtomicBool) -> Option<Stream> + Send + 'static) {
    let run = { let mut i = sh.m.held(); i.search += 1; (i.searching, i.fresh) = (!asked, None); i.told += 1; i.search };
    let sh = sh.clone();
    std::thread::Builder::new().name("better".into()).stack_size(1 << 20).spawn(move || {
        let new = find(&sh.closed).filter(|_| !sh.closed.load(Relaxed)).and_then(|s| match Decoder::open(&s, sh.closed.clone()) {
            Ok(d) => Some(Box::new((s, d))),
            Err(e) => { log!("could not open another copy of '{}': {e}", song.title); None }
        });
        let mut i = sh.m.held();
        if i.search != run { return }
        (i.fresh, i.searching) = (new, false);
        i.told += 1;
        drop(i);
        sh.cv.notify_all();
    }).unwrap();
}
/// A song as it is read, at the rate it is wanted at.
struct Tap { d: Decoder, rate: u32, conv: Option<Converter>, raw: Vec<f32> }
impl Tap {
    fn new(d: Decoder, rate: u32) -> Tap { let conv = (d.rate != rate).then(|| Converter::new(d.rate, rate, 2)); Tap { d, rate, conv, raw: vec![] } }
    fn next(&mut self, out: &mut Vec<f32>) -> Res<bool> {
        out.clear();
        let Some(c) = &mut self.conv else { return self.d.next(out) };
        while out.is_empty() {
            self.raw.clear();
            if !self.d.next(&mut self.raw)? { return Ok(false) }
            c.process(&self.raw, out);
        }
        Ok(true)
    }
    fn seek(&mut self, to: f64) -> Res<()> { if self.conv.is_some() { self.conv = Some(Converter::new(self.d.rate, self.rate, 2)) } self.d.seek(to) }
}
fn kind(s: &Stream, d: &Decoder) -> Format { let f = &d.format; Format { kbps: f.kbps.or(s.format.kbps), codec: f.codec.clone(), rate: f.rate, bits: f.bits.or(s.format.bits), channels: f.channels } }
fn read(sh: &Arc<Shared>, song: &Arc<Song>, find: &Find, start: f64) {
    let closed = || sh.closed.load(Relaxed);
    let (mut at, mut ask, mut tries) = (start, Ask::default(), 0);
    let mut why: Option<String> = None;
    let mut buf = vec![];
    'open: loop {
        let mut from = None;
        let opened = find(song, &ask).and_then(|f| {
            if closed() { return Err("closed".into()) }
            from = f.stream.source.clone();
            let mut d = Decoder::open(&f.stream, sh.closed.clone())?;
            // Someone may have moved it while it was being found.
            if let Some(t) = sh.m.held().seek.take() { at = t }
            if at > 0.0 { d.seek(at)? }
            Ok((f, d))
        });
        if closed() { return }
        let (Found { stream: mut s, better }, d) = match opened {
            Ok(o) => o,
            Err(e) => {
                log!("'{}' would not open: {e}", song.title);
                tries += 1;
                // A source whose song can't be opened is passed over.
                let gave = from.is_some();
                ask.not.extend(from);
                if tries < 4 && (gave || !ask.again) { ask.again = true; why.get_or_insert(e); continue }
                let mut i = sh.m.held();
                i.failed = Some(why.take().unwrap_or(e));
                // It may be tried once more if someone moves it.
                while i.seek.is_none() { if closed() { return } i = sh.cv.wait(i).unwrap_or_else(|e| e.into_inner()) }
                (i.failed, tries, ask) = (None, 0, Ask::default());
                continue;
            }
        };
        let format = kind(&s, &d);
        let mut d = {
            let mut i = sh.m.held();
            // The rate it began with is what the rest is counted in.
            if !i.ready { i.rate = d.rate }
            i.seconds = s.seconds.filter(|_| s.source.is_some()).or(d.seconds);
            (i.format, i.source, i.ready, i.end) = (format.clone(), s.source.clone(), true, false);
            i.told += 1;
            Tap::new(d, i.rate)
        };
        if let Some(b) = better { look(sh, song.clone(), false, move |closed| b(&format, closed)) }
        let room = d.rate as usize * 2 * AHEAD;
        loop {
            let fresh = {
                let mut i = sh.m.held();
                while !closed() && i.seek.is_none() && i.fresh.is_none() && (i.end || i.q.len() >= room) { i = sh.cv.wait_timeout(i, Duration::from_secs(5)).unwrap_or_else(|e| e.into_inner()).0 }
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
                        sh.m.held().failed = Some(e);
                        return;
                    }
                    None
                // What is left of a song that is read to its end isn't worth another copy.
                } else { i.fresh.take().filter(|_| !i.end) }
            };
            if let Some(f) = fresh {
                let (new, nd) = *f;
                let (format, seconds) = (kind(&new, &nd), new.seconds.or(nd.seconds));
                let mut nd = Tap::new(nd, d.rate);
                match take_over(sh, &mut nd, &mut at) {
                    Ok(true) => {
                        log!("'{}' goes on as {} from {}", song.title, format.name().unwrap_or_default(), new.source.as_deref().unwrap_or("elsewhere"));
                        (s, d) = (new, nd);
                        let mut i = sh.m.held();
                        i.seconds = seconds.or(i.seconds);
                        (i.format, i.source) = (format, s.source.clone());
                        i.told += 1;
                    }
                    Ok(false) => {}
                    Err(e) => log!("could not go over to another copy of '{}': {e}", song.title),
                }
                continue;
            }
            match d.next(&mut buf) {
                Ok(more) => {
                    let mut i = sh.m.held();
                    if i.seek.is_some() { continue }
                    if !more { i.end = true; continue }
                    at += buf.len() as f64 / 2.0 / d.rate as f64;
                    i.q.extend(buf.iter());
                }
                Err(e) if closed() => { let _ = e; return }
                Err(e) => {
                    log!("'{}' broke at {at:.1}: {e}", song.title);
                    tries += 1;
                    if tries >= 4 { sh.m.held().failed = Some(e); return }
                    ask.again = true;
                    ask.not.extend(s.source.clone());
                    continue 'open;
                }
            }
        }
    }
}
/// Puts another copy in the place of what is held, from a little after what is being heard. `at` is the end of what is held.
fn take_over(sh: &Shared, new: &mut Tap, at: &mut f64) -> Res<bool> {
    let rate = new.rate as f64;
    let mut soon = SOON;
    loop {
        let held = { let i = sh.m.held(); if i.seek.is_some() { return Ok(false) } i.q.len() as f64 / 2.0 / rate };
        let cut = *at - (held - soon).max(0.0);
        let from = (cut - BLEND).max(0.0);
        new.seek(from)?;
        let (mut first, mut b) = (vec![], vec![]);
        while (first.len() as f64) < (cut - from) * rate * 2.0 + 2.0 { if !new.next(&mut b)? { return Ok(false) } first.extend_from_slice(&b) }
        let mut i = sh.m.held();
        if i.seek.is_some() { return Ok(false) }
        // What was held may have been heard in the meantime.
        let left = i.q.len() as f64 / 2.0 / rate - (*at - from);
        if left < 0.0 && soon < AHEAD as f64 { soon = f64::MAX; continue }
        let keep = ((left.max(0.0) * rate).round() as usize * 2).min(i.q.len());
        let blend = (i.q.len() - keep).min(((cut - from) * rate).round() as usize * 2).min(first.len());
        for (n, f) in first[..blend].chunks_mut(2).enumerate() {
            let k = n as f32 * 2.0 / blend as f32;
            for c in 0..2 { f[c] = f[c] * k + i.q[keep + n * 2 + c] * (1.0 - k) }
        }
        i.q.truncate(keep);
        i.q.extend(first.iter());
        *at = from + first.len() as f64 / 2.0 / rate;
        return Ok(true);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    /// A tone whose loudness says when it is, so that a copy put in at the wrong place is noticed.
    fn ramp(name: &str, rate: u32) -> Stream {
        let n = rate * 12;
        let mut b = [b"RIFF", &(36 + n * 4).to_le_bytes()[..], b"WAVEfmt ", &16u32.to_le_bytes(), &[1, 0, 2, 0], &rate.to_le_bytes(), &(rate * 4).to_le_bytes(), &[4, 0, 16, 0], b"data", &(n * 4).to_le_bytes()].concat();
        for i in 0..n { let v = (i as f64 / n as f64 * 30000.0) as i16; for _ in 0..2 { b.extend(v.to_le_bytes()) } }
        let p = std::env::temp_dir().join(format!("bitchord-feed-{name}.wav"));
        std::fs::write(&p, b).unwrap();
        Stream { url: p.to_string_lossy().into(), source: Some(name.into()), ..Stream::default() }
    }
    #[test]
    fn copies_join_where_they_should() {
        for (rate, wait) in [(48000, 0), (44100, 120), (96000, 50)] {
            let (one, two) = (ramp("one", 48000), ramp(&format!("two{rate}"), rate));
            let find: Find = Arc::new(move |_, _| { let two = two.clone(); Ok(Found { stream: one.clone(), better: Some(Box::new(move |_, _| { std::thread::sleep(Duration::from_millis(wait)); Some(two) })) }) });
            let f = Feed::open(Arc::new(Song::default()), find, 1.0);
            let mut all = vec![];
            // Heard a hundred times as fast as it would be, but never so fast that nothing is held.
            loop { match f.take(4800, &mut all) { Got::End => break, Got::Failed(e) => panic!("{e}"), Got::Some => std::thread::sleep(Duration::from_millis(if wait > 0 && all.len() < 48000 * 6 { 10 } else { 1 })), Got::Wait => std::thread::sleep(Duration::from_millis(1)) } }
            assert_eq!(f.about().unwrap().source.as_deref(), Some(&*format!("two{rate}")));
            assert!((all.len() as f64 / 96000.0 - 11.0).abs() < 0.01, "{rate}: {}", all.len());
            for (i, s) in all.chunks(2).enumerate().take(48000 * 11 - 2000) {
                let is = s[0] as f64 * 32768.0 / 30000.0 * 12.0;
                assert!((is - (1.0 + i as f64 / 48000.0)).abs() < 0.004, "{rate}: at {} it is {is}", 1.0 + i as f64 / 48000.0);
            }
        }
    }
}
