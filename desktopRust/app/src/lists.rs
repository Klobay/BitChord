//! Playlists: the account's, and those kept on this computer.
use crate::cfg;
use crate::state::*;
use crate::strings::*;
use bcore::model::*;
use bcore::yt::{self, PLAYLISTS};
use bcore::log;
use std::collections::HashSet;
use std::rc::Rc;

const FILE: &str = "playlists.json";
const BATCH: usize = 50;
pub const LOCAL_LIST: &str = "local:playlist:sp_local_";

#[derive(Clone, PartialEq, Debug, serde::Serialize, serde::Deserialize)]
pub struct LocalList { pub id: String, pub title: String, #[serde(default)] pub songs: Vec<Song> }
impl LocalList { pub fn browse(&self) -> String { format!("{LOCAL_LIST}{}", self.id) } }
/// How adding songs to playlists went.
#[derive(Default, Clone, Copy, Debug, PartialEq)]
pub struct Added { pub added: usize, pub there: usize, pub failed: usize }

pub fn read() -> Vec<LocalList> { cfg::read_json(FILE).unwrap_or_default() }
fn bare(id: &str) -> &str { id.strip_prefix("VL").unwrap_or(id) }
fn once(songs: &[Song]) -> Vec<Song> {
    let mut seen = HashSet::new();
    songs.iter().filter(|s| seen.insert(s.id.clone())).cloned().collect()
}

impl State {
    // ---- On this computer ----

    fn keep_lists(&mut self) { cfg::save_json(FILE, &self.lists_here) }
    pub fn list_here(&self, page: &str) -> Option<&LocalList> { let id = page.strip_prefix(LOCAL_LIST)?; self.lists_here.iter().find(|l| l.id == id) }
    fn change_list(&mut self, page: &str, f: impl FnOnce(&mut LocalList)) {
        let Some(id) = page.strip_prefix(LOCAL_LIST) else { return };
        if let Some(l) = self.lists_here.iter_mut().find(|l| l.id == id) { f(l) }
        self.keep_lists();
        self.show_local_again();
    }
    pub fn create_list_here(&mut self, title: &str, songs: Vec<Song>) -> String {
        let title = Some(title.trim()).filter(|t| !t.is_empty()).unwrap_or(tr(s::NEW_PLAYLIST)).to_string();
        let new = LocalList { id: format!("{:016x}{:016x}", bcore::text::random(), bcore::text::random()), title, songs };
        let page = new.browse();
        self.lists_here.push(new);
        self.keep_lists();
        page
    }
    pub fn add_here(&mut self, pages: &HashSet<String>, songs: &[Song]) -> Added {
        let mut out = Added::default();
        for l in self.lists_here.iter_mut().filter(|l| pages.contains(&l.browse())) {
            let mut known: HashSet<String> = l.songs.iter().map(|s| s.id.clone()).collect();
            let new: Vec<Song> = songs.iter().filter(|s| known.insert(s.id.clone())).cloned().collect();
            out.added += new.len();
            out.there += songs.len() - new.len();
            l.songs.extend(new);
        }
        self.keep_lists();
        self.show_local_again();
        out
    }
    pub fn remove_here(&mut self, page: &str, song: &Song) { self.change_list(page, |l| l.songs.retain(|s| s.id != song.id)) }
    pub fn rename_here(&mut self, page: &str, title: &str) {
        let name = title.trim().to_string();
        if name.is_empty() { return }
        self.change_list(page, |l| l.title = name.clone());
        self.each_detail(page, |d| d.title = name.clone());
    }
    pub fn delete_here(&mut self, page: &str) {
        self.close_detail(page);
        self.lists_here.retain(|l| l.browse() != page);
        self.keep_lists();
    }

    // ---- The account's ----

    /// Looks up whether a playlist may be changed, when that isn't known.
    pub fn learn_owner(&mut self, page: &str) {
        if !self.signed_in() || self.owned.contains_key(page) || self.owner_asked.contains(page) || !self.playlists.iter().any(|p| p.browse() == page) { return }
        self.owner_asked.insert(page.into());
        let page = page.to_string();
        self.tasks.run(move || (yt::playlist_owned(&page), page), |st, (r, page)| {
            st.owner_asked.remove(&page);
            if let Ok(Some(o)) = r { st.owned.insert(page, o); }
        });
    }
    pub fn editable(&self, page: &str) -> Option<&Playlist> {
        if !self.signed_in() || self.owned.get(page) != Some(&true) { return None }
        self.playlists.iter().find(|p| p.browse() == page)
    }
    /// Changes the playlists the library shows.
    fn edit_shelf(&mut self, f: impl FnOnce(Vec<Item>) -> Vec<Item>) {
        let Load::Done(lib) = &self.library else { return };
        let mut lib = (**lib).clone();
        match lib.shelves.iter().position(|s| s.title == PLAYLISTS) {
            Some(i) => {
                let items = f(std::mem::take(&mut lib.shelves[i].items));
                if items.is_empty() { lib.shelves.remove(i); } else { lib.shelves[i].items = items }
            }
            None => {
                let items = f(vec![]);
                if items.is_empty() { return }
                lib.shelves.insert(0, Shelf { title: PLAYLISTS.into(), items, ..Shelf::default() });
            }
        }
        self.library = Load::Done(Rc::new(lib));
    }
    pub fn add_to_lists(&mut self, to: Vec<Playlist>, songs: &[Song], done: impl FnOnce(&mut State, Added) + Send + 'static) {
        let songs = once(songs);
        if !self.signed_in() { return done(self, Added { failed: songs.len() * to.len(), ..Added::default() }) }
        let work: Vec<(Playlist, Option<Vec<String>>)> = to.into_iter().map(|p| {
            let page = p.browse();
            let open = self.pages.iter().find_map(|x| match &x.what { What::Detail(d) if d.id == page => d.songs.get(), _ => None });
            let known = open.map(|s| s.iter().map(|s| s.id.clone()).collect());
            (p, known)
        }).collect();
        self.tasks.run(move || {
            let mut out = Added::default();
            let mut new = vec![];
            for (p, known) in work {
                let known: HashSet<String> = known.unwrap_or_else(|| yt::all_songs(&p.browse()).unwrap_or_default().into_iter().map(|s| s.id).collect()).into_iter().collect();
                let missing: Vec<&Song> = songs.iter().filter(|s| !known.contains(&s.id)).collect();
                out.there += songs.len() - missing.len();
                for part in missing.chunks(BATCH) {
                    match yt::add_to_playlist(&p.id, &part.iter().map(|s| s.id.clone()).collect::<Vec<_>>()) {
                        Ok(ids) => {
                            out.added += part.len();
                            new.extend(part.iter().map(|s| (p.browse(), (*s).clone(), ids.iter().find(|i| i.0 == s.id).map(|i| i.1.clone()))));
                        }
                        Err(_) => out.failed += part.len(),
                    }
                }
            }
            (out, new)
        }, move |st, (out, new)| {
            if !new.is_empty() { st.load_library(false) }
            for (page, song, set) in new { st.append_to(&page, &song, set) }
            done(st, out);
        });
    }
    pub fn create_list(&mut self, title: &str, privacy: Privacy, songs: &[Song], done: impl FnOnce(&mut State, Option<Playlist>) + Send + 'static) {
        if !self.signed_in() { return done(self, None) }
        let name = Some(title.trim()).filter(|t| !t.is_empty()).unwrap_or(tr(s::NEW_PLAYLIST)).to_string();
        let songs = once(songs);
        self.tasks.run(move || {
            let ids: Vec<String> = songs.iter().map(|s| s.id.clone()).collect();
            let mut parts = ids.chunks(BATCH);
            let id = yt::create_playlist(&name, privacy, parts.next().unwrap_or(&[])).map_err(|e| log!("playlist: could not create '{name}': {e}")).ok()?;
            for p in parts { let _ = yt::add_to_playlist(&id, p); }
            Some(Playlist {
                id, title: name, subtitle: if ids.is_empty() { String::new() } else { many(s::SONG_COUNT_PLURAL, ids.len()) }, thumb: songs.iter().find_map(|s| s.thumb.clone()),
            })
        }, move |st, made| {
            if let Some(p) = &made {
                st.owned.insert(p.browse(), true);
                st.load_library(false);
                st.playlists = Rc::new([p.clone()].into_iter().chain(st.playlists.iter().filter(|o| o.id != p.id).cloned()).collect());
                let card = Item { title: p.title.clone(), subtitle: p.subtitle.clone(), thumb: p.thumb.clone(), browse: Some(p.browse()), ..Item::default() };
                st.edit_shelf(|items| [card.clone()].into_iter().chain(items.into_iter().filter(|i| i.browse != card.browse)).collect());
            }
            done(st, made);
        });
    }
    pub fn remove_from_list(&mut self, page: &str, song: &Song) {
        let Some(set) = song.set_id.clone().filter(|_| self.signed_in()) else { return };
        let (page, id) = (page.to_string(), song.id.clone());
        self.tasks.run(move || (yt::remove_from_playlist(bare(&page), &[(set.clone(), id)]), page, set), |st, (r, page, set)| if r.is_ok() {
            st.load_library(false);
            st.each_detail(&page, |d| if let Load::Done(s) = &d.songs { d.songs = Load::Done(Rc::new(s.iter().filter(|s| s.set_id.as_ref() != Some(&set)).cloned().collect())) });
        });
    }
    pub fn rename_list(&mut self, p: &Playlist, title: &str) {
        let name = title.trim().to_string();
        if !self.signed_in() || name.is_empty() || name == p.title { return }
        let p = p.clone();
        self.tasks.run(move || (yt::rename_playlist(&p.id, &name), p, name), |st, (r, p, name)| if r.is_ok() {
            st.playlists = Rc::new(st.playlists.iter().map(|o| if o.id == p.id { Playlist { title: name.clone(), ..o.clone() } } else { o.clone() }).collect());
            let page = Some(p.browse());
            st.edit_shelf(|items| items.into_iter().map(|i| if i.browse == page { Item { title: name.clone(), ..i } } else { i }).collect());
            st.each_detail(&p.browse(), |d| d.title = name.clone());
            st.load_library(false);
        });
    }
    pub fn delete_list(&mut self, p: &Playlist) {
        if !self.signed_in() { return }
        let p = p.clone();
        self.tasks.run(move || (yt::delete_playlist(&p.id), p), |st, (r, p)| if r.is_ok() {
            st.playlists = Rc::new(st.playlists.iter().filter(|o| o.id != p.id).cloned().collect());
            let page = p.browse();
            st.edit_shelf(|items| items.into_iter().filter(|i| i.browse.as_ref() != Some(&page)).collect());
            st.close_detail(&page);
            st.load_library(false);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_song_is_added_once() {
        let s = |id: &str| Song { id: id.into(), ..Song::default() };
        assert_eq!(once(&[s("a"), s("b"), s("a")]).len(), 2);
        assert_eq!(bare("VLPL1"), "PL1");
        assert_eq!(LocalList { id: "7".into(), title: String::new(), songs: vec![] }.browse(), "local:playlist:sp_local_7");
    }
}
