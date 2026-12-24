//! Covers that move: the clip of a song, an album or an artist, played over the picture that is there without it.
use crate::cfg;
use crate::spotify::{connected, sign};
use crate::state::State;
use crate::tasks::Tasks;
use bcore::canvas::{self, Canvas};
use bcore::model::Song;
use kit::*;
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

/// Which clip each place has, what it is of, and what it was asked by.
#[derive(Default)]
pub struct Clips { seats: HashMap<u64, Seat>, ahead: String }
struct Seat { of: u64, key: u64, found: Option<Canvas> }

fn spotify() -> bool { !cfg::DISABLE_SPOTIFY_CANVAS.on() }
impl State {
    /// The clip of the song that is on.
    pub fn song_clip(&mut self, song: &Song) -> Option<Canvas> {
        // A name for the album usually comes a moment later, and makes for a surer match.
        let wait = if song.album.is_none() { 700 } else { 0 };
        self.seat(0, hash(&song.id), hash((song.album.is_some(), spotify(), connected())), || (canvas::cached(song, spotify()), { let s = song.clone(); move || {
            std::thread::sleep(std::time::Duration::from_millis(wait));
            sign();
            canvas::of_song(&s, spotify() && connected())
        } }))
    }
    /// Finds the clip of a song that has just come on, so that it is known by the time the player is opened.
    pub fn look_ahead(&mut self) {
        let Some(s) = self.player.song().filter(|s| s.id != self.clips.ahead).cloned() else { return };
        self.clips.ahead = s.id.clone();
        self.song_clip(&s);
    }
    pub fn album_clip(&mut self, page: &str, name: &str, artist: &str) -> Option<Canvas> {
        if name.trim().is_empty() || artist.trim().is_empty() { return None }
        self.seat(hash(("album", page)), 0, hash((name, artist, spotify(), connected())), || (None, { let (n, a) = (name.to_string(), artist.to_string()); move || { sign(); canvas::of_album(&n, &a, spotify() && connected()) } }))
    }
    /// `ask` gives what is known already, and the way to find out.
    fn seat<F: FnOnce() -> Option<Canvas> + Send + 'static>(&mut self, place: u64, of: u64, key: u64, ask: impl FnOnce() -> (Option<Canvas>, F)) -> Option<Canvas> {
        if !cfg::ANIMATED_CANVAS.on() { return None }
        let seats = &mut self.clips.seats;
        if let Some(s) = seats.get(&place).filter(|s| (s.of, s.key) == (of, key)) { return s.found.clone() }
        // Another look at the same thing leaves what is playing alone until it finds something.
        let old = seats.remove(&place).filter(|s| s.of == of).and_then(|s| s.found).filter(|c| spotify() || !c.spotify);
        if seats.len() > 60 { seats.clear() }
        let (known, find) = ask();
        let found = known.or(old);
        seats.insert(place, Seat { of, key, found: found.clone() });
        self.tasks.run(find, move |st, got| if let Some(s) = st.clips.seats.get_mut(&place).filter(|s| (s.of, s.key) == (of, key)) { if got.is_some() { s.found = got } });
        found
    }
}
/// The clip of an artist's page.
pub fn of_artist(video: Option<&String>) -> Option<Canvas> {
    video.filter(|_| cfg::ANIMATED_CANVAS.on() && !cfg::DISABLE_ARTIST_VIDEO.on()).map(|v| Canvas { url: v.clone(), ..Canvas::default() })
}

struct Playing { show: clip::Show, image: RefCell<(u64, Option<sk::Image>)>, told: std::cell::Cell<bool> }
fn play(c: &Canvas, tasks: Tasks) -> Playing {
    let c = c.clone();
    let show = clip::Show::new(move || {
        let dir = cfg::dir().join("cache").join("clips");
        let mut last = Err("there is no clip".into());
        for url in std::iter::once(&c.url).chain(&c.other) {
            last = canvas::file(url, &dir, clip::EDGE).and_then(|f| clip::Reader::open(&f).inspect_err(|_| { let _ = std::fs::remove_file(&f); }));
            match &last { Ok(_) => break, Err(e) => bcore::log!("canvas: {e}") }
        }
        last
    }, move || tasks.send(|_| {}));
    Playing { show, image: Default::default(), told: Default::default() }
}
/// Plays a clip where `mods` puts it, and says how much of what is under it it hides. `foot` is the part at its bottom
/// that it fades away over.
pub fn show(st: &State, ui: &mut Ui, mods: M, c: &Canvas, going: bool, foot: f32) -> f32 {
    let (image, alpha) = frame(st, ui, c, going);
    if let Some(i) = image {
        ui.space(mods.draw(move |d| {
            if foot <= 0.0 { return draw_image(d, &i, Fit::Crop, alpha) }
            d.c.save_layer_alpha_f(d.rect(), alpha);
            draw_image(d, &i, Fit::Crop, 1.0);
            let mut p = vertical_at(&[(1.0 - foot, BLACK), (1.0, CLEAR)]).paint(d.w, d.h, d.dp);
            p.set_blend_mode(sk::BlendMode::DstIn);
            d.c.draw_rect(d.rect(), &p);
            d.c.restore();
        }));
    }
    alpha
}
/// Plays a clip, and gives the picture it is at and how far it has come up.
#[track_caller]
pub fn frame(st: &State, ui: &mut Ui, c: &Canvas, going: bool) -> (Option<sk::Image>, f32) {
    ui.key(&c.url, |ui| {
        let p = ui.remember(|| None::<Rc<Playing>>);
        if p.with(|p| p.is_none()) { p.set(Some(Rc::new(play(c, st.tasks.clone())))) }
        let p = p.get().unwrap();
        p.show.go(going);
        if let Some(e) = p.show.failed().filter(|_| !p.told.replace(true)) { bcore::log!("canvas: {e}") }
        let image = {
            let mut had = p.image.borrow_mut();
            if let Some(f) = p.show.picture().filter(|f| f.number != had.0) {
                let info = sk::ImageInfo::new((f.w as i32, f.h as i32), sk::ColorType::BGRA8888, sk::AlphaType::Opaque, None);
                *had = (f.number, sk::images::raster_from_data(&info, sk::Data::new_copy(&f.pixels), f.w as usize * 4));
            }
            had.1.clone()
        };
        let alpha = ui.anim(if image.is_some() { 1.0 } else { 0.0 }, tween(320.0));
        (image, alpha)
    })
}
