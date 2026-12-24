//! Finds the pictures in an MP4 file, whole or in fragments.
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sample { pub at: u64, pub size: u32, /** When it is shown, in the track's own units. */ pub time: i64 }
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Track {
    pub width: u32,
    pub height: u32,
    pub scale: u32,
    /// Parameter sets, each led by a start code.
    pub head: Vec<u8>,
    /// How many bytes tell the length of a unit.
    pub length: usize,
    pub samples: Vec<Sample>,
    /// The matrix its colours were made with, when it says.
    pub matrix: Option<u16>,
}
const MOST: u64 = 64 << 20;
/// More pictures than any cover has.
const MANY: usize = 200_000;

fn u16_(b: &[u8], at: usize) -> Option<u32> { Some(u16::from_be_bytes(b.get(at..at + 2)?.try_into().ok()?) as u32) }
fn u32_(b: &[u8], at: usize) -> Option<u32> { Some(u32::from_be_bytes(b.get(at..at + 4)?.try_into().ok()?)) }
fn u64_(b: &[u8], at: usize) -> Option<u64> { Some(u64::from_be_bytes(b.get(at..at + 8)?.try_into().ok()?)) }
/// The boxes right inside `b`.
fn boxes(b: &[u8]) -> impl Iterator<Item = (&[u8], &[u8])> {
    let mut at = 0usize;
    std::iter::from_fn(move || {
        let (size, name) = (u32_(b, at)? as u64, b.get(at + 4..at + 8)?);
        let (head, size) = match size { 1 => (16, u64_(b, at + 8)?), 0 => (8, (b.len() - at) as u64), n => (8, n) };
        let end = at.checked_add(usize::try_from(size).ok()?)?;
        let inside = b.get(at + head..end.min(b.len()))?;
        if size < head as u64 { return None }
        at = end;
        Some((name, inside))
    })
}
fn find<'a>(b: &'a [u8], path: &[&[u8; 4]]) -> Option<&'a [u8]> {
    let mut b = b;
    for p in path { b = boxes(b).find(|x| x.0 == *p)?.1 }
    Some(b)
}
#[derive(Default)]
struct Usual { id: u32, long: u32, size: u32 }

pub fn read(f: &mut File) -> Result<Track, String> {
    let end = f.seek(SeekFrom::End(0)).map_err(|e| e.to_string())?;
    let (mut at, mut track, mut usual, mut from) = (0u64, None::<Track>, Usual::default(), 0i64);
    let load = |f: &mut File, at: u64, n: u64| -> Result<Vec<u8>, String> {
        if n > MOST { return Err("a part of the clip is too big".into()) }
        let mut b = vec![0; n as usize];
        f.seek(SeekFrom::Start(at)).and_then(|_| f.read_exact(&mut b)).map_err(|e| e.to_string())?;
        Ok(b)
    };
    while at + 8 <= end {
        let h = load(f, at, 16.min(end - at))?;
        let (size, name) = (u32_(&h, 0).unwrap() as u64, h[4..8].to_vec());
        let (head, size) = match size { 1 => (16, u64_(&h, 8).ok_or("cut short")?), 0 => (8, end - at), n => (8, n) };
        if size < head { break }
        match &name[..] {
            b"moov" if track.is_none() => {
                let b = load(f, at + head, (size - head).min(end - at - head))?;
                (track, usual) = movie(&b).ok_or("no pictures in the clip")?.into();
            }
            b"moof" => if let Some(t) = &mut track {
                let b = load(f, at + head, (size - head).min(end - at - head))?;
                fragment(&b, at, &usual, &mut from, &mut t.samples);
            }
            _ => {}
        }
        at = at.saturating_add(size);
    }
    let mut t = track.ok_or("no pictures in the clip")?;
    t.samples.retain(|s| s.at + s.size as u64 <= end);
    if t.samples.is_empty() { return Err("the clip is empty".into()) }
    Ok(t)
}
fn movie(b: &[u8]) -> Option<(Option<Track>, Usual)> {
    for (name, trak) in boxes(b) {
        if name != b"trak" || find(trak, &[b"mdia", b"hdlr"]).and_then(|h| h.get(8..12)) != Some(b"vide") { continue }
        let Some(mut t) = pictures(trak) else { continue };
        let head = find(trak, &[b"tkhd"])?;
        let id = u32_(head, if head.first()? == &1 { 20 } else { 12 })?;
        let mut usual = Usual { id, ..Usual::default() };
        if let Some(x) = find(b, &[b"mvex"]).and_then(|m| boxes(m).find(|x| x.0 == b"trex" && u32_(x.1, 4) == Some(id))) {
            (usual.long, usual.size) = (u32_(x.1, 12)?, u32_(x.1, 16)?);
        }
        if t.scale == 0 { t.scale = 1 }
        return Some((Some(t), usual));
    }
    None
}
fn pictures(trak: &[u8]) -> Option<Track> {
    let mdhd = find(trak, &[b"mdia", b"mdhd"])?;
    let table = find(trak, &[b"mdia", b"minf", b"stbl"])?;
    let mut t = Track { scale: u32_(mdhd, if mdhd.first()? == &1 { 20 } else { 12 })?, ..Track::default() };
    let (_, entry) = boxes(find(table, &[b"stsd"])?.get(8..)?).find(|x| [&b"avc1"[..], b"avc3"].contains(&x.0))?;
    (t.width, t.height) = (u16_(entry, 24)?, u16_(entry, 26)?);
    let more = entry.get(78..)?;
    let c = find(more, &[b"avcC"])?;
    t.length = (c.get(4)? & 3) as usize + 1;
    let mut at = 6;
    for more in [false, true] {
        let n = if more { let n = *c.get(at)?; at += 1; n } else { c.get(5)? & 31 };
        for _ in 0..n {
            let long = u16_(c, at)? as usize;
            t.head.extend([0, 0, 0, 1]);
            t.head.extend(c.get(at + 2..at + 2 + long)?);
            at += 2 + long;
        }
    }
    if let Some(x) = find(more, &[b"colr"]).filter(|x| x.starts_with(b"nclx") || x.starts_with(b"nclc")) { t.matrix = u16_(x, 8).map(|m| m as u16) }
    samples(table, &mut t.samples);
    Some(t)
}
fn samples(table: &[u8], out: &mut Vec<Sample>) -> Option<()> {
    let sizes = find(table, &[b"stsz"])?;
    let (same, n) = (u32_(sizes, 4)?, u32_(sizes, 8)? as usize);
    let size = |i: usize| if same > 0 { Some(same) } else { u32_(sizes, 12 + i * 4) };
    let (places, wide) = match find(table, &[b"stco"]) { Some(p) => (p, false), None => (find(table, &[b"co64"])?, true) };
    let runs = find(table, &[b"stsc"])?;
    // How many samples each chunk has, told only where that changes.
    let (chunks, kinds) = (u32_(places, 4)? as usize, u32_(runs, 4)? as usize);
    let mut run = 0;
    let first = out.len();
    'all: for c in 0..chunks {
        while run + 1 < kinds && u32_(runs, 8 + (run + 1) * 12)? as usize <= c + 1 { run += 1 }
        let mut at = if wide { u64_(places, 8 + c * 8)? } else { u32_(places, 8 + c * 4)? as u64 };
        for _ in 0..u32_(runs, 8 + run * 12 + 4)? {
            let i = out.len() - first;
            if i >= n || i > MANY { break 'all }
            let size = size(i)?;
            out.push(Sample { at, size, time: 0 });
            at += size as u64;
        }
    }
    let times = find(table, &[b"stts"])?;
    let (mut i, mut now) = (first, 0i64);
    for r in 0..u32_(times, 4)? as usize {
        let (n, long) = (u32_(times, 8 + r * 8)?, u32_(times, 12 + r * 8)?);
        for _ in 0..n { let Some(s) = out.get_mut(i) else { break }; s.time = now; now += long as i64; i += 1 }
    }
    if let Some(late) = find(table, &[b"ctts"]) {
        let mut i = first;
        for r in 0..u32_(late, 4)? as usize {
            let (n, by) = (u32_(late, 8 + r * 8)?, u32_(late, 12 + r * 8)? as i32);
            for _ in 0..n { let Some(s) = out.get_mut(i) else { break }; s.time += by as i64; i += 1 }
        }
    }
    Some(())
}
fn fragment(moof: &[u8], start: u64, usual: &Usual, now: &mut i64, out: &mut Vec<Sample>) {
    for (_, t) in boxes(moof).filter(|x| x.0 == b"traf") { let _ = traf(t, start, usual, now, out); }
}
fn traf(b: &[u8], start: u64, usual: &Usual, now: &mut i64, out: &mut Vec<Sample>) -> Option<()> {
    let h = find(b, &[b"tfhd"])?;
    let flags = u32_(h, 0)? & 0xff_ffff;
    if u32_(h, 4)? != usual.id { return None }
    let mut at = 8;
    let base = if flags & 1 != 0 { at += 8; u64_(h, at - 8)? } else { start };
    if flags & 2 != 0 { at += 4 }
    let long = if flags & 8 != 0 { at += 4; u32_(h, at - 4)? } else { usual.long };
    let size = if flags & 0x10 != 0 { u32_(h, at)? } else { usual.size };
    if let Some(t) = find(b, &[b"tfdt"]) { *now = if t.first()? == &1 { u64_(t, 4)? as i64 } else { u32_(t, 4)? as i64 } }
    let mut place = base;
    for (_, r) in boxes(b).filter(|x| x.0 == b"trun") {
        let flags = u32_(r, 0)? & 0xff_ffff;
        let n = u32_(r, 4)?;
        let mut at = 8;
        if flags & 1 != 0 { place = base.checked_add_signed(u32_(r, at)? as i32 as i64)?; at += 4 }
        if flags & 4 != 0 { at += 4 }
        for _ in 0..n {
            if out.len() > MANY { return None }
            let mut next = |on: u32| if flags & on != 0 { at += 4; u32_(r, at - 4).map(Some) } else { Some(None) };
            let long = next(0x100)?.unwrap_or(long);
            let size = next(0x200)?.unwrap_or(size);
            next(0x400)?;
            let late = next(0x800)?.unwrap_or(0) as i32;
            out.push(Sample { at: place, size, time: *now + late as i64 });
            place += size as u64;
            *now += long as i64;
        }
    }
    Some(())
}
