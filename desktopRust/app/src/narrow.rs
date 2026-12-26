//! What a window too narrow for the long bars has instead, as on the phone: floating controls at the top,
//! and at the bottom what plays over the tabs.
use crate::bars::*;
use crate::cfg;
use crate::detail::is_folder;
use crate::icons::*;
use crate::motion::*;
use crate::parts::*;
use crate::state::*;
use crate::strings::*;
use bcore::model::*;
use kit::*;
use std::rc::Rc;

const CONTROL: f32 = 44.0;
const GAP: f32 = 10.0;
pub const PILL: Shape = Shape::Pct(50.0);
const IN_CUBIC: Ease = Ease::Cubic(0.32, 0.0, 0.67, 0.0);
/// How far the bars stand off the window's foot.
const FOOT: f32 = 15.0;

/// Glass over the page, `thick` or thin.
fn glass(ui: &Ui, mods: M, shape: Shape, thick: bool) -> M {
    let t = ui.theme;
    let veil = match (thick, t.surface.luminance() > 0.5) { (true, true) => 0.73, (true, _) => 0.80, (_, true) => 0.60, _ => 0.65 };
    let mods = mods.clip(shape);
    if cfg::REDUCE_BLUR.on() { mods.bg(t.surface) } else { mods.frost(Frost::haze(24.0, t.surface.a(veil), 0.15).shape(shape)) }.border(0.5, WHITE.a(0.10), shape)
}
/// The page's colour growing towards an edge.
fn shade(color: Color, down: bool) -> Brush {
    let stops: Vec<(f32, Color)> = (0..16).map(|i| i as f32 / 15.0).map(|t| (t, color.a(IN_CUBIC.at(if down { t } else { 1.0 - t })))).collect();
    vertical_at(&stops)
}

pub fn bars(st: &mut State, ui: &mut Ui, color: Color) {
    top_edge(st, ui, color);
    top(st, ui);
    bottom(st, ui, color);
}

// ---- At the top ----

fn top_edge(st: &State, ui: &mut Ui, color: Color) {
    let artist = st.detail().filter(|d| d.kind == Kind::Artist && !is_folder(&d.id)).and_then(|_| st.pages.last());
    let header = match artist { Some(p) => Some(&p.list), None if st.pages.is_empty() && st.tab == HOME => Some(&st.lists[HOME]), _ => None };
    let (start, ramp) = if artist.is_some() { (0.55, 0.3) } else { (0.0, 1.0) };
    let there = header.map_or(1.0, |l| l.with(|l| {
        if l.first > 0 { return 1.0 }
        l.shown.iter().find(|i| i.0 == 0).map_or(0.0, |i| ((l.offset - i.2 * start) / (i.2 * ramp)).clamp(0.0, 1.0))
    }));
    if there > 0.0 { ui.space(m().at(Al::TC).fill_w().h(FOOT + 180.0).alpha(there).bg(shade(color, false))) }
}
fn top(st: &mut State, ui: &mut Ui) {
    let deep = !st.pages.is_empty();
    let search = st.tab == SEARCH && !deep;
    let ink = ui.theme.on_surface;
    ui.stack(m().at(Al::TC).fill_w().h(st.caption + TOP_BAR).pad4(0.0, st.caption, 0.0, 0.0), Al::TL, |ui| {
        if deep {
            let c = ui.click();
            let mods = glass(ui, m().at(Al::CL).offset(14.0, 0.0).size(48.0), CIRCLE, true);
            ui.stack(mods.block().tap(&c), Al::C, |ui| ui.icon_sized(&SF_ARROW_BACK, 24.0, ink));
            if c.clicked { st.back() }
        }
        let mods = if search { m().at(Al::CR).fill_w().pad2(16.0, 0.0) } else { m().at(Al::CR).pad4(0.0, 0.0, 16.0, 0.0) };
        ui.row(mods, Arr::Start, MID, |ui| {
            if search {
                let field = ui.id();
                let back = ui.theme.surface_variant;
                ui.stack(m().weight(1.0).h(CONTROL).clip(Shape::SquirclePill).bg(back).block(), Al::CL, |ui| find_field(st, ui, field));
                ui.gap_w(8.0);
            }
            // As wide as its buttons want to be, whatever width the pill has on its way there.
            let whole = ui.remember(|| 0f32);
            let told = whole.clone();
            let line: Measure = Rc::new(move |ui, kids, con| {
                let (side, gap) = (ui.px(CONTROL), ui.px(GAP));
                let (mut w, mut h) = (0f32, 0f32);
                let sizes: Vec<(f32, f32)> = kids.iter().map(|&k| ui.measure(k, Con::max(INF, con.maxh))).collect();
                let all: f32 = sizes.iter().enumerate().map(|(i, s)| s.0 + if i > 0 { (gap * (s.0 / side).clamp(0.0, 1.0)).round() } else { 0.0 }).sum();
                let edge = (ui.px(1.5) * ((all - side) / side).clamp(0.0, 1.0)).round();
                w += edge;
                for (i, (&k, s)) in kids.iter().zip(&sizes).enumerate() {
                    if i > 0 { w += (gap * (s.0 / side).clamp(0.0, 1.0)).round() }
                    ui.nodes[k].x = w;
                    w += s.0;
                    h = h.max(s.1);
                }
                if told.get() != w + edge { told.set(w + edge); ui.again = true }
                (w + edge, h)
            });
            let wide = ui.anim(whole.get(), spring_px(1.0, 400.0));
            let mods = m().h(CONTROL).when(wide > 0.0 && !ui.still, |m| m.w_px(wide));
            ui.stack(glass(ui, mods, PILL, true).block(), Al::CL, |ui| { ui.custom(m().req_h(CONTROL), line, |ui| actions(st, ui, CONTROL)); });
        });
    });
}

// ---- At the bottom ----

fn bottom(st: &mut State, ui: &mut Ui, color: Color) {
    let song = st.player.song().cloned();
    let tall = ui.anim(FOOT + if song.is_some() { 254.0 } else { 180.0 }, tween(220.0));
    ui.space(m().at(Al::BC).fill_w().h(tall).bg(shade(color, true)));
    let id = ui.id();
    // Between and beside the bars nothing of the page is hit by mistake.
    if let Some(b) = ui.rect(id) { ui.space(m().at(Al::BC).fill_w().h(b.h() / ui.dp + 8.0).block()) }
    ui.col(m().at(Al::BC).max_w(FLOATING_W).fill_w().place(id), Arr::Start, MID, |ui| {
        notice_host(ui, st.notice.as_ref(), None, false);
        if let Some(s) = song { mini(st, ui, &s); ui.gap_h(8.0) }
        tabs(st, ui);
    });
}
/// How far what is pulled at follows.
fn lift(pulled: f32, ease: f32) -> f32 { if pulled <= 0.0 { 0.0 } else { ease * ((1.0 + pulled / ease).sqrt() - 1.0) } }

fn mini(st: &mut State, ui: &mut Ui, song: &Song) {
    let t = ui.theme;
    let id = ui.id();
    let d = ui.drag_on(id);
    let c = ui.click_on(id, true);
    let way = ui.remember(|| None::<bool>);
    if d.started { way.set(Some(d.total.1 < 0.0 && d.total.0.abs() < -d.total.1 * 1.5)) }
    let mut pulled = 0.0;
    match way.get() {
        Some(true) if (d.on || d.ended) && !ui.still => {
            st.lift_sheet(ui);
            crate::now::pull_sheet(st, ui, &d);
            if d.on { pulled = -d.total.1 }
        }
        Some(false) if d.ended => {
            let far = 72.0 * ui.dp;
            if st.player.locked { if d.total.0.abs() >= far { st.blocked(); } }
            else if d.total.0 <= -far { st.next() } else if d.total.0 >= far { st.previous() }
        }
        _ => {}
    }
    if d.ended { way.set(None) }
    let up = ui.remember(|| Anim::new(0.0));
    let mut a = up.get();
    if pulled > 0.0 { a.snap(lift(pulled, 72.0 * ui.dp)) } else { a.to(0.0, spring_px(0.65, 400.0), ui.now) }
    let off = ui.run(&mut a);
    up.set(a);
    let mods = glass(ui, m().fill_w(), PILL, false);
    ui.stack(m().fill_w().pad2(16.0, 0.0).layer(Layer::shift(0.0, -off)), Al::TL, |ui| { ui.row(mods.block().hit(id, hit::DRAG).tap(&c).pad2(12.0, 8.0), Arr::Start, MID, |ui| {
        let shape = r(8.0);
        let art = ui.id();
        st.full.mini = ui.rect(art).map(|b| Bounds(b.0, b.1 + off, b.2, b.3 + off));
        let away = st.full.docked();
        ui.stack(thumb_edge(m().size(40.0).place(art).alpha(if away { 0.0 } else { 1.0 }).clip(shape).bg(t.surface_variant), shape, &t), Al::TL, |ui| { ui.image(m().fill(), &song.art(ROW_ART), 40.0, Fit::Crop); });
        ui.gap_w(10.0);
        ui.col(m().weight(1.0), Arr::Start, START, |ui| {
            fading_title(ui, song, t.t.title_medium.c(t.on_background));
            match st.far_name() {
                Some(n) => fading_line(ui, m(), &trf(s::CONNECT_PLAYING_ON, &[&n]), t.t.body_medium.c(t.primary)),
                None => fading_line(ui, m(), &song.artist, t.t.body_medium.c(t.on_surface_variant)),
            }
        });
        ui.stack(m().size(40.0), Al::C, |ui| {
            if st.player.loading { spinner(ui, m().size(22.0), 2.0, t.on_background) }
            else if play_button(ui, m(), 40.0, 32.0, None, t.on_background, st.player.playing, false).clicked { st.toggle_play() }
        });
        ui.gap_w(8.0);
        let free = !st.player.locked;
        if skip_button(ui, m(), 40.0, 25.0, 0.85, None, t.on_background.a(if free { 1.0 } else { 0.3 }), false, free).clicked { st.next() }
    }); });
    if c.clicked { st.open_player(None) }
}

fn tabs(st: &mut State, ui: &mut Ui) {
    let t = ui.theme;
    let id = ui.id();
    let d = ui.drag_on(id);
    let bounce = if ui.still { Spec::Snap } else { spring(0.72, 320.0) };
    let gap = ui.px(6.0);
    let n = TABS.len();
    let wide = ui.rect(id).map_or(0.0, |b| b.w());
    let step = (wide + gap) / n as f32;
    let from = ui.remember(|| 0usize);
    if d.started { from.set(st.tab) }
    let under = if step > 0.0 { (from.get() as f32 + d.total.0 / step).clamp(0.0, n as f32 - 1.0) } else { 0.0 };
    if d.ended && step > 0.0 { let to = under.round() as usize; if to != st.tab { st.select_tab(to) } }
    let goal = if d.on { under } else { st.tab as f32 };
    let at = ui.anim(goal, bounce);
    let lag = (goal - at).abs().min(1.0);
    let ink = t.primary.a(0.14);
    let mods = glass(ui, m().fill_w(), PILL, true);
    ui.stack(m().fill_w().pad4(19.0, 0.0, 19.0, FOOT + 6.0), Al::TL, |ui| { ui.stack(mods.block().pad(4.0), Al::TL, |ui| {
        if wide > 0.0 {
            let layer = Layer { tx: at * step, sx: 1.0 + lag * 0.16, sy: 1.0 - lag * 0.08, ..Layer::default() };
            ui.stack(m().match_parent(), Al::TL, |ui| ui.space(m().w_px(step - gap).fill_h().layer(layer).clip(PILL).bg(ink)));
        }
        ui.row(m().fill_w().place(id).hit(id, hit::DRAG), Arr::Gap(6.0), MID, |ui| for (i, (name, icon)) in TABS.into_iter().enumerate() {
            ui.key(i, |ui| {
                let c = ui.click();
                let on = i == st.tab;
                let scale = ui.anim(if on { 1.08 } else { 1.0 }, bounce);
                let tint = ui.anim_color(if on { t.primary } else { t.on_surface_variant }, tween(200.0));
                ui.col(m().weight(1.0).tap_plain(&c).pad2(0.0, 6.5), Arr::Start, MID, |ui| {
                    ui.icon(m().size(28.0).scale(scale), icon, tint);
                    ui.gap_h(1.0);
                    ui.text(m(), tr(name), t.t.label_small.sz(10.0).ls(0.5).c(tint).one());
                });
                if c.clicked { if on && st.pages.is_empty() { if i != SEARCH { st.to_top() } } else { st.select_tab(i) } }
            });
        });
    }); });
}
