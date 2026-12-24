//! Pictures drawn rather than fetched: the moving colours behind cards, the stations and the moods.
use bcore::picks::MoodOf;
use kit::sk::{ClipOp, ContourMeasureIter, Path, PathBuilder, PathDirection, PathEffect, PathOp, Point, Rect};
use kit::*;
use std::cell::Cell;
use std::f32::consts::{PI, TAU};

thread_local! {
    /// Whether the pictures may move: not while a page is covered or being scrolled.
    static MOVING: Cell<bool> = const { Cell::new(true) };
}
pub fn moving() -> bool { MOVING.get() }
/// Holds the moving pictures `f` builds still unless `on`.
pub fn with_motion<R>(on: bool, f: impl FnOnce() -> R) -> R {
    let was = MOVING.replace(MOVING.get() && on);
    let r = f();
    MOVING.set(was);
    r
}
/// 0..1 over and over, standing still while pictures may not move. 40 steps a second, as the phone has it.
pub fn phase(ui: &mut Ui, ms: f32) -> f32 {
    let v = ui.remember(|| (0f32, 0f64));
    let (mut p, last) = v.get();
    if !moving() || ui.still { v.set((p, 0.0)); return p }
    if last > 0.0 { p = (p + (ui.now - last) as f32 * 1000.0 / ms) % 1.0 }
    v.set((p, ui.now));
    ui.at_time(ui.now + 0.025);
    p
}

// ---- The colour mesh ----

pub fn hsl(c: Color) -> [f32; 3] { bcore::palette::to_hsl(hex(c)) }
pub fn hex(c: Color) -> u32 { ((c.r * 255.0).round() as u32) << 16 | ((c.g * 255.0).round() as u32) << 8 | (c.b * 255.0).round() as u32 }
pub fn from_hsl(h: [f32; 3]) -> Color { rgb(bcore::palette::from_hsl(h) & 0xFFFFFF) }
pub const FALLBACK: [Color; 4] = [rgb(0x3A1C71), rgb(0xD76D77), rgb(0x2B5876), rgb(0xFFAF7B)];
fn tuned(c: Color) -> Color {
    let [h, s, l] = hsl(c);
    from_hsl([h, (s * 1.35).min(1.0), l.clamp(0.28, 0.58)])
}
fn dimmed(c: Color) -> Color {
    let [h, s, _] = hsl(c);
    from_hsl([h, s, 0.12])
}
/// The four spots and what is behind them.
pub fn slots(colors: &[Color]) -> [Color; 5] {
    let mut it = colors.iter().chain(&FALLBACK).map(|c| tuned(*c));
    let v = [it.next().unwrap(), it.next().unwrap(), it.next().unwrap(), it.next().unwrap()];
    [v[0], v[1], v[2], v[3], dimmed(v[0])]
}
#[derive(Clone, Copy)]
struct Mesh { shown: [Color; 5], from: [Color; 5], to: [Color; 5], faded: f32, turn: f32, last: f64 }
/// Four soft spots of colour drifting about. A whole turn takes four `drift`s.
#[track_caller]
pub fn mesh(ui: &mut Ui, mods: M, colors: &[Color], drift: f32, fade: f32, run: bool) {
    let to = slots(colors);
    let v = ui.remember(|| Mesh { shown: to, from: to, to, faded: 1.0, turn: 0.0, last: 0.0 });
    let mut s = v.get();
    if s.to != to { (s.from, s.to, s.faded) = (s.shown, to, 0.0) }
    if ui.still {
        (s.shown, s.faded, s.last) = (to, 1.0, 0.0);
    } else if run && moving() {
        if s.last > 0.0 {
            let ms = (ui.now - s.last) as f32 * 1000.0;
            s.turn += TAU * ms / (drift * 4.0);
            if s.faded < 1.0 {
                s.faded = (s.faded + ms / fade).min(1.0);
                let t = FAST_OUT_SLOW_IN.at(s.faded);
                for i in 0..5 { s.shown[i] = s.from[i].mix(s.to[i], t) }
            }
        }
        s.last = ui.now;
        ui.at_time(ui.now + 0.025);
    } else {
        s.last = 0.0;
    }
    v.set(s);
    ui.space(mods.draw(move |d| draw_mesh(d, &s.shown, s.turn)));
}
pub fn draw_mesh(d: &D, colors: &[Color; 5], turn: f32) {
    let (w, h) = (d.w, d.h);
    d.c.save();
    d.c.clip_rect(d.rect(), None, true);
    d.c.translate((w / 2.0, h / 2.0));
    d.c.scale((1.3, 1.3));
    d.c.translate((-w / 2.0, -h / 2.0));
    d.c.draw_rect(d.rect(), &fill(colors[4]));
    const AT: [(f32, f32); 4] = [(0.20, 0.25), (0.80, 0.20), (0.75, 0.80), (0.25, 0.75)];
    const SPEED: [f32; 4] = [1.0, -0.7, 0.85, -1.15];
    for i in 0..4 {
        let k = i as f32;
        let c = Point::new((AT[i].0 + 0.16 * (turn * SPEED[i] + k * 1.7).cos()) * w, (AT[i].1 + 0.16 * (turn * SPEED[i] * 0.9 + k * 2.3).sin()) * h);
        let r = w.max(h) * 0.62;
        let stops: Vec<(f32, Color)> = (0..=10).map(|n| {
            let t = n as f32 / 10.0;
            (t, colors[i].a(0.85 * (1.0 - t * t * t * (t * (t * 6.0 - 15.0) + 10.0))))
        }).collect();
        let mut p = fill(WHITE);
        p.set_shader(gradient(Way::Radial(c, r), &stops));
        d.c.draw_circle(c, r, &p);
    }
    d.c.draw_rect(d.rect(), &vertical(&[BLACK.a(0.10), BLACK.a(0.38)]).paint(w, h, d.dp));
    d.c.restore();
}
pub const MESH_CYCLE: f32 = 3600.0;
pub const WELCOME: [[Color; 4]; 6] = [
    [rgb(0xFA2D48), rgb(0x7B2FF7), rgb(0xFF7A45), rgb(0x2E1A8A)], [rgb(0xFF4E8A), rgb(0xFF9A3C), rgb(0xE0245E), rgb(0x6A1B9A)],
    [rgb(0x1E88E5), rgb(0x00BFA5), rgb(0x5E35B1), rgb(0x0D47A1)], [rgb(0x00C853), rgb(0x00B8D4), rgb(0x7C4DFF), rgb(0x1A237E)],
    [rgb(0xD500F9), rgb(0xFF4081), rgb(0x651FFF), rgb(0x4A148C)], [rgb(0xFFB300), rgb(0xFF5252), rgb(0xF06292), rgb(0x6D2E46)],
];

// ---- Stations ----

fn wave(p: f32, off: f32) -> f32 { (TAU * (p + off)).sin() }
fn shape(points: &[(f32, f32)]) -> Path {
    let mut b = PathBuilder::new();
    b.add_polygon(&points.iter().map(|p| Point::new(p.0, p.1)).collect::<Vec<_>>(), true);
    b.detach()
}
fn across(from: Color, to: Color, end: f32) -> kit::sk::Paint {
    let mut p = fill(WHITE);
    p.set_shader(gradient(Way::Linear(Point::new(0.0, 0.0), Point::new(end, 0.0)), &[(0.0, from), (1.0, to)]));
    p
}
pub fn personal(d: &D, p: f32) {
    let (w, h) = (d.w, d.h);
    d.c.draw_rect(d.rect(), &horizontal_at(&[(0.0, rgb(0xF7334F)), (0.38, rgb(0xFA6094)), (0.75, rgb(0xF02A4A)), (1.0, rgb(0xEE213D))]).paint(w, h, d.dp));
    let layers = [(1.0, 0xFE5E83, 0xFA6196), (0.66, 0xFE5065, 0xFC657C), (0.43, 0xFB594C, 0xFC776D), (0.21, 0xFB6729, 0xF98A48)];
    for (i, (rest, deep, light)) in layers.into_iter().enumerate() {
        let tip = if i == 0 { rest } else { rest + 0.07 * wave(p, i as f32 * 0.19) };
        d.c.draw_path(&shape(&[(0.0, 0.0), (w * tip, h / 2.0), (0.0, h)]), &across(rgb(deep), rgb(light), w * rest));
    }
}
pub fn discovery(d: &D, p: f32) {
    let (w, h) = (d.w, d.h);
    let line = |a: (f32, f32), b: (f32, f32), from: Color, to: Color| {
        let mut p = fill(WHITE);
        p.set_shader(gradient(Way::Linear(a.into(), b.into()), &[(0.0, from), (1.0, to)]));
        p
    };
    d.c.draw_rect(d.rect(), &line((0.0, 0.0), (w, h), rgb(0x2A869F), rgb(0x3477BA)));
    const EDGES: [f32; 7] = [0.0, 0.24, 0.44, 0.62, 0.78, 0.91, 1.02];
    let fan = |edge: f32, colors: [u32; 6], off: f32| {
        let mut before = EDGES[0];
        for i in 1..7 {
            let at = if i == 6 { EDGES[i] } else { EDGES[i] + 0.06 * wave(p, off + i as f32 * 0.11) };
            let base = rgb(colors[i - 1]);
            let mid = w * (EDGES[i - 1] + EDGES[i]) / 2.0;
            d.c.draw_path(&shape(&[(w, h / 2.0), (w * before, edge), (w * at, edge)]), &line((w, h / 2.0), (mid, edge), base.mix(WHITE, 0.10), base));
            before = at;
        }
    };
    fan(0.0, [0x3A2496, 0x2F4FB0, 0x3B30A0, 0x2E7FB8, 0x27988A, 0x3C8DA8], 0.0);
    fan(h, [0x3A2496, 0x333EA4, 0x2F62B6, 0x288B99, 0x3477BA, 0x42A296], 0.5);
    d.c.draw_path(&shape(&[(0.0, 0.0), (w, h / 2.0), (0.0, h)]), &horizontal_at(&[(0.0, rgb(0x502798)), (0.55, rgb(0x421C88)), (1.0, rgb(0x4A2292))]).paint(w, h, d.dp));
    let inner = 0.08 + 0.04 * wave(p, 0.25);
    d.c.draw_path(&shape(&[(0.0, h * inner), (w * (0.9 - inner), h / 2.0), (0.0, h * (1.0 - inner))]), &fill(rgb(0x3C1981).a(0.35)));
}

// ---- Moods ----

/// Background, line, how long a round takes, and the small line's colour.
pub fn mood_style(m: MoodOf) -> (Color, Color, f32, Color) {
    use MoodOf::*;
    let (bg, line, ms, eyebrow) = match m {
        Energy => (0x1EBD38, 0xE2F6A2, 3000.0, 0xE8FF9C), Relax => (0x31AFF3, 0xB4E9FF, 5600.0, 0xD6F3FF),
        FeelingBlue => (0x253AB2, 0x6CC4FF, 3700.0, 0xA9DBFF), FeelGood => (0xF2A900, 0xFFE8A0, 4000.0, 0xFFF27A),
        Focus => (0xF28400, 0xFFD6A4, 3600.0, 0xFFE2B8), Heartbreak => (0xEA3520, 0xFFA690, 2700.0, 0xFFC9BC),
        Love => (0xF34CA0, 0xFFB8DC, 1700.0, 0xFFD0EA), AfterHours => (0x3A1F78, 0xC9B6FF, 4500.0, 0),
        AloneTime => (0x2C6E8C, 0xA9E2F5, 4000.0, 0), Chill => (0x138A86, 0xA6F0E6, 5000.0, 0), Commuting => (0x17855F, 0xA8EFD0, 2400.0, 0),
        EatingCooking => (0xD9621A, 0xFFD3A8, 3200.0, 0), Evening => (0x2A3A8C, 0xB8C6FF, 6000.0, 0), Fitness => (0x8DB014, 0xEFFFA8, 2000.0, 0),
        Gaming => (0x239A2A, 0xB8FFB0, 6000.0, 0), Home => (0x0E8A6C, 0xA8F2DB, 4000.0, 0), Morning => (0xF08C1A, 0xFFE2A6, 5000.0, 0),
        Motivation => (0xC01E4A, 0xFFB3C6, 1800.0, 0), Outdoors => (0x4C8A1E, 0xD4F5A8, 6000.0, 0), Party => (0xC2287A, 0xFFC0E0, 3000.0, 0),
        Sleep => (0x26266E, 0xC2C6FF, 4500.0, 0), Social => (0xE0507A, 0xFFD0DE, 3000.0, 0), Sports => (0x1C6CD0, 0xB8D8FF, 3000.0, 0),
        Summertime => (0xFF8C00, 0xFFE6A8, 8000.0, 0), Holiday => (0xC62828, 0xFFC8C8, 8000.0, 0), Weekend => (0x7A3CC2, 0xE2CCFF, 2400.0, 0),
        Wellbeing => (0x36A98A, 0xC6F7E6, 5000.0, 0), Work => (0x3E63C9, 0xC4D2FF, 2000.0, 0),
    };
    (rgb(bg), rgb(line), ms, if eyebrow == 0 { rgb(line).mix(WHITE, 0.35) } else { rgb(eyebrow) })
}
/// Where a mood standing still stops.
pub fn still_phase(m: MoodOf) -> f32 {
    match m { MoodOf::Fitness => 0.55, MoodOf::Work => 0.6, _ => 0.0 }
}
struct Pen<'a> { d: &'a D<'a>, l: f32, t: f32, side: f32, color: Color, width: f32 }
impl Pen<'_> {
    fn x(&self, f: f32) -> f32 { self.l + self.side * f }
    fn y(&self, f: f32) -> f32 { self.t + self.side * f }
    fn at(&self, x: f32, y: f32) -> Point { Point::new(self.x(x), self.y(y)) }
    fn mid(&self) -> Point { self.at(0.5, 0.5) }
    fn paint(&self, a: f32) -> kit::sk::Paint { stroke(self.color.a(a.clamp(0.0, 1.0)), self.width, true) }
    fn path(&self, p: &Path, a: f32) { self.d.c.draw_path(p, &self.paint(a)); }
    fn line(&self, a: (f32, f32), b: (f32, f32), alpha: f32) { self.d.c.draw_line(self.at(a.0, a.1), self.at(b.0, b.1), &self.paint(alpha)); }
    fn ring(&self, c: Point, r: f32, a: f32) { self.d.c.draw_circle(c, self.side * r, &self.paint(a)); }
    fn oval(&self, c: Point, w: f32, h: f32, a: f32) {
        let (w, h) = (self.side * w / 2.0, self.side * h / 2.0);
        self.d.c.draw_oval(Rect::new(c.x - w, c.y - h, c.x + w, c.y + h), &self.paint(a));
    }
    fn lines(&self, pts: &[(f32, f32)], close: bool) -> Path {
        let mut b = PathBuilder::new();
        b.add_polygon(&pts.iter().map(|p| self.at(p.0, p.1)).collect::<Vec<_>>(), close);
        b.detach()
    }
    fn turned(&self, deg: f32, scale: f32, about: Point, f: impl FnOnce()) {
        self.d.c.save();
        self.d.c.rotate(deg, Some(about));
        self.d.c.translate(about);
        self.d.c.scale((scale, scale));
        self.d.c.translate((-about.x, -about.y));
        f();
        self.d.c.restore();
    }
    fn above(&self, y: f32, f: impl FnOnce()) {
        self.d.c.save();
        self.d.c.clip_rect(Rect::new(self.l - self.side, self.t - self.side, self.x(2.0), self.y(y)), None, true);
        f();
        self.d.c.restore();
    }
    fn part(&self, p: &Path, from: f32, to: f32) {
        let Some(c) = ContourMeasureIter::new(p, false, None).next() else { return };
        let long = c.length();
        let (from, to) = ((from * long).max(0.0), (to * long).min(long));
        let mut b = PathBuilder::new();
        if to > from && c.get_segment(from, to, &mut b, true) { self.path(&b.detach(), 1.0) }
    }
}
fn edge_fade(s: f32) -> f32 { (if s > 0.85 { (1.0 - s) / 0.15 } else if s < 0.15 { s / 0.15 } else { 1.0 }).clamp(0.0, 1.0) }
fn ease(t: f32) -> f32 { 0.5 - 0.5 * (PI * t.clamp(0.0, 1.0)).cos() }
fn arc(b: &mut PathBuilder, r: Rect, from: f32, sweep: f32, fresh: bool) { b.arc_to(r, from, sweep, fresh); }
fn heart(p: &Pen) -> Path {
    let r = 0.24;
    let mut b = PathBuilder::new();
    b.move_to(p.at(0.5, 0.92)).line_to(p.at(0.28 - r * 0.707, 0.30 + r * 0.707));
    arc(&mut b, Rect::new(p.x(0.28 - r), p.y(0.30 - r), p.x(0.28 + r), p.y(0.30 + r)), 135.0, 195.0, false);
    arc(&mut b, Rect::new(p.x(0.72 - r), p.y(0.30 - r), p.x(0.72 + r), p.y(0.30 + r)), 210.0, 195.0, false);
    b.close();
    b.detach()
}
fn star4(c: Point, r: f32, k: f32) -> Path {
    let mut b = PathBuilder::new();
    b.move_to((c.x, c.y - r));
    b.quad_to((c.x + r * k, c.y - r * k), (c.x + r, c.y)).quad_to((c.x + r * k, c.y + r * k), (c.x, c.y + r));
    b.quad_to((c.x - r * k, c.y + r * k), (c.x - r, c.y)).quad_to((c.x - r * k, c.y - r * k), (c.x, c.y - r));
    b.close();
    b.detach()
}
fn star5(c: Point, r: f32) -> Path {
    shape(&(0..10).map(|i| {
        let r = if i % 2 == 0 { r } else { r * 0.45 };
        let a = i as f32 * PI / 5.0 - PI / 2.0;
        (c.x + r * a.cos(), c.y + r * a.sin())
    }).collect::<Vec<_>>())
}
/// The card for a mood: `square` for tiles, otherwise as tall Top Picks cards have it.
pub fn mood(d: &D, m: MoodOf, phase: f32, square: bool) {
    let (bg, color, ..) = mood_style(m);
    d.c.draw_rect(d.rect(), &fill(bg));
    let (w, h) = (d.w, d.h);
    let side = if square { w * 0.70 } else { (w * 0.84).min(h * 0.62) };
    let top = if square { (h - side) / 2.0 } else { h * 0.37 - side / 2.0 };
    emblem(&Pen { d, l: (w - side) / 2.0, t: top, side, color, width: d.dp * if square { 2.0 } else { 2.5 } }, m, phase);
}
fn emblem(p: &Pen, m: MoodOf, ph: f32) {
    use MoodOf::*;
    let c = p.d.c;
    let flat = |v: &[(f32, f32)], a: f32| p.path(&p.lines(v, false), a);
    match m {
        Energy => {
            let bolt = p.lines(&[(0.486, 0.123), (0.886, 0.123), (0.532, 0.509), (0.877, 0.509), (0.114, 0.895), (0.409, 0.614), (0.105, 0.614)], true);
            let t = (ph - 0.28) / 0.26;
            let flash = if (0.0..=1.0).contains(&t) { (PI * t).sin() } else { 0.0 };
            for (dx, a) in [(0.07, 0.55), (-0.05, 0.35)] {
                if flash <= 0.0 { break }
                c.save();
                c.translate((p.side * dx * flash, 0.0));
                p.path(&bolt, a * flash);
                c.restore();
            }
            p.path(&bolt, 1.0);
        }
        Relax => for (i, (cy, w, h)) in [(0.17, 0.44, 0.18), (0.38, 0.68, 0.28), (0.66, 0.84, 0.36)].into_iter().enumerate() {
            let sway = wave(ph, i as f32 * 0.22);
            let at = p.at(0.5 + 0.015 * sway, cy);
            p.turned(4.0 * sway, 1.0, at, || p.oval(at, w, h, 1.0));
        },
        FeelingBlue => {
            let mut b = PathBuilder::new();
            for k in 0..=320 {
                let t = k as f32 / 320.0;
                let a = PI + t * 5.5 * TAU;
                let at = p.at(0.5 + 0.38 * (1.0 - 0.72 * t) * a.cos(), 0.10 + 0.78 * t + 0.075 * (1.0 - 0.55 * t) * a.sin());
                if k == 0 { b.move_to(at); } else { b.line_to(at); }
            }
            let (from, to) = if ph < 0.35 { (0.0, 1.0) } else if ph < 0.8 { (ease((ph - 0.35) / 0.45), 1.0) } else { (0.0, ease((ph - 0.8) / 0.2)) };
            p.part(&b.detach(), from, to);
        }
        FeelGood => {
            let star = star4(p.mid(), p.side * 0.44, 0.06 / 0.44);
            p.turned(8.0 * wave(ph, 0.0), 0.9 + 0.1 * (0.5 + 0.5 * (TAU * ph).cos()), p.mid(), || p.path(&star, 1.0));
        }
        Focus => for i in 0..4 {
            let s = (i as f32 + 1.0 - ph) / 4.0;
            p.ring(p.mid(), 0.5 * s, edge_fade(s));
        },
        Heartbreak => {
            let (dash, gap) = (p.side * 0.075, p.side * 0.055);
            let mut paint = p.paint(1.0);
            paint.set_path_effect(PathEffect::dash(&[dash, gap], -ph * (dash + gap) * 2.0));
            c.draw_path(&heart(p), &paint);
        }
        Love => {
            let bump = |at: f32| (-((ph - at) / 0.06).powi(2)).exp();
            p.turned(0.0, 1.0 + 0.07 * (bump(0.15) + 0.7 * bump(0.38)), p.mid(), || p.path(&heart(p), 1.0));
        }
        AfterHours => {
            let (cx, cy, r) = (0.42, 0.52, 0.34);
            let round = |x, y, r| { let mut b = PathBuilder::new(); b.add_circle(p.at(x, y), p.side * r, PathDirection::CW); b.detach() };
            if let Some(moon) = round(cx, cy, r).op(&round(cx + r * 0.5, cy - r * 0.3, r * 0.88), PathOp::Difference) { p.path(&moon, 1.0) }
            for (i, (x, y, r)) in [(0.80, 0.22, 0.07), (0.86, 0.58, 0.05), (0.68, 0.82, 0.04)].into_iter().enumerate() {
                p.path(&star4(p.at(x, y), p.side * r, 0.12), 0.25 + 0.75 * (0.5 + 0.5 * wave(ph, i as f32 / 3.0)));
            }
        }
        AloneTime => for i in 0..4 {
            let s = (i as f32 + ph) / 4.0;
            p.oval(p.at(0.5, 0.55), s, 0.42 * s, edge_fade(s));
        },
        Chill => {
            c.save();
            c.clip_rect(Rect::new(p.l, p.t, p.x(1.0), p.y(1.0)), ClipOp::Intersect, true);
            for (row, y) in [0.32f32, 0.5, 0.68].into_iter().enumerate() {
                let pts: Vec<_> = (0..=80).map(|k| { let u = k as f32 / 80.0; (u, y + 0.05 * (TAU * (u / 0.33 - ph - row as f32 * 0.15)).sin()) }).collect();
                flat(&pts, 1.0);
            }
            c.restore();
        }
        Commuting => {
            p.line((0.06, 0.95), (0.44, 0.14), 1.0);
            p.line((0.94, 0.95), (0.56, 0.14), 1.0);
            p.line((0.15, 0.14), (0.85, 0.14), 1.0);
            for k in 0..5 {
                let u = (k as f32 / 5.0 + ph) % 1.0;
                let y = 0.18 + 0.77 * u * u;
                p.line((0.5, y), (0.5, (y + 0.02 + 0.08 * u).min(0.95)), edge_fade(u));
            }
        }
        EatingCooking => {
            let mut b = PathBuilder::new();
            arc(&mut b, Rect::new(p.x(0.12), p.y(0.25), p.x(0.88), p.y(0.95)), 0.0, 180.0, true);
            p.path(&b.detach(), 1.0);
            p.line((0.05, 0.6), (0.95, 0.6), 1.0);
            for (i, x) in [0.36f32, 0.5, 0.64].into_iter().enumerate() {
                let rise = (ph + i as f32 / 3.0) % 1.0;
                let pts: Vec<_> = (0..=30).map(|k| { let u = k as f32 / 30.0; (x + 0.035 * (TAU * (u * 1.2 + rise)).sin(), 0.5 - 0.3 * u - 0.1 * rise) }).collect();
                flat(&pts, (PI * rise).sin());
            }
        }
        Evening => {
            let sink = 0.1 * (0.5 - 0.5 * (TAU * ph).cos());
            p.above(0.62, || p.ring(p.at(0.5, 0.60 + sink), 0.26, 1.0));
            for (a, b, y) in [(0.04, 0.96, 0.62), (0.2, 0.8, 0.73), (0.36, 0.64, 0.84)] { p.line((a, y), (b, y), 1.0) }
        }
        Fitness => {
            let trace = p.lines(&[(0.0, 0.55), (0.28, 0.55), (0.36, 0.42), (0.44, 0.76), (0.52, 0.18), (0.6, 0.84), (0.67, 0.55), (1.0, 0.55)], false);
            p.path(&trace, 0.3);
            p.part(&trace, ph * 1.4 - 0.45, ph * 1.4);
        }
        Gaming => for (i, s) in [0.9f32, 0.62, 0.34].into_iter().enumerate() {
            p.turned(if i % 2 == 0 { 90.0 } else { -90.0 } * ph, 1.0, p.mid(), || {
                c.draw_rect(Rect::from_xywh(p.x(0.5 - s / 2.0), p.y(0.5 - s / 2.0), p.side * s, p.side * s), &p.paint(1.0));
            });
        },
        Home => {
            p.path(&p.lines(&[(0.5, 0.1), (0.94, 0.5), (0.82, 0.5), (0.82, 0.92), (0.18, 0.92), (0.18, 0.5), (0.06, 0.5)], true), 1.0);
            let r = |x, y, w, h| Rect::from_xywh(p.x(x), p.y(y), p.side * w, p.side * h);
            c.draw_rect(r(0.41, 0.66, 0.18, 0.26), &p.paint(1.0));
            c.draw_rect(r(0.27, 0.56, 0.1, 0.1), &fill(p.color.a(0.15 + 0.45 * (0.5 + 0.5 * wave(ph, 0.0)))));
            c.draw_rect(r(0.27, 0.56, 0.1, 0.1), &p.paint(1.0));
        }
        Morning => {
            let sun = p.at(0.5, 0.69 - 0.05 * (0.5 + 0.5 * wave(ph, 0.0)));
            p.above(0.72, || {
                p.ring(sun, 0.2, 1.0);
                for k in 0..9 {
                    let a = PI + (k as f32 + 0.5) * PI / 9.0 + ph * 0.35;
                    let at = |r: f32| Point::new(sun.x + p.side * r * a.cos(), sun.y + p.side * r * a.sin());
                    c.draw_line(at(0.28), at(0.38), &p.paint(1.0));
                }
            });
            p.line((0.04, 0.72), (0.96, 0.72), 1.0);
        }
        Motivation => for k in 0..3 {
            let u = (k as f32 / 3.0 + ph) % 1.0;
            let y = 0.82 - 0.66 * u;
            flat(&[(0.22, y + 0.17), (0.5, y), (0.78, y + 0.17)], (PI * u).sin());
        },
        Outdoors => {
            flat(&[(0.02, 0.86), (0.36, 0.36), (0.55, 0.62), (0.7, 0.44), (0.98, 0.86)], 1.0);
            p.line((0.02, 0.86), (0.98, 0.86), 1.0);
            p.ring(p.at(0.78 + 0.02 * wave(ph, 0.25), 0.2 + 0.02 * wave(ph, 0.0)), 0.09, 1.0);
        }
        Party => for (i, (x, y, r)) in [(0.24, 0.24, 0.14), (0.72, 0.18, 0.11), (0.52, 0.5, 0.17), (0.2, 0.72, 0.1), (0.8, 0.66, 0.13), (0.56, 0.88, 0.08)].into_iter().enumerate() {
            let spin = if i % 2 == 0 { 360.0 } else { -360.0 } * ph;
            p.turned(spin, 0.85 + 0.15 * wave(ph, i as f32 / 6.0), p.at(x, y), || p.path(&star5(p.at(x, y), p.side * r), 1.0));
        },
        Sleep => p.turned(0.0, 1.0 + 0.04 * wave(ph, 0.0), p.mid(), || {
            let mut b = PathBuilder::new();
            arc(&mut b, Rect::new(p.x(0.12), p.y(0.2), p.x(0.88), p.y(0.66)), 10.0, 160.0, true);
            p.path(&b.detach(), 1.0);
            for k in 0..5 {
                let a = (30.0 + k as f32 * 30.0f32).to_radians();
                let base = p.at(0.5 + 0.38 * a.cos(), 0.43 + 0.23 * a.sin());
                c.draw_line(base, Point::new(base.x + p.side * 0.08 * a.cos(), base.y + p.side * 0.1 * a.sin()), &p.paint(1.0));
            }
        }),
        Social => {
            let gap = 0.12 + 0.07 * wave(ph, 0.0);
            p.ring(p.at(0.5 - gap, 0.5), 0.27, 1.0);
            p.ring(p.at(0.5 + gap, 0.5), 0.27, 1.0);
        }
        Sports => {
            p.ring(p.mid(), 0.44, 1.0);
            let mut b = PathBuilder::new();
            b.add_circle(p.mid(), p.side * 0.44, PathDirection::CW);
            c.save();
            c.clip_path(&b.detach(), None, true);
            p.turned(ph * 360.0, 1.0, p.mid(), || for x in [-0.55, 0.55] { p.ring(p.at(0.5 + x, 0.5), 0.418, 1.0) });
            c.restore();
        }
        Summertime => {
            p.ring(p.mid(), 0.22, 1.0);
            p.turned(ph * 30.0, 1.0, p.mid(), || for k in 0..12 {
                let a = k as f32 * TAU / 12.0;
                p.line((0.5 + 0.31 * a.cos(), 0.5 + 0.31 * a.sin()), (0.5 + 0.46 * a.cos(), 0.5 + 0.46 * a.sin()), 1.0);
            });
        }
        Holiday => p.turned(ph * 60.0, 1.0, p.mid(), || for k in 0..6 {
            let a = k as f32 * TAU / 6.0;
            let at = |r: f32| (0.5 + r * a.cos(), 0.5 + r * a.sin());
            p.line((0.5, 0.5), at(0.46), 1.0);
            for r in [0.22, 0.34] {
                let b = at(r);
                for turn in [-0.785, 0.785] { p.line(b, (b.0 + 0.1 * (a + turn).cos(), b.1 + 0.1 * (a + turn).sin()), 1.0) }
            }
        }),
        Weekend => {
            p.ring(p.mid(), 0.46, 1.0);
            p.ring(p.mid(), 0.16, 1.0);
            c.draw_circle(p.mid(), p.side * 0.025, &fill(p.color));
            p.turned(ph * 360.0, 1.0, p.mid(), || for r in [0.36, 0.27] {
                let b = Rect::new(p.x(0.5 - r), p.y(0.5 - r), p.x(0.5 + r), p.y(0.5 + r));
                c.draw_arc(b, 200.0, 70.0, false, &p.paint(1.0));
                c.draw_arc(b, 20.0, 70.0, false, &p.paint(1.0));
            });
        }
        Wellbeing => {
            let open = 0.85 + 0.15 * wave(ph, 0.0);
            let base = p.at(0.5, 0.84);
            let mut b = PathBuilder::new();
            b.move_to(base).quad_to(p.at(0.66, 0.52), p.at(0.5, 0.14 + (1.0 - open) * 0.3)).quad_to(p.at(0.34, 0.52), base);
            let leaf = b.detach();
            for a in [-62.0, -31.0, 0.0, 31.0, 62.0] { p.turned(a * open, 1.0, base, || p.path(&leaf, 1.0)) }
        }
        Work => {
            let r = p.side * 0.03;
            c.draw_round_rect(Rect::from_xywh(p.x(0.16), p.y(0.18), p.side * 0.68, p.side * 0.48), r, r, &p.paint(1.0));
            for (a, b) in [((0.04, 0.78), (0.96, 0.78)), ((0.16, 0.66), (0.04, 0.78)), ((0.84, 0.66), (0.96, 0.78)), ((0.28, 0.36), (0.64, 0.36))] { p.line(a, b, 1.0) }
            let typed = 0.28 + 0.36 * (ph * 1.25).min(1.0);
            p.line((0.28, 0.48), (typed, 0.48), 1.0);
            if (ph * 4.0) as i32 % 2 == 0 { p.line((typed + 0.04, 0.43), (typed + 0.04, 0.53), 1.0) }
        }
    }
}
/// How the phone's Kotlin turns a name into a number, so a name keeps the colour it had there.
pub fn java_hash(s: &str) -> i32 { s.encode_utf16().fold(0i32, |h, c| h.wrapping_mul(31).wrapping_add(c as i32)) }
pub fn collage_colors(name: &str) -> (Color, Color, Color) {
    const ALL: [(u32, u32, u32); 6] = [(0x8F3F00, 0xFF6A0F, 0xFFC48A), (0x2D8A20, 0x4FD22C, 0xCBFFA3), (0x173E9E, 0x2F7BFF, 0xC0D8FF), (0x4A1E99, 0x8A4BFF, 0xDCC8FF), (0x0B6E6E, 0x14B8A6, 0xB5FFF3), (0x8E1426, 0xF0364F, 0xFFC4CC)];
    let (a, b, c) = ALL[java_hash(name).unsigned_abs() as usize % 6];
    (rgb(a), rgb(b), rgb(c))
}
