//! What YouTube's own web player does to an address before it can be read from. Its script is run as it is;
//! notes kept by others say where in it to look.
use crate::Held as _;
use crate::js::{quoted, Js};
use crate::text::{decode, encode, query, re};
use crate::yt::client::YOUTUBE;
use crate::yt::json::*;
use crate::{http, log, Res};
use serde_json::Value;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime};

const NOTES: &str = "https://raw.githubusercontent.com/ZemerTeam/zemer-cipher/master/library/src/main/assets/player_configs.json";
const HOURS: Duration = Duration::from_secs(6 * 3600);
static DIR: OnceLock<PathBuf> = OnceLock::new();
/// Where the script and the notes are kept.
pub fn keep_in(dir: PathBuf) { let _ = DIR.set(dir); }
fn file(name: &str) -> Option<PathBuf> { DIR.get().map(|d| d.join(name)) }

/// Which version of the player is out, and how to use it.
#[derive(Clone, PartialEq, Debug)]
pub struct Player { hash: String, sig: String, class: String, pub sts: i64 }
#[derive(Default)]
struct Known { player: Option<(Player, Instant)>, asked: Option<Instant>, stale: bool }
static KNOWN: Mutex<Known> = Mutex::new(Known { player: None, asked: None, stale: false });

fn noted(notes: &str, hash: &str) -> Option<Player> {
    let v: Value = serde_json::from_str(notes).ok()?;
    let all = v.get("players")?.as_object()?;
    let n = all.get(hash).or_else(|| all.values().find(|n| n.a("aliases").iter().any(|a| a.as_str() == Some(hash))))?;
    let (sig, class) = (n.s("sig")?, n.s("nClass")?);
    // They end up in a script, so nothing but what is expected.
    if !re!(r"^[\w$]{1,12}\(\d{1,9},\d{1,9},INPUT\)$").is_match(&sig) || !re!(r"^[\w$]{1,12}$").is_match(&class) { return None }
    Some(Player { hash: hash.into(), sig, class, sts: n.get("sts").and_then(Value::as_i64)? })
}
fn notes(hash: &str, fresh: bool) -> Res<Player> {
    let at = file("players.json");
    let young = at.as_ref().and_then(|a| a.metadata().ok()).and_then(|m| m.modified().ok()).and_then(|t| SystemTime::now().duration_since(t).ok()).is_some_and(|d| d < HOURS);
    let had = at.as_ref().and_then(|a| std::fs::read_to_string(a).ok());
    if !fresh || young { if let Some(p) = had.as_deref().and_then(|n| noted(n, hash)) { return Ok(p) } }
    match http::get(NOTES).timeout(15).send().and_then(|r| r.ok()) {
        Ok(r) => {
            let t = r.text();
            if serde_json::from_str::<Value>(&t).is_ok() { if let Some(a) = &at { let _ = std::fs::create_dir_all(a.parent().unwrap()); let _ = std::fs::write(a, &t); } }
            noted(&t, hash)
        }
        Err(e) => { log!("no notes on the web player: {e}"); had.as_deref().and_then(|n| noted(n, hash)) }
    }.ok_or_else(|| format!("nothing is known about web player {hash}"))
}
/// The player that is out now.
pub fn player() -> Res<Player> {
    let mut k = KNOWN.held();
    // After a refusal it is looked up again, though not over and over.
    let again = k.stale && k.asked.is_none_or(|a| a.elapsed() > Duration::from_secs(300));
    if let Some((p, at)) = &k.player { if at.elapsed() < HOURS && !again { return Ok(p.clone()) } }
    if k.player.is_none() && k.asked.is_some_and(|a| a.elapsed() < Duration::from_secs(60)) { return Err("the web player could not be read a moment ago".into()) }
    k.asked = Some(Instant::now());
    let page = http::get(format!("{YOUTUBE}/iframe_api")).agent(http::CHROME).timeout(12).text()?;
    let hash = re!(r"player\\?/([A-Za-z0-9_-]{6,16})\\?/").captures(&page).map(|c| c[1].to_string()).ok_or("the web player could not be found")?;
    let p = notes(&hash, again)?;
    k.stale = false;
    k.player = Some((p.clone(), Instant::now()));
    Ok(p)
}
/// Addresses made with it were turned down.
pub fn stale() { KNOWN.held().stale = true }

fn script(p: &Player) -> Res<String> {
    let at = file(&format!("{}.js", p.hash));
    if let Some(t) = at.as_ref().and_then(|a| std::fs::read_to_string(a).ok()).filter(|t| t.len() > 500_000) { return Ok(t) }
    let t = http::get(format!("{YOUTUBE}/s/player/{}/player_ias.vflset/en_GB/base.js", p.hash)).agent(http::CHROME).timeout(30).send()?.ok()?.text();
    if t.len() < 500_000 { return Err("the web player came incomplete".into()) }
    if let Some(a) = at {
        let dir = a.parent().unwrap();
        let _ = std::fs::create_dir_all(dir);
        for old in std::fs::read_dir(dir).into_iter().flatten().flatten().map(|f| f.path()).filter(|f| f.extension().is_some_and(|e| e == "js")) { let _ = std::fs::remove_file(old); }
        let _ = std::fs::write(a, &t);
    }
    Ok(t)
}
/// The player's script, ready to be asked. It takes some forty megabytes, so it isn't kept.
fn ready(p: &Player, code: &str) -> Res<Js> {
    let j = Js::new()?;
    j.eval::<()>(include_str!("browser.js"), Duration::from_secs(5))?;
    let end = code.rfind("})(_yt_player)").ok_or("the web player is not what it was")?;
    let ours = format!(
        ";g.__s=function(INPUT){{return {}}};g.__n=function(v){{var u=new g.{}('https://a.googlevideo.com/videoplayback?n='+encodeURIComponent(v),true),r=u.get('n');\
         if(r===v){{var p=Object.getPrototypeOf(u);Object.getOwnPropertyNames(p).some(function(k){{if(['constructor','get','set','clone'].indexOf(k)>=0||typeof p[k]!=='function')return false;\
         try{{u[k]()}}catch(e){{}}r=u.get('n');return true}})}}return r}};", p.sig, p.class);
    j.loose::<()>(&[&code[..end], &ours, &code[end..]].concat(), Duration::from_secs(20))?;
    Ok(j)
}
/// Where the sound can be read, from what the web player is told: an address, or one with a riddle in it.
pub fn address(p: &Player, url: Option<&str>, riddle: Option<&str>) -> Res<String> {
    let told = riddle.map(|r| query(&format!("?{r}"))).unwrap_or_default();
    let get = |k: &str| told.iter().find(|q| q.0 == k).map(|q| q.1.clone());
    let (mut out, s) = match (url, get("url")) {
        (Some(u), _) => (u.to_string(), None),
        (None, Some(u)) => (u, Some((get("sp").unwrap_or_else(|| "signature".into()), get("s").ok_or("no signature")?))),
        _ => return Err("no address".into()),
    };
    if !re!(r"^https://([a-z0-9-]+\.)+(googlevideo|youtube)\.com/videoplayback\?").is_match(&out) { return Err("a strange address".into()) }
    let n = re!(r"[?&](?:n|%6[eE])=([^&#]+)").captures(&out).map(|c| (c.get(1).unwrap().range(), decode(&c[1])));
    if s.is_none() && n.is_none() { return Ok(out) }
    let j = ready(p, &script(p)?)?;
    let ask = |f: &str, v: &str| j.eval::<String>(&format!("String(_yt_player.{f}({}))", quoted(v)), Duration::from_secs(5));
    if let Some((at, v)) = n {
        let r = ask("__n", &v)?;
        if r.is_empty() || r == v || r.starts_with("enhanced_except_") || r == "undefined" { return Err("the web player's answer makes no sense".into()) }
        out.replace_range(at, &encode(&r));
    }
    if let Some((name, v)) = s {
        let r = ask("__s", &v)?;
        if r.len() < 20 || r == v || r == "undefined" { return Err("the web player's signature makes no sense".into()) }
        out = format!("{out}&{}={}", encode(&name), encode(&r));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn notes_are_checked() {
        let n = |sig: &str| format!(r#"{{"schemaVersion":1,"players":{{"aaaaaaaa":{{"sig":"{sig}","nClass":"$u","sts":20802,"aliases":["bbbbbbbb"]}}}}}}"#);
        let p = noted(&n("Zk(1,1941,INPUT)"), "bbbbbbbb").unwrap();
        assert_eq!((p.sig.as_str(), p.class.as_str(), p.sts, p.hash.as_str()), ("Zk(1,1941,INPUT)", "$u", 20802, "bbbbbbbb"));
        assert_eq!(noted(&n("Zk(1,1941,INPUT)"), "cccccccc"), None);
        assert_eq!(noted(&n("Zk(1,1,INPUT);steal()"), "aaaaaaaa"), None);
    }
    #[test]
    fn a_player_solves_its_riddles() {
        let p = Player { hash: "x".into(), sig: "Zk(1,2,INPUT)".into(), class: "U".into(), sts: 1 };
        let code = "var _yt_player={};(function(g){var window=this;document.title='x';
            var Zk=function(a,b,c){return c.split('').reverse().join('')};
            g.U=function(u){this.v=decodeURIComponent(u.split('n=')[1])};g.U.prototype.get=function(){return this.v};g.U.prototype.wf=function(){this.v='<'+this.v+'>'};
            })(_yt_player);";
        let j = ready(&p, code).unwrap();
        assert_eq!(j.eval::<String>("_yt_player.__s('abc')", HOURS).unwrap(), "cba");
        assert_eq!(j.eval::<String>("_yt_player.__n('a&b')", HOURS).unwrap(), "<a&b>");
        // Nothing is known of the script itself, but the words of a riddle are read.
        assert_eq!(address(&p, None, Some("s=1&sp=sig&url=https%3A%2F%2Fevil.example%2Fvideoplayback%3Fa")), Err("a strange address".into()));
        assert!(address(&p, Some("https://evil.example/videoplayback?n=1"), None).is_err());
        assert_eq!(address(&p, Some("https://r1.googlevideo.com/videoplayback?a=1"), None).unwrap(), "https://r1.googlevideo.com/videoplayback?a=1");
    }
}
