//! What the person keeps, and what they have heard.
use crate::cfg;
use crate::detail::{divider, LOCAL_DOWNLOADS, LOCAL_MUSIC, ROW_LINE};
use crate::home::room;
use crate::icons::*;
use crate::parts::*;
use crate::state::*;
use crate::strings::*;
use bcore::model::*;
use bcore::yt::PLAYLISTS;
use kit::*;
use std::rc::Rc;

const ROW_MOST: usize = 5;
pub fn pinned() -> Vec<String> { cfg::text("pinned_playlists", "").split('\n').filter(|p| !p.trim().is_empty()).map(String::from).collect() }
fn pinned_first(sh: &Shelf, pinned: &[String]) -> Shelf {
    let is = |i: &&Item| i.browse.as_ref().is_some_and(|b| pinned.contains(b));
    let first = pinned.iter().filter_map(|p| sh.items.iter().rfind(|i| i.browse.as_ref() == Some(p)));
    Shelf { items: first.chain(sh.items.iter().filter(|i| !is(i))).cloned().collect(), ..sh.clone() }
}
pub fn library(st: &mut State, ui: &mut Ui) {
    let t = ui.theme;
    st.see_library();
    let list = st.lists[LIBRARY].clone();
    let (top, bottom) = st.edges();
    let pins = pinned();
    ui.list(m().fill(), &list, col().pad(top, bottom), |ui, l| {
        l.item(ui, "title", |ui| { ui.text(m().pad2(GUTTER, 8.0), tr(s::LIBRARY), t.t.display_large.c(t.on_background)); });
        l.item(ui, "replay", |ui| crate::replay::entry(st, ui));
        l.item(ui, "links", |ui| links(st, ui));
        let kept = st.device_items();
        if !kept.is_empty() {
            let sh = Shelf { title: tr(s::ON_DEVICE).into(), items: kept, ..Shelf::default() };
            l.item(ui, "device", |ui| grid_shelf(st, ui, &sh, &pins, false));
        }
        let none = Shelf { title: PLAYLISTS.into(), ..Shelf::default() };
        if !st.signed_in() {
            l.item(ui, PLAYLISTS, |ui| grid_shelf(st, ui, &none, &pins, true));
            l.item(ui, "sign-in", |ui| if message(ui, tr(s::LIBRARY_SIGN_IN_DESCRIPTION), Some(tr(s::SIGN_IN))) { st.sign_in() });
            return;
        }
        match st.library.clone() {
            Load::Loading => l.items(ui, 3, |i| ("skeleton", i), |ui, i| shelf_skeleton(ui, i, 12.0)),
            Load::Failed(e) => l.item(ui, "error", |ui| if message(ui, &e, Some(tr(s::RETRY))) { st.load_library(true) }),
            Load::Done(lib) => {
                if !lib.shelves.iter().any(|s| s.title == PLAYLISTS) { l.item(ui, PLAYLISTS, |ui| grid_shelf(st, ui, &none, &pins, true)) }
                l.items(ui, lib.shelves.len(), |i| &lib.shelves[i].title, |ui, i| {
                    let sh = &lib.shelves[i];
                    if sh.title == PLAYLISTS { grid_shelf(st, ui, &pinned_first(sh, &pins), &pins, true) } else { grid_shelf(st, ui, sh, &[], false) }
                });
            }
        }
    });
}
fn links(st: &mut State, ui: &mut Ui) {
    let t = ui.theme;
    let mut all: Vec<(&'static Icon, &str, &str, &str)> = vec![
        (&MD_DOWNLOAD, tr(s::DOWNLOADS), tr(s::DOWNLOADED_SONGS), LOCAL_DOWNLOADS),
        (&MD_FOLDER, tr(s::LOCAL_MUSIC), tr(s::AUDIO_FILES_ON_DEVICE), LOCAL_MUSIC),
    ];
    if crate::spotify::connected() { all.push((&IC_SPOTIFY, tr(s::SPOTIFY), tr(s::SPOTIFY_LIBRARY_SUBTITLE), crate::spotify::ROW)) }
    let last = all.len() - 1;
    ui.col(m().fill_w().pad4(0.0, 4.0, 0.0, 22.0), Arr::Start, START, |ui| for (i, (icon, title, sub, id)) in all.into_iter().enumerate() {
        ui.key(id, |ui| {
            let c = ui.click();
            ui.row(m().fill_w().min_h(54.0).tap(&c).pad2(GUTTER, 0.0), Arr::Start, MID, |ui| {
                ui.icon_sized(icon, 24.0, if id == crate::spotify::ROW { t.on_background } else { t.primary });
                ui.gap_w(16.0);
                ui.text(m().weight(1.0), title, t.t.body_large.one().c(t.on_background));
                ui.icon_sized(&BC_CHEVRON_RIGHT, 20.0, t.on_surface_variant.a(0.6 * t.on_surface_variant.a));
            });
            if c.clicked && id == crate::spotify::ROW { st.open_spotify() }
            else if c.clicked { st.open_detail(BrowseItem { id: id.into(), title: title.into(), subtitle: sub.into(), thumb: None, kind: Kind::Other }) }
            if i < last { divider(ui, GUTTER + 40.0, t.outline) }
        });
    });
}
/// A shelf of the library: a few cards, the rest behind "show all".
fn grid_shelf(st: &mut State, ui: &mut Ui, sh: &Shelf, pins: &[String], new: bool) {
    let extra = new as usize;
    let n = sh.items.len().min(ROW_MOST - extra);
    ui.col(m().fill_w().pad4(0.0, 0.0, 0.0, 26.0), Arr::Start, START, |ui| {
        if section(ui, &sh.title, &sh.subtitle, sh.items.len() + extra > ROW_MOST, false) { st.open(What::ShowAll(Rc::new(sh.clone()))); }
        let now = st.now_playing();
        let current = now.among(&sh.items);
        let lead = new && n == 0;
        shelf_row(ui, n + extra, 12.0, None, |ui, i| {
            if new && (lead || i == n) {
                ui.row(m(), Arr::Gap(12.0), START, |ui| {
                if new_card(ui, m().w(CARD_W), &BC_PLUS, false, tr(s::NEW_PLAYLIST), tr(s::SAVED_TO_YOUTUBE_MUSIC)) { st.new_playlist() }
                if new_card(ui, m().w(CARD_W), &IC_SPOTIFY, true, tr(s::IMPORT_SPOTIFY), tr(s::IMPORT_SPOTIFY_SUBTITLE)) { st.import_spotify() }
                });
                return;
            }
            let item = &sh.items[i];
            let did = card(ui, m().w(CARD_W), CARD_W, item, current == Some(i) && now.playing, item.browse.as_ref().is_some_and(|b| pins.contains(b)));
            st.hit(did, item, &sh.title, SourceType::Browse, None);
        });
    });
}
#[derive(Clone, Copy, PartialEq)]
pub enum LibrarySort { Default, TitleAsc, TitleDesc }
impl LibrarySort {
    pub const ALL: [(LibrarySort, &str); 3] = [(LibrarySort::Default, "DEFAULT"), (LibrarySort::TitleAsc, "TITLE_ASC"), (LibrarySort::TitleDesc, "TITLE_DESC")];
    pub fn now() -> LibrarySort { let v = cfg::text("library_sort", ""); Self::ALL.iter().find(|s| s.1 == v).map_or(LibrarySort::Default, |s| s.0) }
    pub fn keep(self) { cfg::set("library_sort", Self::ALL.iter().find(|s| s.0 == self).unwrap().1) }
}
pub fn show_all(st: &mut State, ui: &mut Ui, sh: &Shelf, list: &Var<ListState>) {
    let pins = pinned();
    let mut sh = pinned_first(sh, &pins);
    match LibrarySort::now() {
        LibrarySort::Default => {}
        LibrarySort::TitleAsc => sh.items.sort_by_key(|i| i.title.to_lowercase()),
        LibrarySort::TitleDesc => sh.items.sort_by_key(|i| std::cmp::Reverse(i.title.to_lowercase())),
    }
    let (top, bottom) = st.edges();
    let (cols, w) = grid(room(ui) - GUTTER * 2.0);
    let new = (sh.title == PLAYLISTS) as usize;
    let now = st.now_playing();
    let current = now.among(&sh.items);
    ui.list(m().fill(), list, col().pad(top, bottom).side(GUTTER), |ui, l| l.grid(ui, "cards", sh.items.len() + new, cols, 12.0, 20.0, |ui, i| {
        if new == 1 && i == 0 {
            if new_card(ui, m().fill_w(), &BC_PLUS, false, tr(s::NEW_PLAYLIST), tr(s::SAVED_TO_YOUTUBE_MUSIC)) { st.new_playlist() }
            return;
        }
        let item = &sh.items[i - new];
        let did = card(ui, m().fill_w(), w, item, current == Some(i - new) && now.playing, item.browse.as_ref().is_some_and(|b| pins.contains(b)));
        st.hit(did, item, &sh.title, SourceType::Browse, None);
    }));
}
pub fn history(st: &mut State, ui: &mut Ui, list: &Var<ListState>) {
    let t = ui.theme;
    let (top, bottom) = st.edges();
    let now = st.now_playing();
    ui.list(m().fill(), list, col().pad(top, bottom), |ui, l| match st.history.clone() {
        Load::Loading => songs_skeleton(ui, l, 10, false, 1.0),
        Load::Failed(e) => l.item(ui, "message", |ui| if message(ui, &e, Some(tr(s::TRY_AGAIN))) { st.load_history() }),
        Load::Done(songs) => l.items(ui, songs.len(), |i| (&songs[i].id, i), |ui, i| {
            match song_row(ui, m(), &songs[i], RowLook { now: Some(&now), search: true, badge: true, ..RowLook::default() }) {
                Did::Open => st.play_songs(songs.iter().map(|s| Song { source: Some(tr(s::HISTORY).into()), source_type: Some(SourceType::History), ..s.clone() }).collect(), i, None),
                Did::More => st.more_song(songs[i].clone(), MenuFrom::History),
                Did::Nothing => {}
            }
            if i + 1 < songs.len() { divider(ui, ROW_LINE, t.outline_variant().a(0.5)) }
        }),
    });
}
