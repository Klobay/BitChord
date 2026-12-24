//! Which songs can be mixed, and where.
use crate::{fin, Analysis, Cue, Level};

pub const MIN_BEATMATCH: f64 = 0.55;
pub const MIN_DJ: f64 = 0.2;
pub const MIN_BPM: f64 = 40.0;
pub const MAX_BPM: f64 = 220.0;
pub const MIN_RATE: f64 = 0.9;
pub const MAX_RATE: f64 = 1.25;
pub const VOCAL: f64 = 0.25;
pub const VOCAL_CLASH: f64 = 0.05;
/// How much music may go unheard at the end.
pub const MAX_LOST: f64 = 12.0;

pub fn clamp(v: f64, min: f64, max: f64) -> f64 { if v.is_finite() { min.max(max.min(v)) } else { min } }
/// The tempo counted in halves or doubles, whichever is nearest to the other song's.
pub fn align(out: f64, into: f64) -> f64 {
    if out <= 0.0 || into <= 0.0 { return into }
    let mut a = into;
    while a / out > 1.5 { a /= 2.0 }
    while a / out < 0.67 { a *= 2.0 }
    a
}
/// Whether the song to come can be played at the tempo of the other without sounding wrong.
pub fn reachable(out: f64, into: f64) -> bool {
    if out <= 0.0 || into <= 0.0 { return false }
    let r = out / align(out, into);
    r.is_finite() && (MIN_RATE - 1e-9..=MAX_RATE + 1e-9).contains(&r)
}
fn sung(a: &Analysis) -> bool { !a.vocal_activity_mask.is_empty() && a.vocal_activity_mask.len() == a.energy_curve.len() }
pub fn vocals_between(a: &Analysis, start: f64, end: f64) -> Option<f64> {
    if !sung(a) || end <= start { return None }
    let v: Vec<f64> = a.vocal_activity_mask.iter().zip(&a.energy_curve).filter(|(v, p)| p.time >= start && p.time <= end && v.is_finite()).map(|(v, _)| *v).collect();
    (!v.is_empty()).then(|| v.iter().sum::<f64>() / v.len() as f64)
}
pub fn clash(out: Option<f64>, into: Option<f64>) -> bool { matches!((out, into), (Some(a), Some(b)) if a >= VOCAL && b >= VOCAL) }
/// The share of the overlap in which both songs are sung.
pub fn both_sung(out: &Analysis, into: &Analysis, from: f64, to: f64, cue: f64, rate: f64) -> Option<f64> {
    if !sung(out) || !sung(into) || to <= from { return None }
    let step = if rate.is_finite() && rate > 0.0 { rate } else { 1.0 };
    let (mut at, mut both, mut total) = (0, 0, 0);
    for (v, p) in out.vocal_activity_mask.iter().zip(&out.energy_curve) {
        if !p.time.is_finite() || p.time < from { continue }
        if p.time > to { break }
        total += 1;
        if *v < VOCAL { continue }
        let target = cue + (p.time - from) * step;
        while at + 1 < into.energy_curve.len() && into.energy_curve[at + 1].time <= target { at += 1 }
        if into.vocal_activity_mask[at] >= VOCAL { both += 1 }
    }
    (total > 0).then(|| both as f64 / total as f64)
}
pub(crate) fn sorted(curve: &[Level]) -> Vec<f64> {
    let mut v: Vec<f64> = curve.iter().map(|p| p.energy).filter(|e| e.is_finite() && *e >= 0.0).collect();
    v.sort_by(f64::total_cmp);
    v
}
/// Seconds of what can be heard.
pub fn audible_between(a: &Analysis, start: f64, end: f64) -> Option<f64> {
    let c = &a.energy_curve;
    if c.len() < 2 || end <= start { return None }
    let e = sorted(c);
    let reference = *e.get(((e.len().max(1) - 1) as f64 * 0.85) as usize)?;
    if reference <= 0.0 { return Some(0.0) }
    let (first, last) = (c[0].time, c[c.len() - 1].time);
    if !first.is_finite() || !last.is_finite() || last <= first { return None }
    let n = c.iter().filter(|p| p.time >= start && p.time <= end && p.energy >= reference * 0.1).count();
    Some(n as f64 * (last - first) / (c.len() - 1) as f64)
}
pub fn audible_start(a: &Analysis) -> f64 {
    [a.audible_start_time, a.pickup_time, Some(a.first_beat).filter(|b| *b > 0.0)].into_iter().flatten().filter(|t| t.is_finite() && *t >= 0.0).min_by(f64::total_cmp).unwrap_or(0.0)
}
pub fn nearest(values: &[f64], target: f64, reach: f64) -> Option<f64> {
    values.iter().copied().filter(|v| v.is_finite() && (v - target).abs() <= reach).min_by(|a, b| (a - target).abs().total_cmp(&(b - target).abs()))
}
#[derive(Clone, Debug)]
pub struct Ranked { pub time: f64, pub rank: f64, pub kind: String }
pub fn rank_ins(a: &Analysis) -> Vec<Ranked> {
    let beat = Some(a.beat()).filter(|b| *b > 0.0).unwrap_or(0.5);
    let start = audible_start(a);
    let mut out: Vec<Ranked> = a.mix_in_candidates.iter().filter(|c| c.time.is_finite() && c.time >= 0.0).map(|c| {
        let mut rank = fin(c.score) + match &*c.kind { "main_drop" => 0.5, "intro_drop" => 0.4, "pickup" => 0.15, "phrase" => 0.1, _ => 0.0 };
        if nearest(&a.downbeats, c.time, beat / 2.0).is_some() { rank += 0.1 }
        if c.time - start < beat * 4.0 { rank -= 0.2 }
        if let Some(v) = vocals_between(a, start.max(c.time - beat * 16.0), c.time) { rank += (0.5 - v) * 0.4 }
        Ranked { time: c.time, rank, kind: c.kind.clone() }
    }).collect();
    out.sort_by(|a, b| b.rank.total_cmp(&a.rank));
    out
}
pub fn rank_outs(a: &Analysis, end: f64) -> Vec<Ranked> {
    if end <= 0.0 { return vec![] }
    let mut v: Vec<Cue> = a.mix_out_candidates.iter().filter(|c| c.time.is_finite() && c.time > 0.0).cloned().collect();
    if v.is_empty() {
        for (t, score, kind) in [(fin(a.mix_out_time), 0.95, "energy_cliff"), (fin(a.outro_start_time), 0.9, "outro_start")] { if t > 0.0 && t < end - 1.0 { v.push(Cue { time: t, score, kind: kind.into() }) } }
    }
    if !v.iter().any(|c| (c.time - end).abs() < 0.05) { v.push(Cue { time: end, score: 0.75, kind: "content_end".into() }) }
    let mut out: Vec<Ranked> = v.into_iter().filter(|c| audible_between(a, c.time, end).unwrap_or((end - c.time).max(0.0)) <= MAX_LOST).map(|c| {
        let more = match &*c.kind { "energy_cliff" | "interior_mix_out" => 0.95, "outro_start" => 0.9, "content_end" => 0.75, _ => 0.0 };
        Ranked { time: c.time, rank: fin(c.score) + more, kind: c.kind }
    }).collect();
    out.sort_by(|a, b| b.rank.total_cmp(&a.rank).then(b.time.total_cmp(&a.time)));
    out
}
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Tier { Beatmatched, Assisted, Plain }
pub fn tier(a: &Analysis, b: &Analysis) -> (Tier, Vec<&'static str>) {
    let (out, into, sure, sure2) = (fin(a.bpm), fin(b.bpm), fin(a.beat_confidence), fin(b.beat_confidence));
    let mut why = vec![];
    let real = MIN_BPM..=MAX_BPM;
    if !real.contains(&out) { why.push("outgoing-tempo") }
    if !real.contains(&into) { why.push("incoming-tempo") }
    if !why.is_empty() { return (Tier::Plain, why) }
    if sure < MIN_DJ && sure2 < MIN_DJ { return (Tier::Plain, vec!["beat-confidence"]) }
    if !reachable(out, into) { why.push("tempo-distance") }
    if sure < MIN_BEATMATCH || sure2 < MIN_BEATMATCH { why.push("beat-confidence") }
    (if why.is_empty() { Tier::Beatmatched } else { Tier::Assisted }, why)
}
