use skia_safe::{path_builder::ArcSize, Color4f, Path, PathBuilder, PathDirection, Point, RRect, Rect};

pub type Color = Color4f;
pub const INF: f32 = f32::INFINITY;

pub const fn rgb(hex: u32) -> Color {
    argb(0xFF00_0000 | hex)
}
pub const fn argb(hex: u32) -> Color {
    const fn part(hex: u32, shift: u32) -> f32 {
        ((hex >> shift) & 0xFF) as f32 / 255.0
    }
    Color4f { r: part(hex, 16), g: part(hex, 8), b: part(hex, 0), a: part(hex, 24) }
}
pub const WHITE: Color = rgb(0xFFFFFF);
pub const BLACK: Color = rgb(0);
pub const CLEAR: Color = argb(0);

pub trait ColorExt {
    /// The same colour with its opacity replaced, as `copy(alpha = …)`.
    fn a(self, alpha: f32) -> Color;
    fn fade(self, by: f32) -> Color;
    fn luminance(self) -> f32;
    fn mix(self, to: Color, t: f32) -> Color;
    /// `this` laid over `under`.
    fn over(self, under: Color) -> Color;
}
fn linear(c: f32) -> f32 {
    if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
}
fn gamma(c: f32) -> f32 {
    if c <= 0.0031308 { c * 12.92 } else { 1.055 * c.max(0.0).powf(1.0 / 2.4) - 0.055 }
}
fn to_oklab(c: Color) -> [f32; 3] {
    let (r, g, b) = (linear(c.r), linear(c.g), linear(c.b));
    let l = (0.41222147 * r + 0.53633254 * g + 0.051445995 * b).cbrt();
    let m = (0.2119035 * r + 0.6806995 * g + 0.10739696 * b).cbrt();
    let s = (0.08830246 * r + 0.28171884 * g + 0.6299787 * b).cbrt();
    [
        0.21045426 * l + 0.7936178 * m - 0.004072047 * s,
        1.9779985 * l - 2.4285922 * m + 0.4505937 * s,
        0.025904037 * l + 0.78277177 * m - 0.80867577 * s,
    ]
}
impl ColorExt for Color {
    fn a(self, alpha: f32) -> Color {
        Color4f { a: alpha.clamp(0.0, 1.0), ..self }
    }
    fn fade(self, by: f32) -> Color {
        Color4f { a: (self.a * by).clamp(0.0, 1.0), ..self }
    }
    fn luminance(self) -> f32 {
        0.2126 * linear(self.r) + 0.7152 * linear(self.g) + 0.0722 * linear(self.b)
    }
    /// Through Oklab, as Compose's `lerp` for colours goes.
    fn mix(self, to: Color, t: f32) -> Color {
        if t <= 0.0 { return self }
        if t >= 1.0 { return to }
        let (a, b) = (to_oklab(self), to_oklab(to));
        let [l, u, v] = [0, 1, 2].map(|i| a[i] + (b[i] - a[i]) * t);
        let p = (l + 0.39633778 * u + 0.21580376 * v).powi(3);
        let q = (l - 0.105561346 * u - 0.06385417 * v).powi(3);
        let r = (l - 0.08948418 * u - 1.2914855 * v).powi(3);
        let out = [
            4.0767417 * p - 3.3077116 * q + 0.23096994 * r,
            -1.268438 * p + 2.6097574 * q - 0.34131938 * r,
            -0.0041960863 * p - 0.7034186 * q + 1.7076147 * r,
        ]
        .map(|c| gamma(c).clamp(0.0, 1.0));
        Color4f { r: out[0], g: out[1], b: out[2], a: self.a + (to.a - self.a) * t }
    }
    fn over(self, under: Color) -> Color {
        let a = self.a + under.a * (1.0 - self.a);
        let part = |f: f32, b: f32| if a == 0.0 { 0.0 } else { (f * self.a + b * under.a * (1.0 - self.a)) / a };
        Color4f { r: part(self.r, under.r), g: part(self.g, under.g), b: part(self.b, under.b), a }
    }
}

/// What a parent allows a child: Compose's `Constraints`, in pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Con {
    pub minw: f32,
    pub maxw: f32,
    pub minh: f32,
    pub maxh: f32,
}
impl Con {
    pub const fn new(minw: f32, maxw: f32, minh: f32, maxh: f32) -> Self {
        Con { minw, maxw, minh, maxh }
    }
    pub fn exact(w: f32, h: f32) -> Self {
        Con::new(w, w, h, h)
    }
    pub fn max(w: f32, h: f32) -> Self {
        Con::new(0.0, w.max(0.0), 0.0, h.max(0.0))
    }
    pub fn loose(self) -> Self {
        Con { minw: 0.0, minh: 0.0, ..self }
    }
    pub fn w(self, w: f32) -> f32 {
        w.min(self.maxw).max(self.minw)
    }
    pub fn h(self, h: f32) -> f32 {
        h.min(self.maxh).max(self.minh)
    }
    /// Takes `dw`×`dh` of room away.
    pub fn less(self, dw: f32, dh: f32) -> Self {
        let cut = |v: f32, d: f32| if v.is_infinite() { v } else { (v - d).max(0.0) };
        Con { minw: cut(self.minw, dw), maxw: cut(self.maxw, dw), minh: cut(self.minh, dh), maxh: cut(self.maxh, dh) }
    }
}

/// Where along each side, from -1 (start) through 0 to 1 (end): Compose's `BiasAlignment`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Al(pub f32, pub f32);
impl Al {
    pub const TL: Al = Al(-1.0, -1.0);
    pub const TC: Al = Al(0.0, -1.0);
    pub const TR: Al = Al(1.0, -1.0);
    pub const CL: Al = Al(-1.0, 0.0);
    pub const C: Al = Al(0.0, 0.0);
    pub const CR: Al = Al(1.0, 0.0);
    pub const BL: Al = Al(-1.0, 1.0);
    pub const BC: Al = Al(0.0, 1.0);
    pub const BR: Al = Al(1.0, 1.0);
    pub fn x(self, room: f32) -> f32 {
        (room / 2.0 * (1.0 + self.0)).round()
    }
    pub fn y(self, room: f32) -> f32 {
        (room / 2.0 * (1.0 + self.1)).round()
    }
}
/// Along one side.
pub const START: f32 = -1.0;
pub const MID: f32 = 0.0;
pub const END: f32 = 1.0;

/// How a row or column spreads its children.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Arr {
    Start,
    Center,
    End,
    Between,
    Around,
    Evenly,
    /// A fixed gap in dp, the group against the start.
    Gap(f32),
    GapAt(f32, f32),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Shape {
    Rect,
    /// Corner radii in dp: top left, top right, bottom right, bottom left.
    Round(f32, f32, f32, f32),
    /// Corners of a share of the shorter side; 50 is a pill or a circle.
    Pct(f32),
    /// Rounded with the curvature easing in (`ContinuousCornerShape`), dp.
    Smooth(f32, f32, f32, f32),
    SmoothPct(f32),
    /// `SquirclePillShape`.
    SquirclePill,
}
pub const CIRCLE: Shape = Shape::Pct(50.0);
pub const fn r(radius: f32) -> Shape {
    Shape::Round(radius, radius, radius, radius)
}
pub const fn smooth(radius: f32) -> Shape {
    Shape::Smooth(radius, radius, radius, radius)
}

pub enum Outline {
    Rect(Rect),
    RRect(RRect),
    Path(Path),
}
impl Shape {
    pub fn outline(self, rect: Rect, dp: f32) -> Outline {
        let half = rect.width().min(rect.height()) / 2.0;
        match self {
            Shape::Rect => Outline::Rect(rect),
            Shape::Round(a, b, c, d) if a <= 0.0 && b <= 0.0 && c <= 0.0 && d <= 0.0 => Outline::Rect(rect),
            Shape::Round(a, b, c, d) => {
                let at = |r: f32| { let r = (r * dp).max(0.0); Point::new(r, r) };
                Outline::RRect(RRect::new_rect_radii(rect, &[at(a), at(b), at(c), at(d)]))
            }
            Shape::Pct(p) => {
                let r = half * 2.0 * p / 100.0;
                Outline::RRect(RRect::new_rect_xy(rect, r, r))
            }
            Shape::Smooth(a, b, c, d) => smooth_path(rect, [a, b, c, d].map(|r| (r * dp).min(half))),
            Shape::SmoothPct(p) => smooth_path(rect, [(half * 2.0 * p / 100.0).min(half); 4]),
            Shape::SquirclePill => squircle_pill(rect, half),
        }
    }
    pub fn path(self, rect: Rect, dp: f32) -> Path {
        match self.outline(rect, dp) {
            Outline::Rect(r) => Path::rect(r, None),
            Outline::RRect(r) => Path::rrect(r, None),
            Outline::Path(p) => p,
        }
    }
}

const SMOOTHING: f32 = 0.607;
fn smooth_path(rect: Rect, [tl, tr, br, bl]: [f32; 4]) -> Outline {
    if tl + tr + br + bl <= 0.0 {
        return Outline::Rect(rect);
    }
    let (w, h) = (rect.width(), rect.height());
    let share = |r: f32, other: f32, length: f32| {
        if r <= 0.0 { return 0.0 }
        let straight = (length - r - other).max(0.0);
        SMOOTHING.min(straight * r / (r + other) / r)
    };
    let mut p = PathBuilder::new();
    p.move_to((tl * (1.0 + share(tl, tr, w)), 0.0));
    let mut corner = |at: (f32, f32), r: f32, i: (f32, f32), o: (f32, f32), si: f32, so: f32| {
        if r <= 0.0 {
            p.line_to(at);
            return;
        }
        let half = |s: f32| {
            let turn = (45.0 * s).to_radians();
            let edge = (1.0 + s) * r;
            let along = r - r * turn.sin();
            let depth = r * (1.0 - turn.cos());
            let c = r * ((turn / 2.0).tan() * turn.cos());
            let b = (edge - along - c) / 3.0;
            (edge, along, depth, 2.0 * b, b)
        };
        let from = |d: f32, k: f32| (at.0 - i.0 * d + o.0 * k, at.1 - i.1 * d + o.1 * k);
        let to = |d: f32, k: f32| (at.0 + o.0 * d - i.0 * k, at.1 + o.1 * d - i.1 * k);
        let (edge, along, depth, a, b) = half(si);
        p.line_to(from(edge, 0.0));
        if si > 0.0 {
            p.cubic_to(from(edge - a, 0.0), from(edge - a - b, 0.0), from(along, depth));
        }
        let (edge, along, depth, a, b) = half(so);
        p.arc_to_radius((r, r), 0.0, ArcSize::Small, PathDirection::CW, to(along, depth));
        if so > 0.0 {
            p.cubic_to(to(edge - a - b, 0.0), to(edge - a, 0.0), to(edge, 0.0));
        }
    };
    corner((w, 0.0), tr, (1.0, 0.0), (0.0, 1.0), share(tr, tl, w), share(tr, br, h));
    corner((w, h), br, (0.0, 1.0), (-1.0, 0.0), share(br, tr, h), share(br, bl, w));
    corner((0.0, h), bl, (-1.0, 0.0), (0.0, -1.0), share(bl, br, w), share(bl, tl, h));
    corner((0.0, 0.0), tl, (0.0, -1.0), (1.0, 0.0), share(tl, bl, h), share(tl, tr, w));
    p.close();
    Outline::Path(p.detach().with_offset((rect.left, rect.top)))
}

fn squircle_pill(rect: Rect, r: f32) -> Outline {
    if r <= 0.0 {
        return Outline::Rect(rect);
    }
    let (w, h) = (rect.width(), rect.height());
    let mut p = PathBuilder::new();
    let quarter = |p: &mut PathBuilder, cx: f32, cy: f32, sx: f32, sy: f32, edge: bool| {
        for i in 1..=32 {
            let t = (if edge { i } else { 32 - i }) as f32 * std::f32::consts::FRAC_PI_2 / 32.0;
            let on = |v: f32| v.max(0.0).powf(2.0 / 2.1);
            p.line_to((cx + sx * r * on(t.cos()), cy + sy * r * on(t.sin())));
        }
    };
    p.move_to((r, 0.0));
    p.line_to((w - r, 0.0));
    quarter(&mut p, w - r, r, 1.0, -1.0, false);
    p.line_to((w, h - r));
    quarter(&mut p, w - r, h - r, 1.0, 1.0, true);
    p.line_to((r, h));
    quarter(&mut p, r, h - r, -1.0, 1.0, false);
    p.line_to((0.0, r));
    quarter(&mut p, r, r, -1.0, -1.0, true);
    p.close();
    Outline::Path(p.detach().with_offset((rect.left, rect.top)))
}
