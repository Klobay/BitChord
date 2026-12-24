//! Listens to a whole song: its beat, its key, where it is loud and where it is sung.
use crate::{Analysis, Cue, Level};
use rten::{Model, ModelOptions, RunOptions, ThreadPool};
use rten_tensor::NdTensorView;
use std::ffi::{c_char, c_void, CStr};
use std::sync::Arc;

/// What the analyser wants to hear.
pub const RATE: u32 = 11025;
/// What the model that finds beats wants to hear.
pub const BEAT_RATE: u32 = 22050;
const MELS: usize = 128;
const FPS: f64 = 50.0;

type Told = unsafe extern "C" fn(*mut c_void, i32, *const f64, usize, *const c_char);
type Given = unsafe extern "C" fn(*mut c_void, *const f32, usize);
extern "C" {
    fn bitchord_measure(samples: *const f32, count: usize, rate: f64, seconds: f64, to: *mut c_void, told: Told);
    fn bitchord_resample(samples: *const f32, count: usize, from: f64, rate: f64, to: *mut c_void, given: Given);
    fn bitchord_mels(samples: *const f32, count: usize, to: *mut c_void, given: Given);
}
unsafe fn slice<'a, T>(p: *const T, n: usize) -> &'a [T] { if n == 0 { &[] } else { std::slice::from_raw_parts(p, n) } }
unsafe extern "C" fn take(to: *mut c_void, p: *const f32, n: usize) { *(to as *mut Vec<f32>) = slice(p, n).to_vec() }
unsafe extern "C" fn told(to: *mut c_void, what: i32, p: *const f64, n: usize, text: *const c_char) {
    let (a, v, text) = (&mut *(to as *mut Analysis), slice(p, n), CStr::from_ptr(text).to_string_lossy());
    let list = || v.iter().copied().filter(|x| x.is_finite()).collect::<Vec<f64>>();
    let levels = || v.chunks_exact(2).filter(|p| p[0].is_finite() && p[1].is_finite()).map(|p| Level { time: p[0], energy: p[1] }).collect::<Vec<_>>();
    let cue = || Cue { time: v[0], score: crate::fin(v[1]), kind: text.to_string() };
    match what {
        0 => {
            let v = |i: usize| crate::fin(v[i]);
            (a.duration, a.bpm, a.beat_interval, a.first_beat, a.beat_confidence, a.key_confidence) = (v(0), v(1), v(2), v(3), v(4), v(5));
            (a.audible_start_time, a.pickup_time, a.intro_end_time, a.outro_start_time, a.content_end_time) = (Some(v(6)), Some(v(7)), v(8), v(9), v(10));
            (a.mix_in_time, a.mix_out_time, a.vocal_probability, a.key) = (v(11), v(12), v(13), text.into());
        }
        1 => a.downbeats = list(),
        2 => a.phrase_boundaries = list(),
        3 => a.vocal_activity_mask = list(),
        4 => a.energy_curve = levels(),
        5 => a.low_energy_curve = levels(),
        6 if v[0].is_finite() => a.mix_in_candidates.push(cue()),
        7 if v[0].is_finite() => a.mix_out_candidates.push(cue()),
        _ => {}
    }
}
pub fn resample(samples: &[f32], from: u32, to: u32) -> Vec<f32> {
    let mut out = vec![];
    unsafe { bitchord_resample(samples.as_ptr(), samples.len(), from as f64, to as f64, &mut out as *mut _ as *mut c_void, take) }
    out
}
/// Everything but the exact beat, from sound at `RATE`.
pub fn features(samples: &[f32], seconds: f64) -> Option<Analysis> {
    let mut a = Analysis::default();
    if !samples.is_empty() { unsafe { bitchord_measure(samples.as_ptr(), samples.len(), RATE as f64, seconds, &mut a as *mut _ as *mut c_void, told) } }
    (a.duration > 0.0).then_some(a)
}
#[derive(Debug, Clone)]
pub struct Grid { pub beats: Vec<f64>, pub downbeats: Vec<f64>, pub bpm: f64, pub confidence: f64 }
impl Grid {
    pub fn onto(self, a: &mut Analysis) {
        (a.bpm, a.beat_interval, a.beat_confidence, a.first_beat, a.downbeats) = (self.bpm, 60.0 / self.bpm, self.confidence, self.beats[0], self.downbeats);
    }
}
#[repr(C, align(64))]
struct Aligned<T: ?Sized>(T);
/// Beat This!, by CPJKU, with its attention cut in pieces by the build script.
static MODEL: &Aligned<[u8]> = &Aligned(*include_bytes!(concat!(env!("OUT_DIR"), "/beats.onnx")));
const CHUNK: usize = 1500;
const BORDER: usize = 6;
/// Finds beats. Holds the model for as long as it exists.
pub struct Beats { model: Model, threads: usize, pool: Arc<ThreadPool> }
impl Beats {
    pub fn new(threads: usize) -> Option<Beats> {
        let model = ModelOptions::with_all_ops().load_static_slice(&MODEL.0).map_err(|e| bcore::log!("the beat model won't load: {e}")).ok()?;
        Some(Beats { model, threads, pool: Arc::new(ThreadPool::with_num_threads(threads)) })
    }
    pub fn threads(&self) -> usize { self.threads }
    /// The beats of sound at `BEAT_RATE`. `stop` is asked now and then.
    pub fn track(&self, samples: &[f32], stop: &dyn Fn() -> bool) -> Option<Grid> {
        let mut mels: Vec<f32> = vec![];
        if !samples.is_empty() { unsafe { bitchord_mels(samples.as_ptr(), samples.len(), &mut mels as *mut _ as *mut c_void, take) } }
        let frames = mels.len() / MELS;
        if frames == 0 { return None }
        let (mut beat, mut down) = (vec![0f32; frames], vec![0f32; frames]);
        let mut start = 0;
        while start < frames {
            if stop() { return None }
            let n = CHUNK.min(frames - start);
            if n <= 2 * BORDER && start > 0 { break }
            let x = NdTensorView::from_data([1, n, MELS], &mels[start * MELS..(start + n) * MELS]);
            let ids = self.model.output_ids();
            let out = self.model.run_n(vec![(self.model.input_ids()[0], x.into())], [ids[0], ids[1]], Some(RunOptions::default().with_thread_pool(Some(self.pool.clone())))).map_err(|e| bcore::log!("finding beats failed: {e}")).ok()?;
            let from = if start == 0 { 0 } else { BORDER };
            let to = if start + n >= frames { n } else { n - BORDER };
            for (o, into) in out.iter().zip([&mut beat, &mut down]) {
                let v = o.as_tensor_view::<f32>()?;
                let v: Vec<f32> = v.iter().copied().collect();
                into[start + from..start + to].copy_from_slice(v.get(from..to)?);
            }
            if start + n >= frames { break }
            start += CHUNK - 2 * BORDER;
        }
        grid(&beat, &down)
    }
}
fn grid(beat: &[f32], down: &[f32]) -> Option<Grid> {
    let at = peaks(beat);
    let beats: Vec<f64> = at.iter().map(|f| f / FPS).collect();
    let bpm = tempo(&beats)?;
    let mut downbeats: Vec<f64> = peaks(down).iter().filter_map(|f| crate::policy::nearest(&beats, f / FPS, f64::INFINITY)).collect();
    downbeats.sort_by(f64::total_cmp);
    downbeats.dedup();
    let heights = at.iter().map(|f| beat.get((f + 0.5).floor() as usize).map_or(0.0, |v| *v as f64)).collect();
    Some(Grid { confidence: confidence(&beats, heights), beats, downbeats, bpm })
}
fn median(mut v: Vec<f64>) -> f64 { v.sort_by(f64::total_cmp); v.get(v.len() / 2).copied().unwrap_or(0.0) }
fn gaps(beats: &[f64]) -> Vec<f64> { beats.windows(2).map(|w| w[1] - w[0]).collect() }
/// The highest places, a little apart, between the frames where they seem to be.
fn peaks(v: &[f32]) -> Vec<f64> {
    let tops: Vec<usize> = (0..v.len()).filter(|&i| v[i] > 0.0 && v[i.saturating_sub(3)..(i + 4).min(v.len())].iter().all(|x| *x <= v[i])).collect();
    let mut out = vec![];
    let mut i = 0;
    while i < tops.len() {
        let (mut mean, mut n) = (tops[i] as f64, 1.0);
        while i + 1 < tops.len() && tops[i + 1] as f64 - mean <= 1.0 { i += 1; n += 1.0; mean += (tops[i] as f64 - mean) / n }
        out.push((mean + 0.5).floor() as usize);
        i += 1;
    }
    out.into_iter().map(|f| {
        if f == 0 || f + 1 >= v.len() { return f as f64 }
        let (l, c, r) = (v[f - 1] as f64, v[f] as f64, v[f + 1] as f64);
        let d = l - 2.0 * c + r;
        f as f64 + if d.abs() <= 1e-9 { 0.0 } else { (0.5 * (l - r) / d).clamp(-0.5, 0.5) }
    }).collect()
}
fn tempo(beats: &[f64]) -> Option<f64> {
    if beats.len() < 8 { return None }
    let g = gaps(beats);
    let rough = median(g.clone());
    if rough <= 0.0 { return None }
    let kept: Vec<f64> = g.iter().copied().filter(|x| (x - rough).abs() <= rough * 0.2).collect();
    Some(60.0 / median(if kept.len() >= 4 { kept } else { g })).filter(|b| (40.0..=220.0).contains(b))
}
fn confidence(beats: &[f64], heights: Vec<f64>) -> f64 {
    let g = gaps(beats);
    let beat = median(g.clone());
    if beat <= 0.0 { return 0.0 }
    let regular = g.iter().filter(|x| (**x - beat).abs() <= beat * 0.1).count() as f64 / g.len() as f64;
    (0.35 + 0.4 * regular + 0.25 / (1.0 + (-(median(heights) - 0.5)).exp())).clamp(0.0, 0.95)
}

#[cfg(test)]
mod tests {
    use super::*;
    /// A kick on every beat, a louder one with a tone on every fourth.
    pub fn drums(bpm: f64, seconds: f64, rate: u32) -> Vec<f32> {
        let mut out = vec![0f32; (seconds * rate as f64) as usize];
        let mut seed = 1u32;
        for (n, t) in std::iter::successors(Some(0.5), |t| Some(t + 60.0 / bpm)).take_while(|t| *t < seconds - 0.3).enumerate() {
            let from = (t * rate as f64) as usize;
            for i in 0..(rate as usize / 4) {
                let s = i as f64 / rate as f64;
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                let noise = (seed >> 16) as f64 / 32768.0 - 1.0;
                let kick = (std::f64::consts::TAU * (50.0 * s + 6.0 * (1.0 - (-s * 30.0).exp()))).sin() * (-s * 18.0).exp();
                let snare = if n % 2 == 1 { noise * (-s * 25.0).exp() * 0.5 } else { 0.0 };
                let bar = if n % 4 == 0 { (std::f64::consts::TAU * 262.0 * s).sin() * (-s * 6.0).exp() * 0.4 } else { 0.0 };
                if let Some(x) = out.get_mut(from + i) { *x += ((kick + snare + bar) * 0.5) as f32 }
            }
        }
        out
    }
    #[test]
    fn hears_the_beat() {
        let sound = drums(124.0, 60.0, BEAT_RATE);
        let mut a = features(&resample(&sound, BEAT_RATE, RATE), 60.0).unwrap();
        assert!((a.duration - 60.0).abs() < 0.01 && a.energy_curve.len() > 100 && a.vocal_activity_mask.len() == a.energy_curve.len(), "{a:?}");
        let g = Beats::new(2).unwrap().track(&sound, &|| false).unwrap();
        assert!((g.bpm - 124.0).abs() < 1.0, "{}", g.bpm);
        assert!(g.confidence > 0.7 && g.downbeats.len() > 20, "{g:?}");
        let beat = 60.0 / 124.0;
        let off = |t: f64| { let x = (t - 0.5) / beat; (x - x.round()).abs() * beat };
        assert!(g.beats.iter().filter(|t| off(**t) < 0.03).count() * 10 > g.beats.len() * 9, "{:?}", g.beats);
        g.onto(&mut a);
        assert!(a.usable() && (a.beat() - beat).abs() < 0.005);
    }
    #[test]
    fn finds_peaks_between_frames() {
        assert_eq!(peaks(&[-1.0, 0.0, 1.0, 3.0, 1.0, 0.0, -1.0, -1.0]), [3.0]);
        assert_eq!(peaks(&[0.0, 1.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0]).len(), 1);
        assert!(peaks(&[-1.0; 10]).is_empty() && tempo(&[1.0, 2.0]).is_none());
    }
}
