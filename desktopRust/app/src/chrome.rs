//! What the full player's controls are made of: ink that takes on the colours behind it, lines of
//! text that crawl when they are too long, and the thin slider.
use crate::cfg;
use crate::parts::fade_edge;
use bcore::artists::Segment;
use kit::sk::{canvas::SaveLayerRec, BlendMode, Paint};
use kit::*;
use std::rc::Rc;

pub const DROP: f32 = 0.15;
pub const FULL: f32 = 0.73;
pub fn chrome() -> bool { !cfg::DISABLE_BLEND.on() }
thread_local! {
    /// A clip fills the player instead of a backdrop.
    static LIVE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}
pub fn over_clip(on: bool) { LIVE.set(on) }
/// Over the softer backdrops the ink is a little darker.
fn softened() -> bool { !LIVE.get() && matches!(cfg::text("player_theme", "DEFAULT").as_str(), "DEFAULT" | "LEGACY") }
/// White for an additive layer.
pub fn white(a: f32) -> Color { WHITE.a(if chrome() { a - DROP } else { a }) }
pub fn bright() -> Color { if softened() { rgb(0xA2A2A2) } else { rgb(0xAAAAAA) } }
/// Bright ink, or plain white where nothing is blended.
pub fn ink(plain: f32) -> Color { if chrome() { bright() } else { WHITE.a(plain) } }

fn layered(d: &D, mode: BlendMode, alpha: f32, content: &dyn Fn()) {
    let mut p = Paint::default();
    p.set_blend_mode(mode);
    p.set_alpha_f(alpha);
    let room = 6.0 * d.dp;
    let r = d.rect().with_outset((room, room));
    d.c.save_layer(&SaveLayerRec::default().bounds(&r).paint(&p));
    content();
    d.c.restore();
}
pub fn additive_at(m: M, alpha: f32) -> M { if chrome() { m.draw_with(move |d, content| layered(d, BlendMode::Plus, alpha, content)) } else { m.alpha(alpha) } }
pub fn additive(m: M) -> M { if chrome() { m.draw_with(|d, content| layered(d, BlendMode::Plus, 1.0, content)) } else { m } }
pub fn vibrant(m: M) -> M {
    if !chrome() { return m }
    m.draw_with(|d, content| {
        layered(d, BlendMode::Plus, 0.12, content);
        layered(d, BlendMode::ColorDodge, 1.0, content);
    })
}
/// A line in a shade dark enough to be read over any cover.
pub fn shaded(mods: M) -> M {
    mods.draw_with(|d, content| {
        let mut p = Paint::default();
        let dark = sk::Color4f { r: 0.0, g: 0.0, b: 0.0, a: 0.55 };
        // Compose gives the blur in pixels, whatever the screen's density.
        let s = sigma(4.0);
        p.set_image_filter(sk::image_filters::drop_shadow((0.0, 1.0), (s, s), dark, None, None, None));
        let r = d.rect().with_outset((12.0, 12.0));
        d.c.save_layer(&SaveLayerRec::default().bounds(&r).paint(&p));
        content();
        d.c.restore();
    })
}

// ---- Lines that crawl ----

const SPEED: f64 = 26.0;
const GAP: f32 = 48.0;
const REST: f64 = 5.0;
/// How long the artist's line waits when the title above it crawls too.
pub const STAGGER: f64 = 3.0;
/// Shows `line`, which is as wide as `text` is in `style`; when there is no room for it, it crawls past
/// again and again. True while it does.
#[track_caller]
pub fn marquee(ui: &mut Ui, mods: M, text: &str, style: TS, delay: f64, mut line: impl FnMut(&mut Ui)) -> bool {
    let room = ui.remember(|| f32::INFINITY);
    let wide = ui.measure_text(text, style.no_wrap(), INF).w;
    let over = wide > room.get();
    let begun = ui.remember(|| (0u64, 0f64));
    let key = hash((text, over, delay.to_bits(), room.get().to_bits()));
    if begun.get().0 != key { begun.set((key, ui.now)) }
    let gap = ui.px(GAP);
    let travel = if over { wide + gap } else { 0.0 };
    let mut moved = 0.0;
    if over {
        let speed = SPEED * ui.dp as f64;
        let long = (travel as f64 / speed).max(0.4);
        let t = ui.now - begun.get().1 - delay;
        if t < 0.0 { ui.at_time(ui.now - t) } else {
            let p = t % (long + REST);
            if p < long {
                moved = (travel as f64 * p / long).round() as f32;
                // It moves by whole pixels.
                ui.at_time(ui.now + (long / travel as f64).max(1.0 / 120.0));
            } else { ui.at_time(ui.now + long + REST - p) }
        }
    }
    let room2 = room.clone();
    let measure: Measure = Rc::new(move |ui, kids, con| {
        if con.maxw != room2.get() { room2.set(con.maxw); ui.again = true }
        let (mut x, mut h) = (-moved, 0f32);
        let mut w = 0f32;
        for &k in kids {
            let s = ui.measure(k, Con::max(INF, con.maxh));
            ui.nodes[k].x = x;
            x += s.0 + gap;
            w = w.max(s.0);
            h = h.max(s.1);
        }
        (w.min(con.maxw), h)
    });
    let mods = mods.clip_box().when(over, |m| m.draw_with(move |d, content| {
        d.c.save_layer(&SaveLayerRec::default().bounds(&d.rect()));
        content();
        fade_edge(d, moved.min(travel - moved) / (36.0 * d.dp), 1.0, 36.0);
        d.c.restore();
    }));
    ui.custom(mods, measure, |ui| {
        ui.key(0, |ui| line(ui));
        if over { ui.key(1, |ui| line(ui)) }
    });
    over
}
/// The artists' names, each opening its own page. The one clicked, if any.
#[track_caller]
pub fn credits(ui: &mut Ui, mods: M, text: &str, segments: &[Segment], style: TS, delay: f64) -> Option<bcore::model::ArtistRef> {
    let mut hit = None;
    ui.row(mods, Arr::Start, MID, |ui| {
        marquee(ui, m().weight_loose(1.0), text, style, delay, |ui| { ui.row(m(), Arr::Start, MID, |ui| for s in segments {
            let Some(who) = &s.credit else { ui.text(m(), s.text.as_str(), style.no_wrap()); continue };
            let c = ui.click();
            ui.text(m().clip(r(6.0)).tap(&c), s.text.as_str(), style.no_wrap());
            if c.clicked { hit = Some(who.clone()) }
        }); });
    });
    hit
}

// ---- Two songs at once ----

/// How the slider shows that two songs play: filled whole, and beating with them.
#[derive(Clone, Copy)]
pub struct Pulse { pub on: bool, pub cover: f32, depth: f32, level: f32 }
impl Pulse {
    pub const NONE: Pulse = Pulse { on: false, cover: 0.0, depth: 0.0, level: 0.0 };
    pub fn alpha(&self, full: f32, rest: f32) -> f32 {
        let rest = full * rest;
        full + (rest + (full - rest) * self.level - full) * self.depth
    }
}
/// The songs' beat: how long one lasts, and when one fell. Without it, it breathes.
#[derive(Clone, Copy, PartialEq)]
pub struct Beat { pub every: f64, pub at: f64 }
#[track_caller]
pub fn pulse(ui: &mut Ui, on: bool, playing: bool, beat: Option<Beat>) -> Pulse {
    let id = ui.id();
    let cover = ui.anim_on(hash((id, 1)), if on { 1.0 } else { 0.0 }, tween(700.0));
    let depth = ui.anim_on(hash((id, 2)), if on && playing && !ui.still { 1.0 } else { 0.0 }, tween(900.0));
    if ui.still || depth <= 0.0 && !(on && playing) { return Pulse { on, cover, depth, level: 0.0 } }
    // Where in the beat it is, whether it keeps to the songs' own yet, and when that was.
    let kept = ui.remember(|| (0f64, false, 0f64));
    let (mut phase, mut locked, last) = kept.get();
    let dt = if last > 0.0 { (ui.now - last).clamp(0.0, 0.1) } else { 0.0 };
    match beat.filter(|b| b.every > 0.0) {
        Some(b) => {
            phase += dt / b.every;
            let target = ((ui.now - b.at) / b.every).rem_euclid(1.0);
            let error = ((target - phase) % 1.0 + 1.5) % 1.0 - 0.5;
            phase += if locked { error * 0.06 } else { error };
            locked = true;
        }
        None => { phase += dt / 1.8; if on { locked = false } }
    }
    phase -= phase.floor();
    kept.set((phase, locked, ui.now));
    ui.animate();
    let c = 0.5 + 0.5 * (std::f64::consts::TAU * phase).cos() as f32;
    Pulse { on, cover, depth, level: c * c }
}

fn across(from: f32, to: f32) -> Way { Way::Linear((from, 0.0).into(), (to, 0.0).into()) }

// ---- The slider ----

const MORPH: f32 = 450.0;
const BAND: f32 = 0.34;
pub struct Thin { pub idle: f32, pub active: f32, pub loading: bool, pub mixing: bool, pub pulse: Pulse, pub window: Option<(f32, f32)> }
impl Default for Thin {
    fn default() -> Thin { Thin { idle: 7.0, active: 12.0, loading: false, mixing: false, pulse: Pulse::NONE, window: None } }
}
#[track_caller]
pub fn thin_slider(ui: &mut Ui, mods: M, value: f32, o: Thin) -> crate::bars::Slid {
    use crate::bars::Slid;
    let id = ui.id();
    let g = ui.drag_on(id);
    let named = |n: u32| hash((id, n));
    let h = ui.anim_on(named(1), if g.on { o.active } else { o.idle }, spring(0.5, 400.0));
    // Once shown, loading is shown long enough to be seen.
    let since = ui.remember_on(named(2), || None::<f64>);
    if o.loading { if since.get().is_none() { since.set(Some(ui.now)) } } else if let Some(t) = since.get() {
        if ui.now - t >= 0.6 { since.set(None) } else { ui.at_time(t + 0.6) }
    }
    let sheen = since.get().is_some() || o.mixing && !o.pulse.on;
    let last = ui.remember_on(named(3), || o.window);
    if o.window.is_some() { last.set(o.window) }
    let shown = ui.anim_on(named(4), if o.window.is_some() { 1.0 } else { 0.0 }, tween(500.0));
    let part = ui.anim_on(named(5), if sheen { 0.0 } else { 1.0 }, tween(MORPH));
    let on = chrome();
    let base = if softened() { rgb(0xA8A8A8) } else { rgb(0xB0B0B0) };
    let (active, rest, mark) = if on { (base, base.a(0.6), base.a(0.75)) } else { (WHITE.a(0.92), WHITE.a(0.26), WHITE.a(0.5)) };
    let (window, pulse, held) = (last.get(), o.pulse, g.on);
    ui.within(id, |ui| ui.stack(mods.fill_w().h(o.active + 22.0).place(id).hit(id, hit::GRAB), Al::C, |ui| {
        ui.space(vibrant(m().fill_w().h(h)).draw(move |d| {
            let corner = d.h / 2.0;
            d.round(d.rect(), corner, rest);
            if let Some((a, b)) = window.filter(|_| shown > 0.0) {
                let (from, to) = (d.w * a.clamp(0.0, 1.0), d.w * b.clamp(0.0, 1.0));
                let span = to - from;
                if span > 0.0 {
                    let f = (span * 0.4).clamp(6.0 * d.dp, 40.0 * d.dp).min(span / 2.0) / span;
                    let ramp = (0..=6).map(|i| { let t = i as f32 / 6.0; (t, mark.fade(shown * t * t * (3.0 - 2.0 * t))) });
                    let at = |t: f32| (from + span * t) / d.w;
                    let mut stops: Vec<(f32, Color)> = ramp.clone().map(|(t, c)| (at(f * t), c)).collect();
                    stops.extend(ramp.rev().map(|(t, c)| (at(1.0 - f * t), c)));
                    d.c.draw_round_rect(d.rect(), corner, corner, &horizontal_at(&stops).paint(d.w, d.h, d.dp));
                }
            }
            let v = value.clamp(0.0, 1.0);
            let filled = d.w * (v + (1.0 - v) * if held { 0.0 } else { pulse.cover }) * part;
            if filled > 0.0 {
                let a = if held { active.a } else { pulse.alpha(active.a, 0.1) };
                d.round(sk::Rect::from_wh(filled.max(d.h * part).min(d.w), d.h), corner, active.a(a));
            }
        }));
        let come = Tr::fade(tween(MORPH)).and_scale(0.0, tween(MORPH)).from_point((0.0, 0.5));
        ui.visible(sheen, m().fill_w(), come, Tr::fade(tween(MORPH)), |ui| {
            ui.animate();
            let t = (ui.now * 1000.0 % 2000.0) as f32 / 1000.0;
            let x = lerp(-BAND, 1.0, if t > 1.0 { 2.0 - t } else { t });
            let c = WHITE.a(0.92);
            ui.space(m().fill_w().h(h).draw(move |d| {
                let brush = gradient(across(x * d.w, (x + BAND) * d.w), &[(0.0, c.a(0.0)), (0.5, c), (1.0, c.a(0.0))]);
                let mut p = fill(WHITE);
                p.set_shader(brush);
                d.c.draw_round_rect(d.rect(), d.h / 2.0, d.h / 2.0, &p);
            }));
        });
    }));
    let at = |x: f32, ui: &Ui| ui.rect(id).map_or(0.0, |b| ((x - b.0) / b.w()).clamp(0.0, 1.0));
    if g.ended { Slid::Done(at(g.at.0, ui)) } else if g.on { Slid::To(at(g.at.0, ui)) } else { Slid::No }
}

/// Text with a soft light passing over it.
pub fn shine(ui: &mut Ui, mods: M, text: &str, style: TS) {
    let t = ui.looped(3000.0, 30.0);
    let (tint, base) = (WHITE.a(if chrome() { FULL } else { 1.0 }), white(0.55));
    ui.text(mods.draw_with(move |d, content| {
        let r = d.rect().with_outset((2.0 * d.dp, 2.0 * d.dp));
        d.c.save_layer(&SaveLayerRec::default().bounds(&r));
        content();
        let band = d.w * 0.6;
        let mid = -band + t * (d.w + 2.0 * band);
        let mut p = fill(WHITE);
        p.set_shader(gradient(across(mid - band, mid + band), &[(0.0, base), (0.5, tint), (1.0, base)]));
        p.set_blend_mode(BlendMode::SrcIn);
        d.c.draw_rect(r, &p);
        d.c.restore();
    }), text, style.c(WHITE).one());
}
