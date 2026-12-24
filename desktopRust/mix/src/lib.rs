/*
 * The policy and the planner are ported from Orchard (https://github.com/SFG5453/Orchard).
 *
 * Copyright (C) 2026 SFG545 (original Orchard implementation)
 * Copyright (C) 2026 Kushagra Singh (BitChord adaptation)
 *
 * Orchard's original source is licensed under the GNU Affero General Public
 * License, version 3 or later. Per AGPLv3 section 13, this file is combined
 * here into BitChord -- a work licensed under the GNU General Public
 * License, version 3 or later -- and remains itself governed by the AGPLv3
 * as part of that combination.
 */
//! Automix: what a song is like, and how two of them are best put together.
pub mod measure;
pub mod plan;
pub mod policy;
pub mod store;
pub use plan::{plan, Plan, Side, Style, Variant};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Default, Serialize, Deserialize)]
pub struct Level { pub time: f64, pub energy: f64 }
/// A place where a mix could begin or end.
#[derive(Clone, Debug, PartialEq, Default, Serialize, Deserialize)]
pub struct Cue { pub time: f64, pub score: f64, #[serde(rename = "type")] pub kind: String }
/// What was measured of a song. Times are seconds.
#[derive(Clone, Debug, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Analysis {
    pub duration: f64,
    pub bpm: f64,
    pub beat_interval: f64,
    pub beat_confidence: f64,
    pub first_beat: f64,
    pub downbeats: Vec<f64>,
    pub phrase_boundaries: Vec<f64>,
    pub key: String,
    pub key_confidence: f64,
    pub audible_start_time: Option<f64>,
    pub pickup_time: Option<f64>,
    pub intro_end_time: f64,
    pub outro_start_time: f64,
    pub content_end_time: f64,
    pub mix_in_time: f64,
    pub mix_out_time: f64,
    pub mix_in_candidates: Vec<Cue>,
    pub mix_out_candidates: Vec<Cue>,
    pub energy_curve: Vec<Level>,
    pub low_energy_curve: Vec<Level>,
    /// How likely someone sings, for every point of the energy curve.
    pub vocal_activity_mask: Vec<f64>,
    pub vocal_probability: f64,
}
impl Analysis {
    pub fn usable(&self) -> bool { self.bpm > 0.0 }
    /// Seconds per beat, or 0.
    pub fn beat(&self) -> f64 { if fin(self.beat_interval) > 0.0 { self.beat_interval } else if fin(self.bpm) > 0.0 { 60.0 / self.bpm } else { 0.0 } }
}
/// What is known of a song's analysis.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Known { #[default] Waiting, Analysing, Refining, Analysed, Failed }
/// 0 for what isn't a number.
pub(crate) fn fin(v: f64) -> f64 { if v.is_finite() { v } else { 0.0 } }
