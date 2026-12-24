//! Modules: small scripts, listed at an address of the listener's choosing, that know where songs are.
use super::{address, extension, hz, minutes, tier, Ceiling, Config};
use crate::js::{quoted, Js};
use crate::model::Song;
use crate::pieces::{self, join};
use crate::stream::{Format, Stream};
use crate::text::re;
use crate::yt::json::*;
use crate::{http, log, Res};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex};
use std::time::Duration;

const PREFIX: &str = "module:";
const AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/141.0.0.0 Safari/537.36";
const LONGEST: Duration = Duration::from_secs(45);
pub struct Ref { pub source: Option<String>, pub module: String, pub track: String }
pub fn parse(id: &str) -> Option<Ref> {
    let (a, rest) = id.strip_prefix(PREFIX)?.split_once("::").filter(|p| !p.0.is_empty())?;
    Some(match rest.split_once("::").filter(|p| !p.0.is_empty()) { Some((m, t)) => Ref { source: Some(a.into()), module: m.into(), track: t.into() }, None => Ref { source: None, module: a.into(), track: rest.into() } })
}
#[derive(Clone, Debug, PartialEq)]
pub struct Module { pub id: String, name: String, download: String }
pub fn listed(v: &Value) -> Vec<Module> {
    let mut out: Vec<Module> = vec![];
    for (_, list) in v.as_object().into_iter().flatten().filter(|(k, _)| k.starts_with("category:") && !["category:artworks", "category:testing"].contains(&k.as_str())) {
        for m in list.as_array().into_iter().flatten() {
            let (Some(id), Some(download)) = (m.s("id").and_then(filled), m.s("download").and_then(filled)) else { continue };
            if !out.iter().any(|o| o.id == id) { out.push(Module { name: m.s("name").unwrap_or_default(), id, download }) }
        }
    }
    out
}
type Engine = Arc<Mutex<Js>>;
static LISTS: LazyLock<Mutex<HashMap<String, Vec<Module>>>> = LazyLock::new(Default::default);
static ENGINES: LazyLock<Mutex<HashMap<(String, String), Engine>>> = LazyLock::new(Default::default);
pub fn forget() { LISTS.lock().unwrap().clear(); ENGINES.lock().unwrap().clear() }

fn modules(index: &str) -> Res<Vec<Module>> {
    if let Some(l) = LISTS.lock().unwrap().get(index) { return Ok(l.clone()) }
    let r = http::get(index).agent(AGENT).send()?;
    if !(200..300).contains(&r.status) { return Err(format!("Module index returned HTTP {}", r.status)) }
    let l = listed(&r.json()?);
    LISTS.lock().unwrap().insert(index.into(), l.clone());
    Ok(l)
}
fn engine(m: &Module, index: &str) -> Res<Engine> {
    let key = (index.to_string(), m.id.clone());
    if let Some(e) = ENGINES.lock().unwrap().get(&key) { return Ok(e.clone()) }
    let url = join(index, &m.download);
    let r = http::get(&url).agent(AGENT).send()?;
    if !(200..300).contains(&r.status) { return Err(format!("Module {} returned HTTP {}", m.id, r.status)) }
    let e = Arc::new(Mutex::new(start(&r.text(), &url)?));
    Ok(ENGINES.lock().unwrap().entry(key).or_insert(e).clone())
}
/// Reads a module's script and makes it ready to be asked.
fn start(code: &str, url: &str) -> Res<Js> {
    let js = Js::new()?;
    let base = join(url, ".");
    js.give("__spine_fetch", move |a| {
        let get = |i: usize| a.get(i).cloned().flatten();
        let headers: Value = get(2).and_then(|h| serde_json::from_str(&h).ok()).unwrap_or_default();
        fetch(&join(&base, &get(0).ok_or("fetch requires a URL")?), &get(1).unwrap_or_default(), &headers, get(3))
    })?;
    js.give("__spine_log", |a| { log!("module: {}", a.into_iter().flatten().collect::<Vec<_>>().join(" ")); Ok(String::new()) })?;
    js.eval::<()>(BEFORE, LONGEST)?;
    let error = js.eval::<String>(&format!("var __bad_start = '';
        globalThis.__mod = (function() {{ try {{
            var module = {{ exports: {{}} }}; var exports = module.exports; var self = {{}};
            {}
            if (module.exports && (module.exports.searchTracks || module.exports.getTrackStreamUrl)) return module.exports;
            var named = {{}};
            if (typeof searchTracks === 'function') named.searchTracks = searchTracks;
            if (typeof getTrackStreamUrl === 'function') named.getTrackStreamUrl = getTrackStreamUrl;
            return named;
        }} catch (e) {{ __bad_start = e && e.message ? e.message : String(e); return {{}}; }} }})();
        __bad_start", plain(code)), LONGEST)?;
    if !error.is_empty() { return Err(format!("Module init error: {error}")) }
    if !js.eval::<bool>("!!(__mod.searchTracks || __mod.getTrackStreamUrl)", LONGEST)? { return Err("Module has no supported exports".into()) }
    Ok(js)
}
/// A script without what only makes sense in a file of its own.
fn plain(code: &str) -> String {
    let code = code.trim();
    if let Some(m) = re!(r"^export\s+const\s+\w+\s*=\s*`").find(code) {
        // The whole script is kept in one text.
        let (rest, mut skip) = (&code[m.end()..], false);
        for (i, c) in rest.char_indices() { if skip { skip = false } else if c == '\\' { skip = true } else if c == '`' { return rest[..i].trim().into() } }
    }
    let c = re!(r"\bexport\s+default\s+(function|class|const|let|var|async)").replace_all(code, "$1");
    let c = re!(r"\bexport\s+(const|let|var|function|class|async)\b").replace_all(&c, "$1");
    re!(r"\bexport\s*\{[^}]*\}\s*;?").replace_all(&c, "").into_owned()
}
fn fetch(url: &str, method: &str, headers: &Value, body: Option<String>) -> Res<String> {
    if !matches!(url.split_once("://"), Some(("http" | "https", _))) { return Err("Only web addresses can be fetched".into()) }
    let named = headers.as_object().into_iter().flatten().any(|h| h.0.eq_ignore_ascii_case("user-agent"));
    let mut r = http::get(url).method(match &*method.to_uppercase() { "POST" => "POST", "PUT" => "PUT", "DELETE" => "DELETE", "HEAD" => "HEAD", _ => "GET" });
    if !named { r = r.agent(AGENT) }
    for (k, v) in headers.as_object().into_iter().flatten() { if let Some(v) = v.as_str().map(String::from).or_else(|| (v.is_number() || v.is_boolean()).then(|| v.to_string())) { r = r.header(k, v) } }
    let sends = matches!(&*method.to_uppercase(), "POST" | "PUT" | "DELETE");
    if let Some(b) = body.filter(|_| sends) { r = r.raw(b.into_bytes()) }
    let r = r.send()?;
    let mut h = serde_json::Map::new();
    for (k, v) in &r.headers {
        let v = String::from_utf8_lossy(v.as_bytes()).into_owned();
        let all = match h.get(k.as_str()).and_then(Value::as_str) { Some(b) => format!("{b},{v}"), None => v };
        h.insert(k.as_str().into(), all.into());
    }
    Ok(json!({"status": r.status, "ok": (200..300).contains(&r.status), "body": r.text(), "headers": h}).to_string())
}
fn call(m: &Module, index: &str, name: &str, args: &str) -> Res<Value> {
    let e = engine(m, index)?;
    let js = e.lock().unwrap_or_else(|e| e.into_inner());
    if !js.eval::<bool>(&format!("typeof __mod.{name} === 'function'"), LONGEST)? { return Err(format!("{name} is not a function")) }
    let r = js.settled(&format!("__mod.{name}({args})"), LONGEST)?;
    serde_json::from_str(&r).map_err(|e| format!("{} gave something else than JSON: {e}", m.name))
}

pub fn health(c: &Config) -> Res<String> {
    match modules(c.base_url.trim())?.len() { 0 => Err("The index listed no modules".into()), n => Ok(format!("{n} module{} available", if n == 1 { "" } else { "s" })) }
}
/// Asks one module after another until what one gives is good enough.
pub fn each<T>(c: &Config, q: &str, most: usize, mut good: impl FnMut(Vec<Song>) -> Option<T>) -> Option<T> {
    let index = c.base_url.trim();
    modules(index).ok()?.iter().find_map(|m| {
        let r = call(m, index, "searchTracks", &format!("{}, {most}, {{\"settings\":{{}}}}", quoted(q))).map_err(|e| log!("module {}: {e}", m.id)).ok()?;
        good(r.a("tracks").iter().map(|t| song(&c.id, m, t)).collect())
    })
}
fn song(source: &str, m: &Module, t: &Value) -> Song {
    let rank = |q: &String| match tier(q) { Some("DOLBY") => 4, Some("LOSSLESS") => 3, Some("HIGH") => 2, Some(_) => 1, None => 0 };
    let best = t.a("availableQualities").iter().filter_map(|q| q.as_str().map(String::from)).rev().max_by_key(rank);
    Song {
        id: format!("{PREFIX}{source}::{}::{}", m.id, t.s("id").unwrap_or_default()), title: t.s("title").unwrap_or_default(),
        artist: t.s("artist").and_then(filled).unwrap_or_else(|| "Unknown Artist".into()), artist_id: t.s("artistId"), album_id: t.s("albumId"),
        album: t.s("album").and_then(filled), thumb: t.s("albumCover"), duration: t.n("duration").and_then(|d| minutes(d as i64)),
        quality: tier(&format!("{} {}", t.s("audioQuality").unwrap_or_default(), t.s("format").unwrap_or_default())).or_else(|| tier(&best?)).map(String::from), ..Song::default()
    }
}
pub fn stream(c: &Config, id: &str, most: Ceiling) -> Res<Option<Stream>> {
    let r = parse(id).ok_or("Malformed module track id")?;
    if r.source.as_ref().is_some_and(|s| *s != c.id) { return Err("Track belongs to another module source".into()) }
    let index = c.base_url.trim();
    let all = modules(index)?;
    let m = all.iter().find(|m| m.id == r.module).ok_or_else(|| format!("Module {} is not in the configured index", r.module))?;
    let q = match most { Ceiling::Lossless => "LOSSLESS", Ceiling::High => "HIGH", _ => "LOW" };
    let how = json!({"settings": {"quality": {"value": q}, "fallbackMode": {"value": if q == "LOSSLESS" { "strict" } else { "flexible" }}}});
    let a = call(m, index, "getTrackStreamUrl", &format!("{}, \"{q}\", {how}", quoted(&r.track)))?;
    let url = a.s("streamUrl").and_then(filled).ok_or_else(|| format!("Module {} returned no stream URL", m.name))?;
    if !address(&url) { return Err("Module returned an invalid stream URL".into()) }
    let t = a.o("track");
    let said = t.s("audioQuality").unwrap_or_default();
    let is = tier(&said);
    let format = Format {
        codec: t.s("mimeType").and_then(|m| m.rsplit('/').next()?.split(';').next().map(|m| m.trim().to_lowercase())).and_then(filled).or_else(|| if is == Some("LOSSLESS") { Some("flac".into()) } else { extension(&url) }),
        kbps: t.n("bitrate").map(|b| b as u32).or_else(|| re!(r"(?i)\b(8|16|32|48|64|96|128|160|192|256|320|512|768|1411)\s*kbps\b").captures(&format!("{said} {url}")).and_then(|c| c[1].parse().ok())).or(match is { Some("HIGH") => Some(320), Some("LOW") => Some(128), _ => None }),
        rate: t.n("sampleRate").and_then(hz), bits: t.n("bitDepth").map(|b| b as u32), ..Format::default()
    };
    let headers = a.o("headers").and_then(Value::as_object).into_iter().flatten().filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_string()))).collect();
    Ok(Some(Stream { pieces: pieces::Kind::of(t.s("mimeType").as_deref(), &url), url, headers, format, ..Stream::default() }))
}
/// What scripts written for a browser count on.
const BEFORE: &str = r#"
var console = { log: function() { __spine_log.apply(null, arguments); } };
console.warn = console.error = console.info = console.debug = console.log;
var AbortController = function() { this.signal = { aborted: false }; };
AbortController.prototype.abort = function() { this.signal.aborted = true; };
if (typeof atob === 'undefined') {
    var atob = function(input) {
        var chars = 'ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/', out = '', bits = 0, n = 0;
        String(input).split('').forEach(function(c) {
            var i = chars.indexOf(c);
            if (i < 0) return;
            bits = (bits << 6 | i) & 0xffffff; n += 6;
            if (n >= 8) { n -= 8; out += String.fromCharCode(bits >> n & 255); }
        });
        return out;
    };
}
var fetch = function(url, options) {
    options = options || {};
    if (options.signal && options.signal.aborted) throw new Error('Aborted');
    var body = options.body === undefined || options.body === null ? null : typeof options.body === 'string' ? options.body : JSON.stringify(options.body);
    var raw = JSON.parse(__spine_fetch(String(url), options.method || 'GET', JSON.stringify(options.headers || {}), body));
    return {
        ok: raw.ok, status: raw.status, statusText: raw.ok ? 'OK' : 'Error',
        json: function() { return JSON.parse(raw.body); },
        text: function() { return raw.body; },
        arrayBuffer: function() { throw new Error('arrayBuffer is not available in desktop modules'); },
        clone: function() { return this; },
        then: function(yes, no) { try { this.then = undefined; return Promise.resolve(yes(this)); } catch (e) { return Promise.reject(e); } },
        headers: { get: function(k) { return raw.headers[String(k).toLowerCase()] || null; } }
    };
};
var setTimeout = function(f) { if (typeof f === 'function') f(); return 0; };
var clearTimeout = function() {};
"#;
