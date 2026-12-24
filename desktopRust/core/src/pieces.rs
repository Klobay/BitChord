//! Songs that come as a list of pieces rather than as one file: HLS playlists and DASH manifests.
use crate::text::{decode, re};
use crate::{http, Res};

/// Part of a file on the network, or all of it.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Part { pub url: String, pub range: Option<(u64, u64)> }
#[derive(Clone, Debug, PartialEq)]
pub struct Piece { pub part: Part, pub from: f64, pub long: f64 }
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Plan {
    /// What has to be read before any piece makes sense.
    pub init: Option<Part>,
    pub pieces: Vec<Piece>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind { Hls, Dash }
impl Kind {
    /// How a list is told from a file: by what its giver says of it, else by its name.
    pub fn of(said: Option<&str>, url: &str) -> Option<Kind> {
        match said.map(str::to_lowercase).as_deref() {
            Some("hls" | "m3u8" | "application/x-mpegurl" | "application/vnd.apple.mpegurl") => return Some(Kind::Hls),
            Some("dash" | "mpd" | "application/dash+xml") => return Some(Kind::Dash),
            _ => {}
        }
        match url.split(['?', '#']).next().unwrap_or("").rsplit('.').next().unwrap_or("").to_ascii_lowercase().as_str() { "m3u8" => Some(Kind::Hls), "mpd" => Some(Kind::Dash), _ => None }
    }
}
impl Plan {
    pub fn seconds(&self) -> Option<f64> { self.pieces.last().map(|p| p.from + p.long).filter(|s| *s > 0.0) }
    /// The piece a moment is in.
    pub fn at(&self, secs: f64) -> usize { self.pieces.iter().rposition(|p| p.from <= secs + 0.001).unwrap_or(0) }
    pub fn fetch(url: &str, headers: &[(String, String)], kind: Kind) -> Res<Plan> {
        let ask = |url: &str| { let mut r = http::get(url).timeout(20); for (k, v) in headers { r = r.header(k, v) } let r = r.send()?.ok()?; Ok::<_, String>((r.text(), r.url)) };
        let (text, base) = ask(url)?;
        if kind == Kind::Dash { return dash(&text, &base) }
        match best_playlist(&text, &base) { Some(u) => { let (text, base) = ask(&u)?; hls(&text, &base) } None => hls(&text, &base) }
    }
}
/// An address given relative to another one.
pub fn join(base: &str, to: &str) -> String {
    if to.is_empty() { return base.into() }
    if re!(r"^[A-Za-z][A-Za-z0-9+.-]*:").is_match(to) { return to.into() }
    let Some(s) = base.find("://") else { return to.into() };
    if let Some(rest) = to.strip_prefix("//") { return format!("{}://{rest}", &base[..s]) }
    let plain = base.split(['?', '#']).next().unwrap_or(base);
    let host_end = plain[s + 3..].find('/').map_or(plain.len(), |i| s + 3 + i);
    if to.starts_with('?') { return format!("{plain}{to}") }
    let (path, tail) = to.split_at(to.find(['?', '#']).unwrap_or(to.len()));
    let mut parts: Vec<&str> = if to.starts_with('/') { vec![] } else { let mut v: Vec<&str> = plain[host_end..].split('/').skip(1).collect(); v.pop(); v };
    let steps: Vec<&str> = path.trim_start_matches('/').split('/').collect();
    for (i, p) in steps.iter().enumerate() {
        match *p {
            "." | ".." => { if *p == ".." { parts.pop(); } if i + 1 == steps.len() { parts.push("") } }
            p => parts.push(p),
        }
    }
    format!("{}/{}{tail}", &plain[..host_end], parts.join("/"))
}

// ---- HLS ----

fn attr<'a>(line: &'a str, name: &str) -> Option<&'a str> {
    let mut rest = line.split_once(':')?.1;
    while let Some((k, v)) = rest.split_once('=') {
        let (v, next) = if let Some(q) = v.strip_prefix('"') { let e = q.find('"')?; (&q[..e], &q[e + 1..]) } else { let e = v.find(',').unwrap_or(v.len()); (&v[..e], &v[e..]) };
        if k.trim() == name { return Some(v) }
        rest = next.trim_start_matches(',');
    }
    None
}
fn best_playlist(text: &str, base: &str) -> Option<String> {
    let lines: Vec<&str> = text.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    let mut best: Option<(u64, String)> = None;
    for (i, l) in lines.iter().enumerate().filter(|l| l.1.starts_with("#EXT-X-STREAM-INF:")) {
        let rate = attr(l, "BANDWIDTH").and_then(|b| b.parse().ok()).unwrap_or(0);
        // Sound kept apart from a picture has a list of its own.
        let own = attr(l, "AUDIO").and_then(|g| lines.iter().find(|m| m.starts_with("#EXT-X-MEDIA:") && attr(m, "TYPE") == Some("AUDIO") && attr(m, "GROUP-ID") == Some(g) && attr(m, "URI").is_some())).and_then(|m| attr(m, "URI"));
        let Some(u) = own.or_else(|| lines[i + 1..].iter().find(|l| !l.starts_with('#')).copied()) else { continue };
        if best.as_ref().is_none_or(|b| rate > b.0) { best = Some((rate, join(base, u))) }
    }
    best.map(|b| b.1)
}
/// What to fetch, one after another, for the pictures of a list: of the sizes it comes in, the smallest that is no smaller than `edge`.
pub fn film(url: &str, edge: u32) -> Res<Vec<Part>> {
    let ask = |url: &str| { let r = http::get(url).agent(http::CHROME).timeout(20).send()?.ok()?; Ok::<_, String>((r.text(), r.url)) };
    let (mut text, mut base) = ask(url)?;
    if let Some(u) = film_playlist(&text, &base, edge)? { (text, base) = ask(&u)? }
    let plan = hls(&text, &base)?;
    let mut parts: Vec<Part> = vec![];
    for p in plan.init.into_iter().chain(plan.pieces.into_iter().map(|p| p.part)) {
        match (parts.last_mut(), p.range) {
            (Some(Part { url, range: Some((_, to)) }), Some((a, b))) if *url == p.url && a == *to + 1 => *to = b,
            _ => parts.push(p),
        }
    }
    Ok(parts)
}
fn film_playlist(text: &str, base: &str, edge: u32) -> Res<Option<String>> {
    let lines: Vec<&str> = text.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    let all: Vec<(usize, &str)> = lines.iter().copied().enumerate().filter(|l| l.1.starts_with("#EXT-X-STREAM-INF:")).collect();
    if all.is_empty() { return Ok(None) }
    let best = all.iter().filter(|l| attr(l.1, "CODECS").is_none_or(|c| c.contains("avc"))).filter_map(|&(i, l)| {
        let size = attr(l, "RESOLUTION").and_then(|r| { let (w, h) = r.split_once('x')?; Some(w.parse::<u32>().ok()?.max(h.parse().ok()?)) }).unwrap_or(0);
        let rate: u64 = attr(l, "BANDWIDTH").and_then(|b| b.parse().ok()).unwrap_or(0);
        // Big enough before too small; then as near as can be, and of those the best.
        Some(((size < edge, size.abs_diff(edge), std::cmp::Reverse(rate)), lines[i + 1..].iter().find(|l| !l.starts_with('#'))?))
    }).min_by_key(|v| v.0);
    best.map(|b| Some(join(base, b.1))).ok_or("the clip comes in no form that can be read".into())
}
fn hls(text: &str, base: &str) -> Res<Plan> {
    if !text.trim_start_matches('\u{feff}').starts_with("#EXTM3U") { return Err("Invalid HLS playlist".into()) }
    let mut p = Plan::default();
    let (mut at, mut long, mut range, mut last) = (0.0, 0.0, None, 0u64);
    let part = |u: &str, r: Option<&str>, last: &mut u64| {
        let range = r.and_then(|r| { let (n, o) = r.split_once('@').map_or((r, None), |(n, o)| (n, o.parse().ok())); let n: u64 = n.trim().parse().ok()?; let o = o.unwrap_or(*last); *last = o + n; (n > 0).then(|| (o, o + n - 1)) });
        Part { url: join(base, u), range }
    };
    for l in text.lines().map(str::trim) {
        if l.starts_with("#EXT-X-KEY:") && attr(l, "METHOD").is_some_and(|m| m != "NONE") { return Err("The playlist is encrypted".into()) }
        if l.starts_with("#EXT-X-MAP:") { if let (None, Some(u)) = (&p.init, attr(l, "URI")) { p.init = Some(part(u, attr(l, "BYTERANGE"), &mut 0)) } }
        else if let Some(d) = l.strip_prefix("#EXTINF:") { long = d.split(',').next().and_then(|d| d.trim().parse().ok()).unwrap_or(0.0) }
        else if let Some(r) = l.strip_prefix("#EXT-X-BYTERANGE:") { range = Some(r) }
        else if !l.is_empty() && !l.starts_with('#') {
            p.pieces.push(Piece { part: part(l, range.take(), &mut last), from: at, long });
            at += long;
            long = 0.0;
        }
    }
    if p.pieces.is_empty() { Err("HLS playlist has no fragments".into()) } else { Ok(p) }
}

// ---- DASH ----

/// What is inside the elements of one name, with what is said in their tags.
fn elements<'a>(xml: &'a str, name: &str) -> Vec<(&'a str, &'a str)> {
    let mut out = vec![];
    let mut at = 0;
    while let Some(i) = xml[at..].find(&format!("<{name}")).map(|i| at + i) {
        let from = i + 1 + name.len();
        if !xml[from..].starts_with([' ', '\t', '\r', '\n', '>', '/']) { at = from; continue }
        let Some(end) = xml[from..].find('>').map(|e| from + e) else { break };
        let tag = &xml[from..end];
        let close = format!("</{name}>");
        if let Some(t) = tag.strip_suffix('/') { out.push((t, "")); at = end + 1 }
        else if let Some(e) = xml[end..].find(&close) { out.push((tag, &xml[end + 1..end + e])); at = end + e + close.len() }
        else { break }
    }
    out
}
fn said(tag: &str, name: &str) -> Option<String> {
    let mut at = 0;
    while let Some(i) = tag[at..].find(name).map(|i| at + i) {
        at = i + name.len();
        if tag[..i].ends_with(|c: char| !c.is_whitespace()) && i > 0 { continue }
        let Some(rest) = tag[at..].trim_start().strip_prefix('=').map(str::trim_start) else { continue };
        let q = rest.chars().next().filter(|q| "\"'".contains(*q))?;
        let v = &rest[1..];
        return Some(unescape(&v[..v.find(q)?]));
    }
    None
}
fn unescape(v: &str) -> String { v.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'").replace("&amp;", "&") }
fn iso_seconds(v: &str) -> Option<f64> {
    let c = re!(r"^P(?:(\d+)D)?T?(?:(\d+(?:\.\d+)?)H)?(?:(\d+(?:\.\d+)?)M)?(?:(\d+(?:\.\d+)?)S)?$").captures(v.trim())?;
    let n = |i: usize| c.get(i).and_then(|m| m.as_str().parse::<f64>().ok()).unwrap_or(0.0);
    Some(n(1) * 86400.0 + n(2) * 3600.0 + n(3) * 60.0 + n(4)).filter(|s| *s > 0.0)
}
/// `$Number%05d$` and the like, filled in.
fn fill(template: &str, id: &str, rate: &str, number: u64, time: u64) -> String {
    re!(r"\$(RepresentationID|Bandwidth|Number|Time)?(?:%0(\d+)d)?\$").replace_all(template, |c: &regex::Captures| {
        let wide = c.get(2).and_then(|w| w.as_str().parse().ok()).unwrap_or(0);
        match c.get(1).map(|n| n.as_str()) { Some("Number") => format!("{number:0wide$}"), Some("Time") => format!("{time:0wide$}"), Some("Bandwidth") => rate.into(), Some(_) => id.into(), None => "$".into() }
    }).into_owned()
}
fn range(r: Option<String>) -> Option<(u64, u64)> { let r = r?; let (a, b) = r.split_once('-')?; Some((a.trim().parse().ok()?, b.trim().parse().ok()?)) }
fn dash(xml: &str, base: &str) -> Res<Plan> {
    let xml = &*re!(r"(?s)<!--.*?-->").replace_all(xml, "");
    if xml.contains("<ContentProtection") || xml.contains(":ContentProtection") { return Err("The manifest is encrypted".into()) }
    let mpd = elements(xml, "MPD").into_iter().next().ok_or("Not a DASH manifest")?;
    let periods = elements(mpd.1, "Period");
    if periods.len() > 1 { return Err("The manifest has more than one part".into()) }
    let period = *periods.first().ok_or("The manifest is empty")?;
    let whole = said(mpd.0, "mediaPresentationDuration").or_else(|| said(period.0, "duration")).and_then(|d| iso_seconds(&d));
    // Of everything with sound in it, the one without loss, else the one with the most to it.
    let mut best: Option<((bool, u64), (&str, &str), (&str, &str))> = None;
    for set in elements(period.1, "AdaptationSet") {
        for rep in elements(set.1, "Representation") {
            let of = |n: &str| said(rep.0, n).or_else(|| said(set.0, n)).unwrap_or_default().to_lowercase();
            if of("mimeType").starts_with("video") || of("mimeType").starts_with("text") || ["video", "text"].contains(&&*of("contentType")) { continue }
            let codec = of("codecs");
            let rank = (codec.starts_with("flac") || codec.starts_with("alac"), of("bandwidth").parse().unwrap_or(0));
            if best.as_ref().is_none_or(|b| rank > b.0) { best = Some((rank, set, rep)) }
        }
    }
    let (_, set, rep) = best.ok_or("The manifest has no sound in it")?;
    // The outermost address first, each relative to the one around it.
    let own = |body: &str, before: &str| body.split(before).next().and_then(|b| elements(b, "BaseURL").first().map(|b| unescape(b.1.trim())));
    let mut base = base.to_string();
    for b in [own(mpd.1, "<Period"), own(period.1, "<AdaptationSet"), own(set.1, "<Representation"), elements(rep.1, "BaseURL").first().map(|b| unescape(b.1.trim()))].into_iter().flatten() { base = join(&base, &b) }
    let outer = set.1.split("<Representation").next().unwrap_or("");
    let find = |name: &str| { let mut v: Vec<(&str, &str)> = elements(rep.1, name); v.extend(elements(outer, name)); v.extend(elements(period.1.split("<AdaptationSet").next().unwrap_or(""), name)); v };
    let told = |all: &[(&str, &str)], n: &str| all.iter().find_map(|e| said(e.0, n));
    let (id, rate) = (said(rep.0, "id").unwrap_or_default(), said(rep.0, "bandwidth").unwrap_or_default());
    let t = find("SegmentTemplate");
    let list = find("SegmentList");
    let mut p = Plan::default();
    if !t.is_empty() {
        let num = |n: &str| told(&t, n).and_then(|v| v.parse::<f64>().ok());
        let media = told(&t, "media").ok_or("The manifest does not say where its pieces are")?;
        p.init = told(&t, "initialization").map(|i| Part { url: join(&base, &fill(&i, &id, &rate, 0, 0)), range: None });
        let scale = num("timescale").filter(|s| *s > 0.0).unwrap_or(1.0);
        let first = num("startNumber").unwrap_or(1.0) as u64;
        let mut times: Vec<(u64, u64)> = vec![];
        if let Some(line) = t.iter().find_map(|e| elements(e.1, "SegmentTimeline").first().copied()) {
            let mut at = 0u64;
            let all = elements(line.1, "S");
            for (i, s) in all.iter().enumerate() {
                let n = |k: &str| said(s.0, k).and_then(|v| v.parse::<i64>().ok());
                let Some(d) = n("d").filter(|d| *d > 0).map(|d| d as u64) else { continue };
                if let Some(t) = n("t") { at = t as u64 }
                // Less than none means until the next one begins, or until the end.
                let r = match n("r").unwrap_or(0) { r if r >= 0 => r as u64, _ => {
                    let until = all.get(i + 1).and_then(|s| said(s.0, "t")).and_then(|t| t.parse().ok()).or(whole.map(|w| (w * scale) as u64)).unwrap_or(at + d);
                    until.saturating_sub(at).div_ceil(d).saturating_sub(1)
                } };
                for _ in 0..=r.min(100_000) { times.push((at, d)); at += d }
            }
        } else {
            let d = num("duration").filter(|d| *d > 0.0).ok_or("The manifest does not say how long its pieces are")?;
            let n = (whole.ok_or("The manifest does not say how long it is")? / (d / scale)).ceil().clamp(1.0, 100_000.0) as u64;
            times.extend((0..n).map(|i| (i * d as u64, d as u64)));
        }
        let zero = times.first().map_or(0, |t| t.0);
        p.pieces = times.iter().enumerate().map(|(i, &(at, d))| Piece { part: Part { url: join(&base, &fill(&media, &id, &rate, first + i as u64, at)), range: None }, from: (at - zero) as f64 / scale, long: d as f64 / scale }).collect();
    } else if !list.is_empty() {
        let inside = list.iter().find(|l| l.1.contains("<SegmentURL")).ok_or("The manifest lists no pieces")?;
        let scale = told(&list, "timescale").and_then(|v| v.parse::<f64>().ok()).filter(|s| *s > 0.0).unwrap_or(1.0);
        let long = told(&list, "duration").and_then(|v| v.parse::<f64>().ok()).unwrap_or(0.0) / scale;
        p.init = elements(inside.1, "Initialization").first().map(|i| Part { url: join(&base, &said(i.0, "sourceURL").unwrap_or_default()), range: range(said(i.0, "range")) });
        p.pieces = elements(inside.1, "SegmentURL").iter().enumerate().map(|(i, s)| Piece { part: Part { url: join(&base, &said(s.0, "media").unwrap_or_default()), range: range(said(s.0, "mediaRange")) }, from: i as f64 * long, long }).collect();
    } else {
        // One file, which the manifest only points to.
        p.pieces = vec![Piece { part: Part { url: base, range: None }, from: 0.0, long: whole.unwrap_or(0.0) }];
    }
    if p.pieces.is_empty() { return Err("The manifest lists no pieces".into()) }
    Ok(p)
}
/// Addresses a list may give in place of a file: the file itself, written out in base 64.
pub fn inline(url: &str) -> Option<Vec<u8>> {
    use base64::Engine;
    let (kind, data) = url.strip_prefix("data:")?.split_once(',')?;
    if kind.ends_with(";base64") { base64::engine::general_purpose::STANDARD.decode(data).ok() } else { Some(decode(data).into_bytes()) }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_film() {
        let list = "#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=9,CODECS=\"hvc1.2\",RESOLUTION=600x600\nh.m3u8\n#EXT-X-STREAM-INF:BANDWIDTH=5,CODECS=\"avc1.64\",RESOLUTION=486x486\ns.m3u8\n#EXT-X-STREAM-INF:BANDWIDTH=6,CODECS=\"avc1.64\",RESOLUTION=768x768\nm.m3u8\n#EXT-X-STREAM-INF:BANDWIDTH=8,CODECS=\"avc1.64\",RESOLUTION=768x768\nn.m3u8\n#EXT-X-STREAM-INF:BANDWIDTH=20,CODECS=\"avc1.64\",RESOLUTION=2160x2160\nl.m3u8\n";
        let pick = |edge| film_playlist(list, "https://a/b/x.m3u8", edge).unwrap().unwrap();
        assert_eq!((pick(540), pick(4000)), ("https://a/b/n.m3u8".into(), "https://a/b/l.m3u8".into()));
        assert_eq!(film_playlist("#EXTM3U\n#EXTINF:1,\na.mp4", "", 540), Ok(None));
        assert!(film_playlist("#EXT-X-STREAM-INF:CODECS=\"hvc1\"\na", "", 540).is_err());
    }
    #[test]
    fn addresses_are_joined() {
        let b = "https://a.b/c/d/list.m3u8?x=1";
        for (to, is) in [("1.ts", "https://a.b/c/d/1.ts"), ("../1.ts?y=/..", "https://a.b/c/1.ts?y=/.."), ("/1.ts", "https://a.b/1.ts"), ("//e.f/1", "https://e.f/1"), ("http://z/1", "http://z/1"), ("./g/", "https://a.b/c/d/g/"), ("?z", "https://a.b/c/d/list.m3u8?z"), ("", b)] { assert_eq!(join(b, to), is) }
        assert_eq!(join("https://a.b", "c"), "https://a.b/c");
    }
    #[test]
    fn hls_lists() {
        let base = "https://a.b/x/m.m3u8";
        let master = "#EXTM3U\n#EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID=\"hi\",NAME=\"A, B\",URI=\"hi/a.m3u8\"\n#EXT-X-STREAM-INF:BANDWIDTH=64000,CODECS=\"mp4a.40.2,avc1\"\nlow.m3u8\n#EXT-X-STREAM-INF:BANDWIDTH=900000,AUDIO=\"hi\"\n\nvideo.m3u8\n";
        assert_eq!(best_playlist(master, base).as_deref(), Some("https://a.b/x/hi/a.m3u8"));
        let p = hls("#EXTM3U\n#EXT-X-MAP:URI=\"i.mp4\",BYTERANGE=\"100@0\"\n#EXTINF:4.5,\n#EXT-X-BYTERANGE:50@100\nall.mp4\n#EXTINF:2,t\n#EXT-X-BYTERANGE:20\nall.mp4\n#EXT-X-ENDLIST", base).unwrap();
        assert_eq!(p.init, Some(Part { url: "https://a.b/x/i.mp4".into(), range: Some((0, 99)) }));
        assert_eq!(p.pieces.iter().map(|p| (p.part.range, p.from)).collect::<Vec<_>>(), [(Some((100, 149)), 0.0), (Some((150, 169)), 4.5)]);
        assert_eq!((p.seconds(), p.at(4.4), p.at(4.5), p.at(99.0)), (Some(6.5), 0, 1, 1));
        assert!(hls("#EXTM3U\n#EXT-X-KEY:METHOD=AES-128,URI=\"k\"\n#EXTINF:1,\na.ts", base).is_err());
        assert!(best_playlist("#EXTM3U\n#EXTINF:1,\na.ts", base).is_none() && hls("<html>", base).is_err());
    }
    #[test]
    fn dash_manifests() {
        let base = "https://a.b/x/m.mpd";
        let of = |inside: &str| format!("<?xml version=\"1.0\"?><MPD mediaPresentationDuration=\"PT1M10.5S\"><Period><AdaptationSet mimeType=\"video/mp4\"><Representation id=\"v\" bandwidth=\"9999999\"/></AdaptationSet><AdaptationSet contentType=\"audio\">{inside}</AdaptationSet></Period></MPD>");
        let p = dash(&of("<SegmentTemplate timescale=\"10\" media=\"$RepresentationID$/$Number%03d$.m4s?a=1&amp;b=$Time$\" initialization=\"$RepresentationID$/i.mp4\" startNumber=\"0\"><SegmentTimeline><S t=\"5\" d=\"40\" r=\"1\"/><S d=\"20\"/></SegmentTimeline></SegmentTemplate><Representation id=\"aac\" bandwidth=\"900000\" codecs=\"mp4a.40.2\"/><Representation id=\"f\" bandwidth=\"800000\" codecs=\"flac\"></Representation>"), base).unwrap();
        assert_eq!(p.init.as_ref().unwrap().url, "https://a.b/x/f/i.mp4");
        assert_eq!(p.pieces.iter().map(|p| (p.part.url.as_str(), p.from)).collect::<Vec<_>>(), [("https://a.b/x/f/000.m4s?a=1&b=5", 0.0), ("https://a.b/x/f/001.m4s?a=1&b=45", 4.0), ("https://a.b/x/f/002.m4s?a=1&b=85", 8.0)]);
        assert_eq!(p.seconds(), Some(10.0));
        let p = dash(&of("<Representation id=\"a\" bandwidth=\"1\"><BaseURL>s/</BaseURL><SegmentTemplate duration=\"10\" media=\"$Number$\"/></Representation>"), base).unwrap();
        assert_eq!((p.pieces.len(), p.pieces[7].part.url.as_str()), (8, "https://a.b/x/s/8"));
        let p = dash(&of("<Representation id=\"a\"><BaseURL>one.flac</BaseURL></Representation>"), base).unwrap();
        assert_eq!((p.pieces.len(), p.pieces[0].part.url.as_str(), p.seconds()), (1, "https://a.b/x/one.flac", Some(70.5)));
        assert!(dash(&of("<ContentProtection/><Representation id=\"a\"/>"), base).is_err() && dash("{}", base).is_err());
    }
}
