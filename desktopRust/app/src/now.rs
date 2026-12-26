//! The full player: the sheet it comes up on, its picture and what the picture lends the page, and
//! the controls beside it.
use crate::bars::{caption, Slid};
use crate::cfg;
use crate::chrome::*;
use crate::icons::*;
use crate::motion::*;
use crate::parts::*;
use crate::player::Repeat;
use crate::state::*;
use crate::strings::*;
use audio::sink;
use bcore::artists::{self, Segment};
use bcore::model::*;
use bcore::queue::{key, Queue};
use bcore::yt::{self, likes};
use crate::narrow::PILL;
use kit::sk::{BlendMode, Image};
use mix::Known;
use kit::*;
use std::rc::Rc;

pub const MAX_W: f32 = 560.0;
pub const SIDE: f32 = 30.0;
const ACTION: f32 = 44.0;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Pane { Main, Lyrics, Queue }
impl Pane {
    fn name(self) -> &'static str { match self { Pane::Main => "MAIN", Pane::Lyrics => "LYRICS", Pane::Queue => "QUEUE" } }
    fn of(name: &str) -> Pane { match name { "LYRICS" => Pane::Lyrics, "QUEUE" => Pane::Queue, _ => Pane::Main } }
}

/// Everything the player remembers while it is up, and where its sheet is.
pub struct Full {
    pub up: bool,
    pub closing: bool,
    /// It was just put up, and slides in from the next frame on: the first is the slowest.
    fresh: bool,
    pub down: Anim,
    /// When and where the sheet was taken hold of.
    held: Option<(f64, f32)>,
    pub pane: Pane,
    pub scrub: Option<f32>,
    volume: Anim,
    pub volume_held: bool,
    slide: Slide,
    pub swipe: Anim,
    /// What was found out about a song's album and artists, and which song that is.
    links: (String, Option<Song>),
    credits: (u64, Rc<Vec<Segment>>),
    behind: Vec<(String, Image, Anim)>,
    pub devices: Vec<sink::Device>,
    pub queue: crate::queue_panel::QueuePane,
    /// What has come up from the bottom of the player.
    pub drawer: Option<crate::drawer::Drawer>,
    /// The way the sound goes is shown.
    pub path: bool,
    /// Where the small picture is that the player's own comes from and goes back to.
    pub mini: Option<Bounds>,
    /// The picture while it is between the two.
    pub flying: Option<Sleeve>,
    pub tall: crate::tall::Tall,
    pub mesh: crate::mesh::Mesh,
}
impl Default for Full {
    fn default() -> Full {
        let a = Anim::new(0.0);
        Full {
            up: false, closing: false, fresh: false, down: a, held: None, pane: Pane::of(&cfg::text("last_player_screen", "MAIN")), scrub: None,
            volume: a, volume_held: false, slide: Slide::default(), swipe: a, links: Default::default(), credits: Default::default(), behind: vec![], devices: vec![], queue: Default::default(), drawer: None, path: false, mini: None, flying: None, tall: Default::default(), mesh: Default::default(),
        }
    }
}
impl Full {
    /// The small picture is on its way as the large one.
    pub fn docked(&self) -> bool { self.up && !self.fresh && self.mini.is_some() }
    /// Nothing under it can be seen.
    pub fn covers(&self) -> bool { self.up && !self.fresh && self.down.value <= 0.0 && !self.down.running && self.held.is_none() }
}
impl State {
    /// Takes the sheet up from below, still out of sight, to be pulled into it.
    pub fn lift_sheet(&mut self, ui: &Ui) {
        if self.full.up || self.player.song().is_none() { return }
        self.open_player(None);
        self.full.fresh = false;
        self.full.down.snap(ui.h);
    }
}
const FLING: f32 = 400.0;
const SETTLE: Spec = Spec::Spring(1.0, 195.0, 0.5);

impl State {
    pub fn open_player(&mut self, screen: Option<&str>) {
        if self.player.song().is_none() { return }
        if let Some(s) = screen { self.set_pane(Pane::of(s)) }
        let f = &mut self.full;
        if f.up && !f.closing { return }
        if f.up { f.down.to(0.0, SETTLE, self.now) } else { f.fresh = true }
        if !f.up { f.tall.opened(f.pane) }
        (f.up, f.closing) = (true, false);
        f.volume.snap(self.player.volume);
        self.tasks.run(sink::devices, |st, d| st.full.devices = d);
    }
    pub fn close_player(&mut self) {
        let f = &mut self.full;
        if !f.up || f.closing { return }
        f.closing = true;
        f.fresh = false;
        (f.drawer, f.path) = (None, false);
        f.down.to(f32::MAX, SETTLE, self.now);
    }
    pub fn set_pane(&mut self, p: Pane) {
        if self.full.pane == p { return }
        self.full.pane = p;
        self.full.queue.chosen = None;
        cfg::set("last_player_screen", p.name());
    }
    pub fn toggle_pane(&mut self, p: Pane) { self.set_pane(if self.full.pane == p { Pane::Main } else { p }) }
    /// One step back within the player.
    pub fn player_back(&mut self) {
        if std::mem::take(&mut self.full.path) || self.full.drawer.take().is_some() || self.queue_back() { return }
        if self.full.pane != Pane::Main { self.set_pane(Pane::Main) } else { self.close_player() }
    }
    fn open_source(&mut self, song: &Song) {
        self.close_player();
        self.pages.clear();
        let id = song.source_id.clone();
        match song.source_type.unwrap_or(SourceType::Queue) {
            SourceType::Browse => if let Some(id) = id {
                let title = song.source.clone().or(song.album.clone()).unwrap_or_else(|| tr(s::QUEUE).into());
                self.open_detail(BrowseItem { kind: crate::detail::kind_of(&id, Kind::Other), id, title, subtitle: String::new(), thumb: None });
            },
            SourceType::Home => self.select_tab(HOME),
            SourceType::Search => self.select_tab(SEARCH),
            SourceType::Explore => self.select_tab(EXPLORE),
            SourceType::History => { self.load_history(); self.open(What::History); }
            SourceType::Replay => self.open_replay(),
            SourceType::SharedLink => if let Some(id) = id { open_link(&format!("https://music.youtube.com/watch?v={id}")) },
            SourceType::Queue => {}
        }
    }
    /// The playing song, with what was found out about it since.
    fn shown_song(&mut self) -> Option<Song> {
        let s = self.player.song()?.clone();
        if self.full.links.0 != s.id {
            self.full.links = (s.id.clone(), None);
            if s.local_uri.is_none() && (s.album_id.is_none() || s.artist_id.is_none() || s.artists.is_empty()) {
                let id = s.id.clone();
                self.tasks.run(move || (yt::track_links(&id).ok(), id), |st, (found, id)| if st.full.links.0 == id { st.full.links.1 = found });
            }
        }
        Some(match &self.full.links.1 {
            Some(x) => Song {
                artist_id: s.artist_id.or_else(|| x.artist_id.clone()), artists: if s.artists.len() >= x.artists.len() { s.artists } else { x.artists.clone() },
                artist: if s.artist.trim().is_empty() { x.artist.clone() } else { s.artist },
                album_id: s.album_id.or_else(|| x.album_id.clone()), album: s.album.or_else(|| x.album.clone()), ..s
            },
            None => s,
        })
    }
}
pub fn open_link(url: &str) {
    #[cfg(windows)]
    let _ = std::process::Command::new("rundll32").args(["url.dll,FileProtocolHandler", url]).spawn();
    #[cfg(not(windows))]
    let _ = std::process::Command::new("xdg-open").arg(url).spawn();
}

// ---- The sheet ----

pub fn sheet(st: &mut State, ui: &mut Ui) {
    if !st.full.up { return }
    let Some(song) = st.shown_song() else { st.full.up = false; return };
    let travel = ui.h;
    let id = ui.id();
    let d = ui.drag_on(id);
    let now = ui.now;
    let f = &mut st.full;
    if f.closing && f.down.target > travel {
        let speed = f.down.velocity;
        f.down.launch(travel, speed, SETTLE, now);
    }
    if f.fresh {
        // Put up out of sight first; it sets off once it is there.
        if f.down.value != travel || f.down.running { f.down.snap(travel); ui.animate() } else { f.fresh = false; f.down.launch(0.0, 0.0, SETTLE, now) }
    }
    pull(f, &d, travel, now);
    let off = ui.run(&mut f.down).clamp(0.0, travel);
    if f.closing && f.held.is_none() && !f.down.running {
        f.up = false;
        f.closing = false;
        f.drawer = None;
        f.behind.clear();
        ui.again = true;
        return;
    }
    let open = 1.0 - off / travel;
    if open > 0.0 && open < 1.0 { ui.space(m().fill().bg(BLACK.a(0.32 * open))) }
    let top = caption(ui);
    let theme = ui.theme;
    ui.theme = Theme::dark().with_font(theme.font);
    let flight = st.full.mini.filter(|_| off > 0.0).map(|mini| Flight { t: open, mini, off, travel });
    let sideways = ui.w > ui.h && ui.w / ui.dp >= 560.0;
    st.full.tall.on = !sideways;
    ui.stack(m().offset_px(0.0, off).fill().bg(BLACK).block().hit(id, hit::DRAG), Al::TL, |ui| {
        ui.stack(m().fill().alpha(flight.map_or(1.0, |f| f.fade().max(1.0 / 255.0))), Al::TL, |ui| {
            if sideways { landscape(st, ui, &song, flight) } else { crate::tall::tall(st, ui, &song, id, flight) }
        });
        let c = ui.click();
        ui.space(m().at(Al::TC).offset(0.0, top).fill_wf(0.2).h(24.0).tap_plain(&c));
        if c.clicked { st.close_player() }
        crate::drawer::drawer(st, ui);
        crate::drawer::sound_path(st, ui);
    });
    if let Some(s) = st.full.flying.take() { sleeve(ui, s) }
    ui.theme = theme;
}

/// The player's picture on its way from the small one, which is where it is while the sheet is down.
#[derive(Clone, Copy)]
pub struct Flight { pub t: f32, mini: Bounds, off: f32, travel: f32 }
impl Flight {
    /// Where it is now if it stands at `rest` while the sheet is up.
    pub fn at(&self, rest: Bounds) -> Bounds {
        let ride = ((self.mini.1 - rest.1) / self.travel).clamp(0.0, 1.0);
        let down = self.off * ride;
        let go = |a: f32, b: f32| lerp(a, b, self.t);
        Bounds(go(self.mini.0, rest.0), go(self.mini.1, rest.1 + down), go(self.mini.2, rest.2), go(self.mini.3, rest.3 + down))
    }
    /// How far everything else on the sheet has come up.
    pub fn fade(&self) -> f32 { ((self.t - 0.15) / 0.85).clamp(0.0, 1.0) }
    pub fn corner(&self, rest: f32) -> f32 { lerp(8.0, rest, self.t) }
}
/// The player's picture as it is drawn, wherever that is in the window.
#[derive(Clone)]
pub struct Sleeve {
    pub at: Bounds,
    /// Where the picture alone would be, for what stands in for it.
    pub card: Bounds,
    pub url: String,
    pub px: f32,
    pub corner: f32,
    pub lift: f32,
    pub scale: f32,
    /// Moved aside: all of it, and what stands in for it, px.
    pub shift: (f32, f32),
    pub alpha: f32,
    pub note: f32,
    /// How far its foot fades away, and over how much of it.
    pub foot: (f32, f32),
    pub clip: Option<(Image, f32)>,
    /// Nothing about it is moving.
    pub rests: bool,
}
pub fn sleeve(ui: &mut Ui, s: Sleeve) {
    if s.alpha <= 0.0 { return }
    let there = ui.images.get(&s.url, s.px).is_some();
    let whole = ui.anim_on(hash((&s.url, "whole")), if there { 1.0 } else { 0.0 }, tween(250.0)) >= 1.0;
    let at = Bounds(s.at.0.round(), s.at.1.round(), s.at.2.round(), s.at.3.round());
    let keep = if s.rests && whole && s.clip.is_none() { hash((&s.url, at.w().to_bits(), at.h().to_bits(), s.corner.to_bits(), s.foot.0.to_bits(), "sleeve")) } else { 0 };
    let shape = r(s.corner);
    let mods = m().offset_px(at.0, at.1).w_px(at.w()).h_px(at.h()).layer(Layer { alpha: s.alpha, sx: s.scale, sy: s.scale, tx: s.shift.0, ..Layer::default() })
        .when(there && s.lift > 0.0, |m| m.lift(s.lift, shape)).layer(Layer { keep, ..Layer::default() }).clip(shape);
    let (amount, part) = s.foot;
    let mods = if amount <= 0.0 { mods } else {
        mods.draw_with(move |d, content| {
            d.c.save_layer(&sk::canvas::SaveLayerRec::default().bounds(&d.rect()));
            content();
            let stops: Vec<(f32, Color)> = (0..=16).map(|i| i as f32 / 16.0).map(|t| (t, BLACK.a(1.0 - amount * t * t * t * (t * (t * 6.0 - 15.0) + 10.0)))).collect();
            let mut p = fill(WHITE);
            p.set_shader(gradient(Way::Linear((0.0, d.h * (1.0 - part)).into(), (0.0, d.h).into()), &stops));
            p.set_blend_mode(BlendMode::DstIn);
            d.c.draw_rect(d.rect(), &p);
            d.c.restore();
        })
    };
    ui.stack(mods, Al::TL, |ui| {
        if !whole {
            let c = s.card;
            ui.stack(m().offset_px(c.0 - at.0 + s.shift.1, c.1 - at.1).w_px(c.w()).h_px(c.h()).bg(BLACK.a(0.18)), Al::C, |ui| {
                if !there && s.clip.is_none() { ui.icon(m().size(40.0).scale(s.note), &BC_MUSIC_NOTE, WHITE.a(0.35)) }
            });
        }
        ui.image(m().fill(), &s.url, s.px, Fit::Crop);
        if let Some((i, a)) = s.clip { ui.space(m().fill().draw(move |d| draw_image(d, &i, Fit::Crop, a))) }
    });
}
/// Moves the sheet by a drag that began on something in it.
pub fn pull_sheet(st: &mut State, ui: &mut Ui, d: &Drag) { pull(&mut st.full, d, ui.h, ui.now); ui.animate() }
fn pull(f: &mut Full, d: &Drag, travel: f32, now: f64) {
    if d.on || d.ended {
        if f.held.is_none() { f.held = Some((now, f.down.value)); f.closing = false; f.fresh = false }
        let to = (f.down.value + d.dy).clamp(0.0, travel);
        f.down.snap(to);
    }
    if !d.ended { return }
    let Some((since, from)) = f.held.take() else { return };
    let mean = if now > since { (f.down.value - from) / (now - since) as f32 } else { 0.0 };
    let speed = if mean.abs() > d.speed.1.abs() { mean } else { d.speed.1 };
    let open = if speed.abs() >= FLING { speed < 0.0 } else { f.down.value < travel / 2.0 };
    f.closing = !open;
    f.down.launch(if open { 0.0 } else { travel }, speed, SETTLE, now);
}

// ---- What is behind it all ----

pub fn backdrop(st: &mut State, ui: &mut Ui, song: &Song) {
    let url = soft_url(&song.art(PLAYER_ART), 128, 10.5, 0.0);
    let all = &mut st.full.behind;
    let first = all.is_empty();
    if all.last().is_none_or(|l| l.0 != url) {
        if let Some(i) = ui.images.get(&url, 128.0) {
            let fade = tween(320.0);
            let at_once = first && !ui.changed("behind") || ui.still;
            for l in all.iter_mut() { l.2.to(0.0, fade, ui.now) }
            let back = all.iter().position(|l| l.0 == url).map(|k| all.remove(k));
            let mut new = back.unwrap_or((url, i, Anim::new(0.0)));
            if at_once || first && !st.full.down.running { new.2.snap(1.0) } else { new.2.to(1.0, fade, ui.now) }
            all.push(new);
        }
    }
    let mut kept: Vec<(Image, f32)> = vec![];
    let n = all.len();
    for l in all.iter_mut() { let a = ui.run(&mut l.2); kept.push((l.1.clone(), a)) }
    let mut i = 0;
    all.retain(|l| { i += 1; i == n || l.2.value > 0.0 || l.2.running });
    let keep = match &all[..] { [l] if !l.2.running && l.2.value >= 1.0 => hash(&l.0), _ => 0 };
    ui.space(m().fill().layer(Layer { keep, ..Layer::default() }).draw(move |d| {
        let full = kept.last().is_some_and(|k| k.1 >= 1.0);
        if !full { d.c.draw_rect(d.rect(), &fill(rgb(0x121212))); }
        for (i, a) in &kept { if *a >= 1.0 || !full { draw_image(d, i, Fit::Crop, *a) } }
        d.c.draw_rect(d.rect(), &vertical_at(&[(0.0, BLACK.a(0.34)), (0.55, BLACK.a(0.48)), (1.0, BLACK.a(0.64))]).paint(d.w, d.h, d.dp));
    }));
}

// ---- Side by side ----

fn landscape(st: &mut State, ui: &mut Ui, song: &Song, flight: Option<Flight>) {
    backdrop(st, ui, song);
    let top = caption(ui);
    let room = ui.h / ui.dp - top;
    let compact = room < 440.0;
    let gutter = if compact { 20.0 } else { SIDE };
    let pane = st.full.pane;
    ui.stack(m().fill().pad4(0.0, top, 0.0, 0.0), Al::TC, |ui| {
        ui.row(m().max_w(1100.0).fill().pad4(0.0, 24.0, 0.0, if compact { 8.0 } else { 20.0 }), Arr::Start, START, |ui| {
            ui.col(m().weight(1.0).fill_h().pad2(gutter, 0.0), Arr::Start, MID, |ui| {
                let square: Measure = Rc::new(|ui, kids, con| {
                    let side = con.maxw.min(con.maxh);
                    for &k in kids {
                        ui.measure(k, Con::exact(side, side));
                        ui.nodes[k].x = ((con.maxw - side) / 2.0).round();
                        ui.nodes[k].y = ((con.maxh - side) / 2.0).round();
                    }
                    (con.maxw, con.maxh)
                });
                ui.custom(m().weight(1.0).fill_w(), square, |ui| artwork(st, ui, song, flight));
                if compact {
                    ui.gap_h(12.0);
                    actions(st, ui, false);
                } else {
                    let grow = |fade: f32| Tr::fade(tween(fade)).and_grow(false, true, Al::BC, tween(220.0));
                    ui.visible(pane != Pane::Main, m().fill_w(), grow(220.0), grow(140.0), |ui| {
                        ui.stack(m().fill_w().pad4(0.0, 24.0, 0.0, 0.0), Al::C, |ui| main_pane(st, ui, song, false, true));
                    });
                }
            });
            ui.swap(pane, m().weight(1.0).fill_h(), Al::C, |_, _| (Tr::fade(tween_after(220.0, 90.0)), Tr::fade(tween(140.0))), |ui, p| {
                let p = *p;
                if p == Pane::Main {
                    ui.stack(m().fill().pad2(gutter, 0.0), Al::C, |ui| {
                        if compact { return main_pane(st, ui, song, true, false) }
                        ui.col(m(), Arr::Start, MID, |ui| {
                            main_pane(st, ui, song, false, false);
                            ui.gap_h(22.0);
                            ui.col(m().max_w(MAX_W), Arr::Start, MID, |ui| actions(st, ui, true));
                        });
                    });
                    return;
                }
                ui.col(m().fill().pad2(SIDE, 0.0), Arr::Start, MID, |ui| {
                    ui.stack(m().weight(1.0).fill_w(), Al::TL, |ui| if p == Pane::Queue { crate::queue_panel::queue_panel(st, ui) } else { crate::lyrics::lyrics_pane(st, ui, song) });
                    if !compact {
                        ui.gap_h(16.0);
                        ui.col(m().max_w(MAX_W), Arr::Start, MID, |ui| actions(st, ui, true));
                    }
                });
            });
        });
        if !cfg::HIDE_PLAYER_HANDLE.on() {
            ui.space(m().offset(0.0, 8.0).size2(38.0, 5.0).lift(2.0, r(3.0)).then(additive(m().clip(r(3.0)))).bg(white(0.70)));
        }
    });
}

// ---- The picture ----

const EASE: Ease = Ease::Cubic(0.215, 0.61, 0.355, 1.0);
fn artwork(st: &mut State, ui: &mut Ui, song: &Song, flight: Option<Flight>) {
    let id = ui.id();
    // On its way it is drawn over everything, by the sheet.
    let place = ui.remember(|| (0f32, None::<Bounds>));
    let rest = ui.rect(id).map(|b| { let y = place.get().0; Bounds(b.0, b.1 - y, b.2, b.3 - y) });
    place.set((st.full.down.value, rest));
    let flies = flight.zip(rest);
    let sideways = ui.remember(|| false);
    let d = ui.drag_on(id);
    let panel = st.full.pane != Pane::Main;
    if d.started { sideways.set(d.total.0.abs() > d.total.1.abs() && st.full.pane != Pane::Queue && st.begin_slide(song)) }
    let mut to = 0.0;
    if (d.on || d.ended) && sideways.get() {
        if d.on { to = d.total.0 * 0.35; st.slide_by(d.total.0) } else { st.end_slide(d.total.0, 72.0 * ui.dp, ui.now) }
    } else if d.on || d.ended {
        pull_sheet(st, ui, &d);
    }
    let now = ui.now;
    st.full.swipe.to(to, spring_px(1.0, 400.0), now);
    let x = ui.run(&mut st.full.swipe);
    let scale = ui.anim(if !st.player.playing { 0.88 } else if st.full.scrub.is_some() { 0.94 } else { 1.0 }, tween_with(500.0, EASE));
    let c = ui.click_if(panel);
    let url = song.art(PLAYER_ART);
    let px = ui.rect(id).map_or(800.0, |b| b.w().max(b.h()));
    let there = ui.images.get(&url, px).is_some();
    let whole = ui.anim_on(hash((id, &url, "whole")), if there { 1.0 } else { 0.0 }, tween(250.0)) >= 1.0;
    let moved = Layer { sx: scale, sy: scale, tx: x, ..Layer::default() };
    if let Some((f, rest)) = flies {
        let at = f.at(rest);
        let scale = 1.0 + (scale - 1.0) * f.t;
        st.full.flying = Some(Sleeve { at, card: at, url: url.clone(), px, corner: f.corner(10.0), lift: 14.0 * f.t, scale, shift: (x * f.t, 0.0), alpha: 1.0, note: 1.0, foot: (0.0, 0.0), clip: None, rests: false });
    }
    ui.stack(m().fill().place(id).layer(moved).hit(id, hit::DRAG).tap_plain(&c).alpha(if flies.is_some() { 0.0 } else { 1.0 }), Al::TL, |ui| {
        let sleeve = m().fill().when(there, |m| m.lift(14.0, r(10.0)).layer(Layer { keep: if whole { hash((&url, "sleeve")) } else { 0 }, ..Layer::default() })).clip(r(10.0)).bg(BLACK.a(0.18));
        ui.stack(sleeve, Al::C, |ui| {
            if !there { ui.icon(m().fill_wf(0.36).fill_hf(0.36), &BC_MUSIC_NOTE, WHITE.a(0.35)) }
            ui.image(m().fill(), &url, px, Fit::Crop);
        });
        if let Some(c) = st.song_clip(song) {
            let going = st.player.playing && !st.full.down.running && !st.full.closing;
            crate::clips::show(st, ui, m().fill().clip(r(10.0)), &c, going, 0.0);
        }
        if !panel { ui.col(m().at(Al::BC).pad2(10.0, 8.0), Arr::Start, MID, |ui| sleeve_foot(st, ui)); }
    });
    if c.clicked { st.set_pane(Pane::Main) }
}
/// What stands at the foot of the picture.
pub fn sleeve_foot(st: &mut State, ui: &mut Ui) {
    if cfg::NERD_STATS.on() { nerd_stats(st, ui) }
    best_part(st, ui);
}
fn nerd_stats(st: &State, ui: &mut Ui) {
    format_line(st, ui);
    if !cfg::AUTOMIX.on() { return }
    let said = if st.player.shared { tr(s::AUTOMIX_STOPPED_IN_PARTY).to_string() }
        else if st.player.song().is_some_and(|s| s.video_origin) { tr(s::AUTOMIX_NOT_SUPPORTED_VIDEO).to_string() }
        else {
            let name = |k: Known| tr(match k { Known::Analysed => s::ANALYSIS_COMPLETE, Known::Refining => s::ANALYSIS_REFINING, Known::Analysing => s::ANALYSIS_IN_PROGRESS, Known::Waiting => s::WAITING, Known::Failed => s::FAILED });
            let (a, b) = st.player.sound.known;
            trf(s::AUTOMIX_ANALYSIS_STATUS, &[&name(a), &name(b)])
        };
    let style = ui.theme.t.label_small.center();
    ui.text(shaded(m()), said, style.c(WHITE.a(0.5)).lines(2));
}

/// The part of a song people play most.
#[derive(Default)]
pub struct Best { song: String, since: f64, heat: Option<Option<bcore::best::Heat>>, at: Option<Option<i64>>, heard: bool }
impl State {
    /// Finds out where the best part of the song is.
    pub fn follow_best(&mut self) {
        let Some(song) = self.player.song().filter(|_| cfg::SHOW_BEST_PART.on()) else { return };
        if self.best.song != song.id {
            self.best = Best { song: song.id.clone(), since: self.now, ..Best::default() };
            if song.is_local() || !bcore::stream::is_video_id(&song.id) { self.best.heat = Some(None) } else {
                let (id, tasks) = (song.id.clone(), self.tasks.clone());
                tasks.run(move || (bcore::best::heat(&id, &cfg::dir().join("replay_heatmaps.json")), id), |st, (h, id)| if st.best.song == id { st.best.heat = Some(h) });
            }
        }
        if self.best.at.is_some() { return }
        let Some(heat) = &self.best.heat else { return };
        // The words tell where a line begins, and where the chorus is. They aren't waited for for long.
        let words = &self.words;
        if words.song == song.id && words.looking && self.now - self.best.since < 6.0 { return }
        let lines: Vec<(i64, String)> = if words.synced && words.song == song.id { words.lines.iter().filter(|l| l.at >= 0 && !l.text.trim().is_empty()).map(|l| (l.at, l.text.clone())).collect() } else { vec![] };
        self.best.at = Some(bcore::best::part(heat.as_ref(), &lines, song.ms() as i64));
    }
}
/// A button that goes to the best part, for as long as it is still to come.
fn best_part(st: &mut State, ui: &mut Ui) {
    if !cfg::SHOW_BEST_PART.on() { return }
    let at = st.best.at.flatten().filter(|_| st.player.song().is_some_and(|s| s.id == st.best.song));
    let now = (st.player.at() * 1000.0) as i64;
    if let Some(at) = at {
        if (at - 400..=at + 20_000).contains(&now) { st.best.heard = true }
        else if st.player.moving() && now < at { ui.at_time(ui.now + (at - 390 - now).max(0) as f64 / 1000.0 / st.player.sound.speed().max(0.1)) }
    }
    let on = at.is_some_and(|at| now < at - 400) && !st.best.heard && !st.player.sound.smart;
    const FADE: f32 = 280.0;
    let come = Tr::fade(tween_after(FADE, FADE / 2.0)).and_grow(true, true, Al::BC, tween(FADE));
    let go = Tr::fade(tween(FADE)).and_grow(true, true, Al::BC, tween_after(FADE, FADE / 2.0));
    let covered = st.full.drawer.is_some() || st.menu_open() || st.mix_view.open;
    ui.visible(on, m(), come, go, |ui| {
        let c = ui.click();
        let slab = rgb(0x1C1C1E);
        let mods = m().clip(PILL);
        let mods = if cfg::REDUCE_BLUR.on() || covered { mods.bg(slab.a(0.72)) } else { mods.frost(Frost::live(24.0, slab.a(0.38)).shape(PILL)) };
        ui.stack(m().pad4(0.0, 8.0, 0.0, 0.0), Al::TL, |ui| {
            ui.stack(mods.tap(&c), Al::TL, |ui| {
                let disc = if chrome() { rgb(0x999999).a(0.45 * (1.0 - DROP)) } else { WHITE.a(0.18) };
                ui.space(vibrant(m().match_parent()).bg(disc));
                ui.space(m().match_parent().draw(|d| {
                    let mut p = stroke(WHITE, d.dp, false);
                    p.set_shader(gradient(Way::Linear((0.0, 0.0).into(), (0.0, d.h).into()), &[(0.0, WHITE.a(0.42)), (1.0, WHITE.a(0.14))]));
                    let half = d.dp / 2.0;
                    d.c.draw_round_rect(d.rect().with_inset((half, half)), d.h / 2.0 - half, d.h / 2.0 - half, &p);
                }));
                ui.row(m().pad4(12.0, 7.0, 15.0, 7.0), Arr::Start, MID, |ui| {
                    ui.icon(m().size(15.0), &BC_MUSIC_NOTE, WHITE);
                    ui.gap_w(6.0);
                    ui.text(m(), tr(s::BEST_PART), ui.theme.t.label_large.w(700).c(WHITE).one());
                });
            });
        });
        if c.clicked { if let Some(at) = at { st.best.heard = true; st.seek(at as f64 / 1000.0) } }
    });
}
fn format_line(st: &State, ui: &mut Ui) {
    let Some(f) = &st.player.sound.format else { return };
    let mut parts: Vec<String> = vec![];
    parts.extend(f.name());
    if let Some(b) = f.bits { parts.push(trf(s::BIT_DEPTH, &[&b])) }
    if let Some(h) = f.rate { parts.push(if h >= 1_000_000 { format!("{} MHz", h as f64 / 1e6) } else { format!("{:.1} kHz", h as f32 / 1000.0) }) }
    if let Some(k) = f.kbps { parts.push(format!("{k} kbps")) }
    if let Some(n) = f.channels { parts.push(match n { 1 => tr(s::MONO).into(), 2 => tr(s::STEREO).into(), n => trf(s::CHANNEL_COUNT, &[&n]) }) }
    let style = ui.theme.t.label_small.center();
    if !parts.is_empty() { ui.text(shaded(m()), parts.join(" · "), style.c(WHITE.a(0.65)).one()); }
}

// ---- The controls ----

fn main_pane(st: &mut State, ui: &mut Ui, song: &Song, compact: bool, under: bool) {
    ui.col(m().max_w(MAX_W).fill_w(), Arr::Start, START, |ui| {
        if !cfg::HIDE_SONG_STATUS.on() && !under {
            origin(st, ui, song);
            ui.gap_h(if compact { 4.0 } else { 8.0 });
        }
        title_row(st, ui, song, None);
        ui.gap_h(if compact { 2.0 } else { 10.0 });
        if cfg::SYNCED_LYRICS.on() && !cfg::HIDE_LYRICS_PREVIEW.on() && !under { crate::lyrics::strip(st, ui, song) }
        scrubber(st, ui);
        ui.gap_h(if compact { 0.0 } else { 8.0 });
        transport(st, ui, compact);
        if !cfg::HIDE_VOLUME_BAR.on() && !under {
            ui.gap_h(if compact { 0.0 } else { 12.0 });
            volume(st, ui);
        }
    });
}
/// What the song is played from.
pub fn origin(st: &mut State, ui: &mut Ui, song: &Song) {
    let by = st.party.playback.started_by_name.as_ref().filter(|n| st.party.inside() && !n.trim().is_empty());
    let text = match &song.radio {
        _ if by.is_some() => trf(s::PLAYED_BY, &[by.unwrap()]),
        Some(r) => trf(s::PLAYING_RADIO, &[r]),
        None => trf(s::PLAYING_FROM, &[&song.source.as_deref().or(song.album.as_deref()).unwrap_or(tr(s::QUEUE))]),
    };
    let c = ui.click();
    let style = ui.theme.t.label_small.c(WHITE.a(if chrome() { FULL } else { 1.0 })).one();
    ui.stack(additive(m()).tap(&c).pad2(0.0, 2.0), Al::TL, |ui| { ui.text(shaded(m()), text, style); });
    if c.clicked { if song.source_type == Some(SourceType::Queue) { st.set_pane(Pane::Queue) } else { st.open_source(song) } }
}
/// A 34 dp round button without a disc behind it.
fn glyph(ui: &mut Ui, icon: &'static Icon, size: f32) -> Click {
    let c = ui.click();
    ui.stack(m().size(34.0).place(c.id).clip(CIRCLE).tap_plain(&c), Al::C, |ui| {
        ui.crossfade(Same(icon), m(), 180.0, |ui, i| ui.icon_sized(i.0, size, WHITE));
    });
    c
}
/// An icon told apart by where it is kept.
#[derive(Clone, Copy)]
struct Same(&'static Icon);
impl PartialEq for Same { fn eq(&self, o: &Same) -> bool { std::ptr::eq(self.0, o.0) } }

/// `tall`: as the tall player has it, how far shrunk to its heading.
pub fn title_row(st: &mut State, ui: &mut Ui, song: &Song, tall: Option<f32>) {
    ui.row(m().fill_w(), Arr::Start, MID, |ui| {
        let id = ui.id();
        st.full.slide.look(ui, song);
        let layers = st.full.slide.layers(song);
        if let Some(b) = ui.rect(id) { st.full.slide.width = b.w() }
        let mut did = None;
        let small = Layer { origin: (0.0, 0.5), ..Layer::scale(1.0 - 0.2 * tall.unwrap_or(0.0)) };
        ui.stack(additive(m().weight(1.0).layer(small)).place(id).clip_box(), Al::TL, |ui| for (s, x) in &layers {
            let s = if key(s) == key(song) { song } else { s };
            ui.key(key(s), |ui| {
                let mods = m().fill_w().add(Mod::Slide((0.0, 0.0), (*x, 0.0)));
                ui.col(mods, Arr::Start, START, |ui| if let Some(d) = names(st, ui, s, tall.is_some()) { did = Some(d) });
            });
        });
        ui.gap_w(10.0);
        if st.signed_in() && !song.is_local() {
            if glyph(ui, if likes::liked(&song.id) { &BC_STAR_FILLED } else { &BC_STAR }, 25.0).clicked { st.toggle_like(&song.id) }
            ui.gap_w(8.0);
        }
        let c = glyph(ui, &MD_MORE_HORIZ, 25.0);
        if c.clicked { st.more_song(song.clone(), MenuFrom::Player) }
        match did {
            Some(Went::Album(id)) => {
                st.close_player();
                st.open_detail(BrowseItem { id, title: song.album.clone().unwrap_or_else(|| song.title.clone()), subtitle: song.artist.clone(), thumb: song.thumb.clone(), kind: Kind::Album });
            }
            Some(Went::Artist(a)) => { st.close_player(); st.open_artist(a.id, &a.name) }
            None => {}
        }
    });
}
enum Went { Album(String), Artist(ArtistRef) }
fn names(st: &mut State, ui: &mut Ui, s: &Song, tall: bool) -> Option<Went> {
    let t = ui.theme;
    let soft = white(0.55);
    let mut went = None;
    let title = if tall { t.t.title_large.sz(20.0) } else { t.t.title_large }.c(WHITE);
    let c = ui.click_if(s.album_id.is_some());
    let mut over = false;
    ui.row(m().clip(r(6.0)).tap(&c), Arr::Start, MID, |ui| {
        if s.explicit { explicit_badge(ui, soft); ui.gap_w(6.0) }
        over = marquee(ui, m().weight_loose(1.0), &s.title, title, 0.0, |ui| { ui.text(m(), s.title.as_str(), title.no_wrap()); });
    });
    if c.clicked { went = s.album_id.clone().map(Went::Album) }
    if !tall { ui.gap_h(2.0) }
    let of = hash((&s.artist, &s.artist_id, &s.artists));
    if st.full.credits.0 != of { st.full.credits = (of, Rc::new(artists::segments(&s.artist, &artists::complete(&s.artist, &credited(s))))) }
    let segments = st.full.credits.1.clone();
    let style = if tall { t.t.title_large.sz(20.0) } else { t.t.title_medium }.w(500).c(soft);
    if let Some(a) = credits(ui, m(), &s.artist, &segments, style, if over { STAGGER } else { 0.0 }) { went = Some(Went::Artist(a)) }
    went
}
fn credited(s: &Song) -> Vec<ArtistRef> {
    let stated: Vec<ArtistRef> = s.artists.iter().filter(|a| !a.name.trim().is_empty()).cloned().collect();
    if !stated.is_empty() { artists::record(&stated); return stated }
    s.artist_id.iter().map(|id| ArtistRef { name: s.artist.clone(), id: Some(id.clone()) }).collect()
}

/// `m:ss`, however long.
fn time(seconds: f64) -> String { let s = seconds.max(0.0) as i64; format!("{}:{:02}", s / 60, s % 60) }
pub fn scrubber(st: &mut State, ui: &mut Ui) {
    let (now, long) = (st.player.at(), st.player.length());
    let held = st.full.scrub;
    let part = held.unwrap_or(if long > 0.0 { (now / long) as f32 } else { 0.0 });
    let id = ui.id();
    if st.player.moving() && long > 0.0 && held.is_none() {
        let wide = ui.rect(id).map_or(500.0, |b| b.w() as f64);
        ui.at_time(ui.now + (long / wide).max(1.0 / 60.0).min(1.0 - now.fract() + 0.005));
    }
    let sound = &st.player.sound;
    let (mixing, window) = (sound.smart, sound.window);
    let beat = sound.beat.map(|(every, when)| Beat { every, at: ui.now - when.elapsed().as_secs_f64() });
    let p = pulse(ui, sound.mixing && cfg::AUTOMIX.on(), st.player.playing, beat);
    ui.col(m().fill_w().place(id), Arr::Start, START, |ui| {
        match thin_slider(ui, m(), part, Thin { mixing, pulse: p, window, ..Thin::default() }) {
            Slid::To(v) => st.full.scrub = Some(v),
            Slid::Done(v) => { st.full.scrub = None; if long > 0.0 { st.seek((v as f64 * long).min((long - 1.0).max(0.0))) } }
            Slid::No => {}
        }
        let style = ui.theme.t.label_medium.c(ink(0.55));
        ui.stack(m().fill_w().offset(0.0, -9.0), Al::TL, |ui| {
            let at = part as f64 * long;
            ui.row(vibrant(m().fill_w()), Arr::Between, START, |ui| {
                ui.text(m(), time(at), style);
                ui.text(m(), if cfg::SHOW_TOTAL_DURATION.on() && long > 0.0 { time(long) } else { format!("-{}", time(((long * 1000.0) as i64 - (at * 1000.0) as i64) as f64 / 1000.0)) }, style);
            });
            ui.stack(m().match_parent().alpha(1.0 - p.cover), Al::C, |ui| quality(st, ui));
            if p.cover > 0.0 {
                let style = ui.theme.t.label_medium.w(500).sz(12.5).c(white(0.85)).one();
                let c = ui.click();
                ui.text(additive(m().at(Al::C).tap_plain(&c).alpha(p.cover * p.alpha(1.0, 0.5))), tr(s::MIXING), style);
                if c.clicked { st.show_mix() }
            }
        });
    });
}
fn quality(st: &State, ui: &mut Ui) {
    let (sound, style) = (&st.player.sound, ui.theme.t.label_medium.w(500).sz(12.5));
    let better = sound.searching && !sound.format.as_ref().is_some_and(|f| f.lossless()) || st.player.loading && sound.format.is_none() && cfg::text("audio_quality", "LOSSLESS") == "LOSSLESS";
    if better {
        // It breathes for as long as something better may come.
        let half = ui.looped(1800.0, 60.0) * 2.0;
        let k = 1.0 - 0.6 * FAST_OUT_SLOW_IN.at(if half > 1.0 { 2.0 - half } else { half });
        ui.row(vibrant(m().pad2(8.0, 0.0)).alpha(k), Arr::Center, MID, |ui| {
            let tint = ink(0.45);
            ui.icon(m().size2(icon_size(&IC_LOSSLESS).0, icon_size(&IC_LOSSLESS).1), &IC_LOSSLESS, tint);
            ui.gap_w(4.0);
            ui.text(m(), tr(s::UPGRADING_QUALITY), style.c(tint).one());
        });
        return;
    }
    let Some(f) = &sound.format else { return };
    let (text, icon, size, shines) = if f.lossless() { (tr(if f.hi_res() { s::HI_RES_LOSSLESS } else { s::LOSSLESS }), &IC_LOSSLESS, None, true) }
        else if f.atmos() { ("Dolby Atmos", &IC_DOLBY_ATMOS, None, true) }
        else if f.kbps.unwrap_or(0) >= 256 { (tr(s::HIGH_QUALITY), &MD_HEADPHONES, Some(13.0), false) }
        else { return };
    let mods = m().pad2(8.0, 0.0);
    ui.row(if shines { additive(mods) } else { vibrant(mods) }, Arr::Center, MID, |ui| {
        let tint = if shines { white(0.7) } else { ink(0.45) };
        match size { Some(z) => ui.icon_sized(icon, z, tint), None => ui.icon(m().size2(icon_size(icon).0, icon_size(icon).1), icon, tint) }
        ui.gap_w(4.0);
        if shines { shine(ui, m(), text, style) } else { ui.text(m(), text, style.c(tint).one()); }
    });
}
/// How large the drawables that say so are shown.
fn icon_size(i: &'static Icon) -> (f32, f32) { if std::ptr::eq(i, &IC_LOSSLESS) { (15.0, 8.0) } else { (13.0, 9.0) } }

pub fn transport(st: &mut State, ui: &mut Ui, compact: bool) {
    let (size, touch, skip) = if compact { (58.0, 76.0, 44.0) } else { (74.0, 92.0, 53.0) };
    let q = &st.player.queue;
    let free = !st.player.locked;
    let back = free && (q.index > 0 || st.player.at() > 10.0);
    let ahead = free && st.has_next();
    let seen = |ui: &mut Ui, on: bool| WHITE.a(ui.anim(if on { 1.0 } else { 0.3 }, SPRING));
    let (a, b) = (seen(ui, back), seen(ui, ahead));
    ui.row(m().fill_w(), Arr::Around, MID, |ui| {
        if skip_button(ui, m(), 53.0, skip, 0.85, Some(60.0), a, true, back).clicked { st.previous() }
        if st.player.loading {
            ui.stack(m().size(touch), Al::C, |ui| spinner(ui, m().size(if compact { 30.0 } else { 38.0 }), 3.0, WHITE));
        } else if big_play_button(ui, m(), touch, size, WHITE, st.player.playing).clicked { st.toggle_play() }
        if skip_button(ui, m(), 53.0, skip, 0.85, Some(60.0), b, false, ahead).clicked { st.next() }
    });
}
pub fn volume(st: &mut State, ui: &mut Ui) {
    let f = &mut st.full;
    if !f.volume_held { let to = st.player.volume; f.volume.to(to, tween(220.0), ui.now) }
    let v = ui.run(&mut f.volume);
    let tint = ink(0.5);
    ui.row(m().fill_w(), Arr::Start, MID, |ui| {
        ui.icon(vibrant(m().size(20.0)), &MD_VOLUME_DOWN, tint);
        ui.gap_w(10.0);
        match thin_slider(ui, m().weight(1.0), v, Thin { idle: 6.0, active: 10.0, ..Thin::default() }) {
            Slid::To(v) => { st.full.volume.snap(v); st.full.volume_held = true; if st.player.volume != v { st.set_volume(v) } }
            Slid::Done(v) => { st.full.volume.snap(v); st.full.volume_held = false; st.set_volume(v) }
            Slid::No => {}
        }
        ui.gap_w(10.0);
        ui.icon(vibrant(m().size(20.0)), &MD_VOLUME_UP, tint);
    });
}

// ---- The row under them ----

fn pill(segments: f32) -> f32 { 64.0 * segments + segments - 1.0 }
/// The icon of what is played on.
fn output(st: &State) -> (&'static Icon, f32) {
    if st.player.far.is_some() { return (&SF_PHONE, 23.0) }
    match output_device(st).map(|d| d.kind) {
        None | Some(sink::Kind::Speaker) => (&IC_OUTPUT_SPEAKER, 23.0),
        Some(sink::Kind::Display) => (&MD_TV, 21.0),
        Some(_) => (&MD_HEADPHONES, 23.0),
    }
}
/// The device that was chosen, unless it is the system's own choice.
pub fn output_device(st: &State) -> Option<&sink::Device> {
    let id = cfg::get("audio_device").filter(|d| !d.is_empty())?;
    st.full.devices.iter().find(|d| d.id == id)
}
pub fn actions(st: &mut State, ui: &mut Ui, caption: bool) {
    let inside = st.party.inside();
    let party = cfg::SHOW_LISTEN_TOGETHER.on() || inside;
    let k = ui.anim(if party { 0.0 } else { 1.0 }, tween(220.0));
    let place: Measure = Rc::new(move |ui, kids, con| {
        let dp = ui.dp;
        let inset = |n: f32| ((con.maxw - (ACTION * 2.0 + pill(n)) * dp) / 4.0).max(0.0);
        let (wide, near) = (inset(3.0).round(), ((inset(2.0) - inset(3.0)) * k).round());
        let h = (ACTION * dp).round();
        for (i, &n) in kids.iter().enumerate() {
            let s = ui.measure(n, Con::max(con.maxw, INF));
            ui.nodes[n].x = match i { 0 => wide + near, 1 => ((con.maxw - s.0) / 2.0).round(), _ => con.maxw - wide - near - s.0 };
            ui.nodes[n].y = ((h - s.1) / 2.0).round();
        }
        (con.maxw, h)
    });
    ui.custom(m().fill_w(), place, |ui| {
        if bottom_glyph(ui, &BC_LYRICS_QUOTE, 26.0, st.full.pane == Pane::Lyrics, false).clicked { st.toggle_pane(Pane::Lyrics) }
        let (icon, size) = output(st);
        if party {
            ui.row(m().h(ACTION).clip(CIRCLE).bg(WHITE.a(0.12)), Arr::Start, MID, |ui| {
                if segment(ui, icon, size, true, None) { st.open_output() }
                ui.space(m().w(1.0).fill_h().bg(WHITE.a(0.20)));
                if segment(ui, &MD_PERSON, 22.0, false, inside.then(|| st.party.members.len())) { if inside { st.open_members() } else { st.open_party() } }
            });
        } else if bottom_glyph(ui, icon, size * 26.0 / 23.0, false, false).clicked { st.open_output() }
        queue_glyph(st, ui);
    });
    if caption {
        ui.gap_h(18.0);
        ui.stack(m().fill_w().h(20.0), Al::TC, |ui| {
            let name = if inside { crate::party::jam_name(&st.party) } else if let Some(n) = st.far_name() { trf(s::CONNECT_PLAYING_ON, &[&n]) } else { output_device(st).map_or_else(|| tr(s::D_SYSTEM_DEFAULT).to_string(), |d| d.name.clone()) };
            let c = ui.click();
            let style = ui.theme.t.label_small.center().c(white(0.55)).one();
            ui.text(additive(m().fill_wf(0.65)).tap(&c), name, style);
            if c.clicked { if inside { st.open_members() } else { st.open_output() } }
        });
    }
}
#[track_caller]
fn segment(ui: &mut Ui, icon: &'static Icon, size: f32, bright: bool, count: Option<usize>) -> bool {
    let c = ui.click();
    let mods = m().size2(64.0, ACTION);
    let lit = count.is_some();
    ui.stack(if bright { mods } else { additive(mods) }.when(lit, |m| m.bg(WHITE.a(0.14))).tap_plain(&c), Al::C, |ui| {
        let tint = if bright { ink(0.75) } else if !lit { white(0.75) } else { WHITE.a(if chrome() { FULL } else { 1.0 }) };
        let mods = if bright { vibrant(m()) } else { m() };
        ui.row(m(), Arr::Gap(4.0), MID, |ui| {
            ui.swap(Same(icon), mods, Al::C, |_, _| (Tr::fade(tween(200.0)), Tr::fade(tween(200.0))), |ui, i| ui.icon_sized(i.0, size, tint));
            if let Some(n) = count { let style = ui.theme.t.body_medium.sz(13.0).w(700); ui.text(m(), n.to_string(), style.c(tint)); }
        });
    });
    c.clicked
}
/// A glyph of the row; lit up, it is cut out of a tile. `within` when what holds it does the blending.
#[track_caller]
fn bottom_glyph(ui: &mut Ui, icon: &'static Icon, size: f32, lit: bool, within: bool) -> Click {
    let c = ui.click();
    let tile = ink(0.62);
    let mods = m().size(ACTION);
    let mods = if !lit { mods } else {
        let apart = Layer { apart: true, ..Layer::default() };
        if within || !chrome() { mods.layer(apart) } else { vibrant(mods) }.draw_with(move |d, content| {
            content();
            let (side, corner) = (35.0 * d.dp, 7.0 * d.dp);
            let mut p = fill(tile);
            p.set_blend_mode(BlendMode::SrcOut);
            d.c.draw_round_rect(sk::Rect::from_xywh((d.w - side) / 2.0, (d.h - side) / 2.0, side, side), corner, corner, &p);
        })
    };
    ui.stack(mods.tap_plain(&c), Al::C, |ui| {
        let glyph = m().size(size);
        ui.icon(if lit || within { glyph } else { vibrant(glyph) }, icon, if lit { WHITE } else { ink(0.75) });
    });
    c
}
const BADGE: f32 = 17.0;
const BADGE_IN: f32 = 4.0;
/// A soft disc in the queue's corner, or a hole for what goes there.
fn disc(d: &D, shown: f32, low: bool, hole: bool) {
    if shown <= 0.0 { return }
    let (rad, inset) = ((BADGE * d.dp).round() / 2.0, (BADGE_IN * d.dp).round());
    let at = (d.w - inset - rad, if low { d.h - inset - rad } else { inset + rad });
    let rad = rad * (0.8 + 0.2 * shown);
    let c = if hole { BLACK.a(shown) } else { WHITE.a(0.08 * shown) };
    let mut p = fill(WHITE);
    p.set_shader(gradient(Way::Radial(at.into(), rad), &[(0.0, c), (0.92, c), (1.0, c.a(0.0))]));
    if hole { p.set_blend_mode(BlendMode::DstOut); }
    d.c.draw_circle(at, rad, &p);
}
fn queue_glyph(st: &mut State, ui: &mut Ui) {
    let open = st.full.pane == Pane::Queue;
    let top = match st.player.repeat { Repeat::One => Some(&BC_QUEUE_REPEAT_ONE), _ if st.player.shuffled() => Some(&BC_QUEUE_SHUFFLE), Repeat::All => Some(&BC_QUEUE_REPEAT), Repeat::Off => None };
    let auto = st.goes_on();
    let a = ui.anim(if !open && top.is_some() { 1.0 } else { 0.0 }, tween(180.0));
    let b = ui.anim(if !open && auto { 1.0 } else { 0.0 }, tween(180.0));
    let any = top.is_some() || auto;
    let mods = m().when(any, |m| m.draw(move |d| { if top.is_some() { disc(d, a, false, false) } if auto { disc(d, b, true, false) } }));
    let mods = if !any { mods } else if chrome() { vibrant(mods) } else { mods.layer(Layer { apart: true, ..Layer::default() }) };
    ui.stack(mods, Al::TL, |ui| {
        if bottom_glyph(ui, &BC_QUEUE, 26.0, open, any).clicked { st.toggle_pane(Pane::Queue) }
        for (icon, shown, low) in [(top, a, false), (auto.then_some(&BC_INFINITY), b, true)] {
            let Some(icon) = icon else { continue };
            ui.stack(m().match_parent().draw(move |d| disc(d, shown, low, true)).pad4(0.0, if low { 0.0 } else { BADGE_IN }, BADGE_IN, if low { BADGE_IN } else { 0.0 }), if low { Al::BR } else { Al::TR }, |ui| {
                let l = Layer { alpha: shown, ..Layer::scale(0.8 + 0.2 * shown) };
                ui.stack(m().size(BADGE).layer(l), Al::C, |ui| ui.icon_sized(icon, 13.0, ink(0.95)));
            });
        }
    });
}

// ---- Pulling the next song in ----

#[derive(Clone, Copy, PartialEq, Default)]
enum Stage { #[default] Rest, Held, Back, Gone, Sent(f64) }
/// The names moving aside for a neighbour's while the picture is swiped.
struct Slide { stage: Stage, from: Option<Song>, next: Option<Song>, previous: Option<Song>, ahead: bool, x: Anim, width: f32 }
impl Default for Slide {
    fn default() -> Slide { Slide { stage: Stage::Rest, from: None, next: None, previous: None, ahead: true, x: Anim::new(0.0), width: 0.0 } }
}
/// Who comes in from that side: the queue goes round.
fn neighbour(q: &Queue, next: bool) -> Option<Song> {
    let n = q.songs.len();
    let i = if next { (q.index + 1) % n.max(1) } else { (q.index + n.max(1) - 1) % n.max(1) };
    q.songs.get(i).filter(|s| q.current().is_some_and(|c| key(c) != key(s))).cloned()
}
impl Slide {
    fn clear(&mut self) { *self = Slide { width: self.width, ..Slide::default() } }
    fn other(&self) -> Option<&Song> { if self.ahead { self.next.as_ref() } else { self.previous.as_ref() } }
    fn by(&mut self, total: f32) {
        if self.stage != Stage::Held || self.width <= 0.0 { return }
        self.ahead = total < 0.0;
        self.x.snap(if self.other().is_some() { (total / self.width).clamp(-1.0, 1.0) } else { 0.0 });
    }
    fn settle(&mut self, stage: Stage, to: f32, now: f64) {
        self.stage = stage;
        self.x.launch(to, 0.0, tween_with(280.0, LINEAR_OUT_SLOW_IN), now);
    }
    /// Forgets about it when another song plays than was swiped to, and moves on.
    fn look(&mut self, ui: &mut Ui, song: &Song) {
        let Some(from) = &self.from else { return };
        let k = key(song);
        if k != key(from) { return self.clear() }
        ui.run(&mut self.x);
        match self.stage {
            Stage::Back if !self.x.running => self.clear(),
            Stage::Sent(until) => if ui.now >= until { self.settle(Stage::Back, 0.0, ui.now); ui.animate() } else { ui.at_time(until) },
            _ => {}
        }
    }
    /// The names to show and how far aside each is, in widths.
    fn layers(&self, song: &Song) -> Vec<(Song, f32)> {
        let Some(from) = self.from.as_ref().filter(|f| key(f) == key(song)) else { return vec![(song.clone(), 0.0)] };
        let mut all = vec![(from.clone(), self.x.value)];
        if let Some(o) = self.other().filter(|_| self.x.value != 0.0 || self.x.running) { all.push((o.clone(), self.x.value + if self.ahead { 1.0 } else { -1.0 })) }
        all
    }
}
impl State {
    pub fn begin_slide(&mut self, song: &Song) -> bool {
        if self.full.slide.stage == Stage::Gone { return false }
        let free = !self.player.locked;
        let next = neighbour(&self.player.queue, true).filter(|_| free && self.has_next());
        let previous = neighbour(&self.player.queue, false).filter(|_| free && self.player.at() <= 10.0);
        let s = &mut self.full.slide;
        s.clear();
        (s.stage, s.from, s.next, s.previous) = (Stage::Held, Some(song.clone()), next, previous);
        true
    }
    pub fn slide_by(&mut self, total: f32) { self.full.slide.by(total) }
    pub fn end_slide(&mut self, total: f32, far: f32, now: f64) {
        let s = &mut self.full.slide;
        if s.stage != Stage::Held { return }
        if total.abs() < far || self.player.locked {
            s.settle(Stage::Back, 0.0, now);
            if self.player.locked && total.abs() >= far { self.notify(tr(s::LISTEN_TOGETHER_HOST_ONLY_NOTICE)) }
            return;
        }
        s.ahead = total < 0.0;
        if s.other().is_some() { return s.settle(Stage::Gone, if total < 0.0 { -1.0 } else { 1.0 }, now) }
        s.settle(Stage::Back, 0.0, now);
        if total < 0.0 { self.next() } else { self.previous() }
    }
    /// Skips once the names have slid over.
    pub fn slide_done(&mut self) {
        let s = &mut self.full.slide;
        if s.stage != Stage::Gone || s.x.running { return }
        s.stage = Stage::Sent(self.now + 1.0);
        if s.ahead { self.next() } else { self.previous() }
    }
    pub fn has_next(&self) -> bool { self.player.queue.has_next() || self.player.repeat == Repeat::All }
}
