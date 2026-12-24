//! Plays the short silent clips that move on covers: reads them, decodes them, and shows each picture in its time.
mod mp4;
use openh264::decoder::{Decoder, DecoderConfig};
use openh264::OpenH264API;
use openh264_sys2::{SBufferInfo, DECODER_OPTION_NUM_OF_FRAMES_REMAINING_IN_BUFFER};
use std::collections::BTreeMap;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// Bigger than this a cover never is.
pub const EDGE: u32 = 540;
/// No picture is on for less than this.
const LEAST: f64 = 0.033;
/// It stops once nobody has asked for it to go on for this long: a cover that isn't looked at needn't move.
const LEFT: Duration = Duration::from_millis(500);

/// Reads a clip one picture after another, made small enough and ready to be drawn.
pub struct Reader {
    file: File,
    track: mp4::Track,
    /// The moments of its pictures, in the order they are shown in.
    times: Vec<i64>,
    dec: Decoder,
    /// The sample to read next.
    next: usize,
    /// How many pictures were shown, or passed over.
    shown: usize,
    over: bool,
    /// Pictures that were read before the ones that come first.
    early: BTreeMap<(i64, usize), Vec<u8>>,
    spare: Vec<Vec<u8>>,
    packet: Vec<u8>,
    small: Small,
}
/// No clip has more pictures waiting for one that comes before them, so then that one is lost.
const EARLY: usize = 8;
impl Reader {
    pub fn open(path: &Path) -> Result<Reader, String> {
        let mut file = File::open(path).map_err(|e| e.to_string())?;
        let track = mp4::read(&mut file)?;
        if track.width == 0 || track.height == 0 { return Err("the clip has no size".into()) }
        let mut times: Vec<i64> = track.samples.iter().map(|s| s.time).collect();
        times.sort_unstable();
        let small = Small::new(track.width, track.height, track.matrix);
        Ok(Reader { file, times, dec: decoder()?, next: 0, shown: 0, over: false, early: BTreeMap::new(), spare: vec![], packet: vec![], small, track })
    }
    pub fn size(&self) -> (u32, u32) { (self.small.w as u32, self.small.h as u32) }
    /// How long the whole of it is, in seconds.
    pub fn long(&self) -> f64 {
        let n = self.times.len();
        let all = (self.times[n - 1] - self.times[0]) as f64 / self.track.scale as f64;
        if n > 1 { all + all / (n - 1) as f64 } else { 1.0 }
    }
    /// The next picture and its moment, or none at the end.
    pub fn next(&mut self) -> Option<(Vec<u8>, f64)> {
        loop {
            if let Some((&(t, i), _)) = self.early.first_key_value() {
                if self.over || self.early.len() > EARLY || self.times.get(self.shown).is_none_or(|n| t <= *n) {
                    self.shown = (self.shown + 1).max(self.times.partition_point(|n| *n <= t));
                    return Some((self.early.remove(&(t, i))?, (t - self.times[0]) as f64 / self.track.scale as f64));
                }
            }
            if self.over { return None }
            let sample = self.track.samples.get(self.next).copied();
            self.next += 1;
            let got = match sample {
                Some(s) => {
                    self.packet.clear();
                    if self.next == 1 { self.packet.extend(&self.track.head) }
                    if unit(&mut self.file, s, self.track.length, &mut self.packet).is_none() { continue }
                    feed(&mut self.dec, Some((&self.packet, self.next)))
                }
                None => { let y = feed(&mut self.dec, None); self.over = y.is_none(); y }
            };
            let Some((y, n)) = got else { continue };
            let Some(t) = n.checked_sub(1).and_then(|n| self.track.samples.get(n)).map(|s| s.time) else { continue };
            let b = self.spare.pop().unwrap_or_default();
            self.early.insert((t, n), self.small.make(&y, b));
        }
    }
    pub fn rewind(&mut self) -> Result<(), String> {
        (self.dec, self.next, self.shown, self.over) = (decoder()?, 0, 0, false);
        self.early.clear();
        Ok(())
    }
    /// Takes back a picture that is no longer needed, to be used again.
    fn give(&mut self, b: Vec<u8>) { if self.spare.len() < 2 { self.spare.push(b) } }
}
fn decoder() -> Result<Decoder, String> { Decoder::with_api_config(OpenH264API::from_source(), DecoderConfig::new()).map_err(|e| e.to_string()) }
/// A picture as it was decoded: how light it is, and its two colours at half the size.
struct Plain<'a> { w: usize, h: usize, wide: (usize, usize), y: &'a [u8], u: &'a [u8], v: &'a [u8] }
/// Gives the decoder a packet and its number, or asks for what it still holds. It gives back a picture and the number
/// of the packet that one came in: not always this one, and not always in the order they are shown in.
fn feed<'a>(d: &'a mut Decoder, packet: Option<(&[u8], usize)>) -> Option<(Plain<'a>, usize)> {
    let mut at = [std::ptr::null_mut::<u8>(); 3];
    // SAFETY: plain numbers and pointers, for which all zeros is a fine beginning.
    let mut info: SBufferInfo = unsafe { std::mem::zeroed() };
    // SAFETY: the decoder is set up, the packet outlives the call, and what it points to stays until the next call,
    // which can't come while the borrow of the decoder lasts.
    unsafe {
        let raw = d.raw_api();
        match packet {
            Some((p, n)) => { info.uiInBsTimeStamp = n as u64; raw.decode_frame_no_delay(p.as_ptr(), p.len() as i32, at.as_mut_ptr(), &mut info); }
            None => {
                let mut left = 0i32;
                raw.get_option(DECODER_OPTION_NUM_OF_FRAMES_REMAINING_IN_BUFFER, (&raw mut left).cast());
                if left <= 0 { return None }
                raw.flush_frame(at.as_mut_ptr(), &mut info);
            }
        }
        if info.iBufferStatus != 1 || at.iter().any(|p| p.is_null()) { return None }
        let b = info.UsrData.sSystemBuffer;
        let (w, h, wide) = (usize::try_from(b.iWidth).ok()?, usize::try_from(b.iHeight).ok()?, (usize::try_from(b.iStride[0]).ok()?, usize::try_from(b.iStride[1]).ok()?));
        if w < 2 || h < 2 || wide.0 < w || wide.1 < w / 2 { return None }
        let part = |p: *mut u8, w: usize, h: usize, wide: usize| std::slice::from_raw_parts(p, wide * (h - 1) + w);
        Some((Plain { w, h, wide, y: part(at[0], w, h, wide.0), u: part(at[1], w / 2, h / 2, wide.1), v: part(at[2], w / 2, h / 2, wide.1) }, info.uiOutYuvTimeStamp as usize))
    }
}
/// Reads a sample, putting start codes where the lengths of its units were.
fn unit(f: &mut File, s: mp4::Sample, length: usize, out: &mut Vec<u8>) -> Option<()> {
    let mut raw = vec![0; s.size as usize];
    f.seek(SeekFrom::Start(s.at)).and_then(|_| f.read_exact(&mut raw)).ok()?;
    let mut at = 0;
    while at + length <= raw.len() {
        let n = raw[at..at + length].iter().fold(0usize, |n, b| n << 8 | *b as usize);
        at += length;
        let u = raw.get(at..at.checked_add(n)?)?;
        out.extend([0, 0, 0, 1]);
        out.extend(u);
        at += n;
    }
    Some(())
}

/// Makes pictures smaller and turns them into blue, green, red and a last byte that is always full.
struct Small { w: usize, h: usize, matrix: Option<u16>, columns: Vec<(u32, u32)>, rows: Vec<(u32, u32)>, from: (usize, usize), sums: Vec<u32> }
impl Small {
    fn new(w: u32, h: u32, matrix: Option<u16>) -> Small {
        let by = (EDGE as f64 / w.max(h) as f64).min(1.0);
        let even = |n: u32| (((n as f64 * by) as usize) / 2 * 2).max(2);
        let mut s = Small { w: even(w), h: even(h), matrix, columns: vec![], rows: vec![], from: (0, 0), sums: vec![] };
        s.fit(w as usize, h as usize);
        s
    }
    fn fit(&mut self, w: usize, h: usize) {
        if self.from == (w, h) { return }
        self.from = (w, h);
        let spans = |n: usize, of: usize| (0..n).map(|i| { let a = i * of / n; (a as u32, ((i + 1) * of / n).max(a + 1) as u32) }).collect();
        (self.columns, self.rows) = (spans(self.w, w), spans(self.h, h));
    }
    fn make(&mut self, p: &Plain, mut out: Vec<u8>) -> Vec<u8> {
        let &Plain { w, h, wide: (sy, sc), y, u, v } = p;
        self.fit(w, h);
        // What it was made with: as said, else as is usual for its size.
        let old = match self.matrix { Some(5 | 6) => true, Some(1) => false, _ => w.max(h) < 720 };
        let (rv, gu, gv, bu) = if old { (409, 100, 208, 516) } else { (459, 55, 136, 541) };
        out.resize(self.w * self.h * 4, 255);
        self.sums.resize(w, 0);
        for (row, &(a, b)) in out.chunks_exact_mut(self.w * 4).zip(&self.rows) {
            let (a, b) = (a as usize, b as usize);
            self.sums.fill(0);
            for l in a..b { for (s, v) in self.sums.iter_mut().zip(&y[l * sy..l * sy + w]) { *s += *v as u32 } }
            let half = (a.midpoint(b) / 2).min(h / 2 - 1) * sc;
            let (cu, cv) = (&u[half..], &v[half..]);
            for (px, &(l, r)) in row.chunks_exact_mut(4).zip(&self.columns) {
                let (l, r) = (l as usize, r as usize);
                let y = (self.sums[l..r].iter().sum::<u32>() / ((r - l) * (b - a)) as u32) as i32;
                let c = (l.midpoint(r) / 2).min(w / 2 - 1);
                let (y, u, v) = (298 * (y - 16) + 128, cu[c] as i32 - 128, cv[c] as i32 - 128);
                px[0] = ((y + bu * u) >> 8).clamp(0, 255) as u8;
                px[1] = ((y - gu * u - gv * v) >> 8).clamp(0, 255) as u8;
                px[2] = ((y + rv * v) >> 8).clamp(0, 255) as u8;
                px[3] = 255;
            }
        }
        out
    }
}

/// One picture of a clip that is playing.
#[derive(Clone)]
pub struct Picture { pub number: u64, pub w: u32, pub h: u32, pub pixels: Arc<Vec<u8>> }
#[derive(Default)]
struct Now { picture: Option<Picture>, going: Option<Instant>, closed: bool, failed: Option<String> }
type Shared = Arc<(Mutex<Now>, Condvar)>;
/// A clip playing over and over on a thread of its own, for as long as this is kept.
pub struct Show { now: Shared }
fn look(s: &Shared) -> MutexGuard<'_, Now> { s.0.lock().unwrap_or_else(|e| e.into_inner()) }
impl Show {
    /// `get` finds the clip, on its own thread. `changed` is called when there is a new picture, or to be told whether to go on.
    pub fn new(get: impl FnOnce() -> Result<Reader, String> + Send + 'static, changed: impl Fn() + Send + 'static) -> Show {
        let now: Shared = Default::default();
        let mine = now.clone();
        let _ = std::thread::Builder::new().name("clip".into()).stack_size(1 << 20).spawn(move || {
            let r = get().and_then(|r| run(r, &mine, &changed));
            if let Err(e) = r { look(&mine).failed = Some(e); changed() }
        });
        Show { now }
    }
    pub fn picture(&self) -> Option<Picture> { look(&self.now).picture.clone() }
    pub fn failed(&self) -> Option<String> { look(&self.now).failed.clone() }
    /// Lets it go on for now, or holds it at the picture it is at. Has to be said again with every picture.
    pub fn go(&self, on: bool) { let mut n = look(&self.now); n.going = on.then(Instant::now); if on { self.now.1.notify_all() } }
}
impl Drop for Show { fn drop(&mut self) { look(&self.now).closed = true; self.now.1.notify_all() } }

fn run(mut r: Reader, shared: &Shared, changed: &dyn Fn()) -> Result<(), String> {
    let ((w, h), long) = (r.size(), r.long());
    let (mut number, mut turn) = (0u64, 0.0);
    // The clip's own beginning, moved along by however long it was held.
    let mut began = Instant::now();
    let mut last = f64::NEG_INFINITY;
    loop {
        let Some((p, at)) = r.next() else {
            if number == 0 { return Err("the clip has no pictures".into()) }
            r.rewind()?;
            turn += long;
            continue;
        };
        let due = turn + at;
        if due - last < LEAST { r.give(p); continue }
        let mut n = look(shared);
        loop {
            if n.closed { return Ok(()) }
            if n.going.is_none_or(|g| g.elapsed() > LEFT) {
                let held = Instant::now();
                if n.going.take().is_some() { drop(n); changed(); n = look(shared); if n.going.is_some() || n.closed { continue } }
                n = shared.1.wait(n).unwrap_or_else(|e| e.into_inner());
                began += held.elapsed();
                continue;
            }
            // The first is shown as soon as it is there.
            if number == 0 { began = Instant::now(); break }
            let wait = due - began.elapsed().as_secs_f64();
            if wait <= 0.0005 { break }
            n = shared.1.wait_timeout(n, Duration::from_secs_f64(wait)).unwrap_or_else(|e| e.into_inner()).0;
        }
        // After falling behind by much it goes on from here rather than hurrying.
        let late = began.elapsed().as_secs_f64() - due;
        if late > 0.25 { began += Duration::from_secs_f64(late) }
        last = due;
        number += 1;
        let old = n.picture.replace(Picture { number, w, h, pixels: Arc::new(p) });
        drop(n);
        if let Some(b) = old.and_then(|o| Arc::try_unwrap(o.pixels).ok()) { r.give(b) }
        changed();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    /// Two seconds of 320 by 240 at 25: bars that go from left to right, as many pixels as its number times four.
    fn clip(name: &str) -> std::path::PathBuf { Path::new(env!("CARGO_MANIFEST_DIR")).join("tests").join(name) }
    fn bar(p: &[u8], w: usize) -> usize { p[w * 4 * 100..w * 4 * 101].chunks(4).filter(|c| c[0] > 128).count() }
    #[test]
    fn every_picture_in_order() {
        for name in ["whole.mp4", "parts.mp4"] {
            let mut r = Reader::open(&clip(name)).unwrap();
            assert_eq!(r.size(), (320, 240));
            assert!((r.long() - 2.0).abs() < 0.01, "{name} {}", r.long());
            for turn in 0..2 {
                for i in 0..50 {
                    let (p, at) = r.next().unwrap_or_else(|| panic!("{name}: {turn} ends at {i}"));
                    assert!((at - i as f64 / 25.0).abs() < 0.001, "{name} {i} {at}");
                    let n = bar(&p, 320);
                    assert!(n.abs_diff(i * 4) <= 2, "{name} {i} {n}");
                }
                assert!(r.next().is_none());
                r.rewind().unwrap();
            }
        }
    }
    #[test]
    fn made_small() {
        assert_eq!(Small::new(720, 1280, None).w, 302);
        assert_eq!((Small::new(1280, 1280, None).h, Small::new(200, 100, None).w), (540, 200));
    }
    #[test]
    fn not_a_clip() {
        let p = std::env::temp_dir().join(format!("bitchord-clip-{}", std::process::id()));
        for b in [&b""[..], b"hello there, this is no film", &[0, 0, 0, 0, b'm', b'o', b'o', b'v', 0, 0, 0, 9]] {
            std::fs::write(&p, b).unwrap();
            assert!(Reader::open(&p).is_err());
        }
        let _ = std::fs::remove_file(p);
    }
    #[test]
    fn plays_and_holds() {
        let s = Show::new(|| Reader::open(&clip("whole.mp4")), || {});
        std::thread::sleep(Duration::from_millis(150));
        assert!(s.picture().is_none());
        s.go(true);
        std::thread::sleep(Duration::from_millis(500));
        s.go(false);
        std::thread::sleep(Duration::from_millis(60));
        let a = s.picture().unwrap().number;
        assert!((7..=14).contains(&a), "{a}");
        std::thread::sleep(Duration::from_millis(200));
        assert_eq!(s.picture().unwrap().number, a);
        s.go(true);
        std::thread::sleep(Duration::from_millis(200));
        let b = s.picture().unwrap().number;
        assert!((a + 2..=a + 7).contains(&b), "{a} {b}");
    }
    #[test]
    fn stops_when_left() {
        let calls = Arc::new(std::sync::atomic::AtomicU32::new(0));
        let mine = calls.clone();
        let s = Show::new(|| Reader::open(&clip("whole.mp4")), move || { mine.fetch_add(1, std::sync::atomic::Ordering::Relaxed); });
        s.go(true);
        std::thread::sleep(Duration::from_millis(1000));
        let (n, asked) = (s.picture().unwrap().number, calls.load(std::sync::atomic::Ordering::Relaxed));
        assert!((8..=15).contains(&n), "{n}");
        assert_eq!(asked as u64, n + 1);
        s.go(true);
        std::thread::sleep(Duration::from_millis(200));
        assert!(s.picture().unwrap().number > n);
    }
}
