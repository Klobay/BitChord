//! Songs, shelves and pages, as the phone app models them.
use crate::artists::*;
use crate::text::re;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize, Hash)]
pub enum Tier {
    /// Added by hand.
    User,
    #[default]
    Context,
    Autoplay,
}
#[derive(Clone, PartialEq, Eq, Debug, Default, Serialize, Deserialize, Hash)]
pub struct ArtistRef {
    pub name: String,
    #[serde(default)]
    pub id: Option<String>,
}
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize, Hash)]
pub enum SourceType {
    Home,
    Search,
    History,
    Replay,
    Explore,
    Browse,
    SharedLink,
    Queue,
}
#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Song {
    pub id: String,
    pub title: String,
    pub artist: String,
    pub thumb: Option<String>,
    pub duration: Option<String>,
    pub artist_id: Option<String>,
    pub artists: Vec<ArtistRef>,
    pub album_id: Option<String>,
    pub album: Option<String>,
    pub is_video: bool,
    /// It began as a video, whichever version plays now.
    pub video_origin: bool,
    pub is_podcast: bool,
    /// Its place in a playlist, by YouTube's own name for it.
    pub set_id: Option<String>,
    pub tier: Tier,
    pub entry_id: Option<String>,
    pub radio: Option<String>,
    pub local_uri: Option<String>,
    pub download_format: Option<String>,
    pub local_path: Option<String>,
    pub added: Option<i64>,
    pub modified: Option<i64>,
    pub track_no: Option<i32>,
    pub quality: Option<String>,
    pub hi_res: bool,
    pub explicit: bool,
    pub source: Option<String>,
    pub source_type: Option<SourceType>,
    pub source_id: Option<String>,
    pub feedback: Option<String>,
}
impl Song {
    pub fn art(&self, px: u32) -> String {
        art(self.thumb.as_deref(), px)
    }
    pub fn same_track(&self, other: &Song) -> bool {
        self.title == other.title && self.artist == other.artist
    }
    pub fn ms(&self) -> i64 {
        duration_ms(self.duration.as_deref())
    }
    pub fn is_local(&self) -> bool {
        self.local_uri.is_some()
    }
    /// Everyone credited whose page can be opened, once each.
    pub fn openable_artists(&self) -> Vec<ArtistRef> {
        let mut out: Vec<ArtistRef> = vec![];
        let mut names = std::collections::HashSet::new();
        let lead = self.artist_id.iter().map(|id| ArtistRef { name: self.artist.clone(), id: Some(id.clone()) });
        for a in self.artists.iter().cloned().chain(lead) {
            let Some(id) = a.id.clone().filter(|i| !i.trim().is_empty()) else { continue };
            let mut key = normal_name(&a.name);
            if key.is_empty() { key = id.clone() }
            if out.iter().any(|o| o.id.as_ref() == Some(&id)) || !names.insert(key) { continue }
            out.push(a);
        }
        out
    }
    /// Kept on this computer, so its likes are too.
    pub fn device_likes(&self) -> bool {
        self.local_uri.is_some()
            && (["local:", "content://", "file://", "webdav:", "smb:"].iter().any(|p| self.id.starts_with(p)) || source_key(&self.id).is_some())
    }
}
/// `source:<id>:<track>`, the name of a track from an added source.
pub fn source_key(id: &str) -> Option<(&str, &str)> {
    id.strip_prefix("source:")?.split_once(':').filter(|(a, b)| !a.is_empty() && !b.is_empty())
}

/// Which row of a list is the one playing. One of two equal songs is told apart by its place.
pub fn playing_row(rows: &[Song], current: Option<&Song>) -> Option<Song> {
    let c = current?;
    let same: Vec<&Song> = rows.iter().filter(|r| r.id == c.id).collect();
    if !same.is_empty() {
        return same.iter().find(|r| c.set_id.is_some() && r.set_id == c.set_id).or(same.first()).map(|r| (*r).clone());
    }
    rows.iter().find(|r| r.same_track(c)).cloned()
}
pub fn duration_ms(text: Option<&str>) -> i64 {
    let Some(t) = text.map(str::trim).filter(|t| !t.is_empty()) else { return 0 };
    let parts: Option<Vec<i64>> = t.split(':').map(|p| p.trim().parse().ok()).collect();
    match parts.as_deref() {
        Some([m, s]) => ((m * 60 + s) * 1000).max(0),
        Some([h, m, s]) => ((h * 3600 + m * 60 + s) * 1000).max(0),
        _ => 0,
    }
}
/// 3:07, or 1:02:03.
pub fn clock(ms: i64) -> String {
    let s = ms.max(0) / 1000;
    if s >= 3600 { format!("{}:{:02}:{:02}", s / 3600, s % 3600 / 60, s % 60) } else { format!("{}:{:02}", s / 60, s % 60) }
}

pub const ROW_ART: u32 = 160;
pub const CARD_ART: u32 = 480;
pub const HEADER_ART: u32 = 720;
pub const PLAYER_ART: u32 = 1200;
fn host(url: &str) -> String {
    let rest = url.split_once("//").map_or("", |x| x.1);
    rest.split(['/', ':', '?']).next().unwrap_or("").to_lowercase()
}
/// The address of a picture about `px` pixels wide.
pub fn art(url: Option<&str>, px: u32) -> String {
    let Some(url) = url else { return String::new() };
    let sized = re!(r"w\d+-h\d+").replace_all(url, format!("w{px}-h{px}")).into_owned();
    let h = host(url);
    let at = |d: &str| h == d || h.ends_with(&format!(".{d}"));
    if at("ggpht.com") || at("googleusercontent.com") {
        return re!(r"=s\d+").replace_all(&sized, format!("=s{px}")).into_owned();
    }
    if is_yt_thumb(url) { upgrade_thumb(&sized, px) } else { sized }
}
pub fn is_yt_thumb(url: &str) -> bool {
    let h = host(url);
    h.ends_with(".ytimg.com") || h.ends_with(".youtube.com")
}
fn upgrade_thumb(url: &str, px: u32) -> String {
    let Some(m) = re!(r"/(default|mqdefault|hqdefault|sddefault|hq720|maxresdefault)\.([a-zA-Z0-9]+)").captures(url) else { return url.into() };
    let now = m[1].to_string();
    let to = match px {
        480.. => "maxresdefault",
        240.. => "sddefault",
        _ if ["sddefault", "hq720", "maxresdefault"].contains(&&*now) => "hqdefault",
        _ => return url.into(),
    };
    if to == now { url.into() } else { rendition(url, to) }
}
/// A smaller picture there always is, for when the larger one doesn't exist.
pub fn thumb_fallback(url: &str) -> Option<String> {
    let big = re!(r"/(sddefault|hq720|maxresdefault)\.[a-zA-Z0-9]+").is_match(url);
    (is_yt_thumb(url) && big).then(|| rendition(url, "hqdefault"))
}
fn rendition(url: &str, to: &str) -> String {
    let out = re!(r"/(default|mqdefault|hqdefault|sddefault|hq720|maxresdefault)\.([a-zA-Z0-9]+)").replace(url, format!("/{to}.${{2}}")).into_owned();
    out.split('?').next().unwrap().to_string()
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize, Hash)]
pub enum Kind {
    Album,
    Artist,
    Playlist,
    Other,
}
#[derive(Clone, PartialEq, Debug)]
pub struct BrowseItem {
    pub id: String,
    pub title: String,
    pub subtitle: String,
    pub thumb: Option<String>,
    pub kind: Kind,
}
#[derive(Clone, PartialEq, Debug)]
pub enum Found {
    Top(Song),
    Track(Song),
    Browse(BrowseItem),
}
impl Found {
    pub fn key(&self) -> String {
        match self {
            Found::Top(s) | Found::Track(s) => format!("v:{}", s.id),
            Found::Browse(b) => format!("b:{}", b.id),
        }
    }
}
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Filter {
    All,
    Songs,
    Videos,
    Albums,
    Artists,
    Playlists,
    Library,
}
impl Filter {
    pub fn label(self) -> &'static str { ["All", "Songs", "Videos", "Albums", "Artists", "Playlists", "Library"][self as usize] }
    pub const EVERY: [Filter; 7] =
        [Filter::All, Filter::Songs, Filter::Videos, Filter::Albums, Filter::Artists, Filter::Playlists, Filter::Library];
    pub fn params(self) -> Option<&'static str> {
        Some(match self {
            Filter::All => return None,
            Filter::Songs => "EgWKAQIIAWoKEAkQChAFEAMQBA==",
            Filter::Videos => "EgWKAQIQAWoKEAkQChAFEAMQBA==",
            Filter::Albums => "EgWKAQIYAWoKEAkQChAFEAMQBA==",
            Filter::Artists => "EgWKAQIgAWoKEAkQChAFEAMQBA==",
            Filter::Playlists => "EgWKAQIoAWoKEAkQChAFEAMQBA==",
            Filter::Library => "agIYBA==",
        })
    }
}
#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Item {
    pub title: String,
    pub subtitle: String,
    pub thumb: Option<String>,
    pub video: Option<String>,
    pub browse: Option<String>,
    pub is_video: bool,
}
impl Item {
    pub fn key(&self) -> String {
        self.browse.clone().or(self.video.clone()).unwrap_or_else(|| format!("{}\n{}", self.title, self.subtitle))
    }
    pub fn song(&self) -> Option<Song> {
        Some(Song {
            id: self.video.clone()?, title: self.title.clone(), artist: crate::yt::parse::artist_from_subtitle(&self.subtitle),
            thumb: self.thumb.clone(), is_video: self.is_video, video_origin: self.is_video, ..Song::default()
        })
    }
}
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub enum Layout {
    #[default]
    Cards,
    List,
    Video,
}
#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Shelf {
    pub title: String,
    pub items: Vec<Item>,
    pub subtitle: String,
    pub more: Option<String>,
    pub more_params: Option<String>,
    pub layout: Layout,
}
pub fn without_videos(shelves: &[Shelf]) -> Vec<Shelf> {
    shelves.iter().filter(|s| s.layout != Layout::Video).filter_map(|s| {
        let items: Vec<Item> = s.items.iter().filter(|i| !i.is_video).cloned().collect();
        (!items.is_empty()).then(|| Shelf { items, ..s.clone() })
    }).collect()
}
pub fn layout_for(title: &str, items: &[Item], from_list: bool) -> Layout {
    let Some(first) = items.first() else { return Layout::Cards };
    if (from_list && first.video.is_some()) || title.trim().eq_ignore_ascii_case("listen again") {
        return Layout::List;
    }
    if items.iter().filter(|i| i.is_video).count() * 2 > items.len() { Layout::Video } else { Layout::Cards }
}
/// Leaves out shelves that mostly hold what is on the page already.
pub fn without_repeats(new: Vec<Shelf>, existing: &[Shelf]) -> Vec<Shelf> {
    let keys = |s: &Shelf| s.items.iter().filter_map(|i| i.browse.clone()).collect::<std::collections::HashSet<_>>();
    let mut shown: Vec<_> = existing.iter().map(|s| (keys(s), s.items.len())).collect();
    new.into_iter().filter(|s| {
        let k = keys(s);
        let repeat = shown.iter().any(|(o, n)| {
            let shared = o.intersection(&k).count();
            shared > 0 && shared as f32 >= 0.6 * s.items.len().min(*n) as f32
        });
        if !repeat { shown.push((k, s.items.len())) }
        !repeat
    }).collect()
}
#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
pub struct Chip {
    pub title: String,
    pub params: String,
}
#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Feed {
    pub shelves: Vec<Shelf>,
    pub more: Option<String>,
    pub chips: Vec<Chip>,
}
#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Mood {
    pub title: String,
    pub browse: String,
    pub params: Option<String>,
    pub thumb: Option<String>,
    pub stripe: Option<i64>,
}
#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct MoodSection {
    pub title: String,
    pub items: Vec<Mood>,
}
#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Account {
    pub name: String,
    pub email: String,
    pub thumb: Option<String>,
}
#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Channel {
    pub name: String,
    pub subtitle: String,
    pub thumb: Option<String>,
    pub page_id: Option<String>,
    pub sync_id: Option<String>,
    pub active: bool,
}
impl Channel {
    pub fn key(&self) -> &str {
        self.page_id.as_deref().or(self.sync_id.as_deref()).unwrap_or(&self.name)
    }
}
#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Library {
    pub liked: Vec<Song>,
    pub songs: Vec<Song>,
    pub shelves: Vec<Shelf>,
    pub liked_more: Option<String>,
}
impl Library {
    pub fn is_empty(&self) -> bool {
        self.liked.is_empty() && self.songs.is_empty() && self.shelves.is_empty()
    }
    pub fn shelf(&self, title: &str) -> &[Item] {
        self.shelves.iter().find(|s| s.title == title).map_or(&[], |s| &s.items)
    }
}
#[derive(Clone, PartialEq, Debug)]
pub struct Saved {
    pub playlist: String,
    pub saved: bool,
}
#[derive(Clone, PartialEq, Debug)]
pub struct Subscription {
    pub channel: String,
    pub on: bool,
}
#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Watch {
    pub playlist: String,
    pub video: Option<String>,
    pub params: Option<String>,
}
#[derive(Clone, PartialEq, Debug, Default)]
pub struct ArtistPage {
    pub songs: Vec<Song>,
    pub more_songs: Option<String>,
    pub sections: Vec<Shelf>,
    pub thumb: Option<String>,
    pub name: Option<String>,
    pub about: Option<String>,
    pub subscribers: Option<String>,
    pub listeners: Option<String>,
    pub subscription: Option<Subscription>,
    pub radio: Option<Watch>,
    pub shuffle: Option<Watch>,
}
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Header {
    pub title: String,
    pub subtitle: String,
    pub thumb: Option<String>,
}
/// One page of an album, playlist or podcast.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct SongPage {
    pub songs: Vec<Song>,
    pub more: Option<String>,
    pub suggested: Vec<Song>,
    pub library: Option<Saved>,
    pub owned: Option<bool>,
    pub header: Option<Header>,
    pub about: Option<String>,
}
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum Like {
    Like,
    Dislike,
    None,
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Privacy {
    Private,
    Unlisted,
    Public,
}
impl Privacy {
    pub fn api(self) -> &'static str {
        match self { Privacy::Private => "PRIVATE", Privacy::Unlisted => "UNLISTED", Privacy::Public => "PUBLIC" }
    }
}
#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Playlist {
    pub id: String,
    pub title: String,
    pub subtitle: String,
    pub thumb: Option<String>,
}
impl Playlist {
    pub fn browse(&self) -> String {
        format!("VL{}", self.id)
    }
}
#[derive(Clone, PartialEq, Debug, Default)]
pub struct SongMenu {
    pub like: Option<Like>,
    pub in_library: bool,
    pub add: Option<String>,
    pub remove: Option<String>,
}
#[derive(Clone, PartialEq, Debug, Default)]
pub enum Load<T> {
    #[default]
    Loading,
    Done(T),
    Failed(String),
}
impl<T> Load<T> {
    pub fn get(&self) -> Option<&T> {
        match self { Load::Done(t) => Some(t), _ => None }
    }
    pub fn from(r: crate::Res<T>) -> Load<T> {
        match r { Ok(t) => Load::Done(t), Err(e) => Load::Failed(e) }
    }
    pub fn loading(&self) -> bool {
        matches!(self, Load::Loading)
    }
}

/// How positions in one version of a song fall in another.
#[derive(Clone, PartialEq, Debug)]
pub struct TimeMap(pub Vec<(i64, i64, i64)>);
impl TimeMap {
    pub fn new(mut parts: Vec<(i64, i64, i64)>) -> Option<TimeMap> {
        parts.sort_by_key(|p| p.0);
        (!parts.is_empty()).then_some(TimeMap(parts))
    }
    pub fn map(&self, ms: i64) -> i64 {
        for &(from, to, long) in &self.0 {
            if ms < from { return to }
            if ms - from < long { return to + ms - from }
        }
        let l = self.0.last().unwrap();
        l.1 + l.2
    }
    pub fn inverted(&self) -> TimeMap {
        TimeMap::new(self.0.iter().map(|p| (p.1, p.0, p.2)).collect()).unwrap()
    }
}

// ── Home's sections ──

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct SectionPref {
    pub key: String,
    pub title: String,
    pub visible: bool,
}
impl Default for SectionPref { fn default() -> Self { SectionPref { key: String::new(), title: String::new(), visible: true } } }
/// Home's rows as they were put in order, the way they are kept.
#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct HomeLayout { pub sections: Vec<SectionPref> }
impl HomeLayout {
    pub fn now(kept: &str) -> Vec<SectionPref> { serde_json::from_str::<HomeLayout>(kept).unwrap_or_default().sections }
}
pub const TOP_PICKS: &str = "top_picks";
pub const FIND_YOUR_MOOD: &str = "find_your_mood";
pub const RECENTS: &str = "recents";
pub fn shelf_key(title: &str) -> String {
    if title.trim().eq_ignore_ascii_case("recents") { RECENTS.into() } else { format!("shelf:{}", title.trim().to_lowercase()) }
}
fn distinct(rows: &[SectionPref]) -> Vec<SectionPref> {
    let mut out: Vec<SectionPref> = vec![];
    for r in rows { if !out.iter().any(|o| o.key == r.key) { out.push(r.clone()) } }
    out
}
/// The sections to show, in the order the person has put them.
pub fn arrange(saved: &[SectionPref], natural: &[SectionPref]) -> Vec<SectionPref> {
    editable(saved, natural).into_iter().filter(|s| s.visible && natural.iter().any(|n| n.key == s.key)).collect()
}
pub fn editable(saved: &[SectionPref], natural: &[SectionPref]) -> Vec<SectionPref> {
    let natural = distinct(natural);
    let mut out: Vec<SectionPref> = distinct(saved).into_iter().map(|s| match natural.iter().find(|n| n.key == s.key) {
        Some(n) => SectionPref { visible: s.visible, ..n.clone() },
        None => s,
    }).collect();
    for n in natural { if !out.iter().any(|o| o.key == n.key) { out.push(n) } }
    out
}

/// The fewest moves that turn one order of a playlist into another: what moves, and what it goes before.
pub fn playlist_moves(current: &[String], target: &[String]) -> Vec<(String, Option<String>)> {
    use std::collections::{HashMap, HashSet};
    let (a, b): (HashSet<_>, HashSet<_>) = (current.iter().collect(), target.iter().collect());
    if current == target || current.len() != target.len() || a != b || a.len() != current.len() { return vec![] }
    let place: HashMap<&String, usize> = current.iter().enumerate().map(|(i, s)| (s, i)).collect();
    let values: Vec<usize> = target.iter().map(|t| place[t]).collect();
    let (mut tails, mut prev): (Vec<usize>, Vec<Option<usize>>) = (vec![], vec![None; values.len()]);
    for i in 0..values.len() {
        let low = tails.partition_point(|&t| values[t] < values[i]);
        if low > 0 { prev[i] = Some(tails[low - 1]) }
        if low == tails.len() { tails.push(i) } else { tails[low] = i }
    }
    let mut stay = HashSet::new();
    let mut at = tails.last().copied();
    while let Some(i) = at { stay.insert(i); at = prev[i] }
    (0..target.len()).rev().filter(|i| !stay.contains(i)).map(|i| (target[i].clone(), target.get(i + 1).cloned())).collect()
}
