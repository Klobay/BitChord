//! Talking to YouTube Music: who we say we are, and as whom.
use super::json::*;
use crate::http::{self, CHROME};
use crate::locale;
use crate::text::{hex, now_ms, random_name, re};
use crate::{log, Res};
use base64::Engine;
use serde_json::{json, Map, Value};
use sha1::{Digest, Sha1};
use std::sync::{Mutex, RwLock};

const API: &str = "https://music.youtube.com/youtubei/v1";
pub const MUSIC: &str = "https://music.youtube.com";
pub const YOUTUBE: &str = "https://www.youtube.com";
const REMIX: &str = "1.20250101.01.00";
const WEB: &str = "2.20260708.00.00";
pub const NOT_SIGNED_IN: &str = "Sign in to YouTube Music to do that";

/// What YouTube Music's own page says about who is signed in.
#[derive(Clone, Default, Debug, PartialEq)]
pub struct Scope {
    pub sync_id: Option<String>,
    pub page_id: Option<String>,
    pub auth_user: String,
    pub version: Option<String>,
}
#[derive(Clone, Default, Debug, PartialEq)]
pub struct Acting {
    pub page_id: Option<String>,
    pub sync_id: Option<String>,
    pub auth_user: Option<String>,
}
#[derive(Default)]
struct State {
    cookie: Option<String>,
    visitor: Option<String>,
    visitor_bound: bool,
    scope: Option<Scope>,
    acting: Option<Acting>,
    /// YouTube says the session is over.
    out: bool,
}
static STATE: RwLock<State> = RwLock::new(State { cookie: None, visitor: None, visitor_bound: false, scope: None, acting: None, out: false });
static SCOPING: Mutex<()> = Mutex::new(());

pub fn cookie() -> Option<String> { STATE.read().unwrap().cookie.clone() }
pub fn signed_in() -> bool { STATE.read().unwrap().cookie.is_some() }
pub fn set_cookie(c: Option<String>) {
    crate::stream::forget();
    let mut s = STATE.write().unwrap();
    if s.cookie != c { *s = State { cookie: c, ..State::default() } }
}
/// The account and channel requests are made as; changes when either does.
pub fn identity() -> Option<String> {
    let s = STATE.read().unwrap();
    let c = s.cookie.clone()?;
    Some(match &s.acting { Some(a) => format!("{c}|{:?}|{:?}", a.page_id, a.sync_id), None => c })
}
pub fn act_as(a: Option<Acting>) {
    crate::stream::forget();
    STATE.write().unwrap().acting = a.filter(|a| a.page_id.is_some() || a.sync_id.is_some());
}
/// Whether YouTube said that the session kept is over: not known when it could not be asked.
pub fn session_over() -> bool { STATE.read().unwrap().out }
pub fn scope() -> Option<Scope> { STATE.read().unwrap().scope.clone() }
/// Takes on what the sign-in page showed.
pub fn adopt(scope: Scope, visitor: Option<String>, signed_in: bool) {
    let mut s = STATE.write().unwrap();
    s.out = !signed_in;
    let version = scope.version.clone().or_else(|| s.scope.as_ref().and_then(|o| o.version.clone()));
    if !signed_in {
        s.scope = version.map(|v| Scope { version: Some(v), auth_user: "0".into(), ..Scope::default() });
        return;
    }
    let f = |x: Option<String>| x.and_then(filled);
    s.scope = Some(Scope { sync_id: f(scope.sync_id), page_id: f(scope.page_id), auth_user: f(Some(scope.auth_user)).unwrap_or_else(|| "0".into()), version });
    if let Some(v) = f(visitor) { s.visitor = Some(v); s.visitor_bound = true }
}
pub fn visitor() -> Option<String> { STATE.read().unwrap().visitor.clone() }
pub fn ensure_visitor(refresh: bool) -> Option<String> {
    if !refresh { if let Some(v) = visitor() { return Some(v) } }
    let got = (|| {
        let t = http::get(format!("{YOUTUBE}/sw.js_data")).agent(CHROME).text().ok()?;
        let body = t.split_once('\n').map_or(t.get(5..).unwrap_or(""), |x| x.1);
        fn find(v: &Value) -> Option<String> {
            match v {
                Value::Array(a) => a.iter().find_map(find),
                Value::String(s) => re!(r"^Cg[A-Za-z0-9_%-]{40,}$").is_match(s).then(|| s.clone()),
                _ => None,
            }
        }
        find(&serde_json::from_str(body).ok()?)
    })();
    let mut s = STATE.write().unwrap();
    if let Some(v) = got { if refresh || !s.visitor_bound { s.visitor = Some(v); s.visitor_bound = false } }
    s.visitor.clone()
}

fn sapisid(cookie: &str) -> Option<String> {
    ["SAPISID", "__Secure-3PAPISID", "__Secure-1PAPISID"].iter().find_map(|n| {
        cookie.split(';').filter_map(|c| c.split_once('=')).rfind(|(k, v)| k.trim() == *n && !v.trim().is_empty()).map(|x| x.1.trim().to_string())
    })
}
fn sapisid_hash(id: &str, origin: &str) -> String {
    let ts = now_ms() / 1000;
    format!("SAPISIDHASH {ts}_{}", hex(&Sha1::digest(format!("{ts} {id} {origin}"))))
}
/// The headers that say who is asking.
fn who(mut r: http::Req, origin: &str) -> http::Req {
    let s = STATE.read().unwrap();
    let Some(c) = &s.cookie else { return r };
    let acting = s.acting.as_ref();
    let user = acting.and_then(|a| a.auth_user.clone()).or_else(|| s.scope.as_ref().map(|x| x.auth_user.clone())).unwrap_or_else(|| "0".into());
    let page = match acting { Some(a) => a.page_id.clone(), None => s.scope.as_ref().and_then(|x| x.page_id.clone()) };
    r = r.header("Cookie", c).header("X-Goog-AuthUser", user);
    if origin == MUSIC { r = r.header_if("X-Goog-PageId", page) }
    r.header_if("Authorization", sapisid(c).map(|id| sapisid_hash(&id, origin)))
}
pub fn auth_headers(r: http::Req) -> http::Req { who(r, MUSIC) }
pub fn sync_id_now() -> Option<String> {
    let s = STATE.read().unwrap();
    match &s.acting { Some(a) => a.sync_id.clone(), None => s.scope.as_ref().and_then(|x| x.sync_id.clone()) }
}
/// What music.youtube.com says when it is opened with a cookie.
#[derive(Clone, Default, Debug)]
pub struct Opened {
    pub signed_in: bool,
    pub scope: Scope,
    pub visitor: Option<String>,
}
pub fn open_with(cookie: &str) -> Res<Opened> {
    let html = http::get(format!("{MUSIC}/")).agent(CHROME).header("Accept-Language", locale::accept(&locale::tag())).header("Cookie", cookie)
        .header_if("Authorization", sapisid(cookie).map(|id| sapisid_hash(&id, MUSIC))).text()?;
    Ok(opened(&html))
}
fn opened(html: &str) -> Opened {
    let one = |r: &regex::Regex| r.captures(html).map(|c| c[1].to_string()).and_then(filled);
    let page_id = one(re!(r#""DELEGATED_SESSION_ID"\s*:\s*"([^"]+)""#));
    let channel = super::sync_id(one(re!(r#""DATASYNC_ID"\s*:\s*"([^"]+)""#)));
    Opened {
        signed_in: one(re!(r#""LOGGED_IN"\s*:\s*(true|false)"#)).as_deref() == Some("true"),
        scope: Scope {
            sync_id: page_id.clone().or(channel), page_id, version: one(re!(r#""INNERTUBE_CLIENT_VERSION"\s*:\s*"([^"]+)""#)),
            auth_user: one(re!(r#""SESSION_INDEX"\s*:\s*"?(\d+)"#)).unwrap_or_else(|| "0".into()),
        },
        visitor: one(re!(r#""VISITOR_DATA"\s*:\s*"([^"]+)""#)),
    }
}
/// Whether a cookie can sign requests at all.
pub fn can_sign(cookie: &str) -> bool { sapisid(cookie).is_some() }
pub fn ensure_scope() {
    let ready = || { let s = STATE.read().unwrap(); s.cookie.is_none() || s.scope.is_some() };
    if ready() { return }
    let _one = SCOPING.lock().unwrap();
    if ready() { return }
    let Some(session) = cookie() else { return };
    match open_with(&session) {
        Err(e) => log!("could not read the session: {e}"),
        Ok(o) => {
            if cookie().as_ref() != Some(&session) { return }
            if !o.signed_in { log!("music.youtube.com says signed out") }
            adopt(o.scope, o.visitor, o.signed_in);
        }
    }
}
pub fn refresh_scope() {
    if !signed_in() { return }
    STATE.write().unwrap().scope = None;
    ensure_scope();
}
fn version() -> String {
    STATE.read().unwrap().scope.as_ref().and_then(|s| s.version.clone()).unwrap_or_else(|| REMIX.into())
}

/// Tries again after a broken connection, but not after running out of time or an answer that says no.
fn retried<T>(tries: u32, f: impl Fn() -> Res<T>) -> Res<T> {
    let mut wait = 500;
    for left in (0..tries).rev() {
        match f() {
            Err(e) if left > 0 && !e.starts_with("HTTP") && !e.contains("timeout") && !e.contains("proxy is not") => {
                log!("retrying: {e}");
                std::thread::sleep(std::time::Duration::from_millis(wait));
                wait *= 2;
            }
            r => return r,
        }
    }
    unreachable!()
}

pub struct Ask<'a> {
    pub path: &'a str,
    pub query: &'a [(&'a str, &'a str)],
    /// The country; `None` for the usual one.
    pub region: Option<Option<&'a str>>,
    pub language: Option<&'a str>,
    /// Asked as nobody, whoever is signed in.
    pub nobody: bool,
    pub mobile: bool,
    /// Only so many of each list in the answer.
    pub first: Option<usize>,
}
impl<'a> Ask<'a> {
    pub fn new(path: &'a str) -> Self { Ask { path, query: &[], region: None, language: None, nobody: false, mobile: false, first: None } }
    pub fn send(self, extra: Value) -> Res<Value> {
        let tag = locale::tag();
        let hl = self.language.map_or_else(|| locale::yt_hl(&tag), Into::into);
        if !self.nobody { ensure_scope() }
        let (id, name, ver) = if self.mobile { ("21", "ANDROID_MUSIC", "7.21.50".to_string()) } else { ("67", "WEB_REMIX", version()) };
        let r = retried(3, || {
            let vis = visitor();
            let mut client = json!({"clientName": name, "clientVersion": ver, "hl": hl});
            if let Some(gl) = self.region.unwrap_or_else(|| Some(locale::yt_gl(&tag))) { client["gl"] = gl.into() }
            if let Some(v) = &vis { client["visitorData"] = v.as_str().into() }
            let mut user = json!({"lockedSafetyMode": false});
            if !self.nobody { if let Some(s) = sync_id_now() { user["onBehalfOfUser"] = s.into() } }
            let mut body: Map<String, Value> = Map::new();
            body.insert("context".into(), json!({"client": client, "user": user, "request": {"useSsl": true}}));
            if let Value::Object(m) = &extra { body.extend(m.clone()) }
            let mut r = http::post(format!("{API}/{}?prettyPrint=false", self.path)).query("hl", &hl);
            for (k, v) in self.query { r = r.query(k, v) }
            r = r.header("Accept-Language", self.language.map_or_else(|| locale::accept(&tag), Into::into))
                .header("X-Origin", MUSIC).header("Origin", MUSIC).header("Referer", format!("{MUSIC}/"))
                .header("X-YouTube-Client-Name", id).header("X-YouTube-Client-Version", &ver).header_if("X-Goog-Visitor-Id", vis);
            if !self.nobody { r = who(r, MUSIC) }
            let r = r.json(&Value::Object(body)).send()?.ok()?;
            match self.first { Some(n) => r.json_first(n), None => r.json() }
        })?;
        if !self.nobody {
            if let Some(v) = r.o("responseContext").s("visitorData") {
                let mut s = STATE.write().unwrap();
                if s.visitor.is_none() { s.visitor = Some(v) }
            }
        }
        Ok(r)
    }
}
fn merge(mut v: Value, key: &str, x: Option<&str>) -> Value {
    if let Some(x) = x { v[key] = x.into() }
    v
}
pub fn browse(id: &str, params: Option<&str>) -> Res<Value> {
    Ask::new("browse").send(merge(json!({"browseId": id}), "params", params))
}
/// A page cut down to the first few things in each of its lists.
pub fn browse_first(id: &str, params: Option<&str>, n: usize) -> Res<Value> {
    Ask { first: Some(n), ..Ask::new("browse") }.send(merge(json!({"browseId": id}), "params", params))
}
pub fn browse_in(id: &str, language: &str) -> Res<Value> {
    Ask { language: Some(language), ..Ask::new("browse") }.send(json!({"browseId": id}))
}
pub fn browse_mobile(id: &str, params: Option<&str>) -> Res<Value> {
    Ask { nobody: true, mobile: true, ..Ask::new("browse") }.send(merge(json!({"browseId": id}), "params", params))
}
pub fn browse_more(token: &str) -> Res<Value> {
    Ask { query: &[("ctoken", token), ("continuation", token), ("type", "next")], ..Ask::new("browse") }.send(json!({"continuation": token}))
}
pub fn next(id: &str) -> Res<Value> {
    Ask::new("next").send(json!({"videoId": id, "playlistId": format!("RDAMVM{id}"), "isAudioOnly": true}))
}
pub fn next_playlist(list: &str, video: Option<&str>, params: Option<&str>) -> Res<Value> {
    Ask::new("next").send(merge(merge(json!({"playlistId": list, "isAudioOnly": true}), "videoId", video), "params", params))
}
/// The plain YouTube page of a video, for its description and counts.
pub fn web_next(id: &str) -> Res<Value> {
    let tag = locale::tag();
    retried(2, || http::post(format!("{YOUTUBE}/youtubei/v1/next?prettyPrint=false")).agent(CHROME)
        .header("Origin", YOUTUBE).header("Referer", format!("{YOUTUBE}/")).header("X-YouTube-Client-Name", 1).header("X-YouTube-Client-Version", WEB)
        .header("Accept-Language", locale::accept(&tag))
        .json(&json!({"context": {"client": {"clientName": "WEB", "clientVersion": WEB, "hl": locale::yt_hl(&tag), "gl": locale::yt_gl(&tag)}}, "videoId": id})).read_json())
}
pub fn transcript(id: &str) -> Res<Value> {
    let mut b = vec![10, id.len() as u8];
    b.extend(id.bytes());
    Ask::new("get_transcript").send(json!({"params": base64::engine::general_purpose::STANDARD.encode(b)}))
}
pub fn search(q: &str, params: Option<&str>, nobody: bool) -> Res<Value> {
    Ask { nobody, region: Some(locale::yt_search_gl(&locale::tag())), ..Ask::new("search") }.send(merge(json!({"query": q}), "params", params))
}
pub fn search_more(token: &str) -> Res<Value> {
    Ask { region: Some(locale::yt_search_gl(&locale::tag())), query: &[("ctoken", token), ("continuation", token), ("type", "next")], ..Ask::new("search") }
        .send(json!({"continuation": token}))
}
pub fn suggestions(q: &str) -> Res<Value> {
    Ask { region: Some(locale::yt_search_gl(&locale::tag())), ..Ask::new("music/get_search_suggestions") }.send(json!({"input": q}))
}
pub fn account_menu() -> Res<Value> { Ask::new("account/account_menu").send(json!({})) }
pub fn accounts_list() -> Res<Value> { Ask::new("account/accounts_list").send(json!({})) }
pub fn account_switcher() -> Res<Value> {
    need_session()?;
    ensure_scope();
    let t = retried(3, || who(http::get(format!("{YOUTUBE}/getAccountSwitcherEndpoint")).agent(CHROME).header("Accept-Language", locale::accept(&locale::tag()))
        .header("X-Origin", YOUTUBE).header("Referer", format!("{YOUTUBE}/")), YOUTUBE).text())?;
    serde_json::from_str(t.split_once(")]}'").map_or(&*t, |x| x.1).trim()).map_err(|e| e.to_string())
}
fn need_session() -> Res<()> {
    if signed_in() { Ok(()) } else { Err(NOT_SIGNED_IN.into()) }
}

// ── Changing things ──

fn change(path: &str, body: Value) -> Res<Value> {
    need_session()?;
    let r = Ask::new(path).send(body)?;
    match r.get("error") {
        Some(e) => Err(format!("YouTube Music refused the change: {}", e.s("message").unwrap_or_else(|| e.to_string()))),
        None => Ok(r),
    }
}
pub fn rate(id: &str, like: crate::model::Like) -> Res<()> {
    use crate::model::Like::*;
    let path = match like { Like => "like/like", Dislike => "like/dislike", None => "like/removelike" };
    change(path, json!({"target": {"videoId": id}})).map(drop)
}
pub fn rate_playlist(id: &str, saved: bool) -> Res<()> {
    change(if saved { "like/like" } else { "like/removelike" }, json!({"target": {"playlistId": id}})).map(drop)
}
pub fn subscribe(channel: &str, on: bool) -> Res<()> {
    change(if on { "subscription/subscribe" } else { "subscription/unsubscribe" }, json!({"channelIds": [channel]})).map(drop)
}
pub fn feedback(token: &str) -> Res<()> {
    change("feedback", json!({"feedbackTokens": [token]})).map(drop)
}
pub fn create_playlist(title: &str, privacy: crate::model::Privacy, about: &str, ids: &[String]) -> Res<String> {
    let mut b = json!({"title": title, "description": about, "privacyStatus": privacy.api()});
    if !ids.is_empty() { b["videoIds"] = json!(ids) }
    let r = change("playlist/create", b)?;
    find_str(Some(&r), "playlistId").ok_or_else(|| "playlist created but no id came back".into())
}
fn bare(id: &str) -> &str { id.strip_prefix("VL").unwrap_or(id) }
pub fn delete_playlist(id: &str) -> Res<()> {
    change("playlist/delete", json!({"playlistId": bare(id)})).map(drop)
}
fn edit(id: &str, actions: Vec<Value>) -> Res<Value> {
    let r = change("browse/edit_playlist", json!({"playlistId": bare(id), "actions": actions}))?;
    match r.s("status") { Some(s) if s != "STATUS_SUCCEEDED" => Err(format!("YouTube Music refused the edit ({s})")), _ => Ok(r) }
}
/// Adds songs, and says the name each got in the playlist.
pub fn add_to_playlist(id: &str, videos: &[String]) -> Res<Vec<(String, String)>> {
    let r = edit(id, videos.iter().map(|v| json!({"action": "ACTION_ADD_VIDEO", "addedVideoId": v})).collect())?;
    Ok(r.a("playlistEditResults").iter().filter_map(|x| { let d = x.o("playlistEditVideoAddedResultData"); Some((d.s("videoId")?, d.s("setVideoId")?)) }).collect())
}
pub fn remove_from_playlist(id: &str, entries: &[(String, String)]) -> Res<()> {
    edit(id, entries.iter().map(|(set, v)| json!({"action": "ACTION_REMOVE_VIDEO", "setVideoId": set, "removedVideoId": v})).collect()).map(drop)
}
pub fn move_in_playlist(id: &str, moves: &[(String, Option<String>)]) -> Res<()> {
    if moves.is_empty() { return Ok(()) }
    edit(id, moves.iter().map(|(set, before)| merge(json!({"action": "ACTION_MOVE_VIDEO_BEFORE", "setVideoId": set}), "movedSetVideoIdSuccessor", before.as_deref())).collect()).map(drop)
}
pub fn rename_playlist(id: &str, title: &str) -> Res<()> {
    edit(id, vec![json!({"action": "ACTION_SET_PLAYLIST_NAME", "playlistName": title})]).map(drop)
}

// ── Telling YouTube Music what was played ──

#[derive(Clone, Debug)]
pub struct Tracking {
    pub playback: String,
    pub watchtime: Option<String>,
    pub atr: Option<String>,
    pub atr_after: u64,
}
/// What the web player is told about a song.
pub fn player(id: &str, sts: Option<i64>) -> Res<Value> {
    let mut ctx = json!({"html5Preference": "HTML5_PREF_WANTS", "referer": format!("{MUSIC}/watch?v={id}")});
    if let Some(s) = sts { ctx["signatureTimestamp"] = s.into() }
    Ask::new("player").send(json!({"videoId": id, "contentCheckOk": true, "racyCheckOk": true, "playbackContext": {"contentPlaybackContext": ctx}}))
}
pub fn tracking(id: &str, sts: Option<i64>) -> Res<Option<Tracking>> {
    if !signed_in() { return Ok(None) }
    let r = player(id, sts)?;
    let t = r.o("playbackTracking");
    if t.o("videostatsPlaybackUrl").s("baseUrl").is_none() {
        let p = r.o("playabilityStatus");
        log!("nothing to tell {id} with: {} {} (timestamp {sts:?})", p.s("status").unwrap_or_default(), p.s("reason").unwrap_or_default());
    }
    let url = |k: &str| t.o(k).s("baseUrl");
    Ok(url("videostatsPlaybackUrl").map(|playback| Tracking {
        playback, watchtime: url("videostatsWatchtimeUrl"), atr: url("atrUrl"), atr_after: t.o("atrUrl").n("elapsedMediaTimeSeconds").map_or(5, |n| n as u64),
    }))
}
pub fn new_cpn() -> String {
    random_name(16, "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789-_")
}
fn ping(url: &str, cpn: &str, full: bool, extra: &[(&str, String)]) -> Res<u16> {
    ensure_scope();
    let tag = locale::tag();
    let mut r = http::get(url);
    if full {
        r = r.query("ver", 2).query("c", "WEB_REMIX").query("cver", version()).query("cpn", cpn).query("cplayer", "UNIPLAYER").query("cbr", "Chrome")
            .query("cbrver", "141.0.0.0").query("cos", "Windows").query("cosver", "10.0").query("hl", locale::yt_hl(&tag).replace('-', "_")).query("cr", locale::yt_gl(&tag));
    } else {
        r = r.query("cpn", cpn);
    }
    for (k, v) in extra { r = r.query(k, v) }
    r = r.header("X-Origin", MUSIC).header("Origin", MUSIC).header("Referer", format!("{MUSIC}/")).agent(CHROME).header_if("X-Goog-Visitor-Id", visitor());
    Ok(who(r, MUSIC).send()?.ok()?.status)
}
pub fn ping_playback(url: &str, cpn: &str) -> Res<u16> { ping(url, cpn, true, &[]) }
pub fn ping_atr(url: &str, cpn: &str) -> Res<u16> { ping(url, cpn, false, &[]) }
pub fn ping_watchtime(url: &str, cpn: &str, secs: u64, last: bool) -> Res<u16> {
    let mut x = vec![("st", "0".to_string()), ("et", secs.to_string()), ("cmt", secs.to_string()), ("state", if last { "paused" } else { "playing" }.into())];
    if last { x.push(("final", "1".into())) }
    ping(url, cpn, true, &x)
}
