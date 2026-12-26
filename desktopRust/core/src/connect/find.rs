//! Where on the networks a phone with the app may be. What is found is only somewhere to call: who answers is settled by the keys.
use socket2::{Domain, Protocol, Socket, Type};
use std::collections::HashMap;
use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4, UdpSocket};
use std::sync::Mutex;
use std::time::{Duration, Instant};

const GROUP: Ipv4Addr = Ipv4Addr::new(224, 0, 0, 251);
pub const MDNS: u16 = 5353;
const SERVICE: &str = "_bitchord._tcp.local";
const A: u16 = 1;
const PTR: u16 = 12;
const TXT: u16 = 16;
const SRV: u16 = 33;

/// The networks this computer is on: its own addresses, and who leads out of them.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Nets { pub own: Vec<Ipv4Addr>, pub gates: Vec<Ipv4Addr> }
impl Nets {
    /// On its own hotspot, or by cable, the phone is what leads out. Where that isn't said it is usually the first address.
    pub fn leading(&self) -> Vec<Ipv4Addr> {
        let mut all: Vec<Ipv4Addr> = self.gates.clone();
        all.extend(self.own.iter().map(|a| { let o = a.octets(); Ipv4Addr::new(o[0], o[1], o[2], 1) }));
        let mut out: Vec<Ipv4Addr> = vec![];
        for a in all { if !out.contains(&a) && !self.own.contains(&a) && a.is_private() { out.push(a) } }
        out
    }
}
#[derive(Clone, PartialEq, Debug)]
pub struct Found { pub id: Option<String>, pub name: String, pub at: SocketAddr }

/// Asks every network for phones, and hands over what answers as it does.
pub fn browse(own: &[Ipv4Addr], port: u16, within: Duration, tell: &(dyn Fn(Found) + Sync)) {
    let seen: Mutex<Vec<Found>> = Mutex::new(vec![]);
    let hear = |packet: &[u8], from: Ipv4Addr| for f in answers(packet, from) {
        let mut all = seen.lock().unwrap_or_else(|e| e.into_inner());
        if !all.contains(&f) { all.push(f.clone()); drop(all); tell(f) }
    };
    std::thread::scope(|s| {
        for a in own {
            // Asked from a port of its own, the answer comes straight back here, which a firewall lets in.
            let Ok(sock) = asking(*a) else { continue };
            let hear = &hear;
            let _ = std::thread::Builder::new().stack_size(128 << 10).spawn_scoped(s, move || listen(&sock, &query(true), port, within, hear));
        }
        // Where the usual port is free the answers to everyone are heard as well. On Windows it is the system's.
        if cfg!(not(windows)) {
            let (own, hear) = (own.to_vec(), &hear);
            let _ = std::thread::Builder::new().stack_size(128 << 10).spawn_scoped(s, move || {
                let Ok(sock) = shared(port) else { return };
                let joined = own.iter().filter(|a| sock.join_multicast_v4(&GROUP, a).is_ok()).count();
                if joined > 0 { listen(&sock, &query(false), port, within, hear) }
            });
        }
    });
}
fn asking(on: Ipv4Addr) -> std::io::Result<UdpSocket> {
    let s = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP))?;
    s.bind(&SocketAddr::from((on, 0)).into())?;
    s.set_multicast_if_v4(&on)?;
    s.set_multicast_ttl_v4(255)?;
    Ok(s.into())
}
fn shared(port: u16) -> std::io::Result<UdpSocket> {
    let s = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP))?;
    s.set_reuse_address(true)?;
    s.bind(&SocketAddr::from((Ipv4Addr::UNSPECIFIED, port)).into())?;
    s.set_multicast_ttl_v4(255)?;
    Ok(s.into())
}
fn listen(s: &UdpSocket, ask: &[u8], port: u16, within: Duration, hear: &(dyn Fn(&[u8], Ipv4Addr) + Sync)) {
    let began = Instant::now();
    let mut again = Some(began + Duration::from_millis(300));
    let to = SocketAddrV4::new(GROUP, port);
    let mut b = [0; 9000];
    if s.send_to(ask, to).is_err() { return }
    while let Some(left) = within.checked_sub(began.elapsed()).filter(|l| !l.is_zero()) {
        // Asked twice: the first word on a network just joined is often lost.
        if again.is_some_and(|a| Instant::now() >= a) { again = None; let _ = s.send_to(ask, to); }
        let _ = s.set_read_timeout(Some(left.min(Duration::from_millis(100))));
        // Windows says an earlier word didn't arrive by failing to hear: that is no reason to stop.
        if let Ok((n, SocketAddr::V4(from))) = s.recv_from(&mut b) { hear(&b[..n], *from.ip()) }
    }
}

// ---- The little of DNS this takes ----

fn query(straight_back: bool) -> Vec<u8> {
    let mut q = vec![0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0];
    for part in SERVICE.split('.') { q.push(part.len() as u8); q.extend(part.as_bytes()) }
    q.push(0);
    q.extend(PTR.to_be_bytes());
    q.extend((if straight_back { 0x8001u16 } else { 1 }).to_be_bytes());
    q
}
fn word(p: &[u8], at: usize) -> Option<u16> { Some(u16::from_be_bytes([*p.get(at)?, *p.get(at + 1)?])) }
/// A name, and where what follows it is.
fn name(p: &[u8], mut at: usize) -> Option<(String, usize)> {
    let (mut parts, mut end) = (vec![], None);
    for _ in 0..128 {
        let n = *p.get(at)? as usize;
        if n == 0 { return Some((parts.join("."), end.unwrap_or(at + 1))) }
        if n & 0xc0 == 0xc0 {
            end = end.or(Some(at + 2));
            at = (n & 0x3f) << 8 | *p.get(at + 1)? as usize;
        } else {
            parts.push(String::from_utf8_lossy(p.get(at + 1..at + 1 + n)?).into_owned());
            at += 1 + n;
        }
    }
    None
}
struct Record<'a> { name: String, kind: u16, at: usize, data: &'a [u8] }
fn records(p: &[u8]) -> Option<Vec<Record<'_>>> {
    if word(p, 2)? & 0x8000 == 0 { return None }
    let mut at = 12;
    for _ in 0..word(p, 4)? { at = name(p, at)?.1 + 4 }
    let mut out = vec![];
    for _ in 0..word(p, 6)? as usize + word(p, 8)? as usize + word(p, 10)? as usize {
        // One that was cut off doesn't take those before it along.
        let Some((n, next)) = name(p, at) else { break };
        let (Some(kind), Some(len)) = (word(p, next), word(p, next + 8)) else { break };
        let from = next + 10;
        let Some(data) = p.get(from..from + len as usize) else { break };
        out.push(Record { name: n.to_lowercase(), kind, at: from, data });
        at = from + len as usize;
    }
    Some(out)
}
/// The phones an answer tells of.
pub fn answers(p: &[u8], from: Ipv4Addr) -> Vec<Found> {
    let Some(all) = records(p) else { return vec![] };
    let mut names: Vec<String> = vec![];
    let mut add = |n: String| if !names.iter().any(|m| m.eq_ignore_ascii_case(&n)) { names.push(n) };
    for r in &all { if r.kind == PTR && r.name == SERVICE { if let Some((n, _)) = name(p, r.at) { add(n) } } }
    // The two parts of an answer don't always come together.
    for r in &all { if r.kind == SRV && r.name.ends_with(&format!(".{SERVICE}")) { add(r.name.clone()) } }
    names.iter().filter_map(|n| {
        let key = n.to_lowercase();
        let srv = all.iter().find(|r| r.kind == SRV && r.name == key)?;
        let port = word(srv.data, 4)?;
        let host = name(p, srv.at + 6)?.0.to_lowercase();
        let at: Vec<Ipv4Addr> = all.iter().filter(|r| r.kind == A && r.name == host).filter_map(|r| <[u8; 4]>::try_from(r.data).ok()).map(Ipv4Addr::from).collect();
        let said = all.iter().find(|r| r.kind == TXT && r.name == key).map(|r| pairs(r.data)).unwrap_or_default();
        Some(Found { id: said.get("id").cloned(), name: n[..n.len().saturating_sub(SERVICE.len() + 1)].to_string(), at: (nearest(&at, from), port).into() })
    }).collect()
}
fn pairs(mut d: &[u8]) -> HashMap<String, String> {
    let mut out = HashMap::new();
    while let Some((n, rest)) = d.split_first() {
        let (one, more) = rest.split_at((*n as usize).min(rest.len()));
        if let Some((k, v)) = String::from_utf8_lossy(one).split_once('=') { out.insert(k.to_lowercase(), v.to_string()); }
        d = more;
    }
    out
}
/// A phone may name several addresses: the one most like where the answer came from can be reached.
fn nearest(all: &[Ipv4Addr], from: Ipv4Addr) -> Ipv4Addr {
    all.iter().copied().filter(|a| !a.is_loopback() && !a.is_link_local() && !a.is_unspecified() && !a.is_broadcast())
        .max_by_key(|a| (u32::from(*a) ^ u32::from(from)).leading_zeros()).unwrap_or(from)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    /// What a phone answers, its names shortened by pointing back as they are on the way.
    pub fn told(id: &str, called: &str, at: &[Ipv4Addr], port: u16) -> Vec<u8> {
        let mut p = vec![0, 0, 0x84, 0, 0, 0, 0, 1, 0, 0, 0, 2 + at.len() as u8];
        for part in SERVICE.split('.') { p.push(part.len() as u8); p.extend(part.as_bytes()) }
        p.push(0);
        let record = |p: &mut Vec<u8>, kind: u16, data: &[u8]| { p.extend(kind.to_be_bytes()); p.extend([0, 1, 0, 0, 0, 120]); p.extend((data.len() as u16).to_be_bytes()); p.extend(data) };
        let mut instance = vec![called.len() as u8];
        instance.extend(called.as_bytes());
        instance.extend([0xc0, 12]);
        let named = p.len() as u16 + 10;
        record(&mut p, PTR, &instance);
        let to = |at: u16| (0xc000 | at).to_be_bytes();
        p.extend(to(named));
        let mut srv = vec![0, 0, 0, 0];
        srv.extend(port.to_be_bytes());
        let host = p.len() as u16 + 10 + srv.len() as u16;
        srv.extend(b"\x07Android\x05local\0");
        record(&mut p, SRV, &srv);
        p.extend(to(named));
        let text: Vec<u8> = [format!("id={id}"), "v=1".into()].iter().flat_map(|t| std::iter::once(t.len() as u8).chain(t.bytes()).collect::<Vec<_>>()).collect();
        record(&mut p, TXT, &text);
        for a in at { p.extend(to(host)); record(&mut p, A, &a.octets()) }
        p
    }
    #[test]
    fn it_reads_an_answer() {
        let from = Ipv4Addr::new(192, 168, 1, 23);
        let all = [Ipv4Addr::new(10, 8, 0, 2), from, Ipv4Addr::new(169, 254, 1, 1)];
        let f = answers(&told("phone-1", "Pixel 8", &all, 47231), from);
        assert_eq!(f, [Found { id: Some("phone-1".into()), name: "Pixel 8".into(), at: (from, 47231).into() }]);
        assert_eq!(answers(&told("p", "X", &[], 5), from)[0].at, (from, 5).into());
    }
    #[test]
    fn nonsense_is_no_answer() {
        let whole = told("phone-1", "Pixel 8", &[Ipv4Addr::new(10, 0, 0, 2)], 47231);
        for n in 0..whole.len() { answers(&whole[..n], Ipv4Addr::LOCALHOST); }
        for i in 0..whole.len() { let mut w = whole.clone(); w[i] = 0xff; answers(&w, Ipv4Addr::LOCALHOST); }
        // A name that points at itself.
        assert!(name(&[0xc0, 0], 0).is_none());
        assert!(answers(&query(true), Ipv4Addr::LOCALHOST).is_empty());
    }
    #[test]
    fn the_one_that_leads_out_may_be_the_phone() {
        let n = Nets { own: vec![Ipv4Addr::new(192, 168, 43, 7), Ipv4Addr::new(10, 1, 2, 1)], gates: vec![Ipv4Addr::new(192, 168, 43, 119)] };
        assert_eq!(n.leading(), [Ipv4Addr::new(192, 168, 43, 119), Ipv4Addr::new(192, 168, 43, 1)]);
    }
}
