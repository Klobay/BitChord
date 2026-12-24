//! What is done to the samples between the decoder and the sound card.
//! Every processor works on interleaved floats and gives the same result however the samples are cut into blocks.
use std::f32::consts::PI;

/// A block as long as asked for, kept between calls so nothing is allocated while playing.
fn grown(v: &mut Vec<f32>, n: usize) { if v.len() < n { v.resize(n.max(v.len() * 2), 0.0) } }

// ── Speed ──

/// Plays faster or slower at the same pitch, by laying windows over each other where they fit best.
pub struct Speed {
    pub speed: f32,
    ch: usize,
    hop: usize,
    search: usize,
    pending: Vec<f32>,
    tail: Vec<f32>,
    has_tail: bool,
    from: usize,
    join: isize,
    offset: isize,
    engaged: bool,
}
impl Speed {
    pub fn new(ch: usize, rate: u32) -> Speed {
        let hop = ((rate as f32 * 0.028).round() as usize).max(64);
        Speed { speed: 1.0, ch, hop, search: ((rate as f32 * 0.007).round() as usize).max(16), pending: vec![], tail: vec![0.0; hop * ch], has_tail: false, from: 0, join: 0, offset: 0, engaged: false }
    }
    /// False when `input` is to be played as it is.
    pub fn process(&mut self, input: &[f32], out: &mut Vec<f32>) -> bool {
        if (self.speed - 1.0).abs() < 0.001 && !self.engaged { return false }
        self.engaged = true;
        self.pending.extend_from_slice(input);
        out.clear();
        let advance = ((self.hop as f32 * self.speed).round() as usize).max(1);
        let frames = self.pending.len() / self.ch;
        let mut read = self.from;
        while frames >= read + 2 * self.hop + 2 * self.search {
            self.window(read, out);
            read += advance;
        }
        let keep = if self.has_tail { self.join + self.hop as isize } else { read as isize };
        let drop = (read as isize - self.search as isize).min(keep).max(0) as usize;
        self.pending.drain(..drop * self.ch);
        self.from = read - drop;
        self.join -= drop as isize;
        true
    }
    /// What is left, once there is no more to come.
    pub fn drain(&mut self, out: &mut Vec<f32>) {
        let from = if self.has_tail { (self.join + self.hop as isize).max(0) as usize } else { self.from };
        out.clear();
        out.extend_from_slice(self.pending.get(from * self.ch..).unwrap_or(&[]));
        self.reset();
    }
    fn window(&mut self, read: usize, out: &mut Vec<f32>) {
        let at = if self.has_tail { (read as isize + self.best(read)).max(0) as usize } else { read };
        self.join = at as isize;
        let (hop, ch) = (self.hop, self.ch);
        let new = &self.pending[at * ch..(at + 2 * hop) * ch];
        if self.has_tail {
            for f in 0..hop {
                let w = f as f32 / hop as f32;
                for c in 0..ch { let i = f * ch + c; out.push(self.tail[i] * (1.0 - w) + new[i] * w) }
            }
        } else { out.extend_from_slice(&new[..hop * ch]) }
        self.tail.copy_from_slice(&new[hop * ch..]);
        self.has_tail = true;
        self.offset = at as isize - read as isize;
    }
    fn best(&self, from: usize) -> isize {
        let s = self.search as isize;
        let mut best = self.offset.clamp(-s, s);
        let mut score = self.score(from as isize + best);
        for o in -s..=s {
            if o == best { continue }
            let c = self.score(from as isize + o);
            if c > score + 0.001 * score.abs() { score = c; best = o }
        }
        best
    }
    fn score(&self, start: isize) -> f32 {
        let ch = self.ch;
        if start < 0 { return f32::NEG_INFINITY }
        let Some(p) = self.pending.get(start as usize * ch..(start as usize + self.hop) * ch) else { return f32::NEG_INFINITY };
        let (mut dot, mut energy) = (0.0f32, 0.0f32);
        for (a, b) in self.tail.chunks_exact(ch).zip(p.chunks_exact(ch)).step_by(4) {
            let (t, p): (f32, f32) = (a.iter().sum(), b.iter().sum());
            dot += t * p;
            energy += p * p;
        }
        dot / (energy + 1e-9).sqrt()
    }
    pub fn reset(&mut self) {
        self.pending.clear();
        (self.has_tail, self.engaged, self.from, self.join, self.offset) = (false, false, 0, 0, 0);
    }
}
/// A song played a little faster, with what is ready kept until it is wanted.
pub struct Tempo { inner: Speed, ready: Vec<f32>, start: usize, scratch: Vec<f32> }
impl Tempo {
    pub fn new(ch: usize, rate: u32) -> Tempo { Tempo { inner: Speed::new(ch, rate), ready: vec![], start: 0, scratch: vec![] } }
    pub fn set(&mut self, speed: f32) { self.inner.speed = speed.clamp(1.0, 1.1) }
    pub fn available(&self) -> usize { self.ready.len() - self.start }
    pub fn push(&mut self, s: &[f32]) {
        let mut out = std::mem::take(&mut self.scratch);
        if self.inner.process(s, &mut out) { self.ready.extend_from_slice(&out) } else { self.ready.extend_from_slice(s) }
        self.scratch = out;
    }
    pub fn finish(&mut self) {
        let mut out = std::mem::take(&mut self.scratch);
        self.inner.drain(&mut out);
        self.ready.extend_from_slice(&out);
        self.scratch = out;
    }
    pub fn take(&mut self, n: usize, out: &mut Vec<f32>) {
        let n = n.min(self.available());
        out.clear();
        out.extend_from_slice(&self.ready[self.start..self.start + n]);
        self.start += n;
        if self.start == self.ready.len() { self.ready.clear(); self.start = 0 }
        else if self.start > 1 << 16 { self.ready.drain(..self.start); self.start = 0 }
    }
}

// ── Sample rate ──

pub struct Converter { pub from: u32, pub to: u32, ch: usize, step: f64, reach: usize, table: Vec<f32>, held: Vec<f32>, at: f64 }
impl Converter {
    const FINE: f64 = 512.0;
    pub fn new(from: u32, to: u32, ch: usize) -> Converter {
        use std::f64::consts::PI;
        let cutoff = (to as f64 / from as f64).min(1.0) * 0.95;
        let reach = 24.0 / cutoff;
        let table = (0..(reach * Self::FINE) as usize + 2).map(|i| {
            let x = i as f64 / Self::FINE;
            if x >= reach { return 0.0 }
            let arg = PI * cutoff * x;
            let sinc = if x == 0.0 { 1.0 } else { arg.sin() / arg };
            (cutoff * sinc * (0.42 + 0.5 * (PI * x / reach).cos() + 0.08 * (2.0 * PI * x / reach).cos())) as f32
        }).collect();
        let r = reach.ceil() as usize;
        Converter { from, to, ch, step: from as f64 / to as f64, reach: r, table, held: vec![0.0; r * ch], at: r as f64 }
    }
    pub fn process(&mut self, input: &[f32], out: &mut Vec<f32>) {
        self.held.extend_from_slice(input);
        out.clear();
        let (frames, ch) = (self.held.len() / self.ch, self.ch);
        while self.at as usize + self.reach < frames {
            let centre = self.at as usize;
            let part = self.at - centre as f64;
            let base = out.len();
            out.resize(base + ch, 0.0);
            for k in centre + 1 - self.reach..=centre + self.reach {
                let x = (part - (k as f64 - centre as f64)).abs() * Self::FINE;
                let i = x as usize;
                if i + 1 >= self.table.len() { continue }
                let w = self.table[i] + (self.table[i + 1] - self.table[i]) * (x - i as f64) as f32;
                for c in 0..ch { out[base + c] += self.held[k * ch + c] * w }
            }
            self.at += self.step;
        }
        let keep = (self.at as usize).saturating_sub(self.reach);
        self.held.drain(..keep * ch);
        self.at -= keep as f64;
    }
}

// ── Width ──

/// Wider stereo, with a little of each side in the other ear.
pub struct Spatial { left: Vec<f32>, right: Vec<f32>, i: usize, low: [f32; 2], applies: bool }
impl Spatial {
    pub fn new(ch: usize, rate: u32) -> Spatial {
        let n = ((rate as f32 * 0.015).round() as usize).max(1);
        Spatial { left: vec![0.0; n], right: vec![0.0; n], i: 0, low: [0.0; 2], applies: ch == 2 }
    }
    pub fn process(&mut self, s: &mut [f32]) {
        if !self.applies { return }
        for f in s.chunks_exact_mut(2) {
            let (l, r) = (f[0], f[1]);
            let (mid, side) = ((l + r) * 0.5, (l - r) * 0.5 * 2.5);
            self.low[0] += 0.3 * (self.right[self.i] - self.low[0]);
            self.low[1] += 0.3 * (self.left[self.i] - self.low[1]);
            (self.left[self.i], self.right[self.i]) = (l, r);
            self.i = (self.i + 1) % self.left.len();
            f[0] = (mid + side + self.low[0] * 0.2) * 0.82;
            f[1] = (mid - side + self.low[1] * 0.2) * 0.82;
        }
    }
    pub fn reset(&mut self) { self.left.fill(0.0); self.right.fill(0.0); self.i = 0; self.low = [0.0; 2] }
}

// ── Silence ──

/// Leaves out silences longer than a second, all but a little at each end.
pub struct Silence { ch: usize, least: usize, kept: usize, pending: Vec<f32>, tail: Vec<f32>, tail_frames: usize, tail_at: usize, skipping: bool, pub skipped: u64 }
impl Silence {
    const QUIET: f32 = 1024.0 / 32768.0;
    pub fn new(ch: usize, rate: u32) -> Silence {
        let kept = (rate as usize / 10).max(1);
        Silence { ch, least: rate as usize, kept, pending: vec![], tail: vec![0.0; kept * ch], tail_frames: 0, tail_at: 0, skipping: false, skipped: 0 }
    }
    pub fn process(&mut self, s: &[f32], out: &mut Vec<f32>) {
        let ch = self.ch;
        out.clear();
        for f in s.chunks_exact(ch) {
            if f.iter().all(|x| x.abs() <= Self::QUIET) {
                if self.skipping {
                    self.tail[self.tail_at * ch..][..ch].copy_from_slice(f);
                    self.tail_at = (self.tail_at + 1) % self.kept;
                    self.tail_frames = (self.tail_frames + 1).min(self.kept);
                    self.skipped += 1;
                } else {
                    self.pending.extend_from_slice(f);
                    let n = self.pending.len() / ch;
                    if n >= self.least {
                        out.extend(self.pending[..self.kept * ch].iter().map(|x| x * 0.1));
                        self.skipped += (n - self.kept) as u64;
                        self.pending.clear();
                        (self.tail_frames, self.tail_at, self.skipping) = (0, 0, true);
                    }
                }
            } else {
                if self.skipping && self.tail_frames > 0 {
                    let from = if self.tail_frames < self.kept { 0 } else { self.tail_at };
                    for i in 0..self.tail_frames {
                        let at = (from + i) % self.kept * ch;
                        out.extend(self.tail[at..at + ch].iter().map(|x| x * 0.1));
                    }
                    // They are heard after all.
                    self.skipped = self.skipped.saturating_sub(self.tail_frames as u64);
                    (self.tail_frames, self.tail_at) = (0, 0);
                } else { out.extend_from_slice(&self.pending) }
                self.pending.clear();
                self.skipping = false;
                out.extend_from_slice(f);
            }
        }
    }
    pub fn held(&self) -> bool { !self.pending.is_empty() || self.skipping }
    pub fn reset(&mut self) { self.pending.clear(); (self.tail_frames, self.tail_at, self.skipping, self.skipped) = (0, 0, false, 0) }
}

// ── Equaliser ──

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Band { Bell, Low, High }
pub const SLOTS: usize = 10;
pub const BANDS_HZ: [f32; 7] = [60.0, 150.0, 400.0, 1000.0, 2500.0, 6000.0, 14000.0];
pub const RANGE_DB: f32 = 12.0;
pub const TONE_STEPS: i32 = 5;
const LAYOUT: [(Band, f32); SLOTS] = [
    (Band::Low, 60.0), (Band::Bell, 150.0), (Band::Bell, 400.0), (Band::Bell, 1000.0), (Band::Bell, 2500.0), (Band::Bell, 6000.0), (Band::High, 14000.0),
    (Band::Low, 250.0), (Band::Bell, 1000.0), (Band::High, 4000.0),
];
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Curve { pub gains: [f32; SLOTS], pub qs: [f32; SLOTS], pub preamp: f32 }
impl Curve {
    pub const FLAT: Curve = Curve { gains: [0.0; SLOTS], qs: [0.707; SLOTS], preamp: 0.0 };
    fn of(gains: [f32; SLOTS], qs: [f32; SLOTS]) -> Curve {
        let mut c = Curve { gains, qs, preamp: 0.0 };
        let peak = (0..96).map(|p| c.at((20.0 * 1000f64.powf(p as f64 / 95.0)) as f32)).fold(0.0, f32::max);
        c.preamp = -peak * 0.5;
        c
    }
    /// How much louder, in decibels, a tone comes out.
    pub fn at(&self, hz: f32) -> f32 { (0..SLOTS).map(|i| section_db(LAYOUT[i], self.gains[i], self.qs[i], hz)).sum() }
    pub fn manual(bands: &[f32]) -> Curve {
        let mut c = Curve::FLAT;
        for i in 0..BANDS_HZ.len() {
            c.gains[i] = bands.get(i).copied().unwrap_or(0.0).clamp(-RANGE_DB, RANGE_DB);
            c.qs[i] = 1.0;
        }
        Curve::of(c.gains, c.qs)
    }
    pub fn tone(x: i32, y: i32, focused: bool) -> Curve {
        let mut c = Curve::FLAT;
        let db = |v: i32| v.clamp(-TONE_STEPS, TONE_STEPS) as f32 * 1.2;
        (c.gains[7], c.gains[8], c.gains[9]) = (-db(x), db(y), db(x));
        let (shelf, bell) = if focused { (0.9, 2.2) } else { (0.5, 0.7) };
        (c.qs[7], c.qs[8], c.qs[9]) = (shelf, bell, shelf);
        Curve::of(c.gains, c.qs)
    }
}
fn section_db((kind, f): (Band, f32), gain: f32, q: f32, hz: f32) -> f32 {
    if gain.abs() < 0.01 { return 0.0 }
    let a = 10f64.powf(gain as f64 / 40.0);
    let x2 = (hz as f64 / f as f64).powi(2);
    let qq = (q * q) as f64;
    let common = x2 * a / qq;
    let m = match kind {
        Band::Bell => { let flat = (1.0 - x2).powi(2); ((flat + x2 * a * a / qq) / (flat + x2 / (a * a * qq))).sqrt() }
        Band::Low => a * (((a - x2).powi(2) + common) / ((1.0 - a * x2).powi(2) + common)).sqrt(),
        Band::High => a * (((1.0 - a * x2).powi(2) + common) / ((a - x2).powi(2) + common)).sqrt(),
    };
    (20.0 * m.log10()) as f32
}
/// Holds peaks just under full scale.
struct Limiter { release: f32, gain: f32 }
impl Limiter {
    fn new(rate: u32) -> Limiter { Limiter { release: (1.0 - (-1.0 / (0.1 * rate.max(1) as f64)).exp()) as f32, gain: 1.0 } }
    fn gain_for(&mut self, peak: f32) -> f32 {
        let want = if peak > 0.985 { 0.985 / peak } else { 1.0 };
        self.gain = if want < self.gain { want } else { self.gain + (want - self.gain) * self.release };
        self.gain
    }
}
#[derive(Clone, Copy, PartialEq)]
pub struct Tuning { pub curve: Curve, pub balance: f32 }
impl Tuning {
    pub const OFF: Tuning = Tuning { curve: Curve::FLAT, balance: 0.0 };
    fn flat(&self) -> bool { self.balance.abs() < 0.0005 && self.curve.preamp.abs() < 0.01 && self.curve.gains.iter().all(|g| g.abs() < 0.01) }
}
#[derive(Clone, Copy, Default)]
struct Section { a: [f32; 3], mix: [f32; 3] }
pub struct Equaliser { ch: usize, rate: u32, now: Tuning, sections: [Section; SLOTS], running: [bool; SLOTS], state: Vec<[f32; 2]>, limiter: Limiter }
impl Equaliser {
    pub fn new(ch: usize, rate: u32, t: &Tuning) -> Equaliser {
        Equaliser { ch, rate, now: *t, sections: Default::default(), running: [false; SLOTS], state: vec![[0.0; 2]; ch * SLOTS], limiter: Limiter::new(rate) }
    }
    pub fn reset(&mut self, t: &Tuning) { *self = Equaliser::new(self.ch, self.rate, t) }
    pub fn process(&mut self, s: &mut [f32], to: &Tuning) {
        if to.flat() && self.settled(to) { self.limiter.gain = 1.0; return }
        for block in s.chunks_mut(64 * self.ch) {
            self.glide(to);
            let mut active = [0; SLOTS];
            let mut n = 0;
            for i in 0..SLOTS {
                if self.now.curve.gains[i].abs() >= 0.01 {
                    self.sections[i] = self.section(i);
                    active[n] = i;
                    n += 1;
                    self.running[i] = true;
                } else if self.running[i] {
                    (0..self.ch).for_each(|c| self.state[c * SLOTS + i] = [0.0; 2]);
                    self.running[i] = false;
                }
            }
            let pre = 10f32.powf(self.now.curve.preamp / 20.0);
            let gain = |c: usize| if self.ch != 2 { pre } else if c == 0 { pre * (1.0 - self.now.balance).min(1.0) } else { pre * (1.0 + self.now.balance).min(1.0) };
            let gains: Vec<f32> = (0..self.ch).map(gain).collect();
            for frame in block.chunks_exact_mut(self.ch) {
                let mut peak = 0f32;
                for (c, x) in frame.iter_mut().enumerate() {
                    for &i in &active[..n] {
                        let (k, st) = (&self.sections[i], &mut self.state[c * SLOTS + i]);
                        let v3 = *x - st[1];
                        let v1 = k.a[0] * st[0] + k.a[1] * v3;
                        let v2 = st[1] + k.a[1] * st[0] + k.a[2] * v3;
                        *st = [2.0 * v1 - st[0], 2.0 * v2 - st[1]];
                        *x = k.mix[0] * *x + k.mix[1] * v1 + k.mix[2] * v2;
                    }
                    *x *= gains[c];
                    peak = peak.max(x.abs());
                }
                let g = self.limiter.gain_for(peak);
                if g < 1.0 { frame.iter_mut().for_each(|x| *x *= g) }
            }
            for st in &mut self.state { for v in st { if v.abs() < 1e-12 { *v = 0.0 } } }
        }
    }
    fn glide(&mut self, to: &Tuning) {
        const RATE: f32 = 0.08;
        let lin = |a: f32, b: f32| a + (b - a) * RATE;
        for i in 0..SLOTS {
            self.now.curve.gains[i] = lin(self.now.curve.gains[i], to.curve.gains[i]);
            let (a, b) = (self.now.curve.qs[i].max(0.05).ln(), to.curve.qs[i].max(0.05).ln());
            self.now.curve.qs[i] = lin(a, b).exp();
        }
        self.now.curve.preamp = lin(self.now.curve.preamp, to.curve.preamp);
        self.now.balance = lin(self.now.balance, to.balance);
    }
    fn settled(&self, to: &Tuning) -> bool {
        (self.now.balance - to.balance).abs() < 0.0005 && (self.now.curve.preamp - to.curve.preamp).abs() < 0.01
            && self.now.curve.gains.iter().zip(&to.curve.gains).all(|(a, b)| (a - b).abs() < 0.01)
    }
    fn section(&self, i: usize) -> Section {
        let (kind, hz) = LAYOUT[i];
        let a = 10f32.powf(self.now.curve.gains[i] / 40.0);
        let q = self.now.curve.qs[i].max(0.05);
        let base = (PI * hz.clamp(10.0, self.rate as f32 * 0.45) / self.rate as f32).tan();
        let (g, k, mix) = match kind {
            Band::Bell => { let k = 1.0 / (q * a); (base, k, [1.0, k * (a * a - 1.0), 0.0]) }
            Band::Low => { let k = 1.0 / q; (base / a.sqrt(), k, [1.0, k * (a - 1.0), a * a - 1.0]) }
            Band::High => { let k = 1.0 / q; (base * a.sqrt(), k, [a * a, k * (1.0 - a) * a, 1.0 - a * a]) }
        };
        let d = 1.0 / (1.0 + g * (g + k));
        Section { a: [d, g * d, g * g * d], mix }
    }
}

// ── Filters used while two songs are blended ──

pub const OPEN_HZ: f32 = 20000.0;
pub const OFF_HZ: f32 = 20.0;
const STAGE_Q: [f32; 2] = [0.54120, 1.30656];
/// Low and high pass whose corners glide.
pub struct Sweep { ch: usize, rate: u32, to: [f32; 2], now: [f32; 2], state: [Vec<[f32; 2]>; 2], k: [[[f32; 4]; 2]; 2], on: [bool; 2] }
impl Sweep {
    pub fn new(ch: usize, rate: u32) -> Sweep {
        let s = vec![[0.0; 2]; ch * 2];
        Sweep { ch, rate, to: [OPEN_HZ, OFF_HZ], now: [OPEN_HZ, OFF_HZ], state: [s.clone(), s], k: Default::default(), on: [false; 2] }
    }
    pub fn aim(&mut self, low_pass: f32, high_pass: f32) { self.to = [low_pass.clamp(10.0, OPEN_HZ), high_pass.clamp(OFF_HZ, 2000.0)] }
    pub fn open(&mut self) { self.to = [OPEN_HZ, OFF_HZ] }
    /// Where its corners are to be.
    pub fn goal(&self) -> (f32, f32) { (self.to[0], self.to[1]) }
    pub fn flush(&mut self) { self.state.iter_mut().for_each(|s| s.fill([0.0; 2])); self.now = self.to }
    /// Called every 64 frames.
    pub fn advance(&mut self) {
        for i in 0..2 {
            let (a, b) = (self.now[i].max(10.0).ln(), self.to[i].max(10.0).ln());
            self.now[i] = (a + (b - a) * 0.05).exp();
        }
        self.on = [self.now[0] < OPEN_HZ - 1.0, self.now[1] > OFF_HZ + 1.0];
        for i in 0..2 {
            if !self.on[i] { continue }
            let g = (PI * self.now[i].clamp(10.0, self.rate as f32 * 0.45) / self.rate as f32).tan();
            for (stage, q) in STAGE_Q.iter().enumerate() {
                let k = 1.0 / q;
                let a = 1.0 / (1.0 + g * (g + k));
                self.k[i][stage] = [a, g * a, g * g * a, k];
            }
        }
    }
    pub fn process(&mut self, block: &mut [f32]) {
        for pass in 0..2 {
            if !self.on[pass] { continue }
            for frame in block.chunks_exact_mut(self.ch) {
                for (c, x) in frame.iter_mut().enumerate() {
                    for stage in 0..2 {
                        let (k, st) = (&self.k[pass][stage], &mut self.state[pass][c * 2 + stage]);
                        let v3 = *x - st[1];
                        let v1 = k[0] * st[0] + k[1] * v3;
                        let v2 = st[1] + k[1] * st[0] + k[2] * v3;
                        *st = [2.0 * v1 - st[0], 2.0 * v2 - st[1]];
                        *x = if pass == 0 { v2 } else { *x - k[3] * v1 - v2 };
                    }
                }
            }
        }
    }
}

// ── Where the song is ──

/// Which moment of the song each frame given to the sound card is.
#[derive(Default)]
pub struct Playhead { parts: std::collections::VecDeque<(u64, f64, f64)> }
impl Playhead {
    pub fn reset(&mut self, frame: u64, us: f64, per_frame: f64) { self.parts.clear(); self.parts.push_back((frame, us, per_frame)) }
    /// From `frame` on, a frame lasts `per_frame`, and the song has jumped ahead by `skipped`.
    pub fn change(&mut self, frame: u64, per_frame: f64, skipped: f64) {
        let Some(&(f, us, per)) = self.parts.back() else { return self.reset(frame, skipped, per_frame) };
        if skipped <= 0.0 && per_frame == per { return }
        let at = frame.max(f);
        let now = us + (at - f) as f64 * per + skipped.max(0.0);
        if at == f { self.parts.pop_back(); }
        self.parts.push_back((at, now, per_frame));
        if self.parts.len() > 1024 { self.parts.pop_front(); }
    }
    /// Microseconds into the song, and how many pass with each frame.
    pub fn at(&self, frame: u64) -> (f64, f64) {
        let p = self.parts.iter().rev().find(|p| p.0 <= frame).or(self.parts.front());
        p.map_or((0.0, 0.0), |&(f, us, per)| (us + frame.saturating_sub(f) as f64 * per, per))
    }
    pub fn forget(&mut self, frame: u64) { while self.parts.len() > 1 && self.parts[1].0 <= frame { self.parts.pop_front(); } }
}

/// The whole of a block of any number of channels, as two.
pub fn to_stereo(ch: usize, s: &[f32], out: &mut Vec<f32>) {
    out.clear();
    const H: f32 = std::f32::consts::FRAC_1_SQRT_2;
    match ch {
        2 => out.extend_from_slice(s),
        1 => s.iter().for_each(|x| out.extend([*x, *x])),
        _ => for f in s.chunks_exact(ch) {
            // Left, right, centre, bass, then pairs behind and beside.
            let (mut l, mut r) = (f[0], f[1]);
            let c = f[2] * H;
            l += c;
            r += c;
            let rest = if ch >= 6 { 4 } else { 3 };
            for (i, x) in f[rest..].iter().enumerate() { if i % 2 == 0 { l += x * H } else { r += x * H } }
            out.extend([l, r]);
        },
    }
}
/// Room for `n` samples.
pub fn room(v: &mut Vec<f32>, n: usize) -> &mut [f32] { grown(v, n); &mut v[..n] }

#[cfg(test)]
mod tests {
    use super::*;
    fn tone(rate: u32, hz: f32, secs: f32) -> Vec<f32> {
        (0..(rate as f32 * secs) as usize).flat_map(|i| { let v = (i as f32 * hz * 2.0 * PI / rate as f32).sin() * 0.5; [v, v] }).collect()
    }
    fn crossings(s: &[f32]) -> usize { s.chunks(2).map(|f| f[0]).collect::<Vec<_>>().windows(2).filter(|w| w[0] <= 0.0 && w[1] > 0.0).count() }
    fn level(s: &[f32]) -> f32 { (s.iter().map(|x| x * x).sum::<f32>() / s.len() as f32).sqrt() }
    #[test]
    fn faster_keeps_the_pitch() {
        let mut sp = Speed::new(2, 48000);
        sp.speed = 1.25;
        let (mut out, mut all) = (vec![], vec![]);
        for b in tone(48000, 440.0, 4.0).chunks(2048) { assert!(sp.process(b, &mut out)); all.extend_from_slice(&out) }
        sp.drain(&mut out);
        all.extend_from_slice(&out);
        let secs = all.len() as f32 / 96000.0;
        assert!((secs - 3.2).abs() < 0.1, "{secs}");
        assert!((crossings(&all) as f32 / secs - 440.0).abs() < 5.0);
        assert!((level(&all) - level(&tone(48000, 440.0, 1.0))).abs() < 0.01);
    }
    #[test]
    fn another_rate_sounds_the_same() {
        let mut c = Converter::new(44100, 48000, 2);
        let (mut out, mut all) = (vec![], vec![]);
        for b in tone(44100, 1000.0, 2.0).chunks(777 * 2) { c.process(b, &mut out); all.extend_from_slice(&out) }
        let secs = all.len() as f32 / 96000.0;
        assert!((secs - 2.0).abs() < 0.01, "{secs}");
        assert!((crossings(&all) as f32 / secs - 1000.0).abs() < 3.0);
        assert!((level(&all[9600..]) - 0.3536).abs() < 0.002);
    }
    #[test]
    fn a_long_silence_is_cut() {
        let mut s = Silence::new(2, 1000);
        let mut song = vec![0.5; 200];
        song.extend(vec![0.0; 2 * 5000]);
        song.extend(vec![0.5; 200]);
        let mut out = vec![];
        s.process(&song, &mut out);
        assert_eq!(out.len() / 2, 100 + 100 + 100 + 100);
        assert_eq!(s.skipped, 5000 - 200);
        s.reset();
        let short: Vec<f32> = [vec![0.5; 200], vec![0.0; 1000], vec![0.5; 200]].concat();
        s.process(&short, &mut out);
        assert_eq!(out, short);
    }
    #[test]
    fn the_equaliser_does_what_its_curve_says() {
        let curve = Curve::manual(&[0.0, 0.0, 0.0, 6.0, 0.0, 0.0, 0.0]);
        assert!((curve.at(1000.0) - 6.0).abs() < 0.01);
        assert!((curve.preamp + 3.0).abs() < 0.05);
        let t = Tuning { curve, balance: 0.0 };
        let mut e = Equaliser::new(2, 48000, &t);
        let mut s = tone(48000, 1000.0, 1.0);
        s.iter_mut().for_each(|x| *x *= 0.5);
        let before = level(&s);
        e.process(&mut s, &t);
        let db = 20.0 * (level(&s[48000..]) / before).log10();
        assert!((db - 3.0).abs() < 0.1, "{db}");
        let mut flat = tone(48000, 300.0, 0.1);
        let same = flat.clone();
        Equaliser::new(2, 48000, &Tuning::OFF).process(&mut flat, &Tuning::OFF);
        assert_eq!(flat, same);
    }
    #[test]
    fn the_playhead_follows_speed_and_skips() {
        let mut p = Playhead::default();
        p.reset(100, 5e6, 20.0);
        p.change(200, 40.0, 0.0);
        p.change(300, 40.0, 1000.0);
        assert_eq!(p.at(150).0, 5e6 + 1000.0);
        assert_eq!(p.at(250).0, 5e6 + 2000.0 + 2000.0);
        assert_eq!(p.at(300).0, 5e6 + 2000.0 + 4000.0 + 1000.0);
        assert_eq!(p.at(0).0, 5e6);
    }
}
