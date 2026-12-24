//! Keeps what was measured, so that a song is only listened to once.
use crate::Analysis;
use std::path::{Path, PathBuf};

const VERSION: u32 = 3;
const MOST: usize = 2000;
/// The name the older app gave the same song's file.
fn path(dir: &Path, id: &str) -> PathBuf {
    let hash = id.encode_utf16().fold(0u32, |h, c| h.wrapping_mul(31).wrapping_add(c as u32));
    dir.join(format!("{hash}_{}.json", id.encode_utf16().count()))
}
pub fn load(dir: &Path, id: &str) -> Option<Analysis> {
    if id.trim().is_empty() { return None }
    let p = path(dir, id);
    let text = std::fs::read(&p).ok()?;
    let read = || { let v: serde_json::Value = serde_json::from_slice(&text).ok()?; (v["version"] == VERSION).then(|| serde_json::from_value(v).ok())? };
    let got = read();
    if got.is_none() { let _ = std::fs::remove_file(p); }
    got
}
pub fn save(dir: &Path, id: &str, a: &Analysis) {
    if id.trim().is_empty() || !a.usable() { return }
    let short = |v: f64| if v.is_finite() { (v * 1000.0).round() / 1000.0 } else { 0.0 };
    let mut a = a.clone();
    for v in [&mut a.downbeats, &mut a.phrase_boundaries, &mut a.vocal_activity_mask] { v.iter_mut().for_each(|x| *x = short(*x)) }
    for v in [&mut a.energy_curve, &mut a.low_energy_curve] { v.iter_mut().for_each(|p| (p.time, p.energy) = (short(p.time), short(p.energy))) }
    for v in [&mut a.mix_in_candidates, &mut a.mix_out_candidates] { v.iter_mut().for_each(|c| (c.time, c.score) = (short(c.time), short(c.score))) }
    let Ok(mut v) = serde_json::to_value(&a) else { return };
    v["version"] = VERSION.into();
    let p = path(dir, id);
    let part = p.with_extension("tmp");
    let _ = std::fs::create_dir_all(dir);
    if std::fs::write(&part, v.to_string()).and_then(|_| std::fs::rename(&part, &p)).is_err() { let _ = std::fs::remove_file(part); }
    let mut all: Vec<_> = std::fs::read_dir(dir).into_iter().flatten().flatten().filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path()))).collect();
    if all.len() > MOST {
        all.sort();
        for (_, p) in &all[..all.len() - MOST] { let _ = std::fs::remove_file(p); }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn keeps_what_was_measured() {
        let dir = std::env::temp_dir().join(format!("bitchord-mix-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let a = Analysis { bpm: 120.0, duration: 200.0, downbeats: vec![0.5004, 2.5], audible_start_time: Some(0.25), key: "C♯ minor".into(), energy_curve: vec![crate::Level { time: 0.25, energy: 0.5 }], ..Default::default() };
        assert!(load(&dir, "abc").is_none());
        save(&dir, "abc", &a);
        assert!(dir.join("96354_3.json").exists());
        let b = load(&dir, "abc").unwrap();
        assert_eq!((b.downbeats.clone(), b.key.clone(), b.audible_start_time, b.energy_curve.clone()), (vec![0.5, 2.5], a.key.clone(), a.audible_start_time, a.energy_curve.clone()));
        save(&dir, "none", &Analysis::default());
        assert!(load(&dir, "none").is_none());
        // What the older app wrote is read too.
        std::fs::write(path(&dir, "old"), r#"{"version":3,"duration":10.0,"bpm":90.0,"headBeats":null,"vocalWindows":[],"mixInCandidates":[{"time":1.0,"score":0.5,"type":"phrase"}]}"#).unwrap();
        assert_eq!(load(&dir, "old").unwrap().mix_in_candidates[0].kind, "phrase");
        std::fs::write(path(&dir, "old"), r#"{"version":2,"bpm":90.0}"#).unwrap();
        assert!(load(&dir, "old").is_none() && !path(&dir, "old").exists());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
