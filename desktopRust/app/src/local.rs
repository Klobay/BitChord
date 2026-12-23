//! Music kept on this computer: finding it, reading what it says of itself, and its pages.
use crate::cfg;
use crate::detail::{divider, kind_of, LOCAL_DOWNLOADS, LOCAL_MUSIC, ROW_LINE};
use crate::downloads::{music, uri, SAVED_LIST};
use crate::icons::*;
use crate::lists::LOCAL_LIST;
use crate::looks::Tint;
use crate::parts::*;
use crate::state::*;
use crate::strings::*;
use bcore::log;
use bcore::model::*;
use kit::*;
use notify::Watcher;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::mpsc::{channel, RecvTimeoutError};
use std::time::{Duration, UNIX_EPOCH};

const TAGS: &str = "tags.json";
const DEEP: usize = 4;
const GROUP: &str = "local:group:";

// ---- Finding it ----

/// What was read out of a file, so that it is read once for as long as it doesn't change.
#[derive(Clone, Default, serde::Serialize, serde::Deserialize)]
#[serde(default)]
struct Known { title: Option<String>, artist: Option<String>, album: Option<String>, track: Option<i32>, seconds: Option<u32>, cover: Option<String> }

fn covers() -> PathBuf { cfg::dir().join("covers") }
/// The picture inside a file of music, by the name it was put aside under.
pub fn cover(name: &str) -> Option<Vec<u8>> { std::fs::read(covers().join(name)).ok() }
fn is_music(p: &Path) -> bool {
    p.extension().and_then(|e| e.to_str()).is_some_and(|e| ["aac", "flac", "m4a", "mp3", "ogg", "wav", "webm"].contains(&&*e.to_ascii_lowercase()))
}
/// Whether a file sounds like a song rather than a ringtone or a voice note.
fn is_song(p: &Path, size: u64) -> bool {
    const NOT: [&str; 12] = ["/ringtones/", "/notifications/", "/alarms/", "/ui/", "/recordings/", "/voice recorder/", "voice note", "voicenote", "recording", "ringtone", "notification", "alarm"];
    let name = p.to_string_lossy().replace('\\', "/").to_lowercase();
    !name.ends_with(".wav") && size >= 240 << 10 && !NOT.iter().any(|n| name.contains(n))
}
pub fn chosen_folder() -> Option<PathBuf> { cfg::get("local_music_folder").filter(|f| !f.trim().is_empty()).map(PathBuf::from).filter(|p| p.is_dir()) }
fn roots() -> Vec<PathBuf> { chosen_folder().map_or_else(|| music().to_vec(), |f| vec![f]) }
fn walk(dir: &Path, deep: usize, out: &mut Vec<PathBuf>) {
    let Ok(all) = std::fs::read_dir(dir) else { return };
    for f in all.flatten() {
        let Ok(kind) = f.file_type() else { continue };
        let p = f.path();
        if kind.is_dir() { if deep > 1 { walk(&p, deep - 1, out) } } else if is_music(&p) && (kind.is_file() || p.is_file()) { out.push(p) }
    }
}
fn seconds(t: std::io::Result<std::time::SystemTime>) -> Option<i64> { t.ok()?.duration_since(UNIX_EPOCH).ok().map(|d| d.as_secs() as i64) }
/// Every song in the music folders. Files are opened only when they are new or have changed.
fn scan(strict: bool) -> Vec<Song> {
    let mut files = vec![];
    for r in roots() { walk(&r, DEEP, &mut files) }
    files.sort();
    files.dedup();
    let old: HashMap<String, Known> = cfg::read_json(TAGS).unwrap_or_default();
    let mut new = HashMap::new();
    let mut read = 0;
    let mut out: Vec<Song> = files.into_iter().filter_map(|p| {
        let meta = std::fs::metadata(&p).ok()?;
        if strict && !is_song(&p, meta.len()) { return None }
        let modified = seconds(meta.modified());
        let path = p.to_string_lossy().into_owned();
        let key = format!("{path}|{}|{}", meta.len(), modified.unwrap_or(0));
        let k = old.get(&key).cloned().unwrap_or_else(|| { read += 1; tags(&p) });
        new.insert(key, k.clone());
        let name = p.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        let (by, title) = name.split_once(" - ").filter(|n| !n.0.trim().is_empty() && !n.1.trim().is_empty()).map_or(("On This Computer", name.as_str()), |n| (n.0.trim(), n.1.trim()));
        let quality = match &*p.extension()?.to_string_lossy().to_ascii_lowercase() { "aac" | "m4a" => "AAC".into(), "webm" => "OPUS".into(), e => e.to_uppercase() };
        Some(Song {
            id: format!("local:{path}"), title: k.title.unwrap_or_else(|| title.into()), artist: k.artist.unwrap_or_else(|| by.into()), thumb: k.cover.map(|c| format!("cover:{c}")),
            duration: k.seconds.map(|s| format!("{}:{:02}", s / 60, s % 60)), album: k.album, track_no: k.track, local_uri: Some(uri(&p)), local_path: Some(path),
            added: seconds(meta.created()).or(modified), modified, quality: Some(quality), ..Song::default()
        })
    }).collect();
    out.sort_by_cached_key(|s| s.title.to_lowercase());
    if read > 0 || new.len() != old.len() { cfg::save_json(TAGS, &new) }
    log!("local music: {} songs, {read} newly read", out.len());
    out
}
fn tags(p: &Path) -> Known {
    let Some(t) = audio::tags::read(p) else { return Known::default() };
    let cover = t.cover.and_then(|bytes| {
        let mut h = std::hash::DefaultHasher::new();
        std::hash::Hash::hash(&bytes, &mut h);
        let name = format!("{:016x}", std::hash::Hasher::finish(&h));
        let to = covers().join(&name);
        if !to.exists() { std::fs::create_dir_all(covers()).ok()?; std::fs::write(to, bytes).ok()?; }
        Some(name)
    });
    Known { title: t.title, artist: t.artist, album: t.album, track: t.track.map(|n| n as i32), seconds: t.seconds, cover }
}
/// Looks again whenever a file of music comes, goes or changes.
fn watch(changed: impl Fn() -> bool + Send + 'static) {
    std::thread::Builder::new().name("music folders".into()).stack_size(256 << 10).spawn(move || {
        let (tx, rx) = channel();
        let Ok(mut w) = notify::recommended_watcher(move |e: notify::Result<notify::Event>| if e.is_ok_and(|e| !e.kind.is_access() && e.paths.iter().any(|p| is_music(p))) { let _ = tx.send(()); }) else { return };
        let mut any = false;
        for r in roots() { any |= w.watch(&r, notify::RecursiveMode::Recursive).is_ok() }
        if !any { return }
        loop {
            if rx.recv().is_err() { return }
            // A file being copied changes many times; once it is quiet will do.
            loop {
                match rx.recv_timeout(Duration::from_millis(1500)) { Ok(()) => {} Err(RecvTimeoutError::Timeout) => break, Err(_) => return }
            }
            if !changed() { return }
        }
    }).unwrap();
}

// ---- Their order, and what they group into ----

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum FolderSort { TitleAsc, TitleDesc, Added, Modified }
impl FolderSort {
    const ALL: [(FolderSort, &str, Str); 4] = [
        (FolderSort::TitleAsc, "TITLE_ASC", s::SORT_TITLE_ASCENDING), (FolderSort::TitleDesc, "TITLE_DESC", s::SORT_TITLE_DESCENDING),
        (FolderSort::Added, "DATE_ADDED", s::SORT_DATE_ADDED), (FolderSort::Modified, "DATE_MODIFIED", s::SORT_DATE_MODIFIED),
    ];
    fn key(page: &str) -> (&'static str, &'static str) { if page == LOCAL_DOWNLOADS { ("downloads_sort", "DATE_ADDED") } else { ("local_music_sort", "TITLE_ASC") } }
    pub fn of(page: &str) -> FolderSort {
        let (key, usual) = Self::key(page);
        let v = cfg::text(key, usual);
        Self::ALL.iter().find(|s| s.1 == v).map_or(FolderSort::TitleAsc, |s| s.0)
    }
    pub fn sorted(self, songs: &[Song]) -> Vec<Song> {
        let mut v = songs.to_vec();
        match self {
            FolderSort::TitleAsc => by_title(&mut v),
            FolderSort::TitleDesc => v.sort_by_cached_key(|s| std::cmp::Reverse(s.title.to_lowercase())),
            FolderSort::Added => { by_title(&mut v); v.sort_by_key(|s| std::cmp::Reverse(s.added.unwrap_or(i64::MIN))) }
            FolderSort::Modified => { by_title(&mut v); v.sort_by_key(|s| std::cmp::Reverse(s.modified.unwrap_or(i64::MIN))) }
        }
        v
    }
}
fn by_title(v: &mut [Song]) { v.sort_by_cached_key(|s| s.title.to_lowercase()) }
fn view_key(page: &str) -> &'static str { if page == LOCAL_DOWNLOADS { "downloaded_music_view_type" } else { "local_music_view_type" } }
pub fn in_grid(page: &str) -> bool { cfg::is(view_key(page), "GRID") }

/// An album, a playlist or an artist within one of the folders.
#[derive(Clone, PartialEq, Debug)]
pub struct Group { pub id: String, pub title: String, pub subtitle: String, pub thumb: Option<String>, pub kind: Kind, pub songs: Vec<Song>, saved: bool }
impl Group {
    fn item(&self) -> BrowseItem { BrowseItem { id: self.id.clone(), title: self.title.clone(), subtitle: self.subtitle.clone(), thumb: self.thumb.clone(), kind: self.kind } }
}
/// What a grouping's page names: its sort, the folder it is of, and its own name.
fn parse(id: &str) -> Option<(&str, String, &str)> {
    let mut p = id.strip_prefix(GROUP)?.splitn(3, ':');
    let (kind, folder, name) = (p.next()?, p.next().filter(|f| !f.is_empty())?, p.next()?);
    ["album", "artist", "folder"].contains(&kind).then(|| (kind, format!("local:{folder}"), name))
}
pub fn group_kind(id: &str) -> Option<Kind> { parse(id).map(|p| match p.0 { "album" => Kind::Album, "folder" => Kind::Playlist, _ => Kind::Other }) }
pub fn is_artist_group(id: &str) -> bool { parse(id).is_some_and(|p| p.0 == "artist") }
fn folder_of(s: &Song) -> Option<String> { let p = s.local_path.as_ref()?.replace('\\', "/"); p.rsplit_once('/').map(|p| p.0.to_string()).filter(|p| !p.is_empty()) }
/// The songs of a grouping, out of all in its folder.
fn songs_in(id: &str, all: &[Song]) -> Vec<Song> {
    let Some((kind, _, name)) = parse(id) else { return vec![] };
    let mut v: Vec<Song> = all.iter().filter(|s| match kind { "album" => s.album.as_deref() == Some(name), "folder" => folder_of(s).as_deref() == Some(name), _ => s.artist == name }).cloned().collect();
    if kind == "album" { in_album(&mut v) } else { by_title(&mut v) }
    v
}
fn in_album(v: &mut [Song]) { if v.iter().any(|s| s.track_no.is_some()) { v.sort_by_cached_key(|s| (s.track_no.unwrap_or(i32::MAX), s.title.to_lowercase())) } }
fn first_thumb(songs: &[Song]) -> Option<String> { songs.iter().find_map(|s| s.thumb.clone()) }
fn group(kind: &str, folder: &str, name: &str, mut songs: Vec<Song>) -> Group {
    let id = format!("{GROUP}{kind}:{}:{name}", folder.strip_prefix("local:").unwrap_or(folder));
    if kind == "album" {
        let (subtitle, thumb) = (songs.first().map(|s| s.artist.clone()).unwrap_or_default(), first_thumb(&songs));
        in_album(&mut songs);
        Group { id, title: name.into(), subtitle, thumb, kind: Kind::Album, songs, saved: false }
    } else {
        by_title(&mut songs);
        Group { id, title: name.into(), subtitle: String::new(), thumb: None, kind: Kind::Other, songs, saved: false }
    }
}
fn gather(songs: &[Song], by: impl Fn(&Song) -> Option<String>) -> Vec<(String, Vec<Song>)> {
    let mut at: HashMap<String, usize> = HashMap::new();
    let mut out: Vec<(String, Vec<Song>)> = vec![];
    for s in songs {
        let Some(k) = by(s) else { continue };
        let i = *at.entry(k.clone()).or_insert_with(|| { out.push((k, vec![])); out.len() - 1 });
        out[i].1.push(s.clone());
    }
    out
}
fn artists(folder: &str, songs: &[Song]) -> Vec<Group> {
    let mut v: Vec<Group> = gather(songs, |s| Some(s.artist.clone())).into_iter().map(|(n, s)| group("artist", folder, &n, s)).collect();
    v.sort_by_cached_key(|g| g.title.to_lowercase());
    v
}
/// What was saved whole, then what the files' own words group into. A name that was saved whole isn't shown twice.
fn albums(folder: &str, songs: &[Song], saved: Vec<Group>) -> Vec<Group> {
    let taken: HashSet<String> = saved.iter().map(|g| g.title.to_lowercase()).collect();
    let rest = gather(songs, |s| s.album.clone()).into_iter().filter(|g| !taken.contains(&g.0.to_lowercase())).map(|(n, s)| group("album", folder, &n, s));
    let mut v: Vec<Group> = saved.into_iter().chain(rest).collect();
    v.sort_by_cached_key(|g| (!g.saved, g.title.to_lowercase()));
    v
}
fn has(s: &Song, q: &str) -> bool { [Some(&s.title), Some(&s.artist), s.album.as_ref()].into_iter().flatten().any(|t| t.to_lowercase().contains(q)) }

// ---- Pages ----

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum Part { #[default] Songs, Artists, Albums }
/// What a folder's page is showing, kept while the app runs.
#[derive(Clone, Default)]
pub struct Folder { part: Part, chosen: HashSet<String>, groups: HashSet<String> }
impl Folder {
    pub fn choosing(&self) -> bool { !self.chosen.is_empty() }
    pub fn clear(&mut self) { self.chosen.clear(); self.groups.clear() }
    fn toggle(&mut self, id: &str) { if !self.chosen.remove(id) { self.chosen.insert(id.into()); } }
    fn toggle_group(&mut self, g: &Group, only_on: bool) {
        if !only_on && self.groups.remove(&g.id) { for s in &g.songs { self.chosen.remove(&s.id); } }
        else { self.groups.insert(g.id.clone()); self.chosen.extend(g.songs.iter().map(|s| s.id.clone())) }
    }
}
impl State {
    /// Looks through the music folders, and again whenever they change.
    pub fn find_local(&mut self) {
        self.local_run += 1;
        let run = self.local_run;
        self.scan_local();
        let tasks = self.tasks.clone();
        let live = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
        watch(move || {
            let (tasks, live2) = (tasks.clone(), live.clone());
            tasks.send(move |st| if st.local_run == run { st.scan_local() } else { live2.store(false, std::sync::atomic::Ordering::Relaxed) });
            live.load(std::sync::atomic::Ordering::Relaxed)
        });
    }
    fn scan_local(&mut self) {
        let strict = cfg::FILTER_NON_MUSIC.on();
        self.tasks.run(move || scan(strict), |st, songs| {
            st.local = Some(Rc::new(songs));
            st.show_local_again();
        });
    }
    /// What a page of this computer's holds. Nothing for other pages, and while the folders are still being looked through.
    fn local_page(&self, id: &str) -> Option<(Vec<Song>, Str)> {
        if id.starts_with(LOCAL_LIST) { return Some((self.list_here(id).map(|l| l.songs.clone()).unwrap_or_default(), s::OFFLINE_PLAYLIST_EMPTY)) }
        if let Some((_, folder, _)) = parse(id) { return self.local_page(&folder).map(|p| (songs_in(id, &p.0), s::NO_TRACKS_HERE)) }
        if let Some(r) = id.strip_prefix(SAVED_LIST) { return Some((self.downloads.songs_of(r), s::DOWNLOADED_PLAYLIST_EMPTY)) }
        match id {
            LOCAL_DOWNLOADS => Some((self.downloads.songs.clone(), s::NO_TRACKS_HERE)),
            LOCAL_MUSIC => self.local.as_ref().map(|l| ((**l).clone(), s::NO_LOCAL_AUDIO_FOUND)),
            _ => None,
        }
    }
    /// The songs of a page that is only on this computer.
    pub fn local_songs(&self, id: &str) -> Option<Vec<Song>> { id.starts_with("local:").then(|| self.local_page(id).map(|p| p.0).unwrap_or_default()) }
    pub fn load_local(&mut self, id: &str) {
        let Some((songs, empty)) = self.local_page(id) else { return };
        let list = self.list_here(id).map(|l| (l.title.clone(), l.songs.len()));
        let record = self.downloads.record(id).cloned();
        let named = parse(id).map(|(k, f, n)| group(k, &f, n, songs.clone()));
        let any = !songs.is_empty();
        let songs = if any { Load::Done(Rc::new(songs)) } else { Load::Failed(tr(empty).into()) };
        self.each_detail(id, |d| {
            if d.songs.get().map(|s| &**s) != songs.get().map(|s| &**s) || !any { d.songs = songs.clone() }
            if let Some((title, n)) = &list {
                d.title = title.clone();
                d.subtitle = trf(s::LOCAL_PLAYLIST_SUBTITLE, &[n]);
                d.thumb = d.songs.get().and_then(|s| first_thumb(s)).or(d.thumb.take());
            } else {
                if d.subtitle.trim().is_empty() { d.subtitle = record.as_ref().map(|r| r.subtitle.clone()).or(named.as_ref().map(|g| g.subtitle.clone())).unwrap_or_default() }
                d.thumb = d.thumb.take().or(record.as_ref().and_then(|r| r.thumb.clone())).or(named.as_ref().and_then(|g| g.thumb.clone()));
            }
        });
        if list.is_some() && any { self.suggest_for(id) }
    }
    /// Reads every open page of this computer's again.
    pub fn show_local_again(&mut self) {
        let ids: HashSet<String> = self.pages.iter().filter_map(|p| match &p.what { What::Detail(d) if d.id.starts_with("local:") => Some(d.id.clone()), _ => None }).collect();
        for id in ids { self.load_local(&id) }
    }
    /// The albums, playlists and lists of this computer, for the library.
    pub fn device_items(&self) -> Vec<Item> {
        let saved = self.downloads.releases().into_iter().map(|r| Item {
            title: r.title.clone(), subtitle: Some(&r.subtitle).filter(|s| !s.trim().is_empty()).map_or_else(|| tr(s::DOWNLOADED_PLAYLIST).into(), |s| s.clone()), thumb: r.thumb.clone(),
            browse: Some(format!("{SAVED_LIST}{}", r.id)), ..Item::default()
        });
        let own = self.lists_here.iter().map(|l| Item { title: l.title.clone(), subtitle: trf(s::LOCAL_PLAYLIST_SUBTITLE, &[&l.songs.len()]), thumb: first_thumb(&l.songs), browse: Some(l.browse()), ..Item::default() });
        saved.chain(own).collect()
    }
    /// Songs on this computer that match what was typed.
    pub fn kept_matching(&self, query: &str) -> Rc<Vec<Song>> {
        let q = query.trim().to_lowercase();
        if q.is_empty() { return Default::default() }
        let mut seen = HashSet::new();
        Rc::new(self.downloads.songs.iter().chain(self.local.iter().flat_map(|l| l.iter())).filter(|s| has(s, &q) && seen.insert(&s.id)).cloned().collect())
    }
    fn folder_saved(&self) -> Vec<Group> {
        self.downloads.releases().into_iter().map(|r| {
            let songs = self.downloads.songs_of(&r.id);
            let subtitle = if r.subtitle.trim().is_empty() && !r.playlist { songs.first().map(|s| s.artist.clone()).unwrap_or_default() } else { r.subtitle.clone() };
            Group { id: format!("{SAVED_LIST}{}", r.id), title: r.title.clone(), subtitle, thumb: r.thumb.clone().or(first_thumb(&songs)), kind: if r.playlist { Kind::Playlist } else { Kind::Album }, songs, saved: true }
        }).collect()
    }
}

/// What a folder's page has under its head. `songs` are in order and match what is looked for.
#[allow(clippy::too_many_arguments)]
pub fn folder_items(st: &mut State, ui: &mut Ui, l: &mut List, id: &str, all: &[Song], songs: &[Song], query: &str, tint: Tint, room: f32, now: &Now) -> Option<usize> {
    let mut f = st.folders.get(id).cloned().unwrap_or_default();
    let pick = id == LOCAL_DOWNLOADS;
    let mut play = None;
    l.item(ui, "folder-tabs", |ui| {
        let names = [tr(s::SONGS), tr(s::ARTISTS), tr(s::ALBUMS)];
        if let Some(i) = segments(ui, m().fill_w().pad4(GUTTER, 0.0, GUTTER, 14.0), room - GUTTER * 2.0, &names, f.part as usize, true, &[]) { f.part = [Part::Songs, Part::Artists, Part::Albums][i] }
    });
    let q = query.trim().to_lowercase();
    // Working out the groups takes a while with thousands of songs, so it is done when they change.
    let saved = if pick && f.part == Part::Albums { st.folder_saved() } else { vec![] };
    let sum = saved.iter().map(|g| g.songs.len()).sum::<usize>();
    let groups: Rc<Vec<Group>> = ui.remember_for((all.as_ptr() as usize, all.len(), f.part as u8, &q, saved.len(), sum), || {
        let v = match f.part { Part::Songs => vec![], Part::Artists => artists(id, all), Part::Albums => albums(id, all, saved) };
        Rc::new(v.into_iter().filter(|g| q.is_empty() || g.title.to_lowercase().contains(&q) || g.subtitle.to_lowercase().contains(&q)).collect())
    }).get();
    let n = if f.part == Part::Songs { songs.len() } else { groups.len() };
    if n == 0 {
        let said = if !q.is_empty() { trf(s::NOTHING_MATCHES, &[&query]) } else { tr(if f.part == Part::Albums { s::NO_LOCAL_ALBUMS } else { s::NO_TRACKS_HERE }).into() };
        l.item(ui, "folder-empty", |ui| { message(ui, &said, None); });
    }
    let was = f.choosing();
    let held = |ui: &Ui| ui.picked.as_ref().is_some_and(|p| p.held);
    let wide = in_grid(id);
    let (cols, w) = grid(room - GUTTER * 2.0);
    if f.part == Part::Songs {
        let mut on = |st: &mut State, ui: &mut Ui, i: usize, did: Did| match did {
            Did::Open if was => f.toggle(&songs[i].id),
            Did::Open => play = Some(i),
            Did::More(_) if pick && held(ui) => { f.chosen.insert(songs[i].id.clone()); }
            Did::More(at) => st.more_song(songs[i].clone(), at, MenuFrom::Page),
            Did::Nothing => {}
        };
        let chosen = if was { st.folders.get(id).map(|f| f.chosen.clone()).unwrap_or_default() } else { HashSet::new() };
        if wide {
            grid_rows(ui, l, songs.len(), cols, |i| (&songs[i].id, i), |ui, i| { let did = song_card(ui, &songs[i], w, tint, now, chosen.contains(&songs[i].id)); on(st, ui, i, did) });
        } else {
            l.items(ui, songs.len(), |i| ("song", &songs[i].id, i), |ui, i| {
                let look = RowLook { tint: Some(tint.accent), sub: Some(tint.on_soft), now: Some(now), search: true, badge: false, selected: chosen.contains(&songs[i].id), ..RowLook::default() };
                let did = song_row(ui, m(), &songs[i], look);
                on(st, ui, i, did);
                if i + 1 < songs.len() { divider(ui, ROW_LINE, tint.divider) }
            });
        }
    } else {
        let mut on = |st: &mut State, ui: &mut Ui, g: &Group, did: Did| match did {
            Did::Open if was && g.kind != Kind::Other => f.toggle_group(g, false),
            Did::Open => st.open_detail(g.item()),
            Did::More(_) if pick && held(ui) && g.kind != Kind::Other => f.toggle_group(g, true),
            Did::More(at) => st.menu = Some(Menu::Browse { item: g.item(), at, card: true }),
            Did::Nothing => {}
        };
        let chosen = if was { st.folders.get(id).map(|f| f.groups.clone()).unwrap_or_default() } else { HashSet::new() };
        if wide { grid_rows(ui, l, groups.len(), cols, |i| &groups[i].id, |ui, i| { let did = group_card(ui, &groups[i], w, tint, chosen.contains(&groups[i].id)); on(st, ui, &groups[i], did) }) }
        else {
            l.items(ui, groups.len(), |i| &groups[i].id, |ui, i| {
                let did = group_row(ui, &groups[i], tint, chosen.contains(&groups[i].id));
                on(st, ui, &groups[i], did);
                divider(ui, ROW_LINE, tint.divider);
            });
        }
    }
    st.folders.insert(id.into(), f);
    play
}
fn grid_rows<K: std::hash::Hash>(ui: &mut Ui, l: &mut List, n: usize, cols: usize, key: impl Fn(usize) -> K, mut f: impl FnMut(&mut Ui, usize)) {
    l.items(ui, n.div_ceil(cols), |r| ("grid", key(r * cols)), |ui, r| {
        ui.row(m().fill_w().pad4(GUTTER, 0.0, GUTTER, 16.0), Arr::Gap(12.0), START, |ui| for c in 0..cols {
            ui.stack(m().weight(1.0), Al::TL, |ui| if r * cols + c < n { ui.key(c, |ui| f(ui, r * cols + c)) });
        });
    });
}
fn chosen_back(ui: &Ui, on: bool) -> Color { if on { ui.theme.primary.a(0.14) } else { CLEAR } }
fn song_card(ui: &mut Ui, song: &Song, w: f32, tint: Tint, now: &Now, on: bool) -> Did {
    let t = ui.theme;
    let c = ui.click();
    let current = now.song.as_ref().is_some_and(|s| s.id == song.id);
    ui.col(m().fill_w().clip(r(12.0)).bg(chosen_back(ui, on)).tap(&c).pad(4.0), Arr::Start, START, |ui| {
        ui.stack(thumb_edge(m().fill_w().aspect(1.0).clip(r(12.0)), r(12.0), &t), Al::C, |ui| {
            crate::detail::placeholder(ui, m().fill(), &BC_MUSIC_NOTE, t.surface_variant, t.on_surface_variant);
            if song.thumb.is_some() { ui.image(m().fill(), &song.art(CARD_ART), w, Fit::Crop); }
            if current && now.playing { playing_bars(ui, m()) } else if current { ui.icon_sized(&MD_GRAPHIC_EQ, 28.0, tint.accent) }
        });
        ui.gap_h(8.0);
        song_title(ui, m(), &song.title, song.explicit, t.t.title_medium.c(if current { tint.accent } else { tint.on }));
        ui.text(m(), if song.artist.trim().is_empty() { tr(s::UNKNOWN_ARTIST) } else { &song.artist }, t.t.body_small.one().c(tint.on_soft));
    });
    Did::of(&c)
}
fn face(ui: &mut Ui, mods: M, g: &Group, px: f32) {
    let t = ui.theme;
    let art = first_thumb(&g.songs);
    ui.stack(thumb_edge(mods.clip(CIRCLE), CIRCLE, &t), Al::C, |ui| {
        icon_ground(ui, &MD_PERSON, 0.5);
        if let Some(a) = art { ui.image(m().fill(), &bcore::model::art(Some(&a), CARD_ART), px, Fit::Crop); }
    });
}
fn icon_ground(ui: &mut Ui, icon: &'static Icon, part: f32) {
    let t = ui.theme;
    ui.stack(m().fill().bg(Brush::Linear(vec![(0.0, t.surface_variant.mix(t.on_surface_variant, 0.16)), (1.0, t.surface_variant)], (0.0, 0.0), (1.0, 1.0))), Al::C, |ui| ui.icon(m().fill_wf(part).aspect(1.0), icon, t.on_surface_variant.a(0.6)));
}
fn sleeve(ui: &mut Ui, mods: M, g: &Group, px: f32, corner: f32, size: u32, part: f32) {
    let t = ui.theme;
    ui.stack(thumb_edge(mods.clip(r(corner)), r(corner), &t), Al::C, |ui| {
        icon_ground(ui, if g.kind == Kind::Playlist { &MD_QUEUE_MUSIC } else { &MD_ALBUM }, part);
        if let Some(a) = &g.thumb { ui.image(m().fill(), &bcore::model::art(Some(a), size), px, Fit::Crop); }
    });
}
fn about(g: &Group) -> String {
    let n = many(s::SONG_COUNT_PLURAL, g.songs.len());
    match g.kind {
        Kind::Other => n,
        Kind::Playlist => format!("{} · {n}", tr(s::PLAYLIST)),
        _ if !g.subtitle.trim().is_empty() && g.subtitle != g.title => format!("{} · {n}", g.subtitle),
        _ => n,
    }
}
fn group_card(ui: &mut Ui, g: &Group, w: f32, tint: Tint, on: bool) -> Did {
    let t = ui.theme;
    let c = ui.click();
    let who = g.kind == Kind::Other;
    ui.col(m().fill_w().clip(r(12.0)).bg(chosen_back(ui, on)).tap(&c).pad(4.0), Arr::Start, if who { MID } else { START }, |ui| {
        if who { face(ui, m().fill_wf(0.88).aspect(1.0), g, w) } else { sleeve(ui, m().fill_w().aspect(1.0), g, w, 12.0, CARD_ART, 0.36) }
        ui.gap_h(8.0);
        let style = |s: TS| if who { s.one().center() } else { s.one() };
        ui.text(m(), g.title.as_str(), style(t.t.title_medium).c(tint.on));
        ui.text(m(), about(g), style(t.t.body_small).c(tint.on_soft));
    });
    Did::of(&c)
}
fn group_row(ui: &mut Ui, g: &Group, tint: Tint, on: bool) -> Did {
    let t = ui.theme;
    let c = ui.click();
    ui.lifting(c.id, (GUTTER, GUTTER));
    ui.row(m().fill_w().bg(chosen_back(ui, on)).tap(&c).pad2(GUTTER, 8.0), Arr::Start, MID, |ui| {
        if g.kind == Kind::Other { face(ui, m().size(52.0), g, 52.0) } else { sleeve(ui, m().size(52.0), g, 52.0, 8.0, ROW_ART, 0.46) }
        ui.gap_w(16.0);
        ui.col(m().weight(1.0), Arr::Gap(2.0), START, |ui| {
            ui.text(m(), g.title.as_str(), t.t.title_medium.one().c(tint.on));
            ui.text(m(), about(g), t.t.body_medium.one().c(tint.on_soft));
        });
        if on { ui.icon_sized(&MD_CHECK_CIRCLE, 22.0, t.primary) } else { ui.icon_sized(&BC_CHEVRON_RIGHT, 16.0, tint.on_soft) }
    });
    Did::of(&c)
}
/// What can be done with the songs that were chosen, over the top of the page.
pub fn choice_bar(st: &mut State, ui: &mut Ui, id: &str, songs: &[Song], top: f32) {
    let Some(f) = st.folders.get(id).filter(|f| f.choosing()) else { return };
    let t = ui.theme;
    let n = f.chosen.len();
    let all = !songs.is_empty() && songs.iter().all(|s| f.chosen.contains(&s.id));
    let ink = if t.dark { WHITE } else { t.primary };
    const RED: Color = rgb(0xFF453A);
    ui.row(m().at(Al::TC).pad4(GUTTER, top, GUTTER, 0.0).fill_w().h(48.0).lift(10.0, r(14.0)).bg_in(t.surface_variant, r(14.0)).block().pad2(4.0, 0.0), Arr::Start, MID, |ui| {
        if icon_button(ui, m(), &MD_CHECK, 48.0, 20.0, ink, !all).clicked { if let Some(f) = st.folders.get_mut(id) { f.chosen = songs.iter().map(|s| s.id.clone()).collect() } }
        ui.text(m().weight(1.0), format!("{n} {}", tr(s::SELECTED)), t.t.title_small.c(if t.dark { WHITE } else { t.on_surface_variant }));
        let c = ui.click();
        ui.row(m().min_h(40.0).clip(CIRCLE).tap(&c).pad2(12.0, 8.0), Arr::Gap(4.0), MID, |ui| {
            ui.icon_sized(&MD_DELETE, 18.0, RED);
            ui.text(m(), tr(s::DELETE), t.t.label_large.c(RED));
        });
        if c.clicked { if let Some(f) = st.folders.get_mut(id) { let ids = std::mem::take(&mut f.chosen); f.clear(); st.delete_downloads(&ids) } }
        if text_button(ui, m(), tr(s::CANCEL), t.primary, true) { if let Some(f) = st.folders.get_mut(id) { f.clear() } }
    });
}
/// How a folder's songs are laid out, and their order.
pub fn folder_menu(st: &mut State, ui: &mut Ui, open: &mut bool) {
    let Some(id) = st.detail().map(|d| d.id.clone()) else { return };
    let t = ui.theme;
    let wide = in_grid(&id);
    if crate::menus::choice(ui, tr(if wide { s::SWITCH_TO_LIST_VIEW } else { s::SWITCH_TO_GRID_VIEW }), false, Some(if wide { &BC_LIST_VIEW } else { &BC_GRID_VIEW })) {
        cfg::set(view_key(&id), if wide { "LIST" } else { "GRID" });
        *open = false;
    }
    ui.space(m().fill_w().pad2(0.0, 4.0).h(0.5).bg(t.outline_variant().a(0.5)));
    let now = FolderSort::of(&id);
    for (x, name, label) in FolderSort::ALL {
        if crate::menus::choice(ui, tr(label), now == x, None) { cfg::set(FolderSort::key(&id).0, name); *open = false }
    }
}
/// What a page's kind is when its name alone says so.
pub fn kind_here(st: &State, id: &str, other: Kind) -> Kind {
    if matches!(id, "local:all" | "local:downloads") { return Kind::Other }
    if id.starts_with(LOCAL_LIST) { return Kind::Playlist }
    if let Some(r) = st.downloads.record(id) { return if r.playlist { Kind::Playlist } else { Kind::Album } }
    group_kind(id).unwrap_or_else(|| kind_of(id, other))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn song(id: &str, title: &str, artist: &str, album: Option<&str>, n: Option<i32>) -> Song {
        Song { id: id.into(), title: title.into(), artist: artist.into(), album: album.map(String::from), track_no: n, ..Song::default() }
    }
    #[test]
    fn songs_group_by_what_they_say() {
        let all = [song("1", "b", "X", Some("One: Two"), Some(2)), song("2", "a", "X", Some("One: Two"), Some(1)), song("3", "c", "y", None, None)];
        let g = albums(LOCAL_MUSIC, &all, vec![]);
        assert_eq!((g.len(), g[0].id.as_str(), g[0].songs[0].id.as_str()), (1, "local:group:album:all:One: Two", "2"));
        assert_eq!(songs_in(&g[0].id, &all), g[0].songs);
        assert_eq!(group_kind(&g[0].id), Some(Kind::Album));
        let who = artists(LOCAL_MUSIC, &all);
        assert_eq!(who.iter().map(|g| g.title.as_str()).collect::<Vec<_>>(), ["X", "y"]);
        assert!(is_artist_group(&who[0].id));
        let saved = Group { id: "local:playlist:M".into(), title: "one: two".into(), subtitle: String::new(), thumb: None, kind: Kind::Album, songs: vec![], saved: true };
        assert_eq!(albums(LOCAL_MUSIC, &all, vec![saved]).len(), 1);
    }
    #[test]
    fn ringtones_are_not_songs() {
        assert!(is_song(Path::new("/m/a.mp3"), 1 << 20));
        assert!(!is_song(Path::new("/m/a.mp3"), 1000) && !is_song(Path::new("C:\\m\\Ringtones\\a.mp3"), 1 << 20) && !is_song(Path::new("/m/a.wav"), 1 << 20));
    }
}
