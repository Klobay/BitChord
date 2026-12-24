//! Songs saved to this computer: fetching them, the record of them, and the page that shows how it goes.
use crate::cfg;
use crate::icons::*;
use crate::parts::*;
use crate::state::*;
use crate::strings::*;
use audio::input::Web;
use bcore::model::*;
use bcore::sources::{self, Ceiling};
use bcore::stream;
use bcore::{log, Res};
use kit::*;
use std::collections::{HashMap, HashSet, VecDeque};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::Arc;
use std::time::{Duration, Instant};

const SONGS: &str = "downloads.json";
const RECORDS: &str = "collections.json";
const AT_ONCE: usize = 4;
const MOST: usize = 200;
/// The page of an album or playlist that was saved whole.
pub const SAVED_LIST: &str = "local:playlist:";

/// How a song that isn't saved yet is getting on.
#[derive(Clone, PartialEq, Debug)]
pub enum Track { Queued, Running(f32), Failed(String) }
/// The same for all of an album or playlist.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Whole { Waiting, Here, No }
/// An album or playlist that was asked for whole.
#[derive(Clone, PartialEq, Debug, Default, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Record { pub id: String, pub title: String, pub subtitle: String, pub thumb: Option<String>, pub playlist: bool, pub ids: Vec<String> }

#[derive(Clone, PartialEq, Debug)]
enum Step { Queued, Running(f32), Done, Failed(String) }
impl Step { fn settled(&self) -> bool { matches!(self, Step::Done | Step::Failed(_)) } }
#[derive(Clone)]
struct Entry { song: Song, step: Step, from: Option<String> }
/// What was asked for since the list was last cleared.
#[derive(Default)]
struct Session { items: Vec<Entry>, seen: u64, settled: u64, clock: u64 }
impl Session {
    fn tick(&mut self) -> u64 { self.clock += 1; self.clock }
    fn waiting(&self) -> usize { self.items.iter().filter(|i| !i.step.settled()).count() }
    fn done(&self) -> usize { self.items.iter().filter(|i| i.step == Step::Done).count() }
    fn failed(&self) -> usize { self.items.iter().filter(|i| matches!(i.step, Step::Failed(_))).count() }
    fn busy(&self) -> bool { self.waiting() > 0 }
    fn part(&self) -> f32 {
        if self.items.is_empty() { return 0.0 }
        let sum: f64 = self.items.iter().map(|i| match i.step { Step::Running(k) => k as f64, Step::Queued => 0.0, _ => 1.0 }).sum();
        (sum / self.items.len() as f64).clamp(0.0, 1.0) as f32
    }
    fn visible(&self) -> bool { !self.items.is_empty() && (self.busy() || self.seen < self.settled) }
    fn queued(&mut self, song: &Song, from: Option<&String>) {
        match self.items.iter_mut().find(|i| i.song.id == song.id) {
            Some(i) => { let from = from.or(i.from.as_ref()).cloned(); *i = Entry { song: song.clone(), step: Step::Queued, from } }
            None => self.items.push(Entry { song: song.clone(), step: Step::Queued, from: from.cloned() }),
        }
    }
    fn set(&mut self, id: &str, step: Step) {
        let Some(i) = self.items.iter_mut().find(|i| i.song.id == id) else { return };
        let settled = step.settled();
        i.step = step;
        if settled && !self.busy() { self.settled = self.tick() }
    }
    fn forget(&mut self, id: &str) {
        let n = self.items.len();
        self.items.retain(|i| i.song.id != id);
        if self.items.len() < n && !self.busy() { self.settled = self.tick() }
    }
}
struct Active { song: Song, track: Track, stop: Arc<AtomicBool> }

#[derive(Default)]
pub struct Downloads {
    /// What is on the disk, the newest first.
    pub songs: Vec<Song>,
    pub records: Vec<Record>,
    active: HashMap<String, Active>,
    line: VecDeque<String>,
    running: usize,
    asked: HashMap<String, HashSet<String>>,
    session: Session,
}
fn bare(id: &str) -> &str { id.strip_prefix("VL").unwrap_or(id) }
fn there(s: &Song) -> bool { s.local_path.as_ref().is_some_and(|p| std::fs::metadata(p).is_ok_and(|m| m.is_file() && m.len() > 0)) }
impl Downloads {
    pub fn read() -> Downloads {
        let d = Downloads { songs: cfg::read_json(SONGS).unwrap_or_default(), records: cfg::read_json(RECORDS).unwrap_or_default(), ..Downloads::default() };
        d.tell();
        d
    }
    fn tell(&self) { set_downloaded(self.songs.iter().map(|s| s.id.clone()).collect()) }
    fn keep(&self) { cfg::save_json(SONGS, &self.songs); self.tell() }
    fn keep_records(&self) { cfg::save_json(RECORDS, &self.records) }
    pub fn track(&self, id: &str) -> Option<&Track> { self.active.get(id).map(|a| &a.track) }
    /// How an album or playlist stands. `songs` are its songs, where they are known.
    pub fn whole(&self, id: &str, songs: Option<&[Song]>) -> Whole {
        let going = |s: &String| matches!(self.track(s), Some(Track::Queued | Track::Running(_)));
        if self.asked.get(id).is_some_and(|a| a.iter().any(going)) { return Whole::Waiting }
        if songs.is_some_and(|s| !s.is_empty() && s.iter().all(|s| is_downloaded(&s.id))) { Whole::Here } else { Whole::No }
    }
    /// The record a page was saved whole under.
    pub fn record_for(&self, page: &str) -> Option<String> {
        let id = page.strip_prefix(SAVED_LIST).filter(|i| !i.is_empty()).unwrap_or(page);
        self.records.iter().find(|r| r.id == id).map(|r| r.id.clone())
    }
    pub fn record(&self, page: &str) -> Option<&Record> { let id = page.strip_prefix(SAVED_LIST)?; self.records.iter().find(|r| r.id == id) }
    pub fn songs_of(&self, id: &str) -> Vec<Song> {
        let Some(r) = self.records.iter().find(|r| r.id == id) else { return vec![] };
        let by: HashMap<&String, &Song> = self.songs.iter().map(|s| (&s.id, s)).collect();
        r.ids.iter().filter_map(|i| by.get(i).map(|s| (*s).clone())).collect()
    }
    /// What there is here of a page that is also on the network.
    pub fn copy_of(&self, page: &str) -> Vec<Song> { self.records.iter().find(|r| bare(&r.id) == bare(page)).map(|r| self.songs_of(&r.id)).unwrap_or_default() }
    /// The albums and playlists there is something of, by name.
    pub fn releases(&self) -> Vec<&Record> {
        let mut all: Vec<&Record> = self.records.iter().filter(|r| r.ids.iter().any(|i| is_downloaded(i))).collect();
        all.sort_by_key(|r| r.title.to_lowercase());
        all
    }
    fn remember(&mut self, item: &BrowseItem, songs: &[Song]) {
        let old = self.records.iter().position(|r| r.id == item.id).map(|i| self.records.remove(i));
        let mut seen = HashSet::new();
        let had = old.as_ref().map(|o| o.ids.clone()).unwrap_or_default();
        self.records.push(Record {
            id: item.id.clone(), title: item.title.clone(), subtitle: item.subtitle.clone(), thumb: item.thumb.clone().or(old.and_then(|o| o.thumb)), playlist: item.kind == Kind::Playlist,
            ids: songs.iter().map(|s| s.id.clone()).chain(had).filter(|i| seen.insert(i.clone())).collect(),
        });
        self.keep_records();
    }
}

impl State {
    /// Forgets what was deleted by other means.
    pub fn check_downloads(&mut self) {
        let songs = self.downloads.songs.clone();
        self.tasks.run(move || songs.into_iter().filter(|s| !there(s)).map(|s| s.id).collect::<HashSet<_>>(), |st, gone| if !gone.is_empty() {
            log!("downloads: {} recorded files are gone", gone.len());
            st.downloads.songs.retain(|s| !gone.contains(&s.id));
            st.downloads_changed();
        });
    }
    fn downloads_changed(&mut self) {
        self.downloads.keep();
        self.show_local_again();
    }
    pub fn download(&mut self, songs: Vec<Song>) { self.download_all(songs, None) }
    /// Saves songs, and remembers the album or playlist they were asked for as.
    pub fn download_all(&mut self, songs: Vec<Song>, whole: Option<BrowseItem>) {
        let songs: Vec<Song> = songs.into_iter().filter(|s| !bcore::spotify::unresolved(s)).collect();
        if songs.is_empty() { return }
        let art = whole.as_ref().and_then(|w| w.thumb.clone());
        let songs: Vec<Song> = songs.into_iter().map(|s| Song { thumb: s.thumb.clone().filter(|t| !t.trim().is_empty()).or(art.clone()), ..s }).collect();
        if let Some(w) = &whole {
            self.downloads.remember(w, &songs);
            self.downloads.asked.insert(w.id.clone(), songs.iter().map(|s| s.id.clone()).collect());
        }
        let missing: Vec<Song> = songs.into_iter().filter(|s| !is_downloaded(&s.id)).collect();
        let said = if missing.is_empty() { tr(s::ALREADY_DOWNLOADED).to_string() } else { many(s::DOWNLOADING_SONG_COUNT, missing.len()) };
        for s in missing.into_iter().filter(|s| s.local_path.is_none()) { self.line_up(s, whole.as_ref().map(|w| &w.title)) }
        self.notify(said);
        self.more_downloads();
    }
    fn line_up(&mut self, song: Song, from: Option<&String>) {
        let d = &mut self.downloads;
        if song.id.trim().is_empty() || matches!(d.track(&song.id), Some(Track::Queued | Track::Running(_))) { return }
        d.session.queued(&song, from);
        d.line.push_back(song.id.clone());
        d.active.insert(song.id.clone(), Active { song, track: Track::Queued, stop: Default::default() });
    }
    fn more_downloads(&mut self) {
        while self.downloads.running < AT_ONCE {
            let Some(id) = self.downloads.line.pop_front() else { return };
            let Some(a) = self.downloads.active.get_mut(&id) else { continue };
            a.track = Track::Running(0.0);
            let (song, stop, tasks) = (a.song.clone(), a.stop.clone(), self.tasks.clone());
            self.downloads.running += 1;
            self.downloads.session.set(&id, Step::Running(0.0));
            self.tasks.run(move || {
                let mut told = Instant::now();
                let made = fetch(&song, &folder(), &stop, |k| if told.elapsed() > Duration::from_millis(150) {
                    told = Instant::now();
                    let (id, stop) = (song.id.clone(), stop.clone());
                    tasks.send(move |st| if !stop.load(Relaxed) {
                        if let Some(a) = st.downloads.active.get_mut(&id) { a.track = Track::Running(k) }
                        st.downloads.session.set(&id, Step::Running(k));
                    });
                });
                (made, song, stop)
            }, |st, (made, song, stop)| {
                // One that was cancelled has given up its place already.
                if !stop.load(Relaxed) {
                    st.downloads.running -= 1;
                    match made {
                        Ok(path) => {
                            st.downloads.active.remove(&song.id);
                            st.downloads.session.set(&song.id, Step::Done);
                            let d = &mut st.downloads.songs;
                            d.retain(|s| s.id != song.id);
                            d.insert(0, Song { local_uri: Some(uri(&path)), local_path: Some(path.to_string_lossy().into_owned()), ..song });
                            d.truncate(MOST);
                            st.downloads_changed();
                        }
                        Err(why) => {
                            log!("download of '{}' failed: {why}", song.title);
                            let why = if why.trim().is_empty() { "The download did not finish".into() } else { why };
                            if let Some(a) = st.downloads.active.get_mut(&song.id) { a.track = Track::Failed(why.clone()) }
                            st.downloads.session.set(&song.id, Step::Failed(why));
                        }
                    }
                }
                st.more_downloads();
            });
        }
    }
    pub fn cancel_download(&mut self, id: &str) { self.cancel_downloads(&[id.to_string()]) }
    fn cancel_downloads(&mut self, ids: &[String]) {
        let d = &mut self.downloads;
        d.line.retain(|i| !ids.contains(i));
        for id in ids {
            if let Some(a) = d.active.remove(id) {
                a.stop.store(true, Relaxed);
                if matches!(a.track, Track::Running(_)) { d.running -= 1 }
            }
            d.session.forget(id);
        }
        self.more_downloads();
    }
    /// A failure that was read is done with.
    pub fn dismiss_failure(&mut self, id: &str) { if matches!(self.downloads.track(id), Some(Track::Failed(_))) { self.downloads.active.remove(id); } }
    fn retry_download(&mut self, id: &str) {
        let Some(e) = self.downloads.session.items.iter().find(|i| i.song.id == id).cloned() else { return };
        self.line_up(e.song, e.from.as_ref());
        self.more_downloads();
    }
    pub fn delete_downloads(&mut self, ids: &HashSet<String>) {
        let (gone, left): (Vec<Song>, Vec<Song>) = std::mem::take(&mut self.downloads.songs).into_iter().partition(|s| ids.contains(&s.id));
        self.downloads.songs = left;
        for p in gone.iter().filter_map(|s| s.local_path.as_ref()) { if let Err(e) = std::fs::remove_file(p) { log!("could not delete {p}: {e}") } }
        self.downloads_changed();
    }
    pub fn delete_download(&mut self, id: &str) { self.delete_downloads(&HashSet::from([id.to_string()])) }
    /// Deletes an album or playlist, but not what another one here also has.
    pub fn delete_collection(&mut self, id: &str) {
        let Some(i) = self.downloads.records.iter().position(|r| r.id == id) else { return };
        let gone = self.downloads.records.remove(i);
        self.downloads.keep_records();
        let others: HashSet<&String> = self.downloads.records.iter().flat_map(|r| &r.ids).collect();
        let ids = gone.ids.iter().filter(|i| !others.contains(i)).cloned().collect();
        self.delete_downloads(&ids);
        self.close_detail(&format!("{SAVED_LIST}{id}"));
    }
}

// ---- Fetching ----

fn home() -> PathBuf { std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).map(PathBuf::from).unwrap_or_else(|| ".".into()) }
pub fn music() -> [PathBuf; 2] { [home().join("Music"), home().join("Downloads")] }
fn folder() -> PathBuf { home().join("Music").join("BitChord") }
/// A path as an address.
pub fn uri(p: &Path) -> String {
    let p = p.to_string_lossy().replace('\\', "/");
    let parts: Vec<String> = p.split('/').enumerate().map(|(i, s)| if i == 0 && s.ends_with(':') { s.to_string() } else { bcore::text::encode(s) }).collect();
    format!("file://{}{}", if p.starts_with('/') { "" } else { "/" }, parts.join("/"))
}
fn file_name(s: &Song) -> String {
    let name: String = format!("{} - {}", s.artist, s.title).chars().map(|c| if "\\/:*?\"<>|".contains(c) || (c as u32) < 0x20 { '_' } else { c }).collect();
    let name: String = name.trim().chars().take(180).collect();
    if name.trim().is_empty() { s.id.clone() } else { name }
}
fn ending(codec: Option<&str>) -> &'static str {
    match codec.unwrap_or("") { "flac" => "flac", "wav" | "wave" => "wav", "mp3" => "mp3", "ogg" | "opus" => "ogg", "webm" => "webm", _ => "m4a" }
}
fn fetch(song: &Song, dir: &Path, stop: &Arc<AtomicBool>, mut on: impl FnMut(f32)) -> Res<PathBuf> {
    if song.local_path.is_some() { return Err("This track is already local".into()) }
    let bad = |e: std::io::Error| e.to_string();
    std::fs::create_dir_all(dir).map_err(bad)?;
    let mut tries = 0;
    loop {
        let s = sources::find(song, Some(Ceiling::named(&cfg::text("download_quality", "LOSSLESS"))), &[], true)?;
        if stop.load(Relaxed) { return Err("cancelled".into()) }
        let (name, end) = (file_name(song), ending(s.format.codec.as_deref()));
        let end = if s.pieces.is_some() && end != "flac" { "m4a" } else { end };
        let to = dir.join(format!("{name}.{end}"));
        if std::fs::metadata(&to).is_ok_and(|m| m.is_file() && m.len() > 0) { return Ok(to) }
        if s.pieces.is_some() {
            // It is put together from its beginning every time.
            let part = dir.join(format!(".{name}.{end}.part"));
            let mut out = std::io::BufWriter::new(std::fs::File::create(&part).map_err(bad)?);
            audio::pieces::save(&s, &mut out, stop, &mut on)?;
            out.into_inner().map_err(|e| e.to_string())?.sync_all().map_err(bad)?;
            std::fs::rename(&part, &to).map_err(bad)?;
            return Ok(to);
        }
        // Its length is part of the name, so what is left of one version is never joined to another.
        let whole = bcore::text::query(&s.url).into_iter().find(|q| q.0 == "clen").map_or(String::new(), |q| format!(".{}", q.1));
        let part = dir.join(format!(".{name}{whole}.{end}.part"));
        let got = (|| -> std::io::Result<()> {
            let mut out = std::fs::OpenOptions::new().create(true).append(true).open(&part)?;
            let mut at = out.metadata()?.len();
            let mut web = Web::open(&s.url, &s.headers, s.window, stop.clone())?;
            let len = web.size();
            if at > 0 {
                if len.is_some_and(|l| at <= l) { web.seek(SeekFrom::Start(at))?; } else { out.set_len(0)?; at = 0 }
            }
            let mut buf = vec![0; 64 << 10];
            loop {
                let n = web.read(&mut buf)?;
                if n == 0 { break }
                out.write_all(&buf[..n])?;
                at += n as u64;
                if let Some(l) = len.filter(|l| *l > 0) { on((at as f64 / l as f64).min(1.0) as f32) }
            }
            out.sync_all()
        })();
        match got {
            Ok(()) => {
                if !std::fs::metadata(&part).is_ok_and(|m| m.len() > 0) { return Err("Download failed: nothing was sent".into()) }
                std::fs::rename(&part, &to).map_err(bad)?;
                return Ok(to);
            }
            // Addresses run out; a new one goes on from the same place.
            Err(e) if tries < 2 && !stop.load(Relaxed) && s.source.as_deref() == Some("youtube") && e.to_string().contains(audio::input::REFUSED) => { tries += 1; stream::drop_address(&song.id) }
            Err(e) => {
                let e = e.to_string();
                return Err(if e.starts_with("HTTP") { format!("Download failed ({e})") } else { e });
            }
        }
    }
}

// ---- What shows it ----

/// A thin line filled as far as something has got.
fn bar(ui: &mut Ui, mods: M, k: f32) {
    let c = ui.theme.primary;
    ui.space(mods.fill_w().h(3.0).draw(move |d| {
        let y = d.h / 2.0;
        let line = |to: f32, c: Color| if to > 0.0 { d.line((y, y), ((d.w - y).min(to * d.w).max(y), y), 3.0, true, c) };
        line(1.0, c.a(0.18));
        line(k, c);
    }));
}
/// The ring in the top bar while something is being saved, until it has been looked at.
pub fn button(st: &mut State, ui: &mut Ui, side: f32) {
    let on = st.downloads.session.visible();
    let t = ui.theme;
    let still = ui.still;
    let s = &st.downloads.session;
    let (busy, failed) = (s.busy(), s.failed() > 0);
    let wide = ui.anim(if on { 1.0 } else { 0.0 }, if still { Spec::Snap } else if on { tween(260.0) } else { tween_after(220.0, 60.0) });
    let seen = ui.anim(if on { 1.0 } else { 0.0 }, if still { Spec::Snap } else if on { tween_after(160.0, 100.0) } else { tween(120.0) });
    let k = ui.anim(s.part(), tween(300.0));
    let tint = ui.anim_color(if failed { t.error } else { t.primary }, tween(220.0));
    if wide <= 0.0 { return }
    let c = ui.click_if(on);
    ui.stack(m().size2(side * wide, side).clip_box(), Al::CR, |ui| {
        ui.stack(m().offset(-side * (1.0 - wide) / 2.0, 0.0).req_size(side, side).alpha(seen).clip(CIRCLE).tap(&c), Al::C, |ui| {
            if busy {
                ui.space(m().size(26.0).draw(move |d| {
                    let w = 2.0 * d.dp;
                    let b = sk::Rect::new(w / 2.0, w / 2.0, d.w - w / 2.0, d.h - w / 2.0);
                    d.c.draw_arc(b, 0.0, 360.0, false, &stroke(tint.fade(0.22), w, false));
                    d.c.draw_arc(b, -90.0, 360.0 * k.max(0.02), false, &stroke(tint, w, true));
                }));
            }
            ui.icon_sized(if failed { &MD_ERROR_OUTLINE } else if busy { &MD_ARROW_DOWNWARD } else { &MD_DOWNLOAD_DONE }, if busy { 15.0 } else { 22.0 }, tint);
        });
    });
    if c.clicked { st.open(What::Downloads); }
}
fn summary(s: &Session) -> String {
    let (w, d, f) = (s.waiting(), s.done(), s.failed());
    let parts: Vec<String> = [(s::DOWNLOAD_WAITING_COUNT, w), (s::DOWNLOAD_DONE_COUNT, d), (s::DOWNLOAD_FAILED_COUNT, f)].into_iter().filter(|p| p.1 > 0).map(|p| many(p.0, p.1)).collect();
    if parts.is_empty() { tr(s::NOTHING_DOWNLOADING).into() } else if w > 0 || f > 0 { parts.join(" · ") } else { many(s::ALL_SONGS_DOWNLOADED, d) }
}
pub fn page(st: &mut State, ui: &mut Ui, id: u64, list: &Var<ListState>) {
    let t = ui.theme;
    let here = matches!(st.dest(), Dest::Page(i, _) if i == id);
    if here { let s = &mut st.downloads.session; if !s.busy() && s.seen < s.settled { s.seen = s.tick() } }
    let (top, bottom) = st.edges();
    let (busy, failed, part) = { let s = &st.downloads.session; (s.busy(), s.failed(), s.part()) };
    let items = st.downloads.session.items.clone();
    ui.list(m().fill(), list, col().pad(top, bottom), |ui, l| {
        l.item(ui, "header", |ui| { ui.col(m().fill_w(), Arr::Start, START, |ui| {
            ui.row(m().fill_w().pad4(20.0, 8.0, 8.0, 8.0), Arr::Start, MID, |ui| {
                let c = if failed > 0 && !busy { t.error } else { t.on_surface_variant };
                ui.text(m().weight(1.0), summary(&st.downloads.session), t.t.body_medium.c(c));
                if busy {
                    if text_button(ui, m(), tr(s::CANCEL_ALL), t.primary, true) { st.cancel_downloads(&items.iter().filter(|i| !i.step.settled()).map(|i| i.song.id.clone()).collect::<Vec<_>>()) }
                } else if text_button(ui, m(), tr(s::CLEAR), t.primary, true) {
                    st.downloads.session = Session::default();
                    if here { st.back() }
                }
            });
            if busy { bar(ui, m().pad2(20.0, 0.0), part); ui.gap_h(8.0) }
            crate::detail::divider(ui, 0.0, t.outline);
        }); });
        l.items(ui, items.len(), |i| &items[i].song.id, |ui, i| row(st, ui, &items[i]));
    });
}
fn row(st: &mut State, ui: &mut Ui, e: &Entry) {
    let t = ui.theme;
    let failed = if let Step::Failed(w) = &e.step { Some(w) } else { None };
    ui.row(m().fill_w().pad2(20.0, 8.0), Arr::Start, MID, |ui| {
        ui.stack(m().size(44.0), Al::C, |ui| {
            cover(ui, m().fill(), &e.song.art(ROW_ART), 44.0, 8.0);
            if e.step.settled() {
                ui.stack(m().fill().clip(r(8.0)).bg(BLACK.a(0.45)), Al::C, |ui| ui.icon_sized(if failed.is_some() { &MD_ERROR_OUTLINE } else { &MD_DOWNLOAD_DONE }, 20.0, if failed.is_some() { t.error } else { WHITE }));
            }
        });
        ui.gap_w(14.0);
        ui.col(m().weight(1.0), Arr::Start, START, |ui| {
            song_title(ui, m(), &e.song.title, e.song.explicit, t.t.title_medium.c(t.on_background));
            let by = e.song.artist.trim();
            let line = [Some(by), e.from.as_deref().map(str::trim).filter(|f| *f != by)].into_iter().flatten().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" · ");
            ui.text(m(), if line.is_empty() { tr(s::UNKNOWN_ARTIST).into() } else { line }, t.t.body_medium.one().c(t.on_surface_variant));
            ui.gap_h(4.0);
            let say = |ui: &mut Ui, s: &str, c: Color| { ui.text(m(), s, t.t.label_medium.lines(2).c(c)); };
            match &e.step {
                Step::Queued => say(ui, tr(s::QUEUED), t.on_surface_variant),
                Step::Running(k) => {
                    bar(ui, m(), *k);
                    ui.gap_h(3.0);
                    say(ui, &if *k > 0.0 { trf(s::DOWNLOADING_PROGRESS, &[&((k * 100.0) as i32)]) } else { tr(s::STARTING).into() }, t.on_surface_variant);
                }
                Step::Done => say(ui, tr(s::SAVED_TO_BITCHORD_FOLDER), t.on_surface_variant),
                Step::Failed(w) => say(ui, w, t.error),
            }
        });
        ui.gap_w(8.0);
        if failed.is_some() { if icon_button(ui, m(), &MD_REFRESH, 36.0, 20.0, t.on_surface_variant, true).clicked { st.retry_download(&e.song.id) } }
        else if !e.step.settled() { if icon_button(ui, m(), &MD_CLOSE, 36.0, 20.0, t.on_surface_variant, true).clicked { st.cancel_download(&e.song.id) } }
        else { ui.gap_w(36.0) }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    fn song(id: &str) -> Song { Song { id: id.into(), title: "A/B: C?".into(), artist: "D\"E".into(), ..Song::default() } }
    #[test]
    fn names_suit_a_disk() {
        assert_eq!(file_name(&song("x")), "D_E - A_B_ C_");
        assert_eq!(uri(Path::new("/a b/ü.m4a")), "file:///a%20b/%C3%BC.m4a");
        assert_eq!(uri(Path::new("C:\\a b\\c.m4a")), "file:///C:/a%20b/c.m4a");
    }
    #[test]
    fn the_ring_goes_once_looked_at() {
        let mut s = Session::default();
        assert!(!s.visible());
        s.queued(&song("a"), None);
        s.queued(&song("b"), Some(&"List".into()));
        s.set("a", Step::Running(0.5));
        assert!(s.visible() && s.busy() && (s.part() - 0.25).abs() < 1e-6);
        s.set("a", Step::Done);
        s.set("b", Step::Failed("no".into()));
        assert!(!s.busy() && s.visible() && s.part() == 1.0);
        s.seen = s.tick();
        assert!(!s.visible());
        s.queued(&song("b"), None);
        assert!(s.visible() && s.items[1].from.as_deref() == Some("List"));
    }
    #[test]
    fn an_album_asked_for_twice_is_one() {
        let mut d = Downloads { records: vec![Record { id: "MPRE1".into(), thumb: Some("t".into()), ids: vec!["a".into(), "b".into()], ..Record::default() }], ..Downloads::default() };
        d.records.push(Record { id: "VLPL1".into(), ids: vec!["z".into()], playlist: true, ..Record::default() });
        assert_eq!(d.record_for("local:playlist:MPRE1").as_deref(), Some("MPRE1"));
        assert_eq!(d.record_for("local:all"), None);
        d.songs = vec![song("z")];
        assert_eq!(d.copy_of("PL1").len(), 1);
    }
}
