//! Plays songs one after another, or one into another, and says where it has got to.
use bcore::Held as _;
use crate::dsp::*;
use crate::feed::*;
use crate::ride::{hand_over_at, Ride};
use crate::sink::{Sink, AHEAD_MS};
use crate::study::{Listen, Study};
use bcore::log;
use bcore::model::Song;
use bcore::stream::Format;
use mix::{Analysis, Known, Plan, Side};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::PathBuf;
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
/// How two songs are to be put together, or are being.
#[derive(Clone, Debug)]
pub struct Mix { pub out: Arc<Song>, pub into: Arc<Song>, pub plan: Plan, /** Their lengths. */ pub seconds: (f64, f64) }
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
    /// They are put together by what was measured of them.
    pub smart: bool,
    /// The mix that comes next, or goes on, and how far it is.
    pub mix: Option<Arc<Mix>>,
    pub mixed: f32,
    /// The part of the song in which the next one comes in, once that is certain.
    pub window: Option<(f32, f32)>,
    /// What is known of this song and the one to come.
    pub known: (Known, Known),
    /// The beat of a mix: the seconds each lasts, and when one was heard.
    pub beat: Option<(f64, Instant)>,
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
    fn told(&self) -> impl PartialEq + '_ {
        ((&self.key, self.playing, self.loading, self.moving, self.length.map(|l| (l * 1000.0) as u64), &self.error), (&self.format, &self.source, self.mixing, self.seeks, self.searching, self.smart, self.window, self.known, self.mix.as_ref().map(Arc::as_ptr)))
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
enum Cmd { Start(Item, f64, bool), Other, Next(Option<Item>), Mix(String, f64), Play(bool), Seek(f64), Set(Setup), Gain(f32), Forget, Look, Stop }
#[derive(Clone)]
pub struct Engine { tx: Sender<Cmd>, now: Arc<Mutex<Now>>, study: Option<Study> }
impl Engine {
    /// `listen` gives songs to be measured, and what was measured is kept in the folder.
    pub fn new(find: Find, listen: (PathBuf, Listen), tell: impl Fn(Event) + Send + 'static) -> Engine { Engine::with(find, Some(listen), tell, Box::new(open_sink)) }
    fn with(find: Find, listen: Option<(PathBuf, Listen)>, tell: impl Fn(Event) + Send + 'static, sink: OpenSink) -> Engine {
        let (tx, rx) = channel();
        let to = Mutex::new(tx.clone());
        let study = listen.map(|(dir, l)| Study::new(dir, l, move || { let _ = to.held().send(Cmd::Look); }));
        let own = study.clone();
        let now = Arc::new(Mutex::new(Now::default()));
        let shown = now.clone();
        std::thread::Builder::new().name("sound".into()).stack_size(1 << 20).spawn(move || {
            quick();
            Run { find, study: own, tell: Box::new(tell), open: sink, shown, sink: None, set: Setup::default(), gain: 1.0, a: None, b: None, next: None, planned: None, fade: None, play: false, head: Playhead::default(), after: None, over: false, now: Now::default(), block: vec![], other: vec![], cut: vec![], sped: vec![], failed_next: None }.run(rx)
        }).unwrap();
        Engine { tx, now, study }
    }
    pub fn study(&self) -> Option<&Study> { self.study.as_ref() }
    pub fn now(&self) -> Now { self.now.held().clone() }
    /// Plays a song from a moment, in place of whatever is playing.
    pub fn start(&self, i: Item, at: f64, play: bool) { self.send(Cmd::Start(i, at, play)) }
    /// Looks for the song that is playing again, and goes over to that copy of it.
    pub fn other(&self) { self.send(Cmd::Other) }
    /// Says what follows, so that it can be ready.
    pub fn next(&self, i: Option<Item>) { self.send(Cmd::Next(i)) }
    /// Fades into what follows, from now. Only when it is ready.
    pub fn mix(&self, key: &str, seconds: f64) { self.send(Cmd::Mix(key.into(), seconds)) }
    pub fn ready(&self, key: &str) -> bool { self.now.held().ready.as_deref() == Some(key) }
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
struct Deck { item: Item, feed: Feed, about: Option<About>, conv: Option<Converter>, ready: Vec<f32>, raw: Vec<f32>, pos: f64, rate: u32, spatial: Spatial, eq: Equaliser, tempo: Option<Faster> }
/// A song brought to another's beat, which goes back to its own a little with every beat after the mix.
struct Faster { with: Tempo, rate: f64, step: f64, every: f64, until: f64, over: bool }
/// How much of its speed a song gives up with each beat, and how long a beat is taken to be when that isn't known.
const EASE: f64 = 0.0075;
const EASE_BEAT: f64 = 0.5;
impl Deck {
    fn new(item: Item, find: &Find, at: f64, rate: u32, set: &Setup) -> Deck {
        let feed = Feed::open(item.song.clone(), find.clone(), at);
        Deck { item, feed, about: None, conv: None, ready: vec![], raw: vec![], pos: at, rate, spatial: Spatial::new(2, rate), eq: Equaliser::new(2, rate, &set.tuning), tempo: None }
    }
    fn speed(&self) -> f64 { self.tempo.as_ref().map_or(1.0, |t| t.rate) }
    fn hurry(&mut self, rate: f64) { self.tempo = (rate > 1.0001).then(|| Faster { with: Tempo::new(2, self.rate), rate: rate.min(1.1), step: 0.0, every: 0.0, until: 0.0, over: false }) }
    /// The mix is over. `beat` is the seconds each lasts.
    fn settle(&mut self, beat: f64) {
        let Some(t) = &mut self.tempo else { return };
        t.step = (t.rate - 1.0) / ((t.rate - 1.0) / EASE).ceil().max(1.0);
        t.every = if beat > 0.0 { beat } else { EASE_BEAT } * self.rate as f64;
        t.until = t.every;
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
        if self.about().is_none() { return self.feed.failed().map_or(Got::Wait, Got::Failed) }
        let Some(mut t) = self.tempo.take() else {
            let g = self.read(frames, out);
            if matches!(g, Got::Some) { self.pos += out.len() as f64 / 2.0 / self.rate as f64; self.colour(set, out) }
            return g;
        };
        let (mut last, mut part) = (Got::Some, vec![]);
        while !t.over && t.with.available() < frames * 2 {
            t.with.set(t.rate as f32);
            match self.read(frames, &mut part) { Got::Some => t.with.push(&part), Got::Wait => { last = Got::Wait; break } g => { last = g; t.with.finish(); break } }
        }
        let n = t.with.available().min(frames * 2);
        if n == 0 && t.over { return self.take(frames, set, out) }
        if n == 0 || n < frames * 2 && matches!(last, Got::Wait) { self.tempo = Some(t); return last }
        t.with.take(n, out);
        self.pos += n as f64 / 2.0 / self.rate as f64 * t.rate;
        if t.step > 0.0 {
            t.until -= n as f64 / 2.0;
            while t.until <= 0.0 && t.rate > 1.0 { t.rate = (t.rate - t.step).max(1.0); t.until += t.every }
            if t.rate <= 1.0001 && !t.over { t.rate = 1.0; t.with.finish(); t.over = true }
        }
        if !(t.over && t.with.available() == 0) { self.tempo = Some(t) }
        self.colour(set, out);
        Got::Some
    }
    /// The song itself, at the rate of the device.
    fn read(&mut self, frames: usize, out: &mut Vec<f32>) -> Got {
        out.clear();
        let rate = self.about.as_ref().map_or(self.rate, |a| a.rate);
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
        Got::Some
    }
    fn colour(&mut self, set: &Setup, out: &mut [f32]) {
        if set.spatial { self.spatial.process(out) }
        self.eq.process(out, &set.tuning);
    }
    fn seek(&mut self, to: f64, set: &Setup) {
        let from = self.pos + self.ready.len() as f64 / 2.0 / self.rate as f64;
        self.feed.seek(to, from);
        self.ready.clear();
        self.tempo = None;
        if let Some(c) = &self.conv { self.conv = Some(Converter::new(c.from, c.to, 2)) }
        self.spatial.reset();
        self.eq.reset(&set.tuning);
        self.pos = to;
    }
}
struct Fade { ride: Ride, mix: Arc<Mix>, told: bool }
/// What is done to the sound of all songs together.
struct After { silence: Silence, speed: Speed, skipped: u64 }
struct Run {
    find: Find, study: Option<Study>, tell: Box<dyn Fn(Event) + Send>, open: OpenSink, shown: Arc<Mutex<Now>>,
    sink: Option<Sink>, set: Setup, gain: f32,
    a: Option<Deck>, b: Option<Deck>, next: Option<Item>, failed_next: Option<String>,
    /// The mix to come, and where the song was when that was thought of.
    planned: Option<(f64, Arc<Mix>)>,
    fade: Option<Fade>, play: bool, head: Playhead, after: Option<After>, over: bool, now: Now,
    block: Vec<f32>, other: Vec<f32>, cut: Vec<f32>, sped: Vec<f32>,
}
const BLOCK: usize = 1024;
impl Run {
    fn run(mut self, rx: Receiver<Cmd>) {
        loop {
            let mut fed = false;
            let well = catch_unwind(AssertUnwindSafe(|| {
                while self.step() { fed = true; if self.sink.as_ref().is_none_or(|s| s.held() > s.rate as usize / 10) { break } }
            }));
            if well.is_err() { self.start_over() }
            self.publish();
            let wait = if fed { Duration::ZERO }
                else if self.a.is_some() && self.play && !self.over { Duration::from_millis(if self.now.loading { 10 } else { 25 }) }
                else if self.over && self.play || self.sink.as_ref().is_some_and(|s| !s.asleep()) || self.waiting() { Duration::from_millis(100) }
                else { Duration::from_secs(3600) };
            let mut got = rx.recv_timeout(wait);
            loop {
                match got {
                    Ok(Cmd::Stop) | Err(RecvTimeoutError::Disconnected) => return,
                    Ok(c) => if catch_unwind(AssertUnwindSafe(|| self.heed(c))).is_err() { self.start_over() },
                    Err(RecvTimeoutError::Timeout) => break,
                }
                got = rx.try_recv().map_err(|e| if e == std::sync::mpsc::TryRecvError::Empty { RecvTimeoutError::Timeout } else { RecvTimeoutError::Disconnected });
            }
        }
    }
    /// Something went wrong with these songs. They are let go of, and the next one plays as if nothing had been.
    fn start_over(&mut self) {
        (self.a, self.b, self.next, self.fade, self.planned) = (None, None, None, None, None);
        (self.sink, self.after, self.play) = (None, None, false);
        self.now.error = Some("This song can't be played".into());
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
                (self.fade, self.planned) = (None, None);
                let mut ready = self.b.take().filter(|b| b.item.key == item.key);
                if let Some(b) = ready.as_mut().filter(|b| b.pos != at) { b.seek(at, &self.set) }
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
                (self.failed_next, self.planned) = (None, None);
                // One already being heard goes on.
                if self.fade.is_none() { self.b = None }
            }
            Cmd::Mix(key, seconds) => {
                let ready = self.fade.is_none() && self.b.as_mut().is_some_and(|b| b.item.key == key && b.can_start());
                if let (true, Some(a), Some(b)) = (ready, &self.a, &mut self.b) {
                    if b.pos != 0.0 { b.seek(0.0, &self.set) }
                    let left = self.left().unwrap_or(seconds);
                    let plan = Plan { from: a.pos, to: a.pos + left, fade: seconds.min(left).max(2.0), ..Default::default() };
                    let mix = Mix { out: a.item.song.clone(), into: self.b.as_ref().unwrap().item.song.clone(), plan, seconds: (0.0, 0.0) };
                    self.begin(mix);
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
                (self.now.error, self.planned) = (None, None);
                // The one that is being shown is the one that moves.
                match self.fade.take() { Some(f) if f.told => self.a = self.b.take(), Some(_) => self.b = None, None => {} }
                if let Some(a) = &mut self.a { a.seek(to, &self.set) }
                self.from(to);
            }
            Cmd::Set(s) => {
                let (device, speed) = (s.device != self.set.device || s.float != self.set.float, s.speed != self.set.speed);
                let fades = |s: &Setup| s.fade() > 0.0 || s.skip_mix;
                if fades(&self.set) && !fades(&s) { self.fade = self.fade.take().filter(|f| f.told) }
                (self.set, self.planned) = (s, None);
                if let (true, Some(k)) = (speed, &self.sink) { self.head.change(k.written, self.set.speed as f64 * self.pace() * 1e6 / k.rate as f64, 0.0) }
                if device && self.sink.is_some() {
                    let at = self.now.at();
                    (self.sink, self.after) = (None, None);
                    if let Some(a) = &mut self.a { a.seek(at, &self.set) }
                }
            }
            Cmd::Gain(g) => { self.gain = g; if let Some(s) = &self.sink { s.gain(g) } }
            Cmd::Forget => if self.fade.is_none() { self.b = None },
            Cmd::Look => self.planned = None,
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
        self.moved_on();
    }
    fn moved_on(&mut self) {
        if let (Some(d), Some(s)) = (self.front(), &self.sink) {
            let (at, per, key) = (d.pos * 1e6, self.set.speed as f64 * d.speed() * 1e6 / s.rate as f64, d.item.key.clone());
            self.head.reset(s.written, at, per);
            (self.next, self.planned) = (None, None);
            self.publish();
            (self.tell)(Event::Moved(key));
        }
    }
    fn begin(&mut self, mix: Mix) {
        let Some(b) = &mut self.b else { return };
        b.hurry(mix.plan.rate);
        log!("into '{}' in {:.1} s: {:?}, {} beats, from {:.1} s of it at {:.3} times its speed ({})", mix.into.title, mix.plan.fade, mix.plan.style, mix.plan.beats, mix.plan.cue, mix.plan.rate, mix.plan.reason);
        self.fade = Some(Fade { ride: Ride::new(mix.plan.clone(), self.rate()), mix: Arc::new(mix), told: false });
    }
    /// The one that counts as playing.
    fn front(&self) -> Option<&Deck> { if self.fade.as_ref().is_some_and(|f| f.told) { self.b.as_ref() } else { self.a.as_ref() } }
    /// How fast that one goes, next to how it was made.
    fn pace(&self) -> f64 { self.front().map_or(1.0, Deck::speed) }
    fn measured(&self, id: &str) -> Option<Arc<Analysis>> { self.study.as_ref()?.of(id) }
    /// Works out how the next song is to come in, a few times each second.
    fn consider(&mut self) {
        if self.fade.is_some() { return }
        let (Some(a), Some(n), true) = (&self.a, &self.next, self.set.fade() > 0.0) else { self.planned = None; return };
        if self.planned.as_ref().is_some_and(|p| (p.0 - a.pos).abs() < 0.25) { return }
        let Some(length) = a.about.as_ref().and_then(|_| a.length()) else { self.planned = None; return };
        let song = n.song.clone();
        let other = self.b.as_ref().filter(|b| b.item.key == n.key).and_then(Deck::length).unwrap_or(song.ms() as f64 / 1000.0);
        let smart = self.set.automix;
        if let (true, Some(s), false) = (smart, &self.study, a.item.song.video_origin || song.video_origin) { s.ask(&a.item.song, length); s.ask(&song, other) }
        let (x, y) = if smart { (self.measured(&a.item.song.id).unwrap_or_default(), self.measured(&song.id).unwrap_or_default()) } else { Default::default() };
        fn side(s: &Song, seconds: f64) -> Side<'_> { Side { title: &s.title, artist: &s.artist, album: s.album.as_deref().unwrap_or(""), seconds } }
        let plan = mix::plan(&x, &y, side(&a.item.song, length), side(&song, other), a.pos, self.set.fade(), smart, 0);
        // What stays the same keeps its place, so that nothing is told anew.
        let same = |m: &Mix| Plan { start: plan.start, reason: plan.reason.clone(), ..m.plan.clone() } == plan && m.seconds == (length, other) && m.into.id == song.id && m.out.id == a.item.song.id;
        let old = self.planned.take().map(|p| p.1).filter(|m| same(m));
        self.planned = Some((a.pos, old.unwrap_or_else(|| Arc::new(Mix { out: a.item.song.clone(), into: song, plan, seconds: (length, other) }))));
    }
    /// Begins the mix when it is time, and says how many frames there are until then.
    fn approach(&mut self) -> usize {
        self.consider();
        let (Some((_, m)), Some(a), Some(b)) = (&self.planned, &self.a, &mut self.b) else { return BLOCK };
        if m.plan.blocked || self.fade.is_some() { return BLOCK }
        let left = m.seconds.0 - a.pos;
        let until = m.plan.from - a.pos;
        if until < 10.0 && (b.pos - m.plan.cue).abs() > 1e-6 { b.seek(m.plan.cue, &self.set) }
        let frames = (until * a.rate as f64 / a.speed()).round();
        if frames > 0.0 { return BLOCK.min(frames as usize) }
        if left <= 0.5 || !b.can_start() { return BLOCK }
        let mut m = Mix::clone(m);
        // One that comes too late has to be shorter.
        if until < -0.05 { m.plan.fade = m.plan.fade.min(m.plan.to.min(m.seconds.0) - a.pos).max(1.0) }
        self.begin(m);
        BLOCK
    }
    /// Gets the next song ready when it is time.
    fn prepare(&mut self) {
        if self.b.is_some() || self.fade.is_some() || !self.play { return }
        let Some(n) = self.next.clone() else { return };
        if self.failed_next.as_ref() == Some(&n.key) || self.a.as_ref().is_none_or(|a| a.about.is_none()) { return }
        // Its address lasts longer the later it is asked for.
        let early = if n.late { 15.0 } else { 25.0 };
        self.consider();
        let start = self.planned.as_ref().filter(|p| !p.1.plan.blocked).map(|p| p.1.plan.from).or(self.a.as_ref().and_then(Deck::length));
        let left = start.zip(self.a.as_ref()).map(|(s, a)| s - a.pos);
        if (n.late || !self.set.skip_mix) && left.is_none_or(|l| l > early) { return }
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
        let held = s.held();
        if s.room() < BLOCK { self.prepare(); return false }
        self.prepare();
        let set = self.set.clone();
        // Begins with a little in hand, so that it doesn't stop again at once.
        let a = self.a.as_mut().unwrap();
        if held == 0 && self.now.loading && !a.can_start() && a.feed.failed().is_none() { return false }
        let frames = self.approach();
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
                if let Some(f) = &mut self.fade { f.ride.mix(&mut block, &mut other) }
            }
            self.other = other;
            g
        } else { a.take(frames, &set, &mut block) };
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
            let (at, over, beat) = (hand_over_at(&f.ride.plan), f.ride.over(), f.ride.plan.beat);
            if f.ride.progress() >= at { self.hand_over() }
            if over { self.fade = None; self.a = self.b.take(); if let Some(a) = &mut self.a { a.settle(beat) } }
        }
        ok
    }
    /// The last things done to the sound, and out it goes.
    fn finish(&mut self, block: &[f32]) {
        let pace = self.pace();
        let (Some(s), Some(a)) = (&mut self.sink, &mut self.after) else { return };
        let mut from = block;
        if self.set.skip_silence || a.silence.held() {
            a.silence.process(block, &mut self.cut);
            from = &self.cut;
        }
        a.speed.speed = self.set.speed;
        if a.speed.process(from, &mut self.sped) { from = &self.sped }
        let per = self.set.speed as f64 * pace * 1e6 / s.rate as f64;
        let skipped = a.silence.skipped - a.skipped;
        a.skipped = a.silence.skipped;
        self.head.change(s.written, per, skipped as f64 * pace * 1e6 / s.rate as f64);
        s.push(from);
    }
    /// The song has nothing more to give.
    fn ended(&mut self) -> bool {
        if let Some(b) = &mut self.b {
            // Straight on into the next, without a gap.
            if b.pos != 0.0 { b.seek(0.0, &self.set) }
            self.a = self.b.take();
            self.moved_on();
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
    /// The beat that is heard in a mix.
    fn beat(&self, at: f64) -> Option<(f64, Instant)> {
        let f = self.fade.as_ref().filter(|_| self.set.automix)?;
        let s = self.sink.as_ref()?;
        let of = |d: &Option<Deck>, shown: bool| {
            let d = d.as_ref()?;
            let a = self.measured(&d.item.song.id)?;
            let speed = self.set.speed as f64 * d.speed();
            let at = if shown { at } else { d.pos - s.held() as f64 / s.rate as f64 * speed };
            (a.beat() > 0.0).then(|| (a.beat() / speed, Instant::now() - Duration::from_secs_f64((at - a.first_beat).rem_euclid(a.beat()) / speed)))
        };
        let (x, y) = if f.told { (&self.b, &self.a) } else { (&self.a, &self.b) };
        of(x, true).or_else(|| of(y, false))
    }
    fn publish(&mut self) {
        self.consider();
        let old = self.now.clone();
        let smart = self.set.automix && self.fade.as_ref().is_some_and(|f| f.ride.smart());
        let beat = self.beat(old.at());
        let known = |id: Option<&str>| self.study.as_ref().zip(id).map_or(Known::Waiting, |(s, id)| s.known(id));
        let known = if self.set.automix { (known(self.front().map(|d| &*d.item.song.id)), known(self.next.as_ref().map(|n| &*n.song.id))) } else { Default::default() };
        let plan = self.planned.as_ref().map(|p| p.1.clone());
        let window = plan.as_ref().filter(|m| m.plan.visible && !m.plan.blocked && known.0 == Known::Analysed && matches!(known.1, Known::Analysed | Known::Refining))
            .map(|m| ((m.plan.from / m.seconds.0) as f32, (m.plan.to / m.seconds.0) as f32)).or(old.window.filter(|_| self.fade.as_ref().is_some_and(|f| !f.told)));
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
        (n.smart, n.beat, n.known, n.window) = (smart, beat, known, window);
        n.mixed = self.fade.as_ref().map_or(0.0, |f| f.ride.progress().min(1.0) as f32);
        n.mix = self.fade.as_ref().map(|f| f.mix.clone()).or(plan);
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
        *self.shown.held() = n.clone();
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
        (Engine::with(find, None, move |e| { let _ = tx.send(e); }, Box::new(|_| Ok(Sink::nowhere(48000)))), rx)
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
            a.held().push(ask.clone());
            let of = |url: &str, name: &str| Stream { url: url.into(), source: Some(name.into()), ..Default::default() };
            if ask.other { return Ok(of(&low, "first").into()) }
            if ask.not.is_empty() { return Ok(of("/nowhere.wav", "broken").into()) }
            let high = of(&high, "second");
            Ok(Found { stream: of(&low, "first"), better: Some(Box::new(move |f, _| { assert_eq!(f.rate, Some(48000)); std::thread::sleep(Duration::from_millis(400)); Some(high) })) })
        });
        let e = Engine::with(find, None, move |e| { let _ = tx.send(e); }, Box::new(|_| Ok(Sink::nowhere(48000))));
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
        assert_eq!(asked.held().iter().map(|a| (a.not.len(), a.other)).collect::<Vec<_>>(), [(0, false), (1, false), (0, true)]);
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
    fn songs_are_mixed_by_their_beat() {
        // A drum on every beat, and a low note under it.
        let song = |name: &str, bpm: f64| {
            let p = wav(name, 100.0, 60.0, 44100);
            let mut b = std::fs::read(&p).unwrap();
            for (i, f) in b[44..].chunks_mut(4).enumerate() {
                let t = i as f64 / 44100.0 * bpm / 60.0;
                let since = t.fract() * 60.0 / bpm;
                let v = ((since * 300.0).sin() * (-since * 14.0).exp() * if t as u64 % 4 == 0 { 26000.0 } else { 17000.0 }) as i16;
                for c in f.chunks_mut(2) { c.copy_from_slice(&v.to_le_bytes()) }
            }
            std::fs::write(&p, b).unwrap();
            Item { song: Arc::new(Song { duration: Some("1:00".into()), ..Song::clone(&item(name, &p).song) }), ..item(name, &p) }
        };
        let (a, b) = (song("m1", 122.0), song("m2", 120.0));
        let dir = std::env::temp_dir().join(format!("bitchord-mixed-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let (tx, rx) = channel();
        let find: Find = Arc::new(|s, _| Ok(Stream { url: s.id.clone(), ..Default::default() }.into()));
        let listen: Listen = Arc::new(|s| Ok(Stream { url: s.id.clone(), ..Default::default() }));
        let e = Engine::with(find, Some((dir.clone(), listen)), move |e| { let _ = tx.send(e); }, Box::new(|_| Ok(Sink::nowhere(48000))));
        e.set(Setup { automix: true, ..Default::default() });
        e.start(a, 0.0, false);
        e.next(Some(b));
        let t = Instant::now();
        while e.now().known != (Known::Analysed, Known::Analysed) || e.now().window.is_none() { assert!(t.elapsed().as_secs() < 50, "{:?}", e.now()); std::thread::sleep(Duration::from_millis(20)) }
        let m = e.now().mix.unwrap();
        assert!(m.plan.beats >= 8 && m.plan.rate > 1.0 && m.plan.style != mix::Style::EqualPower, "{:?}", m.plan);
        assert_eq!(e.now().window, Some(((m.plan.from / 60.0) as f32, (m.plan.to / 60.0) as f32)));
        assert!(e.now().mix.is_some_and(|n| Arc::ptr_eq(&m, &n)));
        let at = m.plan.from + m.plan.fade * hand_over_at(&m.plan) - 1.5;
        e.seek(m.plan.from - 1.0);
        e.play(true);
        until("the mix", || e.now().smart);
        let n = e.now();
        assert!((n.at() - m.plan.from).abs() < 0.4 && n.key.as_deref() == Some("m1") && (n.beat.unwrap().0 - 60.0 / 122.0).abs() < 0.01, "{n:?}");
        e.stop();
        // The new one is taken for the one playing part of the way, at the beat it is heard at.
        assert!(at > m.plan.from);
        drop(rx);
        std::fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn what_a_mix_sounds_like() {
        // Two songs with the same beat, put together at their beats, have their drums together.
        let mut r = Deck::new(item("t", &wav("t1", 440.0, 8.0, 44100)), &(Arc::new(|s: &Song, _: &Ask| Ok(Stream { url: s.id.clone(), ..Default::default() }.into())) as Find), 2.0, 48000, &Setup::default());
        until("open", || r.can_start());
        r.hurry(1.05);
        let (mut out, mut frames) = (vec![], 0);
        let mut get = |r: &mut Deck, n: usize| { let mut all = 0; while all < n { match r.take(1024, &Setup::default(), &mut out) { Got::Some => all += out.len() / 2, Got::Wait => std::thread::sleep(Duration::from_millis(2)), _ => return false } } frames += all; true };
        assert!(get(&mut r, 48000));
        assert!((r.pos - 3.07).abs() < 0.03, "{}", r.pos);
        r.settle(0.1);
        // Its speed goes back in seven steps, and nothing is lost on the way.
        assert!(get(&mut r, 48000));
        assert!(r.tempo.is_none() && r.speed() == 1.0, "{}", r.speed());
        while get(&mut r, 1024) {}
        assert!((r.pos - 8.0).abs() < 0.06, "{}", r.pos);
        assert!((frames as f64 / 48000.0 - 5.93).abs() < 0.08, "{}", frames as f64 / 48000.0);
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
