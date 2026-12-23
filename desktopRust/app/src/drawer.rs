//! What comes up from the bottom of the player: where the words come from, and how far they are moved.
use crate::bars::Slid;
use crate::cfg;
use crate::chrome::{thin_slider, Thin};
use crate::icons::*;
use crate::lyrics::{offset, Heard, OFFSET, OFFSET_MOST};
use crate::parts::*;
use crate::state::*;
use crate::strings::*;
use bcore::lyrics::Source;
use kit::*;

const MENU: Color = rgb(0x1C1C1E);
const ROW: Shape = r(16.0);

#[derive(Clone, Copy, PartialEq)]
pub enum What {
    /// Where the words may come from, and the one just asked for.
    Sources(Option<Source>),
    Offset,
}
pub struct Drawer {
    what: What,
    /// How far it still is from its place, as a share of its height.
    away: Option<Anim>,
    drag: Anim,
    list: Var<ListState>,
}
impl Drawer {
    pub fn new(what: What) -> Drawer { Drawer { what, away: None, drag: Anim::new(0.0), list: Var::default() } }
}

pub fn drawer(st: &mut State, ui: &mut Ui) {
    let Some(mut d) = st.full.drawer.take() else { return };
    let id = ui.id();
    let (body, inside) = (hash((id, "body")), hash((id, "inside")));
    let high = ui.rect(body).map_or(0.0, |b| b.h());
    let away = match &mut d.away {
        Some(a) => ui.run(a),
        // Seen from the next frame on: the first is the slowest.
        None if ui.still => { d.away = Some(Anim::new(0.0)); 0.0 }
        None => {
            let mut a = Anim::new(1.0);
            a.to(0.0, tween_with(260.0, FAST_OUT_SLOW_IN), ui.now);
            d.away = Some(a);
            ui.animate();
            1.0
        }
    };
    let g = ui.drag_on(body);
    let mut shut = false;
    if g.on { let to = g.total.1.max(0.0); d.drag.to(to, spring_px(1.0, 400.0), ui.now) }
    if g.ended { if high > 0.0 && g.total.1 > high * 0.25 { shut = true } else { d.drag.to(0.0, spring_px(1.0, 400.0), ui.now) } }
    let down = ui.run(&mut d.drag);
    let dark = if high > 0.0 { (1.0 - down / high).clamp(0.0, 1.0) } else { 1.0 };
    let back = ui.click();
    ui.stack(m().fill().bg(BLACK.a(0.5 * dark)).block().tap_plain(&back), Al::BC, |ui| {
        let shape = Shape::Round(26.0, 26.0, 0.0, 0.0);
        let mods = m().max_w(640.0).fill_w().add(Mod::Slide((0.0, down), (0.0, away))).place(body).clip(shape);
        let mods = if cfg::REDUCE_BLUR.on() { mods.bg(MENU) } else { mods.frost(Frost::new(24.0, MENU.a(0.80), 0.0).shape(shape)) };
        ui.stack(mods.block().hit(body, hit::DRAG).pad4(16.0, 10.0, 16.0, 20.0), Al::TL, |ui| {
            let most = (560.0f32).min(ui.h / ui.dp) - 30.0;
            let tall = ui.rect(inside).map_or(most, |b| (b.h() / ui.dp).min(most));
            ui.list(m().fill_w().h(tall), &d.list, col(), |ui, l| l.item(ui, 0, |ui| {
                ui.col(m().fill_w().place(inside), Arr::Start, MID, |ui| {
                    ui.space(m().pad4(0.0, 0.0, 0.0, 12.0).size2(36.0, 4.0).bg_in(WHITE.a(0.25), CIRCLE));
                    let title = |ui: &mut Ui, text: Str, below: f32| {
                        let style = ui.theme.t.title_large.sz(19.0).w(700).c(WHITE);
                        ui.text(m().fill_w().pad4(4.0, 0.0, 0.0, below), tr(text), style);
                    };
                    match &mut d.what {
                        What::Sources(asked) => {
                            title(ui, s::CHOOSE_LYRICS_PROVIDER, 14.0);
                            shut |= sources(st, ui, asked);
                        }
                        What::Offset => {
                            title(ui, s::LYRICS_OFFSET, 0.0);
                            shift(ui);
                        }
                    }
                });
            }));
        });
    });
    if !shut && !back.clicked { st.full.drawer = Some(d) }
}

fn sources(st: &mut State, ui: &mut Ui, asked: &mut Option<Source>) -> bool {
    let current = st.words.current();
    if asked.is_some() && current == *asked { return true }
    let mut shut = false;
    ui.col(m().fill_w(), Arr::Gap(6.0), START, |ui| for (source, heard) in st.words.sources() {
        ui.key(source.name(), |ui| {
            let now = current == Some(source);
            let c = ui.click_if(!now && heard != Heard::NotFound);
            ui.row(m().fill_w().clip(ROW).bg(WHITE.a(if now { 0.10 } else { 0.05 })).tap_plain(&c).pad2(14.0, 12.0), Arr::Start, MID, |ui| {
                ui.stack(m().size(40.0).bg_in(WHITE.a(if now { 0.16 } else { 0.08 }), CIRCLE), Al::C, |ui| match heard {
                    Heard::Asking => spinner(ui, m().size(20.0), 2.0, WHITE.a(0.8)),
                    Heard::Found => ui.icon_sized(&MD_CHECK, 21.0, WHITE.a(if now { 1.0 } else { 0.75 })),
                    Heard::NotFound => ui.icon_sized(&MD_CLOSE, 20.0, WHITE.a(0.4)),
                    Heard::NotAsked => ui.icon_sized(&MD_SEARCH, 20.0, WHITE.a(0.7)),
                });
                ui.gap_w(13.0);
                let t = ui.theme.t;
                ui.col(m().weight(1.0), Arr::Start, START, |ui| {
                    ui.text(m(), source.label(), t.body_large.w(if now { 600 } else { 400 }).c(WHITE.a(if now { 1.0 } else { 0.85 })).one());
                    let said = match heard {
                        _ if now => s::LYRICS_PROVIDER_CURRENT,
                        Heard::Found => s::LYRICS_PROVIDER_FOUND,
                        Heard::NotFound => s::LYRICS_PROVIDER_NOT_FOUND,
                        Heard::Asking => s::LYRICS_PROVIDER_FETCHING,
                        Heard::NotAsked => s::LYRICS_PROVIDER_NOT_FETCHED,
                    };
                    ui.text(m(), tr(said), t.label_medium.c(WHITE.a(if now { 0.7 } else { 0.5 })).one());
                });
            });
            if c.clicked {
                *asked = Some(source);
                st.choose_words(source);
                shut |= heard == Heard::Found;
            }
        });
    });
    shut
}

fn shift(ui: &mut Ui) {
    const STEP: i64 = 100;
    let t = ui.theme.t;
    let now = offset();
    let set = |to: i64| cfg::set(OFFSET, &to.clamp(-OFFSET_MOST, OFFSET_MOST).to_string());
    ui.text(m().fill_w().pad4(4.0, 3.0, 0.0, 14.0), tr(s::LYRICS_OFFSET_DESCRIPTION), t.body_medium.c(WHITE.a(0.55)));
    ui.col(m().fill_w().clip(ROW).bg(WHITE.a(0.05)).pad2(12.0, 14.0), Arr::Start, MID, |ui| {
        ui.text(m(), format!("{:+.1} s", now as f64 / 1000.0), t.headline_medium.w(600).c(WHITE));
        ui.gap_h(8.0);
        ui.row(m().fill_w(), Arr::Gap(8.0), MID, |ui| {
            for (label, by) in [("\u{2212}", -STEP), ("+", STEP)] {
                let on = (now + by).abs() <= OFFSET_MOST || now.abs() < OFFSET_MOST;
                let c = ui.key(label, |ui| ui.click_if(on));
                let button = |ui: &mut Ui| {
                    ui.stack(m().size(48.0), Al::C, |ui| {
                        ui.stack(m().size(40.0).clip(CIRCLE).tap(&c), Al::C, |ui| { ui.text(m(), label, t.title_large.c(WHITE.a(if on { 0.85 } else { 0.25 }))); });
                    });
                };
                if by > 0 {
                    let part = (now + OFFSET_MOST) as f32 / (2 * OFFSET_MOST) as f32;
                    if let Slid::To(v) | Slid::Done(v) = thin_slider(ui, m().weight(1.0), part, Thin { idle: 6.0, active: 10.0, ..Thin::default() }) {
                        set(((v * (2 * OFFSET_MOST) as f32 - OFFSET_MOST as f32) / STEP as f32).round() as i64 * STEP);
                    }
                }
                button(ui);
                if c.clicked { set(now + by) }
            }
        });
    });
    let c = ui.click_if(now != 0);
    ui.stack(m().pad4(0.0, 12.0, 0.0, 0.0).clip(CIRCLE).tap(&c).pad2(18.0, 9.0), Al::C, |ui| {
        ui.text(m(), tr(s::LYRICS_OFFSET_RESET), t.label_large.c(WHITE.a(if now == 0 { 0.35 } else { 0.8 })));
    });
    if c.clicked { set(0) }
}
