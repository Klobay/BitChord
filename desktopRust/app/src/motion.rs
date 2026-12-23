//! The glyphs that move when pressed: skip and play/pause.
use crate::icons::*;
use kit::*;
use std::rc::Rc;

const SETTLED: f32 = 0.90;
const FRONT_GONE: f32 = 0.35;
const NEW_ONSET: f32 = 0.28;

/// The circle that shows behind a pressed glyph.
#[derive(Clone, Copy)]
struct Press { show: Anim, hold: f64, was: bool }
impl Press {
    fn new() -> Press { Press { show: Anim::new(0.0), hold: 0.0, was: false } }
    /// `settled`: whether what the press set off has come far enough for the circle to go.
    fn run(&mut self, ui: &mut Ui, pressed: bool, tapped: bool, hold_ms: f64, settled: bool) -> f32 {
        if tapped || pressed && !self.was {
            self.show.to(1.0, tween_with(45.0, LINEAR_OUT_SLOW_IN), ui.now);
            self.hold = ui.now + (45.0 + hold_ms) / 1000.0;
        }
        if tapped { self.hold = ui.now + ((1.0 - self.show.value) as f64 * 45.0 + hold_ms) / 1000.0 }
        self.was = pressed;
        if self.show.target > 0.0 && !pressed {
            if ui.now >= self.hold && settled { self.show.to(0.0, tween(100.0), ui.now) } else { ui.animate() }
        }
        ui.run(&mut self.show)
    }
}
fn circle(d: &D, tint: Color, radius: f32, show: f32) {
    if show <= 0.0 { return }
    let c = tint.fade(0.08 * show);
    let r = radius * d.dp;
    let shader = sk::gradient_shader::radial(
        (d.w / 2.0, d.h / 2.0), r, sk::gradient_shader::GradientShaderColors::ColorsInSpace(&[c, c, c.a(0.0)], None),
        Some(&[0.0, 0.92, 1.0][..]), sk::TileMode::Clamp, None, None,
    );
    let mut p = fill(BLACK);
    p.set_shader(shader);
    d.c.draw_circle((d.w / 2.0, d.h / 2.0), r, &p);
}

// ---- Skip ----

struct Arrows { back: sk::Path, front: sk::Path, back_mid: (f32, f32), front_mid: (f32, f32) }
fn arrows(previous: bool) -> Rc<Arrows> {
    thread_local! { static BOTH: [Rc<Arrows>; 2] = [split(&IC_PLAYER_NEXT), split(&IC_PLAYER_PREVIOUS)]; }
    fn split(i: &'static Icon) -> Rc<Arrows> {
        let d = i.paths[0].d;
        let at = d.rfind('M').unwrap();
        let path = |d: &str| sk::utils::parse_path::from_svg(d).unwrap();
        let (back, front) = (path(&d[..at]), path(&d[at..]));
        let mid = |p: &sk::Path| { let b = p.bounds(); (b.center_x(), b.center_y()) };
        Rc::new(Arrows { back_mid: mid(&back), front_mid: mid(&front), back, front })
    }
    BOTH.with(|b| b[previous as usize].clone())
}
fn smooth_step(t: f32) -> f32 { let t = t.clamp(0.0, 1.0); t * t * (3.0 - 2.0 * t) }

#[derive(Clone, Copy)]
struct Skip { cycles: Anim, press: Press }
/// Where a tap sends the arrows: to the end of this turn, and one more if they were on their way there.
fn skip_target(at: f32, target: f32) -> f32 {
    let next = at - at % 1.0 + 1.0;
    if at < target { next + 1.0 } else { next }
}
impl Skip {
    fn tap(&mut self, now: f64) {
        let target = skip_target(self.cycles.value, self.cycles.target);
        let far = target - self.cycles.value;
        let speed = if self.cycles.running && self.cycles.velocity > 0.0 { self.cycles.velocity } else { far * 1000.0 / 600.0 };
        let ms = (2.0 * far * 1000.0 / speed).min(600.0).max(1.0);
        let slope = (speed * ms / (far * 1000.0)).clamp(0.0, 2.0);
        self.cycles.launch(target, speed, tween_with(ms, Ease::Cubic(1.0 / 3.0, slope / 3.0, 2.0 / 3.0, 2.0 / 3.0)), now);
    }
}
/// A skip glyph of `size`, and `tall` times as high, in the middle of a button `side` wide. `ring` is the
/// pressed circle's greatest width, or none.
#[allow(clippy::too_many_arguments)]
#[track_caller]
pub fn skip_button(ui: &mut Ui, mods: M, side: f32, size: f32, tall: f32, ring: Option<f32>, tint: Color, previous: bool, on: bool) -> Click {
    let c = ui.click_if(on);
    let kept = ui.remember_on(hash((c.id, "skip")), || Skip { cycles: Anim::new(0.0), press: Press::new() });
    let mut s = kept.get();
    if c.clicked { if ui.still { s.cycles.snap(0.0) } else { s.tap(ui.now) } }
    let before = s.cycles.value;
    ui.run(&mut s.cycles);
    // A tween doesn't say how fast it goes; the next tap has to carry on from it.
    if s.cycles.running && ui.dt > 0.0 { s.cycles.velocity = (s.cycles.value - before) / ui.dt }
    let show = if ring.is_some() && !ui.still { s.press.run(ui, c.pressed, c.clicked, 125.0, true) } else { 0.0 };
    kept.set(s);
    let p = s.cycles.value % 1.0;
    let icon = if previous { &IC_PLAYER_PREVIOUS } else { &IC_PLAYER_NEXT };
    let mods = mods.size(side);
    let mods = if ring.is_some() { mods.draw(move |d| circle(d, tint, ring.unwrap().min(size * 1.7) / 2.0, show)).tap_plain(&c) } else { mods.clip(CIRCLE).tap(&c) };
    ui.stack(mods, Al::C, |ui| ui.space(m().size(size).layer(Layer { sy: tall, ..Layer::default() }).draw(move |d| {
        if p == 0.0 || p >= SETTLED { return draw_icon(d, icon, tint) }
        let a = arrows(previous);
        let gone = (p / FRONT_GONE).clamp(0.0, 1.0);
        let (small, faint) = (1.0 - smooth_step(gone), 1.0 - smooth_step(gone * gone));
        let t = (p / SETTLED).clamp(0.0, 1.0);
        let travel = t + t * t * (1.0 - t);
        let grown = smooth_step((p - NEW_ONSET) / (SETTLED - NEW_ONSET));
        let scaled = |path: &sk::Path, k: f32, mid: (f32, f32), alpha: f32| if k > 0.0 && alpha > 0.0 {
            d.c.save();
            d.c.translate(mid);
            d.c.scale((k, k));
            d.c.translate((-mid.0, -mid.1));
            d.c.draw_path(path, &fill(tint.fade(alpha)));
            d.c.restore();
        };
        d.c.save();
        d.c.scale((d.w / icon.w, d.h / icon.h));
        scaled(&a.front, small, a.front_mid, faint);
        d.c.save();
        d.c.translate(((a.front_mid.0 - a.back_mid.0) * travel, (a.front_mid.1 - a.back_mid.1) * travel));
        d.c.draw_path(&a.back, &fill(tint));
        d.c.restore();
        scaled(&a.back, grown, a.back_mid, grown);
        d.c.restore();
    })));
    c
}

// ---- Play and pause ----

type P = (f32, f32);
/// One half of the triangle and the bar it becomes, as points that answer each other.
type Half = (Vec<P>, Vec<P>);
fn halves(which: usize) -> Rc<[Half; 2]> {
    thread_local! { static ALL: [std::cell::OnceCell<Rc<[Half; 2]>>; 2] = Default::default(); }
    ALL.with(|a| a[which].get_or_init(|| {
        let (play, pause) = glyphs(which);
        Rc::new(build(play.paths[0].d, pause.paths[0].d, pause.h))
    }).clone())
}
fn glyphs(which: usize) -> (&'static Icon, &'static Icon) { if which == 0 { (&MD_PLAY_ARROW, &MD_PAUSE) } else { (&IC_PLAYER_PLAY, &IC_PLAYER_PAUSE) } }
fn outline(d: &str) -> Vec<P> {
    let path = sk::utils::parse_path::from_svg(d).unwrap();
    let mut measure = sk::PathMeasure::new(&path, true, None);
    let length = measure.length();
    let mut all: Vec<P> = (0..1024).map(|i| measure.pos_tan(length * i as f32 / 1024.0).map_or((0.0, 0.0), |p| (p.0.x, p.0.y))).collect();
    let area: f32 = (0..all.len()).map(|i| { let (a, b) = (all[i], all[(i + 1) % all.len()]); a.0 * b.1 - a.1 * b.0 }).sum();
    if area < 0.0 { all.reverse() }
    all
}
fn build(play: &str, pause: &str, height: f32) -> [Half; 2] {
    let tri = outline(play);
    let (l, r) = tri.iter().fold((f32::MAX, f32::MIN), |(l, r), p| (l.min(p.0), r.max(p.0)));
    let cut = l + (r - l) * 0.5;
    // An icon's last bar begins where its path is last picked up.
    let at = pause.rfind('M').unwrap();
    let bars = [outline(&pause[..at]), outline(&pause[at..])];
    std::array::from_fn(|side| {
        let left = side == 0;
        let mut half: Vec<P> = vec![];
        for i in 0..tri.len() {
            let (a, b) = (tri[i], tri[(i + 1) % tri.len()]);
            let inside = |p: P| if left { p.0 <= cut } else { p.0 >= cut };
            if inside(a) { half.push(a) }
            if inside(a) != inside(b) { half.push((cut, a.1 + (b.1 - a.1) * (cut - a.0) / (b.0 - a.0))) }
        }
        let (mut top, mut bottom) = (half[0], half[0]);
        for p in half.iter().filter(|p| p.0 == cut) {
            if top.0 != cut || p.1 < top.1 { top = *p }
            if bottom.0 != cut || p.1 > bottom.1 { bottom = *p }
        }
        let bar = &bars[side];
        let face = bar.iter().fold(bar[0].0, |x, p| if left { x.max(p.0) } else { x.min(p.0) });
        let (f_top, f_bottom) = ((face, height * 7.0 / 24.0), (face, height * 17.0 / 24.0));
        if left { (chain(&half, bottom, top), chain(bar, f_bottom, f_top)) } else { (chain(&half, top, bottom), chain(bar, f_top, f_bottom)) }
    })
}
/// The outline from one point round to another, at 256 even steps.
fn chain(points: &[P], start: P, end: P) -> Vec<P> {
    let near = |t: P| (0..points.len()).min_by(|a, b| {
        let d = |i: usize| (points[i].0 - t.0).powi(2) + (points[i].1 - t.1).powi(2);
        d(*a).total_cmp(&d(*b))
    }).unwrap();
    let mut all = vec![start];
    let (mut i, last) = (near(start), near(end));
    while i != last { all.push(points[i]); i = (i + 1) % points.len() }
    all.push(end);
    let mut far = vec![0.0f32];
    for w in all.windows(2) { far.push(far.last().unwrap() + (w[1].0 - w[0].0).hypot(w[1].1 - w[0].1)) }
    let mut seg = 1;
    (0..256).map(|j| {
        let d = far.last().unwrap() * j as f32 / 255.0;
        while seg < far.len() - 1 && far[seg] < d { seg += 1 }
        let span = far[seg] - far[seg - 1];
        let t = if span > 0.0 { (d - far[seg - 1]) / span } else { 0.0 };
        (lerp(all[seg - 1].0, all[seg].0, t), lerp(all[seg - 1].1, all[seg].1, t))
    }).collect()
}
#[derive(Clone, Copy)]
struct PlayPause { was: Option<bool>, morph: Anim, from: f32, pulse: Anim, dipping: bool, press: Press }
/// Play turning into pause and back. `heavy` takes the full player's larger glyphs.
#[track_caller]
#[allow(clippy::too_many_arguments)]
pub fn play_button(ui: &mut Ui, mods: M, side: f32, size: f32, ring: Option<f32>, tint: Color, playing: bool, heavy: bool) -> Click {
    let c = ui.click();
    let kept = ui.remember_on(hash((c.id, "play")), || PlayPause { was: None, morph: Anim::new(0.0), from: 0.0, pulse: Anim::new(1.0), dipping: false, press: Press::new() });
    let mut s = kept.get();
    let target = if playing { 1.0 } else { 0.0 };
    if s.was != Some(playing) {
        if s.was.is_none() || ui.still {
            s.morph.snap(target);
            s.pulse.snap(1.0);
        } else {
            s.from = s.morph.value;
            let now = ui.now;
            s.morph.launch(target, s.morph.velocity, Spec::Spring(0.75, 200.0, 0.0001), now);
            s.pulse.launch(0.12, s.pulse.velocity, Spec::Spring(1.0, 2500.0, 0.0001), now);
            s.dipping = true;
        }
        s.was = Some(playing);
    }
    ui.run(&mut s.morph);
    ui.run(&mut s.pulse);
    if s.dipping && (s.pulse.value - 0.12).abs() <= 0.03 {
        s.dipping = false;
        let now = ui.now;
        s.pulse.launch(1.0, s.pulse.velocity, Spec::Spring(0.68, 322.0, 0.0001), now);
        ui.run(&mut s.pulse);
    }
    let settled = (s.morph.value - target).abs() <= (s.from - target).abs() * 0.2;
    let show = if ring.is_some() && !ui.still { s.press.run(ui, c.pressed, c.clicked, 85.0, settled) } else { 0.0 };
    kept.set(s);
    let which = heavy as usize;
    let (p, pulse) = (s.morph.value.clamp(0.0, 1.0), s.pulse.value);
    let mods = mods.size(side);
    let mods = if ring.is_some() { mods.draw(move |d| circle(d, tint, ring.unwrap().min(size * 1.7) / 2.0, show)).tap_plain(&c) } else { mods.clip(CIRCLE).tap(&c) };
    ui.stack(mods, Al::C, |ui| ui.space(m().size(size).draw(move |d| {
        let (play, pause) = glyphs(which);
        d.c.save();
        d.c.translate((d.w / 2.0, d.h / 2.0));
        d.c.scale((pulse, pulse));
        d.c.translate((-d.w / 2.0, -d.h / 2.0));
        if p == 0.0 || p == 1.0 { draw_icon(d, if p == 0.0 { play } else { pause }, tint) } else {
            let mut path = sk::PathBuilder::new();
            for (from, to) in halves(which).iter() {
                for (i, (a, b)) in from.iter().zip(to).enumerate() {
                    let at = (lerp(a.0, b.0, p), lerp(a.1, b.1, p));
                    if i == 0 { path.move_to(at); } else { path.line_to(at); }
                }
                path.close();
            }
            d.c.scale((d.w / play.w, d.h / play.h));
            d.c.draw_path(&path.detach(), &fill(tint));
        }
        d.c.restore();
    })));
    c
}

#[derive(Clone, Copy)]
struct Big { was: Option<bool>, phase: Anim, press: Press }
/// The full player's: one glyph shrinks out of focus while the other grows into it.
#[track_caller]
pub fn big_play_button(ui: &mut Ui, mods: M, side: f32, size: f32, tint: Color, playing: bool) -> Click {
    let c = ui.click();
    let kept = ui.remember_on(hash((c.id, "big")), || Big { was: None, phase: Anim::new(0.0), press: Press::new() });
    let mut s = kept.get();
    let target = if playing { 1.0 } else { 0.0 };
    if s.was != Some(playing) {
        if s.was.is_none() || ui.still { s.phase.snap(target) } else { s.phase.launch(target, s.phase.velocity, Spec::Spring(0.68, 170.0, 0.0001), ui.now) }
        s.was = Some(playing);
    }
    let p = ui.run(&mut s.phase);
    let show = if ui.still { 0.0 } else { s.press.run(ui, c.pressed, c.clicked, 85.0, (p - target).abs() <= 0.2) };
    kept.set(s);
    let pressed = ui.anim_on(hash((c.id, "pressed")), if c.pressed { 0.9 } else { 1.0 }, tween_with(100.0, LINEAR_OUT_SLOW_IN));
    ui.stack(mods.size(side).draw(move |d| circle(d, tint, 60f32.min(size * 1.7) / 2.0, show)).tap_plain(&c), Al::C, |ui| {
        ui.stack(m().size(size).scale(pressed), Al::TL, |ui| for (icon, w) in [(&IC_PLAYER_PLAY, 1.0 - p), (&IC_PLAYER_PAUSE, p)] {
            let near = w.clamp(0.0, 1.0);
            if near == 0.0 { continue }
            let seen = Layer { alpha: smooth_step(near), blur: size * 0.16 * (1.0 - near), ..Layer::default() };
            ui.icon(m().fill().layer(seen).scale(w.clamp(0.35, 1.08)), icon, tint);
        });
    });
    c
}
