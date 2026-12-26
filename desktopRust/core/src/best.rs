//! Finds the part of a song people replay most, or failing that its chorus.
use crate::Held as _;
use crate::text::now_ms;
use crate::yt::client;
use crate::{log, Res};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::path::Path;
use std::sync::Mutex;

const HEAD: i64 = 5_000;
const TAIL: i64 = 30_000;
const SHORTEST: i64 = 60_000;
const FEWEST: usize = 10;
const LOWEST: f32 = 0.05;
const DAY: i64 = 24 * 3600 * 1000;
/// How often each part of a song is replayed, next to the rest of it.
#[derive(Clone, Debug, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Heat { pub segment_ms: i64, pub intensity: Vec<f32>, fetched_at: i64 }
impl Heat {
    fn known(&self) -> bool { self.segment_ms > 0 && !self.intensity.is_empty() }
    pub fn length(&self) -> i64 { self.segment_ms * self.intensity.len() as i64 }
}
#[derive(Default, Serialize, Deserialize)]
struct Kept { version: u32, heats: HashMap<String, Heat> }
static KEPT: Mutex<Option<Kept>> = Mutex::new(None);
/// How a video is replayed, if YouTube tells. Kept in `file`.
pub fn heat(id: &str, file: &Path) -> Option<Heat> {
    let now = now_ms();
    let had = {
        let mut k = KEPT.held();
        let k = k.get_or_insert_with(|| std::fs::read(file).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default());
        k.heats.get(id).cloned()
    };
    if let Some(h) = had.as_ref().filter(|h| now - h.fetched_at < if h.known() { 30 } else { 7 } * DAY) { return Some(h.clone()).filter(Heat::known) }
    let answer: Res<Value> = client::web_next(id);
    let Ok(answer) = answer.map_err(|e| log!("no replay curve of {id}: {e}")) else { return had.filter(Heat::known) };
    let new = Heat { fetched_at: now, ..parse(&answer).unwrap_or_default() };
    let mut k = KEPT.held();
    let k = k.get_or_insert_with(Kept::default);
    k.version = 1;
    k.heats.insert(id.into(), new.clone());
    while k.heats.len() > 500 { if let Some(old) = k.heats.iter().min_by_key(|h| h.1.fetched_at).map(|h| h.0.clone()) { k.heats.remove(&old); } }
    if let Ok(t) = serde_json::to_vec(k) { let _ = std::fs::write(file, t); }
    Some(new).filter(Heat::known)
}
fn find<'a>(v: &'a Value, key: &str, out: &mut Vec<&'a Value>) {
    match v {
        Value::Object(m) => for (k, v) in m { if k == key { out.push(v) } else { find(v, key, out) } },
        Value::Array(a) => for v in a { find(v, key, out) },
        _ => {}
    }
}
fn parse(answer: &Value) -> Option<Heat> {
    let mut all = vec![];
    find(answer, "macroMarkersListEntity", &mut all);
    let list = all.iter().map(|e| &e["markersList"]).find(|l| l["markerType"] == "MARKER_TYPE_HEATMAP")?;
    let num = |v: &Value| v.as_f64().or_else(|| v.as_str()?.parse().ok());
    let mut marks: Vec<(i64, i64, f32)> = list["markers"].as_array()?.iter()
        .filter_map(|m| Some((num(&m["startMillis"])? as i64, num(&m["durationMillis"])? as i64, (num(&m["intensityScoreNormalized"])? as f32).clamp(0.0, 1.0)))).collect();
    if marks.len() < FEWEST { return None }
    marks.sort_by_key(|m| m.0);
    let mut long: Vec<i64> = marks.iter().map(|m| m.1).collect();
    long.sort();
    let segment_ms = long[marks.len() / 2];
    (segment_ms > 0).then(|| Heat { segment_ms, intensity: marks.iter().map(|m| m.2).collect(), fetched_at: 0 })
}
/// Where the most replayed part begins.
fn peak(h: &Heat, length: i64) -> Option<i64> {
    let length = if length > 0 { length } else { h.length() };
    let (n, seg) = (h.intensity.len(), h.segment_ms);
    if length < SHORTEST || n < FEWEST { return None }
    let around = |ms: f64, least: usize| ((ms / seg as f64).round() as usize).max(least);
    let half = around(4_500.0, 1);
    let smooth: Vec<f32> = (0..n).map(|i| { let part = &h.intensity[i.saturating_sub(half)..(i + half + 1).min(n)]; part.iter().sum::<f32>() / part.len() as f32 }).collect();
    // Songs are replayed less towards their end, so a part is measured against what surrounds it.
    let wide = around(45_000.0, 3);
    let trend: Vec<f32> = (0..n).map(|i| {
        let mut part = smooth[i.saturating_sub(wide).max(1)..(i + wide + 1).min(n)].to_vec();
        part.sort_by(f32::total_cmp);
        part[part.len() / 2]
    }).collect();
    let above = |v: f32, i: usize| v / trend[i].max(LOWEST) - 1.0;
    let head = HEAD.max(2 * seg);
    let may = |i: usize| { let at = i as i64 * seg; at >= head && at <= length - TAIL };
    let mut top: Option<usize> = None;
    for i in (0..n).filter(|i| may(*i)) { if top.is_none_or(|t| above(smooth[i], i) > above(smooth[t], t)) { top = Some(i) } }
    let top = top?;
    if above(smooth[top], top) < 0.08 || smooth[top] - trend[top] < 0.03 { return None }
    let floor = above(smooth[top], top) * 0.5;
    let mut start = top;
    while start > 0 && may(start - 1) && above(smooth[start - 1], start - 1) >= floor { start -= 1 }
    let jump = (start..=top).find(|&i| above(h.intensity[i], i) >= floor).unwrap_or(start);
    Some(jump as i64 * seg)
}
/// The first time the words come that come most often. Lines are when they are sung, in ms, and what is sung.
fn chorus(lines: &[(i64, String)], length: i64) -> Option<i64> {
    if (1..SHORTEST).contains(&length) || lines.len() < 4 { return None }
    let keys: Vec<String> = lines.iter().map(|l| l.1.to_lowercase().chars().filter(|c| c.is_alphanumeric()).collect()).collect();
    let mut counts: HashMap<&str, usize> = HashMap::new();
    for k in keys.iter().filter(|k| k.encode_utf16().count() >= 4) { *counts.entry(k).or_default() += 1 }
    let most = *counts.values().max()?;
    if most < 2 { return None }
    let limit = if length > 0 { length - TAIL } else { i64::MAX };
    let count = |i: usize| counts.get(&*keys[i]).copied().unwrap_or(0);
    let first = (0..keys.len()).find(|&i| count(i) == most && (HEAD..=limit).contains(&lines[i].0))?;
    let mut start = first;
    while start > 0 {
        let c = count(start - 1);
        if c < 2 || c + 1 < most || lines[start - 1].0 < HEAD || first - start >= 4 { break }
        start -= 1;
    }
    Some(lines[start].0)
}
/// Moves to the beginning of a line, if one is near.
fn snap(at: i64, lines: &[(i64, String)]) -> i64 {
    let near = lines.iter().map(|l| l.0).filter(|t| (at - 4_000..=at + 1_500).contains(t)).min_by_key(|t| (t - at).abs() + if *t > at { 1_500 } else { 0 });
    near.map_or(at - 1_000, |t| t - 250).max(0)
}
/// Where the best part of a song begins, in ms, if anything tells.
pub fn part(heat: Option<&Heat>, lines: &[(i64, String)], length: i64) -> Option<i64> {
    let length = if length > 0 { length } else { heat.map_or(0, Heat::length) };
    heat.and_then(|h| peak(h, length)).or_else(|| chorus(lines, length)).map(|t| snap(t, lines))
}
#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    fn curve(top: f32) -> Heat { Heat { segment_ms: 2000, intensity: (0..100).map(|i| match i { 0 => 1.0, 40..=48 => top, _ => 0.4 - i as f32 * 0.001 }).collect(), fetched_at: 0 } }
    fn words(w: &[(i64, &str)]) -> Vec<(i64, String)> { w.iter().map(|w| (w.0, w.1.into())).collect() }
    #[test]
    fn the_most_replayed_part_is_found() {
        assert_eq!(part(Some(&curve(0.9)), &[], 200_000), Some(79_000));
        assert_eq!(part(Some(&curve(0.9)), &words(&[(78_200, "x"), (90_000, "y")]), 0), Some(77_950));
        assert_eq!(part(Some(&curve(0.37)), &[], 200_000), None);
        assert_eq!(part(Some(&curve(0.9)), &[], 50_000), None);
    }
    #[test]
    fn a_chorus_is_what_is_sung_most() {
        let w = words(&[(1_000, "Hey"), (12_000, "First verse here"), (20_000, "Come on home"), (24_000, "Take me HOME!"), (40_000, "Second verse"), (60_000, "Come on, home"), (64_000, "Take me home"), (70_000, "take me home")]);
        assert_eq!(part(None, &w, 180_000), Some(19_750));
        assert_eq!(part(None, &w[..3], 180_000), None);
        assert_eq!(part(None, &w, 30_000), None);
    }
    #[test]
    fn curves_are_read() {
        let marks: Vec<Value> = (0..12).map(|i| json!({"startMillis": (i * 1500).to_string(), "durationMillis": "1500", "intensityScoreNormalized": i as f64 / 11.0})).collect();
        let v = json!({"frameworkUpdates": {"mutations": [{"payload": {"macroMarkersListEntity": {"markersList": {"markerType": "MARKER_TYPE_CHAPTERS"}}}}, {"payload": {"macroMarkersListEntity": {"markersList": {"markerType": "MARKER_TYPE_HEATMAP", "markers": marks}}}}]}});
        let h = parse(&v).unwrap();
        assert_eq!((h.segment_ms, h.intensity.len(), h.length()), (1500, 12, 18_000));
        assert!(parse(&json!({})).is_none());
    }
}
