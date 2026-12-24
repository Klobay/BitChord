//! The app outside of its window: the icon beside the clock, the media keys, and closing to the icon.
use crate::state::*;
use crate::strings::{s, tr};
use crate::cfg;
use bcore::queue::key;
use bcore::log;
use host::desk::{Desk, Playing, Press, Words};
use kit::Cmd;

#[derive(Default)]
pub struct Outside {
    desk: Option<Desk>,
    /// What the window is to do next.
    pub cmds: Vec<Cmd>,
    words: Option<Words>,
    on: Option<(String, bool, i64, u64)>,
}
impl State {
    pub fn start_desk(&mut self) {
        if !host::desk::available() { return }
        let t = self.tasks.clone();
        self.outside.desk = Some(Desk::new(move |p| t.send(move |st| st.pressed(p))));
    }
    fn pressed(&mut self, p: Press) {
        log!("pressed outside: {p:?}");
        match p {
            Press::Play | Press::Pause => if self.player.song().is_some() && !self.blocked() { self.set_playing(p == Press::Play) },
            Press::Toggle => self.toggle_play(),
            Press::Next => self.next(),
            Press::Previous => self.previous(),
            Press::Seek(to) => self.seek(to),
            Press::Show => self.outside.cmds.push(Cmd::Show),
            Press::Player => { self.outside.cmds.push(Cmd::Show); self.open_player(None) }
            Press::Settings => { self.outside.cmds.push(Cmd::Show); self.open_settings() }
            Press::Quit => self.outside.cmds.push(Cmd::Quit),
        }
    }
    /// The window was closed: whether the music goes on without it.
    pub fn stays(&self) -> bool { self.outside.desk.is_some() && cfg::TRAY_ICON.on() && cfg::CLOSE_TO_TRAY.on() }
    pub fn follow_desk(&mut self) {
        if self.outside.desk.is_none() { return }
        let words = cfg::TRAY_ICON.on().then(|| Words {
            play: tr(s::PLAY).into(), pause: tr(s::PAUSE).into(), next: tr(s::WIDGET_NEXT).into(), previous: tr(s::WIDGET_PREVIOUS).into(),
            open: tr(s::WIDGET_OPEN_BITCHORD).into(), settings: tr(s::SETTINGS).into(), quit: tr(s::D_QUIT_BITCHORD).into(),
        });
        let p = &self.player;
        let on = p.song().map(|s| (key(s), p.playing, p.length() as i64, p.sound.seeks));
        let o = &mut self.outside;
        let desk = o.desk.as_ref().unwrap();
        if o.words != words { desk.icon(words.clone()); o.words = words }
        if o.on != on {
            o.on = on;
            desk.playing(p.song().map(|s| Playing {
                title: s.title.clone(), artist: s.artist.clone(), album: s.album.clone().unwrap_or_default(),
                art: Some(s.art(bcore::model::CARD_ART)).filter(|a| a.starts_with("http")).unwrap_or_default(),
                playing: p.playing, at: p.at(), length: p.length(),
            }));
        }
    }
    pub fn close_desk(&mut self) { if let Some(d) = self.outside.desk.take() { d.close() } }
}
