//! The menus over a page: the one beside a button, the one under a thing that was held, and the short
//! lists for putting songs in order.
use crate::cfg;
use crate::chrome::{additive_at, thin_slider, Thin};
use crate::bars::{Slid, TOP_BAR};
use crate::detail::Sort;
use crate::downloads::Track;
use crate::icons::*;
use crate::library::LibrarySort;
use crate::parts::*;
use crate::state::*;
use crate::strings::*;
use bcore::model::*;
use bcore::yt::{self, likes};
use kit::*;
use std::rc::Rc;

const WIDTH: f32 = 256.0;
const SHAPE: Shape = Shape::Smooth(30.0, 30.0, 30.0, 30.0);
const CARD: f32 = 20.0;

/// The colours of a menu.
#[derive(Clone, Copy)]
struct Look { dark: bool, plain: bool, fill: Color, rim: Color, label: Color, second: Color, line: Color, pressed: Color }
fn look(ui: &Ui) -> Look {
    let plain = cfg::DISABLE_BLEND.on();
    if ui.theme.dark {
        let (a, b) = if plain { (1.0, 0.70) } else { (0.75, 0.60) };
        Look { dark: true, plain, fill: rgb(0x1C1C1E), rim: WHITE.a(0.10), label: WHITE.a(a), second: WHITE.a(b), line: WHITE.a(0.10), pressed: WHITE.a(0.10) }
    } else {
        let ink = rgb(0x1A1A1A);
        Look { dark: false, plain, fill: rgb(0xF6F6F7), rim: BLACK.a(0.06), label: ink, second: ink.a(0.55), line: BLACK.a(0.09), pressed: BLACK.a(0.07) }
    }
}

/// What a menu shows after one of its rows was clicked.
#[derive(Clone, Copy, PartialEq)]
enum Page { Rows, Sleep, Custom(u32) }
/// A menu that is up, or going.
pub struct Up {
    what: Menu,
    /// The thing it is of was held, and is shown lifted.
    held: Option<Picked>,
    anchor: Option<Bounds>,
    open: bool,
    begun: bool,
    p: Anim,
    page: Page,
    /// Asked to delete once already: the playlist, the download.
    sure: (bool, bool),
    links: Option<Song>,
    looking: bool,
    list: Var<ListState>,
}
const LIKES: &str = "likes.json";
/// The songs liked and disliked, as they were when the app was last here.
pub fn load_likes() {
    let (liked, not): (Vec<String>, Vec<String>) = cfg::read_json(LIKES).unwrap_or_default();
    for (ids, like) in [(liked, Like::Like), (not, Like::Dislike)] { for id in ids { likes::set(&id, like) } }
}
impl State {
    pub fn close_menu(&mut self) {
        self.menu = None;
        if let Some(u) = &mut self.up { u.open = false }
    }
    pub fn toggle_dislike(&mut self, id: &str) {
        let like = if likes::get(id) == Some(Like::Dislike) { Like::None } else { Like::Dislike };
        self.rate(id, like);
    }
    pub fn toggle_like(&mut self, id: &str) { self.rate(id, if likes::liked(id) { Like::None } else { Like::Like }) }
    fn rate(&mut self, id: &str, like: Like) {
        self.note_like(id, like);
        self.share_like(id, like == Like::Like);
        // What is in a folder here is nothing YouTube knows.
        if id.starts_with("local:") { return }
        let id = id.to_string();
        self.tasks.run(move || yt::rate(&id, like), |_, r| if let Err(e) = r { bcore::log!("rating: {e}") });
    }
    /// Keeps how a song is liked, and tells nobody.
    pub fn note_like(&mut self, id: &str, like: Like) {
        likes::set(id, like);
        let of = |x: Like| likes::all().into_iter().filter(move |(_, l)| *l == x).map(|(id, _)| id).collect::<Vec<_>>();
        cfg::save_json(LIKES, &(of(Like::Like), of(Like::Dislike)));
    }
    pub fn forget_heard(&mut self, token: String) {
        self.tasks.run(move || (yt::remove_from_history(&token).is_ok(), token), |st, (ok, token)| {
            if !ok { return st.notify(tr(s::REMOVE_FROM_HISTORY_FAILED)) }
            if let Load::Done(h) = &st.history { st.history = Load::Done(Rc::new(h.iter().filter(|s| s.feedback.as_ref() != Some(&token)).cloned().collect())) }
        });
    }
    /// What there is to say about how it plays, for reporting what went wrong.
    pub fn copy_log(&mut self, ui: &mut Ui) {
        ui.copy(&format!("{:?}\n\n{}", self.player.sound, bcore::log_tail()));
        self.notify(tr(s::D_LOG_COPIED));
    }
    pub fn menu_open(&self) -> bool { self.menu.is_some() || self.up.as_ref().is_some_and(|u| u.open) }
    fn raise(&mut self, ui: &mut Ui, what: Menu) {
        let picked = ui.picked.clone();
        let mut links = false;
        match &what {
            Menu::Song { song, .. } => {
                links = song.local_uri.is_none() && !song.id.trim().is_empty() && (song.album_id.is_none() || song.artist_id.is_none());
                if links {
                    let id = song.id.clone();
                    self.tasks.run(move || (yt::track_links(&id).ok(), id), |st, (found, id)| if let Some(u) = &mut st.up {
                        if matches!(&u.what, Menu::Song { song, .. } if song.id == id) { (u.links, u.looking) = (found, false) }
                    });
                }
            }
            Menu::Browse { item, .. } => self.learn_owner(&item.id.clone()),
            _ => {}
        }
        let held = matches!(what, Menu::Song { .. } | Menu::Browse { .. }) && picked.as_ref().is_some_and(|p| p.held);
        let anchor = picked.as_ref().map(|p| p.rect);
        self.up = Some(Up {
            what, held: picked.filter(|_| held), anchor, open: true, begun: false, p: Anim::new(0.0), page: Page::Rows, sure: (false, false), links: None, looking: links, list: Var::default(),
        });
    }
}

pub fn menus(st: &mut State, ui: &mut Ui) {
    if let Some(what) = st.menu.take() { st.raise(ui, what) }
    let Some(mut u) = st.up.take() else { return };
    if matches!(u.what, Menu::Song { from: MenuFrom::Player | MenuFrom::Queue, .. }) && (!st.full.up || st.full.closing) { u.open = false }
    let run = u.p.running;
    match u.what {
        Menu::Song { .. } | Menu::Browse { .. } => if u.held.is_some() { held(st, ui, &mut u) } else { popover(st, ui, &mut u) },
        _ => { if u.open { sorting(st, ui, &mut u) } }
    }
    // Something chosen may have opened another in its place.
    let gone = !u.open && (!u.p.running && (u.p.value <= 0.0 || !run) || !matches!(u.what, Menu::Song { .. } | Menu::Browse { .. }));
    if gone {
        if let Menu::Song { song, .. } = &u.what { st.dismiss_failure(&song.id) }
        ui.animate()
    } else if st.up.is_none() { st.up = Some(u) }
}

/// A list only as tall as what is in it, up to `most`. Gives how tall that is.
pub fn snug(ui: &mut Ui, mods: M, most: f32, state: &Var<ListState>, f: impl FnOnce(&mut Ui)) -> f32 {
    let high = ui.remember(|| None::<f32>);
    let tall = high.get().map_or(most, |h| h / ui.dp);
    let set = high.clone();
    let measure: Measure = Rc::new(move |ui, kids, con| {
        let mut h = 0f32;
        for &k in kids { h = h.max(ui.measure(k, Con::new(con.maxw, con.maxw, 0.0, INF)).1) }
        if set.get() != Some(h) { set.set(Some(h)); ui.again = true }
        (con.maxw, h)
    });
    ui.list(mods.fill_w().h(tall.min(most).max(0.0)), state, col(), |ui, l| l.item(ui, 0, |ui| { ui.custom(m().fill_w(), measure, f); }));
    tall.min(most)
}

/// The menu hanging from the button that opened it.
fn popover(st: &mut State, ui: &mut Ui, u: &mut Up) {
    let still = ui.still;
    if u.open {
        // Seen from the next frame on: the first, with all it has to make, is the slowest.
        if u.begun { u.p.to(1.0, if still { tween_with(120.0, Ease::Linear) } else { spring(1.0, 600.0) }, ui.now) } else { ui.animate(); u.begun = true }
    } else { u.p.to(0.0, tween_with(if still { 100.0 } else { 170.0 }, FAST_OUT_SLOW_IN), ui.now) }
    let p = ui.run(&mut u.p);
    let l = look(ui);
    let back = ui.click_if(u.open);
    let (w, h) = (ui.w / ui.dp, ui.h / ui.dp);
    let (top, bottom, margin) = (8.0, h - 12.0, 14.0);
    let anchor = u.anchor.map(|b| Bounds(b.0 / ui.dp, b.1 / ui.dp, b.2 / ui.dp, b.3 / ui.dp));
    let wide = WIDTH.min(w - margin * 2.0);
    let down = anchor.is_some_and(|b| b.mid().1 < h / 2.0);
    let right = anchor.map_or(w - margin, |b| b.2);
    let x = (right - wide).clamp(margin, (w - margin - wide).max(margin));
    let high = ui.remember(|| 0f32);
    let lowest = (bottom - high.get()).max(top);
    let y = if down { anchor.unwrap().1.clamp(top, lowest) } else { lowest };
    let seen = (p * 2.5).clamp(0.0, 1.0);
    let size = if still { 1.0 } else { lerp(0.3, 1.0, p) };
    let shade = if l.dark { 0.30 } else { 0.14 } * p.clamp(0.0, 1.0);
    ui.stack(m().fill().bg(BLACK.a(shade)).block().when(u.open, |m| m.tap_plain(&back)), Al::TL, |ui| {
        let grow = Layer { sx: size, sy: size, origin: (1.0, if down { 0.0 } else { 1.0 }), ..Layer::default() };
        let mods = m().offset(x, y).w(wide).layer(grow).lift_soft(24.0, r(30.0), 0.30 * seen);
        let solid = cfg::REDUCE_BLUR.on();
        let tint = if solid { l.fill } else { l.fill.a(if !l.dark { 0.72 } else if l.plain { 0.80 } else { 0.60 }) };
        let mods = if solid { mods.clip(SHAPE).bg(tint.fade(seen)) } else { mods.clip(SHAPE).frost(Frost { alpha: seen, rich: 1.8, ..Frost::new(24.0, tint, 0.0) }.over(shade).shape(SHAPE)) };
        ui.stack(mods.border(0.5, l.rim.fade(seen), SHAPE).block(), Al::TL, |ui| {
            let inner = if l.dark && !l.plain { additive_at(m(), seen) } else { m().alpha(seen) };
            ui.stack(inner.pad2(0.0, 8.0), Al::TL, |ui| {
                let list = u.list.clone();
                high.set(snug(ui, m(), bottom - top - 16.0, &list, |ui| body(st, ui, u, l)) + 16.0);
            });
        });
    });
    if back.clicked { u.open = false }
}

/// The thing held, lifted off its page, with its menu under or over it.
fn held(st: &mut State, ui: &mut Ui, u: &mut Up) {
    let still = ui.still;
    if let (Some(h), Some(p)) = (&mut u.held, &ui.picked) { if h.image.is_none() && h.id == p.id { *h = p.clone() } }
    let Some(lifted) = u.held.clone() else { return };
    if u.open {
        if lifted.image.is_some() || u.begun { u.p.to(1.0, if still { tween_with(140.0, Ease::Linear) } else { spring(0.72, 420.0) }, ui.now) } else { ui.animate() }
        u.begun |= lifted.image.is_some();
    } else { u.p.to(0.0, tween_with(if still { 110.0 } else { 230.0 }, FAST_OUT_SLOW_IN), ui.now) }
    let p = ui.run(&mut u.p);
    let t = ui.theme;
    let l = look(ui);
    let solid = cfg::REDUCE_BLUR.on();
    let ink = if l.dark { BLACK } else { WHITE };
    let plate = ink.a(if solid { 0.85 } else { 0.5 });
    let line = if l.dark { WHITE.a(0.10) } else { BLACK.a(0.06) };
    let shade = BLACK.a(match (solid, l.dark) { (true, true) => 0.62, (true, false) => 0.36, (false, true) => 0.30, _ => 0.10 });
    let seen = p.clamp(0.0, 1.0);

    let dp = ui.dp;
    let (w, h) = (ui.w / dp, ui.h / dp);
    let (margin, gap, pad, top, bottom) = (12.0, 10.0, 8.0, 8.0, h - 8.0);
    let b = Bounds(lifted.rect.0 / dp, lifted.rect.1 / dp, lifted.rect.2 / dp, lifted.rect.3 / dp);
    let (pw, ph) = (b.w() + pad * 2.0, b.h() + pad * 2.0);
    let fit = ((w - margin * 2.0) / pw).min(1.0);
    let (vw, vh) = (pw * fit, ph * fit);
    let wide = WIDTH.min(w - margin * 2.0);
    let most = (bottom - top - vh - gap).max(0.0);
    let high = ui.remember(|| 0f32);
    let tall = high.get();
    let mid = b.mid();
    let left = (mid.0 - vw / 2.0).clamp(margin, (w - margin - vw).max(margin));
    let mut y = (mid.1 - vh / 2.0).clamp(top, (bottom - vh).max(top));
    let below = if y + vh + gap + tall <= bottom { true } else if y - gap - tall >= top { false } else { y = (bottom - tall - gap - vh).max(top); true };
    let (cx, cy) = (left + vw / 2.0, y + vh / 2.0);
    let end = cx > w / 2.0;
    let mx = if end { left + vw - wide } else { left }.clamp(margin, (w - margin - wide).max(margin));
    let my = if below { y + vh + gap } else { y - gap - tall };
    let (fx, fy) = ((mid.0 - cx) * dp, (mid.1 - cy) * dp);

    let back = ui.click_if(u.open);
    let id = ui.id();
    let mods = m().fill().block();
    let mods = if solid { mods } else { mods.frost(Frost { alpha: seen, keep: id, ..Frost::haze(24.0, t.background.a(if l.dark { 0.55 } else { 0.35 }), 0.15) }) };
    ui.stack(mods.bg(shade.fade(seen)).when(u.open, |m| m.tap_plain(&back)), Al::TL, |ui| {
        let shape = r(CARD);
        let lay = if still { Layer { sx: fit, sy: fit, alpha: seen, ..Layer::default() } } else {
            let s = lerp(1.0, fit, p);
            Layer { sx: s, sy: s, tx: lerp(fx, 0.0, p), ty: lerp(fy, 0.0, p), alpha: (p * 3.0).clamp(0.0, 1.0), ..Layer::default() }
        };
        let c = ui.click_if(u.open);
        let mods = m().offset(cx - pw / 2.0, cy - ph / 2.0).size2(pw, ph).layer(lay).when(!still, |m| m.lift(20.0, shape)).clip(shape).bg(plate).border(0.5, line, shape);
        ui.stack(mods.block().when(u.open, |m| m.tap(&c)).pad(pad), Al::TL, |ui| match &u.what {
            Menu::Song { song, from: MenuFrom::Queue, .. } => crate::queue_panel::preview(ui, song),
            _ => { let i = lifted.image.clone(); ui.space(m().fill().clip(r(CARD - pad)).draw(move |d| if let Some(i) = &i { draw_image(d, i, Fit::Fill, 1.0) })) }
        });
        if c.clicked { preview_clicked(st, u) }
        let lay = Layer { alpha: ((p - 0.1) / 0.9).clamp(0.0, 1.0), ..Layer::default() };
        let lay = if still { lay } else {
            let s = lerp(0.55, 1.0, p);
            Layer { sx: s, sy: s, tx: lerp(fx, 0.0, p), ty: lerp(fy, 0.0, p), origin: (if end { 1.0 } else { 0.0 }, if below { 0.0 } else { 1.0 }), ..lay }
        };
        let mods = m().offset(mx, my).w(wide).layer(lay).lift_soft(24.0, SHAPE, 0.30).clip(SHAPE).bg(plate).border(0.5, line, SHAPE);
        ui.stack(mods.block().pad2(0.0, 8.0), Al::TL, |ui| {
            let list = u.list.clone();
            let inner = if l.dark && !l.plain { additive_at(m(), 1.0) } else { m() };
            high.set(snug(ui, inner, most - 16.0, &list, |ui| body(st, ui, u, l)) + 16.0);
        });
    });
    if back.clicked { u.open = false }
}
fn preview_clicked(st: &mut State, u: &mut Up) {
    match u.what.clone() {
        Menu::Song { song, .. } => {
            let song = with_links(&song, u.links.as_ref());
            let Some(id) = song.album_id.clone() else { return };
            st.close_player();
            st.open_detail(BrowseItem { id, title: song.album.clone().unwrap_or(song.title), subtitle: song.artist, thumb: song.thumb, kind: Kind::Album });
        }
        Menu::Browse { item, .. } => st.open_detail(item),
        _ => {}
    }
    u.open = false;
}

// ---- Rows ----

#[derive(Default)]
struct Line<'a> { about: Option<&'a str>, value: Option<&'a str>, tint: Option<Color>, off: bool, waiting: bool }
/// One thing a menu does. True when it was clicked.
#[track_caller]
fn row(ui: &mut Ui, l: Look, icon: Option<&'static Icon>, label: &str, x: Line) -> bool {
    let t = ui.theme;
    let c = ui.click_if(!x.off && !x.waiting);
    let k = if x.off || x.waiting { 0.4 } else { 1.0 };
    let over = ui.anim(if c.hovered { 1.0 } else { 0.0 }, tween(160.0));
    let back = if c.pressed { l.pressed } else { l.pressed.fade(0.5 * over) };
    ui.row(m().fill_w().pad2(8.0, 0.0).clip(r(14.0)).bg(back).tap_plain(&c).min_h(44.0).pad4(12.0, 11.0, 14.0, 11.0), Arr::Start, MID, |ui| {
        ui.stack(m().w(28.0), Al::C, |ui| if let Some(i) = icon { ui.icon_sized(i, 21.0, x.tint.unwrap_or(l.label).fade(k)) });
        ui.gap_w(10.0);
        ui.col(m().weight(1.0), Arr::Gap(1.0), START, |ui| {
            ui.text(m(), label, t.t.body_large.sz(17.0).lh(21.0).ls(-0.3).lines(2).c(l.label.fade(k)));
            if let Some(a) = x.about { ui.text(m(), a, t.t.body_large.sz(14.0).lh(17.0).ls(0.0).one().c(l.second.fade(k))); }
        });
        if let Some(v) = x.value { ui.gap_w(10.0); ui.text(m(), v, t.t.body_large.sz(15.0).ls(0.0).no_wrap().c(t.primary.fade(k))); }
        if x.waiting { spinner(ui, m().size(16.0), 2.0, l.second) }
    });
    c.clicked
}
#[track_caller]
fn act(ui: &mut Ui, l: Look, icon: &'static Icon, label: Str) -> bool { row(ui, l, Some(icon), tr(label), Line::default()) }
fn rule(ui: &mut Ui, l: Look) { ui.stack(m().fill_w().h(17.0).pad2(18.0, 0.0), Al::C, |ui| ui.space(m().fill_w().h(1.0).bg(l.line))); }
fn thin_rule(ui: &mut Ui, l: Look) { ui.space(m().fill_w().h(0.5).bg(l.line)) }
#[track_caller]
fn quick(ui: &mut Ui, l: Look, icon: &'static Icon, label: Str, tint: Option<Color>) -> bool {
    let t = ui.theme;
    let c = ui.click();
    let over = ui.anim(if c.hovered { 1.0 } else { 0.0 }, tween(160.0));
    let back = if c.pressed { l.pressed } else { l.pressed.fade(0.5 * over) };
    ui.col(m().weight(1.0).fill_h().clip(r(16.0)).bg(back).tap_plain(&c).pad2(4.0, 8.0), Arr::Center, MID, |ui| {
        ui.icon_sized(icon, 23.0, tint.unwrap_or(l.label));
        ui.gap_h(6.0);
        ui.text(m(), tr(label), t.t.body_large.sz(12.0).lh(15.0).ls(0.0).w(500).one().c(l.label));
    });
    c.clicked
}

fn body(st: &mut State, ui: &mut Ui, u: &mut Up, l: Look) {
    ui.col(m().fill_w(), Arr::Start, START, |ui| match (u.page, u.what.clone()) {
        (Page::Sleep, _) => sleep(st, ui, u, l),
        (Page::Custom(n), _) => custom_sleep(st, ui, u, l, n),
        (_, Menu::Song { song, from, .. }) => song_rows(st, ui, u, l, &song, from),
        (_, Menu::Browse { item, card, .. }) => browse_rows(st, ui, u, l, &item, card),
        _ => {}
    });
}

// ---- A song's ----

/// A song with what was found out about its album and artists since.
pub fn with_links(s: &Song, extra: Option<&Song>) -> Song {
    let Some(x) = extra.filter(|x| x.id == s.id) else { return s.clone() };
    Song {
        artist_id: s.artist_id.clone().or(x.artist_id.clone()), artists: if s.artists.len() >= x.artists.len() { s.artists.clone() } else { x.artists.clone() },
        artist: if s.artist.trim().is_empty() { x.artist.clone() } else { s.artist.clone() }, album_id: s.album_id.clone().or(x.album_id.clone()), album: s.album.clone().or(x.album.clone()), ..s.clone()
    }
}
fn song_rows(st: &mut State, ui: &mut Ui, u: &mut Up, l: Look, given: &Song, from: MenuFrom) {
    let t = ui.theme;
    let song = with_links(given, u.links.as_ref());
    let accent = t.primary;
    let signed = st.signed_in();
    let mine = song.device_likes() || (!signed && song.is_local());
    let like = likes::get(&song.id).unwrap_or(Like::None);
    let player = matches!(from, MenuFrom::Player | MenuFrom::Queue);
    let full = from == MenuFrom::Player;
    let mut any = false;
    let mut group = |ui: &mut Ui| if std::mem::replace(&mut any, true) { rule(ui, l) };

    let share = !song.id.trim().is_empty() && song.local_uri.is_none();
    group(ui);
    ui.row(m().fill_w().h(66.0).pad2(10.0, 0.0), Arr::Gap(4.0), START, |ui| {
        if quick(ui, l, if like == Like::Like { &SF_STAR_FILL } else { &SF_STAR }, s::LIKE, (like == Like::Like).then_some(accent)) { st.toggle_like(&song.id) }
        if signed && !mine && quick(ui, l, if like == Like::Dislike { &SF_BROKEN_HEART_FILL } else { &SF_BROKEN_HEART }, s::DISLIKE, (like == Like::Dislike).then_some(accent)) {
            st.toggle_dislike(&song.id);
            if like != Like::Dislike && st.player.song().is_some_and(|s| s.id == song.id) { st.next() }
        }
        if share && quick(ui, l, &SF_SHARE, s::SHARE, None) { u.open = false; st.share(ui, &format!("https://music.youtube.com/watch?v={}", song.id)) }
    });
    if let Some(token) = song.feedback.clone().filter(|_| from == MenuFrom::History) {
        group(ui);
        if act(ui, l, &SF_HISTORY, s::REMOVE_FROM_HISTORY) { u.open = false; st.forget_heard(token) }
    }
    let (revert, upgrade) = if full && st.player.song().is_some_and(|s| s.id == song.id) { st.swappable() } else { (false, false) };
    if revert || upgrade {
        group(ui);
        let (icon, label) = if revert { (&SF_REVERT, s::REVERT_TO_ORIGINAL) } else { (&SF_UPGRADE, s::UPGRADE_QUALITY) };
        if act(ui, l, icon, label) { u.open = false; st.play_original(revert) }
    }
    group(ui);
    if act(ui, l, &SF_ADD_TO_PLAYLIST, s::ADD_TO_PLAYLIST) { u.open = false; st.add_to_playlist(vec![song.clone()], None) }
    let page = if player { None } else { st.detail().map(|d| d.id.clone()) };
    if let Some(page) = page {
        let (there, here) = (song.set_id.is_some() && st.editable(&page).is_some(), st.list_here(&page).is_some());
        if (there || here) && act(ui, l, &SF_REMOVE_FROM_PLAYLIST, s::REMOVE_FROM_PLAYLIST) {
            u.open = false;
            if there { st.remove_from_list(&page, &song) } else { st.remove_here(&page, &song) }
        }
    }
    group(ui);
    if act(ui, l, &SF_RADIO, s::START_RADIO) {
        u.open = false;
        if !st.blocked() { st.start_station(song.clone()); st.notify(trf(s::RADIO_STARTED, &[&song.title])) }
    }
    if from != MenuFrom::Queue {
        if act(ui, l, &SF_PLAY_NEXT, s::PLAY_NEXT) { u.open = false; st.queue_songs(vec![song.clone()], true) }
        if act(ui, l, &SF_PLAY_LAST, s::ADD_TO_QUEUE) { u.open = false; st.queue_songs(vec![song.clone()], false) }
    }
    download_row(st, ui, l, &song, mine);
    group(ui);
    if let Some(id) = song.album_id.clone() {
        if row(ui, l, Some(&SF_ALBUM), tr(s::OPEN_ALBUM), Line { about: song.album.as_deref(), ..Line::default() }) {
            u.open = false;
            st.close_player();
            st.open_detail(BrowseItem { id, title: song.album.clone().unwrap_or(song.title.clone()), subtitle: song.artist.clone(), thumb: song.thumb.clone(), kind: Kind::Album });
        }
    } else if u.looking { row(ui, l, Some(&SF_ALBUM), tr(s::OPEN_ALBUM), Line { waiting: true, ..Line::default() }); }
    let by = song.openable_artists();
    if !by.is_empty() {
        if row(ui, l, Some(&SF_ARTIST), tr(s::OPEN_ARTIST), Line { about: Some(song.artist.as_str()).filter(|a| !a.trim().is_empty()), ..Line::default() }) {
            u.open = false;
            if by.len() > 1 { st.prompt(crate::prompts::What::Artists(song.clone())) } else { st.close_player(); st.open_artist(by[0].id.clone(), &by[0].name) }
        }
    } else if u.looking { row(ui, l, Some(&SF_ARTIST), tr(s::OPEN_ARTIST), Line { waiting: true, ..Line::default() }); }
    if act(ui, l, &SF_INFO, s::SONG_INFO) { st.show_info(song.clone()) }
    if full {
        group(ui);
        let left = st.sleep.left();
        let said = left.as_deref().or(st.sleep.after_song.then(|| tr(s::AFTER_THIS_SONG)));
        if left.is_some() { ui.at_time(ui.now + 0.5) }
        if row(ui, l, Some(&SF_SLEEP_TIMER), tr(s::SLEEP_TIMER), Line { value: said, ..Line::default() }) { u.page = Page::Sleep; u.list.with(|x| x.jump(0, 0.0)) }
        if act(ui, l, &SF_SLIDERS, s::LYRICS_OFFSET) { u.open = false; st.full.drawer = Some(crate::drawer::Drawer::new(crate::drawer::What::Offset)) }
        if cfg::AUTOMIX.on() && act(ui, l, &SF_GRAPHIC_EQ, s::AUTOMIX_OVERVIEW) { u.open = false; st.show_mix() }
        if act(ui, l, &SF_BUG, s::COPY_LOG) { u.open = false; st.copy_log(ui) }
    }
}
fn download_row(st: &mut State, ui: &mut Ui, l: Look, song: &Song, mine: bool) {
    let t = ui.theme;
    let accent = t.primary;
    let id = &song.id;
    match st.downloads.track(id).cloned() {
        Some(Track::Queued) => if row(ui, l, Some(&SF_DOWNLOAD), tr(s::QUEUED), Line { value: Some(tr(s::CANCEL)), ..Line::default() }) { st.cancel_download(id) },
        Some(Track::Running(k)) => {
            let part = format!("{}%", (k * 100.0) as i32);
            if row(ui, l, Some(&SF_DOWNLOAD), tr(s::DOWNLOAD_NOTIFICATION_TITLE), Line { value: (k > 0.0).then_some(&part), tint: Some(accent), ..Line::default() }) { st.cancel_download(id) }
        }
        Some(Track::Failed(why)) => if row(ui, l, Some(&SF_ERROR_OUTLINE), &why, Line { value: Some(tr(s::RETRY)), tint: Some(t.error), ..Line::default() }) { st.download(vec![song.clone()]) },
        None if is_downloaded(id) => if row(ui, l, Some(&SF_DOWNLOADED), tr(s::SAVED_TO_DOWNLOADS), Line { value: Some(tr(s::DELETE)), tint: Some(accent), ..Line::default() }) { st.delete_download(id) },
        None => if !mine && act(ui, l, &SF_DOWNLOAD, s::DOWNLOAD) { st.download(vec![song.clone()]) },
    }
}

// ---- When to stop ----

/// Stops the music after a while, or after this song.
#[derive(Default)]
pub struct Sleep { until: Option<std::time::Instant>, pub minutes: Option<u32>, pub after_song: bool, turn: u64 }
const PRESETS: [u32; 4] = [15, 30, 45, 60];
const STEP: u32 = 5;
const MOST: u32 = 720;
impl Sleep {
    pub fn left(&self) -> Option<String> {
        let s = self.until?.saturating_duration_since(std::time::Instant::now()).as_secs();
        Some(format!("{}:{:02}", s / 60, s % 60))
    }
    pub fn off(&mut self) { *self = Sleep { turn: self.turn + 1, ..Sleep::default() } }
}
impl State {
    fn sleep_in(&mut self, minutes: u32) {
        self.sleep.off();
        (self.sleep.minutes, self.sleep.until) = (Some(minutes), Some(std::time::Instant::now() + std::time::Duration::from_secs(minutes as u64 * 60)));
        let turn = self.sleep.turn;
        self.later(minutes as u64 * 60_000, move |st| if st.sleep.turn == turn {
            st.sleep.off();
            if st.player.playing { st.ask_playing(false) }
        });
    }
}
fn sleep_header(ui: &mut Ui, l: Look, title: Str, said: &str) -> bool {
    let t = ui.theme;
    let mut back = false;
    ui.row(m().fill_w().pad4(8.0, 0.0, 22.0, 8.0), Arr::Start, MID, |ui| {
        back = icon_button(ui, m(), &SF_ARROW_BACK, 48.0, 24.0, l.label, true).clicked;
        ui.col(m().weight(1.0), Arr::Gap(1.0), START, |ui| {
            ui.text(m(), tr(title), t.t.body_large.sz(17.0).lh(21.0).ls(-0.3).w(600).c(l.label));
            ui.text(m(), said, t.t.body_large.sz(14.0).lh(17.0).ls(0.0).c(l.second));
        });
    });
    thin_rule(ui, l);
    back
}
fn duration(n: u32) -> String { if n >= 60 { trf(s::HOURS_MINUTES_SHORT, &[&(n / 60), &(n % 60)]) } else { trf(s::MINUTES_SHORT, &[&n]) } }
fn sleep(st: &mut State, ui: &mut Ui, u: &mut Up, l: Look) {
    let accent = ui.theme.primary;
    let left = st.sleep.left();
    if left.is_some() { ui.at_time(ui.now + 0.5) }
    let said = match &left { Some(t) => trf(s::PAUSE_COUNTDOWN, &[t]), None if st.sleep.after_song => tr(s::PAUSE_AFTER_SONG).into(), None => tr(s::PAUSE_AFTER_A_WHILE).into() };
    let mut done = sleep_header(ui, l, s::SLEEP_TIMER, &said);
    let pick = |ui: &mut Ui, label: &str, on: bool| ui.key(label, |ui| row(ui, l, on.then_some(&SF_CHECK), label, Line { tint: Some(accent), ..Line::default() }));
    if pick(ui, tr(s::AFTER_THIS_SONG), st.sleep.after_song) { st.sleep.off(); st.sleep.after_song = true; done = true }
    for n in PRESETS {
        let label = if n == 60 { tr(s::ONE_HOUR).to_string() } else { many(s::MINUTE_COUNT, n as usize) };
        if pick(ui, &label, st.sleep.minutes == Some(n)) { st.sleep_in(n); done = true }
    }
    let custom = st.sleep.minutes.filter(|n| !PRESETS.contains(n));
    let label = custom.map_or(tr(s::SLEEP_TIMER_CUSTOM).to_string(), |n| format!("{} \u{b7} {}", tr(s::SLEEP_TIMER_CUSTOM), duration(n)));
    if pick(ui, &label, custom.is_some()) { u.page = Page::Custom(custom.unwrap_or(90)) }
    thin_rule(ui, l);
    if pick(ui, tr(s::SLEEP_TIMER_FADE_OUT), cfg::SLEEP_FADE.on()) { cfg::SLEEP_FADE.flip() }
    if (st.sleep.minutes.is_some() || st.sleep.after_song) && act(ui, l, &SF_CLOSE, s::TURN_OFF_TIMER) { st.sleep.off(); done = true }
    if done { u.page = Page::Rows }
}
fn custom_sleep(st: &mut State, ui: &mut Ui, u: &mut Up, l: Look, now: u32) {
    let t = ui.theme;
    if sleep_header(ui, l, s::SLEEP_TIMER_CUSTOM, tr(s::PAUSE_AFTER_A_WHILE)) { u.page = Page::Sleep; return }
    ui.text(m().fill_w().pad4(0.0, 24.0, 0.0, 8.0), duration(now), t.t.headline_medium.w(600).center().c(l.label));
    let mut n = now;
    ui.row(m().fill_w().pad2(10.0, 0.0), Arr::Gap(8.0), MID, |ui| {
        let step = |ui: &mut Ui, label: &str, on: bool| ui.key(label, |ui| {
            let c = ui.click_if(on);
            ui.stack(m().size(40.0).clip(CIRCLE).tap(&c), Al::C, |ui| { ui.text(m(), label, t.t.title_large.c(if on { l.label } else { t.on_background.a(0.25) })); });
            c.clicked
        });
        if step(ui, "\u{2212}", now > STEP) { n -= STEP }
        let part = (now - STEP) as f32 / (MOST - STEP) as f32;
        if let Slid::To(v) | Slid::Done(v) = thin_slider(ui, m().weight(1.0), part, Thin { idle: 6.0, active: 10.0, ..Thin::default() }) {
            n = ((STEP as f32 + v.clamp(0.0, 1.0) * (MOST - STEP) as f32) / STEP as f32).round() as u32 * STEP;
        }
        if step(ui, "+", now < MOST) { n += STEP }
    });
    ui.gap_h(16.0);
    thin_rule(ui, l);
    u.page = Page::Custom(n.clamp(STEP, MOST));
    if act(ui, l, &SF_SLEEP_TIMER, s::START_SLEEP_TIMER) { st.sleep_in(n); u.page = Page::Rows }
}

// ---- An album's or a playlist's ----

fn browse_rows(st: &mut State, ui: &mut Ui, u: &mut Up, l: Look, item: &BrowseItem, card: bool) {
    let id = item.id.clone();
    let error = ui.theme.error;
    let remote = !id.starts_with("local:");
    let own = st.editable(&id).cloned();
    let here = st.list_here(&id).is_some();
    #[derive(Clone, Copy)]
    enum With { Play, Shuffle, Next, Last, Add, Download }
    let mut with = None;
    let add = item.kind == Kind::Album;
    let add_row = |ui: &mut Ui, with: &mut Option<With>| if add && act(ui, l, &SF_ADD_TO_PLAYLIST, s::ADD_TO_PLAYLIST) { *with = Some(With::Add) };
    if !card { add_row(ui, &mut with) }
    if card {
        if act(ui, l, &SF_PLAY, s::PLAY) { with = Some(With::Play) }
        if act(ui, l, &SF_SHUFFLE, s::SHUFFLE) { with = Some(With::Shuffle) }
        add_row(ui, &mut with);
    }
    if act(ui, l, &SF_PLAY_NEXT, s::PLAY_NEXT) { with = Some(With::Next) }
    if act(ui, l, &SF_PLAY_LAST, s::ADD_TO_QUEUE) { with = Some(With::Last) }
    if remote || here {
        let (icon, said) = match st.downloads.whole(&id, st.detail().filter(|d| d.id == id).map(|d| d.songs())) {
            crate::downloads::Whole::Waiting => (&SF_CLOCK, Some(tr(s::DOWNLOADING))),
            crate::downloads::Whole::Here => (&SF_DOWNLOADED, Some(tr(s::DOWNLOADED))),
            crate::downloads::Whole::No => (&SF_DOWNLOAD, None),
        };
        if row(ui, l, Some(icon), tr(s::DOWNLOAD_ALL), Line { value: said, ..Line::default() }) { with = Some(With::Download) }
    }
    if card {
        let label = match item.kind { Kind::Album => s::OPEN_ALBUM, Kind::Artist => s::OPEN_ARTIST, Kind::Playlist => s::OPEN_PLAYLIST, Kind::Other => s::OPEN };
        if act(ui, l, &SF_OPEN, label) { u.open = false; st.open_detail(item.clone()) }
    }
    if remote && matches!(item.kind, Kind::Album | Kind::Playlist) && act(ui, l, &SF_SHARE, s::SHARE) {
        u.open = false;
        let link = if item.kind == Kind::Playlist { format!("https://music.youtube.com/playlist?list={}", id.strip_prefix("VL").unwrap_or(&id)) } else { format!("https://music.youtube.com/browse/{id}") };
        st.share(ui, &link);
    }
    if item.kind == Kind::Playlist && !id.starts_with("local:group:") {
        let pinned = crate::library::pinned().contains(&id);
        if act(ui, l, &SF_PIN, if pinned { s::UNPIN } else { s::PIN }) { u.open = false; st.toggle_pin(&id) }
    }
    if own.is_some() || here {
        if act(ui, l, &SF_PENCIL, s::RENAME) { u.open = false; st.prompt(crate::prompts::What::Rename { page: id.clone(), title: own.as_ref().map(|p| p.title.clone()).or(st.list_here(&id).map(|l| l.title.clone())).unwrap_or_default() }) }
        if let Some(p) = &own { if act(ui, l, &SF_REORDER, s::REORDER_SONGS) { u.open = false; st.start_reorder(p.clone()) } }
        if u.sure.0 {
            if row(ui, l, Some(&SF_TRASH), &trf(s::DELETE_PLAYLIST_CONFIRMATION, &[&item.title]), Line { tint: Some(error), ..Line::default() }) {
                u.open = false;
                match &own { Some(p) => st.delete_list(p), None => st.delete_here(&id) }
            }
        } else if act(ui, l, &SF_TRASH, s::DELETE_PLAYLIST) { u.sure.0 = true }
    }
    if let Some(record) = st.downloads.record_for(&id) {
        if u.sure.1 {
            if row(ui, l, Some(&SF_TRASH), &trf(s::DELETE_DOWNLOAD_CONFIRMATION, &[&item.title]), Line { tint: Some(error), ..Line::default() }) { u.open = false; st.delete_collection(&record) }
        } else if act(ui, l, &SF_TRASH, s::DELETE_DOWNLOAD) { u.sure.1 = true }
    }
    let Some(with) = with else { return };
    u.open = false;
    let item = item.clone();
    st.with_songs(item, move |st, item, songs| match with {
        With::Play => st.play_songs(songs, 0, Some(false)),
        With::Shuffle => { let i = bcore::text::random() as usize % songs.len().max(1); st.play_songs(songs, i, Some(true)) }
        With::Next => st.queue_songs(songs, true),
        With::Last => st.queue_songs(songs, false),
        With::Add => st.add_to_playlist(songs, Some(item.title.clone())),
        With::Download => st.download_all(songs, (item.kind != Kind::Artist).then_some(item)),
    });
}
impl State {
    pub fn queue_songs(&mut self, songs: Vec<Song>, next: bool) {
        if self.blocked() { return }
        let n = songs.len();
        if n == 0 { return self.notify(tr(s::COULDNT_LOAD_TRACKS)) }
        self.enqueue(songs, next);
        let said = match (n, next) {
            (1, true) => tr(s::SONG_WILL_PLAY_NEXT).to_string(),
            (1, false) => tr(s::SONG_ADDED_TO_QUEUE).to_string(),
            (n, true) => many(s::SONGS_WILL_PLAY_NEXT, n),
            (n, false) => many(s::SONGS_ADDED_TO_QUEUE, n),
        };
        self.notify(said);
    }
    /// Does something with every song of a page, fetching them first when they aren't at hand.
    pub fn with_songs(&mut self, item: BrowseItem, f: impl FnOnce(&mut State, BrowseItem, Vec<Song>) + Send + 'static) {
        let stamp = |item: &BrowseItem, songs: Vec<Song>| -> Vec<Song> {
            songs.into_iter().map(|s| Song {
                album: s.album.clone().or((item.kind == Kind::Album).then(|| item.title.clone())), thumb: s.thumb.clone().or(item.thumb.clone()),
                source: Some(item.title.clone()), source_type: Some(SourceType::Browse), source_id: Some(item.id.clone()), ..s
            }).collect()
        };
        let open = self.detail().filter(|d| d.id == item.id && d.more.is_none() && !d.songs().is_empty()).map(|d| d.songs().to_vec());
        let known = open.or_else(|| self.local_songs(&item.id));
        if let Some(songs) = known {
            if songs.is_empty() { return self.notify(tr(s::COULDNT_LOAD_TRACKS)) }
            let songs = stamp(&item, songs);
            return f(self, item, songs);
        }
        let id = item.id.clone();
        self.tasks.run(move || yt::all_songs(&id).unwrap_or_default(), move |st, songs| {
            if songs.is_empty() { return st.notify(tr(s::COULDNT_LOAD_TRACKS)) }
            let songs = stamp(&item, songs);
            f(st, item, songs)
        });
    }
    fn toggle_pin(&mut self, id: &str) {
        const MOST_PINNED: usize = 5;
        let mut all = crate::library::pinned();
        if all.iter().any(|p| p == id) { all.retain(|p| p != id) }
        else if all.len() >= MOST_PINNED { return self.notify(trf(s::PINNED_PLAYLIST_LIMIT, &[&MOST_PINNED])) }
        else { all.push(id.into()) }
        cfg::set("pinned_playlists", &all.join("\n"));
    }
}

// ---- Orders ----

fn sorting(st: &mut State, ui: &mut Ui, u: &mut Up) {
    let t = ui.theme;
    let back = ui.click();
    ui.stack(m().fill().bg(BLACK.a(0.48)).block().tap_plain(&back), Al::TR, |ui| {
        let shape = r(28.0);
        let mods = m().pad4(0.0, TOP_BAR + 4.0 + if st.wide { 0.0 } else { st.caption }, 20.0, 0.0).intrinsic_w().clip(shape);
        let mods = if cfg::REDUCE_BLUR.on() { mods.bg(t.surface) } else { mods.frost(Frost::haze(24.0, t.surface.a(if t.dark { 0.65 } else { 0.60 }), 0.15).over(0.48).shape(shape)) };
        ui.col(mods.block().pad2(0.0, 8.0), Arr::Start, START, |ui| match u.what {
            Menu::LibrarySort => {
                let now = LibrarySort::now();
                for ((x, _), name) in LibrarySort::ALL.into_iter().zip([s::SORT_DEFAULT, s::SORT_TITLE_ASCENDING, s::SORT_TITLE_DESCENDING]) {
                    if choice(ui, tr(name), now == x, None) { x.keep(); u.open = false }
                }
            }
            Menu::SongSort => {
                let Some((id, numbered)) = st.detail().map(|d| (d.id.clone(), d.songs().iter().any(|s| s.track_no.is_some()))) else { return };
                let now = Sort::of(&id);
                let c = ui.click();
                let dated = matches!(now, Sort::AddedAsc | Sort::AddedDesc);
                let turn = ui.anim(if now == Sort::AddedAsc { 180.0 } else { 0.0 }, tween(200.0));
                ui.row(m().fill_w().min_h(48.0).tap(&c).pad2(20.0, 8.0), Arr::Start, MID, |ui| {
                    ui.text(m().weight(1.0), tr(s::SORT_DATE_ADDED_TOGGLE), t.t.body_large.c(t.on_surface));
                    if dated { ui.icon(m().size(24.0).layer(Layer { turn, ..Layer::default() }), &MD_ARROW_UPWARD, t.primary) }
                });
                if c.clicked { if now == Sort::AddedDesc { Sort::AddedAsc } else { Sort::AddedDesc }.keep(&id) }
                for (x, name) in [(Sort::Default, s::SORT_DEFAULT), (Sort::TrackNumber, s::SORT_TRACK_NUMBER), (Sort::TitleAsc, s::SORT_TITLE_ASCENDING), (Sort::TitleDesc, s::SORT_TITLE_DESCENDING)] {
                    if x == Sort::TrackNumber && !numbered { continue }
                    if choice(ui, tr(name), now == x, None) { x.keep(&id); u.open = false }
                }
            }
            _ => crate::local::folder_menu(st, ui, &mut u.open),
        });
    });
    if back.clicked { u.open = false }
}
/// A line of a short list, with a tick at the one that counts.
#[track_caller]
pub fn choice(ui: &mut Ui, label: &str, on: bool, icon: Option<&'static Icon>) -> bool {
    let t = ui.theme;
    let id = ui.id();
    let c = ui.key((id, label), |ui| ui.click());
    ui.row(m().fill_w().min_h(44.0).tap(&c).pad2(20.0, 10.0), Arr::Start, MID, |ui| {
        ui.text(m().weight(1.0), label, t.t.body_large.c(t.on_surface));
        if on { ui.icon_sized(&MD_CHECK, 24.0, t.primary) }
        else if let Some(i) = icon { ui.gap_w(16.0); ui.icon_sized(i, 20.0, t.on_surface_variant) }
    });
    c.clicked
}
