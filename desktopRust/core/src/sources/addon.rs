//! Addons: servers of the listener's own that are asked for songs over the web.
use super::{address, extension, hz, learned, minutes, tier, Ceiling, Config};
use crate::model::Song;
use crate::pieces;
use crate::stream::{Format, Stream};
use crate::text::{encode, re};
use crate::yt::json::*;
use crate::{http, log, Res};
use serde_json::Value;
use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, Instant};

const PREFIX: &str = "addon:";
const BETWEEN: char = '\u{1f}';
const TRIES: u32 = 2;
const NOT_FOUND: &str = "Not found";
pub fn agent() -> String { format!("BitChord/v{}", super::setup().version) }
pub fn key(source: &str, track: &str) -> String { format!("{PREFIX}{source}{BETWEEN}{track}") }
pub fn parse(id: &str) -> Option<(String, String)> { id.strip_prefix(PREFIX)?.split_once(BETWEEN).filter(|p| !p.0.is_empty()).map(|(a, b)| (a.into(), b.into())) }
/// The address everything of an addon is under, however it was given.
pub fn base(raw: &str) -> String {
    let t = raw.trim().trim_end_matches('/');
    let last = t.rsplit('/').next().unwrap_or("");
    if last.to_lowercase().ends_with(".json") && t.contains("://") { t[..t.len() - last.len()].trim_end_matches('/').into() } else { t.into() }
}

// ---- Asking ----

/// Answers kept for a while. Whoever asks the same thing meanwhile waits for the one answer.
struct Shared<T> { keep: Duration, all: Mutex<HashMap<String, Slot<T>>> }
type Slot<T> = Arc<Mutex<Option<(Res<T>, Instant)>>>;
impl<T: Clone> Shared<T> {
    fn new(minutes: u64) -> Shared<T> { Shared { keep: Duration::from_secs(minutes * 60), all: Mutex::default() } }
    fn get(&self, key: &str, ask: impl FnOnce() -> Res<T>) -> Res<T> {
        let from = Instant::now();
        let slot = {
            let mut all = self.all.lock().unwrap();
            if all.len() >= 128 && !all.contains_key(key) {
                let age = |s: &Slot<T>| s.try_lock().ok().and_then(|s| s.as_ref().map(|s| s.1));
                if let Some(old) = all.iter().filter_map(|(k, s)| Some((age(s)?, k.clone()))).min() { all.remove(&old.1); }
            }
            all.entry(key.into()).or_default().clone()
        };
        let mut s = slot.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((r, at)) = &*s { if if r.is_ok() { at.elapsed() < self.keep } else { *at > from } { return r.clone() } }
        let r = ask();
        *s = Some((r.clone(), Instant::now()));
        r
    }
    fn clear(&self) { self.all.lock().unwrap().clear() }
}
struct Client { base: String, manifests: Shared<Arc<Value>>, searches: Shared<Arc<Value>>, streams: Shared<Arc<Value>>, quiet: Mutex<Option<Instant>> }
static CLIENTS: LazyLock<Mutex<HashMap<String, Arc<Client>>>> = LazyLock::new(Default::default);
/// What searches gave, for addons that say there where a song is.
static ROWS: LazyLock<Mutex<HashMap<String, Value>>> = LazyLock::new(Default::default);
fn client(c: &Config) -> Arc<Client> {
    let b = base(&c.base_url);
    let mut all = CLIENTS.lock().unwrap();
    match all.get(&c.id) { Some(x) if x.base == b => x.clone(), _ => { let x = Arc::new(Client::new(b)); all.insert(c.id.clone(), x.clone()); x } }
}
pub fn forget(source: &str) {
    CLIENTS.lock().unwrap().remove(source);
    let of = key(source, "");
    ROWS.lock().unwrap().retain(|k, _| !k.starts_with(&of));
}
pub fn ask_afresh() { for c in CLIENTS.lock().unwrap().values() { c.searches.clear(); c.streams.clear() } }
impl Client {
    fn new(base: String) -> Client { Client { base, manifests: Shared::new(10), searches: Shared::new(10), streams: Shared::new(5), quiet: Mutex::default() } }
    fn at(&self, path: &[&str], with: &[(String, String)]) -> Res<String> {
        if !address(&self.base) { return Err("That is not a usable address".into()) }
        let (b, own) = self.base.split_once('?').map_or((&*self.base, None), |(b, q)| (b, Some(q)));
        let mut u = b.trim_end_matches('/').to_string();
        for p in path { u.push('/'); u.push_str(&encode(p)) }
        let q: Vec<String> = own.map(String::from).into_iter().chain(with.iter().map(|(k, v)| format!("{}={}", encode(k), encode(v)))).collect();
        if !q.is_empty() { u.push('?'); u.push_str(&q.join("&")) }
        Ok(u)
    }
    fn ask(&self, url: &str) -> Res<Value> {
        let mut tries = 0;
        loop {
            let wait = self.quiet.lock().unwrap().and_then(|t| t.checked_duration_since(Instant::now()));
            if let Some(w) = wait { std::thread::sleep(w) }
            let r = http::get(url).header("Accept", "application/json").agent(&agent()).timeout(20).send()?;
            match r.status {
                200..=299 => return if r.body.is_empty() { Err("Empty response".into()) } else { r.json() },
                404 => return Err(NOT_FOUND.into()),
                429 if tries >= TRIES => return Err("This addon is rate limiting BitChord".into()),
                429 => {
                    let ms = r.header("retry-after").and_then(|h| h.trim().parse::<f64>().ok()).map_or(500u64 << tries, |s| (s * 1000.0) as u64);
                    *self.quiet.lock().unwrap() = Some(Instant::now() + Duration::from_millis(ms.clamp(500, 8000)));
                    tries += 1;
                }
                n => return Err(format!("HTTP {n}")),
            }
        }
    }
    fn manifest(&self) -> Res<Arc<Value>> {
        self.manifests.get("", || {
            let m = self.ask(&self.at(&["manifest.json"], &[])?).map_err(|e| if e == NOT_FOUND { "No manifest at that URL".into() } else { e })?;
            if m.s("id").and_then(filled).is_none() { return Err("That URL answered, but not with an addon manifest".into()) }
            if let Some(e) = lacks_search(&m) { return Err(e) }
            Ok(Arc::new(m))
        })
    }
    fn searches(&self) -> bool { self.at(&["search"], &[("q".into(), "music".into())]).and_then(|u| self.ask(&u)).is_ok_and(|r| r.is_object()) }
    /// What an addon wants set, with the quality that is asked for.
    fn settings(&self, tier: &str, stereo: bool) -> Vec<(String, String)> {
        let m = self.manifest().ok();
        let asked: &[Value] = m.as_deref().map_or(&[], |m| m.a("settings"));
        let mut out: Vec<(String, String)> = vec![];
        let mut put = |k: &str, v: Option<String>| { let at = out.iter().position(|x| x.0 == k); match (at, v) { (Some(i), Some(v)) => out[i].1 = v, (None, Some(v)) => out.push((k.into(), v)), (Some(i), None) => { out.remove(i); } _ => {} } };
        let of = |k: &str| asked.iter().find(|s| s.s("key").as_deref() == Some(k));
        let options = |s: Option<&Value>| -> Vec<String> { s.a("options").iter().filter_map(|o| o.s("value").and_then(filled)).collect() };
        for s in asked { if let (Some(k), Some(v)) = (s.s("key").and_then(filled), s.s("default").and_then(filled)) { put(&k, Some(v)) } }
        put("quality", Some(nearest(tier, &options(of("quality"))).unwrap_or_else(|| tier.into())));
        if stereo {
            let a = of("atmos");
            put("atmos", a.map(|_| options(a).into_iter().find(|o| re!(r"(?i)^(0|false|off|no|none|never|stereo)$").is_match(o)).unwrap_or_else(|| "0".into())));
        } else if super::atmos() && of("atmos").and_then(|a| a.s("default")).and_then(filled).is_none() { put("atmos", Some("auto".into())) }
        out
    }
    fn search(&self, q: &str) -> Res<Arc<Value>> {
        let mut with = self.settings("LOSSLESS", false);
        with.push(("q".into(), q.into()));
        let u = self.at(&["search"], &with)?;
        self.searches.get(&u, || self.ask(&u).map(Arc::new))
    }
    fn stream(&self, id: &str, tier: &str, stereo: bool) -> Res<Arc<Value>> {
        let u = self.at(&["stream", id], &self.settings(tier, stereo))?;
        self.streams.get(&u, || self.ask(&u).map(Arc::new))
    }
}
/// The choice an addon gives that is closest to what is wanted.
fn nearest(tier: &str, options: &[String]) -> Option<String> {
    if let Some(o) = options.iter().find(|o| o.eq_ignore_ascii_case(tier)) { return Some(o.clone()) }
    let words: &[&str] = match tier { "LOSSLESS" => &["lossless", "flac", "hifi", "hi-res", "hires", "max", "best"], "LOW" => &["low", "96", "128", "min"], _ => &["high", "320", "normal", "standard"] };
    options.iter().find(|o| { let o = o.to_lowercase(); words.iter().any(|w| o.contains(w)) }).or(options.first()).cloned()
}
fn resources(m: &Value) -> Vec<String> { m.a("resources").iter().filter_map(|r| r.as_str().map(String::from)).collect() }
fn lacks_search(m: &Value) -> Option<String> {
    let r = resources(m);
    (!r.is_empty() && !r.iter().any(|r| r.eq_ignore_ascii_case("search"))).then(|| format!("This addon declares {} — BitChord needs search", r.join(", ")))
}
/// Yes or no, in any of the ways it may be written.
fn flag(v: Option<&Value>) -> Option<bool> {
    match v? {
        Value::Bool(b) => Some(*b),
        Value::Number(n) => n.as_f64().map(|n| n != 0.0),
        Value::String(s) => match s.trim().to_lowercase().as_str() { "true" | "yes" | "on" => Some(true), "false" | "no" | "off" => Some(false), s => s.parse::<f64>().ok().map(|n| n != 0.0) },
        _ => None,
    }
}
fn shown(m: &Value) -> Option<String> { m.s("name").and_then(filled).or(m.s("id").and_then(filled)) }
/// Looks at what it says of itself, in case that has changed.
fn note(c: &Config) { if let Ok(m) = client(c).manifest() { learned(c, flag(m.get("allowDownloads")).unwrap_or(true)) } }
pub fn health(c: &Config) -> Res<String> {
    if c.base_url.trim().is_empty() { return Err("An addon URL is required".into()) }
    let x = client(c);
    match x.manifest() {
        Ok(m) => {
            learned(c, flag(m.get("allowDownloads")).unwrap_or(true));
            let v: Vec<String> = shown(&m).into_iter().chain(m.s("version").and_then(filled).map(|v| format!("v{v}"))).collect();
            Ok(if v.is_empty() { "Addon ready".into() } else { v.join(" ") })
        }
        Err(_) if x.searches() => Ok("No manifest · search works".into()),
        Err(e) => Err(e),
    }
}

// ---- Songs ----

const ATMOS: &str = r"(?i)atmos|dolby|eac3[_-]?joc|e-?ac-?3|ec-?3";
fn modes(v: &Value) -> String { format!("{} {}", v.s("audioMode").unwrap_or_default(), v.a("audioModes").iter().filter_map(Value::as_str).collect::<Vec<_>>().join(" ")) }
fn song(source: &str, v: &Value) -> Option<Song> {
    let s = |k: &str| v.s(k).unwrap_or_default();
    let (id, title) = (v.s("id").and_then(filled)?, v.s("title").and_then(filled)?);
    let said = format!("{} {}", s("audioQuality"), s("format"));
    let atmos = v.b("atmos") == Some(true) || re!(ATMOS).is_match(&format!("{said} {}", modes(v)));
    Some(Song {
        id: key(source, &id), title, artist: s("artist"), album: v.s("album").and_then(filled),
        thumb: v.s("artworkURL").and_then(filled).or(v.s("albumArtworkURL").and_then(filled)),
        duration: v.n("duration").and_then(|d| minutes(d as i64)),
        quality: if atmos { Some("DOLBY") } else { tier(&said) }.map(String::from),
        hi_res: !atmos && re!(r"(?i)hi[-_ ]?res|24[-_ ]?bit").is_match(&said), ..Song::default()
    })
}
pub fn search(c: &Config, q: &str, most: usize) -> Res<Vec<Song>> {
    if q.trim().is_empty() { return Ok(vec![]) }
    note(c);
    let r = client(c).search(q.trim())?;
    Ok(r.a("tracks").iter().filter_map(|v| {
        let s = song(&c.id, v)?;
        let mut rows = ROWS.lock().unwrap();
        if rows.len() > 400 { rows.clear() }
        rows.insert(s.id.clone(), v.clone());
        Some(s)
    }).take(most).collect())
}
/// `picked` when the listener chose this very copy, so that a stereo one stays stereo.
pub fn stream(c: &Config, song: &Song, most: Ceiling, picked: bool) -> Res<Option<Stream>> {
    let Some((_, id)) = parse(&song.id) else { return Ok(None) };
    note(c);
    let tier = match most { Ceiling::Lossless => "LOSSLESS", Ceiling::Low => "LOW", _ => "HIGH" };
    let row = ROWS.lock().unwrap().get(&song.id).cloned();
    let seconds = row.as_ref().and_then(|r| r.n("duration")).filter(|d| *d > 0.0).map(f64::trunc);
    let stereo = picked && song.quality.as_deref().is_some_and(|q| q != "DOLBY");
    let answer = match client(c).stream(&id, tier, stereo) {
        Ok(a) if a.s("url").and_then(filled).is_some() => Some(a),
        Ok(a) => { log!("{}: no stream for {id}{}", c.name(), a.s("error").and_then(filled).map_or(String::new(), |e| format!(" — {e}"))); None }
        Err(e) => { if e != NOT_FOUND { log!("{}: stream failed for {id} — {}", c.name(), re!(r"https?://\S+").replace_all(&e, "the addon")) } None }
    };
    let answer = answer.or_else(|| { let r = row?; Some(Arc::new(serde_json::json!({"url": r.s("streamURL").and_then(filled)?, "format": r.s("format").unwrap_or_default()}))) });
    let Some(a) = answer else { return Ok(None) };
    let url = a.s("url").unwrap_or_default();
    if !address(&url) { log!("{}: malformed stream URL; skipping it", c.name()); return Ok(None) }
    if encrypted(&a) { log!("{}: that rendition came back encrypted, which BitChord never asked for", c.name()); return Ok(None) }
    let kind = pieces::Kind::of(["manifest", "mediaType", "format"].iter().find_map(|k| a.s(k).and_then(filled)).as_deref(), &url);
    Ok(Some(Stream { format: format(&a, &url, tier), url, seconds, pieces: kind, ..Stream::default() }))
}
fn encrypted(a: &Value) -> bool { match a.get("encrypted") { Some(Value::Bool(b)) => *b, Some(Value::String(s)) => !["", "false", "none"].contains(&&*s.trim().to_lowercase()), Some(Value::Number(_)) => true, _ => false } }
fn format(a: &Value, url: &str, asked: &str) -> Format {
    let s = |k: &str| a.s(k).and_then(filled).map(|s| s.to_lowercase());
    let text = ["quality", "streamQuality", "audioQuality", "format"].map(|k| a.s(k).unwrap_or_default()).join(" ");
    let codec = s("codec").or(s("fileCodec"));
    let known = |c: &String| ["flac", "alac", "wav", "aiff", "mp3", "aac", "he-aac", "m4a", "mp4", "ogg", "opus", "vorbis", "webm", "eac3-joc", "ec3-joc"].contains(&&**c);
    let atmos = re!(ATMOS).is_match(&format!("{text} {} {}", modes(a), codec.clone().unwrap_or_default()));
    let first = |r: &regex::Regex| r.captures(&text).and_then(|c| c[1].parse::<f64>().ok());
    Format {
        codec: codec.filter(known).or_else(|| s("container").or(s("containerFormat")).filter(|c| ["flac", "wav", "mp3", "aiff"].contains(&&**c)))
            .or_else(|| s("mimeType").and_then(|m| m.rsplit('/').next()?.split(';').next().map(|m| m.trim().to_string())).filter(known))
            .or_else(|| if atmos { Some("eac3-joc".into()) } else if tier(&text) == Some("LOSSLESS") { Some("flac".into()) } else { extension(url) }),
        kbps: a.n("bitrate").filter(|b| *b > 0.0).map(|b| if b > 3000.0 { b / 1000.0 } else { b }).or_else(|| first(re!(r"(?i)(\d{2,4})\s*kbps"))).map(|k| k as u32).or(match asked { "HIGH" => Some(320), "LOW" => Some(128), _ => None }),
        rate: a.n("sampleRate").and_then(hz).or_else(|| first(re!(r"(?i)([\d.]+)\s*kHz")).filter(|k| *k > 0.0).map(|k| (k * 1000.0) as u32)),
        bits: a.n("bitDepth").filter(|b| *b > 0.0).or_else(|| first(re!(r"(?i)(\d{1,2})\s*-?\s*bit")).filter(|b| (8.0..=32.0).contains(b))).map(|b| b as u32),
        ..Format::default()
    }
}

// ---- What an address is ----

#[derive(Clone, PartialEq, Debug)]
pub enum Is { Addon { name: String, base: String, downloads: bool }, Modules { count: usize, url: String }, Unknown(String) }
/// Finds out what a listener typed in: an addon, or a list of modules.
pub fn identify(raw: &str) -> Res<Is> {
    let url = raw.trim().trim_end_matches('/');
    if !address(url) { return Ok(Is::Unknown("That is not a web address BitChord can open".into())) }
    let b = base(url);
    let x = Client::new(b.clone());
    let manifest = |b: &str| format!("{b}/manifest.json");
    let tries = if url.split('?').next().unwrap_or("").to_lowercase().ends_with(".json") { [url.to_string(), manifest(&b)] } else { [manifest(url), url.to_string()] };
    let (mut failed, mut unknown) = (None, None);
    for t in tries {
        match http::get(&t).header("Accept", "application/json").agent(&agent()).timeout(20).send() {
            Ok(r) if (200..300).contains(&r.status) && !r.body.is_empty() => match detect(&r.text(), &t) { Is::Unknown(w) => { unknown.get_or_insert(w); } is => return Ok(is) },
            Ok(r) => failed = Some(match r.status { 200..=299 => "Empty response".into(), 404 => NOT_FOUND.into(), n => format!("HTTP {n}") }),
            Err(e) => failed = Some(e),
        }
    }
    if x.searches() { return Ok(Is::Addon { name: http::host_of(&b), base: b, downloads: true }) }
    match unknown { Some(u) => Ok(Is::Unknown(u)), None => Err(failed.unwrap_or_else(|| "Nothing answered at that address".into())) }
}
pub fn detect(body: &str, url: &str) -> Is {
    let no = |s: &str| Is::Unknown(s.into());
    let Ok(v) = serde_json::from_str::<Value>(body) else { return no("That address did not return JSON") };
    let Some(o) = v.as_object() else { return no("That JSON is a list, and every format BitChord reads is an object") };
    if o.keys().any(|k| k.starts_with("category:")) {
        return match super::modules::listed(&v).len() { 0 => no("That module index listed no modules"), count => Is::Modules { count, url: url.into() } };
    }
    if o.get("resources").is_some_and(Value::is_array) || (o.contains_key("id") && (o.contains_key("name") || o.contains_key("version"))) {
        if v.s("id").and_then(filled).is_none() { return no("That JSON has no addon id, so it is not a manifest") }
        if let Some(e) = lacks_search(&v) { return Is::Unknown(e) }
        return Is::Addon { name: shown(&v).unwrap_or_default(), base: base(url), downloads: flag(v.get("allowDownloads")).unwrap_or(true) };
    }
    if let Some((k, _)) = o.iter().find(|(_, v)| v.as_array().is_some_and(|a| !a.is_empty())) { return Is::Unknown(format!("That JSON lists \"{k}\", which is not a format BitChord reads")) }
    let keys = o.keys().take(4).cloned().collect::<Vec<_>>().join(", ");
    Is::Unknown(format!("Unrecognised JSON — it holds {}", if keys.is_empty() { "nothing" } else { &keys }))
}
