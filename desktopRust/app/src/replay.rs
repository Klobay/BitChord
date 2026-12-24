//! Replay: what was listened to, as a page of charts, and as a story told a page at a time.
use crate::art;
use crate::cfg;
use crate::icons::*;
use crate::parts::*;
use crate::state::*;
use crate::strings::*;
use bcore::model::{art as sized, Kind, Song, SourceType, CARD_ART, HEADER_ART, ROW_ART};
use bcore::stats::{self, Period, Summary};
use kit::*;
use std::rc::Rc;
use std::sync::Arc;

/// How often what was heard is written into the statistics.
const SAMPLE: u64 = 5_000;
/// More than this between two samples is a jump, not listening.
const MOST_HEARD: i64 = 15_000;
/// Half a song makes a play, or three minutes of it.
const PLAY: i64 = 180_000;
/// How long a page of the story stays.
const PAGE: f32 = 14.0;
const CHART: usize = 5;
const SIDE: f32 = GUTTER + 4.0;
const RATIO: f32 = 1.586;

/// What one place shows: the library always all of it, the page what was picked there.
#[derive(Clone)]
struct Shown { period: Period, summary: Option<Arc<Summary>>, loading: bool }
struct Story { summary: Arc<Summary>, pages: Vec<Page>, at: usize, next: Option<(usize, Anim)>, progress: f32, seen: f64 }
#[derive(Default)]
struct Watch { on: Option<(String, bool)>, run: u64, was: i64, counted: std::collections::HashSet<String>, ticks: u32 }
pub struct Replay { library: Shown, page: Shown, since: Option<String>, landing: Page, landed: bool, story: Option<Story>, found: u64, watch: Watch }
impl Default for Replay {
    fn default() -> Replay {
        let all = Shown { period: Period::All, summary: None, loading: true };
        Replay { library: all.clone(), page: all, since: None, landing: Page::Intro, landed: false, story: None, found: 0, watch: Default::default() }
    }
}
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Page { Intro, Minutes, Artists, Songs, Albums, Genres, Habits, Summary }
const PAGES: [Page; 8] = [Page::Intro, Page::Minutes, Page::Artists, Page::Songs, Page::Albums, Page::Genres, Page::Habits, Page::Summary];

impl State {
    pub fn start_replay(&mut self) {
        stats::start(cfg::dir().join("listening"));
        let tasks = self.tasks.clone();
        bcore::facts::start(cfg::dir().join("artist_facts.json"), move || tasks.send(|st| {
            st.replay.found += 1;
            let n = st.replay.found;
            // One after another they come; the charts follow once they have stopped.
            st.later(1_200, move |st| if st.replay.found == n {
                if st.replay_open() { st.load_replay(true) } else if st.tab == LIBRARY { st.load_replay(false) }
            });
        }));
    }
    fn replay_open(&self) -> bool { self.pages.iter().any(|p| matches!(p.what, What::Replay)) }
    pub fn open_replay(&mut self) { self.open_replay_at(Page::Intro) }
    fn open_replay_at(&mut self, landing: Page) {
        let r = &mut self.replay;
        (r.landing, r.landed, r.page) = (landing, false, r.library.clone());
        self.open(What::Replay);
        self.load_replay(true);
    }
    fn load_replay(&mut self, page: bool) {
        bcore::facts::GENRES.store(cfg::REPLAY_GENRES.on(), std::sync::atomic::Ordering::Relaxed);
        let r = &mut self.replay;
        let s = if page { &mut r.page } else { &mut r.library };
        s.loading = s.summary.is_none();
        let period = s.period;
        self.tasks.run(move || (stats::summary(period), stats::months().first().and_then(|m| Some(format!("{}/{}", m.get(5..7)?, m.get(2..4)?)))), move |st, (summary, since)| {
            let r = &mut st.replay;
            r.since = since;
            let s = if page { &mut r.page } else { &mut r.library };
            if s.period == period { (s.summary, s.loading) = (Some(summary), false) }
        });
    }
    pub fn telling(&self) -> bool { self.replay.story.is_some() }
    pub fn close_story(&mut self) -> bool { self.replay.story.take().is_some() }
    fn tell(&mut self, from: Page) {
        let Some(s) = self.replay.page.summary.clone().filter(|s| !s.is_empty()) else { return };
        let pages: Vec<Page> = PAGES.into_iter().filter(|p| match p { Page::Albums => !s.albums.is_empty(), Page::Genres => !s.genres.is_empty(), _ => true }).collect();
        let at = pages.iter().position(|p| *p == from).unwrap_or(0);
        self.replay.story = Some(Story { summary: s, pages, at, next: None, progress: 0.0, seen: 0.0 });
    }

    // ---- What is heard ----

    /// Notices what plays, for as long as it does.
    pub fn follow_heard(&mut self) {
        let now = self.player.song().map(|s| (s.id.clone(), self.player.playing));
        if self.replay.watch.on == now { return }
        let at = (self.player.at() * 1000.0) as i64;
        let w = &mut self.replay.watch;
        let on = now.as_ref().is_some_and(|n| n.1);
        (w.on, w.was) = (now, at);
        w.run += 1;
        let run = w.run;
        if on { self.later(SAMPLE, move |st| st.sample(run)) }
    }
    fn sample(&mut self, run: u64) {
        if self.replay.watch.run != run { return }
        self.player.look();
        let (at, length) = ((self.player.at() * 1000.0) as i64, (self.player.length() * 1000.0) as i64);
        let Some(song) = self.player.song().cloned() else { return };
        let w = &mut self.replay.watch;
        if w.on.as_ref() != Some(&(song.id.clone(), self.player.playing)) { return }
        let ms = at - w.was;
        w.was = at;
        w.ticks += 1;
        if (1..=MOST_HEARD).contains(&ms) {
            let play = at >= if length > 0 { PLAY.min(length / 2) } else { PLAY } && w.counted.insert(song.id.clone());
            // Once in a while it is written down, in case the app never gets to close.
            let write = w.ticks % 24 == 0;
            self.tasks.go(move || { stats::heard(&song, ms, play); if write { stats::flush() } });
        }
        self.later(SAMPLE, move |st| st.sample(run));
    }
}

// ---- Words ----

fn grouped(n: i64) -> String {
    let d = n.to_string();
    d.chars().enumerate().flat_map(|(i, c)| [(i > 0 && (d.len() - i) % 3 == 0).then_some(','), Some(c)]).flatten().collect()
}
fn lasted(ms: i64) -> String {
    let m = ms / 60_000;
    match m { ..60 => trf(s::MINUTES_SHORT, &[&m]), 60..1440 => trf(s::HOURS_MINUTES_SHORT, &[&(m / 60), &(m % 60)]), _ => trf(s::MINUTES_GROUPED_SHORT, &[&grouped(m)]) }
}
fn count(k: Many, n: i64) -> String { manyf(k, n as usize, &[&grouped(n)]) }
fn plays(n: i32) -> String { count(s::REPLAY_PLAY_COUNT, n as i64) }
fn hour(h: usize) -> String {
    match h { 0 => tr(s::MIDNIGHT).into(), 12 => tr(s::MIDDAY).into(), 1..12 => trf(s::HOUR_AM, &[&h]), _ => trf(s::HOUR_PM, &[&(h - 12)]) }
}
/// `2026-04-02` as the day it is.
fn day(iso: &str) -> String {
    let n = |r: std::ops::Range<usize>| iso.get(r).and_then(|p| p.parse::<u32>().ok());
    n(5..7).zip(n(8..10)).map_or_else(|| iso.into(), |(m, d)| format!("{d} {}", month_name(m)))
}
fn label(p: Period) -> String {
    use chrono::Datelike;
    let now = chrono::Local::now();
    match p {
        Period::Week => "This week".into(),
        Period::Month => {
            let name = month_name(now.month());
            let mut c = name.chars();
            format!("{}{} {}", c.next().into_iter().flat_map(char::to_uppercase).collect::<String>(), c.as_str(), now.year())
        }
        Period::Year => now.year().to_string(),
        Period::All => tr(s::ALL_TIME).into(),
    }
}

struct Row { title: String, sub: Option<String>, art: Option<String>, ms: i64, plays: i32 }
fn songs(s: &Summary) -> Vec<Row> {
    s.songs.iter().take(CHART).map(|(s, h)| Row { title: s.title.clone(), sub: Some(s.artist.clone()).filter(|a| !a.trim().is_empty()), art: s.thumb.clone(), ms: h.ms, plays: h.plays }).collect()
}
fn named(all: &[stats::Ranked], sub: bool, art: bool) -> Vec<Row> {
    all.iter().take(CHART).map(|r| Row { title: r.title.clone(), sub: r.sub.clone().filter(|_| sub), art: r.art.clone().filter(|_| art), ms: r.ms, plays: r.plays }).collect()
}

// ---- Cards ----

struct Card { label: Str, value: String, detail: String, art: Option<String>, page: Page }
fn cards(s: &Summary) -> Vec<Card> {
    let mut out = vec![Card {
        label: s::MINUTES_LISTENED, value: grouped(s.ms / 60_000), detail: format!("{} · {}", plays(s.plays), label(s.period)),
        art: s.songs.first().and_then(|s| s.0.thumb.clone()), page: Page::Minutes,
    }];
    if let Some((song, h)) = s.songs.first() {
        out.push(Card { label: s::TOP_SONG, value: song.title.clone(), detail: format!("{} · {}", song.artist, plays(h.plays)), art: song.thumb.clone(), page: Page::Songs })
    }
    if let Some(a) = s.artists.first() {
        out.push(Card { label: s::TOP_ARTIST, value: a.title.clone(), detail: format!("{} · {}", lasted(a.ms), plays(a.plays)), art: a.art.clone(), page: Page::Artists })
    }
    if let Some(a) = s.albums.first() {
        let detail = a.sub.iter().cloned().chain([lasted(a.ms)]).collect::<Vec<_>>().join(" · ");
        out.push(Card { label: s::TOP_ALBUM, value: a.title.clone(), detail, art: a.art.clone(), page: Page::Albums })
    }
    out
}
/// Letters as if pressed out of metal.
fn embossed(ui: &mut Ui, mods: M, text: &str, style: TS) {
    ui.text(mods.draw_with(|d, letters| {
        let mut shadow = sk::Paint::default();
        shadow.set_image_filter(sk::image_filters::drop_shadow((0.0, 2.5), (2.8, 2.8), sk::Color::from_argb(0x99, 0, 0, 0), None, None, None));
        let c = d.c;
        c.save_layer(&sk::canvas::SaveLayerRec::default().paint(&shadow));
        c.save_layer(&Default::default());
        letters();
        let mut ink = vertical(&[WHITE, rgb(0xF3F4F8), rgb(0xC9CCD6)]).paint(d.w, d.h, d.dp);
        ink.set_blend_mode(sk::BlendMode::SrcIn);
        c.draw_rect(d.rect(), &ink);
        c.restore();
        c.restore();
    }), text, style.c(WHITE));
}
fn still_mesh(mods: M, colors: [Color; 5]) -> M { mods.draw(move |d| art::draw_mesh(d, &colors, 0.0)) }
fn mesh_of(st: &mut State, url: Option<&str>) -> [Color; 4] { url.and_then(|u| st.look(u)).map_or(art::FALLBACK, |l| l.mesh) }

fn card(ui: &mut Ui, card: &Card, mesh: [Color; 5], holder: &str, since: Option<&str>) -> bool {
    let c = ui.click();
    let t = ui.theme.t;
    let small = t.label_small.w(700);
    let mods = m().w(300.0).h(300.0 / RATIO).lift(16.0, r(20.0)).clip(r(20.0)).tap(&c);
    ui.stack(mods, Al::TL, |ui| {
        ui.space(still_mesh(m().fill(), mesh));
        ui.col(m().fill().bg_in(vertical_at(&[(0.0, BLACK.a(0.18)), (0.55, BLACK.a(0.30)), (1.0, BLACK.a(0.55))]), Shape::Rect).pad2(18.0, 16.0), Arr::Start, START, |ui| {
            ui.row(m().fill_w(), Arr::Start, START, |ui| {
                ui.text(m().weight(1.0), tr(s::YOUR_LISTENING_EXPERIENCE).to_uppercase(), small.ls(1.4).lh(13.0).c(WHITE.a(0.72)));
                ui.gap_w(10.0);
                ui.icon(m().size2(34.0, 22.0), &IC_LOGO, WHITE);
            });
            ui.space(m().weight(1.0));
            embossed(ui, m(), &card.value, t.headline_medium.sz(27.0).lh(30.0).w(800).lines(2));
            ui.text(m(), tr(card.label).to_uppercase(), small.ls(1.8).c(WHITE.a(0.65)));
            ui.space(m().weight(0.85));
            ui.row(m().fill_w(), Arr::Start, END, |ui| {
                let mono = |sz: f32| TS { family: Family::Mono, ..TS::new(sz, 600, 1.6) }.one();
                ui.col(m().weight(1.0), Arr::Start, START, |ui| {
                    let name = if holder.trim().is_empty() { tr(s::DEFAULT_REPLAY_HOLDER) } else { holder };
                    embossed(ui, m(), &name.to_uppercase(), mono(13.0));
                    ui.text(m(), &*card.detail, t.label_small.c(WHITE.a(0.6)).one());
                });
                if let Some(since) = since {
                    ui.gap_w(10.0);
                    ui.col(m(), Arr::Start, END, |ui| {
                        ui.text(m(), tr(s::MEMBER_SINCE).to_uppercase(), t.label_small.sz(7.0).lh(8.0).ls(0.8).align(TA::End).c(WHITE.a(0.55)));
                        embossed(ui, m(), since, mono(12.0));
                    });
                }
            });
        });
    });
    c.clicked
}
fn card_row(st: &mut State, ui: &mut Ui, s: &Summary, side: f32) -> Option<Page> {
    let all = cards(s);
    let holder = st.account.as_ref().map(|a| a.name.clone()).unwrap_or_default();
    let list = ui.list_state();
    let mut out = None;
    ui.list(m().fill_w(), &list, row().pad(side, side).gap(12.0), |ui, l| l.items(ui, all.len(), |i| i, |ui, i| {
        let mesh = art::slots(&mesh_of(st, all[i].art.as_deref()));
        if card(ui, &all[i], mesh, &holder, st.replay.since.clone().as_deref()) { out = Some(all[i].page) }
    }));
    out
}
/// Its cards at the top of the library.
pub fn entry(st: &mut State, ui: &mut Ui) {
    let new = ui.remember(|| true);
    if new.get() { new.set(false); st.load_replay(false) }
    let now = st.replay.library.clone();
    if now.loading {
        ui.row(m().fill_w().clip_box().pad4(GUTTER, 6.0, 0.0, 6.0), Arr::Gap(12.0), START, |ui| for i in 0..2 { ui.key(i, |ui| shimmer(ui, m().size2(300.0, 300.0 / RATIO), r(20.0))) });
        return;
    }
    let Some(s) = now.summary.filter(|s| !s.is_empty()) else { return };
    let mut go = None;
    ui.stack(m().fill_w().pad2(0.0, 6.0), Al::TL, |ui| go = card_row(st, ui, &s, GUTTER));
    if let Some(p) = go { st.open_replay_at(p) }
}

// ---- The page ----

pub fn page(st: &mut State, ui: &mut Ui, list: &Var<ListState>) {
    let now = st.replay.page.clone();
    let lead = now.summary.as_ref().and_then(|s| s.songs.first()).and_then(|s| s.0.thumb.clone());
    let mesh = art::slots(&mesh_of(st, lead.as_deref()));
    let dark = ui.theme.dark;
    let ink = if dark { WHITE } else { BLACK };
    let (top, bottom) = st.edges();
    if !st.replay.landed {
        let to = now.summary.as_ref().filter(|s| !s.is_empty()).map_or(0, |s| {
            let span = |n: usize| if n == 0 { 0 } else { n.min(CHART) + 2 };
            match st.replay.landing { Page::Songs => 3, Page::Artists => 3 + span(s.songs.len()), Page::Albums => 3 + span(s.songs.len()) + span(s.artists.len()), _ => 0 }
        });
        list.with(|l| l.jump(to, 0.0));
        st.replay.landed = now.summary.is_some();
    }
    let shade = if dark { [BLACK.a(0.30), BLACK.a(0.72), BLACK.a(0.88)] } else { [WHITE.a(0.25), WHITE.a(0.65), WHITE.a(0.82)] };
    ui.space(still_mesh(m().fill(), mesh));
    ui.space(m().fill().bg_in(vertical(&shade), Shape::Rect));
    ui.list(m().fill(), list, col().pad(top, bottom), |ui, l| {
        l.item(ui, "heading", |ui| heading(st, ui, &now, ink, dark));
        let Some(s) = now.summary.clone().filter(|s| !s.is_empty()) else {
            if now.loading { return l.item(ui, "loading", |ui| { ui.stack(m().fill_w().pad(64.0), Al::C, |ui| spinner(ui, m().size(40.0), 4.0, ink.a(0.6))); }) }
            return l.item(ui, "empty", |ui| empty(ui, now.period, ink));
        };
        l.item(ui, "cards", |ui| if let Some(p) = card_row(st, ui, &s, SIDE) { st.tell(p) });
        l.item(ui, "open", |ui| if action(ui, &BC_PLAY, tr(s::PLAY_YOUR_REPLAY), ink) { st.tell(Page::Intro) });
        if let Some(i) = chart(ui, l, s::TOP_SONGS, &songs(&s), false, ink) {
            let song = Song { source: Some(tr(s::REPLAY).into()), source_type: Some(SourceType::Replay), ..s.songs[i].0.clone() };
            st.play_song(song);
        }
        if let Some(i) = chart(ui, l, s::TOP_ARTISTS, &named(&s.artists, false, true), true, ink) { st.open_named(s.artists[i].id.clone(), &s.artists[i].title, None, Kind::Artist, None) }
        if let Some(i) = chart(ui, l, s::TOP_ALBUMS, &named(&s.albums, true, true), false, ink) {
            let a = &s.albums[i];
            st.open_named(a.id.clone(), &a.title, a.sub.as_deref(), Kind::Album, a.art.clone())
        }
        if !s.genres.is_empty() {
            chart(ui, l, s::TOP_GENRES, &named(&s.genres, false, false), false, ink);
        } else if cfg::REPLAY_GENRES.on() {
            l.item(ui, "genres-pending", |ui| note(ui, m().pad2(SIDE, 0.0), tr(s::GENRES_PENDING), ink));
        }
        l.item(ui, "habits", |ui| habits(ui, &s, ink));
        l.item(ui, "share", |ui| if action(ui, &MD_IOS_SHARE, tr(s::SHARE_MY_REPLAY), ink) { st.tell(Page::Summary) });
    });
}
fn heading(st: &mut State, ui: &mut Ui, now: &Shown, ink: Color, dark: bool) {
    let t = ui.theme.t;
    let name = |p: Period| tr(match p { Period::Week => s::REPLAY_PERIOD_WEEKLY, Period::Month => s::REPLAY_PERIOD_MONTHLY, Period::Year => s::REPLAY_PERIOD_YEARLY, Period::All => s::REPLAY_PERIOD_LIFETIME });
    ui.col(m().fill_w().pad4(SIDE, 48.0, SIDE, 18.0), Arr::Start, START, |ui| {
        ui.text(m(), tr(s::REPLAY), t.display_large.w(800).c(ink));
        ui.text(m(), label(now.summary.as_ref().map_or(now.period, |s| s.period)), t.title_medium.c(ink.a(0.6)));
        ui.gap_h(14.0);
        ui.row(m().fill_w().clip(r(12.0)).bg(ink.a(0.10)).pad(3.0), Arr::Gap(2.0), START, |ui| for p in Period::EVERY {
            ui.key(p, |ui| {
                let on = p == now.period;
                let c = ui.click();
                let back = ui.anim_color(if on { ink.a(0.92) } else { CLEAR }, tween(160.0));
                let words = if on { if dark { BLACK } else { WHITE } } else { ink.a(0.75) };
                ui.text(m().weight(1.0).clip(r(10.0)).bg(back).tap(&c).pad2(6.0, 8.0), name(p), t.label_medium.w(700).c(words).center().one());
                if c.clicked && !on { (st.replay.page.period, st.replay.landed) = (p, false); st.load_replay(true) }
            });
        });
    });
}
fn action(ui: &mut Ui, icon: &'static Icon, label: &str, ink: Color) -> bool {
    let c = ui.click();
    ui.row(m().pad2(SIDE, 18.0).fill_w().clip(r(14.0)).bg(ink.a(0.12)).tap(&c).pad2(16.0, 14.0), Arr::Start, MID, |ui| {
        ui.icon_sized(icon, 18.0, ink);
        ui.gap_w(12.0);
        let style = ui.theme.t.title_medium.c(ink);
        ui.text(m().weight(1.0), label, style);
        ui.icon_sized(&BC_CHEVRON_RIGHT, 16.0, ink.a(0.5));
    });
    c.clicked
}
fn section_title(ui: &mut Ui, mods: M, text: Str, ink: Color) {
    let style = ui.theme.t.headline_medium.w(800).c(ink);
    ui.text(mods.pad4(0.0, 8.0, 0.0, 10.0), tr(text), style);
}
fn note(ui: &mut Ui, mods: M, text: &str, ink: Color) { let style = ui.theme.t.body_medium.c(ink.a(0.6)); ui.text(mods, text, style); }
fn chart(ui: &mut Ui, l: &mut List, title: Str, rows: &[Row], round: bool, ink: Color) -> Option<usize> {
    if rows.is_empty() { return None }
    let mut out = None;
    l.item(ui, (title.0, "title"), |ui| section_title(ui, m().pad2(SIDE, 0.0), title, ink));
    l.items(ui, rows.len(), |i| (title.0, i, &rows[i].title), |ui, i| {
        let (row, t) = (&rows[i], ui.theme.t);
        let c = ui.click();
        ui.row(m().fill_w().tap(&c).pad2(SIDE, 7.0), Arr::Start, MID, |ui| {
            rank(ui, i);
            cover_of(ui, m(), row.art.as_deref(), &row.title, 48.0, if round { CIRCLE } else { r(6.0) }, ROW_ART);
            ui.gap_w(12.0);
            ui.col(m().weight(1.0), Arr::Start, START, |ui| {
                ui.text(m(), &*row.title, t.body_large.w(600).c(ink).one());
                let under = row.sub.iter().cloned().chain([lasted(row.ms)]).collect::<Vec<_>>().join(" · ");
                ui.text(m(), under, t.body_medium.c(ink.a(0.55)).one());
            });
            if row.plays > 0 { ui.text(m(), row.plays.to_string(), t.label_medium.c(ink.a(0.45))); }
        });
        if c.clicked { out = Some(i) }
    });
    l.item(ui, (title.0, "gap"), |ui| ui.gap_h(20.0));
    out
}
fn rank(ui: &mut Ui, i: usize) {
    let t = ui.theme.t;
    ui.text(m().w(28.0), (i + 1).to_string(), if i == 0 { t.title_large.c(ACCENT_RED) } else { t.title_medium.c(WHITE.a(0.45)) }.w(800));
}
/// A picture, or the first letter of what has none.
fn cover_of(ui: &mut Ui, mods: M, url: Option<&str>, name: &str, size: f32, shape: Shape, px: u32) {
    let mods = mods.size(size).clip(shape);
    if let Some(u) = url { ui.image(mods, &sized(Some(u), px), size * ui.dp, Fit::Crop); return }
    if name.trim().is_empty() { return ui.space(mods.bg(WHITE.a(0.10))) }
    let hue = (art::java_hash(name) as f32 % 360.0 + 360.0) % 360.0;
    let color = art::from_hsl([hue, 0.55, 0.45]);
    let back = Brush::Linear(vec![(0.0, color), (1.0, color.a(0.55))], (0.0, 0.0), (1.0, 1.0));
    ui.stack(mods.bg_in(back, Shape::Rect), Al::C, |ui| {
        let style = ui.theme.t.title_large.w(800).c(WHITE);
        ui.text(m(), name.chars().next().unwrap().to_uppercase().to_string(), style);
    });
}
fn habits(ui: &mut Ui, s: &Summary, ink: Color) {
    let t = ui.theme.t;
    ui.col(m().fill_w().pad2(SIDE, 0.0), Arr::Start, START, |ui| {
        section_title(ui, m(), s::LISTENING_SHAPE, ink);
        ui.gap_h(4.0);
        ui.row(m().fill_w(), Arr::Gap(10.0), START, |ui| for (name, n) in [(s::SONGS, s.songs.len()), (s::ARTISTS, s.artists.len()), (s::ALBUMS, s.albums.len())] {
            ui.col(m().weight(1.0).clip(r(14.0)).bg(ink.a(0.09)).pad2(0.0, 14.0), Arr::Start, MID, |ui| {
                ui.text(m(), n.to_string(), t.headline_medium.w(800).c(ink));
                ui.text(m(), tr(name), t.label_small.ls(1.0).c(ink.a(0.55)));
            });
        });
        if let Some(h) = s.peak_hour() { ui.gap_h(10.0); note(ui, m(), &trf(s::LISTEN_MOST_AROUND, &[&hour(h)]), ink) }
        if let Some((d, ms)) = &s.busiest { ui.gap_h(6.0); note(ui, m(), &trf(s::BIGGEST_DAY_NOTE, &[&day(d), &lasted(*ms)]), ink) }
    });
}
fn empty(ui: &mut Ui, p: Period, ink: Color) {
    let t = ui.theme.t;
    ui.col(m().fill_w().pad2(36.0, 48.0), Arr::Start, MID, |ui| {
        ui.icon_sized(&BC_CLOCK, 44.0, ink.a(0.4));
        ui.gap_h(16.0);
        ui.text(m(), tr(s::NOT_ENOUGH_LISTENING), t.title_large.c(ink).center());
        ui.gap_h(8.0);
        ui.text(m(), tr(match p { Period::Week => s::NOT_ENOUGH_THIS_WEEK, Period::Month => s::NOT_ENOUGH_THIS_MONTH, _ => s::REPLAY_EMPTY_DESCRIPTION }), t.body_medium.c(ink.a(0.6)).center());
    });
}

// ---- The story ----

/// The picture whose colours a page of the story is in.
fn story_art(s: &Summary, page: Page) -> Option<String> {
    let first = match page {
        Page::Songs => s.songs.first().and_then(|s| s.0.thumb.clone()),
        Page::Artists => s.artists.first().and_then(|a| a.art.clone()),
        Page::Albums => s.albums.first().and_then(|a| a.art.clone()),
        _ => None,
    };
    if first.is_some() { return first }
    let mut pool: Vec<&String> = vec![];
    for u in s.songs.iter().filter_map(|s| s.0.thumb.as_ref()).chain(s.artists.iter().chain(&s.albums).filter_map(|a| a.art.as_ref())) { if !pool.contains(&u) { pool.push(u) } }
    // Kept in the order the pages were first told in.
    (!pool.is_empty()).then(|| pool[page as usize % pool.len()].clone())
}
fn story_colors(mesh: [Color; 4], page: Page) -> [Color; 5] {
    let turn = match page { Page::Intro => 0.0, Page::Minutes => 40.0, Page::Songs => 95.0, Page::Artists => 145.0, Page::Albums => 195.0, Page::Genres => 240.0, Page::Habits => 285.0, Page::Summary => 325.0 };
    art::slots(&mesh.map(|c| { let [h, s, l] = art::hsl(c); art::from_hsl([(h + turn) % 360.0, s, l]) }))
}
fn story_shade() -> M { m().fill().bg_in(vertical_at(&[(0.0, BLACK.a(0.45)), (0.35, BLACK.a(0.10)), (1.0, BLACK.a(0.34))]), Shape::Rect) }

pub fn story(st: &mut State, ui: &mut Ui) {
    let Some(mut now) = st.replay.story.take() else { return };
    let mut over = false;
    let mut save = None;
    let back = ui.click();
    let (w, h) = (ui.w / ui.dp, ui.h / ui.dp);
    let (w, h) = if w / h < 9.0 / 16.0 { (w, w * 16.0 / 9.0) } else { (h * 9.0 / 16.0, h) };
    let stage = hash((back.id, "stage"));

    let moving = match &mut now.next {
        Some((to, a)) => {
            let x = ui.run(a);
            if a.running { Some((*to, x)) } else { (now.at, now.next, now.progress) = (*to, None, 0.0); None }
        }
        None => None,
    };
    let last = now.at + 1 == now.pages.len();
    // By the clock, however slowly it draws; but not for a time it wasn't seen.
    let passed = (ui.now - std::mem::replace(&mut now.seen, ui.now)).min(0.5) as f32;
    if moving.is_none() && !back.pressed {
        now.progress += passed / PAGE;
        ui.animate();
        if now.progress >= 1.0 {
            if last { over = true } else {
                let mut a = Anim::new(0.0);
                a.to(1.0, spring(1.0, 1500.0), ui.now);
                (now.next, now.progress) = (Some((now.at + 1, a)), 0.0);
            }
        }
    }
    let page = now.pages[now.at];
    // The next page's colours are asked for early, so that it opens in them.
    if let Some(p) = now.pages.get(now.at + 1) { mesh_of(st, story_art(&now.summary, *p).as_deref()); }
    let mesh = story_colors(mesh_of(st, story_art(&now.summary, page).as_deref()), page);
    ui.stack(m().fill().bg(BLACK).block(), Al::C, |ui| {
        ui.stack(m().size2(w, h).clip_box().bg(rgb(0x17171A)).place(stage).tap_plain(&back), Al::TL, |ui| {
            ui.space(still_mesh(m().fill(), mesh));
            ui.space(story_shade());
            let wide = w * ui.dp;
            for (i, x) in [(now.at, moving.map_or(0.0, |m| -m.1)), (moving.map_or(now.at, |m| m.0), moving.map_or(0.0, |m| 1.0 - m.1))].into_iter().take(1 + moving.is_some() as usize) {
                ui.key(i, |ui| ui.stack(m().fill().shift(x * wide, 0.0), Al::TL, |ui| if story_page(ui, now.pages[i], &now.summary, true) { save = Some(now.pages[i]) }));
            }
            over |= chrome(ui, &now);
        });
    });
    if back.clicked {
        let left = ui.rect(stage).is_some_and(|b| back.at.0 < b.0 + b.w() * 0.32);
        if !left && last { over = true } else { (now.at, now.next, now.progress) = (if left { now.at.saturating_sub(1) } else { now.at + 1 }, None, 0.0) }
    }
    if let Some(p) = save {
        let mesh = mesh_of(st, story_art(&now.summary, p).as_deref());
        let s = now.summary.clone();
        st.tasks.run(move || keep_card(&s, p, mesh), |st, file| match file {
            Ok(f) => st.notify(format!("Saved to {f}")),
            Err(e) => { bcore::log!("replay: could not draw the card: {e}"); st.notify(tr(s::COULDNT_DRAW_PICTURE)) }
        });
    }
    if !over { st.replay.story = Some(now) }
}
fn title_of(period: Period) -> String {
    let l = label(period);
    if l.len() == 4 && l.bytes().all(|b| b.is_ascii_digit()) { format!("Replay {}", &l[2..]) } else { format!("Replay · {l}") }
}
fn chrome(ui: &mut Ui, now: &Story) -> bool {
    let style = ui.theme.t.title_medium.w(700);
    let c = ui.click();
    ui.col(m().fill_w().pad2(20.0, 0.0), Arr::Start, START, |ui| {
        ui.row(m().fill_w().pad4(0.0, 10.0, 0.0, 0.0), Arr::End, START, |ui| ui.icon(m().size(30.0).clip(CIRCLE).tap(&c).pad(4.0), &MD_CLOSE, WHITE));
        ui.gap_h(6.0);
        ui.row(m().fill_w(), Arr::Gap(4.0), START, |ui| for i in 0..now.pages.len() {
            let part = if i < now.at { 1.0 } else if i > now.at { 0.0 } else { now.progress.clamp(0.0, 1.0) };
            ui.space(m().weight(1.0).h(2.5).clip(r(2.0)).bg(WHITE.a(0.28)).draw(move |d| { d.c.draw_rect(sk::Rect::from_wh(d.w * part, d.h), &fill(WHITE)); }));
        });
        ui.gap_h(14.0);
        ui.row(m().fill_w(), Arr::Start, MID, |ui| {
            ui.text(m().weight(1.0), title_of(now.summary.period), style.c(WHITE));
            ui.icon(m().size2(26.0, 17.0), &IC_LOGO, WHITE.a(0.9));
            ui.gap_w(7.0);
            ui.text(m(), "BitChord", style.c(WHITE.a(0.9)));
        });
    });
    c.clicked
}
/// One page of it. Says whether to keep a picture of it.
fn story_page(ui: &mut Ui, page: Page, s: &Summary, share: bool) -> bool {
    let c = ui.click_if(share);
    let t = ui.theme.t;
    let week = s.period == Period::Week;
    ui.col(m().fill().pad4(20.0, 96.0, 20.0, 18.0), Arr::Start, START, |ui| {
        ui.col(m().weight(1.0).fill_w(), Arr::Start, START, |ui| {
            let strong = |k: Str| (tr(k).to_string(), true);
            let plain = |k: Str| (tr(k).to_string(), false);
            let either = |a: Str, b: Str| plain(if week { a } else { b });
            let head = match page {
                Page::Intro => vec![plain(s::REPLAY_INTRO_START), ("Replay".into(), true), plain(s::REPLAY_INTRO_END)],
                Page::Minutes => vec![plain(s::REPLAY_MINUTES_START), (count(s::REPLAY_MINUTES_UNIT, s.ms / 60_000), true), plain(s::REPLAY_MINUTES_END)],
                Page::Songs => vec![plain(s::REPLAY_SONGS_START), (count(s::REPLAY_SONG_COUNT, s.plays as i64), true), either(s::REPLAY_SONGS_END_WEEK, s::REPLAY_SONGS_END)],
                Page::Artists => vec![either(s::REPLAY_ARTIST_START_WEEK, s::REPLAY_ARTIST_START), strong(s::REPLAY_ARTIST_FOCUS), plain(s::REPLAY_ARTIST_END)],
                Page::Albums => vec![plain(s::REPLAY_ALBUM_START), strong(s::REPLAY_ALBUM_FOCUS), plain(s::REPLAY_ALBUM_END)],
                Page::Genres => vec![plain(s::REPLAY_GENRE_START), strong(s::REPLAY_GENRE_FOCUS), plain(s::REPLAY_GENRE_END)],
                Page::Habits => vec![plain(s::REPLAY_HABITS_START), (count(s::REPLAY_SONG_COUNT, s.songs.len() as i64), true), plain(s::REPLAY_HABITS_MIDDLE),
                    (count(s::REPLAY_ARTIST_COUNT, s.artists.len() as i64), true)],
                Page::Summary => vec![plain(s::REPLAY_SUMMARY_START), (if week { tr(s::REPLAY_SUMMARY_END_WEEK).into() } else { in_english(s.period) }, true), ("in music.".into(), false)],
            };
            let look = t.display_large.sz(30.0).lh(37.0);
            let mut spans: Vec<(String, TS)> = vec![];
            for (text, bold) in head {
                if !spans.is_empty() { spans.push((" ".into(), look.w(600).c(WHITE.a(0.62)))) }
                spans.push((text, if bold { look.w(800).c(WHITE) } else { look.w(600).c(WHITE.a(0.62)) }));
            }
            if page == Page::Habits { spans.push((".".into(), look.w(600).c(WHITE.a(0.62)))) }
            ui.rich(m().fill_w(), spans);
            match page {
                Page::Intro => {
                    collage(ui, s);
                    ui.text(m(), tr(s::REPLAY_PRIVATE_COUNTING), t.body_medium.c(WHITE.a(0.5)));
                }
                Page::Minutes => {
                    collage(ui, s);
                    let hours = s.ms / 3_600_000;
                    let mut text = if hours >= 1 { trf(s::REPLAY_HOURS_ACROSS, &[&grouped(hours)]) + ", " } else { format!("{} ", tr(s::REPLAY_ACROSS)) };
                    text += &plays(s.plays);
                    if let Some(h) = s.peak_hour() { text += &format!(", mostly around {}", hour(h)) }
                    ui.text(m(), text + ".", t.body_large.c(WHITE.a(0.62)));
                }
                Page::Songs => leaders(ui, &songs(s), false),
                Page::Artists => leaders(ui, &named(&s.artists, false, true), true),
                Page::Albums => leaders(ui, &named(&s.albums, true, true), false),
                Page::Genres => genres(ui, &named(&s.genres, false, false)),
                Page::Habits => {
                    ui.space(m().weight(1.0));
                    let stat = |ui: &mut Ui, value: String, label: String| { ui.col(m().pad4(0.0, 0.0, 0.0, 22.0), Arr::Start, START, |ui| {
                        ui.text(m(), value, t.headline_large.w(800).c(WHITE));
                        ui.text(m(), label, t.body_medium.c(WHITE.a(0.58)));
                    }); };
                    if !s.albums.is_empty() { stat(ui, grouped(s.albums.len() as i64), tr(s::DIFFERENT_ALBUMS).into()) }
                    if let Some((d, ms)) = &s.busiest { stat(ui, day(d), trf(s::YOUR_BIGGEST_DAY, &[&lasted(*ms)])) }
                    if let Some(h) = s.peak_hour() { stat(ui, hour(h), tr(s::WHEN_YOU_LISTEN_THE_MOST).into()) }
                    ui.gap_h(8.0);
                }
                Page::Summary => {
                    ui.gap_h(20.0);
                    let first = |r: &[stats::Ranked]| r.first().map(|r| r.title.clone());
                    let lines = [(s::MINUTES, Some(grouped(s.ms / 60_000))), (s::TOP_SONG, s.songs.first().map(|s| s.0.title.clone())), (s::TOP_ARTIST, first(&s.artists)),
                        (s::TOP_ALBUM, first(&s.albums)), (s::TOP_GENRE, first(&s.genres))];
                    for (name, value) in lines {
                        let Some(value) = value else { continue };
                        ui.row(m().fill_w().pad2(0.0, 9.0), Arr::Start, MID, |ui| {
                            ui.text(m().w(96.0), tr(name), t.body_medium.c(WHITE.a(0.5)));
                            ui.text(m().weight(1.0), value, t.title_medium.w(700).c(WHITE).one());
                        });
                    }
                    ui.space(m().weight(1.0));
                    ui.text(m(), tr(s::TAP_SHARE_FOR_PICTURE), t.body_large.c(WHITE.a(0.55)));
                }
            }
        });
        ui.row(m().fill_w(), Arr::End, START, |ui| {
            if !share { return ui.gap_h(44.0) }
            ui.stack(m().size(44.0).clip(CIRCLE).bg(WHITE.a(0.18)).tap(&c), Al::C, |ui| ui.icon_sized(&MD_IOS_SHARE, 20.0, WHITE));
        });
    });
    c.clicked
}
/// What the summary calls its period, which the old app never translated.
fn in_english(p: Period) -> String {
    match p { Period::All => "All time".into(), Period::Month => chrono::Local::now().format("%B %Y").to_string(), p => label(p) }
}
fn leaders(ui: &mut Ui, rows: &[Row], round: bool) {
    let Some(lead) = rows.first() else { return };
    let t = ui.theme.t;
    let shape = if round { CIRCLE } else { r(10.0) };
    ui.gap_h(18.0);
    ui.row(m().fill_w(), Arr::Start, MID, |ui| {
        cover_of(ui, m().lift(18.0, shape), lead.art.as_deref(), &lead.title, 116.0, shape, HEADER_ART);
        ui.gap_w(16.0);
        ui.col(m().weight(1.0), Arr::Start, START, |ui| {
            ui.text(m(), &*lead.title, t.headline_medium.sz(26.0).lh(30.0).w(800).c(WHITE).lines(3));
            if let Some(sub) = &lead.sub { ui.text(m(), &**sub, t.body_large.c(WHITE.a(0.7)).one()); }
            ui.gap_h(4.0);
            ui.text(m(), format!("{} · {}", lasted(lead.ms), plays(lead.plays)), t.body_medium.c(WHITE.a(0.55)));
        });
    });
    ui.space(m().weight(1.0));
    for (i, row) in rows.iter().enumerate().skip(1) {
        ui.key(i, |ui| ui.row(m().fill_w().pad2(0.0, 6.0), Arr::Start, MID, |ui| {
            rank(ui, i);
            cover_of(ui, m(), row.art.as_deref(), &row.title, 36.0, shape, ROW_ART);
            ui.gap_w(12.0);
            ui.text(m().weight(1.0), &*row.title, t.body_large.w(600).c(WHITE.a(0.92)).one());
            ui.text(m(), lasted(row.ms), t.label_medium.c(WHITE.a(0.5)));
        }));
    }
}
fn genres(ui: &mut Ui, rows: &[Row]) {
    let Some(lead) = rows.first() else { return };
    let t = ui.theme.t;
    ui.space(m().weight(1.0));
    ui.text(m(), &*lead.title, t.display_large.sz(60.0).lh(62.0).w(800).c(WHITE).lines(2));
    ui.text(m(), lasted(lead.ms), t.title_medium.c(WHITE.a(0.6)));
    ui.gap_h(22.0);
    for (i, row) in rows.iter().enumerate().skip(1) {
        ui.key(i, |ui| ui.row(m().fill_w().pad2(0.0, 5.0), Arr::Start, MID, |ui| {
            rank(ui, i);
            ui.text(m().weight(1.0), &*row.title, t.title_medium.w(600).c(WHITE.a(0.85)));
            ui.text(m(), lasted(row.ms), t.label_medium.c(WHITE.a(0.45)));
        }));
    }
    ui.gap_h(8.0);
}
fn collage(ui: &mut Ui, s: &Summary) {
    fn some<'a>(all: impl Iterator<Item = &'a String>, not: &[&String]) -> Vec<&'a String> {
        let mut out: Vec<&String> = vec![];
        for u in all { if !out.contains(&u) && !not.contains(&u) { out.push(u) } if out.len() == 3 { break } }
        out
    }
    let covers = some(s.songs.iter().filter_map(|s| s.0.thumb.as_ref()), &[]);
    let faces = some(s.artists.iter().filter_map(|a| a.art.as_ref()), &covers);
    ui.space(m().weight(1.0));
    if !covers.is_empty() || !faces.is_empty() {
        const SQUARES: [(f32, f32, f32, f32); 3] = [(0.26, 0.34, 168.0, -3.0), (0.05, 0.10, 88.0, -9.0), (0.62, 0.04, 72.0, 7.0)];
        const ROUNDS: [(f32, f32, f32, f32); 3] = [(0.02, 0.62, 62.0, 0.0), (0.70, 0.34, 76.0, 0.0), (0.44, 0.78, 66.0, 0.0)];
        let at = hash((ui.id(), "collage"));
        let w = ui.rect(at).map_or(0.0, |b| b.w() / ui.dp);
        ui.stack(m().fill_w().h(300.0).place(at), Al::TL, |ui| {
            let each = covers.iter().zip(SQUARES).map(|e| (e, r(4.0))).chain(faces.iter().zip(ROUNDS).map(|e| (e, CIRCLE)));
            for (i, ((url, (x, y, size, turn)), shape)) in each.enumerate() {
                let mods = m().offset(w * x, 300.0 * y).layer(Layer { turn, ..Layer::default() }).lift(18.0, shape);
                ui.key(i, |ui| cover_of(ui, mods, Some(url), "", size, shape, CARD_ART));
            }
        });
    }
    ui.space(m().weight(1.0));
}

// ---- A picture of it ----

/// Draws a page of the story to a file among the pictures, and says where.
fn keep_card(s: &Summary, page: Page, mesh: [Color; 4]) -> Result<String, String> {
    const DP: f32 = 2.75;
    let home = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).ok_or("no home folder")?;
    let folder = std::path::Path::new(&home).join("Pictures").join("BitChord");
    std::fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
    let png = art::with_motion(false, || {
        let mut ui = Ui::new(Fonts::new(Rc::new(crate::font)), Images::new(Arc::new(crate::net::picture), Arc::new(|| ()), 3));
        crate::shell::dress(&mut ui);
        ui.theme = Theme::dark().with_font(crate::shell::font());
        let mut paper = sk::surfaces::raster_n32_premul((1080, 1920))?;
        let colors = story_colors(mesh, page);
        // The pictures have a moment to come.
        for n in 0..60 {
            ui.frame(n as f64 * 0.04, 1080.0, 1920.0, DP, &mut |ui| card_page(ui, s, page, colors));
            std::thread::sleep(std::time::Duration::from_millis(40));
        }
        ui.paint(paper.canvas());
        paper.image_snapshot().encode(None, sk::EncodedImageFormat::PNG, None).map(|d| d.as_bytes().to_vec())
    }).ok_or("no picture came of it")?;
    let file = folder.join(format!("Replay {} {}.png", format!("{page:?}").to_lowercase(), bcore::text::now_ms()));
    std::fs::write(&file, png).map_err(|e| e.to_string())?;
    Ok(file.display().to_string())
}
fn card_page(ui: &mut Ui, s: &Summary, page: Page, colors: [Color; 5]) {
    let h = ui.h / ui.dp;
    ui.stack(m().fill().bg(rgb(0x17171A)), Al::TL, |ui| {
        ui.space(still_mesh(m().fill(), colors));
        ui.space(story_shade());
        ui.stack(m().fill_w().h(h + 31.0), Al::TL, |ui| { story_page(ui, page, s, false); });
        ui.row(m().fill_w().pad2(20.0, 36.0), Arr::Start, MID, |ui| {
            let style = ui.theme.t.title_medium.w(700).c(WHITE);
            ui.text(m().weight(1.0), format!("Replay · {}", label(s.period)), style);
            ui.icon(m().size2(26.0, 17.0), &IC_LOGO, WHITE.a(0.9));
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn numbers_are_said_plainly() {
        choose("en");
        assert_eq!([grouped(0), grouped(999), grouped(1_000), grouped(1_234_567)], ["0", "999", "1,000", "1,234,567"]);
        assert_eq!([hour(0), hour(9), hour(12), hour(21)], ["midnight", "9 AM", "midday", "9 PM"]);
        assert_eq!([lasted(59 * 60_000), lasted(61 * 60_000), lasted(1_500 * 60_000)], ["59 min", "1h 1m", &trf(s::MINUTES_GROUPED_SHORT, &[&"1,500"])]);
        assert_eq!((day("2026-04-02").as_str(), day("x").as_str()), ("2 April", "x"));
    }
}
