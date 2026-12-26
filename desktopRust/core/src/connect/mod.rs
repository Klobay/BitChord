//! Playing on the phone and on this computer as one: the phones on the same network that run the app, and what is said with them.
//! A phone is known by its key and never by where it is, so it is found again after either has moved or started anew.
pub mod crypto;
pub mod find;
pub mod link;
pub mod said;

use base64::{engine::general_purpose::STANDARD as B64, Engine};
use find::{Found, Nets};
use link::{Greeting, Line, Open, Why};
use said::{Hello, Said, PORT};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::net::{SocketAddr, TcpStream};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, Weak};
use std::time::{Duration, Instant};

/// A phone that isn't there is looked for this often.
const LOOK: Duration = Duration::from_secs(12);
/// And this often while someone waits for one to show up.
const LOOK_HARD: Duration = Duration::from_secs(4);
/// The networks are looked at this often, for a change of them.
const NETS: Duration = Duration::from_secs(4);
/// One that isn't known stays listed this long after it last answered.
const LISTED: Duration = Duration::from_secs(20);
const BROWSE: Duration = Duration::from_millis(1500);

/// A phone this computer has a key for.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug, Default)]
#[serde(default)]
pub struct Phone {
    pub id: String,
    pub name: String,
    pub form: String,
    pub key: String,
    /// Where it was last: tried first, and never relied on.
    pub at: Option<SocketAddr>,
}
#[derive(Clone, PartialEq, Debug)]
pub enum Pairing { Calling, Code(String), Done, Declined, Failed(Why) }
/// A phone as the app shows it.
#[derive(Clone, PartialEq, Debug)]
pub struct Device { pub id: String, pub name: String, pub form: String, pub paired: bool, pub connected: bool }
#[derive(Clone, Debug)]
pub enum Event {
    /// Who is there, or how pairing goes, isn't what it was.
    Changed,
    /// The phones to remember.
    Keep(Vec<Phone>),
    Said(String, Said),
}
struct Live { at: SocketAddr, seen: Instant, name: String, form: String, line: Option<(u64, Line)>, /** It has forgotten this computer. */ refuses: bool }
struct Now {
    own: Hello,
    on: bool,
    phones: Vec<Phone>,
    live: HashMap<String, Live>,
    pairing: Option<(String, String, Pairing)>,
    /// Counts the pairings, so one that was given up says nothing more.
    try_: u64,
    call: Option<TcpStream>,
    calling: HashSet<SocketAddr>,
    /// Someone waits for a phone to show up, until then.
    waited: Option<Instant>,
    look_at: Option<Instant>,
    looking: bool,
    nets: Nets,
    lines: u64,
    running: bool,
}
struct Shared { now: Mutex<Now>, bell: Condvar, nets: fn() -> Nets, mdns: u16, port: u16, tell: Box<dyn Fn(Event) + Send + Sync> }
/// All phones, and who is there.
#[derive(Clone)]
pub struct Connect(Arc<Shared>);

fn thread(name: &str, f: impl FnOnce() + Send + 'static) {
    if let Err(e) = std::thread::Builder::new().name(name.into()).stack_size(512 << 10).spawn(f) { crate::log!("connect: {e}") }
}
impl Connect {
    pub fn new(own: Hello, phones: Vec<Phone>, on: bool, nets: fn() -> Nets, tell: impl Fn(Event) + Send + Sync + 'static) -> Connect { Connect::at(own, phones, on, nets, find::MDNS, PORT, tell) }
    fn at(own: Hello, phones: Vec<Phone>, on: bool, nets: fn() -> Nets, mdns: u16, port: u16, tell: impl Fn(Event) + Send + Sync + 'static) -> Connect {
        let now = Now {
            own, on, phones, live: HashMap::new(), pairing: None, try_: 0, call: None, calling: HashSet::new(), waited: None, look_at: Some(Instant::now()), looking: false, nets: Nets::default(), lines: 0, running: false,
        };
        let c = Connect(Arc::new(Shared { now: Mutex::new(now), bell: Condvar::new(), nets, mdns, port, tell: Box::new(tell) }));
        c.wake();
        c
    }
    fn now(&self) -> MutexGuard<'_, Now> { self.0.now.lock().unwrap_or_else(|e| e.into_inner()) }
    fn tell(&self, e: Event) { (self.0.tell)(e) }
    /// Begins to look, if there is anything to look for. Someone without a phone here costs nothing.
    fn wake(&self) {
        let mut n = self.now();
        if n.on && !n.running && (!n.phones.is_empty() || n.waited.is_some()) {
            n.running = true;
            let me = Arc::downgrade(&self.0);
            thread("phones", move || watch(me));
        }
        self.0.bell.notify_all();
    }

    // ---- What the app asks ----

    pub fn on(&self) -> bool { self.now().on }
    pub fn devices(&self) -> Vec<Device> {
        let n = self.now();
        let mut all: Vec<Device> = n.phones.iter().map(|p| {
            let l = n.live.get(&p.id);
            Device { id: p.id.clone(), name: p.name.clone(), form: p.form.clone(), paired: !l.is_some_and(|l| l.refuses), connected: l.is_some_and(|l| l.line.is_some()) }
        }).collect();
        let mut others: Vec<Device> = n.live.iter().filter(|(id, l)| l.seen.elapsed() < LISTED && !n.phones.iter().any(|p| p.id == **id))
            .map(|(id, l)| Device { id: id.clone(), name: l.name.clone(), form: l.form.clone(), paired: false, connected: false }).collect();
        others.sort_by(|a, b| (&a.name, &a.id).cmp(&(&b.name, &b.id)));
        all.extend(others);
        all
    }
    /// Which phone is being paired with, what it is called and how far that is.
    pub fn pairing(&self) -> Option<(String, String, Pairing)> { self.now().pairing.clone() }
    pub fn looking(&self) -> bool { self.now().looking }
    /// Someone looks at the list, so phones are to show up in it soon. Said again as long as that is so.
    pub fn wait_for_more(&self) {
        let mut n = self.now();
        let new = n.waited.is_none_or(|w| w < Instant::now());
        n.waited = Some(Instant::now() + Duration::from_secs(3));
        if new { n.look_at = Some(Instant::now()); drop(n); self.wake() }
    }
    pub fn set_on(&self, on: bool) {
        let mut n = self.now();
        if n.on == on { return }
        n.on = on;
        n.look_at = Some(Instant::now());
        if !on {
            for l in n.live.values().filter_map(|l| l.line.as_ref()) { l.1.hang_up() }
            n.live.clear();
        }
        drop(n);
        if !on { self.stop_pairing() }
        self.wake();
        self.tell(Event::Changed);
    }
    pub fn rename(&self, name: &str) {
        let mut n = self.now();
        n.own.name = name.into();
        for l in n.live.values().filter_map(|l| l.line.as_ref()) { let _ = l.1.say.send(Said::Device { name: name.into() }); }
    }
    /// Says something to a phone. False when it isn't there.
    pub fn say(&self, id: &str, s: Said) -> bool { self.now().live.get(id).and_then(|l| l.line.as_ref()).is_some_and(|l| l.1.say.send(s).is_ok()) }
    /// Says something to every phone there is.
    pub fn say_all(&self, s: &Said) { for l in self.now().live.values().filter_map(|l| l.line.as_ref()) { let _ = l.1.say.send(s.clone()); } }
    pub fn forget(&self, id: &str) {
        let mut n = self.now();
        n.phones.retain(|p| p.id != id);
        if let Some((_, l)) = n.live.remove(id).and_then(|l| l.line) { l.hang_up() }
        let all = n.phones.clone();
        drop(n);
        self.tell(Event::Keep(all));
        self.tell(Event::Changed);
    }
    /// Asks a phone that was found to be paired with. Its listener says yes there.
    pub fn pair(&self, id: &str) {
        let mut n = self.now();
        let Some(l) = n.live.get(id) else { return };
        if matches!(n.pairing, Some((_, _, Pairing::Calling | Pairing::Code(_)))) { return }
        let (at, name, own) = (l.at, l.name.clone(), n.own.clone());
        n.pairing = Some((id.into(), name, Pairing::Calling));
        n.try_ += 1;
        let run = n.try_;
        drop(n);
        self.tell(Event::Changed);
        let me = self.clone();
        thread("pairing", move || {
            let done = link::greet(at, &own, Duration::from_secs(4)).and_then(|g| {
                let mut n = me.now();
                if n.try_ != run { return Err(Why::Declined) }
                n.call = g.line();
                drop(n);
                g.pair(&own, |code| me.pairs(run, Pairing::Code(code)), |hello, key| me.keep(hello, key, at))
            });
            match done {
                Ok(o) => { me.pairs(run, Pairing::Done); me.talk(o, at) }
                Err(Why::Declined) => me.pairs(run, Pairing::Declined),
                Err(w) => { crate::log!("connect: pairing: {w:?}"); me.pairs(run, Pairing::Failed(w)) }
            }
        });
    }
    fn pairs(&self, run: u64, to: Pairing) {
        let mut n = self.now();
        if n.try_ != run { return }
        if let Some(p) = &mut n.pairing { p.2 = to }
        drop(n);
        self.tell(Event::Changed);
    }
    /// Gives up pairing, or puts away what came of it.
    pub fn stop_pairing(&self) {
        let mut n = self.now();
        n.try_ += 1;
        let going = matches!(n.pairing.take(), Some((_, _, Pairing::Calling | Pairing::Code(_))));
        if let Some(c) = n.call.take().filter(|_| going) { let _ = c.shutdown(std::net::Shutdown::Both); }
        drop(n);
        self.tell(Event::Changed);
    }
    fn keep(&self, hello: &Hello, key: &[u8], at: SocketAddr) {
        let mut n = self.now();
        n.phones.retain(|p| p.id != hello.id);
        n.phones.push(Phone { id: hello.id.clone(), name: hello.name.clone(), form: hello.form.clone(), key: B64.encode(key), at: Some(at) });
        let all = n.phones.clone();
        drop(n);
        self.tell(Event::Keep(all));
    }

    // ---- Finding them, and talking ----

    fn look(&self) {
        let (own, known, gates) = {
            let mut n = self.now();
            n.looking = true;
            let there = |id: &str| n.live.get(id).is_some_and(|l| l.line.is_some());
            let known: Vec<SocketAddr> = n.phones.iter().filter(|p| !there(&p.id)).filter_map(|p| p.at).collect();
            (n.nets.own.clone(), known, n.nets.leading())
        };
        let port = self.0.port;
        std::thread::scope(|s| {
            let call = |at: SocketAddr, guess: bool| { let _ = std::thread::Builder::new().stack_size(512 << 10).spawn_scoped(s, move || self.consider(at, guess)); };
            for at in &known { call(*at, true) }
            for g in gates { let at = (g, port).into(); if !known.contains(&at) { call(at, true) } }
            find::browse(&own, self.0.mdns, BROWSE, &|f: Found| {
                if f.id.as_ref().is_some_and(|id| self.now().live.get(id).is_some_and(|l| l.line.is_some())) { return }
                // Not within the network's own thread: other answers are still to be heard there.
                let me = self.clone();
                thread("a phone", move || me.consider(f.at, false));
            });
        });
        self.now().looking = false;
    }
    /// Calls whoever is there. A phone that is known goes on where it was, another is listed.
    fn consider(&self, at: SocketAddr, guess: bool) {
        let own = {
            let mut n = self.now();
            if !n.on || !n.calling.insert(at) { return }
            n.own.clone()
        };
        let answer = link::greet(at, &own, Duration::from_millis(if guess { 1500 } else { 3000 }));
        let open = answer.and_then(|g| self.met(g, at, &own));
        self.now().calling.remove(&at);
        match open {
            Ok(Some(o)) => { let me = self.clone(); thread("a phone's words", move || me.talk(o, at)) }
            Ok(None) => {}
            // Most guesses are wrong, which is nothing to speak of.
            Err(w) => if !guess { crate::log!("connect: {at}: {w:?}") },
        }
    }
    fn met(&self, g: Greeting, at: SocketAddr, own: &Hello) -> Result<Option<Open>, Why> {
        let id = g.hello.id.clone();
        if id == own.id { return Ok(None) }
        let mut n = self.now();
        let l = n.live.entry(id.clone()).or_insert_with(|| Live { at, seen: Instant::now(), name: String::new(), form: String::new(), line: None, refuses: false });
        let new = l.name != g.hello.name || l.seen.elapsed() > LISTED;
        (l.at, l.seen, l.name, l.form) = (at, Instant::now(), g.hello.name.clone(), g.hello.form.clone());
        if l.line.is_some() { return Ok(None) }
        let refuses = g.hello.known != Some(true);
        let changed = std::mem::replace(&mut l.refuses, refuses) != refuses || new;
        let key = n.phones.iter().find(|p| p.id == id).and_then(|p| B64.decode(&p.key).ok());
        drop(n);
        if changed { self.tell(Event::Changed) }
        let Some(key) = key.filter(|_| !refuses) else { return Ok(None) };
        match g.resume(&key, &own.name) {
            Err(Why::Unpaired) => {
                if let Some(l) = self.now().live.get_mut(&id) { l.refuses = true }
                self.tell(Event::Changed);
                Err(Why::Unpaired)
            }
            r => r.map(Some),
        }
    }
    /// Goes on for as long as the phone is there.
    fn talk(&self, o: Open, at: SocketAddr) {
        let (id, name, form) = (o.hello.id.clone(), o.hello.name.clone(), o.hello.form.clone());
        let (say, out) = std::sync::mpsc::channel();
        let mut n = self.now();
        if !n.on { return }
        n.lines += 1;
        let run = n.lines;
        let line = Line { say: say.clone(), tcp: o.line() };
        let l = Live { at, seen: Instant::now(), name: name.clone(), form, line: Some((run, line)), refuses: false };
        if let Some((_, was)) = n.live.insert(id.clone(), l).and_then(|l| l.line) { was.hang_up() }
        let mut keep = None;
        if let Some(p) = n.phones.iter_mut().find(|p| p.id == id) {
            if p.at != Some(at) || p.name != name { (p.at, p.name) = (Some(at), name); keep = Some(n.phones.clone()) }
        }
        drop(n);
        if let Some(all) = keep { self.tell(Event::Keep(all)) }
        let _ = say.send(Said::AddonsRequest);
        crate::log!("connect: talking to a phone at {at}");
        self.tell(Event::Changed);
        self.wake();
        o.run(out, |s| match s {
            Said::Ping { at } => { let _ = say.send(Said::Pong { at }); }
            Said::Pong { .. } | Said::Other => {}
            Said::Device { name } => {
                let mut n = self.now();
                if let Some(l) = n.live.get_mut(&id) { l.name = name.clone() }
                if let Some(p) = n.phones.iter_mut().find(|p| p.id == id) { p.name = name }
                let all = n.phones.clone();
                drop(n);
                self.tell(Event::Keep(all));
                self.tell(Event::Changed);
            }
            s => self.tell(Event::Said(id.clone(), s)),
        });
        let mut n = self.now();
        if let Some(l) = n.live.get_mut(&id) { if l.line.as_ref().is_some_and(|l| l.0 == run) {
            l.line = None;
            // It may only have been a moment without a network.
            n.look_at = Some(Instant::now() + Duration::from_secs(2));
        } }
        drop(n);
        crate::log!("connect: the phone at {at} has gone");
        self.0.bell.notify_all();
        self.tell(Event::Changed);
    }
}
/// Looks for phones as long as there is a reason to.
fn watch(me: Weak<Shared>) {
    let mut awake = Instant::now();
    let mut waited = Duration::ZERO;
    loop {
        let Some(c) = me.upgrade().map(Connect) else { return };
        let nets = (c.0.nets)();
        let mut n = c.now();
        let sought = n.waited.is_some_and(|w| w > Instant::now());
        if !sought { n.waited = None }
        if !n.on || (n.phones.is_empty() && !sought) { n.running = false; return }
        // After sleep, or on another network, every conversation is dead and says so only much later.
        let slept = awake.elapsed() > waited + Duration::from_secs(20);
        if slept || n.nets != nets {
            for l in n.live.values().filter_map(|l| l.line.as_ref()) {
                if slept || !matches!(l.1.local(), Some(SocketAddr::V4(a)) if a.ip().is_loopback() || nets.own.contains(a.ip())) { l.1.hang_up() }
            }
            n.live.retain(|_, l| l.line.is_some());
            n.nets = nets;
            n.look_at = Some(Instant::now());
        }
        let missing = n.phones.iter().any(|p| !n.live.get(&p.id).is_some_and(|l| l.line.is_some()));
        if n.look_at.is_some_and(|t| t <= Instant::now()) && (missing || sought) {
            n.look_at = None;
            drop(n);
            c.look();
            let mut n = c.now();
            let next = Instant::now() + if sought { LOOK_HARD } else { LOOK };
            n.look_at = Some(n.look_at.map_or(next, |t| t.min(next)));
            drop(n);
            c.tell(Event::Changed);
            (awake, waited) = (Instant::now(), Duration::ZERO);
            continue;
        }
        if n.look_at.is_none() { n.look_at = Some(Instant::now() + LOOK) }
        waited = n.look_at.map_or(NETS, |t| t.saturating_duration_since(Instant::now()).max(Duration::from_millis(20)).min(NETS));
        awake = Instant::now();
        let shared = c.0.clone();
        let _ = shared.bell.wait_timeout(n, waited);
    }
}

#[cfg(test)]
mod tests {
    use super::crypto::{Mine, Opener, Sealer};
    use super::said::{Control, State, Track};
    use super::*;
    use std::net::{Ipv4Addr, TcpListener, UdpSocket};
    use std::sync::atomic::{AtomicBool, AtomicU16, Ordering::Relaxed};
    use std::sync::mpsc::{channel, Receiver, Sender};
    use tungstenite::Message;

    /// This computer's own address where the network goes on, so that nothing in the tests leaves it.
    fn here() -> Ipv4Addr {
        let s = UdpSocket::bind("0.0.0.0:0").unwrap();
        let _ = s.connect("192.0.2.1:9");
        match s.local_addr() { Ok(SocketAddr::V4(a)) if !a.ip().is_unspecified() => *a.ip(), _ => Ipv4Addr::LOCALHOST }
    }
    fn nets() -> Nets { Nets { own: vec![here()], gates: vec![] } }
    fn me() -> Hello { Hello { id: "pc-1".into(), name: "My PC".into(), platform: "windows".into(), form: "desktop".into(), app: "1".into(), ..Hello::default() } }

    /// A phone, as the app on it answers.
    struct Fake { at: SocketAddr, key: Mutex<Option<Vec<u8>>>, accepts: AtomicBool, codes: Mutex<Vec<String>>, heard: Mutex<Sender<Said>>, say: Mutex<Option<Sender<Said>>>, line: Mutex<Option<TcpStream>>, answers: AtomicU16 }
    fn fake(key: Option<Vec<u8>>) -> (Arc<Fake>, Receiver<Said>) {
        let l = TcpListener::bind((here(), 0)).unwrap();
        let (tx, rx) = channel();
        let f = Arc::new(Fake { at: l.local_addr().unwrap(), key: Mutex::new(key), accepts: AtomicBool::new(true), codes: Mutex::default(), heard: Mutex::new(tx), say: Mutex::default(), line: Mutex::default(), answers: AtomicU16::new(0) });
        let me = f.clone();
        std::thread::spawn(move || for c in l.incoming().flatten() { let me = me.clone(); std::thread::spawn(move || { me.serve(c); }); });
        (f, rx)
    }
    impl Fake {
        fn serve(&self, c: TcpStream) -> Option<()> {
            let line = c.try_clone().unwrap();
            let mut ws = tungstenite::accept(c).ok()?;
            let Some(Said::Hello(h)) = Said::read(&ws.read().ok()?.into_data()) else { return None };
            let nonce: [u8; 16] = crypto::random();
            let known = self.key.lock().unwrap().clone();
            let hello = Hello { v: 1, id: "phone-1".into(), name: "Pixel".into(), platform: "android".into(), form: "phone".into(), app: "1".into(), nonce: B64.encode(nonce), known: Some(known.is_some()) };
            ws.send(Message::text(Said::Hello(hello).text())).ok()?;
            let theirs = B64.decode(h.nonce).unwrap();
            let sealed = |key: &[u8]| { let (up, down) = crypto::session_keys(key, &theirs, &nonce); (Opener::new(&up), Sealer::new(&down)) };
            let ready = Said::Ready { name: Some("Pixel".into()) }.text();
            let (mut open, mut seal) = match ws.read().ok()? {
                Message::Binary(b) => {
                    let (mut open, mut seal) = sealed(&known.unwrap());
                    let Some(Said::Ready { .. }) = open.open(&b).and_then(|p| Said::read(&p)) else {
                        ws.send(Message::text(Said::Error { code: "unpaired".into(), message: None }.text())).ok()?;
                        return None;
                    };
                    ws.send(Message::binary(seal.seal(ready.as_bytes()).unwrap())).ok()?;
                    (open, seal)
                }
                m => {
                    let Some(Said::Pair { r#pub }) = Said::read(&m.into_data()) else { return None };
                    let (theirs_pub, mine) = (B64.decode(r#pub).unwrap(), Mine::new().unwrap());
                    let public = mine.public.clone();
                    ws.send(Message::text(Said::Pair { r#pub: B64.encode(&public) }.text())).ok()?;
                    let shared = mine.agree(&theirs_pub).unwrap();
                    let script = crypto::transcript(&h.id, "phone-1", &theirs, &nonce, &theirs_pub, &public);
                    self.codes.lock().unwrap().push(crypto::code(&shared, &script));
                    if !self.accepts.load(Relaxed) {
                        ws.send(Message::text(Said::Error { code: "declined".into(), message: None }.text())).ok()?;
                        return None;
                    }
                    let key = crypto::pairing_key(&shared, &script).to_vec();
                    *self.key.lock().unwrap() = Some(key.clone());
                    let (mut open, mut seal) = sealed(&key);
                    ws.send(Message::binary(seal.seal(ready.as_bytes()).unwrap())).ok()?;
                    let Message::Binary(b) = ws.read().ok()? else { return None };
                    assert!(matches!(open.open(&b).and_then(|p| Said::read(&p)), Some(Said::Ready { .. })));
                    (open, seal)
                }
            };
            let (tx, rx) = channel();
            *self.say.lock().unwrap() = Some(tx);
            *self.line.lock().unwrap() = Some(line.try_clone().unwrap());
            ws.get_ref().set_read_timeout(Some(Duration::from_millis(20))).unwrap();
            // A phone hangs up on a computer that leaves this without an answer.
            ws.send(Message::Ping(Default::default())).ok()?;
            loop {
                for s in rx.try_iter() { ws.send(Message::binary(seal.seal(s.text().as_bytes()).unwrap())).ok()? }
                match ws.read() {
                    Ok(Message::Binary(b)) => { let _ = self.heard.lock().unwrap().send(Said::read(&open.open(&b).unwrap()).unwrap()); }
                    Ok(Message::Pong(_)) => { self.answers.fetch_add(1, Relaxed); }
                    Ok(_) => {}
                    Err(tungstenite::Error::Io(e)) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => {}
                    Err(_) => return None,
                }
            }
        }
        fn say(&self, s: Said) { self.say.lock().unwrap().as_ref().unwrap().send(s).unwrap() }
        fn hang_up(&self) { self.line.lock().unwrap().as_ref().unwrap().shutdown(std::net::Shutdown::Both).unwrap() }
        /// Answers whoever asks the network for phones.
        fn announce(&self, port: u16) -> bool {
            let s = socket2::Socket::new(socket2::Domain::IPV4, socket2::Type::DGRAM, None).unwrap();
            s.set_reuse_address(true).unwrap();
            s.bind(&SocketAddr::from((Ipv4Addr::UNSPECIFIED, port)).into()).unwrap();
            if s.join_multicast_v4(&Ipv4Addr::new(224, 0, 0, 251), &here()).is_err() { return false }
            let (s, at): (UdpSocket, _) = (s.into(), self.at);
            std::thread::spawn(move || { let mut b = [0; 2000]; while let Ok((_, from)) = s.recv_from(&mut b) { let _ = s.send_to(&find::tests::told("phone-1", "Pixel", &[here()], at.port()), from); } });
            true
        }
    }
    fn until(what: &str, f: impl Fn() -> bool) {
        let began = Instant::now();
        while !f() { assert!(began.elapsed() < Duration::from_secs(10), "waited too long: {what}"); std::thread::sleep(Duration::from_millis(10)) }
    }
    fn port() -> u16 { static N: AtomicU16 = AtomicU16::new(0); 41000 + (std::process::id() % 2000) as u16 * 10 + N.fetch_add(1, Relaxed) }
    fn pc(phones: Vec<Phone>, mdns: u16) -> (Connect, Receiver<Event>) {
        let (tx, rx) = channel();
        let tx = Mutex::new(tx);
        (Connect::at(me(), phones, true, nets, mdns, 1, move |e| { let _ = tx.lock().unwrap().send(e); }), rx)
    }
    fn there(c: &Connect) -> bool { c.devices().iter().any(|d| d.connected) }
    fn kept(rx: &Receiver<Event>) -> Option<Vec<Phone>> { rx.try_iter().filter_map(|e| match e { Event::Keep(p) => Some(p), _ => None }).last() }

    #[test]
    fn a_phone_is_found_paired_with_and_found_again() {
        let (f, heard) = fake(None);
        let mdns = port();
        if !f.announce(mdns) { return eprintln!("no multicast here") }
        let (c, rx) = pc(vec![], mdns);
        std::thread::sleep(Duration::from_millis(100));
        assert!(c.devices().is_empty() && !c.now().running, "it looks although nobody asked");
        c.wait_for_more();
        until("the phone to be listed", || !c.devices().is_empty());
        assert_eq!(c.devices(), [Device { id: "phone-1".into(), name: "Pixel".into(), form: "phone".into(), paired: false, connected: false }]);
        // No.
        f.accepts.store(false, Relaxed);
        c.pair("phone-1");
        until("the no", || matches!(c.pairing(), Some((_, _, Pairing::Declined))));
        assert!(kept(&rx).is_none());
        // Yes, and both show the same code.
        f.accepts.store(true, Relaxed);
        c.pair("phone-1");
        until("the yes", || matches!(c.pairing(), Some((_, _, Pairing::Done))) && there(&c));
        let events: Vec<Event> = rx.try_iter().collect();
        let phones = events.iter().filter_map(|e| match e { Event::Keep(p) => Some(p.clone()), _ => None }).last().unwrap();
        assert_eq!((phones[0].name.as_str(), phones[0].at), ("Pixel", Some(f.at)));
        assert_eq!(heard.recv_timeout(Duration::from_secs(5)).unwrap(), Said::AddonsRequest);
        until("an answer to the ping", || f.answers.load(Relaxed) > 0);
        // Said both ways, however long.
        let tracks: Vec<Track> = (0..170).map(|i| Track { id: format!("{i:011}"), title: "Título".repeat(9), ..Track::default() }).collect();
        assert!(c.say("phone-1", Said::Queue { tracks: tracks.clone(), index: 3 }));
        assert_eq!(heard.recv_timeout(Duration::from_secs(5)).unwrap(), Said::Queue { tracks, index: 3 });
        f.say(Said::Ping { at: 7 });
        assert_eq!(heard.recv_timeout(Duration::from_secs(5)).unwrap(), Said::Pong { at: 7 });
        f.say(Said::Control(Control::new("pause")));
        let said = |want: &Said| rx.iter().find_map(|e| match e { Event::Said(id, s) => Some((id, s)), _ => None }).unwrap() == ("phone-1".to_string(), want.clone());
        assert!(said(&Said::Control(Control::new("pause"))));
        // It goes, and comes back by itself.
        f.hang_up();
        until("it to be gone", || !there(&c));
        until("it to be back", || there(&c));
        // As it does for the app begun anew, with what was kept.
        c.set_on(false);
        until("quiet", || !there(&c));
        let (again, _rx) = pc(phones, port());
        until("a new start", || there(&again));
        // Forgotten, it is one like any other.
        again.forget("phone-1");
        assert!(again.devices().is_empty());
    }
    #[test]
    fn a_quiet_phone_is_still_there() {
        let key = vec![7; 32];
        let (f, heard) = fake(Some(key.clone()));
        let (c, _rx) = pc(vec![Phone { id: "phone-1".into(), name: "Pixel".into(), form: "phone".into(), key: B64.encode(&key), at: Some(f.at) }], port());
        until("the phone", || there(&c));
        assert_eq!(heard.recv_timeout(Duration::from_secs(5)).unwrap(), Said::AddonsRequest);
        // Longer than an answer may take, and shorter than what lies between two signs of life.
        std::thread::sleep(Duration::from_secs(7));
        assert!(there(&c));
        assert!(heard.try_recv().is_err(), "it called again");
    }
    #[test]
    fn a_phone_that_forgot_is_paired_with_again() {
        let (f, _heard) = fake(None);
        let key = |k: &[u8]| Phone { id: "phone-1".into(), name: "Pixel".into(), form: "phone".into(), key: B64.encode(k), at: Some(f.at) };
        let (c, _rx) = pc(vec![key(&[1; 32])], port());
        until("the refusal", || c.devices().iter().any(|d| !d.paired));
        assert!(!there(&c));
        c.pair("phone-1");
        until("a new key", || there(&c) && c.devices()[0].paired && c.devices().len() == 1);
        // One with another key is refused as well.
        let (c, _rx) = pc(vec![key(&[2; 32])], port());
        until("the refusal", || c.devices().iter().any(|d| !d.paired));
        assert!(!there(&c));
    }
    #[test]
    fn pairing_can_be_given_up() {
        let l = TcpListener::bind((here(), 0)).unwrap();
        let at = l.local_addr().unwrap();
        let (c, _rx) = pc(vec![], port());
        // A phone that never says anything.
        std::thread::spawn(move || { let all: Vec<_> = l.incoming().flatten().collect(); drop(all) });
        c.now().live.insert("phone-1".into(), Live { at, seen: Instant::now(), name: "Pixel".into(), form: "phone".into(), line: None, refuses: false });
        c.pair("phone-1");
        assert!(matches!(c.pairing(), Some((_, _, Pairing::Calling))));
        c.stop_pairing();
        assert!(c.pairing().is_none());
        c.pair("phone-1");
        until("it to give up by itself", || matches!(c.pairing(), Some((_, _, Pairing::Failed(_)))));
    }
    #[test]
    fn a_state_goes_as_it_is() {
        let s = State { active: true, playing: true, buffering: false, ended: false, track: None, position_ms: 5, duration_ms: 9, volume: 0.5, repeat: "off".into(), shuffle: false, rate: 1.0 };
        assert_eq!(Said::read(Said::State(s.clone()).text().as_bytes()), Some(Said::State(s)));
    }
}
