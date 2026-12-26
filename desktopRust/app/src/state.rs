//! Everything the app holds while it runs, and how it gets there.
use bcore::Held as _;
use crate::cfg;
use crate::looks::Looks;
use crate::parts::{Did, Now};
use crate::player::Player;
use crate::strings::*;
use crate::tasks::{Inbox, Tasks};
use bcore::model::*;
use bcore::picks::{self, MoodOf, Pick, PickKind, Stored};
use bcore::yt;
use kit::*;
use std::collections::{HashMap, HashSet};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::rc::Rc;
use std::time::{Duration, Instant};

pub const HOME: usize = 0;
pub const EXPLORE: usize = 1;
pub const RADIO: usize = 2;
pub const LIBRARY: usize = 3;
pub const SEARCH: usize = 4;

/// A page opened over a tab.
#[derive(Clone)]
pub struct Page { pub id: u64, pub what: What, pub list: Var<ListState>, pub deep: usize }
#[derive(Clone)]
pub enum What {
    Mood(Mood, Load<Rc<Vec<Shelf>>>),
    Moods,
    ShowAll(Rc<Shelf>),
    History,
    Downloads,
    Detail(Box<crate::detail::Detail>),
    Settings(crate::settings::Set),
    Replay,
    Spotify,
}
/// What the window shows, for telling pages apart.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Dest { Tab(usize), Page(u64, usize) }

#[derive(Clone)]
pub struct Notice { pub id: u64, pub text: String }
/// Something the pointer asked for a menu of, and where.
#[derive(Clone)]
pub enum Menu {
    Song { song: Song, from: MenuFrom },
    Browse { item: BrowseItem, card: bool },
    LibrarySort, SongSort, FolderSort,
}
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum MenuFrom { Page, Player, Queue, History }

#[derive(Clone, PartialEq, Debug, serde::Serialize, serde::Deserialize)]
pub struct PastSearch { pub id: String, pub title: String, pub subtitle: String, pub thumb: Option<String>, pub kind: Kind, #[serde(default)] pub track: bool }

#[derive(Default)]
pub struct Find {
    pub edit: Var<Edit>,
    pub filter: usize,
    /// Nothing until something was looked for.
    pub results: Option<Load<Rc<yt::Results>>>,
    pub more: bool,
    pub typing: bool,
    pub suggestions: Vec<String>,
    pub ahead: Rc<Vec<Found>>,
    pub past: Vec<PastSearch>,
    pub focus: bool,
    pub library: bool,
    pub run: u64,
}

pub struct State {
    pub accounts: crate::accounts::Accounts,
    /// Something begun in the sign-in window, done once it is back in its place.
    pub accounts_wait: Option<Box<dyn FnOnce(&mut State)>>,
    pub update: Option<bcore::update::Update>,
    pub outside: crate::desk::Outside,
    pub together: bcore::party::Together,
    /// What the party was like when last looked at.
    pub party: std::sync::Arc<bcore::party::Party>,
    pub sources: crate::sources::Sources,
    pub clips: crate::clips::Clips,
    pub spotify: crate::spotify::Library,
    pub importing: Option<crate::spotify::Importing>,
    pub sync: crate::party::Sync,
    pub jam: crate::party::Jam,
    pub told: crate::scrobble::Told,
    pub history_told: crate::history::History,
    pub replay: crate::replay::Replay,
    pub tasks: Tasks,
    pub inbox: Inbox,
    pub now: f64,
    pub tab: usize,
    pub pages: Vec<Page>,
    pub gone: Vec<(Page, f64)>,
    next_page: u64,
    pub lists: [Var<ListState>; 5],
    pub wide: bool,
    pub caption: f32,
    pub looks: Looks,
    pub player: Player,
    pub phones: crate::phones::Phones,
    pub full: crate::now::Full,
    pub words: crate::lyrics::Words,
    pub mix_view: crate::mixview::MixView,
    pub best: crate::now::Best,
    pub account: Option<Account>,

    pub home: Load<Rc<Vec<Shelf>>>,
    /// Home's shelves in the order they came, for arranging them.
    pub home_natural: Rc<Vec<SectionPref>>,
    home_more: Option<String>,
    home_seen: HashSet<String>,
    home_run: u64,
    pub home_growing: bool,
    pub recents_loading: bool,
    pub mood_seed: u64,
    pub chips: Rc<Vec<Chip>>,
    pub chip: Option<Chip>,
    pub chip_feed: Load<Rc<Vec<Shelf>>>,
    chip_more: Option<String>,
    chip_seen: HashSet<String>,
    chip_run: u64,
    pub picks: Option<Rc<Vec<Pick>>>,
    pub picks_loading: bool,
    picks_slot: Option<String>,
    picks_run: u64,
    picks_wait: Option<(Option<Stored>, u64)>,

    pub explore: Load<Rc<Vec<MoodSection>>>,
    explore_run: u64,
    pub mixes: Load<Rc<Vec<(Item, String)>>>,
    mixes_for: Option<String>,
    pub library: Load<Rc<Library>>,
    library_for: Option<String>,
    pub history: Load<Rc<Vec<Song>>>,
    /// Counts the times something was heard, so only the last of them has the lists of it fetched again.
    heard_run: u64,
    /// When they last were, and whether the window was in front then.
    heard_at: Option<Instant>,
    in_front: bool,
    pub find: Find,
    pub playlists: Rc<Vec<Playlist>>,
    pub playlists_loading: bool,
    pub owned: HashMap<String, bool>,
    pub saved: HashMap<String, Saved>,
    pub artist_art: HashMap<String, Option<Rc<bcore::apple::ArtistArt>>>,

    pub notice: Option<Notice>,
    pub menu: Option<Menu>,
    /// Pages made by things opened quickly one after another: only the last counts.
    pub asked_play: u64,

    pub up: Option<crate::menus::Up>,
    pub sleep: crate::menus::Sleep,
    pub prompts: Vec<crate::prompts::Prompt>,
    pub asked: Option<crate::asks::Asked>,
    /// What is looked for in Settings.
    pub settings_find: Var<Edit>,
    pub reorder: Option<crate::reorder::Reorder>,
    pub lists_here: Vec<crate::lists::LocalList>,
    pub owner_asked: HashSet<String>,
    pub downloads: crate::downloads::Downloads,
    /// The music on this computer, once its folders were looked through.
    pub local: Option<Rc<Vec<Song>>>,
    pub local_run: u64,
    pub folders: HashMap<String, crate::local::Folder>,
}
impl State {
    pub fn new(waker: Waker) -> State {
        let (tasks, inbox) = Tasks::new(waker);
        crate::sources::begin();
        let player = Player::new(&tasks);
        let t = tasks.clone();
        let together = bcore::party::Together::new(crate::party::keep(), move || t.send(|st| st.party_came()));
        let mut st = State {
            spotify: Default::default(), importing: None, accounts: Default::default(), accounts_wait: None, update: None, outside: Default::default(), together, party: Default::default(), sync: Default::default(), jam: Default::default(), sources: Default::default(), clips: Default::default(), told: Default::default(), history_told: Default::default(), replay: Default::default(),
            full: Default::default(), words: Default::default(), mix_view: Default::default(), best: Default::default(), tasks, inbox, now: 0.0, tab: HOME, pages: vec![], gone: vec![], next_page: 1, lists: Default::default(), wide: true, caption: 0.0,
            looks: Looks::default(), player, phones: Default::default(), account: None,
            home: Load::Loading, home_natural: Default::default(), home_more: None, home_seen: HashSet::new(), home_run: 0, home_growing: false, recents_loading: false,
            mood_seed: bcore::text::random(), chips: Default::default(), chip: None, chip_feed: Load::Loading, chip_more: None, chip_seen: HashSet::new(),
            chip_run: 0, picks: None, picks_loading: false, picks_slot: None, picks_run: 0, picks_wait: None,
            explore: Load::Loading, explore_run: 0, mixes: Load::Loading, mixes_for: None, library: Load::Loading, library_for: None, history: Load::Loading, heard_run: 0, heard_at: None, in_front: true,
            find: Find::default(), playlists: Default::default(), playlists_loading: false, owned: HashMap::new(), saved: HashMap::new(), artist_art: HashMap::new(), notice: None, menu: None, asked_play: 0, up: None, sleep: Default::default(), prompts: vec![], asked: None, settings_find: Var::default(), reorder: None, lists_here: crate::lists::read(), owner_asked: HashSet::new(),
            downloads: crate::downloads::Downloads::read(), local: None, local_run: 0, folders: HashMap::new(),
        };
        st.find.past = cfg::read_json("searches.json").unwrap_or_default();
        st
    }
    pub fn signed_in(&self) -> bool { yt::client::signed_in() }
    /// Who pages are for: changes with the account and the channel.
    pub fn listener(&self) -> Option<String> { yt::client::identity() }
    pub fn now_playing(&self) -> Now { Now { song: self.player.song().cloned(), playing: self.player.playing } }
    /// Takes in what other threads finished.
    pub fn settle(&mut self) -> bool {
        let all = self.inbox.ready();
        let any = !all.is_empty();
        // One that goes wrong takes none of the others with it.
        for f in all { let _ = catch_unwind(AssertUnwindSafe(|| f(self))); }
        self.look_after_sound();
        any
    }
    pub fn later(&mut self, ms: u64, f: impl FnOnce(&mut State) + 'static) { self.inbox.later(ms, f) }
    pub fn start(&mut self) {
        crate::menus::load_likes();
        self.check_downloads();
        self.find_local();
        self.start_desk();
        self.tasks.run(|| bcore::update::look(env!("BITCHORD_VERSION")), |st, u| st.update = u);
        self.start_replay();
        self.start_accounts();
        self.start_phones();
        self.look_for_discord();
        self.load_home();
        self.load_picks();
        self.load_account();
        self.load_playlists();
    }

    // ---- Moving about ----

    pub fn dest(&self) -> Dest { self.pages.last().map_or(Dest::Tab(self.tab), |p| Dest::Page(p.id, p.deep)) }
    pub fn page(&self, id: u64) -> Option<&Page> { self.pages.iter().chain(self.gone.iter().map(|g| &g.0)).find(|p| p.id == id) }
    pub fn page_mut(&mut self, id: u64) -> Option<&mut Page> { self.pages.iter_mut().chain(self.gone.iter_mut().map(|g| &mut g.0)).find(|p| p.id == id) }
    pub fn open(&mut self, what: What) -> u64 {
        let id = self.next_page;
        self.next_page += 1;
        self.pages.push(Page { id, what, list: Var::new(ListState::default()), deep: self.pages.len() + 1 });
        id
    }
    fn drop_pages(&mut self, keep: usize) {
        let now = self.now;
        self.reorder = None;
        for p in &self.pages[keep..] { if let What::Detail(d) = &p.what { if let Some(f) = self.folders.get_mut(&d.id) { f.clear() } } }
        self.gone.extend(self.pages.drain(keep..).map(|p| (p, now)));
    }
    pub fn can_go_back(&self) -> bool { !self.pages.is_empty() || self.tab != HOME }
    pub fn back(&mut self) {
        if self.pages.is_empty() { self.tab = HOME } else { self.drop_pages(self.pages.len() - 1) }
    }
    pub fn select_tab(&mut self, tab: usize) {
        self.drop_pages(0);
        if tab == HOME && self.tab != HOME { self.freshen_history() }
        self.tab = tab;
        if tab == SEARCH {
            self.type_query("");
            self.find.edit.with(|e| e.set(""));
            self.find.focus = true;
        }
    }
    /// The list the window shows now.
    pub fn list(&self) -> Var<ListState> { self.pages.last().map_or_else(|| self.lists[self.tab].clone(), |p| p.list.clone()) }
    pub fn to_top(&mut self) {
        let now = self.now;
        self.list().with(|l| {
            if l.first > 20 { l.jump(20, 0.0) }
            l.go(0, 0.0, if cfg::REDUCE_ANIMATION.on() { Spec::Snap } else { tween(500.0) }, now)
        });
    }
    pub fn notify(&mut self, text: impl Into<String>) {
        let id = self.notice.as_ref().map_or(1, |n| n.id + 1);
        self.notice = Some(Notice { id, text: text.into() });
        self.later(3000, move |st| if st.notice.as_ref().is_some_and(|n| n.id == id) { st.notice = None });
    }

    // ---- What clicking does ----

    pub fn hit(&mut self, did: Did, item: &Item, source: &str, kind: SourceType, id: Option<String>) {
        match did {
            Did::Nothing => {}
            Did::Open => match item.song() {
                Some(song) => self.play_song(Song { source: Some(source.into()), source_type: Some(kind), source_id: id, ..song }),
                None => self.open_item(item),
            },
            Did::More => self.more_item(item),
        }
    }
    pub fn open_item(&mut self, item: &Item) {
        let Some(id) = item.browse.clone() else { return };
        self.open_detail(BrowseItem { kind: crate::detail::kind_of(&id, Kind::Other), id, title: item.title.clone(), subtitle: item.subtitle.clone(), thumb: item.thumb.clone() });
    }
    pub fn more_item(&mut self, item: &Item) {
        if let Some(song) = item.song() { return self.more_song(song, MenuFrom::Page) }
        let Some(id) = item.browse.clone() else { return };
        let kind = crate::detail::kind_of(&id, Kind::Other);
        self.menu = Some(Menu::Browse { item: BrowseItem { kind, id, title: item.title.clone(), subtitle: item.subtitle.clone(), thumb: item.thumb.clone() }, card: true });
    }
    pub fn more_song(&mut self, song: Song, from: MenuFrom) { self.menu = Some(Menu::Song { song, from }) }
    pub fn play_pick(&mut self, p: &Pick, label: &str) {
        if p.kind == PickKind::LatestRelease {
            if let Some(id) = p.browse.clone() {
                return self.open_detail(BrowseItem { id, title: p.title.clone(), subtitle: p.artist.clone().unwrap_or_default(), thumb: p.images.first().cloned(), kind: Kind::Album });
            }
        }
        self.asked_play += 1;
        let (run, pick, label) = (self.asked_play, p.clone(), label.to_string());
        self.tasks.run(move || (picks::queue(&pick).unwrap_or_default(), pick), move |st, (songs, pick)| {
            if run != st.asked_play { return }
            if songs.is_empty() { return st.notify(tr(s::COULDNT_LOAD_TRACKS)) }
            let id = pick.watch.as_ref().map(|w| w.playlist.clone()).or(pick.mood.map(|m| format!("{m:?}")));
            st.play_station(songs.into_iter().map(|s| Song { radio: Some(label.clone()), source: Some(label.clone()), source_type: Some(SourceType::Home), source_id: id.clone(), ..s }).collect());
        });
    }
    pub fn play_mood(&mut self, mood: MoodOf, title: &str) {
        let mut p = picks::mood_station(mood);
        if let Some(h) = self.picks.as_ref().and_then(|p| p.iter().find(|p| p.kind == PickKind::Mood)).map(|p| p.hints.clone()).filter(|h| !h.is_empty()) { p.hints = h }
        self.play_pick(&p, title);
    }

    // ---- Home ----

    fn publish(&mut self, shelves: Vec<Shelf>, first: bool) {
        let have = self.home.get().cloned().unwrap_or_default();
        if first {
            let names: HashSet<String> = shelves.iter().map(|s| s.title.to_lowercase()).collect();
            let rest = have.iter().filter(|s| !names.contains(&s.title.to_lowercase())).cloned();
            self.home = Load::Done(Rc::new(shelves.iter().cloned().chain(rest).collect()));
            self.home_seen.extend(names);
        } else {
            let new: Vec<Shelf> = without_repeats(shelves, &have).into_iter().filter(|s| !s.items.is_empty() && self.home_seen.insert(s.title.to_lowercase())).collect();
            if !new.is_empty() { self.home = Load::Done(Rc::new(have.iter().cloned().chain(new).collect())) }
        }
    }
    pub fn load_home(&mut self) {
        self.home_run += 1;
        let run = self.home_run;
        self.home = Load::Loading;
        self.home_more = None;
        self.home_seen.clear();
        self.home_growing = false;
        self.recents_loading = self.signed_in();
        self.heard_at = Some(Instant::now());
        self.mood_seed = bcore::text::random();
        self.tasks.run(|| yt::home(None), move |st, r| {
            if run != st.home_run { return }
            match r {
                Ok(f) => {
                    st.home_more = f.more;
                    st.chips = Rc::new(f.chips);
                    st.publish(f.shelves, false);
                    st.home_came();
                }
                Err(e) => if st.home.get().is_none() { st.home = Load::Failed(e) },
            }
        });
        if self.recents_loading {
            self.tasks.run(yt::recents_shelf, move |st, r| {
                if run != st.home_run { return }
                st.recents_loading = false;
                if let Some(s) = r { st.publish(vec![s], true) }
            });
        }
        for id in yt::HOME_EXTRAS {
            self.tasks.run(move || yt::shelves(id), move |st, r| if let (true, Ok(s)) = (run == st.home_run, r) { st.publish(s, false) });
        }
    }
    /// Something was heard, here or on the phone: what lists it is fetched again, once YouTube has had time to note it.
    pub fn heard_something(&mut self, wait: u64) {
        if !self.signed_in() { return }
        self.heard_run += 1;
        let run = self.heard_run;
        self.later(wait, move |st| if run == st.heard_run { yt::forget_history(); st.look_at_history_again() });
    }
    /// The listener looks here again, and may have heard something elsewhere since.
    pub fn looked_at(&mut self, in_front: bool) {
        let back = in_front && !self.in_front;
        self.in_front = in_front;
        if back { self.freshen_history() }
    }
    fn freshen_history(&mut self) { if self.heard_at.is_none_or(|t| t.elapsed() > Duration::from_secs(60)) { self.heard_something(0) } }
    fn look_at_history_again(&mut self) {
        self.heard_at = Some(Instant::now());
        let (run, who) = (self.home_run, self.listener());
        self.tasks.run(|| (yt::recents_shelf(), yt::recent_history()), move |st, (shelf, all)| {
            if who != st.listener() { return }
            if let (true, Some(s), Some(have)) = (run == st.home_run && !st.recents_loading, shelf, st.home.get()) {
                if have.iter().find(|h| h.title == s.title).is_none_or(|h| h.items != s.items) { st.publish(vec![s], true) }
            }
            // The page is only filled again when it was already there to be looked at.
            if let (Ok(v), Load::Done(h)) = (all, &st.history) { if !v.is_empty() && **h != v { st.history = Load::Done(Rc::new(v)) } }
        });
    }
    pub fn more_home(&mut self) {
        if self.home_growing || self.home.get().is_none() { return }
        let Some(token) = self.home_more.clone() else { return };
        let run = self.home_run;
        self.home_growing = true;
        self.tasks.run(move || yt::home_more(&token), move |st, r| {
            if run != st.home_run { return }
            st.home_growing = false;
            match r {
                Ok(f) => {
                    let before = st.home_seen.len();
                    st.publish(f.shelves, false);
                    st.home_more = f.more.filter(|_| st.home_seen.len() > before);
                }
                Err(_) => st.home_more = None,
            }
        });
    }
    pub fn select_chip(&mut self, chip: Option<Chip>) {
        self.chip_run += 1;
        let run = self.chip_run;
        self.chip = chip.clone();
        self.chip_feed = Load::Loading;
        self.chip_more = None;
        self.chip_seen.clear();
        self.home_growing = false;
        let Some(c) = chip else { return };
        self.tasks.run(move || yt::home(Some(&c.params)), move |st, r| {
            if run != st.chip_run { return }
            st.chip_feed = match r {
                Ok(f) => {
                    let shelves: Vec<Shelf> = without_repeats(f.shelves, &[]).into_iter().filter(|s| st.chip_seen.insert(s.title.to_lowercase())).collect();
                    st.chip_more = f.more.filter(|_| !shelves.is_empty());
                    Load::Done(Rc::new(shelves))
                }
                Err(e) => Load::Failed(e),
            };
        });
    }
    pub fn more_chip(&mut self) {
        let Some(token) = self.chip_more.take() else { return };
        let run = self.chip_run;
        self.home_growing = true;
        self.tasks.run(move || (yt::home_more(&token), token), move |st, (r, token)| {
            if run != st.chip_run { return }
            st.home_growing = false;
            let Ok(f) = r else { st.chip_more = Some(token); return };
            let have = st.chip_feed.get().cloned().unwrap_or_default();
            let new: Vec<Shelf> = without_repeats(f.shelves, &have).into_iter().filter(|s| st.chip_seen.insert(s.title.to_lowercase())).collect();
            st.chip_more = f.more.filter(|_| !new.is_empty());
            if !new.is_empty() { st.chip_feed = Load::Done(Rc::new(have.iter().cloned().chain(new).collect())) }
        });
    }

    // ---- Top Picks ----

    fn slot() -> String { chrono::Local::now().format("%Y-%m-%dT%H").to_string() }
    pub fn load_picks(&mut self) {
        self.picks_run += 1;
        let run = self.picks_run;
        let who = self.listener().map(|l| format!("{:x}", crate::art::java_hash(&l)));
        let stored = cfg::read_json::<Stored>("top_picks.json").filter(|s| s.listener == who && !s.picks.is_empty());
        if let Some(s) = &stored { bcore::apple::seed(&s.photos) }
        self.picks = stored.as_ref().map(|s| Rc::new(s.picks.clone()));
        self.picks_slot = stored.as_ref().map(|s| s.day.clone());
        self.picks_wait = None;
        if self.picks_slot.as_ref() == Some(&Self::slot()) { self.picks_loading = false; return }
        self.picks_loading = self.picks.is_none();
        // Home's shelves are what the picks are made from, so they wait for it.
        self.picks_wait = Some((stored, run));
        if self.home.get().is_some_and(|h| !h.is_empty()) { return self.home_came() }
        self.later(8000, move |st| if st.picks_run == run { st.home_came() });
    }
    fn home_came(&mut self) {
        let Some((stored, run)) = self.picks_wait.take() else { return };
        let home = self.home.get().map(|h| (**h).clone()).unwrap_or_default();
        let who = self.listener().map(|l| format!("{:x}", crate::art::java_hash(&l)));
        self.tasks.run(move || {
            // What was played most here this month is the second opinion, and all there is when signed out.
            let month = bcore::stats::summary(bcore::stats::Period::Month);
            let taste = picks::Taste {
                artists: month.artists.iter().take(10).map(|a| ArtistRef { name: a.title.clone(), id: a.id.clone() }).collect(),
                songs: month.songs.iter().take(5).map(|s| s.0.clone()).collect(),
                genres: month.genres.iter().take(3).map(|g| g.title.clone()).collect(),
                plays: month.artists.iter().filter_map(|a| Some((a.id.clone()?, a.plays.max(0) as u32))).collect(),
            };
            let (affinity, recent) = stored.map(|s| (s.affinity, s.recent)).unwrap_or_default();
            picks::build(&home, &taste, chrono::Timelike::hour(&chrono::Local::now()), &affinity, &recent)
        }, move |st, built| {
            if run != st.picks_run { return }
            st.picks_loading = false;
            if built.picks.is_empty() {
                if st.picks.is_none() { st.picks = Some(Rc::new(vec![])) }
                return;
            }
            let slot = State::slot();
            st.picks = Some(Rc::new(built.picks.clone()));
            st.picks_slot = Some(slot.clone());
            cfg::save_json("top_picks.json", &Stored { listener: who, day: slot, photos: bcore::apple::snapshot(), ..built });
        });
    }
    pub fn fresh_picks(&mut self) {
        if self.picks_wait.is_some() || self.picks_loading || self.picks_slot.as_ref().is_none_or(|s| *s == Self::slot()) { return }
        self.load_picks();
    }

    // ---- Explore ----

    pub fn load_explore(&mut self) {
        self.explore_run += 1;
        let run = self.explore_run;
        self.explore = Load::Loading;
        self.tasks.run(|| yt::moods().map(|mut s| { moods::dress(&mut s); s }), move |st, r| {
            if run != st.explore_run { return }
            st.explore = match r {
                Ok(s) if s.is_empty() => Load::Failed("Nothing to explore right now".into()),
                Ok(s) => Load::Done(Rc::new(s)),
                Err(e) => Load::Failed(e),
            };
            let bare: Vec<Mood> = st.explore.get().map(|s| s.iter().flat_map(|s| &s.items).filter(|m| m.thumb.is_none()).cloned().collect()).unwrap_or_default();
            if bare.is_empty() { return }
            // Pictures for those that came without, a few at a time.
            let tasks = st.tasks.clone();
            st.tasks.go(move || {
                let bare = std::sync::Mutex::new(bare.into_iter());
                std::thread::scope(|sc| for _ in 0..4 {
                    sc.spawn(|| loop {
                        let Some(m) = bare.held().next() else { return };
                        let Ok(Some(art)) = yt::mood_art(&m.browse, m.params.as_deref()) else { continue };
                        moods::keep(&m, &art);
                        tasks.send(move |st| {
                            if run != st.explore_run { return }
                            let Some(now) = st.explore.get() else { return };
                            let mut all = (**now).clone();
                            for i in all.iter_mut().flat_map(|s| &mut s.items) {
                                if i.browse == m.browse && i.params == m.params { i.thumb = Some(art.clone()) }
                            }
                            st.explore = Load::Done(Rc::new(all));
                        });
                    });
                });
            });
        });
    }
    pub fn open_mood(&mut self, mood: Mood) {
        let id = self.open(What::Mood(mood, Load::Loading));
        self.load_mood(id);
    }
    pub fn load_mood(&mut self, id: u64) {
        let Some(What::Mood(m, l)) = self.page_mut(id).map(|p| &mut p.what) else { return };
        *l = Load::Loading;
        let m = m.clone();
        self.tasks.run(move || yt::mood(&m.browse, m.params.as_deref()), move |st, r| {
            if let Some(What::Mood(_, l)) = st.page_mut(id).map(|p| &mut p.what) { *l = Load::from(r.map(Rc::new)) }
        });
    }

    // ---- Radio, library, history ----

    pub fn see_mixes(&mut self) { if self.signed_in() && self.mixes_for != self.listener() { self.load_mixes() } }
    pub fn load_mixes(&mut self) {
        let who = self.listener();
        self.mixes_for = who.clone();
        self.mixes = Load::Loading;
        self.tasks.run(yt::mixes_named, move |st, r| if who == st.listener() { st.mixes = Load::from(r.map(Rc::new)) });
    }
    pub fn see_library(&mut self) { if self.signed_in() && self.library_for != self.listener() { self.load_library(true) } }
    /// The library again: over what is shown, or in its place.
    pub fn load_library(&mut self, clear: bool) {
        if !self.signed_in() { return }
        let who = self.listener();
        self.library_for = who.clone();
        if clear || self.library.get().is_none() { self.library = Load::Loading }
        self.tasks.run(yt::library, move |st, r| {
            if who != st.listener() { return }
            if let (Some(_), Err(_)) = (st.library.get(), &r) { return }
            if let Ok(l) = &r {
                yt::likes::seed(l.liked.iter().map(|s| s.id.clone()));
                let more = l.liked_more.clone();
                st.tasks.go(move || yt::sync_liked(more));
            }
            st.library = Load::from(r.map(Rc::new));
        });
    }
    pub fn load_history(&mut self) {
        if !self.signed_in() { self.history = Load::Failed(tr(s::HISTORY_SIGN_IN_REQUIRED).into()); return }
        let who = self.listener();
        self.history = Load::Loading;
        self.tasks.run(yt::history, move |st, r| {
            if who != st.listener() { return }
            st.history = match r {
                Ok(v) if v.is_empty() => Load::Failed(tr(s::HISTORY_EMPTY).into()),
                r => Load::from(r.map(Rc::new)),
            };
        });
    }
    pub fn load_playlists(&mut self) {
        if !self.signed_in() { return }
        let who = self.listener();
        self.playlists_loading = self.playlists.is_empty();
        self.tasks.run(yt::my_playlists, move |st, r| {
            st.playlists_loading = false;
            if let (true, Ok(p)) = (who == st.listener(), r) { st.playlists = Rc::new(p) }
        });
    }
    pub fn load_account(&mut self) {
        self.account = self.shown_account().filter(|_| self.signed_in());
        if !self.signed_in() || self.account.is_some() { return }
        let who = self.listener();
        self.tasks.run(yt::account, move |st, r| if let (true, Ok(a)) = (who == st.listener(), r) { st.account = Some(a) });
    }
    /// Another account, another channel, or none: everything personal starts over.
    pub fn listener_changed(&mut self) {
        self.playlists = Default::default();
        self.owned.clear();
        self.saved.clear();
        self.mixes = Load::Loading;
        self.mixes_for = None;
        self.library = Load::Loading;
        self.library_for = None;
        self.history = Load::Loading;
        self.select_chip(None);
        self.chips = Default::default();
        self.picks = None;
        self.load_home();
        self.load_playlists();
        self.load_picks();
        self.load_account();
    }

    // ---- Search ----

    pub fn type_query(&mut self, text: &str) {
        let f = &mut self.find;
        f.typing = true;
        f.run += 1;
        let run = f.run;
        if text.trim().is_empty() {
            f.results = None;
            f.suggestions.clear();
            f.ahead = Default::default();
            return;
        }
        let q = text.to_string();
        let q2 = q.clone();
        self.later(220, move |st| {
            if st.find.run != run { return }
            st.tasks.run(move || yt::suggestions(&q), move |st, r| if st.find.run == run { st.find.suggestions = r.unwrap_or_default() });
        });
        self.later(400, move |st| {
            if st.find.run != run { return }
            st.tasks.run(move || yt::typeahead(&q2), move |st, r| if st.find.run == run {
                st.find.ahead = Rc::new(r.map(|r| r.rows.into_iter().take(8).collect()).unwrap_or_default());
            });
        });
    }
    pub fn search(&mut self) {
        let q = self.find.edit.with(|e| e.text.clone());
        if q.trim().is_empty() { return }
        let song = |rows: &[Found]| rows.iter().find_map(|f| match f { Found::Top(s) | Found::Track(s) => Some(s.clone()), _ => None });
        let typed = song(&self.find.ahead);
        if let Some(s) = &typed { self.remember_song(s) }
        let f = &mut self.find;
        f.typing = false;
        f.run += 1;
        f.suggestions.clear();
        f.ahead = Default::default();
        f.results = Some(Load::Loading);
        f.more = false;
        let run = f.run;
        let filter = Filter::EVERY[f.filter];
        self.lists[SEARCH].with(|l| l.jump(0, 0.0));
        self.tasks.run(move || yt::search(&q, filter, false), move |st, r| {
            if st.find.run != run { return }
            if let (None, Ok(r)) = (&typed, &r) { if let Some(s) = song(&r.rows) { st.remember_song(&s) } }
            st.find.results = Some(Load::from(r.map(Rc::new)));
        });
    }
    pub fn search_for(&mut self, q: &str) {
        self.find.edit.with(|e| e.set(q));
        self.search();
    }
    pub fn choose_filter(&mut self, i: usize) {
        self.find.filter = i;
        if self.find.results.is_some() { self.search() }
    }
    pub fn more_results(&mut self) {
        let f = &mut self.find;
        let Some(Load::Done(r)) = &f.results else { return };
        let (Some(token), false) = (r.more.clone(), f.more) else { return };
        f.more = true;
        let (run, filter) = (f.run, Filter::EVERY[f.filter]);
        self.tasks.run(move || yt::search_more(&token, filter), move |st, r| {
            if st.find.run != run { return }
            st.find.more = false;
            let Some(Load::Done(old)) = &st.find.results else { return };
            let mut all = (**old).clone();
            all.more = None;
            if let Ok(r) = r {
                let known: HashSet<String> = all.rows.iter().map(Found::key).collect();
                let before = all.rows.len();
                all.rows.extend(r.rows.into_iter().filter(|f| !known.contains(&f.key())));
                all.more = r.more.filter(|_| all.rows.len() > before);
            }
            st.find.results = Some(Load::Done(Rc::new(all)));
        });
    }
    fn remember_search(&mut self, p: PastSearch) {
        self.find.past.retain(|x| x.id != p.id);
        self.find.past.insert(0, p);
        self.find.past.truncate(30);
        cfg::save_json("searches.json", &self.find.past);
    }
    pub fn remember_song(&mut self, s: &Song) {
        self.remember_search(PastSearch { id: s.id.clone(), title: s.title.clone(), subtitle: s.artist.clone(), thumb: s.thumb.clone(), kind: Kind::Other, track: true });
    }
    pub fn remember_page(&mut self, b: &BrowseItem) {
        self.remember_search(PastSearch { id: b.id.clone(), title: b.title.clone(), subtitle: b.subtitle.clone(), thumb: b.thumb.clone(), kind: b.kind, track: false });
    }
    pub fn forget_search(&mut self, id: Option<&str>) {
        match id { Some(id) => self.find.past.retain(|p| p.id != id), None => self.find.past.clear() }
        cfg::save_json("searches.json", &self.find.past);
    }

    // ---- What later steps bring ----

    pub fn open_output(&mut self) {
        self.tasks.run(audio::sink::devices, |st, d| st.full.devices = d);
        self.full.drawer = Some(crate::drawer::Drawer::new(crate::drawer::What::Outputs));
    }
    pub fn share(&mut self, ui: &mut Ui, link: &str) { ui.copy(link); self.notify("Link copied") }
}

/// The pictures found for kinds of music, kept for some weeks: each takes a whole page to find.
mod moods {
    use bcore::model::{Mood, MoodSection};
    use std::collections::HashMap;
    use std::sync::Mutex;
    use std::time::{SystemTime, UNIX_EPOCH};
    const DAYS: u64 = 21;
    static KNOWN: Mutex<Option<HashMap<String, (u64, String)>>> = Mutex::new(None);
    fn file() -> std::path::PathBuf { crate::cfg::dir().join("cache").join("moods.json") }
    fn today() -> u64 { SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() / 86400) }
    fn key(m: &Mood) -> String { format!("{}:{}", m.browse, m.params.as_deref().unwrap_or("")) }
    fn with<R>(f: impl FnOnce(&mut HashMap<String, (u64, String)>) -> R) -> R {
        f(KNOWN.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(|| std::fs::read(file()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()))
    }
    pub fn dress(all: &mut [MoodSection]) {
        let now = today();
        with(|k| for m in all.iter_mut().flat_map(|s| &mut s.items).filter(|m| m.thumb.is_none()) {
            m.thumb = k.get(&key(m)).filter(|(day, _)| (*day..*day + DAYS).contains(&now)).map(|k| k.1.clone());
        })
    }
    pub fn keep(m: &Mood, art: &str) {
        let text = with(|k| { k.insert(key(m), (today(), art.into())); serde_json::to_vec(k) });
        if let Ok(t) = text { let _ = std::fs::create_dir_all(crate::cfg::dir().join("cache")); let _ = std::fs::write(file(), t); }
    }
}
