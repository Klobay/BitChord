//! What comes up from the bottom of the player: where the words come from, and how far they are moved.
use crate::bars::Slid;
use crate::cfg;
use crate::chrome::{thin_slider, Thin};
use crate::icons::*;
use crate::lyrics::{offset, Heard, OFFSET, OFFSET_MOST};
use crate::parts::*;
use crate::state::*;
use crate::strings::*;
use audio::sink::Kind;
use bcore::lyrics::Source;
use kit::*;

const MENU: Color = rgb(0x1C1C1E);
const ROW: Shape = r(16.0);

#[derive(Clone, Copy, PartialEq)]
pub enum What {
    /// Where the words may come from, and the one just asked for.
    Sources(Option<Source>),
    Offset,
    /// What the sound goes to.
    Outputs,
    /// Who else is listening.
    Members,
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
        let mods = if cfg::REDUCE_BLUR.on() { mods.bg(MENU) } else { mods.frost(Frost::live(24.0, MENU.a(0.80)).over(0.5 * dark).shape(shape)) };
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
                        What::Members => {
                            title(ui, s::LISTEN_TOGETHER, 14.0);
                            if crate::party::drawer(st, ui) { shut = true; st.open_party() }
                        }
                        What::Outputs => {
                            title(ui, s::AUDIO_OUTPUT, 14.0);
                            outputs(st, ui);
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
            let said = match heard {
                _ if now => s::LYRICS_PROVIDER_CURRENT,
                Heard::Found => s::LYRICS_PROVIDER_FOUND,
                Heard::NotFound => s::LYRICS_PROVIDER_NOT_FOUND,
                Heard::Asking => s::LYRICS_PROVIDER_FETCHING,
                Heard::NotAsked => s::LYRICS_PROVIDER_NOT_FETCHED,
            };
            let mark = |ui: &mut Ui| match heard {
                Heard::Asking => spinner(ui, m().size(20.0), 2.0, WHITE.a(0.8)),
                Heard::Found => ui.icon_sized(&MD_CHECK, 21.0, WHITE.a(if now { 1.0 } else { 0.75 })),
                Heard::NotFound => ui.icon_sized(&MD_CLOSE, 20.0, WHITE.a(0.4)),
                Heard::NotAsked => ui.icon_sized(&MD_SEARCH, 20.0, WHITE.a(0.7)),
            };
            row(ui, &c, now, mark, source.label(), Some((tr(said), if now { 0.7 } else { 0.5 })), 0.0, None);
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

/// A line to choose: a mark in a circle, a name and what is said of it.
#[allow(clippy::too_many_arguments)]
fn row(ui: &mut Ui, c: &Click, now: bool, mark: impl FnOnce(&mut Ui), name: &str, said: Option<(&str, f32)>, between: f32, end: Option<(&'static Icon, Color)>) {
    ui.row(m().fill_w().clip(ROW).bg(WHITE.a(if now { 0.10 } else { 0.05 })).tap_plain(c).pad2(14.0, 12.0), Arr::Start, MID, |ui| {
        ui.stack(m().size(40.0).bg_in(WHITE.a(if now { 0.16 } else { 0.08 }), CIRCLE), Al::C, mark);
        ui.gap_w(13.0);
        let t = ui.theme.t;
        ui.col(m().weight(1.0), Arr::Start, START, |ui| {
            ui.text(m(), name, t.body_large.w(if now { 600 } else { 400 }).c(WHITE.a(if now { 1.0 } else { 0.85 })).one());
            if let Some((said, seen)) = said {
                ui.gap_h(between);
                ui.text(m(), said, t.label_medium.c(WHITE.a(seen)).one());
            }
        });
        if let Some((icon, tint)) = end { ui.icon_sized(icon, 20.0, tint) }
    });
}

// ---- What it is heard on ----

pub fn label(ui: &mut Ui, text: Str) { let style = ui.theme.t.label_large.c(WHITE.a(0.55)); ui.text(m().fill_w().pad4(4.0, 0.0, 0.0, 8.0), tr(text), style); }
fn phones(st: &mut State, ui: &mut Ui) {
    crate::phones::outputs(st, ui, |ui, c, now, icon, name, said| {
        row(ui, c, now, |ui| ui.icon_sized(icon, 21.0, WHITE.a(if now { 1.0 } else { 0.7 })), name, Some((said, 0.55)), 2.0, now.then_some((&MD_CHECK, WHITE)));
    });
}
fn outputs(st: &mut State, ui: &mut Ui) {
    let chosen = crate::now::output_device(st).map(|d| d.id.clone());
    let devices: Vec<(String, String, Kind)> = st.full.devices.iter().map(|d| (d.id.clone(), d.name.clone(), d.kind)).collect();
    let usual = (String::new(), tr(s::D_SYSTEM_DEFAULT).to_string(), Kind::Speaker);
    let far = st.player.far.is_some();
    let mut home = false;
    // What can be chosen without looking for it comes first.
    let known = !st.phones.all.is_empty();
    if known { phones(st, ui); if cfg::CONNECT.on() { ui.gap_h(18.0) } }
    if cfg::CONNECT.on() { label(ui, s::D_THIS_COMPUTER) }
    ui.col(m().fill_w(), Arr::Gap(6.0), START, |ui| for (id, name, kind) in std::iter::once(usual).chain(devices) {
        ui.key(&id, |ui| {
            let now = !far && chosen.as_deref().unwrap_or("") == id;
            let c = ui.click_if(!now);
            let icon = match kind {
                Kind::Speaker => &MD_SPEAKER,
                Kind::Headphones => &MD_HEADPHONES,
                Kind::Bluetooth => &MD_BLUETOOTH,
                Kind::Usb => &MD_USB,
                Kind::Display => &MD_TV,
            };
            let tint = WHITE.a(if now { 1.0 } else { 0.7 });
            let said = now.then(|| (tr(s::AUDIO_OUTPUT_PLAYING), 0.55));
            row(ui, &c, now, |ui| ui.icon_sized(icon, 21.0, tint), &name, said, 2.0, now.then_some((&MD_CHECK, WHITE)));
            if c.clicked { cfg::set("audio_device", &id); home = far }
        });
    });
    if home { st.play_here() }
    if !known { ui.gap_h(18.0); phones(st, ui) }
    ui.gap_h(10.0);
    ui.row(m().fill_w().clip(ROW).bg(WHITE.a(0.05)).pad(16.0), Arr::Start, MID, |ui| {
        let v = st.player.volume;
        ui.icon_sized(if v > 0.0 { &MD_VOLUME_UP } else { &MD_VOLUME_OFF }, 20.0, WHITE.a(0.6));
        ui.gap_w(12.0);
        if let Slid::To(v) | Slid::Done(v) = thin_slider(ui, m().weight(1.0), v, Thin { idle: 6.0, active: 10.0, ..Thin::default() }) { st.set_volume(v) }
    });
    if st.player.far.is_some() { return }
    ui.gap_h(6.0);
    let way = st.player.sound.way.clone();
    let said = way.map_or(String::new(), |w| {
        let depth = if w.float { "32-bit float".to_string() } else { format!("{}-bit PCM", w.bits) };
        format!("{depth} \u{b7} {} kHz", format!("{:.1}", w.rate as f32 / 1000.0).trim_end_matches(".0"))
    });
    let c = ui.click();
    row(ui, &c, false, |ui| ui.icon_sized(&MD_GRAPHIC_EQ, 20.0, WHITE.a(0.7)), tr(s::AUDIO_PIPELINE), Some((&said, 0.55)), 2.0, Some((&MD_KEYBOARD_ARROW_RIGHT, WHITE.a(0.35))));
    if c.clicked { st.full.path = true }
}

/// Everything the sound goes through on its way out.
pub fn sound_path(st: &mut State, ui: &mut Ui) {
    if !st.full.path { return }
    let now = st.player.sound.clone();
    let source = now.format.clone().unwrap_or_default();
    let named = now.source.as_deref().map(source_name);
    let hz = |r: u32| { let k = format!("{}", r as f64 / 1000.0); format!("{}{} kHz", k, if k.contains('.') { "" } else { ".0" }) };
    let channels = |n: u32| match n { 1 => tr(s::MONO).to_string(), 2 => tr(s::STEREO).to_string(), n => format!("{n} ch") };
    let switch = |on: bool| tr(if on { s::D_ON } else { s::OFF }).to_string();
    let way = now.way.clone();
    let done = popup(ui, tr(s::AUDIO_PIPELINE), tr(s::AUDIO_PIPELINE_SUBTITLE), |ui| { ui.col(m().fill_w(), Arr::Start, START, |ui| {
        let stages: [(&'static Icon, Str, Vec<(Str, Option<String>)>); 5] = [
            (&SF_GRAPHIC_EQ, s::PIPELINE_SOURCE, vec![
                (s::PIPELINE_FORMAT, source.name()), (s::PIPELINE_BITRATE, source.kbps.map(|k| format!("{k} kbps"))), (s::PIPELINE_SAMPLE_RATE, source.rate.map(hz)),
                (s::PIPELINE_BIT_DEPTH, source.bits.map(|b| format!("{b}-bit"))), (s::PIPELINE_CHANNELS, source.channels.map(channels)), (s::SOURCE, named),
            ]),
            (&SF_EXTENSION, s::PIPELINE_DECODER, vec![(s::PIPELINE_DECODER_NAME, source.name()), (s::PIPELINE_IO_RATE, source.rate.map(hz)), (s::PIPELINE_CHANNELS, source.channels.map(channels))]),
            (&SF_PERFORMANCE, s::PIPELINE_RESAMPLER, vec![(s::PIPELINE_RESAMPLER, Some(match (&way, source.rate) {
                (Some(w), Some(r)) if w.rate != r => format!("{} \u{2192} {}", hz(r), hz(w.rate)),
                _ => tr(s::D_BIT_PERFECT).into(),
            }))]),
            (&SF_SLIDERS, s::PIPELINE_DSP, vec![(s::EQUALIZER, Some(switch(cfg::is("equalizer_enabled", "true")))), (s::SKIP_SILENCE, Some(switch(cfg::SKIP_SILENCE.on())))]),
            (&SF_VOLUME_UP, s::PIPELINE_OUTPUT_DEVICE, way.as_ref().map_or(vec![], |w| vec![
                (s::PIPELINE_DEVICE_NAME, Some(w.name.clone())), (s::PIPELINE_PCM_FORMAT, Some(if w.float { "32-bit float".into() } else { format!("{}-bit", w.bits) })),
                (s::PIPELINE_SAMPLE_RATE, Some(hz(w.rate))), (s::PIPELINE_CHANNELS, Some(channels(w.channels as u32))), (s::PIPELINE_BUFFERS, Some(format!("{} KB", w.buffer / 1024))),
            ])),
        ];
        let t = ui.theme.t;
        for (i, (icon, title, rows)) in stages.into_iter().enumerate() {
            if i > 0 { ui.space(m().fill_w().pad4(52.0, 0.0, 16.0, 0.0).h(0.5).bg(WHITE.a(0.14))) }
            ui.row(m().fill_w().pad4(14.0, 12.0, 16.0, 12.0), Arr::Start, START, |ui| {
                ui.stack(m().w(26.0).pad4(0.0, 1.0, 0.0, 0.0), Al::TC, |ui| ui.icon_sized(icon, 15.0, WHITE));
                ui.gap_w(12.0);
                ui.col(m().weight(1.0), Arr::Start, START, |ui| {
                    ui.text(m(), tr(title), t.body_medium.sz(14.0).w(600).c(WHITE));
                    for (label, value) in rows {
                        let Some(value) = value.filter(|v| !v.trim().is_empty()) else { continue };
                        let style = t.body_small.sz(12.5).lh(17.0);
                        ui.rich(m().pad2(0.0, 1.0), vec![(format!("{}: ", tr(label)), style.w(600).c(WHITE)), (value, style.c(WHITE.a(0.82)))]);
                    }
                });
            });
        }
    }); });
    if done { st.full.path = false }
}
/// What a source of sound is called.
pub fn source_name(id: &str) -> String { bcore::sources::name_of(id).unwrap_or_else(|| id.into()) }
