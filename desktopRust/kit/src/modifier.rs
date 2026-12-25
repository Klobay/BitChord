//! Modifiers: an ordered list, each wrapping what follows it, exactly as in Compose.
use crate::geom::*;
use crate::ui::Click;
use skia_safe::gradient::{shaders, Colors, Gradient, Interpolation};
use skia_safe::{BlendMode, Canvas, Paint, Point, Rect, Shader, TileMode};
use std::rc::Rc;

/// What a drawing closure draws on: its own box, from (0, 0), in pixels.
pub struct D<'a> {
    pub c: &'a Canvas,
    pub w: f32,
    pub h: f32,
    pub dp: f32,
}
impl D<'_> {
    pub fn rect(&self) -> Rect {
        Rect::from_wh(self.w, self.h)
    }
    pub fn paint(&self, color: Color) -> Paint {
        fill(color)
    }
    pub fn circle(&self, x: f32, y: f32, r: f32, color: Color) {
        self.c.draw_circle((x, y), r, &fill(color));
    }
    pub fn round(&self, rect: Rect, r: f32, color: Color) {
        self.c.draw_round_rect(rect, r, r, &fill(color));
    }
    pub fn line(&self, a: (f32, f32), b: (f32, f32), width: f32, round: bool, color: Color) {
        self.c.draw_line(a, b, &stroke(color, width, round));
    }
}
pub fn fill(color: Color) -> Paint {
    let mut p = Paint::new(color, None);
    p.set_anti_alias(true);
    p
}
pub fn stroke(color: Color, width: f32, round: bool) -> Paint {
    let mut p = fill(color);
    p.set_style(skia_safe::PaintStyle::Stroke);
    p.set_stroke_width(width);
    if round {
        p.set_stroke_cap(skia_safe::PaintCap::Round);
        p.set_stroke_join(skia_safe::PaintJoin::Round);
    }
    p
}

/// A colour or gradient. Points are shares of the box.
#[derive(Clone)]
pub enum Brush {
    Solid(Color),
    Linear(Vec<(f32, Color)>, (f32, f32), (f32, f32)),
    /// Centre as a share of the box, radius as a share of its longer side.
    Radial(Vec<(f32, Color)>, (f32, f32), f32),
    Shader(Rc<dyn Fn(f32, f32, f32) -> Option<Shader>>),
}
impl From<Color> for Brush {
    fn from(c: Color) -> Brush {
        Brush::Solid(c)
    }
}
pub fn vertical(colors: &[Color]) -> Brush {
    Brush::Linear(even(colors), (0.0, 0.0), (0.0, 1.0))
}
pub fn horizontal(colors: &[Color]) -> Brush {
    Brush::Linear(even(colors), (0.0, 0.0), (1.0, 0.0))
}
pub fn vertical_at(stops: &[(f32, Color)]) -> Brush {
    Brush::Linear(stops.to_vec(), (0.0, 0.0), (0.0, 1.0))
}
pub fn horizontal_at(stops: &[(f32, Color)]) -> Brush {
    Brush::Linear(stops.to_vec(), (0.0, 0.0), (1.0, 0.0))
}
fn even(colors: &[Color]) -> Vec<(f32, Color)> {
    let last = (colors.len().max(2) - 1) as f32;
    colors.iter().enumerate().map(|(i, c)| (i as f32 / last, *c)).collect()
}
pub enum Way {
    Linear(Point, Point),
    Radial(Point, f32),
    Sweep(Point),
}
/// A gradient in pixels, mixing colours with their opacity as Compose does.
pub fn gradient(way: Way, stops: &[(f32, Color)]) -> Option<Shader> {
    let colors: Vec<Color> = stops.iter().map(|s| s.1).collect();
    let at: Vec<f32> = stops.iter().map(|s| s.0).collect();
    let i = Interpolation { in_premul: skia_safe::gradient::interpolation::InPremul::Yes, ..Default::default() };
    let g = Gradient::new(Colors::new(&colors, Some(&at), TileMode::Clamp, None), i);
    match way {
        Way::Linear(a, b) => shaders::linear_gradient((a, b), &g, None),
        Way::Radial(c, r) => shaders::radial_gradient((c, r.max(0.01)), &g, None),
        Way::Sweep(c) => shaders::sweep_gradient(c, (0.0, 360.0), &g, None),
    }
}
impl Brush {
    pub fn paint(&self, w: f32, h: f32, dp: f32) -> Paint {
        let shader = match self {
            Brush::Solid(c) => return fill(*c),
            Brush::Linear(s, a, b) => gradient(Way::Linear((a.0 * w, a.1 * h).into(), (b.0 * w, b.1 * h).into()), s),
            Brush::Radial(s, c, r) => gradient(Way::Radial((c.0 * w, c.1 * h).into(), r * w.max(h)), s),
            Brush::Shader(f) => f(w, h, dp),
        };
        let mut p = fill(BLACK);
        match shader {
            Some(s) => { p.set_shader(s); }
            None => { p.set_alpha(0); }
        }
        p
    }
    pub fn clear(&self) -> bool {
        matches!(self, Brush::Solid(c) if c.a <= 0.0)
    }
}

/// `graphicsLayer`. Moves are in pixels.
#[derive(Clone)]
pub struct Layer {
    pub alpha: f32,
    pub sx: f32,
    pub sy: f32,
    pub tx: f32,
    pub ty: f32,
    pub turn: f32,
    /// The point that stays put when scaled or turned, as a share of the box.
    pub origin: (f32, f32),
    pub clip: Option<Shape>,
    pub blur: f32,
    pub blend: BlendMode,
    /// Draws into a picture of its own first, for blend modes that erase within it.
    pub apart: bool,
    /// Tells apart everything that can be seen in it, 0 when that is changing. While it stays the same,
    /// a blurred layer is drawn from a picture, and without a graphics card any layer is.
    pub keep: u64,
    /// Has words in it that are drawn by hand, which can't be told by looking.
    pub words: bool,
}
impl Default for Layer {
    fn default() -> Layer {
        Layer {
            alpha: 1.0, sx: 1.0, sy: 1.0, tx: 0.0, ty: 0.0, turn: 0.0, origin: (0.5, 0.5), clip: None, blur: 0.0,
            blend: BlendMode::SrcOver, apart: false, keep: 0, words: false,
        }
    }
}
impl Layer {
    pub fn alpha(alpha: f32) -> Layer { Layer { alpha, ..Layer::default() } }
    pub fn scale(s: f32) -> Layer { Layer { sx: s, sy: s, ..Layer::default() } }
    pub fn shift(tx: f32, ty: f32) -> Layer { Layer { tx, ty, ..Layer::default() } }
    pub fn plain(&self) -> bool { self.keep == 0 && 
        self.alpha >= 1.0 && self.sx == 1.0 && self.sy == 1.0 && self.tx == 0.0 && self.ty == 0.0 && self.turn == 0.0
            && self.clip.is_none() && self.blur <= 0.0 && self.blend == BlendMode::SrcOver && !self.apart
    }
}

/// Glass over whatever has been drawn already: Haze's effect.
#[derive(Clone)]
pub struct Frost {
    /// Blur radius in dp.
    pub blur: f32,
    pub tint: Color,
    pub noise: f32,
    pub shape: Shape,
    /// Where it is there and where it isn't, by the brush's opacity.
    pub mask: Option<Brush>,
    pub alpha: f32,
    /// How strong the colours behind it come through; 1 as they are.
    pub rich: f32,
    /// How much is let through of what dims the things behind it, which the frost sees as they were.
    pub dim: f32,
    /// How coarsely it is looked at: the blur and the grain are this many times as large.
    pub coarse: f32,
    /// Not 0 when what is behind it needn't be looked at again while this stays the same.
    pub keep: u64,
}
impl Frost {
    pub fn new(blur: f32, tint: Color, noise: f32) -> Frost {
        Frost { blur, tint, noise, shape: Shape::Rect, mask: None, alpha: 1.0, rich: 1.0, dim: 0.0, coarse: 1.0, keep: 0 }
    }
    /// The frost of bars, pages and sheets: looked at in thirds.
    pub fn haze(blur: f32, tint: Color, noise: f32) -> Frost { Frost { coarse: 1.0 / 0.33, ..Frost::new(blur, tint, noise) } }
    /// The frost of the player's panels: looked at in tenths.
    pub fn live(blur: f32, tint: Color) -> Frost { Frost { coarse: 10.0, ..Frost::new(blur, tint, 0.0) } }
    /// Over a black shade this strong, which isn't part of what it blurs.
    pub fn over(self, dim: f32) -> Frost { Frost { dim, ..self } }
    pub fn shape(self, shape: Shape) -> Frost { Frost { shape, ..self } }
}

#[derive(Clone, Copy, Debug)]
pub enum Lay {
    Pad(f32, f32, f32, f32),
    PadPx(f32, f32, f32, f32),
    Size(Option<f32>, Option<f32>),
    SizePx(Option<f32>, Option<f32>),
    ReqSize(Option<f32>, Option<f32>),
    /// Least and most width and height.
    Range(f32, f32, f32, f32),
    FillW(f32),
    FillH(f32),
    Aspect(f32, bool),
    Offset(f32, f32),
    OffsetPx(f32, f32),
    /// Lets the content be as small as it likes, and places it.
    WrapW(f32, bool),
    WrapH(f32, bool),
    /// Takes only this share of its height or width while showing the content whole (expand and shrink).
    Part(f32, f32, Al),
    /// As tall as the tallest child wants to be.
    IntrinsicH,
    IntrinsicW,
}

pub type DrawFn = Box<dyn Fn(&D)>;
pub enum Mod {
    Lay(Lay),
    Bg(Brush, Shape),
    Border(f32, Brush, Shape),
    Clip(Shape),
    /// Clips only the way a list scrolls.
    ClipAlong(bool),
    Layer(Layer),
    /// Moved by pixels and by shares of its size, taking its room where it was.
    Slide((f32, f32), (f32, f32)),
    Draw(DrawFn),
    Over(DrawFn),
    With(Box<dyn Fn(&D, &dyn Fn())>),
    Frost(Frost),
    /// A soft shadow: blur radius, colour, shape, drop, all dp.
    Shadow(f32, Color, Shape, f32),
    /// The shadow of something held this high above the page, under a light above the window's top middle.
    Lift(f32, Shape, f32),
    Hit { id: u64, kind: u8, cursor: Cursor },
    /// Hover and press shown on the content: how far each has come, and the ink.
    Feel { hover: f32, press: f32, ink: Color },
    Place(u64),
}
pub mod hit {
    pub const TAP: u8 = 1;
    pub const DRAG: u8 = 2;
    pub const HOVER: u8 = 4;
    /// Nothing behind it hears the pointer.
    pub const BLOCK: u8 = 8;
    pub const SCROLL_V: u8 = 16;
    pub const SCROLL_H: u8 = 32;
    /// Takes the pointer the moment it goes down.
    pub const GRAB: u8 = 64;
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Cursor {
    #[default]
    Arrow,
    Hand,
    Text,
    None,
}

/// A chain of modifiers, and what its parent should know about it.
#[derive(Default)]
pub struct M {
    pub list: Vec<Mod>,
    pub weight: Option<(f32, bool)>,
    pub align: Option<Al>,
    pub match_parent: bool,
    pub z: f32,
}
pub fn m() -> M {
    M::default()
}
macro_rules! lay {
    ($($name:ident($($arg:ident: $t:ty),*) = $e:expr;)*) => { $(pub fn $name(self $(, $arg: $t)*) -> M { self.lay($e) })* };
}
impl M {
    fn lay(mut self, l: Lay) -> M {
        self.list.push(Mod::Lay(l));
        self
    }
    pub fn add(mut self, x: Mod) -> M {
        self.list.push(x);
        self
    }
    lay! {
        pad(all: f32) = Lay::Pad(all, all, all, all);
        pad2(h: f32, v: f32) = Lay::Pad(h, v, h, v);
        pad4(l: f32, t: f32, r: f32, b: f32) = Lay::Pad(l, t, r, b);
        pad_px(l: f32, t: f32, r: f32, b: f32) = Lay::PadPx(l, t, r, b);
        size(s: f32) = Lay::Size(Some(s), Some(s));
        size2(w: f32, h: f32) = Lay::Size(Some(w), Some(h));
        w(w: f32) = Lay::Size(Some(w), None);
        h(h: f32) = Lay::Size(None, Some(h));
        w_px(w: f32) = Lay::SizePx(Some(w), None);
        h_px(h: f32) = Lay::SizePx(None, Some(h));
        req_size(w: f32, h: f32) = Lay::ReqSize(Some(w), Some(h));
        req_w(w: f32) = Lay::ReqSize(Some(w), None);
        req_h(h: f32) = Lay::ReqSize(None, Some(h));
        min_w(w: f32) = Lay::Range(w, INF, 0.0, INF);
        max_w(w: f32) = Lay::Range(0.0, w, 0.0, INF);
        min_h(h: f32) = Lay::Range(0.0, INF, h, INF);
        max_h(h: f32) = Lay::Range(0.0, INF, 0.0, h);
        range_w(a: f32, b: f32) = Lay::Range(a, b, 0.0, INF);
        range_h(a: f32, b: f32) = Lay::Range(0.0, INF, a, b);
        fill_w() = Lay::FillW(1.0);
        fill_h() = Lay::FillH(1.0);
        fill_wf(f: f32) = Lay::FillW(f);
        fill_hf(f: f32) = Lay::FillH(f);
        aspect(ratio: f32) = Lay::Aspect(ratio, false);
        aspect_h(ratio: f32) = Lay::Aspect(ratio, true);
        offset(x: f32, y: f32) = Lay::Offset(x, y);
        offset_px(x: f32, y: f32) = Lay::OffsetPx(x, y);
        wrap_w(at: f32) = Lay::WrapW(at, false);
        wrap_h(at: f32) = Lay::WrapH(at, false);
        wrap_w_free(at: f32) = Lay::WrapW(at, true);
        wrap_h_free(at: f32) = Lay::WrapH(at, true);
        part(w: f32, h: f32, at: Al) = Lay::Part(w, h, at);
        intrinsic_h() = Lay::IntrinsicH;
        intrinsic_w() = Lay::IntrinsicW;
    }
    pub fn fill(self) -> M { self.fill_w().fill_h() }
    pub fn weight(mut self, w: f32) -> M { self.weight = Some((w, true)); self }
    /// At most its share.
    pub fn weight_loose(mut self, w: f32) -> M { self.weight = Some((w, false)); self }
    pub fn at(mut self, a: Al) -> M { self.align = Some(a); self }
    /// `Modifier.align` within a row or column.
    pub fn cross(mut self, a: f32) -> M { self.align = Some(Al(a, a)); self }
    pub fn match_parent(mut self) -> M { self.match_parent = true; self }
    pub fn z(mut self, z: f32) -> M { self.z = z; self }

    pub fn bg(self, b: impl Into<Brush>) -> M { self.add(Mod::Bg(b.into(), Shape::Rect)) }
    pub fn bg_in(self, b: impl Into<Brush>, s: Shape) -> M { self.add(Mod::Bg(b.into(), s)) }
    pub fn border(self, w: f32, b: impl Into<Brush>, s: Shape) -> M { self.add(Mod::Border(w, b.into(), s)) }
    pub fn clip(self, s: Shape) -> M { self.add(Mod::Clip(s)) }
    pub fn clip_box(self) -> M { self.add(Mod::Clip(Shape::Rect)) }
    pub fn layer(self, l: Layer) -> M { if l.plain() { self } else { self.add(Mod::Layer(l)) } }
    pub fn alpha(self, a: f32) -> M { self.layer(Layer::alpha(a)) }
    pub fn scale(self, s: f32) -> M { self.layer(Layer::scale(s)) }
    pub fn shift(self, x: f32, y: f32) -> M { self.layer(Layer::shift(x, y)) }
    /// Behind the content.
    pub fn draw(self, f: impl Fn(&D) + 'static) -> M { self.add(Mod::Draw(Box::new(f))) }
    /// In front of the content.
    pub fn over(self, f: impl Fn(&D) + 'static) -> M { self.add(Mod::Over(Box::new(f))) }
    pub fn draw_with(self, f: impl Fn(&D, &dyn Fn()) + 'static) -> M { self.add(Mod::With(Box::new(f))) }
    pub fn frost(self, f: Frost) -> M { self.add(Mod::Frost(f)) }
    pub fn lift(self, height: f32, s: Shape) -> M { self.add(Mod::Lift(height, s, 1.0)) }
    /// The same shadow, but fainter.
    pub fn lift_soft(self, height: f32, s: Shape, k: f32) -> M { self.add(Mod::Lift(height, s, k)) }
    pub fn shadow(self, blur: f32, color: Color, s: Shape, drop: f32) -> M { self.add(Mod::Shadow(blur, color, s, drop)) }
    pub fn hit(self, id: u64, kind: u8) -> M { self.add(Mod::Hit { id, kind, cursor: Cursor::Arrow }) }
    pub fn hit_with(self, id: u64, kind: u8, cursor: Cursor) -> M { self.add(Mod::Hit { id, kind, cursor }) }
    /// Clickable, showing the pointer over it and pressing it.
    pub fn tap(self, c: &Click) -> M {
        if !c.enabled { return self }
        self.add(Mod::Feel { hover: c.over, press: c.down, ink: c.ink }).tap_plain(c)
    }
    /// Clickable without showing it.
    pub fn tap_plain(self, c: &Click) -> M {
        if !c.enabled { return self }
        self.hit(c.id, hit::TAP)
    }
    pub fn hover(self, id: u64) -> M { self.hit(id, hit::HOVER) }
    pub fn block(self) -> M { self.hit(0, hit::BLOCK) }
    /// Remembers where it ended up, for `Ui::rect`.
    pub fn place(self, id: u64) -> M { self.add(Mod::Place(id)) }
    pub fn when(self, on: bool, f: impl FnOnce(M) -> M) -> M { if on { f(self) } else { self } }
    /// Adds another chain's modifiers after these.
    pub fn then(mut self, other: M) -> M {
        self.list.extend(other.list);
        self.weight = other.weight.or(self.weight);
        self.align = other.align.or(self.align);
        self.match_parent |= other.match_parent;
        if other.z != 0.0 { self.z = other.z }
        self
    }
}
