//! Pictures: fetched and decoded away from the window's thread, no larger than they are shown, and
//! dropped once a set amount of memory is full of them.
use skia_safe::{images, AlphaType, ColorType, Data, FilterMode, Image, ImageInfo, MipmapMode, Rect, SamplingOptions};
use std::collections::{HashMap, HashSet};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Condvar, Mutex};

/// Gives the bytes behind an address.
pub type Fetch = Arc<dyn Fn(&str) -> Option<Vec<u8>> + Send + Sync>;
pub type Wake = Arc<dyn Fn() + Send + Sync>;

pub struct Pixels {
    pub w: i32,
    pub h: i32,
    pub data: Vec<u8>,
}
#[derive(Clone, PartialEq, Eq, Hash)]
struct Want {
    url: String,
    side: i32,
}
struct Held {
    image: Option<Image>,
    bytes: usize,
    used: f64,
    failed: f64,
}
type Queue = Arc<(Mutex<Vec<Want>>, Condvar)>;
pub struct Images {
    held: HashMap<Want, Held>,
    asked: HashSet<Want>,
    queue: Queue,
    done: Receiver<(Want, Option<Image>)>,
    ready: Arc<std::sync::atomic::AtomicUsize>,
    now: f64,
    pub limit: usize,
    /// Moves a decoded picture to the graphics card.
    pub upload: Option<Box<dyn Fn(&Image) -> Option<Image>>>,
}
const SIDES: [i32; 10] = [64, 96, 144, 224, 320, 480, 640, 960, 1440, 2160];
const RETRY: f64 = 20.0;
/// How much is moved to the graphics card with one frame. What is more waits for the next, so that no frame is late.
const AT_ONCE: usize = 3 << 20;

impl Images {
    pub fn new(fetch: Fetch, wake: Wake, workers: usize) -> Images {
        let queue: Queue = Default::default();
        let (tx, done) = channel();
        let ready: Arc<std::sync::atomic::AtomicUsize> = Default::default();
        for i in 0..workers {
            let (queue, tx, fetch, wake) = (queue.clone(), tx.clone(), fetch.clone(), wake.clone());
            let ready = ready.clone();
            std::thread::Builder::new().name(format!("images-{i}")).stack_size(1 << 20).spawn(move || work(queue, tx, fetch, wake, ready)).ok();
        }
        Images { held: HashMap::new(), asked: HashSet::new(), queue, done, ready, now: 0.0, limit: 24 << 20, upload: None }
    }
    pub fn none() -> Images {
        Images::new(Arc::new(|_| None), Arc::new(|| ()), 0)
    }
    /// The picture, big enough to show at `px` pixels, if it is here; if not it is sent for, and what is
    /// here in another size stands in.
    pub fn get(&mut self, url: &str, px: f32) -> Option<Image> {
        if url.is_empty() {
            return None;
        }
        let side = SIDES.iter().copied().find(|s| *s as f32 >= px * 0.95).unwrap_or(SIDES[SIDES.len() - 1]);
        let want = Want { url: url.into(), side };
        if let Some(h) = self.held.get_mut(&want) {
            h.used = self.now;
            if h.image.is_some() {
                return h.image.clone();
            }
            if self.now - h.failed < RETRY {
                return None;
            }
        }
        let nearest = SIDES.iter().rev().filter(|s| **s != side)
            .find_map(|s| self.held.get(&Want { url: url.into(), side: *s }).and_then(|h| h.image.clone()));
        if self.asked.insert(want.clone()) {
            self.queue.0.lock().unwrap_or_else(|e| e.into_inner()).push(want);
            self.queue.1.notify_one();
        }
        nearest
    }
    pub fn failed(&self, url: &str) -> bool {
        self.held.iter().any(|(w, h)| w.url == url && h.image.is_none())
    }
    /// Whether something finished since it was last asked.
    pub fn waiting(&self) -> bool {
        self.ready.swap(0, std::sync::atomic::Ordering::Relaxed) > 0
    }
    /// Takes in what the workers finished, as much as goes with one frame; true if there may be more.
    pub fn collect(&mut self, now: f64) -> bool {
        self.now = now;
        let mut room = AT_ONCE;
        while let Ok((want, mut image)) = self.done.try_recv() {
            self.asked.remove(&want);
            let bytes = image.as_ref().map_or(0, |i| i.width() as usize * i.height() as usize * 4);
            if let (Some(up), Some(i)) = (&self.upload, &image) {
                image = up(i).or(image);
            }
            self.held.insert(want, Held { image, bytes, used: now, failed: now });
            room = room.saturating_sub(bytes);
            if room == 0 { return true }
        }
        false
    }
    pub fn sweep(&mut self, now: f64) {
        self.now = now;
        let mut total: usize = self.held.values().map(|h| h.bytes).sum();
        if total <= self.limit {
            return;
        }
        let mut old: Vec<(f64, Want, usize)> = self.held.iter().filter(|(_, h)| now - h.used > 0.5).map(|(w, h)| (h.used, w.clone(), h.bytes)).collect();
        old.sort_by(|a, b| a.0.total_cmp(&b.0));
        for (_, want, bytes) in old {
            if total <= self.limit * 3 / 4 {
                break;
            }
            self.held.remove(&want);
            total -= bytes;
        }
    }
    pub fn holds(&self) -> String { format!("{} ({} MB)", self.held.len(), self.held.values().map(|h| h.bytes).sum::<usize>() >> 20) }
    /// Lets go of every picture, as when the window is put away.
    pub fn clear(&mut self) {
        self.held.clear();
    }
}
pub fn to_image(p: Pixels) -> Option<Image> {
    let info = ImageInfo::new((p.w, p.h), ColorType::RGBA8888, AlphaType::Premul, None);
    images::raster_from_data(&info, Data::new_copy(&p.data), p.w as usize * 4)
}
fn work(queue: Queue, tx: Sender<(Want, Option<Image>)>, fetch: Fetch, wake: Wake, ready: Arc<std::sync::atomic::AtomicUsize>) {
    loop {
        let want = {
            let mut q = queue.0.lock().unwrap_or_else(|e| e.into_inner());
            loop {
                // The newest first: that is what is on screen now.
                if let Some(w) = q.pop() { break w }
                q = queue.1.wait(q).unwrap_or_else(|e| e.into_inner());
            }
        };
        let out = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| match soft(&want.url) {
            Some((side, sigma, top, url)) => fetch(url).and_then(|b| shrunk(b, side, true)).and_then(|p| blurred(p, sigma, top)),
            None => fetch(&want.url).and_then(|b| shrunk(b, want.side, true)),
        })).unwrap_or(None);
        // Its smaller versions are made here too: the window's thread only passes them on.
        let out = out.map(|i| i.with_default_mipmaps().unwrap_or(i));
        if tx.send((want, out)).is_err() {
            return;
        }
        ready.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        wake();
    }
}
/// The address of a picture shown out of focus: shrunk to `side`, cut above `top` (a share of its height), blurred.
pub fn soft_url(url: &str, side: i32, sigma: f32, top: f32) -> String {
    if url.is_empty() { String::new() } else { format!("soft:{side}:{sigma}:{top}:{url}") }
}
fn soft(url: &str) -> Option<(i32, f32, f32, &str)> {
    let mut p = url.strip_prefix("soft:")?.splitn(4, ':');
    Some((p.next()?.parse().ok()?, p.next()?.parse().ok()?, p.next()?.parse().ok()?, p.next()?))
}
fn blurred(p: Image, sigma: f32, top: f32) -> Option<Image> {
    let cut = (p.height() as f32 * top) as i32;
    let (w, h) = (p.width(), p.height() - cut);
    let part = p.make_subset(None, skia_safe::IRect::from_xywh(0, cut, w, h), Default::default())?;
    let mut surface = skia_safe::surfaces::raster(&info(w, h), None, None)?;
    let mut paint = skia_safe::Paint::default();
    paint.set_image_filter(skia_safe::image_filters::blur((sigma, sigma), skia_safe::TileMode::Clamp, None, Rect::from_iwh(w, h)));
    surface.canvas().draw_image(&part, (0, 0), Some(&paint));
    Some(surface.image_snapshot())
}
fn info(w: i32, h: i32) -> ImageInfo { ImageInfo::new((w, h), ColorType::RGBA8888, AlphaType::Premul, None) }
/// Decodes a picture so that its shorter side is at most `side`.
pub fn decode(bytes: &[u8], side: i32) -> Option<Pixels> { pixels(shrunk(bytes.to_vec(), side, true)?) }
/// The same, picking pixels out instead of mixing them, for reading colours.
pub fn decode_rough(bytes: &[u8], side: i32) -> Option<Pixels> { pixels(shrunk(bytes.to_vec(), side, false)?) }
fn pixels(i: Image) -> Option<Pixels> {
    let (w, h) = (i.width(), i.height());
    let mut data = vec![0u8; w as usize * h as usize * 4];
    i.read_pixels(&info(w, h), &mut data, w as usize * 4, (0, 0), skia_safe::image::CachingHint::Disallow).then_some(Pixels { w, h, data })
}
fn shrunk(bytes: Vec<u8>, side: i32, smooth: bool) -> Option<Image> {
    let data = Data::new_copy(&bytes);
    drop(bytes);
    let image = match if smooth { reduced(&data, side) } else { None }.or_else(|| Image::from_encoded(data.clone())?.make_raster_image(None, None)) {
        Some(i) => i,
        None => {
            let p = image::load_from_memory(&data).ok()?.into_rgba8();
            let (w, h) = p.dimensions();
            let mut data = p.into_raw();
            for px in data.chunks_exact_mut(4) {
                let a = px[3] as u32;
                if a < 255 { for c in &mut px[..3] { *c = (*c as u32 * a / 255) as u8 } }
            }
            to_image(Pixels { w: w as i32, h: h as i32, data })?
        }
    };
    let (iw, ih) = (image.width(), image.height());
    let scale = (side as f32 / iw.min(ih) as f32).min(1.0);
    let (w, h) = (((iw as f32 * scale).round() as i32).max(1), ((ih as f32 * scale).round() as i32).max(1));
    let mut surface = skia_safe::surfaces::raster(&info(w, h), None, None)?;
    // Halving through mipmaps keeps small covers from shimmering.
    let sampling = if scale < 1.0 && smooth { SamplingOptions::new(FilterMode::Linear, MipmapMode::Linear) } else { SamplingOptions::default() };
    let image = if scale < 1.0 && smooth { image.with_default_mipmaps().unwrap_or(image) } else { image };
    surface.canvas().draw_image_rect_with_sampling_options(&image, None, Rect::from_iwh(w, h), sampling, &skia_safe::Paint::default());
    Some(surface.image_snapshot())
}
/// A picture much larger than it is needed, decoded at a half, a quarter or an eighth, still at least twice as
/// large as asked for. Covers inside files can be thousands of pixels wide.
fn reduced(data: &Data, side: i32) -> Option<Image> {
    let mut codec = skia_safe::Codec::from_data(data.clone())?;
    let full = codec.dimensions();
    let least = full.width.min(full.height);
    if least < side * 4 || codec.origin() != skia_safe::EncodedOrigin::TopLeft { return None }
    let share = [8, 4, 2].into_iter().find(|n| least / n >= side * 2)?;
    let size = codec.get_scaled_dimensions(1.0 / share as f32);
    if size == full || size.width.min(size.height) < side * 2 { return None }
    codec.get_image(info(size.width, size.height), None).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    fn photo(w: i32, h: i32) -> Vec<u8> {
        let mut s = skia_safe::surfaces::raster(&info(w, h), None, None).unwrap();
        s.canvas().clear(skia_safe::Color::from_rgb(200, 40, 40));
        let mut p = skia_safe::Paint::default();
        p.set_color(skia_safe::Color::from_rgb(30, 60, 220));
        s.canvas().draw_rect(Rect::from_iwh(w / 2, h), &p);
        s.image_snapshot().encode(None, skia_safe::EncodedImageFormat::JPEG, 95).unwrap().as_bytes().to_vec()
    }
    #[test]
    fn large_pictures_come_out_as_small_ones_do() {
        let big = photo(2400, 1600);
        assert!(reduced(&Data::new_copy(&big), 100).is_some_and(|i| i.height() == 200));
        assert!(reduced(&Data::new_copy(&big), 640).is_none());
        let p = decode(&big, 100).unwrap();
        assert_eq!((p.w, p.h), (150, 100));
        let at = |x: usize, y: usize| &p.data[(y * 150 + x) * 4..][..3];
        assert!(at(20, 50)[2] > 200 && at(130, 50)[0] > 180 && at(130, 50)[2] < 60, "{:?} {:?}", at(20, 50), at(130, 50));
        let soft = blurred(shrunk(big, 100, true).unwrap(), 4.0, 0.25).unwrap();
        assert_eq!((soft.width(), soft.height()), (150, 75));
    }
    #[test]
    fn only_so_much_comes_in_with_a_frame() {
        let one = photo(1000, 1000);
        let mut images = Images::new(Arc::new(move |_| Some(one.clone())), Arc::new(|| ()), 2);
        for i in 0..4 { assert!(images.get(&format!("{i}"), 960.0).is_none()) }
        let end = std::time::Instant::now() + std::time::Duration::from_secs(20);
        while images.ready.load(std::sync::atomic::Ordering::Relaxed) < 4 { assert!(std::time::Instant::now() < end); std::thread::yield_now() }
        assert!(images.collect(1.0) && images.held.len() == 1);
        while images.collect(1.0) {}
        assert!(images.held.len() == 4 && images.get("2", 960.0).unwrap().has_mipmaps());
    }
}
