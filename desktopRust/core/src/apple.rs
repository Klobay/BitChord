//! Artist photos from Apple Music's pages, checked against titles so a namesake's face isn't shown.
use crate::http::{self, CHROME};
use crate::model::*;
use crate::text::re;
use crate::yt::json::J;
use crate::Res;
use std::collections::{HashMap, HashSet};
use std::io::Read;
use std::sync::Mutex;
use unicode_normalization::UnicodeNormalization;

pub fn match_key(name: &str) -> String {
    name.to_lowercase().replace('$', "s").nfd().filter(|c| c.is_alphanumeric()).collect()
}
fn title_key(t: &str) -> Option<String> {
    let t = t.split(" (").next().unwrap().split(" [").next().unwrap();
    let t = t.strip_suffix(" - Single").unwrap_or(t);
    let k = match_key(t.strip_suffix(" - EP").unwrap_or(t));
    (k.chars().count() >= 4).then_some(k)
}
pub fn title_keys<'a>(t: impl IntoIterator<Item = &'a String>) -> HashSet<String> {
    t.into_iter().filter_map(|t| title_key(t)).collect()
}
pub fn shares_titles(id: i64, keys: &HashSet<String>) -> bool {
    if keys.is_empty() { return false }
    let Ok(r) = http::get(format!("https://itunes.apple.com/lookup?id={id}&entity=song&limit=200")).agent(CHROME).timeout(8).read_json() else { return false };
    r.a("results").iter().any(|r| ["trackName", "collectionName"].iter().any(|f| r.s(f).and_then(|t| title_key(&t)).is_some_and(|k| keys.contains(&k))))
}
pub fn titles_of(p: &ArtistPage) -> Vec<String> {
    p.songs.iter().map(|s| s.title.clone())
        .chain(p.sections.iter().flat_map(|s| &s.items).filter(|i| i.browse.as_deref().is_some_and(|b| b.starts_with("MPRE"))).map(|i| i.title.clone())).collect()
}

static KNOWN: Mutex<Option<HashMap<String, String>>> = Mutex::new(None);
fn is_photo(url: &str) -> bool {
    url.split_once("mzstatic.com/image/thumb/").is_some_and(|x| x.1.starts_with("Features") || x.1.starts_with("AMCArtistImages"))
}
pub fn seed(photos: &HashMap<String, String>) {
    let mut k = KNOWN.lock().unwrap();
    let k = k.get_or_insert_default();
    for (key, url) in photos { if key.starts_with("v2|") && (url.is_empty() || is_photo(url)) { k.entry(key.clone()).or_insert_with(|| url.clone()); } }
}
pub fn snapshot() -> HashMap<String, String> { KNOWN.lock().unwrap().clone().unwrap_or_default() }
/// A photo of the artist. `titles` is asked for only when the answer isn't known.
pub fn photo(name: &str, titles: impl FnOnce() -> Vec<String>) -> Option<String> {
    let key = match_key(name);
    if key.is_empty() { return None }
    let store = format!("v2|{key}");
    if let Some(u) = KNOWN.lock().unwrap().as_ref().and_then(|k| k.get(&store).cloned()) { return Some(u).filter(|u| !u.is_empty()) }
    let titles = title_keys(&titles());
    if titles.is_empty() { return None }
    let found = look_up(name, &key, &titles).ok()?.unwrap_or_default();
    KNOWN.lock().unwrap().get_or_insert_default().insert(store, found.clone());
    Some(found).filter(|u| !u.is_empty())
}
fn look_up(name: &str, key: &str, titles: &HashSet<String>) -> Res<Option<String>> {
    let r = http::get("https://itunes.apple.com/search").query("term", name).query("entity", "musicArtist").query("limit", 5).agent(CHROME).timeout(8).send()?;
    if r.status != 200 { return Ok(None) }
    let r = r.json()?;
    let pages = r.a("results").iter().filter(|a| match_key(&a.s("artistName").unwrap_or_default()) == key).filter_map(|a| {
        let link = a.s("artistLinkUrl").filter(|l| l.starts_with("https://music.apple.com/"))?;
        shares_titles(a.n("artistId")? as i64, titles).then(|| link.split('?').next().unwrap().to_string())
    });
    for page in pages.take(2) { if let Some(i) = og_image(&page)? { return Ok(Some(i)) } }
    Ok(None)
}
fn og_image(page: &str) -> Res<Option<String>> {
    let mut o = http::get(page).agent(CHROME).timeout(8).open()?;
    if o.status != 200 { return Ok(None) }
    let mut head = Vec::new();
    let mut buf = [0; 8192];
    while head.len() < 64 * 1024 {
        let n = o.body.read(&mut buf).map_err(|e| e.to_string())?;
        if n == 0 { break }
        head.extend_from_slice(&buf[..n]);
        let t = String::from_utf8_lossy(&head);
        if let Some(c) = re!(r#"property="og:image"\s+content="([^"]+)""#).captures(&t) { return Ok(Some(c[1].to_string()).filter(|u| is_photo(u))) }
        if t.contains("</head>") { break }
    }
    Ok(None)
}

/// How Apple Music dresses an artist's page.
#[derive(Clone, PartialEq, Debug)]
pub struct ArtistArt {
    pub hero: String,
    pub logo: Option<String>,
    pub logo_aspect: f32,
    pub video: Option<String>,
    /// Background and accent behind the moving picture, and behind the still one.
    pub colors: (u32, u32),
    pub still_colors: Option<(u32, u32)>,
    pub key_color: Option<u32>,
}
/// The dress of the artist whose songs `titles` are; an error when it couldn't be asked for.
pub fn artist_art(name: &str, titles: &[String]) -> Res<Option<ArtistArt>> {
    let key = match_key(name);
    let keys = title_keys(titles);
    if key.is_empty() || keys.is_empty() { return Err("nothing to look by".into()) }
    let r = http::get("https://itunes.apple.com/search").query("term", name).query("entity", "musicArtist").query("limit", 5).agent(CHROME).timeout(12).read_json()?;
    let page = r.a("results").iter().filter(|a| match_key(&a.s("artistName").unwrap_or_default()) == key).find_map(|a| {
        let id = a.n("artistId")? as i64;
        shares_titles(id, &keys).then(|| a.s("artistLinkUrl").map(|l| l.split('?').next().unwrap().to_string()).filter(|l| !l.trim().is_empty()).unwrap_or(format!("https://music.apple.com/us/artist/{id}")))
    });
    let Some(page) = page else { return Ok(None) };
    Ok(dress(&http::get(page).agent(CHROME).timeout(12).text()?))
}
fn dress(html: &str) -> Option<ArtistArt> {
    let rest = &html[html.find("id=\"serialized-server-data\"")?..];
    let rest = &rest[rest.find('>')? + 1..];
    let data: serde_json::Value = serde_json::from_str(&rest[..rest.find("</script>")?]).ok()?;
    fn header(v: &serde_json::Value) -> Option<&serde_json::Value> {
        match v {
            serde_json::Value::Object(o) => if o.contains_key("artistLogo") { Some(v) } else { o.values().find_map(header) },
            serde_json::Value::Array(a) => a.iter().find_map(header),
            _ => None,
        }
    }
    let head = header(&data)?;
    let part = |name: &str| head.get(name).and_then(|x| x.get("dictionary"));
    let size = |v: &serde_json::Value| Some((v.get("width")?.as_f64()? as i64, v.get("height")?.as_f64()? as i64)).filter(|s| s.0 > 0 && s.1 > 0);
    let url = |v: &serde_json::Value, w: i64, kind: &str| {
        let (iw, ih) = size(v)?;
        let u = v.get("url")?.as_str().filter(|u| u.contains("{w}"))?;
        Some(u.replace("{w}", &w.to_string()).replace("{h}", &(w * ih / iw).to_string()).replace("{c}", "bb").replace("{f}", kind))
    };
    let color = |v: &serde_json::Value, name: &str| v.get(name)?.as_str().filter(|c| c.len() == 6).and_then(|c| u32::from_str_radix(c, 16).ok()).map(|c| 0xff00_0000 | c);
    let hero = part("artwork").or(part("colorBackdropArtwork"))?;
    let logo = part("artistLogo").and_then(|l| Some((url(l, 1000, "png")?, size(l)?)));
    let clip = part("videoArtwork").and_then(|v| v.get("motionArtistSquare1x1"));
    let video = clip.and_then(|c| c.get("video")).and_then(|v| v.as_str()).filter(|v| v.starts_with("http")).map(String::from);
    let from = clip.and_then(|c| c.get("previewFrame")).filter(|_| video.is_some()).unwrap_or(hero);
    let back = color(from, "bgColor").or_else(|| color(hero, "bgColor"))?;
    Some(ArtistArt {
        hero: url(hero, 1200, "jpg")?,
        logo_aspect: logo.as_ref().map_or(1.0, |l| l.1 .0 as f32 / l.1 .1 as f32),
        logo: logo.map(|l| l.0), video,
        colors: (back, color(from, "textColor1").unwrap_or(back)),
        still_colors: color(hero, "bgColor").map(|b| (b, color(hero, "textColor1").unwrap_or(b))),
        key_color: head.get("keyColor").and_then(|c| c.as_str()).filter(|c| c.len() == 6).and_then(|c| u32::from_str_radix(c, 16).ok()).map(|c| 0xff00_0000 | c),
    })
}
/// Songs a playlist of these could take: what the stations of a few of them have in common with none of it.
pub mod suggest {
    use crate::model::Song;
    use std::collections::HashSet;
    fn name_of(s: &Song) -> String {
        let t = s.title.to_lowercase();
        let t = t.split(" (").next().unwrap().split(" [").next().unwrap().trim().to_string();
        let a = s.artist.to_lowercase();
        let cut = [",", " & ", " x ", " feat", " ft."].iter().filter_map(|m| a.find(m)).min().unwrap_or(a.len());
        format!("{t}|{}", a[..cut].trim())
    }
    pub fn pick(playlist: &[Song], radio: impl Fn(&str) -> Option<Vec<Song>> + Sync) -> Vec<Song> {
        let mut seen = HashSet::new();
        let mut playable: Vec<&Song> = playlist.iter().filter(|s| s.local_uri.is_none() && !s.is_podcast && s.id.len() == 11 && seen.insert(&s.id)).collect();
        let Some(newest) = playable.pop() else { return vec![] };
        crate::text::shuffle(&mut playable);
        let seeds: Vec<String> = std::iter::once(newest).chain(playable.into_iter().take(2)).map(|s| s.id.clone()).collect();
        merge(&crate::yt::together(seeds, |id| radio(&id).unwrap_or_default()), playlist)
    }
    pub fn merge(stations: &[Vec<Song>], playlist: &[Song]) -> Vec<Song> {
        let mut ids: HashSet<&str> = playlist.iter().map(|s| s.id.as_str()).collect();
        let mut names: HashSet<String> = playlist.iter().map(name_of).collect();
        let mut out = vec![];
        for i in 0..stations.iter().map(Vec::len).max().unwrap_or(0) {
            for s in stations.iter().filter_map(|s| s.get(i)) {
                if s.is_video || s.is_podcast || !ids.insert(&s.id) || !names.insert(name_of(s)) { continue }
                out.push(s.clone());
                if out.len() == 10 { return out }
            }
        }
        out
    }
}
