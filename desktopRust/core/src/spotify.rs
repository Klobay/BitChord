//! Spotify: its sign-in, the playlists of an account, public playlists, and finding their songs on YouTube Music.
use crate::Held as _;
use crate::http::{self, CHROME};
use crate::matching::Target;
use crate::model::{Filter, Found, Song};
use crate::text::{now_ms, re};
use crate::yt::{self, json::J};
use crate::{log, Res};
use base64::Engine;
use hmac::{Hmac, Mac};
use serde_json::{json, Value};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::sync::Mutex;

pub const PAGE: &str = "spotify:playlist:";
/// The ids of rows still being looked for, and of rows YouTube Music doesn't have.
pub const PENDING: &str = "sp:";
pub const MISSING: &str = "sp-miss:";
pub const LIKED: &str = "liked";
const LIKED_COVER: &str = "https://misc.scdn.co/liked-songs/liked-songs-640.png";
const QUERY: &str = "https://api-partner.spotify.com/pathfinder/v2/query";
const RETRY: i64 = 30 * 60_000;

pub fn unresolved(s: &Song) -> bool { s.id.starts_with(PENDING) || s.id.starts_with(MISSING) }

// ---- Signing in ----

#[derive(Default)]
struct Session { cookie: String, access: Option<(String, i64)>, client_id: Option<String>, client: Option<(String, i64)>, web: Option<(String, String)>, again: i64 }
static SESSION: Mutex<Option<Session>> = Mutex::new(None);
#[derive(Clone)]
pub struct Tokens { pub bearer: String, pub client: Option<String> }

pub fn set_cookie(c: &str) {
    let mut s = SESSION.lock().unwrap_or_else(|e| e.into_inner());
    let s = s.get_or_insert_default();
    if s.cookie == c.trim() { return }
    *s = Session { cookie: c.trim().into(), web: s.web.take(), ..Session::default() };
}
pub fn signed_in() -> bool { SESSION.lock().unwrap_or_else(|e| e.into_inner()).as_ref().is_some_and(|s| !s.cookie.is_empty()) }

const SECRET: [u8; 20] = [107, 81, 49, 57, 67, 93, 87, 81, 69, 67, 40, 93, 48, 50, 46, 91, 94, 113, 41, 47];
const SECRET_NAME: u32 = 12;
fn code(secret: &[u8], secs: i64) -> String {
    let key: String = secret.iter().enumerate().map(|(i, v)| (*v as usize ^ (i % 33 + 9)).to_string()).collect();
    let mut m = Hmac::<sha1::Sha1>::new_from_slice(key.as_bytes()).unwrap();
    m.update(&(secs / 30).to_be_bytes());
    let h = m.finalize().into_bytes();
    let at = (h[19] & 15) as usize;
    let n = u32::from_be_bytes([h[at] & 0x7f, h[at + 1], h[at + 2], h[at + 3]]);
    format!("{:06}", n % 1_000_000)
}
/// What requests are signed with; none when signed out or refused.
pub fn tokens() -> Option<Tokens> {
    let mut s = SESSION.lock().unwrap_or_else(|e| e.into_inner());
    let s = s.get_or_insert_default();
    if s.cookie.is_empty() { return None }
    let now = now_ms();
    let bearer = match &s.access {
        Some((t, until)) if now < until - 30_000 => t.clone(),
        _ => {
            if now < s.again { return None }
            let c = code(&SECRET, now / 1000);
            let r = http::get("https://open.spotify.com/api/token").query("reason", "init").query("productType", "web-player")
                .query("totp", &c).query("totpServer", &c).query("totpVer", SECRET_NAME)
                .header("Cookie", format!("sp_dc={}", s.cookie)).header("Referer", "https://open.spotify.com/").header("App-Platform", "WebPlayer")
                .agent(CHROME).timeout(15).read_json().unwrap_or_default();
            let Some(t) = r.s("accessToken").filter(|t| !t.trim().is_empty()) else {
                s.again = now + RETRY;
                log!("spotify: no access token was given");
                return None;
            };
            s.access = Some((t.clone(), r.n("accessTokenExpirationTimestampMs").map_or(now + 3_600_000, |n| n as i64)));
            s.client_id = r.s("clientId");
            t
        }
    };
    Some(Tokens { bearer, client: client_token(s, now) })
}
fn client_token(s: &mut Session, now: i64) -> Option<String> {
    if let Some((t, until)) = &s.client { if now < until - 30_000 { return Some(t.clone()) } }
    let id = s.client_id.clone()?;
    if s.web.is_none() {
        let page = http::get("https://open.spotify.com").agent(CHROME).timeout(15).text().ok()?;
        let config = re!(r#"<script id="appServerConfig" type="text/plain">([^<]+)</script>"#).captures(&page)?[1].to_string();
        let config: Value = serde_json::from_slice(&base64::engine::general_purpose::STANDARD.decode(config).ok()?).ok()?;
        let hex = crate::text::random_name(32, "0123456789abcdef");
        s.web = Some((config.s("clientVersion")?, format!("{}-{}-{}-{}-{}", &hex[..8], &hex[8..12], &hex[12..16], &hex[16..20], &hex[20..])));
    }
    let (version, device) = s.web.clone()?;
    let ask = json!({ "client_data": { "client_version": version, "client_id": id, "js_sdk_data": {
        "device_brand": "unknown", "device_model": "unknown", "os": "linux", "os_version": "10.0", "device_id": device, "device_type": "computer" } } });
    let r = http::post("https://clienttoken.spotify.com/v1/clienttoken").header("Accept", "application/json").agent(CHROME).json(&ask).timeout(15).read_json().ok()?;
    if r.s("response_type").as_deref() != Some("RESPONSE_GRANTED_TOKEN_RESPONSE") { return None }
    let g = r.o("granted_token")?;
    let t = g.s("token")?;
    s.client = Some((t.clone(), now + g.n("expires_after_seconds").unwrap_or(3600.0) as i64 * 1000));
    Some(t)
}

// ---- An account's playlists ----

#[derive(Clone, Debug, PartialEq)]
pub struct Playlist { pub id: String, pub name: String, pub owner: Option<String>, pub image: Option<String> }
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Track { pub id: String, pub title: String, pub artist: String, pub album: Option<String>, pub ms: i64, pub image: Option<String> }
impl Track {
    /// The row it is until its song is found.
    pub fn pending(&self) -> Song {
        Song {
            id: format!("{PENDING}{}", self.id), title: self.title.clone(), artist: self.artist.clone(), thumb: self.image.clone(), album: self.album.clone(),
            duration: (self.ms > 0).then(|| format!("{}:{:02}", self.ms / 60_000, self.ms / 1000 % 60)), ..Song::default()
        }
    }
    pub fn missing(&self) -> Song { Song { id: format!("{MISSING}{}", self.id), ..self.pending() } }
}
/// A page of a list: what is on it, how much there is in all, and how much of that this page was.
type Page<T> = (Vec<T>, usize, usize);

fn ask(op: &str, hash: &str, variables: Value) -> Res<Value> {
    let t = tokens().ok_or("Spotify sign-in expired")?;
    let r = http::post(QUERY).header("Authorization", format!("Bearer {}", t.bearer)).header("Accept", "application/json").header("app-platform", "WebPlayer")
        .header("Origin", "https://open.spotify.com").header("Referer", "https://open.spotify.com/").agent(CHROME).header_if("Client-Token", t.client)
        .json(&json!({ "variables": variables, "operationName": op, "extensions": { "persistedQuery": { "version": 1, "sha256Hash": hash } } })).send()?;
    if !(200..300).contains(&r.status) { return Err(format!("Spotify {op} failed ({})", r.status)) }
    let v = r.json()?;
    match v.a("errors").first().and_then(|e| e.s("message")).filter(|m| !m.trim().is_empty()) { Some(m) => Err(m), None => Ok(v) }
}
const LIBRARY: &str = "973e511ca44261fda7eebac8b653155e7caee3675abb4fb110cc1b8c78b091c3";
const PLAYLIST: &str = "346811f856fb0b7e4f6c59f8ebea78dd081c6e2fb01b77c954b26259d5fc6763";
const TRACKS: &str = "087278b20b743578a6262c2b0b4bcd20d879c503cc359a2285baf083ef944240";
fn playlist_vars(id: &str, offset: usize, limit: usize) -> Value {
    json!({ "uri": format!("{PAGE}{id}"), "offset": offset, "limit": limit, "enableWatchFeedEntrypoint": false })
}
fn last_part(uri: &str) -> String { uri.rsplit(':').next().unwrap().into() }
fn largest(images: Option<&Value>) -> Option<String> {
    let mut best: Option<(String, f64)> = None;
    for s in images.a("items").first().a("sources") {
        let Some(u) = s.s("url") else { continue };
        let w = s.n("width").unwrap_or(0.0);
        if best.as_ref().is_none_or(|b| w > b.1) { best = Some((u, w)) }
    }
    best.map(|b| b.0)
}
fn read_playlists(v: &Value) -> Res<Page<Playlist>> {
    let lib = v.o("data").o("me").o("libraryV3").ok_or("Spotify library response was empty")?;
    let raw = lib.a("items");
    let items = raw.iter().filter_map(|e| {
        let w = e.o("item")?;
        if !w.s("__typename")?.to_lowercase().contains("playlist") { return None }
        let d = w.o("data").filter(|d| d.s("__typename").as_deref() == Some("Playlist"))?;
        Some(Playlist { id: last_part(&w.s("_uri")?), name: d.s("name").filter(|n| !n.trim().is_empty())?, owner: d.o("ownerV2").o("data").s("name"), image: largest(d.o("images")) })
    }).collect();
    Ok((items, lib.n("totalCount").map_or(raw.len(), |n| n as usize), raw.len()))
}
fn read_track(d: &Value, uri: Option<String>, length: Option<&Value>) -> Option<Track> {
    let album = d.o("albumOfTrack");
    Some(Track {
        title: d.s("name").filter(|n| !n.trim().is_empty())?,
        id: last_part(&uri?),
        artist: d.o("artists").a("items").iter().filter_map(|a| a.o("profile").s("name").filter(|n| !n.trim().is_empty())).collect::<Vec<_>>().join(", "),
        album: album.s("name"),
        ms: length.n("totalMilliseconds").unwrap_or(0.0) as i64,
        image: album.o("coverArt").a("sources").iter().rev().find_map(|s| s.s("url")),
    })
}
fn read_tracks(v: &Value) -> Res<Page<Track>> {
    let c = v.o("data").o("playlistV2").o("content").ok_or("Spotify playlist response was empty")?;
    let raw = c.a("items");
    let items = raw.iter().filter_map(|e| { let d = e.o("itemV2").o("data")?; read_track(d, d.s("uri").or(d.s("_uri")), d.o("duration")) }).collect();
    Ok((items, c.n("totalCount").map_or(raw.len(), |n| n as usize), raw.len()))
}
fn read_liked(v: &Value) -> Res<Page<Track>> {
    let c = v.o("data").o("me").o("library").o("tracks").ok_or("Spotify liked songs response was empty")?;
    let raw = c.a("items");
    let items = raw.iter().filter_map(|e| {
        let w = e.o("track")?;
        let d = w.o("data")?;
        read_track(d, w.s("_uri").or(d.s("uri")), d.o("trackDuration").or(d.o("duration")))
    }).collect();
    Ok((items, c.n("totalCount").map_or(raw.len(), |n| n as usize), raw.len()))
}
fn all<T: Clone>(page: impl Fn(usize) -> Res<Page<T>>, mut so_far: impl FnMut(&[T])) -> Res<Vec<T>> {
    let (mut out, mut offset) = (vec![], 0);
    loop {
        let (items, total, raw) = page(offset)?;
        out.extend(items);
        offset += raw;
        so_far(&out);
        if raw == 0 || offset >= total { return Ok(out) }
    }
}
pub fn playlists() -> Res<Vec<Playlist>> {
    let mine = all(|offset| read_playlists(&ask("libraryV3", LIBRARY, json!({
        "filters": ["Playlists"], "order": null, "textFilter": "", "features": ["LIKED_SONGS", "YOUR_EPISODES_V2", "PRERELEASES", "EVENTS"],
        "limit": 50, "offset": offset, "flatten": true, "expandedFolders": [], "folderUri": null, "includeFoldersWhenFlattening": false,
    }))?), |_| {})?;
    let liked = Playlist { id: LIKED.into(), name: "Liked Songs".into(), owner: None, image: Some(LIKED_COVER.into()) };
    Ok([liked].into_iter().chain(mine).collect())
}
pub fn tracks(id: &str, so_far: impl FnMut(&[Track])) -> Res<Vec<Track>> {
    all(|offset| if id == LIKED { read_liked(&ask("fetchLibraryTracks", TRACKS, json!({ "offset": offset, "limit": 100 }))?) }
        else { read_tracks(&ask("fetchPlaylist", PLAYLIST, playlist_vars(id, offset, 100))?) }, so_far)
}
pub fn cover(id: &str) -> Res<Option<String>> {
    if id == LIKED { return Ok(Some(LIKED_COVER.into())) }
    Ok(largest(ask("fetchPlaylist", PLAYLIST, playlist_vars(id, 0, 1))?.o("data").o("playlistV2").o("images")))
}
fn candidates(q: &str) -> Vec<Song> {
    yt::search(q, Filter::Songs, false).map(|r| r.rows.into_iter().filter_map(|f| if let Found::Track(s) = f { Some(s) } else { None }).collect()).unwrap_or_default()
}
/// The song on YouTube Music a track is.
pub fn find(t: &Track) -> Option<Song> {
    let q = [&t.title, &t.artist].into_iter().filter(|s| !s.trim().is_empty()).cloned().collect::<Vec<_>>().join(" ");
    let all = candidates(&q);
    let want = Target { album: t.album.clone(), ..Target::named(&t.title, &t.artist, (t.ms > 0).then_some(t.ms / 1000)) };
    want.best(&all).or_else(|| all.into_iter().next()).map(|s| Song { thumb: s.thumb.clone().or(t.image.clone()), ..s })
}

// ---- A public playlist ----

pub fn playlist_id(link: &str) -> Option<String> {
    let link = link.trim();
    let id = if let Some(x) = link.strip_prefix(PAGE) { x.split(['?', '/']).next()? } else {
        let (scheme, rest) = link.split_once("://")?;
        if !["http", "https"].contains(&scheme.to_lowercase().as_str()) { return None }
        let host = http::host_of(link);
        if host != "spotify.com" && !host.ends_with(".spotify.com") { return None }
        let mut parts = rest.split(['?', '#']).next()?.split('/').skip(1).filter(|p| !p.is_empty()).skip_while(|p| *p != "playlist");
        parts.nth(1)?
    };
    re!("^[A-Za-z0-9]{22}$").is_match(id).then(|| id.into())
}
#[derive(Clone, Debug, PartialEq)]
pub struct Named { pub title: String, pub artist: String }
/// The name and the songs of a public playlist.
pub fn public(id: &str) -> Res<(String, Vec<Named>)> {
    let r = http::get(format!("https://open.spotify.com/embed/playlist/{id}")).agent(CHROME).send()?;
    let page = r.text();
    if !(200..300).contains(&r.status) || page.trim().is_empty() { return Err(format!("Failed to load Spotify playlist (HTTP {})", r.status)) }
    let (name, mut songs, token) = read_public(&page)?;
    if songs.len() >= 100 { if let Some(t) = token { if let Ok(more) = rest(id, &t, songs.len()) { songs.extend(more) } } }
    Ok((name, songs))
}
fn read_public(page: &str) -> Res<(String, Vec<Named>, Option<String>)> {
    let data = re!(r#"(?s)<script id="__NEXT_DATA__" type="application/json">(.*?)</script>"#).captures(page).ok_or("Could not parse Spotify playlist metadata. Make sure the playlist is public.")?;
    let v: Value = serde_json::from_str(&data[1]).map_err(|e| e.to_string())?;
    let props = v.o("props").o("pageProps");
    let e = props.o("state").o("data").o("entity").or(props.o("entity")).ok_or("Spotify playlist entity missing or private")?;
    let list = if e.get("trackList").is_some_and(Value::is_array) { e.a("trackList") } else { e.a("tracks") };
    let songs: Vec<Named> = list.iter().filter_map(|t| {
        let title = t.s("title").or(t.s("name")).filter(|t| !t.trim().is_empty())?;
        let artist = t.s("subtitle").unwrap_or_else(|| t.a("artists").iter().map(|a| a.s("name").unwrap_or_default()).collect::<Vec<_>>().join(", "));
        Some(Named { title: title.trim().into(), artist: artist.trim().into() })
    }).collect();
    if songs.is_empty() { return Err("No tracks found in public Spotify playlist.".into()) }
    Ok((e.s("name").or(e.s("title")).unwrap_or("Imported Spotify Playlist".into()), songs, props.o("state").o("settings").o("session").s("accessToken")))
}
fn rest(id: &str, token: &str, start: usize) -> Res<Vec<Named>> {
    let (mut out, mut offset) = (vec![], start);
    loop {
        let v = http::get("https://api-partner.spotify.com/pathfinder/v1/query").query("operationName", "fetchPlaylist").query("variables", playlist_vars(id, offset, 100))
            .query("extensions", json!({ "persistedQuery": { "version": 1, "sha256Hash": "19ff1327c29e99c208c86d7a9d8f1929cfdf3d3202a0ff4253c821f1901aa94d" } }))
            .agent(CHROME).header("Authorization", format!("Bearer {token}")).header("App-platform", "WebPlayer").header("Accept", "application/json").read_json()?;
        let c = v.o("data").o("playlistV2").o("content");
        let items = c.a("items");
        out.extend(items.iter().filter_map(|i| {
            let d = i.o("itemV2").o("data")?;
            let title = d.s("name").map(|n| n.trim().to_string()).filter(|n| !n.is_empty())?;
            Some(Named { title, artist: d.o("artists").a("items").iter().filter_map(|a| a.o("profile").s("name")).collect::<Vec<_>>().join(", ") })
        }));
        offset += items.len();
        if items.is_empty() || c.n("totalCount").is_none_or(|t| offset >= t as usize) { return Ok(out) }
    }
}
/// The language songs are wanted in, when that narrows anything down.
fn language(l: Option<&str>) -> Option<&str> { l.map(str::trim).filter(|l| !l.is_empty() && !l.eq_ignore_ascii_case("No Preference") && !l.eq_ignore_ascii_case("Multilingual")) }
const LANGUAGES: [&str; 11] = ["tamil", "telugu", "kannada", "malayalam", "hindi", "english", "punjabi", "marathi", "bengali", "bhojpuri", "gujarati"];
fn in_another(s: &Song, lang: &str) -> bool {
    let said = format!("{} {} {}", s.title, s.artist, s.album.as_deref().unwrap_or("")).to_lowercase();
    LANGUAGES.iter().any(|l| !l.eq_ignore_ascii_case(lang) && (said.contains(&format!("({l})")) || said.contains(&format!("{l} version")) || said.contains(&format!("{l} song"))))
}
fn find_named(n: &Named, lang: Option<&str>) -> Option<Song> {
    let all = candidates(format!("{} {} {}", n.title, n.artist, lang.unwrap_or("")).trim());
    let want = Target::named(&n.title, &n.artist, None);
    let any = || want.best(&all).or_else(|| all.first().cloned());
    let Some(lang) = lang else { return any() };
    let fits: Vec<Song> = all.iter().filter(|s| !in_another(s, lang)).cloned().collect();
    want.best(&fits).or_else(|| fits.into_iter().next()).or_else(any)
}
/// Does `work` with each of `all`, `n` at a time, and gives back what came of it in the order of `all`.
pub fn at_once<T: Sync, R: Send>(all: &[T], n: usize, work: impl Fn(usize, &T) -> R + Sync) -> Vec<R> {
    let line = Mutex::new((0..all.len()).collect::<VecDeque<_>>());
    let done = Mutex::new((0..all.len()).map(|_| None).collect::<Vec<Option<R>>>());
    std::thread::scope(|s| for _ in 0..n.min(all.len()) {
        s.spawn(|| loop {
            let Some(i) = line.held().pop_front() else { return };
            let r = work(i, &all[i]);
            done.held()[i] = Some(r);
        });
    });
    done.into_inner().unwrap().into_iter().flatten().collect()
}
/// The songs that were found, and the ones that weren't. `progress` hears how many are done.
pub fn find_all(named: &[Named], lang: Option<&str>, progress: impl Fn(usize) + Sync) -> (Vec<Song>, Vec<Named>) {
    let lang = language(lang);
    let done = AtomicUsize::new(0);
    let found = at_once(named, 4, |_, n| { let s = find_named(n, lang); progress(done.fetch_add(1, Relaxed) + 1); s });
    let missed = named.iter().zip(&found).filter(|x| x.1.is_none()).map(|x| x.0.clone()).collect();
    (found.into_iter().flatten().collect(), missed)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn links() {
        let id = "37i9dQZF1DXcBWIGoYBM5M";
        for l in [format!("spotify:playlist:{id}"), format!("https://open.spotify.com/playlist/{id}?si=abc"), format!(" https://open.spotify.com/intl-de/playlist/{id} "), format!("http://spotify.com/user/x/playlist/{id}/")] {
            assert_eq!(playlist_id(&l).as_deref(), Some(id), "{l}");
        }
        for l in ["", "https://evilspotify.com/playlist/37i9dQZF1DXcBWIGoYBM5M", "https://open.spotify.com/album/37i9dQZF1DXcBWIGoYBM5M", "https://open.spotify.com/playlist/short", "ftp://spotify.com/playlist/37i9dQZF1DXcBWIGoYBM5M"] {
            assert_eq!(playlist_id(l), None, "{l}");
        }
    }
    #[test]
    fn codes() {
        // The times and codes RFC 6238 gives.
        let secret: Vec<u8> = "12345678901234567890".bytes().enumerate().map(|(i, b)| (b - b'0') ^ (i as u8 % 33 + 9)).collect();
        for (at, is) in [(59, "287082"), (1111111109, "081804"), (2000000000, "279037")] { assert_eq!(code(&secret, at), is) }
    }
    #[test]
    fn pages() {
        let v = json!({ "data": { "me": { "libraryV3": { "totalCount": 3, "items": [
            { "item": { "__typename": "PlaylistResponseWrapper", "_uri": "spotify:playlist:abc", "data": { "__typename": "Playlist", "name": "Road", "ownerV2": { "data": { "name": "Sam" } },
                "images": { "items": [{ "sources": [{ "url": "s", "width": 60 }, { "url": "l", "width": 640 }] }] } } } },
            { "item": { "__typename": "PseudoPlaylistResponseWrapper", "data": { "__typename": "PseudoPlaylist", "name": "Liked" } } },
            { "item": { "__typename": "AlbumResponseWrapper" } } ] } } } });
        assert_eq!(read_playlists(&v).unwrap(), (vec![Playlist { id: "abc".into(), name: "Road".into(), owner: Some("Sam".into()), image: Some("l".into()) }], 3, 3));
        let t = json!({ "data": { "playlistV2": { "content": { "totalCount": 9, "items": [
            { "itemV2": { "data": { "name": "Blue", "uri": "spotify:track:t1", "duration": { "totalMilliseconds": 185_000 }, "artists": { "items": [{ "profile": { "name": "A" } }, { "profile": { "name": "B" } }] },
                "albumOfTrack": { "name": "Sky", "coverArt": { "sources": [{ "url": "1" }, { "url": "2" }] } } } } }, { "itemV2": {} } ] } } } });
        let (items, total, raw) = read_tracks(&t).unwrap();
        assert_eq!((total, raw), (9, 2));
        assert_eq!(items, [Track { id: "t1".into(), title: "Blue".into(), artist: "A, B".into(), album: Some("Sky".into()), ms: 185_000, image: Some("2".into()) }]);
        let s = items[0].pending();
        assert_eq!((s.id.as_str(), s.duration.as_deref(), unresolved(&s)), ("sp:t1", Some("3:05"), true));
        assert!(read_liked(&json!({})).is_err());
    }
    #[test]
    fn public_page() {
        let page = |d: Value| format!("<html><script id=\"__NEXT_DATA__\" type=\"application/json\">{d}</script></html>");
        let e = json!({ "props": { "pageProps": { "state": { "settings": { "session": { "accessToken": "tok" } }, "data": { "entity": { "name": "Mix", "trackList": [{ "title": " One ", "subtitle": "X" }, { "title": "" }, { "name": "Two", "artists": [{ "name": "Y" }, { "name": "Z" }] }] } } } } } });
        let (name, songs, token) = read_public(&page(e)).unwrap();
        assert_eq!((name.as_str(), token.as_deref()), ("Mix", Some("tok")));
        assert_eq!(songs, [Named { title: "One".into(), artist: "X".into() }, Named { title: "Two".into(), artist: "Y, Z".into() }]);
        assert!(read_public("<html>").is_err());
        assert!(read_public(&page(json!({ "props": {} }))).is_err());
    }
    #[test]
    fn other_languages() {
        let s = |t: &str| Song { title: t.into(), ..Song::default() };
        assert!(in_another(&s("Vaathi (Telugu)"), "Tamil") && in_another(&s("Song - Hindi Version"), "Tamil") && !in_another(&s("Vaathi (Tamil)"), "tamil"));
        assert_eq!((language(Some("No Preference")), language(Some(" Tamil ")), language(Some(" "))), (None, Some("Tamil"), None));
    }
    #[test]
    fn keeps_order() {
        assert_eq!(at_once(&[3, 1, 2], 2, |i, v| { std::thread::sleep(std::time::Duration::from_millis(*v)); (i, *v) }), [(0, 3), (1, 1), (2, 2)]);
    }
}
