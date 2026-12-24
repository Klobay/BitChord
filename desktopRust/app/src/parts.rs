//! Pieces many pages share: song rows, cards, headers, placeholders, buttons and fields.
use crate::art;
use crate::cfg;
use crate::icons::*;
use crate::strings::*;
use bcore::model::*;
use kit::*;
use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;

pub const GUTTER: f32 = 16.0;
pub const CARD_W: f32 = 150.0;
pub const FLOATING_W: f32 = 440.0;
pub const LOGO_ASPECT: f32 = 730.0 / 484.0;
pub fn track_column(room: f32) -> f32 { (room * 0.88).min(400.0) }
/// Columns and the width of a card, for a page of cards.
pub fn grid(room: f32) -> (usize, f32) {
    let n = (((room + 12.0) / 152.0) as usize).clamp(2, 5);
    (n, (room - 12.0 * (n - 1) as f32) / n as f32)
}
/// What the pointer just did to something that opens and has a menu.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Did { Nothing, Open, More((f32, f32)) }
impl Did {
    pub fn any(self) -> bool { self != Did::Nothing }
    pub fn of(c: &Click) -> Did { if c.held { Did::More(c.at) } else if c.clicked { Did::Open } else { Did::Nothing } }
    pub fn or(self, other: Did) -> Did { if self.any() { self } else { other } }
}
/// What is playing, for the rows showing it.
#[derive(Clone, Default)]
pub struct Now { pub song: Option<Song>, pub playing: bool }
impl Now {
    /// Which of a shelf's items is playing.
    pub fn among(&self, items: &[Item]) -> Option<usize> {
        let s = self.song.as_ref()?;
        items.iter().position(|i| i.video.as_deref() == Some(&s.id))
            .or_else(|| items.iter().position(|i| i.video.is_some() && i.title == s.title && i.subtitle == s.artist))
    }
}
thread_local! {
    static DOWNLOADED: RefCell<HashSet<String>> = RefCell::default();
}
pub fn set_downloaded(ids: HashSet<String>) { DOWNLOADED.set(ids) }
pub fn is_downloaded(id: &str) -> bool { DOWNLOADED.with_borrow(|d| d.contains(id)) }

pub fn thumb_edge(m: M, shape: Shape, t: &Theme) -> M { m.border(1.0, if t.dark { WHITE.a(0.15) } else { BLACK.a(0.15) }, shape) }
/// A picture with its corners rounded and a fine edge.
#[track_caller]
pub fn cover(ui: &mut Ui, mods: M, url: &str, px: f32, corner: f32) {
    let t = ui.theme;
    ui.image(mods.clip(r(corner)).then(thumb_edge(m(), r(corner), &t)).bg(t.surface_variant), url, px, Fit::Crop);
}
pub fn track_size(h: f32, video: bool) -> M { if video { m().size2(h * 16.0 / 9.0, h) } else { m().size(h) } }

/// The three bars over a playing song's picture.
pub fn playing_bars(ui: &mut Ui, mods: M) {
    let v = ui.remember(|| (0f64, 0f64));
    let (mut ms, last) = v.get();
    if art::moving() && !ui.still {
        if last > 0.0 { ms += (ui.now - last) * 1000.0 }
        v.set((ms, ui.now));
        ui.at_time(ui.now + 0.025);
    } else { v.set((ms, 0.0)) }
    ui.stack(mods.size(24.0).clip(r(6.0)).bg(BLACK.a(0.52)), Al::C, |ui| {
        ui.space(m().size2(13.0, 14.0).draw(move |d| for (i, low) in [0.38f32, 0.78, 0.52].into_iter().enumerate() {
            let (long, peak) = (520.0 + i as f64 * 130.0, 260.0 + i as f64 * 50.0);
            let mut t = ms % (2.0 * long);
            if t > long { t = 2.0 * long - t }
            let k = if t <= peak { low + (1.0 - low) * (t / peak) as f32 } else { 1.0 - (1.0 - low) * ((t - peak) / (long - peak)) as f32 };
            let h = d.h * k;
            d.round(kit::sk::Rect::from_xywh(i as f32 * 5.0 * d.dp, d.h - h, 3.0 * d.dp, h), 1.5 * d.dp, WHITE);
        }));
    });
}
/// Material's waiting circle.
pub fn spinner(ui: &mut Ui, mods: M, width: f32, color: Color) {
    ui.animate();
    let t = ((ui.now * 1000.0) % 6000.0) as f32;
    let step = |t: f32| {
        const E: Ease = Ease::Cubic(0.05, 0.7, 0.1, 1.0);
        let mut v = 0.0;
        for (from, to, at) in [(0.0, 300.0, 0.0), (1500.0, 1800.0, 90.0), (3000.0, 3300.0, 180.0), (4500.0, 4800.0, 270.0)] {
            if t >= from { v = at + 90.0 * E.at(((t - from) / (to - from)).min(1.0)) }
        }
        v
    };
    const E: Ease = Ease::Cubic(0.2, 0.0, 0.0, 1.0);
    let sweep = if t < 3000.0 { lerp(0.1, 0.87, E.at(t / 3000.0)) } else { lerp(0.87, 0.1, E.at((t - 3000.0) / 3000.0)) } * 360.0;
    let turn = t / 6000.0 * 1080.0 + step(t) - 90.0;
    ui.space(mods.draw(move |d| {
        let w = width * d.dp;
        d.c.draw_arc(kit::sk::Rect::new(w / 2.0, w / 2.0, d.w - w / 2.0, d.h - w / 2.0), turn, sweep, false, &stroke(color, w, true));
    }));
}
/// The small box with an E on explicit songs.
pub fn explicit_badge(ui: &mut Ui, color: Color) {
    let t = ui.theme;
    let letter = ui.measure_text("E", t.t.label_small.sz(9.5).w(800).ls(0.0).c(BLACK), INF);
    let side = 9.5 * 0.705 / 0.52;
    ui.space(m().size(side).layer(Layer { apart: true, ..Layer::default() }).draw(move |d| {
        d.round(d.rect(), 2.0 * d.dp, color);
        let mut p = fill(BLACK);
        p.set_blend_mode(kit::sk::BlendMode::DstOut);
        letter.draw_with(d.c, (d.w - letter.w) / 2.0, (d.h + 9.5 * 0.705 * d.dp) / 2.0 - letter.baseline, &p);
    }));
}
pub fn song_title(ui: &mut Ui, mods: M, title: &str, explicit: bool, style: TS) {
    ui.row(mods, Arr::Start, MID, |ui| {
        if explicit { explicit_badge(ui, style.color); ui.gap_w(6.0) }
        ui.text(m().weight_loose(1.0), title, style.one());
    });
}
/// One line that fades out at its end instead of being cut with dots.
pub fn fading_line(ui: &mut Ui, mods: M, text: &str, style: TS) {
    let v = ui.remember(|| std::rc::Rc::new(RefCell::new(None::<std::rc::Rc<Laid>>)));
    let long = v.get();
    let long2 = long.clone();
    let mods = mods.draw_with(move |d, content| {
        if !long2.borrow().as_ref().is_some_and(|l| l.cut) { return content() }
        d.c.save_layer(&Default::default());
        content();
        fade_edge(d, 0.0, 1.0, 36.0);
        d.c.restore();
    });
    let laid = ui.text(mods, text, style.no_wrap().clip(1));
    *long.borrow_mut() = laid.borrow().clone();
    v.set(laid);
}
/// Takes away the left and right ends of what is drawn so far, softly.
pub fn fade_edge(d: &D, start: f32, end: f32, width: f32) { fade_ends(d, start, end, width, false) }
/// The ends of an up and down list, gone over `top` and `bottom` pixels.
pub fn fade_list(d: &D, content: &dyn Fn(), top: f32, bottom: f32) {
    d.c.save_layer(&sk::canvas::SaveLayerRec::default().bounds(&d.rect()));
    content();
    let edge = |from: f32, to: f32, a: Color, b: Color| {
        let mut p = fill(BLACK);
        p.set_shader(gradient(Way::Linear((0.0, from).into(), (0.0, to).into()), &[(0.0, a), (1.0, b)]));
        p.set_blend_mode(sk::BlendMode::DstIn);
        d.c.draw_rect(d.rect(), &p);
    };
    edge(0.0, top.max(0.01), BLACK.a(0.0), BLACK);
    edge(d.h - bottom, d.h, BLACK, BLACK.a(0.0));
    d.c.restore();
}
/// Reaches `gutter` dp past where it stands on both sides.
#[track_caller]
pub fn bleed(ui: &mut Ui, mods: M, gutter: f32, f: impl FnOnce(&mut Ui)) {
    let wide: Measure = Rc::new(move |ui, kids, con| {
        let g = ui.px(gutter);
        let mut h = 0f32;
        for &k in kids {
            let s = ui.measure(k, Con::new(con.maxw + 2.0 * g, con.maxw + 2.0 * g, 0.0, con.maxh));
            ui.nodes[k].x = -g;
            h = h.max(s.1);
        }
        (con.maxw, h)
    });
    ui.custom(mods, wide, |ui| { ui.stack(m().fill(), Al::TL, f); });
}
/// Takes away the ends along either way.
pub fn fade_ends(d: &D, start: f32, end: f32, width: f32, vertical: bool) {
    const STEPS: usize = 16;
    let long = if vertical { d.h } else { d.w };
    let part = (width * d.dp / long).min(0.5);
    let ease = |t: f32| t * t * t * (t * (t * 6.0 - 15.0) + 10.0);
    let stop = |i: usize, gone: f32| BLACK.a(1.0 - gone.clamp(0.0, 1.0) * (1.0 - ease(i as f32 / STEPS as f32)));
    let mut stops: Vec<(f32, Color)> = if start > 0.0 { (0..=STEPS).map(|i| (part * i as f32 / STEPS as f32, stop(i, start))).collect() } else { vec![(0.0, BLACK)] };
    if end > 0.0 { stops.extend((0..=STEPS).rev().map(|i| (1.0 - part * i as f32 / STEPS as f32, stop(i, end)))) } else { stops.push((1.0, BLACK)) }
    let mut p = if vertical { vertical_at(&stops) } else { horizontal_at(&stops) }.paint(d.w, d.h, d.dp);
    p.set_blend_mode(kit::sk::BlendMode::DstIn);
    d.c.draw_rect(d.rect(), &p);
}

/// Everything a song's row can show. The defaults suit a plain list.
#[derive(Clone, Copy)]
pub struct RowLook<'a> {
    pub number: Option<usize>, pub sub: Option<Color>, pub tint: Option<Color>, pub now: Option<&'a Now>, pub search: bool,
    pub selected: bool, pub quality: bool, pub more: bool, pub badge: bool, pub waiting: bool, pub missing: bool,
}
impl Default for RowLook<'_> {
    fn default() -> Self {
        RowLook { number: None, sub: None, tint: None, now: None, search: false, selected: false, quality: false, more: true, badge: true, waiting: false, missing: false }
    }
}
pub fn song_row(ui: &mut Ui, mods: M, song: &Song, look: RowLook) -> Did { song_row_with(ui, mods, song, look, |_| {}) }
pub fn song_row_with(ui: &mut Ui, mods: M, song: &Song, look: RowLook, trailing: impl FnOnce(&mut Ui)) -> Did {
    let t = ui.theme;
    let sub = look.sub.unwrap_or(t.on_surface_variant);
    let tint = look.tint.unwrap_or(t.primary);
    let current = look.now.is_some_and(|n| n.song.as_ref().is_some_and(|s| s.id == song.id));
    let playing = current && look.now.is_some_and(|n| n.playing);
    let lit = current && !look.search;
    let title = ui.anim_color(if lit { tint } else { t.on_background }, SPRING);
    let back = ui.anim_color(if lit || look.selected { tint.a(0.14) } else { tint.a(0.0) }, SPRING);
    let c = ui.click();
    let mut did = Did::of(&c);
    let lifted = ui.lifting(c.id, (GUTTER, GUTTER));
    let ready = !look.waiting && !look.missing;
    ui.row(mods.fill_w().alpha(if look.missing { 0.45 } else { 1.0 }).bg(back).tap(&c).pad2(GUTTER, 4.0), Arr::Start, MID, |ui| {
        if let Some(n) = look.number {
            ui.stack(m().w(24.0).h(52.0), Al::C, |ui| {
                if look.search && playing { playing_bars(ui, m()) }
                else if current { ui.icon_sized(if playing { &MD_GRAPHIC_EQ } else { &MD_PLAY_ARROW }, 22.0, tint) }
                else { ui.text(m(), n.to_string(), t.t.body_large.no_wrap().c(sub)); }
            });
            ui.gap_w(GUTTER);
        } else {
            ui.stack(track_size(52.0, song.is_video), Al::C, |ui| {
                let size = if song.is_video { 93.0 } else { 52.0 };
                cover(ui, m().fill(), &song.art(ROW_ART), size, 8.0);
                if look.search && playing { playing_bars(ui, m()) }
            });
            ui.gap_w(14.0);
        }
        ui.col(m().weight(1.0), Arr::Start, START, |ui| {
            song_title(ui, m(), &song.title, song.explicit, t.t.title_medium.c(title));
            ui.gap_h(2.0);
            let line = [Some(song.artist.as_str()).filter(|a| !a.trim().is_empty()), song.download_format.as_deref()].into_iter().flatten().collect::<Vec<_>>().join(" · ");
            let quality = if look.quality { Quality::of(song) } else { None };
            ui.row(m(), Arr::Start, MID, |ui| {
                let style = t.t.body_medium.c(sub);
                if let Some(q) = quality { quality_badge(ui, q, style) }
                ui.text(m(), if quality.is_some() && !line.is_empty() { format!(" · {line}") } else { line }, style.one());
            });
        });
        if look.badge && is_downloaded(&song.id) { ui.gap_w(8.0); ui.icon_sized(&MD_DOWNLOAD_DONE, 16.0, tint) }
        if look.selected { ui.gap_w(8.0); ui.icon_sized(&MD_CHECK_CIRCLE, 20.0, tint) }
        if current && look.number.is_none() && !look.search {
            ui.gap_w(8.0);
            ui.icon_sized(if playing { &MD_GRAPHIC_EQ } else { &MD_PLAY_ARROW }, 20.0, tint);
        }
        if look.waiting { ui.gap_w(8.0); spinner(ui, m().size(16.0), 2.0, sub) }
        else if let Some(d) = &song.duration { ui.gap_w(8.0); ui.text(m(), d.as_str(), t.t.label_medium.no_wrap().c(sub)); }
        if ready { trailing(ui) }
        if look.more && ready && !lifted { did = more_button(ui, m(), sub, 20.0).or(did) }
    });
    did
}
/// Three dots, hanging 14 into the page's edge.
pub fn more_button(ui: &mut Ui, mods: M, tint: Color, size: f32) -> Did {
    let c = ui.click();
    ui.stack(mods.w(22.0).h(36.0), Al::CL, |ui| {
        ui.stack(m().req_size(36.0, 36.0).offset(7.0, 0.0).clip(CIRCLE).tap(&c), Al::C, |ui| ui.icon_sized(&MD_MORE_VERT, size, tint));
    });
    if c.clicked || c.held {
        // Menus open from under the button.
        let at = ui.rect(c.id).map_or(c.at, |b| (b.2, b.3));
        Did::More(at)
    } else { Did::Nothing }
}
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Quality { Atmos, HiRes, Lossless, High }
impl Quality {
    pub fn of(s: &Song) -> Option<Quality> {
        Some(match s.quality.as_deref()?.to_uppercase().as_str() {
            "DOLBY" => Quality::Atmos,
            "HI-RES" | "HIRES" => Quality::HiRes,
            "LOSSLESS" | "FLAC" | "ALAC" | "WAV" => if s.hi_res { Quality::HiRes } else { Quality::Lossless },
            "HIGH" | "320" => Quality::High,
            _ => return None,
        })
    }
    pub fn name(self) -> &'static str {
        match self { Quality::Atmos => "Dolby Atmos", Quality::HiRes => tr(s::HI_RES_LOSSLESS), Quality::Lossless => tr(s::LOSSLESS), Quality::High => tr(s::HIGH_QUALITY) }
    }
}
pub fn quality_badge(ui: &mut Ui, q: Quality, style: TS) {
    let icon = match q { Quality::Atmos => &IC_DOLBY_ATMOS, Quality::HiRes | Quality::Lossless => &IC_LOSSLESS, Quality::High => &MD_HEADPHONES };
    if q == Quality::High { ui.icon_sized(icon, 12.0, style.color) } else { ui.icon(m().size2(icon.w, icon.h), icon, style.color) }
    ui.gap_w(4.0);
    ui.text(m(), q.name(), style.no_wrap());
}

// ---- Headers and cards ----

pub fn large_title(t: &Theme) -> TS { t.t.title_large.sz(20.0).lh(26.0) }
/// A shelf's heading. True when its "show all" was clicked.
pub fn section(ui: &mut Ui, title: &str, sub: &str, all: bool, large: bool) -> bool {
    let t = ui.theme;
    let c = ui.click_if(all);
    let title = shelf_title(title);
    ui.row(m().pad2(GUTTER, 10.0).fill_w(), Arr::Start, MID, |ui| {
        ui.col(m().weight(1.0), Arr::Start, START, |ui| {
            ui.row(if large && all { m().tap(&c) } else { m() }, Arr::Start, MID, |ui| {
                ui.text(m().weight_loose(1.0), title, if large { large_title(&t) } else { t.t.title_medium }.lines(2).c(t.on_background));
                if large && all { ui.icon(m().offset(-2.0, 0.0).size(28.0), &BC_CHEVRON_RIGHT, t.on_surface_variant) }
            });
            if !large && !sub.trim().is_empty() { ui.text(m(), shelf_subtitle(sub), t.t.body_medium.one().c(t.on_surface_variant)); }
        });
        if all && !large { ui.text(m().tap(&c).pad4(12.0, 4.0, 0.0, 4.0), tr(s::SHOW_ALL), t.t.title_small.c(t.primary)); }
    });
    c.clicked
}
/// A row of cards. `f` builds each; the row's place is kept under the caller's key.
pub fn shelf_row(ui: &mut Ui, n: usize, gap: f32, state: Option<&Var<ListState>>, f: impl FnMut(&mut Ui, usize)) {
    let own = ui.list_state();
    let st = state.cloned().unwrap_or(own);
    let still = !st.with(|s| s.moving());
    art::with_motion(still, || ui.list(m().fill_w(), &st, row().pad(GUTTER, GUTTER).gap(gap), |ui, l| l.items(ui, n, |i| i, f)));
}
pub fn shelf(ui: &mut Ui, sh: &Shelf, now: &Now, large: bool, mut hit: impl FnMut(Did, &Item)) {
    ui.col(m().fill_w().pad4(0.0, 0.0, 0.0, 26.0), Arr::Start, START, |ui| {
        section(ui, &sh.title, &sh.subtitle, false, large);
        let on = now.among(&sh.items);
        shelf_row(ui, sh.items.len(), 14.0, None, |ui, i| {
            let item = &sh.items[i];
            let playing = on == Some(i) && now.playing;
            let did = if sh.layout == Layout::Video { video_card(ui, m().w(248.0), item, playing) } else { card(ui, m().w(CARD_W), CARD_W, item, playing, false) };
            if did.any() { hit(did, item) }
        });
    });
}
pub fn video_card(ui: &mut Ui, mods: M, item: &Item, playing: bool) -> Did {
    let t = ui.theme;
    let c = ui.click();
    ui.col(mods.tap(&c), Arr::Start, START, |ui| {
        ui.stack(m().fill_w().aspect(16.0 / 9.0), Al::C, |ui| {
            cover(ui, m().fill(), item.thumb.as_deref().unwrap_or(""), 248.0, 12.0);
            if playing { playing_bars(ui, m()) }
        });
        ui.gap_h(10.0);
        ui.text(m(), item.title.as_str(), t.t.title_medium.one().c(t.on_background));
        ui.text(m(), card_subtitle(&item.subtitle), t.t.body_medium.one().c(t.on_surface_variant));
    });
    Did::of(&c)
}
pub fn card(ui: &mut Ui, mods: M, width: f32, item: &Item, playing: bool, pinned: bool) -> Did {
    let t = ui.theme;
    let c = ui.click();
    ui.col(mods.tap(&c), Arr::Start, START, |ui| {
        let own: Option<([Color; 2], &'static Icon)> = match item.browse.as_deref() {
            Some("local:downloads") => Some(([rgb(0x1E3C72), rgb(0x2A5298)], &BC_DOWNLOAD)),
            Some("local:all") => Some(([rgb(0x134E5E), rgb(0x71B280)], &MD_LIBRARY_MUSIC)),
            Some("local:cache") => Some(([rgb(0x42275A), rgb(0x734B6D)], &MD_CACHED)),
            Some("local:webdav") => Some(([rgb(0x3A1C71), rgb(0xD76D77)], &MD_FOLDER)),
            Some("local:smb") => Some(([rgb(0x0F2027), rgb(0x2C5364)], &MD_STORAGE)),
            _ => None,
        };
        ui.stack(m().fill_w().aspect(1.0), Al::C, |ui| match own {
            Some((colors, icon)) => {
                art::mesh(ui, m().fill().clip(r(12.0)), &colors, 8000.0, 1400.0, true);
                ui.icon_sized(icon, 40.0, WHITE);
            }
            None => {
                cover(ui, m().fill(), &art(item.thumb.as_deref(), CARD_ART), width, 12.0);
                if playing { playing_bars(ui, m()) }
            }
        });
        ui.gap_h(10.0);
        ui.row(m().fill_w(), Arr::Start, MID, |ui| {
            if pinned { ui.icon_sized(&BC_PIN, 14.0, t.on_surface_variant); ui.gap_w(4.0) }
            ui.text(m().weight_loose(1.0), item.title.as_str(), t.t.title_medium.one().c(t.on_background));
        });
        ui.text(m(), card_subtitle(&item.subtitle), t.t.body_medium.one().c(t.on_surface_variant));
    });
    Did::of(&c)
}
/// The card that adds something, at a shelf's start.
pub fn new_card(ui: &mut Ui, mods: M, icon: &'static Icon, logo: bool, label: &str, sub: &str) -> bool {
    let t = ui.theme;
    let c = ui.click();
    ui.col(mods.tap(&c), Arr::Start, START, |ui| {
        ui.stack(m().fill_w().aspect(1.0).clip(r(12.0)).bg(t.surface_variant), Al::C, |ui| {
            if logo { ui.icon_sized(icon, 44.0, t.on_background) } else { ui.icon_sized(icon, 34.0, t.primary) }
        });
        ui.gap_h(10.0);
        ui.text(m(), label, t.t.title_medium.one().c(t.on_background));
        ui.text(m(), sub, t.t.body_medium.one().c(t.on_surface_variant));
    });
    c.clicked
}
pub fn compact_row(ui: &mut Ui, title: &str, sub: &str, thumb: Option<&str>, video: bool, playing: bool, more: bool) -> Did {
    let t = ui.theme;
    let c = ui.click();
    let mut did = Did::of(&c);
    let more = more && !ui.lifting(c.id, (0.0, 0.0));
    ui.row(m().fill_w().tap(&c).pad2(0.0, 4.0), Arr::Start, MID, |ui| {
        ui.stack(track_size(48.0, video), Al::C, |ui| {
            cover(ui, m().fill(), &art(thumb, ROW_ART), if video { 86.0 } else { 48.0 }, 7.0);
            if playing { playing_bars(ui, m()) }
        });
        ui.gap_w(12.0);
        ui.col(m().weight(1.0), Arr::Start, START, |ui| {
            ui.text(m(), title, t.t.title_medium.one().c(t.on_background));
            ui.text(m(), sub, t.t.body_medium.one().c(t.on_surface_variant));
        });
        if more { did = more_button(ui, m(), t.on_surface_variant, 20.0).or(did) }
    });
    did
}

// ---- Words YouTube sends in its own languages ----

/// A shelf's title in the app's language, for those YouTube names itself.
pub fn shelf_title(title: &str) -> String {
    let t = title.trim();
    let low = t.to_lowercase();
    let is = |all: &[&str]| all.contains(&low.as_str());
    let k = if is(&["recents", "recently played", "gần đây", "最近"]) { s::SHELF_RECENTS }
        else if is(&["playlists", "danh sách phát", "再生リスト"]) { s::PLAYLISTS }
        else if is(&["albums", "album", "アルバム"]) { s::ALBUMS }
        else if is(&["artists", "nghệ sĩ", "アーティスト"]) { s::ARTISTS }
        else if is(&["subscriptions", "đã đăng ký", "登録チャンネル"]) { s::SUBSCRIPTIONS }
        else if is(&["trending community playlists", "danh sách phát cộng đồng thịnh hành", "danh sách phát thịnh hành trong cộng đồng người dùng", "急上昇のコミュニティ再生リスト"]) { s::SHELF_TRENDING_COMMUNITY_PLAYLISTS }
        else if is(&["featured playlists for you", "danh sách phát đề xuất cho bạn", "danh sách phát nổi bật dành cho bạn", "おすすめの再生リスト"]) { s::SHELF_FEATURED_PLAYLISTS_FOR_YOU }
        else if is(&["quick picks", "lựa chọn nhanh", "chọn nhanh đài phát", "クイック ミックス"]) { s::SHELF_QUICK_PICKS }
        else if is(&["listen again", "nghe lại", "もう一度聴く"]) { s::SHELF_LISTEN_AGAIN }
        else if is(&["mixed for you", "dành riêng cho bạn", "ミックス"]) { s::SHELF_MIXED_FOR_YOU }
        else if is(&["forgotten favorites", "giai điệu quen thuộc", "よく聴いたお気に入りの曲"]) { s::SHELF_FORGOTTEN_FAVORITES }
        else if is(&["recommended music videos", "video âm nhạc đề xuất", "おすすめのミュージック ビデオ"]) { s::SHELF_RECOMMENDED_MUSIC_VIDEOS }
        else if is(&["from your library", "từ thư viện của bạn", "ライブラリから"]) { s::SHELF_FROM_YOUR_LIBRARY }
        else if is(&["charts", "bảng xếp hạng", "チャート"]) { s::SHELF_CHARTS }
        else if is(&["new releases", "bản phát hành mới", "最新リリース"]) { s::SHELF_NEW_RELEASES }
        else if is(&["top music videos", "video âm nhạc hàng đầu", "人気のミュージック ビデオ"]) { s::SHELF_TOP_MUSIC_VIDEOS }
        else if is(&["for you", "dành cho bạn", "あなたへのおすすめ"]) { s::SHELF_FOR_YOU }
        else if is(&["hits today", "today's hits", "bản hit hôm nay", "今日のヒット曲"]) { s::SHELF_HITS_TODAY }
        else if is(&["artists on the rise", "nghệ sĩ đang lên"]) { s::SHELF_ARTISTS_ON_THE_RISE }
        else if is(&["concerts", "buổi hòa nhạc", "コンサート"]) { s::SHELF_CONCERTS }
        else if low.starts_with("shorts") || is(&["ショート"]) { s::SHELF_SHORTS }
        else if is(&["trending", "thịnh hành", "急上昇"]) { s::SHELF_TRENDING }
        else {
            let like = ["Similar to", "Tương tự như"].into_iter().find(|p| low.starts_with(&p.to_lowercase()));
            return match like.and_then(|p| t.get(p.len()..)) { Some(rest) => trf(s::SHELF_SIMILAR_TO, &[&rest.trim()]), None => title.into() };
        };
    tr(k).into()
}
pub fn shelf_subtitle(sub: &str) -> String {
    let low = sub.trim().to_lowercase();
    tr(match low.as_str() {
        "top tunes right now" | "giai điệu hàng đầu hiện nay" | "注目の曲" => s::SHELF_TOP_TUNES_RIGHT_NOW,
        "from the community" | "từ cộng đồng" | "コミュニティより" => s::SHELF_FROM_THE_COMMUNITY,
        "youtube charts" | "bảng xếp hạng youtube" | "youtube チャート" => s::SHELF_YOUTUBE_CHARTS,
        _ => return sub.into(),
    }).into()
}
pub fn card_subtitle(sub: &str) -> String {
    if sub.trim().is_empty() { return sub.into() }
    sub.split(" • ").map(|part| {
        let low = part.trim().to_lowercase();
        let counted = |ends: &[&str], k| ends.iter().any(|e| low.ends_with(e)).then(|| {
            let n = part.trim().rsplit_once(' ').map_or("", |x| x.0).trim();
            if n.chars().any(|c| c.is_ascii_digit()) { trf(k, &[&n]) } else { part.to_string() }
        });
        match low.as_str() {
            "song" | "titre" | "bài hát" | "曲" => tr(s::SHELF_SONG_ITEM).into(),
            "single" | "đĩa đơn" | "シングル" => tr(s::SHELF_SINGLE).into(),
            "chart" | "bảng xếp hạng" | "チャート" => tr(s::SHELF_CHART).into(),
            "playlist" | "danh sách phát" | "再生リスト" => tr(s::PLAYLIST).into(),
            _ => counted(&[" views", " view", " lượt xem", "回視聴"], s::CARD_VIEWS_FORMAT)
                .or_else(|| counted(&[" plays", " play", " lượt phát", "回再生"], s::CARD_PLAYS_FORMAT))
                .or_else(|| counted(&[" songs", " song", " bài hát", "曲"], s::CARD_SONGS_FORMAT))
                .unwrap_or_else(|| part.into()),
        }
    }).collect::<Vec<_>>().join(" • ")
}

// ---- Placeholders ----

const TITLES: [f32; 5] = [0.68, 0.46, 0.58, 0.74, 0.52];
const SUBS: [f32; 5] = [0.34, 0.44, 0.27, 0.38, 0.31];
pub fn shimmer(ui: &mut Ui, mods: M, shape: Shape) {
    let base = ui.theme.surface_variant;
    let high = ui.theme.on_surface_variant.a(0.16).over(base);
    let sweep = ui.looped(1400.0, 60.0);
    ui.space(mods.clip(shape).draw(move |d| {
        let band = d.w * 0.5;
        let from = -band + sweep * (d.w + band * 2.0);
        let mut p = fill(WHITE);
        p.set_shader(gradient(Way::Linear((from, 0.0).into(), (from + band, 0.0).into()), &[(0.0, base), (0.5, high), (1.0, base)]));
        d.c.draw_rect(d.rect(), &p);
    }));
}
pub fn skeleton_line(ui: &mut Ui, part: f32, h: f32) { shimmer(ui, m().fill_wf(part).h(h), r(4.0)) }
pub fn section_skeleton(ui: &mut Ui, i: usize) {
    ui.col(m().fill_w().pad2(GUTTER, 10.0), Arr::Start, START, |ui| skeleton_line(ui, TITLES[i % 5] * 0.7, 18.0));
}
pub fn song_skeleton(ui: &mut Ui, i: usize, round: bool) {
    ui.row(m().fill_w().pad2(GUTTER, 8.0), Arr::Start, MID, |ui| {
        shimmer(ui, m().size(52.0), if round { CIRCLE } else { r(8.0) });
        ui.gap_w(14.0);
        ui.col(m().weight(1.0), Arr::Start, START, |ui| {
            skeleton_line(ui, TITLES[i % 5], 14.0);
            ui.gap_h(7.0);
            skeleton_line(ui, SUBS[i % 5], 11.0);
        });
    });
}
fn still_row(ui: &mut Ui, mods: M, gap: f32, f: impl FnOnce(&mut Ui)) {
    ui.row(mods.fill_w().clip_box().pad4(GUTTER, 0.0, 0.0, 0.0).wrap_w(START), Arr::Gap(gap), START, f);
}
pub fn compact_skeletons(ui: &mut Ui, room: f32) {
    still_row(ui, m(), 12.0, |ui| {
        ui.col(m().w(track_column(room)), Arr::Start, START, |ui| for i in 0..4 {
            ui.row(m().fill_w().pad2(0.0, 7.0), Arr::Start, MID, |ui| {
                shimmer(ui, m().size(48.0), r(7.0));
                ui.gap_w(12.0);
                ui.col(m().weight(1.0), Arr::Start, START, |ui| {
                    skeleton_line(ui, TITLES[i], 14.0);
                    ui.gap_h(6.0);
                    skeleton_line(ui, SUBS[i], 11.0);
                });
            });
        });
    });
}
pub fn recents_skeleton(ui: &mut Ui, room: f32) {
    ui.col(m().fill_w().pad4(0.0, 0.0, 0.0, 26.0), Arr::Start, START, |ui| { section_skeleton(ui, 0); compact_skeletons(ui, room) });
}
pub fn shelf_skeleton(ui: &mut Ui, i: usize, corner: f32) {
    ui.col(m().fill_w().pad4(0.0, 0.0, 0.0, 26.0), Arr::Start, START, |ui| {
        section_skeleton(ui, i);
        // As many as a wide window has room for.
        let n = ((ui.w / ui.dp - GUTTER) / (CARD_W + 14.0)).ceil().max(3.0) as usize;
        still_row(ui, m(), 14.0, |ui| for k in 0..n {
            ui.col(m().w(CARD_W), Arr::Start, START, |ui| {
                shimmer(ui, m().size(CARD_W), r(corner));
                ui.gap_h(12.0);
                skeleton_line(ui, TITLES[k % 5], 13.0);
                ui.gap_h(6.0);
                skeleton_line(ui, SUBS[k % 5], 11.0);
            });
        });
    });
}
pub fn feed_skeleton(ui: &mut Ui, l: &mut List) { l.items(ui, 3, |i| ("skeleton:shelf", i), |ui, i| shelf_skeleton(ui, i, 12.0)) }
pub fn songs_skeleton(ui: &mut Ui, l: &mut List, n: usize, round: bool, alpha: f32) {
    l.items(ui, n, |i| ("skeleton:song", i), |ui, i| { ui.stack(m().fill_w().alpha(alpha), Al::TL, |ui| song_skeleton(ui, i, round)); });
}
pub fn detail_skeleton(ui: &mut Ui, l: &mut List, artist: bool, room: f32) {
    l.item(ui, "skeleton:actions", |ui| {
        ui.row(m().alpha(0.4).fill_w().pad4(GUTTER + 8.0, 0.0, GUTTER + 8.0, if artist { 22.0 } else { 20.0 }), Arr::GapAt(10.0, 0.0), START, |ui| {
            shimmer(ui, m().size(50.0), CIRCLE);
            shimmer(ui, m().size2(130.0, 50.0), CIRCLE);
            if !artist { shimmer(ui, m().size(50.0), CIRCLE) }
        });
    });
    if !artist { return songs_skeleton(ui, l, 8, false, 0.4) }
    l.item(ui, "skeleton:top", |ui| { ui.col(m().fill_w().alpha(0.4), Arr::Start, START, |ui| { section_skeleton(ui, 0); compact_skeletons(ui, room) }); });
    l.item(ui, "skeleton:sections", |ui| { ui.stack(m().fill_w().alpha(0.4), Al::TL, |ui| shelf_skeleton(ui, 2, 10.0)); });
}

// ---- Messages, buttons, fields ----

/// A sentence in place of a page. True when its button was clicked.
pub fn message(ui: &mut Ui, text: &str, action: Option<&str>) -> bool {
    let t = ui.theme;
    let mut hit = false;
    ui.col(m().fill_w().pad2(GUTTER + 6.0, 48.0), Arr::Gap(16.0), MID, |ui| {
        ui.text(m(), text, t.t.body_large.center().c(t.on_surface_variant));
        if let Some(a) = action { hit = button(ui, m(), a, true) }
    });
    hit
}
/// Material's filled button.
pub fn button(ui: &mut Ui, mods: M, label: &str, on: bool) -> bool {
    let t = ui.theme;
    let c = ui.click_if(on);
    let (bg, fg) = if on { (t.primary, t.on_primary) } else { (t.on_surface.a(0.1), t.on_surface_variant.a(0.38)) };
    ui.stack(mods.min_w(58.0).min_h(40.0).clip(CIRCLE).bg(bg).tap(&c).pad2(24.0, 8.0), Al::C, |ui| { ui.text(m(), label, t.t.label_large.c(fg)); });
    c.clicked
}
/// Material's button of words only.
pub fn text_button(ui: &mut Ui, mods: M, label: &str, color: Color, on: bool) -> bool {
    let t = ui.theme;
    let c = ui.click_if(on);
    ui.stack(mods.min_w(58.0).min_h(40.0).clip(CIRCLE).tap(&c).pad2(12.0, 8.0), Al::C, |ui| { ui.text(m(), label, t.t.label_large.c(if on { color } else { t.on_surface.a(0.38) })); });
    c.clicked
}
/// A round button with an icon in it.
pub fn icon_button(ui: &mut Ui, mods: M, icon: &'static Icon, side: f32, size: f32, tint: Color, on: bool) -> Click {
    let c = ui.click_if(on);
    ui.stack(mods.size(side).clip(CIRCLE).tap(&c), Al::C, |ui| ui.icon_sized(icon, size, tint));
    c
}
pub fn field_look(t: &Theme, text: TS) -> FieldLook {
    FieldLook { text: text.c(t.on_background), hint: t.on_surface_variant, caret: t.primary, select: t.primary.a(0.4), password: false, multi: false }
}
pub fn pill_field(ui: &mut Ui, mods: M, edit: &Var<Edit>, hint: &str, password: bool, back: Option<Color>) -> FieldDid {
    let t = ui.theme;
    let mut did = None;
    ui.stack(mods.fill_w().h(40.0).bg_in(back.unwrap_or(t.surface_variant), r(11.0)).pad2(12.0, 0.0), Al::CL, |ui| {
        did = Some(ui.field(m().fill_w(), edit, hint, FieldLook { password, ..field_look(&t, t.t.body_medium.sz(15.0)) }));
    });
    did.unwrap()
}
/// What the search box did: its text changed, or it was sent.
pub struct Searched { pub changed: bool, pub sent: bool, pub focused: bool }
pub fn search_field(ui: &mut Ui, mods: M, id: u64, edit: &Var<Edit>, hint: &str, plain: bool) -> Searched {
    let t = ui.theme;
    let full = !edit.with(|e| e.text.trim().is_empty());
    let mut out = Searched { changed: false, sent: false, focused: false };
    let go = ui.click_if(full);
    let mods = if plain { mods.fill_w().fill_h() } else { mods.fill_w().h(46.0).bg_in(t.surface_variant, r(11.0)) };
    ui.row(mods.pad4(8.0, 0.0, 12.0, 0.0), Arr::Start, MID, |ui| {
        ui.icon(m().size(32.0).clip(CIRCLE).tap(&go).pad(6.0), &MD_SEARCH, t.on_surface_variant);
        ui.gap_w(4.0);
        let f = ui.field_on(id, m().weight(1.0), edit, hint, field_look(&t, t.t.body_large));
        (out.changed, out.sent, out.focused) = (f.changed, (f.enter || go.clicked) && full, f.focused);
        if !edit.with(|e| e.text.is_empty()) {
            let c = icon_button(ui, m(), &MD_CLOSE, 28.0, 18.0, t.on_surface_variant, true);
            if c.clicked { edit.with(|e| e.set("")); ui.focus = id; out.changed = true }
        }
    });
    if out.sent { ui.focus = 0 }
    out
}
/// A row of choices with a pill sliding under the chosen one.
pub fn segments(ui: &mut Ui, mods: M, room: f32, options: &[&str], on: usize, enabled: bool, off: &[usize]) -> Option<usize> {
    let t = ui.theme;
    let light = t.surface.luminance() > 0.5;
    let (track, pill, ink) = (rgb(0x767680).a(if light { 0.12 } else { 0.24 }), if light { WHITE } else { rgb(0x636366) }, if light { BLACK } else { WHITE });
    let style = t.t.label_medium.no_wrap();
    let inner = room - 8.0;
    let natural: Vec<f32> = options.iter().map(|o| ui.measure_text(o, style, INF).w / ui.dp + 36.0).collect();
    let need: f32 = natural.iter().sum();
    let n = options.len() as f32;
    let scrolls = need > inner;
    let widths: Vec<f32> = if scrolls { natural.clone() } else if natural.iter().cloned().fold(0.0, f32::max) * n <= inner { vec![inner / n; options.len()] } else { natural.iter().map(|w| w + (inner - need) / n).collect() };
    let start = |i: usize| 4.0 + widths[..i].iter().sum::<f32>();
    let motion = if ui.still { Spec::Snap } else { spring_px(0.8, 400.0) };
    let (at, wide) = (ui.anim(start(on.min(options.len() - 1)), motion), ui.anim(widths[on.min(options.len() - 1)], motion));
    let high = ui.measure_text("Ag", style, INF).h / ui.dp + 18.0;
    let mut hit = None;
    let state = ui.list_state();
    let full = if scrolls { need + 8.0 } else { room };
    if scrolls && ui.changed((on, options.len())) {
        let to = (start(on) + widths[on] / 2.0 - room / 2.0).clamp(0.0, full - room) * ui.dp;
        let now = ui.now;
        state.with(|s| if s.shown.is_empty() { s.jump(0, to) } else { s.go(0, to, SPRING, now) });
    }
    let past = state.with(|s| (s.offset, s.view));
    let (dp, fade) = (ui.dp, scrolls);
    let mods = mods.w(room).clip(Shape::SquirclePill).bg(track).when(fade, |m| m.draw_with(move |d, content| {
        d.c.save_layer(&Default::default());
        content();
        fade_edge(d, past.0 / (28.0 * dp), (full * dp - past.0 - d.w) / (28.0 * dp), 28.0);
        d.c.restore();
    }));
    let mut body = |ui: &mut Ui| {
        ui.stack(m().size2(full, high + 8.0), Al::TL, |ui| {
            ui.space(m().offset(at, 4.0).size2(wide.max(0.0), high).bg_in(pill, Shape::SquirclePill));
            for (i, o) in options.iter().enumerate() {
                let ok = !off.contains(&i);
                let c = ui.key(i, |ui| ui.click_if(enabled && ok));
                if c.clicked && i != on { hit = Some(i) }
                ui.stack(m().offset(start(i), 4.0).size2(widths[i], high).tap_plain(&c), Al::C, |ui| { ui.text(m(), *o, style.c(if ok { ink } else { ink.a(0.3) })); });
            }
        });
    };
    if scrolls { ui.list(mods, &state, row(), |ui, l| l.item(ui, 0, &mut body)) } else { ui.stack(mods, Al::TL, &mut body); }
    hit
}
/// The coloured card asking to sign in.
pub fn sign_in_banner(ui: &mut Ui, mods: M) -> bool {
    let t = ui.theme;
    let c = ui.click();
    let k = ui.anim(if c.pressed { 0.98 } else { 1.0 }, spring(1.0, 900.0));
    let step = ui.remember(|| (0usize, 0f64));
    let (mut n, mut since) = step.get();
    if art::moving() && !ui.still {
        if since == 0.0 { since = ui.now } else if ui.now - since >= 3.6 { (n, since) = (n + 1, ui.now) }
        ui.at_time(since + 3.6);
    } else { since = 0.0 }
    step.set((n, since));
    ui.stack(mods.fill_w().pad2(GUTTER, 8.0).scale(k).clip(r(22.0)).tap_plain(&c), Al::TL, |ui| {
        art::mesh(ui, m().match_parent(), &art::WELCOME[n % 6], 6000.0, art::MESH_CYCLE, true);
        ui.col(m().pad4(20.0, 20.0, 20.0, 18.0), Arr::Start, START, |ui| {
            ui.text(m(), tr(s::SIGN_IN_YOUTUBE_MUSIC), t.t.headline_medium.w(800).c(WHITE));
            ui.gap_h(16.0);
            ui.row(m().clip(CIRCLE).bg(WHITE).pad4(16.0, 10.0, 20.0, 10.0), Arr::Gap(8.0), MID, |ui| {
                ui.icon_sized(&IC_GOOGLE_G, 18.0, WHITE);
                ui.text(m(), tr(s::SIGN_IN_WITH_GOOGLE), t.t.title_medium.sz(15.0).w(700).c(BLACK));
            });
        });
    });
    c.clicked
}
pub fn page_title(ui: &mut Ui, title: &str) {
    let t = ui.theme;
    ui.text(m().pad4(GUTTER, 8.0, GUTTER, 14.0), title, t.t.display_large.c(t.on_background));
}
/// How often a setting is worth reading again: when any changed.
pub fn settings_changed(ui: &mut Ui) -> bool { ui.changed(cfg::changes()) }

/// The light along the edge of glass, brightest where it faces the corners. Only with Liquid Glass on.
pub fn rim(mods: M, shape: Shape) -> M {
    const LIGHT: &str = "uniform float2 size; uniform float radius;
half4 main(float2 at) {
    float2 h = size * 0.5, c = at - h;
    float r = min(radius * 1.5, min(h.x, h.y));
    float2 q = abs(c) - (h - float2(r));
    float2 g;
    if (q.x >= 0.0 || q.y >= 0.0) { g = sign(c) * normalize(max(q, 0.0)); } else { float x = step(q.y, q.x); g = sign(c) * float2(x, 1.0 - x); }
    return half4(half(abs(dot(g, float2(0.70710678)))));
}";
    thread_local!(static EFFECT: Option<sk::RuntimeEffect> = sk::RuntimeEffect::make_for_shader(LIGHT, None).ok());
    if !cfg::LIQUID_GLASS.on() { return mods }
    mods.over(move |d| EFFECT.with(|e| {
        let radius = match shape { Shape::Round(a, ..) => a * d.dp, _ => d.w.min(d.h) / 2.0 };
        let uniforms: Vec<u8> = [d.w, d.h, radius].iter().flat_map(|v| v.to_ne_bytes()).collect();
        let Some(shader) = e.as_ref().and_then(|e| e.make_shader(sk::Data::new_copy(&uniforms), &[], None)) else { return };
        let mut p = stroke(WHITE, (0.5 * d.dp).ceil() * 2.0 / d.dp, false);
        p.set_shader(shader);
        p.set_stroke_width((0.5 * d.dp).ceil() * 2.0);
        p.set_blend_mode(sk::BlendMode::Plus);
        p.set_mask_filter(sk::MaskFilter::blur(sk::BlurStyle::Normal, sigma(0.25 * d.dp), false));
        d.c.save();
        d.c.clip_path(&shape.path(d.rect(), d.dp), None, true);
        draw_shape(d.c, shape, d.rect(), d.dp, &p);
        d.c.restore();
    }))
}

/// A frosted card in the middle of the player, with one way out of it. True when it is to go.
pub fn popup(ui: &mut Ui, title: &str, about: &str, f: impl FnOnce(&mut Ui)) -> bool {
    const MENU: Color = rgb(0x1C1C1E);
    let id = ui.id();
    let (list, inside) = (ui.list_state(), hash((id, "inside")));
    let back = ui.click();
    let mut done = false;
    ui.stack(m().fill().bg(BLACK.a(0.4)).block().tap_plain(&back), Al::C, |ui| {
        let mods = m().w(320.0).clip(r(14.0));
        let mods = if cfg::REDUCE_BLUR.on() { mods.bg(MENU) } else { mods.frost(Frost::live(24.0, MENU.a(0.80)).over(0.4).shape(r(14.0))) };
        ui.col(mods.block(), Arr::Start, MID, |ui| {
            let t = ui.theme.t;
            ui.col(m().fill_w().pad2(16.0, 19.0), Arr::Start, MID, |ui| {
                ui.text(m(), title, t.body_large.sz(17.0).w(600).c(WHITE).center());
                ui.text(m().pad4(0.0, 4.0, 0.0, 0.0), about, t.body_medium.sz(13.0).lh(17.0).c(WHITE.a(0.7)).center());
            });
            let tall = ui.rect(inside).map_or(420.0, |b| (b.h() / ui.dp).min(420.0));
            ui.list(m().fill_w().h(tall), &list, col(), |ui, l| l.item(ui, 0, |ui| { ui.stack(m().fill_w().place(inside), Al::TL, f); }));
            ui.space(m().fill_w().h(0.5).bg(WHITE.a(0.14)));
            let c = ui.click();
            ui.stack(m().fill_w().h(44.0).bg(WHITE.a(if c.pressed { 0.09 } else { 0.0 })).tap_plain(&c), Al::C, |ui| {
                ui.text(m(), tr(s::DONE), t.body_large.sz(17.0).w(600).c(WHITE));
            });
            done = c.clicked;
        });
    });
    done || back.clicked
}
