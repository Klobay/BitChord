//! Finding the address a song's sound can be read from.
//!
//! YouTube is asked the way the visionOS app asks: its answer has plain addresses, with nothing to work out.
//! Addresses are tried before they are used, kept while they last, and dropped when the server turns them down.
use crate::Held as _;
use crate::text::{encode, now_ms, query};
use crate::yt::client;
use crate::yt::json::*;
use crate::{cipher, http, locale, log, pot, Res};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// What a song is made of, as far as is known.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Format { pub codec: Option<String>, pub kbps: Option<u32>, pub rate: Option<u32>, pub bits: Option<u32>, pub channels: Option<u32> }
impl Format {
    pub fn lossless(&self) -> bool { self.codec.as_deref().is_some_and(|c| ["flac", "alac", "wav", "aiff", "raw"].contains(&c) || c.starts_with("pcm")) }
    /// The codec by its usual name.
    pub fn name(&self) -> Option<String> {
        Some(match self.codec.as_deref()? {
            "opus" => "Opus".into(),
            "aac" | "mp4a-latm" | "mp4a" | "mp4" | "m4a" => "AAC".into(),
            "vorbis" => "Vorbis".into(),
            "mp3" | "mpeg" | "mpeg-4" => "MP3".into(),
            "eac3" | "ec-3" | "eac3-joc" | "ec3-joc" => "E-AC-3".into(),
            "ac3" => "AC-3".into(),
            c if c.starts_with("pcm") => "PCM".into(),
            c => c.to_uppercase(),
        })
    }
    pub fn atmos(&self) -> bool { self.codec.as_deref().is_some_and(|c| ["eac3", "ec-3", "eac3-joc", "ec3-joc"].contains(&c)) }
    pub fn hi_res(&self) -> bool { self.lossless() && (self.bits.unwrap_or(0) > 16 || self.rate.unwrap_or(0) > 48000) }
}
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Stream {
    /// An address, or a path on this computer.
    pub url: String,
    pub headers: Vec<(String, String)>,
    /// How much may be asked for at once.
    pub window: Option<u64>,
    pub format: Format,
    pub source: Option<String>,
    pub seconds: Option<f64>,
    /// That the address is a list of pieces, and of which kind.
    pub pieces: Option<crate::pieces::Kind>,
}
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub struct Want {
    /// No more than this many kilobits a second.
    pub most: Option<u32>,
    /// AAC only, for files other programs must be able to read.
    pub aac: bool,
}

struct Client { name: &'static str, id: u32, version: &'static str, agent: &'static str, about: fn() -> Value }
static VISION: Client = Client {
    name: "VISIONOS", id: 101, version: "0.1",
    agent: "Mozilla/5.0 (Macintosh; Intel Mac OS X 14_6) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/17.5 Safari/605.1.15",
    about: || json!({"osName": "VISION_OS", "osVersion": "1.3", "deviceMake": "Apple", "deviceModel": "RealityDevice14,1", "platform": "MOBILE"}),
};
/// Sound and picture in one, for when nothing else is given.
static PRODUCER: Client = Client {
    name: "IOS_PRODUCER", id: 92, version: "0.10",
    agent: "com.google.ios.youtubeproducer/0.10 (iPhone16,2; U; CPU iOS 18_6_2 like Mac OS X;)",
    about: || json!({"osName": "iPhone", "osVersion": "18.6.2.22G100", "deviceMake": "Apple", "deviceModel": "iPhone16,2"}),
};
static CLIENTS: [&Client; 2] = [&VISION, &PRODUCER];
const HOSTS: [&str; 2] = [client::MUSIC, client::YOUTUBE];

/// What is remembered from one song to the next.
#[derive(Default)]
struct Known {
    urls: HashMap<(String, Want), (Stream, Instant)>,
    never: HashMap<String, (String, Instant)>,
    refused: HashMap<(String, &'static str), Instant>,
    loudness: HashMap<String, f32>,
    /// How often in a row the account got nothing, and since when it isn't asked.
    failures: u32,
    paused: Option<Instant>,
}
static KNOWN: Mutex<Option<Known>> = Mutex::new(None);
fn known<R>(f: impl FnOnce(&mut Known) -> R) -> R { f(KNOWN.held().get_or_insert_with(Known::default)) }
const KEEP: Duration = Duration::from_secs(20 * 60);
const TEN: Duration = Duration::from_secs(10 * 60);

/// Why YouTube won't give a song, when asking again would change nothing.
fn refusal(status: &str, reason: &str) -> Option<String> {
    let r = reason.to_lowercase();
    let has = |w: &[&str]| w.iter().any(|w| r.contains(w));
    Some(match status {
        "AGE_VERIFICATION_REQUIRED" | "AGE_CHECK_REQUIRED" => return Some(age()),
        "LOGIN_REQUIRED" | "CONTENT_CHECK_REQUIRED" if has(&["age", "inappropriate"]) => return Some(age()),
        "LOGIN_REQUIRED" if has(&["private"]) => "This track is private",
        "UNPLAYABLE" | "ERROR" if has(&["country", "region"]) => "This track isn't available in your country",
        "UNPLAYABLE" | "ERROR" if has(&["premium"]) => "This track needs YouTube Music Premium",
        "UNPLAYABLE" | "ERROR" if has(&["purchase", "payment", "requires payment", "rent"]) => "This track is paid content",
        "UNPLAYABLE" | "ERROR" if has(&["private"]) => "This track is private",
        "UNPLAYABLE" | "ERROR" if has(&["terminated"]) => "The channel behind this track was terminated",
        "ERROR" if has(&["removed", "unavailable", "no longer available"]) => return Some(reason.into()),
        _ => return None,
    }.into())
}
fn age() -> String {
    if client::signed_in() { "YouTube will not serve this age-restricted track to this app." } else { "This track is age-restricted. Sign in to YouTube to play it." }.into()
}

fn ask(c: &Client, host: &str, id: &str) -> Res<Value> {
    let tag = locale::tag();
    let vis = client::ensure_visitor(false);
    let mut who = json!({"clientName": c.name, "clientVersion": c.version, "hl": locale::yt_hl(&tag), "gl": locale::yt_gl(&tag)});
    if let (Value::Object(w), Value::Object(a)) = (&mut who, (c.about)()) { w.extend(a) }
    if let Some(v) = &vis { who["visitorData"] = v.as_str().into() }
    http::post(format!("{host}/youtubei/v1/player?prettyPrint=false")).agent(c.agent).timeout(12)
        .header("X-Goog-Api-Format-Version", 1).header("X-YouTube-Client-Name", c.id).header("X-YouTube-Client-Version", c.version)
        .header("Origin", host).header("X-Origin", host).header("Referer", format!("{host}/")).header("Accept-Language", locale::accept(&tag))
        .header_if("X-Goog-Visitor-Id", vis)
        .json(&json!({"context": {"client": who, "user": {"lockedSafetyMode": false}, "request": {"useSsl": true}}, "videoId": id, "contentCheckOk": true, "racyCheckOk": true}))
        .read_json()
}
struct Pick { url: String, riddle: Option<String>, mime: String, kbps: u32, rate: Option<u32>, channels: u32, ms: Option<u64>, loud: Option<f32> }
/// The best of what is offered, for what is wanted.
fn pick(answer: &Value, want: Want) -> Option<Pick> {
    let data = answer.o("streamingData");
    let read = |f: &Value, sound: bool| {
        let mime = f.s("mimeType")?;
        if sound != mime.starts_with("audio/") || (!sound && f.s("audioSampleRate").is_none()) { return None }
        // The language it was made in, not a translation of it.
        let tags = f.s("xtags").unwrap_or_default();
        let original = crate::text::decode(&tags).contains("acont=original") || f.o("audioTrack").b("audioIsDefault").unwrap_or(true);
        let bits = f.get("averageBitrate").or(f.get("bitrate")).and_then(Value::as_u64)?;
        let num = |k: &str| f.s(k).and_then(|v| v.parse::<u64>().ok());
        Some((original, Pick {
            url: f.s("url").or(f.s("signatureCipher").map(|_| String::new()))?, riddle: f.s("signatureCipher").filter(|_| f.s("url").is_none()), kbps: (bits as f64 / 1000.0).round() as u32, rate: num("audioSampleRate").map(|r| r as u32), ms: num("approxDurationMs"),
            channels: f.get("audioChannels").and_then(Value::as_u64).unwrap_or(2) as u32, loud: f.get("loudnessDb").and_then(Value::as_f64).map(|l| l as f32), mime,
        }))
    };
    let list = |k: &str, sound: bool| data.a(k).iter().filter_map(|f| read(f, sound)).collect::<Vec<_>>();
    let mut all = list("adaptiveFormats", true);
    if all.is_empty() { all = list("formats", false) }
    if all.iter().any(|f| f.0) { all.retain(|f| f.0) }
    let mut all: Vec<Pick> = all.into_iter().map(|f| f.1).collect();
    let webm = |p: &Pick| p.mime.starts_with("audio/webm");
    if want.aac { all.retain(|p| !webm(p)) }
    if let Some(most) = want.most {
        // A little over still counts, as 128 means about 128.
        if all.iter().any(|p| p.kbps <= most + 4) { all.retain(|p| p.kbps <= most + 4) } else { let least = all.iter().map(|p| p.kbps).min()?; all.retain(|p| p.kbps == least) }
    }
    all.into_iter().max_by_key(|p| (if webm(p) { 100_000_000u64 } else { 50_000_000 }) + if p.channels == 2 { 50_000 } else { 0 } + p.kbps as u64 * 1000 + p.rate.unwrap_or(0) as u64 / 10)
}
/// Reads a little from the middle, where an address that will be turned down later is turned down at once.
fn works(s: &Stream) -> Res<bool> {
    let clen: u64 = query(&s.url).into_iter().find(|q| q.0 == "clen").and_then(|q| q.1.parse().ok()).unwrap_or(0);
    let from = if clen > (1 << 20) + (16 << 10) { 1 << 20 } else { 0 };
    let mut r = http::get(&s.url).timeout(6).header("Range", format!("bytes={from}-{}", from + (16 << 10) - 1));
    for (k, v) in &s.headers { r = r.header(k, v) }
    let r = r.send()?;
    match r.status {
        200 | 206 => {
            let kind = r.header("content-type").unwrap_or("").to_string();
            if kind.starts_with("audio/") || kind.starts_with("video/") || kind == "application/octet-stream" { Ok(true) } else { Err(format!("The server sent {kind}")) }
        }
        403 | 404 | 410 => Ok(false),
        s => Err(format!("HTTP {s}")),
    }
}
fn made(answer: &Value, id: &str, p: Pick, headers: Vec<(String, String)>) -> Stream {
    if let Some(l) = p.loud.or(answer.o("playerConfig").o("audioConfig").n("loudnessDb").map(|l| l as f32)) { known(|k| k.loudness.insert(id.into(), l)); }
    let codec = if p.mime.contains("opus") { "opus" } else if p.mime.contains("mp4a") { "aac" } else { "vorbis" };
    Stream {
        url: format!("{}&cpn={}", p.url, client::new_cpn()), headers, window: Some(1 << 20),
        format: Format { codec: Some(codec.into()), kbps: Some(p.kbps), rate: p.rate, bits: None, channels: Some(p.channels) },
        source: Some("youtube".into()), seconds: p.ms.map(|m| m as f64 / 1000.0), pieces: None,
    }
}

// ── With the account ──
//
// Uploads, Premium's better sound and what only grown-ups may hear are given to nobody but who is signed in.
// Asking that way takes the web player's script and a browser page, so other songs are asked for without.

static PREMIUM: AtomicBool = AtomicBool::new(false);
/// Whether to ask for the better sound that comes with Premium.
pub fn premium(on: bool) { if PREMIUM.swap(on, Ordering::Relaxed) != on { known(|k| k.urls.clear()) } }
fn account(id: &str, want: Want) -> Res<Result<Stream, String>> {
    let player = cipher::player()?;
    let a = client::player(id, Some(player.sts))?;
    let status = a.o("playabilityStatus").s("status").unwrap_or_default();
    let reason = a.o("playabilityStatus").s("reason").unwrap_or_default();
    if status != "OK" {
        log!("the account's player says {status}: {reason}");
        return match refusal(&status, &reason) { Some(r) => Ok(Err(r)), None => Err(reason) };
    }
    let mut p = pick(&a, want).ok_or("Track unavailable: no audio streams")?;
    p.url = cipher::address(&player, Some(p.url.as_str()).filter(|u| !u.is_empty()), p.riddle.as_deref())?;
    // Without one it may still be given, so that is tried too.
    if let Ok(t) = pot::slip(id) { p.url = format!("{}&pot={}", p.url, encode(&t)) }
    let headers = [("User-Agent", http::CHROME), ("Origin", client::MUSIC), ("Referer", "https://music.youtube.com/")];
    Ok(Ok(made(&a, id, p, headers.map(|(k, v)| (k.into(), v.into())).to_vec())))
}
/// The same, tried out. Whether the song is one people put there themselves, of which there is no other copy.
fn with_account(id: &str, want: Want, own: bool) -> Option<Stream> {
    if known(|k| k.refused.contains_key(&(id.to_string(), "WEB_REMIX")) || (!own && k.paused.is_some_and(|p| p.elapsed() < 3 * TEN))) { return None }
    let got = match account(id, want) { Ok(Err(e)) => { log!("the account can't have {id} either: {e}"); return None } Ok(Ok(s)) => Ok(s), Err(e) => Err(e) };
    let tried = got.and_then(|s| match works(&s) { Ok(true) => Ok(s), Ok(false) if own => Ok(s), Ok(false) => { cipher::stale(); Err("refused".into()) } Err(e) => Err(e) });
    match tried {
        Ok(s) => { known(|k| k.failures = 0); Some(s) }
        Err(e) => {
            log!("nothing for {id} with the account: {e}");
            known(|k| {
                k.refused.insert((id.into(), "WEB_REMIX"), Instant::now());
                if !own { k.failures += 1; if k.failures >= 3 { k.failures = 0; k.paused = Some(Instant::now()) } }
            });
            None
        }
    }
}
fn from(c: &'static Client, id: &str, want: Want) -> Res<Result<Stream, String>> {
    let mut last = String::new();
    for host in HOSTS {
        let a = match ask(c, host, id) { Ok(a) => a, Err(e) => { last = e; continue } };
        let status = a.o("playabilityStatus").s("status").unwrap_or_default();
        let reason = a.o("playabilityStatus").s("reason").unwrap_or_default();
        if status != "OK" {
            log!("{} says {status}: {reason}", c.name);
            if let Some(r) = refusal(&status, &reason) { return Ok(Err(r)) }
            last = if reason.is_empty() { "Track unavailable: no audio streams".into() } else { reason };
            continue;
        }
        let Some(p) = pick(&a, want) else { last = "Track unavailable: no audio streams".into(); continue };
        if p.url.is_empty() { last = "Track unavailable: no plain address".into(); continue }
        return Ok(Ok(made(&a, id, p, vec![("User-Agent".into(), c.agent.into())])));
    }
    Err(last)
}
/// The best way to hear a song from YouTube.
pub fn youtube(id: &str, want: Want) -> Res<Stream> {
    let key = (id.to_string(), want);
    let had = known(|k| {
        k.urls.retain(|_, v| v.1.elapsed() < KEEP);
        k.never.retain(|_, v| v.1.elapsed() < TEN);
        k.refused.retain(|_, v| v.elapsed() < TEN);
        k.never.get(id).map(|v| Err(v.0.clone())).or_else(|| k.urls.get(&key).map(|v| Ok(v.0.clone())))
    });
    if let Some(h) = had { return h }
    let start = Instant::now();
    let (mut last, mut trial) = ("Track unavailable: no audio streams".to_string(), false);
    let mut tries = 0;
    let (inside, own) = (client::signed_in(), crate::yt::parse::is_uploaded(id));
    let better = PREMIUM.load(Ordering::Relaxed) && want == Want::default();
    let early = if inside && (own || better) { with_account(id, want, own) } else { None };
    let (asked, mut never) = (early.is_some(), false);
    let out = if asked { early } else { 'found: loop {
        for c in CLIENTS {
            let is_refused = |c: &Client| known(|k| k.refused.contains_key(&(id.to_string(), c.name)));
            // Once each has been turned down, the first is asked once more.
            if is_refused(c) && !(tries > 0 && c.name == VISION.name) { continue }
            let s = match from(c, id, want) {
                Ok(Ok(s)) => s,
                Ok(Err(why)) => {
                    (last, never) = (why, true);
                    break 'found None;
                }
                Err(e) => { last = e; continue }
            };
            match works(&s) {
                Ok(true) => break 'found Some(s),
                Ok(false) => {
                    log!("{} was refused for {id}", c.name);
                    last = "YouTube refused to send this track".into();
                    // Some networks may only read over IPv4 what they asked for over IPv4.
                    if !trial && http::begin_ipv4_trial() {
                        trial = true;
                        if let Ok(Ok(s)) = from(c, id, want) { if works(&s) == Ok(true) { break 'found Some(s) } }
                    }
                    known(|k| k.refused.insert((id.into(), c.name), Instant::now()));
                }
                Err(e) => { log!("could not try {} for {id}: {e}", c.name); last = e }
            }
        }
        tries += 1;
        if tries >= 3 { break None }
        std::thread::sleep(Duration::from_millis(400 * tries));
        client::ensure_visitor(true);
    } };
    if trial { http::end_ipv4_trial(out.is_some()) }
    // It may be one's own, or only for grown-ups.
    let out = out.or_else(|| if inside { with_account(id, want, false) } else { None });
    log!("{id}: {} after {} ms", if out.is_some() { "found" } else { "not found" }, start.elapsed().as_millis());
    if out.is_none() && never { known(|k| k.never.insert(id.into(), (last.clone(), Instant::now()))); }
    let s = out.ok_or(last)?;
    known(|k| {
        if k.urls.len() >= 32 { if let Some(old) = k.urls.iter().min_by_key(|v| v.1 .1).map(|v| v.0.clone()) { k.urls.remove(&old); } }
        k.urls.insert(key, (s.clone(), Instant::now()));
    });
    Ok(s)
}
/// Someone else is listening, who may be given other songs.
pub fn forget() { known(|k| *k = Known { loudness: std::mem::take(&mut k.loudness), ..Known::default() }) }
/// The address stopped working, so it isn't given again.
pub fn drop_address(id: &str) { known(|k| k.urls.retain(|key, _| key.0 != id)) }
/// How much louder than usual a song is, in decibels, once it has been asked for.
pub fn loudness(id: &str) -> Option<f32> { known(|k| k.loudness.get(id).copied()) }
/// Whether an address says it has run out.
pub fn expired(url: &str) -> bool {
    query(url).into_iter().find(|q| q.0 == "expire").and_then(|q| q.1.parse::<i64>().ok()).is_some_and(|t| t * 1000 < now_ms() + 60_000)
}
/// Whether a song's name is one YouTube gave it.
pub fn is_video_id(id: &str) -> bool { id.len() == 11 && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_') }

#[cfg(test)]
mod tests {
    use super::*;
    fn f(mime: &str, bits: u64, more: Value) -> Value {
        let mut v = json!({"mimeType": mime, "averageBitrate": bits, "url": format!("u{bits}"), "audioSampleRate": "48000", "audioChannels": 2, "approxDurationMs": "1000"});
        if let (Value::Object(a), Value::Object(b)) = (&mut v, more) { a.extend(b) }
        v
    }
    fn chosen(list: Vec<Value>, want: Want) -> Option<String> { pick(&json!({"streamingData": {"adaptiveFormats": list}}), want).map(|p| p.url) }
    #[test]
    fn the_right_sound_is_picked() {
        let opus = "audio/webm; codecs=\"opus\"";
        let aac = "audio/mp4; codecs=\"mp4a.40.2\"";
        let all = || vec![f(aac, 129_000, json!({})), f(opus, 49_000, json!({})), f(opus, 128_000, json!({})), f("video/mp4", 900_000, json!({}))];
        assert_eq!(chosen(all(), Want::default()).unwrap(), "u128000");
        assert_eq!(chosen(all(), Want { aac: true, most: None }).unwrap(), "u129000");
        assert_eq!(chosen(all(), Want { most: Some(64), aac: false }).unwrap(), "u49000");
        assert_eq!(chosen(all(), Want { most: Some(10), aac: false }).unwrap(), "u49000");
        let dubbed = vec![f(opus, 150_000, json!({"audioTrack": {"audioIsDefault": false}})), f(opus, 120_000, json!({"audioTrack": {"audioIsDefault": true}}))];
        assert_eq!(chosen(dubbed, Want::default()).unwrap(), "u120000");
        assert_eq!(chosen(vec![], Want::default()), None);
    }
    #[test]
    fn a_no_is_told_from_a_not_now() {
        assert_eq!(refusal("UNPLAYABLE", "This video is not available in your country").as_deref(), Some("This track isn't available in your country"));
        assert_eq!(refusal("LOGIN_REQUIRED", "Sign in to confirm you're not a bot"), None);
        assert!(refusal("LOGIN_REQUIRED", "Sign in to confirm your age").unwrap().contains("age"));
        assert_eq!(refusal("ERROR", ""), None);
    }
}
