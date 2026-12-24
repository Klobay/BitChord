//! The full player in a window taller than it is wide, as on the phone: the picture over the controls, and
//! the words and the queue in its place.
use crate::cfg;
use crate::chrome::*;
use crate::lyrics;
use crate::mesh;
use crate::now::{self, Flight, Pane, Sleeve};
use crate::state::*;
use bcore::model::*;
use kit::*;
use std::rc::Rc;

const THUMB: f32 = 54.0;
const HEADER: f32 = 60.0;
/// Between the picture and the names.
const GAP: f32 = 20.0;
const TOP_PAD: f32 = 8.0;
const FOOT_PAD: f32 = 18.0;
const STRIP: f32 = 32.0;
/// How much of the picture's foot fades away when it fills the window's width.
const FADE: f32 = 0.42;
const SPREAD: f32 = 24.0;
const MOVE: f32 = 420.0;
/// How long the controls stay over the words, or over a clip, when nobody touches them.
const IDLE: f64 = 5.0;

#[derive(Clone, Copy, PartialEq)]
enum Way { None, Aside, Sheet, Queue }
/// What the tall player remembers.
pub struct Tall {
    /// It is the one that is shown.
    pub on: bool,
    was: Pane,
    /// The controls are shown over the words, the queue, and a clip.
    words: bool,
    list: bool,
    video: bool,
    since: Option<f64>,
    /// How much a list was scrolled when it was last looked at, and how far since it turned.
    seen: f32,
    run: f32,
    collapse: Anim,
    /// How far the queue is in, and whether it is being pulled.
    slide: Anim,
    pulled: bool,
    panel: Anim,
    deck: Anim,
    deck_seen: Anim,
    deck_on: bool,
    /// The controls' own height without the room spread among them, px.
    deck_h: Var<f32>,
    spread: f32,
    /// Down to where a picture as wide as the window reaches, px.
    hero: f32,
    /// The room above the controls when they were last all there, px.
    above: f32,
    way: Way,
    clip: (u64, bool),
}
impl Default for Tall {
    fn default() -> Tall {
        let (a, b) = (Anim::new(0.0), Anim::new(1.0));
        Tall {
            on: false, was: Pane::Main, words: false, list: true, video: true, since: None, seen: f32::NAN, run: 0.0, collapse: a, slide: a, pulled: false, panel: a,
            deck: b, deck_seen: b, deck_on: true, deck_h: Var::new(0.0), spread: 0.0, hero: 0.0, above: 0.0, way: Way::None, clip: (0, false),
        }
    }
}
impl Tall {
    /// The player is put up with `pane` showing.
    pub fn opened(&mut self, pane: Pane) {
        let k = if pane == Pane::Main { 0.0 } else { 1.0 };
        *self = Tall { on: self.on, was: pane, words: pane == Pane::Lyrics, collapse: Anim::new(k), panel: Anim::new(k), slide: Anim::new(if pane == Pane::Queue { 1.0 } else { 0.0 }), deck_h: self.deck_h.clone(), spread: self.spread, hero: self.hero, above: self.above, ..Tall::default() };
    }
    pub fn show_words(&mut self) { self.words = true; self.since = None }
}
impl State {
    /// A list of the player has been scrolled to `travel` in all: down hides the controls, up brings them back.
    pub fn scrolled(&mut self, ui: &mut Ui, travel: f32) {
        let choosing = self.full.queue.chosen.is_some();
        let pane = self.full.pane;
        let t = &mut self.full.tall;
        if !t.on { return }
        let by = if t.seen.is_nan() { 0.0 } else { travel - t.seen };
        t.seen = travel;
        if by == 0.0 { return }
        if t.run * by < 0.0 { t.run = 0.0 }
        t.run += by;
        if t.run.abs() < 20.0 * ui.dp { return }
        let show = t.run < 0.0;
        t.run = 0.0;
        if pane == Pane::Lyrics { t.words = show } else if !(show && choosing) { t.list = show }
        t.since = None;
        ui.again = true;
    }
}
fn mid(a: Bounds, b: Bounds, t: f32) -> Bounds { Bounds(lerp(a.0, b.0, t), lerp(a.1, b.1, t), lerp(a.2, b.2, t), lerp(a.3, b.3, t)) }
fn square(x: f32, y: f32, side: f32) -> Bounds { Bounds(x, y, x + side, y + side) }

pub fn tall(st: &mut State, ui: &mut Ui, song: &Song, root: u64, flight: Option<Flight>) {
    let (dp, now, w, h) = (ui.dp, ui.now, ui.w, ui.h);
    let px = |v: f32| (v * dp).round();
    let pane = st.full.pane;
    let choosing = st.full.queue.chosen.is_some();
    let (t, fade) = flight.map_or((1.0, 1.0), |f| (f.t, f.fade()));
    let fills = w / dp <= now::MAX_W + 2.0 * now::SIDE;
    let mixing = st.player.sound.mixing;
    let busy = st.full.scrub.is_some() || st.full.volume_held;
    let covered = st.full.drawer.is_some() || st.full.path || st.menu_open();

    // ---- What is open ----
    let clip = st.song_clip(song);
    let f = &mut st.full.tall;
    if f.was != pane {
        if pane == Pane::Queue { f.list = true; if f.was == Pane::Lyrics { f.slide.snap(1.0) } }
        if pane == Pane::Lyrics { f.words = true }
        (f.was, f.seen, f.run, f.since) = (pane, f32::NAN, 0.0, None);
    }
    if choosing { f.list = false }
    let panel = pane != Pane::Main;
    f.collapse.to(if panel { 1.0 } else { 0.0 }, tween(MOVE), now);
    if !f.pulled {
        let to = if pane == Pane::Queue { 1.0 } else { 0.0 };
        if f.slide.target != to || !f.slide.running && f.slide.value != to { let ms = MOVE * (to - f.slide.value).abs(); f.slide.launch(to, 0.0, tween(ms), now) }
    }
    if ui.still { f.collapse.snap(f.collapse.target); if !f.pulled { f.slide.snap(f.slide.target) } }
    let (collapse, slide) = (ui.run(&mut f.collapse), ui.run(&mut f.slide));
    let queue_leads = pane != Pane::Lyrics && (pane == Pane::Queue || f.pulled || slide > 0.001);
    let p = if queue_leads { slide } else { collapse };
    f.panel.to(if p >= 1.0 { 1.0 } else { 0.0 }, tween(200.0), now);
    let panel_seen = ui.run(&mut f.panel);

    // ---- The clip ----
    let moving = p > 0.0 || panel || f.pulled || t < 1.0;
    let whole = clip.as_ref().is_some_and(|c| c.spotify) && fills;
    let going = st.player.playing && !moving && (!covered || whole);
    let (film, film_seen) = match &clip { Some(c) => crate::clips::frame(st, ui, c, going), None => (None, 0.0) };
    let of = clip.as_ref().map_or(0, |c| hash(&c.url));
    let aspect = film.as_ref().map_or(0.0, |i| i.width() as f32 / i.height().max(1) as f32);
    let hero = fills && (whole || cfg::FULL_BLEED_ARTWORK.on());
    let stage = whole && film.is_some() && p < 0.5;
    over_clip(stage);
    let upright = hero && !whole && aspect > 0.0 && aspect < 1.0;
    let film_a = film_seen * (1.0 - 2.0 * p).clamp(0.0, 1.0);

    let f = &mut st.full.tall;
    if f.clip != (of, stage) || panel && stage { f.clip = (of, stage); f.video = true; f.since = None }
    if stage && mixing { f.video = true }
    // Left alone, the controls go away.
    let idles = !busy && if pane == Pane::Lyrics { f.words } else { stage && f.video && st.player.playing && !panel && !mixing };
    if idles {
        let until = *f.since.get_or_insert(now) + IDLE;
        if now >= until { f.since = None; if pane == Pane::Lyrics { f.words = false } else { f.video = false } } else { ui.at_time(until) }
    } else { f.since = None }

    // ---- The controls coming and going ----
    let on = match pane { Pane::Lyrics => f.words, Pane::Queue => f.list && !choosing, Pane::Main => true } && (!stage || f.video || mixing);
    if on != f.deck_on {
        f.deck_on = on;
        if ui.still { f.deck.snap(if on { 1.0 } else { 0.0 }); f.deck_seen.snap(1.0) }
        else if on && !panel && p > 0.0 && f.deck.value < 1.0 {
            f.deck.snap(1.0);
            f.deck_seen.snap(0.0);
            f.deck_seen.launch(1.0, 0.0, tween_with(700.0, Ease::Linear), now);
        } else {
            if on { f.deck_seen.snap(1.0) }
            f.deck.to(if on { 1.0 } else { 0.0 }, tween(MOVE), now);
        }
    }
    let (reveal, deck_seen) = (ui.run(&mut f.deck), ui.run(&mut f.deck_seen));

    // ---- Where everything stands ----
    let top = px(crate::bars::caption(ui));
    let strip = px(STRIP);
    let wide = (w - 2.0 * px(now::SIDE)).min(px(now::MAX_W));
    let left = ((w - wide) / 2.0).round();
    let box_top = top + strip + px(TOP_PAD);
    let host = h - top - strip;
    let pads = px(TOP_PAD) + px(FOOT_PAD);
    let (gap, header, thumb) = (px(GAP), px(HEADER), px(THUMB));
    let bare = f.deck_h.get();
    if !panel && !f.pulled && p == 0.0 && (!stage || reveal >= 0.999) {
        // What is left over above and below the picture goes between the controls instead.
        let room = host - pads - bare;
        let spare = (room - wide.min(room - gap - header) - gap - header).max(0.0);
        f.spread = 2.0 * (spare.min(2.0 * px(SPREAD)) / 2.0).round();
    }
    let spread = f.spread;
    let deck_h = bare + spread;
    let room = (host - pads - (deck_h * reveal).round()).max(0.0);
    if stage && reveal >= 0.999 || f.above == 0.0 { f.above = room }
    let want = wide.min(room + spread - gap - header);
    let full = want.min(room - gap - header).max(thumb);
    let group = ((room - full - gap - header) / 2.0).max(0.0);
    let banner = box_top + group + full + gap / 2.0;
    if pane != Pane::Lyrics || f.hero == 0.0 { f.hero = banner }
    let (hero_h, above) = (f.hero, f.above);
    let card = {
        let side = lerp(full, thumb, p).round();
        square(left + lerp((wide - full) / 2.0, 0.0, p).round(), box_top + lerp(group, 0.0, p).round(), side)
    };
    let names_y = lerp(group + full + gap, 0.0, p);
    let names_y = if stage { lerp((above + deck_h - header).max(0.0), names_y, reveal) } else { names_y };
    let names_y = names_y - lerp(0.0, (HEADER - THUMB) / 2.0 * dp, p);

    // ---- The picture ----
    let url = song.art(PLAYER_ART);
    let there = ui.images.get(&url, w.max(hero_h)).is_some();
    let share = ui.anim(if hero && (there || film.is_some()) { 1.0 } else { 0.0 }, tween(MOVE));
    let share = if hero_h > 0.0 { share } else { 0.0 };
    let taller = ui.anim(if cfg::PORTRAIT_COVER.on() && hero && (clip.is_none() || upright) { 1.0 } else { 0.0 }, tween(MOVE));
    let cover_h = if taller > 0.0 { hero_h + ((w * 4.0 / 3.0).min(h).max(hero_h) - hero_h) * taller } else { hero_h };
    let film_h = if !upright { 0.0 } else if aspect >= w / h { w / aspect } else { h };
    let breath = ui.anim(if st.player.playing { 1.0 } else { 0.86 }, spring(0.75, 200.0));
    let rest_scale = breath + (1.0 - breath) * p;
    let rest = mid(card, mid(Bounds(0.0, 0.0, w, cover_h), square(left, box_top, thumb), p), share);
    let shown = share * (1.0 - p) * t;
    let open_scale = rest_scale + (1.0 - rest_scale) * share;
    let aside = { let f = &mut st.full; ui.run(&mut f.swipe) } * (1.0 - p) * t;
    let hides = if hero && film.is_some() { 1.0 - film_a * fade } else { 1.0 };
    let film_in = film.clone().filter(|_| !hero && film_a > 0.0).map(|i| (i, film_a));
    let picture = Sleeve {
        at: flight.map_or(rest, |f| f.at(rest)), card: flight.map_or(card, |f| f.at(card)), url: url.clone(), px: w.max(hero_h),
        corner: { let c = 8.0 * (1.0 - shown); flight.map_or(c, |f| f.corner(c)) },
        lift: 10.0 * (1.0 - 2.0 * shown).max(0.0) * t, scale: 1.0 + (open_scale - 1.0) * t, shift: (aside * (1.0 - share), aside * share), alpha: hides, note: 1.0 - 0.5 * p,
        foot: (shown, (hero_h * FADE / cover_h.max(1.0)).clamp(0.0, 1.0)), clip: film_in, rests: !moving && (share == 0.0 || share == 1.0),
    };

    // ---- Behind it ----
    let theme = cfg::text("player_theme", "DEFAULT");
    let tablet = w / dp >= 700.0;
    let simple = tablet || theme == "SIMPLE";
    let blurred = ui.anim(if simple && !stage || panel { 1.0 } else { 0.0 }, tween(360.0));
    if !simple && blurred < 1.0 && !stage {
        if theme == "LEGACY" { mesh::legacy(st, ui, song) } else {
            let seam = if upright { film_h } else if hero { cover_h } else { 0.0 };
            let look = !moving && !whole;
            mesh::backdrop(st, ui, song, film.as_ref().filter(|_| film_seen > 0.0 && !whole).map(|i| (of, i)), seam, look);
        }
    }
    if blurred > 0.0 { ui.stack(m().fill().alpha(blurred), Al::TL, |ui| now::backdrop(st, ui, song)); }
    else if !moving { let _ = ui.images.get(&soft_url(&url, 128, 10.5, 0.0), 128.0); }
    if let Some(i) = film.clone().filter(|_| hero && film_a > 0.0) {
        let (tall, foot) = if whole { (h, 0.0) } else if upright { (film_h, (hero_h * FADE / film_h).clamp(0.0, 1.0)) } else { (hero_h, FADE) };
        ui.space(m().w_px(w).h_px(tall).draw(move |d| {
            if foot <= 0.0 { return draw_image(d, &i, Fit::Crop, film_a) }
            d.c.save_layer_alpha_f(d.rect(), film_a);
            draw_image(d, &i, if upright { Fit::Inside } else { Fit::Crop }, 1.0);
            let mut p = vertical_at(&[(1.0 - foot, BLACK), (1.0, CLEAR)]).paint(d.w, d.h, d.dp);
            p.set_blend_mode(sk::BlendMode::DstIn);
            d.c.draw_rect(d.rect(), &p);
            d.c.restore();
        }));
        if upright && aspect < 0.7 && !simple && theme != "LEGACY" { ui.space(m().fill().alpha(film_a).bg(vertical_at(&[(0.0, CLEAR), (0.40, CLEAR), (1.0, BLACK.a(0.70))]))) }
    }
    let controls = stage && st.full.tall.video;
    let quick = tween(MOVE);
    let tr = Tr::fade(quick).and_slide(0.0, 1.0, quick);
    ui.visible(controls, m().at(Al::BC).fill_w().fill_hf(0.56), tr, tr, |ui| {
        const TO: f32 = 0.28;
        if cfg::REDUCE_BLUR.on() || covered { return ui.space(m().fill().bg(vertical_at(&[(0.0, CLEAR), (TO, BLACK.a(0.40)), (1.0, BLACK.a(0.40))]))) }
        let f = Frost { mask: Some(vertical_at(&[(0.0, CLEAR), (TO, BLACK), (1.0, BLACK)])), ..Frost::live(48.0, CLEAR) };
        ui.space(m().fill().frost(f));
    });
    let dim = ui.anim(if controls { 0.5 } else { 0.0 }, quick);
    if dim > 0.0 { ui.space(m().fill().bg(BLACK.a(dim))) }

    // ---- What a hand does to it ----
    let id = ui.id();
    let c = ui.click_on(id, stage && !mixing);
    if c.clicked { let f = &mut st.full.tall; f.video = !f.video; f.since = None }
    ui.space(m().fill().hit(id, hit::DRAG).tap_plain(&c));
    let below = ui.id();
    let d = [root, id, below].map(|i| ui.drag_on(i)).into_iter().find(|d| d.started || d.on || d.ended).unwrap_or_default();
    let band = if panel || slide > 0.01 { (box_top - px(TOP_PAD), box_top + header) } else { (box_top + group, box_top + group + full + gap + header) };
    if d.started {
        let from = d.at.1 - d.total.1;
        st.full.tall.way = if d.total.0.abs() > d.total.1.abs() {
            if pane != Pane::Queue && !covered && st.begin_slide(song) { Way::Aside } else { Way::None }
        } else if from < top + strip { Way::Sheet }
        else if from < band.0 || from > band.1 { Way::None }
        else if !panel && d.total.1 < 0.0 { Way::Queue } else { Way::Sheet };
    }
    let mut to = 0.0;
    if d.on || d.ended {
        match st.full.tall.way {
            Way::Aside if d.on => { to = d.total.0 * 0.35; st.slide_by(d.total.0) }
            Way::Aside => st.end_slide(d.total.0, 72.0 * dp, now),
            Way::Sheet if d.id != root => now::pull_sheet(st, ui, &d),
            Way::Queue => {
                let f = &mut st.full.tall;
                f.slide.snap((-d.total.1 / (full + gap).max(1.0)).clamp(0.0, 1.0));
                f.pulled = d.on;
                if d.ended {
                    let flick = -d.speed.1;
                    let open = if flick.abs() >= 450.0 * dp { flick > 0.0 } else { f.slide.value >= 0.3 };
                    if open { st.set_pane(Pane::Queue) }
                }
                ui.animate();
            }
            _ => {}
        }
        if d.ended { st.full.tall.way = Way::None }
    }
    st.full.swipe.to(to, spring_px(1.0, 400.0), now);

    // ---- The strip at the top ----
    let glow = st.look(&url).map_or(0.0, |l| l.seed.top.clamp(0.0, 1.0));
    let dark = 0.16 + 0.49 * glow;
    let dark = if panel || st.full.drawer.is_some() || st.full.path { dark.max(0.40) } else { dark };
    let stops: Vec<(f32, Color)> = (0..8).map(|i| i as f32 / 7.0).map(|t| (t, BLACK.a(dark * (1.0 - t).powf(1.5)))).collect();
    let veil = ui.anim(if !stage || controls { 1.0 } else { 0.0 }, tween(180.0));
    let flies = flight.is_some();
    if !flies { now::sleeve(ui, picture) } else { st.full.flying = Some(picture) }
    ui.space(m().fill_w().h_px(top + strip).bg(vertical_at(&stops)));
    if !cfg::HIDE_SONG_STATUS.on() && p < 0.999 {
        ui.stack(m().fill_w().h_px(top + strip).pad4(now::SIDE, 0.0, now::SIDE, 1.0).alpha((1.0 - p) * veil), Al::BC, |ui| now::origin(st, ui, song));
    }
    if !cfg::HIDE_PLAYER_HANDLE.on() {
        let y = top + lerp(6.0, (STRIP - 5.0) / 2.0, p) * dp;
        ui.stack(m().fill_w().offset_px(0.0, y.round()), Al::TC, |ui| ui.space(m().size2(38.0, 5.0).alpha(veil).lift(2.0, r(3.0)).then(additive(m().clip(r(3.0)))).bg(white(0.70))));
    }

    // ---- Over the picture ----
    let c = ui.click_if(panel);
    let foot = 26.0 * dp * if stage { 1.0 - p } else { share * (1.0 - p) };
    let on_card = m().offset_px(card.0, card.1).w_px(card.w()).h_px(card.h()).layer(Layer { sx: rest_scale, sy: rest_scale, tx: aside, ..Layer::default() });
    ui.stack(on_card.when(panel, |m| m.hit(below, hit::DRAG).tap_plain(&c)), Al::BC, |ui| {
        if cfg::NERD_STATS.on() && p < 0.5 { ui.col(m().pad2(10.0, 8.0).alpha((1.0 - 2.0 * p) * veil).shift(0.0, foot), Arr::Start, MID, |ui| now::nerd_stats(st, ui)); }
    });
    if c.clicked { st.set_pane(Pane::Main) }
    let start = lerp(0.0, 12.0 * dp + thumb, p).round();
    ui.row(m().offset_px(left + start, (box_top + names_y).round()).w_px(wide - start).h(HEADER), Arr::Start, MID, |ui| now::title_row(st, ui, song, Some(p)));

    // ---- The words, or the queue ----
    let under = (deck_h * reveal).round();
    if pane == Pane::Lyrics && p >= 1.0 {
        let controls = st.full.tall.words;
        ui.stack(m().offset_px(left, box_top + header).w_px(wide).h_px((room - header).max(0.0)).alpha(panel_seen), Al::TL, |ui| lyrics::tall_pane(st, ui, controls));
    }
    let pulled = st.full.tall.pulled;
    if pane != Pane::Lyrics && (pulled || pane == Pane::Queue && slide > 0.01 && p >= 1.0) {
        let a = if pulled { ((slide - 0.45) / 0.55).clamp(0.0, 1.0) } else { panel_seen };
        st.full.queue.under = under;
        let mods = m().offset_px(left, box_top + header).w_px(wide).h_px((host - pads - header).max(0.0)).layer(Layer { alpha: a, ty: (1.0 - slide) * 26.0 * dp, ..Layer::default() });
        ui.stack(mods, Al::TL, |ui| crate::queue_panel::queue_panel(st, ui));
    }
    st.full.queue.under = if pane == Pane::Queue || pulled { under } else { 0.0 };

    // ---- The controls ----
    if reveal <= 0.0 && !st.full.tall.deck_on { return }
    let told = st.full.tall.deck_h.clone();
    let measure: Measure = Rc::new(move |ui, kids, con| {
        let mut size = (0f32, 0f32);
        for &k in kids { let s = ui.measure(k, Con::new(con.maxw, con.maxw, 0.0, INF)); size = (size.0.max(s.0), size.1 + s.1) }
        if (told.get() - (size.1 - spread)).abs() > 0.5 { told.set(size.1 - spread); ui.again = true }
        size
    });
    ui.custom(m().offset_px(left, h - under).w_px(wide).req_h(deck_h / dp).alpha(deck_seen), measure, |ui| {
        ui.col(m().fill_w(), Arr::Start, MID, |ui| deck(st, ui, song, spread / dp));
    });
}
fn deck(st: &mut State, ui: &mut Ui, song: &Song, spread: f32) {
    let words = st.full.pane == Pane::Lyrics;
    let line = 32.0;
    let hidden = cfg::HIDE_LYRICS_PREVIEW.on() || !cfg::SYNCED_LYRICS.on();
    let slot = ui.anim(if hidden && !words { 0.0 } else { line }, SPRING);
    ui.stack(m().fill_w().h(slot).when(slot < line, |m| m.clip_box()), Al::CL, |ui| {
        if words { ui.stack(m().fill_w().offset(0.0, 6.0).pad2(0.0, 4.0), Al::CL, |ui| lyrics::status(st, ui, m())); } else if !hidden { lyrics::strip(st, ui, song) }
    });
    now::scrubber(st, ui);
    if cfg::HIDE_VOLUME_BAR.on() {
        let run = 8.0 + 12.0 + 6.0 + spread + 32.0;
        ui.gap_h(run / 2.0 - 4.5);
        now::transport(st, ui, false);
        ui.gap_h(run / 2.0 + 4.5);
    } else {
        ui.gap_h(8.0 + spread / 2.0);
        now::transport(st, ui, false);
        ui.gap_h(12.0 + spread / 2.0);
        now::volume(st, ui);
        ui.gap_h(6.0);
    }
    now::actions(st, ui, true);
    ui.gap_h(18.0);
}
