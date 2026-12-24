//! Shows how two songs are put together: their waves over each other, and what is done to them.
use crate::cfg;
use crate::strings::*;
use crate::state::*;
use audio::engine::Mix;
use audio::ride;
use audio::study::Waves;
use bcore::model::*;
use kit::*;
use mix::{Analysis, Known, Style, Variant};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

const POPUP: Color = rgb(0x0D0D0D);
const FRAME: Color = rgb(0x3A9BDC);
const FADER: Color = rgb(0xF2C230);
const SOFT: Color = Color { a: 0.55, ..WHITE };
/// How much of each song is shown before and after the mix, next to its length, and where that puts the mix.
const AROUND: f32 = 0.24;
const FROM: f32 = AROUND / (1.0 + 2.0 * AROUND);
const TO: f32 = 1.0 - FROM;
const HIGH: f32 = 288.0;
const DECK: f32 = 110.0;
const TOP: f32 = 16.0;
const UNDER: f32 = 34.0;
const WAIT: f64 = 2.5;

enum Kept { Asked, Failed(f64), Here(Rc<Waves>) }
#[derive(Default)]
pub struct MixView {
    pub open: bool,
    since: Option<f64>,
    closed: f64,
    held: Option<(Arc<Mix>, bool)>,
    waves: HashMap<String, Kept>,
}
impl State {
    pub fn show_mix(&mut self) { (self.mix_view.open, self.mix_view.since) = (true, None) }
    pub fn mix_back(&mut self) -> bool { std::mem::take(&mut self.mix_view.open) }
    /// The wave of a part of a song, which is read if it isn't known yet; and whether it is being read.
    fn wave(&mut self, song: &Arc<Song>, from: f64, to: f64) -> (Option<Rc<Waves>>, bool) {
        let v = &mut self.mix_view;
        match v.waves.get(&song.id) {
            Some(Kept::Asked) => return (None, true),
            Some(Kept::Failed(t)) if self.now - t < 5.0 => return (None, false),
            Some(Kept::Here(w)) if w.from <= from.max(0.0) + 0.05 && w.to >= to - 0.05 => return (Some(w.clone()), false),
            _ => {}
        }
        let Some(study) = self.player.engine.study().cloned() else { return (None, false) };
        v.waves.insert(song.id.clone(), Kept::Asked);
        let (song, id) = (song.clone(), song.id.clone());
        self.tasks.run(move || study.waves(&song, (from - 3.0).max(0.0), to + 3.0).map_err(|e| bcore::log!("no wave of '{}': {e}", song.title)).ok(), move |st, w| {
            let kept = w.map_or(Kept::Failed(st.now), |w| Kept::Here(Rc::new(w)));
            st.mix_view.waves.insert(id, kept);
        });
        (None, true)
    }
}
/// One of the two songs, as it is shown.
struct Side { song: Arc<Song>, bpm: f64, key: String, seconds: f64, measuring: bool, reading: bool, wave: Option<Rc<Waves>>, from: f64, to: f64, colors: [Color; 3] }

pub fn mix_view(st: &mut State, ui: &mut Ui) {
    let now = ui.now;
    let up = st.full.up;
    let v = &mut st.mix_view;
    if !up { v.open = false }
    if v.open {
        let since = *v.since.get_or_insert(now);
        let mix = st.player.sound.mix.clone().filter(|m| cfg::AUTOMIX.on() && !m.plan.blocked);
        let live = st.player.sound.mixing;
        match mix {
            Some(m) if live => v.held = Some((m, true)),
            // Once a mix was looked at, it stays until this is closed.
            Some(m) if v.held.as_ref().is_none_or(|h| !h.1) => v.held = Some((m, false)),
            _ => {}
        }
        if v.held.is_none() {
            if now - since >= WAIT { v.open = false; st.notify(tr(s::AUTOMIX_OVERVIEW_UNAVAILABLE)) } else { ui.at_time(since + WAIT) }
        }
        st.mix_view.closed = now;
    } else if v.held.is_some() || !v.waves.is_empty() {
        if now - v.closed > 0.24 { v.held = None; v.waves.clear() } else { ui.at_time(v.closed + 0.25) }
    }
    let open = st.mix_view.open;
    let dim = ui.anim(if open { 1.0 } else { 0.0 }, tween(200.0));
    let c = ui.click_if(open);
    ui.stack(m().fill().bg(BLACK.a(0.6 * dim)).when(open, |m| m.tap_plain(&c)), Al::C, |ui| {
        let come = Tr::fade(tween(180.0)).and_scale(0.92, tween(220.0));
        ui.visible(open, m(), come, Tr::fade(tween(150.0)).and_scale(0.95, tween(150.0)), |ui| {
            let mods = m().max_w(480.0).fill_w().pad2(26.0, 0.0).clip(r(24.0));
            let mods = if cfg::REDUCE_BLUR.on() { mods.bg(POPUP) } else { mods.bg(POPUP.a(0.98)) };
            ui.col(mods.block().pad2(0.0, 14.0), Arr::Start, MID, |ui| content(st, ui));
        });
    });
    if c.clicked { st.mix_view.open = false }
}
fn content(st: &mut State, ui: &mut Ui) {
    let held = st.mix_view.held.clone();
    let live = held.as_ref().is_some_and(|h| h.1);
    let known = st.player.sound.known;
    let view = held.map(|(m, _)| sides(st, ui, &m, if live { (Known::Analysed, Known::Analysed) } else { known }));
    let busy = view.as_ref().is_none_or(|v| [&v.0, &v.1].iter().any(|s| s.measuring || s.reading));
    let sweep = if busy { ui.looped(1400.0, 60.0) } else { 0.0 };
    header(ui, view.as_ref().map(|v| &v.0), sweep);
    ui.gap_h(12.0);
    decks(st, ui, view.as_ref(), live, sweep);
    ui.gap_h(12.0);
    header(ui, view.as_ref().map(|v| &v.1), sweep);
}
fn sides(st: &mut State, ui: &mut Ui, m: &Mix, known: (Known, Known)) -> (Side, Side, Shown) {
    let p = &m.plan;
    let long = (p.to - p.from).max(0.5);
    let pad = long * AROUND as f64;
    let study = st.player.engine.study().cloned();
    let of = |id: &str| study.as_ref().and_then(|s| s.of(id)).filter(|a| a.usable());
    let (a, b) = (of(&m.out.id), of(&m.into.id));
    let mut side = |n: u32, song: &Arc<Song>, a: &Option<Arc<Analysis>>, seconds: f64, known: Known, from: f64, to: f64| {
        let (wave, reading) = if a.is_some() { st.wave(song, from, to) } else { (None, false) };
        let look = st.look(&song.art(ROW_ART)).map_or(PLAIN, |l| colors_of(&l.mesh));
        let fade = tween(900.0);
        let colors = ui.key((n, &song.id), |ui| look.map(|c| ui.anim_color(c, fade)));
        Side {
            song: song.clone(), bpm: a.as_ref().map_or(0.0, |a| a.bpm), key: a.as_ref().map_or(String::new(), |a| a.key.clone()),
            seconds: if seconds > 0.0 { seconds } else { a.as_ref().map_or(song.ms() as f64 / 1000.0, |a| a.duration) },
            measuring: matches!(known, Known::Waiting | Known::Analysing), reading, wave, from, to, colors,
        }
    };
    let out = side(0, &m.out, &a, m.seconds.0, known.0, p.from - pad, p.from + long + pad);
    let into = side(1, &m.into, &b, m.seconds.1, known.1, p.cue - pad * p.rate, p.cue + (long + pad) * p.rate);
    let beat = if a.is_some() { p.beat } else { 0.0 };
    let marks = if beat <= 0.0 { vec![] } else {
        let anchor = a.iter().flat_map(|a| &a.downbeats).copied().filter(|t| *t <= p.from).last().unwrap_or(p.from);
        let first = anchor + ((p.from - anchor) / beat).ceil() * beat;
        (0..).map(|i| first + i as f64 * beat).take_while(|t| *t <= p.from + long + 1e-6).map(|t| ((t - p.from) / long) as f32).collect()
    };
    let faders = (0..64).map(|i| ride::gains(p, i as f32 / 63.0)).map(|(o, i)| (o.clamp(0.0, 1.0), i.clamp(0.0, 1.0))).collect();
    let swap = match (p.style, p.variant) { (Style::Filter, Variant::BassHandoff) => true, (Style::EqualPower, _) => false, _ => p.bass_swap };
    let shown = Shown { long, beats: if beat > 0.0 { (long / beat).round() as u32 } else { 0 }, marks, faders, swap: ride::swaps_at(p).filter(|_| swap).map(|s| s as f32) };
    (out, into, shown)
}
struct Shown { long: f64, beats: u32, marks: Vec<f32>, faders: Vec<(f32, f32)>, swap: Option<f32> }

// ---- Above and below ----

fn sheen(w: f32, sweep: f32) -> sk::Shader {
    let band = w * 0.5;
    let x = -band + sweep * (w + band * 2.0);
    let (base, light) = (WHITE.a(0.08), WHITE.a(0.18));
    gradient(Way::Linear((x, 0.0).into(), (x + band, 0.0).into()), &[(0.0, base), (0.5, light), (1.0, base)]).unwrap()
}
fn waiting(ui: &mut Ui, mods: M, sweep: f32, corner: f32) {
    ui.space(mods.draw(move |d| { let mut p = d.paint(WHITE); p.set_shader(sheen(d.w, sweep)); d.c.draw_round_rect(d.rect(), corner * d.dp, corner * d.dp, &p); }));
}
fn header(ui: &mut Ui, s: Option<&Side>, sweep: f32) {
    let t = ui.theme.t.body_large.c(WHITE);
    ui.row(m().fill_w().pad2(14.0, 0.0), Arr::Start, MID, |ui| {
        match s {
            None => waiting(ui, m().size(46.0), sweep, 6.0),
            Some(s) => { let px = (46.0 * ui.dp).ceil() as u32; ui.image(m().size(46.0).clip(r(6.0)).bg(WHITE.a(0.08)), &s.song.art(ROW_ART), px as _, Fit::Crop); }
        }
        ui.gap_w(12.0);
        ui.col(m().weight(1.0), Arr::Start, START, |ui| match s {
            None => { waiting(ui, m().fill_wf(0.62).h(15.0), sweep, 4.0); ui.gap_h(7.0); waiting(ui, m().fill_wf(0.38).h(12.0), sweep, 4.0); }
            Some(s) => {
                ui.text(m(), s.song.title.as_str(), t.sz(16.0).w(600).one());
                ui.gap_h(3.0);
                ui.text(m(), s.song.artist.as_str(), t.sz(13.0).c(SOFT).one());
            }
        });
        ui.gap_w(12.0);
        let long = |s: &Side| { let n = s.seconds as i64; if n <= 0 { String::new() } else { format!("{:02}:{:02}", n / 60, n % 60) } };
        ui.col(m(), Arr::Start, END, |ui| match s.filter(|s| !s.measuring) {
            None => {
                waiting(ui, m().size2(48.0, 13.0), sweep, 4.0);
                ui.gap_h(6.0);
                ui.row(m(), Arr::Start, MID, |ui| {
                    waiting(ui, m().size2(24.0, 15.0), sweep, 4.0);
                    if let Some(s) = s.filter(|s| s.seconds > 0.0) { ui.gap_w(8.0); ui.text(m(), long(s), t.sz(13.0).c(SOFT)); }
                });
            }
            Some(s) => {
                if s.bpm > 0.0 { ui.text(m(), trf(s::MIX_VIEW_BPM, &[&(s.bpm.round() as i64)]), t.sz(13.0).w(500)); ui.gap_h(5.0) }
                ui.row(m(), Arr::Start, MID, |ui| {
                    if let Some((code, color)) = camelot(&s.key) {
                        ui.text(m().clip(r(4.0)).bg(color).pad2(5.0, 1.0), code, t.sz(11.0).w(700).c(rgb(0x151515)));
                        ui.gap_w(8.0);
                    }
                    ui.text(m(), long(s), t.sz(13.0).c(SOFT));
                });
            }
        });
    });
}

// ---- The waves ----

fn decks(st: &State, ui: &mut Ui, view: Option<&(Side, Side, Shown)>, live: bool, sweep: f32) {
    let done = st.player.sound.mixed;
    if live && st.player.moving() { ui.animate() }
    ui.stack(m().fill_w().h(HIGH), Al::TL, |ui| {
        ui.space(m().fill().draw(|d| { d.round(sk::Rect::new(d.w * FROM, 0.0, d.w * TO, d.h - 20.0 * d.dp), 14.0 * d.dp, rgb(0x1E1E1E).a(0.85)); }));
        for out in [true, false] {
            let part = view.map(|(a, b, v)| {
                let s = if out { a } else { b };
                (s.wave.clone(), s.measuring || s.reading, s.from, s.to, s.colors, v.marks.clone(), v.faders.iter().map(|f| if out { f.0 } else { f.1 }).collect::<Vec<f32>>(), v.swap)
            });
            let y = if out { TOP } else { HIGH - UNDER - DECK };
            ui.space(m().offset(0.0, y).fill_w().h(DECK).draw(move |d| deck(d, out, part.as_ref(), sweep)));
        }
        if live {
            ui.space(m().fill().draw(move |d| {
                let x = d.w * (FROM + (TO - FROM) * done);
                d.line((x, (TOP - 6.0) * d.dp), (x, d.h - (UNDER - 6.0) * d.dp), 1.5 * d.dp, false, WHITE.a(0.9));
            }));
        }
        ui.stack(m().at(Al::BC).clip(r(14.0)).bg(rgb(0x2A2A2A)).pad2(12.0, 6.0), Al::C, |ui| match view.filter(|v| !v.0.measuring && !v.1.measuring) {
            None => waiting(ui, m().size2(44.0, 13.0), sweep, 4.0),
            Some((_, _, v)) => {
                let bars = ((v.beats as f32 / 4.0).round() as i64).max(1);
                let said = if v.beats == 0 { trf(s::MIX_VIEW_SECONDS, &[&(v.long.round() as i64)]) } else if bars == 1 { tr(s::MIX_VIEW_ONE_BAR).to_string() } else { trf(s::MIX_VIEW_BARS, &[&bars]) };
                ui.text(m(), said, ui.theme.t.body_large.sz(13.0).w(500).c(WHITE));
            }
        });
    });
}
type Part = (Option<Rc<Waves>>, bool, f64, f64, [Color; 3], Vec<f32>, Vec<f32>, Option<f32>);
fn deck(d: &D, out: bool, part: Option<&Part>, sweep: f32) {
    let (w, h, dp) = (d.w, d.h, d.dp);
    let (left, right, mid) = (w * FROM, w * TO, h / 2.0);
    let half = mid * 0.86;
    let bar = |x: f32, wide: f32, tall: f32, c: Color| if tall > 0.3 { d.c.draw_rect(sk::Rect::new(x, mid - tall, x + wide, mid + tall), &d.paint(c)); };
    let skeleton = || {
        let mut p = d.paint(WHITE);
        p.set_shader(sheen(w, sweep));
        let mut x = 0.0;
        for i in 0.. {
            if x >= w { break }
            let i = i as f32;
            let tall = half * (0.22 + 0.5 * ((i * 0.37).sin() * (i * 0.113).cos()).abs());
            d.c.draw_round_rect(sk::Rect::new(x, mid - tall, x + 2.0 * dp, mid + tall), dp, dp, &p);
            x += 4.0 * dp;
        }
    };
    let faders = match part {
        None => { skeleton(); &[][..] }
        Some((wave, busy, from, to, colors, marks, faders, swap)) => {
            for (i, at) in marks.iter().enumerate() {
                let x = left + (right - left) * at;
                d.line((x, 0.0), (x, h), dp, false, WHITE.a(if i % 4 == 0 { 0.14 } else { 0.06 }));
            }
            if let Some(v) = wave {
                let per = w as f64 / (to - from);
                let step = (v.to - v.from) / v.bands[0].len() as f64;
                let column = (step * per) as f32;
                for i in 0..v.bands[0].len() {
                    let x = ((v.from + i as f64 * step - from) * per) as f32;
                    if x + column < 0.0 || x > w { continue }
                    let at = x + column / 2.0;
                    let inside = (left..=right).contains(&at);
                    let p = ((at - left) / (right - left)).clamp(0.0, 1.0);
                    let quiet = if out { at > right } else { at < left };
                    let a = if quiet { 0.32 } else if inside { 0.55 + 0.45 * faders[((p * (faders.len() - 1) as f32).round() as usize).min(faders.len() - 1)] } else { 1.0 };
                    let bass = swap.filter(|_| inside).is_none_or(|s| if out { p < s } else { p >= s });
                    for (b, c) in colors.iter().enumerate() { if b > 0 || bass { bar(x, column + 0.6, v.bands[b][i] * half, c.a(a)) } }
                }
            } else if *busy { skeleton() } else { d.line((0.0, mid), (w, mid), dp, false, colors[1].a(0.35)) }
            &faders[..]
        }
    };
    let mut p = stroke(FRAME, 2.5 * dp, false);
    p.set_stroke_join(sk::PaintJoin::Round);
    let path = |all: &[(f32, f32)]| { let mut b = sk::PathBuilder::new(); for (i, q) in all.iter().enumerate() { if i == 0 { b.move_to(*q); } else { b.line_to(*q); } } b.detach() };
    d.c.draw_path(&if out { path(&[(left, 0.0), (right, 0.0), (right, h)]) } else { path(&[(left, h), (left, 0.0), (right, 0.0)]) }, &p);
    if !faders.is_empty() {
        let line: Vec<(f32, f32)> = faders.iter().enumerate().map(|(i, v)| (left + (right - left) * i as f32 / (faders.len() - 1) as f32, h - (h - mid) * v)).collect();
        p.set_color4f(FADER, None);
        d.c.draw_path(&path(&line), &p);
    }
}

// ---- Colours ----

const PLAIN: [Color; 3] = [rgb(0x2E45E6), rgb(0xE08B35), rgb(0xF1DDC4)];
/// Colours for the low, middle and high notes that go with a cover's.
fn colors_of(all: &[Color]) -> [Color; 3] {
    let hsv: Vec<[f32; 3]> = all.iter().map(|c| to_hsv(*c)).collect();
    let Some(vivid) = hsv.iter().rev().max_by(|a, b| (a[1] * (0.4 + a[2])).total_cmp(&(b[1] * (0.4 + b[2])))) else { return PLAIN };
    if vivid[1] < 0.14 { return [rgb(0x7D7D86), rgb(0xB9B9C2), rgb(0xF2F2F5)] }
    let apart = |h: f32| { let d = (h - vivid[0]).abs() % 360.0; if d > 180.0 { 360.0 - d } else { d } };
    let other = hsv.iter().rev().filter(|c| !std::ptr::eq(*c, vivid) && c[1] >= 0.14).max_by(|a, b| (apart(a[0]) * a[1]).total_cmp(&(apart(b[0]) * b[1]))).filter(|c| apart(c[0]) >= 35.0).map_or((vivid[0] + 40.0) % 360.0, |c| c[0]);
    [from_hsv(vivid[0], vivid[1].clamp(0.55, 0.9), 0.88), from_hsv(other, 0.62, 0.95), from_hsv(vivid[0], 0.16, 1.0)]
}
fn to_hsv(c: Color) -> [f32; 3] {
    let (max, min) = (c.r.max(c.g).max(c.b), c.r.min(c.g).min(c.b));
    let d = max - min;
    let h = if d == 0.0 { 0.0 } else if max == c.r { 60.0 * (((c.g - c.b) / d) % 6.0) } else if max == c.g { 60.0 * ((c.b - c.r) / d + 2.0) } else { 60.0 * ((c.r - c.g) / d + 4.0) };
    [h.rem_euclid(360.0), if max == 0.0 { 0.0 } else { d / max }, max]
}
fn from_hsv(h: f32, s: f32, v: f32) -> Color {
    let f = |n: f32| { let k = (n + h / 60.0) % 6.0; v - v * s * k.min(4.0 - k).clamp(0.0, 1.0) };
    Color { r: f(5.0), g: f(3.0), b: f(1.0), a: 1.0 }
}
/// A key's place on the wheel DJs use, where neighbours go together, and a colour for it.
fn camelot(key: &str) -> Option<(String, Color)> {
    let key = key.trim().replace('#', "♯").replace('b', "♭");
    let (note, kind) = key.split_once(' ')?;
    let mut c = note.chars();
    let base = match c.next()?.to_ascii_uppercase() { 'C' => 0, 'D' => 2, 'E' => 4, 'F' => 5, 'G' => 7, 'A' => 9, 'B' => 11, _ => return None };
    let pitch = match (c.next(), c.next()) { (None, _) => base, (Some('♯'), None) => base + 1, (Some('♭'), None) => base + 11, _ => return None } % 12;
    let minor = match kind.to_lowercase().as_str() { "minor" => true, "major" => false, _ => return None };
    let n = if minor { [5, 12, 7, 2, 9, 4, 11, 6, 1, 8, 3, 10] } else { [8, 3, 10, 5, 12, 7, 2, 9, 4, 11, 6, 1] }[pitch];
    let hue = [165.0, 135.0, 100.0, 55.0, 30.0, 10.0, 345.0, 310.0, 280.0, 245.0, 215.0, 190.0][n - 1];
    Some((format!("{n}{}", if minor { "A" } else { "B" }), if minor { from_hsv(hue, 0.32, 0.93) } else { from_hsv(hue, 0.62, 0.9) }))
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn keys_have_their_places() {
        let code = |k| camelot(k).map(|c| c.0);
        assert_eq!([code("C major"), code("A minor"), code("F# minor"), code("E♭ major"), code("")], [Some("8B".into()), Some("8A".into()), Some("11A".into()), Some("5B".into()), None]);
        let c = from_hsv(210.0, 0.5, 0.8);
        let b = to_hsv(c);
        assert!((b[0] - 210.0).abs() < 0.1 && (b[1] - 0.5).abs() < 0.01 && (b[2] - 0.8).abs() < 0.01);
    }
}
