//! The bars along the window's edges, and its own title bar.
use crate::cfg;
use crate::detail::is_folder;
use crate::home::room;
use crate::icons::*;
use crate::motion::*;
use crate::parts::*;
use crate::state::*;
use crate::strings::*;
use bcore::model::*;
use kit::*;

pub const TOP_BAR: f32 = 52.0;
pub const SEARCH_ROW: f32 = 56.0;
pub const PLAYER_BAR: f32 = 76.0;
const CAPTION: f32 = 32.0;
const CAPTION_BUTTON: f32 = 46.0;
const SIDE: f32 = 48.0;

/// How tall the strip with the window's own buttons is.
pub fn caption(ui: &Ui) -> f32 { if ui.win.fullscreen { 0.0 } else { CAPTION } }
impl State {
    /// How much of a page the bars hide at its top and bottom.
    pub fn edges(&self) -> (f32, f32) {
        let song = self.player.song().is_some();
        if self.wide { (TOP_BAR + 12.0, if song { PLAYER_BAR + 24.0 } else { 32.0 }) } else { (self.caption + TOP_BAR + 12.0, if song { 210.0 } else { 140.0 }) }
    }
}
fn surface(mods: M, color: Color) -> M {
    if cfg::REDUCE_BLUR.on() { mods.bg(color) } else { mods.frost(Frost::haze(28.0, color.a(0.5), 0.08)) }.block()
}
fn hairline(ui: &mut Ui, at: Al) {
    let ink = ui.theme.on_surface;
    ui.stack(m().at(at).fill_w(), Al::TL, |ui| crate::detail::divider(ui, 0.0, ink.a(0.12)));
}
/// Somewhere to take hold of the window by.
pub fn drag_area(ui: &mut Ui, mods: M) {
    let c = ui.click();
    let d = ui.drag_on(c.id);
    if d.started { ui.win.cmd(Cmd::Drag); ui.release() }
    if c.double { let on = ui.win.maximized; ui.win.cmd(Cmd::Maximize(!on)) }
    ui.space(mods.hit(c.id, hit::TAP | hit::DRAG));
}
fn bar_icon(ui: &mut Ui, side: f32, icon: &'static Icon, tint: Color) -> Click { icon_button(ui, m(), icon, side, 24.0, tint, true) }

pub fn top_bar(st: &mut State, ui: &mut Ui, color: Color) {
    let t = ui.theme;
    let deep = !st.pages.is_empty();
    let search = st.tab == SEARCH && !deep;
    let end_id = ui.id();
    let inset = if caption(ui) > 0.0 { CAPTION_BUTTON * 3.0 } else { 0.0 };
    ui.stack(surface(m().at(Al::TC).fill_w(), color), Al::TL, |ui| {
        ui.col(m().fill_w(), Arr::Start, START, |ui| {
            ui.stack(m().fill_w().h(TOP_BAR), Al::TL, |ui| {
                drag_area(ui, m().fill());
                let left = if deep { 56.0 } else { 18.0 + 22.0 * LOGO_ASPECT };
                ui.row(m().at(Al::CL).pad4(8.0, 0.0, 0.0, 0.0), Arr::Start, MID, |ui| {
                    if deep { if bar_icon(ui, SIDE, &MD_ARROW_BACK, t.on_surface).clicked { st.back() } }
                    else { ui.icon(m().pad4(10.0, 0.0, 0.0, 0.0).size2(22.0 * LOGO_ASPECT, 22.0), &IC_LOGO, t.on_surface) }
                });
                ui.row(m().at(Al::CR).place(end_id).pad4(0.0, 0.0, inset + 8.0, 0.0), Arr::Start, MID, |ui| actions(st, ui, SIDE));
                let right = ui.rect(end_id).map_or(inset + 8.0 + 48.0, |b| b.w() / ui.dp);
                tabs(st, ui, left, room(ui) - left - right);
            });
            if search { ui.stack(m().fill_w().h(SEARCH_ROW), Al::TC, |ui| {
                let field = ui.id();
                ui.stack(m().pad2(16.0, 0.0).max_w(720.0).fill_w().h(44.0).clip(r(12.0)).bg(t.on_surface.a(0.10)), Al::CL, |ui| {
                    find_field(st, ui, field);
                });
            }); }
        });
        hairline(ui, Al::BC);
    });
}
pub fn find_field(st: &mut State, ui: &mut Ui, id: u64) {
    if std::mem::take(&mut st.find.focus) { ui.focus = id }
    let did = search_field(ui, m(), id, &st.find.edit, tr(s::SEARCH_HINT), true);
    if did.changed { let q = st.find.edit.with(|e| e.text.clone()); st.type_query(&q) }
    if did.sent { st.search() }
}
pub const TABS: [(Str, &Icon); 5] = [(s::HOME, &BC_HOME), (s::EXPLORE, &BC_TAB_EXPLORE), (s::RADIO, &BC_TAB_RADIO), (s::LIBRARY, &BC_TAB_LIBRARY), (s::SEARCH, &BC_TAB_SEARCH)];
fn tabs(st: &mut State, ui: &mut Ui, left: f32, space: f32) {
    let t = ui.theme;
    let ink = t.on_surface;
    let all = TABS;
    let style = t.t.label_large.w(600).no_wrap();
    let dp = ui.dp;
    let words = all.map(|a| (ui.measure_text(tr(a.0), style, INF).w / dp).ceil());
    let full = words.iter().sum::<f32>() + 5.0 * (28.0 + 19.0 + 8.0) + 16.0;
    let labels = full <= space;
    let widths = words.map(|w| 47.0 + if labels { w + 8.0 } else { 0.0 });
    let total = widths.iter().sum::<f32>() + 16.0;
    let x = ((room(ui) - total) / 2.0).clamp(left, left.max(left + space - total));
    let start = |i: usize| widths[..i].iter().sum::<f32>() + 4.0 * i as f32;
    let slide = if ui.still { Spec::Snap } else { spring(0.82, 420.0) };
    let (a, b) = ui.key(labels, |ui| (ui.anim(start(st.tab), slide), ui.anim(start(st.tab) + widths[st.tab], slide)));
    ui.row(m().offset(x, (TOP_BAR - 36.0) / 2.0).size2(total, 36.0).draw(move |d| if b > a {
        d.c.draw_round_rect(sk::Rect::new(a * d.dp, 0.0, b * d.dp, d.h), 9.0 * d.dp, 9.0 * d.dp, &fill(ink.a(0.14)));
    }), Arr::Gap(4.0), MID, |ui| for (i, (name, icon)) in all.into_iter().enumerate() {
        ui.key(i, |ui| {
            let c = ui.click();
            let on = i == st.tab;
            let tint = ink.a(ui.anim(if on || c.hovered { 1.0 } else { 0.72 }, tween(150.0)));
            let wash = ui.anim(if c.hovered && !on { 0.07 } else { 0.0 }, tween(150.0));
            ui.row(m().size2(widths[i], 36.0).clip(r(9.0)).bg(ink.a(wash)).tap_plain(&c).pad2(14.0, 0.0), Arr::Start, MID, |ui| {
                ui.icon_sized(icon, 19.0, tint);
                if labels { ui.gap_w(8.0); ui.text(m(), tr(name), style.c(tint)); }
            });
            if c.clicked { if on && st.pages.is_empty() { if i != SEARCH { st.to_top() } } else { st.select_tab(i) } }
        });
    });
}
/// The buttons at the top's right end, each `side` wide.
pub fn actions(st: &mut State, ui: &mut Ui, side: f32) {
    let ink = ui.theme.on_surface;
    if matches!(st.pages.last().map(|p| &p.what), Some(What::Settings(_) | What::Spotify)) { return }
    let bare = st.pages.is_empty();
    if bare && st.tab == HOME && st.update.is_some() && bar_icon(ui, side, &MD_UPGRADE, ui.theme.primary).clicked { st.ask(crate::asks::Ask::Update) }
    if bare && cfg::CONNECT.on() {
        let there = st.phones.all.iter().any(|d| d.connected);
        if bar_icon(ui, side, &SF_PHONE, if there { ui.theme.primary } else { ink }).clicked { st.open(What::Settings(crate::settings::Set::Connect)); }
    }
    if bare && st.tab == LIBRARY && bar_icon(ui, side, &MD_HISTORY, ink).clicked {
        st.load_history();
        st.open(What::History);
    }
    if matches!(st.pages.last().map(|p| &p.what), Some(What::ShowAll(_))) {
        let c = bar_icon(ui, side, &MD_SORT, ink);
        if c.clicked { st.menu = Some(Menu::LibrarySort) }
    }
    let detail = st.detail().map(|d| (d.id.clone(), d.kind, d.release(), d.shelf.is_some(), d.songs().is_empty(), d.searching));
    let release = detail.as_ref().is_some_and(|d| d.2);
    if let Some((id, kind, _, shelf, empty, searching)) = detail {
        let folder = is_folder(&id);
        if folder || release {
            if !empty && bar_icon(ui, side, if searching { &MD_CLOSE } else { &BC_SEARCH }, ink).clicked { st.search_detail(!searching) }
            let c = bar_icon(ui, side, &MD_SORT, ink);
            if c.clicked { st.menu = Some(if folder { Menu::FolderSort } else { Menu::SongSort }) }
            if !folder && !empty {
                let c = bar_icon(ui, side, &MD_MORE_HORIZ, ink);
                if c.clicked {
                    if let Some(d) = st.detail() {
                        let item = BrowseItem { id, title: d.title.clone(), subtitle: d.subtitle.clone(), thumb: d.thumb.clone(), kind };
                        st.menu = Some(Menu::Browse { item, card: false });
                    }
                }
            }
        } else if kind == Kind::Artist && !shelf && id.starts_with("UC") && bar_icon(ui, side, &MD_IOS_SHARE, ink).clicked {
            st.share(ui, &format!("https://music.youtube.com/channel/{id}"));
        }
    }
    if !matches!(st.pages.last().map(|p| &p.what), Some(What::Downloads)) { crate::downloads::button(st, ui, side) }
    if !release {
        let c = ui.click();
        let t = ui.theme;
        let photo = st.account.as_ref().and_then(|a| a.thumb.clone());
        ui.stack(m().size(side).clip(CIRCLE).tap(&c), Al::C, |ui| match photo {
            Some(p) => { ui.image(thumb_edge(m().size(28.0).clip(CIRCLE), CIRCLE, &t), &p, 28.0, Fit::Crop); }
            None => { ui.stack(thumb_edge(m().size(28.0).clip(CIRCLE).bg(t.surface_variant), CIRCLE, &t), Al::C, |ui| ui.icon_sized(&MD_PERSON, 18.0, t.on_surface_variant)); }
        });
        if c.clicked { if st.signed_in() { st.open_accounts() } else { st.open_settings() } }
    }
}

// ---- What plays, along the bottom ----

pub fn player_bar(st: &mut State, ui: &mut Ui, color: Color) {
    ui.col(m().at(Al::BC).fill_w(), Arr::Start, MID, |ui| {
        ui.stack(m().max_w(FLOATING_W).fill_w(), Al::TL, |ui| { notice_host(ui, st.notice.as_ref(), None, false); });
        let last = ui.remember(|| None::<Song>);
        let song = st.player.song().cloned();
        if song.is_some() { last.set(song.clone()) }
        let slide = Tr::default().and_slide(0.0, 1.0, tween(260.0));
        ui.visible(song.is_some(), m().fill_w(), slide, slide, |ui| if let Some(song) = last.get() {
            ui.stack(surface(m().fill_w().h(PLAYER_BAR), color), Al::TL, |ui| {
                ui.row(m().fill().pad2(16.0, 0.0), Arr::Start, MID, |ui| {
                    now_playing(st, ui, &song);
                    ui.col(m().weight_loose(1.5).max_w(640.0).pad2(16.0, 0.0), Arr::Start, MID, |ui| {
                        transport(st, ui);
                        scrubber(st, ui);
                    });
                    extras(st, ui);
                });
                hairline(ui, Al::TC);
            });
        });
    });
}
fn now_playing(st: &mut State, ui: &mut Ui, song: &Song) {
    let t = ui.theme;
    let c = ui.click();
    ui.row(m().weight(1.0).fill_h().tap_plain(&c), Arr::Start, MID, |ui| {
        ui.stack(m().size(48.0).clip(r(7.0)).bg(t.surface_variant), Al::TL, |ui| { ui.image(m().fill(), &song.art(ROW_ART), 48.0, Fit::Crop); });
        ui.gap_w(12.0);
        ui.swap(Shown(song.clone()), m().weight_loose(1.0), Al::CL, |_, _| {
            (Tr::fade(tween_after(220.0, 60.0)).and_slide(0.0, 1.0 / 3.0, tween(280.0)), Tr::fade(tween(110.0)))
        }, |ui, s| { ui.col(m(), Arr::Start, START, |ui| {
            fading_title(ui, &s.0, t.t.title_medium.c(t.on_background));
            fading_line(ui, m(), &s.0.artist, t.t.body_medium.c(t.on_surface_variant));
        }); });
    });
    if c.clicked { st.open_player(None) }
}
/// A song told apart from others by which it is only.
#[derive(Clone)]
pub struct Shown(pub Song);
impl PartialEq for Shown { fn eq(&self, o: &Shown) -> bool { self.0.id == o.0.id } }
pub fn fading_title(ui: &mut Ui, s: &Song, style: TS) {
    let badge = ui.theme.on_surface_variant;
    ui.row(m(), Arr::Start, MID, |ui| {
        fading_line(ui, m().weight_loose(1.0), &s.title, style);
        if s.explicit { ui.gap_w(6.0); explicit_badge(ui, badge) }
    });
}
fn transport(st: &mut State, ui: &mut Ui) {
    let ink = ui.theme.on_background;
    let free = !st.player.locked;
    let skip = if free { ink } else { ink.a(0.3) };
    ui.row(m(), Arr::Gap(14.0), MID, |ui| {
        if skip_button(ui, m(), 36.0, 22.0, 1.0, None, skip, true, free).clicked { st.previous() }
        ui.stack(m().size(36.0), Al::C, |ui| {
            if st.player.loading { spinner(ui, m().size(20.0), 2.0, ink) }
            else if play_button(ui, m(), 36.0, 32.0, None, ink, st.player.playing, false).clicked { st.toggle_play() }
        });
        if skip_button(ui, m(), 36.0, 22.0, 1.0, None, skip, false, free).clicked { st.next() }
    });
}
fn scrubber(st: &mut State, ui: &mut Ui) {
    let held = ui.remember(|| None::<f32>);
    let (now, long) = (st.player.at(), st.player.length());
    let part = held.get().unwrap_or(if long > 0.0 { (now / long) as f32 } else { 0.0 });
    if st.player.moving() && long > 0.0 {
        // The line moves by whole pixels, the time by seconds: no need to draw more often than either changes.
        ui.at_time(ui.now + (long / 640.0 / ui.dp as f64).max(1.0 / 60.0).min(1.0 - now.fract() + 0.005));
    }
    ui.row(m(), Arr::Start, MID, |ui| {
        bar_time(ui, (part as f64 * long) as i64, TA::End);
        match slider(ui, m().weight(1.0).pad2(10.0, 0.0), part) {
            Slid::To(v) => held.set(Some(v)),
            Slid::Done(v) => { held.set(None); if long > 0.0 { st.seek(v as f64 * long) } }
            Slid::No => {}
        }
        bar_time(ui, long as i64, TA::Start);
    });
}
fn bar_time(ui: &mut Ui, seconds: i64, align: TA) {
    let t = ui.theme;
    ui.text(m().min_w(34.0), clock(seconds), t.t.label_small.align(align).clip(1).c(t.on_surface_variant));
}
pub fn clock(seconds: i64) -> String {
    let s = seconds.max(0);
    if s < 3600 { format!("{}:{:02}", s / 60, s % 60) } else { format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60) }
}
fn extras(st: &mut State, ui: &mut Ui) {
    let ink = ui.theme.on_surface;
    let small = |ui: &mut Ui, icon| icon_button(ui, m(), icon, 38.0, 20.0, ink, true).clicked;
    ui.row(m().weight(1.0), Arr::End, MID, |ui| {
        let wide = ui.w / ui.dp > 1120.0;
        ui.key("phone", |ui| crate::phones::chip(st, ui, wide));
        if st.player.far.is_some() { ui.gap_w(6.0) }
        ui.key("lyrics", |ui| if small(ui, &BC_LYRICS_QUOTE) { st.open_player(Some("LYRICS")) });
        ui.key("queue", |ui| if small(ui, &BC_QUEUE) { st.open_player(Some("QUEUE")) });
        ui.gap_w(4.0);
        ui.key("volume", |ui| if small(ui, if st.player.volume > 0.0 { &MD_VOLUME_UP } else { &MD_VOLUME_OFF }) { st.mute() });
        if let Slid::To(v) | Slid::Done(v) = slider(ui, m().w(116.0).pad4(4.0, 0.0, 0.0, 0.0), st.player.volume) { st.set_volume(v) }
    });
}
pub enum Slid { No, To(f32), Done(f32) }
/// A thin line with a handle that shows under the pointer.
#[track_caller]
pub fn slider(ui: &mut Ui, mods: M, value: f32) -> Slid {
    let id = ui.id();
    let d = ui.drag_on(id);
    let ink = ui.theme.on_surface;
    let handle = ui.anim_on(hash((id, "handle")), if d.on { 1.25 } else if d.hovered { 1.0 } else { 0.0 }, spring(0.7, 900.0));
    let at = |x: f32, ui: &Ui| ui.rect(id).map_or(0.0, |b| ((x - b.0) / b.w()).clamp(0.0, 1.0));
    ui.space(mods.h(20.0).place(id).hit(id, hit::GRAB).draw(move |d| {
        let (line, y) = (4.0 * d.dp, d.h / 2.0);
        let (from, to) = (line / 2.0, d.w - line / 2.0);
        let x = from + (to - from) * value.clamp(0.0, 1.0);
        d.line((from, y), (to, y), 4.0, true, ink.a(0.18));
        d.line((from, y), (x, y), 4.0, true, ink);
        if handle > 0.0 { d.circle(x, y, 6.0 * d.dp * handle, ink) }
    }));
    if d.ended { Slid::Done(at(d.at.0, ui)) } else if d.on { Slid::To(at(d.at.0, ui)) } else { Slid::No }
}

// ---- Short messages over the bar ----

/// True when its button was clicked.
pub fn notice_host(ui: &mut Ui, notice: Option<&Notice>, action: Option<&str>, glass: bool) -> bool {
    let t = ui.theme;
    let mut hit = false;
    let shown = notice.map(|n| (n.id, n.text.clone()));
    let spring = spring(1.0, 400.0);
    ui.swap(shown, m().fill_w(), Al::BL, |_, _| (Tr::fade(spring).and_slide(0.0, 0.5, spring), Tr::fade(spring).and_slide(0.0, 0.5, spring)), |ui, n| if let Some((_, text)) = n {
        let shape = r(if glass { 16.0 } else { 5.0 });
        let mods = m().fill_w().pad4(16.0, 0.0, 16.0, 8.0);
        let mods = if glass { mods.clip(shape).frost(Frost::live(24.0, rgb(0x1C1C1E).a(if cfg::DISABLE_BLEND.on() { 0.70 } else { 0.45 })).shape(shape)).border(0.5, WHITE.a(0.10), shape) } else { mods.lift(6.0, shape).clip(shape).bg(rgb(0x282828)) };
        ui.row(mods.pad2(20.0, 0.0), Arr::Start, MID, |ui| {
            ui.text(m().weight(1.0).pad2(0.0, 16.0), text.as_str(), t.t.body_large.c(WHITE.a(if glass { 0.75 } else { 1.0 })));
            if let Some(a) = action { hit |= text_button(ui, m(), a, WHITE, true) }
        });
    });
    hit
}

// ---- The window's own buttons ----

pub fn window_caption(ui: &mut Ui, ink: Color, buttons_only: bool) {
    let h = caption(ui);
    if h == 0.0 { return }
    if buttons_only {
        ui.row(m().at(Al::TR).h(TOP_BAR), Arr::Start, MID, |ui| window_buttons(ui, ink));
        return;
    }
    ui.stack(m().at(Al::TC).fill_w().h(h), Al::TL, |ui| {
        drag_area(ui, m().fill());
        ui.row(m().at(Al::CR).fill_h(), Arr::Start, MID, |ui| window_buttons(ui, ink));
    });
}
fn window_buttons(ui: &mut Ui, ink: Color) {
    let max = ui.win.maximized;
    if caption_button(ui, ink, false, |d, c| {
        let (x, y, r) = (d.w / 2.0, d.h / 2.0, 5.0 * d.dp);
        d.line((x - r, y), (x + r, y), 1.0, false, c)
    }) { ui.win.cmd(Cmd::Minimize) }
    if caption_button(ui, ink, false, move |d, c| {
        let (x, y, side) = (d.w / 2.0 - 5.0 * d.dp, d.h / 2.0 - 5.0 * d.dp, 10.0 * d.dp);
        if max {
            let s = 2.0 * d.dp;
            d.c.draw_rect(sk::Rect::from_xywh(x, y + s, side - s, side - s), &stroke(c, d.dp, false));
            d.line((x + s, y), (x + side, y), 1.0, false, c);
            d.line((x + side, y), (x + side, y + side - s), 1.0, false, c);
        } else { d.c.draw_rect(sk::Rect::from_xywh(x, y, side, side), &stroke(c, d.dp, false)); }
    }) { ui.win.cmd(Cmd::Maximize(!max)) }
    if caption_button(ui, ink, true, |d, c| {
        let (x, y, r) = (d.w / 2.0, d.h / 2.0, 5.0 * d.dp);
        d.line((x - r, y - r), (x + r, y + r), 1.0, true, c);
        d.line((x + r, y - r), (x - r, y + r), 1.0, true, c);
    }) { ui.win.cmd(Cmd::Close) }
}
#[track_caller]
fn caption_button(ui: &mut Ui, ink: Color, close: bool, glyph: impl Fn(&D, Color) + 'static) -> bool {
    let c = ui.click();
    let back = match (c.hovered, close) { (false, _) => CLEAR, (_, true) => rgb(0xC42B1C), _ => ink.a(0.1) };
    let ink = if c.hovered && close { WHITE } else { ink };
    ui.space(m().w(CAPTION_BUTTON).fill_h().tap_plain(&c).bg(back).draw(move |d| glyph(d, ink)));
    c.clicked
}
