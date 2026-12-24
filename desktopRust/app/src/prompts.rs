//! What is asked over everything else: which artist is meant, what is known of a song, which playlists to
//! add to, and what one is to be called.
use crate::icons::*;
use crate::lists::Added;
use crate::parts::*;
use crate::state::*;
use crate::strings::*;
use bcore::model::*;
use bcore::songinfo::{self, SongInfo};
use bcore::yt;
use kit::*;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};

/// The colour of what is under a question.
const DIM: f32 = 0.6;
const SIDE: f32 = 22.0;
const FIELD: Shape = r(11.0);

#[derive(Clone)]
pub enum What {
    Artists(Song),
    Info(Song),
    /// Which playlists songs go into; with no songs, a new playlist. The title is for songs that are an album's.
    Lists { songs: Vec<Song>, title: Option<String>, new: bool },
    Rename { page: String, title: String },
    /// Whether to throw away the songs kept for later.
    ClearCache,
    Party(crate::party::Sheet),
}
/// What is done once a sheet has gone.
type After = Box<dyn FnOnce(&mut State)>;
pub struct Prompt {
    id: u64,
    what: What,
    /// How much of it is there: 0 when it has gone.
    p: Anim,
    dim: Anim,
    drag: Anim,
    begun: bool,
    shut: bool,
    after: Option<After>,
    name: Var<Edit>,
    find: Var<Edit>,
    list: Var<ListState>,
    chosen: HashSet<String>,
    creating: bool,
    privacy: Privacy,
    info: Option<SongInfo>,
}
impl Prompt {
    fn sheet(&self) -> bool { matches!(self.what, What::Lists { .. } | What::Rename { .. } | What::Party(_)) }
    fn shut(&mut self, after: Option<After>) { if !self.shut { (self.shut, self.after) = (true, after) } }
}
impl State {
    pub fn prompt(&mut self, what: What) {
        let id = bcore::text::random();
        let (mut creating, mut name) = (false, Edit::default());
        match &what {
            What::Lists { new, .. } => { creating = *new; if self.signed_in() { self.load_playlists() } }
            What::Rename { title, .. } => name.set(title),
            What::Info(_) => self.learn_info(id, &what),
            What::Artists(_) | What::ClearCache | What::Party(_) => {}
        }
        self.prompts.push(Prompt {
            id, what, p: Anim::new(0.0), dim: Anim::new(0.0), drag: Anim::new(0.0), begun: false, shut: false, after: None, name: Var::new(name), find: Var::default(), list: Var::default(),
            chosen: HashSet::new(), creating, privacy: Privacy::Private, info: None,
        });
    }
    fn learn_info(&self, id: u64, what: &What) {
        let What::Info(song) = what else { return };
        let song = song.clone();
        self.tasks.run(move || songinfo::look_up(&song), move |st, i| if let Some(p) = st.prompts.iter_mut().find(|p| p.id == id) { p.info = Some(i) });
    }
    pub fn show_info(&mut self, song: Song) { self.prompt(What::Info(song)) }
    pub fn new_playlist(&mut self) { self.prompt(What::Lists { songs: vec![], title: None, new: true }) }
    pub fn add_to_playlist(&mut self, songs: Vec<Song>, title: Option<String>) { if !songs.is_empty() { self.prompt(What::Lists { songs, title, new: false }) } }
    /// The sheet about a party that is open: this one from now on.
    pub fn party_sheet(&mut self, to: crate::party::Sheet) {
        match self.prompts.iter_mut().find(|p| !p.shut && matches!(p.what, What::Party(_))) { Some(p) => p.what = What::Party(to), None => self.prompt(What::Party(to)) }
    }
    pub fn party_sheet_open(&self) -> bool { self.prompts.iter().any(|p| !p.shut && matches!(p.what, What::Party(_))) }
    pub fn shut_party_sheet(&mut self) { for p in &mut self.prompts { if matches!(p.what, What::Party(_)) { p.shut(None) } } }
    /// Goes back within what is asked, or away from it. False when nothing is.
    pub fn prompt_back(&mut self) -> bool {
        let Some(p) = self.prompts.iter_mut().rfind(|p| !p.shut) else { return false };
        if p.creating && matches!(p.what, What::Lists { new: false, .. }) { p.creating = false } else { p.shut(None) }
        true
    }
}

pub fn prompts(st: &mut State, ui: &mut Ui) {
    let mut all = std::mem::take(&mut st.prompts);
    for p in &mut all { ui.key(p.id, |ui| one(st, ui, p)) }
    let mut done = vec![];
    all.retain_mut(|p| {
        let there = !p.shut || p.p.running || p.p.value > 0.001;
        if !there { done.extend(p.after.take()) }
        there
    });
    // Something may have asked something else meanwhile.
    all.append(&mut st.prompts);
    st.prompts = all;
    for f in done { f(st); ui.animate() }
}
fn one(st: &mut State, ui: &mut Ui, p: &mut Prompt) {
    if !p.begun {
        // Seen from the next frame on: the first is the slowest.
        p.begun = true;
        ui.animate();
    } else {
        let to = if p.shut { 0.0 } else { 1.0 };
        let (move_, dim) = match (p.sheet(), p.shut) {
            (true, false) => (spring_px(0.9, 700.0), spring(1.0, 1600.0)),
            (true, true) => (spring_px(1.0, 3800.0), spring(1.0, 1600.0)),
            (false, on) => (tween(if on { 100.0 } else { 150.0 }), tween(if on { 100.0 } else { 150.0 })),
        };
        let of = |s: Spec| if ui.still { Spec::Snap } else { s };
        let (a, b, now) = (of(move_), of(dim), ui.now);
        p.p.to(to, a, now);
        p.dim.to(to, b, now);
    }
    let (on, dim) = (ui.run(&mut p.p), ui.run(&mut p.dim));
    if p.sheet() { return sheet(st, ui, p, on, dim) }
    let back = ui.click_if(!p.shut);
    let plain = matches!(p.what, What::ClearCache);
    ui.stack(m().fill().bg(BLACK.a(DIM * dim.clamp(0.0, 1.0))).block().tap_plain(&back), Al::C, |ui| {
        let grow = 0.94 + 0.06 * on;
        let look = Layer { alpha: on.clamp(0.0, 1.0), sx: grow, sy: grow, ..Layer::default() };
        let mods = if plain { m().range_w(280.0, 560.0).layer(look).clip(r(28.0)).bg(if ui.theme.dark { rgb(0x2B2930) } else { rgb(0xECE6F0) }) } else { m().w(270.0).layer(look).clip(r(14.0)).bg(ui.theme.surface) };
        ui.col(mods.block(), Arr::Start, START, |ui| match p.what.clone() {
            What::Artists(song) => artists(st, ui, p, &song),
            What::Info(song) => info(st, ui, p, &song),
            What::ClearCache => clear_cache(ui, p),
            _ => {}
        });
    });
    if back.clicked { p.shut(None) }
}

// ---- Small ones, in the middle ----

fn rule(ui: &mut Ui, left: f32) { let c = ui.theme.on_surface.a(0.14); ui.space(m().fill_w().pad4(left, 0.0, 0.0, 0.0).h(0.5).bg(c)) }
/// One of the answers along the bottom.
fn answer(ui: &mut Ui, label: &str, strong: bool) -> bool {
    let t = ui.theme;
    let c = ui.click();
    ui.stack(m().fill_w().h(44.0).bg(t.on_surface.a(if c.pressed { 0.09 } else { 0.0 })).tap_plain(&c), Al::C, |ui| {
        ui.text(m(), label, t.t.body_large.sz(17.0).w(if strong { 600 } else { 400 }).c(t.primary));
    });
    c.clicked
}
fn clear_cache(ui: &mut Ui, p: &mut Prompt) {
    let t = ui.theme;
    ui.col(m().pad(24.0), Arr::Start, START, |ui| {
        ui.text(m().pad4(0.0, 0.0, 0.0, 16.0), tr(s::CLEAR_SONG_CACHE_TITLE), t.t.headline_small.c(t.on_surface));
        ui.text(m().pad4(0.0, 0.0, 0.0, 24.0), tr(s::CLEAR_SONG_CACHE_WARNING), t.t.body_medium.c(t.on_surface_variant));
        ui.row(m().fill_w().pad2(0.0, 4.0), Arr::End, MID, |ui| {
            if text_button(ui, m(), tr(s::CANCEL), t.primary, !p.shut) { p.shut(None) }
            ui.gap_w(8.0);
            if text_button(ui, m(), tr(s::CLEAR), t.primary, !p.shut) {
                p.shut(Some(Box::new(|st| {
                    st.tasks.run(crate::net::forget_songs, |_, _| {});
                    st.notify(tr(s::SONG_CACHE_CLEARED));
                })));
            }
        });
    });
}
fn head(ui: &mut Ui, title: Str, song: &Song) {
    let t = ui.theme;
    let ink = t.on_surface;
    let small = t.t.body_medium.sz(13.0).lh(17.0).center();
    ui.col(m().fill_w().pad2(16.0, 19.0), Arr::Start, MID, |ui| {
        ui.text(m(), tr(title), t.t.body_large.sz(17.0).w(600).center().c(ink));
        ui.text(m().pad4(0.0, 4.0, 0.0, 0.0), song.title.as_str(), small.lines(2).c(ink));
        if !song.artist.trim().is_empty() { ui.text(m(), song.artist.as_str(), small.one().c(ink.a(0.6))); }
    });
    rule(ui, 0.0);
}
thread_local! { static FACES: RefCell<HashMap<String, Option<String>>> = RefCell::default() }
fn artists(st: &mut State, ui: &mut Ui, p: &mut Prompt, song: &Song) {
    let t = ui.theme;
    head(ui, s::OPEN_ARTIST, song);
    let all = song.openable_artists();
    if ui.changed(()) {
        for id in all.iter().filter_map(|a| a.id.clone()).filter(|id| FACES.with_borrow(|f| !f.contains_key(id))) {
            st.tasks.run(move || (yt::artist(&id), id), |_, (r, id)| if let Ok(a) = r { FACES.with_borrow_mut(|f| f.insert(id, a.thumb)); });
        }
    }
    crate::menus::snug(ui, m().fill_w(), 300.0, &p.list.clone(), |ui| { ui.col(m().fill_w(), Arr::Start, START, |ui| for (i, a) in all.iter().enumerate() { ui.key(i, |ui| {
        if i > 0 { rule(ui, 16.0) }
        let c = ui.click_if(!p.shut);
        ui.row(m().fill_w().min_h(44.0).bg(t.on_surface.a(if c.pressed { 0.09 } else { 0.0 })).tap_plain(&c).pad2(16.0, 8.0), Arr::Start, MID, |ui| {
            let face = a.id.as_ref().and_then(|id| FACES.with_borrow(|f| f.get(id).cloned().flatten()));
            ui.stack(m().size(36.0).clip(CIRCLE).bg(t.surface_variant), Al::C, |ui| match face {
                Some(url) => { ui.image(m().fill(), &art(Some(&url), ROW_ART), 36.0, Fit::Crop); }
                None => ui.icon_sized(&SF_ARTIST, 20.0, t.on_surface_variant),
            });
            ui.gap_w(12.0);
            ui.text(m().weight(1.0), a.name.as_str(), t.t.body_large.sz(15.0).one().c(t.on_surface));
        });
        if c.clicked {
            let a = a.clone();
            p.shut(None);
            st.close_menu();
            st.close_player();
            st.open_artist(a.id, &a.name);
        }
    }) }); });
    rule(ui, 0.0);
    if answer(ui, tr(s::DONE), true) { p.shut(None) }
}
fn info(st: &mut State, ui: &mut Ui, p: &mut Prompt, song: &Song) {
    let t = ui.theme;
    let ink = t.on_surface;
    let line = t.t.body_large.sz(15.0);
    head(ui, s::SONG_INFO, song);
    let known = p.info.clone();
    let failed = known.as_ref().is_some_and(|i| i.failed);
    // Only the first five are in sight; who made it is further down.
    let five = ui.id();
    let tall = ui.rect(five).map_or(222.0, |b| b.h() / ui.dp);
    let list = p.list.clone();
    let more = list.with(|l| l.on);
    ui.stack(m().fill_w().h(tall), Al::TL, |ui| {
        let ground = t.surface;
        ui.scroll(m().fill().draw_with(move |d, content| {
            content();
            if more {
                let from = (1.0 - 28.0 * d.dp / d.h).max(0.0);
                d.c.draw_rect(d.rect(), &vertical_at(&[(from, ground.a(0.0)), (1.0, ground)]).paint(d.w, d.h, d.dp));
            }
        }), &list, |ui| {
            let i = known.as_ref();
            let rows = [
                (s::SONG_INFO_ALBUM, i.and_then(|i| i.album.clone()).or(song.album.clone())), (s::SONG_INFO_RELEASE_DATE, i.and_then(|i| i.date.clone().or(i.year.clone()))),
                (s::SONG_INFO_VIEWS, i.and_then(|i| i.views.as_deref().map(songinfo::compact))), (s::SONG_INFO_LIKES, i.and_then(|i| i.likes.clone())), (s::SONG_INFO_COMMENTS, i.and_then(|i| i.comments.clone())),
            ];
            ui.col(m().fill_w().place(five), Arr::Start, START, |ui| for (n, (label, value)) in rows.into_iter().enumerate() { ui.key(n, |ui| {
                if n > 0 { rule(ui, 16.0) }
                ui.row(m().fill_w().min_h(44.0).pad2(16.0, 10.0), Arr::Start, MID, |ui| {
                    ui.text(m(), tr(label), line.c(ink.a(0.6)));
                    ui.gap_w(12.0);
                    ui.stack(m().weight(1.0), Al::CR, |ui| match value.or(known.is_some().then(|| tr(s::SONG_INFO_UNAVAILABLE).to_string())) {
                        Some(v) => { ui.text(m(), v, line.align(TA::End).c(ink)); }
                        None => spinner(ui, m().size(14.0), 1.75, ink.a(0.5)),
                    });
                });
            }); });
            for (n, c) in known.iter().flat_map(|i| &i.credits).enumerate() { ui.key(("credit", n), |ui| {
                rule(ui, 16.0);
                ui.col(m().fill_w().pad2(16.0, 10.0), Arr::Gap(2.0), START, |ui| {
                    ui.text(m(), c.role.as_str(), t.t.body_medium.sz(13.0).lh(17.0).c(ink.a(0.6)));
                    ui.text(m(), c.names.join("\n"), line.c(ink));
                });
            }); }
            if failed { ui.text(m().pad4(16.0, 0.0, 16.0, 10.0), tr(s::SONG_INFO_ERROR), t.t.body_small.sz(12.0).lh(15.0).c(t.error)); }
        });
        if more { ui.icon(m().at(Al::BC).pad4(0.0, 0.0, 0.0, 2.0).size(16.0), &MD_KEYBOARD_ARROW_DOWN, ink.a(0.35)) }
    });
    rule(ui, 0.0);
    if failed {
        if answer(ui, tr(s::SONG_INFO_RETRY), false) { p.info = None; st.learn_info(p.id, &p.what) }
        rule(ui, 0.0);
    }
    if answer(ui, tr(s::DONE), true) { p.shut(None) }
}
// ---- Sheets, from the bottom ----

fn sheet(st: &mut State, ui: &mut Ui, p: &mut Prompt, on: f32, dim: f32) {
    let t = ui.theme;
    let id = ui.id();
    let body = hash((id, "body"));
    let whole = matches!(p.what, What::Lists { .. });
    let high = ui.rect(body).map_or(0.0, |b| b.h());
    let g = ui.drag_on(body);
    let place = spring_px(1.0, 400.0);
    if g.on { p.drag.snap(g.total.1.max(0.0)) }
    if g.ended { if g.total.1 > 56.0 * ui.dp || g.speed.1 > 900.0 * ui.dp && g.total.1 > 0.0 { p.shut(None) } else { p.drag.to(0.0, place, ui.now) } }
    let down = ui.run(&mut p.drag);
    let back = ui.click_if(!p.shut);
    ui.stack(m().fill().bg(BLACK.a(0.32 * dim.clamp(0.0, 1.0))).block().tap_plain(&back), Al::BC, |ui| {
        let away = if high > 0.0 || whole { 1.0 - on.min(1.0) } else { 1.0 };
        let mods = m().max_w(640.0).fill_w().when(whole, |m| m.fill_h()).add(Mod::Slide((0.0, down * on.clamp(0.0, 1.0)), (0.0, away))).place(body).clip(if whole { Shape::Rect } else { Shape::Round(28.0, 28.0, 0.0, 0.0) }).bg(t.background).block().hit(body, hit::DRAG);
        ui.col(mods, Arr::Start, START, |ui| match p.what.clone() {
            What::Lists { songs, title, new } => if p.creating { new_list(st, ui, p, songs, new) } else { pick(st, ui, p, songs, title) },
            What::Rename { page, title } => rename(ui, p, page, &title),
            What::Party(x) => {
                crate::party::sheet(st, ui, &x, !p.shut);
                if std::mem::take(&mut st.jam.shut) { p.shut(None) }
            }
            _ => {}
        });
    });
    if back.clicked { p.shut(None) }
}
fn line(ui: &mut Ui) { let c = ui.theme.outline; crate::detail::divider(ui, 0.0, c) }
fn heading(ui: &mut Ui, text: &str) {
    let t = ui.theme;
    ui.text(m().pad4(SIDE, 16.0, SIDE, 4.0), text.to_uppercase(), t.t.label_medium.c(t.on_surface_variant));
}
/// The way out on the left and the tick on the right. True for each when it was clicked.
fn top(ui: &mut Ui, back: bool, on: bool, title: impl FnOnce(&mut Ui)) -> (bool, bool) {
    let t = ui.theme;
    let mut did = (false, false);
    ui.row(m().fill_w().pad2(8.0, 4.0), Arr::Start, MID, |ui| {
        did.0 = icon_button(ui, m(), if back { &SF_ARROW_BACK } else { &SF_CLOSE }, 48.0, 24.0, t.on_background, true).clicked;
        ui.col(m().weight(1.0), Arr::Start, START, title);
        did.1 = icon_button(ui, m(), &SF_CHECK, 48.0, 24.0, if on { t.primary } else { t.on_surface_variant.a(0.4) }, on).clicked;
    });
    did
}
/// Letters without their marks, so that a name is found however it is typed.
fn folded(s: &str) -> String {
    use unicode_normalization::{char::is_combining_mark, UnicodeNormalization};
    s.nfkd().filter(|c| !is_combining_mark(*c)).collect::<String>().to_lowercase()
}
fn fits(title: &str, words: &[String]) -> bool { let t = folded(title); words.iter().all(|w| t.contains(w)) }
/// Whether songs can only go into a playlist kept here.
fn only_here(st: &State, songs: &[Song]) -> bool { !st.signed_in() || songs.iter().any(|s| s.is_local() && !bcore::stream::is_video_id(&s.id)) }

fn pick(st: &mut State, ui: &mut Ui, p: &mut Prompt, songs: Vec<Song>, title: Option<String>) {
    let t = ui.theme;
    let here = only_here(st, &songs);
    let all: Vec<Playlist> = if here {
        st.lists_here.iter().map(|l| Playlist { id: l.browse(), title: l.title.clone(), subtitle: many(s::SONG_COUNT_PLURAL, l.songs.len()), thumb: l.songs.iter().find_map(|s| s.thumb.clone()) }).collect()
    } else { st.playlists.to_vec() };
    let (out, done) = top(ui, false, !p.chosen.is_empty(), |_| {});
    if out { p.shut(None) }
    if done {
        let to: Vec<Playlist> = all.iter().filter(|l| p.chosen.contains(&l.id)).cloned().collect();
        let songs = songs.clone();
        p.shut(None);
        let one = songs.len() == 1;
        if here { let r = st.add_here(&to.iter().map(|l| l.id.clone()).collect(), &songs); st.say_added(r, one) } else { st.add_to_lists(to, &songs, move |st, r| st.say_added(r, one)) }
    }
    if songs.len() > 1 && title.is_none() {
        ui.text(m().pad2(SIDE, 16.0), trf(s::QUEUE_SELECTED_COUNT, &[&songs.len()]), t.t.title_medium.c(t.on_background));
        line(ui);
    } else if let Some(song) = songs.first() {
        ui.row(m().fill_w().pad2(SIDE, 10.0), Arr::Start, MID, |ui| {
            cover(ui, m().size(52.0), &song.art(ROW_ART), 52.0, 8.0);
            ui.gap_w(14.0);
            ui.col(m().weight(1.0), Arr::Start, START, |ui| {
                song_title(ui, m(), title.as_deref().unwrap_or(&song.title), title.is_none() && song.explicit, t.t.title_medium.c(t.on_background));
                ui.text(m(), song.artist.as_str(), t.t.body_medium.one().c(t.on_surface_variant));
            });
        });
        line(ui);
    }
    heading(ui, tr(if songs.is_empty() { s::YOUR_PLAYLISTS } else { s::ADD_TO_PLAYLIST }));
    let c = ui.click();
    ui.row(m().fill_w().tap(&c).pad2(SIDE, 15.0), Arr::Gap(18.0), MID, |ui| {
        ui.icon_sized(&BC_PLUS, 22.0, t.on_background);
        ui.text(m(), tr(s::NEW_PLAYLIST), t.t.body_large.c(t.on_background));
    });
    if c.clicked { p.creating = true }
    if all.is_empty() {
        if !here && st.playlists_loading { ui.stack(m().fill_w().h(120.0), Al::C, |ui| spinner(ui, m().size(26.0), 2.5, t.primary)); }
        else { ui.text(m().pad2(SIDE, 18.0), tr(s::NO_PLAYLISTS_YET), t.t.body_medium.c(t.on_surface_variant)); }
        return;
    }
    let mut typed = false;
    ui.row(m().fill_w().pad2(SIDE, 8.0).bg_in(t.surface_variant, FIELD).pad2(12.0, 10.0), Arr::Start, MID, |ui| {
        ui.icon_sized(&MD_SEARCH, 18.0, t.on_surface_variant);
        ui.gap_w(8.0);
        typed = ui.field(m().weight(1.0), &p.find, tr(s::FIND_A_PLAYLIST), field_look(&t, t.t.body_large)).changed;
        if !p.find.with(|e| e.text.is_empty()) && icon_button(ui, m(), &MD_CLOSE, 24.0, 16.0, t.on_surface_variant, true).clicked { p.find.with(|e| e.set("")); typed = true }
    });
    if typed { p.list.with(|l| l.jump(0, 0.0)) }
    let query = p.find.with(|e| e.text.trim().to_string());
    let words: Vec<String> = folded(&query).split_whitespace().map(String::from).collect();
    let shown: Vec<&Playlist> = all.iter().filter(|l| fits(&l.title, &words)).collect();
    if shown.is_empty() { ui.text(m().pad2(SIDE, 18.0), trf(s::NO_PLAYLISTS_MATCH, &[&query]), t.t.body_medium.c(t.on_surface_variant)); }
    ui.list(m().fill_w().weight(1.0), &p.list.clone(), col(), |ui, l| l.items(ui, shown.len(), |i| &shown[i].id, |ui, i| {
        let l = shown[i];
        let on = p.chosen.contains(&l.id);
        let c = ui.click();
        ui.row(m().fill_w().tap(&c).pad2(SIDE, 8.0), Arr::Start, MID, |ui| {
            cover(ui, m().size(44.0), &art(l.thumb.as_deref(), ROW_ART), 44.0, 7.0);
            ui.gap_w(16.0);
            ui.col(m().weight(1.0), Arr::Start, START, |ui| {
                ui.text(m(), l.title.as_str(), t.t.body_large.one().c(t.on_background));
                if !l.subtitle.trim().is_empty() { ui.text(m(), l.subtitle.as_str(), t.t.body_medium.one().c(t.on_surface_variant)); }
            });
            ui.gap_w(12.0);
            ui.icon_sized(if on { &MD_CHECK_CIRCLE } else { &MD_RADIO_BUTTON_UNCHECKED }, 24.0, if on { t.primary } else { t.on_surface_variant });
        });
        if c.clicked && !p.chosen.remove(&l.id) { p.chosen.insert(l.id.clone()); }
    }));
}
/// Where a name is written. True when it was sent.
fn name_field(ui: &mut Ui, p: &Prompt, new: bool) -> bool {
    let t = ui.theme;
    let first = ui.changed(());
    let mut sent = false;
    ui.row(m().fill_w().pad2(SIDE, 16.0).bg_in(t.surface_variant, FIELD).pad2(12.0, 12.0), Arr::Start, MID, |ui| {
        let did = ui.field(m().weight(1.0), &p.name, if new { tr(s::PLAYLIST_NAME) } else { "" }, field_look(&t, t.t.body_large));
        if first { ui.focus = did.id; ui.animate() }
        sent = did.enter;
        if new && !p.name.with(|e| e.text.is_empty()) && icon_button(ui, m(), &MD_CLOSE, 28.0, 18.0, t.on_surface_variant, true).clicked { p.name.with(|e| e.set("")); ui.focus = did.id }
    });
    sent
}
fn new_list(st: &mut State, ui: &mut Ui, p: &mut Prompt, songs: Vec<Song>, only: bool) {
    let t = ui.theme;
    let here = only_here(st, &songs);
    let name = p.name.with(|e| e.text.trim().to_string());
    let (out, done) = top(ui, !only, !name.is_empty(), |ui| {
        ui.text(m(), tr(s::NEW_PLAYLIST), t.t.title_medium.c(t.on_background));
        ui.text(m(), tr(if here { s::SAVED_ON_THIS_DEVICE } else { s::SAVED_TO_YOUTUBE_MUSIC_ACCOUNT }), t.t.body_medium.c(t.on_surface_variant));
    });
    if out { ui.focus = 0; if only { p.shut(None) } else { p.creating = false } }
    line(ui);
    let sent = name_field(ui, p, true);
    if (sent || done) && !name.is_empty() && !p.shut {
        ui.focus = 0;
        let some = !songs.is_empty();
        if here {
            st.create_list_here(&name, songs);
            if some { st.notify(tr(s::SONG_ADDED_TO_PLAYLIST)) }
        } else {
            st.create_list(&name, p.privacy, &songs, move |st, made| if made.is_none() { st.notify(tr(s::FAILED)) } else if some { st.notify(tr(s::SONG_ADDED_TO_PLAYLIST)) });
        }
        p.shut(None);
    }
    if here { return }
    heading(ui, tr(s::WHO_CAN_SEE_IT));
    ui.row(m().fill_w().pad2(SIDE, 4.0), Arr::Gap(8.0), MID, |ui| for (what, icon, label) in [(Privacy::Private, &MD_LOCK, "Private"), (Privacy::Unlisted, &MD_LINK, "Unlisted"), (Privacy::Public, &MD_PUBLIC, "Public")] { ui.key(label, |ui| {
        let on = p.privacy == what;
        let ink = if on { t.on_primary } else { t.on_surface_variant };
        let c = ui.click();
        ui.row(m().clip(CIRCLE).bg(if on { t.primary } else { t.surface_variant }).tap(&c).pad4(11.0, 7.0, 14.0, 7.0), Arr::Gap(6.0), MID, |ui| {
            ui.icon_sized(icon, 16.0, ink);
            ui.text(m(), label, t.t.title_medium.c(ink));
        });
        if c.clicked { p.privacy = what }
    }) });
}
fn rename(ui: &mut Ui, p: &mut Prompt, page: String, was: &str) {
    let t = ui.theme;
    ui.stack(m().fill_w().h(48.0), Al::C, |ui| ui.space(m().w(32.0).h(4.0).clip(r(28.0)).bg(t.on_surface_variant)));
    ui.row(m().fill_w().pad4(8.0, 0.0, 22.0, 8.0), Arr::Start, MID, |ui| {
        if icon_button(ui, m(), &SF_ARROW_BACK, 48.0, 24.0, t.on_background, true).clicked { p.shut(None) }
        ui.text(m().weight(1.0), tr(s::RENAME_PLAYLIST), t.t.title_large.c(t.on_background));
    });
    line(ui);
    let sent = name_field(ui, p, false);
    let name = p.name.with(|e| e.text.clone());
    let on = !name.trim().is_empty() && name != was;
    let mut save = false;
    ui.stack(m().fill_w().pad2(SIDE, 0.0), Al::TL, |ui| save = button(ui, m().fill_w(), tr(s::SAVE_NAME), on));
    if (sent && !name.trim().is_empty() || save) && !p.shut {
        ui.focus = 0;
        p.shut(Some(Box::new(move |st| match st.editable(&page).cloned() { Some(l) => st.rename_list(&l, &name), None => st.rename_here(&page, &name) })));
    }
    ui.gap_h(28.0);
}
impl State {
    fn say_added(&mut self, r: Added, one: bool) {
        let said = if r.added > 1 && one { many(s::ADDED_TO_PLAYLISTS_NOTICE, r.added) } else { tr(if r.added > 0 { s::SONG_ADDED_TO_PLAYLIST } else if r.there > 0 && r.failed == 0 { s::SONG_ALREADY_IN_PLAYLIST } else { s::FAILED }).into() };
        self.notify(said);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_name_is_found_without_its_marks() {
        let words = |q: &str| folded(q).split_whitespace().map(String::from).collect::<Vec<_>>();
        assert!(fits("Été à Paris", &words("paris ete")));
        assert!(fits("ＡＢＣ mix", &words("abc")));
        assert!(!fits("Chill", &words("rock")) && fits("Chill", &[]));
    }
}
