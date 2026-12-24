//! What is done to two songs while one becomes the other.
use crate::dsp::{Sweep, OFF_HZ, OPEN_HZ};
use mix::{Plan, Style, Variant};
use std::f32::consts::FRAC_PI_2;
use std::f64::consts::{PI, TAU};

fn rise(p: f32) -> f32 { (p.clamp(0.0, 1.0) * FRAC_PI_2).sin() }
fn fall(p: f32) -> f32 { (p.clamp(0.0, 1.0) * FRAC_PI_2).cos() }
/// From one frequency to another, as the ear hears it.
fn glide(from: f64, to: f64, amount: f64) -> f64 { from * (to / from).powf(amount.clamp(0.0, 1.0)) }
const OPEN: f64 = OPEN_HZ as f64;
const OFF: f64 = OFF_HZ as f64;
/// Takes the bass away, below 200 Hz.
fn bass(amount: f64) -> f64 { glide(OFF, 200.0, amount) }
fn entry(p: f64, amount: f64, top: f64, by: f64) -> f64 { glide(OFF, top, amount * (1.0 - p / by).clamp(0.0, 1.0).powf(0.35)) }
fn on_beat(plan: &Plan, at: f64) -> f64 {
    let n = plan.beats as f64;
    if n < 2.0 { return at.clamp(0.05, 0.95) }
    ((at * n).round_ties_even() / n).clamp(1.0 / n, 1.0 - 1.0 / n)
}
fn on_bar(plan: &Plan, at: f64) -> f64 {
    let n = plan.beats as f64;
    if n >= 8.0 { ((at * n / 4.0).round_ties_even() * 4.0 / n).clamp(4.0 / n, 1.0 - 4.0 / n) } else { on_beat(plan, at) }
}
fn swap_at(plan: &Plan) -> f64 { on_bar(plan, if plan.variant == Variant::Sweep { 0.5 } else { 0.43 }) }
/// How far the bass has gone over to the new song.
fn handed(plan: &Plan, p: f64, at: f64) -> f64 {
    let width = if plan.beats >= 2 { 0.5 / plan.beats as f64 } else { 0.2 };
    ((p - (at - width)) / width).clamp(0.0, 1.0)
}
/// When the new song counts as the one playing.
pub fn hand_over_at(plan: &Plan) -> f64 { if plan.style == Style::Blend && plan.bass_swap { on_beat(plan, plan.bass_at) } else { 0.5 } }
/// When the bass goes over to the new song, if it does so at once.
pub fn swaps_at(plan: &Plan) -> Option<f64> {
    match plan.style { Style::Blend if plan.bass_swap => Some(on_beat(plan, plan.bass_at)), Style::Filter => Some(swap_at(plan)), _ => None }
}
/// How loud each song is, `p` of the way.
pub fn gains(plan: &Plan, p: f32) -> (f32, f32) {
    let p = p.clamp(0.0, 1.0);
    let (out, into) = match (plan.style, plan.variant) {
        (Style::Blend, _) if plan.bass_swap => { let s = on_beat(plan, plan.bass_at) as f32; (if p <= s { 1.0 } else { fall((p - s) / (1.0 - s)) }, rise(p).max(rise(p / s))) }
        (Style::Filter, Variant::BassHandoff) => { let s = swap_at(plan) as f32; (if p <= s { 1.0 } else { fall((p - s) / (1.0 - s)) }, rise(p / s)) }
        (Style::Filter, Variant::Sweep) => (fall(p.powf(1.6)), rise(p.powf(0.8))),
        _ => (fall(p), rise(p)),
    };
    let clash = plan.vocals.clamp(0.0, 1.0) as f32;
    (out + (fall(p.powf(0.65)) - out) * clash, into + (rise(p.powf(1.65)) - into) * clash)
}
/// Points the filters of both songs.
pub fn aim(plan: &Plan, p: f64, out: &mut Sweep, into: &mut Sweep) {
    let clash = plan.vocals.clamp(0.0, 1.0);
    let mut set = |o: (f64, f64), i: f64| { out.aim(o.0 as f32, o.1 as f32); into.aim(OPEN_HZ, i as f32) };
    match plan.style {
        Style::Filter if plan.variant == Variant::BassHandoff => {
            let s = swap_at(plan);
            let h = handed(plan, p, s);
            let tone = glide(OPEN, 1600.0, ((p - s) / (1.0 - s)).clamp(0.0, 1.0).powf(0.8)).min(glide(OPEN, 1600.0, clash * p.powf(0.55)));
            set((tone, bass(h)), bass(1.0 - h).max(entry(p, 1.0, glide(900.0, 2400.0, clash), on_bar(plan, 0.6 + 0.18 * clash))));
        }
        Style::Filter => {
            let sweep = plan.sweep.clamp(0.0, 1.0);
            if sweep <= 0.0 { return set((OPEN, OFF), OFF) }
            let h = handed(plan, p, swap_at(plan));
            let tone = glide(glide(OPEN, 7000.0, sweep), glide(OPEN, 300.0, sweep), p.powf(0.75));
            set((tone, bass(h)), bass(1.0 - h).max(entry(p, sweep, glide(1200.0, 2400.0, clash), on_bar(plan, 0.6 + 0.18 * clash))));
        }
        Style::Blend if plan.bass_swap => {
            let h = handed(plan, p, on_beat(plan, plan.bass_at));
            let from = on_bar(plan, 0.3 - 0.18 * clash);
            let tone = glide(OPEN, glide(2200.0, 1100.0, clash), ((p - from) / (1.0 - from)).clamp(0.0, 1.0));
            set((tone, bass(h)), bass(1.0 - h).max(entry(p, 1.0, glide(520.0, 950.0, clash), on_bar(plan, 0.45 + 0.25 * clash))));
        }
        // Only voices are kept apart.
        _ if clash > 0.0 => set((glide(OPEN, glide(OPEN, 1600.0, clash), p.powf(0.75)), OFF), entry(p, clash, 700.0, 0.6)),
        _ => set((OPEN, OFF), OFF),
    }
}

// ── Things heard over the song that goes ──

/// The last beat again and again, quieter each time.
struct Roll { ring: Vec<f32>, at: usize, since: usize, held: bool }
impl Roll {
    fn new(seconds: f64, rate: u32) -> Roll { Roll { ring: vec![0.0; ((seconds * rate as f64 * 2.0) as usize).clamp(2, rate as usize * 2)], at: 0, since: 0, held: false } }
    fn next(&mut self, x: f32) -> f32 {
        let n = self.ring.len();
        let at = self.at;
        self.at = (at + 1) % n;
        if !self.held { self.ring[at] = x; return 0.0 }
        self.since += 1;
        self.ring[at] * 0.55f32.powi((self.since / n) as i32)
    }
}
/// A line of samples that is read before it is written.
struct Line { v: Vec<f32>, at: usize }
impl Line {
    fn new(n: usize) -> Line { Line { v: vec![0.0; n.max(1)], at: 0 } }
    fn get(&self) -> f32 { self.v[self.at] }
    fn put(&mut self, x: f32) { self.v[self.at] = x; self.at = (self.at + 1) % self.v.len() }
    /// What was written so many samples ago.
    fn ago(&self, n: usize) -> f32 { self.v[(self.at + self.v.len() - n) % self.v.len()] }
}
struct Reverb { combs: [[(Line, f32); 4]; 2], passes: [[Line; 2]; 2] }
impl Reverb {
    fn new(rate: u32) -> Reverb {
        let line = |n: i32| Line::new((n as f64 * rate as f64 / 44100.0) as usize);
        Reverb { combs: [(); 2].map(|_| [1557, 1617, 1491, 1422].map(|n| (line(n), 0.0))), passes: [(); 2].map(|_| [556, 441].map(line)) }
    }
    fn next(&mut self, c: usize, x: f32) -> f32 {
        let mut out = 0.0;
        for (line, kept) in &mut self.combs[c] {
            let b = line.get();
            *kept = b * 0.65 + *kept * 0.35;
            line.put(x + *kept * 0.8);
            out += b;
        }
        out *= 0.18;
        for line in &mut self.passes[c] {
            let b = line.get();
            line.put(out + b * 0.5);
            out = b - out;
        }
        out * 0.32
    }
}
#[derive(Clone, Copy, PartialEq, Debug)]
enum Kind { Flanger, Crush, Phaser, Vibrato, Stereo }
fn kind(p: &Plan) -> Kind {
    match p.bpm {
        b if b <= 0.0 => Kind::Flanger,
        _ if p.vocals >= 0.5 => Kind::Stereo,
        b if b >= 128.0 && p.vocals <= 0.15 => Kind::Crush,
        b if (p.next_bpm - b).abs() > 4.0 => Kind::Phaser,
        b if b < 95.0 => Kind::Vibrato,
        _ => Kind::Flanger,
    }
}
/// A colour put on the sound. `line` holds both channels, one sample after the other.
struct Texture { kind: Kind, rate: f64, line: Line, phase: f64, held: [f32; 2], count: u32, was: [(f32, f32); 2] }
impl Texture {
    fn new(kind: Kind, rate: u32) -> Texture {
        let r = rate as f64;
        let n = match kind { Kind::Flanger => ((0.005 * r) as usize + 1) * 2, Kind::Vibrato => (0.0045 * r) as usize * 2 + 2, Kind::Stereo => (0.012 * r) as usize * 2 + 2, _ => 1 };
        Texture { kind, rate: r, line: Line::new(n), phase: 0.0, held: [0.0; 2], count: 0, was: [(0.0, 0.0); 2] }
    }
    fn turn(&mut self, hz: f64) { self.phase += TAU * hz / self.rate; if self.phase > TAU { self.phase -= TAU } }
    fn back(&self, seconds: f64) -> usize { ((seconds * self.rate * 2.0) as usize).clamp(2, self.line.v.len() - 2) }
    fn next(&mut self, c: usize, x: f32) -> f32 {
        let side = c as f64 * PI / 2.0;
        match self.kind {
            Kind::Flanger => {
                let b = self.line.ago(self.back(0.0005 + 0.5 * (1.0 + (self.phase + side).sin()) * 0.0045));
                self.line.put(x + b * 0.6);
                self.turn(0.4);
                b * 0.7
            }
            Kind::Crush => {
                if self.count >= 6 { self.held[c] = x; self.count = 0 } else { self.count += 1 }
                ((self.held[c] * 4.0 + 0.5).floor() / 4.0).clamp(-1.0, 1.0) * 0.7
            }
            Kind::Phaser => {
                let a = (0.5 + 0.5 * (self.phase + side).sin()).clamp(0.02, 0.98);
                let (px, py) = self.was[c];
                let y = -a * x as f64 + px as f64 + a * py as f64;
                self.was[c] = (x, y as f32);
                self.turn(0.6);
                ((x as f64 - y) * 0.4) as f32
            }
            Kind::Vibrato => {
                let n = self.back(0.003 + (self.phase + side).sin() * 0.0015);
                let b = self.line.ago(n);
                self.line.put(x);
                self.turn(5.5);
                b * 0.7
            }
            Kind::Stereo => {
                let b = self.line.ago(self.back(0.012));
                self.line.put(x);
                let swing = self.phase.sin().abs() as f32;
                self.turn(0.35);
                (x * 0.35 + b * 0.35) * (1.0 + 0.5 * swing) * 0.6
            }
        }
    }
}
/// One song going over into the next.
pub struct Ride { pub plan: Plan, out: Sweep, into: Sweep, roll: Option<Roll>, wet: Option<(Reverb, Texture)>, /** Frames of the mix, of the mix and what rings after it, and done. */ pub fade: f64, pub whole: f64, pub done: f64 }
impl Ride {
    pub fn new(plan: Plan, rate: u32) -> Ride {
        let dj = plan.style != Style::EqualPower;
        let roll = (dj && plan.beat > 0.0 && plan.beats >= 4).then(|| Roll::new(plan.beat / if plan.beat < 0.4 { 2.0 } else { 1.0 }, rate));
        let tail = if roll.is_some() { 0.9 } else { 0.0 } + if dj { 2.0 } else { 0.0 };
        let fade = (plan.fade * rate as f64).max(1.0);
        Ride { out: Sweep::new(2, rate), into: Sweep::new(2, rate), roll, wet: dj.then(|| (Reverb::new(rate), Texture::new(kind(&plan), rate))), fade, whole: fade + tail * rate as f64, done: 0.0, plan }
    }
    /// How far it is. More than 1 while the last of it rings out.
    pub fn progress(&self) -> f64 { self.done / self.fade }
    pub fn over(&self) -> bool { self.done >= self.whole }
    /// Whether it is more than a plain fade.
    pub fn smart(&self) -> bool { self.plan.style != Style::EqualPower || self.plan.cue > 0.0 || self.plan.rate != 1.0 }
    /// Mixes the new song into the old one's sound.
    pub fn mix(&mut self, out: &mut [f32], into: &mut [f32]) {
        for (a, b) in out.chunks_mut(128).zip(into.chunks_mut(128)) {
            let p = self.progress() as f32;
            aim(&self.plan, p.min(1.0) as f64, &mut self.out, &mut self.into);
            for (s, x) in [(&mut self.out, &mut *a), (&mut self.into, &mut *b)] { s.advance(); s.process(x) }
            let (go, come) = gains(&self.plan, p);
            let trim = 1.0 / (go + come).max(1.0).sqrt();
            let ramp = |from: f32, send: f32| ((p - from) / (1.0 - from)).clamp(0.0, 1.0) * send;
            let (roll, reverb, texture) = (ramp(0.55, 0.5), ramp(0.5, 0.55), ramp(0.4, 0.4));
            if let Some(r) = &mut self.roll { r.held |= p >= 0.55 }
            for (i, (x, y)) in a.iter_mut().zip(b.iter()).enumerate() {
                let mut more = 0.0;
                if let Some(r) = &mut self.roll { more += r.next(*x) * roll }
                if let Some((r, t)) = &mut self.wet {
                    if reverb > 0.0 { more += r.next(i % 2, *x) * reverb }
                    if texture > 0.0 { more += t.next(i % 2, *x) * texture }
                }
                *x = (*x * go + *y * come + more) * trim;
            }
            self.done += a.len() as f64 / 2.0;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn tone(hz: f64, n: usize) -> Vec<f32> { (0..n * 2).map(|i| ((i / 2) as f64 * hz * TAU / 48000.0).sin() as f32 * 0.5).collect() }
    fn loud(v: &[f32]) -> f32 { (v.iter().map(|x| x * x).sum::<f32>() / v.len() as f32).sqrt() }
    fn blend() -> Plan { Plan { fade: 8.0, beats: 16, beat: 0.5, bass_swap: true, bass_at: 0.7, style: Style::Blend, bpm: 120.0, next_bpm: 120.0, ..Default::default() } }
    #[test]
    fn begins_with_one_and_ends_with_the_other() {
        for plan in [blend(), Plan { style: Style::Filter, sweep: 1.0, ..blend() }, Plan { style: Style::Filter, sweep: 1.0, variant: Variant::BassHandoff, vocals: 0.6, ..blend() }, Plan { fade: 8.0, ..Default::default() }] {
            assert_eq!(gains(&plan, 0.0).1, 0.0);
            assert!((gains(&plan, 0.0).0 - 1.0).abs() < 1e-6);
            let (o, i) = gains(&plan, 1.0);
            assert!(o.abs() < 1e-6 && (i - 1.0).abs() < 1e-6, "{plan:?}");
        }
        assert_eq!(hand_over_at(&blend()), 0.6875);
        assert_eq!(hand_over_at(&Plan::default()), 0.5);
    }
    #[test]
    fn the_bass_is_only_ever_one_songs() {
        let plan = blend();
        for p in [0.0, 0.3, 0.6, 0.65] { let (mut a, mut b) = (Sweep::new(2, 48000), Sweep::new(2, 48000)); aim(&plan, p, &mut a, &mut b); assert_eq!(a.goal().1, OFF_HZ); assert!(b.goal().1 >= 199.0, "{p}") }
        let (mut a, mut b) = (Sweep::new(2, 48000), Sweep::new(2, 48000));
        aim(&plan, 0.8, &mut a, &mut b);
        assert!(a.goal().1 >= 199.0 && b.goal().1 == OFF_HZ && a.goal().0 < 9000.0);
    }
    #[test]
    fn never_blows_up_and_ends_clean() {
        for (bpm, next, vocals) in [(0.0, 0.0, 0.0), (130.0, 130.0, 0.0), (110.0, 118.0, 0.2), (90.0, 90.0, 0.0), (120.0, 120.0, 0.8)] {
            let mut r = Ride::new(Plan { fade: 2.0, bpm, next_bpm: next, vocals, ..blend() }, 48000);
            let mut last = vec![];
            while !r.over() {
                let n = 1024;
                let mut a = if r.progress() < 1.0 { tone(220.0, n) } else { vec![0.0; n * 2] };
                r.mix(&mut a, &mut tone(330.0, n));
                assert!(a.iter().all(|x| x.is_finite() && x.abs() < 1.6), "{:?}", kind(&r.plan));
                last = a;
            }
            assert!((loud(&last) - 0.3535).abs() < 0.03, "{} {:?}", loud(&last), kind(&r.plan));
        }
    }
}
