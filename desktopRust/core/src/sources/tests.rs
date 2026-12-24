use super::*;
use serde_json::json;
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::sync::Mutex;

type Answer = Box<dyn Fn(&str, &HashMap<String, String>) -> (u16, String) + Send + Sync>;
/// A web server that answers with what it is told to, and keeps what it was asked.
fn server(answer: Answer) -> (String, Arc<Mutex<Vec<String>>>) {
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let at = format!("http://{}", l.local_addr().unwrap());
    let (asked, answer) = (Arc::new(Mutex::new(vec![])), Arc::new(answer));
    let a = asked.clone();
    std::thread::spawn(move || for c in l.incoming().flatten() {
        let (a, answer) = (a.clone(), answer.clone());
        std::thread::spawn(move || {
            let mut r = BufReader::new(c.try_clone().unwrap());
            let mut first = String::new();
            r.read_line(&mut first).unwrap();
            let mut long = 0;
            loop { let mut h = String::new(); r.read_line(&mut h).unwrap(); if let Some(n) = h.to_lowercase().strip_prefix("content-length:") { long = n.trim().parse().unwrap() } if h.trim().is_empty() { break } }
            let mut body = vec![0; long];
            r.read_exact(&mut body).unwrap();
            let path = first.split(' ').nth(1).unwrap().to_string();
            a.lock().unwrap().push(format!("{path}{}", String::from_utf8_lossy(&body)));
            let (code, text) = answer(path.split('?').next().unwrap(), &crate::text::query(&path).into_iter().collect());
            let mut c = c;
            let _ = write!(c, "HTTP/1.1 {code} X\r\nContent-Length: {}\r\nX-Say: hi\r\nConnection: close\r\n\r\n{text}", text.len());
        });
    });
    (at, asked)
}
fn addon_at(id: &str, url: &str) -> Config { Config { base_url: url.into(), ..Config::new(id, Kind::Addon) } }
fn wanted() -> Song { Song { id: "abcdefghijk".into(), title: "Blue Room (Official Video)".into(), artist: "The Testers".into(), duration: Some("3:20".into()), ..Song::default() } }

#[test]
fn addons_are_asked_in_their_own_words() {
    let (at, asked) = server(Box::new(|path, _| match path {
        "/a/manifest.json" => (200, json!({"id": "x", "name": "Mine", "version": 2, "resources": ["search", "stream"], "allowDownloads": "no",
            "settings": [{"key": "quality", "default": "mid", "options": [{"value": "mid"}, {"value": "FLAC max"}, {"value": "low"}]}, {"key": "region", "default": 3}, {"key": "atmos", "options": [{"value": "auto"}, {"value": "Off"}]}]}).to_string()),
        "/a/search" => (200, json!({"tracks": [
            {"id": "live", "title": "Blue Room (Live)", "artist": "The Testers", "duration": 200, "audioQuality": "FLAC"},
            {"id": "mp3", "title": "Blue Room", "artist": "The Testers", "duration": 200, "audioQuality": "320 kbps"},
            {"id": 7, "title": "Blue Room", "artist": "Testers & Friends", "duration": 201.6, "audioQuality": "Hi-Res 24-bit", "format": "FLAC", "streamURL": "https://x.y/7.flac", "artworkURL": "", "albumArtworkURL": "https://x.y/c.jpg"}]}).to_string()),
        "/a/stream/mp3" => (200, json!({"url": "https://x.y/f.mp3?a=b.c", "quality": "320kbps"}).to_string()),
        "/a/stream/7" => (404, String::new()),
        _ => (404, String::new()),
    }));
    let c = addon_at("one", &format!("{at}/a/manifest.json"));
    assert_eq!(addon::health(&c).unwrap(), "Mine v2");
    let all = c.matches(&wanted());
    assert_eq!(all.iter().map(|s| (s.quality.as_deref(), s.hi_res)).collect::<Vec<_>>(), [(Some("HIGH"), false), (Some("LOSSLESS"), true)]);
    assert_eq!((all[1].thumb.as_deref(), all[1].duration.as_deref()), (Some("https://x.y/c.jpg"), Some("3:21")));
    // The lossless one goes first, and as its stream isn't known, what the search said is used.
    let s = c.best(&wanted(), Ceiling::Lossless).unwrap();
    assert_eq!((s.url.as_str(), s.source.as_deref(), s.format.codec.as_deref(), s.seconds), ("https://x.y/7.flac", Some("one"), Some("flac"), Some(201.0)));
    let s = c.stream(&all[0], Ceiling::High, true).unwrap().unwrap();
    assert_eq!((s.format.codec.as_deref(), s.format.kbps, s.pieces), (Some("mp3"), Some(320), None));
    let asked = asked.lock().unwrap();
    assert_eq!(asked.iter().filter(|a| a.contains("manifest")).count(), 1, "{asked:?}");
    assert!(asked.iter().any(|a| a == "/a/search?quality=FLAC%20max&region=3&q=blue%20room%20the%20testers"), "{asked:?}");
    assert!(asked.iter().any(|a| a == "/a/stream/mp3?quality=mid&region=3&atmos=Off"), "{asked:?}");
}
#[test]
fn what_an_address_is() {
    use addon::Is;
    let (at, _) = server(Box::new(|p, _| match p {
        "/only/search" => (200, r#"{"tracks":[]}"#.into()),
        "/mods.json" => (200, json!({"category:music": [{"id": "a", "download": "a.js"}, {"id": "a", "download": "b.js"}], "category:testing": [{"id": "t", "download": "t.js"}]}).to_string()),
        "/list/manifest.json" => (200, "[]".into()),
        "/video/manifest.json" => (200, r#"{"id":"v","name":"V","resources":["catalog","meta"]}"#.into()),
        "/busy/manifest.json" => (503, String::new()),
        _ => (404, String::new()),
    }));
    assert_eq!(addon::identify(&format!("{at}/only/")).unwrap(), Is::Addon { name: "127.0.0.1".into(), base: format!("{at}/only"), downloads: true });
    assert_eq!(addon::identify(&format!("{at}/mods.json")).unwrap(), Is::Modules { count: 1, url: format!("{at}/mods.json") });
    assert!(matches!(addon::identify(&format!("{at}/list")).unwrap(), Is::Unknown(w) if w.starts_with("That JSON is a list")));
    assert!(matches!(addon::identify(&format!("{at}/video")).unwrap(), Is::Unknown(w) if w == "This addon declares catalog, meta — BitChord needs search"));
    assert_eq!(addon::identify(&format!("{at}/none")).unwrap_err(), "Not found");
    assert!(matches!(addon::identify("ftp://x/y").unwrap(), Is::Unknown(_)) && matches!(addon::identify("hello").unwrap(), Is::Unknown(_)));
    assert!(matches!(addon::detect(r#"{"songs":[1]}"#, ""), Is::Unknown(w) if w.contains("\"songs\"")));
    assert!(matches!(addon::detect(r#"{"a":1,"b":2}"#, ""), Is::Unknown(w) if w.ends_with("it holds a, b")));
}
#[test]
fn modules_run() {
    let (at, asked) = server(Box::new(|p, q| match p {
        "/i/index.json" => (200, json!({"category:music": [{"id": "bad", "name": "Bad", "download": "bad.js"}, {"id": "m", "name": "M", "download": "js/m.js"}]}).to_string()),
        "/i/bad.js" => (200, "nonsense(".into()),
        "/i/js/m.js" => (200, r#"
            export const about = 1;
            export async function searchTracks(q, most, how) {
                var r = await fetch('find?q=' + encodeURIComponent(q), {method: 'POST', body: {n: most}});
                var j = await r.json();
                return {tracks: [{id: 'a::1', title: j.title, artist: 'The Testers', duration: 200, availableQualities: ['LOW', '24-bit'], albumId: r.headers.get('X-Say')}]};
            }
            async function getTrackStreamUrl(id, q, how) { if (id !== 'a::1') throw new Error('unknown'); return {streamUrl: atob('aHR0cHM6Ly94LnkvYS5tcGQ='), headers: {A: how.settings.fallbackMode.value}, track: {audioQuality: q, sampleRate: 96, bitDepth: 24}}; }
            export { getTrackStreamUrl };"#.into()),
        "/i/js/find" => (200, json!({"title": q["q"].split(' ').take(2).collect::<Vec<_>>().join(" ")}).to_string()),
        _ => (404, String::new()),
    }));
    let c = Config { base_url: format!("{at}/i/index.json"), ..Config::new("mods", Kind::Module) };
    assert_eq!(modules::health(&c).unwrap(), "2 modules available");
    let all = c.matches(&wanted());
    assert_eq!((all.len(), all[0].id.as_str(), all[0].quality.as_deref(), all[0].album_id.as_deref()), (1, "module:mods::m::a::1", Some("LOSSLESS"), Some("hi")));
    assert!(c.owns(&all[0].id) && !Config::new("other", Kind::Module).owns(&all[0].id));
    let s = c.best(&wanted(), Ceiling::Lossless).unwrap();
    assert_eq!((s.url.as_str(), s.pieces, s.format.rate, s.format.bits, s.headers.as_slice()), ("https://x.y/a.mpd", Some(crate::pieces::Kind::Dash), Some(96000), Some(24), &[("A".to_string(), "strict".to_string())][..]));
    assert!(asked.lock().unwrap().iter().any(|a| a == "/i/js/find?q=blue%20room%20the%20testers{\"n\":25}"));
}
#[test]
fn lists_are_kept_in_order() {
    let kept = r#"[{"id":"youtube","kind":"YOUTUBE","enabled":false},{"id":"b","kind":"ADDON","baseUrl":"https://B.example/x/","enabled":true},{"id":"old","kind":"MODULE"},{"id":"a","kind":"CUSTOM_MODULE","baseUrl":"https://a.example"}]"#;
    let all = read(Some(kept), false);
    assert_eq!(all.iter().map(|c| (c.id.as_str(), c.enabled)).collect::<Vec<_>>(), [("b", true), ("a", true), ("jiosaavn", false), ("youtube", true)]);
    assert_eq!(read(Some(&serde_json::to_string(&all).unwrap()), true), all);
    assert_eq!(duplicate(&all, "HTTPS://b.example:443/x", "").map(|c| c.id.as_str()), Some("b"));
    assert!(duplicate(&all, "https://b.example/x", "b").is_none() && duplicate(&all, "https://b.example/X", "").is_none());
    assert_eq!((all[0].name(), all[2].name()), ("b.example".into(), "JioSaavn".into()));
    let s = Setup { sources: all, ..Setup::default() };
    assert_eq!(askable(Ceiling::Lossless, &["a".into()], &s).iter().map(|c| c.id.as_str()).collect::<Vec<_>>(), ["b", "youtube"]);
    assert_eq!(askable(Ceiling::Medium, &[], &s).len(), 1);
}
#[test]
fn better_copies() {
    let f = |codec: &str, kbps| Format { codec: Some(codec.into()), kbps, ..Format::default() };
    assert!(worth_it(&f("flac", None), &f("opus", Some(160))) && worth_it(&f("mp4", Some(320)), &f("opus", Some(160))));
    assert!(!worth_it(&f("mp4", Some(320)), &f("aac", Some(256))) && !worth_it(&f("mp3", None), &f("aac", Some(128))));
    assert!(address("https://a.b/c") && !address("https://https://a.b/c") && !address("https://a.b/https://a.b/c") && !address("file:///x"));
}
