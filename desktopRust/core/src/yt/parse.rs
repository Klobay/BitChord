//! YouTube Music's answers, turned into songs, shelves and pages.
use crate::Held as _;
use super::json::*;
use crate::artists::{complete, record};
use crate::model::*;
use crate::text::{after, decode, re};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::sync::Mutex;

type V<'a> = Option<&'a Value>;
const DOT: &str = " • ";
const HEADERS: [&str; 2] = ["musicResponsiveHeaderRenderer", "musicDetailHeaderRenderer"];
const CREDIT_LINES: [&str; 2] = ["straplineTextOne", "subtitle"];
const ATV: &str = "MUSIC_VIDEO_TYPE_ATV";
const EPISODE: &str = "MUSIC_VIDEO_TYPE_PODCAST_EPISODE";

fn is_type(w: &str) -> bool {
    ["song", "video", "album", "single", "ep", "artist", "playlist", "podcast", "episode"].contains(&&*w.to_lowercase())
}
fn is_duration(s: &str) -> bool {
    re!(r"^\d+:\d{2}$").is_match(s)
}
fn is_tally(s: &str) -> bool {
    re!(r"(?i)^[\d.,]+\s*[KMB]?\s+(plays|views|likes|songs|tracks|subscribers|hours?|minutes?|seconds?)\b.*$").is_match(s)
}
fn says_video(s: &str) -> bool {
    re!(r"(?i)\bvideos?\b").is_match(s)
}
fn best(thumbs: &[Value]) -> Option<String> {
    thumbs.last().s("url")
}
fn not_square(thumbs: &[Value]) -> bool {
    let (Some(w), Some(h)) = (thumbs.last().n("width"), thumbs.last().n("height")) else { return false };
    w > 0.0 && h > 0.0 && !(0.85..=1.15).contains(&(w / h))
}
fn thumbs<'a>(v: V<'a>) -> &'a [Value] {
    v.p("musicThumbnailRenderer.thumbnail").a("thumbnails")
}
fn page_type(browse: V) -> String {
    browse.p("browseEndpointContextSupportedConfigs.browseEndpointContextMusicConfig").s("pageType").unwrap_or_default()
}
fn kind_of(page: &str) -> Kind {
    if page.contains("ALBUM") { Kind::Album } else if page.contains("ARTIST") { Kind::Artist } else if page.contains("PLAYLIST") { Kind::Playlist } else { Kind::Other }
}
fn flex<'a>(r: V<'a>, i: usize) -> V<'a> {
    r.a("flexColumns").get(i).p("musicResponsiveListItemFlexColumnRenderer.text")
}
fn overlay_watch<'a>(r: V<'a>) -> V<'a> {
    r.p("overlay.musicItemThumbnailOverlayRenderer.content.musicPlayButtonRenderer.playNavigationEndpoint.watchEndpoint")
}

// ── Videos and songs ──

fn watch_type(watch: V) -> Option<String> {
    watch.p("watchEndpointMusicSupportedConfigs.watchEndpointMusicConfig").s("musicVideoType")
}
fn music_type(r: V) -> Option<String> {
    watch_type(r.p("navigationEndpoint.watchEndpoint")).or_else(|| watch_type(overlay_watch(r)))
}
fn as_video(t: Option<String>) -> Option<bool> {
    match t.as_deref() { Some(ATV) => Some(false), Some("MUSIC_VIDEO_TYPE_OMV" | "MUSIC_VIDEO_TYPE_UGC") => Some(true), _ => None }
}
fn is_atv(r: V) -> bool {
    music_type(r).as_deref() == Some(ATV)
}
fn explicit(v: V) -> bool {
    match v {
        Some(Value::String(s)) => s == "MUSIC_EXPLICIT_BADGE",
        Some(Value::Array(a)) => a.iter().any(|x| explicit(Some(x))),
        Some(Value::Object(m)) => m.values().any(|x| explicit(Some(x))),
        _ => false,
    }
}

static UPLOADED: Mutex<Option<HashSet<String>>> = Mutex::new(None);
/// Songs people put on YouTube Music themselves, which play only signed in.
pub fn is_uploaded(id: &str) -> bool {
    UPLOADED.held().as_ref().is_some_and(|u| u.contains(id))
}
fn mark_uploaded(id: &str) {
    let mut u = UPLOADED.held();
    let u = u.get_or_insert_with(HashSet::new);
    if u.len() >= 20_000 { u.clear() }
    u.insert(id.into());
}

// ── Credits ──

#[derive(Clone, Default)]
struct Credits {
    artist_id: Option<String>,
    artist: Option<String>,
    artists: Vec<ArtistRef>,
    album_id: Option<String>,
    album: Option<String>,
}
fn credits_of<'a>(runs: impl IntoIterator<Item = &'a Value>) -> Credits {
    let mut c = Credits::default();
    for run in runs {
        let browse = run.p("navigationEndpoint.browseEndpoint");
        let Some(id) = browse.s("browseId") else { continue };
        let page = page_type(browse);
        let name = run.s("text").unwrap_or_default();
        if page.contains("ARTIST") {
            if !name.trim().is_empty() { c.artists.push(ArtistRef { name: name.clone(), id: Some(id.clone()) }) }
            if c.artist_id.is_none() { (c.artist_id, c.artist) = (Some(id), Some(name)) }
        } else if page.contains("ALBUM") && c.album_id.is_none() {
            (c.album_id, c.album) = (Some(id), Some(name));
        }
    }
    record(&c.artists);
    c
}
fn names_from(runs: &[Value]) -> Option<String> {
    let group = runs.split(|r| r.s("text").is_some_and(|t| t.trim() == "•"))
        .find(|g| g.iter().any(|r| page_type(r.p("navigationEndpoint.browseEndpoint")).contains("ARTIST")))?;
    let mut names: Vec<String> = vec![];
    for r in group.iter().step_by(2) {
        if let Some(t) = r.s("text").map(|t| t.trim().to_string()).filter(|t| !t.is_empty()) { if !names.contains(&t) { names.push(t) } }
    }
    filled(names.join(", "))
}
fn show_from(runs: &[Value]) -> Option<String> {
    let r = runs.iter().find(|r| page_type(r.p("navigationEndpoint.browseEndpoint")).contains("PODCAST_SHOW"))?;
    filled(r.s("text")?.trim().into())
}
fn header<'a>(root: V<'a>) -> V<'a> {
    HEADERS.iter().find_map(|h| every(root, h).into_iter().next())
}
/// Whose page this is, for rows that leave it out because the page says it.
fn page_credit(root: V) -> Credits {
    let Some(h) = header(root) else { return Credits::default() };
    let lines: Vec<&[Value]> = CREDIT_LINES.iter().map(|l| h.o(l).a("runs")).collect();
    let parts: Vec<String> = lines.iter().flat_map(|l| {
        let t: String = l.iter().filter_map(|r| r.s("text")).collect();
        t.split(['•', '·']).map(|p| p.trim().to_string()).collect::<Vec<_>>()
    }).collect();
    if !parts.iter().any(|p| ["album", "single", "ep"].contains(&&*p.to_lowercase())) { return Credits::default() }
    let c = credits_of(lines.iter().flat_map(|l| l.iter()));
    let artist = lines.iter().find_map(|l| names_from(l)).or_else(|| {
        parts.iter().find(|p| !p.is_empty() && !is_type(p) && !is_tally(p) && !re!(r"^\d{4}$").is_match(p) && !is_duration(p)).cloned()
    });
    Credits { artist, ..c }
}

// ── Rows ──

fn row(r: V, fallback: &Credits) -> Option<Song> {
    let root = r?;
    let id = r.o("playlistItemData").s("videoId").or_else(|| overlay_watch(r).s("videoId"))?;
    let kind = find_str(r, "musicVideoType");
    if has_key(root, "musicDeletePrivatelyOwnedEntityCommand") || kind.as_ref().is_some_and(|k| k.to_uppercase().contains("PRIVATELY_OWNED")) {
        mark_uploaded(&id);
    }
    let title = filled(flex(r, 0).runs())?;
    let subs = flex(r, 1).a("runs");
    let line = flex(r, 1).runs();
    let parts: Vec<&str> = line.split(DOT).filter(|p| !p.trim().is_empty()).collect();
    let duration = parts.last().filter(|p| is_duration(p)).map(|p| p.to_string()).or_else(|| {
        r.a("fixedColumns").iter().map(|c| c.p("musicResponsiveListItemFixedColumnRenderer.text").runs()).find(|t| is_duration(t))
    });
    let row_type = parts.iter().find(|p| is_type(p)).map(|p| p.to_lowercase());
    let artist = parts.iter().find(|p| !is_duration(p) && !is_type(p) && !is_tally(p)).map(|p| p.to_string());
    let c = credits_of((0..r.a("flexColumns").len()).flat_map(|i| flex(r, i).a("runs")));
    let show = show_from(subs);
    let episode = row_type.as_deref() == Some("episode") || show.is_some();
    let pics = thumbs(r.o("thumbnail"));
    let video_type = if kind.as_deref() == Some(EPISODE) && !episode { Some(true) } else { as_video(music_type(r)) };
    let is_video = !episode && (row_type.as_deref() == Some("video") || video_type.unwrap_or_else(|| not_square(pics)));
    let stated = if c.artists.is_empty() { &fallback.artists } else { &c.artists };
    Some(Song {
        id, title,
        artist: names_from(subs).or(c.artist.clone().and_then(filled)).or(show).or(artist.clone()).or(fallback.artist.clone()).unwrap_or_else(|| "Unknown artist".into()),
        thumb: best(pics), duration,
        artists: complete(artist.as_deref().unwrap_or(""), stated),
        artist_id: c.artist_id.or(fallback.artist_id.clone()),
        album_id: c.album_id.or(fallback.album_id.clone()),
        album: c.album.or(fallback.album.clone()),
        set_id: r.o("playlistItemData").s("playlistSetVideoId"),
        is_video, video_origin: is_video, is_podcast: episode, explicit: explicit(r), feedback: feedback_token(r),
        ..Song::default()
    })
}
fn episode_row(r: V, show: Option<&str>) -> Option<Song> {
    let id = r.p("onTap.watchEndpoint").s("videoId").or_else(|| overlay_watch(r).s("videoId"))?;
    let title = filled(r.o("title").runs())?;
    Some(Song {
        id, title,
        artist: filled(r.o("secondTitle").runs()).or(show.map(Into::into)).unwrap_or_else(|| "Unknown artist".into()),
        thumb: best(thumbs(r.o("thumbnail"))),
        duration: runtime(&r.p("playbackProgress.musicPlaybackProgressRenderer.durationText").runs()),
        is_podcast: true, explicit: explicit(r), feedback: feedback_token(r), ..Song::default()
    })
}
fn runtime(text: &str) -> Option<String> {
    let s: i64 = re!(r"(?i)(\d+)\s*(hours?|hr|min|sec)").captures_iter(text).map(|c| {
        c[1].parse::<i64>().unwrap_or(0) * match c[2].chars().next().unwrap().to_ascii_lowercase() { 'h' => 3600, 'm' => 60, _ => 1 }
    }).sum();
    (s > 0).then(|| clock(s * 1000))
}
fn feedback_token(r: V) -> Option<String> {
    for item in r.p("menu.menuRenderer").a("items") {
        let Some(s) = item.o("menuServiceItemRenderer") else { continue };
        let icon = s.o("icon").s("iconType").or_else(|| s.o("defaultIcon").s("iconType"));
        if !matches!(icon.as_deref(), Some("DELETE" | "REMOVE_FROM_HISTORY")) { continue }
        return every(Some(s), "feedbackEndpoint").first().copied().s("feedbackToken").and_then(filled);
    }
    None
}
fn browse_row(r: V) -> Option<BrowseItem> {
    let end = r.p("navigationEndpoint.browseEndpoint");
    let id = end.s("browseId")?;
    let title = filled(flex(r, 0).runs())?;
    let subtitle = flex(r, 1).runs();
    if says_video(&title) || says_video(&subtitle) { return None }
    Some(BrowseItem { id, title, subtitle, thumb: best(thumbs(r.o("thumbnail"))), kind: kind_of(&page_type(end)) })
}
fn artist_row(r: V) -> Option<Item> {
    let end = r.p("navigationEndpoint.browseEndpoint");
    if !page_type(end).contains("ARTIST") { return None }
    Some(Item {
        browse: Some(end.s("browseId")?), title: filled(flex(r, 0).runs())?, subtitle: flex(r, 1).runs(),
        thumb: best(thumbs(r.o("thumbnail"))), ..Item::default()
    })
}
fn card(r: V) -> Option<Item> {
    let title = filled(r.o("title").runs())?;
    let end = r.o("navigationEndpoint");
    let id = end.o("browseEndpoint").s("browseId");
    let video = end.o("watchEndpoint").s("videoId").or_else(|| id.as_ref()?.strip_prefix("MPED").map(Into::into));
    let browse = id.filter(|i| !i.starts_with("MPED"));
    let pics = thumbs(r.o("thumbnailRenderer"));
    let subtitle = r.o("subtitle").runs();
    let wide = not_square(pics) || r.s("aspectRatio").is_some_and(|a| a.contains("16_9"));
    let is_video = browse.is_none() && video.is_some() && as_video(music_type(r)).unwrap_or(wide);
    if let Some(b) = &browse {
        if !["VL", "PL", "MPRE", "UC"].iter().any(|p| b.starts_with(p)) && (says_video(&title) || says_video(&subtitle)) { return None }
    }
    Some(Item { title, subtitle, thumb: best(pics), video, browse, is_video })
}
pub fn artist_from_subtitle(s: &str) -> String {
    s.split(DOT).map(str::trim).find(|p| !p.is_empty() && !is_type(p) && !is_tally(p) && !is_duration(p)).unwrap_or(s).to_string()
}
fn song_item(s: Song) -> Item {
    Item { title: s.title, subtitle: s.artist, thumb: s.thumb, video: Some(s.id), browse: None, is_video: s.is_video }
}

// ── Search ──

pub fn search(root: &Value, videos: bool) -> (Vec<Found>, Option<String>) {
    let mut seen = HashSet::new();
    let mut out: Vec<Found> = vec![];
    let cards = if videos { vec![] } else { every(Some(root), "musicCardShelfRenderer") };
    let mut credit: Vec<(*const Value, Credits)> = vec![];
    for c in &cards {
        let c = Some(*c);
        if let Some(s) = card_song(c) {
            if !s.is_video && seen.insert(format!("v:{}", s.id)) { out.push(Found::Top(s)) }
        } else if let Some(b) = card_browse(c) {
            if seen.insert(format!("b:{}", b.id)) { out.push(Found::Browse(b)) }
        }
        let end = c.p("onTap.browseEndpoint");
        if page_type(end).contains("ARTIST") {
            if let Some(name) = filled(c.o("title").runs()) {
                let k = Credits { artist_id: end.s("browseId"), artist: Some(name), ..Credits::default() };
                credit.extend(every(c, "musicResponsiveListItemRenderer").into_iter().map(|r| (r as *const Value, k.clone())));
            }
        }
    }
    let none = Credits::default();
    for r in every(Some(root), "musicResponsiveListItemRenderer") {
        if let Some(b) = browse_row(Some(r)) {
            if seen.insert(format!("b:{}", b.id)) { out.push(Found::Browse(b)) }
            continue;
        }
        let fallback = credit.iter().find(|c| std::ptr::eq(c.0, r)).map_or(&none, |c| &c.1);
        if let Some(s) = row(Some(r), fallback) {
            if s.is_video == videos && seen.insert(format!("v:{}", s.id)) { out.push(Found::Track(s)) }
        }
    }
    (out, more(Some(root)))
}
fn card_song(r: V) -> Option<Song> {
    let watch = r.p("onTap.watchEndpoint");
    let id = watch.s("videoId")?;
    let title = filled(r.o("title").runs())?;
    let runs = r.o("subtitle").a("runs");
    let line = r.o("subtitle").runs();
    let parts: Vec<&str> = line.split(DOT).filter(|p| !p.trim().is_empty()).collect();
    let c = credits_of(runs);
    let artist = parts.iter().find(|p| !is_duration(p) && !is_type(p) && !is_tally(p)).map(|p| p.to_string());
    let pics = thumbs(r.o("thumbnail"));
    let typed = parts.iter().find(|p| is_type(p)).map(|p| p.to_lowercase());
    let is_video = typed.as_deref() == Some("video") || as_video(watch_type(watch)).unwrap_or_else(|| not_square(pics));
    Some(Song {
        id, title, artist: names_from(runs).or(c.artist.and_then(filled)).or(artist.clone()).unwrap_or_else(|| "Unknown artist".into()),
        thumb: best(pics), duration: parts.last().filter(|p| is_duration(p)).map(|p| p.to_string()), artist_id: c.artist_id,
        artists: complete(artist.as_deref().unwrap_or(""), &c.artists), album_id: c.album_id, album: c.album, is_video, video_origin: is_video,
        explicit: explicit(r.v().and_then(|r| r.get("subtitleBadges"))), ..Song::default()
    })
}
fn card_browse(r: V) -> Option<BrowseItem> {
    let end = r.p("onTap.browseEndpoint");
    let page = page_type(end);
    if page.contains("NON_MUSIC_AUDIO_TRACK") { return None }
    let (title, subtitle) = (filled(r.o("title").runs())?, r.o("subtitle").runs());
    if says_video(&title) || says_video(&subtitle) { return None }
    Some(BrowseItem { id: end.s("browseId")?, title, subtitle, thumb: best(thumbs(r.o("thumbnail"))), kind: kind_of(&page) })
}
pub fn suggestions(root: &Value) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    for r in every(Some(root), "searchSuggestionRenderer") {
        let q = r.p("navigationEndpoint.searchEndpoint").s("query").unwrap_or_else(|| r.o("suggestion").runs());
        if !q.trim().is_empty() && !out.contains(&q) { out.push(q) }
    }
    out
}

// ── Home ──

fn sections(root: &Value) -> V<'_> {
    root.p("contents.singleColumnBrowseResultsRenderer").a("tabs").first().p("tabRenderer.content.sectionListRenderer")
}
fn carousel(c: V) -> Option<Shelf> {
    let h = c.p("header.musicCarouselShelfBasicHeaderRenderer");
    let title = h.o("title").runs();
    let contents = c.a("contents");
    let mut items: Vec<Item> = contents.iter().filter_map(|i| {
        let list = i.o("musicResponsiveListItemRenderer");
        card(i.o("musicTwoRowItemRenderer")).or_else(|| row(list, &Credits::default()).map(song_item)).or_else(|| artist_row(list))
    }).collect();
    if says_video(&title) { items.retain(|i| i.video.is_some()) }
    if items.is_empty() { return None }
    let title = filled(title).unwrap_or_else(|| "For you".into());
    let from_list = contents.first().o("musicResponsiveListItemRenderer").is_some();
    Some(Shelf { layout: layout_for(&title, &items, from_list), title, items, subtitle: h.o("strapline").runs(), ..Shelf::default() })
}
fn plain_shelf(s: V) -> Option<Shelf> {
    let items: Vec<Item> = s.a("contents").iter().filter_map(|i| row(i.o("musicResponsiveListItemRenderer"), &Credits::default())).map(song_item).collect();
    if items.is_empty() { return None }
    let title = filled(s.o("title").runs()).unwrap_or_else(|| "For you".into());
    Some(Shelf { layout: layout_for(&title, &items, true), title, items, ..Shelf::default() })
}
pub fn home(root: &Value) -> Vec<Shelf> {
    sections(root).a("contents").iter().filter_map(|s| match s.o("musicCarouselShelfRenderer") {
        Some(c) => carousel(Some(c)),
        None => plain_shelf(s.o("musicShelfRenderer")),
    }).collect()
}
pub fn chips(root: &Value) -> Vec<Chip> {
    let mut out: Vec<Chip> = vec![];
    for c in sections(root).p("header.chipCloudRenderer").a("chips") {
        let r = c.o("chipCloudChipRenderer");
        let end = r.p("navigationEndpoint.browseEndpoint");
        let title = r.o("text").runs().trim().to_string();
        if end.s("browseId").as_deref() != Some("FEmusic_home") || title.is_empty() || out.iter().any(|o| o.title == title) { continue }
        if let Some(params) = end.s("params").and_then(filled) { out.push(Chip { title, params }) }
    }
    out
}
pub fn home_more(root: &Value) -> Vec<Shelf> {
    fn walk(v: &Value, out: &mut Vec<Shelf>) {
        match v {
            Value::Object(m) => {
                out.extend(carousel(v.o("musicCarouselShelfRenderer")));
                out.extend(plain_shelf(v.o("musicShelfRenderer")));
                m.values().for_each(|x| walk(x, out));
            }
            Value::Array(a) => a.iter().for_each(|x| walk(x, out)),
            _ => {}
        }
    }
    let mut out = vec![];
    walk(root, &mut out);
    out
}
pub fn moods(root: &Value) -> Vec<MoodSection> {
    let all: Vec<MoodSection> = sections(root).a("contents").iter().filter_map(|s| {
        let g = s.o("gridRenderer");
        let title = filled(g.p("header.gridHeaderRenderer.title").runs())?;
        let items: Vec<Mood> = g.a("items").iter().filter_map(|i| {
            let b = i.o("musicNavigationButtonRenderer");
            let end = b.p("clickCommand.browseEndpoint").or(b.p("navigationEndpoint.browseEndpoint"));
            Some(Mood {
                browse: end.s("browseId")?, title: filled(b.o("buttonText").runs())?, params: end.s("params"), thumb: None,
                stripe: b.o("solid").s("leftStripeColor").and_then(|c| c.parse().ok()),
            })
        }).collect();
        (!items.is_empty()).then_some(MoodSection { title, items })
    }).collect();
    let mut out = vec![];
    for (i, s) in all.iter().enumerate() {
        let later: HashSet<_> = all[i + 1..].iter().flat_map(|l| l.items.iter().map(|m| (&m.browse, &m.params))).collect();
        if !s.items.iter().any(|m| later.contains(&(&m.browse, &m.params))) && !s.title.eq_ignore_ascii_case("for you") { out.push(s.clone()) }
    }
    out
}

// ── Artists ──

pub fn artist(root: &Value) -> ArtistPage {
    let h = root.get("header");
    let wide = h.o("musicImmersiveHeaderRenderer");
    let visual = h.o("musicVisualHeaderRenderer");
    let name = filled(wide.or(visual).o("title").runs());
    let credit = Credits { artist: name.clone(), ..Credits::default() };
    let mut p = ArtistPage { name, about: about(root), ..ArtistPage::default() };
    for s in sections(root).a("contents") {
        if let Some(shelf) = s.o("musicShelfRenderer") {
            p.songs.extend(shelf.a("contents").iter().filter_map(|r| row(r.o("musicResponsiveListItemRenderer"), &credit)));
            if p.more_songs.is_none() {
                p.more_songs = shelf.o("title").a("runs").first().p("navigationEndpoint.browseEndpoint").s("browseId");
            }
        }
        if let Some(c) = s.o("musicCarouselShelfRenderer") {
            let h = c.p("header.musicCarouselShelfBasicHeaderRenderer");
            let title = h.o("title").runs();
            let items: Vec<Item> = c.a("contents").iter().filter_map(|i| card(i.o("musicTwoRowItemRenderer"))).filter(|i| i.browse.is_some() || i.is_video).collect();
            let button = h.o("moreContentButton");
            let more = h.o("title").a("runs").iter().find_map(|r| r.p("navigationEndpoint.browseEndpoint"))
                .or(button.p("buttonRenderer.navigationEndpoint.browseEndpoint"))
                .or(button.p("musicMoreContentButtonRenderer.navigationEndpoint.browseEndpoint"))
                .or(h.a("endIcons").iter().find_map(|i| {
                    let b = i.o("musicNavigationButtonRenderer");
                    b.p("clickCommand.browseEndpoint").or(b.p("navigationEndpoint.browseEndpoint"))
                }))
                .or(h.p("navigationEndpoint.browseEndpoint"));
            if !title.trim().is_empty() && !items.is_empty() {
                p.sections.push(Shelf { layout: layout_for(&title, &items, false), title, items, more: more.s("browseId"), more_params: more.s("params"), ..Shelf::default() });
            }
        }
    }
    let pic = wide.o("thumbnail").or(visual.o("foregroundThumbnail")).or(visual.o("thumbnail"));
    p.thumb = best(thumbs(pic)).or_else(|| best(every(h, "musicThumbnailRenderer").first().copied().o("thumbnail").a("thumbnails")));
    let (new, old) = (wide.p("subscriptionButton2.subscribeButtonRenderer"), wide.p("subscriptionButton.subscribeButtonRenderer"));
    let first = |v: V| v.a("runs").first().s("text");
    p.subscribers = first(new.o("subscriberCountWithSubscribeText")).or_else(|| first(old.o("longSubscriberCountText"))).or_else(|| first(old.o("shortSubscriberCountText")));
    p.listeners = first(wide.o("monthlyListenerCount"));
    p.subscription = [new, old].into_iter().find_map(|b| Some(Subscription {
        on: b.b("subscribed")?,
        channel: b.s("channelId").or_else(|| b.a("serviceEndpoints").iter().find_map(|e| e.o("subscribeEndpoint").a("channelIds").first()?.as_str().map(Into::into)))?,
    }));
    let watch = |button: &str| {
        let w = wide.o(button).p("buttonRenderer.navigationEndpoint.watchEndpoint");
        Some(Watch { playlist: w.s("playlistId")?, video: w.s("videoId"), params: w.s("params").map(|p| decode(&p)) })
    };
    p.radio = watch("startRadioButton");
    p.shuffle = watch("playButton");
    p
}
pub fn cards(root: &Value) -> Vec<Item> {
    every(Some(root), "musicTwoRowItemRenderer").into_iter().filter_map(|r| card(Some(r))).collect()
}

// ── Albums and playlists ──

/// Songs by id, the last word on each kept in the place of the first.
fn unique(songs: impl IntoIterator<Item = Song>) -> Vec<Song> {
    let mut at: HashMap<String, usize> = HashMap::new();
    let mut out: Vec<Song> = vec![];
    for s in songs {
        match at.get(&s.id) { Some(&i) => out[i] = s, None => { at.insert(s.id.clone(), out.len()); out.push(s) } }
    }
    out
}
pub fn songs(root: &Value, show: Option<&str>) -> Vec<Song> {
    let credit = page_credit(Some(root));
    fn walk(v: &Value, credit: &Credits, show: Option<&str>, out: &mut Vec<Song>) {
        match v {
            Value::Object(m) => {
                out.extend(row(v.o("musicResponsiveListItemRenderer"), credit));
                out.extend(episode_row(v.o("musicMultiRowListItemRenderer"), show));
                m.values().for_each(|x| walk(x, credit, show, out));
            }
            Value::Array(a) => a.iter().for_each(|x| walk(x, credit, show, out)),
            _ => {}
        }
    }
    let mut out = vec![];
    walk(root, &credit, show, &mut out);
    unique(out)
}
pub fn podcast(root: &Value) -> Option<String> {
    if every(Some(root), "musicMultiRowListItemRenderer").is_empty() { return None }
    browse_header(root).map(|h| h.title)
}
pub struct PlaylistShelf {
    pub songs: Vec<Song>,
    pub suggested: Vec<Song>,
    pub more: Option<String>,
}
pub fn playlist(root: &Value) -> Option<PlaylistShelf> {
    let appended = root.a("onResponseReceivedActions").iter().find_map(|a| a.o("appendContinuationItemsAction"));
    let continued = root.o("continuationContents");
    let scope = continued.or(appended).or(root.p("contents.twoColumnBrowseResultsRenderer.secondaryContents"))?;
    let list = scope.o("musicPlaylistShelfContinuation").or(if continued.is_none() { appended } else { None })
        .or_else(|| every(Some(scope), "musicPlaylistShelfRenderer").first().copied());
    let extra: Vec<&Value> = every(Some(scope), "musicShelfRenderer").into_iter().filter(|s| s.o("title").runs() == "Suggestions").collect();
    if list.is_none() && extra.is_empty() { return None }
    let credit = page_credit(Some(root));
    let rows = |v: V| every(v, "musicResponsiveListItemRenderer").into_iter().filter_map(|r| row(Some(r), &credit)).collect::<Vec<_>>();
    let first = |songs: Vec<Song>, known: &mut HashSet<String>| songs.into_iter().filter(|s| known.insert(s.id.clone())).collect::<Vec<_>>();
    let mut known = HashSet::new();
    let songs = first(rows(list), &mut known);
    let suggested = first(extra.iter().flat_map(|e| rows(Some(e))).collect(), &mut known);
    Some(PlaylistShelf { songs, suggested, more: list.and_then(|l| more(Some(l))) })
}
pub fn library_items(root: &Value) -> Vec<Item> {
    let mut out: Vec<Item> = vec![];
    let mut seen = HashSet::new();
    for i in cards(root) { if let Some(b) = &i.browse { if seen.insert(b.clone()) { out.push(i) } } }
    for r in every(Some(root), "musicResponsiveListItemRenderer") {
        if let Some(b) = browse_row(Some(r)) {
            if seen.insert(b.id.clone()) { out.push(Item { title: b.title, subtitle: b.subtitle, thumb: b.thumb, browse: Some(b.id), ..Item::default() }) }
        }
    }
    out
}
/// The name of the next page.
pub fn more(root: V) -> Option<String> {
    let end = every(root, "continuationItemRenderer").first().copied().o("continuationEndpoint");
    end.o("continuationCommand").or_else(|| end.o("commandExecutorCommand").a("commands").iter().find_map(|c| c.o("continuationCommand"))).s("token")
        .or_else(|| every(root, "nextContinuationData").first().copied().s("continuation"))
}
pub fn browse_header(root: &Value) -> Option<Header> {
    let h = header(Some(root));
    let title = filled(h.o("title").runs())?;
    let mut lines: Vec<String> = vec![];
    for l in CREDIT_LINES { if let Some(t) = filled(h.o(l).runs()) { if !lines.contains(&t) { lines.push(t) } } }
    let pic = every(h, "musicThumbnailRenderer").first().copied();
    Some(Header { title, subtitle: lines.join(DOT), thumb: best(pic.o("thumbnail").a("thumbnails")) })
}
pub fn album_playlist(root: &Value) -> Option<String> {
    let id = |r: &Value| {
        let e = r.o("playNavigationEndpoint").or(r.o("navigationEndpoint")).or(Some(r));
        e.o("watchPlaylistEndpoint").s("playlistId").or_else(|| e.o("watchEndpoint").s("playlistId"))
    };
    let h = header(Some(root));
    ["musicPlayButtonRenderer", "buttonRenderer"].iter().find_map(|n| every(h, n).into_iter().find_map(id)).or_else(|| {
        let url = root.p("microformat.microformatDataRenderer").s("urlCanonical")?;
        filled(after(&url, "list=")?.split('&').next().unwrap().into())
    })
}
pub fn about(root: &Value) -> Option<String> {
    let shelf = every(Some(root), "musicDescriptionShelfRenderer").first().copied().o("description").runs();
    filled(shelf).or_else(|| HEADERS.iter().chain(&["musicImmersiveHeaderRenderer"]).find_map(|h| filled(every(Some(root), h).first().copied().o("description").runs())))
}
fn save_toggle(b: V) -> bool {
    b.o("defaultIcon").s("iconType").as_deref() == Some("BOOKMARK_BORDER") || b.o("toggledIcon").s("iconType").as_deref() == Some("BOOKMARK")
}
pub fn library_state(root: &Value) -> Option<Saved> {
    let buttons = every(Some(root), "musicResponsiveHeaderRenderer").first().copied().a("buttons");
    let save = buttons.iter().filter_map(|b| b.o("toggleButtonRenderer")).find(|b| save_toggle(Some(b)))?;
    if save.b("isDisabled") == Some(true) { return None }
    let play = buttons.iter().find_map(|b| b.p("musicPlayButtonRenderer.playNavigationEndpoint"));
    Some(Saved { playlist: play.o("watchPlaylistEndpoint").s("playlistId").or_else(|| play.o("watchEndpoint").s("playlistId"))?, saved: save.b("isToggled") == Some(true) })
}
/// Whether the person made this playlist themselves.
pub fn owned(root: &Value) -> Option<bool> {
    if !every(Some(root), "musicEditablePlaylistDetailHeaderRenderer").is_empty() { return Some(true) }
    let h = every(Some(root), "musicResponsiveHeaderRenderer").first().copied()?;
    let edits = every(Some(h), "menuNavigationItemRenderer").iter().any(|i| matches!(i.o("icon").s("iconType").as_deref(), Some("DELETE" | "EDIT")));
    Some(edits || !h.a("buttons").iter().any(|b| save_toggle(b.o("toggleButtonRenderer"))))
}
pub fn playlists(items: Vec<Item>) -> Vec<Playlist> {
    items.into_iter().filter_map(|i| {
        let id = i.browse?.strip_prefix("VL")?.to_string();
        if ["LM", "SE", "RD", "OLAK", "MPRE"].iter().any(|p| id.starts_with(p)) { return None }
        Some(Playlist { id, title: i.title, subtitle: i.subtitle, thumb: i.thumb })
    }).collect()
}

// ── Accounts ──

fn said(v: V) -> String {
    let r = v.runs();
    if r.trim().is_empty() { v.s("simpleText").unwrap_or_default() } else { r }
}
pub fn account(root: &Value) -> Option<Account> {
    let h = every(Some(root), "activeAccountHeaderRenderer").first().copied();
    let name = filled(h.o("accountName").runs())?;
    Some(Account { name, email: filled(said(h.o("email"))).unwrap_or_else(|| h.o("channelHandle").runs()), thumb: best(h.o("accountPhoto").a("thumbnails")) })
}
pub fn channels(root: &Value) -> Vec<Channel> {
    let mut out: Vec<Channel> = vec![];
    for i in every(Some(root), "accountItem") {
        let Some(name) = filled(said(i.o("accountName"))) else { continue };
        let (page_id, sync_id) = (find_str(Some(i), "pageId"), super::sync_id(find_str(Some(i), "datasyncIdToken")));
        if page_id.is_none() && sync_id.is_none() { continue }
        let c = Channel {
            name, subtitle: filled(said(i.o("channelHandle"))).unwrap_or_else(|| said(i.o("accountByline"))), thumb: best(i.o("accountPhoto").a("thumbnails")),
            page_id, sync_id, active: i.b("isSelected") == Some(true),
        };
        if !out.iter().any(|o| o.key() == c.key()) { out.push(c) }
    }
    out
}

// ── What plays next ──

fn panel(r: V) -> Option<Song> {
    let id = r.s("videoId")?;
    let title = filled(r.o("title").runs())?;
    let runs = r.o("longBylineText").a("runs");
    let byline: Vec<String> = runs.iter().map(|x| x.s("text").unwrap_or_default()).collect();
    let artist = byline.iter().take_while(|t| !t.contains('•')).cloned().collect::<String>().trim().to_string();
    let c = credits_of(runs);
    let is_video = byline.iter().any(|t| t.to_lowercase().contains("views"));
    Some(Song {
        id, title, thumb: best(r.o("thumbnail").a("thumbnails")), duration: filled(r.o("lengthText").runs()), artist_id: c.artist_id,
        artists: complete(&artist, &c.artists), artist, album_id: c.album_id, album: c.album, is_video, video_origin: is_video,
        is_podcast: music_type(r).as_deref() == Some(EPISODE), explicit: explicit(r), ..Song::default()
    })
}
const PANEL: &str = "playlistPanelVideoRenderer";
#[derive(Clone, Copy, PartialEq)]
pub enum Prefer {
    AsGiven,
    Audio,
    Video,
}
pub fn queue(root: &Value, prefer: Prefer) -> Vec<Song> {
    let mut swaps: HashMap<String, &Value> = HashMap::new();
    let mut dropped = HashSet::new();
    if prefer != Prefer::AsGiven {
        for w in every(Some(root), "playlistPanelVideoWrapperRenderer") {
            let halves: Vec<&Value> = w.o("primaryRenderer").o(PANEL).into_iter().chain(w.a("counterpart").iter().filter_map(|c| c.o("counterpartRenderer").o(PANEL))).collect();
            let Some(first) = halves.first() else { continue };
            let Some(pick) = halves.iter().find(|h| is_atv(Some(h)) == (prefer == Prefer::Audio)) else { continue };
            let Some(id) = first.s("videoId") else { continue };
            swaps.insert(id, pick);
            dropped.extend(halves[1..].iter().filter_map(|h| h.s("videoId")));
        }
    }
    unique(every(Some(root), PANEL).into_iter().filter_map(|r| {
        let id = r.s("videoId")?;
        if dropped.contains(&id) { return None }
        panel(Some(swaps.get(&id).copied().unwrap_or(r)))
    }))
}
/// The same recording as a video or as audio, and how their times line up.
pub fn version_pair(root: &Value, id: &str, audio: bool) -> Option<(Song, Option<TimeMap>)> {
    let fits = |r: V| music_type(r).is_none_or(|t| (t == ATV) == audio);
    let made = |r: V| panel(r).map(|s| Song { is_video: !audio, ..s });
    for w in every(Some(root), "playlistPanelVideoWrapperRenderer") {
        let Some(first) = w.o("primaryRenderer").o(PANEL) else { continue };
        let others: Vec<(&Value, V)> = w.a("counterpart").iter().map(|c| (c, c.o("counterpartRenderer").o(PANEL))).collect();
        if first.s("videoId").as_deref() == Some(id) {
            let Some((c, r)) = others.iter().find(|o| o.1.is_some() && fits(o.1)) else { continue };
            if let Some(s) = made(*r) { return Some((s, time_map(c))) }
        } else if let Some((c, _)) = others.iter().find(|o| o.1.s("videoId").as_deref() == Some(id)) {
            if !fits(Some(first)) { continue }
            if let Some(s) = made(Some(first)) { return Some((s, time_map(c).map(|m| m.inverted()))) }
        }
    }
    None
}
fn time_map(c: &Value) -> Option<TimeMap> {
    TimeMap::new(c.o("segmentMap").a("segment").iter().filter_map(|s| {
        let n = |k: &str| s.n(k).map(|v| v as i64);
        Some((n("primaryVideoStartTimeMilliseconds")?, n("counterpartVideoStartTimeMilliseconds")?, n("durationMilliseconds").filter(|d| *d > 0)?))
    }).collect())
}
pub fn song_menu(root: &Value, id: &str) -> Option<SongMenu> {
    let r = every(Some(root), PANEL).into_iter().find(|r| r.s("videoId").as_deref() == Some(id))?;
    let like = match every(Some(r), "likeButtonRenderer").first().copied().s("likeStatus").as_deref() {
        Some("LIKE") => Some(Like::Like), Some("DISLIKE") => Some(Like::Dislike), Some("INDIFFERENT") => Some(Like::None), _ => None,
    };
    let token = |t: V, end: &str| t.o(end).o("feedbackEndpoint").s("feedbackToken");
    let icon = |t: V, k: &str| t.o(k).s("iconType").unwrap_or_default();
    let library = |i: String| ["LIBRARY_ADD", "LIBRARY_REMOVE", "LIBRARY_SAVED"].contains(&&*i);
    let toggle = every(Some(r), "toggleMenuServiceItemRenderer").into_iter()
        .find(|t| token(Some(t), "defaultServiceEndpoint").is_some() && (library(icon(Some(t), "defaultIcon")) || library(icon(Some(t), "toggledIcon"))));
    let adds = icon(toggle, "defaultIcon") == "LIBRARY_ADD";
    let (a, b) = (token(toggle, "defaultServiceEndpoint"), token(toggle, "toggledServiceEndpoint"));
    let (add, remove) = if adds { (a, b) } else { (b, a) };
    Some(SongMenu { like, in_library: toggle.is_some() && !adds, add, remove })
}
