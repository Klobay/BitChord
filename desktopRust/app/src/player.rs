//! What plays, and what comes after it.
use crate::state::State;
use bcore::model::Song;
use std::rc::Rc;

#[derive(Default)]
pub struct Player {
    pub queue: Rc<Vec<Song>>,
    pub index: usize,
    pub playing: bool,
    pub loading: bool,
    /// Someone else decides what plays here.
    pub locked: bool,
    pub volume: f32,
    before_mute: f32,
    at: f64,
    since: f64,
}
impl Player {
    pub fn song(&self) -> Option<&Song> { self.queue.get(self.index) }
    /// Seconds into the song.
    pub fn at(&self, now: f64) -> f64 { (self.at + if self.playing { now - self.since } else { 0.0 }).min(self.length().max(0.0)) }
    pub fn length(&self) -> f64 { self.song().map_or(0.0, |s| s.ms() as f64 / 1000.0) }
}
impl State {
    pub fn play_songs(&mut self, songs: Vec<Song>, index: usize, _shuffle: Option<bool>) {
        self.player.queue = Rc::new(songs);
        self.player.index = index;
        self.player.playing = true;
        self.seek(0.0);
    }
    pub fn play_station(&mut self, songs: Vec<Song>) { self.play_songs(songs, 0, None) }
    pub fn play_radio(&mut self, song: Song) {
        self.play_songs(vec![song.clone()], 0, None);
        self.tasks.run(move || (bcore::yt::radio(&song.id, song.is_video), song), |st, (r, song)| if let (Ok(r), true) = (r, st.player.song().is_some_and(|s| s.id == song.id)) {
            let first = st.player.song().cloned();
            st.player.queue = Rc::new(first.into_iter().chain(r.into_iter().filter(|s| s.id != song.id)).collect());
        });
    }
    pub fn toggle_play(&mut self) {
        let at = self.player.at(self.now);
        self.player.playing = !self.player.playing;
        self.seek(at);
    }
    pub fn next(&mut self) { if self.player.index + 1 < self.player.queue.len() { self.player.index += 1 } self.seek(0.0) }
    pub fn previous(&mut self) { if self.player.at(self.now) < 3.0 { self.player.index = self.player.index.saturating_sub(1) } self.seek(0.0) }
    pub fn seek(&mut self, to: f64) { (self.player.at, self.player.since) = (to, self.now) }
    pub fn set_volume(&mut self, v: f32) { self.player.volume = v.clamp(0.0, 1.0) }
    pub fn mute(&mut self) {
        let p = &mut self.player;
        if p.volume > 0.0 { p.before_mute = p.volume; p.volume = 0.0 } else { p.volume = if p.before_mute > 0.0 { p.before_mute } else { 1.0 } }
    }
}
