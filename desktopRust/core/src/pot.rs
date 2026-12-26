//! The slip YouTube's web player shows with an address. Google's own script writes it, inside a real browser
//! page; this fetches the script, hands it to a page and keeps the page for a little while.
use crate::Held as _;
use crate::js::quoted;
use crate::{http, log, Res};
use base64::Engine;
use serde_json::{json, Value};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

/// A browser page nobody sees.
pub trait Page: Send {
    /// Runs a script of one line.
    fn run(&mut self, script: &str) -> Res<()>;
    /// What the page says next.
    fn hear(&mut self, within: Duration) -> Res<String>;
}
type Open = fn() -> Res<Box<dyn Page>>;
static OPEN: OnceLock<Open> = OnceLock::new();
pub fn pages(open: Open) { let _ = OPEN.set(open); }

const KEY: &str = "O43z0dpjhgX20SCx4KAo";
/// A page takes memory, so it goes when nobody has asked for a while.
const IDLE: Duration = Duration::from_secs(60);
struct Writer { page: Box<dyn Page>, asks: u32, until: Instant, last: Instant }
struct Desk { writer: Option<Writer>, failed: Option<Instant> }
static DESK: Mutex<Desk> = Mutex::new(Desk { writer: None, failed: None });

fn service(path: &str, body: Value) -> Res<Value> {
    http::post(format!("https://www.youtube.com/api/jnn/v1/{path}")).agent(http::CHROME).timeout(12)
        .header("Accept", "application/json").header("x-goog-api-key", "AIzaSyDyT5W0Jh49F30Pqqtyfdf7pDLFKLJoAnw").header("x-user-agent", "grpc-web-javascript/0.1")
        .bytes("application/json+protobuf", body.to_string().into_bytes()).read_json()
}
fn unbase(s: &str) -> Res<Vec<u8>> {
    let s: String = s.trim_end_matches(['=', '.']).chars().map(|c| match c { '-' => '+', '_' => '/', c => c }).collect();
    base64::engine::general_purpose::STANDARD_NO_PAD.decode(s).map_err(|e| e.to_string())
}
/// The script, its name for itself, and what to feed it.
fn challenge(v: &Value) -> Res<(String, String, String)> {
    let c = match v.get(1).and_then(Value::as_str) {
        Some(s) => serde_json::from_slice(&unbase(s)?.iter().map(|b| b.wrapping_add(97)).collect::<Vec<_>>()).map_err(|e| e.to_string())?,
        None => v.get(0).cloned().ok_or("no challenge")?,
    };
    let text = |i: usize| c.get(i).and_then(Value::as_str).map(String::from).ok_or("an incomplete challenge");
    let code = c.get(1).and_then(Value::as_array).and_then(|a| a.iter().find_map(Value::as_str)).ok_or("a challenge without its script")?;
    Ok((code.into(), text(5)?, text(4)?))
}
fn bytes(b: &[u8]) -> String { format!("new Uint8Array({b:?})").replace(' ', "").replace("newU", "new U") }
const BEGIN: &str = "new Function(c[0])();var vm=window[c[1]];if(!vm||!vm.a)throw Error('no program');\
    var snap=await new Promise(function(ok,no){setTimeout(function(){no(Error('no snapshot'))},10000);vm.a(c[2],function(f){ok(f)},true,undefined,function(){},[[],[]])});\
    window.__w=[];return await new Promise(function(ok){snap(ok,[undefined,undefined,window.__w,undefined])})";
impl Writer {
    fn ask(&mut self, code: &str, within: Duration) -> Res<String> {
        self.asks += 1;
        let n = self.asks;
        self.page.run(&format!("(async function(){{{code}}})().then(function(v){{ipc.postMessage('{n} ok '+v)}},function(e){{ipc.postMessage('{n} no '+(e&&e.message||e))}})"))?;
        let end = Instant::now() + within;
        loop {
            let said = self.page.hear(end.saturating_duration_since(Instant::now()))?;
            // Answers to what was given up on are passed over.
            let Some(rest) = said.strip_prefix(&format!("{n} ")) else { continue };
            return match rest.split_once(' ') { Some(("ok", v)) => Ok(v.into()), Some((_, e)) => Err(e.into()), None => Err(rest.into()) };
        }
    }
    fn new() -> Res<Writer> {
        let page = OPEN.get().ok_or("there is no browser to ask")?()?;
        let now = Instant::now();
        let mut w = Writer { page, asks: 0, until: now, last: now };
        let (code, name, program) = challenge(&service("Create", json!([KEY]))?)?;
        let answer = w.ask(&format!("var c=[{},{},{}];{BEGIN}", quoted(&code), quoted(&name), quoted(&program)), Duration::from_secs(20))?;
        let pass = service("GenerateIT", json!([KEY, answer]))?;
        let token = pass.get(0).and_then(Value::as_str).ok_or("no pass")?;
        let lasts = pass.get(1).and_then(Value::as_u64).unwrap_or(3600);
        w.until = now + Duration::from_secs(lasts.saturating_sub(600));
        w.ask(&format!("var g=window.__w[0];if(!g)throw Error('no writer');window.__m=await g({});if(!window.__m)throw Error('no pen');return ''", bytes(&unbase(token)?)), Duration::from_secs(15))?;
        Ok(w)
    }
    fn write(&mut self, about: &str) -> Res<String> {
        let t = self.ask(&format!("var r=await window.__m({});if(!(r instanceof Uint8Array))throw Error('no slip');return btoa(String.fromCharCode.apply(null,r))", bytes(about.as_bytes())), Duration::from_secs(8))?;
        Ok(t.replace('+', "-").replace('/', "_"))
    }
}
/// A slip for one song.
pub fn slip(id: &str) -> Res<String> {
    let mut d = DESK.held();
    if d.failed.is_some_and(|f| f.elapsed() < Duration::from_secs(300)) { return Err("the page failed a moment ago".into()) }
    if d.writer.as_ref().is_some_and(|w| Instant::now() > w.until) { d.writer = None }
    if let Some(w) = &mut d.writer {
        if let Ok(t) = w.write(id) { w.last = Instant::now(); return Ok(t) }
        d.writer = None;
    }
    let start = Instant::now();
    let made = Writer::new().and_then(|mut w| { let t = w.write(id)?; w.last = Instant::now(); Ok((w, t)) });
    match made {
        Ok((w, t)) => {
            log!("the page was ready after {} ms", start.elapsed().as_millis());
            *d = Desk { writer: Some(w), failed: None };
            std::thread::spawn(|| loop {
                std::thread::sleep(IDLE / 4);
                let mut d = DESK.held();
                match &d.writer { Some(w) if w.last.elapsed() < IDLE => {} _ => { d.writer = None; return } }
            });
            Ok(t)
        }
        Err(e) => { log!("no slip from the page: {e}"); d.failed = Some(Instant::now()); Err(e) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_challenge_is_unscrambled() {
        let plain = json!(["id", [null, "code()"], null, "hash", "program", "name", null, "x"]).to_string();
        let hidden = base64::engine::general_purpose::STANDARD.encode(plain.bytes().map(|b| b.wrapping_sub(97)).collect::<Vec<_>>());
        let want = ("code()".to_string(), "name".to_string(), "program".to_string());
        assert_eq!(challenge(&json!([null, hidden])).unwrap(), want);
        assert_eq!(challenge(&json!([serde_json::from_str::<Value>(&plain).unwrap()])).unwrap(), want);
        assert!(challenge(&json!([null])).is_err());
        assert_eq!(bytes(b"ab"), "new Uint8Array([97,98])");
    }
}
