//! JioSaavn: lossy, up to 320 kbps.
use super::minutes;
use crate::model::Song;
use crate::stream::{Format, Stream};
use crate::text::re;
use crate::yt::json::*;
use crate::{http, Res};
use base64::Engine;
use des::cipher::{BlockDecrypt, KeyInit};
use serde_json::Value;

pub const PREFIX: &str = "jiosaavn:";
const AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/141.0.0.0 Safari/537.36";

fn ask(call: &str, more: &[(&str, &str)]) -> Res<Value> {
    let mut r = http::get("https://www.jiosaavn.com/api.php").agent(AGENT).header("Accept", "application/json").header("Accept-Language", "en-IN,en;q=0.9").header("Cookie", "explicit_content=1");
    for (k, v) in [("__call", call), ("_format", "json"), ("_marker", "0"), ("api_version", "4"), ("ctx", "android")].iter().chain(more) { r = r.query(k, v) }
    r.read_json()
}
fn song(v: &Value) -> Song {
    let more = v.o("more_info");
    let names: Vec<String> = more.o("artistMap").a("primary_artists").iter().filter_map(|a| a.s("name")).collect();
    let art = v.s("image").unwrap_or_default();
    Song {
        id: format!("{PREFIX}{}", v.s("id").unwrap_or_default()), title: v.s("title").unwrap_or_default(),
        artist: if names.is_empty() { "Unknown Artist".into() } else { names.join(", ") }, album: more.s("album").and_then(filled),
        thumb: filled(re!("150x150|50x50").replace_all(&art, "500x500").replacen("http://", "https://", 1)),
        duration: more.s("duration").and_then(|d| minutes(d.parse().ok()?)), quality: Some("HIGH".into()),
        explicit: matches!(v.s("explicit_content").as_deref(), Some("1" | "true")), ..Song::default()
    }
}
pub fn search(q: &str, most: usize) -> Res<Vec<Song>> {
    let r = ask("search.getResults", &[("q", q.trim()), ("p", "1"), ("n", &most.to_string())])?;
    let mut v: Vec<Song> = r.a("results").iter().map(song).collect();
    v.sort_by_key(|s| !s.explicit);
    v.truncate(most);
    Ok(v)
}
pub fn stream(id: &str) -> Res<Option<Stream>> {
    let Some(id) = id.strip_prefix(PREFIX).filter(|i| !i.is_empty()) else { return Ok(None) };
    let r = ask("song.getDetails", &[("pids", id)])?;
    let Some(s) = r.a("songs").first().or_else(|| r.as_object()?.values().find(|v| v.is_object())) else { return Ok(None) };
    let more = s.o("more_info");
    let Some(url) = more.s("encrypted_media_url").and_then(|e| address(&e)) else { return Ok(None) };
    let (url, kbps) = best(&url, more.s("320kbps").is_some_and(|h| h.eq_ignore_ascii_case("true")));
    Ok(Some(Stream { url, format: Format { codec: Some("mp4".into()), kbps, ..Format::default() }, ..Stream::default() }))
}
/// The address as it is meant, out of the way it is written there.
fn address(e: &str) -> Option<String> {
    let mut b = base64::engine::general_purpose::STANDARD.decode(e.trim()).ok().filter(|b| !b.is_empty() && b.len() % 8 == 0)?;
    let des = des::Des::new_from_slice(b"38346591").ok()?;
    for c in b.chunks_exact_mut(8) { des.decrypt_block(c.into()) }
    let pad = *b.last()? as usize;
    if !(1..=8).contains(&pad) { return None }
    b.truncate(b.len() - pad);
    String::from_utf8(b).ok().map(|s| s.trim().to_string()).filter(|s| s.starts_with("http"))
}
/// The same song at the highest rate there is.
fn best(url: &str, has_320: bool) -> (String, Option<u32>) {
    let re = re!(r"_(48|96|160|320)\.(mp4|aac|mp3)$");
    let Some(c) = re.captures(url) else { return (url.into(), has_320.then_some(320)) };
    if has_320 { (re.replace(url, "_320.$2").into_owned(), Some(320)) } else { (url.into(), c[1].parse().ok()) }
}
#[cfg(test)]
mod tests {
    use super::*;
    use des::cipher::BlockEncrypt;
    #[test]
    fn addresses() {
        let u = "https://aac.saavncdn.com/001/abc_96.mp4";
        let mut b = u.as_bytes().to_vec();
        let pad = 8 - b.len() % 8;
        b.extend(vec![pad as u8; pad]);
        let des = des::Des::new_from_slice(b"38346591").unwrap();
        for c in b.chunks_exact_mut(8) { des.encrypt_block(c.into()) }
        let e = base64::engine::general_purpose::STANDARD.encode(b);
        assert_eq!(address(&e).as_deref(), Some(u));
        assert!(address("").is_none() && address("AAAA").is_none() && address("AAAAAAAAAAA=").is_none());
        assert_eq!(best(u, true), ("https://aac.saavncdn.com/001/abc_320.mp4".into(), Some(320)));
        assert_eq!(best(u, false), (u.into(), Some(96)));
        assert_eq!(best("https://x/y.mp4", true), ("https://x/y.mp4".into(), Some(320)));
    }
    #[test]
    fn songs() {
        let s = song(&serde_json::json!({"id": "Ab1", "title": "T", "image": "http://c.x/a-150x150.jpg", "explicit_content": "1", "more_info": {"album": "A", "duration": "125", "artistMap": {"primary_artists": [{"name": "X"}, {"name": "Y"}]}}}));
        assert_eq!((s.id.as_str(), s.artist.as_str(), s.thumb.as_deref(), s.duration.as_deref(), s.explicit), ("jiosaavn:Ab1", "X, Y", Some("https://c.x/a-500x500.jpg"), Some("2:05"), true));
    }
}
