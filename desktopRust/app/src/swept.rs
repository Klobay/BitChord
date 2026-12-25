//! A line of lyrics lit up as it is sung: a sweep of light, words that lift, letters that swell and glow.
use bcore::lyrics::Line;
use kit::sk::{canvas::SaveLayerRec, Canvas, Paint, Rect};
use kit::*;
use std::cell::RefCell;
use std::ops::Range;
use std::rc::Rc;

/// How far the light goes over from sung to not.
const FEATHER: f32 = 30.0;
/// How high a sung word lifts.
const LIFT: f32 = 2.0;
const HEADROOM: f32 = 3.0;
pub const GLOW: f32 = 6.0;

/// One row of the text as it was broken, and where each of its letters begins. Letters count UTF-16 units.
struct Row { from: usize, to: usize, all: usize, left: f32, right: f32, top: f32, bottom: f32, xs: Vec<f32> }
/// Laid out text that can say where its letters are.
pub struct Shaped { pub laid: Rc<Laid>, rows: Vec<Row>, rtl: bool, em: f32 }
impl Shaped {
    fn new(laid: Rc<Laid>, rtl: bool, em: f32) -> Shaped {
        let p = laid.para.borrow();
        let mut top = 0.0;
        let rows = p.get_line_metrics().iter().map(|l| {
            let (from, to) = (l.start_index, l.end_excluding_whitespaces.max(l.start_index));
            let (left, right) = (l.left as f32, (l.left + l.width) as f32);
            let mut x = if rtl { right } else { left };
            let xs = (from..to).map(|i| {
                let boxes = p.get_rects_for_range(i..i + 1, sk::textlayout::RectHeightStyle::Max, sk::textlayout::RectWidthStyle::Tight);
                if let Some(b) = boxes.first().filter(|b| b.rect.width() > 0.0) { x = if rtl { b.rect.right } else { b.rect.left } }
                x
            }).collect();
            let row = Row { from, to, all: l.end_including_newline.max(l.end_index), left, right, top, bottom: top + l.height as f32, xs };
            top = row.bottom;
            row
        }).collect();
        drop(p);
        Shaped { laid, rows, rtl, em }
    }
    /// Where the letter `i` begins on a row, or the row's end past its last.
    fn x(&self, r: &Row, i: usize) -> f32 {
        let (first, last) = if self.rtl { (r.right, r.left) } else { (r.left, r.right) };
        if i <= r.from { return first }
        if i >= r.to { return last }
        r.xs[i - r.from].clamp(r.left, r.right.max(r.left))
    }
    fn row(&self, c: &Canvas, r: usize, p: &Paint) {
        for run in self.laid.runs.iter().filter(|run| run.line == r) { run.draw(c, 0.0, 0.0, p) }
    }
    /// The same, moved up by less than whole pixels. Letters are put on whole ones otherwise, and a slow rise
    /// would go in jerks; `at` is the canvas as it is when the row rests.
    fn risen(&self, c: &Canvas, r: usize, p: &Paint, at: &sk::Matrix, up: f32) {
        c.save();
        // Any slant at all, even one far too small to see, turns that off.
        c.skew((0.0, 1e-6));
        for run in self.laid.runs.iter().filter(|run| run.line == r) {
            let y = at.translate_y() + run.y * at.scale_y();
            run.draw(c, 0.0, (y.round() - y) / at.scale_y().max(0.01) - up, p);
        }
        c.restore();
    }
    /// The middle of a letter.
    pub fn middle(&self, i: usize) -> Option<(f32, f32)> {
        let r = self.rows.iter().find(|r| (r.from..r.to).contains(&i))?;
        Some(((self.x(r, i) + self.x(r, i + 1)) / 2.0, (r.top + r.bottom) / 2.0))
    }
    /// Where the light has come to on a row, `chars` letters into the text.
    fn light(&self, r: &Row, chars: f32, spans: &[Range<usize>]) -> f32 {
        if let Some(w) = spans.iter().find(|w| chars >= w.start as f32 && chars < w.end as f32) {
            if w.start >= r.from && w.end <= r.to {
                let (a, b) = (self.x(r, w.start), self.x(r, w.end));
                return a + (b - a) * (chars - w.start as f32) / (w.end - w.start) as f32;
            }
        }
        let i = (chars as usize).clamp(r.from, r.all.max(r.from));
        let (a, b) = (self.x(r, i), self.x(r, i + 1));
        a + (b - a) * (chars - i as f32)
    }
}
/// A stretch of a row drawn away from its place.
enum Piece {
    Slice { from: f32, to: f32, up: f32 },
    Letter { from: f32, to: f32, scale: f32, dx: f32, dy: f32 },
}

#[derive(Clone, Copy)]
pub struct Look {
    /// How bright what hasn't been sung is.
    pub dim: f32,
    pub glow: f32,
    pub feather: bool,
    pub rise: bool,
}

/// Draws the line at `now` with its first row's corner at the origin.
pub fn paint(d: &D, s: &Shaped, line: &Line, now: i64, look: Look) {
    // Nothing moves before its first word or once the last has settled.
    let now = now.clamp(line.moves_from() - 1, line.moves_until() + 1);
    let (c, dp) = (d.c, d.dp);
    let lifted = look.rise && line.is_lifted(now);
    let pieces: Vec<Vec<Piece>> = s.rows.iter().map(|r| if lifted { pieces(s, r, line, now, LIFT * dp, 0.0) } else { vec![] }).collect();
    let rows = |paint: &dyn Fn(&Row) -> Option<Paint>| {
        for (i, r) in s.rows.iter().enumerate() {
            let Some(p) = paint(r) else { continue };
            if pieces[i].is_empty() { s.row(c, i, &p) } else { for x in &pieces[i] { piece(s, c, i, r, x, &p, dp) } }
        }
    };
    if look.dim > 0.0 && look.dim < 1.0 || now < line.end() { rows(&|_| Some(fill(WHITE.a(look.dim)))) }
    if look.glow > 0.01 && line.is_growing(now) { glow(s, c, line, now, look.glow, dp) }
    if now >= line.end() { return rows(&|_| Some(fill(WHITE))) }
    if now <= line.at { return }
    let chars = line.sung(now);
    if chars <= 0.0 { return }
    let spans = line.sweeps();
    rows(&|r| {
        if chars <= r.from as f32 { return None }
        if chars >= r.all as f32 { return Some(fill(WHITE)) }
        let x = s.light(r, chars, &spans).clamp(r.left, r.right.max(r.left));
        let gone = if s.rtl { r.right - x } else { x - r.left };
        let soft = if look.feather { (FEATHER * dp).min(gone) } else { 0.0 }.max(0.5);
        let mut p = fill(WHITE);
        let end = if s.rtl { x - soft } else { x + soft };
        p.set_shader(gradient(Way::Linear((x, 0.0).into(), (end, 0.0).into()), &[(0.0, WHITE), (1.0, WHITE.a(0.0))]));
        Some(p)
    });
}
/// What of a row is out of its place; none when everything is in it. `least` is the least glow a letter must have.
fn pieces(s: &Shaped, r: &Row, line: &Line, now: i64, peak: f32, least: f32) -> Vec<Piece> {
    let mut out = vec![];
    let (mut at, mut edge) = (r.from, r.left);
    for (i, span) in line.spans().iter().enumerate() {
        let (start, end) = (span.start.max(r.from), span.end.min(r.to));
        if start >= end { continue }
        let held = line.grower(i).filter(|g| (g.start..=g.rests).contains(&now));
        let lift = line.lift(i, now);
        if held.is_none() && lift <= 0.01 { continue }
        let (from, to) = (s.x(r, start), s.x(r, end));
        if to <= from { continue }
        if start > at { out.push(Piece::Slice { from: edge, to: from, up: 0.0 }) }
        match held {
            Some(g) => {
                let fall = line.fall(i, now);
                for k in start..end {
                    let v = g.at(k - span.start, now);
                    let (from, to) = (s.x(r, k), s.x(r, k + 1));
                    if to > from && v.bloom >= least { out.push(Piece::Letter { from, to, scale: v.scale, dx: v.shift * s.em, dy: -v.rise * peak * fall }) }
                }
            }
            None => out.push(Piece::Slice { from, to, up: lift * peak }),
        }
        (at, edge) = (end, to);
    }
    if !out.is_empty() && at < r.to { out.push(Piece::Slice { from: edge, to: r.right, up: 0.0 }) }
    out
}
fn piece(s: &Shaped, c: &Canvas, i: usize, r: &Row, piece: &Piece, p: &Paint, dp: f32) {
    let room = 8.0 * dp;
    let rests = c.local_to_device_as_3x3();
    c.save();
    match *piece {
        Piece::Slice { from, to, up } => {
            // Whatever reaches out at the row's ends isn't cut.
            let (a, b) = (if from <= r.left { from - room } else { from }, if to >= r.right { to + room } else { to });
            c.clip_rect(Rect::new(a, r.top - room, b, r.bottom + room), None, true);
            if (up * rests.scale_y()).fract() == 0.0 { c.translate((0.0, -up)); s.row(c, i, p) } else { s.risen(c, i, p, &rests, up) }
        }
        Piece::Letter { from, to, scale, dx, dy } => {
            let over = (to - from) * (scale - 1.0) / 2.0;
            c.clip_rect(Rect::new(from - over + dx, r.top - LIFT * HEADROOM * dp, to + over + dx, r.bottom), None, true);
            let mid = ((from + to) / 2.0, (r.top + r.bottom) / 2.0);
            c.translate((dx + mid.0, dy + mid.1));
            c.scale((scale, scale));
            c.translate((-mid.0, -mid.1));
            s.risen(c, i, p, &rests, 0.0);
        }
    }
    c.restore();
}
/// The light around letters that are held.
fn glow(s: &Shaped, c: &Canvas, line: &Line, now: i64, alpha: f32, dp: f32) {
    let peak = LIFT * dp;
    let mut letters = vec![];
    for g in line.growing().iter().filter(|g| (g.start..=g.rests).contains(&now)) {
        let span = line.spans()[g.word].clone();
        let fall = line.fall(g.word, now);
        for (i, r) in s.rows.iter().enumerate() {
            for k in span.start.max(r.from)..span.end.min(r.to) {
                let v = g.at(k - span.start, now);
                let (from, to) = (s.x(r, k), s.x(r, k + 1));
                if v.bloom <= 0.01 || to <= from { continue }
                letters.push((i, v.bloom, Piece::Letter { from, to, scale: v.scale, dx: v.shift * s.em, dy: -v.rise * peak * fall }));
            }
        }
    }
    if letters.is_empty() { return }
    let mut around = Rect::new_empty();
    for (i, _, p) in &letters {
        let (Piece::Letter { from, to, .. } | Piece::Slice { from, to, .. }) = *p;
        let r = Rect::new(from, s.rows[*i].top, to, s.rows[*i].bottom);
        if around.is_empty() { around = r } else { around.join(r) }
    }
    let room = GLOW * 3.0 * dp;
    let mut p = Paint::default();
    p.set_alpha_f(alpha.min(1.0));
    let soft = sigma(GLOW * dp);
    p.set_image_filter(sk::image_filters::blur((soft, soft), sk::TileMode::Decal, None, None));
    c.save_layer(&SaveLayerRec::default().bounds(&around.with_outset((room, room))).paint(&p));
    for (i, bloom, x) in &letters { piece(s, c, *i, &s.rows[*i], x, &fill(WHITE.a(*bloom)), dp) }
    c.restore();
}

// ---- As a part of a page ----

#[derive(Clone, Copy)]
pub struct Voice {
    pub style: TS,
    pub now: i64,
    /// How bright all of it is, when it isn't timed by the word.
    pub lit: f32,
    pub look: Look,
    /// Room around the text, for its glow.
    pub room: f32,
    pub right: bool,
    /// Sparks rising from its letters, 0 to 1.
    pub sparks: Option<f32>,
}
pub type Held = Rc<RefCell<Option<Rc<Shaped>>>>;
/// Lays `text` out again only when it has to be.
pub fn shape(ui: &mut Ui, held: &Held, text: &str, style: TS, maxw: f32) -> Rc<Shaped> {
    let laid = ui.measure_text(text, style, maxw);
    let mut h = held.borrow_mut();
    if let Some(s) = h.as_ref().filter(|s| Rc::ptr_eq(&s.laid, &laid)) { return s.clone() }
    let s = Rc::new(Shaped::new(laid, style.rtl == Some(true), ui.px(style.size)));
    *h = Some(s.clone());
    s
}
#[track_caller]
pub fn voice(ui: &mut Ui, mods: M, line: &Rc<Line>, v: Voice) {
    let held: Held = ui.remember(|| Rc::new(RefCell::new(None))).get();
    let (h, l) = (held.clone(), line.clone());
    let measure: Measure = Rc::new(move |ui, _, con| {
        let room = 2.0 * ui.px(v.room);
        let s = shape(ui, &h, &l.text, v.style, con.maxw - room);
        (s.laid.w + room, s.laid.h + room)
    });
    let line = line.clone();
    ui.custom(mods.draw(move |d| {
        let Some(s) = held.borrow().clone() else { return };
        let room = v.room * d.dp;
        d.c.save();
        d.c.translate((if v.right { d.w - room - s.laid.w } else { room }, room));
        if line.by_word() { paint(d, &s, &line, v.now, v.look) } else { s.laid.draw_with(d.c, 0.0, 0.0, &fill(WHITE.a(v.lit))) }
        if let Some(t) = v.sparks.filter(|t| *t > 0.0 && *t < 1.0) { sparks(d, &s, t) }
        d.c.restore();
    }), measure, |_| {});
}
/// A few sparks rising off the letters as a translation arrives.
fn sparks(d: &D, s: &Shaped, t: f32) {
    let text = &s.laid.text;
    let mut seed = hash(text) | 1;
    let mut roll = || { seed ^= seed << 13; seed ^= seed >> 7; seed ^= seed << 17; (seed >> 40) as f32 / (1u64 << 24) as f32 };
    let mut at = 0;
    let mut letters: Vec<usize> = text.chars().filter_map(|c| { let i = at; at += c.len_utf16(); c.is_alphanumeric().then_some(i) }).collect();
    for i in 0..letters.len().min(18) {
        let k = i + (roll() * (letters.len() - i) as f32) as usize;
        letters.swap(i, k);
    }
    for &i in letters.iter().take(18) {
        let (drift, size) = (((roll() - 0.5) * 12.0, -(5.0 + roll() * 11.0)), 0.65 + roll() * 0.65);
        let Some((x, y)) = s.middle(i) else { continue };
        let t = ((t - 0.16 * i as f32 / at.max(1) as f32) / 0.84).clamp(0.0, 1.0);
        let seen = (std::f32::consts::PI * t).sin();
        let ease = 1.0 - (1.0 - t) * (1.0 - t);
        let (x, y) = (x + drift.0 * ease * d.dp, y + (drift.1 * ease + 3.0 * t * t) * d.dp);
        d.circle(x, y, size * 2.7 * d.dp, WHITE.a(seen * 0.07));
        d.circle(x, y, size * d.dp, WHITE.a(seen * 0.58));
    }
}
