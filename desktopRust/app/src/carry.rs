//! The first time it runs, takes over what the earlier app kept: settings, sign-ins, the queue, playlists,
//! downloads and what was listened to. Nothing of the earlier app's is changed.
use crate::cfg;
use crate::downloads::Record;
use crate::lists::LocalList;
use crate::state::PastSearch;
use base64::Engine;
use bcore::log;
use bcore::model::*;
use bcore::stats::{self, Month};
use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;

const NODE: &str = "com.music.bitchord.desktop";
type Kept = HashMap<String, String>;

/// Long values were cut into numbered pieces.
fn whole(parts: Vec<(String, String)>) -> Kept {
    let mut out = Kept::new();
    let mut cut: HashMap<String, BTreeMap<u32, String>> = HashMap::new();
    for (k, v) in parts {
        match k.rsplit_once('.').and_then(|(n, i)| Some((n.to_string(), i.parse().ok()?))) {
            Some((name, i)) => { cut.entry(name).or_default().insert(i, v); }
            None => { out.insert(k, v); }
        }
    }
    for (k, p) in cut { if p.contains_key(&0) { out.insert(k, (0..).map_while(|i| p.get(&i)).map(String::as_str).collect()); } }
    out
}
fn field(s: &str) -> String {
    base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(s.trim_end_matches('=')).ok().and_then(|b| String::from_utf8(b).ok()).unwrap_or_default()
}
fn fields(line: &str) -> Vec<String> { line.split('|').map(field).collect() }
fn some(f: &[String], i: usize) -> Option<String> { f.get(i).filter(|v| !v.trim().is_empty()).cloned() }
fn song(line: &str) -> Option<Song> {
    let f = fields(line);
    if f.len() < 10 || f[0].trim().is_empty() { return None }
    let is = |i: usize| some(&f, i).map(|v| v == "true");
    let is_video = is(10).unwrap_or(false);
    Some(Song {
        id: f[0].clone(), title: f[1].clone(), artist: f[2].clone(), thumb: some(&f, 3), duration: some(&f, 4), artist_id: some(&f, 5), album_id: some(&f, 6), album: some(&f, 7),
        local_uri: some(&f, 8), local_path: some(&f, 9), is_video, video_origin: is(11).unwrap_or(is_video), set_id: some(&f, 12), tier: if is(13) == Some(true) { Tier::Autoplay } else { Tier::Context },
        added: some(&f, 14).and_then(|v| v.parse().ok()), modified: some(&f, 15).and_then(|v| v.parse().ok()), quality: some(&f, 16), explicit: is(17).unwrap_or(false), ..Song::default()
    })
}
fn songs(all: &str) -> Vec<Song> { all.split('\n').filter_map(song).collect() }
fn lines(all: &str) -> Vec<String> { all.split('\n').filter(|l| !l.trim().is_empty()).map(String::from).collect() }
fn list(line: &str) -> Option<LocalList> {
    let mut p = line.split('#');
    let (id, title) = (field(p.next()?), field(p.next()?));
    let songs = p.next()?.split(';').filter_map(song).collect();
    if id.trim().is_empty() || title.trim().is_empty() { None } else { Some(LocalList { id, title, songs }) }
}
#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct Saved { id: String, title: String, #[serde(default)] subtitle: String, thumbnail_url: Option<String>, #[serde(default)] playlist: bool, #[serde(default)] video_ids: Vec<String> }
#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct Searched { id: String, title: String, #[serde(default)] subtitle: String, artwork_url: Option<String>, entity_type: String }

/// What goes in files of its own, and the settings that are left.
struct Taken { files: Vec<(&'static str, Vec<u8>)>, settings: Kept }
fn sort(mut old: Kept, open: impl Fn(&[u8]) -> Option<Vec<u8>>) -> Taken {
    let mut files = vec![];
    let mut file = |name, bytes: serde_json::Result<Vec<u8>>| if let Ok(b) = bytes { files.push((name, b)) };
    let mut take = |k: &str| old.remove(k).filter(|v| !v.trim().is_empty());
    let liked = (take("liked_ids").map_or(vec![], |v| lines(&v)), take("disliked_ids").map_or(vec![], |v| lines(&v)));
    if !liked.0.is_empty() || !liked.1.is_empty() { file("likes.json", serde_json::to_vec(&liked)) }
    for (k, name) in [("history", "recent.json"), ("queue", "queue.json"), ("downloads", "downloads.json")] {
        if let Some(v) = take(k) { file(name, serde_json::to_vec(&songs(&v))) }
    }
    if let Some(v) = take("playlists") { file("playlists.json", serde_json::to_vec(&v.split('\n').filter_map(list).collect::<Vec<_>>())) }
    if let Some(v) = take("download_collections").and_then(|v| serde_json::from_str::<Vec<Saved>>(&v).ok()) {
        file("collections.json", serde_json::to_vec(&v.into_iter().map(|s| Record { id: s.id, title: s.title, subtitle: s.subtitle, thumb: s.thumbnail_url, playlist: s.playlist, ids: s.video_ids }).collect::<Vec<_>>()));
    }
    if let Some(v) = take("search_entities").and_then(|v| serde_json::from_str::<Vec<Searched>>(&v).ok()) {
        let kind = |t: &str| match t { "ALBUM" => Kind::Album, "ARTIST" => Kind::Artist, "PLAYLIST" => Kind::Playlist, _ => Kind::Other };
        file("searches.json", serde_json::to_vec(&v.into_iter().map(|s| PastSearch { track: s.entity_type == "TRACK", kind: kind(&s.entity_type), id: s.id, title: s.title, subtitle: s.subtitle, thumb: s.artwork_url }).collect::<Vec<_>>()));
    }
    // Settings that were kept otherwise.
    let mut more = vec![];
    if let Some(v) = take("original_versions") { more.push(("original_versions", serde_json::to_string(&lines(&v)).unwrap())) }
    if let Some(v) = take("spotify_spdc_token") { more.push(("spotify_sp_dc", v)) }
    let sealed = take("source_configs_dpapi_v1").and_then(|v| String::from_utf8(open(&base64::engine::general_purpose::STANDARD.decode(v).ok()?)?).ok());
    let module = take("module_index_url").filter(|_| take("source_module_enabled").is_none_or(|e| e == "true"));
    let plain = take("source_configs").or_else(|| Some(serde_json::json!([{ "id": "custom-module", "kind": "CUSTOM_MODULE", "baseUrl": module?.trim() }]).to_string()));
    if let Some(v) = sealed.or(plain) { more.push(("source_configs", v)) }
    // High once was the most there was.
    let rungs = take("audio_quality_rungs").is_some_and(|v| v == "true");
    if let Some(v) = take("audio_quality") { more.push(("audio_quality", if v == "HIGH" && !rungs { "LOSSLESS".into() } else { v })) }
    // Sound outputs have other names here, and a party that was on is over.
    for k in ["audio_output_device", "listening_migrated", "listen_together_code", "listen_together_token", "listen_together_active_server"] { take(k); }
    old.extend(more.into_iter().map(|(k, v)| (k.to_string(), v)));
    Taken { files, settings: old }
}

/// What was listened to, as the first versions kept it: a line for each song, hour and day of a month.
fn months(all: &str, today: &str) -> Vec<Month> {
    let mut out: BTreeMap<String, Month> = BTreeMap::new();
    for l in all.lines() {
        let f = fields(l);
        let Some(month) = some(&f, 0) else { continue };
        let m = out.entry(month.clone()).or_insert_with(|| Month { month, hours: vec![0; 24], ..Month::default() });
        let n = |i: usize| some(&f, i).and_then(|v| v.parse::<i64>().ok()).unwrap_or(0).max(0);
        match f.get(1).map(String::as_str) {
            Some("t") => if let Some(id) = some(&f, 2) {
                let get = |i| some(&f, i).unwrap_or_default();
                m.tracks.push(stats::Track { id, title: get(3), artist: get(4), art: some(&f, 5), album: some(&f, 6), album_id: some(&f, 7), ms: n(9), plays: n(10) as i32, ..Default::default() });
            },
            Some("h") => if let Some(h) = m.hours.get_mut(some(&f, 2).and_then(|v| v.parse().ok()).unwrap_or(24usize)) { *h = n(3) },
            Some("d") => if let Some(d) = some(&f, 2).and_then(|d| d.rsplit('-').next()?.parse().ok()) { m.days.insert(d, n(3)); },
            _ => {}
        }
    }
    // The very first had no months. What it counted comes before the others.
    let first = out.keys().find(|m| *m != "0000-00").cloned().unwrap_or_else(|| today.into());
    out.into_values().map(|mut m| {
        if m.month == "0000-00" { m.month = before(&first) }
        m.artists = named(&m.tracks, |t| Some(stats::first_artist(&t.artist).unwrap_or(&t.artist).to_string()), |_| None, |_| None);
        m.albums = named(&m.tracks, |t| t.album.clone(), |t| Some(t.artist.clone()), |t| t.album_id.clone());
        m
    }).collect()
}
fn before(month: &str) -> String {
    let (y, m) = month.split_once('-').and_then(|(y, m)| Some((y.parse::<i32>().ok()?, m.parse::<i32>().ok()?))).unwrap_or((2025, 1));
    if m > 1 { format!("{y:04}-{:02}", m - 1) } else { format!("{:04}-12", y - 1) }
}
fn named(tracks: &[stats::Track], name: impl Fn(&stats::Track) -> Option<String>, sub: impl Fn(&stats::Track) -> Option<String>, id: impl Fn(&stats::Track) -> Option<String>) -> Vec<stats::Name> {
    let mut all: Vec<(String, Vec<&stats::Track>)> = vec![];
    for t in tracks {
        let Some(n) = name(t).filter(|n| !n.trim().is_empty()) else { continue };
        match all.iter_mut().find(|a| a.0 == n) { Some(a) => a.1.push(t), None => all.push((n, vec![t])) }
    }
    all.into_iter().map(|(name, t)| {
        let lead = t.iter().max_by_key(|t| t.ms).unwrap();
        stats::Name { sub: sub(lead), art: lead.art.clone(), id: id(lead), ms: t.iter().map(|t| t.ms).sum(), plays: t.iter().map(|t| t.plays).sum(), name, ..Default::default() }
    }).collect()
}

/// Where the earlier app kept its files.
fn old_dir() -> Option<PathBuf> {
    if !cfg!(windows) { return std::env::var_os("BITCHORD_OLD").map(|d| PathBuf::from(d).join("files")) }
    let base = std::env::var_os("XDG_DATA_HOME").filter(|d| !d.is_empty()).map(PathBuf::from).or_else(|| Some(PathBuf::from(std::env::var_os("USERPROFILE")?).join(".local").join("share")))?;
    Some(base.join("bitchord"))
}
/// To be called before anything else is read.
pub fn over() {
    if cfg::dir().join("settings.json").exists() { return }
    let old = whole(host::old::kept(NODE));
    let listened = old.get("listening_migrated").is_some_and(|v| v == "true");
    let dir = cfg::dir();
    let _ = std::fs::create_dir_all(dir.join("listening"));
    if let Some(from) = old_dir() {
        for f in std::fs::read_dir(from.join("listening")).into_iter().flatten().flatten() {
            if f.path().extension().is_some_and(|e| e == "json") { let _ = std::fs::copy(f.path(), dir.join("listening").join(f.file_name())); }
        }
        let _ = std::fs::copy(from.join("artist_facts.json"), dir.join("artist_facts.json"));
    }
    if !listened {
        let first = whole(host::old::kept(&format!("{NODE}.stats")));
        let all = match first.get("buckets").filter(|b| !b.trim().is_empty()) {
            Some(b) => b.clone(),
            // Its lines were the songs alone: the same but for the month and the kind before them.
            None => first.get("entries").map(|e| lines(e).iter().map(|l| format!("MDAwMC0wMA|dA|{l}\n")).collect()).unwrap_or_default(),
        };
        for m in months(&all, &chrono::Local::now().format("%Y-%m").to_string()) {
            let file = dir.join("listening").join(format!("{}.json", m.month));
            if !file.exists() { let _ = serde_json::to_vec(&m).map(|b| std::fs::write(file, b)); }
        }
    }
    if old.is_empty() { return }
    let t = sort(old, host::secret::open);
    log!("taking over {} settings and {} lists of the earlier app", t.settings.len(), t.files.len());
    for (name, bytes) in t.files { cfg::save(name, bytes) }
    cfg::take(t.settings);
    cfg::flush();
}

#[cfg(test)]
mod tests {
    use super::*;
    fn b(s: &str) -> String { base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(s) }
    fn row(f: &[&str]) -> String { f.iter().map(|f| b(f)).collect::<Vec<_>>().join("|") }
    #[test]
    fn everything_finds_its_place() {
        let one = row(&["abc", "Tidal|é", "Mira", "http://a", "3:29", "", "MP1", "Low", "", "", "false", "true", "", "true", "12", "", "FLAC", "true"]);
        let cut = one.split_at(10);
        let old = whole(vec![
            ("queue.0".into(), format!("{}\n{}", one, cut.0)), ("queue.1".into(), format!("{}\nbroken", cut.1)), ("theme_mode.0".into(), "DARK".into()), ("volume".into(), "0.5".into()),
            ("liked_ids.0".into(), "a\nb".into()), ("disliked_ids.0".into(), "".into()), ("playlists.0".into(), format!("{}#{}#{one};{one}\nbad", b("id1"), b("Road trip"))),
            ("spotify_spdc_token.0".into(), "dc".into()), ("audio_quality".into(), "HIGH".into()), ("source_configs_dpapi_v1.0".into(), base64::engine::general_purpose::STANDARD.encode("[1]")), ("source_configs.0".into(), "[2]".into()),
            ("search_entities.0".into(), r#"[{"id":"x","title":"T","subtitle":"S","artworkUrl":null,"entityType":"TRACK","timestamp":1}]"#.into()),
        ]);
        let t = sort(old, |b| Some(b.to_vec()));
        let file = |n: &str| t.files.iter().find(|f| f.0 == n).map(|f| f.1.clone()).unwrap();
        let q: Vec<Song> = serde_json::from_slice(&file("queue.json")).unwrap();
        assert_eq!(q.len(), 2);
        assert_eq!((q[1].title.as_str(), q[1].tier, q[1].album_id.as_deref(), q[1].artist_id.as_deref(), q[1].added, q[1].explicit, q[1].video_origin), ("Tidal|é", Tier::Autoplay, Some("MP1"), None, Some(12), true, true));
        let l: Vec<LocalList> = serde_json::from_slice(&file("playlists.json")).unwrap();
        assert_eq!((l.len(), l[0].title.as_str(), l[0].songs.len()), (1, "Road trip", 2));
        assert_eq!(serde_json::from_slice::<(Vec<String>, Vec<String>)>(&file("likes.json")).unwrap().0, ["a", "b"]);
        assert!(serde_json::from_slice::<Vec<PastSearch>>(&file("searches.json")).unwrap()[0].track);
        let s = |k: &str| t.settings.get(k).map(String::as_str);
        assert_eq!([s("theme_mode"), s("volume"), s("spotify_sp_dc"), s("audio_quality"), s("source_configs"), s("queue")], [Some("DARK"), Some("0.5"), Some("dc"), Some("LOSSLESS"), Some("[1]"), None]);
    }
    #[test]
    fn the_first_counts_are_read() {
        let t = |m: &str, id: &str, ms: &str| row(&[m, "t", id, "Song", "Mira, Sol", "", "Low", "", "3:00", ms, "2"]);
        let all = [t("2026-01", "a", "100"), t("2026-01", "b", "50"), row(&["2026-01", "h", "5", "77"]), row(&["2026-01", "d", "2026-01-09", "33"]), t("0000-00", "c", "9")].join("\n");
        let m = months(&all, "2026-03");
        assert_eq!(m.iter().map(|m| m.month.as_str()).collect::<Vec<_>>(), ["2025-12", "2026-01"]);
        assert_eq!((m[1].tracks.len(), m[1].hours[5], m[1].days[&9]), (2, 77, 33));
        assert_eq!((m[1].albums[0].ms, m[1].albums[0].plays, m[1].albums[0].name.as_str(), m[1].artists.len()), (150, 4, "Low", 1));
    }
}
