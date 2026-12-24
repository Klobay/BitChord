//! Covers that move: finds the short clip that belongs to a song or an album, and fetches it.
use crate::http::{self, CHROME};
use crate::model::Song;
use crate::pieces::{self, Part};
use crate::text::{now_ms, re};
use crate::yt::json::J;
use crate::{log, spotify, Res};
use base64::Engine;
use serde_json::{json, Value};
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use unicode_normalization::UnicodeNormalization;

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Canvas {
    pub url: String,
    /// Another shape of the same clip, for when the first can't be had.
    pub other: Option<String>,
    pub title: Option<String>,
    pub artist: Option<String>,
    pub album: Option<String>,
    /// Spotify's are tall and made to fill a phone.
    pub spotify: bool,
}
fn plain(s: &str) -> String {
    let s: String = s.nfd().filter(|c| !unicode_normalization::char::is_combining_mark(*c)).collect::<String>().to_lowercase();
    let s: String = s.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { ' ' }).collect();
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}
fn artists(raw: &str) -> Vec<String> {
    re!(r"(?i)(?:\s*,\s*|\s*&\s*|\s+×\s+|\s+x\s+|\bfeat\.?\b|\bft\.?\b|\bfeaturing\b|\bwith\b)").split(raw).map(plain).filter(|a| !a.is_empty()).collect()
}
fn credited(wanted: &str, got: &[String]) -> bool {
    let wanted = artists(wanted);
    !wanted.is_empty() && !got.is_empty() && wanted.iter().all(|w| got.contains(w))
}
/// Whether something of this name, by these, is what was asked for.
fn same(name: &str, by: &[String], want: &str, artist: &str) -> bool { plain(name) == plain(want) && credited(artist, &by.iter().map(|a| plain(a)).filter(|a| !a.is_empty()).collect::<Vec<_>>()) }
impl Canvas {
    fn matches(&self, title: &str, artist: &str, album: Option<&str>) -> bool {
        self.title.as_deref().is_none_or(|t| title.trim().is_empty() || plain(t) == plain(title))
            && self.artist.as_deref().is_none_or(|a| credited(artist, &artists(a)))
            && match (self.album.as_deref().filter(|a| !a.trim().is_empty()), album.filter(|a| !a.trim().is_empty())) { (Some(a), Some(b)) => plain(a) == plain(b), _ => true }
    }
}
/// A name without what an uploader adds to it.
fn cleaned(s: &str) -> String {
    let t = re!(r"(?i)\((?:from|official|lyrical|video|audio)[^)]*\)|\[[^\]]*\]|\b(?:official (?:video|audio|music video)|lyrical|full song|4k video)\b").replace_all(s, " ").into_owned();
    let t = t.split(" | ").next().unwrap().split_whitespace().collect::<Vec<_>>().join(" ");
    if t.is_empty() { s.into() } else { t }
}

struct Entry { key: String, found: Option<Canvas>, with_album: bool, with_spotify: bool }
static KNOWN: Mutex<VecDeque<Entry>> = Mutex::new(VecDeque::new());
/// One at a time: opening a player and its page at once asks for the same thing twice.
static ASKING: Mutex<()> = Mutex::new(());
const KEPT: usize = 64;

fn known(key: &str) -> Option<(Option<Canvas>, bool, bool)> {
    let mut k = KNOWN.lock().unwrap_or_else(|e| e.into_inner());
    let i = k.iter().position(|e| e.key == key)?;
    let e = k.remove(i)?;
    let r = (e.found.clone(), e.with_album, e.with_spotify);
    k.push_back(e);
    Some(r)
}
fn allowed(c: Option<Canvas>, spotify: bool) -> Option<Canvas> { c.filter(|c| spotify || !c.spotify) }
type Ask<'a> = &'a dyn Fn() -> Option<Canvas>;
fn resolve(key: String, with_album: bool, with_spotify: bool, fits: impl Fn(&Canvas) -> bool, sources: [Ask; 4]) -> Option<Canvas> {
    let _one = ASKING.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((found, album, spotify)) = known(&key) {
        // Nothing found is asked again only when there is more to ask with than last time.
        if allowed(found.clone(), with_spotify).is_some() || (album || !with_album) && (spotify || !with_spotify) { return allowed(found, with_spotify) }
    }
    let found = sources.iter().take(if with_spotify { 4 } else { 3 }).find_map(|s| s().filter(&fits));
    let mut k = KNOWN.lock().unwrap_or_else(|e| e.into_inner());
    k.retain(|e| e.key != key);
    if k.len() >= KEPT { k.pop_front(); }
    k.push_back(Entry { key, found: found.clone(), with_album, with_spotify });
    found
}
/// What is known already, without asking anyone.
pub fn cached(s: &Song, spotify: bool) -> Option<Canvas> { allowed(known(&format!("song|{}", s.id))?.0, spotify) }
pub fn of_song(s: &Song, spotify: bool) -> Option<Canvas> {
    if s.id.is_empty() || s.is_local() { return None }
    let (title, artist, album) = (cleaned(&s.title), cleaned(&s.artist), s.album.as_deref());
    if title.trim().is_empty() || artist.trim().is_empty() { return None }
    resolve(format!("song|{}", s.id), album.is_some(), spotify, |c| c.matches(&title, &artist, album), [
        &|| apple::song(&title, &artist, album), &|| tidal(&title, &artist, album, false), &|| community(&title, &artist, album, false), &|| from_spotify(&title, &artist, album, false),
    ])
}
pub fn of_album(name: &str, artist: &str, spotify: bool) -> Option<Canvas> {
    let (name, artist) = (cleaned(name), cleaned(artist));
    if name.trim().is_empty() || artist.trim().is_empty() { return None }
    resolve(format!("album|{name}|{artist}"), true, spotify, |c| c.matches(&name, &artist, Some(&name)), [
        &|| apple::album(&name, &artist), &|| tidal(&name, &artist, None, true), &|| community(&name, &artist, Some(&name), true), &|| from_spotify(&name, &artist, None, true),
    ])
}
fn country() -> String {
    let t = crate::locale::system().replace('_', "-");
    t.split('-').next_back().filter(|c| c.len() == 2 && t.contains('-') && c.chars().all(|c| c.is_ascii_alphabetic())).unwrap_or("US").to_uppercase()
}
fn names(v: &[Value]) -> Vec<String> { v.iter().filter_map(|a| a.s("name")).collect() }
fn joined(v: &[String]) -> Option<String> { Some(v.join(", ")).filter(|a| !a.trim().is_empty()) }

// ---- Apple Music ----

mod apple {
    use super::*;
    const AMP: &str = "https://amp-api.music.apple.com/v1/catalog";
    /// A clip has to fit this well before it is taken.
    const LEAST: i32 = 12;
    fn ask(path: &str, params: &[(&str, &str)], bearer: &str) -> Option<Value> {
        let mut r = http::get(format!("{AMP}/{}/{path}", country().to_lowercase()));
        for (k, v) in params { r = r.query(k, v) }
        r.header("Authorization", format!("Bearer {bearer}")).header("Origin", "https://music.apple.com").header("Referer", "https://music.apple.com/").agent(CHROME).timeout(15).read_json().ok()
    }
    fn has(a: &str, b: &str) -> bool { a.to_lowercase().contains(&b.to_lowercase()) }
    fn ranked(v: Option<&Value>, title: &str, artist: &str, album: Option<&str>, itself: bool) -> Vec<Value> {
        let mut hits: Vec<(i32, &Value)> = v.a("data").iter().filter_map(|h| Some((score(h, title, artist, album, itself)?, h))).filter(|h| h.0 >= LEAST).collect();
        hits.sort_by_key(|h| -h.0);
        hits.into_iter().map(|h| h.1.clone()).collect()
    }
    pub fn song(title: &str, artist: &str, album: Option<&str>) -> Option<Canvas> {
        let bearer = token()?;
        let mut term = if has(title, artist) { title.to_string() } else { format!("{artist} {title}") };
        if let Some(a) = album.filter(|a| !a.trim().is_empty() && !has(title, a)) { term += " "; term += a }
        let r = ask("search", &[("term", &term), ("types", "songs"), ("limit", "10"), ("extend", "editorialVideo"), ("include", "albums")], &bearer)?;
        for s in ranked(r.o("results").and_then(|r| r.o("songs")), title, artist, album, false) {
            let Some(a) = s.o("attributes") else { continue };
            let (name, by) = (a.s("name"), a.s("artistName"));
            if let Some((url, other)) = a.o("editorialVideo").and_then(clips) { return Some(Canvas { url, other, title: name, artist: by, album: a.s("albumName"), spotify: false }) }
            let Some(id) = album_of(&s) else { continue };
            let found = ask(&format!("albums/{id}"), &[("extend", "editorialVideo")], &bearer).and_then(|r| {
                let a = r.a("data").first()?.o("attributes")?.clone();
                let title = a.s("name").unwrap_or_default();
                if compilation(&title) { return None }
                let (url, other) = a.o("editorialVideo").and_then(clips)?;
                Some(Canvas { url, other, title: name.clone(), artist: by.clone().or(a.s("artistName")), album: Some(title), spotify: false })
            });
            if found.is_some() { return found }
        }
        None
    }
    pub fn album(name: &str, artist: &str) -> Option<Canvas> {
        let term = if has(name, artist) { name.to_string() } else { format!("{artist} {name}") };
        let r = ask("search", &[("term", &term), ("types", "albums"), ("limit", "10"), ("extend", "editorialVideo")], &token()?)?;
        ranked(r.o("results").and_then(|r| r.o("albums")), name, artist, Some(name), true).iter().find_map(|h| {
            let a = h.o("attributes")?;
            let (url, other) = a.o("editorialVideo").and_then(clips)?;
            Some(Canvas { url, other, title: a.s("name"), artist: a.s("artistName"), album: a.s("name"), spotify: false })
        })
    }
    fn album_of(song: &Value) -> Option<String> {
        if let Some(id) = song.o("relationships").and_then(|r| r.o("albums")).and_then(|a| a.a("data").first()).and_then(|d| d.s("id")) { return Some(id).filter(|i| !i.starts_with("pl.")) }
        let url = song.o("attributes")?.s("url")?;
        let id = url.split_once("/album/")?.1.split('?').next()?.rsplit('/').next()?;
        (!id.is_empty() && id.chars().all(|c| c.is_ascii_digit())).then(|| id.into())
    }
    /// The clip that suits a square cover best, and another one.
    pub(super) fn clips(v: &Value) -> Option<(String, Option<String>)> {
        let link = |names: &[&str]| names.iter().find_map(|n| { let a = v.o(n)?; ["video", "videoUrl", "hlsUrl", "url"].iter().find_map(|k| a.s(k)).filter(|u| !u.trim().is_empty()) });
        let all: Vec<String> = [link(&["motionDetailSquare", "motionSquareVideo1x1"]), link(&["motionDetailRaw"]), link(&["motionDetailTall", "motionTallVideo3x4"])].into_iter().flatten().collect();
        let first = all.first()?.clone();
        let other = all.into_iter().find(|u| *u != first);
        Some((first, other))
    }
    pub(super) fn score(song: &Value, title: &str, artist: &str, album: Option<&str>, itself: bool) -> Option<i32> {
        let a = song.o("attributes")?;
        let (name, by) = (a.s("name").unwrap_or_default(), a.s("artistName").unwrap_or_default());
        let on = if itself { name.clone() } else { a.s("albumName").unwrap_or_default() };
        if compilation(&name) || compilation(&on) || !credited(artist, &artists(&by)) { return None }
        let near = |a: &str, b: &str, same, near, far| if a == b { same } else if a.contains(b) || b.contains(a) { near } else { far };
        let mut score = 10 + near(&plain(&name), &plain(title), 15, 7, -10);
        if let Some(a) = album.filter(|a| !a.trim().is_empty() && !on.trim().is_empty()) { score += near(&plain(&on), &plain(a), 20, 10, 0) }
        for w in ["deluxe", "expanded", "remastered", "remix", "version", "edit", "mix", "bonus"] {
            if has(&name, w) { score += if has(title, w) { 5 } else { -3 } }
        }
        Some(score)
    }
    fn compilation(name: &str) -> bool {
        let n = name.to_lowercase();
        ["playlist", "set list", "essentials", "dj mix", "mixed", "apple music", "today's hits", "session"].iter().any(|w| n.contains(w))
    }
    /// The token, until when it is good, and when to ask again after not getting one.
    static TOKEN: Mutex<(Option<(String, i64)>, i64)> = Mutex::new((None, 0));
    fn token() -> Option<String> {
        let mut t = TOKEN.lock().unwrap_or_else(|e| e.into_inner());
        let now = now_ms();
        if let Some((k, until)) = &t.0 { if now < until - 60_000 { return Some(k.clone()) } }
        if now < t.1 { return None }
        let get = |url: String| http::get(url).agent(CHROME).timeout(15).text().ok();
        let page = get("https://music.apple.com/us/browse".into()).unwrap_or_default();
        let mut seen: Vec<&str> = vec![];
        for path in re!(r"/assets/index(?:-legacy)?[~-][A-Za-z0-9_-]+\.js").find_iter(&page).map(|m| m.as_str()) {
            if seen.contains(&path) { continue }
            seen.push(path);
            let Some(script) = get(format!("https://music.apple.com{path}")) else { continue };
            if let Some(k) = key_in(&script, now) { t.0 = Some(k.clone()); return Some(k.0) }
        }
        t.1 = now + 30 * 60_000;
        log!("canvas: could not read Apple Music's web player token");
        None
    }
    pub(super) fn key_in(script: &str, now: i64) -> Option<(String, i64)> {
        let keys: Vec<(String, i64, bool)> = re!(r"ey[A-Za-z0-9_-]+\.ey[A-Za-z0-9_-]+\.[A-Za-z0-9_-]+").find_iter(script).filter_map(|m| {
            let part = m.as_str().split('.').nth(1)?;
            let v: Value = serde_json::from_slice(&base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(part).ok()?).ok()?;
            let until = v.n("exp")? as i64 * 1000;
            (until > now).then(|| (m.as_str().to_string(), until, v.get("root_https_origin").is_some_and(|o| o.to_string().contains("music.apple.com"))))
        }).collect();
        keys.iter().find(|k| k.2).or(keys.first()).map(|k| (k.0.clone(), k.1))
    }
}

// ---- Tidal ----

fn tidal(name: &str, artist: &str, album: Option<&str>, albums: bool) -> Option<Canvas> {
    let (kind, part) = if albums { ("ALBUMS", "albums") } else { ("TRACKS", "tracks") };
    let term = if albums { format!("{name} {artist}") } else { match album.filter(|a| !a.trim().is_empty()) { Some(a) => format!("{a} {artist} {name}"), None => format!("{artist} {name}") } };
    let r = http::get("https://api.tidal.com/v1/search").query("query", term).query("limit", 10).query("types", kind).query("countryCode", country())
        .header("X-Tidal-Token", "vNVdglQOjFJJGG2U").agent(CHROME).timeout(15).read_json().ok()?;
    r.o(part)?.a("items").iter().find_map(|i| {
        let title = i.s("title")?;
        let by = names(i.a("artists"));
        if !same(&title, &by, name, artist) { return None }
        let on = if albums { i } else { i.o("album")? };
        Some(Canvas { url: tidal_clip(&on.s("videoCover")?)?, other: None, artist: joined(&by), album: on.s("title"), title: Some(title), spotify: false })
    })
}
fn tidal_clip(id: &str) -> Option<String> {
    let parts: Vec<&str> = id.split('-').collect();
    (parts.len() == 5).then(|| format!("https://resources.tidal.com/videos/{}/1280x1280.mp4", parts.join("/")))
}

// ---- A list kept by its listeners ----

#[derive(Clone)]
struct Listed { song: String, artist: String, album: String, url: String }
fn community(name: &str, artist: &str, album: Option<&str>, albums: bool) -> Option<Canvas> {
    static LIST: Mutex<(Vec<Listed>, i64)> = Mutex::new((vec![], 0));
    let mut l = LIST.lock().unwrap_or_else(|e| e.into_inner());
    if now_ms() - l.1 >= 30 * 60_000 {
        l.1 = now_ms();
        let r = http::get("https://vivimusicanvas.mkmdevilmi.workers.dev/canvas.json").agent(CHROME).timeout(15).read_json().unwrap_or_default();
        let all: Vec<Listed> = r.a("items").iter().filter_map(|i| Some(Listed { song: i.s("song")?, artist: i.s("artist")?, album: i.s("album").unwrap_or_default(), url: i.s("url")? })).collect();
        if !all.is_empty() { l.0 = all }
    }
    in_list(&l.0, name, artist, album, albums)
}
fn in_list(all: &[Listed], name: &str, artist: &str, album: Option<&str>, albums: bool) -> Option<Canvas> {
    let near = |a: &str, b: &str| !b.is_empty() && (a.contains(b) || b.contains(a));
    let (name, artist, album) = (plain(name), plain(artist), album.map(plain).unwrap_or_default());
    all.iter().find(|l| {
        let on = plain(&l.album);
        near(&artist, &plain(&l.artist)) && if albums { !name.is_empty() && on == name } else { near(&name, &plain(&l.song)) && (on.is_empty() || album.is_empty() || on == album) }
    }).map(|l| Canvas { url: l.url.clone(), other: None, title: Some(if albums { l.album.clone() } else { l.song.clone() }), artist: Some(l.artist.clone()), album: Some(l.album.clone()).filter(|a| !a.trim().is_empty()), spotify: false })
}

// ---- Spotify ----

fn from_spotify(name: &str, artist: &str, album: Option<&str>, albums: bool) -> Option<Canvas> {
    let t = spotify::tokens()?;
    let get = |r: http::Req| r.header("Authorization", format!("Bearer {}", t.bearer)).header_if("Client-Token", t.client.as_ref()).agent(CHROME).timeout(15).read_json().ok();
    let (kind, part) = if albums { ("album", "albums") } else { ("track", "tracks") };
    let q = [Some(name), Some(artist), album].into_iter().flatten().collect::<Vec<_>>().join(" ");
    let r = get(http::get("https://api.spotify.com/v1/search").query("q", q).query("type", kind).query("limit", 10))?;
    let mut hits = r.o(part)?.a("items").iter().filter_map(|i| { let title = i.s("name")?; let by = names(i.a("artists")); same(&title, &by, name, artist).then_some((i, title, by)) });
    let made = |url, title: String, by: Vec<String>, album| Canvas { url, other: None, title: Some(title), artist: joined(&by).or(Some(artist.into())), album, spotify: true };
    if albums {
        return hits.find_map(|(i, title, by)| {
            let first = get(http::get(format!("https://api.spotify.com/v1/albums/{}/tracks", i.s("id")?)).query("limit", 1))?.a("items").first()?.s("uri")?;
            Some(made(spotify_clip(&first, &t)?, title.clone(), by, Some(title)))
        });
    }
    let (i, title, by) = hits.find(|h| h.0.s("uri").is_some())?;
    Some(made(spotify_clip(&i.s("uri")?, &t)?, title, by, i.o("album").and_then(|a| a.s("name"))))
}
/// What asking for a song's clip comes to: its address, that it has none, or why it failed and whether the query was too old.
#[derive(Debug, PartialEq)]
enum Said { Clip(String), None, Failed(String, bool) }
fn read_clip(v: &Value) -> Said {
    let Some(data) = v.o("data") else {
        let why: Vec<String> = v.a("errors").iter().filter_map(|e| e.s("message")).collect();
        let old = why.iter().any(|w| w.to_lowercase().contains("persistedquerynotfound"));
        return Said::Failed(if why.is_empty() { "no data".into() } else { why.join("; ") }, old);
    };
    let url = data.o("trackUnion").and_then(|t| t.o("canvas")).and_then(|c| c.s("url"));
    match url.filter(|u| u.starts_with("https://") && re!(r"(?i)\.mp4(?:[?#]|$)").is_match(u)) { Some(u) => Said::Clip(u), None => Said::None }
}
fn spotify_clip(track: &str, t: &spotify::Tokens) -> Option<String> {
    let ask = |anew: bool| {
        let r = http::post("https://api-partner.spotify.com/pathfinder/v2/query").header("Accept", "application/json").header("Accept-Language", "en").header("App-platform", "WebPlayer")
            .header("Authorization", format!("Bearer {}", t.bearer)).header_if("Client-Token", t.client.as_ref()).agent(CHROME).timeout(15)
            .json(&json!({ "operationName": "canvas", "variables": { "trackUri": track }, "extensions": { "persistedQuery": { "version": 1, "sha256Hash": query_hash(anew) } } })).read_json();
        match r { Ok(v) => read_clip(&v), Err(e) => Said::Failed(e, false) }
    };
    let said = match ask(false) { Said::Failed(_, true) => ask(true), s => s };
    match said { Said::Clip(u) => return Some(u), Said::None => {} Said::Failed(why, _) => log!("canvas: Spotify's query failed ({why})") }
    let r = http::post("https://spclient.wg.spotify.com/canvaz-cache/v0/canvases").header("Accept", "application/protobuf").header("Accept-Language", "en")
        .header("Authorization", format!("Bearer {}", t.bearer)).header_if("Client-Token", t.client.as_ref()).agent("Spotify/9.0.34.593 iOS/18.4 (iPhone15,3)").timeout(15)
        .bytes("application/protobuf", proto::field(1, &proto::field(1, track.as_bytes()))).send().ok()?.ok().ok()?;
    let clips: Vec<(String, Option<String>)> = proto::fields(&r.body).into_iter().filter(|f| f.0 == 1).filter_map(|f| {
        let (mut url, mut of) = (None, None);
        for (n, b) in proto::fields(f.1) { match n { 2 => url = Some(String::from_utf8_lossy(b).into_owned()), 5 => of = Some(String::from_utf8_lossy(b).into_owned()), _ => {} } }
        Some((url?, of))
    }).collect();
    clips.iter().find(|c| c.1.as_deref() == Some(track)).or(clips.first()).map(|c| c.0.clone())
        .or_else(|| re!(r#"https://[^"'\s\x00-\x1F]+\.cnvs\.mp4"#).find(&String::from_utf8_lossy(&r.body)).map(|m| m.as_str().into()))
}
/// What the web player calls its query for a clip: changes now and then, and is then read from its scripts.
fn query_hash(anew: bool) -> String {
    static HASH: Mutex<(Option<String>, i64)> = Mutex::new((None, 0));
    let mut h = HASH.lock().unwrap_or_else(|e| e.into_inner());
    let good_for = if h.0.is_some() { 12 * 60 } else { 30 } * 60_000;
    if anew || h.1 == 0 || now_ms() - h.1 >= good_for {
        h.1 = now_ms();
        let get = |u: &str| http::get(u).agent(CHROME).timeout(15).text().ok();
        let page = get("https://open.spotify.com/").unwrap_or_default();
        let mut scripts: Vec<&str> = re!(r"https://open\.spotifycdn\.com/cdn/build/web-player/[A-Za-z0-9._~-]+\.js").find_iter(&page).map(|m| m.as_str()).collect();
        scripts.dedup();
        if let Some(f) = scripts.iter().take(8).find_map(|s| hash_in(&get(s)?)) { h.0 = Some(f) }
    }
    h.0.clone().unwrap_or("575138ab27cd5c1b3e54da54d0a7cc8d85485402de26340c2145f0f6bb5e7a9f".into())
}
fn hash_in(script: &str) -> Option<String> {
    re!(r#"["'](\w+)["']\s*,\s*["']query["']\s*,\s*["']([0-9a-f]{64})["']"#).captures_iter(script).find(|c| &c[1] == "canvas").map(|c| c[2].to_string())
}
/// As little of protocol buffers as this needs.
mod proto {
    fn number(out: &mut Vec<u8>, mut n: usize) { while n > 0x7f { out.push(n as u8 & 0x7f | 0x80); n >>= 7 } out.push(n as u8) }
    pub fn field(n: usize, b: &[u8]) -> Vec<u8> { let mut v = vec![]; number(&mut v, n << 3 | 2); number(&mut v, b.len()); v.extend(b); v }
    /// The fields that hold bytes, and their numbers.
    pub fn fields(b: &[u8]) -> Vec<(u64, &[u8])> {
        let mut at = 0;
        let read = |at: &mut usize| { let (mut n, mut by) = (0u64, 0); while let Some(&x) = b.get(*at) { *at += 1; if by < 64 { n |= (x as u64 & 0x7f) << by } by += 7; if x & 0x80 == 0 { break } } n };
        let mut out = vec![];
        while at < b.len() {
            let tag = read(&mut at);
            match tag & 7 {
                0 => { read(&mut at); }
                1 => at += 8,
                5 => at += 4,
                2 => { let n = read(&mut at) as usize; let end = at.saturating_add(n).min(b.len()); out.push((tag >> 3, &b[at.min(end)..end])); at = end }
                _ => break,
            }
        }
        out
    }
}

// ---- The clip itself ----

/// Clips together take no more room than this.
const ROOM: u64 = 512 << 20;
/// The file of a clip, fetched into `dir` when it isn't there yet; no bigger than it has to be for `edge`.
pub fn file(url: &str, dir: &Path, edge: u32) -> Res<PathBuf> {
    use sha2::Digest;
    let to = dir.join(format!("{}.mp4", &crate::text::hex(&sha2::Sha256::digest(url))[..32]));
    if to.metadata().is_ok_and(|m| m.len() > 0) {
        // The ones used last stay longest.
        if let Ok(f) = std::fs::File::options().append(true).open(&to) { let _ = f.set_modified(std::time::SystemTime::now()); }
        return Ok(to);
    }
    let get = |p: &Part| {
        let r = http::get(&p.url).agent(CHROME).header("Accept", "*/*").header_if("Range", p.range.map(|(a, b)| format!("bytes={a}-{b}"))).timeout(60).send()?.ok()?;
        Ok::<_, String>(match p.range { Some((a, b)) if r.status == 200 => r.body.get(a as usize..(b as usize + 1).min(r.body.len())).ok_or("the clip is cut short")?.to_vec(), _ => r.body })
    };
    let body = if pieces::Kind::of(None, url) == Some(pieces::Kind::Hls) {
        let mut all = vec![];
        for p in pieces::film(url, edge)? { all.extend(get(&p)?) }
        all
    } else { get(&Part { url: url.into(), range: None })? };
    if body.is_empty() { return Err("the clip came back empty".into()) }
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let part = to.with_extension(format!("{:x}", crate::text::random()));
    std::fs::write(&part, &body).and_then(|_| std::fs::rename(&part, &to)).map_err(|e| { let _ = std::fs::remove_file(&part); e.to_string() })?;
    trim(dir, &to);
    Ok(to)
}
fn trim(dir: &Path, keep: &Path) {
    let mut all: Vec<_> = std::fs::read_dir(dir).into_iter().flatten().flatten().filter_map(|f| { let m = f.metadata().ok()?; Some((m.modified().ok()?, m.len(), f.path())) }).collect();
    let mut total: u64 = all.iter().map(|f| f.1).sum();
    all.sort_by_key(|f| f.0);
    for (_, size, path) in all { if total <= ROOM { break } if path != keep && std::fs::remove_file(path).is_ok() { total -= size } }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn names_that_are_the_same() {
        assert_eq!(cleaned("Ocean Drive (Official Video) | HD"), "Ocean Drive");
        assert_eq!(cleaned("[Remastered]"), "[Remastered]");
        assert_eq!(artists("Beyoncé feat. JAY-Z & Mix × Ed x Q, Y with Z"), ["beyonce", "jay z", "mix", "ed", "q", "y", "z"]);
        assert!(same("Café!", &["Ana".into(), "Bo".into()], "cafe", "bo"));
        assert!(!same("Cafe", &["Ana".into()], "cafe", "Ana & Bo"));
        let c = Canvas { title: Some("A".into()), artist: Some("X, Y".into()), album: Some("One".into()), ..Canvas::default() };
        assert!(c.matches("a", "Y", None) && c.matches("a", "x", Some("ONE")) && !c.matches("a", "x", Some("Two")) && !c.matches("b", "x", None) && !c.matches("a", "z", None));
    }
    #[test]
    fn apple_music() {
        let song = |name: &str, by: &str, album: &str| json!({ "attributes": { "name": name, "artistName": by, "albumName": album } });
        let score = |s: Value, album: Option<&str>| apple::score(&s, "Ocean Drive", "Duke", album, false);
        assert_eq!(score(song("Ocean Drive", "Duke", "Ocean"), Some("Ocean")), Some(45));
        assert_eq!(score(song("Ocean Drive (Remix)", "Duke & Ann", "Ocean"), None), Some(10 + 7 - 3 - 3));
        assert_eq!(score(song("Ocean Drive", "Someone", "Ocean"), None), None);
        assert_eq!(score(song("Ocean Drive", "Duke", "Duke Essentials"), None), None);
        let v = json!({ "motionTallVideo3x4": { "video": "t" }, "motionDetailRaw": { "url": "r" }, "motionSquareVideo1x1": { "video": "s" } });
        assert_eq!(apple::clips(&v), Some(("s".into(), Some("r".into()))));
        assert_eq!(apple::clips(&json!({ "motionDetailTall": { "video": "t" } })), Some(("t".into(), None)));
        let key = |v: Value| format!("eyA.{}.zz", base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(v.to_string()));
        let (old, any, web) = (key(json!({ "exp": 5 })), key(json!({ "exp": 50 })), key(json!({ "exp": 60, "root_https_origin": ["https://music.apple.com"] })));
        assert_eq!(apple::key_in(&format!("a=\"{old}\";b=\"{any}\";c=\"{web}\""), 10_000), Some((web, 60_000)));
        assert_eq!(apple::key_in(&format!("\"{old}\",\"{any}\""), 10_000), Some((any, 50_000)));
    }
    #[test]
    fn others() {
        assert_eq!(tidal_clip("1-2-3-4-5").unwrap(), "https://resources.tidal.com/videos/1/2/3/4/5/1280x1280.mp4");
        assert_eq!(tidal_clip("1-2"), None);
        let all = [Listed { song: "Ocean".into(), artist: "Duke Band".into(), album: "Sea".into(), url: "u".into() }];
        assert!(in_list(&all, "Ocean Drive", "Duke", None, false).is_some() && in_list(&all, "Ocean", "Duke", Some("Land"), false).is_none());
        assert!(in_list(&all, "sea", "Duke", None, true).is_some() && in_list(&all, "se", "Duke", None, true).is_none());
        assert_eq!(read_clip(&json!({ "data": { "trackUnion": { "canvas": { "url": "https://x/a.mp4" } } } })), Said::Clip("https://x/a.mp4".into()));
        assert_eq!(read_clip(&json!({ "data": { "trackUnion": { "canvas": { "url": "https://x/a.jpg" } } } })), Said::None);
        assert_eq!(read_clip(&json!({ "errors": [{ "message": "PersistedQueryNotFound" }] })), Said::Failed("PersistedQueryNotFound".into(), true));
        assert_eq!(hash_in(&format!("x(\"other\",\"query\",\"{}\"),x('canvas', 'query', '{}')", "a".repeat(64), "b".repeat(64))), Some("b".repeat(64)));
    }
    #[test]
    fn buffers() {
        let long = "u".repeat(300);
        let mut inner = proto::field(2, long.as_bytes());
        inner.extend([3 << 3, 0x96, 1, 4 << 3 | 5, 1, 2, 3, 4]);
        inner.extend(proto::field(5, b"track"));
        let all = proto::field(1, &inner);
        let f = proto::fields(&all);
        assert_eq!((f.len(), f[0].0), (1, 1));
        assert_eq!(proto::fields(f[0].1), [(2, long.as_bytes()), (5, &b"track"[..])]);
        assert_eq!(proto::fields(&[10, 200, 1, 7]), [(1, &[7u8][..])]);
        assert!(proto::fields(&[10, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 1]).len() < 2);
    }
}
