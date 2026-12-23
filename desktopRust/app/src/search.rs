//! Looking for music.
use crate::bars::*;
use crate::detail::{divider, ROW_LINE};
use crate::home::{near_end, room};
use crate::icons::*;
use crate::parts::*;
use crate::state::*;
use crate::strings::*;
use bcore::model::*;
use kit::*;
use std::rc::Rc;

fn kind_name(k: Kind) -> &'static str { match k { Kind::Album => "Album", Kind::Artist => "Artist", Kind::Playlist => "Playlist", Kind::Other => "Other" } }
fn from_search(s: &Song) -> Song { Song { source: Some(tr(s::SEARCH).into()), source_type: Some(SourceType::Search), ..s.clone() } }
impl State {
    fn play_hit(&mut self, s: &Song) {
        self.remember_song(s);
        self.play_song(from_search(s));
    }
    fn open_hit(&mut self, b: &BrowseItem) {
        self.remember_page(b);
        self.open_detail(b.clone());
    }
    fn more_hit(&mut self, b: &BrowseItem, at: (f32, f32)) {
        if b.kind != Kind::Artist { self.menu = Some(Menu::Browse { item: b.clone(), at, card: true }) }
    }
}

pub fn search(st: &mut State, ui: &mut Ui) {
    let t = ui.theme;
    let list = st.lists[SEARCH].clone();
    let (_, bottom) = st.edges();
    let query = st.find.edit.with(|e| e.text.trim().to_string());
    let suggesting = st.find.typing && !query.is_empty() && !st.find.library;
    let results = st.find.results.clone();
    if results.as_ref().is_some_and(|r| r.get().is_some()) && !st.find.library && near_end(&list, 4) { st.more_results() }
    let top = if st.wide { TOP_BAR + 4.0 + SEARCH_ROW } else { st.caption + TOP_BAR + 4.0 + SEARCH_ROW };
    let now = st.now_playing();
    let wide = room(ui) - GUTTER * 2.0;
    ui.col(m().fill(), Arr::Start, START, |ui| {
        ui.col(m().fill_w().pad4(0.0, top, 0.0, 0.0), Arr::Start, START, |ui| {
            let empty = st.find.edit.with(|e| e.text.is_empty());
            let sp = spring_px(1.0, 400.0);
            let tr_ = Tr::fade(spring(1.0, 400.0)).and_grow(false, true, Al::BL, sp);
            ui.visible(empty, m().fill_w(), tr_, tr_, |ui| {
                let on = st.find.library as usize;
                if let Some(i) = segments(ui, m().pad4(GUTTER, 0.0, GUTTER, 4.0), wide, &[tr(s::SEARCH_SOURCE_YOUTUBE), tr(s::LIBRARY)], on, true, &[]) { st.find.library = i == 1 }
            });
            if results.is_some() && !suggesting && !st.find.library {
                let names: Vec<&str> = Filter::EVERY.iter().map(|f| f.label()).collect();
                if let Some(i) = segments(ui, m().pad4(GUTTER, 0.0, GUTTER, 6.0), wide, &names, st.find.filter, true, &[]) { st.choose_filter(i) }
            }
        });
        ui.list(m().weight(1.0).fill_w(), &list, col().pad(0.0, bottom), |ui, l| {
            if st.find.library { return library_results(st, ui, l, &query, &now) }
            if suggesting {
                l.item(ui, "inset", |ui| ui.gap_h(8.0));
                let terms: Vec<String> = st.find.suggestions.iter().filter(|s| s.to_lowercase() != query.to_lowercase()).take(3).cloned().collect();
                l.items(ui, terms.len(), |i| ("term", &terms[i]), |ui, i| {
                    let (go, fill) = term_row(ui, &MD_SEARCH, &terms[i], &MD_NORTH_WEST);
                    if fill { st.find.edit.with(|e| e.set(&terms[i])); st.type_query(&terms[i]) }
                    else if go { st.search_for(&terms[i]); ui.focus = 0 }
                });
                let ahead = st.find.ahead.clone();
                if ahead.is_empty() { return }
                l.item(ui, "line", |ui| crate::detail::divider_in(ui, GUTTER, GUTTER, t.outline.a(0.4)));
                l.items(ui, ahead.len(), |i| ("ahead", ahead[i].key()), |ui, i| match &ahead[i] {
                    Found::Top(s) | Found::Track(s) => match ahead_row(ui, s, &now) {
                        Did::Open => st.play_hit(s),
                        Did::More(at) => st.more_song(from_search(s), at, MenuFrom::Page),
                        Did::Nothing => {}
                    },
                    Found::Browse(b) => if browse_row(ui, b).clicked { st.open_hit(b) },
                });
                return;
            }
            match results {
                None if st.find.past.is_empty() => l.item(ui, "empty", |ui| { message(ui, tr(s::SEARCH_EMPTY), None); }),
                None => past_searches(st, ui, l, &now),
                Some(Load::Loading) => songs_skeleton(ui, l, 8, Filter::EVERY[st.find.filter] == Filter::Artists, 1.0),
                Some(Load::Failed(e)) => l.item(ui, "error", |ui| { message(ui, &e, None); }),
                Some(Load::Done(r)) => found(st, ui, l, &r.rows, &now),
            }
        });
    });
}
fn found(st: &mut State, ui: &mut Ui, l: &mut List, rows: &[Found], now: &Now) {
    let t = ui.theme;
    let filter = Filter::EVERY[st.find.filter];
    let all = filter == Filter::All;
    if let Some(s) = rows.iter().find_map(|f| if let Found::Top(s) = f { Some(s) } else { None }).filter(|_| all) { l.item(ui, "top", |ui| top_result(st, ui, s)) }
    let of = |f: fn(&Found) -> bool| rows.iter().filter(|x| f(x)).collect::<Vec<_>>();
    let parts: Vec<(Option<&str>, Vec<&Found>)> = if !all { vec![(None, rows.iter().filter(|f| !matches!(f, Found::Top(_))).collect())] } else {
        vec![
            (Some("Songs"), of(|f| matches!(f, Found::Track(_)))),
            (Some("Artists"), of(|f| matches!(f, Found::Browse(b) if b.kind == Kind::Artist))),
            (Some("Albums"), of(|f| matches!(f, Found::Browse(b) if b.kind == Kind::Album))),
            (Some("Playlists"), of(|f| matches!(f, Found::Browse(b) if b.kind == Kind::Playlist))),
            (Some("More"), of(|f| matches!(f, Found::Browse(b) if b.kind == Kind::Other))),
        ]
    };
    for (title, rows) in parts.into_iter().filter(|p| !p.1.is_empty()) {
        if let Some(title) = title { l.item(ui, ("title", title), |ui| { ui.text(m().pad4(GUTTER, 16.0, GUTTER, 6.0), title, t.t.title_small.c(t.on_surface)); }) }
        l.items(ui, rows.len(), |i| (title, rows[i].key(), i), |ui, i| {
            match rows[i] {
                Found::Track(s) | Found::Top(s) => match song_row(ui, m(), s, RowLook { now: Some(now), search: true, badge: true, ..RowLook::default() }) {
                    Did::Open => st.play_hit(s),
                    Did::More(at) => st.more_song(from_search(s), at, MenuFrom::Page),
                    Did::Nothing => {}
                },
                Found::Browse(b) => {
                    let c = browse_row(ui, b);
                    if c.clicked { st.open_hit(b) }
                    if c.held { st.more_hit(b, c.at) }
                }
            }
            if i + 1 < rows.len() { divider(ui, ROW_LINE, t.outline) }
        });
    }
    if st.find.more { songs_skeleton(ui, l, 3, filter == Filter::Artists, 1.0) }
}
fn top_result(st: &mut State, ui: &mut Ui, s: &Song) {
    let t = ui.theme;
    let c = ui.click();
    let mut did = Did::of(&c);
    let lifted = ui.lifting(c.id, (0.0, 0.0));
    let mut add = false;
    ui.col(m().fill_w().pad4(GUTTER, 18.0, GUTTER, 8.0).tap(&c), Arr::Start, START, |ui| {
        ui.text(m(), "Top result", t.t.label_large.c(t.on_surface));
        ui.gap_h(10.0);
        ui.row(m().fill_w(), Arr::Start, MID, |ui| {
            ui.image(track_size(72.0, s.is_video).clip(r(10.0)), &s.art(ROW_ART), if s.is_video { 128.0 } else { 72.0 }, Fit::Crop);
            ui.gap_w(14.0);
            ui.col(m().weight(1.0), Arr::Start, START, |ui| {
                ui.text(m(), s.title.as_str(), t.t.title_large.lines(2).c(t.on_surface));
                ui.gap_h(4.0);
                ui.text(m(), s.artist.as_str(), t.t.body_medium.one().c(t.on_surface_variant));
            });
            if !lifted { did = more_button(ui, m(), t.on_surface, 24.0).or(did) }
        });
        ui.gap_h(12.0);
        ui.row(m(), Arr::Gap(10.0), MID, |ui| {
            if outlined(ui, &MD_PLAY_ARROW, tr(s::PLAY)) { did = Did::Open }
            add = outlined(ui, &MD_PLAYLIST_ADD, tr(s::PLAYLIST_ACTION));
        });
    });
    if add { st.remember_song(s); return st.add_to_playlist(vec![s.clone()], None) }
    match did {
        Did::Open => st.play_hit(s),
        Did::More(at) => st.more_song(from_search(s), at, MenuFrom::Page),
        Did::Nothing => {}
    }
}
/// Material's outlined button, with an icon.
#[track_caller]
pub fn outlined(ui: &mut Ui, icon: &'static Icon, label: &str) -> bool {
    let t = ui.theme;
    let c = ui.click();
    ui.row(m().min_h(40.0).clip(CIRCLE).border(1.0, t.outline_variant(), CIRCLE).tap(&c).pad2(24.0, 8.0), Arr::Center, MID, |ui| {
        ui.icon_sized(icon, 24.0, t.on_surface);
        ui.gap_w(6.0);
        ui.text(m(), label, t.t.label_large.c(t.on_surface));
    });
    c.clicked
}
fn term_row(ui: &mut Ui, icon: &'static Icon, term: &str, end: &'static Icon) -> (bool, bool) {
    let t = ui.theme;
    let c = ui.click();
    let mut hit = false;
    ui.row(m().fill_w().tap(&c).pad4(GUTTER, 6.0, 8.0, 6.0), Arr::Start, MID, |ui| {
        ui.icon_sized(icon, 22.0, t.on_surface_variant);
        ui.gap_w(16.0);
        ui.text(m().weight(1.0), term, t.t.title_medium.one().c(t.on_background));
        hit = icon_button(ui, m(), end, 40.0, 18.0, t.on_surface_variant, true).clicked;
    });
    (c.clicked, hit)
}
fn ahead_row(ui: &mut Ui, s: &Song, now: &Now) -> Did {
    let t = ui.theme;
    let c = ui.click();
    ui.lifting(c.id, (GUTTER, GUTTER));
    ui.row(m().fill_w().tap(&c).pad2(GUTTER, 6.0), Arr::Start, MID, |ui| {
        ui.stack(track_size(52.0, s.is_video), Al::C, |ui| {
            ui.image(thumb_edge(m().match_parent().clip(r(8.0)), r(8.0), &t).bg(t.surface_variant), &s.art(ROW_ART), 93.0, Fit::Crop);
            if now.playing && now.song.as_ref().is_some_and(|n| n.id == s.id) { playing_bars(ui, m()) }
        });
        ui.gap_w(14.0);
        ui.col(m().weight(1.0), Arr::Start, START, |ui| {
            ui.text(m(), s.title.as_str(), t.t.title_medium.one().c(t.on_background));
            ui.gap_h(2.0);
            ui.text(m(), s.artist.as_str(), t.t.body_medium.one().c(t.on_surface_variant));
        });
    });
    Did::of(&c)
}
fn browse_row(ui: &mut Ui, b: &BrowseItem) -> Click {
    let t = ui.theme;
    let c = ui.click();
    let shape = if b.kind == Kind::Artist { CIRCLE } else { r(8.0) };
    ui.row(m().fill_w().tap(&c).pad2(GUTTER, 8.0), Arr::Start, MID, |ui| {
        ui.image(thumb_edge(m().size(52.0).clip(shape), shape, &t).bg(t.surface_variant), &art(b.thumb.as_deref(), ROW_ART), 52.0, Fit::Crop);
        ui.gap_w(14.0);
        ui.col(m().weight(1.0), Arr::Start, START, |ui| {
            ui.text(m(), b.title.as_str(), t.t.title_medium.one().c(t.on_background));
            ui.text(m(), if b.subtitle.trim().is_empty() { kind_name(b.kind) } else { &b.subtitle }, t.t.body_medium.one().c(t.on_surface_variant));
        });
    });
    c
}
fn past_searches(st: &mut State, ui: &mut Ui, l: &mut List, now: &Now) {
    let t = ui.theme;
    l.item(ui, "past", |ui| { ui.row(m().fill_w().pad2(GUTTER, 10.0), Arr::Start, MID, |ui| {
        ui.text(m().weight(1.0), tr(s::RECENT_SEARCHES), t.t.headline_medium.c(t.on_background));
        let c = ui.click();
        ui.stack(m().clip(CIRCLE).tap(&c).pad2(10.0, 4.0), Al::TL, |ui| { ui.text(m(), tr(s::CLEAR), t.t.title_medium.c(t.primary)); });
        if c.clicked { st.forget_search(None) }
    }); });
    let past = st.find.past.clone();
    l.items(ui, past.len(), |i| ("past", &past[i].id), |ui, i| {
        let p = &past[i];
        let c = ui.click();
        let mut gone = false;
        ui.row(m().fill_w().tap(&c).pad4(GUTTER, 6.0, 8.0, 6.0), Arr::Start, MID, |ui| {
            ui.stack(m().size(52.0), Al::C, |ui| {
                ui.image(thumb_edge(m().fill().clip(r(8.0)), r(8.0), &t).bg(t.surface_variant), &art(p.thumb.as_deref(), ROW_ART), 52.0, Fit::Inside);
                if p.track && now.playing && now.song.as_ref().is_some_and(|s| s.id == p.id) { playing_bars(ui, m()) }
            });
            ui.gap_w(14.0);
            ui.col(m().weight(1.0), Arr::Start, START, |ui| {
                ui.text(m(), p.title.as_str(), t.t.title_medium.one().c(t.on_background));
                ui.gap_h(2.0);
                let none = if p.track { "Track" } else { kind_name(p.kind) };
                ui.text(m(), if p.subtitle.trim().is_empty() { none } else { &p.subtitle }, t.t.body_medium.one().c(t.on_surface_variant));
            });
            gone = icon_button(ui, m(), &MD_CLOSE, 40.0, 18.0, t.on_surface_variant, true).clicked;
        });
        if gone { return st.forget_search(Some(&p.id)) }
        let song = Song { id: p.id.clone(), title: p.title.clone(), artist: p.subtitle.clone(), thumb: p.thumb.clone(), ..Song::default() };
        match Did::of(&c) {
            Did::Open if p.track => st.play_song(from_search(&song)),
            Did::Open => st.open_detail(BrowseItem { id: p.id.clone(), title: p.title.clone(), subtitle: p.subtitle.clone(), thumb: p.thumb.clone(), kind: crate::detail::kind_of(&p.id, p.kind) }),
            Did::More(at) if p.track => st.more_song(from_search(&song), at, MenuFrom::Page),
            _ => {}
        }
    });
}
fn library_results(st: &mut State, ui: &mut Ui, l: &mut List, query: &str, now: &Now) {
    let t = ui.theme;
    if query.is_empty() { return l.item(ui, "none", |ui| { message(ui, tr(s::SEARCH_LIBRARY_EMPTY), None); }) }
    let songs: Rc<Vec<Song>> = st.kept_matching(query);
    if songs.is_empty() { return l.item(ui, "none", |ui| { message(ui, &trf(s::SEARCH_LIBRARY_NO_RESULTS, &[&query]), None); }) }
    l.items(ui, songs.len(), |i| (&songs[i].id, i), |ui, i| {
        match song_row(ui, m(), &songs[i], RowLook { now: Some(now), search: true, badge: true, ..RowLook::default() }) {
            Did::Open => {
                let from = |s: &Song| Song { source: Some(tr(s::LOCAL_MUSIC).into()), source_type: Some(SourceType::Browse), source_id: Some(crate::detail::LOCAL_MUSIC.into()), ..s.clone() };
                st.play_songs(songs.iter().map(from).collect(), i, None)
            }
            Did::More(at) => st.more_song(songs[i].clone(), at, MenuFrom::Page),
            Did::Nothing => {}
        }
        if i + 1 < songs.len() { divider(ui, ROW_LINE, t.outline) }
    });
}
