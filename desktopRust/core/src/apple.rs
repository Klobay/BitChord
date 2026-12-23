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
