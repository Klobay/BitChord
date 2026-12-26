//! What plays, and what comes after it.
use crate::cfg;
use crate::state::State;
use crate::strings::*;
use audio::dsp::{Curve, Tuning};
use audio::engine::{Engine, Event, Item, Now as Sound, Setup};
use audio::feed::{Ask, Better, Find, Found};
use bcore::model::*;
use bcore::party::WAITING;
use bcore::queue::{self, key, Queue};
use bcore::sources::{self, Ceiling};
use bcore::stream::{self, Stream};
use bcore::{log, Res};
use std::sync::atomic::Ordering::Relaxed;
use std::sync::Arc;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Repeat { #[default] Off, All, One }
/// Going back restarts a song that has played for longer than this.
const RESTART_AFTER: f64 = 10.0;
/// How long skipping mixes for.
const SKIP_MIX: f64 = 15.0;
const STATION: usize = 24;
/// How often a lossless copy is looked for once more.
const FOLLOW_UPS: usize = 2;

pub struct Player {
    pub engine: Engine,
    pub queue: Queue,
    /// Where the songs were before they were shuffled.
    unshuffled: Vec<String>,
    current: Option<Song>,
    pub repeat: Repeat,
    pub playing: bool,
    pub loading: bool,
    /// Someone else decides what plays here.
    pub locked: bool,
    /// What plays is a party's, and not to be kept.
    pub shared: bool,
    /// A phone plays, and this computer shows what and steers it.
    pub far: Option<crate::phones::Far>,
    pub volume: f32,
    before_mute: f32,
    /// The latest from the engine.
    pub sound: Sound,
    /// A place just asked for, until the engine is there.
    asked: Option<(f64, u64)>,
    /// What was played last, newest first.
    pub recent: Vec<Song>,
    /// What suggestions were last looked for after, and which search counts.
    suggested_for: Option<String>,
    suggesting: u64,
    looking: bool,
    session: Vec<Song>,
    set: Setup,
    seen: u64,
}
impl Player {
    pub fn new(tasks: &crate::tasks::Tasks) -> Player {
        let to = tasks.clone();
        let engine = Engine::new(finder(), (cfg::dir().join("analysis"), listener()), move |e| to.send(move |st| st.sound_event(e)));
        let songs: Vec<Song> = cfg::read_json("queue.json").unwrap_or_default();
        let p = Player {
            queue: Queue::restored(songs, cfg::num("queue_index", 0.0) as usize), unshuffled: vec![], current: None,
            repeat: match cfg::text("repeat_mode", "OFF").as_str() { "ALL" => Repeat::All, "ONE" => Repeat::One, _ => Repeat::Off },
            playing: false, loading: false, locked: false, shared: false, far: None, volume: cfg::num("volume", 1.0).clamp(0.0, 1.0), before_mute: 0.0, sound: Sound::default(), asked: None,
            recent: cfg::read_json("recent.json").unwrap_or_default(), suggested_for: None, suggesting: 0, looking: false, session: vec![], set: Setup::default(), seen: u64::MAX, engine,
        };
        p.engine.gain(p.volume);
        p
    }
    pub fn song(&self) -> Option<&Song> { self.current.as_ref() }
    /// What is heard from this computer. What a phone plays is for the phone to tell of.
    pub fn heard(&self) -> Option<&Song> { self.current.as_ref().filter(|_| self.far.is_none()) }
    pub fn shuffled(&self) -> bool { self.far.as_ref().map_or_else(|| cfg::SHUFFLE.on(), |f| f.state.shuffle) }
    /// What comes next is not for this computer to change.
    pub fn fixed(&self) -> bool { self.locked || self.far.is_some() }
    fn mine(&self) -> bool { self.current.as_ref().is_some_and(|c| self.sound.key.as_deref() == Some(&key(c))) }
    /// Seconds into the song.
    pub fn at(&self) -> f64 { if let Some(f) = &self.far { return f.at() } self.asked.map(|a| a.0).unwrap_or_else(|| if self.mine() { self.sound.at() } else { 0.0 }) }
    pub fn length(&self) -> f64 { if let Some(l) = self.far.as_ref().and_then(|f| f.length()) { return l } self.sound.length.filter(|_| self.mine()).unwrap_or_else(|| self.song().map_or(0.0, |s| s.ms() as f64 / 1000.0)) }
    /// The song's length, once the engine has read it.
    pub fn known_length(&self) -> Option<f64> { self.sound.length.filter(|_| self.mine()) }
    /// Time is passing in the song.
    pub fn moving(&self) -> bool { if let Some(f) = &self.far { return f.state.playing && !f.state.buffering } self.mine() && self.sound.moving && self.asked.is_none() }
    fn item(&self, s: &Song) -> Item { Item { key: key(s), song: Arc::new(s.clone()), late: here(s).is_none() && sources::may_come_from_addon(s) } }
    pub fn keep(&self) {
        if self.shared || self.far.is_some() { return }
        cfg::save_json("queue.json", &self.queue.songs.iter().take(500).collect::<Vec<_>>());
        cfg::set("queue_index", &self.queue.index.to_string());
    }
    pub fn remember(&mut self, s: &Song) {
        self.recent.retain(|r| r.id != s.id);
        self.recent.insert(0, s.clone());
        self.recent.truncate(50);
        cfg::save_json("recent.json", &self.recent);
    }
    /// Reads what the engine is doing, before a frame is drawn.
    pub fn look(&mut self) {
        if let Some(f) = &self.far {
            (self.sound, self.sound.seeks) = (Sound::default(), f.jumps);
            (self.playing, self.loading) = (f.state.playing, f.state.playing && f.state.buffering);
            return;
        }
        self.sound = self.engine.now();
        if self.mine() {
            (self.playing, self.loading) = (self.sound.playing, self.sound.loading);
            if self.asked.is_some_and(|a| self.sound.seeks >= a.1) { self.asked = None }
        }
    }
    /// Tells the engine what the settings are.
    fn settings(&mut self) {
        if self.seen == cfg::changes() { return }
        self.seen = cfg::changes();
        crate::sources::tell();
        let num = |k: &str, usual: f32, from: f32, to: f32| cfg::num(k, usual).clamp(from, to);
        // In a party everyone begins a song at the same moment, so none is mixed into the next.
        let mixes = !self.shared;
        let set = Setup {
            crossfade: if mixes { num("crossfade_seconds", 0.0, 0.0, 12.0) as u32 } else { 0 }, automix: mixes && cfg::AUTOMIX.on(), skip_mix: mixes && cfg::AUTOMIX_ON_SKIP.on(),
            speed: num("playback_speed", 1.0, 0.25, 3.0), spatial: cfg::SPATIAL_AUDIO.on(), skip_silence: cfg::SKIP_SILENCE.on(),
            tuning: tuning(), float: cfg::is("output_precision", "FLOAT_32"), device: cfg::get("audio_device").filter(|d| !d.is_empty()),
        };
        if let Some(s) = self.engine.study() {
            s.stop(self.shared);
            s.threads(match cfg::text("automix_performance", "BALANCED").as_str() { "EFFICIENT" => 1, "PERFORMANCE" => 4, _ => 2 });
        }
        if set != self.set { self.set = set.clone(); self.engine.set(set) }
    }
}
/// What was playing before a party did.
#[derive(Default)]
pub struct Before { queue: Queue, unshuffled: Vec<String>, at: f64, playing: bool, on: bool }
impl Player {
    /// In a party or not, and whether it is someone else's to say what plays.
    pub fn share(&mut self, shared: bool, locked: bool) {
        self.locked = locked;
        if self.shared != shared { self.shared = shared; self.seen = u64::MAX }
    }
    /// Shows songs that play elsewhere.
    pub fn mirror(&mut self, q: Queue) { self.current = q.current().cloned(); self.queue = q; self.asked = None; self.unshuffled.clear() }
    /// What follows was put in another order elsewhere: the one it had here is no longer known.
    pub fn follows(&mut self, q: Queue) { self.queue = q; self.unshuffled.clear() }
    pub fn before(&self) -> Before { Before { queue: self.queue.clone(), unshuffled: self.unshuffled.clone(), at: self.at(), playing: self.playing, on: self.current.is_some() } }
    /// Suggestions are to be looked for again.
    pub fn forget_suggestions(&mut self) { self.suggested_for = None; self.suggesting += 1; self.looking = false }
    /// Which search for suggestions counts, as long as the song it was for plays.
    pub fn searching(&self, run: u64, id: &str) -> bool { self.suggesting == run && self.current.as_ref().is_some_and(|c| c.id == id) }
    pub fn found(&mut self) { self.looking = false }
    /// Whether nothing follows, although suggestions were looked for.
    pub fn ran_dry(&self) -> bool { !self.looking && self.queue.current().is_some() && !self.queue.has_next() && self.suggested_for.is_some() && self.suggested_for == self.current.as_ref().map(key) }
}
/// What the equaliser is set to.
pub fn tuning() -> Tuning {
    if !cfg::is("equalizer_enabled", "true") { return Tuning::OFF }
    let curve = if cfg::is("equalizer_mode", "MANUAL") {
        let mut b: Vec<f32> = cfg::text("equalizer_bands", "").split(',').filter_map(|v| v.trim().parse().ok()).collect();
        b.resize(audio::dsp::BANDS_HZ.len(), 0.0);
        Curve::manual(&b)
    } else { Curve::tone(cfg::num("equalizer_tone_x", 0.0) as i32, cfg::num("equalizer_tone_y", 0.0) as i32, cfg::is("equalizer_focused", "true")) };
    Tuning { curve, balance: cfg::num("equalizer_balance", 0.0).clamp(-1.0, 1.0) }
}
/// Where a song's sound comes from: this computer if it is here, else whichever source has it.
fn finder() -> Find {
    Arc::new(|song: &Song, ask: &Ask| -> Res<Found> {
        if let Some(p) = here(song) { return Ok(Stream { url: p.clone(), ..Default::default() }.into()) }
        stream::premium(cfg::PREMIUM_AUDIO.on());
        if ask.again { stream::drop_address(&song.id) }
        // YouTube's addresses run out, so it is given up on only when a new one doesn't work either.
        let not: Vec<String> = ask.not.iter().filter(|n| *n != "youtube" || ask.not.iter().filter(|m| m == n).count() > 1).cloned().collect();
        if ask.other { return Ok(sources::find(song, None, &not, false)?.into()) }
        let (stream, waiting) = sources::race(song, &not)?;
        let Some(waiting) = waiting else { return Ok(stream.into()) };
        let (song, from) = (song.clone(), stream.source.clone());
        let better: Better = Box::new(move |playing, closed| {
            let good = |s: &Stream| sources::worth_it(&s.format, playing);
            if let Some(s) = waiting().filter(good) { return Some(s) }
            // The first to answer may not have been the best, and one that failed may answer now.
            for _ in 0..FOLLOW_UPS {
                if closed.load(Relaxed) || playing.lossless() || playing.atmos() || sources::ceiling() != Ceiling::Lossless { return None }
                if let Some(s) = sources::upgrade(&song, from.as_deref()).filter(good) { return Some(s) }
            }
            log!("no better copy of '{}' was found", song.title);
            None
        });
        Ok(Found { stream, better: Some(better) })
    })
}
/// The copy of a song that is measured for mixing: the one on this computer, or YouTube's.
fn listener() -> audio::study::Listen {
    Arc::new(|song: &Song| {
        if let Some(p) = here(song) { return Ok(Stream { url: p.clone(), ..Default::default() }) }
        stream::youtube(&sources::original(song).ok_or("YouTube has no copy of it")?, stream::Want::default())
    })
}
/// Where a song is on this computer, if it is.
fn here(song: &Song) -> Option<&String> {
    song.local_path.as_ref().or(song.local_uri.as_ref()).filter(|p| std::path::Path::new(p.strip_prefix("file://").unwrap_or(p)).exists() || p.starts_with("file://"))
}
impl State {
    pub fn sound_event(&mut self, e: Event) {
        if self.player.far.is_some() { return }
        self.player.look();
        match e {
            Event::Changed => {}
            Event::Moved(k) => {
                let p = &mut self.player;
                p.queue = p.queue.handed_to(&k);
                let Some(s) = p.queue.current().filter(|s| key(s) == k).cloned() else { return };
                p.current = Some(s.clone());
                p.asked = None;
                p.keep();
                p.remember(&s);
                p.look();
                self.suggest(false);
                self.follow();
                self.intent(None);
            }
            Event::Ended if self.sleep.after_song => { self.history_over(); self.sleep.off(); self.set_playing(false) }
            Event::Ended => {
                self.history_over();
                if self.player.repeat == Repeat::One { self.told_again(); self.play_current(true) } else { self.go_next(false) }
            }
        }
    }
    /// Whether what plays is a copy that YouTube has the original of, and whether it is held to that original.
    pub fn swappable(&self) -> (bool, bool) {
        let Some(song) = self.player.song() else { return (false, false) };
        let held = crate::sources::is_pinned(&song.id);
        (self.player.sound.source.as_deref().is_some_and(|s| s != "youtube") && sources::has_original(song) && !held, held)
    }
    pub fn play_original(&mut self, on: bool) {
        let Some(id) = self.player.song().map(|s| s.id.clone()) else { return };
        crate::sources::pin(&id, on);
        if !on { sources::ask_afresh() }
        self.player.engine.other();
    }
    /// Called whenever something may have changed what the engine should know.
    pub fn look_after_sound(&mut self) { self.player.settings() }
    /// Says what comes next.
    pub fn follow(&mut self) {
        let p = &mut self.player;
        let next = if p.repeat == Repeat::One || p.current.is_none() || p.fixed() { None } else { p.queue.following(p.repeat == Repeat::All) };
        p.engine.next(next.map(|s| p.item(s)));
    }
    fn play_current(&mut self, play: bool) {
        self.player.settings();
        let p = &mut self.player;
        let Some(s) = p.queue.current().cloned() else { return };
        p.current = Some(s.clone());
        (p.playing, p.loading) = (play, true);
        p.keep();
        p.remember(&s);
        // Until the engine has caught up, what it says is of the song before, or of this one the time before.
        p.asked = Some((0.0, p.sound.seeks));
        p.engine.start(p.item(&s), 0.0, play);
        let id = s.id.clone();
        self.suggest(false);
        self.follow();
        self.intent(Some(id));
    }
    /// Plays from another queue, somewhere into its song, without anyone having asked for it here.
    pub fn take_up(&mut self, q: Queue, at: f64, play: bool) {
        self.player.settings();
        let p = &mut self.player;
        p.queue = q;
        p.current = p.queue.current().cloned();
        let Some(s) = p.current.clone() else { p.playing = false; return p.engine.play(false) };
        (p.playing, p.loading) = (play, true);
        p.asked = Some((at, p.sound.seeks));
        p.engine.start(p.item(&s), at, play);
        self.suggest(false);
        self.follow();
    }
    pub fn go_back_to(&mut self, b: Before) {
        self.player.unshuffled = b.unshuffled;
        // Nothing had been played yet: the queue is there, and that is all.
        if !b.on {
            self.player.queue = b.queue;
            self.player.current = None;
            return self.set_playing(false);
        }
        self.take_up(b.queue, b.at, b.playing);
        self.player.keep();
    }
    pub fn blocked(&mut self) -> bool {
        if self.player.locked { self.notify(tr(s::LISTEN_TOGETHER_HOST_ONLY_NOTICE)) }
        self.player.locked
    }
    /// A song with what Home knows of it, when it came without its artist.
    fn known(&self, s: Song) -> Song {
        if !s.artist.trim().is_empty() && !s.artist.eq_ignore_ascii_case("unknown artist") { return s }
        let Load::Done(home) = &self.home else { return s };
        match home.iter().flat_map(|h| h.items.iter()).find(|i| i.video.as_deref() == Some(&s.id)).and_then(|i| i.song()) {
            Some(h) => Song { artist: h.artist, duration: s.duration.clone().or(h.duration), thumb: s.thumb.clone().or(h.thumb), ..s },
            None => s,
        }
    }
    /// Plays a list from one of its songs. Shuffled or not is kept, when said.
    pub fn play_songs(&mut self, songs: Vec<Song>, index: usize, shuffle: Option<bool>) {
        // Rows not found on YouTube Music, or not yet, have nothing to play: the next one that has does.
        let at = songs.iter().take(index).filter(|s| !bcore::spotify::unresolved(s)).count();
        let songs: Vec<Song> = songs.into_iter().filter(|s| !bcore::spotify::unresolved(s)).collect();
        let index = at.min(songs.len().saturating_sub(1));
        if songs.is_empty() || self.blocked() { return }
        if !self.here_or_there(&songs, index) { return }
        if let Some(on) = shuffle { cfg::SHUFFLE.set(on) }
        let songs: Vec<Song> = songs.into_iter().map(|s| self.known(s)).collect();
        if self.party.inside() { let s = songs[index.min(songs.len() - 1)].clone(); return self.play_in_party(s) }
        let q = self.player.queue.context(songs, index);
        if cfg::SHUFFLE.on() { self.player.unshuffled = q.keys(); self.player.queue = q.shuffled_start() } else { self.player.unshuffled.clear(); self.player.queue = q }
        self.play_current(true);
    }
    pub fn play_station(&mut self, songs: Vec<Song>) { self.play_songs(songs, 0, None) }
    /// Plays one song. Suggestions follow it.
    pub fn play_song(&mut self, song: Song) {
        if self.blocked() || !self.here_or_there(std::slice::from_ref(&song), 0) { return }
        let song = self.known(song);
        if self.party.inside() { return self.play_in_party(song) }
        self.player.queue = self.player.queue.one(song);
        self.player.unshuffled.clear();
        self.play_current(true);
    }
    fn play_in_party(&mut self, song: Song) {
        let p = &self.party;
        let ahead = p.playback.track.as_ref().map(|t| p.queue.following(&p.playback, &t.video_id)).unwrap_or(&[]).iter().map(|t| t.song()).collect();
        self.player.queue = self.player.queue.party_pick(song, ahead);
        self.player.unshuffled.clear();
        self.play_current(true);
    }
    /// Plays songs like this one.
    pub fn start_station(&mut self, song: Song) {
        if self.blocked() { return }
        let seed = Song { radio: Some(song.title.clone()), ..self.known(song) };
        self.asked_play += 1;
        let run = self.asked_play;
        self.tasks.run(move || (suggestions(std::slice::from_ref(&seed), &seed, STATION).unwrap_or_default(), seed), move |st, (more, seed)| {
            if run != st.asked_play || more.is_empty() || st.blocked() { return }
            if st.player.far.is_some() && !st.here_or_there(&std::iter::once(seed.clone()).chain(more.iter().cloned()).collect::<Vec<_>>(), 0) { return }
            // Playing already: it goes on, and only what follows is new.
            if let Some(c) = st.player.queue.current().filter(|c| c.id == seed.id && st.player.current.is_some()).cloned() {
                st.player.queue = Queue { songs: vec![c], index: 0 }.append(more);
                st.player.keep();
                st.follow();
                return st.intent(None);
            }
            let q = Queue { songs: vec![queue::entry(seed, Tier::Context)], index: 0 }.append(more);
            if cfg::SHUFFLE.on() { st.player.unshuffled = q.keys(); st.player.queue = q.shuffled_start() } else { st.player.unshuffled.clear(); st.player.queue = q }
            st.play_current(true);
        });
    }
    pub fn jump(&mut self, to: usize) {
        if to >= self.player.queue.songs.len() || self.blocked() { return }
        if self.player.far.is_some() { return self.steer_to(to) }
        self.player.queue = self.player.queue.jump(to);
        self.play_current(true);
    }
    pub fn toggle_play(&mut self) {
        if self.player.current.is_none() { return }
        let on = !self.player.playing;
        self.ask_playing(on);
    }
    /// Someone wants it to play or not.
    pub fn ask_playing(&mut self, on: bool) {
        // Someone else's party goes on: it is only heard here or not.
        if self.player.locked { return self.listen(on) }
        self.set_playing(on);
        self.intent(None);
    }
    pub fn set_playing(&mut self, on: bool) {
        if self.player.far.is_some() { return self.steer_playing(on) }
        self.player.settings();
        self.player.playing = on;
        self.player.engine.play(on);
    }
    pub fn next(&mut self) { self.go_next(true) }
    fn go_next(&mut self, asked: bool) {
        if self.player.locked { return }
        if self.player.far.is_some() { return self.steer("next") }
        let all = self.player.repeat == Repeat::All;
        let p = &mut self.player;
        if asked && cfg::AUTOMIX_ON_SKIP.on() && p.repeat != Repeat::One && p.playing && !p.sound.mixing {
            if let Some(k) = p.queue.following(all).map(key).filter(|k| p.engine.ready(k)) { return p.engine.mix(&k, SKIP_MIX) }
        }
        if p.queue.has_next() { p.queue = p.queue.next(); self.play_current(true) }
        else if all && !p.queue.songs.is_empty() { p.queue = p.queue.first(); self.play_current(true) }
        else if self.goes_on() { self.suggest(true) }
    }
    pub fn previous(&mut self) {
        if self.player.locked { return }
        if self.player.far.is_some() { return self.steer("previous") }
        if self.player.at() > RESTART_AFTER { return self.seek(0.0) }
        if self.player.queue.index == 0 { return }
        self.player.queue = self.player.queue.previous();
        self.play_current(true);
    }
    pub fn seek(&mut self, to: f64) {
        if self.player.locked { return }
        self.seek_to(to);
        self.intent(None);
    }
    pub fn seek_to(&mut self, to: f64) {
        if self.player.far.is_some() { return self.steer_seek(to) }
        let p = &mut self.player;
        let long = p.length();
        let to = if long > 0.0 { to.clamp(0.0, long) } else { to.max(0.0) };
        // More than one can be on its way.
        let n = p.asked.map_or(p.sound.seeks, |a| a.1.max(p.sound.seeks)) + 1;
        p.asked = Some((to, n));
        p.engine.seek(to);
    }
    pub fn set_volume(&mut self, v: f32) {
        self.player.volume = v.clamp(0.0, 1.0);
        if self.player.far.is_some() { return self.steer_volume() }
        self.player.engine.gain(self.player.volume);
        cfg::set("volume", &self.player.volume.to_string());
    }
    pub fn mute(&mut self) {
        let p = &mut self.player;
        let v = if p.volume > 0.0 { p.before_mute = p.volume; 0.0 } else if p.before_mute > 0.0 { p.before_mute } else { 1.0 };
        self.set_volume(v);
    }
    pub fn set_shuffle(&mut self, on: bool) {
        if self.player.locked { return }
        if self.player.far.is_some() || self.serves() { return self.steer_shuffle(on) }
        cfg::SHUFFLE.set(on);
        let p = &mut self.player;
        if on { p.unshuffled = p.queue.keys(); p.queue = p.queue.shuffled_ahead() } else { p.queue = p.queue.in_order_of(&std::mem::take(&mut p.unshuffled)) }
        self.queue_changed();
        self.intent(None);
    }
    pub fn cycle_repeat(&mut self) {
        let to = match self.player.repeat { Repeat::Off => Repeat::All, Repeat::All => Repeat::One, Repeat::One => Repeat::Off };
        if self.player.far.is_some() { return self.steer_repeat(to) }
        self.set_repeat(to);
    }
    pub fn set_repeat(&mut self, to: Repeat) {
        let p = &mut self.player;
        p.repeat = to;
        cfg::set("repeat_mode", match p.repeat { Repeat::Off => "OFF", Repeat::All => "ALL", Repeat::One => "ONE" });
        self.player.suggested_for = None;
        self.suggest(false);
        self.follow();
    }
    pub fn set_autoplay(&mut self, on: bool) {
        if self.player.locked { return }
        cfg::AUTOPLAY.set(on);
        self.share_autoplay(on);
        if self.player.far.is_some() { return }
        self.player.forget_suggestions();
        if self.party.inside() { return self.together.control("setAutoplay", serde_json::json!({ "enabled": on })) }
        if on { self.suggest(false) } else { self.player.queue = self.player.queue.without_suggestions(); self.queue_changed() }
    }
    pub fn queue_changed(&mut self) { self.player.keep(); self.follow() }
    /// Changes what is in the queue, but not what plays.
    pub fn edit_queue(&mut self, f: impl FnOnce(&Queue) -> Queue) {
        if self.player.locked || self.not_there() { return }
        self.player.queue = f(&self.player.queue);
        self.queue_changed();
        self.intent(None);
        // Without suggestions left at the end, there are to be new ones.
        if !self.player.queue.has_next() { self.player.suggested_for = None; self.suggest(false) }
    }
    /// Adds songs by hand, right after this one or after others added so.
    pub fn enqueue(&mut self, songs: Vec<Song>, next: bool) {
        if self.player.locked || self.not_there() { return }
        let c = self.player.queue.current().cloned().unwrap_or_default();
        let songs: Vec<Song> = songs.into_iter().map(|s| {
            let s = Song { radio: c.radio.clone(), ..self.known(s) };
            if c.source.is_some() { Song { source: c.source.clone(), source_type: c.source_type.or(Some(SourceType::Queue)), source_id: c.source_id.clone(), entry_id: None, ..s } } else { Song { entry_id: None, ..s } }
        }).collect();
        // Put in from the last on, songs to play next keep their order.
        let mut list: Vec<Song> = if next { songs.into_iter().rev().collect() } else { songs };
        if self.party.inside() {
            let room = WAITING.saturating_sub(self.player.queue.upcoming().len());
            if list.len() > room { self.notify(format!("Queue is full (maximum {WAITING} songs in party)")); list.truncate(room) }
            if list.is_empty() { return }
        }
        self.edit_queue(|q| list.into_iter().fold(q.clone(), |q, s| q.add(s, next)));
    }
    /// Looks for songs to go on with, when there are few left.
    pub fn suggest(&mut self, play: bool) {
        if self.player.far.is_some() { return }
        let (on, there) = (self.goes_on() && self.supplies(), self.waiting_suggestions());
        let p = &mut self.player;
        let Some(c) = p.current.clone() else { return };
        if !on || p.repeat == Repeat::All { return }
        if cfg::DONT_REPEAT.on() { p.session.push(c.clone()) }
        let queued = there.unwrap_or_else(|| p.queue.upcoming().iter().filter(|s| s.tier == Tier::Autoplay).count());
        let room = queue::SUGGESTED.saturating_sub(queued);
        if !play && (room == 0 || p.suggested_for.as_deref() == Some(&key(&c))) { return }
        p.suggested_for = Some(key(&c));
        p.suggesting += 1;
        let run = p.suggesting;
        self.look_for_more(c, room.max(1), play, run, 1);
    }
    fn look_for_more(&mut self, c: Song, room: usize, play: bool, run: u64, again: u32) {
        self.player.looking = true;
        let p = &self.player;
        let mut have: Vec<Song> = p.queue.songs.iter().cloned().chain(self.party.queue.items.iter().map(|t| t.song())).collect();
        if cfg::DONT_REPEAT.on() { have.extend(p.session.iter().cloned()) }
        self.tasks.run(move || (suggestions(&have, &c, room).unwrap_or_default(), c), move |st, (more, c)| {
            if run != st.player.suggesting || st.player.far.is_some() { return }
            let shared = st.party.inside();
            st.player.looking = shared;
            if !st.goes_on() || !st.supplies() || st.player.current.as_ref().map(key) != Some(key(&c)) { return }
            if more.is_empty() {
                st.player.looking = false;
                log!("nothing to suggest after '{}'", c.title);
                if again > 0 && !st.player.queue.has_next() { st.later(2000, move |st| if run == st.player.suggesting { st.look_for_more(c, queue::SUGGESTED, play, run, again - 1) }) }
                return;
            }
            let more: Vec<Song> = more.into_iter().map(|s| match &c.source {
                Some(_) => Song { source: c.source.clone(), source_type: c.source_type.or(Some(SourceType::Queue)), source_id: c.source_id.clone(), ..s },
                None => s,
            }).collect();
            if cfg::DONT_REPEAT.on() { st.player.session.extend(more.iter().cloned()) }
            if shared { return st.supply(run, c.id, more, play) }
            let at = st.player.queue.songs.len();
            st.player.queue = st.player.queue.append(more);
            st.queue_changed();
            if play { st.jump(at) }
        });
    }
}
/// Songs YouTube would go on with after this one.
fn suggestions(have: &[Song], seed: &Song, limit: usize) -> Res<Vec<Song>> {
    let id = if stream::is_video_id(&seed.id) { seed.id.clone() } else {
        let want = bcore::matching::Target::of(seed);
        let Some(q) = want.queries().into_iter().next() else { return Ok(vec![]) };
        match want.best(&bcore::yt::songs(&q)?.songs) { Some(s) => s.id, None => return Ok(vec![]) }
    };
    let found = bcore::yt::radio(&id, false)?;
    Ok(queue::extend(have, &found, limit).into_iter().map(|s| Song { tier: Tier::Autoplay, radio: seed.radio.clone(), ..s }).collect())
}
