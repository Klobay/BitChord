//! YouTube Music: what the app asks it for. Every call waits for its answer, so none belongs on the window's thread.
pub mod client;
pub mod json;
pub mod parse;

use crate::artists::{exact_artist, normal_name};
use crate::model::*;
use crate::{log, Res};
use client as c;
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::sync::Mutex;
use std::time::{Duration, Instant};

pub const LIKED: &str = "VLLM";
pub const PLAYLISTS: &str = "Playlists";
const MAX_PAGES: usize = 10;

pub fn sync_id(raw: Option<String>) -> Option<String> {
    let v = raw.filter(|r| !r.trim().is_empty())?;
    let Some((a, b)) = v.split_once("||") else { return Some(v) };
    let id = if b.trim().is_empty() { a } else { b };
    json::filled(id.to_string())
}
/// Runs `f`, and once more with a fresh session if the first was turned away.
fn call<T>(what: &str, f: impl Fn() -> Res<T>) -> Res<T> {
    let r = match f() {
        Err(e) if c::signed_in() && ["401", "403", "rejected"].iter().any(|x| e.contains(x)) => { c::refresh_scope(); f() }
        r => r,
    };
    if let Err(e) = &r { log!("{what} failed: {e}") }
    r
}
fn unique(v: Vec<Song>) -> Vec<Song> {
    let mut seen = HashSet::new();
    v.into_iter().filter(|s| seen.insert(s.id.clone())).collect()
}
/// Runs each piece on a thread of its own and waits for all.
pub fn together<T: Send, R: Send>(items: Vec<T>, f: impl Fn(T) -> R + Sync) -> Vec<R> {
    std::thread::scope(|s| {
        let f = &f;
        let h: Vec<_> = items.into_iter().map(|i| s.spawn(move || f(i))).collect();
        h.into_iter().map(|h| h.join().unwrap()).collect()
    })
}

// ── Home and Explore ──

pub fn home(chip: Option<&str>) -> Res<Feed> {
    call("home", || {
        let r = c::browse("FEmusic_home", chip)?;
        Ok(Feed { shelves: parse::home(&r), more: parse::more(Some(&r)), chips: parse::chips(&r) })
    })
}
pub fn home_more(token: &str) -> Res<Feed> {
    call("home:more", || {
        let r = c::browse_more(token)?;
        Ok(Feed { shelves: parse::home_more(&r), more: parse::more(Some(&r)), chips: vec![] })
    })
}
pub const HOME_EXTRAS: [&str; 2] = ["FEmusic_new_releases", "FEmusic_explore"];
pub fn shelves(id: &str) -> Res<Vec<Shelf>> {
    call(id, || Ok(parse::home(&c::browse(id, None)?)))
}
pub fn moods() -> Res<Vec<MoodSection>> {
    call("moods", || Ok(parse::moods(&c::browse("FEmusic_moods_and_genres", None)?)))
}
static MOODS: Mutex<Option<HashMap<String, Vec<Shelf>>>> = Mutex::new(None);
pub fn mood(id: &str, params: Option<&str>) -> Res<Vec<Shelf>> {
    let key = format!("{id}:{}", params.unwrap_or(""));
    if let Some(s) = MOODS.lock().unwrap().as_ref().and_then(|m| m.get(&key).cloned()) { return Ok(s) }
    let s = call("mood", || Ok(parse::home(&c::browse(id, params)?)))?;
    MOODS.lock().unwrap().get_or_insert_default().insert(key, s.clone());
    Ok(s)
}
pub fn mood_art(id: &str, params: Option<&str>) -> Res<Option<String>> {
    let first = |s: Vec<Shelf>| s.into_iter().flat_map(|s| s.items).find_map(|i| i.thumb);
    // It is one of the first things on the page as a rule.
    if let Some(t) = first(call("mood", || Ok(parse::home(&c::browse_first(id, params, 4)?)))?) { return Ok(Some(t)) }
    Ok(first(mood(id, params)?))
}

// ── History ──

static HISTORY: Mutex<Option<(Option<String>, Instant, Vec<Song>)>> = Mutex::new(None);
fn history_within(age: Duration) -> Res<Vec<Song>> {
    let mut memo = HISTORY.lock().unwrap();
    let who = c::cookie();
    if let Some((w, at, songs)) = &*memo { if *w == who && at.elapsed() < age { return Ok(songs.clone()) } }
    let songs = unique(parse::songs(&c::browse("FEmusic_history", None)?, None));
    *memo = Some((who, Instant::now(), songs.clone()));
    Ok(songs)
}
pub fn history() -> Res<Vec<Song>> {
    call("history", || history_within(Duration::from_secs(5)))
}
/// History good enough for picking what to suggest.
pub fn recent_history() -> Res<Vec<Song>> {
    if !c::signed_in() { return Ok(vec![]) }
    call("history", || history_within(Duration::from_secs(120)))
}
pub fn forget_history() { *HISTORY.lock().unwrap() = None }
pub fn remove_from_history(token: &str) -> Res<()> {
    call("history:remove", || c::feedback(token))
}
pub const RECENTS_TITLE: &str = "Recents";
pub fn recents_shelf() -> Option<Shelf> {
    if !c::signed_in() { return None }
    let items: Vec<Item> = history().ok()?.into_iter().take(20)
        .map(|s| Item { title: s.title, subtitle: s.artist, thumb: s.thumb, video: Some(s.id), ..Item::default() }).collect();
    (!items.is_empty()).then(|| Shelf { title: RECENTS_TITLE.into(), items, ..Shelf::default() })
}
fn shelf_songs(s: &[Shelf], without: &HashSet<String>) -> Vec<Song> {
    unique(s.iter().flat_map(|s| &s.items).filter_map(Item::song).filter(|s| !without.contains(&s.id)).map(|s| Song { is_video: false, video_origin: false, ..s }).collect())
}
fn picks_from_home(shelves: &[Shelf], without: &HashSet<String>) -> Vec<Song> {
    let says = |s: &Shelf, w: &[&str]| { let t = s.title.to_lowercase(); w.iter().any(|w| t.contains(w)) };
    let quick = shelves.iter().find(|s| says(s, &["quick", "pick", "mix", "recommend"])).map_or(vec![], |s| shelf_songs(std::slice::from_ref(s), without));
    if quick.len() >= 5 { return quick }
    let rest: Vec<Shelf> = if shelves.len() > 1 { shelves[1..].iter().filter(|s| !says(s, &["recent", "history", "listen again"])).cloned().collect() } else { shelves.to_vec() };
    unique(quick.into_iter().chain(shelf_songs(&rest, without)).collect())
}
pub fn quick_picks(without: &HashSet<String>, shelves_now: Option<&[Shelf]>) -> Res<Vec<Song>> {
    let own;
    let home = match shelves_now { Some(s) => s, None => { own = home(None).map(|f| f.shelves).unwrap_or_default(); &own } };
    let all = shelf_songs(home, &HashSet::new());
    let mut out = picks_from_home(home, without);
    if out.len() >= 5 { return Ok(out) }
    out = unique(out.into_iter().chain(all.iter().filter(|s| !without.contains(&s.id)).cloned()).collect());
    if out.len() >= 5 { return Ok(out) }
    let new = shelf_songs(&shelves("FEmusic_new_releases").unwrap_or_default(), without);
    let topped = unique(out.into_iter().chain(new.iter().cloned()).collect());
    Ok(if !topped.is_empty() { topped } else if !all.is_empty() { all } else { new })
}
pub fn mixes() -> Res<Vec<Item>> {
    if !c::signed_in() { return Ok(vec![]) }
    call("mixes", || Ok(parse::cards(&c::browse("FEmusic_mixed_for_you", None)?)))
}
/// The person's mixes, each with its English name to sort them by.
pub fn mixes_named() -> Res<Vec<(Item, String)>> {
    let items = mixes()?;
    if items.is_empty() || crate::locale::tag() == "en" { return Ok(items.into_iter().map(|i| { let t = i.title.clone(); (i, t) }).collect()) }
    let en: HashMap<String, String> = c::browse_in("FEmusic_mixed_for_you", "en").map(|r| parse::cards(&r)).unwrap_or_default().into_iter().map(|i| (i.key(), i.title)).collect();
    Ok(items.into_iter().map(|i| { let t = en.get(&i.key()).cloned().unwrap_or_else(|| i.title.clone()); (i, t) }).collect())
}

// ── Search ──

#[derive(Clone, Default, Debug, PartialEq)]
pub struct Results {
    pub rows: Vec<Found>,
    pub more: Option<String>,
}
fn results(r: &Value, videos: bool) -> Results {
    let (rows, more) = parse::search(r, videos);
    let mut seen = HashSet::new();
    Results { rows: rows.into_iter().filter(|f| seen.insert(f.key())).collect(), more }
}
pub fn search(q: &str, filter: Filter, nobody: bool) -> Res<Results> {
    call("search", || Ok(results(&c::search(q, filter.params(), nobody)?, filter == Filter::Videos)))
}
pub fn search_more(token: &str, filter: Filter) -> Res<Results> {
    call("search:more", || Ok(results(&c::search_more(token)?, filter == Filter::Videos)))
}
pub fn suggestions(q: &str) -> Res<Vec<String>> {
    call("suggest", || Ok(parse::suggestions(&c::suggestions(q)?)))
}
/// Songs and pages to show while a search is still being typed.
pub fn typeahead(q: &str) -> Res<Results> {
    call("typeahead", || {
        let r = results(&c::suggestions(q)?, false);
        if !r.rows.is_empty() { return Ok(Results { more: None, ..r }) }
        Ok(results(&c::search(q, None, true)?, false))
    })
}
pub fn artist_named(name: &str) -> Res<Option<String>> {
    if normal_name(name).is_empty() { return Ok(None) }
    Ok(search(name, Filter::Artists, true)?.rows.into_iter().find_map(|f| match f {
        Found::Browse(b) if b.kind == Kind::Artist && exact_artist(&b.title, name) => Some(b.id),
        _ => None,
    }))
}

// ── Albums, playlists, artists ──

static SHOWS: Mutex<Option<HashMap<String, String>>> = Mutex::new(None);
fn page_of(r: &Value, show: Option<&str>) -> SongPage {
    let (library, header) = (parse::library_state(r), parse::browse_header(r));
    if let Some(s) = parse::playlist(r) {
        return SongPage { songs: s.songs, more: s.more, suggested: s.suggested, library, header, ..SongPage::default() };
    }
    let show = parse::podcast(r).or(show.map(Into::into));
    let more = parse::more(Some(r));
    if let (Some(s), Some(m)) = (&show, &more) { SHOWS.lock().unwrap().get_or_insert_default().insert(m.clone(), s.clone()); }
    SongPage { songs: parse::songs(r, show.as_deref()), more, library, header, about: parse::about(r), ..SongPage::default() }
}
/// An album's songs as its playlist has them, which holds more about each, unless that one is missing some.
fn album_as_playlist(album: &Value, rows: usize) -> Option<Value> {
    let id = parse::album_playlist(album)?;
    let r = c::browse(&format!("VL{}", id.strip_prefix("VL").unwrap_or(&id)), None).ok()?;
    let p = page_of(&r, None);
    (p.songs.len() >= rows || p.more.is_some()).then_some(r)
}
pub fn songs(id: &str) -> Res<SongPage> {
    call("browse", || {
        let r = c::browse(id, None)?;
        let mut p = page_of(&r, None);
        if id.starts_with("MPREb") {
            if let Some(l) = album_as_playlist(&r, p.songs.len()) {
                return Ok(SongPage { library: p.library, header: p.header, about: p.about, ..page_of(&l, None) });
            }
        }
        if id.starts_with("VL") { p.owned = parse::owned(&r) }
        Ok(p)
    })
}
pub fn songs_more(token: &str) -> Res<SongPage> {
    call("browse:more", || {
        let show = SHOWS.lock().unwrap().as_ref().and_then(|m| m.get(token).cloned());
        Ok(page_of(&c::browse_more(token)?, show.as_deref()))
    })
}
fn songs_paged(id: &str) -> Res<Vec<Song>> {
    let mut r = c::browse(id, None)?;
    if id.starts_with("MPREb") { if let Some(l) = album_as_playlist(&r, parse::songs(&r, None).len()) { r = l } }
    let show = parse::podcast(&r);
    let mut at: HashMap<String, usize> = HashMap::new();
    let mut out: Vec<Song> = vec![];
    for page in 1.. {
        let (songs, more) = match parse::playlist(&r) { Some(p) => (p.songs, p.more.or_else(|| parse::more(Some(&r)))), None => (parse::songs(&r, show.as_deref()), parse::more(Some(&r))) };
        for s in songs { match at.get(&s.id) { Some(&i) => out[i] = s, None => { at.insert(s.id.clone(), out.len()); out.push(s) } } }
        let Some(t) = more.filter(|_| page < MAX_PAGES) else { break };
        let Ok(n) = c::browse_more(&t) else { break };
        r = n;
    }
    Ok(out)
}
pub fn all_songs(id: &str) -> Res<Vec<Song>> {
    let s = call("all", || songs_paged(id))?;
    if s.is_empty() { Err("No tracks here".into()) } else { Ok(s) }
}
fn items_paged(id: &str, params: Option<&str>) -> Res<Vec<Item>> {
    let mut r = c::browse(id, params)?;
    let (mut out, mut seen): (Vec<Item>, HashSet<String>) = Default::default();
    for page in 1.. {
        out.extend(parse::library_items(&r).into_iter().filter(|i| seen.insert(i.key())));
        let Some(t) = parse::more(Some(&r)).filter(|_| page < MAX_PAGES) else { break };
        let Ok(n) = c::browse_more(&t) else { break };
        r = n;
    }
    Ok(out)
}
/// An artist's page as it first comes.
pub fn artist(id: &str) -> Res<ArtistPage> {
    call("artist", || Ok(parse::artist(&c::browse(id, None)?)))
}
/// An artist's page with every song and every release filled in.
pub fn artist_full(id: &str) -> Res<ArtistPage> {
    let mut p = artist(id)?;
    std::thread::scope(|s| {
        let songs = p.more_songs.clone().map(|m| s.spawn(move || songs_paged(&m).ok()));
        let all = together(std::mem::take(&mut p.sections), |s| match &s.more {
            Some(m) => match items_paged(m, s.more_params.as_deref()) { Ok(items) if !items.is_empty() => Shelf { items, ..s }, _ => s },
            None => s,
        });
        p.sections = all;
        if let Some(full) = songs.and_then(|h| h.join().unwrap()).filter(|f| !f.is_empty()) { p.songs = full }
    });
    Ok(p)
}
pub fn playlist_owned(id: &str) -> Res<Option<bool>> {
    call("owner", || Ok(parse::owned(&c::browse(id, None)?)))
}
pub fn library_state(id: &str) -> Res<Option<Saved>> {
    call("library-state", || Ok(parse::library_state(&c::browse(id, None)?)))
}

// ── What plays next, and the other version of a song ──

pub fn radio(id: &str, video: bool) -> Res<Vec<Song>> {
    call("radio", || Ok(parse::queue(&c::next(id)?, if video { parse::Prefer::Video } else { parse::Prefer::AsGiven })))
}
pub fn watch(w: &Watch) -> Res<Vec<Song>> {
    call("watch", || Ok(parse::queue(&c::next_playlist(&w.playlist, w.video.as_deref(), w.params.as_deref())?, parse::Prefer::AsGiven).into_iter().filter(|s| !s.is_video).collect()))
}
pub fn playlist_as_audio(id: &str) -> Res<Vec<Song>> {
    call("watch:audio", || Ok(parse::queue(&c::next_playlist(id, None, None)?, parse::Prefer::Audio)))
}
pub fn track_links(id: &str) -> Res<Song> {
    call("links", || parse::queue(&c::next(id)?, parse::Prefer::AsGiven).into_iter().find(|s| s.id == id).ok_or_else(|| format!("no watch entry for {id}")))
}
pub fn song_menu(id: &str) -> Res<SongMenu> {
    call("menu", || parse::song_menu(&c::next(id)?, id).ok_or_else(|| format!("no menu for {id}")))
}
#[derive(Default)]
struct Versions {
    audio: HashMap<String, Song>,
    video: HashMap<String, Option<Song>>,
    times: HashMap<(String, String), TimeMap>,
}
static VERSIONS: Mutex<Option<Versions>> = Mutex::new(None);
fn versions<R>(f: impl FnOnce(&mut Versions) -> R) -> R { f(VERSIONS.lock().unwrap().get_or_insert_default()) }
pub fn known_audio(id: &str) -> Option<Song> { versions(|v| v.audio.get(id).cloned()) }
pub fn known_video(id: &str) -> Option<Song> { versions(|v| v.video.get(id).cloned().flatten()) }
pub fn remember_audio(id: &str, s: &Song) { versions(|v| v.audio.insert(id.into(), s.clone())); }
pub fn remember_video(id: &str, s: &Song) { versions(|v| v.video.insert(id.into(), Some(s.clone()))); }
pub fn time_map(from: &str, to: &str) -> Option<TimeMap> { versions(|v| v.times.get(&(from.into(), to.into())).cloned()) }
fn paired(s: &Song, audio: bool) -> Option<Song> {
    if !c::signed_in() { return None }
    let (other, map) = parse::version_pair(&c::next(&s.id).ok()?, &s.id, audio)?;
    if let Some(m) = map {
        versions(|v| {
            v.times.insert((other.id.clone(), s.id.clone()), m.inverted());
            v.times.insert((s.id.clone(), other.id.clone()), m);
        });
    }
    Some(other)
}
fn tracks(q: &str, f: Filter) -> Res<Vec<Song>> {
    Ok(search(q, f, true)?.rows.into_iter().filter_map(|r| match r { Found::Track(s) => Some(s), _ => None }).collect())
}
/// The song a video is of, or the video itself when nothing fits.
pub fn as_audio(s: &Song) -> Song {
    if !s.is_video { return s.clone() }
    if let Some(a) = known_audio(&s.id) { return a }
    if let Some(a) = paired(s, true) { remember_audio(&s.id, &a); return a }
    let target = crate::matching::Target::of(s);
    let mut failed = false;
    for q in target.queries() {
        let found = tracks(&q, Filter::Songs).unwrap_or_else(|_| { failed = true; vec![] });
        if let Some(a) = target.best(&found).or_else(|| target.best_audio_for_video(&found)) { remember_audio(&s.id, &a); return a }
    }
    if !failed { remember_audio(&s.id, s) }
    s.clone()
}
pub fn as_video(s: &Song) -> Option<Song> {
    if s.is_video { return None }
    if let Some(v) = known_video(&s.id) { return Some(v) }
    if let Some(v) = paired(s, false) { remember_video(&s.id, &v); return Some(v) }
    let target = crate::matching::Target::of(s);
    let v = target.queries().iter().find_map(|q| target.best(&tracks(q, Filter::Videos).unwrap_or_default()));
    versions(|k| k.video.insert(s.id.clone(), v.clone()));
    v
}

// ── The person's own ──

pub fn account() -> Res<Account> {
    call("account", || parse::account(&c::account_menu()?).ok_or_else(|| "No account details".into()))
}
pub fn channels() -> Res<Vec<Channel>> {
    call("channels", || {
        let a = c::accounts_list().map(|r| parse::channels(&r)).unwrap_or_default();
        if a.is_empty() { Ok(parse::channels(&c::account_switcher()?)) } else { Ok(a) }
    })
}
const FEEDS: [(&str, &str); 5] = [
    (PLAYLISTS, "FEmusic_liked_playlists"), ("Albums", "FEmusic_liked_albums"), ("Artists", "FEmusic_library_corpus_track_artists"),
    ("Subscriptions", "FEmusic_library_corpus_artists"), ("Podcasts", "FEmusic_library_non_music_audio_list"),
];
pub fn library() -> Res<Library> {
    call("library", || std::thread::scope(|s| {
        let liked = s.spawn(|| songs(LIKED).unwrap_or_default());
        let added = s.spawn(|| songs_paged("FEmusic_liked_videos").unwrap_or_default());
        let shelves = together(FEEDS.to_vec(), |(title, id)| Shelf { title: title.into(), items: items_paged(id, None).unwrap_or_default(), ..Shelf::default() });
        let liked = liked.join().unwrap();
        let ids: HashSet<&String> = liked.songs.iter().map(|s| &s.id).collect();
        likes::seed(liked.songs.iter().map(|s| s.id.clone()));
        Ok(Library {
            songs: added.join().unwrap().into_iter().filter(|s| !ids.contains(&s.id)).collect(),
            shelves: shelves.into_iter().filter(|s| !s.items.is_empty()).collect(), liked_more: liked.more.clone(), liked: liked.songs.clone(),
        })
    }))
}
/// Reads the rest of the liked songs, so hearts are right everywhere.
pub fn sync_liked(first: Option<String>) {
    let mut seen = HashSet::new();
    let mut next = first;
    while let Some(t) = next.filter(|t| seen.insert(t.clone())) {
        let Ok(p) = songs_more(&t) else { return };
        likes::seed(p.songs.iter().map(|s| s.id.clone()));
        next = p.more;
    }
}
pub fn my_playlists() -> Res<Vec<Playlist>> {
    call("playlists", || Ok(parse::playlists(items_paged("FEmusic_liked_playlists", None)?)))
}
pub fn rate(id: &str, like: Like) -> Res<()> { call("rate", || c::rate(id, like)) }
pub fn feedback(token: &str) -> Res<()> { call("feedback", || c::feedback(token)) }
pub fn save(playlist: &str, saved: bool) -> Res<()> { call("save", || c::rate_playlist(playlist, saved)) }
pub fn subscribe(channel: &str, on: bool) -> Res<()> { call("subscribe", || c::subscribe(channel, on)) }
pub fn create_playlist(title: &str, privacy: Privacy, ids: &[String]) -> Res<String> {
    call("playlist:create", || c::create_playlist(title, privacy, "", ids))
}
pub fn add_to_playlist(id: &str, ids: &[String]) -> Res<Vec<(String, String)>> { call("playlist:add", || c::add_to_playlist(id, ids)) }
pub fn remove_from_playlist(id: &str, entries: &[(String, String)]) -> Res<()> { call("playlist:remove", || c::remove_from_playlist(id, entries)) }
pub fn rename_playlist(id: &str, title: &str) -> Res<()> { call("playlist:rename", || c::rename_playlist(id, title)) }
pub fn delete_playlist(id: &str) -> Res<()> { call("playlist:delete", || c::delete_playlist(id)) }
/// Every entry of a playlist, repeats and all, by the id of its page.
pub fn playlist_entries(id: &str) -> Res<Vec<Song>> {
    call("entries", || {
        let mut r = c::browse(id, None)?;
        let (mut out, mut seen): (Vec<Song>, HashSet<String>) = Default::default();
        for page in 1.. {
            let Some(p) = parse::playlist(&r) else { break };
            for s in p.songs {
                let set = s.set_id.clone().ok_or("playlist entry without an id")?;
                if seen.insert(set) { out.push(s) }
            }
            let Some(t) = p.more else { break };
            if page >= MAX_PAGES { return Err("playlist too long to reorder".into()) }
            r = c::browse_more(&t)?;
        }
        Ok(out)
    })
}
pub fn reorder_playlist(id: &str, now: &[String], wanted: &[String]) -> Res<()> {
    call("playlist:reorder", || playlist_moves(now, wanted).chunks(50).try_for_each(|b| c::move_in_playlist(id, b)))
}

/// Which songs are liked, as this app last heard or was told.
pub mod likes {
    use crate::model::Like;
    use std::collections::HashMap;
    use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
    use std::sync::RwLock;
    static KNOWN: RwLock<Option<HashMap<String, Like>>> = RwLock::new(None);
    static CHANGES: AtomicU64 = AtomicU64::new(0);
    pub fn get(id: &str) -> Option<Like> { KNOWN.read().unwrap().as_ref()?.get(id).copied() }
    pub fn liked(id: &str) -> bool { get(id) == Some(Like::Like) }
    pub fn set(id: &str, l: Like) {
        KNOWN.write().unwrap().get_or_insert_default().insert(id.into(), l);
        CHANGES.fetch_add(1, Relaxed);
    }
    pub fn all() -> Vec<(String, Like)> { KNOWN.read().unwrap().iter().flatten().map(|(k, l)| (k.clone(), *l)).collect() }
    pub fn stated(id: &str, l: Option<Like>) {
        if let Some(l) = l.filter(|l| *l != Like::None) { if get(id).is_none() { set(id, l) } }
    }
    pub fn seed(ids: impl Iterator<Item = String>) {
        let mut k = KNOWN.write().unwrap();
        let k = k.get_or_insert_default();
        for id in ids { k.entry(id).or_insert(Like::Like); }
        CHANGES.fetch_add(1, Relaxed);
    }
    pub fn clear() { *KNOWN.write().unwrap() = None; CHANGES.fetch_add(1, Relaxed); }
    /// Goes up whenever a like changes.
    pub fn changes() -> u64 { CHANGES.load(Relaxed) }
}
