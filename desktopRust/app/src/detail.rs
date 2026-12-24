//! Pages of artists, albums and playlists.
use crate::cfg;
use crate::clips;
use crate::home::room;
use crate::icons::*;
use crate::local::{self, FolderSort};
use crate::looks::Tint;
use crate::parts::*;
use crate::state::*;
use crate::strings::*;
use bcore::apple::{self, ArtistArt};
use bcore::model::*;
use bcore::yt;
use kit::*;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

pub const LOCAL_MUSIC: &str = "local:all";
pub const LOCAL_DOWNLOADS: &str = "local:downloads";
/// A folder on this computer, drawn unlike other lists.
pub fn is_folder(id: &str) -> bool { id == LOCAL_MUSIC || id == LOCAL_DOWNLOADS }
pub fn kind_of(id: &str, else_kind: Kind) -> Kind {
    if id.starts_with("UC") { Kind::Artist }
    else if ["MPREb", "VLOLAK", "OLAK"].iter().any(|p| id.starts_with(p)) { Kind::Album }
    else if ["VL", "PL"].iter().any(|p| id.starts_with(p)) || id.starts_with("local:playlist:") || id == LOCAL_DOWNLOADS { Kind::Playlist }
    else { else_kind }
}

#[derive(Clone)]
pub struct Detail {
    pub id: String,
    pub title: String,
    pub subtitle: String,
    pub thumb: Option<String>,
    pub kind: Kind,
    pub songs: Load<Rc<Vec<Song>>>,
    pub more: Option<String>,
    pub suggested: Rc<Vec<Song>>,
    pub library: Option<Saved>,
    pub about: Option<String>,
    pub subscribers: Option<String>,
    pub listeners: Option<String>,
    pub subscription: Option<Subscription>,
    pub sections: Rc<Vec<Shelf>>,
    pub apple: Option<Rc<ArtistArt>>,
    /// One of an artist's rows, shown whole over the page.
    pub shelf: Option<Rc<Shelf>>,
    pub searching: bool,
    pub query: Var<Edit>,
    /// Counts its changes, for telling one version of its songs from the next.
    pub version: u32,
    /// Work for this page goes on while it is here.
    pub held: Option<std::sync::Arc<()>>,
}
impl Detail {
    pub fn release(&self) -> bool { matches!(self.kind, Kind::Album | Kind::Playlist) && !is_folder(&self.id) }
    pub fn songs(&self) -> &[Song] { self.songs.get().map_or(&[], |s| s) }
}
fn with_art(songs: Vec<Song>, art: Option<&String>) -> Vec<Song> {
    songs.into_iter().map(|mut s| { if s.thumb.is_none() { s.thumb = art.cloned() } s }).collect()
}
/// What tells one row of a list from another: a playlist may hold a song twice.
fn entry_key(s: &Song) -> String { s.set_id.clone().or(s.entry_id.clone()).unwrap_or_else(|| s.id.clone()) }
fn listing(songs: Vec<Song>, art: Option<&String>) -> Load<Rc<Vec<Song>>> {
    if songs.is_empty() { Load::Failed(tr(s::NO_TRACKS_HERE).into()) } else { Load::Done(Rc::new(with_art(songs, art))) }
}

impl State {
    pub fn detail(&self) -> Option<&Detail> { match self.pages.last().map(|p| &p.what) { Some(What::Detail(d)) => Some(d), _ => None } }
    pub fn detail_mut(&mut self) -> Option<&mut Detail> { match self.pages.last_mut().map(|p| &mut p.what) { Some(What::Detail(d)) => Some(d), _ => None } }
    /// Changes every open page of `id`.
    pub fn each_detail(&mut self, id: &str, mut f: impl FnMut(&mut Detail)) {
        for p in &mut self.pages { if let What::Detail(d) = &mut p.what { if d.id == id { f(d); d.version += 1 } } }
    }
    pub fn has_detail(&self, id: &str) -> bool { self.pages.iter().any(|p| matches!(&p.what, What::Detail(d) if d.id == id)) }
    pub fn open_detail(&mut self, item: BrowseItem) {
        if self.detail().is_some_and(|d| d.id == item.id && d.songs.loading()) { return }
        let kind = if item.id.starts_with("spotify:") { Kind::Playlist } else { crate::local::kind_here(self, &item.id, item.kind) };
        let d = Detail {
            id: item.id.clone(), title: item.title.clone(), subtitle: item.subtitle.clone(), thumb: item.thumb.clone(), kind, songs: Load::Loading, more: None,
            suggested: Default::default(), library: None, about: None, subscribers: None, listeners: None, subscription: None, sections: Default::default(),
            apple: if kind == Kind::Artist { self.artist_art.get(&item.id).cloned().flatten() } else { None }, shelf: None, searching: false, query: Var::default(), version: 0, held: None,
        };
        self.open(What::Detail(Box::new(d)));
        if item.id.starts_with(bcore::spotify::PAGE) { self.load_spotify(item.id) }
        else if item.id.starts_with("local:") { self.load_local(&item.id) }
        else if kind == Kind::Artist { self.load_artist(item) }
        else { self.load_songs(item, kind) }
    }
    fn load_artist(&mut self, item: BrowseItem) {
        let id = item.id.clone();
        self.tasks.run(move || yt::artist_full(&id), move |st, r| {
            let mut titles = None;
            st.each_detail(&item.id, |d| match &r {
                Ok(a) => {
                    if titles.is_none() { titles = Some((apple::titles_of(a), a.name.clone().unwrap_or_else(|| d.title.clone()))) }
                    d.songs = listing(a.songs.clone(), item.thumb.as_ref().or(a.thumb.as_ref()));
                    d.sections = Rc::new(a.sections.clone());
                    if a.thumb.is_some() { d.thumb = a.thumb.clone() }
                    if let Some(n) = &a.name { d.title = n.clone() }
                    d.about = a.about.clone();
                    d.subscribers = a.subscribers.clone();
                    d.listeners = a.listeners.clone();
                    d.subscription = a.subscription.clone();
                }
                Err(e) => if d.songs.loading() { d.songs = Load::Failed(e.clone()) },
            });
            let Some((titles, name)) = titles else { return };
            if let Some(b) = r.ok().and_then(|a| top_release(&a.sections).and_then(|i| i.browse.clone())) { st.load_saved(&b) }
            if st.artist_art.contains_key(&item.id) { return }
            let id = item.id.clone();
            st.tasks.run(move || apple::artist_art(&name, &titles), move |st, r| if let Ok(a) = r {
                let a = a.map(Rc::new);
                st.each_detail(&id, |d| d.apple = a.clone());
                st.artist_art.insert(id, a);
            });
        });
    }
    fn load_songs(&mut self, item: BrowseItem, kind: Kind) {
        let id = item.id.clone();
        // What was saved of it shows until the rest has come, and stays when it doesn't.
        let mut kept = self.downloads.copy_of(&id);
        if !kept.is_empty() {
            let songs = Load::Done(Rc::new(std::mem::take(&mut kept)));
            self.each_detail(&id, |d| if d.songs.loading() { d.songs = songs.clone() });
            kept = songs.get().map(|s| s.to_vec()).unwrap_or_default();
        }
        self.tasks.run(move || yt::songs(&id), move |st, r| {
            let id = item.id.clone();
            let page = match r {
                Ok(p) => p,
                Err(e) => return st.each_detail(&id, |d| if d.songs.loading() { d.songs = Load::Failed(e.clone()) }),
            };
            if let Some(o) = page.owned { st.owned.insert(id.clone(), o); }
            let art = item.thumb.clone().or(page.header.as_ref().and_then(|h| h.thumb.clone()));
            st.each_detail(&id, |d| {
                if !d.songs.loading() && (kept.is_empty() || d.songs() != kept) { return }
                d.songs = listing(page.songs.clone(), art.as_ref());
                if let Some(h) = &page.header {
                    if item.title.trim().is_empty() { d.title = h.title.clone() }
                    if kind == Kind::Album && !h.subtitle.trim().is_empty() || item.subtitle.trim().is_empty() { d.subtitle = h.subtitle.clone() }
                }
                if art.is_some() { d.thumb = art.clone() }
                d.suggested = Rc::new(with_art(page.suggested.clone(), art.as_ref()));
                d.more = page.more.clone();
                d.library = page.library.clone();
                d.about = page.about.clone();
            });
            if page.songs.is_empty() { return }
            let suggest = kind == Kind::Playlist && page.suggested.is_empty() && page.owned.or(st.owned.get(&id).copied()) == Some(true);
            match page.more {
                Some(more) => st.later(150, move |st| st.fill_in(id, more, art, suggest)),
                None => if suggest { st.suggest_for(&id) },
            }
        });
    }
    /// The rest of a long list, part by part while its page is open.
    fn fill_in(&mut self, id: String, token: String, art: Option<String>, suggest: bool) {
        if !self.has_detail(&id) { return }
        self.tasks.run(move || {
            for wait in [0, 2, 5, 15] {
                std::thread::sleep(std::time::Duration::from_secs(wait));
                if let Ok(p) = yt::songs_more(&token) { return Some(p) }
            }
            None
        }, move |st, r| {
            let mut next = None;
            if let Some(p) = r {
                st.each_detail(&id, |d| {
                    let Some(now) = d.songs.get() else { return };
                    let mut known: HashSet<String> = now.iter().map(entry_key).collect();
                    let added: Vec<Song> = with_art(p.songs.iter().filter(|s| known.insert(entry_key(s))).cloned().collect(), art.as_ref());
                    let ids: HashSet<&String> = now.iter().chain(&added).map(|s| &s.id).collect();
                    let mut old: HashSet<&String> = d.suggested.iter().map(|s| &s.id).collect();
                    let new: Vec<Song> = with_art(p.suggested.iter().filter(|s| !ids.contains(&s.id) && old.insert(&s.id)).cloned().collect(), art.as_ref());
                    if added.is_empty() && new.is_empty() { return }
                    let all = now.iter().cloned().chain(added).collect();
                    let suggested = d.suggested.iter().cloned().chain(new).collect();
                    d.songs = Load::Done(Rc::new(all));
                    d.suggested = Rc::new(suggested);
                    d.more = p.more.clone();
                    next = p.more.clone();
                });
            }
            match next { Some(t) => st.fill_in(id, t, art, suggest), None => if suggest { st.suggest_for(&id) } }
        });
    }
    pub fn suggest_for(&mut self, id: &str) {
        let mut songs = None;
        self.each_detail(id, |d| if d.suggested.is_empty() { songs = d.songs.get().map(|s| (**s).clone()) });
        let Some(songs) = songs else { return };
        let id = id.to_string();
        self.tasks.run(move || apple::suggest::pick(&songs, |id| yt::radio(id, false).ok()), move |st, picks| if !picks.is_empty() {
            let picks = Rc::new(picks);
            st.each_detail(&id, |d| if d.suggested.is_empty() { d.suggested = picks.clone() });
        });
    }
    fn load_saved(&mut self, id: &str) {
        if self.saved.contains_key(id) { return }
        let id = id.to_string();
        let ask = id.clone();
        self.tasks.run(move || yt::library_state(&ask), move |st, r| if let Ok(Some(s)) = r { st.saved.insert(id, s); });
    }
    fn toggle_saved(&mut self, id: &str) {
        if !self.signed_in() { return }
        let Some(now) = self.saved.get(id).cloned() else { return };
        self.saved.insert(id.into(), Saved { saved: !now.saved, ..now.clone() });
        let id = id.to_string();
        self.tasks.run(move || (yt::save(&now.playlist, !now.saved), now), move |st, (r, was)| if r.is_ok() { st.load_library(false) } else { st.saved.insert(id, was); });
    }
    pub fn toggle_library(&mut self, id: &str) {
        if !self.signed_in() { return }
        let mut now = None;
        self.each_detail(id, |d| if let Some(l) = &mut d.library { if now.is_none() { now = Some(l.clone()) } l.saved = !now.as_ref().unwrap().saved });
        let Some(now) = now else { return };
        let id = id.to_string();
        self.tasks.run(move || (yt::save(&now.playlist, !now.saved), now), move |st, (r, was)| if r.is_ok() { st.load_library(false) } else {
            st.each_detail(&id, |d| if let Some(l) = &mut d.library { l.saved = was.saved })
        });
    }
    pub fn toggle_subscription(&mut self, id: &str) {
        if !self.signed_in() { return }
        let mut now = None;
        self.each_detail(id, |d| if let Some(l) = &mut d.subscription { if now.is_none() { now = Some(l.clone()) } l.on = !now.as_ref().unwrap().on });
        let Some(now) = now else { return };
        let id = id.to_string();
        self.tasks.run(move || (yt::subscribe(&now.channel, !now.on), now), move |st, (r, was)| if r.is_ok() { st.load_library(false) } else {
            st.each_detail(&id, |d| if let Some(l) = &mut d.subscription { l.on = was.on })
        });
    }
    pub fn add_suggested(&mut self, page: &str, song: &Song) {
        let taken = |st: &mut State, page: &str, id: &str| st.each_detail(page, |d| d.suggested = Rc::new(d.suggested.iter().filter(|s| s.id != id).cloned().collect()));
        if self.list_here(page).is_some() {
            self.add_here(&[page.to_string()].into(), std::slice::from_ref(song));
            return taken(self, page, &song.id);
        }
        if !self.signed_in() { return }
        let (page, song) = (page.to_string(), song.clone());
        let bare = page.strip_prefix("VL").unwrap_or(&page).to_string();
        self.tasks.run(move || (yt::add_to_playlist(&bare, std::slice::from_ref(&song.id)), song), move |st, (r, song)| if let Ok(ids) = r {
            st.load_library(false);
            taken(st, &page, &song.id);
            let set = ids.into_iter().find(|i| i.0 == song.id).map(|i| i.1);
            st.append_to(&page, &song, set);
        });
    }
    /// A song just added to a playlist, shown at the end of its page.
    pub fn append_to(&mut self, page: &str, song: &Song, set: Option<String>) {
        self.each_detail(page, |d| {
            let now: Vec<Song> = match &d.songs { Load::Done(s) => (**s).clone(), Load::Failed(e) if e == tr(s::NO_TRACKS_HERE) => vec![], _ => return };
            if now.iter().any(|s| s.id == song.id) { return }
            let new = Song { set_id: set.clone(), thumb: song.thumb.clone().or(d.thumb.clone()), ..song.clone() };
            d.songs = Load::Done(Rc::new(now.into_iter().chain([new]).collect()));
        });
    }
}

// ---- The order of songs ----

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum Sort { #[default] Default, TrackNumber, TitleAsc, TitleDesc, AddedAsc, AddedDesc }
impl Sort {
    pub const ALL: [(Sort, &str); 6] = [
        (Sort::Default, "DEFAULT"), (Sort::TrackNumber, "TRACK_NUMBER"), (Sort::TitleAsc, "TITLE_ASC"), (Sort::TitleDesc, "TITLE_DESC"),
        (Sort::AddedAsc, "DATE_ADDED_ASC"), (Sort::AddedDesc, "DATE_ADDED_DESC"),
    ];
    pub fn of(id: &str) -> Sort {
        let all: serde_json::Map<String, serde_json::Value> = cfg::json("detail_song_sorts").unwrap_or_default();
        all.get(id).and_then(|s| Sort::ALL.iter().find(|x| s.as_str() == Some(x.1))).map_or(Sort::Default, |x| x.0)
    }
    pub fn keep(self, id: &str) {
        let mut all: serde_json::Map<String, serde_json::Value> = cfg::json("detail_song_sorts").unwrap_or_default();
        all.shift_remove(id);
        all.insert(id.into(), Sort::ALL.iter().find(|s| s.0 == self).unwrap().1.into());
        let old = all.len().saturating_sub(200);
        cfg::set_json("detail_song_sorts", &all.into_iter().skip(old).collect::<serde_json::Map<_, _>>());
    }
    pub fn sorted(self, songs: &[Song]) -> Vec<Song> {
        let mut v = songs.to_vec();
        match self {
            Sort::Default => {}
            Sort::TrackNumber => if v.iter().any(|s| s.track_no.is_some()) { v.sort_by_key(|s| s.track_no.unwrap_or(i32::MAX)) },
            Sort::TitleAsc => v.sort_by_key(|s| s.title.to_lowercase()),
            Sort::TitleDesc => v.sort_by_key(|s| std::cmp::Reverse(s.title.to_lowercase())),
            Sort::AddedAsc => v.sort_by_key(|s| s.added.unwrap_or(i64::MAX)),
            Sort::AddedDesc => { v.reverse(); v.sort_by_key(|s| std::cmp::Reverse(s.added.unwrap_or(i64::MIN))) }
        }
        v
    }
}
pub fn matching(songs: &[Song], query: &str) -> Vec<usize> {
    let q = query.trim().to_lowercase();
    let has = |t: &str| t.to_lowercase().contains(&q);
    (0..songs.len()).filter(|i| q.is_empty() || { let s = &songs[*i]; has(&s.title) || has(&s.artist) || s.album.as_deref().is_some_and(has) }).collect()
}
/// An artist's newest release among their rows.
fn top_release(sections: &[Shelf]) -> Option<&Item> {
    let year = |i: &Item| {
        i.subtitle.split(|c: char| !c.is_alphanumeric() && c != '_').filter(|w| w.len() == 4 && (w.starts_with("19") || w.starts_with("20"))).find_map(|w| w.parse::<i32>().ok()).unwrap_or(0)
    };
    let mut best: Option<&Item> = None;
    for i in sections.iter().flat_map(|s| &s.items).filter(|i| i.browse.as_deref().is_some_and(|b| b.starts_with("MPRE"))) {
        if best.is_none_or(|b| year(i) > year(b)) { best = Some(i) }
    }
    best
}

// ---- The page ----

/// Everything a page is drawn from, worked out once for as long as it doesn't change.
struct Laid { songs: Rc<Vec<Song>>, numbers: HashMap<String, usize>, playtime: Option<String> }
fn playtime(songs: &[Song]) -> Option<String> {
    let min = songs.iter().map(Song::ms).sum::<i64>() / 60_000;
    match min {
        ..=0 => None,
        1..60 => Some(trf(s::MINUTES_SHORT, &[&min])),
        _ => Some(trf(s::HOURS_MINUTES_SHORT, &[&(min / 60), &(min % 60)])),
    }
}
fn capitals(s: &str) -> String {
    s.split(' ').map(|w| { let mut c = w.chars(); c.next().map_or(String::new(), |f| f.to_uppercase().chain(c).collect()) }).collect::<Vec<_>>().join(" ")
}
/// Who a page is by, and the line of small facts.
fn header_lines(d: &Detail, tracks: usize, playtime: Option<&str>) -> (String, String) {
    const KINDS: [&str; 9] = ["album", "single", "ep", "playlist", "artist", "podcast", "episode", "song", "video"];
    let parts: Vec<&str> = d.subtitle.split(['•', '·']).map(str::trim).filter(|p| !p.is_empty()).collect();
    let year = parts.iter().rev().find(|p| p.len() == 4 && p.bytes().all(|b| b.is_ascii_digit())).copied();
    let kind = parts.iter().find(|p| KINDS.contains(&&*p.to_lowercase())).copied();
    let credit = parts.iter().filter(|p| Some(**p) != year && Some(**p) != kind).copied().collect::<Vec<_>>().join(", ");
    let own = match d.kind { Kind::Album => Some(tr(s::ALBUM)), Kind::Playlist => Some(tr(s::PLAYLIST)), Kind::Artist => Some(tr(s::ARTIST)), Kind::Other => None };
    let own = if local::is_artist_group(&d.id) { Some(tr(s::ARTIST)) } else if d.id.starts_with("local:group:folder:") { Some(tr(s::FOLDER)) } else { own };
    let meta = [kind.or(own).map(capitals), year.map(String::from), (tracks > 0).then(|| capitals(&many(s::TRACK_COUNT_PLURAL, tracks))), playtime.map(String::from)];
    (credit, meta.into_iter().flatten().collect::<Vec<_>>().join(" · "))
}
const HEAD: f32 = GUTTER + 8.0;

impl State {
    /// Leaves the pages of something that is no more.
    pub fn close_detail(&mut self, id: &str) {
        while let Some(i) = self.pages.iter().rposition(|p| matches!(&p.what, What::Detail(d) if d.id == id)) {
            if i + 1 == self.pages.len() { self.back() } else { self.pages.remove(i); }
        }
    }
}
pub fn page(st: &mut State, ui: &mut Ui, id: u64, list: &Var<ListState>) {
    let Some(What::Detail(d)) = st.page(id).map(|p| p.what.clone()) else { return };
    let shelf = d.shelf.clone();
    let key = shelf.as_ref().map(|s| Rc::as_ptr(s) as usize);
    if st.reordering(&d.id) { let tint = tint_of(st, ui, &d); return crate::reorder::page(st, ui, tint) }
    // A row shown whole stays drawn while it fades.
    let held = ui.remember(|| None::<Rc<Shelf>>);
    if shelf.is_some() { held.set(shelf.clone()) }
    let tint = tint_of(st, ui, &d);
    ui.swap(key, m().fill(), Al::TL, |_, _| (Tr::fade(tween(220.0)), Tr::fade(tween(180.0))), |ui, k| match k {
        None => body(st, ui, &d, list, tint),
        Some(_) => if let Some(s) = held.get() { shelf_page(st, ui, &d, &s, tint) },
    });
}
fn tint_of(st: &mut State, ui: &mut Ui, d: &Detail) -> Tint {
    let a = d.apple.as_ref();
    let colors = a.and_then(|a| if cfg::DISABLE_ARTIST_VIDEO.on() { a.still_colors } else { Some(a.colors) });
    st.tint_with(ui, a.map(|a| a.hero.as_str()).or(d.thumb.as_deref()).unwrap_or(""), colors)
}
/// The colour the bars take over a page.
pub fn page_color(st: &mut State, ui: &mut Ui) -> Color {
    let back = ui.theme.background;
    match st.detail().filter(|d| !is_folder(&d.id) && d.kind != Kind::Other).map(|d| d.thumb.clone().unwrap_or_default()) {
        Some(url) => st.tint(ui, &url).background,
        None => back,
    }
}
fn body(st: &mut State, ui: &mut Ui, d: &Detail, list: &Var<ListState>, tint: Tint) {
    let artist = d.kind == Kind::Artist;
    let (top, bottom) = st.edges();
    let (w, h) = (room(ui), ui.h / ui.dp);
    let art_h = (w / 0.95).min(h * 0.6);
    let beside = !artist && w >= 860.0;
    let head_w = if beside { (w * 0.36).min(460.0) } else { 0.0 };
    let sleeve = (if beside { head_w - HEAD * 2.0 } else { w * 0.76 }).min(h * 0.5);
    let bleed = !beside && cfg::FULL_BLEED_DETAIL.on() && w <= h * 0.62;
    let sort = Sort::of(&d.id);
    let folder = is_folder(&d.id).then(|| FolderSort::of(&d.id));
    let laid = ui.remember_for((d.version, d.songs.get().map_or(0, |s| Rc::as_ptr(s) as usize), sort as u8, folder.map(|f| f as u8)), || {
        let raw = d.songs();
        // The numbers on the tracks themselves, unless they don't make sense as an order.
        let mut seen = HashSet::new();
        let tagged = !raw.is_empty() && raw.iter().all(|s| s.track_no.is_some_and(|n| n > 0 && seen.insert(n)));
        Rc::new(Laid {
            numbers: raw.iter().enumerate().map(|(i, s)| (s.id.clone(), if tagged { s.track_no.unwrap() as usize } else { i + 1 })).collect(),
            songs: Rc::new(match folder { Some(f) => f.sorted(raw), None => sort.sorted(raw) }), playtime: playtime(raw),
        })
    }).get();
    let songs = laid.songs.clone();
    let query = if d.searching { d.query.with(|e| e.text.clone()) } else { String::new() };
    let found = matching(&songs, &query);
    let queue: Vec<Song> = if found.len() == songs.len() { (*songs).clone() } else { found.iter().map(|i| songs[*i].clone()).collect() };
    let now = st.now_playing();
    let badge = !d.id.starts_with("local:");
    let look = || RowLook { tint: Some(tint.accent), sub: Some(tint.on_soft), now: Some(&now), search: true, badge, ..RowLook::default() };
    let found_yet = |s: &Song| (s.id.starts_with(bcore::spotify::PENDING), s.id.starts_with(bcore::spotify::MISSING));

    ui.stack(m().fill().bg(if artist { tint.wash } else { tint.background }), Al::TL, |ui| {
        if artist { backdrop(st, ui, d, tint, art_h, list) }
        if beside {
            let state = ui.list_state();
            ui.scroll(m().w(head_w).fill_h(), &state, |ui| { ui.col(m().fill_w().pad4(0.0, 0.0, 0.0, bottom), Arr::Start, START, |ui| {
                release_header(st, ui, d, tint, sleeve, false, &laid, top);
                if let Some(a) = d.about.as_ref().filter(|a| d.kind == Kind::Album && !a.trim().is_empty()) { about(ui, tr(s::ABOUT_ALBUM), Some(a), tint, HEAD, |_| {}, false) }
            }); });
        }
        ui.list(m().fill().pad4(head_w, 0.0, 0.0, 0.0), list, col().pad(0.0, bottom), |ui, l| {
            l.item(ui, "header", |ui| {
                if artist { artist_header(ui, d, tint, art_h) }
                else if beside { ui.gap_h(top) }
                else { release_header(st, ui, d, tint, sleeve, bleed, &laid, top) }
            });
            if d.searching { l.item(ui, "search", |ui| search_box(st, ui, d, tint)) }
            if artist && !songs.is_empty() { l.item(ui, "actions", |ui| artist_actions(st, ui, d, &songs)) }
            if let Some(i) = top_release(&d.sections).filter(|_| artist) { l.item(ui, "top-release", |ui| release_card(st, ui, i, tint)) }
            let stats = artist && (d.subscribers.is_some() || d.listeners.is_some());
            let words = d.about.as_ref().filter(|a| !a.trim().is_empty() && (artist || d.kind == Kind::Album));
            let about_item = |ui: &mut Ui, l: &mut List| if words.is_some() || stats {
                l.item(ui, "about", |ui| { ui.stack(m().fill_w().pad4(0.0, if artist { 28.0 } else { 0.0 }, 0.0, 0.0), Al::TL, |ui| {
                    about(ui, tr(if artist { s::ABOUT_ARTIST } else { s::ABOUT_ALBUM }), words, tint, if artist { GUTTER } else { GUTTER + 6.0 }, |ui| artist_stats(ui, d, tint), stats);
                }); });
            };
            if !artist && !beside { about_item(ui, l) }
            match &d.songs {
                Load::Loading => detail_skeleton(ui, l, artist, w - head_w),
                Load::Failed(e) => l.item(ui, "error", |ui| { message(ui, e, None); }),
                Load::Done(_) if artist => l.item(ui, "songs", |ui| {
                    heading(ui, tr(s::TOP_SONGS), tint, false);
                    let top: Vec<Song> = songs.iter().take(20).cloned().collect();
                    let cw = track_column(w);
                    shelf_row(ui, top.len().div_ceil(4), 12.0, None, |ui, c| { ui.col(m().w(cw), Arr::Start, START, |ui| for i in c * 4..(c * 4 + 4).min(top.len()) {
                        ui.key(i, |ui| match compact_song(ui, &top[i], tint, &now, badge) {
                            Did::Open => st.play_from(d, top.clone(), i, None),
                            Did::More => st.more_song(top[i].clone(), MenuFrom::Page),
                            Did::Nothing => {}
                        });
                    }); });
                }),
                Load::Done(raw) if folder.is_some() => {
                    let i = local::folder_items(st, ui, l, &d.id, raw, &queue, &query, tint, w - head_w, &now);
                    if let Some(i) = i { st.play_from(d, queue.clone(), i, None) }
                }
                Load::Done(_) => {
                    let numbered = d.kind == Kind::Album;
                    if found.is_empty() && !songs.is_empty() { l.item(ui, "no-matches", |ui| { message(ui, &trf(s::NOTHING_MATCHES, &[&query]), None); }) }
                    l.items(ui, found.len(), |i| (found[i], &songs[found[i]].id), |ui, i| {
                        let song = &queue[i];
                        let number = numbered.then(|| laid.numbers.get(&song.id).copied()).flatten();
                        let (waiting, missing) = found_yet(song);
                        let look = RowLook { number, waiting, missing, ..look() };
                        let did = if song.thumb.is_none() && !numbered { song_row(ui, m(), &Song { thumb: d.thumb.clone(), ..song.clone() }, look) } else { song_row(ui, m(), song, look) };
                        match did {
                            Did::Open => st.play_from(d, queue.clone(), i, None),
                            Did::More => { let s = with_album(d, song); st.more_song(s, MenuFrom::Page) }
                            Did::Nothing => {}
                        }
                        if i + 1 < found.len() { divider(ui, if number.is_some() { 56.0 } else { ROW_LINE }, tint.divider) }
                    });
                }
            }
            let have: HashSet<&String> = songs.iter().map(|s| &s.id).collect();
            let offered: Vec<Song> = d.suggested.iter().filter(|s| !have.contains(&s.id)).cloned().collect();
            let offered: Vec<Song> = matching(&offered, &query).into_iter().map(|i| offered[i].clone()).collect();
            if !offered.is_empty() {
                l.item(ui, "suggested", |ui| { heading(ui, tr(s::SUGGESTED), tint, false); });
                l.items(ui, offered.len(), |i| ("suggested", &offered[i].id), |ui, i| {
                    let song = &offered[i];
                    let (did, add) = suggested_row(ui, song, tint, &now, badge);
                    if add { st.add_suggested(&d.id, song) }
                    match did {
                        Did::Open => st.play_from(d, offered.clone(), i, None),
                        Did::More => { let s = with_album(d, song); st.more_song(s, MenuFrom::Page) }
                        Did::Nothing => {}
                    }
                    if i + 1 < offered.len() { divider(ui, ROW_LINE, tint.divider) }
                });
            }
            l.items(ui, d.sections.len(), |i| ("section", i), |ui, i| {
                let sh = &d.sections[i];
                ui.col(m().fill_w().pad4(0.0, 22.0, 0.0, 0.0), Arr::Start, START, |ui| {
                    if heading(ui, &sh.title, tint, sh.items.len() > 5) { if let Some(d) = st.detail_mut() { d.shelf = Some(Rc::new(sh.clone())) } }
                    shelf_row(ui, sh.items.len().min(5), 14.0, None, |ui, i| {
                        let item = &sh.items[i];
                        let did = section_card(ui, m().w(if item.is_video { 266.0 } else { CARD_W }), item, tint);
                        section_hit(st, d, item, did);
                    });
                });
            });
            if artist { about_item(ui, l) }
        });
        if folder.is_some() { local::choice_bar(st, ui, &d.id, &queue, top) }
    });
}
pub const ROW_LINE: f32 = GUTTER + 52.0 + 14.0;
pub fn divider(ui: &mut Ui, inset: f32, color: Color) { divider_in(ui, inset, 0.0, color) }
/// Half a dp of line, thinner than a pixel on plain displays and so fainter there.
pub fn divider_in(ui: &mut Ui, left: f32, right: f32, color: Color) {
    ui.space(m().fill_w().pad4(left, 0.0, right, 0.0).h(0.5).draw(move |d| d.line((0.0, 0.25 * d.dp), (d.w, 0.25 * d.dp), 0.5, false, color)));
}
fn with_album(d: &Detail, s: &Song) -> Song {
    if d.kind == Kind::Album && s.album.is_none() { Song { album: Some(d.title.clone()), ..s.clone() } } else { s.clone() }
}
impl State {
    fn play_from(&mut self, d: &Detail, songs: Vec<Song>, i: usize, shuffled: Option<bool>) {
        if songs.is_empty() { return }
        let songs = songs.iter().map(|s| Song { source: Some(d.title.clone()), source_type: Some(SourceType::Browse), source_id: Some(d.id.clone()), ..with_album(d, s) }).collect();
        self.play_songs(songs, i, shuffled);
    }
}
fn section_hit(st: &mut State, d: &Detail, item: &Item, did: Did) {
    match did {
        Did::Open => match (&item.browse, item.song()) {
            (None, Some(song)) => st.play_song(Song { source: Some(d.title.clone()), source_type: Some(SourceType::Browse), source_id: Some(d.id.clone()), ..song }),
            (Some(id), _) => st.open_detail(BrowseItem { kind: kind_of(id, Kind::Album), id: id.clone(), title: item.title.clone(), subtitle: item.subtitle.clone(), thumb: item.thumb.clone() }),
            _ => {}
        },
        Did::More => st.more_item(item),
        Did::Nothing => {}
    }
}
fn shelf_page(st: &mut State, ui: &mut Ui, d: &Detail, sh: &Shelf, tint: Tint) {
    let state = ui.list_state();
    let (top, bottom) = st.edges();
    let (cols, _) = grid(room(ui) - GUTTER * 2.0);
    ui.list(m().fill().bg(tint.background), &state, col().pad(top, bottom + 16.0).side(GUTTER), |ui, l| l.grid(ui, "cards", sh.items.len(), cols, 12.0, 20.0, |ui, i| {
        let did = section_card(ui, m().fill_w(), &sh.items[i], tint);
        section_hit(st, d, &sh.items[i], did);
    }));
}
fn heading(ui: &mut Ui, title: &str, tint: Tint, all: bool) -> bool {
    let t = ui.theme;
    let c = ui.click_if(all);
    ui.row(m().fill_w().pad4(GUTTER, 10.0, GUTTER, 8.0), Arr::Between, MID, |ui| {
        ui.text(m().weight_loose(1.0), title, t.t.headline_medium.c(tint.on));
        if all { ui.stack(m().tap(&c).pad4(12.0, 4.0, 0.0, 4.0), Al::TL, |ui| { ui.text(m(), tr(s::SHOW_ALL), t.t.title_small.no_wrap().c(tint.accent)); }); }
    });
    c.clicked
}
fn section_card(ui: &mut Ui, mods: M, item: &Item, tint: Tint) -> Did {
    if item.is_video { return video_card(ui, mods, item, false) }
    let t = ui.theme;
    let c = ui.click();
    ui.col(mods.tap(&c), Arr::Start, START, |ui| {
        ui.image(thumb_edge(m().fill_w().aspect(1.0).clip(r(10.0)), r(10.0), &t).bg(tint.elevated), &art(item.thumb.as_deref(), CARD_ART), CARD_W, Fit::Crop);
        ui.gap_h(8.0);
        ui.text(m(), item.title.as_str(), t.t.title_medium.one().c(tint.on));
        ui.text(m(), item.subtitle.as_str(), t.t.body_medium.one().c(tint.on_soft));
    });
    Did::of(&c)
}
fn compact_song(ui: &mut Ui, song: &Song, tint: Tint, now: &Now, badge: bool) -> Did {
    let t = ui.theme;
    let current = now.song.as_ref().is_some_and(|s| s.id == song.id);
    let c = ui.click();
    let mut did = Did::of(&c);
    let lifted = ui.lifting(c.id, (0.0, 0.0));
    ui.row(m().fill_w().tap(&c).pad2(0.0, 4.0), Arr::Start, MID, |ui| {
        ui.stack(track_size(48.0, song.is_video), Al::C, |ui| {
            ui.image(thumb_edge(m().fill().clip(r(7.0)), r(7.0), &t).bg(tint.elevated), &song.art(ROW_ART), 86.0, Fit::Crop);
            if current && now.playing { playing_bars(ui, m()) }
        });
        ui.gap_w(12.0);
        ui.col(m().weight(1.0), Arr::Start, START, |ui| {
            song_title(ui, m(), &song.title, song.explicit, t.t.title_medium.c(if current { tint.accent } else { tint.on }));
            ui.text(m(), song.artist.as_str(), t.t.body_medium.one().c(tint.on_soft));
        });
        if badge && is_downloaded(&song.id) { ui.gap_w(8.0); ui.icon_sized(&MD_DOWNLOAD_DONE, 16.0, tint.accent) }
        if !lifted { did = more_button(ui, m(), tint.on_soft, 20.0).or(did) }
    });
    did
}
fn suggested_row(ui: &mut Ui, song: &Song, tint: Tint, now: &Now, badge: bool) -> (Did, bool) {
    let t = ui.theme;
    let current = now.song.as_ref().is_some_and(|s| s.id == song.id);
    let (c, add) = (ui.click(), ui.click());
    let lifted = ui.lifting(c.id, (GUTTER, GUTTER));
    ui.row(m().fill_w().tap(&c).pad2(GUTTER, 4.0), Arr::Start, MID, |ui| {
        ui.stack(track_size(52.0, song.is_video), Al::C, |ui| {
            ui.image(thumb_edge(m().fill().clip(r(8.0)), r(8.0), &t).bg(tint.elevated), &song.art(ROW_ART), 93.0, Fit::Crop);
            if current && now.playing { playing_bars(ui, m()) }
        });
        ui.gap_w(14.0);
        ui.col(m().weight(1.0), Arr::Start, START, |ui| {
            song_title(ui, m(), &song.title, song.explicit, t.t.title_medium.c(if current { tint.accent } else { tint.on }));
            ui.gap_h(2.0);
            ui.text(m(), song.artist.as_str(), t.t.body_medium.one().c(tint.on_soft));
        });
        if badge && is_downloaded(&song.id) { ui.gap_w(8.0); ui.icon_sized(&MD_DOWNLOAD_DONE, 16.0, tint.accent) }
        if lifted { return }
        ui.gap_w(8.0);
        ui.stack(m().size(36.0).clip(CIRCLE).bg(tint.accent.a(0.16)).tap(&add), Al::C, |ui| ui.icon_sized(&MD_ADD, 20.0, tint.accent));
    });
    (Did::of(&c), add.clicked)
}

// ---- Albums and playlists ----

#[allow(clippy::too_many_arguments)]
fn release_header(st: &mut State, ui: &mut Ui, d: &Detail, tint: Tint, sleeve: f32, bleed: bool, laid: &Laid, top: f32) {
    let t = ui.theme;
    let (credit, meta) = header_lines(d, laid.songs.len(), laid.playtime.as_deref());
    let url = art(d.thumb.as_deref(), HEADER_ART);
    let bleed = bleed && d.thumb.is_some();
    let by = if credit.trim().is_empty() { laid.songs.first().map(|s| s.artist.as_str()).unwrap_or_default() } else { credit.as_str() };
    let clip = if d.kind == Kind::Album { st.album_clip(&d.id, &d.title, by) } else { None };
    ui.col(m().fill_w().pad4(0.0, if bleed { 0.0 } else { top }, 0.0, 18.0), Arr::Start, MID, |ui| {
        if bleed {
            let side = room(ui);
            // The picture runs on 44 under the title.
            ui.stack(m().fill_w().h(side - 44.0), Al::TL, |ui| {
                // Goes as the clip comes, so that what the clip fades into is the page and not this.
                let hidden = ui.remember(|| 0f32);
                ui.image(m().req_size(side, side).alpha(1.0 - hidden.get()).draw_with(|d, content| {
                    d.c.save_layer(&Default::default());
                    content();
                    let stops: Vec<(f32, Color)> = (0..=12).map(|i| { let t = i as f32 / 12.0; (0.58 + 0.42 * t, BLACK.a(1.0 - t * t * t * (t * (t * 6.0 - 15.0) + 10.0))) }).collect();
                    let mut p = vertical_at(&stops).paint(d.w, d.h, d.dp);
                    p.set_blend_mode(sk::BlendMode::DstIn);
                    d.c.draw_rect(d.rect(), &p);
                    d.c.restore();
                }).bg(tint.elevated), &url, side, Fit::Crop);
                hidden.set(clip.as_ref().map_or(0.0, |c| clips::show(st, ui, m().req_size(side, side), c, true, 0.42)));
            });
        } else {
            let edge = thumb_edge(m().size(sleeve).lift(18.0, r(12.0)).clip(r(12.0)), r(12.0), &t).bg(tint.elevated);
            ui.stack(edge, Al::TL, |ui| {
                let there = ui.image(m().fill().z(1.0), &url, sleeve, Fit::Crop);
                if !there && (d.thumb.is_none() || ui.images.failed(&url)) { placeholder(ui, m().fill(), placeholder_icon(d), tint.elevated, tint.on_soft) }
                if let Some(c) = &clip { clips::show(st, ui, m().fill().z(2.0), c, true, 0.0); }
            });
        }
        ui.gap_h(20.0);
        ui.text(m().pad2(HEAD, 0.0), d.title.as_str(), t.t.headline_medium.center().lines(2).c(tint.on));
        if !credit.trim().is_empty() {
            ui.gap_h(2.0);
            let who = laid.songs.first().filter(|_| !is_folder(&d.id)).and_then(|s| s.artist_id.clone().map(|id| (id, s.artist.clone())));
            let c = ui.click_if(who.is_some());
            ui.stack(m().pad2(HEAD, 0.0).clip(r(6.0)).tap(&c), Al::TL, |ui| { ui.text(m(), credit, t.t.title_large.w(400).sz(19.0).one().center().c(tint.on_soft)); });
            if let (true, Some((id, name))) = (c.clicked, who) { st.open_artist(Some(id), &name) }
        }
        if !meta.trim().is_empty() {
            ui.gap_h(4.0);
            ui.text(m().pad2(HEAD, 0.0), meta, t.t.label_medium.one().center().c(tint.on_soft));
        }
        if laid.songs.is_empty() { return }
        ui.gap_h(18.0);
        ui.row(m().max_w(420.0).fill_w().pad2(HEAD, 0.0), Arr::Gap(14.0), MID, |ui| {
            let all = || (*laid.songs).clone();
            if d.id.starts_with("local:") {
                if pill(ui, m().weight(1.0), &BC_PLAY, tr(s::PLAY), true) { st.play_from(d, all(), 0, Some(false)) }
                if pill(ui, m().weight(1.0), &BC_SHUFFLE, tr(s::SHUFFLE), false) { st.shuffle_from(d, all()) }
                return;
            }
            if round(ui, &BC_SHUFFLE, 50.0, true) { st.shuffle_from(d, all()) }
            if pill(ui, m().weight(1.0), &BC_PLAY, tr(s::PLAY), true) { st.play_from(d, all(), 0, Some(false)) }
            match d.library.as_ref().filter(|_| st.signed_in()) {
                Some(l) => if round(ui, if l.saved { &BC_CHECK } else { &BC_PLUS }, 50.0, true) { st.toggle_library(&d.id) },
                None => { round(ui, &BC_PLUS, 50.0, false); }
            }
        });
    });
}
impl State {
    fn shuffle_from(&mut self, d: &Detail, songs: Vec<Song>) {
        if songs.is_empty() { return }
        let i = bcore::text::random() as usize % songs.len();
        self.play_from(d, songs, i, Some(true));
    }
}
fn placeholder_icon(d: &Detail) -> &'static Icon {
    if d.id == LOCAL_DOWNLOADS { return &MD_DOWNLOAD }
    if d.id == LOCAL_MUSIC || d.id.starts_with("local:group:folder:") { return &MD_FOLDER }
    if local::is_artist_group(&d.id) { return &MD_PERSON }
    match d.kind { Kind::Album => &MD_ALBUM, Kind::Playlist => &MD_QUEUE_MUSIC, _ => &BC_MUSIC_NOTE }
}
/// A cover for what has none.
pub fn placeholder(ui: &mut Ui, mods: M, icon: &'static Icon, base: Color, tint: Color) {
    ui.stack(mods.bg(Brush::Linear(vec![(0.0, base.mix(tint, 0.16)), (1.0, base)], (0.0, 0.0), (1.0, 1.0))), Al::C, |ui| ui.icon(m().fill_wf(0.36).aspect(1.0), icon, tint.a(0.6)));
}
fn pill(ui: &mut Ui, mods: M, icon: &'static Icon, label: &str, filled: bool) -> bool {
    let t = ui.theme;
    let c = ui.click();
    let ink = if filled { BLACK } else { t.on_surface };
    let mods = mods.h(50.0).clip(CIRCLE).when(filled, |m| m.bg(WHITE)).when(!filled, |m| rim(m.bg(WHITE.a(0.07)), CIRCLE).border(1.0, WHITE.a(0.10), CIRCLE));
    ui.row(mods.tap(&c).pad2(24.0, 0.0), Arr::Center, MID, |ui| {
        ui.icon_sized(icon, 18.0, ink);
        ui.gap_w(8.0);
        ui.text(m(), label, t.t.title_medium.one().c(ink));
    });
    c.clicked
}
fn round(ui: &mut Ui, icon: &'static Icon, side: f32, on: bool) -> bool {
    let c = ui.click_if(on);
    let ink = ui.theme.on_surface;
    ui.stack(rim(m().size(side).alpha(if on { 1.0 } else { 0.38 }).clip(CIRCLE).bg(WHITE.a(0.07)), CIRCLE).border(1.0, WHITE.a(0.10), CIRCLE).tap(&c), Al::C, |ui| ui.icon_sized(icon, side * 0.44, ink));
    c.clicked
}
fn search_box(st: &mut State, ui: &mut Ui, d: &Detail, tint: Tint) {
    let t = ui.theme;
    let mut close = false;
    ui.row(m().fill_w().pad4(HEAD, 0.0, HEAD, 10.0).h(46.0).clip(r(12.0)).bg(t.surface.a(0.6)).border(0.5, WHITE.a(0.10), r(12.0)).pad2(12.0, 0.0), Arr::Start, MID, |ui| {
        ui.icon_sized(&BC_SEARCH, 18.0, tint.on_soft);
        ui.gap_w(10.0);
        let look = FieldLook { hint: tint.on_soft, caret: tint.accent, select: tint.accent.a(0.4), text: t.t.body_large.c(tint.on), ..field_look(&t, t.t.body_large) };
        let new = ui.changed(());
        let did = ui.field(m().weight(1.0), &d.query, tr(s::SEARCH_THIS_LIST), look);
        if new { ui.focus = did.id }
        if icon_button(ui, m(), &MD_CLOSE, 30.0, 17.0, tint.on_soft, true).clicked {
            if d.query.with(|e| e.text.is_empty()) { close = true } else { d.query.with(|e| e.set("")) }
        }
        if ui.focus == did.id && ui.take_key(Key::Escape).is_some() { close = true }
    });
    if close { st.search_detail(false) }
}
impl State {
    /// Opens or closes the search within the page's own list.
    pub fn search_detail(&mut self, on: bool) {
        let now = self.now;
        let Some(d) = self.detail_mut() else { return };
        d.searching = on;
        d.query.with(|e| e.set(""));
        if on { self.list().with(|l| l.go(1, -64.0, spring_px(1.0, 1500.0), now)) }
    }
    pub fn open_artist(&mut self, id: Option<String>, name: &str) {
        if let Some(id) = id { return self.open_detail(BrowseItem { id, title: name.into(), subtitle: tr(s::ARTIST).into(), thumb: None, kind: Kind::Artist }) }
        let name = name.to_string();
        self.tasks.run(move || (yt::artist_named(&name).ok().flatten(), name), |st, (id, name)| match id {
            Some(id) => st.open_artist(Some(id), &name),
            None => st.notify(trf(s::COULDNT_FIND, &[&name])),
        });
    }
    /// A page by its address, or by looking for its name where there is none.
    pub fn open_named(&mut self, id: Option<String>, name: &str, by: Option<&str>, kind: Kind, thumb: Option<String>) {
        if let Some(id) = id {
            let subtitle = by.map_or_else(|| tr(if kind == Kind::Artist { s::ARTIST } else { s::ALBUM }).to_string(), String::from);
            return self.open_detail(BrowseItem { id, title: name.into(), subtitle, thumb, kind });
        }
        let q = [Some(name), by].into_iter().flatten().collect::<Vec<_>>().join(" ");
        let (name, filter) = (name.to_string(), if kind == Kind::Artist { Filter::Artists } else { Filter::Albums });
        self.tasks.run(move || yt::search(&q, filter, false).ok().and_then(|r| r.rows.into_iter().find_map(|f| match f { Found::Browse(b) => Some(b), _ => None })), move |st, hit| match hit {
            Some(b) => st.open_detail(BrowseItem { thumb: b.thumb.or(thumb), kind, ..b }),
            None => st.notify(trf(s::COULDNT_FIND, &[&name])),
        });
    }
}

// ---- Artists ----

fn backdrop(st: &State, ui: &mut Ui, d: &Detail, tint: Tint, h: f32, list: &Var<ListState>) {
    let url = d.apple.as_ref().map_or_else(|| art(d.thumb.as_deref(), HEADER_ART), |a| a.hero.clone());
    let top = list.with(|l| if l.first == 0 { -l.offset / ui.dp } else { -h * 2.0 });
    let w = room(ui);
    ui.stack(m().fill().clip_box(), Al::TL, |ui| { ui.stack(m().fill_w().h(h).offset(0.0, top), Al::TL, |ui| {
        ui.image(m().fill().bg(tint.elevated), &url, w, Fit::Crop);
        let clip = clips::of_artist(d.apple.as_ref().and_then(|a| a.video.as_ref()));
        if let Some(c) = &clip { clips::show(st, ui, m().fill(), c, top > -h, 0.0); }
        // Not under a clip, whose foot would then be out of another picture.
        if !cfg::REDUCE_BLUR.on() && clip.is_none() {
            // Its foot goes out of focus. Blurred small, once, rather than whole in every frame.
            ui.image(m().fill().draw_with(|d, content| {
                d.c.save_layer(&Default::default());
                content();
                let mut p = vertical_at(&[(0.55, CLEAR), (0.85, BLACK)]).paint(d.w, d.h, d.dp);
                p.set_blend_mode(sk::BlendMode::DstIn);
                d.c.draw_rect(d.rect(), &p);
                d.c.restore();
            }), &soft_url(&url, 128, 3.0, 0.0), 128.0, Fit::Crop);
        }
        let k = tint.wash;
        ui.space(m().fill().bg(vertical_at(&[(0.45, k.a(0.0)), (0.65, k.a(0.30)), (0.82, k.a(0.72)), (0.94, k.a(0.95)), (1.0, k)])));
    }); });
}
fn artist_header(ui: &mut Ui, d: &Detail, tint: Tint, art_h: f32) {
    let t = ui.theme;
    ui.stack(m().fill_w(), Al::BC, |ui| {
        ui.gap_h(art_h + 44.0 - 64.0);
        let logo = d.apple.as_ref().and_then(|a| a.logo.clone().map(|l| (l, a.logo_aspect.clamp(0.4, 6.0))));
        let shown = logo.is_some_and(|(url, aspect)| {
            let h = (room(ui) * 0.82 / aspect).min(art_h * 0.30);
            let w = h * aspect;
            // Takes no room until it is there.
            if ui.images.get(&url, w).is_none() { return false }
            ui.image(m().pad4(0.0, 14.0, 0.0, 20.0).size2(w, h), &url, w, Fit::Inside)
        });
        if !shown { ui.text(m().pad4(HEAD, 14.0, HEAD, 7.0), d.title.as_str(), t.t.display_large.center().lines(2).c(tint.on)); }
    });
}
fn artist_actions(st: &mut State, ui: &mut Ui, d: &Detail, songs: &Rc<Vec<Song>>) {
    let color = d.apple.as_ref().and_then(|a| a.key_color).map_or(WHITE, argb);
    ui.col(m().fill_w(), Arr::Start, START, |ui| {
        ui.row(m().fill_w().pad2(HEAD, 0.0), Arr::GapAt(24.0, MID), MID, |ui| {
            if round(ui, &BC_SHUFFLE, 52.0, true) { st.shuffle_from(d, (**songs).clone()) }
            let c = ui.click();
            ui.space(m().size(70.0).clip(CIRCLE).tap(&c).draw(move |d| {
                // The triangle is cut out, so the page shows through.
                d.c.save_layer(&Default::default());
                d.circle(d.w / 2.0, d.h / 2.0, d.w / 2.0, color);
                let u = d.w * 0.56 / 24.0;
                let o = d.w * 0.22;
                let path = sk::Path::polygon(&[(o + 6.8 * u, o + 4.8 * u).into(), (o + 19.2 * u, o + 12.0 * u).into(), (o + 6.8 * u, o + 19.2 * u).into()], true, None, None);
                let mut p = stroke(BLACK, 2.0 * u, true);
                p.set_style(sk::PaintStyle::StrokeAndFill);
                p.set_blend_mode(sk::BlendMode::Clear);
                d.c.draw_path(&path, &p);
                d.c.restore();
            }));
            if c.clicked { st.play_from(d, (**songs).clone(), 0, Some(false)) }
            match d.subscription.as_ref().filter(|_| st.signed_in()) {
                Some(l) => if round(ui, if l.on { &MD_STAR } else { &MD_STAR_BORDER }, 52.0, true) { st.toggle_subscription(&d.id) },
                None => { round(ui, &MD_STAR_BORDER, 52.0, false); }
            }
        });
        ui.gap_h(22.0);
    });
}
fn release_card(st: &mut State, ui: &mut Ui, item: &Item, tint: Tint) {
    let t = ui.theme;
    let saved = item.browse.as_ref().filter(|_| st.signed_in()).and_then(|b| st.saved.get(b)).map(|s| s.saved);
    let (c, keep) = (ui.click(), ui.click());
    let (shape, inner) = (smooth(24.0), smooth(12.0));
    let kind = item.subtitle.to_lowercase();
    let label = if kind.contains("single") { s::RECENT_SINGLE } else if kind.split(|c: char| !c.is_alphanumeric()).any(|w| w == "ep") { s::RECENT_EP } else { s::RECENT_ALBUM };
    let mods = m().fill_w().pad4(GUTTER, 0.0, GUTTER, 22.0).clip(shape).bg(WHITE.a(0.07)).border(1.0, WHITE.a(0.10), shape);
    ui.row(mods.tap(&c).pad4(12.0, 12.0, if saved.is_some() { 19.0 } else { 12.0 }, 12.0), Arr::Start, MID, |ui| {
        ui.image(m().size(96.0).clip(inner).border(1.0, WHITE.a(0.215), inner).bg(tint.elevated), &art(item.thumb.as_deref(), CARD_ART), 96.0, Fit::Crop);
        ui.gap_w(12.0);
        ui.col(m().weight(1.0), Arr::Start, START, |ui| {
            let soft = tint.on.a(0.55);
            ui.text(m(), item.subtitle.as_str(), t.t.body_medium.one().c(soft));
            ui.text(m(), item.title.as_str(), t.t.title_large.lh(22.0).lines(2).c(tint.on));
            ui.text(m(), tr(label), t.t.body_medium.one().c(soft));
        });
        if let Some(on) = saved {
            ui.gap_w(10.0);
            ui.stack(m().size(32.0).clip(CIRCLE).bg(WHITE.a(0.07)).border(1.0, WHITE.a(0.10), CIRCLE).tap(&keep), Al::C, |ui| ui.icon_sized(if on { &MD_CHECK } else { &MD_ADD }, 17.0, t.on_surface));
        }
    });
    if keep.clicked { if let Some(b) = &item.browse { st.toggle_saved(b) } }
    else {
        match Did::of(&c) {
            Did::Open => if let Some(id) = &item.browse { st.open_detail(BrowseItem { id: id.clone(), title: item.title.clone(), subtitle: item.subtitle.clone(), thumb: item.thumb.clone(), kind: Kind::Album }) },
            Did::More => st.more_item(item),
            Did::Nothing => {}
        }
    }
}
fn artist_stats(ui: &mut Ui, d: &Detail, tint: Tint) {
    let t = ui.theme;
    ui.col(m().fill_w().pad4(GUTTER, 0.0, GUTTER, 12.0), Arr::Gap(6.0), START, |ui| {
        for (i, (icon, label, n)) in [(&MD_PERSON, s::SUBSCRIBERS, &d.subscribers), (&MD_GRAPHIC_EQ, s::MONTHLY_LISTENERS, &d.listeners)].into_iter().enumerate() {
            let Some(n) = n else { continue };
            let back = if cfg::LIQUID_GLASS.on() { rgb(0x121212).a(0.4) } else { t.surface.a(0.6) };
            ui.key(i, |ui| ui.row(rim(m().clip(CIRCLE).bg(back), CIRCLE).border(0.5, WHITE.a(0.10), CIRCLE).pad2(12.0, 6.0), Arr::Gap(6.0), MID, |ui| {
                ui.icon_sized(icon, 15.0, tint.on_soft);
                ui.text(m(), trf(label, &[&n.split(' ').next().unwrap()]), t.t.label_medium.c(tint.on_soft));
            }));
        }
    });
}
/// What there is to read about an album or artist: two lines until opened.
fn about(ui: &mut Ui, title: &str, text: Option<&String>, tint: Tint, side: f32, stats: impl FnOnce(&mut Ui), has_stats: bool) {
    let t = ui.theme;
    let open = ui.remember_for(text, || false);
    ui.col(m().fill_w(), Arr::Start, START, |ui| {
        ui.text(m().pad4(side, 2.0, side, 6.0), title, t.t.title_medium.c(tint.on));
        if let Some(words) = text {
            let style = t.t.body_large.w(500).c(tint.on_soft);
            let id = ui.id();
            let wide = ui.rect(id).map_or(400.0 * ui.dp, |b| b.2 - b.0);
            let all = ui.measure_text(words, style, wide).h;
            let two = ui.measure_text(words, style.lines(2), wide).h;
            let cut = all > two + 1.0;
            let h = ui.anim(if open.get() { all } else { two }, spring_px(1.0, 400.0)) / ui.dp;
            let c = ui.click_if(cut);
            ui.stack(m().fill_w().pad2(side, 0.0).tap(&c).h(h).clip_box().place(id), Al::TL, |ui| {
                ui.text(m().fill_w(), words.as_str(), if open.get() || h * ui.dp > two + 1.0 { style } else { style.lines(2) });
            });
            let more = ui.click_if(cut);
            if cut { ui.stack(m().pad2(side, 4.0).tap(&more), Al::TL, |ui| { ui.text(m(), tr(if open.get() { s::LESS } else { s::MORE }), t.t.label_large.c(tint.accent)); }); }
            if c.clicked || more.clicked { open.set(!open.get()) }
        }
        if has_stats {
            ui.gap_h(if text.is_some() { 12.0 } else { 4.0 });
            stats(ui);
        }
    });
}
