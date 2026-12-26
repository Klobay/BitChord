//! Listening together: keeping what plays here and what a party plays the same, and the pages about it.
use crate::cfg;
use crate::icons::*;
use crate::parts::*;
use crate::player::Before;
use crate::settings::{self, badge, boxed, footer, group, header, rule, Row, INSET, TEXT_AT};
use crate::state::*;
use crate::strings::*;
use bcore::model::Song;
use bcore::party::*;
use kit::*;
use serde_json::json;
use std::sync::Arc;

const EVERY: u64 = 700;
/// How long a change made here is waited for before the party's word counts again.
const QUIET: i64 = 4500;

/// How far this computer has followed the party.
#[derive(Default)]
pub struct Sync {
    seen: (i64, i64, Option<String>),
    /// The party's word doesn't count until then.
    quiet: i64,
    /// A song asked for here that has yet to begin, before the party hears of it.
    begins: Option<String>,
    /// The numbers the party will have once it has heard what was done here.
    heard_at: Option<(i64, i64)>,
    publish: u64,
    round: u64,
    drift: Drift,
    /// Not listened to here, while the party goes on.
    away: bool,
    autoplay: Option<bool>,
    supply: Option<(bool, bool)>,
    /// Songs sent to the party that haven't come back yet.
    sent: Option<(String, i64)>,
    before: Option<Before>,
}
pub fn keep() -> Keep { Keep { get: |k| cfg::text(k, ""), set: cfg::set } }

impl State {
    /// Whether songs like these follow when the queue has run out.
    pub fn goes_on(&self) -> bool { if self.party.inside() { self.party.playback.autoplay_enabled } else { cfg::AUTOPLAY.on() } }
    /// Whether it is this computer that looks for them.
    pub fn supplies(&self) -> bool { !self.party.inside() || self.party.you.as_ref().is_some_and(|y| self.party.supplier() == Some(&y.member_id)) }
    pub fn waiting_suggestions(&self) -> Option<usize> {
        let (p, id) = (&self.party, &self.player.song()?.id);
        p.queue.place(&p.playback, id).filter(|_| p.inside()).map(|_| p.queue.following(&p.playback, id).iter().filter(|t| t.from_autoplay).count())
    }
    /// Gives the party songs to go on with, one lot at a time, and only once it plays what they are to follow.
    pub fn supply(&mut self, run: u64, after: String, more: Vec<Song>, next: bool) {
        let p = &self.party;
        if !p.inside() || !self.player.searching(run, &after) { return }
        if self.sync.sent.is_some() || self.sync.begins.is_some() || p.queue.place(&p.playback, &after).is_none() {
            return self.later(100, move |st| st.supply(run, after, more, next));
        }
        self.player.found();
        let p = &self.party;
        let ahead = p.queue.following(&p.playback, &after);
        let room = bcore::queue::SUGGESTED.saturating_sub(ahead.iter().filter(|t| t.from_autoplay).count());
        let new: Vec<Track> = more.iter().filter(|s| !ahead.iter().any(|t| t.video_id == s.id)).take(room).map(|s| Track::of(s, 0)).collect();
        if let Some(first) = new.first().map(|t| t.video_id.clone()) {
            self.sync.sent = Some((first.clone(), p.queue.seq));
            self.together.control("queueAdd", json!({ "tracks": new, "playNext": false }));
            self.later(5000, move |st| if st.sync.sent.as_ref().is_some_and(|s| s.0 == first) { st.sync.sent = None; st.player.forget_suggestions() });
        }
        if next { self.together.control("next", json!({})) }
    }

    /// Something about the party is different.
    pub fn party_came(&mut self) {
        let now = self.together.party();
        let was = std::mem::replace(&mut self.party, now.clone());
        let entered = now.inside() && !was.inside();
        if entered && self.sync.before.is_none() { self.leave_phone(); self.sync.before = Some(self.player.before()) }
        self.player.share(now.inside(), now.locked());
        if was.inside() && !now.inside() {
            let before = self.sync.before.take();
            self.sync = Sync { round: self.sync.round + 1, publish: self.sync.publish + 1, ..Sync::default() };
            self.player.forget_suggestions();
            if let Some(b) = before { self.go_back_to(b) }
            self.follow();
            return;
        }
        if !now.inside() { return }
        if entered {
            self.sync.round += 1;
            self.again(self.sync.round);
        }
        if was.locked() != now.locked() { self.follow() }
        let y = &mut self.sync;
        if y.sent.as_ref().is_some_and(|s| now.queue.seq > s.1 && now.queue.items.iter().any(|t| t.video_id == s.0)) { y.sent = None }
        let key = (now.playback.seq, now.queue.seq, now.code.clone());
        if y.seen != key {
            let queued = y.seen.1 != key.1;
            y.seen = key;
            if y.begins.is_none() && y.heard_at.is_some_and(|h| now.playback.seq >= h.0 && now.queue.seq >= h.1) { y.quiet = 0 }
            self.reconcile();
            if queued && self.goes_on() && self.player.ran_dry() { self.player.forget_suggestions(); self.suggest(false) }
        }
        let supply = Some((self.goes_on(), self.supplies()));
        if self.sync.supply != supply {
            self.sync.supply = supply;
            if supply == Some((true, true)) { self.player.forget_suggestions(); self.suggest(false) }
        }
    }
    fn again(&mut self, round: u64) {
        self.later(EVERY, move |st| if round == st.sync.round && st.party.inside() { st.reconcile(); st.again(round) });
    }
    /// Something was done here that the others are to hear of. `begins` is a song that has yet to.
    pub fn intent(&mut self, begins: Option<String>) {
        if !self.party.inside() || self.party.locked() { return }
        let begins = begins.or_else(|| self.player.song().filter(|_| self.player.loading).map(|s| s.id.clone()));
        let y = &mut self.sync;
        (y.begins, y.heard_at) = (begins.clone(), None);
        y.quiet = if begins.is_some() { i64::MAX } else { ticks() + QUIET };
        y.publish += 1;
        let run = y.publish;
        self.later(120, move |st| st.publish_once(run, begins, 100));
    }
    fn publish_once(&mut self, run: u64, begins: Option<String>, tries: u32) {
        if run != self.sync.publish { return }
        let Some(id) = &begins else { return self.tell_party() };
        if !self.player.loading && self.player.song().is_some_and(|s| s.id == *id) {
            (self.sync.begins, self.sync.quiet) = (None, ticks() + QUIET);
            return self.tell_party();
        }
        if tries == 0 { (self.sync.begins, self.sync.quiet) = (None, 0); return }
        self.later(100, move |st| st.publish_once(run, begins, tries - 1));
    }
    /// Tells the party what plays here, and what follows.
    fn tell_party(&mut self) {
        let (p, t) = (self.party.clone(), self.together.clone());
        let Some(song) = self.player.song().filter(|s| s.local_path.is_none() && s.local_uri.is_none()).cloned() else { return };
        if !p.inside() || self.player.loading { return }
        let (length, at, playing) = ((self.player.length() * 1000.0) as i64, (self.player.at() * 1000.0) as i64, self.player.playing);
        let (mut played, mut queued) = (0, 0);
        let (line, on) = shared(&self.player.queue.songs, self.player.queue.index, &song.id, length);
        let same = |a: &[Track], b: &[Track]| a.len() == b.len() && a.iter().zip(b).all(|(a, b)| a.video_id == b.video_id && a.from_autoplay == b.from_autoplay);
        let there = p.queue.place(&p.playback, &song.id);
        if !matches!((there, on), (Some(a), Some(b)) if same(&line[b..], &p.queue.items[a..])) {
            t.control("setQueue", json!({ "queue": line, "queueIndex": on.map_or(-1, |i| i as i64) }));
            queued += 1;
        }
        let what = if p.playback.track.as_ref().is_none_or(|t| t.video_id != song.id) {
            Some(("setTrack", json!({ "track": Track::of(&song, length), "positionMs": at, "isPlaying": playing })))
        } else if playing != p.playback.is_playing {
            Some((if playing { "play" } else { "pause" }, json!({ "positionMs": at })))
        } else if (at - t.at().unwrap_or(at)).abs() > 1000 { Some(("seek", json!({ "positionMs": at }))) } else { None };
        if let Some((action, more)) = what { t.control(action, more); played += 1 }
        self.sync.heard_at = Some((p.playback.seq + played, p.queue.seq + queued));
        if played + queued == 0 { self.sync.quiet = 0 }
    }
    /// Listens to someone else's party or not, without changing it.
    pub fn listen(&mut self, on: bool) {
        self.sync.away = !on;
        if on { if let Some(at) = self.together.at() { self.seek_to(at as f64 / 1000.0) } }
        self.set_playing(on);
    }
    /// Makes what plays here what the party plays.
    fn reconcile(&mut self) {
        let p = self.party.clone();
        if !p.inside() { return }
        if !p.locked() { self.sync.away = false }
        if ticks() < self.sync.quiet { return }
        let to = &p.playback;
        if self.sync.autoplay != Some(to.autoplay_enabled) { self.sync.autoplay = Some(to.autoplay_enabled); self.player.forget_suggestions() }
        let Some(track) = &to.track else {
            if p.hosting() && p.link == Link::Live { self.tell_party() }
            return;
        };
        if self.player.song().is_some_and(|s| s.local_path.is_some() || s.local_uri.is_some()) || to.is_playing && !p.in_step { return }
        if self.player.song().is_none_or(|s| s.id != track.video_id) {
            let place = p.queue.place(to, &track.video_id);
            let songs: Vec<Song> = if place.is_some() { p.queue.items.iter().map(|t| t.song()).collect() } else { vec![track.song()] };
            let q = self.player.queue.party(songs, place.unwrap_or(0));
            let at = if to.is_playing { self.together.at().unwrap_or(0) } else { to.position_ms };
            self.take_up(q, at as f64 / 1000.0, false);
        }
        if !p.queue.items.is_empty() {
            let id = self.player.song().map(|s| s.id.clone()).unwrap_or_default();
            if p.queue.place(to, &id).is_some() {
                let ahead = p.queue.following(to, &id).iter().take(WAITING).map(|t| t.song()).collect();
                if let Some(q) = self.player.queue.party_ahead(ahead) { self.player.queue = q; self.follow() }
            }
        }
        let here = (self.player.at() * 1000.0) as i64;
        if !to.is_playing {
            self.sync.away = false;
            if self.player.playing { self.set_playing(false) }
            if (here - to.position_ms).abs() > 400 { self.seek_to(to.position_ms as f64 / 1000.0) }
            return;
        }
        if self.sync.away { return }
        let want = self.together.at();
        if !self.player.playing {
            let wait = self.together.begins_in();
            if wait > 0 { return self.later(wait as u64, |st| st.reconcile()) }
            if let Some(w) = want.filter(|w| (here - w).abs() > 120) { self.seek_to(w as f64 / 1000.0) }
            return self.set_playing(true);
        }
        // What it is off by means nothing until it has begun.
        let Some(want) = want.filter(|_| !self.player.loading) else { return };
        if self.sync.drift.check(here - want, to.seq, ticks()) {
            bcore::log!("party: {} ms off", here - want);
            self.seek_to(want as f64 / 1000.0);
        }
    }

    // ---- What clicking does ----

    pub fn open_party(&mut self) {
        self.close_player();
        if !matches!(self.pages.last().map(|p| &p.what), Some(What::Settings(settings::Set::Together))) { self.open(What::Settings(settings::Set::Together)); }
    }
    pub fn open_members(&mut self) { self.full.drawer = Some(crate::drawer::Drawer::new(crate::drawer::What::Members)) }
    fn begin_sheet(&mut self, s: Sheet) {
        (self.jam.busy, self.jam.failure) = (false, None);
        let name = self.together.nickname();
        self.jam.name.with(|e| e.set(&name));
        self.party_sheet(s);
    }
    fn preview(&mut self) {
        let (t, code) = (self.together.clone(), self.jam.code.with(|e| e.text.clone()));
        if clean(&code).chars().count() < CODE { return }
        self.ask_party(move || t.preview(&code, None), |st, p| st.party_sheet(Sheet::Confirm(p, None)));
    }
    /// Asks the server, and says what went wrong in the sheet that asked.
    fn ask_party<T: Send + 'static>(&mut self, f: impl FnOnce() -> Result<T, String> + Send + 'static, done: impl FnOnce(&mut State, T) + Send + 'static) {
        if self.jam.busy { return }
        (self.jam.busy, self.jam.failure) = (true, None);
        self.tasks.run(f, move |st, r| {
            st.jam.busy = false;
            match r { Ok(v) => done(st, v), Err(e) => st.jam.failure = Some(e) }
        });
    }
    fn create_party(&mut self) {
        let (t, most, auto) = (self.together.clone(), self.jam.most, cfg::AUTOPLAY.on());
        self.ask_party(move || t.create(&me(&t)?, most, auto), |st, _| {
            st.shut_party_sheet();
            st.later(1300, |st| if !st.party_sheet_open() && st.party.inside() { st.begin_sheet(Sheet::Invite) });
        });
    }
    fn join_party(&mut self, code: String, server: Option<String>) {
        let (t, inside) = (self.together.clone(), self.party.inside());
        self.ask_party(move || {
            let me = me(&t)?;
            if server.is_some() || inside { t.switch(&me, server.as_deref(), &code) } else { t.join(&me, &code) }
        }, |st, _| { st.jam.code.with(|e| e.set("")); st.shut_party_sheet() });
    }
    fn share_party(&mut self, ui: &mut Ui) {
        let Some(code) = self.party.code.clone() else { return };
        self.share(ui, &format!("{}\n\n{}", self.together.link(&code), trf(s::LISTEN_TOGETHER_SHARE_TEXT, &[&code])));
    }
}
fn me(t: &Together) -> Result<Me, String> {
    let who = || {
        if !bcore::yt::client::signed_in() { return None }
        let (a, p) = crate::accounts::active()?;
        let name = [t.nickname(), p.name, a.name, a.email.split('@').next().unwrap_or("").into()].into_iter().map(|n| n.trim().to_string()).find(|n| !n.is_empty())?;
        Some(Me { user: crate::accounts::digest(&format!("{}:{}", a.account_id, p.profile_id), 32), name, avatar: p.avatar.filter(|a| a.starts_with("http")) })
    };
    who().ok_or("Sign in to listen together.".into())
}
fn my_face() -> Option<String> { crate::accounts::active().and_then(|(_, p)| p.avatar).filter(|a| a.starts_with("http")) }

// ---- Its page ----

/// What is typed and asked about parties.
pub struct Jam { busy: bool, failure: Option<String>, name: Var<Edit>, code: Var<Edit>, most: usize, log: Var<ListState>, pub shut: bool }
impl Default for Jam { fn default() -> Jam { Jam { busy: false, failure: None, name: Var::default(), code: Var::default(), most: 5, log: Var::default(), shut: false } } }
#[derive(Clone)]
pub enum Sheet { Create, Code, Confirm(Preview, Option<String>), Invite }

pub fn page(st: &mut State, ui: &mut Ui, list: &Var<ListState>) {
    let t = ui.theme;
    let (top, bottom) = st.edges();
    if ui.changed(()) && !st.party.inside() { let t = st.together.clone(); st.tasks.go(move || { t.look_at_server(); }) }
    let p = st.party.clone();
    ui.list(m().fill(), list, col().pad(top, bottom), |ui, l| {
        l.item(ui, "title", |ui| settings::page_title(ui, tr(s::LISTEN_TOGETHER)));
        if !st.signed_in() {
            l.item(ui, "sign", |ui| {
                let g = vec![(true, Row::new(&SF_LOGIN, tr(s::SIGN_IN)).about(tr(s::NOT_SIGNED_IN)).go(|st, _| st.sign_in()))];
                group(st, ui, g, None, 0.0, Some(tr(s::LISTEN_TOGETHER_SIGN_IN_FOOTER)))
            });
        }
        if !p.inside() { l.item(ui, "landing", |ui| landing(st, ui)) } else {
            l.item(ui, "code", |ui| code(st, ui, &p));
            l.item(ui, "now", |ui| {
                let row = playing(st, ui, &p);
                group(st, ui, vec![(true, row)], Some(tr(s::LISTEN_TOGETHER_NOW_PLAYING)), 0.0, None)
            });
            l.item(ui, "members", |ui| members(st, ui, &p));
            l.item(ui, "leave", |ui| {
                let row = Row::new(&SF_LOGOUT, tr(s::LISTEN_TOGETHER_LEAVE)).about(tr(s::LISTEN_TOGETHER_LEAVE_SUBTITLE)).go(|st, _| { let t = st.together.clone(); st.tasks.go(move || t.leave()) });
                group(st, ui, vec![(true, row)], None, 26.0, None)
            });
            let deeds = st.together.deeds();
            if !deeds.is_empty() { l.item(ui, "deeds", |ui| activity(st, ui, &deeds)) }
        }
        if let Some(e) = p.error.as_ref().filter(|_| !st.party_sheet_open()) {
            l.item(ui, "error", |ui| { ui.text(m().pad4(INSET + 4.0, 12.0, INSET + 4.0, 0.0), e.as_str(), t.t.body_medium.c(t.error)); });
        }
        l.item(ui, "server", |ui| server(st, ui, &p));
        l.item(ui, "end", |ui| ui.gap_h(32.0));
    });
}
fn landing(st: &mut State, ui: &mut Ui) {
    let t = ui.theme;
    let on = st.signed_in() && st.together.has_server() && !st.jam.busy;
    ui.col(m().fill_w().pad2(28.0, 0.0), Arr::Start, MID, |ui| {
        ui.gap_h(28.0);
        glowing(ui, my_face());
        ui.gap_h(20.0);
        ui.text(m(), tr(s::LISTEN_TOGETHER_LANDING_TITLE), t.t.headline_medium.w(700).sz(30.0).center().c(t.on_background));
        ui.gap_h(8.0);
        ui.text(m(), tr(s::LISTEN_TOGETHER_LANDING_SUBTITLE), t.t.body_large.center().c(t.on_surface_variant));
        ui.gap_h(28.0);
        if wide_button(ui, tr(s::LISTEN_TOGETHER_CREATE_ACTION), None, on) { st.begin_sheet(Sheet::Create) }
        ui.gap_h(6.0);
        if words(ui, m().fill_w().h(48.0), tr(s::LISTEN_TOGETHER_JOIN_EXISTING), t.t.title_medium.c(t.on_surface_variant), on) { st.begin_sheet(Sheet::Code) }
    });
}
/// One's own picture in a slowly breathing light.
fn glowing(ui: &mut Ui, face: Option<String>) {
    const SIZE: f32 = 104.0;
    let t = ui.theme;
    let mut breath = |half: f64| { let x = ui.looped(half * 2.0, 60.0) * 2.0; FAST_OUT_SLOW_IN.at(if x > 1.0 { 2.0 - x } else { x }) };
    let (spread, strong) = (lerp(0.92, 1.14, breath(2600.0)), lerp(0.35, 0.6, breath(3400.0)));
    let glow = t.primary;
    ui.stack(m().size(SIZE * 2.1), Al::C, |ui| {
        let look = Layer { alpha: strong, sx: spread, sy: spread, blur: 28.0, ..Layer::default() };
        ui.space(m().size(SIZE * 1.75).layer(look).draw(move |d| {
            let at = (d.w / 2.0, d.h / 2.0);
            let mut p = fill(WHITE);
            p.set_shader(gradient(Way::Radial(at.into(), d.w / 2.0), &[(0.0, glow), (0.5, glow.a(0.35)), (1.0, glow.a(0.0))]));
            d.c.draw_circle(at, d.w / 2.0, &p);
        }));
        picture(ui, face.as_deref(), SIZE, 0.45, true);
    });
}
fn picture(ui: &mut Ui, url: Option<&str>, size: f32, icon: f32, edge: bool) {
    let t = ui.theme;
    let mods = m().size(size).clip(CIRCLE).when(edge, |m| m.border(2.0, WHITE.a(0.12), CIRCLE));
    match url {
        Some(u) => { ui.image(mods, u, size, Fit::Crop); }
        None => { ui.stack(mods.bg(t.surface_variant), Al::C, |ui| ui.icon_sized(&MD_PERSON, size * icon, t.on_surface_variant)); }
    }
}
/// Someone's picture, or the first letter of their name.
fn face(ui: &mut Ui, mods: M, name: &str, url: Option<&str>, size: f32, back: Color, style: TS) {
    ui.stack(mods.size(size).clip(CIRCLE).bg(back), Al::C, |ui| match url {
        Some(u) => { ui.image(m().size(size), u, size, Fit::Crop); }
        None => { ui.text(m(), name.chars().take(1).collect::<String>().to_uppercase(), style); }
    });
}
#[track_caller]
fn wide_button(ui: &mut Ui, label: &str, icon: Option<&'static Icon>, on: bool) -> bool {
    let t = ui.theme;
    let c = ui.click_if(on);
    let (bg, fg) = if on { (t.primary, t.on_primary) } else { (t.on_surface.a(0.1), t.on_surface_variant.a(0.38)) };
    ui.row(m().fill_w().h(52.0).clip(CIRCLE).bg(bg).tap(&c).pad2(24.0, 8.0), Arr::Center, MID, |ui| {
        if let Some(i) = icon { ui.icon_sized(i, 20.0, fg); ui.gap_w(8.0) }
        ui.text(m(), label, t.t.title_medium.w(600).c(fg));
    });
    c.clicked
}
/// A button of words in any size and colour.
#[track_caller]
fn words(ui: &mut Ui, mods: M, label: &str, style: TS, on: bool) -> bool {
    let c = ui.click_if(on);
    ui.stack(mods.min_w(58.0).min_h(40.0).clip(CIRCLE).tap(&c).pad2(12.0, 8.0), Al::C, |ui| { ui.text(m(), label, style); });
    c.clicked
}
fn code(st: &mut State, ui: &mut Ui, p: &Party) {
    let t = ui.theme;
    let code = p.code.clone().unwrap_or_default();
    let mut act = 0;
    ui.col(m().fill_w(), Arr::Start, START, |ui| {
        header(ui, Some(tr(s::LISTEN_TOGETHER_CODE)), 0.0);
        boxed(ui, |ui| {
            ui.text(m().fill_w().pad4(0.0, 18.0, 0.0, 14.0), code.as_str(), t.t.display_small.ls(8.0).center().c(t.on_background));
            for (i, (icon, name)) in [(&SF_CONTENT_COPY, s::COPY_CODE), (&SF_SHARE, s::SHARE)].into_iter().enumerate() {
                rule(ui, TEXT_AT);
                if settings::line(ui, Row::new(icon, tr(name)).go(|_, _| {})) { act = i + 1 }
            }
        });
        footer(ui, tr(s::LISTEN_TOGETHER_CODE_FOOTER));
    });
    match act { 1 => ui.copy(&code), 2 => st.begin_sheet(Sheet::Invite), _ => {} }
}
fn playing(st: &State, ui: &mut Ui, p: &Party) -> Row {
    let clock = |ms: i64| { let s = (ms / 1000).max(0); format!("{}:{:02}", s / 60, s % 60) };
    ui.at_time(ui.now + 0.25);
    let link = match p.link {
        Link::Live if p.in_step => trf(s::LISTEN_TOGETHER_IN_SYNC, &[&p.round_trip]),
        Link::Live => tr(s::LISTEN_TOGETHER_SYNCING_CLOCK).into(),
        _ => tr(s::LISTEN_TOGETHER_RECONNECTING).into(),
    };
    let track = p.playback.track.as_ref();
    let about = track.map_or(link.clone(), |t| {
        let by = if t.artist.trim().is_empty() { String::new() } else { format!("{} · ", t.artist) };
        let of = t.duration_ms.map_or(String::new(), |d| format!(" / {}", clock(d)));
        format!("{by}{}{of}\n{link}", clock(st.together.at().unwrap_or(0)))
    });
    let title = track.map(|t| t.title.clone()).filter(|t| !t.trim().is_empty()).unwrap_or_else(|| tr(s::LISTEN_TOGETHER_NOTHING_PLAYING).into());
    Row::new(&SF_MUSIC_NOTE, title).about(about)
}
fn members(st: &mut State, ui: &mut Ui, p: &Party) {
    let t = ui.theme;
    let host = p.hosting();
    let mut most = p.most;
    let (mut only, mut out) = (false, None);
    ui.col(m().fill_w(), Arr::Start, START, |ui| {
        header(ui, Some(&trf(s::LISTEN_TOGETHER_LISTENING, &[&p.members.len(), &p.most])), 0.0);
        boxed(ui, |ui| {
            if host {
                ui.row(m().fill_w().pad2(INSET, 8.0), Arr::Start, MID, |ui| {
                    ui.col(m().weight(1.0), Arr::Start, START, |ui| {
                        ui.text(m(), tr(s::LISTEN_TOGETHER_PARTY_SIZE), t.t.body_large.c(t.on_surface));
                        ui.text(m(), tr(s::LISTEN_TOGETHER_HOST_CONTROLS), t.t.body_medium.c(t.on_surface_variant));
                    });
                    stepper(ui, &mut most, 2.max(p.members.len()), 28.0, t.t.label_large, true);
                });
                rule(ui, TEXT_AT);
                let row = Row::new(&SF_LOCK, tr(s::LISTEN_TOGETHER_HOST_ONLY)).about(tr(s::LISTEN_TOGETHER_HOST_ONLY_SUBTITLE)).switch(p.host_only, |_, _| {});
                only = settings::line(ui, row);
                rule(ui, TEXT_AT);
            }
            for (i, x) in p.members.iter().enumerate() { ui.key(&x.member_id, |ui| {
                if i > 0 { rule(ui, TEXT_AT) }
                let you = p.you.as_ref().is_some_and(|y| y.member_id == x.member_id);
                ui.row(m().fill_w().min_h(52.0).pad2(INSET, 10.0), Arr::Start, MID, |ui| {
                    face(ui, m(), &x.display_name, x.avatar_url.as_deref(), 32.0, t.surface, t.t.label_large.c(t.on_surface_variant));
                    ui.gap_w(14.0);
                    ui.col(m().weight(1.0), Arr::Start, START, |ui| {
                        ui.row(m(), Arr::Start, MID, |ui| {
                            ui.text(m().weight_loose(1.0), x.display_name.as_str(), t.t.body_large.one().c(t.on_background));
                            if you { ui.gap_w(8.0); badge(ui, tr(s::LISTEN_TOGETHER_YOU)) }
                        });
                        if !x.connected { ui.text(m(), tr(s::LISTEN_TOGETHER_AWAY), t.t.body_medium.c(t.on_surface_variant)); }
                    });
                    if x.is_host { ui.gap_w(8.0); badge(ui, tr(s::LISTEN_TOGETHER_HOST)) }
                    else if host && text_button(ui, m(), tr(s::LISTEN_TOGETHER_REMOVE), t.primary, true) { out = Some(x.member_id.clone()) }
                });
            }) }
        });
        footer(ui, &trf(s::LISTEN_TOGETHER_MEMBERS_FOOTER, &[&p.most]));
    });
    if most != p.most { st.together.control("setMaxMembers", json!({ "maxMembers": most })) }
    if only { st.together.control("setHostOnlyControl", json!({ "enabled": !p.host_only })) }
    if let Some(id) = out { st.together.control("kick", json!({ "memberId": id })) }
}
fn stepper(ui: &mut Ui, n: &mut usize, least: usize, wide: f32, style: TS, on: bool) {
    let t = ui.theme;
    let ink = t.on_surface;
    let less = words(ui, m(), "\u{2212}", style.c(ink), on && *n > least);
    ui.text(m().w(wide), n.to_string(), t.t.title_medium.center().c(ink));
    let more = words(ui, m(), "+", style.c(ink), on && *n < 10);
    if less { *n -= 1 }
    if more { *n += 1 }
}
fn activity(st: &mut State, ui: &mut Ui, deeds: &Arc<Vec<Deed>>) {
    let t = ui.theme;
    ui.col(m().fill_w(), Arr::Start, START, |ui| {
        header(ui, Some(tr(s::LISTEN_TOGETHER_ACTIVITY)), 0.0);
        boxed(ui, |ui| {
            ui.scroll(m().fill_w().h(156.0).bg(t.surface), &st.jam.log, |ui| { ui.col(m().fill_w().pad2(INSET, 8.0), Arr::Start, START, |ui| for (i, d) in deeds.iter().enumerate() { ui.key(i, |ui| {
                let at = chrono::DateTime::from_timestamp_millis(d.at).unwrap_or_default().with_timezone(&chrono::Local).format("%H:%M:%S");
                ui.text(m(), format!("[{at}] {}: {}", d.by, d.what), t.t.body_small.one().c(t.on_surface));
            }) }); });
        });
        footer(ui, tr(s::LISTEN_TOGETHER_ACTIVITY_FOOTER));
    });
}
fn server(st: &mut State, ui: &mut Ui, p: &Party) {
    let t = ui.theme;
    let own = st.together.own_server();
    let on = !p.inside() && !st.jam.busy;
    let c = ui.click_if(on);
    ui.col(m().fill_w(), Arr::Start, START, |ui| {
        header(ui, Some(tr(s::LISTEN_TOGETHER_CUSTOM_SERVER)), 0.0);
        boxed(ui, |ui| {
            ui.row(m().fill_w().tap(&c).alpha(if on { 1.0 } else { 0.45 }).min_h(52.0).pad2(INSET, 12.0), Arr::Start, MID, |ui| {
                ui.icon_sized(&SF_DNS, settings::ICON, t.on_background);
                ui.gap_w(settings::GAP);
                ui.col(m().weight(1.0), Arr::Start, START, |ui| {
                    ui.text(m(), tr(s::LISTEN_TOGETHER_CUSTOM_SERVER), t.t.body_large.one().c(t.on_background));
                    ui.text(m(), if own.is_empty() { tr(s::LISTEN_TOGETHER_USING_DEFAULT) } else { &own }, t.t.body_medium.one().c(t.on_surface_variant));
                    if !own.is_empty() {
                        let (icon, tint, said) = match st.together.server() {
                            Server::Checking => (None, t.on_surface_variant, tr(s::LISTEN_TOGETHER_SERVER_CHECKING).into()),
                            Server::Online { ms, instead: true, .. } => (Some(&SF_CLOUD_OFF), t.error, trf(s::LISTEN_TOGETHER_STATUS_CUSTOM_FALLBACK, &[&ms])),
                            Server::Online { ms, .. } => (Some(&SF_CLOUD_DONE), t.primary, trf(s::LISTEN_TOGETHER_STATUS_CUSTOM_ONLINE, &[&ms])),
                            Server::Offline => (Some(&SF_CLOUD_OFF), t.error, tr(s::LISTEN_TOGETHER_STATUS_ALL_OFFLINE).to_string()),
                        };
                        ui.gap_h(4.0);
                        ui.row(m(), Arr::Gap(6.0), MID, |ui| {
                            match icon { Some(i) => ui.icon_sized(i, 14.0, tint), None => spinner(ui, m().size(14.0), 2.0, t.primary) }
                            ui.text(m(), said, t.t.body_small.one().c(tint));
                        });
                    }
                });
                ui.gap_w(12.0);
                settings::chevron(ui);
            });
        });
        footer(ui, tr(s::LISTEN_TOGETHER_CUSTOM_SERVER_FOOTER));
    });
    if c.clicked { st.ask(crate::asks::Ask::PartyServer) }
}
/// What is wrong with a server's address.
pub fn wrong(b: Bad) -> &'static str {
    tr(match b {
        Bad::Spaces => s::LISTEN_TOGETHER_ERR_WHITESPACE, Bad::Address => s::LISTEN_TOGETHER_INVALID_SERVER_URL, Bad::Port => s::LISTEN_TOGETHER_ERR_INVALID_PORT,
        Bad::Path => s::LISTEN_TOGETHER_ERR_INVALID_PATH, Bad::Query => s::LISTEN_TOGETHER_ERR_NO_QUERY, Bad::Fragment => s::LISTEN_TOGETHER_ERR_NO_FRAGMENT,
    })
}

// ---- Its sheets ----

pub fn sheet(st: &mut State, ui: &mut Ui, what: &Sheet, open: bool) {
    let t = ui.theme;
    let ready = st.signed_in() && st.together.has_server();
    let busy = st.jam.busy || !open;
    ui.stack(m().fill_w().h(48.0), Al::C, |ui| ui.space(m().w(32.0).h(4.0).clip(r(28.0)).bg(t.on_surface_variant)));
    ui.col(m().fill_w().pad2(24.0, 0.0), Arr::Start, MID, |ui| match what {
        Sheet::Create => {
            title(ui, s::LISTEN_TOGETHER_CREATE, Some(s::LISTEN_TOGETHER_CREATE_SHEET_SUBTITLE));
            ui.gap_h(22.0);
            named(st, ui, ready);
            ui.gap_h(18.0);
            ui.row(m().fill_w(), Arr::Start, MID, |ui| {
                ui.col(m().weight(1.0), Arr::Start, START, |ui| {
                    ui.text(m(), tr(s::LISTEN_TOGETHER_PARTY_SIZE), t.t.body_large.c(t.on_surface));
                    ui.text(m(), tr(s::LISTEN_TOGETHER_PARTY_SIZE_SUBTITLE), t.t.body_medium.c(t.on_surface_variant));
                });
                stepper(ui, &mut st.jam.most, 2, 32.0, t.t.title_large, ready);
            });
            ui.gap_h(24.0);
            if wide_button(ui, tr(if st.jam.busy { s::LISTEN_TOGETHER_CREATING } else { s::LISTEN_TOGETHER_CREATE_ACTION }), None, ready && !busy) { st.create_party() }
            wrong_line(st, ui);
            ui.gap_h(12.0);
        }
        Sheet::Code => {
            title(ui, s::LISTEN_TOGETHER_JOIN, Some(s::LISTEN_TOGETHER_CODE_HINT));
            ui.gap_h(22.0);
            let on = ready && !busy;
            let sent = cells(st, ui, on);
            ui.gap_h(20.0);
            let whole = st.jam.code.with(|e| e.text.chars().count() == CODE);
            if wide_button(ui, tr(if st.jam.busy { s::LISTEN_TOGETHER_JOINING } else { s::LISTEN_TOGETHER_JOIN_ACTION }), None, on && whole) || sent && on && whole { st.preview() }
            wrong_line(st, ui);
            ui.gap_h(16.0);
        }
        Sheet::Confirm(p, server) => {
            faces(ui, p);
            ui.gap_h(18.0);
            let ask = if p.host_name.trim().is_empty() { tr(s::LISTEN_TOGETHER_JOIN_QUESTION_UNNAMED).to_string() } else { trf(s::LISTEN_TOGETHER_JOIN_QUESTION, &[&p.host_name]) };
            ui.text(m(), ask, t.t.headline_small.w(700).center().clip(2).c(t.on_background));
            if p.member_count > 0 {
                ui.gap_h(8.0);
                ui.row(m(), Arr::Gap(6.0), MID, |ui| {
                    ui.icon_sized(&MD_PERSON, 16.0, t.primary);
                    ui.text(m(), trf(s::LISTEN_TOGETHER_LISTENING, &[&p.member_count, &p.max_members.unwrap_or(5)]), t.t.body_medium.c(t.primary));
                });
            }
            ui.gap_h(20.0);
            named(st, ui, !busy);
            ui.gap_h(20.0);
            let label = if p.is_full { s::LISTEN_TOGETHER_FULL } else if st.jam.busy { s::LISTEN_TOGETHER_JOINING } else { s::LISTEN_TOGETHER_JOIN_ACTION };
            if wide_button(ui, tr(label), None, !busy && !p.is_full) { st.join_party(p.code.clone(), server.clone()) }
            wrong_line(st, ui);
            ui.gap_h(4.0);
            if words(ui, m().fill_w().h(48.0), tr(s::LISTEN_TOGETHER_NOT_NOW), t.t.title_medium.c(t.on_surface_variant), true) { st.jam.shut = true }
            ui.gap_h(4.0);
            ui.text(m(), tr(s::LISTEN_TOGETHER_PREVIEW_FOOTER), t.t.body_small.center().c(t.on_surface_variant));
            ui.gap_h(12.0);
        }
        Sheet::Invite => {
            let code = st.party.code.clone().unwrap_or_default();
            title(ui, s::LISTEN_TOGETHER_INVITE_TITLE, None);
            ui.gap_h(20.0);
            if wide_button(ui, tr(s::LISTEN_TOGETHER_SHARE_LINK), Some(&MD_LINK), true) { st.jam.shut = true; st.share_party(ui) }
            ui.gap_h(24.0);
            ui.row(m().fill_w(), Arr::Start, MID, |ui| {
                ui.col(m().weight(1.0).pad4(0.0, 0.0, 16.0, 0.0), Arr::Start, START, |ui| {
                    ui.text(m(), tr(s::LISTEN_TOGETHER_SCAN_QR), t.t.body_large.c(t.on_surface));
                    ui.gap_h(4.0);
                    ui.text(m(), tr(s::LISTEN_TOGETHER_SCAN_QR_SUBTITLE), t.t.body_medium.c(t.on_surface_variant));
                    ui.gap_h(10.0);
                    if words(ui, m().offset(-12.0, 0.0), &code, t.t.title_medium.w(700).ls(3.0).c(t.primary), true) { ui.copy(&code); st.notify(tr(s::COPY_CODE)) }
                });
                square(ui, &st.together.link(&code));
            });
            ui.gap_h(16.0);
        }
    });
}
fn title(ui: &mut Ui, title: Str, about: Option<Str>) {
    let t = ui.theme;
    ui.text(m().fill_w(), tr(title), t.t.title_large.w(700).center().c(t.on_background));
    if let Some(a) = about { ui.gap_h(6.0); ui.text(m().fill_w(), tr(a), t.t.body_medium.center().c(t.on_surface_variant)); }
}
fn wrong_line(st: &State, ui: &mut Ui) {
    let t = ui.theme;
    if let Some(e) = st.jam.failure.as_ref().filter(|e| !e.trim().is_empty()) { ui.gap_h(14.0); ui.text(m().fill_w(), e.as_str(), t.t.body_medium.center().c(t.error)); }
}
/// What the others will call you.
fn named(st: &mut State, ui: &mut Ui, on: bool) {
    ui.row(m().alpha(if on { 1.0 } else { 0.999 }), Arr::Start, MID, |ui| {
        picture(ui, my_face().as_deref(), 40.0, 0.5, false);
        ui.gap_w(settings::GAP);
        let edit = st.jam.name.clone();
        if pill_field(ui, m().weight(1.0), &edit, tr(s::LISTEN_TOGETHER_NICKNAME_HINT), false, None).changed {
            let name: String = edit.with(|e| { if e.text.chars().count() > 80 { let n: String = e.text.chars().take(80).collect(); e.set(&n) } e.text.clone() });
            st.together.set_nickname(&name);
        }
    });
}
/// Six boxes for a code. True when it was sent.
fn cells(st: &mut State, ui: &mut Ui, on: bool) -> bool {
    let t = ui.theme;
    let id = ui.id();
    let edit = st.jam.code.clone();
    let code: Vec<char> = edit.with(|e| e.text.chars().collect());
    let focused = ui.focus == id && on;
    let mut sent = false;
    ui.stack(m().fill_w(), Al::TL, |ui| {
        ui.row(m().fill_w(), Arr::Gap(8.0), START, |ui| for i in 0..CODE { ui.key(i, |ui| {
            let active = focused && i == code.len().min(CODE - 1);
            let ring = ui.anim_color(if on && active { t.primary } else { t.outline }, SPRING);
            ui.stack(m().weight(1.0).h(52.0).bg_in(t.surface_variant, r(12.0)).border(1.5, ring, r(12.0)), Al::C, |ui| match code.get(i) {
                Some(c) => { ui.text(m(), c.to_string(), t.t.title_large.c(if on { t.on_background } else { t.on_surface_variant })); }
                None if active => {
                    let x = ui.looped(1200.0, 30.0) * 2.0;
                    ui.space(m().size2(2.0, 22.0).bg_in(t.primary.a(if x > 1.0 { x - 1.0 } else { 1.0 - x }), r(1.0)));
                }
                None => {}
            });
        }) });
        if !on { return }
        let look = FieldLook { text: t.t.title_large.c(CLEAR), hint: CLEAR, caret: CLEAR, select: CLEAR, password: false, multi: false };
        let f = ui.field_on(id, m().match_parent(), &edit, "", look);
        if f.changed { edit.with(|e| { let c = clean(&e.text); e.set(&c) }); st.jam.failure = None }
        sent = f.enter;
    });
    sent
}
/// Who is there, overlapping, and how many more.
fn faces(ui: &mut Ui, p: &Preview) {
    let t = ui.theme;
    let n = p.members.len().min(3);
    let more = p.member_count.saturating_sub(n);
    let edge = |m: M| m.border(2.0, t.background, CIRCLE);
    ui.row(m(), Arr::Gap(-12.0), MID, |ui| {
        for (i, x) in p.members[..n].iter().enumerate() { ui.key(i, |ui| {
            ui.stack(edge(m().size(52.0)), Al::C, |ui| face(ui, m(), &x.display_name, x.avatar_url.as_deref(), 52.0, t.surface_variant, t.t.title_medium.c(t.on_surface_variant)));
        }) }
        if more > 0 {
            ui.stack(edge(m().size(52.0).clip(CIRCLE).bg(t.primary)), Al::C, |ui| { ui.text(m(), format!("+{more}"), t.t.title_medium.w(600).c(t.on_primary)); });
        }
    });
}
/// A link to point a phone at.
fn square(ui: &mut Ui, link: &str) {
    use qrcodegen::{QrCode, QrCodeEcc};
    let of = link.to_string();
    let code = ui.remember_on(hash(link), || QrCode::encode_text(&of, QrCodeEcc::Medium).ok().map(std::rc::Rc::new));
    let mods = m().size(132.0).clip(r(16.0)).bg(WHITE);
    ui.space(match code.get() {
        None => mods,
        Some(q) => mods.draw(move |d| {
            let inset = 12.0 * d.dp;
            let one = (d.w - 2.0 * inset) / q.size() as f32;
            let ink = fill(BLACK);
            for y in 0..q.size() { for x in 0..q.size() { if q.get_module(x, y) {
                let (l, t) = ((inset + x as f32 * one).round(), (inset + y as f32 * one).round());
                d.c.draw_rect(sk::Rect::new(l, t, (inset + (x + 1) as f32 * one).round(), (inset + (y + 1) as f32 * one).round()), &ink);
            } } }
        }),
    });
}

// ---- In the player ----

/// The host's first name's party.
pub fn jam_name(p: &Party) -> String {
    match p.members.iter().find(|m| m.is_host).and_then(|m| m.display_name.split_whitespace().next()) { Some(n) => trf(s::LISTEN_TOGETHER_JAM, &[&n]), None => tr(s::LISTEN_TOGETHER_JAM_UNNAMED).into() }
}
/// Who is in it, over the player.
pub fn drawer(st: &mut State, ui: &mut Ui) -> bool {
    let t = ui.theme.t;
    const ROW: Shape = r(16.0);
    let p = st.party.clone();
    let line = |ui: &mut Ui, mods: M, back: f32, first: &dyn Fn(&mut Ui), name: &str, strong: bool, said: Option<String>, end: bool| {
        ui.row(mods.fill_w().clip(ROW).bg(WHITE.a(back)).pad2(14.0, 12.0), Arr::Start, MID, |ui| {
            first(ui);
            ui.gap_w(13.0);
            ui.col(m().weight(1.0), Arr::Start, START, |ui| {
                ui.text(m(), name, t.body_large.w(if strong { 600 } else { 400 }).one().c(WHITE.a(if strong { 1.0 } else { 0.85 })));
                if let Some(x) = said { ui.gap_h(2.0); ui.text(m(), x, t.label_medium.one().c(WHITE.a(0.55))); }
            });
            if end { ui.icon_sized(&MD_KEYBOARD_ARROW_RIGHT, 20.0, WHITE.a(0.35)) }
        });
    };
    ui.col(m().fill_w(), Arr::Gap(6.0), START, |ui| for x in &p.members { ui.key(&x.member_id, |ui| {
        let you = p.you.as_ref().is_some_and(|y| y.member_id == x.member_id);
        let said = if x.is_host && (you || x.connected) { Some(s::LISTEN_TOGETHER_HOST) } else if you { Some(s::LISTEN_TOGETHER_YOU) } else if !x.connected { Some(s::LISTEN_TOGETHER_AWAY) } else { None };
        let first = |ui: &mut Ui| face(ui, m(), &x.display_name, x.avatar_url.as_deref(), 40.0, WHITE.a(0.08), t.label_large.c(WHITE.a(0.85)));
        line(ui, m(), if you { 0.10 } else { 0.05 }, &first, &x.display_name, you, said.map(|s| tr(s).to_string()), false);
    }) });
    ui.gap_h(10.0);
    let c = ui.click();
    let gear = |ui: &mut Ui| { ui.stack(m().size(40.0).bg_in(WHITE.a(0.08), CIRCLE), Al::C, |ui| ui.icon_sized(&MD_SETTINGS, 20.0, WHITE.a(0.7))); };
    line(ui, m().tap_plain(&c), 0.05, &gear, tr(s::LISTEN_TOGETHER_MANAGE), false, p.code.as_ref().map(|c| trf(s::LISTEN_TOGETHER_IN_PARTY, &[c])), true);
    c.clicked
}
