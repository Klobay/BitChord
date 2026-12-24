//! Telling Last.fm, ListenBrainz and a Resonance server what was heard.
use crate::model::Song;
use crate::text::{encode, hex, now_ms, re};
use crate::yt::json::*;
use crate::{http, Res};
use md5::{Digest, Md5};
use serde_json::{json, Value};

pub fn first_artist(artist: &str) -> String { re!(r"\s*,\s*|\s+&\s+|\s+＆\s+").split(artist).next().unwrap_or(artist).trim().to_string() }
fn by(song: &Song, only_first: bool) -> String { if only_first { first_artist(&song.artist) } else { song.artist.clone() } }

// ---- Last.fm ----

/// What an app is known by there. The build has its own, unless the user gave one.
#[derive(Clone, Default, PartialEq)]
pub struct Key { pub key: String, pub secret: String }
impl Key {
    pub fn built_in() -> Option<Key> {
        let (key, secret) = (option_env!("LASTFM_API_KEY")?.trim(), option_env!("LASTFM_API_SECRET")?.trim());
        (!key.is_empty() && !secret.is_empty()).then(|| Key { key: key.into(), secret: secret.into() })
    }
}
fn signature(form: &[(&str, &str)], secret: &str) -> String {
    let mut all = form.to_vec();
    all.sort();
    hex(&Md5::digest(all.iter().map(|(k, v)| format!("{k}{v}")).collect::<String>() + secret))
}
fn lastfm(k: &Key, method: &str, more: &[(&str, &str)]) -> Res<Value> {
    let mut form = vec![("api_key", k.key.as_str()), ("method", method)];
    form.extend_from_slice(more);
    let sig = signature(&form, &k.secret);
    form.extend([("api_sig", sig.as_str()), ("format", "json")]);
    let r = http::post("https://ws.audioscrobbler.com/2.0/").form(&form).timeout(20).send()?;
    let said = r.json().ok();
    if !(200..300).contains(&r.status) { return Err(Some(&said).and_then(|v| v.as_ref()).and_then(|v| v.s("message")).unwrap_or_else(|| format!("Last.fm returned HTTP {}", r.status))) }
    said.ok_or_else(|| "Last.fm said nothing".into())
}
/// The name of the account and what to sign its listens with.
pub fn lastfm_sign_in(k: &Key, user: &str, password: &str) -> Res<(String, String)> {
    let r = lastfm(k, "auth.getMobileSession", &[("password", password), ("username", user)])?;
    let s = r.o("session").ok_or("Last.fm did not return a session")?;
    Ok((s.s("name").unwrap_or_else(|| user.into()), s.s("key").ok_or("Last.fm did not return a session key")?))
}
pub fn lastfm_now(k: &Key, session: &str, song: &Song, first: bool) -> Res<()> {
    lastfm(k, "track.updateNowPlaying", &[("artist", &by(song, first)), ("sk", session), ("track", &song.title)]).map(|_| ())
}
pub fn lastfm_heard(k: &Key, session: &str, song: &Song, first: bool, at: i64) -> Res<()> {
    lastfm(k, "track.scrobble", &[("artist", &by(song, first)), ("sk", session), ("timestamp", &at.to_string()), ("track", &song.title)]).map(|_| ())
}

// ---- ListenBrainz ----

/// Says that a song plays, or, with when it began, that it was heard.
pub fn listenbrainz(token: &str, song: &Song, first: bool, length: i64, at: Option<i64>) -> Res<()> {
    let r = http::post("https://api.listenbrainz.org/1/submit-listens").header("Authorization", format!("Token {token}")).timeout(20).json(&listen(song, first, length, at)).send()?;
    if (200..300).contains(&r.status) { Ok(()) } else { Err(format!("ListenBrainz returned HTTP {}", r.status)) }
}
fn listen(song: &Song, first: bool, length: i64, at: Option<i64>) -> Value {
    let mut more = json!({"submission_client": "BitChord"});
    if length > 0 { more["duration_ms"] = length.into() }
    let mut meta = json!({"artist_name": by(song, first), "track_name": song.title, "additional_info": more});
    if let Some(a) = &song.album { meta["release_name"] = a.as_str().into() }
    let mut one = json!({"track_metadata": meta});
    if let Some(at) = at { one["listened_at"] = at.into() }
    json!({"listen_type": if at.is_some() { "single" } else { "playing_now" }, "payload": [one]})
}

// ---- Resonance ----

#[derive(Clone, Default, PartialEq)]
pub struct Resonance { pub server: String, pub user: String, pub key: String }
impl Resonance {
    /// The address as it is used: nothing when it can't be one.
    fn base(&self) -> Option<String> {
        let t = self.server.trim().trim_end_matches('/');
        let t = if t.contains("://") { t.to_string() } else { format!("https://{t}") };
        let (scheme, rest) = t.split_once("://")?;
        let scheme = scheme.to_lowercase();
        let ok = ["http", "https"].contains(&scheme.as_str()) && !rest.is_empty() && !rest.contains([' ', '/']);
        ok.then(|| format!("{scheme}://{rest}"))
    }
    pub fn ready(&self) -> bool { self.base().is_some() && !self.user.trim().is_empty() && !self.key.is_empty() }
    fn at(&self, what: &str) -> Res<String> { Ok(format!("{}/api/v1/users/{}/{what}", self.base().ok_or("Not a server's address")?, encode(self.user.trim()))) }
    fn ask(&self, r: http::Req) -> Res<()> {
        let r = r.header("Authorization", format!("Bearer {}", self.key)).timeout(20).send()?;
        if (200..300).contains(&r.status) { Ok(()) } else { Err(format!("Resonance returned HTTP {}", r.status)) }
    }
    pub fn check(&self) -> Res<()> { if !self.ready() { return Err("Not set up".into()) } self.ask(http::get(self.at("profile")?)) }
    pub fn now(&self, song: &Song, first: bool, length: i64) -> Res<()> {
        let mut b = json!({"artist": by(song, first), "track": song.title, "expires_in": if length > 0 { (length / 1000).clamp(1, 86400) } else { 60 }});
        if let Some(a) = song.album.as_ref().filter(|a| !a.trim().is_empty()) { b["album"] = a.as_str().into() }
        self.ask(http::post(self.at("nowplaying")?).json(&b))
    }
    pub fn heard(&self, song: &Song, first: bool, length: i64, at: i64) -> Res<()> {
        let at = chrono::DateTime::from_timestamp(if at < 1_033_430_400 { now_ms() / 1000 } else { at }, 0).unwrap_or_default();
        let mut b = json!({"artist": by(song, first), "track": song.title, "listened_at": at.to_rfc3339_opts(chrono::SecondsFormat::Secs, true)});
        if let Some(a) = song.album.as_ref().filter(|a| !a.trim().is_empty()) { b["album"] = a.as_str().into() }
        if length > 0 { b["duration_ms"] = length.into() }
        self.ask(http::post(self.at("listens")?).json(&b))
    }
}
/// Whether a server may be talked to without encryption: only one of the same network.
pub fn plain_allowed(url: &str) -> bool {
    if !url.trim().to_lowercase().starts_with("http://") { return true }
    let host = http::host_of(url.trim());
    let host = host.trim_end_matches('.');
    if host == "localhost" || host.ends_with(".local") || host.ends_with(".localhost") { return true }
    match host.parse::<std::net::IpAddr>() {
        Ok(std::net::IpAddr::V4(a)) => a.is_loopback() || a.is_private(),
        Ok(std::net::IpAddr::V6(a)) => a.is_loopback() || (a.segments()[0] & 0xfe00) == 0xfc00,
        Err(_) => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn what_is_sent_is_what_they_ask_for() {
        assert_eq!(signature(&[("method", "auth.getSession"), ("api_key", "xxxxxxxx")], "ilovecher"), hex(&Md5::digest("api_keyxxxxxxxxmethodauth.getSessionilovecher")));
        assert_eq!([first_artist("A, B & C"), first_artist("Simon & Garfunkel"), first_artist("AC/DC")], ["A", "Simon", "AC/DC"]);
        let s = Song { title: "T".into(), artist: "A & B".into(), album: Some("L".into()), ..Song::default() };
        assert_eq!(listen(&s, true, 1000, Some(5)).to_string(), r#"{"listen_type":"single","payload":[{"track_metadata":{"artist_name":"A","track_name":"T","additional_info":{"submission_client":"BitChord","duration_ms":1000},"release_name":"L"},"listened_at":5}]}"#);
        assert!(listen(&s, false, 0, None)["payload"][0].get("listened_at").is_none());
    }
    #[test]
    fn a_server_is_known_by_its_address() {
        let r = |s: &str| Resonance { server: s.into(), user: "me too".into(), key: "k".into() };
        assert_eq!(r(" music.example.com/ ").at("listens").unwrap(), "https://music.example.com/api/v1/users/me%20too/listens");
        assert!(!r("ftp://x").ready() && !r("https://x/y").ready() && !r("").ready());
        assert_eq!(["http://192.168.1.4:80", "http://nas.local", "http://example.com", "https://example.com"].map(plain_allowed), [true, true, false, true]);
    }
}
