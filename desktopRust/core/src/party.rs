//! Listening together: a few people sharing one running order, kept by a server.
use crate::model::{Song, Tier};
use crate::text::{after, now_ms, random, re};
use crate::ws::{Got, Socket};
use crate::{http, log};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, VecDeque};
use std::sync::mpsc::{channel, Sender};
use std::sync::{Arc, LazyLock, Mutex, MutexGuard};
use std::time::{Duration, Instant};

pub const CODE: usize = 6;
/// How many songs a party has waiting at most.
pub const WAITING: usize = 25;
const INVITES: &str = "https://bitchord.kushagrasingh.in";
const UNREACHABLE: &str = "Couldn't reach the party server.";
const KICKED_FOR: i64 = 24 * 60 * 60 * 1000;

// ---- What is said ----

#[derive(Clone, Default, PartialEq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Track { pub video_id: String, pub title: String, pub artist: String, pub thumbnail_url: Option<String>, pub duration_ms: Option<i64>, pub from_autoplay: bool }
#[derive(Clone, Default, PartialEq, Debug, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Member { pub member_id: String, pub display_name: String, pub avatar_url: Option<String>, pub is_host: bool, pub connected: bool }
#[derive(Clone, Default, PartialEq, Debug, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Playback {
    pub seq: i64, pub track: Option<Track>, pub queue_seq: i64, pub queue_index: Option<i64>, pub is_playing: bool, pub position_ms: i64, pub anchor_ms: i64,
    pub effective_position_ms: i64, pub started_by_name: Option<String>, pub autoplay_enabled: bool,
}
#[derive(Clone, Default, PartialEq, Debug, Deserialize)]
#[serde(default)]
pub struct Line { pub seq: i64, pub index: Option<i64>, pub items: Vec<Track> }
#[derive(Clone, Default, PartialEq, Debug, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Whole { code: String, max_members: Option<usize>, host_only_control: bool, members: Vec<Member>, playback: Playback, queue: Line }
#[derive(Deserialize)]
struct Entered { code: String, token: String, you: Member, party: Whole }
#[derive(Clone, Default, PartialEq, Debug, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Preview { pub code: String, pub host_name: String, pub member_count: usize, pub max_members: Option<usize>, pub is_full: bool, pub members: Vec<Face> }
#[derive(Clone, Default, PartialEq, Debug, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Face { pub display_name: String, pub avatar_url: Option<String>, pub is_host: bool }
/// Something someone did.
#[derive(Clone, PartialEq, Debug)]
pub struct Deed { pub what: String, pub by: String, pub at: i64 }

impl Track {
    pub fn of(s: &Song, ms: i64) -> Track {
        Track { video_id: s.id.clone(), title: s.title.clone(), artist: s.artist.clone(), thumbnail_url: s.thumb.clone(), duration_ms: (ms > 0).then_some(ms), from_autoplay: s.tier == Tier::Autoplay }
    }
    pub fn song(&self) -> Song {
        Song { id: self.video_id.clone(), title: self.title.clone(), artist: self.artist.clone(), thumb: self.thumbnail_url.clone(),
            duration: self.duration_ms.map(|ms| format!("{}:{:02}", ms / 60000, ms / 1000 % 60)), tier: if self.from_autoplay { Tier::Autoplay } else { Tier::User }, ..Song::default() }
    }
}
impl Line {
    /// Where a song is, nearest to where the party is.
    pub fn place(&self, p: &Playback, id: &str) -> Option<usize> {
        let hint = if p.queue_seq == self.seq { p.queue_index } else { self.index }.unwrap_or(-1);
        let far = |i: usize| { let i = i as i64; if i >= hint { i - hint } else { (hint - i) * 2 + 1 } };
        (0..self.items.len()).filter(|i| self.items[*i].video_id == id).min_by_key(|i| far(*i))
    }
    pub fn following(&self, p: &Playback, id: &str) -> &[Track] { self.place(p, id).map_or(&[], |i| &self.items[i + 1..]) }
}

// ---- What is known ----

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Link { #[default] Off, Connecting, Live }
#[derive(Clone, Default, PartialEq, Debug)]
pub struct Party {
    pub code: Option<String>, pub you: Option<Member>, pub members: Vec<Member>, pub most: usize, pub host_only: bool, pub playback: Playback, pub queue: Line,
    pub link: Link, pub in_step: bool, pub round_trip: i64, pub error: Option<String>,
}
impl Party {
    pub fn inside(&self) -> bool { self.code.is_some() }
    pub fn hosting(&self) -> bool { self.you.as_ref().is_some_and(|y| y.is_host) }
    /// Only the host decides what plays, and that is someone else.
    pub fn locked(&self) -> bool { self.inside() && self.host_only && !self.hosting() }
    /// Whose computer finds songs to go on with.
    pub fn supplier(&self) -> Option<&str> {
        let host = self.members.iter().find(|m| m.is_host && m.connected).map(|m| m.member_id.as_str());
        if !self.inside() || self.host_only { return host.filter(|_| self.inside()) }
        host.or_else(|| self.members.iter().filter(|m| m.connected).map(|m| m.member_id.as_str()).min())
    }
    fn took(&mut self, w: Whole) {
        (self.members, self.most, self.host_only, self.playback, self.queue) = (w.members, w.max_members.unwrap_or(5), w.host_only_control, w.playback, w.queue);
    }
}
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Server { #[default] Checking, Offline, Online { ms: i64, own: bool, instead: bool } }

/// What the server's clock says, by asking it a few times.
#[derive(Default)]
struct Clock { asked: VecDeque<(i64, i64, i64)>, best: Option<(i64, i64)> }
impl Clock {
    fn heard(&mut self, sent: i64, theirs: i64, now: i64) {
        let trip = (now - sent).max(0);
        self.asked.push_back((theirs - (sent + trip / 2), trip, now));
        if self.asked.len() > 12 { self.asked.pop_front(); }
        let fresh = |a: &&(i64, i64, i64)| a.2 >= now - 120_000;
        self.best = self.asked.iter().filter(fresh).min_by_key(|a| a.1).map(|a| (a.0, a.1));
    }
}
/// Milliseconds that only go on.
pub fn ticks() -> i64 { static T: LazyLock<Instant> = LazyLock::new(Instant::now); T.elapsed().as_millis() as i64 }

// ---- Its server ----

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Bad { Spaces, Address, Port, Path, Query, Fragment }
/// A server's address as it is used, or what is wrong with it. Nothing for nothing.
pub fn address(raw: &str) -> Result<String, Bad> {
    let raw = raw.trim();
    if raw.is_empty() { return Ok(String::new()) }
    if raw.chars().any(char::is_whitespace) { return Err(Bad::Spaces) }
    let full = if raw.contains("://") { raw.to_string() } else { format!("https://{raw}") };
    let (scheme, rest) = full.split_once("://").unwrap();
    let scheme = scheme.to_lowercase();
    if scheme != "http" && scheme != "https" { return Err(Bad::Address) }
    if rest.contains('?') { return Err(Bad::Query) }
    if rest.contains('#') { return Err(Bad::Fragment) }
    let (host, path) = rest.split_at(rest.find('/').unwrap_or(rest.len()));
    if host.contains('@') { return Err(Bad::Address) }
    let end = if host.starts_with('[') { host.find(']').map(|i| i + 1).ok_or(Bad::Address)? } else { host.find(':').unwrap_or(host.len()) };
    let (name, port) = host.split_at(end);
    let port = match port.strip_prefix(':') { None | Some("") => String::new(), Some(p) => format!(":{}", p.parse::<u16>().ok().filter(|p| *p > 0).ok_or(Bad::Port)?) };
    let name = name.to_lowercase();
    if !name.starts_with('[') && name != "localhost" {
        let good = |l: &str| !l.is_empty() && l.len() <= 63 && !l.starts_with('-') && !l.ends_with('-') && l.chars().all(|c| c.is_ascii_alphanumeric() || c == '-');
        if !name.contains('.') || !name.split('.').all(good) { return Err(Bad::Address) }
    }
    let path = path.trim_end_matches('/');
    if path.split('/').any(|p| p == "." || p == "..") { return Err(Bad::Path) }
    if !path.chars().all(|c| c.is_ascii_graphic() && !"\"<>\\^`{|}".contains(c)) { return Err(Bad::Address) }
    Ok(format!("{scheme}://{name}{port}{path}"))
}
/// The one the app comes with.
fn usual() -> &'static str {
    static S: LazyLock<String> = LazyLock::new(|| address(option_env!("LISTEN_TOGETHER_SERVER").unwrap_or("")).unwrap_or_default());
    &S
}
/// Whether it answers, and how long that takes.
pub fn probe(server: &str, secs: u64) -> Option<i64> {
    let from = ticks();
    let r = http::get(format!("{server}/healthz")).timeout(secs).send().ok()?.ok().ok()?;
    r.text().contains("\"ok\":true").then(|| (ticks() - from).max(0))
}
pub fn clean(code: &str) -> String { code.chars().filter(|c| c.is_alphanumeric()).collect::<String>().to_uppercase().chars().take(CODE).collect() }

enum Fail { Away, Said { status: u16, code: String, text: String } }
impl Fail {
    fn new(code: &str, text: &str) -> Fail { Fail::Said { status: 0, code: code.into(), text: text.into() } }
    fn elsewhere(&self) -> bool { match self { Fail::Away => true, Fail::Said { status, .. } => (500..600).contains(status) } }
    fn words(&self) -> String { match self { Fail::Said { text, .. } if !text.trim().is_empty() => text.clone(), _ => UNREACHABLE.into() } }
}
fn ask<T: for<'a> Deserialize<'a>>(r: http::Req) -> Result<T, Fail> {
    let r = r.timeout(20).send().map_err(|_| Fail::Away)?;
    if (200..300).contains(&r.status) { return r.json().ok().and_then(|v| serde_json::from_value(v).ok()).ok_or(Fail::Away) }
    let said = r.json().unwrap_or_default();
    let word = |k: &str| said[k].as_str().filter(|s| !s.trim().is_empty()).map(String::from);
    Err(Fail::Said {
        status: r.status, code: word("error").unwrap_or_else(|| format!("http_{}", r.status)),
        text: word("message").unwrap_or_else(|| if r.status == 422 { "This account can't be used to jam.".into() } else { format!("The party server said {}.", r.status) }),
    })
}

// ---- Being in one ----

/// How the app is known to the others.
#[derive(Clone, Debug)]
pub struct Me { pub user: String, pub name: String, pub avatar: Option<String> }
/// Where small things are kept between runs.
#[derive(Clone, Copy)]
pub struct Keep { pub get: fn(&str) -> String, pub set: fn(&str, &str) }
#[derive(Default)]
struct Room { party: Arc<Party>, deeds: Arc<Vec<Deed>>, server: Server, idle: String, active: String, token: String, run: u64, probing: u64, out: Option<Sender<String>>, clock: Clock }
struct Inner { room: Mutex<Room>, keep: Keep, changed: Box<dyn Fn() + Send + Sync> }
#[derive(Clone)]
pub struct Together(Arc<Inner>);

const SERVER: &str = "listen_together_server";
const NICKNAME: &str = "listen_together_nickname";
impl Together {
    pub fn new(keep: Keep, changed: impl Fn() + Send + Sync + 'static) -> Together {
        let me = Together(Arc::new(Inner { room: Mutex::new(Room { idle: usual().into(), ..Room::default() }), keep, changed: Box::new(changed) }));
        // A party the app was in when it was last closed: it can't be gone back to, so its place is given up.
        let (code, token, server) = ((keep.get)("listen_together_code"), (keep.get)("listen_together_token"), (keep.get)("listen_together_active_server"));
        me.write_down("", "", "");
        if !code.is_empty() && !token.is_empty() && !server.is_empty() { std::thread::spawn(move || leave_there(&server, &code, &token)); }
        me
    }
    fn room(&self) -> MutexGuard<'_, Room> { self.0.room.lock().unwrap_or_else(|e| e.into_inner()) }
    fn write_down(&self, code: &str, token: &str, server: &str) {
        for (k, v) in [("listen_together_code", code), ("listen_together_token", token), ("listen_together_active_server", server)] { if (self.0.keep.get)(k) != v { (self.0.keep.set)(k, v) } }
    }
    fn change(&self, f: impl FnOnce(&mut Party)) {
        { let mut r = self.room(); let was = r.party.clone(); f(Arc::make_mut(&mut r.party)); if was == r.party { return } }
        (self.0.changed)();
    }
    pub fn party(&self) -> Arc<Party> { self.room().party.clone() }
    pub fn deeds(&self) -> Arc<Vec<Deed>> { self.room().deeds.clone() }
    pub fn server(&self) -> Server { self.room().server }
    pub fn own_server(&self) -> String { (self.0.keep.get)(SERVER) }
    pub fn has_server(&self) -> bool { !usual().is_empty() || !self.own_server().is_empty() }
    pub fn nickname(&self) -> String { (self.0.keep.get)(NICKNAME) }
    pub fn set_nickname(&self, n: &str) { (self.0.keep.set)(NICKNAME, &n.trim().chars().take(80).collect::<String>()) }
    pub fn link(&self, code: &str) -> String {
        let r = self.room();
        format!("{}/invite/{}", if r.active.is_empty() || r.active == usual() { INVITES } else { &r.active }, code.to_uppercase())
    }

    /// Finds the server to use: the user's own, or the app's when that doesn't answer.
    fn find_server(&self, again: bool) -> String {
        { let r = self.room(); if !again && matches!(r.server, Server::Online { .. }) { return r.idle.clone() } }
        let run = { let mut r = self.room(); r.probing += 1; r.probing };
        let own = address(&self.own_server()).unwrap_or_default();
        let mine = !own.is_empty() && own != usual();
        let (idle, server) = match mine.then(|| probe(&own, 6)) {
            Some(Some(ms)) => (own, Server::Online { ms, own: true, instead: false }),
            Some(None) if usual().is_empty() => (own, Server::Offline),
            _ if usual().is_empty() => (String::new(), Server::Offline),
            _ => (usual().to_string(), probe(usual(), 15).map_or(Server::Offline, |ms| Server::Online { ms, own: !self.own_server().is_empty(), instead: mine })),
        };
        { let mut r = self.room(); if r.probing == run { r.idle = idle.clone(); r.server = server } }
        (self.0.changed)();
        idle
    }
    /// Asks how the server is. Waits for the answer.
    pub fn look_at_server(&self) -> Server {
        self.room().server = Server::Checking;
        (self.0.changed)();
        self.find_server(true);
        self.server()
    }
    pub fn set_own_server(&self, address: &str) -> Server {
        if self.party().inside() { return self.server() }
        (self.0.keep.set)(SERVER, address);
        self.look_at_server()
    }

    fn device(&self) -> String {
        let kept = (self.0.keep.get)("listen_together_device");
        if !kept.is_empty() { return kept }
        let (a, b) = (random(), random());
        let id = format!("{:08x}-{:04x}-4{:03x}-{:04x}-{:012x}", a >> 32, a >> 16 & 0xffff, a & 0xfff, 0x8000 | b >> 48 & 0x3fff, b & 0xffff_ffff_ffff);
        (self.0.keep.set)("listen_together_device", &id);
        id
    }
    /// Begins a party. Gives its code. Waits for the server, as all below do.
    pub fn create(&self, me: &Me, most: usize, autoplay: bool) -> Result<String, String> {
        self.enter(me, |who| ("api/parties".into(), json!({ "userId": who.user, "deviceId": self.device(), "displayName": who.name, "avatarUrl": who.avatar, "maxMembers": most.clamp(2, 10), "autoplayEnabled": autoplay })))
    }
    pub fn join(&self, me: &Me, code: &str) -> Result<String, String> {
        let code = clean(code);
        self.may_join(&code).map_err(|e| e.words())?;
        self.enter(me, |who| (format!("api/parties/{code}/join"), json!({ "userId": who.user, "deviceId": self.device(), "displayName": who.name, "avatarUrl": who.avatar, "maxMembers": null, "autoplayEnabled": null })))
    }
    fn may_join(&self, code: &str) -> Result<(), Fail> {
        if code.chars().count() != CODE { return Err(Fail::new("bad_code", "A party code is six letters or digits.")) }
        if self.kicks().contains_key(code) { return Err(Fail::new("recently_kicked", "Couldn't let you in — you've recently been removed from this party.")) }
        Ok(())
    }
    fn enter(&self, me: &Me, what: impl Fn(&Me) -> (String, Value)) -> Result<String, String> {
        if !self.has_server() { return Err("Set the party server address first.".into()) }
        let (path, body) = what(me);
        let go = |server: &str| ask::<Entered>(http::post(format!("{server}/{path}")).json(&body));
        let mut server = self.find_server(false);
        let mut got = go(&server);
        if server != usual() && !usual().is_empty() && got.as_ref().is_err_and(|e| e.elsewhere()) {
            let second = go(usual());
            if second.is_ok() {
                server = usual().into();
                let mut r = self.room();
                (r.idle, r.server) = (server.clone(), Server::Online { ms: 0, own: true, instead: true });
            }
            got = second;
        }
        let e = match got {
            Ok(e) => e,
            Err(f) => {
                let words = f.words();
                log!("listen together: could not enter a party: {}", hidden(&words));
                self.change(|p| p.error = Some(words.clone()));
                return Err(words);
            }
        };
        self.write_down(&e.code, &e.token, &server);
        let run = {
            let mut r = self.room();
            (r.active, r.token, r.clock, r.out, r.deeds) = (server, e.token, Clock::default(), None, Arc::default());
            let mut p = Party { code: Some(e.code.clone()), you: Some(e.you), link: Link::Connecting, ..Party::default() };
            p.took(e.party);
            r.party = Arc::new(p);
            r.run += 1;
            r.run
        };
        (self.0.changed)();
        let me = self.clone();
        std::thread::Builder::new().name("party".into()).stack_size(1 << 20).spawn(move || me.stay(run)).unwrap();
        Ok(e.code)
    }
    pub fn leave(&self) {
        let (code, token, server) = {
            let mut r = self.room();
            r.run += 1;
            let code = r.party.code.clone();
            let server = if r.active.is_empty() { r.idle.clone() } else { std::mem::take(&mut r.active) };
            (r.party, r.deeds, r.out, r.clock) = (Arc::default(), Arc::default(), None, Clock::default());
            (code, std::mem::take(&mut r.token), server)
        };
        self.write_down("", "", "");
        (self.0.changed)();
        if let Some(code) = code.filter(|_| !token.is_empty() && !server.is_empty()) { leave_there(&server, &code, &token) }
    }
    /// Who is in a party, before joining it.
    pub fn preview(&self, code: &str, server: Option<&str>) -> Result<Preview, String> {
        let code = clean(code);
        self.may_join(&code).map_err(|e| e.words())?;
        let base = match server.filter(|s| !s.trim().is_empty()) { Some(s) => address(s).map_err(|_| "Enter a valid party server address.")?, None => self.find_server(false) };
        if base.is_empty() { return Err("Set the party server address first.".into()) }
        match ask::<Preview>(http::get(format!("{base}/api/parties/{code}/preview"))) {
            Ok(p) => Ok(p),
            Err(Fail::Said { status: 404, code: c, .. }) if c == "http_404" => Ok(Preview { code, ..Preview::default() }),
            Err(f) => { log!("listen together: preview failed: {}", hidden(&f.words())); Err(f.words()) }
        }
    }
    /// Into another party, perhaps on another server, and back into this one if that fails.
    pub fn switch(&self, me: &Me, server: Option<&str>, code: &str) -> Result<String, String> {
        let (was, own) = (self.party().code.clone(), self.own_server());
        let to = server.map_or_else(|| if own.is_empty() { self.room().idle.clone() } else { own.clone() }, String::from);
        self.leave();
        if to != self.room().idle { self.set_own_server(&to); }
        let e = match self.join(me, code) { Ok(c) => return Ok(c), Err(e) => e };
        if self.own_server() != own { self.set_own_server(&own); }
        if let Some(was) = was { let _ = self.join(me, &was); }
        Err(e)
    }

    fn kicks(&self) -> BTreeMap<String, i64> {
        let all: BTreeMap<String, i64> = serde_json::from_str(&(self.0.keep.get)("listen_together_kicked_until")).unwrap_or_default();
        all.into_iter().filter(|(_, until)| *until > now_ms()).collect()
    }
    fn kicked(&self) {
        let Some(code) = self.party().code.clone() else { return };
        let mut all = self.kicks();
        all.insert(clean(&code), now_ms() + KICKED_FOR);
        (self.0.keep.set)("listen_together_kicked_until", &serde_json::to_string(&all).unwrap());
    }

    /// Asks for something to be done to what the party plays.
    pub fn control(&self, action: &str, more: Value) {
        if self.party().locked() { return }
        let mut v = json!({ "type": "control", "action": action });
        if let (Value::Object(v), Value::Object(m)) = (&mut v, more) { v.extend(m) }
        self.send(v);
    }
    fn send(&self, v: Value) { if let Some(o) = &self.room().out { let _ = o.send(v.to_string()); } }
    /// Where the party is in its song.
    pub fn at(&self) -> Option<i64> {
        let r = self.room();
        let p = &r.party.playback;
        let track = p.track.as_ref()?;
        if !p.is_playing { return Some(p.position_ms) }
        let Some((ahead, _)) = r.clock.best else { return Some(p.effective_position_ms) };
        let at = p.position_ms + (ticks() + ahead - p.anchor_ms).max(0);
        Some(track.duration_ms.map_or(at, |d| at.min(d)))
    }
    /// How long until it begins, when all begin at one moment.
    pub fn begins_in(&self) -> i64 {
        let r = self.room();
        let p = &r.party.playback;
        match r.clock.best { Some((ahead, _)) if p.is_playing => (p.anchor_ms - ticks() - ahead).max(0), _ => 0 }
    }

    fn mine(&self, run: u64) -> bool { self.room().run == run }
    /// Keeps talking to the server for as long as the app is in the party.
    fn stay(&self, run: u64) {
        let mut wait = 1000;
        while self.mine(run) {
            self.change(|p| p.link = Link::Connecting);
            let (url, token) = {
                let r = self.room();
                (format!("{}/ws/parties/{}", r.active.replacen("http", "ws", 1), r.party.code.as_deref().unwrap_or("")), r.token.clone())
            };
            match Socket::open(&url, &[("Authorization", &format!("Bearer {token}"))]) {
                Err(e) => log!("listen together: no connection: {}", hidden(&e)),
                Ok(s) if !self.mine(run) => return s.close(),
                Ok(s) => { wait = 1000; if !self.talk(s, run) { return } }
            }
            if !self.mine(run) { return }
            { let mut r = self.room(); r.out = None; r.clock = Clock::default() }
            self.change(|p| (p.link, p.in_step) = (Link::Connecting, false));
            std::thread::sleep(Duration::from_millis(wait / 2 + random() % (wait + 1)));
            wait = (wait * 2).min(30_000);
        }
    }
    /// False once the app has left.
    fn talk(&self, mut s: Socket, run: u64) -> bool {
        let (tx, rx) = channel();
        self.room().out = Some(tx);
        self.change(|p| (p.link, p.error) = (Link::Live, None));
        let (mut ping, mut pings, mut report) = (ticks(), 0, ticks() + 10_000);
        loop {
            if !self.mine(run) { s.close(); return false }
            let now = ticks();
            if now >= ping {
                pings += 1;
                ping = now + if pings < 4 { 300 } else { 15_000 };
                if s.send(&json!({ "type": "ping", "clientMs": ticks() }).to_string()).is_err() { return true }
            }
            if now >= report {
                report = now + 10_000;
                if let Some(at) = self.at() { if s.send(&json!({ "type": "report", "positionMs": at, "isPlaying": self.party().playback.is_playing }).to_string()).is_err() { return true } }
            }
            while let Ok(t) = rx.try_recv() { if s.send(&t).is_err() { return true } }
            match s.read(Duration::from_millis(40)) {
                Got::Text(t) => if !self.heard(&t, run) { s.close(); self.leave(); return false },
                Got::Nothing => {}
                Got::Closed(e) => { log!("listen together: connection dropped: {}", hidden(&e)); return true }
            }
        }
    }
    /// Takes in what the server says. False when the app is no longer in the party.
    fn heard(&self, text: &str, run: u64) -> bool {
        let now = ticks();
        let Ok(v) = serde_json::from_str::<Value>(text) else { return true };
        if !self.mine(run) { return true }
        fn read<T: for<'a> Deserialize<'a>>(v: &Value, k: &str) -> Option<T> { serde_json::from_value(v.get(k)?.clone()).ok() }
        let num = |k: &str| v[k].as_i64().or_else(|| v[k].as_f64().map(|n| n as i64));
        match v["type"].as_str().unwrap_or("") {
            "welcome" => if let Some(w) = read::<Whole>(&v, "party") {
                let you = read::<Member>(&v, "you");
                self.change(|p| { p.code = Some(w.code.clone()).filter(|c| !c.is_empty()).or(p.code.take()); p.you = you.or(p.you.take()); (p.link, p.error) = (Link::Live, None); p.took(w) });
            },
            "pong" => if let (Some(sent), Some(theirs)) = (num("clientMs"), num("serverMs")) {
                let trip = { let mut r = self.room(); r.clock.heard(sent, theirs, now); r.clock.best.map_or(0, |b| b.1) };
                self.change(|p| (p.in_step, p.round_trip) = (true, trip));
            },
            "state" => if let Some(new) = read::<Playback>(&v, "playback") {
                let old = self.party();
                if new.seq < old.playback.seq { return true }
                let behind = new.queue_seq != old.queue.seq;
                self.change(|p| p.playback = new);
                if behind { self.send(json!({ "type": "syncQueue" })) }
            },
            "queue" => if let Some(q) = read::<Line>(&v, "queue") { self.change(|p| if q.seq >= p.queue.seq { p.queue = q }) },
            "members" => if let Some(all) = read::<Vec<Member>>(&v, "members") {
                let (most, only) = (num("maxMembers"), v["hostOnlyControl"].as_bool());
                self.change(|p| {
                    if let Some(y) = &p.you { if let Some(m) = all.iter().find(|m| m.member_id == y.member_id) { p.you = Some(m.clone()) } }
                    p.members = all;
                    if let Some(m) = most { p.most = m.max(0) as usize }
                    if let Some(o) = only { p.host_only = o }
                });
            },
            "activity" => if let (Some(what), Some(by)) = (v["action"].as_str(), v["by"].as_str().filter(|b| !b.trim().is_empty())) {
                let detail = v["detail"].as_str().filter(|d| !d.trim().is_empty());
                let d = Deed { what: detail.unwrap_or(what).into(), by: by.into(), at: num("atMs").unwrap_or_else(now_ms) };
                { let mut r = self.room(); let all = Arc::make_mut(&mut r.deeds); all.insert(0, d); all.truncate(100) }
                (self.0.changed)();
            },
            "error" => {
                let said = v["message"].as_str().map(String::from);
                self.change(|p| p.error = said);
                if matches!(v["error"].as_str(), Some("bad_token" | "no_such_party")) { return false }
            }
            "bye" => { if v["reason"] == "kicked" { self.kicked() } return false }
            _ => {}
        }
        true
    }
}
fn leave_there(server: &str, code: &str, token: &str) { let _ = http::post(format!("{server}/api/parties/{code}/leave")).header("Authorization", format!("Bearer {token}")).timeout(20).send(); }
/// Without where the server is: logs get shown to others.
fn hidden(text: &str) -> String { re!(r#"(?i)(?:https?|wss?)://[^\s,;)\]}'"]+"#).replace_all(text, "<party server>").into_owned() }

// ---- Keeping up ----

/// Whether to move to where the party is.
#[derive(Clone, Default, PartialEq, Debug)]
pub struct Drift { pub seen: i64, strikes: u32, not_before: i64 }
impl Drift {
    /// `off` is how far ahead of the party the player is, `seq` which of its changes this is after.
    pub fn check(&mut self, off: i64, seq: i64, now: i64) -> bool {
        if seq != self.seen { (self.seen, self.strikes) = (seq, 0); return off.abs() > 120 }
        if off.abs() <= 1200 { self.strikes = 0; return false }
        if now < self.not_before { return false }
        self.strikes += 1;
        if self.strikes < 2 { return false }
        (self.strikes, self.not_before) = (0, now + 6000);
        true
    }
}
/// What a queue looks like to a party, and where in it is the song playing. The rest of an album or playlist stays out.
pub fn shared(songs: &[Song], index: usize, id: &str, length: i64) -> (Vec<Track>, Option<usize>) {
    let here = |s: &Song| s.local_path.is_none() && s.local_uri.is_none();
    let on = songs.get(index).filter(|s| s.id == id && here(s)).map(|_| index).or_else(|| songs.iter().position(|s| s.id == id && here(s)));
    let all: Vec<usize> = (0..songs.len()).filter(|i| here(&songs[*i]) && (on.is_some_and(|on| *i <= on) || songs[*i].tier != Tier::Context)).collect();
    let at = on.and_then(|on| all.iter().position(|i| *i == on));
    let tracks: Vec<Track> = all.iter().take(at.map_or(0, |a| a) + 1 + WAITING).map(|i| Track::of(&songs[*i], if songs[*i].id == id { length } else { 0 })).collect();
    let at = tracks.iter().position(|t| t.video_id == id);
    (tracks, at)
}
/// The code in an invitation, if that is what it is.
pub fn invited(link: &str) -> Option<String> {
    let link = link.trim();
    let code = link.get(..INVITES.len()).filter(|p| p.eq_ignore_ascii_case(INVITES)).and_then(|_| after(&link[INVITES.len()..], "/invite/"))?;
    let code = code.split(['?', '#']).next()?;
    (code.len() == CODE && code.chars().all(|c| c.is_ascii_alphanumeric())).then(|| code.to_uppercase())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn addresses() {
        for (raw, out) in [("", Ok("")), (" Party.Example.com/ ", Ok("https://party.example.com")), ("http://localhost:8080/x/", Ok("http://localhost:8080/x")), ("https://[::1]:90", Ok("https://[::1]:90")),
            ("a b", Err(Bad::Spaces)), ("ftp://a.b", Err(Bad::Address)), ("party", Err(Bad::Address)), ("a.b:99999", Err(Bad::Port)), ("a.b/../c", Err(Bad::Path)), ("a.b/?x", Err(Bad::Query)), ("a.b/#x", Err(Bad::Fragment)), ("u@a.b", Err(Bad::Address)), ("-a.b", Err(Bad::Address))] {
            assert_eq!(address(raw).as_deref().map_err(|e| *e), out, "{raw}");
        }
    }
    #[test]
    fn invitations() {
        assert_eq!(invited("https://bitchord.kushagrasingh.in/invite/ab12cd?x=1").as_deref(), Some("AB12CD"));
        assert_eq!(invited("https://bitchord.kushagrasingh.in/invite/ab12c"), None);
        assert_eq!(invited("https://elsewhere.org/invite/ab12cd"), None);
    }
    #[test]
    fn the_quickest_answer_sets_the_clock() {
        let mut c = Clock::default();
        c.heard(1000, 51_100, 1200);
        assert_eq!(c.best, Some((50_000, 200)));
        c.heard(2000, 52_020, 2020);
        assert_eq!(c.best, Some((50_010, 20)));
        c.heard(3000, 53_300, 3500);
        assert_eq!(c.best, Some((50_010, 20)));
    }
    #[test]
    fn moves_only_when_it_has_to() {
        let mut d = Drift::default();
        assert!(d.check(200, 1, 0));
        assert!(!d.check(1000, 1, 10));
        assert!(!d.check(1500, 1, 20));
        assert!(d.check(1500, 1, 30));
        assert!(!d.check(1500, 1, 40));
        assert!(!d.check(1500, 1, 50), "too soon after the last time");
        assert!(d.check(-1500, 1, 6050) || d.check(-1500, 1, 6060));
        assert!(!d.check(100, 2, 7000));
    }
    fn song(id: &str, tier: Tier) -> Song { Song { id: id.into(), tier, ..Song::default() } }
    #[test]
    fn only_what_was_chosen_is_shared() {
        let mut all = vec![song("a", Tier::Context), song("b", Tier::Context), song("c", Tier::User), song("d", Tier::Context), song("e", Tier::Autoplay)];
        let (t, at) = shared(&all, 1, "b", 5000);
        assert_eq!(t.iter().map(|t| t.video_id.as_str()).collect::<Vec<_>>(), ["a", "b", "c", "e"]);
        assert_eq!((at, t[1].duration_ms, t[2].duration_ms, t[3].from_autoplay), (Some(1), Some(5000), None, true));
        all.extend((0..40).map(|i| song(&format!("x{i}"), Tier::User)));
        assert_eq!(shared(&all, 1, "b", 0).0.len(), 2 + WAITING);
    }
    #[test]
    fn the_nearest_of_the_same_song_is_meant() {
        let t = |id: &str| Track { video_id: id.into(), ..Track::default() };
        let l = Line { seq: 3, index: Some(0), items: vec![t("a"), t("b"), t("a"), t("c")] };
        let p = Playback { queue_seq: 3, queue_index: Some(1), ..Playback::default() };
        assert_eq!(l.place(&p, "a"), Some(2));
        assert_eq!(l.place(&Playback::default(), "a"), Some(0));
        assert_eq!(l.following(&p, "a").len(), 1);
        assert!(l.following(&p, "z").is_empty());
    }
    #[test]
    fn one_finds_songs_for_all() {
        let m = |id: &str, host, on| Member { member_id: id.into(), is_host: host, connected: on, ..Member::default() };
        let mut p = Party { code: Some("X".into()), members: vec![m("b", false, true), m("a", false, true), m("h", true, true)], ..Party::default() };
        assert_eq!(p.supplier(), Some("h"));
        p.members[2].connected = false;
        assert_eq!(p.supplier(), Some("a"));
        p.host_only = true;
        assert_eq!(p.supplier(), None);
    }
}
