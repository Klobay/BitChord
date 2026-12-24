//! Songs that come in pieces, read one after another as if they were one file.
use crate::input::{Headers, REFUSED};
use bcore::pieces::{inline, Part, Plan};
use bcore::stream::Stream;
use bcore::{http, log, Res};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::sync::Arc;
use symphonia::core::codecs::audio::well_known::CODEC_ID_FLAC;
use symphonia::core::codecs::CodecParameters;
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::{FormatOptions, TrackType};
use symphonia::core::io::{MediaSource, MediaSourceStream, MediaSourceStreamOptions};
use symphonia::core::meta::MetadataOptions;

fn other(e: impl ToString) -> io::Error { io::Error::new(io::ErrorKind::Other, e.to_string()) }
fn fetch(p: &Part, headers: &Headers, closed: &AtomicBool) -> io::Result<Vec<u8>> {
    if let Some(b) = inline(&p.url) { return Ok(b) }
    let mut tries = 0;
    loop {
        if closed.load(Relaxed) { return Err(other("closed")) }
        let mut r = http::get(&p.url).timeout(30);
        for (k, v) in headers { r = r.header(k, v) }
        if let Some((a, b)) = p.range { r = r.header("Range", format!("bytes={a}-{b}")) }
        let e = match r.send() {
            Ok(r) if (200..300).contains(&r.status) => return Ok(match p.range { Some((a, b)) if r.status == 200 && r.body.len() as u64 > b - a + 1 => r.body.get(a as usize..=b as usize).unwrap_or_default().to_vec(), _ => r.body }),
            Ok(r) if [403, 404, 410].contains(&r.status) => return Err(other(REFUSED)),
            Ok(r) => format!("HTTP {}", r.status),
            Err(e) => e,
        };
        tries += 1;
        if tries > 3 { return Err(other(e)) }
        log!("asking for a piece again after: {e}");
        std::thread::sleep(std::time::Duration::from_millis(400 * tries));
    }
}

pub struct Pieces { of: Arc<(Stream, Plan)>, next: usize, held: Vec<u8>, at: usize, sound: Option<Ts>, closed: Arc<AtomicBool>, gone: u64, kbps: Arc<AtomicU32> }
impl Pieces {
    pub fn new(of: Arc<(Stream, Plan)>, from: usize, closed: Arc<AtomicBool>) -> io::Result<Pieces> {
        let held = match &of.1.init { Some(i) => fetch(i, &of.0.headers, &closed)?, None => vec![] };
        let mut p = Pieces { of, next: from, held, at: 0, sound: None, closed, gone: 0, kbps: Arc::default() };
        // Told apart by its first bytes: packets of a broadcast stream begin with the same letter each.
        if p.held.is_empty() { p.more()?; }
        Ok(p)
    }
    /// How much there is to a second, by the first piece that was read.
    pub fn kbps(&self) -> Arc<AtomicU32> { self.kbps.clone() }
    fn more(&mut self) -> io::Result<bool> {
        let Some(p) = self.of.1.pieces.get(self.next) else { return Ok(false) };
        let b = fetch(&p.part, &self.of.0.headers, &self.closed)?;
        self.next += 1;
        self.gone += self.held.len() as u64;
        self.at = 0;
        self.held = if b.first() == Some(&0x47) && b.get(188).is_none_or(|x| *x == 0x47) { self.sound.get_or_insert_with(Ts::default).sound(&b) } else { b[tag(&b)..].to_vec() };
        if p.long > 0.0 && self.kbps.load(Relaxed) == 0 { self.kbps.store((self.held.len() as f64 * 8.0 / p.long / 1000.0).round() as u32, Relaxed) }
        Ok(true)
    }
}
/// How long the note some pieces begin with is, which says only when they are heard.
fn tag(b: &[u8]) -> usize {
    if b.len() < 10 || !b.starts_with(b"ID3") { return 0 }
    (10 + b[6..10].iter().fold(0usize, |n, x| n << 7 | (*x & 127) as usize)).min(b.len())
}
impl Read for Pieces {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        while self.at >= self.held.len() { if !self.more()? { return Ok(0) } }
        let n = buf.len().min(self.held.len() - self.at);
        buf[..n].copy_from_slice(&self.held[self.at..self.at + n]);
        self.at += n;
        Ok(n)
    }
}
impl Seek for Pieces { fn seek(&mut self, _: SeekFrom) -> io::Result<u64> { Err(other("Pieces are read in order")) } }
impl MediaSource for Pieces {
    fn is_seekable(&self) -> bool { false }
    fn byte_len(&self) -> Option<u64> { None }
}

/// The sound out of a broadcast stream, which HLS wraps it in.
#[derive(Default)]
struct Ts { tables: Option<u16>, sound: Option<u16> }
impl Ts {
    fn sound(&mut self, b: &[u8]) -> Vec<u8> {
        let mut out = vec![];
        for p in b.chunks_exact(188).filter(|p| p[0] == 0x47) {
            let (first, pid) = (p[1] & 0x40 != 0, (p[1] as u16 & 31) << 8 | p[2] as u16);
            if p[3] & 0x10 == 0 { continue }
            let skip = if p[3] & 0x20 != 0 { 5 + p[4] as usize } else { 4 };
            let Some(body) = p.get(skip..).filter(|b| !b.is_empty()) else { continue };
            let table = || body.get(1 + body[0] as usize..);
            if pid == 0 && first {
                if let Some(t) = table().filter(|t| t.len() >= 12) { self.tables = Some((t[10] as u16 & 31) << 8 | t[11] as u16) }
            } else if Some(pid) == self.tables && first {
                let Some(t) = table().filter(|t| t.len() >= 12) else { continue };
                let end = (3 + ((t[1] as usize & 15) << 8 | t[2] as usize)).saturating_sub(4).min(t.len());
                let mut i = 12 + ((t[10] as usize & 15) << 8 | t[11] as usize);
                while i + 5 <= end {
                    if [0x0f, 0x03, 0x04].contains(&t[i]) { self.sound = Some((t[i + 1] as u16 & 31) << 8 | t[i + 2] as u16); break }
                    i += 5 + ((t[i + 3] as usize & 15) << 8 | t[i + 4] as usize);
                }
            } else if Some(pid) == self.sound {
                // Each run of packets begins with when it is heard.
                out.extend(if first { body.get(9 + *body.get(8).unwrap_or(&0) as usize..).unwrap_or_default() } else { body });
            }
        }
        out
    }
}

// ---- Saving ----

/// Puts a song together as a file, and says of what kind it is. `on` hears how far that is.
pub fn save(s: &Stream, to: &mut (impl Write + Seek), closed: &Arc<AtomicBool>, mut on: impl FnMut(f32)) -> Res<&'static str> {
    let bad = |e: io::Error| e.to_string();
    let kind = s.pieces.ok_or("It is no list")?;
    let plan = Plan::fetch(&s.url, &s.headers, kind)?;
    let all = plan.pieces.len() as f32;
    let of = Arc::new((s.clone(), plan));
    let init = match &of.1.init { Some(i) => fetch(i, &s.headers, closed).map_err(bad)?, None => vec![] };
    let mp4 = init.get(4..8) == Some(b"ftyp") || init.get(4..8) == Some(b"moov");
    if mp4 && init.windows(4).any(|w| w == b"fLaC") {
        struct Told<F> { from: Pieces, on: F }
        impl<F: FnMut(usize)> Read for Told<F> { fn read(&mut self, b: &mut [u8]) -> io::Result<usize> { let r = self.from.read(b); (self.on)(self.from.next); r } }
        impl<F> Seek for Told<F> { fn seek(&mut self, _: SeekFrom) -> io::Result<u64> { Err(other("Pieces are read in order")) } }
        impl<F: FnMut(usize) + Send + Sync> MediaSource for Told<F> { fn is_seekable(&self) -> bool { false } fn byte_len(&self) -> Option<u64> { None } }
        let done = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let d = done.clone();
        let src = Told { from: Pieces::new(of.clone(), 0, closed.clone()).map_err(bad)?, on: move |n| d.store(n, Relaxed) };
        let mss = MediaSourceStream::new(Box::new(src), MediaSourceStreamOptions::default());
        let mut from = symphonia::default::get_probe().probe(&Hint::new(), mss, FormatOptions::default(), MetadataOptions::default()).map_err(|e| e.to_string())?;
        let t = from.default_track(TrackType::Audio).ok_or("There is no sound in it")?;
        let Some(CodecParameters::Audio(p)) = t.codec_params.as_ref().filter(|p| matches!(p, CodecParameters::Audio(a) if a.codec == CODEC_ID_FLAC)) else { return Err("Stream is not FLAC".into()) };
        let mut info = p.extra_data.as_deref().filter(|e| e.len() >= 34).ok_or("FLAC stream has no STREAMINFO")?[..34].to_vec();
        let (rate, tb, id) = ((info[10] as u64) << 12 | (info[11] as u64) << 4 | info[12] as u64 >> 4, t.time_base, t.id);
        let head = |info: &[u8]| [b"fLaC\x80\0\0\x22", info].concat();
        to.write_all(&head(&info)).map_err(bad)?;
        let mut ticks = 0u64;
        while let Some(p) = from.next_packet().map_err(|e| e.to_string())? {
            if closed.load(Relaxed) { return Err("cancelled".into()) }
            if p.track_id != id { continue }
            to.write_all(&p.data).map_err(bad)?;
            ticks += p.dur.get();
            on(done.load(Relaxed) as f32 / all);
        }
        if ticks == 0 { return Err("Manifest held no audio".into()) }
        on(1.0);
        // How long it is wasn't known until now.
        let samples = tb.map_or(ticks, |tb| (ticks as u128 * tb.numer.get() as u128 * rate as u128 / tb.denom.get() as u128) as u64);
        info[13] = info[13] & 0xf0 | (samples >> 32) as u8 & 15;
        info[14..18].copy_from_slice(&(samples as u32).to_be_bytes());
        to.seek(SeekFrom::Start(0)).map_err(bad)?;
        to.write_all(&head(&info)).map_err(bad)?;
        return Ok("flac");
    }
    if !mp4 {
        let mut p = Pieces::new(of.clone(), 0, closed.clone()).map_err(bad)?;
        loop { to.write_all(&p.held).map_err(bad)?; on(p.next as f32 / all); if !p.more().map_err(bad)? { break } }
        return Ok(if of.1.pieces.len() == 1 { "m4a" } else { "aac" });
    }
    // Room is left after the beginning for a list of where everything is, without which other programs can't move about in it.
    let track = Track::of(&init);
    let room = 40 + 12 * of.1.pieces.len().min(u16::MAX as usize);
    to.write_all(&init).map_err(bad)?;
    if track.is_some() { to.write_all(&[&(room as u32).to_be_bytes()[..], b"free", &vec![0; room - 8]].concat()).map_err(bad)? }
    let (mut index, mut whole) = (vec![], track.is_some());
    for (i, p) in of.1.pieces.iter().enumerate() {
        let b = fetch(&p.part, &s.headers, closed).map_err(bad)?;
        let (mut size, mut ticks) = (0, 0);
        for x in boxes(&b).filter(|x| !matches!(x.kind, b"styp" | b"sidx")) {
            to.write_all(x.whole).map_err(bad)?;
            size += x.whole.len();
            if x.kind == b"moof" { if let Some(t) = &track { ticks += t.ticks(x.body) } }
        }
        whole &= ticks > 0;
        index.push((size as u32, ticks as u32));
        on((i + 1) as f32 / all);
    }
    if let Some(t) = track.filter(|_| whole && index.len() <= u16::MAX as usize) {
        let mut x = [&(room as u32).to_be_bytes()[..], b"sidx", &[1, 0, 0, 0], &t.id.to_be_bytes(), &t.scale.to_be_bytes(), &[0; 16], &[0, 0], &(index.len() as u16).to_be_bytes()].concat();
        for (size, ticks) in index { x.extend(size.to_be_bytes()); x.extend(ticks.to_be_bytes()); x.extend(0x9000_0000u32.to_be_bytes()) }
        to.seek(SeekFrom::Start(init.len() as u64)).map_err(bad)?;
        to.write_all(&x).map_err(bad)?;
    }
    Ok("m4a")
}
struct Box4<'a> { kind: &'a [u8], body: &'a [u8], whole: &'a [u8] }
fn n32(b: &[u8], at: usize) -> u32 { b.get(at..at + 4).map_or(0, |b| u32::from_be_bytes(b.try_into().unwrap())) }
fn boxes(b: &[u8]) -> impl Iterator<Item = Box4<'_>> {
    let mut at = 0;
    std::iter::from_fn(move || {
        let rest = b.get(at..).filter(|r| r.len() >= 8)?;
        let (size, head) = match n32(rest, 0) as usize { 1 => ((n32(rest, 8) as usize) << 32 | n32(rest, 12) as usize, 16), 0 => (rest.len(), 8), n => (n, 8) };
        if size < head || size > rest.len() { return None }
        at += size;
        Some(Box4 { kind: &rest[4..8], body: &rest[head..size], whole: &rest[..size] })
    })
}
fn within<'a>(b: &'a [u8], path: &[&[u8; 4]]) -> Option<&'a [u8]> { path.iter().try_fold(b, |b, k| boxes(b).find(|x| x.kind == &k[..]).map(|x| x.body)) }
struct Track { id: u32, scale: u32, each: u32 }
impl Track {
    fn of(init: &[u8]) -> Option<Track> {
        let moov = within(init, &[b"moov"])?;
        if boxes(moov).filter(|x| x.kind == b"trak").count() != 1 { return None }
        let at = |b: &[u8]| n32(b, if b.first() == Some(&1) { 20 } else { 12 });
        let id = at(within(moov, &[b"trak", b"tkhd"])?);
        let each = within(moov, &[b"mvex"]).and_then(|m| boxes(m).find(|x| x.kind == b"trex" && n32(x.body, 4) == id).map(|x| n32(x.body, 12))).unwrap_or(0);
        Some(Track { id, scale: at(within(moov, &[b"trak", b"mdia", b"mdhd"])?), each }).filter(|t| t.scale > 0)
    }
    /// How long what is described there lasts.
    fn ticks(&self, moof: &[u8]) -> u64 {
        boxes(moof).filter(|x| x.kind == b"traf").map(|t| {
            let Some(h) = within(t.body, &[b"tfhd"]).filter(|h| n32(h, 4) == self.id) else { return 0 };
            let f = n32(h, 0);
            let each = if f & 8 != 0 { n32(h, 8 + if f & 1 != 0 { 8 } else { 0 } + if f & 2 != 0 { 4 } else { 0 }) } else { self.each } as u64;
            boxes(t.body).filter(|x| x.kind == b"trun").map(|r| {
                let (f, n) = (n32(r.body, 0), n32(r.body, 4) as usize);
                if f & 0x100 == 0 { return each * n as u64 }
                let from = 8 + if f & 1 != 0 { 4 } else { 0 } + if f & 4 != 0 { 4 } else { 0 };
                let step = [0x100, 0x200, 0x400, 0x800].iter().filter(|b| f & **b != 0).count() * 4;
                (0..n).map(|i| n32(r.body, from + i * step) as u64).sum()
            }).sum()
        }).sum()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::decode::Decoder;
    use bcore::pieces::Kind;
    use std::io::{BufRead, BufReader};
    /// Serves a folder.
    fn serve(dir: std::path::PathBuf) -> String {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let at = format!("http://{}", l.local_addr().unwrap());
        std::thread::spawn(move || for mut c in l.incoming().flatten() {
            let mut r = BufReader::new(c.try_clone().unwrap());
            let (mut first, mut line) = (String::new(), String::new());
            r.read_line(&mut first).unwrap();
            while { line.clear(); r.read_line(&mut line).unwrap() > 2 } {}
            let b = std::fs::read(dir.join(first.split(' ').nth(1).unwrap().trim_start_matches('/'))).unwrap_or_default();
            let _ = write!(c, "HTTP/1.1 {} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", if b.is_empty() { 404 } else { 200 }, b.len());
            let _ = c.write_all(&b);
        });
        at
    }
    fn hz(s: &[f32], rate: u32) -> f32 {
        let l: Vec<f32> = s.chunks(2).map(|f| f[0]).collect();
        l.windows(2).filter(|w| w[0] <= 0.0 && w[1] > 0.0).count() as f32 / (l.len() as f32 / rate as f32)
    }
    /// Eight seconds, each second of another tone.
    fn listen(d: &mut Decoder, what: &str) {
        let (mut all, mut b): (Vec<f32>, Vec<f32>) = (vec![], vec![]);
        while { b.clear(); d.next(&mut b).unwrap() } { all.extend(&b) }
        let long = all.len() as f64 / 2.0 / d.rate as f64;
        assert!((long - 8.0).abs() < 0.12, "{what}: {long} s");
        for (to, tone) in [(5.4, 800.0), (0.3, 300.0), (6.9, 900.0), (2.5, 500.0)] {
            d.seek(to).unwrap();
            let mut s = vec![];
            while s.len() < d.rate as usize / 10 { b.clear(); assert!(d.next(&mut b).unwrap()); s.extend(&b) }
            assert!((hz(&s[..d.rate as usize / 10], d.rate) - tone).abs() < 25.0, "{what} at {to}: {}", hz(&s, d.rate));
        }
    }
    #[test]
    fn pieces_play_and_are_saved() {
        let dir = std::env::temp_dir().join("bitchord-pieces");
        let made = |name: &str, args: &str| {
            let d = dir.join(name.split('/').next().unwrap());
            let _ = std::fs::create_dir_all(&d);
            let src = "aevalsrc=0.4*sin(2*PI*t*(300+100*floor(t))):s=48000:d=8";
            std::process::Command::new("ffmpeg").current_dir(&d).args(["-y", "-v", "error", "-f", "lavfi", "-i", src, "-ac", "2"]).args(args.split_whitespace()).arg(name.split('/').nth(1).unwrap()).status().is_ok_and(|s| s.success())
        };
        let all = [
            ("a/l.m3u8", "-c:a flac -f hls -hls_time 2 -hls_playlist_type vod -hls_segment_type fmp4", Kind::Hls, "flac"),
            ("b/l.m3u8", "-c:a aac -f hls -hls_time 2 -hls_playlist_type vod -hls_segment_type fmp4 -hls_flags single_file", Kind::Hls, "m4a"),
            ("c/l.m3u8", "-c:a aac -f hls -hls_time 2 -hls_playlist_type vod", Kind::Hls, "aac"),
            ("d/l.mpd", "-c:a flac -f dash -seg_duration 2", Kind::Dash, "flac"),
            ("e/l.mpd", "-c:a aac -f dash -seg_duration 2 -use_timeline 0", Kind::Dash, "m4a"),
            ("f/l.mpd", "-c:a libopus -f dash -seg_duration 2 -dash_segment_type mp4", Kind::Dash, "m4a"),
        ];
        let at = serve(dir.clone());
        for (name, args, kind, end) in all {
            if !made(name, args) { eprintln!("no ffmpeg for {name}"); continue }
            let s = Stream { url: format!("{at}/{name}"), pieces: Some(kind), ..Stream::default() };
            let mut d = Decoder::open(&s, Default::default()).unwrap_or_else(|e| panic!("{name}: {e}"));
            assert!((d.seconds.unwrap() - 8.0).abs() < 0.1, "{name}");
            listen(&mut d, name);
            let to = dir.join(format!("saved-{}.{end}", &name[..1]));
            let mut far = 0.0;
            assert_eq!(save(&s, &mut std::fs::File::create(&to).unwrap(), &Default::default(), |k| far = k).unwrap(), end, "{name}");
            assert_eq!(far, 1.0);
            let mut d = Decoder::open(&Stream { url: to.to_string_lossy().into(), ..Stream::default() }, Default::default()).unwrap_or_else(|e| panic!("saved {name}: {e}"));
            assert!(end == "aac" || (d.seconds.unwrap() - 8.0).abs() < 0.1, "saved {name}: {:?}", d.seconds);
            listen(&mut d, &format!("saved {name}"));
            if let Ok(o) = std::process::Command::new("ffprobe").args(["-v", "error", "-show_entries", "format=duration", "-of", "csv=p=0"]).arg(&to).output() {
                let long: f64 = String::from_utf8_lossy(&o.stdout).trim().parse().unwrap();
                assert!(o.stderr.is_empty() && (end == "aac" || (long - 8.0).abs() < 0.1), "saved {name}: {long} {}", String::from_utf8_lossy(&o.stderr));
            }
        }
    }
}
