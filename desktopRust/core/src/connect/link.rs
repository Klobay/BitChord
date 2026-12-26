//! One conversation with a phone. This side calls and the phone listens, since a computer mostly lets nobody in.
use super::crypto::{self, Mine, Opener, Sealer};
use super::said::{Hello, Said, VERSION};
use base64::{engine::general_purpose::STANDARD as B64, Engine};
use std::io::{ErrorKind, Read, Write};
use std::net::{Shutdown, SocketAddr, TcpStream};
use std::sync::mpsc::{Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tungstenite::protocol::Role;
use tungstenite::{Error, Message, WebSocket};

/// How long the phone's listener has to say yes, and a little for it to arrive.
const DECIDING: Duration = Duration::from_secs(95);
const ANSWER: Duration = Duration::from_secs(5);
/// The phone is heard from every ten seconds. One that isn't has gone.
const SILENCE: Duration = Duration::from_secs(30);

#[derive(Clone, PartialEq, Debug)]
pub enum Why { Unreachable(String), Version(String), Unpaired, Declined, Busy, Odd(String) }

/// Two sides of the conversation write at once, each a whole message at a time.
struct Wire { tcp: TcpStream, one: Arc<Mutex<()>> }
impl Read for Wire { fn read(&mut self, b: &mut [u8]) -> std::io::Result<usize> { self.tcp.read(b) } }
impl Write for Wire {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        let _one = self.one.lock().unwrap_or_else(|e| e.into_inner());
        self.tcp.write_all(b).map(|_| b.len())
    }
    fn flush(&mut self) -> std::io::Result<()> { self.tcp.flush() }
}
type Ws = WebSocket<Wire>;

/// The phone answered.
pub struct Greeting { ws: Ws, tcp: TcpStream, pub hello: Hello, mine: [u8; crypto::NONCE], theirs: Vec<u8> }
/// The conversation, once both know who the other is.
pub struct Open { pub hello: Hello, ws: Ws, tcp: TcpStream, one: Arc<Mutex<()>>, seal: Sealer, open: Opener }

fn text(ws: &mut Ws, what: &Said) -> Result<(), Why> { ws.send(Message::text(what.text())).map_err(|e| Why::Unreachable(e.to_string())) }
/// The next thing said, however many signs of life come before it.
fn next(ws: &mut Ws, within: Duration) -> Result<Message, Why> {
    let until = std::time::Instant::now() + within;
    loop {
        let left = until.saturating_duration_since(std::time::Instant::now());
        if left.is_zero() { return Err(Why::Unreachable("No answer".into())) }
        let _ = ws.get_ref().tcp.set_read_timeout(Some(left));
        match ws.read() {
            Ok(m @ (Message::Text(_) | Message::Binary(_))) => return Ok(m),
            Ok(Message::Close(c)) => return Err(Why::Unreachable(c.map_or_else(|| "Closed".into(), |c| c.reason.to_string()))),
            Ok(_) => {}
            Err(Error::Io(e)) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut | ErrorKind::Interrupted) => {}
            Err(e) => return Err(Why::Unreachable(e.to_string())),
        }
    }
}
fn said(m: &Message) -> Option<Said> { match m { Message::Text(t) => Said::read(t.as_bytes()), _ => None } }
/// What it means when something else came than what was waited for.
fn instead(m: &Message) -> Why {
    match said(m) {
        Some(Said::Error { code, message }) => match code.as_str() {
            "version" => Why::Version(message.unwrap_or_default()),
            "unpaired" => Why::Unpaired,
            "declined" => Why::Declined,
            "busy" => Why::Busy,
            _ => Why::Odd(message.unwrap_or(code)),
        },
        _ => Why::Odd("An answer that makes no sense".into()),
    }
}

/// Calls, says who this is, and hears who answers.
pub fn greet(at: SocketAddr, own: &Hello, within: Duration) -> Result<Greeting, Why> {
    let gone = |e: std::io::Error| Why::Unreachable(e.to_string());
    let tcp = TcpStream::connect_timeout(&at, within).map_err(gone)?;
    let _ = tcp.set_nodelay(true);
    let wire = Wire { tcp: tcp.try_clone().map_err(gone)?, one: Arc::default() };
    // On Windows a time limit belongs to the one handle it is set on, not to the copies: it goes on what is read and written.
    wire.tcp.set_read_timeout(Some(within)).map_err(gone)?;
    wire.tcp.set_write_timeout(Some(ANSWER)).map_err(gone)?;
    let (mut ws, _) = tungstenite::client(format!("ws://{at}/connect"), wire).map_err(|e| Why::Unreachable(e.to_string()))?;
    let mine = crypto::random();
    text(&mut ws, &Said::Hello(Hello { v: VERSION, nonce: B64.encode(mine), known: None, ..own.clone() }))?;
    let m = next(&mut ws, within)?;
    let Some(Said::Hello(hello)) = said(&m) else { return Err(instead(&m)) };
    if hello.v != VERSION { return Err(Why::Version(String::new())) }
    let theirs = B64.decode(&hello.nonce).ok().filter(|n| n.len() == crypto::NONCE).ok_or(Why::Odd("Bad greeting".into()))?;
    Ok(Greeting { ws, tcp, hello, mine, theirs })
}
impl Greeting {
    /// Something that ends the conversation from elsewhere.
    pub fn line(&self) -> Option<TcpStream> { self.tcp.try_clone().ok() }
    fn sealed(self, key: &[u8]) -> Open {
        let (up, down) = crypto::session_keys(key, &self.mine, &self.theirs);
        let one = self.ws.get_ref().one.clone();
        Open { hello: self.hello, ws: self.ws, tcp: self.tcp, one, seal: Sealer::new(&up), open: Opener::new(&down) }
    }
    /// A phone known from before: both prove that they have the key.
    pub fn resume(self, key: &[u8], name: &str) -> Result<Open, Why> {
        if self.hello.known != Some(true) { return Err(Why::Unpaired) }
        let mut o = self.sealed(key);
        o.ready(name)?;
        let m = next(&mut o.ws, ANSWER)?;
        o.is_ready(&m).map_err(|e| if matches!(e, Why::Odd(_)) { Why::Unpaired } else { e })?;
        Ok(o)
    }
    /// A new phone: both show a code, and its listener says whether they are the same. The key is kept before anything else.
    pub fn pair(mut self, own: &Hello, code: impl FnOnce(String), keep: impl FnOnce(&Hello, &[u8])) -> Result<Open, Why> {
        let mine = Mine::new().map_err(Why::Odd)?;
        let public = mine.public.clone();
        text(&mut self.ws, &Said::Pair { r#pub: B64.encode(&public) })?;
        let m = next(&mut self.ws, ANSWER)?;
        let Some(Said::Pair { r#pub }) = said(&m) else { return Err(instead(&m)) };
        let theirs = B64.decode(r#pub).map_err(|_| Why::Odd("Not a key".into()))?;
        let shared = mine.agree(&theirs).map_err(Why::Odd)?;
        let script = crypto::transcript(&own.id, &self.hello.id, &self.mine, &self.theirs, &public, &theirs);
        code(crypto::code(&shared, &script));
        let m = next(&mut self.ws, DECIDING)?;
        let key = crypto::pairing_key(&shared, &script);
        let mut o = self.sealed(&key);
        o.is_ready(&m)?;
        keep(&o.hello, &key);
        o.ready(&own.name)?;
        Ok(o)
    }
}
impl Open {
    pub fn line(&self) -> Option<TcpStream> { self.tcp.try_clone().ok() }
    fn ready(&mut self, name: &str) -> Result<(), Why> {
        let b = self.seal.seal(Said::Ready { name: Some(name.into()) }.text().as_bytes()).map_err(Why::Odd)?;
        self.ws.send(Message::binary(b)).map_err(|e| Why::Unreachable(e.to_string()))
    }
    fn is_ready(&mut self, m: &Message) -> Result<(), Why> {
        let Message::Binary(b) = m else { return Err(instead(m)) };
        match self.open.open(b).and_then(|p| Said::read(&p)) { Some(Said::Ready { .. }) => Ok(()), _ => Err(Why::Odd("Another key".into())) }
    }
    /// Talks until either has gone: what is put in the channel is sent, and what comes is handed over.
    pub fn run(self, out: Receiver<Said>, mut hear: impl FnMut(Said)) {
        let Open { mut ws, tcp, one, mut seal, mut open, .. } = self;
        let Ok(line) = tcp.try_clone() else { return };
        let _ = std::thread::Builder::new().name("to a phone".into()).stack_size(256 << 10).spawn(move || {
            let Ok(t) = line.try_clone() else { return };
            let _ = t.set_write_timeout(Some(ANSWER));
            let mut up = WebSocket::from_raw_socket(Wire { tcp: t, one }, Role::Client, None);
            for s in out {
                let Ok(b) = seal.seal(s.text().as_bytes()) else { continue };
                if up.send(Message::binary(b)).is_err() { break }
            }
            let _ = up.close(None);
            let _ = up.flush();
            let _ = line.shutdown(Shutdown::Both);
        });
        let _ = ws.get_ref().tcp.set_read_timeout(Some(SILENCE));
        while let Ok(m) = ws.read() {
            match m {
                Message::Binary(b) => if let Some(s) = open.open(&b).and_then(|p| Said::read(&p)) { hear(s) },
                Message::Close(_) => break,
                _ => {}
            }
        }
        let _ = tcp.shutdown(Shutdown::Both);
    }
}
/// What is said to a phone, and a way to hang up.
pub struct Line { pub say: Sender<Said>, pub tcp: Option<TcpStream> }
impl Line {
    pub fn hang_up(&self) { if let Some(t) = &self.tcp { let _ = t.shutdown(Shutdown::Both); } }
    pub fn local(&self) -> Option<SocketAddr> { self.tcp.as_ref()?.local_addr().ok() }
}
