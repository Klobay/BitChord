//! The welcome screen's backdrop: four drifting blobs of colour, fading from one palette to the
//! next. The numbers are the phone app's, from `MeshGradient.kt`, so the two are the same picture.
//!
//! It is worked out on a coarse grid and smoothed up to the window, which is what the app's blur
//! comes to for shapes this soft, and is cheap enough for a machine with no graphics card.

use std::ops::Range;
use tiny_skia::Pixmap;

const PALETTES: [[u32; 4]; 6] = [
    [0xFA2D48, 0x7B2FF7, 0xFF7A45, 0x2E1A8A],
    [0xFF4E8A, 0xFF9A3C, 0xE0245E, 0x6A1B9A],
    [0x1E88E5, 0x00BFA5, 0x5E35B1, 0x0D47A1],
    [0x00C853, 0x00B8D4, 0x7C4DFF, 0x1A237E],
    [0xD500F9, 0xFF4081, 0x651FFF, 0x4A148C],
    [0xFFB300, 0xFF5252, 0xF06292, 0x6D2E46],
];
const CYCLE: f32 = 3.6;
/// Seconds for one turn of the slowest blob: the welcome screen's drift of six seconds, four times.
const TURN: f32 = 24.0;
const ALPHA: f32 = 0.85;

const COLUMNS: usize = 72;
const ROWS: usize = 48;

type Rgb = [f32; 3];

fn hsl(c: u32) -> Rgb {
    let [r, g, b] = [16, 8, 0].map(|s| ((c >> s) & 255) as f32 / 255.0);
    let (max, min) = (r.max(g).max(b), r.min(g).min(b));
    let (l, d) = ((max + min) / 2.0, max - min);
    if d == 0.0 {
        return [0.0, 0.0, l];
    }
    let h = if max == r {
        ((g - b) / d).rem_euclid(6.0)
    } else if max == g {
        (b - r) / d + 2.0
    } else {
        (r - g) / d + 4.0
    };
    [h * 60.0, d / (1.0 - (2.0 * l - 1.0).abs()), l]
}

fn rgb([h, s, l]: Rgb) -> Rgb {
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let x = c * (1.0 - ((h / 60.0).rem_euclid(2.0) - 1.0).abs());
    let m = l - c / 2.0;
    let [r, g, b] = match (h / 60.0) as u32 {
        0 => [c, x, 0.0],
        1 => [x, c, 0.0],
        2 => [0.0, c, x],
        3 => [0.0, x, c],
        4 => [x, 0.0, c],
        _ => [c, 0.0, x],
    };
    [r + m, g + m, b + m]
}

fn tuned(c: u32) -> Rgb {
    let [h, s, l] = hsl(c);
    rgb([h, (s * 1.35).min(1.0), l.clamp(0.28, 0.58)])
}

fn dimmed(c: u32) -> Rgb {
    let [h, s, _] = hsl(c);
    rgb([h, (s * 1.35).min(1.0), 0.12])
}

fn mix(a: Rgb, b: Rgb, t: f32) -> Rgb {
    [0, 1, 2].map(|i| a[i] + (b[i] - a[i]) * t)
}

fn smoother(t: f32) -> f32 {
    let x = t.clamp(0.0, 1.0);
    x * x * x * (x * (x * 6.0 - 15.0) + 10.0)
}

fn colours(seconds: f32) -> ([Rgb; 4], Rgb) {
    let step = (seconds / CYCLE).max(0.0);
    let from = &PALETTES[step as usize % PALETTES.len()];
    let to = &PALETTES[(step as usize + 1) % PALETTES.len()];
    let t = step.fract();
    let t = t * t * (3.0 - 2.0 * t);
    ([0, 1, 2, 3].map(|i| mix(tuned(from[i]), tuned(to[i]), t)), mix(dimmed(from[0]), dimmed(to[0]), t))
}

type Grid = [[Rgb; COLUMNS + 1]; ROWS + 1];

/// The colours `seconds` in, for a shape this much higher than it is wide. `grey` takes them out, and `light` is
/// asked how bright each place is, from the top left at 0, 0 to the bottom right at 1, 1.
fn field(seconds: f32, aspect: f32, grey: f32, light: impl Fn(f32, f32) -> f32) -> Grid {
    let (blobs, base) = colours(seconds);
    let drift = seconds / TURN * std::f32::consts::TAU;
    let anchors = [(0.20, 0.25), (0.80, 0.20), (0.75, 0.80), (0.25, 0.75)];
    let speeds = [1.0, -0.7, 0.85, -1.15];
    let centres: [(f32, f32); 4] = std::array::from_fn(|i| {
        let n = i as f32;
        (
            anchors[i].0 + 0.16 * (drift * speeds[i] + n * 1.7).cos(),
            (anchors[i].1 + 0.16 * (drift * speeds[i] * 0.9 + n * 2.3).sin()) * aspect,
        )
    });
    let mut grid = [[[0f32; 3]; COLUMNS + 1]; ROWS + 1];
    for (row, line) in grid.iter_mut().enumerate() {
        let v = row as f32 / ROWS as f32;
        // The app draws it a third larger than the screen and shows the middle.
        let y = (0.5 + (v - 0.5) / 1.3) * aspect;
        for (column, cell) in line.iter_mut().enumerate() {
            let u = column as f32 / COLUMNS as f32;
            let x = 0.5 + (u - 0.5) / 1.3;
            let mut colour = base;
            for (blob, centre) in blobs.iter().zip(centres) {
                let distance = ((x - centre.0).powi(2) + (y - centre.1).powi(2)).sqrt();
                colour = mix(colour, *blob, ALPHA * (1.0 - smoother(distance / 0.62)));
            }
            let plain = colour[0] * 0.30 + colour[1] * 0.59 + colour[2] * 0.11;
            *cell = mix(colour, [plain; 3], grey).map(|c| c * light(u, v) * 255.0);
        }
    }
    grid
}

/// A place in the picture, in its pixels, with corners this round.
#[derive(Clone, Copy)]
pub struct Place {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub r: f32,
}

impl Place {
    /// How far a point is outside of it; less than nothing inside.
    fn beyond(&self, x: f32, y: f32) -> f32 {
        let (hw, hh) = (self.w / 2.0, self.h / 2.0);
        let (dx, dy) = ((x - self.x - hw).abs() - hw + self.r, (y - self.y - hh).abs() - hh + self.r);
        dx.max(0.0).hypot(dy.max(0.0)) + dx.max(dy).min(0.0) - self.r
    }
}

/// Fills `out` with the light the cover throws on the room behind it, and the cover's shadow.
pub fn room(out: &mut Pixmap, seconds: f32, grey: f32, cover: Place, solid: bool) {
    let (w, h) = (out.width() as f32, out.height() as f32);
    let reach = cover.w * 0.24;
    let grid = field(seconds, h / w, grey, |u, v| {
        let away = cover.beyond(u * w, v * h - reach * 0.35);
        let shadow = 1.0 - smoother((away + reach * 0.3) / (reach * 1.3));
        (0.46 - 0.16 * v) * (1.0 - 0.55 * shadow)
    });
    paint(out, Place { x: 0.0, y: 0.0, w, h, r: 0.0 }, &grid, 1.0, solid.then_some(cover));
}

/// Draws the cover itself.
pub fn cover(out: &mut Pixmap, seconds: f32, grey: f32, at: Place, fade: f32) {
    let grid = field(seconds, at.h / at.w, grey, |_, v| 1.0 - 0.34 * v * v);
    paint(out, at, &grid, fade, None);
}

/// What lies `under` something else is left out where that hides all of it.
fn paint(out: &mut Pixmap, at: Place, grid: &Grid, fade: f32, under: Option<Place>) {
    let (width, height) = (out.width() as usize, out.height() as usize);
    let (left, right) = (at.x.floor().max(0.0) as usize, ((at.x + at.w).ceil() as usize).min(width));
    let (top, bottom) = (at.y.floor().max(0.0) as usize, ((at.y + at.h).ceil() as usize).min(height));
    // Shared out, so that a large window on a sharp screen still moves smoothly.
    let hands = std::thread::available_parallelism().map_or(1, |n| n.get().min(4));
    let each = (bottom - top).div_ceil(hands).max(1);
    std::thread::scope(|all| {
        let parts = out.data_mut()[top * width * 4..bottom * width * 4].chunks_mut(each * width * 4);
        for (i, pixels) in parts.enumerate() {
            let first = top + i * each;
            let rows = first..(first + each).min(bottom);
            all.spawn(move || paint_rows(pixels, rows, width, left..right, at, grid, fade, under));
        }
    });
}

#[allow(clippy::too_many_arguments)]
fn paint_rows(
    pixels: &mut [u8], rows: Range<usize>, width: usize, columns: Range<usize>, at: Place, grid: &Grid, fade: f32,
    under: Option<Place>,
) {
    let (first, left, right) = (rows.start, columns.start, columns.end);
    let mut line = [[0f32; 3]; COLUMNS + 1];
    for y in rows {
        let v = ((y as f32 - at.y) / at.h * ROWS as f32).clamp(0.0, ROWS as f32 - 0.001);
        let (row, t) = (v as usize, v.fract());
        for (cell, (a, b)) in line.iter_mut().zip(grid[row].iter().zip(&grid[row + 1])) {
            *cell = mix(*a, *b, t);
        }
        // Only the rows with a corner in them have to be asked about all along.
        let whole = at.r == 0.0 || y as f32 > at.y + at.r && (y as f32) < at.y + at.h - at.r - 1.0;
        let hidden = under
            .filter(|u| y as f32 > u.y + u.r && (y as f32) < u.y + u.h - u.r - 1.0)
            .map_or(0..0, |u| u.x as usize + 2..(u.x + u.w) as usize - 2);
        for x in (left..right).filter(|x| !hidden.contains(x)) {
            let u = ((x as f32 - at.x) * COLUMNS as f32 / at.w).clamp(0.0, COLUMNS as f32 - 0.001);
            let column = u as usize;
            let colour = mix(line[column], line[column + 1], u - column as f32);
            let edge = !whole || x < left + 2 || x + 2 >= right;
            let inside = || (0.5 - at.beyond(x as f32 + 0.5, y as f32 + 0.5)).clamp(0.0, 1.0);
            let over = fade * if at.r > 0.0 && edge { inside() } else { 1.0 };
            // A dark gradient this wide shows its steps in 8 bits; half a level of ordered noise
            // hides them.
            let noise = BAYER[(y & 7) * 8 + (x & 7)];
            let p = ((y - first) * width + x) * 4;
            for i in 0..3 {
                let under = pixels[p + i] as f32;
                pixels[p + i] = (if over >= 1.0 { colour[i] } else { under + (colour[i] - under) * over } + noise) as u8;
            }
            pixels[p + 3] = 255;
        }
    }
}

const BAYER: [f32; 64] = {
    let mut out = [0f32; 64];
    let mut i = 0;
    while i < 64 {
        let (x, y) = (i % 8, i / 8);
        let q = x ^ y;
        let v = ((y & 1) << 5) | ((q & 1) << 4) | ((y & 2) << 2) | ((q & 2) << 1) | ((y & 4) >> 1) | ((q & 4) >> 2);
        // Bit-reversed interleave of x^y and y, the usual way to an ordered dither.
        out[i] = v as f32 / 64.0;
        i += 1;
    }
    out
};
