//! A Spotify account's playlists, and bringing public ones over.
use crate::asks::{alert, answer, Tone};
use crate::cfg;
use crate::icons::*;
use crate::parts::*;
use crate::state::*;
use crate::strings::*;
use bcore::log;
use bcore::model::*;
use bcore::spotify::{self, Named, Playlist};
use host::web::{Service, Window};
use kit::*;
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::sync::Arc;

pub const ROW: &str = "app:spotify";
const COOKIE: &str = "spotify_sp_dc";
const AT_ONCE: usize = 6;
const LANGUAGES: [&str; 9] = ["Tamil", "Telugu", "Kannada", "Malayalam", "Hindi", "English", "Multilingual", "No Preference", "Manual / Other"];
const ANY: &str = "No Preference";
const OTHER: &str = "Manual / Other";

fn cookie() -> String { cfg::text(COOKIE, "").trim().to_string() }
pub fn connected() -> bool { !cookie().is_empty() }
/// Has what asks Spotify for something do so as whoever is signed in.
pub fn sign() { spotify::set_cookie(&cookie()) }

/// The account's playlists as last read, and with whose sign-in.
#[derive(Default)]
pub struct Library { cookie: String, all: Rc<Vec<Playlist>>, loading: bool, error: Option<String>, window: Option<Window> }
pub struct Importing {
    id: u64, link: Var<Edit>, other: Var<Edit>, language: &'static str, privacy: Privacy,
    busy: bool, said: Option<(String, bool)>, missed: Option<Rc<Vec<Named>>>, list: Var<ListState>, missed_list: Var<ListState>,
}

impl State {
    pub fn open_spotify(&mut self) {
        self.open(What::Spotify);
        self.spotify.cookie.clear();
    }
    fn read_spotify(&mut self) {
        let c = cookie();
        if self.spotify.cookie == c { return }
        let s = &mut self.spotify;
        (s.error, s.loading) = (None, !c.is_empty());
        if c.is_empty() { s.all = Default::default() }
        s.cookie = c.clone();
        spotify::set_cookie(&c);
        if c.is_empty() { return }
        self.tasks.run(spotify::playlists, move |st, r| {
            let s = &mut st.spotify;
            if s.cookie != c { return }
            s.loading = false;
            match r { Ok(all) => s.all = Rc::new(all), Err(e) => s.error = Some(e) }
        });
    }
    /// Opens the window to sign in with, or closes the one that is open.
    pub fn sign_in_to_spotify(&mut self) {
        if let Some(w) = self.spotify.window.take() { return w.close() }
        match Window::open(Service::Spotify) {
            Ok(w) => {
                self.spotify.window = Some(w.clone());
                self.tasks.run(move || w.wait(), |st, r| {
                    let open = st.spotify.window.take().is_some();
                    match r {
                        Ok(Some(c)) => cfg::set(COOKIE, c.trim()),
                        Ok(None) => {}
                        Err(e) => if open { st.spotify_refused(e) }
                    }
                });
            }
            Err(e) => self.spotify_refused(e.to_string()),
        }
    }
    fn spotify_refused(&mut self, e: String) {
        log!("sign-in: Spotify failed: {e}");
        self.notify(if e.trim().is_empty() { "Could not complete the Spotify sign-in.".to_string() } else { e });
    }
    /// A playlist's rows as soon as they are read, then each as the song it was found to be.
    pub fn load_spotify(&mut self, page: String) {
        let id = page.strip_prefix(spotify::PAGE).unwrap_or(&page).to_string();
        sign();
        let (cover_of, at) = (id.clone(), page.clone());
        self.tasks.run(move || spotify::cover(&cover_of), move |st, r| if let Ok(Some(c)) = r { st.each_detail(&at, |d| d.thumb = Some(c.clone())) });
        let tasks = self.tasks.clone();
        // Which opening of the page this is for: gone once it is closed.
        let open = Arc::new(());
        let seen = Arc::downgrade(&open);
        self.each_detail(&page, |d| d.held = Some(open.clone()));
        drop(open);
        self.tasks.go(move || {
            let show = |rows: Vec<Song>| { let at = page.clone(); tasks.send(move |st| { let rows = Rc::new(rows); st.each_detail(&at, |d| d.songs = Load::Done(rows.clone())) }) };
            let fail = |e: String| { let at = page.clone(); tasks.send(move |st| st.each_detail(&at, |d| d.songs = Load::Failed(e.clone()))) };
            let all = match spotify::tracks(&id, |t| if !t.is_empty() { show(t.iter().map(|t| t.pending()).collect()) }) { Ok(t) => t, Err(e) => return fail(e) };
            if all.is_empty() { return fail(tr(s::SPOTIFY_EMPTY_TRACKS).into()) }
            spotify::at_once(&all, AT_ONCE, |i, t| {
                if seen.strong_count() == 0 { return }
                let found = spotify::find(t).unwrap_or_else(|| t.missing());
                let at = page.clone();
                tasks.send(move |st| st.each_detail(&at, |d| if let Load::Done(songs) = &mut d.songs { if let Some(s) = Rc::make_mut(songs).get_mut(i) { *s = found.clone() } }));
            });
        });
    }
    pub fn import_spotify(&mut self) {
        self.importing = Some(Importing {
            id: bcore::text::random(), link: Var::default(), other: Var::default(), language: ANY, privacy: Privacy::Private,
            busy: false, said: None, missed: None, list: Var::default(), missed_list: Var::default(),
        });
    }
    /// Away from the import, which stops with it. False when there is none.
    pub fn import_back(&mut self) -> bool { self.importing.take().is_some() }
    fn begin_import(&mut self) {
        let Some(i) = self.importing.as_mut() else { return };
        let Some(list) = i.link.with(|e| spotify::playlist_id(&e.text)) else { i.said = Some((tr(s::SPOTIFY_IMPORT_INVALID).into(), true)); return };
        let language = if i.language == OTHER { i.other.with(|e| e.text.trim().to_string()) } else { i.language.to_string() };
        (i.busy, i.said) = (true, Some((tr(s::SPOTIFY_IMPORT_FETCHING).into(), false)));
        let (id, privacy, tasks) = (i.id, i.privacy, self.tasks.clone());
        let work = move || {
            let (name, named) = spotify::public(&list)?;
            let most = AtomicUsize::new(0);
            let (songs, missed) = spotify::find_all(&named, Some(&language), |n| if most.fetch_max(n, Relaxed) < n {
                let all = named.len();
                tasks.send(move |st| if let Some(i) = st.importing.as_mut().filter(|i| i.id == id && i.busy) { i.said = Some((trf(s::SPOTIFY_IMPORT_MATCHING, &[&n, &all]), false)) });
            });
            if songs.is_empty() { Err(tr(s::SPOTIFY_IMPORT_NONE).to_string()) } else { Ok((name, songs, missed)) }
        };
        self.tasks.run(work, move |st, r| {
            let Some(i) = st.importing.as_mut().filter(|i| i.id == id) else { return };
            i.busy = false;
            match r {
                Err(e) => i.said = Some((trf(s::SPOTIFY_IMPORT_FAILED, &[&e]), true)),
                Ok((name, songs, missed)) => {
                    if missed.is_empty() { st.importing = None } else { i.missed = Some(Rc::new(missed)) }
                    st.imported(name, privacy, songs);
                }
            }
        });
    }
    fn imported(&mut self, title: String, privacy: Privacy, songs: Vec<Song>) {
        let of = songs.clone();
        self.create_list(&title.clone(), privacy, &songs, move |st, made| {
            let id = made.map(|p| p.browse()).unwrap_or_else(|| st.create_list_here(&title, of.clone()));
            st.notify(trf(s::SPOTIFY_IMPORT_DONE, &[&title]));
            st.open_detail(BrowseItem { id, title, subtitle: many(s::SONG_COUNT_PLURAL, of.len()), thumb: of.first().and_then(|s| s.thumb.clone()), kind: Kind::Other });
        });
    }
}

pub fn page(st: &mut State, ui: &mut Ui, list: &Var<ListState>) {
    let t = ui.theme;
    st.read_spotify();
    let (top, bottom) = st.edges();
    let on = connected();
    let (all, loading, error) = (st.spotify.all.clone(), st.spotify.loading, st.spotify.error.clone());
    ui.list(m().fill(), list, col().pad(top, bottom), |ui, l| {
        l.item(ui, "title", |ui| { ui.row(m().pad4(20.0, 8.0, 20.0, 14.0), Arr::Start, MID, |ui| {
            ui.icon_sized(&IC_SPOTIFY, 38.0, t.on_background);
            ui.gap_w(12.0);
            ui.text(m(), tr(s::SPOTIFY), t.t.display_large.c(t.on_background));
        }); });
        if !on {
            l.item(ui, "sign-in", |ui| { ui.col(m().fill_w().pad2(20.0, 0.0), Arr::Start, START, |ui| {
                ui.text(m(), tr(s::SPOTIFY_CONNECT_SUBTITLE), t.t.body_large.c(t.on_surface_variant));
                // Each button keeps 48 for itself.
                ui.gap_h(20.0);
                if button(ui, m(), tr(s::SPOTIFY_SIGN_IN), true) { st.sign_in_to_spotify() }
                ui.gap_h(16.0);
                if outlined_button(ui, tr(s::SPOTIFY_USE_SPDC_TOKEN)) { st.ask(crate::asks::Ask::SpotifyCookie) }
                ui.gap_h(4.0);
            }); });
            return;
        }
        if loading { l.item(ui, "loading", |ui| { ui.stack(m().fill_w().pad(32.0), Al::C, |ui| spinner(ui, m().size(40.0), 4.0, t.primary)); }) }
        if let Some(e) = &error { l.item(ui, "error", |ui| { ui.text(m().pad2(20.0, 8.0), e.as_str(), t.t.body_large.c(t.error)); }) }
        l.items(ui, all.len(), |i| &all[i].id, |ui, i| if row(ui, &all[i]) {
            let p = &all[i];
            st.open_detail(BrowseItem { id: format!("{}{}", spotify::PAGE, p.id), title: p.name.clone(), subtitle: p.owner.clone().unwrap_or(tr(s::SPOTIFY).into()), thumb: p.image.clone(), kind: Kind::Playlist })
        });
    });
}
fn row(ui: &mut Ui, p: &Playlist) -> bool {
    let t = ui.theme;
    let c = ui.click();
    ui.row(m().fill_w().tap(&c).pad2(20.0, 8.0), Arr::Gap(14.0), MID, |ui| {
        ui.image(m().size(52.0).clip(r(8.0)), p.image.as_deref().unwrap_or(""), 52.0, Fit::Crop);
        ui.col(m().weight(1.0), Arr::Start, START, |ui| {
            ui.text(m(), p.name.as_str(), t.t.body_large.one().c(t.on_background));
            if let Some(o) = p.owner.as_ref().filter(|o| !o.trim().is_empty()) { ui.text(m(), o.as_str(), t.t.body_medium.one().c(t.on_surface_variant)); }
        });
    });
    c.clicked
}
/// Material's outlined button, with words only.
fn outlined_button(ui: &mut Ui, label: &str) -> bool {
    let t = ui.theme;
    let c = ui.click();
    ui.stack(m().min_w(58.0).min_h(40.0).clip(CIRCLE).border(1.0, t.outline_variant(), CIRCLE).tap(&c).pad2(24.0, 8.0), Al::C, |ui| { ui.text(m(), label, t.t.label_large.c(t.on_surface_variant)); });
    c.clicked
}

// ---- Bringing a public playlist over ----

thread_local! { static WIDTHS: RefCell<Option<(f32, Vec<f32>)>> = const { RefCell::new(None) } }
pub fn importing(st: &mut State, ui: &mut Ui) {
    let Some(mut i) = st.importing.take() else { return };
    let id = i.id;
    let signed = st.signed_in();
    let (mut go, mut close) = (false, false);
    ui.key(id, |ui| {
        let back = alert(ui, None, |ui| {
            let list = i.list.clone();
            crate::menus::snug(ui, m(), 520.0, &list, |ui| { ui.col(m().fill_w().pad2(16.0, 19.0), Arr::Start, MID, |ui| go = body(ui, &mut i, signed)); });
            if i.missed.is_some() { close = answer(ui, tr(s::DONE), Tone::Strong, true); return }
            let ready = !i.busy && i.link.with(|e| !e.text.trim().is_empty());
            go |= answer(ui, tr(s::SPOTIFY_IMPORT_BUTTON), Tone::Strong, ready);
            close = answer(ui, tr(s::CANCEL), Tone::Plain, !i.busy);
            go &= ready;
        });
        close |= back && !i.busy;
    });
    if close { ui.focus = 0; ui.animate(); return }
    st.importing = Some(i);
    if go { st.begin_import(); ui.animate() }
}
fn body(ui: &mut Ui, i: &mut Importing, signed: bool) -> bool {
    let t = ui.theme;
    ui.text(m(), tr(s::SPOTIFY_IMPORT_TITLE), t.t.body_large.sz(17.0).w(600).center().c(t.on_surface));
    if let Some(missed) = i.missed.clone() {
        ui.text(m().pad4(0.0, 4.0, 0.0, 10.0), trf(s::SPOTIFY_IMPORT_UNMATCHED, &[&missed.len()]), t.t.body_medium.sz(13.0).lh(17.0).center().c(t.on_surface));
        crate::menus::snug(ui, m().clip(r(10.0)).bg(t.surface_variant), 200.0, &i.missed_list, |ui| { ui.col(m().fill_w().pad2(12.0, 8.0), Arr::Gap(6.0), START, |ui| for n in missed.iter() {
            ui.text(m(), if n.artist.is_empty() { n.title.clone() } else { format!("{} · {}", n.title, n.artist) }, t.t.body_small.sz(12.0).c(t.on_surface_variant));
        }); });
        return false;
    }
    let (said, color) = match &i.said {
        None => (tr(if signed { s::SPOTIFY_IMPORT_DESCRIPTION } else { s::SPOTIFY_IMPORT_DESCRIPTION_LOCAL }).to_string(), t.on_surface),
        Some((s, failed)) => (s.clone(), if *failed { t.error } else { t.primary }),
    };
    ui.text(m().pad4(0.0, 4.0, 0.0, 14.0), said, t.t.body_medium.sz(13.0).lh(17.0).center().c(color));
    let f = pill_field(ui, m(), &i.link, tr(s::SPOTIFY_IMPORT_HINT), false, None);
    crate::asks::begin(ui, &f, &i.link);
    if f.changed && i.said.as_ref().is_some_and(|s| s.1) { i.said = None }
    let free = !i.busy;
    ui.text(m().fill_w().pad4(0.0, 14.0, 0.0, 6.0), tr(s::SPOTIFY_IMPORT_LANGUAGE_PREFERENCE), t.t.label_medium.c(t.on_surface_variant));
    let style = t.t.label_large.sz(11.0);
    let widths = WIDTHS.with_borrow_mut(|w| {
        if w.as_ref().is_none_or(|w| w.0 != ui.dp) { *w = Some((ui.dp, LANGUAGES.iter().map(|l| ui.measure_text(l, style, INF).w / ui.dp + 20.0).collect())) }
        w.as_ref().unwrap().1.clone()
    });
    // As many to a line as fit in it.
    let (mut lines, mut left): (Vec<Vec<usize>>, f32) = (vec![vec![]], 238.0);
    for (n, w) in widths.iter().enumerate() {
        let line = lines.last_mut().unwrap();
        if !line.is_empty() && left < *w { lines.push(vec![n]); left = 238.0 } else { line.push(n) }
        left -= w + 6.0;
    }
    ui.col(m().fill_w(), Arr::Gap(6.0), START, |ui| for line in lines { ui.key(line[0], |ui| { ui.row(m(), Arr::Gap(6.0), START, |ui| for n in line { ui.key(n, |ui| {
        if choice(ui, m(), LANGUAGES[n], i.language == LANGUAGES[n], free, 11.0, (10.0, 6.0)) { i.language = LANGUAGES[n] }
    }) }); }) });
    if i.language == OTHER {
        ui.gap_h(8.0);
        pill_field(ui, m(), &i.other, tr(s::SPOTIFY_IMPORT_LANGUAGE_HINT), false, None);
    }
    if signed {
        ui.text(m().fill_w().pad4(0.0, 14.0, 0.0, 6.0), tr(s::WHO_CAN_SEE_IT), t.t.label_medium.c(t.on_surface_variant));
        ui.row(m().fill_w(), Arr::Gap(6.0), START, |ui| for (p, name) in [(Privacy::Private, "Private"), (Privacy::Unlisted, "Unlisted"), (Privacy::Public, "Public")] { ui.key(name, |ui| {
            if choice(ui, m().weight(1.0), name, i.privacy == p, free, 12.0, (0.0, 7.0)) { i.privacy = p }
        }) });
    }
    f.enter
}
fn choice(ui: &mut Ui, mods: M, name: &str, on: bool, free: bool, size: f32, pad: (f32, f32)) -> bool {
    let t = ui.theme;
    let c = ui.click_if(free);
    ui.stack(mods.clip(CIRCLE).bg(if on { t.primary } else { t.surface_variant }).tap(&c).pad2(pad.0, pad.1), Al::C, |ui| { ui.text(m(), name, t.t.label_large.sz(size).no_wrap().c(if on { t.on_primary } else { t.on_surface_variant })); });
    c.clicked
}
