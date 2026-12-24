//! Showing what plays on Discord: through Discord itself where it runs on this computer, else through the
//! account whose token was given.
use crate::text::{now_ms, random};
use crate::ws::{Got, Socket};
use crate::yt::json::*;
use crate::{http, log, Res};
use base64::Engine;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

const APP: &str = "1543679166967193620";
const AGENT: &str = "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) discord/0.0.83 Chrome/120.0.0.0 Electron/28.2.10 Safari/537.36";
const GATEWAY: &str = "wss://gateway.discord.gg/?v=9&encoding=json";

#[derive(Clone, PartialEq, Debug, Default)]
pub struct Card {
    /// What it is called instead of the app's own name.
    pub name: Option<String>,
    /// 0 playing, 2 listening, 3 watching, 5 competing in.
    pub kind: u8,
    pub title: String,
    pub artist: String,
    pub link: String,
    pub art: Option<String>,
    pub quality: Option<String>,
    /// When the song began and will end, as the clock goes.
    pub from: i64,
    pub until: i64,
    /// Whether the song's name is what is shown beside the user's, rather than the artist's.
    pub lead_song: bool,
    pub buttons: Vec<(String, String)>,
    pub status: String,
}
enum Do { Show(Box<Card>, String), Clear, Look }
#[derive(Clone)]
pub struct Discord(Sender<Do>);
impl Discord {
    /// `found` is told whether Discord runs on this computer.
    pub fn new(found: impl Fn(bool) + Send + 'static) -> Discord {
        let (tx, rx) = channel();
        std::thread::Builder::new().name("discord".into()).stack_size(512 << 10).spawn(move || Worker { found: Box::new(found), here: false, looked: None, pipe: None, gate: None, art: HashMap::new() }.run(rx)).unwrap();
        Discord(tx)
    }
    /// With an empty token only Discord on this computer is asked.
    pub fn show(&self, c: Card, token: &str) { let _ = self.0.send(Do::Show(Box::new(c), token.into())); }
    pub fn clear(&self) { let _ = self.0.send(Do::Clear); }
    pub fn look(&self) { let _ = self.0.send(Do::Look); }
}
struct Worker { found: Box<dyn Fn(bool) + Send>, here: bool, looked: Option<Instant>, pipe: Option<Pipe>, gate: Option<Gate>, art: HashMap<String, String> }
impl Worker {
    fn run(mut self, rx: Receiver<Do>) {
        loop {
            let next = match &self.gate { None => rx.recv().map_err(|_| RecvTimeoutError::Disconnected), Some(_) => rx.recv_timeout(Duration::ZERO) };
            match next {
                Ok(d) => {
                    // Only the newest of several counts.
                    let mut d = d;
                    while let Ok(n) = rx.try_recv() { if matches!(n, Do::Look) { self.probe() } else { d = n } }
                    match d { Do::Look => self.probe(), Do::Clear => self.clear(), Do::Show(c, token) => self.show(&c, &token) }
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return self.clear(),
            }
            if let Some(g) = &mut self.gate { g.turn(Duration::from_secs(1)) }
        }
    }
    fn say(&mut self, here: bool) { if here != self.here { self.here = here; (self.found)(here) } }
    fn connect(&mut self) -> bool {
        self.looked = Some(Instant::now());
        self.pipe = Pipe::open();
        self.say(self.pipe.is_some());
        self.pipe.is_some()
    }
    fn probe(&mut self) { if self.pipe.as_mut().is_none_or(|p| p.ping().is_err()) { self.connect(); } }
    fn clear(&mut self) {
        if let Some(p) = &mut self.pipe { if p.activity(None).is_err() { self.pipe = None; self.say(false) } }
        if let Some(g) = self.gate.take() { g.close() }
    }
    fn show(&mut self, c: &Card, token: &str) {
        let had = self.pipe.is_some();
        if had || self.looked.is_none_or(|l| l.elapsed() > Duration::from_secs(10)) && self.connect() {
            for again in [had, false] {
                if self.pipe.as_mut().is_some_and(|p| p.activity(Some(local(c))).is_ok()) { if let Some(g) = self.gate.take() { g.close() } return }
                self.pipe = None;
                self.say(false);
                if !again || !self.connect() { break }
            }
        }
        if token.is_empty() { if let Some(g) = self.gate.take() { g.close() } return }
        let art = c.art.as_ref().map(|a| self.art.get(a).cloned().unwrap_or_else(|| match outside(token, a) { Ok(k) => { self.art.insert(a.clone(), k.clone()); k } Err(e) => { log!("discord: no picture: {e}"); a.clone() } }));
        if self.gate.as_ref().is_some_and(|g| g.token != token) { self.gate.take().unwrap().close() }
        self.gate.get_or_insert_with(|| Gate::new(token)).show(remote(c, art));
    }
}
fn assets(c: &Card, art: Option<&str>) -> Value {
    let mut a = json!({});
    if let Some(x) = art { a["large_image"] = x.into() }
    if let Some(q) = &c.quality { a["large_text"] = q.as_str().into() }
    a
}
/// As Discord on this computer takes it.
fn local(c: &Card) -> Value {
    let mut a = json!({
        "type": c.kind, "details": c.title, "state": c.artist, "status_display_type": if c.lead_song { 2 } else { 1 },
        "timestamps": {"start": c.from, "end": c.until}, "assets": assets(c, c.art.as_deref()),
    });
    if let Some(n) = &c.name { a["name"] = n.as_str().into() }
    if !c.buttons.is_empty() { a["buttons"] = c.buttons.iter().map(|b| json!({"label": b.0, "url": b.1})).collect() }
    a
}
/// As its server takes it from an account.
fn remote(c: &Card, art: Option<String>) -> Value {
    let mut a = json!({
        "name": c.name.as_deref().unwrap_or("BitChord"), "type": c.kind, "details": c.title, "details_url": c.link, "state": c.artist,
        "status_display_type": if c.lead_song { 2 } else { 1 }, "timestamps": {"start": c.from, "end": c.until}, "assets": assets(c, art.as_deref()),
    });
    if !c.buttons.is_empty() {
        a["buttons"] = c.buttons.iter().map(|b| b.0.as_str()).collect();
        a["metadata"] = json!({"button_urls": c.buttons.iter().map(|b| b.1.as_str()).collect::<Vec<_>>()});
        a["application_id"] = APP.into();
    }
    json!({"activities": [a], "afk": true, "since": now_ms(), "status": if c.status.is_empty() { "online" } else { &c.status }})
}

// ---- Discord on this computer ----

#[cfg(windows)]
type Line = std::fs::File;
#[cfg(not(windows))]
type Line = std::os::unix::net::UnixStream;
struct Pipe(Line);
impl Pipe {
    #[cfg(windows)]
    fn all() -> impl Iterator<Item = Line> { (0..10).filter_map(|i| std::fs::OpenOptions::new().read(true).write(true).open(format!(r"\\.\pipe\discord-ipc-{i}")).ok()) }
    #[cfg(not(windows))]
    fn all() -> impl Iterator<Item = Line> {
        let root = std::env::var("XDG_RUNTIME_DIR").unwrap_or_else(|_| "/tmp".into());
        (0..10).filter_map(move |i| Line::connect(format!("{root}/discord-ipc-{i}")).ok()).inspect(|l| { let _ = l.set_read_timeout(Some(Duration::from_secs(5))); })
    }
    fn open() -> Option<Pipe> {
        Pipe::all().map(Pipe).find_map(|mut p| { p.say(0, &json!({"v": 1, "client_id": APP})).ok()?; p.hear().ok()?; Some(p) })
    }
    fn say(&mut self, op: u32, v: &Value) -> std::io::Result<()> { self.0.write_all(&frame(op, &v.to_string())) }
    fn hear(&mut self) -> std::io::Result<Value> {
        let mut head = [0; 8];
        self.0.read_exact(&mut head)?;
        let (op, n) = (u32::from_le_bytes(head[..4].try_into().unwrap()), u32::from_le_bytes(head[4..].try_into().unwrap()));
        if n > 1 << 20 { return Err(std::io::ErrorKind::InvalidData.into()) }
        let mut body = vec![0; n as usize];
        self.0.read_exact(&mut body)?;
        let v: Value = serde_json::from_slice(&body).unwrap_or_default();
        if op == 2 { log!("discord closed the line: {v}"); return Err(std::io::ErrorKind::ConnectionAborted.into()) }
        Ok(v)
    }
    /// The answer is waited for, so that none pile up.
    fn ping(&mut self) -> std::io::Result<()> { self.say(3, &json!({"at": now_ms()}))?; self.hear().map(|_| ()) }
    fn activity(&mut self, a: Option<Value>) -> std::io::Result<()> {
        self.say(1, &json!({"cmd": "SET_ACTIVITY", "args": {"pid": std::process::id(), "activity": a}, "nonce": format!("{:016x}", random())}))?;
        let said = self.hear()?;
        if (&said).s("evt").as_deref() == Some("ERROR") { log!("discord refused it: {}", said["data"]) }
        Ok(())
    }
}
impl Drop for Pipe { fn drop(&mut self) { let _ = self.say(2, &json!({})); } }
fn frame(op: u32, text: &str) -> Vec<u8> { [&op.to_le_bytes()[..], &(text.len() as u32).to_le_bytes(), text.as_bytes()].concat() }

// ---- Its server, as the account ----

#[derive(Clone, PartialEq, Debug)]
pub struct User { pub username: String, pub name: String, pub avatar: Option<String> }
fn system() -> &'static str { if cfg!(windows) { "Windows" } else { "Linux" } }
/// What its own program says about itself.
fn properties() -> &'static str {
    static P: OnceLock<String> = OnceLock::new();
    P.get_or_init(|| {
        let id = || { let (a, b) = (random(), random()); format!("{:08x}-{:04x}-4{:03x}-a{:03x}-{:012x}", a >> 32, a >> 16 & 0xffff, a & 0xfff, b >> 52, b & 0xffff_ffff_ffff) };
        let v = json!({
            "os": system(), "browser": "Discord Client", "device": "", "system_locale": "en-US", "client_version": "0.0.83", "release_channel": "stable",
            "client_build_number": 352675, "device_vendor_id": id(), "client_uuid": id(), "client_launch_id": id(),
        });
        base64::engine::general_purpose::STANDARD.encode(v.to_string())
    })
}
fn as_account(r: http::Req, token: &str) -> http::Req { r.header("Authorization", token).agent(AGENT).header("X-Super-Properties", properties()).timeout(20) }
/// Who a token is.
pub fn user(token: &str) -> Res<User> {
    let v = as_account(http::get("https://discord.com/api/v9/users/@me"), token).read_json()?;
    let v = &v;
    let (id, username) = (v.s("id").ok_or("Discord returned no user")?, v.s("username").ok_or("Discord returned no user")?);
    Ok(User { avatar: v.s("avatar").filter(|a| !a.is_empty()).map(|a| format!("https://cdn.discordapp.com/avatars/{id}/{a}.png")), name: v.s("global_name").unwrap_or_else(|| username.clone()), username })
}
/// A picture of ours, as one of theirs.
fn outside(token: &str, url: &str) -> Res<String> {
    let v = as_account(http::post(format!("https://discord.com/api/v9/applications/{APP}/external-assets")), token).json(&json!({"urls": [url]})).read_json()?;
    Some(&v[0]).and_then(|v| v.s("external_asset_path")).map(|p| format!("mp:{p}")).ok_or_else(|| "no address".into())
}
struct Gate {
    token: String,
    s: Option<Socket>,
    /// When to try again, and how long to wait the time after.
    retry: Option<Instant>,
    wait: u64,
    seq: Option<i64>,
    session: Option<String>,
    resume: Option<String>,
    beat: Option<(Duration, Instant)>,
    acked: bool,
    ready: bool,
    want: Option<Value>,
}
impl Gate {
    fn new(token: &str) -> Gate { Gate { token: token.into(), s: None, retry: None, wait: 1, seq: None, session: None, resume: None, beat: None, acked: true, ready: false, want: None } }
    fn send(&mut self, op: u8, d: Value) {
        let failed = self.s.as_mut().is_some_and(|s| s.send(&json!({"op": op, "d": d}).to_string()).is_err());
        if failed { self.lost("could not write") }
    }
    fn show(&mut self, v: Value) {
        self.want = Some(v.clone());
        if self.ready { self.send(3, v) } else if self.s.is_none() { self.retry = None }
    }
    fn lost(&mut self, why: &str) {
        log!("discord: {why}; again in {} s", self.wait);
        (self.s, self.beat, self.ready) = (None, None, false);
        self.retry = Some(Instant::now() + Duration::from_secs(self.wait));
        self.wait = (self.wait * 2).min(60);
    }
    fn forget(&mut self) { (self.seq, self.session, self.resume) = (None, None, None) }
    fn turn(&mut self, within: Duration) {
        if self.s.is_none() {
            if let Some(at) = self.retry { if at > Instant::now() { return std::thread::sleep(within.min(at - Instant::now())) } }
            let url = self.resume.clone().unwrap_or_else(|| GATEWAY.into());
            match Socket::open(&url, &[("User-Agent", AGENT), ("Accept-Language", "en-US")]) {
                Ok(s) => (self.s, self.acked) = (Some(s), true),
                Err(e) => { self.forget(); return self.lost(&e) }
            }
        }
        if let Some((every, next)) = self.beat { if next <= Instant::now() {
            if !self.acked { return self.lost("it stopped answering") }
            self.beat = Some((every, Instant::now() + every));
            self.acked = false;
            self.send(1, json!(self.seq));
        } }
        let Some(s) = &mut self.s else { return };
        let text = match s.read(within) {
            Got::Text(t) => t,
            Got::Nothing => return,
            Got::Closed(why) => {
                // The token is no good: nothing changes by trying again.
                if why.starts_with("4004") { self.want = None; self.wait = 3600 }
                if why.starts_with('4') { self.forget() }
                return self.lost(&why);
            }
        };
        let Ok(v) = serde_json::from_str::<Value>(&text) else { return };
        if let Some(n) = v["s"].as_i64() { self.seq = Some(n) }
        match v["op"].as_i64() {
            Some(10) => {
                let every = Duration::from_millis(v["d"]["heartbeat_interval"].as_u64().unwrap_or(41_250));
                self.beat = Some((every, Instant::now()));
                match (&self.session, self.seq) {
                    (Some(id), Some(seq)) => { let d = json!({"seq": seq, "session_id": id, "token": self.token}); self.send(6, d) }
                    _ => self.identify(),
                }
            }
            Some(11) => self.acked = true,
            Some(1) => { let d = json!(self.seq); self.send(1, d) }
            Some(7) => { self.wait = 1; self.lost("asked to connect again"); self.retry = None }
            Some(9) => { self.forget(); std::thread::sleep(Duration::from_millis(150)); self.identify() }
            Some(0) if v["t"] == "READY" || v["t"] == "RESUMED" => {
                let d = &v["d"];
                if let Some(id) = d.s("session_id") { self.session = Some(id) }
                if let Some(u) = d.s("resume_gateway_url") { self.resume = Some(format!("{u}/?v=9&encoding=json")) }
                (self.ready, self.wait) = (true, 1);
                if let Some(w) = self.want.clone() { self.send(3, w) }
            }
            _ => {}
        }
    }
    fn identify(&mut self) {
        let d = json!({
            "capabilities": 16381, "compress": false, "largeThreshold": 100, "properties": {"os": system(), "browser": "Discord Client", "device": "desktop"}, "token": self.token,
            "client_state": {"guild_versions": {}, "highest_last_message_id": "0", "read_state_version": 0, "user_guild_settings_version": -1, "user_settings_version": -1, "private_channels_version": "0", "api_code_version": 0},
            "presence": {"activities": [], "afk": false, "since": 0, "status": "online"},
        });
        self.send(2, d)
    }
    fn close(mut self) { if self.ready { self.send(3, json!({"activities": [], "afk": true, "since": 0, "status": "online"})) } if let Some(s) = self.s.take() { s.close() } }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn card() -> Card { Card { title: "T".into(), artist: "A".into(), kind: 2, from: 1, until: 2, buttons: vec![("Listen".into(), "https://x".into())], ..Card::default() } }
    #[test]
    fn both_ways_say_the_same() {
        let (a, b) = (local(&card()), &remote(&card(), Some("mp:x".into()))["activities"][0]);
        assert_eq!((&a["details"], &a["buttons"][0]["label"], &a["status_display_type"]), (&b["details"], &b["buttons"][0], &b["status_display_type"]));
        assert_eq!((b["name"].as_str(), b["assets"]["large_image"].as_str(), b["application_id"].as_str()), (Some("BitChord"), Some("mp:x"), Some(APP)));
        assert_eq!(frame(1, "{}"), [1, 0, 0, 0, 2, 0, 0, 0, b'{', b'}']);
    }
    #[test]
    fn signs_in_and_shows_what_plays() {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let at = format!("ws://{}/", l.local_addr().unwrap());
        let there = std::thread::spawn(move || {
            let mut s = tungstenite::accept(l.accept().unwrap().0).unwrap();
            let say = |s: &mut tungstenite::WebSocket<_>, v: Value| s.send(tungstenite::Message::text(v.to_string())).unwrap();
            say(&mut s, json!({"op": 10, "d": {"heartbeat_interval": 60}}));
            let (mut said, mut beats) = (vec![], 0);
            while said.len() < 2 || beats < 2 {
                let v: Value = serde_json::from_str(s.read().unwrap().to_text().unwrap()).unwrap();
                match v["op"].as_i64() {
                    Some(1) => { beats += 1; say(&mut s, json!({"op": 11})) }
                    Some(2) => { said.push(v); say(&mut s, json!({"op": 0, "s": 1, "t": "READY", "d": {"session_id": "x"}})) }
                    _ => said.push(v),
                }
            }
            said
        });
        let mut g = Gate::new("token");
        g.resume = Some(at);
        g.show(remote(&card(), None));
        for _ in 0..40 { if !there.is_finished() { g.turn(Duration::from_millis(20)) } }
        let said = there.join().unwrap();
        assert_eq!((said[0]["d"]["token"].as_str(), said[1]["op"].as_i64(), said[1]["d"]["activities"][0]["details"].as_str()), (Some("token"), Some(3), Some("T")));
        assert_eq!(g.session.as_deref(), Some("x"));
    }
    #[test]
    #[cfg(not(windows))]
    fn talks_to_discord_on_this_computer() {
        let (a, b) = Line::pair().unwrap();
        let there = std::thread::spawn(move || {
            let mut p = std::mem::ManuallyDrop::new(Pipe(b));
            let asked = p.hear().unwrap();
            p.say(1, &json!({"evt": null})).unwrap();
            assert!(p.hear().is_err());
            asked
        });
        Pipe(a).activity(Some(local(&card()))).unwrap();
        let asked = there.join().unwrap();
        assert_eq!((asked["cmd"].as_str(), asked["args"]["activity"]["state"].as_str()), (Some("SET_ACTIVITY"), Some("A")));
    }
}
