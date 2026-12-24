//! When and how the next song comes in over the one playing.
use crate::policy::*;
use crate::{fin, Analysis, Level};
use regex::Regex;
use std::sync::OnceLock;

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum Style { #[default] EqualPower, Blend, Filter }
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum Variant { #[default] Sweep, BassHandoff }
/// One of the two songs, as the queue knows it.
#[derive(Clone, Copy, Default, Debug)]
pub struct Side<'a> { pub title: &'a str, pub artist: &'a str, pub album: &'a str, pub seconds: f64 }
#[derive(Clone, PartialEq, Debug)]
pub struct Plan {
    pub start: bool,
    /// The seek bar may show where it happens.
    pub visible: bool,
    pub blocked: bool,
    pub reason: String,
    pub from: f64,
    pub to: f64,
    pub fade: f64,
    pub style: Style,
    /// Where the song to come begins.
    pub cue: f64,
    /// How fast the song to come is played at first.
    pub rate: f64,
    pub beats: u32,
    pub bass_swap: bool,
    pub bass_at: f64,
    pub sweep: f64,
    pub variant: Variant,
    /// How much both are sung over each other.
    pub vocals: f64,
    pub bpm: f64,
    pub next_bpm: f64,
    /// Seconds per beat, or 0 if the beat can't be trusted.
    pub beat: f64,
    pub why: Vec<&'static str>,
}
impl Default for Plan {
    fn default() -> Plan {
        Plan { start: false, visible: false, blocked: false, reason: String::new(), from: 0.0, to: 0.0, fade: 0.0, style: Style::EqualPower, cue: 0.0, rate: 1.0, beats: 0, bass_swap: false, bass_at: BASS_AT, sweep: 0.0, variant: Variant::Sweep, vocals: 0.0, bpm: 0.0, next_bpm: 0.0, beat: 0.0, why: vec![] }
    }
}
const BASS_AT: f64 = 0.7;
/// Only this much at the end of a song, and at the start of the next, is mixed.
const WINDOW: f64 = 30.0;
const CLEAR: f64 = 5.0;
const CONFLICT: f64 = 0.62;

fn blocked(reason: &str, at: f64) -> Plan { Plan { blocked: true, reason: reason.into(), from: at, to: at, ..Default::default() } }
fn re(cell: &'static OnceLock<Regex>, s: &str) -> &'static Regex { cell.get_or_init(|| Regex::new(s).unwrap()) }
/// Talk, and recordings of concerts, aren't mixed.
pub fn spoken_or_live(s: &Side) -> bool {
    static SPOKEN: OnceLock<Regex> = OnceLock::new();
    static LIVE: OnceLock<Regex> = OnceLock::new();
    let live = re(&LIVE, r"(?i)[(\[]\s*(?:[^)\]]*\s)?live(?:\s+(?:at|from|in|on|version|session|recording|performance|edit)\b[^)\]]*)?\s*[)\]]|[-–—]\s*live(?:\s+(?:at|from|in|on|version|session|recording|performance|edit)\b.*)?\s*$|^\s*live\s*(?::|\s(?:at|from|in|on)\b)");
    re(&SPOKEN, r"(?i)\b(podcast|episode|audiobook|concert)\b").is_match(&format!("{} {} {}", s.title, s.artist, s.album)) || live.is_match(s.title) || live.is_match(s.album)
}

// ── Keys ──

fn split_key(k: &str) -> (Option<i32>, Option<&str>) {
    let mut p = k.trim().split(' ');
    let n = match p.next().unwrap_or("") { "C" => 0, "C♯" | "D♭" => 1, "D" => 2, "D♯" | "E♭" => 3, "E" => 4, "F" => 5, "F♯" | "G♭" => 6, "G" => 7, "G♯" | "A♭" => 8, "A" => 9, "A♯" | "B♭" => 10, "B" => 11, _ => return (None, p.next()) };
    (Some(n), p.next())
}
fn harmonic(a: &str, b: &str) -> bool {
    let ((Some(i), m), (Some(j), n)) = (split_key(a), split_key(b)) else { return false };
    let far = (i - j).rem_euclid(12).min((j - i).rem_euclid(12));
    if m.is_some() && n.is_some() && m != n { far <= 1 } else { far <= 2 || far == 5 }
}
fn key(a: &Analysis) -> &str { if a.key.trim().is_empty() || a.key_confidence < 0.25 { "" } else { &a.key } }
fn key_clash(a: &Analysis, b: &Analysis) -> bool { !key(a).is_empty() && !key(b).is_empty() && !harmonic(key(a), key(b)) }
fn vocal_conflict(a: &Analysis, b: &Analysis) -> bool { a.vocal_probability >= CONFLICT && b.vocal_probability >= CONFLICT }

// ── Places in a song ──

fn at_or_before(values: &[f64], target: f64, reach: f64, least: f64) -> Option<f64> { values.iter().copied().filter(|v| v.is_finite() && *v >= least && *v <= target && target - v <= reach).max_by(f64::total_cmp) }
fn near(values: &[f64], target: f64, reach: f64, least: f64) -> Option<f64> { values.iter().copied().filter(|v| v.is_finite() && *v >= least && (v - target).abs() <= reach).min_by(|a, b| (a - target).abs().total_cmp(&(b - target).abs())) }
fn aligned(a: &Analysis, target: f64, end: f64, earlier: bool, least: f64) -> f64 {
    let beat = a.beat();
    let find = if earlier { at_or_before } else { near };
    clamp(find(&a.phrase_boundaries, target, (beat * 4.0).max(1.0), least).or_else(|| find(&a.downbeats, target, (beat * 2.0).max(0.75), least)).unwrap_or(target), least, end)
}
/// Never more than a quarter of the song to come is skipped.
fn latest_cue(length: f64) -> f64 { if length.is_finite() && length > 0.0 { length * 0.25 } else { f64::INFINITY } }
fn cue_point(a: &Analysis, latest: f64) -> f64 {
    if let Some(r) = rank_ins(a).iter().find(|r| r.time <= latest) { return r.time }
    let within = |t: f64| if t <= latest { t } else { at_or_before(&a.downbeats, latest, f64::INFINITY, 0.0).unwrap_or(latest) };
    if a.mix_in_time.is_finite() && a.mix_in_time > 0.0 { return within(near(&a.downbeats, a.mix_in_time, (a.beat() * 2.0).max(0.5), 0.0).unwrap_or(a.mix_in_time)) }
    let some = |v: f64| Some(fin(v)).filter(|v| *v != 0.0);
    let pickup = some(a.intro_end_time).or_else(|| some(a.audible_start_time.or(a.pickup_time).unwrap_or(0.0))).unwrap_or(fin(a.first_beat)).max(0.0);
    if pickup > 0.0 && pickup < some(a.duration).unwrap_or(300.0) - 10.0 { if let Some(d) = a.downbeats.iter().find(|d| **d >= pickup) { return within(*d) } }
    if let Some(p) = a.phrase_boundaries.get(1).filter(|p| **p > 4.0) { return within(*p) }
    if a.downbeats.len() >= 8 { return within(fin(a.downbeats[8.min(a.downbeats.len() - 1)])) }
    within(pickup)
}
fn mix_in(a: &Analysis, latest: f64) -> Option<f64> {
    let target = rank_ins(a).iter().find(|r| r.time <= latest).map(|r| r.time).into_iter().chain([a.mix_in_time]).find(|t| t.is_finite() && *t > 0.0 && *t <= latest)?;
    Some(nearest(&a.downbeats, target, (a.beat() * 2.0).max(0.5)).filter(|t| *t <= latest).unwrap_or(target))
}
fn start_point(a: &Analysis) -> f64 { [a.audible_start_time, a.pickup_time, Some(a.first_beat)].into_iter().flatten().find(|t| t.is_finite() && *t >= 0.0).unwrap_or(0.0) }
fn capped(mut p: Plan, b: &Analysis, length: f64) -> Plan {
    let latest = latest_cue(length);
    if p.cue <= latest { return p }
    let (beat, over) = (b.beat(), p.cue - latest);
    p.cue = (p.cue - if beat > 0.0 { (over / (4.0 * beat)).ceil() * 4.0 * beat } else { over }).max(0.0);
    p
}

// ── Energy ──

fn average(c: &[Level], from: f64, until: f64) -> Option<f64> {
    if until <= from { return None }
    let first = c.partition_point(|p| p.time < from);
    let v: Vec<f64> = c[first..].iter().take_while(|p| p.time < until).filter(|p| p.time.is_finite() && p.energy.is_finite() && p.energy >= 0.0).map(|p| p.energy).collect();
    (!v.is_empty()).then(|| v.iter().sum::<f64>() / v.len() as f64)
}
fn mean(c: &[Level]) -> f64 { average(c, f64::NEG_INFINITY, f64::INFINITY).unwrap_or(0.0) }
fn reference(c: &[Level]) -> Option<f64> {
    let e = sorted(c);
    let last = *e.last()?;
    Some(e[((e.len() - 1) as f64 * 0.9) as usize].max(last * 0.25)).filter(|r| *r > 1e-9)
}
fn resolution(c: &[Level]) -> f64 {
    let mut g: Vec<f64> = c.windows(2).map(|w| w[1].time - w[0].time).filter(|g| g.is_finite() && *g > 0.0).collect();
    g.sort_by(f64::total_cmp);
    g.get(g.len() / 2).copied().unwrap_or(0.0)
}
fn change(c: &[Level], reference: Option<f64>, at: f64, window: f64) -> Option<f64> {
    let r = reference?;
    if window <= 0.0 { return None }
    Some((average(c, at, at + window)? / r).clamp(0.0, 1.5) - (average(c, at - window, at)? / r).clamp(0.0, 1.5))
}
/// Where in the overlap the bass goes over from one song to the other.
fn bass_at(a: &Analysis, b: &Analysis, from: f64, cue: f64, beat: f64, next_beat: f64, overlap: f64, beats: u32) -> f64 {
    if overlap <= 0.0 { return BASS_AT }
    let latest = 0.85f64.min(6.0 / overlap).clamp(0.0, 1.0);
    let prior = BASS_AT.min(latest);
    if beats < 2 { return prior }
    let n = beats as f64;
    let first = ((0.5f64.min(latest) * n - 1e-9).ceil() as u32).clamp(1, beats - 1);
    let last = ((latest * n + 1e-9).floor() as u32).clamp(first, beats - 1);
    let off = |i: u32| (i as f64 / n - prior).abs();
    let fallback = (first..=last).min_by(|x, y| off(*x).total_cmp(&off(*y)).then((x % 4 != 0).cmp(&(y % 4 != 0)))).unwrap_or(first);
    let (ra, rb) = (reference(&a.low_energy_curve), reference(&b.low_energy_curve));
    let (wa, wb) = (beat.max(resolution(&a.low_energy_curve) * 1.1), next_beat.max(resolution(&b.low_energy_curve) * 1.1));
    let mut best: Option<(u32, f64)> = None;
    for i in first..=last {
        let into = change(&b.low_energy_curve, rb, cue + i as f64 * next_beat, wb);
        let out = change(&a.low_energy_curve, ra, from + i as f64 * beat, wa);
        if into.is_none() && out.is_none() { continue }
        let score = into.unwrap_or(0.0) - out.unwrap_or(0.0);
        if best.is_none_or(|(j, s)| score.total_cmp(&s).then((i % 4 == 0).cmp(&(j % 4 == 0))).then(off(j).total_cmp(&off(i))).is_gt()) { best = Some((i, score)) }
    }
    best.filter(|(_, s)| *s >= 0.25).map_or(fallback, |(i, _)| i) as f64 / n
}
fn vocals(a: &Analysis, b: &Analysis, from: f64, to: f64, cue: f64, rate: f64) -> f64 { if to > from { both_sung(a, b, from, to, cue, rate).unwrap_or(0.0) } else { 0.0 } }

// ── Tempo ──

fn tempo_ratio(out: f64, into: f64) -> f64 { if out <= 0.0 || into <= 0.0 { 1.0 } else { align(out, into) / out } }
fn round_rate(r: f64) -> f64 { (r * 10000.0 + 0.5).floor() / 10000.0 }
fn rate_for(r: f64) -> f64 { round_rate(clamp(r, MIN_RATE, MAX_RATE)) }
fn whole_bars(seconds: f64, beat: f64, most: f64) -> f64 {
    if beat <= 0.0 { return seconds }
    let bar = 4.0 * beat;
    let mut n = (seconds / bar).round_ties_even();
    if n * bar > most + 1e-6 { n = (most / bar + 1e-6).floor() }
    if n >= 1.0 { n * bar } else { seconds }
}

// ── The ways to mix ──

/// An overlap of so many bars, whatever the songs are like.
fn phrase_bars(a: &Analysis, b: &Analysis, length: f64, next: f64, bars: u32, anchor: f64) -> Option<Plan> {
    let bpm = fin(a.bpm);
    if !(MIN_BPM..=MAX_BPM).contains(&bpm) { return None }
    let beat = a.beat();
    let beats = bars * 4;
    let wanted = beats as f64 * beat;
    if wanted <= 0.0 || wanted > 64.0 { return None }
    let content = Some(fin(a.content_end_time)).filter(|v| *v != 0.0).unwrap_or(length);
    let anchor = anchor.min(content).min(length);
    let trusted = fin(a.beat_confidence) >= MIN_DJ;
    let end = if trusted { on_downbeat(a, anchor, 4.0 * beat) } else { anchor };
    let latest = end - wanted;
    if end <= 0.0 || latest < CLEAR { return None }
    let from = if trusted { aligned(a, latest, end - 0.05, true, CLEAR) } else { latest };
    let to = from + wanted;
    if to > length + 0.05 { return None }
    let matched = tier(a, b).0 == Tier::Beatmatched;
    let next_bpm = fin(b.bpm);
    let into = align(bpm, next_bpm);
    let rate = rate_for(if next_bpm > 0.0 && reachable(bpm, next_bpm) { round_rate(1.0 / tempo_ratio(bpm, next_bpm)) } else { 1.0 });
    let cue = start_point(b);
    if next > 0.0 && cue + wanted * rate + CLEAR > next { return None }
    Some(Plan {
        visible: true, from, to, fade: wanted, cue, rate, beats,
        bass_swap: matched || !a.low_energy_curve.is_empty() || !b.low_energy_curve.is_empty(),
        bass_at: bass_at(a, b, from, cue, beat, if into > 0.0 { 60.0 / into } else { beat }, wanted, beats),
        sweep: if matched { 0.0 } else { 1.0 },
        vocals: vocals(a, b, from, to, cue, rate),
        bpm, next_bpm: into,
        beat: if trusted { beat } else { 0.0 },
        style: if matched { Style::Blend } else { Style::Filter },
        ..Default::default()
    })
}
fn on_downbeat(a: &Analysis, t: f64, reach: f64) -> f64 { at_or_before(&a.downbeats, t, reach, 0.0).unwrap_or(t) }
/// Beat on beat, so that the next song's drop comes where this one's phrase ends.
fn phrase_switch(a: &Analysis, b: &Analysis, length: f64, next: f64) -> Option<Plan> {
    if !harmonic(key(a), key(b)) || tier(a, b).0 != Tier::Beatmatched { return None }
    let bpm = fin(a.bpm);
    let into = align(bpm, fin(b.bpm));
    let ratio = bpm / into;
    let (length, next) = (fin(length).max(fin(a.duration)), fin(next).max(fin(b.duration)));
    if length <= 0.0 || next <= 0.0 { return None }
    let (beat, next_beat) = (60.0 / bpm, 60.0 / into);
    let drop = mix_in(b, latest_cue(next))?;
    let content = Some(fin(a.content_end_time)).filter(|v| *v != 0.0).unwrap_or(length);
    let anchor = rank_outs(a, content).into_iter().next().map_or((content, true), |r| (r.time, r.kind == "content_end"));
    let end = CLEAR.max(length.min(anchor.0) - if anchor.1 { (8.0 * beat).min(MAX_LOST) } else { 0.0 });
    let audible = audible_start(b);
    let runway = (drop - audible).max(0.0) / next_beat;
    let most = ((16.0 / next_beat).floor() / 4.0).floor() as i32 * 4;
    if most < 4 { return None }
    let mut beats = 16.min(most).min((runway / 4.0).floor() as i32 * 4).max(4);
    let clashes = |n: i32| {
        let (from, cue) = (end - n as f64 * beat, audible.max(drop - n as f64 * next_beat));
        let (out, sung) = (vocals_between(a, from, end), vocals_between(b, cue, drop));
        both_sung(a, b, from, end, cue, next_beat / beat).is_some_and(|v| v > VOCAL_CLASH) || clash(out, sung)
            || n > 8 && out.is_some_and(|v| v >= VOCAL) && vocals_between(a, from, end - 8.0 * beat).is_some_and(|v| v >= VOCAL)
    };
    while clashes(beats) && beats > 4 { beats -= 4 }
    let beats = beats.min(runway.floor() as i32);
    if beats < 1 { return None }
    let (out, overlap) = (beats as f64 * beat, beats as f64 * next_beat);
    if next - CLEAR < drop { return None }
    let handoff = (drop + 8.0 * next_beat).min(next - CLEAR);
    let cue = handoff - overlap;
    if cue < audible - 0.05 { return None }
    let from = at_or_before(&a.downbeats, end - out, f64::INFINITY, 0.0).unwrap_or(end - out);
    let to = from + out;
    if from < CLEAR || to > length + 0.05 || cue + overlap + CLEAR > next || !(MIN_RATE..=MAX_RATE).contains(&ratio) { return None }
    let rate = rate_for(ratio);
    Some(Plan {
        visible: true, from, to, fade: to - from, cue, rate, beats: beats as u32, bass_swap: true,
        bass_at: bass_at(a, b, from, cue, beat, next_beat, overlap, beats as u32),
        vocals: vocals(a, b, from, to, cue, rate),
        bpm, next_bpm: into, beat, style: Style::Blend,
        ..Default::default()
    })
}
/// The low end decides what a mix without matching beats does.
fn variant(a: &Analysis, b: &Analysis, exit: f64, beat: f64) -> Variant {
    let window = 8.0 * if beat > 0.0 { beat } else { 0.5 };
    let entry = start_point(b);
    let kick = |c: &[Level], from: f64, to: f64| average(c, from, to).zip(reference(c)).is_some_and(|(v, r)| v / r >= 0.5);
    if kick(&a.low_energy_curve, exit - window, exit) && kick(&b.low_energy_curve, entry, entry + window) { Variant::BassHandoff } else { Variant::Sweep }
}
/// Two calm passages take twice as long.
fn calm(a: &Analysis, b: &Analysis, exit: f64, beat: f64) -> bool {
    let (ma, mb, window, entry) = (mean(&a.energy_curve), mean(&b.energy_curve), 8.0 * beat, start_point(b));
    if beat <= 0.0 || ma <= 0.0 || mb <= 0.0 { return false }
    matches!((average(&a.energy_curve, exit - window, exit), average(&b.energy_curve, entry, entry + window)), (Some(x), Some(y)) if x / ma < 0.7 && y / mb < 0.7)
}
fn mixed(a: &Analysis, b: &Analysis, anchor: f64, content_end: bool, next: f64) -> Plan {
    let (bpm, next_bpm) = (fin(a.bpm), fin(b.bpm));
    let both = bpm > 0.0 && next_bpm > 0.0;
    let far = both && !reachable(bpm, next_bpm);
    let (sure, sure2) = (fin(a.beat_confidence), fin(b.beat_confidence));
    let grid = if bpm > 0.0 && sure >= MIN_DJ { 60.0 / bpm } else { 0.0 };
    let variant = variant(a, b, anchor, if bpm > 0.0 { 60.0 / bpm } else { 0.0 });
    let calm = calm(a, b, anchor, grid);
    let conflict = vocal_conflict(a, b);
    let (overlap, beats, rate) = if !both { (8.0, 0, 1.0) } else {
        let base = if far { if variant == Variant::Sweep { 12 } else { 8 } } else if key_clash(a, b) || conflict { 8 } else { 16 };
        let beats = (base * if calm { 2 } else { 1 }).clamp(4, 32);
        let beat = 60.0 / bpm;
        let most = if calm { 16.0 } else { 12.0 };
        (whole_bars(clamp(beats as f64 * beat, if bpm >= 140.0 { 6.0 } else { 4.0 }, most), beat, most), beats, if far { 1.0 } else { round_rate(1.0 / tempo_ratio(bpm, next_bpm)) })
    };
    let hand_bpm = if bpm > 0.0 { bpm } else { next_bpm };
    let lockable = both && !far && sure >= MIN_BEATMATCH && sure2 >= MIN_BEATMATCH;
    let blend = rate >= 1.0 && (both && (1.0 - tempo_ratio(bpm, next_bpm)).abs() <= 0.05 && (sure >= 0.2 || sure2 >= 0.2) || lockable);
    let end = (anchor - if blend && content_end { (8.0 * 60.0 / bpm).min(MAX_LOST) } else { 0.0 }).max(0.0);
    let end = if grid > 0.0 { on_downbeat(a, end, 4.0 * grid) } else { end };
    let most = if !blend { if variant == Variant::Sweep { 8.0 } else { 7.0 } } else if calm { 16.0 } else { 12.0 };
    let most = [if hand_bpm > 0.0 { 32.0 * 60.0 / hand_bpm } else { most }, most, end * 0.4, if next > 0.0 { next * 0.4 } else { most }].into_iter().fold(f64::INFINITY, f64::min);
    let beat = if hand_bpm > 0.0 { 60.0 / hand_bpm } else { 0.5 };
    let hand = if hand_bpm > 0.0 { clamp(4.0 * 60.0 / hand_bpm, 2.0, 5.0) } else { 4.0 };
    let least = (end - most).max(0.0);
    let (from, cue) = if blend && beat > 0.0 {
        let drop = cue_point(b, latest_cue(next));
        let into = align(bpm, next_bpm);
        let wanted = if into > 0.0 { drop + 8.0 * 60.0 / into } else { drop };
        let handoff = if next - CLEAR >= drop { wanted.min(next - CLEAR) } else { drop };
        let total = whole_bars(clamp(handoff / rate.max(0.8), 12f64.min(most), most), beat, most);
        let from = aligned(a, (end - total).max(0.0), end - 0.05, true, least);
        (from, (handoff - (end - from) * rate).max(0.0))
    } else {
        let total = whole_bars(clamp(overlap, hand.min(most), most), beat, most);
        (aligned(a, (end - total).max(0.0), end - 0.05, false, least), start_point(b))
    };
    let unknown = conflict && (a.vocal_activity_mask.is_empty() || b.vocal_activity_mask.is_empty());
    let vocals = vocals(a, b, from, end, cue, rate).max(if unknown { 0.55 } else { 0.0 });
    Plan {
        visible: true, from, to: end, fade: end - from, cue, rate: rate_for(rate), beats,
        bass_swap: blend || !a.low_energy_curve.is_empty() || !b.low_energy_curve.is_empty(),
        style: if blend { Style::Blend } else { Style::Filter },
        sweep: if blend { 0.0 } else { 1.0 },
        variant: if blend || vocals >= 0.18 { Variant::Sweep } else { variant },
        vocals, beat: grid, reason: "smart-duration".into(),
        ..Default::default()
    }
}
/// The end of one song faded into the start of the next, for so many seconds.
fn standard(length: f64, now: f64, fade: f64) -> Plan {
    let fade = clamp(fade, 1.0, 12.0);
    let from = (length - fade).max(0.0);
    Plan { visible: true, start: now >= from, from, to: length, fade, reason: "standard".into(), ..Default::default() }
}
/// Puts two songs together. `now` is where the first one is; `bars` is 0, 8 or 16.
pub fn plan(a: &Analysis, b: &Analysis, out: Side, into: Side, now: f64, fade: f64, smart: bool, bars: u32) -> Plan {
    let mut p = unclamped(a, b, out, into, now, fade, smart, bars);
    if p.blocked || out.seconds <= 0.0 { return p }
    let earliest = (out.seconds - WINDOW).max(0.0);
    if p.from < earliest {
        p.to = p.to.max(earliest);
        (p.start, p.from, p.fade) = (now >= earliest, earliest, p.to - earliest);
    }
    p.cue = p.cue.min(WINDOW);
    p
}
fn unclamped(a: &Analysis, b: &Analysis, out: Side, into: Side, now: f64, fade: f64, smart: bool, bars: u32) -> Plan {
    let (length, now) = (fin(out.seconds), fin(now).max(0.0));
    if length <= 0.0 { return blocked("no-duration", 0.0) }
    let fade = clamp(fade, 1.0, 12.0);
    if !smart { return standard(length, now, fade) }
    if length < 45.0 { return blocked("short-duration-guard", length) }
    let content = Some(fin(a.content_end_time)).filter(|c| *c > 0.0 && *c <= length).unwrap_or(length);
    let outs = rank_outs(a, content);
    let (first, last) = outs.first().map_or((content, true), |r| (r.time, r.kind == "content_end"));
    if spoken_or_live(&out) || spoken_or_live(&into) { return blocked("blocked-speech-or-live", 0.0) }
    let wanted = length.min(first);
    let anchor = if now >= wanted - 0.05 && wanted < content - 1.0 { content } else { wanted };
    let (tier, why) = tier(a, b);
    let told = |mut p: Plan, name: &str, why: Vec<&'static str>| {
        p.start = now >= p.from;
        p.reason = format!("{}{name}", if p.start { "" } else { "before-" });
        p.why = why;
        p
    };
    let plain = |end: f64| { let from = (end - fade).max(0.0); Plan { visible: true, from, to: end, fade: end - from, cue: start_point(b), ..Default::default() } };
    if tier == Tier::Plain { return told(plain(anchor), "plain-crossfade", why) }
    let next = fin(b.duration).max(fin(into.seconds));
    if fin(a.bpm) > 0.0 && fin(b.bpm) > 0.0 && !reachable(a.bpm, b.bpm) && (key_clash(a, b) || vocal_conflict(a, b)) {
        let mut p = plain(content);
        p.vocals = vocals(a, b, p.from, p.to, p.cue, 1.0);
        return told(p, "unmixable-crossfade", [why, vec!["unmixable-pair"]].concat());
    }
    if bars == 8 || bars == 16 {
        if let Some(p) = phrase_bars(a, b, length, next, bars, anchor).filter(|p| now < p.to) { return capped(told(p, &format!("phrase-{bars}-bar"), why), b, next) }
    }
    if let Some(p) = phrase_switch(a, b, length, next).filter(|p| now < p.to) { return capped(told(p, "phrase-switch", why), b, next) }
    let mut p = mixed(a, b, anchor, last, next);
    // Somewhere else, perhaps, they don't sing over each other.
    if p.vocals > 0.3 && now < p.from {
        let other = outs.iter().filter(|r| (r.time - anchor).abs() > 1.0 && r.time <= length).take(3).map(|r| mixed(a, b, r.time, r.kind == "content_end", next)).filter(|q| now < q.from).min_by(|x, y| x.vocals.total_cmp(&y.vocals));
        if let Some(q) = other.filter(|q| q.vocals <= p.vocals * 0.5) { p = q }
    }
    capped(told(p, "smart-duration", why), b, next)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Cue;
    fn track(bpm: f64, key: &str, vocal: f64, bass: Option<f64>) -> Analysis {
        let (duration, beat) = (200.0, 60.0 / bpm);
        let downbeats: Vec<f64> = std::iter::successors(Some(0.5), |t| Some(t + 4.0 * beat)).take_while(|t| *t < duration - 1.0).collect();
        let energy: Vec<Level> = (0..400).map(|i| Level { time: i as f64 / 2.0, energy: 1.0 }).collect();
        Analysis {
            duration, bpm, beat_interval: beat, beat_confidence: 0.9, first_beat: 0.5, key: key.into(), key_confidence: 0.9, audible_start_time: Some(0.5), content_end_time: duration - 2.0,
            phrase_boundaries: downbeats.iter().copied().step_by(8).collect(), mix_in_time: downbeats[4], downbeats, vocal_probability: vocal,
            low_energy_curve: bass.map_or(vec![], |b| energy.iter().map(|p| Level { energy: b, ..*p }).collect()), energy_curve: energy, ..Default::default()
        }
    }
    fn of(a: &Analysis, b: &Analysis, bars: u32) -> Plan { unclamped(a, b, Side { seconds: a.duration, ..Default::default() }, Side { seconds: b.duration, ..Default::default() }, 10.0, 6.0, true, bars) }
    fn near(a: f64, b: f64, by: f64) { assert!((a - b).abs() <= by, "{a} is not {b}") }
    #[test]
    fn an_unmixable_pair_is_crossfaded_at_the_end_into_the_intro() {
        let (a, b) = (track(120.0, "C major", 0.9, None), track(94.0, "F♯ major", 0.9, None));
        let p = of(&a, &b, 0);
        assert_eq!(p.style, Style::EqualPower);
        near(p.to, a.content_end_time, 1e-6);
        near(p.cue, 0.5, 1e-6);
        assert_eq!(p.rate, 1.0);
        assert!(p.why.contains(&"unmixable-pair"));
    }
    #[test]
    fn songs_of_other_tempi_are_filtered_as_their_low_end_says() {
        let p = of(&track(120.0, "C major", 0.1, None), &track(94.0, "C major", 0.1, None), 0);
        assert_eq!(p.style, Style::Filter);
        assert!(p.fade <= 8.0);
        let bass = |a, b| of(&track(120.0, "C major", 0.1, a), &track(94.0, "C major", 0.1, b), 0).variant;
        assert_eq!(bass(Some(1.0), Some(1.0)), Variant::BassHandoff);
        assert_eq!(bass(Some(1.0), None), Variant::Sweep);
    }
    #[test]
    fn an_unmatched_pair_enters_at_its_intro() {
        let silent = |mut t: Analysis| { t.vocal_activity_mask = vec![0.0; t.energy_curve.len()]; t };
        let mut a = silent(track(120.0, "C major", 0.1, None));
        a.content_end_time = 180.0;
        let p = of(&a, &silent(track(94.0, "C major", 0.1, Some(1.0))), 0);
        assert_eq!(p.style, Style::Filter);
        near(p.cue, 0.5, 1e-6);
    }
    #[test]
    fn two_sung_songs_are_swept() {
        let mut b = track(130.0, "C major", 0.9, Some(1.0));
        b.beat_confidence = 0.4;
        let p = of(&track(120.0, "C major", 0.9, Some(1.0)), &b, 0);
        assert_eq!((p.style, p.variant), (Style::Filter, Variant::Sweep));
        assert!(p.vocals >= 0.5);
    }
    #[test]
    fn a_slower_song_is_sped_up_and_a_faster_one_left_alone() {
        let a = track(120.0, "C major", 0.1, None);
        let p = of(&a, &track(111.0, "C major", 0.1, None), 0);
        assert_eq!(p.style, Style::Blend);
        near(p.rate, 120.0 / 111.0, 1e-3);
        for bpm in [135.0, 136.0] {
            let p = of(&a, &track(bpm, "C major", 0.1, None), 0);
            assert_eq!((p.style, p.rate), (Style::Filter, 1.0), "{bpm}");
        }
    }
    #[test]
    fn never_skips_more_than_a_quarter() {
        let mut b = track(120.0, "C major", 0.1, None);
        b.mix_in_time = b.downbeats[70];
        b.mix_in_candidates = vec![Cue { time: b.downbeats[70], score: 1.0, kind: "main_drop".into() }];
        assert!(b.mix_in_time > 50.0);
        assert!(of(&track(120.0, "C major", 0.1, None), &b, 0).cue <= 50.0 + 1e-6);
    }
    #[test]
    fn overlaps_are_whole_bars() {
        let p = of(&track(120.0, "C major", 0.1, None), &track(110.0, "G major", 0.1, None), 0);
        let bars = p.fade / (4.0 * p.beat);
        near(bars, bars.trunc(), 1e-6);
    }
    #[test]
    fn so_many_bars_are_so_many_bars() {
        let a = track(120.0, "C major", 0.1, None);
        for n in [8, 16] {
            let p = of(&a, &track(120.0, "C major", 0.1, None), n);
            assert_eq!((p.style, p.beats), (Style::Blend, n * 4));
            near(p.fade, n as f64 * 2.0, 1e-6);
            near(p.to - p.from, p.fade, 1e-6);
            assert!(a.downbeats.iter().any(|d| (d - p.from).abs() < 1e-6) && p.to <= 200.0);
        }
        near(of(&a, &track(111.0, "C major", 0.1, None), 8).rate, 120.0 / 111.0, 1e-3);
    }
    #[test]
    fn talk_and_concerts_are_left_alone() {
        let is = |title, artist, album| spoken_or_live(&Side { title, artist, album, seconds: 0.0 });
        for (t, a, l) in [("Live It Up (feat. Pitbull)", "Nicky Jam, Will Smith & Era Istrefi", ""), ("Live Your Life", "T.I.", ""), ("Live While We're Young", "One Direction", ""), ("Live Forever", "Oasis", "Definitely Maybe"), ("Lightning Crashes", "Live", "Throwing Copper"), ("Performance", "Some Artist", "")] { assert!(!is(t, a, l), "{t}") }
        for (t, a, l) in [("Bohemian Rhapsody (Live)", "Queen", ""), ("Creep [Live]", "Radiohead", ""), ("Yellow (Live at Glastonbury 2016)", "Coldplay", ""), ("Song (Acoustic Live)", "Artist", ""), ("Hello - Live", "Adele", ""), ("Hello – Live from the Royal Albert Hall", "Adele", ""), ("Song", "Artist", "Live at Wembley"), ("Song", "Artist", "Live: At The Hall"), ("Episode 12: Interview", "Some Podcast", ""), ("Chapter 1", "Narrator", "The Hobbit (Audiobook)")] { assert!(is(t, a, l), "{t}") }
    }
}
