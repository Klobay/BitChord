//! Requests, with the person's proxy, an IPv4-only mode for networks YouTube refuses over IPv6, and
//! one pool of connections for each way out.
use crate::text::encode;
use crate::{log, Res};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::io::Read;
use std::net::{SocketAddr, ToSocketAddrs};
use std::sync::{Arc, Mutex, OnceLock, RwLock};
use std::time::Duration;
use ureq::config::Config;
use ureq::http;
use ureq::tls::{Certificate, RootCerts, TlsConfig};
use ureq::unversioned::resolver::{DefaultResolver, ResolvedSocketAddrs, Resolver};
use ureq::unversioned::transport::{DefaultConnector, NextTimeout};
use ureq::Agent;

pub const CHROME: &str =
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/141.0.0.0 Safari/537.36";

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default, Serialize, Deserialize)]
pub enum Protocol {
    #[default]
    Http,
    Https,
    Socks5,
}
#[derive(Clone, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Proxy {
    pub enabled: bool,
    pub protocol: Protocol,
    pub host: String,
    pub port: u16,
    pub username: String,
    pub password: String,
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ProxyFault {
    HostMissing,
    HostWrong,
    PortMissing,
}
impl Proxy {
    pub fn fault(&self) -> Option<ProxyFault> {
        if self.host.trim().is_empty() { return Some(ProxyFault::HostMissing) }
        if !valid_host(&self.host) { return Some(ProxyFault::HostWrong) }
        (self.port == 0).then_some(ProxyFault::PortMissing)
    }
    fn open(&self) -> Res<ureq::Proxy> {
        if self.fault().is_some() { return Err("The proxy is not set up".into()) }
        use ureq::ProxyProtocol as P;
        let kind = match self.protocol { Protocol::Http => P::Http, Protocol::Https => P::Https, Protocol::Socks5 => P::Socks5 };
        let mut b = ureq::Proxy::builder(kind).host(plain_host(&self.host)).port(self.port).resolve_target(false);
        if !self.username.trim().is_empty() { b = b.username(self.username.trim()).password(&self.password) }
        b.build().map_err(|e| e.to_string())
    }
}
pub fn plain_host(raw: &str) -> &str {
    let t = raw.trim();
    t.strip_prefix('[').and_then(|t| t.strip_suffix(']')).unwrap_or(t)
}
pub fn valid_host(raw: &str) -> bool {
    let h = plain_host(raw).trim_end_matches('.');
    if h.is_empty() || h.len() > 253 { return false }
    if h.contains(':') { return h.parse::<std::net::Ipv6Addr>().is_ok() }
    if h.split('.').all(|l| !l.is_empty() && l.bytes().all(|b| b.is_ascii_digit())) { return h.parse::<std::net::Ipv4Addr>().is_ok() }
    h.split('.').all(|l| {
        let b = l.as_bytes();
        !b.is_empty() && b.len() <= 63 && b[0].is_ascii_alphanumeric() && b[b.len() - 1].is_ascii_alphanumeric()
            && b.iter().all(|c| c.is_ascii_alphanumeric() || *c == b'-')
    })
}
/// How one added source reaches its server.
#[derive(Clone, PartialEq, Debug, Default)]
pub enum Way {
    #[default]
    Inherit,
    Direct,
    Own(Proxy),
}
impl std::fmt::Debug for Proxy {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "{:?} {}:{}", self.protocol, self.host, self.port)
    }
}

static GLOBAL: RwLock<Option<Proxy>> = RwLock::new(None);
static BY_HOST: RwLock<Option<HashMap<String, Way>>> = RwLock::new(None);
/// Sends everything through `proxy`, or straight out.
pub fn set_proxy(proxy: Option<Proxy>) {
    *GLOBAL.write().unwrap() = proxy.filter(|p| p.enabled);
}
pub fn set_routes(routes: HashMap<String, Way>) {
    *BY_HOST.write().unwrap() = Some(routes);
}
pub fn route_like(url: &str, other: &str) {
    if let Some(m) = BY_HOST.write().unwrap().as_mut() {
        if let Some(w) = m.get(&host_of(other)).cloned() { m.insert(host_of(url), w); }
    }
}
pub fn host_of(url: &str) -> String {
    let rest = url.split_once("://").map_or(url, |x| x.1);
    let auth = rest.split(['/', '?', '#']).next().unwrap();
    let auth = auth.rsplit('@').next().unwrap();
    if let Some(v6) = auth.strip_prefix('[') { return v6.split(']').next().unwrap().to_lowercase() }
    auth.split(':').next().unwrap().to_lowercase()
}
fn way_to(host: &str) -> Res<Option<Proxy>> {
    let way = BY_HOST.read().unwrap().as_ref().and_then(|m| m.get(host).cloned()).unwrap_or_default();
    let p = match way {
        Way::Direct => None,
        Way::Own(p) => Some(p),
        Way::Inherit => GLOBAL.read().unwrap().clone(),
    };
    // A proxy that isn't set up must stop the request, never let it out without one.
    if p.as_ref().is_some_and(|p| p.fault().is_some()) { return Err("The proxy is not set up".into()) }
    Ok(p)
}

// ── IPv4 only ──

/// Networks on which YouTube's links work only over IPv4.
#[derive(Default)]
struct Family {
    known: HashSet<String>,
    trial: Option<String>,
    no_help: HashMap<String, std::time::Instant>,
}
static FAMILY: Mutex<Option<Family>> = Mutex::new(None);
fn family<R>(f: impl FnOnce(&mut Family) -> R) -> R {
    f(FAMILY.lock().unwrap().get_or_insert_with(Family::default))
}
/// A name for the network this computer is on: the address it goes out from, roughly.
fn network() -> String {
    static LAST: Mutex<Option<(std::time::Instant, String)>> = Mutex::new(None);
    let mut last = LAST.lock().unwrap();
    if let Some((at, k)) = &*last { if at.elapsed() < Duration::from_secs(20) { return k.clone() } }
    let k = std::net::UdpSocket::bind("0.0.0.0:0").and_then(|s| { s.connect("8.8.8.8:53")?; s.local_addr() })
        .map(|a| a.ip().to_string()).map(|ip| ip.rsplit_once('.').map_or(ip.clone(), |x| x.0.into())).unwrap_or_else(|_| "unknown".into());
    *last = Some((std::time::Instant::now(), k.clone()));
    k
}
pub fn is_youtube(host: &str) -> bool {
    ["googlevideo.com", "youtube.com", "youtubei.googleapis.com", "youtube-nocookie.com"].iter().any(|d| host == *d || host.ends_with(&format!(".{d}")))
}
pub fn ipv4_networks() -> Vec<String> {
    family(|f| f.known.iter().filter(|k| Some(*k) != f.trial.as_ref() && *k != "unknown").cloned().collect())
}
pub fn set_ipv4_networks(known: Vec<String>) {
    family(|f| f.known.extend(known.into_iter().filter(|k| !k.is_empty())));
}
/// Tries this network with IPv4 only. False when that is on already or was no help lately.
pub fn begin_ipv4_trial() -> bool {
    let key = network();
    family(|f| {
        if f.known.contains(&key) || f.no_help.get(&key).is_some_and(|t| t.elapsed() < Duration::from_secs(1800)) { return false }
        f.known.insert(key.clone());
        f.trial = Some(key);
        true
    })
}
pub fn end_ipv4_trial(played: bool) {
    family(|f| if let Some(k) = f.trial.take() {
        if !played { f.known.remove(&k); f.no_help.insert(k, std::time::Instant::now()); }
    });
}
fn ipv4_only(host: &str) -> bool {
    is_youtube(host) && family(|f| !f.known.is_empty()) && { let k = network(); family(|f| f.known.contains(&k)) }
}

// ── Connections ──

#[derive(Debug)]
struct Names { v4: bool, map: Arc<HashMap<String, String>>, plain: DefaultResolver }
impl Resolver for Names {
    fn resolve(&self, uri: &http::Uri, config: &Config, timeout: NextTimeout) -> Result<ResolvedSocketAddrs, ureq::Error> {
        let host = uri.host().unwrap_or("");
        if let Some(to) = self.map.get(host) {
            let port = uri.port_u16().unwrap_or(if uri.scheme_str() == Some("http") { 80 } else { 443 });
            let to: Vec<SocketAddr> = (to.as_str(), port).to_socket_addrs()?.collect();
            let mut out = self.empty();
            to.into_iter().take(16).for_each(|a| out.push(a));
            return Ok(out);
        }
        let all = self.plain.resolve(uri, config, timeout)?;
        if !self.v4 || !all.iter().any(|a| a.is_ipv4()) { return Ok(all) }
        let mut out = self.empty();
        all.iter().filter(|a| a.is_ipv4()).for_each(|a| out.push(*a));
        Ok(out)
    }
}
/// Names sent elsewhere, for tests against a pretend server: lines of address and name in the file `BITCHORD_HOSTS` names.
fn test_hosts() -> Arc<HashMap<String, String>> {
    static M: OnceLock<Arc<HashMap<String, String>>> = OnceLock::new();
    M.get_or_init(|| {
        let text = std::env::var("BITCHORD_HOSTS").ok().and_then(|p| std::fs::read_to_string(p).ok()).unwrap_or_default();
        Arc::new(text.lines().filter_map(|l| { let mut w = l.split_whitespace(); let to = w.next()?.to_string(); Some((w.next()?.to_string(), to)) }).collect())
    }).clone()
}
/// Where a name is really looked for.
pub fn sent_to(host: &str) -> String { test_hosts().get(host).cloned().unwrap_or_else(|| host.into()) }
/// How connections that are not requests are kept private.
pub fn tls() -> Arc<rustls::ClientConfig> {
    static T: OnceLock<Arc<rustls::ClientConfig>> = OnceLock::new();
    T.get_or_init(|| {
        use rustls::pki_types::{pem::PemObject, CertificateDer};
        let mut roots = rustls::RootCertStore { roots: webpki_roots::TLS_SERVER_ROOTS.to_vec() };
        if let Ok(p) = std::env::var("BITCHORD_CA") { for c in CertificateDer::pem_file_iter(p).into_iter().flatten().flatten() { let _ = roots.add(c); } }
        Arc::new(rustls::ClientConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider())).with_safe_default_protocol_versions().unwrap().with_root_certificates(roots).with_no_client_auth())
    }).clone()
}
fn roots() -> RootCerts {
    static R: OnceLock<RootCerts> = OnceLock::new();
    R.get_or_init(|| {
        let extra = std::env::var("BITCHORD_CA").ok().and_then(|p| std::fs::read(p).ok()).and_then(|b| Certificate::from_pem(&b).ok());
        match extra {
            Some(c) => RootCerts::new_with_certs(&[c]),
            None => RootCerts::WebPki,
        }
    }).clone()
}
type Agents = Mutex<HashMap<(Option<Proxy>, bool, bool), Agent>>;
fn agent(proxy: Option<Proxy>, v4: bool, follow: bool) -> Res<Agent> {
    static A: OnceLock<Agents> = OnceLock::new();
    let mut all = A.get_or_init(Default::default).lock().unwrap();
    let key = (proxy, v4, follow);
    if let Some(a) = all.get(&key) { return Ok(a.clone()) }
    let way = key.0.as_ref().map(Proxy::open).transpose()?;
    let config = Agent::config_builder()
        .http_status_as_error(false).proxy(way).max_redirects(if follow { 10 } else { 0 }).max_redirects_will_error(false)
        .timeout_connect(Some(Duration::from_secs(20))).timeout_recv_response(Some(Duration::from_secs(30)))
        .max_idle_connections(24).max_idle_connections_per_host(8).max_idle_age(Duration::from_secs(120))
        .tls_config(TlsConfig::builder().unversioned_rustls_crypto_provider(Arc::new(rustls::crypto::ring::default_provider())).root_certs(roots()).build())
        .user_agent("").build();
    let a = Agent::with_parts(config, DefaultConnector::default(), Names { v4, map: test_hosts(), plain: DefaultResolver::default() });
    all.insert(key, a.clone());
    Ok(a)
}

pub struct Req {
    method: &'static str,
    pub url: String,
    headers: Vec<(String, String)>,
    body: Option<Vec<u8>>,
    timeout: Duration,
    follow: bool,
}
pub struct Resp {
    pub status: u16,
    pub headers: http::HeaderMap,
    pub body: Vec<u8>,
    /// Where it ended up after redirects.
    pub url: String,
}
pub struct Open {
    pub status: u16,
    pub headers: http::HeaderMap,
    pub body: Box<dyn Read + Send + Sync>,
    pub url: String,
}
fn header<'a>(h: &'a http::HeaderMap, name: &str) -> Option<&'a str> {
    h.get(name).and_then(|v| v.to_str().ok())
}
impl Resp {
    pub fn header(&self, name: &str) -> Option<&str> { header(&self.headers, name) }
    pub fn text(&self) -> String { String::from_utf8_lossy(&self.body).into_owned() }
    pub fn json(&self) -> Res<Value> { serde_json::from_slice(&self.body).map_err(|e| format!("Not JSON: {e}")) }
    /// The same, but of each list only the first `n`: for looking something up in a page whose whole would take
    /// tens of megabytes.
    pub fn json_first(&self, n: usize) -> Res<Value> {
        let mut d = serde_json::Deserializer::from_slice(&self.body);
        serde::de::DeserializeSeed::deserialize(First(n), &mut d).map_err(|e| format!("Not JSON: {e}"))
    }
    pub fn ok(self) -> Res<Resp> {
        if (200..300).contains(&self.status) { Ok(self) } else { Err(format!("HTTP {}", self.status)) }
    }
}
#[derive(Clone, Copy)]
struct First(usize);
impl<'de> serde::de::DeserializeSeed<'de> for First {
    type Value = Value;
    fn deserialize<D: serde::Deserializer<'de>>(self, d: D) -> Result<Value, D::Error> { d.deserialize_any(self) }
}
impl<'de> serde::de::Visitor<'de> for First {
    type Value = Value;
    fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result { f.write_str("anything") }
    fn visit_unit<E>(self) -> Result<Value, E> { Ok(Value::Null) }
    fn visit_bool<E>(self, v: bool) -> Result<Value, E> { Ok(v.into()) }
    fn visit_i64<E>(self, v: i64) -> Result<Value, E> { Ok(v.into()) }
    fn visit_u64<E>(self, v: u64) -> Result<Value, E> { Ok(v.into()) }
    fn visit_f64<E>(self, v: f64) -> Result<Value, E> { Ok(v.into()) }
    fn visit_str<E>(self, v: &str) -> Result<Value, E> { Ok(v.into()) }
    fn visit_seq<A: serde::de::SeqAccess<'de>>(self, mut a: A) -> Result<Value, A::Error> {
        let mut out = vec![];
        while out.len() < self.0 { match a.next_element_seed(self)? { Some(v) => out.push(v), None => return Ok(Value::Array(out)) } }
        while a.next_element::<serde::de::IgnoredAny>()?.is_some() {}
        Ok(Value::Array(out))
    }
    fn visit_map<A: serde::de::MapAccess<'de>>(self, mut a: A) -> Result<Value, A::Error> {
        let mut out = serde_json::Map::new();
        while let Some(k) = a.next_key::<String>()? { out.insert(k, a.next_value_seed(self)?); }
        Ok(Value::Object(out))
    }
}
impl Open {
    pub fn header(&self, name: &str) -> Option<&str> { header(&self.headers, name) }
    /// The length of the whole, from `Content-Range` or `Content-Length`.
    pub fn total(&self) -> Option<u64> {
        self.header("content-range").and_then(|r| r.rsplit('/').next()?.parse().ok())
            .or_else(|| self.header("content-length").and_then(|l| l.parse().ok()))
    }
}
pub fn get(url: impl Into<String>) -> Req {
    Req { method: "GET", url: url.into(), headers: vec![], body: None, timeout: Duration::from_secs(30), follow: true }
}
pub fn post(url: impl Into<String>) -> Req {
    Req { method: "POST", body: Some(vec![]), ..get(url) }
}
impl Req {
    pub fn method(mut self, m: &'static str) -> Req { self.method = m; self }
    pub fn header(mut self, k: &str, v: impl ToString) -> Req { self.headers.push((k.into(), v.to_string())); self }
    pub fn header_if(self, k: &str, v: Option<impl ToString>) -> Req { match v { Some(v) => self.header(k, v), None => self } }
    pub fn query(mut self, k: &str, v: impl ToString) -> Req {
        self.url.push(if self.url.contains('?') { '&' } else { '?' });
        self.url.push_str(&format!("{}={}", encode(k), encode(&v.to_string())));
        self
    }
    pub fn json(mut self, v: &Value) -> Req {
        self.body = Some(serde_json::to_vec(v).unwrap());
        self.header("Content-Type", "application/json")
    }
    pub fn form(mut self, f: &[(&str, &str)]) -> Req {
        self.body = Some(f.iter().map(|(k, v)| format!("{}={}", encode(k), encode(v))).collect::<Vec<_>>().join("&").into_bytes());
        self.header("Content-Type", "application/x-www-form-urlencoded")
    }
    pub fn bytes(mut self, kind: &str, b: Vec<u8>) -> Req { self.body = Some(b); self.header("Content-Type", kind) }
    /// A body whose kind, if any, is among the headers.
    pub fn raw(mut self, b: Vec<u8>) -> Req { self.body = Some(b); self }
    pub fn timeout(mut self, secs: u64) -> Req { self.timeout = Duration::from_secs(secs); self }
    pub fn stay(mut self) -> Req { self.follow = false; self }
    pub fn agent(self, ua: &str) -> Req { self.header("User-Agent", ua) }

    /// Sends it and leaves the body to be read as it comes. `timeout` then covers each read, not the whole.
    pub fn open(self) -> Res<Open> {
        let each = self.timeout;
        self.run(None, Some(each))
    }
    fn run(self, whole: Option<Duration>, each: Option<Duration>) -> Res<Open> {
        let host = host_of(&self.url);
        let a = agent(way_to(&host)?, ipv4_only(&host), self.follow)?;
        let mut b = http::Request::builder().method(self.method).uri(&self.url);
        for (k, v) in &self.headers { b = b.header(k.as_str(), v.as_str()) }
        let out = match self.body {
            Some(body) => {
                let r = b.body(body).map_err(|e| e.to_string())?;
                let r = a.configure_request(r).timeout_global(whole).timeout_recv_body(None).timeout_per_read(each).build();
                a.run(r)
            }
            None => {
                let r = b.body(()).map_err(|e| e.to_string())?;
                let r = a.configure_request(r).timeout_global(whole).timeout_recv_body(None).timeout_per_read(each).build();
                a.run(r)
            }
        };
        let r = out.map_err(|e| {
            log!("{} {host}: {e}", self.method);
            e.to_string()
        })?;
        use ureq::ResponseExt;
        let url = r.get_uri().to_string();
        let (parts, body) = r.into_parts();
        Ok(Open { status: parts.status.as_u16(), headers: parts.headers, body: Box::new(body.into_with_config().limit(u64::MAX).reader()), url })
    }
    pub fn send(self) -> Res<Resp> {
        let whole = self.timeout;
        let mut o = self.run(Some(whole), None)?;
        let mut body = Vec::new();
        o.body.read_to_end(&mut body).map_err(|e| e.to_string())?;
        Ok(Resp { status: o.status, headers: o.headers, body, url: o.url })
    }
    pub fn text(self) -> Res<String> { Ok(self.send()?.ok()?.text()) }
    pub fn read_json(self) -> Res<Value> { self.send()?.ok()?.json() }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_the_first_of_each_list() {
        let r = |b: &str| Resp { status: 200, headers: Default::default(), body: b.into(), url: String::new() };
        let b = r#"{"a": [1, [2, 3, 4], {"b": [null, true, -1.5]}], "c": "\u00e9"}"#;
        assert_eq!(r(b).json_first(9).unwrap(), r(b).json().unwrap());
        assert_eq!(r(b).json_first(2).unwrap(), serde_json::json!({"a": [1, [2, 3]], "c": "é"}));
        assert!(r("{\"a\": [1, 2").json_first(1).is_err());
    }
    #[test]
    fn hosts() {
        assert_eq!(host_of("https://u:p@A.com:80/x?y"), "a.com");
        assert_eq!(host_of("http://[::1]:80/"), "::1");
        for (h, ok) in [("a.b", true), ("1.2.3.4", true), ("1.2.3", false), ("-a.b", false), ("[::1]", true), ("a b", false), ("", false)] {
            assert_eq!(valid_host(h), ok, "{h}");
        }
    }
    #[test]
    fn a_proxy_without_an_address_lets_nothing_out() {
        let bad = Proxy { enabled: true, ..Proxy::default() };
        set_routes([("only.test".to_string(), Way::Own(bad))].into());
        assert!(way_to("only.test").is_err());
        assert_eq!(way_to("other.test"), Ok(None));
    }
}
