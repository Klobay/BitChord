//! What moves behind the tall player: the colours of its picture, softened until only they are left.
use crate::art;
use crate::state::State;
use bcore::model::*;
use bcore::palette::{from_hsl, to_hsl, Rgb};
use kit::sk::{self, canvas::SrcRectConstraint, FilterMode, Image, MipmapMode, Rect, SamplingOptions};
use kit::*;

const GRID: usize = 6;
const SIDE: usize = 32;
const FADE: f32 = 900.0;
/// How often a clip is asked for its colours.
const LOOK: f64 = 3.0;

/// The colours behind the player, and where they were taken from.
pub struct Mesh {
    known: Vec<(String, Option<Image>)>,
    asked: (String, u32, f64),
    /// What a clip gave: the clip, the number of its last look, and the colours.
    clip: (u64, f64, Option<Image>),
    shown: Option<Image>,
    coming: Option<Image>,
    fade: Anim,
    /// Down to where the first line of colours is stretched, px.
    seam: Anim,
    song: String,
    slots: [Color; 5],
    from: [Color; 5],
    to: [Color; 5],
    faded: Anim,
    turn: Anim,
}
impl Default for Mesh {
    fn default() -> Mesh {
        let (a, c) = (Anim::new(0.0), art::slots(&[]));
        Mesh { known: vec![], asked: Default::default(), clip: Default::default(), shown: None, coming: None, fade: a, seam: a, song: String::new(), slots: c, from: c, to: c, faded: Anim::new(1.0), turn: a }
    }
}
fn same(a: &Option<Image>, b: &Option<Image>) -> bool { a.as_ref().map(|i| i.unique_id()) == b.as_ref().map(|i| i.unique_id()) }

/// The colours of the song's picture, or of its clip once that plays, with the seam at `seam` px.
pub fn backdrop(st: &mut State, ui: &mut Ui, song: &Song, clip: Option<(u64, &Image)>, seam: f32, look: bool) {
    let url = song.art(PLAYER_ART);
    let seed = hash_of(song.thumb.as_deref().unwrap_or(""));
    ask(st, ui, &url, seed);
    let still = ui.still;
    let now = ui.now;
    let x = &mut st.full.mesh;
    if let Some((of, image)) = clip.filter(|_| look) {
        if x.clip.0 != of { x.clip = (of, f64::NEG_INFINITY, None) }
        if now - x.clip.1 >= LOOK {
            x.clip.1 = now;
            if let Some(found) = of_frame(image, seed) { x.clip.2 = Some(found) }
        }
        ui.at_time(x.clip.1 + LOOK);
    }
    let known = x.known.iter().find(|k| k.0 == url);
    let want = x.clip.2.clone().filter(|_| clip.is_some_and(|c| c.0 == x.clip.0)).or_else(|| known.and_then(|k| k.1.clone()));
    // Until the next colours are there the last ones stay.
    if want.is_some() || known.is_some() {
        let goal = if x.coming.is_some() { &x.coming } else { &x.shown };
        if !same(goal, &want) {
            if let Some(c) = x.coming.take() { x.shown = Some(c) }
            if x.shown.is_none() || still || want.is_none() { x.shown = want } else {
                x.coming = want;
                x.fade.snap(0.0);
                x.fade.launch(1.0, 0.0, tween(FADE), now);
            }
        }
    }
    let part = ui.run(&mut x.fade);
    if x.coming.is_some() && !x.fade.running { x.shown = x.coming.take() }
    if x.seam.value == 0.0 || seam == 0.0 || still { x.seam.snap(seam) } else { x.seam.to(seam, tween(320.0), now) }
    let seam = ui.run(&mut x.seam);
    let (shown, coming) = (x.shown.clone(), x.coming.clone().map(|c| (c, part)));
    let keep = if coming.is_none() && !x.seam.running { hash((shown.as_ref().map(|i| i.unique_id()), seam.to_bits(), "mesh")) } else { 0 };
    ui.space(m().fill().layer(Layer { keep, ..Layer::default() }).draw(move |d| {
        d.c.draw_rect(d.rect(), &fill(rgb(0x121212)));
        if let Some(i) = &shown { draw(d, i, seam, 1.0) }
        if let Some((i, a)) = &coming { draw(d, i, seam, *a) }
        d.c.draw_rect(d.rect(), &vertical(&[BLACK.a(0.06), BLACK.a(0.30)]).paint(d.w, d.h, d.dp));
    }));
}
fn draw(d: &D, i: &Image, seam: f32, alpha: f32) {
    let seam = seam.clamp(0.0, d.h).round();
    let mut p = fill(WHITE);
    p.set_alpha_f(alpha);
    p.set_anti_alias(false);
    let soft = SamplingOptions::new(FilterMode::Linear, MipmapMode::None);
    let (w, h) = (i.width() as f32, i.height() as f32);
    if seam > 0.5 { d.c.draw_image_rect_with_sampling_options(i, Some((&Rect::new(0.0, 0.0, w, 1.0), SrcRectConstraint::Strict)), Rect::new(0.0, 0.0, d.w, seam), soft, &p); }
    d.c.draw_image_rect_with_sampling_options(i, Some((&Rect::new(0.0, 0.0, w, h), SrcRectConstraint::Strict)), Rect::new(0.0, seam, d.w, d.h), soft, &p);
}
fn ask(st: &mut State, ui: &mut Ui, url: &str, seed: i32) {
    let x = &mut st.full.mesh;
    if url.is_empty() || x.known.iter().any(|k| k.0 == url && k.1.is_some()) { return }
    let (of, tries, at) = &x.asked;
    if of == url && (*tries >= 4 || ui.now < *at) { if *tries < 4 { ui.at_time(*at) } return }
    x.asked = (url.into(), if of == url { tries + 1 } else { 1 }, ui.now + 1.5);
    let key = url.to_string();
    st.tasks.run(move || {
        let found = crate::net::picture(&key).and_then(|b| decode(&b, 120)).and_then(|p| of_pixels(&p.data, p.w as usize, p.h as usize, seed));
        (key, found)
    }, |st, (key, found)| {
        let k = &mut st.full.mesh.known;
        k.retain(|k| k.0 != key);
        k.push((key, found.and_then(image_of)));
        if k.len() > 64 { k.remove(0); }
    });
}
/// As a JVM hashes a line of text, which is what the colours are shuffled by.
fn hash_of(s: &str) -> i32 { s.encode_utf16().fold(0i32, |h, c| h.wrapping_mul(31).wrapping_add(c as i32)) }

fn image_of(px: Vec<Rgb>) -> Option<Image> {
    let bytes: Vec<u8> = px.iter().flat_map(|c| [(c >> 16) as u8, (c >> 8) as u8, *c as u8, 255]).collect();
    let info = sk::ImageInfo::new((SIDE as i32, SIDE as i32), sk::ColorType::RGBA8888, sk::AlphaType::Opaque, None);
    sk::images::raster_from_data(&info, sk::Data::new_copy(&bytes), SIDE * 4)
}
fn of_frame(i: &Image, seed: i32) -> Option<Image> {
    let k = 128.0 / i.width().max(i.height()).max(1) as f32;
    let (w, h) = (((i.width() as f32 * k) as i32).max(1), ((i.height() as f32 * k) as i32).max(1));
    let info = sk::ImageInfo::new((w, h), sk::ColorType::RGBA8888, sk::AlphaType::Opaque, None);
    let mut s = sk::surfaces::raster(&info, None, None)?;
    s.canvas().draw_image_rect_with_sampling_options(i, None, Rect::from_iwh(w, h), SamplingOptions::new(FilterMode::Linear, MipmapMode::None), &fill(WHITE));
    let mut data = vec![0u8; (w * h * 4) as usize];
    if !s.read_pixels(&info, &mut data, w as usize * 4, (0, 0)) { return None }
    let light = data.chunks_exact(4).map(|c| c[0] as f32 * 0.2126 + c[1] as f32 * 0.7152 + c[2] as f32 * 0.0722).sum::<f32>() / (w * h) as f32;
    if light < 12.0 { return None }
    image_of(of_pixels(&data, w as usize, h as usize, seed)?)
}

/// The grid of colours of a picture, upside down so that its foot meets the picture's own, and shuffled
/// sideways below that line.
fn of_pixels(rgba: &[u8], w: usize, h: usize, seed: i32) -> Option<Vec<Rgb>> {
    if w == 0 || h == 0 || rgba.len() < w * h * 4 { return None }
    let (cols, rows) = (GRID.min(w), GRID.min(h));
    let mut sums = vec![[0u64; 4]; cols * rows];
    for y in 0..h {
        let base = (h - 1 - y) * rows / h * cols;
        for x in 0..w {
            let s = &mut sums[base + x * cols / w];
            let p = &rgba[(y * w + x) * 4..];
            for k in 0..3 { s[k] += p[k] as u64 }
            s[3] += 1;
        }
    }
    let grid: Vec<Rgb> = sums.iter().map(|s| {
        let n = s[3].max(1);
        let [h, s, l] = to_hsl(0xff00_0000 | ((s[0] / n) << 16 | (s[1] / n) << 8 | s[2] / n) as u32);
        from_hsl([h, (s * 1.12).min(1.0), l.max(0.045)])
    }).collect();
    let mut out = grid.clone();
    if rows > 1 {
        let mut r = Shuffle::new(seed);
        let (mirror, shift) = (r.next() < 0, r.below(cols as i32) as usize);
        for y in 1..rows { for x in 0..cols {
            let from = if mirror { cols - 1 - x } else { x };
            out[y * cols + x] = grid[y * cols + (from + shift) % cols];
        } }
    }
    let mut big = vec![0; SIDE * SIDE];
    let at = |t: usize, n: usize| {
        let f = (t as f32 + 0.5) / SIDE as f32 * n as f32 - 0.5;
        let a = (f.floor().max(0.0) as usize).min(n - 1);
        let k = (f - a as f32).clamp(0.0, 1.0);
        (a, (a + 1).min(n - 1), k * k * (3.0 - 2.0 * k))
    };
    for ty in 0..SIDE { for tx in 0..SIDE {
        let ((y0, y1, wy), (x0, x1, wx)) = (at(ty, rows), at(tx, cols));
        big[ty * SIDE + tx] = mix(mix(out[y0 * cols + x0], out[y0 * cols + x1], wx), mix(out[y1 * cols + x0], out[y1 * cols + x1], wx), wy);
    } }
    for _ in 0..3 { big = blur(&big, true); big = blur(&big, false) }
    Some(big)
}
fn mix(a: Rgb, b: Rgb, t: f32) -> Rgb {
    let f = |s: u32| { let (a, b) = ((a >> s & 255) as f32, (b >> s & 255) as f32); ((a + (b - a) * t).round().clamp(0.0, 255.0) as u32) << s };
    0xff00_0000 | f(16) | f(8) | f(0)
}
fn blur(px: &[Rgb], along: bool) -> Vec<Rgb> {
    let get = |fixed: usize, i: i32| { let i = i.clamp(0, SIDE as i32 - 1) as usize; if along { px[fixed * SIDE + i] } else { px[i * SIDE + fixed] } };
    let mut out = vec![0; px.len()];
    for f in 0..SIDE { for i in 0..SIDE {
        let c = [-1, 0, 1].map(|o| get(f, i as i32 + o));
        let sum = |s: u32| ((c.iter().map(|c| c >> s & 255).sum::<u32>() + 1) / 3) << s;
        out[if along { f * SIDE + i } else { i * SIDE + f }] = 0xff00_0000 | sum(16) | sum(8) | sum(0);
    } }
    out
}
/// The random numbers Kotlin gives for a seed, so that a cover is shuffled the way it is on the phone.
struct Shuffle([i32; 5], i32);
impl Shuffle {
    fn new(seed: i32) -> Shuffle {
        let high = seed >> 31;
        let mut s = Shuffle([seed, high, 0, 0, !seed], (seed << 10) ^ ((high as u32) >> 4) as i32);
        for _ in 0..64 { s.next(); }
        s
    }
    fn next(&mut self) -> i32 {
        let [x, y, z, w, v] = self.0;
        let t = x ^ ((x as u32) >> 2) as i32;
        let t = t ^ (t << 1) ^ v ^ (v << 4);
        self.0 = [y, z, w, v, t];
        self.1 = self.1.wrapping_add(362_437);
        t.wrapping_add(self.1)
    }
    fn below(&mut self, n: i32) -> i32 {
        if n & n.wrapping_neg() == n { let bits = 31 - n.leading_zeros(); return if bits == 0 { self.next(); 0 } else { ((self.next() as u32) >> (32 - bits)) as i32 } }
        loop {
            let bits = ((self.next() as u32) >> 1) as i32;
            let v = bits % n;
            if bits.wrapping_sub(v).wrapping_add(n - 1) >= 0 { return v }
        }
    }
}

/// Four spots of the picture's colours that move on a little with every song.
pub fn legacy(st: &mut State, ui: &mut Ui, song: &Song) {
    let found = st.look(&song.art(PLAYER_ART)).map(|l| l.mesh);
    let (now, still) = (ui.now, ui.still);
    let x = &mut st.full.mesh;
    let to = found.map(|c| art::slots(&c)).unwrap_or(x.to);
    if x.to != to {
        (x.from, x.to) = (x.slots, to);
        if still { x.faded.snap(1.0) } else { x.faded.snap(0.0); x.faded.launch(1.0, 0.0, tween(1400.0), now) }
    }
    let t = ui.run(&mut x.faded);
    x.slots = std::array::from_fn(|i| x.from[i].mix(x.to[i], t));
    if x.song != song.id {
        let first = std::mem::replace(&mut x.song, song.id.clone()).is_empty();
        if !first { let to = x.turn.target + 0.45 * std::f32::consts::PI; if still { x.turn.snap(to) } else { x.turn.launch(to, 0.0, tween(8000.0), now) } }
    }
    let turn = ui.run(&mut x.turn);
    let slots = x.slots;
    let keep = if x.turn.running || x.faded.running { 0 } else { hash((slots.map(art::hex), turn.to_bits())) };
    ui.space(m().fill().layer(Layer { keep, ..Layer::default() }).draw(move |d| art::draw_mesh(d, &slots, turn)));
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn shuffles_as_the_phone_does() {
        assert_eq!(hash_of("hello"), 99162322);
        // What kotlin.random.Random gives: nextInt() three times, nextInt(6) twice, nextInt(4), nextBoolean().
        for (seed, want, flag) in [(42, [972016666, 1740578880, -408207414, 2, 1, 0], true), (-7, [493578350, -2123338769, -1218139981, 1, 5, 2], false)] {
            let mut r = Shuffle::new(seed);
            assert_eq!([r.next(), r.next(), r.next(), r.below(6), r.below(6), r.below(4)], want);
            assert_eq!(r.next() < 0, flag);
        }
    }
    #[test]
    fn colours_come_upside_down() {
        let (w, h) = (12, 12);
        let px: Vec<u8> = (0..w * h).flat_map(|i| if i / w < 6 { [200, 0, 0, 255] } else { [0, 0, 200, 255] }).collect();
        let m = of_pixels(&px, w, h, 7).unwrap();
        assert!(m[0] & 255 > 150 && m[0] >> 16 & 255 < 40);
        assert!(m[SIDE * SIDE - 1] >> 16 & 255 > 150);
    }
}
