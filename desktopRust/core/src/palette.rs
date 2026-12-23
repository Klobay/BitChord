//! Colours taken from artwork.
pub type Rgb = u32;

pub fn to_hsl(c: Rgb) -> [f32; 3] {
    let [r, g, b] = [(c >> 16 & 255) as f32 / 255., (c >> 8 & 255) as f32 / 255., (c & 255) as f32 / 255.];
    let (max, min) = (r.max(g).max(b), r.min(g).min(b));
    let d = max - min;
    let l = (max + min) / 2.;
    if d == 0. { return [0., 0., l] }
    let h = if max == r { ((g - b) / d) % 6. } else if max == g { (b - r) / d + 2. } else { (r - g) / d + 4. };
    [(h * 60.).rem_euclid(360.), (d / (1. - (2. * l - 1.).abs())).clamp(0., 1.), l.clamp(0., 1.)]
}
pub fn from_hsl([h, s, l]: [f32; 3]) -> Rgb {
    let c = (1. - (2. * l - 1.).abs()) * s;
    let m = l - 0.5 * c;
    let x = c * (1. - ((h / 60. % 2.) - 1.).abs());
    let (r, g, b) = match h as i32 / 60 { 0 => (c, x, 0.), 1 => (x, c, 0.), 2 => (0., c, x), 3 => (0., x, c), 4 => (x, 0., c), _ => (c, 0., x) };
    let f = |v: f32| (255. * (v + m)).round().clamp(0., 255.) as u32;
    0xff00_0000 | f(r) << 16 | f(g) << 8 | f(b)
}
pub fn luminance(c: Rgb) -> f32 {
    let f = |v: u32| { let s = (v & 255) as f32 / 255.; if s <= 0.04045 { s / 12.92 } else { ((s + 0.055) / 1.055).powf(2.4) } };
    0.2126 * f(c >> 16) + 0.7152 * f(c >> 8) + 0.0722 * f(c)
}

const fn q(c: usize) -> [usize; 3] { [c >> 10 & 31, c >> 5 & 31, c & 31] }
fn full(q: [usize; 3]) -> Rgb { 0xff00_0000 | (q[0] << 19 | q[1] << 11 | q[2] << 3) as u32 }
/// Black, white and skin tones, which say little about a cover.
fn dull(c: Rgb) -> bool {
    let h = to_hsl(c);
    h[2] <= 0.05 || h[2] >= 0.95 || ((10. ..=37.).contains(&h[0]) && h[1] <= 0.82)
}
struct Cube { at: Vec<usize>, size: i64, longest: usize, count: usize }
impl Cube {
    fn new(at: Vec<usize>, hist: &[usize]) -> Cube {
        let (mut lo, mut hi, mut count) = ([31; 3], [0; 3], 0);
        for &c in &at { count += hist[c]; for (i, v) in q(c).into_iter().enumerate() { lo[i] = lo[i].min(v); hi[i] = hi[i].max(v) } }
        let d = [0, 1, 2].map(|i| hi[i] - lo[i]);
        let longest = if d[0] >= d[1] && d[0] >= d[2] { 0 } else if d[1] >= d[0] && d[1] >= d[2] { 1 } else { 2 };
        Cube { at, size: d.iter().map(|d| *d as i64 + 1).product(), longest, count }
    }
    fn split(mut self, hist: &[usize]) -> (Cube, Cube) {
        let order = [[0, 1, 2], [1, 0, 2], [2, 1, 0]][self.longest];
        self.at.sort_by_key(|&c| { let v = q(c); order.map(|i| v[i]) });
        let (mut n, last) = (0, self.at.len() - 1);
        let cut = self.at.iter().position(|&c| { n += hist[c]; n >= self.count / 2 }).unwrap_or(0).min(last - 1);
        let rest = self.at.split_off(cut + 1);
        (Cube::new(self.at, hist), Cube::new(rest, hist))
    }
    fn mean(&self, hist: &[usize]) -> (Rgb, usize) {
        let mut s = [0usize; 3];
        for &c in &self.at { for (i, v) in q(c).into_iter().enumerate() { s[i] += v * hist[c] } }
        (full(s.map(|v| (v as f32 / self.count as f32).round() as usize)), self.count)
    }
}
/// The colours a picture of `w` by `h` is made of, the commonest first.
pub fn common(px: &[Rgb], w: usize, h: usize, most: usize) -> Vec<Rgb> {
    let small = shrink(px, w, h);
    let mut found = swatches(&small, most, false);
    if found.is_empty() { found = swatches(&small, most, true) }
    found.sort_by_key(|s| std::cmp::Reverse(s.1));
    found.into_iter().map(|s| s.0).collect()
}
/// The main colours of a picture and how much of it each covers.
fn swatches(px: &[Rgb], most: usize, all: bool) -> Vec<(Rgb, usize)> {
    let mut hist = vec![0usize; 1 << 15];
    for p in px { hist[(p >> 19 & 31) as usize * 1024 + (p >> 11 & 31) as usize * 32 + (p >> 3 & 31) as usize] += 1 }
    let at: Vec<usize> = (0..hist.len()).filter(|&c| hist[c] > 0 && (all || !dull(full(q(c))))).collect();
    if at.len() <= most { return at.into_iter().map(|c| (full(q(c)), hist[c])).collect() }
    let mut cubes = vec![Cube::new(at, &hist)];
    while cubes.len() < most {
        let i = (0..cubes.len()).max_by_key(|&i| (cubes[i].size, std::cmp::Reverse(i))).unwrap();
        if cubes[i].at.len() < 2 { break }
        let (a, b) = cubes.swap_remove(i).split(&hist);
        cubes.extend([a, b]);
    }
    cubes.iter().map(|c| c.mean(&hist)).filter(|c| all || !dull(c.0)).collect()
}

/// What a cover's look boils down to.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Seed {
    pub main: Rgb,
    pub vivid: Rgb,
    /// Along the bottom, where a page's wash meets it.
    pub edge: Rgb,
    /// How bright the top is, for what is written over it.
    pub top: f32,
}
impl Seed {
    /// `px` is a picture of about 128 pixels a side.
    pub fn of(px: &[Rgb], w: usize, h: usize) -> Option<Seed> {
        if w * h == 0 || px.len() < w * h { return None }
        let small = shrink(px, w, h);
        let all = swatches(&small, 24, true);
        let mut bold = swatches(&small, 24, false);
        if bold.is_empty() { bold = all.clone() }
        let first_max = |v: &[(Rgb, usize)], f: &dyn Fn(&(Rgb, usize)) -> f32| v.iter().fold(None, |b: Option<((Rgb, usize), f32)>, s| { let x = f(s); if b.is_none_or(|b| x > b.1) { Some((*s, x)) } else { b } }).map(|b| b.0.0);
        let band = |part: f32| ((h as f32 * part) as usize).clamp(1, h);
        let low = &px[(h - band(0.18)) * w..h * w];
        let avg = |s: u32| (low.iter().map(|p| (p >> s & 255) as u64).sum::<u64>() / low.len() as u64) as u32;
        let high = &px[..band(0.10) * w];
        Some(Seed {
            main: first_max(&all, &|s| s.1 as f32)?, vivid: first_max(&bold, &|s| to_hsl(s.0)[1] * (s.1 as f32).sqrt())?,
            edge: 0xff00_0000 | avg(16) << 16 | avg(8) << 8 | avg(0), top: high.iter().map(|p| luminance(*p)).sum::<f32>() / high.len() as f32,
        })
    }
    pub fn from_colors(background: Rgb, accent: Rgb) -> Seed { Seed { main: background, vivid: accent, edge: background, top: luminance(background) } }
    pub fn palette(&self, dark: bool) -> Palette {
        let p = |c: Rgb, sat: (f32, f32), light: (f32, f32)| { let [h, s, l] = to_hsl(c); from_hsl([h, saturate(s, sat.0, sat.1), l.clamp(light.0, light.1)]) };
        let at = |v: f32| (v, v);
        if dark {
            Palette {
                background: p(self.main, (0.20, 0.62), at(0.13)), wash: p(self.edge, (0.18, 0.58), (0.14, 0.24)), elevated: p(self.main, (0.20, 0.62), at(0.22)),
                accent: p(self.vivid, (0.55, 1.), (0.62, 0.78)), on: 0xffff_ffff, on_soft: p(self.main, (0.22, 0.50), at(0.80)), divider: 0x1fff_ffff,
            }
        } else {
            Palette {
                background: p(self.main, (0.14, 0.50), at(0.91)), wash: p(self.edge, (0.12, 0.46), (0.78, 0.90)), elevated: p(self.main, (0.14, 0.50), at(0.83)),
                accent: p(self.vivid, (0.55, 1.), (0.30, 0.44)), on: 0xff00_0000, on_soft: p(self.main, (0.22, 0.55), at(0.34)), divider: 0x1a00_0000,
            }
        }
    }
}
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Palette {
    pub background: Rgb,
    pub wash: Rgb,
    pub elevated: Rgb,
    pub accent: Rgb,
    pub on: Rgb,
    pub on_soft: Rgb,
    pub divider: Rgb,
}
/// Strengthens a colour that is one, and leaves a grey grey.
fn saturate(s: f32, min: f32, max: f32) -> f32 {
    if s < 0.12 { s } else { s.clamp(min, max) }
}
/// How dark to shade behind what is written at the top of the player.
pub fn top_scrim(l: Option<f32>) -> f32 {
    0.16 + (0.65 - 0.16) * l.unwrap_or(0.).clamp(0., 1.)
}
fn shrink(px: &[Rgb], w: usize, h: usize) -> Vec<Rgb> {
    let most = 112. * 112.;
    if (w * h) as f64 <= most { return px[..w * h].to_vec() }
    let r = (most / (w * h) as f64).sqrt();
    let (sw, sh) = ((w as f64 * r).ceil() as usize, (h as f64 * r).ceil() as usize);
    let at = |i: usize, n: usize, sn: usize| (((i as f64 + 0.5) * n as f64 / sn as f64) as usize).min(n - 1);
    (0..sh).flat_map(|y| { let row = at(y, h, sh) * w; (0..sw).map(move |x| px[row + at(x, w, sw)]) }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn greys_stay_grey() {
        assert_eq!([saturate(0., 0.2, 0.62), saturate(0.08, 0.2, 0.62), saturate(0.25, 0.55, 1.), saturate(0.9, 0.2, 0.62)], [0., 0.08, 0.55, 0.62]);
        let p = Seed::of(&vec![0xff80_8080; 100], 10, 10).unwrap().palette(true);
        assert_eq!(to_hsl(p.background)[1], 0.);
    }
    #[test]
    fn finds_the_colour_of_a_cover() {
        let px: Vec<u32> = (0..128 * 128).map(|i| if i % 128 < 100 { 0xff20_40a0 } else { 0xffe0_3030 }).collect();
        let s = Seed::of(&px, 128, 128).unwrap();
        assert_eq!(s.main, 0xff20_40a0);
        assert!((to_hsl(s.palette(true).background)[2] - 0.13).abs() < 0.01);
    }
}
