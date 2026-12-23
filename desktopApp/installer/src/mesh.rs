//! The welcome screen's backdrop: four drifting blobs of colour, fading from one palette to the
//! next. The numbers are the phone app's, from `MeshGradient.kt`, so the two are the same picture.
//!
//! It is worked out on a coarse grid and smoothed up to the window, which is what the app's blur
//! comes to for shapes this soft, and is cheap enough for a machine with no graphics card.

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

/// Fills `out` with the backdrop as it is `seconds` in.
pub fn draw(out: &mut Pixmap, seconds: f32) {
    let (blobs, base) = colours(seconds);
    let drift = seconds / TURN * std::f32::consts::TAU;
    let (width, height) = (out.width() as usize, out.height() as usize);
    let aspect = height as f32 / width as f32;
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
        // Two scrims: the mesh's own, then the welcome screen's, which deepens the foot.
        let shade = (1.0 - (0.10 + 0.28 * v))
            * (1.0 - if v < 0.55 { 0.05 * (1.0 - v / 0.55) } else { 0.45 * (v - 0.55) / 0.45 });
        for (column, cell) in line.iter_mut().enumerate() {
            let x = 0.5 + (column as f32 / COLUMNS as f32 - 0.5) / 1.3;
            let mut colour = base;
            for (blob, centre) in blobs.iter().zip(centres) {
                let distance = ((x - centre.0).powi(2) + (y - centre.1).powi(2)).sqrt();
                colour = mix(colour, *blob, ALPHA * (1.0 - smoother(distance / 0.62)));
            }
            *cell = colour.map(|c| c * shade * 255.0);
        }
    }

    let mut line = [[0f32; 3]; COLUMNS + 1];
    let pixels = out.data_mut();
    for y in 0..height {
        let at = y as f32 / height as f32 * ROWS as f32;
        let (row, t) = (at as usize, at.fract());
        for (cell, (a, b)) in line.iter_mut().zip(grid[row].iter().zip(&grid[row + 1])) {
            *cell = mix(*a, *b, t);
        }
        let step = COLUMNS as f32 / width as f32;
        for x in 0..width {
            let at = x as f32 * step;
            let column = at as usize;
            let colour = mix(line[column], line[column + 1], at - column as f32);
            // A dark gradient this wide shows its steps in 8 bits; half a level of ordered noise
            // hides them.
            let noise = BAYER[(y & 7) * 8 + (x & 7)];
            let p = (y * width + x) * 4;
            for i in 0..3 {
                pixels[p + i] = (colour[i] + noise) as u8;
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
