//! Putting the songs of a playlist in another order.
use crate::icons::*;
use crate::looks::Tint;
use crate::parts::*;
use crate::state::*;
use crate::strings::*;
use bcore::model::*;
use bcore::yt;
use kit::*;
use std::rc::Rc;

const SIDE: f32 = 22.0;
/// A row that is held: which, and how far under its top the pointer is.
#[derive(Clone)]
struct Hold { id: String, under: f32 }
pub struct Reorder { of: Playlist, was: Load<Rc<Vec<Song>>>, now: Vec<Song>, saving: bool, hold: Option<Hold>, list: Var<ListState> }
fn key(s: &Song) -> &String { s.set_id.as_ref().unwrap_or(&s.id) }
fn sets(v: &[Song]) -> Vec<String> { v.iter().filter_map(|s| s.set_id.clone()).collect() }

impl State {
    pub fn start_reorder(&mut self, of: Playlist) {
        let page = of.browse();
        if self.detail().is_none_or(|d| d.id != page) { self.open_detail(BrowseItem { id: page.clone(), title: of.title.clone(), subtitle: of.subtitle.clone(), thumb: of.thumb.clone(), kind: Kind::Playlist }) }
        let id = of.id.clone();
        self.reorder = Some(Reorder { of, was: Load::Loading, now: vec![], saving: false, hold: None, list: Var::default() });
        self.tasks.run(move || (yt::playlist_entries(&page), id), |st, (r, id)| if let Some(o) = st.reorder.as_mut().filter(|o| o.of.id == id && o.was.loading()) {
            match r {
                Ok(songs) => { o.now = songs.clone(); o.was = Load::Done(Rc::new(songs)) }
                Err(_) => o.was = Load::Failed(tr(s::FAILED).into()),
            }
        });
    }
    pub fn reordering(&self, page: &str) -> bool { self.reorder.as_ref().is_some_and(|o| o.of.browse() == page) }
    fn save_order(&mut self) {
        let Some(o) = &mut self.reorder else { return };
        let Load::Done(was) = &o.was else { return };
        o.saving = true;
        let (id, page, was, now, songs) = (o.of.id.clone(), o.of.browse(), sets(was), sets(&o.now), o.now.clone());
        self.tasks.run(move || (yt::reorder_playlist(&id, &was, &now).is_ok(), id), move |st, (ok, id)| {
            st.notify(tr(if ok { s::PLAYLIST_REORDERED } else { s::REORDER_FAILED }));
            if ok { st.each_detail(&page, |d| d.songs = Load::Done(Rc::new(songs.clone()))) }
            if let Some(o) = st.reorder.as_mut().filter(|o| o.of.id == id) { if ok { st.reorder = None } else { o.saving = false } }
        });
    }
}

pub fn page(st: &mut State, ui: &mut Ui, tint: Tint) {
    let Some(mut o) = st.reorder.take() else { return };
    let t = ui.theme;
    let (top, bottom) = st.edges();
    let changed = o.was.get().is_some_and(|w| w.iter().map(|s| &s.set_id).ne(o.now.iter().map(|s| &s.set_id)));
    let (mut close, mut save) = (false, false);
    ui.col(m().fill().bg(tint.background).pad4(0.0, top, 0.0, 0.0), Arr::Start, START, |ui| {
        ui.row(m().fill_w().pad4(8.0, 0.0, SIDE, 8.0), Arr::Start, MID, |ui| {
            close = icon_button(ui, m(), &MD_CLOSE, 48.0, 24.0, tint.on, true).clicked;
            ui.col(m().weight(1.0), Arr::Start, START, |ui| {
                ui.text(m(), tr(s::REORDER_SONGS), t.t.title_large.c(tint.on));
                ui.text(m(), o.of.title.as_str(), t.t.body_medium.one().c(tint.on_soft));
            });
            let on = changed && !o.saving;
            let c = ui.click_if(on);
            save = c.clicked;
            ui.stack(m().min_w(58.0).min_h(40.0).clip(CIRCLE).bg(WHITE.a(if on { 1.0 } else { 0.16 })).tap(&c).pad2(24.0, 8.0), Al::C, |ui| {
                if o.saving { spinner(ui, m().size(16.0), 2.0, tint.on) } else { ui.text(m(), tr(s::SAVE_ORDER), t.t.label_large.c(if on { BLACK } else { tint.on_soft })); }
            });
        });
        crate::detail::divider(ui, 0.0, tint.divider);
        match &o.was {
            Load::Loading => { ui.stack(m().fill_w().h(200.0), Al::C, |ui| spinner(ui, m().size(26.0), 2.5, tint.on)); }
            Load::Failed(e) => { ui.text(m().pad2(SIDE, 24.0), e.as_str(), t.t.body_medium.c(tint.on_soft)); }
            Load::Done(_) => songs(ui, &mut o, tint, bottom),
        }
    });
    if save { st.reorder = Some(o); st.save_order() } else if !close { st.reorder = Some(o) }
}
fn songs(ui: &mut Ui, o: &mut Reorder, tint: Tint, bottom: f32) {
    let list = o.list.clone();
    let id = ui.id();
    let free = !o.saving;
    let top = ui.rect(id).map_or(0.0, |b| b.1);
    let mut held = None;
    // Where the row that is held is now, and whose place it takes.
    if let Some((h, at)) = o.hold.clone().zip(ui.pressing_at()).filter(|_| free) {
        let me = o.now.iter().position(|s| *key(s) == h.id);
        let place = |i: usize| list.with(|l| l.shown.iter().find(|s| s.0 == i).copied());
        if let Some((i, size)) = me.and_then(|i| Some((i, place(i)?.2))) {
            let y = at.1 - top - h.under;
            let mid = y + size / 2.0;
            let to = list.with(|l| l.shown.iter().find(|s| s.0 != i && s.0 < o.now.len() && mid >= s.1 && mid <= s.1 + s.2).map(|s| s.0));
            if let Some(to) = to {
                let s = o.now.remove(i);
                o.now.insert(to, s);
                ui.animate();
            }
            let (view, back, on) = list.with(|l| (l.view, l.back, l.on));
            let zone = 56.0 * ui.dp;
            let way = if y < zone && back { -1.0 } else if y + size > view - zone && on { 1.0 } else { 0.0 };
            if way != 0.0 { let by = way * 900.0 * ui.dp * ui.dt.min(1.0 / 30.0); list.with(|l| l.offset += by); ui.animate() }
            held = Some(y);
        }
    }
    if held.is_none() { o.hold = None }
    let mut take = None;
    ui.stack(m().fill_w().weight(1.0).place(id).clip_box(), Al::TL, |ui| {
        ui.list(m().fill(), &list, col().pad(0.0, bottom).glide(true), |ui, l| {
            l.items(ui, o.now.len(), |i| key(&o.now[i]), |ui, i| {
                let song = &o.now[i];
                let on = o.hold.as_ref().is_some_and(|h| h.id == *key(song));
                if let Some(under) = row(ui, song, tint, free && o.hold.is_none(), if on { 0.0 } else { 1.0 }, false) { take = Some(Hold { id: key(song).clone(), under }) }
            });
            l.item(ui, "reorder-footer", |ui| ui.gap_h(24.0));
        });
        if let (Some(h), Some(y)) = (&o.hold, held) {
            if let Some(song) = o.now.iter().find(|s| *key(s) == h.id) { let y = y / ui.dp; ui.stack(m().fill_w().offset(0.0, y), Al::TL, |ui| { row(ui, song, tint, false, 1.0, true); }); }
        }
    });
    if take.is_some() { o.hold = take; ui.animate() }
}
/// How far under the top of the row the pointer is, when it was just taken hold of.
fn row(ui: &mut Ui, song: &Song, tint: Tint, free: bool, seen: f32, up: bool) -> Option<f32> {
    let t = ui.theme;
    let c = ui.click_if(free);
    let mut grip = false;
    let back = if up { Color { a: 1.0, ..tint.background.mix(Color { a: 1.0, ..tint.elevated }, tint.elevated.a) } } else { CLEAR };
    ui.row(m().fill_w().alpha(seen).bg(back).tap_plain(&c).pad4(SIDE, 8.0, 8.0, 8.0), Arr::Start, MID, |ui| {
        ui.image(thumb_edge(m().size(44.0).clip(r(7.0)), r(7.0), &t).bg(tint.elevated), &song.art(ROW_ART), 44.0, Fit::Crop);
        ui.gap_w(16.0);
        ui.col(m().weight(1.0), Arr::Start, START, |ui| {
            song_title(ui, m(), &song.title, song.explicit, t.t.body_large.c(tint.on));
            ui.text(m(), song.artist.as_str(), t.t.body_medium.one().c(tint.on_soft));
        });
        let id = ui.id();
        grip = free && ui.drag_on(id).started;
        ui.icon(m().size(48.0).hit(id, hit::DRAG).pad(12.0), &MD_DRAG_HANDLE, tint.on_soft);
    });
    let at = ui.pressing_at()?;
    (c.held || grip).then(|| at.1 - ui.rect(c.id).map_or(at.1, |b| b.1))
}
