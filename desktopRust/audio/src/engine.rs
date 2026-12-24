//! Plays songs one after another, or one into another, and says where it has got to.
use crate::dsp::*;
use crate::feed::*;
use crate::sink::{Sink, AHEAD_MS};
use bcore::log;
use bcore::model::Song;
use bcore::stream::Format;
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// A song in the queue. The same song can be there twice, with another key.
#[derive(Clone)]
pub struct Item {
    pub key: String,
    pub song: Arc<Song>,
    /// It is only to be looked for shortly before it is needed.
    pub late: bool,
}
#[derive(Clone, PartialEq)]
pub struct Setup {
    /// Seconds one song fades into the next, or 0.
    pub crossfade: u32,
    pub automix: bool,
    /// Skipping mixes too.
    pub skip_mix: bool,
    pub speed: f32,
    pub spatial: bool,
    pub skip_silence: bool,
    pub tuning: Tuning,
    /// Give the device floats, rather than 16 bits.
    pub float: bool,
    pub device: Option<String>,
}
impl Default for Setup {
    fn default() -> Setup { Setup { crossfade: 0, automix: false, skip_mix: false, speed: 1.0, spatial: false, skip_silence: false, tuning: Tuning::OFF, float: true, device: None } }
}
impl Setup {
    /// How long songs fade into each other by themselves.
    fn fade(&self) -> f64 { if self.crossfade > 0 { self.crossfade.min(12) as f64 } else if self.automix { 6.0 } else { 0.0 } }
}
/// What is playing.
#[derive(Clone, Default, Debug)]
pub struct Now {
    pub key: Option<String>,
    /// It is meant to be playing, whether or not sound is coming yet.
    pub playing: bool,
    pub loading: bool,
    /// Sound is coming.
    pub moving: bool,
    pub length: Option<f64>,
    pub error: Option<String>,
    pub format: Option<Format>,
    pub source: Option<String>,
    /// A better copy is being looked for.
    pub searching: bool,
    /// Two songs are heard at once.
    pub mixing: bool,
    /// How often it was moved.
    pub seeks: u64,
    /// How the device takes the sound, once it is open.
    pub way: Option<Arc<crate::sink::Way>>,
    /// What follows is ready to be mixed into.
    pub ready: Option<String>,
    at: f64,
    when: Option<Instant>,
    speed: f64,
}
impl Now {
    pub fn speed(&self) -> f64 { self.speed }
    /// Seconds into the song.
    pub fn at(&self) -> f64 {
        let t = self.at + if self.moving { self.when.map_or(0.0, |w| w.elapsed().as_secs_f64()) * self.speed } else { 0.0 };
        self.length.map_or(t, |l| t.min(l)).max(0.0)
    }
    fn told(&self) -> (&Option<String>, bool, bool, bool, Option<u64>, &Option<String>, &Option<Format>, &Option<String>, bool, u64, bool) {
        (&self.key, self.playing, self.loading, self.moving, self.length.map(|l| (l * 1000.0) as u64), &self.error, &self.format, &self.source, self.mixing, self.seeks, self.searching)
    }
}
pub enum Event {
    /// The song is over and nothing was waiting to follow it.
    Ended,
    /// The song that was waiting is the one playing.
    Moved(String),
    /// Something about `Now` other than the time is different.
    Changed,
}
enum Cmd { Start(Item, f64, bool), Other, Next(Option<Item>), Mix(String, f64), Play(bool), Seek(f64), Set(Setup), Gain(f32), Forget, Stop }
#[derive(Clone)]
pub struct Engine { tx: Sender<Cmd>, now: Arc<Mutex<Now>> }
impl Engine {
    pub fn new(find: Find, tell: impl Fn(Event) + Send + 'static) -> Engine { Engine::with(find, tell, Box::new(open_sink)) }
    fn with(find: Find, tell: impl Fn(Event) + Send + 'static, sink: OpenSink) -> Engine {
        let (tx, rx) = channel();
        let now = Arc::new(Mutex::new(Now::default()));
        let shown = now.clone();
        std::thread::Builder::new().name("sound".into()).stack_size(1 << 20).spawn(move || {
            quick();
            Run { find, tell: Box::new(tell), open: sink, shown, sink: None, set: Setup::default(), gain: 1.0, a: None, b: None, next: None, fade: None, play: false, head: Playhead::default(), after: None, over: false, now: Now::default(), block: vec![], other: vec![], cut: vec![], sped: vec![], failed_next: None }.run(rx)
        }).unwrap();
        Engine { tx, now }
    }
    pub fn now(&self) -> Now { self.now.lock().unwrap().clone() }
    /// Plays a song from a moment, in place of whatever is playing.
    pub fn start(&self, i: Item, at: f64, play: bool) { self.send(Cmd::Start(i, at, play)) }
    /// Looks for the song that is playing again, and goes over to that copy of it.
    pub fn other(&self) { self.send(Cmd::Other) }
    /// Says what follows, so that it can be ready.
    pub fn next(&self, i: Option<Item>) { self.send(Cmd::Next(i)) }
    /// Fades into what follows, from now. Only when it is ready.
    pub fn mix(&self, key: &str, seconds: f64) { self.send(Cmd::Mix(key.into(), seconds)) }
    pub fn ready(&self, key: &str) -> bool { self.now.lock().unwrap().ready.as_deref() == Some(key) }
    pub fn play(&self, on: bool) { self.send(Cmd::Play(on)) }
    pub fn seek(&self, to: f64) { self.send(Cmd::Seek(to)) }
    pub fn set(&self, s: Setup) { self.send(Cmd::Set(s)) }
    pub fn gain(&self, g: f32) { self.send(Cmd::Gain(g)) }
    /// What was found for the song to come may no longer be right.
    pub fn forget_next(&self) { self.send(Cmd::Forget) }
    pub fn stop(&self) { self.send(Cmd::Stop) }
    fn send(&self, c: Cmd) { let _ = self.tx.send(c); }
}
type OpenSink = Box<dyn Fn(&Setup) -> bcore::Res<Sink> + Send>;
fn open_sink(s: &Setup) -> bcore::Res<Sink> {
    if std::env::var_os("BITCHORD_QUIET").is_some() { return Ok(Sink::nowhere(48000)) }
    Sink::open(s.device.as_deref(), s.float)
}
/// Sound goes before everything else the computer does for this app.
#[cfg(windows)]
fn quick() {
    #[link(name = "kernel32")]
    extern "system" { fn GetCurrentThread() -> isize; fn SetThreadPriority(t: isize, p: i32) -> i32; }
    unsafe { SetThreadPriority(GetCurrentThread(), 2); }
}
#[cfg(not(windows))]
fn quick() {}

/// One song being read, as it comes out: at the rate of the device, with the equaliser on it.
struct Deck { item: Item, feed: Feed, about: Option<About>, conv: Option<Converter>, ready: Vec<f32>, raw: Vec<f32>, pos: f64, rate: u32, spatial: Spatial, eq: Equaliser }
impl Deck {
    fn new(item: Item, find: &Find, at: f64, rate: u32, set: &Setup) -> Deck {
        let feed = Feed::open(item.song.clone(), find.clone(), at);
        Deck { item, feed, about: None, conv: None, ready: vec![], raw: vec![], pos: at, rate, spatial: Spatial::new(2, rate), eq: Equaliser::new(2, rate, &set.tuning) }
    }
    fn about(&mut self) -> Option<&About> {
        if self.about.is_none() {
            self.about = self.feed.about();
            if let Some(a) = &self.about { self.conv = (a.rate != self.rate).then(|| Converter::new(a.rate, self.rate, 2)) }
        } else if self.about.as_ref().is_some_and(|a| self.feed.news(a)) { self.about = self.feed.about() }
        self.about.as_ref()
    }
    fn length(&self) -> Option<f64> {
        self.about.as_ref().and_then(|a| a.seconds).or_else(|| Some(self.item.song.ms() as f64 / 1000.0).filter(|s| *s > 0.0))
    }
    /// Enough is there to begin.
    fn can_start(&mut self) -> bool { self.about().is_some() && { let (s, all) = self.feed.held(); s > 0.25 || all } }
    /// Up to so many frames, less only when there are no more.
    fn take(&mut self, frames: usize, set: &Setup, out: &mut Vec<f32>) -> Got {
        out.clear();
        let Some(rate) = self.about().map(|a| a.rate) else { return self.feed.failed().map_or(Got::Wait, Got::Failed) };
        let mut last = Got::Some;
        while self.ready.len() < frames * 2 {
            self.raw.clear();
            match self.feed.take((frames * rate as usize / self.rate as usize + 64).max(256), &mut self.raw) {
                Got::Some => match &mut self.conv { Some(c) => { let mut b = vec![]; c.process(&self.raw, &mut b); self.ready.extend(b) } None => self.ready.extend_from_slice(&self.raw) },
                g => { last = g; break }
            }
        }
        let n = self.ready.len().min(frames * 2);
        if n == 0 { return last }
        // Waits for a whole block, unless this is the last of it.
        if n < frames * 2 && matches!(last, Got::Wait) { return Got::Wait }
        out.extend(self.ready.drain(..n));
        self.pos += n as f64 / 2.0 / self.rate as f64;
        if set.spatial { self.spatial.process(out) }
        self.eq.process(out, &set.tuning);
        Got::Some
    }
    fn seek(&mut self, to: f64, set: &Setup) {
        let from = self.pos + self.ready.len() as f64 / 2.0 / self.rate as f64;
        self.feed.seek(to, from);
        self.ready.clear();
        if let Some(c) = &self.conv { self.conv = Some(Converter::new(c.from, c.to, 2)) }
        self.spatial.reset();
        self.eq.reset(&set.tuning);
        self.pos = to;
    }
}
struct Fade { total: f64, done: f64, told: bool }
/// What is done to the sound of all songs together.
struct After { silence: Silence, speed: Speed, skipped: u64 }
struct Run {
    find: Find, tell: Box<dyn Fn(Event) + Send>, open: OpenSink, shown: Arc<Mutex<Now>>,
    sink: Option<Sink>, set: Setup, gain: f32,
    a: Option<Deck>, b: Option<Deck>, next: Option<Item>, failed_next: Option<String>,
    fade: Option<Fade>, play: bool, head: Playhead, after: Option<After>, over: bool, now: Now,
    block: Vec<f32>, other: Vec<f32>, cut: Vec<f32>, sped: Vec<f32>,
}
const BLOCK: usize = 1024;
impl Run {
    fn run(mut self, rx: Receiver<Cmd>) {
        loop {
            let mut fed = false;
            while self.step() { fed = true; if self.sink.as_ref().is_none_or(|s| s.held() > s.rate as usize / 10) { break } }
            self.publish();
            let wait = if fed { Duration::ZERO }
                else if self.a.is_some() && self.play && !self.over { Duration::from_millis(if self.now.loading { 10 } else { 25 }) }
                else if self.over && self.play || self.sink.as_ref().is_some_and(|s| !s.asleep()) || self.waiting() { Duration::from_millis(100) }
                else { Duration::from_secs(3600) };
            let mut got = rx.recv_timeout(wait);
            loop {
                match got {
                    Ok(Cmd::Stop) | Err(RecvTimeoutError::Disconnected) => return,
                    Ok(c) => self.heed(c),
                    Err(RecvTimeoutError::Timeout) => break,
                }
                got = rx.try_recv().map_err(|e| if e == std::sync::mpsc::TryRecvError::Empty { RecvTimeoutError::Timeout } else { RecvTimeoutError::Disconnected });
            }
        }
    }
    /// A paused song is still being found.
    fn waiting(&self) -> bool { self.a.as_ref().is_some_and(|a| a.about.is_none()) && self.now.error.is_none() }
    fn sink(&mut self) -> Option<&mut Sink> {
        if self.sink.as_ref().is_some_and(Sink::lost) {
            let at = self.now.at();
            self.sink = None;
            self.after = None;
            if let Some(a) = &mut self.a { a.seek(at, &self.set) }
        }
        if self.sink.is_none() {
            match (self.open)(&self.set) {
                Ok(s) => {
                    s.gain(self.gain);
                    // Songs opened before the device are to come out at its rate.
                    let at = self.a.as_ref().map_or(0.0, |a| a.pos);
                    for d in [&mut self.a, &mut self.b].into_iter().flatten() { if d.rate != s.rate {
                        (d.rate, d.conv, d.about, d.spatial, d.eq) = (s.rate, None, None, Spatial::new(2, s.rate), Equaliser::new(2, s.rate, &self.set.tuning));
                        let p = d.pos;
                        d.ready.clear();
                        d.seek(p, &self.set);
                    } }
                    self.after = Some(After { silence: Silence::new(2, s.rate), speed: Speed::new(2, s.rate), skipped: 0 });
                    self.head.reset(s.written, at * 1e6, self.set.speed as f64 * 1e6 / s.rate as f64);
                    self.sink = Some(s);
                }
                Err(e) => {
                    log!("no sound device: {e}");
                    self.play = false;
                    self.now.error = Some(format!("No audio output: {e}"));
                    return None;
                }
            }
        }
        self.sink.as_mut()
    }
    fn rate(&self) -> u32 { self.sink.as_ref().map_or(48000, |s| s.rate) }
    /// Everything not yet heard is thrown away; the next sound is of this moment.
    fn from(&mut self, at: f64) {
        if let Some(s) = &mut self.sink { s.flush(); self.head.reset(s.written, at * 1e6, self.set.speed as f64 * 1e6 / s.rate as f64) }
        if let Some(a) = &mut self.after { a.silence.reset(); a.speed.reset(); a.skipped = 0 }
        self.over = false;
        self.now.at = at;
        self.now.when = None;
    }
    fn heed(&mut self, c: Cmd) {
        match c {
            Cmd::Start(item, at, play) => {
                self.fade = None;
                let ready = self.b.take().filter(|b| b.item.key == item.key && at == 0.0 && b.pos == 0.0);
                self.a = Some(ready.unwrap_or_else(|| Deck::new(item, &self.find, at, self.sink.as_ref().map_or(48000, |s| s.rate), &self.set)));
                self.next = None;
                self.failed_next = None;
                self.play = play;
                self.now.error = None;
                self.from(at);
            }
            Cmd::Other => { let d = if self.fade.as_ref().is_some_and(|f| f.told) { &self.b } else { &self.a }; if let Some(d) = d { d.feed.change() } }
            Cmd::Next(item) => {
                let same = match (&item, &self.next) { (Some(a), Some(b)) => a.key == b.key && a.song.id == b.song.id, (None, None) => true, _ => false };
                if same { return }
                self.next = item;
                self.failed_next = None;
                // One already being heard goes on.
                if self.fade.is_none() { self.b = None }
            }
            Cmd::Mix(key, seconds) => {
                if self.fade.is_none() && self.a.is_some() && self.b.as_mut().is_some_and(|b| b.item.key == key && b.can_start()) {
                    let left = self.left().unwrap_or(seconds);
                    self.fade = Some(Fade { total: seconds.min(left).max(2.0), done: 0.0, told: false });
                    self.hand_over();
                }
            }
            Cmd::Play(on) => {
                self.play = on;
                if on {
                    self.now.error = None;
                    // Trying again is what playing something that failed means.
                    if let Some(a) = &mut self.a { if a.about().is_none() || self.over { let p = if self.over { 0.0 } else { a.pos }; a.seek(p, &self.set); self.from(p) } }
                }
            }
            Cmd::Seek(to) => {
                let to = to.max(0.0);
                self.now.seeks += 1;
                self.now.error = None;
                // The one that is being shown is the one that moves.
                if self.fade.take().is_some_and(|f| f.told) { self.a = self.b.take() } else if self.b.as_ref().is_some_and(|b| b.pos > 0.0) { self.b = None }
                if let Some(a) = &mut self.a { a.seek(to, &self.set) }
                self.from(to);
            }
            Cmd::Set(s) => {
                let (device, speed) = (s.device != self.set.device || s.float != self.set.float, s.speed != self.set.speed);
                let fades = |s: &Setup| s.fade() > 0.0 || s.skip_mix;
                if fades(&self.set) && !fades(&s) { self.fade = self.fade.take().filter(|f| f.told) }
                self.set = s;
                if let (true, Some(k)) = (speed, &self.sink) { self.head.change(k.written, self.set.speed as f64 * 1e6 / k.rate as f64, 0.0) }
                if device && self.sink.is_some() {
                    let at = self.now.at();
                    (self.sink, self.after) = (None, None);
                    if let Some(a) = &mut self.a { a.seek(at, &self.set) }
                }
            }
            Cmd::Gain(g) => { self.gain = g; if let Some(s) = &self.sink { s.gain(g) } }
            Cmd::Forget => if self.fade.is_none() { self.b = None },
            Cmd::Stop => {}
        }
    }
    /// Seconds left to be read of this song.
    fn left(&self) -> Option<f64> { let a = self.a.as_ref()?; Some((a.length()? - a.pos).max(0.0)) }
    /// Says that the other song is the one playing now.
    fn hand_over(&mut self) {
        let Some(f) = &mut self.fade else { return };
        if f.told { return }
        f.told = true;
        if let (Some(b), Some(s)) = (&self.b, &self.sink) {
            self.head.reset(s.written, b.pos * 1e6, self.set.speed as f64 * 1e6 / s.rate as f64);
            let key = b.item.key.clone();
            self.next = None;
            self.publish();
            (self.tell)(Event::Moved(key));
        }
    }
    /// Gets the next song ready when it is time.
    fn prepare(&mut self) {
        if self.b.is_some() || self.fade.is_some() || !self.play { return }
        let Some(n) = self.next.clone() else { return };
        if self.failed_next.as_ref() == Some(&n.key) || self.a.as_ref().is_none_or(|a| a.about.is_none()) { return }
        // Its address lasts longer the later it is asked for.
        let early = if n.late { 15.0 } else { 25.0 };
        if (n.late || !self.set.skip_mix) && self.left().is_none_or(|l| l > self.set.fade() + early) { return }
        self.b = Some(Deck::new(n, &self.find, 0.0, self.rate(), &self.set));
    }
    /// Makes a block of sound, if there is room for one. False when there is nothing to do.
    fn step(&mut self) -> bool {
        if let Some(s) = &mut self.sink {
            s.play(self.play && self.a.is_some());
            s.rest();
        }
        if let Some(b) = &mut self.b { if let (true, Some(e)) = (b.about().is_none(), b.feed.failed()) { log!("what follows won't play: {e}"); self.failed_next = Some(b.item.key.clone()); self.b = None } }
        if self.a.is_none() || !self.play || self.over { if let Some(a) = &mut self.a { a.about(); if a.about.is_none() { if let Some(e) = a.feed.failed() { self.now.error = Some(format!("Could not play this track: {e}")) } } } return false }
        let Some(s) = self.sink() else { return false };
        let (rate, held) = (s.rate, s.held());
        if s.room() < BLOCK { self.prepare(); return false }
        self.prepare();
        let set = self.set.clone();
        // Begins with a little in hand, so that it doesn't stop again at once.
        let a = self.a.as_mut().unwrap();
        if held == 0 && self.now.loading && !a.can_start() && a.feed.failed().is_none() { return false }
        // Time to begin fading?
        if self.fade.is_none() && set.fade() > 0.0 {
            let fade = set.fade().clamp(1.0, 12.0);
            if let Some(left) = self.left() { if left <= fade && left > 0.5 && self.b.as_mut().is_some_and(|b| b.can_start()) { self.fade = Some(Fade { total: left.max(1.0), done: 0.0, told: false }) } }
        }
        let mut block = std::mem::take(&mut self.block);
        let mut ok = true;
        let a = self.a.as_mut().unwrap();
        let got = if let (true, Some(b)) = (self.fade.is_some(), &mut self.b) {
            // The new song has to be there; the old one may already be over.
            let mut other = std::mem::take(&mut self.other);
            let g = match b.take(BLOCK, &set, &mut other) { Got::Wait => Got::Wait, _ => { a.take(BLOCK, &set, &mut block); Got::Some } };
            if matches!(g, Got::Some) {
                block.resize(BLOCK * 2, 0.0);
                other.resize(BLOCK * 2, 0.0);
                let f = self.fade.as_mut().unwrap();
                let per = 1.0 / (f.total * rate as f64);
                let from = f.done / f.total;
                for (i, (x, y)) in block.chunks_mut(2).zip(other.chunks(2)).enumerate() {
                    let p = (from + i as f64 * per).min(1.0) as f32 * std::f32::consts::FRAC_PI_2;
                    let (out, into) = (p.cos(), p.sin());
                    let trim = 1.0 / (out + into).max(1.0).sqrt();
                    x[0] = (x[0] * out + y[0] * into) * trim;
                    x[1] = (x[1] * out + y[1] * into) * trim;
                }
                f.done += BLOCK as f64 / rate as f64;
            }
            self.other = other;
            g
        } else { a.take(BLOCK, &set, &mut block) };
        match got {
            Got::Some => self.finish(&block),
            Got::Wait => ok = false,
            Got::End => ok = self.ended(),
            Got::Failed(e) => {
                ok = false;
                if held == 0 {
                    self.now.error = Some(format!("Could not play this track: {e}"));
                    self.play = false;
                }
            }
        }
        self.block = block;
        if let Some(f) = &self.fade {
            let p = f.done / f.total;
            if p >= 0.5 { self.hand_over() }
            if p >= 1.0 { self.fade = None; self.a = self.b.take(); }
        }
        ok
    }
    /// The last things done to the sound, and out it goes.
    fn finish(&mut self, block: &[f32]) {
        let (Some(s), Some(a)) = (&mut self.sink, &mut self.after) else { return };
        let mut from = block;
        if self.set.skip_silence || a.silence.held() {
            a.silence.process(block, &mut self.cut);
            from = &self.cut;
        }
        a.speed.speed = self.set.speed;
        if a.speed.process(from, &mut self.sped) { from = &self.sped }
        let per = self.set.speed as f64 * 1e6 / s.rate as f64;
        let skipped = a.silence.skipped - a.skipped;
        a.skipped = a.silence.skipped;
        self.head.change(s.written, per, skipped as f64 * 1e6 / s.rate as f64);
        s.push(from);
    }
    /// The song has nothing more to give.
    fn ended(&mut self) -> bool {
        if let Some(b) = self.b.take() {
            // Straight on into the next, without a gap.
            self.fade = Some(Fade { total: 1.0, done: 0.0, told: false });
            self.b = Some(b);
            self.hand_over();
            self.fade = None;
            self.a = self.b.take();
            return true;
        }
        // What is left in the stores is to be heard first.
        if let (Some(s), Some(a)) = (&mut self.sink, &mut self.after) {
            a.speed.drain(&mut self.sped);
            if !self.sped.is_empty() { let v = std::mem::take(&mut self.sped); s.push(&v); }
            if s.held() > 0 { return false }
        }
        self.over = true;
        self.publish();
        (self.tell)(Event::Ended);
        false
    }
    fn publish(&mut self) {
        let old = self.now.clone();
        let ready = self.b.as_mut().filter(|_| self.fade.is_none()).and_then(|b| b.can_start().then(|| b.item.key.clone()));
        let shown = if self.fade.as_ref().is_some_and(|f| f.told) { &self.b } else { &self.a };
        let n = &mut self.now;
        n.playing = self.play;
        n.key = shown.as_ref().map(|d| d.item.key.clone());
        let about = shown.as_ref().and_then(|d| d.about.as_ref());
        n.length = shown.as_ref().and_then(Deck::length);
        n.format = about.map(|a| a.format.clone());
        n.source = about.and_then(|a| a.source.clone());
        n.searching = about.is_some_and(|a| a.searching);
        n.mixing = self.fade.is_some();
        n.ready = ready;
        n.way = self.sink.as_ref().and_then(|s| s.way.clone());
        let held = self.sink.as_ref().map_or(0, Sink::held);
        n.loading = shown.is_some() && !self.over && n.error.is_none() && if self.play { held == 0 } else { about.is_none() };
        let moving = self.play && held > 0 && !self.over;
        let (now, speed) = (Instant::now(), self.set.speed as f64);
        if let (Some(s), true) = (&self.sink, shown.is_some()) {
            let f = s.heard();
            self.head.forget(f);
            let real = self.head.at(f).0 / 1e6;
            // The device takes sound in gulps. Small steps are evened out, so that what follows the song moves evenly.
            let guess = n.at();
            let steady = n.moving && moving && n.speed == speed && n.when.is_some() && (guess - real).abs() < 0.06;
            n.at = if steady { guess + (real - guess) * 0.02 } else { real };
        }
        (n.when, n.moving, n.speed) = (Some(now), moving, speed);
        *self.shown.lock().unwrap() = n.clone();
        if n.told() != old.told() { (self.tell)(Event::Changed) }
    }
}
const _: () = assert!(AHEAD_MS as usize * 44 > BLOCK * 2);

#[cfg(test)]
mod tests {
    use super::*;
    use bcore::stream::Stream;
    use std::sync::mpsc::Receiver as Rx;
    /// A second-long tone for each second, from a file made on the spot.
    fn wav(name: &str, hz: f32, seconds: f32, rate: u32) -> String {
        let n = (seconds * rate as f32) as u32;
        let mut b = b"RIFF".to_vec();
        for (t, v) in [(&b""[..], 36 + n * 4), (b"WAVEfmt ", 16)] { if t.is_empty() { b.extend(v.to_le_bytes()) } else { b.extend(t); b.extend(v.to_le_bytes()) } }
        b.extend([1, 0, 2, 0]);
        b.extend(rate.to_le_bytes());
        b.extend((rate * 4).to_le_bytes());
        b.extend([4, 0, 16, 0]);
        b.extend(b"data");
        b.extend((n * 4).to_le_bytes());
        for i in 0..n { let v = ((i as f32 * hz * std::f32::consts::TAU / rate as f32).sin() * 12000.0) as i16; for _ in 0..2 { b.extend(v.to_le_bytes()) } }
        let p = std::env::temp_dir().join(format!("bitchord-engine-{name}.wav"));
        std::fs::write(&p, b).unwrap();
        p.to_string_lossy().into_owned()
    }
    fn item(key: &str, path: &str) -> Item { Item { key: key.into(), song: Arc::new(Song { id: path.into(), title: key.into(), ..Default::default() }), late: false } }
    fn engine() -> (Engine, Rx<Event>) {
        let (tx, rx) = channel();
        let find: Find = Arc::new(|s, _| if s.id.is_empty() { Err("nothing there".into()) } else { Ok(Stream { url: s.id.clone(), ..Default::default() }.into()) });
        (Engine::with(find, move |e| { let _ = tx.send(e); }, Box::new(|_| Ok(Sink::nowhere(48000)))), rx)
    }
    fn until(what: &str, mut f: impl FnMut() -> bool) { let t = Instant::now(); while !f() { assert!(t.elapsed().as_secs() < 8, "never: {what}"); std::thread::sleep(Duration::from_millis(5)) } }
    fn moved(rx: &Rx<Event>) -> String { loop { match rx.recv_timeout(Duration::from_secs(8)).expect("no event") { Event::Moved(k) => return k, Event::Ended => return "end".into(), Event::Changed => {} } } }
    #[test]
    fn plays_pauses_and_seeks() {
        let (e, _rx) = engine();
        e.start(item("a", &wav("a", 440.0, 20.0, 44100)), 0.0, true);
        until("start", || e.now().moving);
        let (t, from) = (Instant::now(), e.now().at());
        std::thread::sleep(Duration::from_millis(600));
        let gone = e.now().at() - from;
        assert!((gone - t.elapsed().as_secs_f64()).abs() < 0.06, "{gone}");
        assert!((e.now().length.unwrap() - 20.0).abs() < 0.01);
        e.seek(12.0);
        until("the new place", || e.now().at() > 12.1 && e.now().moving);
        assert!(e.now().at() < 12.6);
        // Close enough to be in hand already.
        e.seek(13.5);
        until("a little on", || (13.5..14.0).contains(&e.now().at()) && e.now().moving);
        e.play(false);
        until("quiet", || !e.now().moving);
        let at = e.now().at();
        std::thread::sleep(Duration::from_millis(200));
        assert!((e.now().at() - at).abs() < 0.03);
        e.set(Setup { speed: 2.0, ..Default::default() });
        e.play(true);
        until("faster", || e.now().moving);
        std::thread::sleep(Duration::from_millis(300));
        let (t, from) = (Instant::now(), e.now().at());
        std::thread::sleep(Duration::from_millis(500));
        assert!(((e.now().at() - from) / t.elapsed().as_secs_f64() - 2.0).abs() < 0.2);
        e.stop();
    }
    #[test]
    fn a_better_copy_takes_over() {
        let (low, high) = (wav("d1", 440.0, 20.0, 48000), wav("d2", 440.0, 20.0, 44100));
        let (tx, _rx) = channel();
        let asked = Arc::new(Mutex::new(vec![]));
        let a = asked.clone();
        let find: Find = Arc::new(move |_, ask| {
            a.lock().unwrap().push(ask.clone());
            let of = |url: &str, name: &str| Stream { url: url.into(), source: Some(name.into()), ..Default::default() };
            if ask.other { return Ok(of(&low, "first").into()) }
            if ask.not.is_empty() { return Ok(of("/nowhere.wav", "broken").into()) }
            let high = of(&high, "second");
            Ok(Found { stream: of(&low, "first"), better: Some(Box::new(move |f, _| { assert_eq!(f.rate, Some(48000)); std::thread::sleep(Duration::from_millis(400)); Some(high) })) })
        });
        let e = Engine::with(find, move |e| { let _ = tx.send(e); }, Box::new(|_| Ok(Sink::nowhere(48000))));
        e.start(item("a", "a"), 0.0, true);
        until("the first", || e.now().moving && e.now().source.as_deref() == Some("first") && e.now().searching);
        until("the second", || e.now().source.as_deref() == Some("second"));
        let n = e.now();
        assert!(!n.searching && n.moving && n.at() < 1.5 && n.format.as_ref().unwrap().rate == Some(44100), "{n:?}");
        // It never stopped on the way.
        let (t, from) = (Instant::now(), n.at());
        while t.elapsed().as_secs_f64() < 2.5 { assert!(e.now().moving); std::thread::sleep(Duration::from_millis(10)) }
        assert!((e.now().at() - from - t.elapsed().as_secs_f64()).abs() < 0.08);
        e.other();
        until("the first again", || e.now().source.as_deref() == Some("first"));
        assert_eq!(asked.lock().unwrap().iter().map(|a| (a.not.len(), a.other)).collect::<Vec<_>>(), [(0, false), (1, false), (0, true)]);
        e.stop();
    }
    #[test]
    fn songs_follow_without_a_gap_or_fade() {
        let (e, rx) = engine();
        let (a, b, c) = (wav("b1", 440.0, 1.5, 48000), wav("b2", 660.0, 3.0, 44100), wav("b3", 550.0, 1.0, 48000));
        e.start(item("a", &a), 0.0, true);
        e.next(Some(item("b", &b)));
        assert_eq!(moved(&rx), "b");
        assert_eq!(e.now().key.as_deref(), Some("b"));
        assert!(!e.now().loading);
        e.set(Setup { crossfade: 1, ..Default::default() });
        e.next(Some(item("c", &c)));
        let t = Instant::now();
        assert_eq!(moved(&rx), "c");
        assert!((t.elapsed().as_secs_f64() - 2.3).abs() < 0.35, "{:?}", t.elapsed());
        assert!(e.now().mixing);
        assert_eq!(moved(&rx), "end");
        e.play(true);
        until("again", || e.now().moving && e.now().at() < 0.5);
        e.stop();
    }
    #[test]
    fn skipping_mixes_and_failures_are_told() {
        let (e, rx) = engine();
        e.set(Setup { skip_mix: true, ..Default::default() });
        e.start(item("a", &wav("c1", 440.0, 20.0, 48000)), 0.0, true);
        e.next(Some(item("b", &wav("c2", 660.0, 20.0, 48000))));
        until("start", || e.now().moving);
        std::thread::sleep(Duration::from_millis(300));
        e.mix("b", 3.0);
        assert_eq!(moved(&rx), "b");
        assert!(e.now().mixing);
        // Moving it while both are heard moves the new one.
        e.seek(5.0);
        until("moved", || !e.now().mixing && e.now().at() > 5.0);
        assert_eq!(e.now().key.as_deref(), Some("b"));
        e.start(item("x", ""), 0.0, true);
        until("the error", || e.now().error.is_some());
        assert!(!e.now().playing && e.now().error.unwrap().contains("nothing there"));
        e.start(item("a", &wav("c1", 440.0, 20.0, 48000)), 3.0, false);
        until("ready", || !e.now().loading && e.now().length.is_some());
        assert!((e.now().at() - 3.0).abs() < 0.01 && !e.now().moving && e.now().error.is_none());
        e.stop();
    }
}
