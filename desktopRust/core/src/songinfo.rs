//! What is known about a song beyond its title: when it came out, how often it was played, who made it.
use crate::model::Song;
use crate::yt::{self, client, json::*, parse};
use crate::{http, locale, stream, Res};
use regex::Regex;
use serde_json::Value;
use std::collections::HashSet;
use std::sync::LazyLock;

#[derive(Clone, PartialEq, Debug, Default)]
pub struct Credit { pub role: String, pub names: Vec<String> }
#[derive(Clone, PartialEq, Debug, Default)]
pub struct SongInfo {
    pub album: Option<String>,
    pub year: Option<String>,
    pub date: Option<String>,
    pub views: Option<String>,
    pub likes: Option<String>,
    pub comments: Option<String>,
    pub credits: Vec<Credit>,
    /// Something could not be looked up.
    pub failed: bool,
}
macro_rules! re { ($name:ident $e:literal) => { static $name: LazyLock<Regex> = LazyLock::new(|| Regex::new($e).unwrap()); } }
re!(SPLIT r"\r?\n+|\s*[•·]\s*|\s*,\s+");
re!(DATE r"(?i)^Released on:\s*(\d{4}-\d{2}-\d{2})$");
re!(YEAR r"^(?:19|20)[0-9]{2}$");

/// 1234 as 1.2K.
pub fn compact(raw: &str) -> String {
    let Ok(n) = raw.parse::<u64>() else { return raw.into() };
    let (unit, mark) = match n { 1_000_000_000.. => (1_000_000_000, "B"), 1_000_000.. => (1_000_000, "M"), 1_000.. => (1_000, "K"), _ => return n.to_string() };
    let (whole, tenth) = (n / unit, n % unit * 10 / unit);
    if whole >= 10 || tenth == 0 { return format!("{whole}{mark}") }
    let comma = ["de", "es", "fr", "id", "it", "pl", "pt", "ru", "sv", "tr", "vi"].contains(&locale::tag().split('-').next().unwrap());
    format!("{whole}{}{tenth}{mark}", if comma { ',' } else { '.' })
}

pub fn look_up(song: &Song) -> SongInfo {
    if song.is_local() || !stream::is_video_id(&song.id) { return SongInfo { album: song.album.clone(), ..SongInfo::default() } }
    let id = song.id.as_str();
    std::thread::scope(|s| {
        let watched = s.spawn(|| watched(id));
        let credits = s.spawn(|| credits(id));
        let mut album = song.album.clone();
        let mut year = None;
        let mut release = || -> Res<()> {
            let found = if song.album_id.is_none() { Some(yt::track_links(id)?) } else { None };
            let linked = found.as_ref().unwrap_or(song);
            album = album.take().or(linked.album.clone());
            let Some(a) = &linked.album_id else { return Ok(()) };
            let head = parse::browse_header(&client::browse(a, None)?);
            album = album.take().or(head.as_ref().map(|h| h.title.clone()));
            year = head.and_then(|h| h.subtitle.split('•').map(str::trim).find(|p| YEAR.is_match(p)).map(String::from));
            Ok(())
        };
        let release = release();
        let w = watched.join().unwrap_or_else(|_| Err("It could not be read".into())).ok();
        let own = credits.join().unwrap_or_default();
        let w = w.unwrap_or(SongInfo { failed: true, ..SongInfo::default() });
        SongInfo { album, year, failed: w.failed || release.is_err(), credits: if own.is_empty() { w.credits.clone() } else { own }, ..w }
    })
}
fn watched(id: &str) -> Res<SongInfo> {
    let page = http::get("https://www.youtube.com/watch").timeout(15)
        .agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36")
        .header("Cookie", "SOCS=CAI").query("v", id).query("hl", locale::yt_hl(&locale::tag())).text()?;
    read_page(&page, id).ok_or_else(|| "The page says nothing of this song".into())
}
/// The object a script gives a name to.
fn assigned(page: &str, name: &str) -> Option<Value> {
    page.match_indices(name).find_map(|(i, _)| {
        let rest = page[i + name.len()..].trim_start().strip_prefix('=')?.trim_start();
        if !rest.starts_with('{') { return None }
        serde_json::Deserializer::from_str(rest).into_iter::<Value>().next()?.ok()
    })
}
fn counted(s: Option<String>) -> Option<String> { s.filter(|s| s.contains(|c: char| c.is_ascii_digit())) }
fn words(v: Option<&Value>) -> Option<String> { let v = v?; v.s("simpleText").or_else(|| filled(v.runs())).and_then(filled) }
fn read_page(page: &str, id: &str) -> Option<SongInfo> {
    let player = assigned(page, "ytInitialPlayerResponse")?;
    let about = player.o("videoDetails");
    if about.s("videoId").as_deref() != Some(id) { return None }
    let data = assigned(page, "ytInitialData");
    let d = data.as_ref();
    let get = |v: &Value, k: &str| counted(words(v.get(k)));
    let main = every(d, "videoPrimaryInfoRenderer").into_iter().next();
    let likes = every(main, "likeButtonViewModel").into_iter().next().and_then(|v| every(Some(v), "buttonViewModel").into_iter().next()).and_then(|b| b.s("title"))
        .or_else(|| every(main, "toggleButtonRenderer").into_iter().find(|t| t.o("defaultIcon").s("iconType").as_deref() == Some("LIKE")).and_then(|t| words(t.get("defaultText"))));
    let panel = |v: &&Value| ["targetId", "panelIdentifier"].iter().any(|k| v.s(k).as_deref() == Some("engagement-panel-comments-section"));
    let comments = every(d, "commentsHeaderRenderer").into_iter().find_map(|v| get(v, "countText"))
        .or_else(|| every(d, "commentsEntryPointHeaderRenderer").first().and_then(|v| get(v, "commentCount")))
        .or_else(|| every(d, "engagementPanelSectionListRenderer").into_iter().find(panel)
            .and_then(|p| every(Some(p), "engagementPanelTitleHeaderRenderer").into_iter().next()).and_then(|h| get(h, "contextualInfo")));
    Some(SongInfo {
        date: about.s("shortDescription").and_then(|t| t.lines().find_map(|l| DATE.captures(l.trim()).map(|c| c[1].to_string()))),
        views: about.s("viewCount").filter(|v| v.parse::<u64>().is_ok()), likes: counted(likes), comments, credits: music_section(d), failed: d.is_none(), ..SongInfo::default()
    })
}
fn once(all: Vec<Credit>) -> Vec<Credit> {
    let mut seen = HashSet::new();
    all.into_iter().filter(|c| !c.role.trim().is_empty() && !c.names.is_empty() && seen.insert((c.role.to_lowercase(), c.names.join(", ").to_lowercase()))).collect()
}
fn music_section(d: Option<&Value>) -> Vec<Credit> {
    let mut out = vec![];
    for s in every(d, "videoDescriptionMusicSectionRenderer") {
        for row in ["infoRowRenderer", "metadataRowRenderer", "premiumMetadataRowRenderer"].iter().flat_map(|k| every(Some(s), k)) {
            let Some(role) = words(row.get("title")) else { continue };
            let text: String = ["defaultMetadata", "expandedMetadata", "contents", "content"].iter().filter_map(|k| words(row.get(*k))).collect();
            out.push(Credit { role, names: names(&text.replace('\n', " ")) });
        }
    }
    once(out)
}
/// Splits a line of names, but not one name at a comma within it.
fn names(text: &str) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    let mut from = 0;
    for m in SPLIT.find_iter(text) {
        let next = text[m.end()..].chars().next();
        if m.as_str().contains(',') && !next.is_some_and(|c| c.is_uppercase() || c == '"' || c == '\'') { continue }
        out.push(text[from..m.start()].into());
        from = m.end();
    }
    out.push(text[from..].into());
    out.iter().map(|n| n.trim().trim_end_matches([',', '•', '·']).trim().to_string()).filter(|n| !n.is_empty()).collect()
}
fn all_words(v: Option<&Value>) -> String {
    match v {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Array(a)) => a.iter().map(|x| all_words(Some(x))).collect(),
        Some(o @ Value::Object(_)) => o.s("simpleText").unwrap_or_else(|| if o.get("runs").is_some() { o.runs() } else { all_words(o.get("text")) }),
        _ => String::new(),
    }
}
fn credits(id: &str) -> Vec<Credit> {
    let own = client::browse(&format!("MPTC{id}"), None).map(|v| credits_page(&v)).unwrap_or_default();
    if !own.is_empty() { return own }
    let read = || {
        let next = client::next(id).ok()?;
        let (page, params) = credits_place(&next, id)?;
        Some(credits_page(&client::browse(&page, params.as_deref()).ok()?))
    };
    read().unwrap_or_default()
}
fn credits_place(root: &Value, id: &str) -> Option<(String, Option<String>)> {
    let is = |b: &Value| b.p("browseEndpointContextSupportedConfigs.browseEndpointContextMusicConfig").s("pageType").is_some_and(|t| t.contains("CREDIT"))
        || b.s("browseId").is_some_and(|i| i.starts_with("MPTC"));
    let rows = every(Some(root), "playlistPanelVideoRenderer");
    let own: Vec<&Value> = rows.iter().copied().filter(|r| r.s("videoId").as_deref() == Some(id)).collect();
    let found = (if own.is_empty() { rows } else { own }).into_iter().chain([root]).find_map(|scope| {
        let items = every(Some(scope), "menuNavigationItemRenderer");
        let to = |n: &&Value| n.p("navigationEndpoint.browseEndpoint").cloned();
        items.iter().filter_map(to).find(|b| is(b)).or_else(|| items.iter().filter(|n| all_words(Some(n)).to_lowercase().contains("credit")).find_map(to))
    }).or_else(|| every(Some(root), "browseEndpoint").into_iter().find(|b| is(b)).cloned())?;
    Some((found.s("browseId")?, found.s("params")))
}
fn credits_page(v: &Value) -> Vec<Credit> {
    let root = Some(v);
    let make = |role: String, n: Vec<String>| Credit { role: role.trim().into(), names: n };
    let all = once(every(root, "dismissableDialogContentSectionRenderer").into_iter().map(|s| make(all_words(s.get("title")), names(&all_words(s.get("subtitle"))))).collect());
    if !all.is_empty() { return all }
    let cell = |c: &Value| every(Some(c), "text").into_iter().map(|t| all_words(Some(t))).find(|t| !t.trim().is_empty()).unwrap_or_else(|| all_words(Some(c)));
    let all = once(every(root, "musicResponsiveListItemRenderer").into_iter().map(|i| {
        let flex = i.a("flexColumns");
        let who = if flex.len() > 1 { flex[1..].iter().flat_map(|c| names(&cell(c))).collect() } else { names(&all_words(i.get("subtitle"))) };
        make(flex.first().map(cell).unwrap_or_default(), who)
    }).collect());
    if !all.is_empty() { return all }
    once(["musicShelfRenderer", "musicCarouselShelfRenderer"].iter().flat_map(|k| every(root, k)).map(|s| {
        make(all_words(s.get("header")), s.a("contents").iter().flat_map(|c| names(&all_words(Some(c)))).collect())
    }).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn counts_are_short() {
        for (n, s) in [("999", "999"), ("1000", "1K"), ("1234", "1.2K"), ("12345", "12K"), ("2500000", "2.5M"), ("x", "x")] { assert_eq!(compact(n), s) }
    }
    #[test]
    fn reads_the_page() {
        let page = r#"<script>var ytInitialPlayerResponse = {"videoDetails":{"videoId":"aaaaaaaaaaa","viewCount":"12345","shortDescription":"Song } \"x\"\n\nReleased on: 2020-03-20\n"}};var x=1;</script>
            <script>var ytInitialData = {"a":[{"videoPrimaryInfoRenderer":{"b":{"likeButtonViewModel":{"c":{"buttonViewModel":{"title":"1.2M"}}}}}},{"commentsHeaderRenderer":{"countText":{"runs":[{"text":"45K"},{"text":" Comments"}]}}},
            {"videoDescriptionMusicSectionRenderer":{"r":[{"infoRowRenderer":{"title":{"simpleText":"WRITERS"},"defaultMetadata":{"simpleText":"Abel Tesfaye, Max Martin"}}}]}}]};</script>"#;
        let i = read_page(page, "aaaaaaaaaaa").unwrap();
        assert_eq!((i.date.as_deref(), i.views.as_deref(), i.likes.as_deref(), i.comments.as_deref()), (Some("2020-03-20"), Some("12345"), Some("1.2M"), Some("45K Comments")));
        assert_eq!(i.credits, vec![Credit { role: "WRITERS".into(), names: vec!["Abel Tesfaye".into(), "Max Martin".into()] }]);
        assert!(read_page(page, "bbbbbbbbbbb").is_none());
    }
    #[test]
    fn reads_the_credits() {
        let v = serde_json::json!({"x": [{"dismissableDialogContentSectionRenderer": {"title": {"runs": [{"text": "Performed by"}]}, "subtitle": {"runs": [{"text": "Tyler, the Creator"}, {"text": "\n"}, {"text": "Kali Uchis"}]}}}]});
        assert_eq!(credits_page(&v)[0].names, vec!["Tyler, the Creator", "Kali Uchis"]);
    }
}
