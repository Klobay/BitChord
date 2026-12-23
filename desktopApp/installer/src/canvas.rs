//! Drawing in the app's own measure: sizes here are its `dp`, whatever the screen's scale.

use rustybuzz::{ttf_parser, Face, UnicodeBuffer};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::OnceLock;
use tiny_skia::{
    Color, FillRule, LineCap, LineJoin, Paint, Path, PathBuilder, Pixmap, PixmapPaint, Rect, Stroke, Transform,
};

#[derive(Clone, Copy)]
pub enum Font {
    Regular,
    Medium,
    Semibold,
    Bold,
}

macro_rules! font {
    ($name:literal) => {{
        static FACE: OnceLock<Face<'static>> = OnceLock::new();
        FACE.get_or_init(|| {
            Face::from_slice(include_bytes!(concat!("../../../app/src/main/res/font/", $name)), 0).unwrap()
        })
    }};
}

fn face(font: Font) -> &'static Face<'static> {
    match font {
        Font::Regular => font!("sf_pro_display_regular.otf"),
        Font::Medium => font!("sf_pro_display_medium.otf"),
        Font::Semibold => font!("sf_pro_display_semibold.otf"),
        Font::Bold => font!("sf_pro_display_bold.otf"),
    }
}

/// White text drawn by the system, for a folder name in a script the app's font has no letters for:
/// its coverage, width, height, and the baseline's distance from the top.
pub type SystemText = fn(&str, f32) -> Option<(Vec<u8>, u32, u32, f32)>;
pub static SYSTEM_TEXT: OnceLock<SystemText> = OnceLock::new();

#[derive(Clone, Copy)]
pub struct Type {
    pub font: Font,
    pub size: f32,
    pub spacing: f32,
}

pub const fn kind(font: Font, size: f32, spacing: f32) -> Type {
    Type { font, size, spacing }
}

struct Outline<'a> {
    path: &'a mut PathBuilder,
    x: f32,
    scale: f32,
}

impl ttf_parser::OutlineBuilder for Outline<'_> {
    fn move_to(&mut self, x: f32, y: f32) {
        self.path.move_to(self.x + x * self.scale, -y * self.scale);
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.path.line_to(self.x + x * self.scale, -y * self.scale);
    }
    fn quad_to(&mut self, a: f32, b: f32, x: f32, y: f32) {
        self.path.quad_to(self.x + a * self.scale, -b * self.scale, self.x + x * self.scale, -y * self.scale);
    }
    fn curve_to(&mut self, a: f32, b: f32, c: f32, d: f32, x: f32, y: f32) {
        let (o, s) = (self.x, self.scale);
        self.path.cubic_to(o + a * s, -b * s, o + c * s, -d * s, o + x * s, -y * s);
    }
    fn close(&mut self) {
        self.path.close();
    }
}

fn drawable(font: Font, text: &str) -> bool {
    text.chars().all(|c| face(font).glyph_index(c).is_some())
}

type Shape = Rc<(Option<Path>, f32)>;

/// `text` as one shape starting at the origin, and its width. `size` is in pixels.
fn shape(text: &str, font: Font, size: f32, spacing: f32) -> Shape {
    thread_local!(static KNOWN: RefCell<HashMap<(String, u8, u32, u32), Shape>> = RefCell::default());
    let key = (text.to_string(), font as u8, size.to_bits(), spacing.to_bits());
    KNOWN.with_borrow_mut(|known| {
        // The byte count changes many times a second and each one is a new line of text.
        if known.len() > 400 {
            known.clear();
        }
        known.entry(key).or_insert_with(|| Rc::new(outline(text, font, size, spacing))).clone()
    })
}

fn outline(text: &str, font: Font, size: f32, spacing: f32) -> (Option<Path>, f32) {
    let face = face(font);
    let scale = size / face.units_per_em() as f32;
    let mut buffer = UnicodeBuffer::new();
    buffer.push_str(text);
    let glyphs = rustybuzz::shape(face, &[], buffer);
    let mut path = PathBuilder::new();
    let mut x = 0.0;
    for (info, place) in glyphs.glyph_infos().iter().zip(glyphs.glyph_positions()) {
        let mut outline = Outline { path: &mut path, x: x + place.x_offset as f32 * scale, scale };
        face.outline_glyph(ttf_parser::GlyphId(info.glyph_id as u16), &mut outline);
        x += place.x_advance as f32 * scale + spacing;
    }
    (path.finish(), (x - spacing).max(0.0))
}

pub fn rounded(x: f32, y: f32, w: f32, h: f32, r: f32) -> Option<Path> {
    let r = r.min(w / 2.0).min(h / 2.0).max(0.0);
    let k = r * 0.4477; // what is left of the radius beyond a circle's control point
    let mut p = PathBuilder::new();
    p.move_to(x + r, y);
    p.line_to(x + w - r, y);
    p.cubic_to(x + w - k, y, x + w, y + k, x + w, y + r);
    p.line_to(x + w, y + h - r);
    p.cubic_to(x + w, y + h - k, x + w - k, y + h, x + w - r, y + h);
    p.line_to(x + r, y + h);
    p.cubic_to(x + k, y + h, x, y + h - k, x, y + h - r);
    p.line_to(x, y + r);
    p.cubic_to(x, y + k, x + k, y, x + r, y);
    p.close();
    p.finish()
}

pub struct Canvas<'a> {
    pub to: &'a mut Pixmap,
    pub scale: f32,
    /// Where the page being drawn has slid to, and how far it has faded.
    pub shift: f32,
    pub fade: f32,
}

impl Canvas<'_> {
    fn paint(&self, colour: u32, alpha: f32) -> Paint<'static> {
        let [r, g, b] = [16, 8, 0].map(|s| ((colour >> s) & 255) as f32 / 255.0);
        let mut paint = Paint { anti_alias: true, ..Paint::default() };
        paint.set_color(Color::from_rgba(r, g, b, (alpha * self.fade).clamp(0.0, 1.0)).unwrap());
        paint
    }

    fn at(&self, x: f32, y: f32) -> Transform {
        Transform::from_scale(self.scale, self.scale).post_translate((x + self.shift) * self.scale, y * self.scale)
    }

    pub fn fill(&mut self, path: Option<Path>, colour: u32, alpha: f32) {
        if let Some(path) = path {
            self.to.fill_path(&path, &self.paint(colour, alpha), FillRule::Winding, self.at(0.0, 0.0), None);
        }
    }

    pub fn line(&mut self, path: Option<Path>, width: f32, colour: u32, alpha: f32) {
        if let Some(path) = path {
            let stroke = Stroke { width, line_cap: LineCap::Round, line_join: LineJoin::Round, ..Stroke::default() };
            self.to.stroke_path(&path, &self.paint(colour, alpha), &stroke, self.at(0.0, 0.0), None);
        }
    }

    pub fn block(&mut self, x: f32, y: f32, w: f32, h: f32, colour: u32, alpha: f32) {
        if let Some(rect) = Rect::from_xywh(x, y, w, h) {
            self.to.fill_rect(rect, &self.paint(colour, alpha), self.at(0.0, 0.0), None);
        }
    }

    pub fn measure(&self, text: &str, t: Type) -> f32 {
        if !drawable(t.font, text) {
            if let Some((_, w, _, _)) = SYSTEM_TEXT.get().and_then(|f| f(text, t.size * self.scale)) {
                return w as f32 / self.scale;
            }
        }
        shape(text, t.font, t.size, t.spacing).1
    }

    /// Draws `text` with its left end at `x` and its baseline at `y`.
    pub fn text(&mut self, x: f32, y: f32, text: &str, t: Type, colour: u32, alpha: f32) {
        if alpha * self.fade <= 0.003 {
            return;
        }
        if !drawable(t.font, text) {
            if let Some((mask, w, h, baseline)) = SYSTEM_TEXT.get().and_then(|f| f(text, t.size * self.scale)) {
                let Some(mut picture) = Pixmap::new(w, h) else { return };
                for (pixel, cover) in picture.data_mut().chunks_exact_mut(4).zip(mask) {
                    pixel.fill(cover);
                }
                let paint = PixmapPaint { opacity: alpha * self.fade, ..PixmapPaint::default() };
                let left = ((x + self.shift) * self.scale).round() as i32;
                let top = (y * self.scale - baseline).round() as i32;
                self.to.draw_pixmap(left, top, picture.as_ref(), &paint, Transform::identity(), None);
                return;
            }
        }
        let s = self.scale;
        if let Some(path) = &shape(text, t.font, t.size * s, t.spacing * s).0 {
            // On a whole pixel, so a line of small text stays even along its foot.
            let place = Transform::from_translate((x + self.shift) * s, (y * s).round());
            self.to.fill_path(path, &self.paint(colour, alpha), FillRule::Winding, place, None);
        }
    }

    pub fn centred(&mut self, x: f32, y: f32, text: &str, t: Type, colour: u32, alpha: f32) {
        let width = self.measure(text, t);
        self.text(x - width / 2.0, y, text, t, colour, alpha);
    }

    /// As [`Canvas::text`], out of focus by `blur`, as the lyrics on either side of the sung one are.
    pub fn soft(&mut self, x: f32, y: f32, text: &str, t: Type, alpha: f32, blur: f32) {
        if blur < 0.15 {
            return self.text(x, y, text, t, 0xFFFFFF, alpha);
        }
        const COPIES: usize = 8;
        // Laid over one another these add up to `alpha` where all of them cover.
        let each = 1.0 - (1.0 - alpha).powf(1.0 / COPIES as f32);
        let s = self.scale;
        let shape = shape(text, t.font, t.size * s, t.spacing * s);
        let Some(path) = &shape.0 else { return };
        for i in 0..COPIES {
            let turn = i as f32 * 2.399963; // the golden angle, so no two line up
            let reach = blur * ((i as f32 + 0.5) / COPIES as f32).sqrt();
            let place = Transform::from_translate(
                (x + self.shift + reach * turn.cos()) * s,
                (y + reach * turn.sin()) * s,
            );
            self.to.fill_path(path, &self.paint(0xFFFFFF, each), FillRule::Winding, place, None);
        }
    }

    /// `text` with its middle left out if it is wider than `room`.
    pub fn fitted(&self, text: &str, t: Type, room: f32) -> String {
        if self.measure(text, t) <= room {
            return text.into();
        }
        let letters: Vec<char> = text.chars().collect();
        let (mut low, mut high) = (0, letters.len());
        let cut = |keep: usize| {
            let head: String = letters[..keep / 3].iter().collect();
            let tail: String = letters[letters.len() - (keep - keep / 3)..].iter().collect();
            format!("{head}…{tail}")
        };
        while low + 1 < high {
            let middle = (low + high) / 2;
            if self.measure(&cut(middle), t) <= room {
                low = middle;
            } else {
                high = middle;
            }
        }
        cut(low)
    }
}
