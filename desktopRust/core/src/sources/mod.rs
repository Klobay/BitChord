//! The places a song's sound can come from, and asking them in their order: what the listener added themselves
//! first, then JioSaavn, then YouTube, which has everything.
//!
//! YouTube is asked at the same time as the others, so a song never waits for a slow one. When a better copy
//! turns up after it began, the player changes over to that.
use crate::Shared as _;
pub mod addon;
mod modules;
mod saavn;

use crate::matching::Target;
use crate::model::{Found, Song};
use crate::stream::{self, Format, Stream, Want};
use crate::{log, yt, Res};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashSet;
use std::sync::atomic::{AtomicUsize, Ordering::*};
use std::sync::mpsc::{channel, RecvTimeoutError};
use std::sync::{Arc, OnceLock, RwLock};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug, Serialize, Deserialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum Kind {
    Addon,
    #[serde(rename = "CUSTOM_MODULE")]
    Module,
    JioSaavn,
    YouTube,
}
impl Kind {
    pub fn rank(self) -> u8 { match self { Kind::Addon | Kind::Module => 0, Kind::JioSaavn => 2, Kind::YouTube => 3 } }
    pub fn label(self) -> &'static str { match self { Kind::Addon => "Addon", Kind::Module => "Custom module", Kind::JioSaavn => "JioSaavn", Kind::YouTube => "YouTube Music" } }
    pub fn labels(self) -> &'static [&'static str] {
        match self { Kind::Addon => &["FLAC", "Lossless", "Hi-Res"], Kind::Module => &["FLAC", "Lossless", "Hi-Res", "Plugins"], Kind::JioSaavn => &["High Quality", "320kbps"], Kind::YouTube => &["Lossy", "Full catalogue", "Radio"] }
    }
    pub fn needs_server(self) -> bool { self.mine() }
    /// Added by the listener, so it can be moved and removed.
    pub fn mine(self) -> bool { matches!(self, Kind::Addon | Kind::Module) }
    pub fn lossless(self) -> bool { self.mine() }
}
/// The best quality that is wanted.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Ceiling { Low, Medium, High, #[default] Lossless }
impl Ceiling {
    pub fn named(n: &str) -> Ceiling { match n.trim().to_uppercase().as_str() { "LOW" => Ceiling::Low, "MEDIUM" | "STANDARD" => Ceiling::Medium, "HIGH" => Ceiling::High, _ => Ceiling::Lossless } }
    pub fn permits(self, k: Kind) -> bool { match self { Ceiling::Lossless => true, Ceiling::High => !k.lossless(), _ => k == Kind::YouTube } }
}
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Config {
    pub id: String,
    pub kind: Kind,
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub base_url: String,
    #[serde(default = "yes")]
    pub enabled: bool,
    /// What the addon last said of saving its songs.
    #[serde(default = "yes")]
    pub allow_downloads: bool,
}
fn yes() -> bool { true }
impl Config {
    pub fn new(id: &str, kind: Kind) -> Config { Config { id: id.into(), kind, label: String::new(), base_url: String::new(), enabled: true, allow_downloads: true } }
    pub fn name(&self) -> String {
        if !self.label.trim().is_empty() { return self.label.clone() }
        Some(crate::http::host_of(&self.base_url)).filter(|h| !h.is_empty()).unwrap_or_else(|| self.kind.label().into())
    }
    pub fn complete(&self) -> bool { !self.kind.needs_server() || !self.base_url.trim().is_empty() }
}
/// An address written one way, so that the same one isn't added twice.
fn canonical(raw: &str) -> String {
    let t = raw.trim().trim_end_matches('/');
    let Some((scheme, rest)) = t.split_once("://") else { return t.into() };
    let scheme = scheme.to_lowercase();
    let (host, path) = rest.split_at(rest.find(['/', '?']).unwrap_or(rest.len()));
    let host = host.to_lowercase();
    let host = host.strip_suffix(match &*scheme { "http" => ":80", "https" => ":443", _ => "\0" }).unwrap_or(&host);
    format!("{scheme}://{host}{path}")
}
pub fn duplicate<'a>(all: &'a [Config], url: &str, except: &str) -> Option<&'a Config> {
    let want = canonical(url);
    all.iter().find(|c| !want.is_empty() && c.id != except && canonical(&c.base_url) == want)
}
/// What was kept, with what is always there.
pub fn read(kept: Option<&str>, saavn: bool) -> Vec<Config> {
    let mut all: Vec<Config> = kept.and_then(|k| serde_json::from_str::<Vec<Value>>(k).ok()).unwrap_or_default().into_iter().filter_map(|v| serde_json::from_value(v).ok()).collect();
    for (id, k) in [("jiosaavn", Kind::JioSaavn), ("youtube", Kind::YouTube)] {
        if !all.iter().any(|c| c.kind == k) { all.push(Config { enabled: k == Kind::YouTube || saavn, ..Config::new(id, k) }) }
    }
    for c in &mut all { if c.kind == Kind::YouTube { c.enabled = true } }
    in_order(all)
}
pub fn in_order(mut all: Vec<Config>) -> Vec<Config> { all.sort_by_key(|c| c.kind.rank()); all }

// ---- What is set ----

#[derive(Clone, Default)]
pub struct Setup {
    pub sources: Vec<Config>, pub ceiling: Ceiling, pub atmos: bool, pub version: &'static str,
    /// Songs to be played as YouTube has them.
    pub originals: HashSet<String>,
}
static SETUP: RwLock<Option<Setup>> = RwLock::new(None);
type Learned = Box<dyn Fn(&str, bool) + Send + Sync>;
static LEARNED: OnceLock<Learned> = OnceLock::new();
fn setup() -> Setup { SETUP.seen().clone().unwrap_or_else(|| Setup { sources: read(None, true), ..Setup::default() }) }
pub fn set(s: Setup) {
    let old = SETUP.opened().replace(s.clone());
    for c in old.iter().flat_map(|o| &o.sources).filter(|c| c.kind.mine()) {
        if s.sources.iter().find(|n| n.id == c.id).is_none_or(|n| n.base_url != c.base_url) { match c.kind { Kind::Addon => addon::forget(&c.id), _ => modules::forget() } }
    }
}
/// Called when an addon says something else than before of saving its songs.
pub fn on_learned(f: impl Fn(&str, bool) + Send + Sync + 'static) { let _ = LEARNED.set(Box::new(f)); }
fn learned(c: &Config, allowed: bool) { if c.allow_downloads != allowed { log!("{}: its manifest now says allowDownloads={allowed}", c.name()); if let Some(f) = LEARNED.get() { f(&c.id, allowed) } } }
/// Whether E-AC-3 can be made sound of here.
const ATMOS: bool = false;
fn atmos() -> bool { ATMOS && setup().atmos }
/// What a source is called, by the name it goes by in here.
pub fn name_of(id: &str) -> Option<String> { setup().sources.iter().find(|c| c.id == id).map(Config::name) }
pub fn ceiling() -> Ceiling { setup().ceiling }
/// Whether a source answers, and what it says of itself.
pub fn check(c: &Config) -> Res<String> { if c.kind == Kind::Addon { addon::health(c) } else { modules::health(c) } }
/// The same questions may be answered otherwise now.
pub fn ask_afresh() { addon::ask_afresh() }

// ---- One source ----

/// Which source a song that isn't YouTube's is from.
fn owner(id: &str) -> Option<(Kind, Option<String>)> {
    if let Some((s, _)) = addon::parse(id) { return Some((Kind::Addon, Some(s))) }
    if let Some(r) = modules::parse(id) { return Some((Kind::Module, r.source)) }
    id.starts_with(saavn::PREFIX).then_some((Kind::JioSaavn, None))
}
impl Config {
    fn owns(&self, id: &str) -> bool { owner(id).is_some_and(|(k, s)| k == self.kind && s.is_none_or(|s| s == self.id)) }
    fn rows(&self, query: &str) -> Res<Vec<Song>> {
        match self.kind {
            Kind::Addon => addon::search(self, query, 25),
            Kind::JioSaavn => saavn::search(query, 25),
            Kind::YouTube => Ok(yt::search(query, crate::model::Filter::Songs, false)?.rows.into_iter().filter_map(|r| if let Found::Track(s) | Found::Top(s) = r { Some(s) } else { None }).collect()),
            Kind::Module => Ok(vec![]),
        }
    }
    /// The copies of a song it has, best first.
    fn matches(&self, song: &Song) -> Vec<Song> {
        if song.title.trim().is_empty() || song.is_video { return vec![] }
        let t = Target::of(song);
        for q in t.queries() {
            // Modules are asked one after another, and the first to know the song is enough.
            let found = if self.kind == Kind::Module { modules::each(self, &q, 25, |rows| Some(t.same_recordings(&rows)).filter(|v| !v.is_empty())).unwrap_or_default() }
                else { t.same_recordings(&self.rows(&q).unwrap_or_default()) };
            if !found.is_empty() { return found }
        }
        vec![]
    }
    fn stream(&self, song: &Song, c: Ceiling, picked: bool) -> Res<Option<Stream>> { self.opened(song, c, picked, false) }
    /// The same, and a copy to be saved is asked for as a file others can play too.
    fn opened(&self, song: &Song, c: Ceiling, picked: bool, saved: bool) -> Res<Option<Stream>> {
        let s = match self.kind {
            Kind::Addon => addon::stream(self, song, c, picked)?,
            Kind::Module => modules::stream(self, &song.id, c)?,
            Kind::JioSaavn => saavn::stream(&song.id)?,
            Kind::YouTube => Some(stream::youtube(&song.id, Want { most: (c == Ceiling::Low).then_some(64), aac: saved })?),
        };
        Ok(s.map(|s| Stream { source: Some(self.id.clone()), ..s }).filter(|s| self.playable(s)))
    }
    fn playable(&self, s: &Stream) -> bool {
        let ok = !s.format.atmos() || atmos();
        if !ok { log!("{} offered a Dolby Atmos copy, which isn't wanted or can't be played here", self.name()) }
        ok
    }
    /// The best it has of a song, trying a few of its copies.
    fn best(&self, song: &Song, c: Ceiling) -> Option<Stream> {
        let all = self.matches(song);
        if all.is_empty() { log!("{} has no copy of '{}'", self.name(), song.title); return None }
        let wants = c == Ceiling::Lossless;
        let mut held: Option<Stream> = None;
        for m in preferred(all, song, wants).into_iter().take(3) {
            let Ok(Some(s)) = self.stream(&m, c, false) else { continue };
            let f = &s.format;
            log!("{} has '{}' by '{}' as {}", self.name(), m.title, m.artist, told(f));
            if !wants || f.lossless() || f.atmos() { return Some(s) }
            if held.as_ref().is_none_or(|h| f.kbps.unwrap_or(0) > h.format.kbps.unwrap_or(0)) { held = Some(s) }
        }
        held
    }
}
fn told(f: &Format) -> String { format!("{} {}", f.name().unwrap_or_else(|| "something".into()), f.kbps.map_or(String::new(), |k| format!("{k} kbps"))) }
/// Copies as long as the song is go before others, and lossless ones first when that is wanted.
fn preferred(all: Vec<Song>, song: &Song, wants_lossless: bool) -> Vec<Song> {
    let t = Target::of(song);
    let same: Vec<Song> = all.iter().filter(|s| t.within(s, 2)).cloned().collect();
    let mut v = if same.is_empty() { all } else { same };
    if wants_lossless { v.sort_by_key(|s| s.quality.as_deref() != Some("LOSSLESS")) }
    v
}

// ---- All of them ----

pub fn has_original(song: &Song) -> bool { stream::is_video_id(&song.id) }
/// The same song on YouTube. One picked from an addon is only that addon's.
pub fn original(song: &Song) -> Option<String> {
    if has_original(song) { return Some(song.id.clone()) }
    if addon::parse(&song.id).is_some() { return None }
    Config::new("youtube", Kind::YouTube).matches(song).into_iter().next().map(|s| s.id)
}
/// Whether an addon may be what serves a song, so that it shouldn't be asked for before it is about to play.
pub fn may_come_from_addon(song: &Song) -> bool {
    let s = setup();
    askable(s.ceiling, &[], &s).iter().any(|c| c.kind == Kind::Addon) && (addon::parse(&song.id).is_some() || has_original(song) && !song.is_video && !s.originals.contains(&song.id))
}
/// Those that may be asked, in order.
fn askable(c: Ceiling, not: &[String], s: &Setup) -> Vec<Config> { s.sources.iter().filter(|x| x.enabled && x.complete() && c.permits(x.kind) && !not.contains(&x.id)).cloned().collect() }
/// One that is found, asking each in its turn. For a download, or when changing over to another source.
pub fn find(song: &Song, c: Option<Ceiling>, not: &[String], download: bool) -> Res<Stream> {
    let s = setup();
    let c = c.unwrap_or(s.ceiling);
    let mut all = askable(c, not, &s);
    if download { all.retain(|x| x.kind != Kind::Addon || x.allow_downloads) }
    if let Some((kind, _)) = owner(&song.id) {
        let own = all.iter().position(|x| x.owns(&song.id)).map(|i| all.remove(i));
        if own.is_none() && !(kind == Kind::Addon && s.sources.iter().any(|x| x.enabled && x.owns(&song.id))) { return Err("The source for this track is disabled or no longer configured".into()) }
        if let Some(o) = &own { if let Ok(Some(st)) = o.stream(song, c, true) { return Ok(st) } log!("{} had nothing playable for '{}'", o.name(), song.title) }
        for x in &all { if let Some(st) = x.matches(song).first().and_then(|m| x.opened(m, c, false, download).ok().flatten()) { return Ok(st) } }
        return Err(own.map_or("No other source has a copy of this track".into(), |o| format!("{} did not return an audio stream", o.name())));
    }
    if !s.originals.contains(&song.id) {
        for x in all.iter().filter(|x| x.kind != Kind::YouTube) { if let Some(st) = x.matches(song).first().and_then(|m| x.stream(m, c, false).ok().flatten()) { return Ok(st) } }
    }
    all.iter().find(|x| x.kind == Kind::YouTube).ok_or("No other source has a copy of this track")?.opened(song, c, false, download)?.ok_or_else(|| "YouTube Music did not return an audio stream".into())
}
/// Waits until the others have answered, and gives the better copy they had.
pub type Better = Box<dyn FnOnce() -> Option<Stream> + Send>;
/// Whichever source has the song first, and what is still being looked for.
pub fn race(song: &Song, not: &[String]) -> Res<(Stream, Option<Better>)> {
    let s = setup();
    let c = s.ceiling;
    let all = askable(c, not, &s);
    let (tube, others): (Vec<_>, Vec<_>) = all.into_iter().partition(|x| x.kind == Kind::YouTube);
    let Some(tube) = tube.into_iter().next().filter(|_| !others.is_empty() && !s.originals.contains(&song.id) && owner(&song.id).is_none() && !song.is_video) else { return Ok((find(song, None, not, false)?, None)) };
    enum Said { Other(Option<Stream>), Tube(Res<Stream>) }
    let (tx, rx) = channel();
    let t = tx.clone();
    look(&others, song, c, move |s| { let _ = t.send(Said::Other(s)); });
    let copy = song.clone();
    std::thread::spawn(move || { let _ = tx.send(Said::Tube(tube.stream(&copy, c, false).and_then(|s| s.ok_or_else(|| "YouTube Music did not return an audio stream".into())))); });
    let until = Instant::now() + Duration::from_secs(20);
    let (mut looking, mut failed) = (true, None);
    loop {
        let wait = if looking { until.saturating_duration_since(Instant::now()) } else { Duration::from_secs(120) };
        match rx.recv_timeout(wait) {
            Ok(Said::Other(Some(s))) => {
                log!("'{}' is played from {}, as {}", song.title, s.source.as_deref().and_then(name_of).unwrap_or_default(), told(&s.format));
                let better = still_better(&s, others, song, c);
                return Ok((s, better));
            }
            Ok(Said::Other(None)) => { looking = false; if let Some(e) = failed { return Err(e) } }
            Ok(Said::Tube(Ok(s))) => {
                let better = looking.then(|| -> Better { Box::new(move || loop { match rx.recv_timeout(until.saturating_duration_since(Instant::now())) { Ok(Said::Other(s)) => return s, Ok(_) => {} Err(_) => return None } }) });
                return Ok((s, better));
            }
            Ok(Said::Tube(Err(e))) => { if !looking { return Err(e) } failed = Some(e) }
            Err(RecvTimeoutError::Timeout) if looking => { looking = false; if let Some(e) = failed { return Err(e) } }
            Err(_) => return Err("No enabled music source could play this track".into()),
        }
    }
}
/// Asks sources all at once. Says the first copy found, or that there is none once each has answered.
fn look(all: &[Config], song: &Song, c: Ceiling, tell: impl Fn(Option<Stream>) + Send + Sync + 'static) {
    let (left, tell) = (Arc::new(AtomicUsize::new(all.len())), Arc::new(tell));
    for x in all {
        let (x, song, left, tell) = (x.clone(), song.clone(), left.clone(), tell.clone());
        std::thread::Builder::new().name("source".into()).spawn(move || {
            let got = x.best(&song, c);
            let last = left.fetch_sub(1, AcqRel) == 1;
            if got.is_some() || last { tell(got) }
        }).unwrap();
    }
}
/// Goes on looking among the sources that come before the one that was quickest.
fn still_better(had: &Stream, all: Vec<Config>, song: &Song, c: Ceiling) -> Option<Better> {
    let rank = all.iter().find(|x| Some(&x.id) == had.source.as_ref())?.kind.rank();
    let all: Vec<Config> = all.into_iter().filter(|x| x.kind.rank() < rank).collect();
    if had.format.lossless() || all.is_empty() { return None }
    let song = song.clone();
    Some(Box::new(move || first(&all, &song, c)))
}
fn first(all: &[Config], song: &Song, c: Ceiling) -> Option<Stream> {
    let (tx, rx) = channel();
    look(all, song, c, move |s| { let _ = tx.send(s); });
    rx.recv_timeout(Duration::from_secs(90)).ok().flatten()
}
/// Asks once more for a better copy than what is playing. Only when a lossless one is wanted.
pub fn upgrade(song: &Song, playing: Option<&str>) -> Option<Stream> {
    ask_afresh();
    let s = setup();
    let rank = s.sources.iter().find(|x| Some(&*x.id) == playing).map_or(Kind::YouTube.rank(), |x| x.kind.rank());
    let all: Vec<Config> = askable(s.ceiling, &[], &s).into_iter().filter(|x| x.kind.rank() < rank).collect();
    if s.ceiling != Ceiling::Lossless || all.is_empty() { None } else { first(&all, song, s.ceiling) }
}
/// Whether a copy is so much better that changing over is worth it.
pub fn worth_it(new: &Format, playing: &Format) -> bool { new.lossless() || matches!((new.kbps, playing.kbps), (Some(a), Some(b)) if a >= b + 96) }

/// What a source says of quality, in one of the app's own words.
fn tier(text: &str) -> Option<&'static str> {
    let t = text.to_uppercase();
    let has = |w: &[&str]| w.iter().any(|w| t.contains(w));
    if has(&["ATMOS", "DOLBY", "EAC3", "E-AC-3"]) { Some("DOLBY") }
    else if has(&["LOSSLESS", "FLAC", "ALAC", "HI-RES", "HIRES", "24-BIT"]) { Some("LOSSLESS") }
    else if crate::text::re!(r"\b(320|256|192)\s*KBPS\b").is_match(&t) || t.contains("HIGH") { Some("HIGH") }
    else if crate::text::re!(r"\b(64|96|128)\s*KBPS\b").is_match(&t) || t.contains("LOW") { Some("LOW") }
    else { None }
}
fn hz(n: f64) -> Option<u32> { (n > 0.0).then_some(if n < 1000.0 { n * 1000.0 } else { n } as u32) }
fn minutes(secs: i64) -> Option<String> { (secs > 0).then(|| format!("{}:{:02}", secs / 60, secs % 60)) }
/// Whether something could be the address of a song.
fn address(url: &str) -> bool {
    let Some((scheme, rest)) = url.split_once("://") else { return false };
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    let scheme = scheme.to_lowercase();
    // Some give an address with another one glued to it.
    let path = rest[host.len()..].split('?').next().unwrap_or("");
    matches!(&*scheme, "http" | "https") && !host.is_empty() && !host.contains(char::is_whitespace) && !rest.to_lowercase().starts_with(&format!("{scheme}://")) && !path.contains(&format!("{scheme}://{host}"))
}
fn extension(url: &str) -> Option<String> { url.split(['?', '#']).next()?.rsplit_once('.').map(|e| e.1.to_lowercase()).filter(|e| ["flac", "alac", "wav", "aiff", "mp3", "aac", "m4a", "mp4", "webm", "ogg", "opus"].contains(&&**e)) }

#[cfg(test)]
mod tests;
