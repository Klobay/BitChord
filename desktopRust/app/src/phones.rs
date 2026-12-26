//! The phone and this computer as one: what plays on either is shown on both, and the music can be sent from one to the other.
//! Whichever plays says what and where it is; the other shows that, and asks for what is wanted.
use crate::cfg;
use crate::icons::*;
use crate::parts::*;
use crate::player::{Before, Repeat};
use crate::settings::{self, boxed, footer, group, header, page_title, rule, Row, INSET, TEXT_AT};
use crate::state::*;
use crate::strings::*;
use bcore::connect::find::Nets;
use bcore::connect::link::Why;
use bcore::connect::said::{self, Addon, Control, Load, Said, State as Playing, Track};
use bcore::connect::{Connect, Device, Event, Pairing, Phone};
use bcore::model::*;
use bcore::queue::{entry, key, Queue};
use bcore::stream::is_video_id;
use kit::*;
use std::collections::HashMap;
use std::time::{Duration, Instant};

const PHONES: &str = "connect_phones";
/// How far what a phone was told may be from where the song is, and how long it goes without being told.
const DRIFT: f64 = 0.25;
const AGAIN: Duration = Duration::from_secs(15);
/// A phone that has just sent its music here says for a moment that it still plays.
const YIELDS: Duration = Duration::from_secs(2);
/// For this long after something was asked of the phone, what it says may be from before.
const HEEDS: Duration = Duration::from_millis(900);

/// A phone that plays, shown and steered from here.
pub struct Far {
    pub id: String,
    /// Someone chose it, so that what is played from here plays there. Otherwise it is only shown.
    chosen: bool,
    pub state: Playing,
    since: Instant,
    /// Counts the times the song went on from somewhere else than where it was.
    pub jumps: u64,
    asked: Option<Instant>,
    /// What it said meanwhile, to be believed if it says nothing else.
    late: Option<(Playing, Instant)>,
    asked_volume: Option<Instant>,
    before: Before,
    volume: f32,
    repeat: Repeat,
}
impl Far {
    fn now(s: &Playing, since: Instant) -> f64 {
        let at = s.position_ms as f64 / 1000.0;
        let at = if s.playing && !s.buffering { at + since.elapsed().as_secs_f64() * s.rate as f64 } else { at };
        if s.duration_ms > 0 { at.min(s.duration_ms as f64 / 1000.0) } else { at }
    }
    pub fn at(&self) -> f64 { Far::now(&self.state, self.since) }
    pub fn length(&self) -> Option<f64> { (self.state.duration_ms > 0).then_some(self.state.duration_ms as f64 / 1000.0) }
    /// The phone's word, unless it is from before what was just asked of it.
    fn hear(&mut self, s: Playing) {
        let song = |s: &Playing| s.track.as_ref().map(|t| t.id.clone());
        let apart = (Far::now(&s, Instant::now()) - self.at()).abs() > 1.5;
        let same = song(&s) == song(&self.state);
        if self.asked.is_some_and(|a| a.elapsed() < HEEDS) && (!same || apart || s.playing != self.state.playing) { self.late = Some((s, Instant::now())); return }
        self.late = None;
        if apart || !same { self.jumps += 1 }
        self.asked = None;
        (self.state, self.since) = (s, Instant::now());
    }
    /// As it will be, once the phone has done what it was asked.
    fn expect(&mut self, f: impl FnOnce(&mut Playing)) {
        self.state.position_ms = (self.at() * 1000.0) as i64;
        self.since = Instant::now();
        f(&mut self.state);
        self.asked = Some(Instant::now());
        self.jumps += 1;
    }
}
/// What a phone last said of itself.
struct Heard { since: Instant, state: Option<(Playing, Instant)>, queue: Queue, addons: Vec<Addon> }
#[derive(Default)]
pub struct Phones {
    link: Option<Connect>,
    pub all: Vec<Device>,
    heard: HashMap<String, Heard>,
    /// The phone that sent its music here, since when, and whether it has gone quiet since.
    serving: Option<(String, Instant, bool)>,
    told: Option<(Playing, Instant)>,
    /// What of the queue the phones know, and by what each song in it goes here.
    window: (Vec<String>, i32),
    known: (usize, usize, Option<String>),
    ticking: bool,
    name: String,
    /// Where an addon of a phone's is being asked what it is.
    adding: Option<String>,
}
fn nets() -> Nets { let (own, gates) = host::nets::all(); Nets { own, gates } }
fn named() -> String { cfg::get("connect_name").map(|n| n.trim().chars().take(60).collect::<String>()).filter(|n| !n.is_empty()).unwrap_or_else(host::nets::name) }

pub fn to_song(t: &Track) -> Song {
    let s = t.duration_ms.map(|m| m / 1000).filter(|s| *s > 0);
    let long = |s: i64| if s < 3600 { format!("{}:{:02}", s / 60, s % 60) } else { format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60) };
    Song {
        id: t.id.clone(), title: t.title.clone(), artist: t.artist.clone(), artist_id: t.artist_id.clone(), album: t.album.clone(), album_id: t.album_id.clone(),
        thumb: t.thumbnail.clone(), duration: s.map(long), explicit: t.explicit, is_video: t.video, video_origin: t.video, ..Song::default()
    }
}
pub fn to_track(s: &Song) -> Track {
    Track {
        id: s.id.clone(), title: s.title.clone(), artist: s.artist.clone(), artist_id: s.artist_id.clone(), album: s.album.clone(), album_id: s.album_id.clone(),
        duration_ms: Some(s.ms()).filter(|m| *m > 0), thumbnail: s.thumb.clone(), explicit: s.explicit, video: s.is_video,
    }
}
/// The songs around one that a phone can play as well, and which of them that one is.
fn window(songs: &[Song], index: usize) -> (Vec<&Song>, Option<usize>) {
    let from = index.saturating_sub(said::BEHIND);
    let to = (index + said::AHEAD + 1).min(songs.len());
    let mut at = None;
    let mut out = vec![];
    for (i, s) in songs.iter().enumerate().take(to).skip(from) { if is_video_id(&s.id) { if i == index { at = Some(out.len()) } out.push(s) } }
    (out, at)
}
fn queue_of(tracks: &[Track], index: i32, from: &str, was: &Queue) -> Option<Queue> {
    let mut at = None;
    let mut songs: Vec<Song> = vec![];
    for (i, t) in tracks.iter().enumerate() { if is_video_id(&t.id) {
        if i as i32 == index { at = Some(songs.len()) }
        // A song that was in the same place keeps its name, so nothing moves on the screen.
        let entry_id = was.songs.get(songs.len()).filter(|s| s.id == t.id).and_then(|s| s.entry_id.clone());
        songs.push(entry(Song { source: Some(from.into()), source_type: Some(SourceType::Queue), entry_id, ..to_song(t) }, Tier::Context));
    } }
    Some(Queue { songs, index: at? })
}
fn repeat_named(r: &str) -> Repeat { match r { "all" => Repeat::All, "one" => Repeat::One, _ => Repeat::Off } }
fn repeat_name(r: Repeat) -> String { match r { Repeat::All => "all", Repeat::One => "one", Repeat::Off => "off" }.into() }

impl State {
    pub fn start_phones(&mut self) {
        if cfg::text("connect_id", "").is_empty() { cfg::set("connect_id", &bcore::text::random_name(32, "0123456789abcdef")) }
        self.phones.name = named();
        let own = said::Hello {
            v: said::VERSION, id: cfg::text("connect_id", ""), name: self.phones.name.clone(), platform: if cfg!(windows) { "windows" } else { "linux" }.into(),
            form: if host::nets::laptop() { "laptop" } else { "desktop" }.into(), app: env!("BITCHORD_VERSION").into(), ..Default::default()
        };
        let t = self.tasks.clone();
        self.phones.link = Some(Connect::new(own, cfg::json::<Vec<Phone>>(PHONES).unwrap_or_default(), cfg::CONNECT.on(), nets, move |e| t.send(move |st| st.phone_event(e))));
        self.phones_changed();
    }
    fn say(&self, id: &str, s: Said) -> bool { self.phones.link.as_ref().is_some_and(|l| l.say(id, s)) }
    pub fn phone(&self, id: &str) -> Option<&Device> { self.phones.all.iter().find(|d| d.id == id) }
    fn phone_name(&self, id: &str) -> String { self.phone(id).map_or_else(|| "Phone".into(), |d| d.name.clone()) }
    /// The phone that plays what is shown here, by its name.
    pub fn far_name(&self) -> Option<String> { self.player.far.as_ref().map(|f| self.phone_name(&f.id)) }
    /// Whether a phone sent its music here.
    pub fn serves(&self) -> bool { self.phones.serving.is_some() }

    // ---- What comes ----

    fn phone_event(&mut self, e: Event) {
        match e {
            Event::Keep(all) => if all.is_empty() { cfg::remove(PHONES) } else { cfg::set_json(PHONES, &all) },
            Event::Changed => self.phones_changed(),
            Event::Said(from, s) => self.phone_said(from, s),
        }
    }
    fn phones_changed(&mut self) {
        let Some(l) = &self.phones.link else { return };
        self.phones.all = l.devices();
        let there: Vec<String> = self.phones.all.iter().filter(|d| d.connected).map(|d| d.id.clone()).collect();
        let p = &mut self.phones;
        p.heard.retain(|id, _| there.contains(id));
        for id in &there { if !p.heard.contains_key(id) {
            p.heard.insert(id.clone(), Heard { since: Instant::now(), state: None, queue: Queue::default(), addons: vec![] });
            // Whoever comes is told everything.
            (p.told, p.window) = (None, Default::default());
        } }
        if p.serving.as_ref().is_some_and(|s| !there.contains(&s.0)) { p.serving = None }
        // It went away with the music, which stays where it was.
        if self.player.far.as_ref().is_some_and(|f| !there.contains(&f.id)) {
            let chosen = self.player.far.as_ref().is_some_and(|f| f.chosen);
            self.come_home(if chosen { Home::With(false) } else { Home::Before });
        }
        if !there.is_empty() && !self.phones.ticking { self.phones.ticking = true; self.phones_tick() }
        self.tell_phones(false, true);
    }
    /// Now and then it is looked whether the phones still know where the song is.
    fn phones_tick(&mut self) {
        if self.phones.heard.is_empty() { self.phones.ticking = false; return }
        if let Some(f) = self.player.far.as_mut().filter(|f| f.asked.is_none_or(|a| a.elapsed() >= HEEDS)) { if let Some((s, since)) = f.late.take() {
            if f.state.track.as_ref().map(|t| &t.id) != s.track.as_ref().map(|t| &t.id) || (Far::now(&s, since) - f.at()).abs() > 1.5 { f.jumps += 1 }
            (f.state, f.since, f.asked) = (s, since, None);
            self.mirror();
        } }
        self.tell_phones(false, true);
        self.later(1000, |st| st.phones_tick());
    }
    fn phone_said(&mut self, from: String, s: Said) {
        if !self.phones.heard.contains_key(&from) { return }
        match s {
            Said::State(s) => self.phone_plays(from, s),
            Said::Queue { tracks, index } => {
                let name = self.phone_name(&from);
                let Some(h) = self.phones.heard.get_mut(&from) else { return };
                if let Some(q) = queue_of(&tracks, index, &trf(s::D_CONNECT_FROM, &[&name]), &h.queue) { h.queue = q }
                if self.player.far.as_ref().is_some_and(|f| f.id == from) { self.mirror() }
                else if self.phones.serving.as_ref().is_some_and(|s| s.0 == from) { self.phone_reorders(&from) }
            }
            Said::Load(l) => self.phone_sends(from, l),
            Said::Control(c) => self.phone_asks(c),
            Said::Release { .. } => if self.phones.serving.as_ref().is_some_and(|s| s.0 == from) { self.phones.serving = None; self.ask_playing(false) },
            Said::AddonsRequest => {
                let addons = crate::sources::all().into_iter().filter(|c| c.kind.mine() && c.complete())
                    .map(|c| Addon { url: c.base_url.clone(), name: c.name(), kind: if c.kind == bcore::sources::Kind::Addon { "addon" } else { "module" }.into() }).collect();
                self.say(&from, Said::Addons { addons });
            }
            Said::Addons { addons } => if let Some(h) = self.phones.heard.get_mut(&from) { h.addons = addons },
            // The phone has already told YouTube.
            Said::Favorite { id, liked } => if is_video_id(&id) { self.liked_elsewhere(&id, liked) },
            Said::Error { code, .. } => if code == "unplayable" && self.player.far.as_ref().is_some_and(|f| f.id == from) {
                let name = self.phone_name(&from);
                self.come_home(Home::Before);
                self.notify(trf(s::CONNECT_TRACK_NOT_PORTABLE, &[&name]));
            },
            _ => {}
        }
    }
    fn phone_plays(&mut self, from: String, s: Playing) {
        let now = Instant::now();
        let Some(h) = self.phones.heard.get_mut(&from) else { return };
        let plays = s.active && s.playing;
        let was = h.state.replace((s.clone(), now)).map(|w| w.0);
        // It has only now begun, or it already did before this computer came.
        let begins = was.as_ref().map_or(h.since.elapsed() > YIELDS, |w| !(w.active && w.playing));
        if was.as_ref().and_then(|w| w.track.as_ref()).map(|t| &t.id) != s.track.as_ref().map(|t| &t.id) && plays { self.heard_something(6000) }
        if let Some((id, since, quiet)) = &mut self.phones.serving { if *id == from {
            *quiet |= !plays;
            if !plays || (!*quiet && since.elapsed() < YIELDS) { return }
            // The phone plays for itself again.
            self.phones.serving = None;
            self.ask_playing(false);
        } }
        if self.player.far.as_ref().is_some_and(|f| f.id == from) {
            let far = self.player.far.as_ref().unwrap();
            if !s.active && !far.chosen { return self.come_home(Home::Before) }
            self.player.far.as_mut().unwrap().hear(s);
            return self.mirror();
        }
        if !plays || self.player.far.as_ref().is_some_and(|f| f.chosen) || self.party.inside() { return }
        // One is listened to at a time, and the one that began last is meant.
        if begins && self.player.playing && self.player.far.is_none() { self.ask_playing(false) }
        if cfg::CONNECT_FOLLOW.on() && !self.player.playing { self.go_far(&from, false, false) }
    }
    /// A phone gives its music to this computer.
    fn phone_sends(&mut self, from: String, l: Load) {
        let name = self.phone_name(&from);
        let q = queue_of(&l.tracks, l.index, &trf(s::D_CONNECT_FROM, &[&name]), &Queue::default());
        let Some(q) = q.filter(|_| !self.party.inside()) else { self.say(&from, Said::Error { code: "unplayable".into(), message: None }); return };
        self.come_home(Home::Empty);
        let again = self.phones.serving.as_ref().is_some_and(|s| s.0 == from);
        self.phones.serving = Some((from, Instant::now(), false));
        if !l.repeat.is_empty() { self.set_repeat(repeat_named(&l.repeat)) }
        self.player.follows(Queue::default());
        self.take_up(q, l.position_ms.max(0) as f64 / 1000.0, l.playing);
        self.player.keep();
        if let Some(s) = self.player.song().cloned() { self.player.remember(&s) }
        if !again { self.notify(trf(s::CONNECT_NOW_PLAYING_HERE, &[&name])) }
        self.tell_phones(true, true);
    }
    fn phone_asks(&mut self, c: Control) {
        if c.action == "autoplay" {
            if let Some(on) = c.autoplay.filter(|on| *on != cfg::AUTOPLAY.on()) { if self.player.far.is_some() { cfg::AUTOPLAY.set(on) } else { self.set_autoplay(on) } }
            return;
        }
        // Nothing plays here that could be asked something of.
        if self.player.heard().is_none() || self.blocked() { return }
        match c.action.as_str() {
            "play" => self.ask_playing(true),
            "pause" | "stop" => self.ask_playing(false),
            "seek" => if let Some(to) = c.position_ms { self.seek(to as f64 / 1000.0) },
            "next" => self.next(),
            "previous" => self.previous(),
            "jump" => {
                let songs = &self.player.queue.songs;
                let is = |i: &usize| songs.get(*i).is_some_and(|s| Some(&s.id) == c.id.as_ref());
                let meant = c.index.and_then(|i| self.phones.window.0.get(usize::try_from(i).ok()?)).and_then(|k| songs.iter().position(|s| key(s) == *k)).filter(is);
                if let Some(at) = meant.or_else(|| (0..songs.len()).find(|i| is(i))) { self.jump(at) }
            }
            "volume" => if let Some(v) = c.volume.filter(|v| v.is_finite()) { self.set_volume(v) },
            "repeat" => if let Some(r) = &c.repeat { self.set_repeat(repeat_named(r)) },
            // Only whether it is: the order comes as the phone's queue.
            "shuffle" => if let Some(on) = c.shuffle { cfg::SHUFFLE.set(on) },
            _ => {}
        }
        self.later(80, |st| st.tell_phones(true, true));
    }
    /// The phone whose music plays here has put what follows in another order.
    fn phone_reorders(&mut self, from: &str) {
        let Some(theirs) = self.phones.heard.get(from).map(|h| h.queue.clone()) else { return };
        let ours = &self.player.queue;
        if self.player.locked || ours.current().map(|s| &s.id) != theirs.current().map(|s| &s.id) || ours.current().is_none() { return }
        if ours.upcoming().iter().filter(|s| is_video_id(&s.id)).map(|s| &s.id).eq(theirs.upcoming().iter().map(|s| &s.id)) { return }
        let mut have: Vec<Song> = ours.upcoming().to_vec();
        let songs = ours.songs[..=ours.index].iter().cloned().chain(theirs.upcoming().iter().map(|t| match have.iter().position(|s| s.id == t.id) { Some(i) => have.remove(i), None => t.clone() })).collect();
        self.player.follows(Queue { songs, index: ours.index });
        self.queue_changed();
    }

    // ---- What goes ----

    /// Tells the phones what plays here, when it is something else than they think.
    pub fn follow_phones(&mut self) { if !self.phones.heard.is_empty() { self.tell_phones(false, false) } }
    fn tell_phones(&mut self, all: bool, whole: bool) {
        if self.phones.heard.is_empty() { return }
        let p = &self.player;
        let song = p.heard();
        let at = p.at();
        let now = Playing {
            active: song.is_some(), playing: song.is_some() && p.playing, buffering: song.is_some() && p.loading, ended: false, track: None, position_ms: if song.is_some() { (at * 1000.0) as i64 } else { 0 },
            duration_ms: if song.is_some() { (p.length() * 1000.0) as i64 } else { 0 }, volume: p.far.as_ref().map_or(p.volume, |f| f.volume), repeat: repeat_name(p.far.as_ref().map_or(p.repeat, |f| f.repeat)),
            shuffle: cfg::SHUFFLE.on(), rate: if p.far.is_none() && p.sound.speed() > 0.0 { p.sound.speed() as f32 } else { 1.0 },
        };
        let portable = song.filter(|s| is_video_id(&s.id));
        let same = self.phones.told.as_ref().is_some_and(|(t, when)| {
            t.track.as_ref().map(|t| t.id.as_str()) == portable.map(|s| s.id.as_str())
                && (t.active, t.playing, t.buffering, t.volume, &t.repeat, t.shuffle, t.rate) == (now.active, now.playing, now.buffering, now.volume, &now.repeat, now.shuffle, now.rate)
                && (t.duration_ms - now.duration_ms).abs() < 1000 && (Far::now(t, *when) - now.position_ms as f64 / 1000.0).abs() <= DRIFT && when.elapsed() < AGAIN
        });
        if all || !same {
            let now = Playing { track: portable.map(|s| Track { duration_ms: Some(now.duration_ms).filter(|d| *d > 0), ..to_track(s) }), ..now };
            self.say_all(&Said::State(now.clone()));
            self.phones.told = Some((now, Instant::now()));
        }
        let q = &self.player.queue;
        let known = (q.songs.len(), q.index, q.current().map(key));
        if portable.is_none() { self.phones.window = Default::default(); return }
        if !(all || whole || known != self.phones.known) { return }
        self.phones.known = known;
        let (songs, Some(index)) = window(&q.songs, q.index) else { return };
        let keys: Vec<String> = songs.iter().map(|s| key(s)).collect();
        if (&keys, index as i32) == (&self.phones.window.0, self.phones.window.1) { return }
        let tracks = songs.into_iter().map(to_track).collect();
        self.phones.window = (keys, index as i32);
        self.say_all(&Said::Queue { tracks, index: index as i32 });
    }
    fn say_all(&self, s: &Said) { if let Some(l) = &self.phones.link { l.say_all(s) } }
    pub fn share_like(&self, id: &str, liked: bool) { if is_video_id(id) && !self.phones.heard.is_empty() { self.say_all(&Said::Favorite { id: id.into(), liked }) } }
    pub fn share_autoplay(&self, on: bool) { if !self.phones.heard.is_empty() { self.say_all(&Said::Control(Control { autoplay: Some(on), ..Control::new("autoplay") })) } }

    // ---- The phone plays, and this computer steers it ----

    /// Sends the music to a phone, or only goes along with what plays there.
    pub fn play_on(&mut self, id: &str) {
        if self.blocked() || self.player.far.as_ref().is_some_and(|f| f.id == id && f.chosen) { return }
        if self.party.inside() { return self.notify(tr(s::LISTEN_TOGETHER_HOST_ONLY_NOTICE)) }
        if let Some(f) = self.player.far.as_mut().filter(|f| f.id == id) { f.chosen = true; return }
        let name = self.phone_name(id);
        let sent = self.player.song().is_some();
        if sent {
            let Some(l) = self.load_for(&self.player.queue.songs, self.player.queue.index, self.player.at(), self.player.playing) else { return self.notify(trf(s::CONNECT_TRACK_NOT_PORTABLE, &[&name])) };
            if !self.say(id, Said::Load(l)) { return }
        }
        // Another phone had it until now.
        if let Some(other) = self.player.far.as_ref().map(|f| f.id.clone()) { self.quiet(&other) }
        self.phones.serving = None;
        self.go_far(id, true, sent);
    }
    fn load_for(&self, songs: &[Song], index: usize, at: f64, playing: bool) -> Option<Load> {
        let (songs, at_) = window(songs, index);
        Some(Load { tracks: songs.into_iter().map(to_track).collect(), index: at_? as i32, position_ms: (at * 1000.0) as i64, playing, repeat: repeat_name(self.player.repeat), shuffle: false })
    }
    /// What played on a phone, wherever it came from, stops there.
    fn quiet(&self, id: &str) {
        // Only a phone that was given the music from here takes it that it is gone again.
        self.say(id, Said::Release { stop: true });
        self.say(id, Said::Control(Control::new("pause")));
    }
    /// Whatever a phone shows here makes way for something else.
    pub fn leave_phone(&mut self) { self.come_home(Home::Before) }
    fn go_far(&mut self, id: &str, chosen: bool, sent: bool) {
        let (at, long, plays) = (self.player.at(), self.player.length(), self.player.playing);
        let shown = self.player.queue.clone();
        let (volume, repeat) = (self.player.volume, self.player.repeat);
        let (before, volume, repeat) = match self.player.far.take() { Some(f) => (f.before, f.volume, f.repeat), None => (self.player.before(), volume, repeat) };
        self.set_playing(false);
        self.player.forget_suggestions();
        // What was sent there is what it will play, until it says so itself.
        let heard = self.phones.heard.get(id).and_then(|h| h.state.clone()).filter(|_| !sent);
        let (state, since) = heard.unwrap_or_else(|| (Playing {
            active: true, playing: sent && plays, buffering: false, ended: false, track: self.player.song().map(to_track), position_ms: (at * 1000.0) as i64, duration_ms: (long * 1000.0) as i64,
            volume: 1.0, repeat: repeat_name(repeat), shuffle: false, rate: 1.0,
        }, Instant::now()));
        if let Some(h) = self.phones.heard.get_mut(id) { if h.queue.current().map(|s| &s.id) != state.track.as_ref().map(|t| &t.id) { h.queue = shown } }
        let p = &mut self.player;
        p.far = Some(Far { id: id.into(), chosen, state, since, jumps: 1, asked: sent.then(Instant::now), late: None, asked_volume: None, before, volume, repeat });
        p.look();
        self.mirror();
        self.tell_phones(true, false);
    }
    /// Shows what the phone plays as what plays.
    fn mirror(&mut self) {
        let Some(f) = &self.player.far else { return };
        let Some(h) = self.phones.heard.get(&f.id) else { return };
        let track = f.state.track.as_ref();
        let q = match track {
            None => h.queue.clone(),
            Some(t) if h.queue.current().is_some_and(|s| s.id == t.id) => h.queue.clone(),
            // The song is told of a moment before the queue.
            Some(t) => match h.queue.songs.iter().position(|s| s.id == t.id) {
                Some(index) => Queue { index, ..h.queue.clone() },
                None => Queue { songs: vec![entry(Song { entry_id: Some(format!("far:{}", t.id)), ..to_song(t) }, Tier::Context)], index: 0 },
            },
        };
        let (volume, repeat) = (f.state.volume.clamp(0.0, 1.0), repeat_named(&f.state.repeat));
        let held = f.asked_volume.is_some_and(|a| a.elapsed() < HEEDS);
        let p = &mut self.player;
        if p.queue != q || p.song().map(|s| &s.id) != q.current().map(|s| &s.id) { p.mirror(q) }
        if !held { p.volume = volume }
        p.repeat = repeat;
        p.look();
    }
    /// The phone is no longer what is shown.
    fn come_home(&mut self, how: Home) {
        let Some(f) = self.player.far.take() else { return };
        let (q, at) = (self.phones.heard.get(&f.id).map(|h| h.queue.clone()).filter(|q| q.current().is_some()).unwrap_or_else(|| self.player.queue.clone()), f.at());
        (self.player.volume, self.player.repeat) = (f.volume, f.repeat);
        self.player.sound = Default::default();
        match how {
            Home::Empty => { self.player.mirror(Queue::default()); self.player.playing = false; self.player.loading = false }
            Home::With(play) if q.current().is_some() => {
                self.player.follows(Queue::default());
                self.take_up(q, at, play);
                self.player.keep();
            }
            _ => self.go_back_to(f.before),
        }
        self.phones.told = None;
    }
    /// The music comes from the phone to this computer.
    pub fn play_here(&mut self) {
        let Some(f) = &self.player.far else { return };
        let (id, plays) = (f.id.clone(), f.state.playing);
        self.quiet(&id);
        self.come_home(Home::With(plays));
    }
    /// Whether these are to play here. If a phone was chosen to play, it is sent them instead; if one is only shown, it makes way.
    pub fn here_or_there(&mut self, songs: &[Song], index: usize) -> bool {
        let Some(f) = &self.player.far else { self.phones.serving = None; return true };
        let (id, chosen) = (f.id.clone(), f.chosen);
        if !chosen {
            self.say(&id, Said::Control(Control::new("pause")));
            self.come_home(Home::Before);
            return true;
        }
        let songs: Vec<Song> = songs.to_vec();
        let name = self.phone_name(&id);
        let Some(l) = self.load_for(&songs, index, 0.0, true) else { self.notify(trf(s::CONNECT_TRACK_NOT_PORTABLE, &[&name])); return false };
        let (track, q) = (l.tracks.get(l.index as usize).cloned(), queue_of(&l.tracks, l.index, &trf(s::D_CONNECT_FROM, &[&name]), &Queue::default()));
        self.say(&id, Said::Load(l));
        if let (Some(h), Some(q)) = (self.phones.heard.get_mut(&id), q) { h.queue = q }
        if let Some(f) = &mut self.player.far { f.expect(|s| { (s.playing, s.position_ms, s.duration_ms) = (true, 0, track.as_ref().and_then(|t| t.duration_ms).unwrap_or(0)); s.track = track }) }
        self.mirror();
        false
    }
    fn ask_far(&mut self, c: Control) { if let Some(f) = &self.player.far { let id = f.id.clone(); self.say(&id, Said::Control(c)); } }
    pub fn steer(&mut self, what: &str) { self.ask_far(Control::new(what)) }
    pub fn steer_playing(&mut self, on: bool) {
        self.steer(if on { "play" } else { "pause" });
        if let Some(f) = &mut self.player.far { f.expect(|s| s.playing = on) }
        self.player.look();
    }
    pub fn steer_seek(&mut self, to: f64) {
        let long = self.player.length();
        let to = if long > 0.0 { to.clamp(0.0, long) } else { to.max(0.0) };
        self.ask_far(Control { position_ms: Some((to * 1000.0) as i64), ..Control::new("seek") });
        if let Some(f) = &mut self.player.far { f.expect(|s| s.position_ms = (to * 1000.0) as i64) }
        self.player.look();
    }
    pub fn steer_to(&mut self, to: usize) {
        let Some(s) = self.player.queue.songs.get(to).cloned() else { return };
        self.ask_far(Control { id: Some(s.id.clone()), index: Some(to as i32), ..Control::new("jump") });
        if let Some(f) = &mut self.player.far { f.expect(|p| { (p.playing, p.position_ms, p.duration_ms) = (true, 0, s.ms()); p.track = Some(to_track(&s)) }) }
        self.mirror();
    }
    pub fn steer_repeat(&mut self, to: Repeat) {
        self.ask_far(Control { repeat: Some(repeat_name(to)), ..Control::new("repeat") });
        if let Some(f) = &mut self.player.far { f.state.repeat = repeat_name(to) }
        self.player.repeat = to;
    }
    /// The phone's queue is the phone's to shuffle, wherever it plays.
    pub fn steer_shuffle(&mut self, on: bool) {
        let c = Control { shuffle: Some(on), ..Control::new("shuffle") };
        if let Some(f) = &mut self.player.far { f.state.shuffle = on; return self.ask_far(c) }
        let Some((id, ..)) = self.phones.serving.clone() else { return };
        cfg::SHUFFLE.set(on);
        self.say(&id, Said::Control(c));
    }
    /// Said not more often than the phone can follow, and the last word always.
    pub fn steer_volume(&mut self) {
        let v = self.player.volume;
        let Some(f) = &mut self.player.far else { return };
        f.state.volume = v;
        let waits = f.asked_volume.is_some_and(|a| a.elapsed() < Duration::from_millis(90));
        if waits { return }
        f.asked_volume = Some(Instant::now());
        self.ask_far(Control { volume: Some(v), ..Control::new("volume") });
        self.later(100, move |st| if st.player.volume != v { if let Some(f) = &mut st.player.far { f.asked_volume = Some(Instant::now()) } st.ask_far(Control { volume: Some(st.player.volume), ..Control::new("volume") }) });
    }
    /// Says so when what follows is the phone's business.
    pub fn not_there(&mut self) -> bool {
        let Some(n) = self.far_name() else { return false };
        self.notify(trf(s::D_CONNECT_THERE, &[&n]));
        true
    }

    // ---- Pairing, and what the settings say ----

    /// Something looks at the list of phones, so it is to be filled.
    pub fn look_for_phones(&self, ui: &mut Ui) {
        if let Some(l) = &self.phones.link { if cfg::CONNECT.on() { l.wait_for_more(); ui.at_time(ui.now + 1.0) } }
    }
    pub fn follow_connect_settings(&mut self) {
        let Some(l) = self.phones.link.clone() else { return };
        if l.on() != cfg::CONNECT.on() { l.set_on(cfg::CONNECT.on()) }
        let name = named();
        if self.phones.name != name { l.rename(&name); self.phones.name = name }
        if !cfg::CONNECT_FOLLOW.on() && self.player.far.as_ref().is_some_and(|f| !f.chosen) { self.come_home(Home::Before) }
    }
    fn liked_elsewhere(&mut self, id: &str, liked: bool) { self.note_like(id, if liked { Like::Like } else { Like::None }) }
    fn add_from_phone(&mut self, a: Addon) {
        if self.phones.adding.is_some() { return }
        self.phones.adding = Some(a.url.clone());
        self.tasks.run(move || (crate::sources::added(&a.url), a), |st, (r, a)| {
            st.phones.adding = None;
            match r {
                Ok((c, name)) => { crate::sources::save(c); st.notify(trf(s::CONNECT_ADDON_ADDED, &[&name])) }
                Err(e) => { bcore::log!("connect: an addon: {e}"); st.notify(trf(s::CONNECT_ADDON_FAILED, &[&a.name])) }
            }
        });
    }
}
/// What is to play here once the phone isn't shown any more.
enum Home { Empty, Before, /** What it played, going on or not. */ With(bool) }

// ---- How it looks ----

/// What a phone is doing, in a few words.
fn doing(st: &State, d: &Device) -> String {
    if !d.paired { return tr(s::CONNECT_PAIR_ACCEPT).into() }
    if st.player.far.as_ref().is_some_and(|f| f.id == d.id) || st.phones.heard.get(&d.id).and_then(|h| h.state.as_ref()).is_some_and(|s| s.0.active && s.0.playing) {
        if let Some(t) = st.phones.heard.get(&d.id).and_then(|h| h.state.as_ref()).and_then(|s| s.0.track.as_ref()) { return trf(s::CONNECT_PEER_PLAYING, &[&t.title]) }
    }
    tr(if d.connected { s::CONNECT_PEER_CONNECTED } else { s::CONNECT_PEER_AWAY }).into()
}
/// The phones, under what the sound can go to. `row` draws a line: its mark, name, a few words, and whether it is what plays.
pub fn outputs(st: &mut State, ui: &mut Ui, mut row: impl FnMut(&mut Ui, &Click, bool, &'static Icon, &str, &str)) {
    if !cfg::CONNECT.on() { return }
    st.look_for_phones(ui);
    let far = st.player.far.as_ref().map(|f| f.id.clone());
    let mut did = None;
    crate::drawer::label(ui, s::D_PHONES);
    ui.col(m().fill_w(), Arr::Gap(6.0), START, |ui| {
        for d in st.phones.all.clone() { ui.key(&d.id, |ui| {
            let now = far.as_ref() == Some(&d.id);
            let c = ui.click_if(!d.paired || d.connected);
            row(ui, &c, now, &SF_PHONE, &d.name, &doing(st, &d));
            if c.clicked { did = Some(d.clone()) }
        }) }
        if st.phones.all.is_empty() { ui.key("none", |ui| {
            let c = ui.click();
            row(ui, &c, false, &SF_PHONE, tr(s::D_CONNECT_LOOKING), tr(s::D_CONNECT_HOW));
        }) }
    });
    match did { Some(d) if d.paired => st.play_on(&d.id), Some(d) => if let Some(l) = &st.phones.link { l.pair(&d.id) }, None => {} }
}
/// The code both show, until the phone has answered.
pub fn pairing(st: &mut State, ui: &mut Ui) {
    use crate::asks::{alert, answer, head, Tone};
    let Some(l) = st.phones.link.clone() else { return };
    let Some((_, name, how)) = l.pairing() else { return };
    let mut shut = false;
    let going = matches!(how, Pairing::Calling | Pairing::Code(_));
    let back = alert(ui, None, |ui| {
        let t = ui.theme;
        match &how {
            Pairing::Calling => head(ui, &trf(s::CONNECT_PAIR_TITLE, &[&name]), &trf(s::D_CONNECT_CALLING, &[&name]), None, |ui| { ui.gap_h(18.0); spinner(ui, m().size(26.0), 2.5, t.primary) }),
            Pairing::Code(code) => head(ui, &trf(s::CONNECT_PAIR_TITLE, &[&name]), &trf(s::D_CONNECT_CODE, &[&name]), None, |ui| {
                ui.gap_h(16.0);
                let (a, b) = code.split_at(code.len() / 2);
                ui.text(m(), format!("{a} {b}"), t.t.display_small.w(700).ls(3.0).c(t.on_surface));
            }),
            Pairing::Done => head(ui, &trf(s::D_CONNECT_PAIRED, &[&name]), tr(s::D_CONNECT_SUBTITLE), None, |ui| { ui.gap_h(14.0); ui.icon_sized(&MD_CHECK, 32.0, t.primary) }),
            Pairing::Declined => head(ui, &trf(s::D_CONNECT_DECLINED, &[&name]), &trf(s::D_CONNECT_CODE, &[&name]), None, |_| {}),
            Pairing::Failed(w) => head(ui, &trf(s::D_CONNECT_FAILED, &[&name]), tr(if matches!(w, Why::Version(_)) { s::D_CONNECT_VERSION } else { s::D_CONNECT_HOW }), None, |_| {}),
        }
        shut = answer(ui, tr(if going { s::CANCEL } else { s::DONE }), Tone::Strong, true);
    });
    if shut || back && !going { l.stop_pairing(); ui.animate() }
}
impl State {
    /// One step back from pairing. False when there is none.
    pub fn pairing_back(&mut self) -> bool {
        let Some(l) = self.phones.link.clone().filter(|l| l.pairing().is_some()) else { return false };
        l.stop_pairing();
        true
    }
}
/// What stands in Settings for it.
pub fn summary(st: &State) -> String {
    let there: Vec<&str> = st.phones.all.iter().filter(|d| d.connected).map(|d| d.name.as_str()).collect();
    let paired = st.phones.all.iter().filter(|d| d.paired).count();
    if !cfg::CONNECT.on() { tr(s::CONNECT_OFF).into() } else if !there.is_empty() { trf(s::CONNECT_CONNECTED_TO, &[&there.join(", ")]) }
    else if paired > 0 { trf(s::CONNECT_PAIRED_COUNT, &[&paired]) } else { tr(s::D_CONNECT_SUBTITLE).into() }
}
pub fn page(st: &mut State, ui: &mut Ui, list: &Var<ListState>) {
    st.look_for_phones(ui);
    let (top, bottom) = st.edges();
    let on = cfg::CONNECT.on();
    let (mut forget, mut pair, mut add) = (None, None, None);
    ui.list(m().fill(), list, col().pad(top, bottom), |ui, l| {
        l.item(ui, "title", |ui| page_title(ui, tr(s::D_CONNECT)));
        l.item(ui, "how", |ui| {
            let mut rows = vec![(true, Row::new(&SF_WIFI, tr(s::D_CONNECT_VISIBLE)).about(tr(s::D_CONNECT_VISIBLE_SUBTITLE)).flag(&cfg::CONNECT))];
            if on {
                rows.push((true, Row::new(&SF_PHONE, tr(s::D_CONNECT_FOLLOW)).about(tr(s::D_CONNECT_FOLLOW_SUBTITLE)).flag(&cfg::CONNECT_FOLLOW)));
                rows.push((true, Row::new(&MD_COMPUTER, tr(s::CONNECT_THIS_PHONE)).value(st.phones.name.clone()).go(|st, _| st.ask(crate::asks::Ask::ConnectName))));
            }
            group(st, ui, rows, None, 0.0, None);
        });
        if !on { return }
        let (mine, others): (Vec<Device>, Vec<Device>) = st.phones.all.iter().cloned().partition(|d| d.paired);
        l.item(ui, "mine", |ui| { ui.col(m().fill_w(), Arr::Start, START, |ui| {
            header(ui, Some(tr(s::D_YOUR_PHONES)), 0.0);
            boxed(ui, |ui| {
                if mine.is_empty() { settings::line(ui, Row::new(&SF_PHONE, tr(s::D_NO_PHONES)).about(tr(s::D_CONNECT_HOW))); }
                for (i, d) in mine.iter().enumerate() { ui.key(&d.id, |ui| {
                    if i > 0 { rule(ui, TEXT_AT) }
                    if phone_line(ui, d, &doing(st, d), tr(s::CONNECT_FORGET), false) { forget = Some(d.id.clone()) }
                    let theirs = st.phones.heard.get(&d.id).map(|h| h.addons.clone()).unwrap_or_default();
                    if !theirs.is_empty() { addons(st, ui, d, &theirs, &mut add) }
                }) }
            });
        }); });
        l.item(ui, "others", |ui| { ui.col(m().fill_w(), Arr::Start, START, |ui| {
            header(ui, Some(tr(s::D_CONNECT_FOUND)), 0.0);
            boxed(ui, |ui| {
                if others.is_empty() {
                    let t = ui.theme;
                    ui.row(m().fill_w().min_h(52.0).pad2(INSET, 12.0), Arr::Start, MID, |ui| {
                        spinner(ui, m().size(settings::ICON), 2.0, t.on_surface_variant);
                        ui.gap_w(settings::GAP);
                        ui.text(m().weight(1.0), tr(s::D_CONNECT_LOOKING), t.t.body_large.c(t.on_surface_variant));
                    });
                }
                for (i, d) in others.iter().enumerate() { ui.key(&d.id, |ui| {
                    if i > 0 { rule(ui, TEXT_AT) }
                    if phone_line(ui, d, "BitChord", tr(s::CONNECT_PAIR_ACCEPT), true) { pair = Some(d.id.clone()) }
                }) }
            });
            footer(ui, tr(s::D_CONNECT_FOOTER));
            ui.gap_h(32.0);
        }); });
    });
    let Some(l) = st.phones.link.clone() else { return };
    if let Some(id) = forget { l.forget(&id) }
    if let Some(id) = pair { l.pair(&id) }
    if let Some(a) = add { st.add_from_phone(a) }
}
fn phone_line(ui: &mut Ui, d: &Device, about: &str, does: &str, strong: bool) -> bool {
    let t = ui.theme;
    let mut hit = false;
    ui.row(m().fill_w().min_h(52.0).pad4(INSET, 10.0, 6.0, 10.0), Arr::Start, MID, |ui| {
        ui.icon_sized(&SF_PHONE, settings::ICON, t.on_background);
        ui.gap_w(settings::GAP);
        ui.col(m().weight(1.0), Arr::Start, START, |ui| {
            ui.text(m(), d.name.as_str(), t.t.body_large.one().c(t.on_background));
            ui.text(m(), about, t.t.body_medium.one().c(if d.connected { t.primary } else { t.on_surface_variant }));
        });
        ui.gap_w(8.0);
        hit = text_button(ui, m(), does, if strong { t.primary } else { t.on_surface_variant }, true);
    });
    hit
}
/// The phone's own sources of music, which can be had here as well.
fn addons(st: &State, ui: &mut Ui, d: &Device, theirs: &[Addon], add: &mut Option<Addon>) {
    let t = ui.theme;
    let mine = crate::sources::all();
    ui.text(m().pad4(TEXT_AT, 2.0, INSET, 0.0), trf(s::CONNECT_ADDONS_ON, &[&d.name]), t.t.label_small.c(t.on_surface_variant));
    for a in theirs { ui.key(&a.url, |ui| {
        ui.row(m().fill_w().min_h(44.0).pad4(TEXT_AT, 0.0, 6.0, 0.0), Arr::Start, MID, |ui| {
            ui.text(m().weight(1.0), a.name.as_str(), t.t.body_medium.one().c(t.on_background));
            if bcore::sources::duplicate(&mine, &a.url, "").is_some() { ui.text(m().pad2(12.0, 0.0), tr(s::CONNECT_ADDON_ADDED_SHORT), t.t.label_small.c(t.on_surface_variant)); }
            else if st.phones.adding.as_ref() == Some(&a.url) { ui.stack(m().pad2(16.0, 0.0), Al::C, |ui| spinner(ui, m().size(16.0), 2.0, t.primary)); }
            else if text_button(ui, m(), tr(s::CONNECT_ADDON_ADD), t.primary, st.phones.adding.is_none()) { *add = Some(a.clone()) }
        });
    }) }
    ui.gap_h(6.0);
}
/// What the bar says of where the music plays.
pub fn chip(st: &mut State, ui: &mut Ui, wide: bool) {
    let t = ui.theme;
    let Some(name) = st.far_name() else {
        if cfg::CONNECT.on() && icon_button(ui, m(), &MD_CAST, 38.0, 20.0, t.on_surface, true).clicked { st.open_output() }
        return;
    };
    let c = ui.click();
    ui.row(m().h(30.0).clip(CIRCLE).bg(t.primary.a(0.16)).tap(&c).pad2(if wide { 11.0 } else { 8.0 }, 0.0), Arr::Gap(6.0), MID, |ui| {
        ui.icon_sized(&SF_PHONE, 15.0, t.primary);
        if wide { ui.text(m().max_w(130.0), name.as_str(), t.t.label_large.w(600).one().c(t.primary)); }
    });
    if c.clicked { st.open_output() }
}
