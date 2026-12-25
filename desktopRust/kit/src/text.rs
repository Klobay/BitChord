//! Text, shaped once and drawn in any colour. Paragraphs come from the engine Compose uses, so lines
//! break and measure as they did.
use crate::geom::*;
use skia_safe::textlayout::*;
use skia_safe::{font_style::*, Canvas, Data, FontMgr, FontStyle, Paint, Rect, TextBlob, TextBlobBuilder};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::rc::Rc;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TA {
    Start,
    Center,
    End,
    Justify,
}

/// Which files a family's weights come from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Family {
    Sf,
    SfLegacy,
    Vazirmatn,
    Mono,
    System,
}

/// A text style, sizes in sp.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TS {
    pub size: f32,
    pub weight: i32,
    /// Line height; 0 is the font's own.
    pub lh: f32,
    pub ls: f32,
    pub color: Color,
    pub align: TA,
    /// Most lines; 0 is no limit.
    pub max: usize,
    pub min: usize,
    pub ellipsis: bool,
    pub wrap: bool,
    pub italic: bool,
    pub family: Family,
    /// Extra line height shared above and below, as Material's own styles ask.
    pub centred: bool,
    pub tabular: bool,
    pub underline: bool,
    /// Whether it runs from right to left, where the text shouldn't be asked.
    pub rtl: Option<bool>,
}
impl TS {
    pub const fn new(size: f32, weight: i32, ls: f32) -> TS {
        TS {
            size, weight, lh: 0.0, ls, color: WHITE, align: TA::Start, max: 0, min: 0, ellipsis: false, wrap: true,
            italic: false, family: Family::Sf, centred: false, tabular: false, underline: false, rtl: None,
        }
    }
    pub const fn material(size: f32, weight: i32, ls: f32, lh: f32) -> TS {
        TS { lh, centred: true, ..TS::new(size, weight, ls) }
    }
    pub fn c(self, color: Color) -> TS { TS { color, ..self } }
    pub fn sz(self, size: f32) -> TS { TS { size, ..self } }
    pub fn w(self, weight: i32) -> TS { TS { weight, ..self } }
    pub fn lh(self, lh: f32) -> TS { TS { lh, ..self } }
    pub fn ls(self, ls: f32) -> TS { TS { ls, ..self } }
    pub fn align(self, align: TA) -> TS { TS { align, ..self } }
    pub fn center(self) -> TS { self.align(TA::Center) }
    /// At most `n` lines, the last ending in "…".
    pub fn lines(self, n: usize) -> TS { TS { max: n, ellipsis: true, ..self } }
    /// At most `n` lines, cut off where they end.
    pub fn clip(self, n: usize) -> TS { TS { max: n, ellipsis: false, ..self } }
    pub fn one(self) -> TS { self.lines(1) }
    pub fn no_wrap(self) -> TS { TS { wrap: false, max: 1, ..self } }
    pub fn tabular(self) -> TS { TS { tabular: true, ..self } }
    pub fn underline(self) -> TS { TS { underline: true, ..self } }
    pub fn rtl(self, rtl: bool) -> TS { TS { rtl: Some(rtl), ..self } }
    pub fn italic(self) -> TS { TS { italic: true, ..self } }
    fn key(&self, h: &mut impl Hasher) {
        for v in [self.size, self.lh, self.ls] {
            v.to_bits().hash(h);
        }
        (self.weight, self.align, self.max, self.ellipsis, self.wrap, self.italic, self.family, self.centred, self.tabular, self.underline, self.rtl).hash(h);
    }
}

pub struct Run {
    pub blob: TextBlob,
    pub x: f32,
    pub y: f32,
    pub span: usize,
    pub line: usize,
    /// The line under it: how far below the letters' foot, how thick, and its pieces.
    pub under: Option<(f32, f32, Vec<(f32, f32)>)>,
}
impl Run {
    pub fn draw(&self, c: &Canvas, x: f32, y: f32, paint: &Paint) {
        c.draw_text_blob(&self.blob, (x + self.x, y + self.y), paint);
        let Some((down, thick, pieces)) = &self.under else { return };
        for (a, b) in pieces { c.draw_rect(Rect::from_xywh(x + self.x + a, y + self.y + down, b - a, *thick), paint); }
    }
}
/// Text laid out for a width.
pub struct Laid {
    pub w: f32,
    pub h: f32,
    pub baseline: f32,
    pub lines: usize,
    pub cut: bool,
    pub runs: Vec<Run>,
    pub text: String,
    pub para: RefCell<Paragraph>,
    used: Cell<u64>,
}
impl Laid {
    pub fn draw(&self, c: &Canvas, x: f32, y: f32, color: impl Fn(usize) -> Color) {
        let mut paint = Paint::default();
        paint.set_anti_alias(true);
        for run in &self.runs {
            paint.set_color4f(color(run.span), None);
            run.draw(c, x, y, &paint);
        }
    }
    pub fn draw_with(&self, c: &Canvas, x: f32, y: f32, paint: &Paint) {
        for run in &self.runs {
            run.draw(c, x, y, paint);
        }
    }
    /// Boxes around a stretch of the text, given in bytes.
    pub fn rects(&self, range: std::ops::Range<usize>) -> Vec<Rect> {
        let to16 = |byte: usize| self.text[..byte.min(self.text.len())].encode_utf16().count();
        self.para.borrow()
            .get_rects_for_range(to16(range.start)..to16(range.end), RectHeightStyle::Max, RectWidthStyle::Tight)
            .iter().map(|b| b.rect).collect()
    }
    /// The byte in the text nearest to a point.
    pub fn at(&self, x: f32, y: f32) -> usize {
        let units = self.para.borrow().get_glyph_position_at_coordinate((x, y)).position.max(0) as usize;
        let mut seen = 0;
        for (i, ch) in self.text.char_indices() {
            if seen >= units {
                return i;
            }
            seen += ch.len_utf16();
        }
        self.text.len()
    }
}

pub struct Fonts {
    collection: FontCollection,
    system: FontMgr,
    provider: TypefaceFontProvider,
    known: std::collections::HashSet<String>,
    files: Rc<dyn Fn(&str) -> Option<&'static [u8]>>,
    cache: HashMap<u64, Rc<Laid>>,
    tick: u64,
    timed: bool,
}
fn file(family: Family, weight: i32) -> Option<&'static str> {
    Some(match family {
        Family::Sf => match weight {
            ..=599 => "sf_pro_display_regular",
            600..=699 => "sf_pro_display_medium",
            700..=799 => "sf_pro_display_semibold",
            _ => "sf_pro_display_bold",
        },
        Family::SfLegacy => match weight {
            ..=499 => "sf_pro_display_regular",
            500..=599 => "sf_pro_display_medium",
            600..=699 => "sf_pro_display_semibold",
            700..=799 => "sf_pro_display_bold",
            _ => "sf_pro_display_heavy",
        },
        Family::Vazirmatn => match weight {
            ..=499 => "vazirmatn_regular",
            500..=599 => "vazirmatn_medium",
            600..=699 => "vazirmatn_semibold",
            700..=799 => "vazirmatn_bold",
            _ => "vazirmatn_extrabold",
        },
        Family::Mono | Family::System => return None,
    })
}

impl Fonts {
    /// `files` gives a bundled font by name.
    pub fn new(files: Rc<dyn Fn(&str) -> Option<&'static [u8]>>) -> Fonts {
        let mut collection = FontCollection::new();
        let provider = TypefaceFontProvider::new();
        collection.set_asset_font_manager(Some(provider.clone().into()));
        let system = FontMgr::new();
        collection.set_default_font_manager(system.clone(), None);
        Fonts { collection, system, provider, known: Default::default(), files, cache: HashMap::new(), tick: 0, timed: std::env::var_os("BITCHORD_FRAMES").is_some() }
    }
    /// Has the system get its fonts ready for letters ours lack, to the side. The first text of each script would hold
    /// up a frame otherwise, by as much as a third of a second. The same store of fonts is used, so what is found is kept.
    pub fn warm_up(&self) {
        struct Shared(FontMgr);
        // SAFETY: the engine's font managers are counted atomically and lock what they remember; it uses them from
        // several threads itself.
        unsafe impl Send for Shared {}
        impl Shared { fn get(self) -> FontMgr { self.0 } }
        let system = Shared(self.system.clone());
        let _ = std::thread::Builder::new().name("fonts".into()).spawn(move || {
            let system = system.get();
            let began = std::time::Instant::now();
            let mut c = FontCollection::new();
            c.set_default_font_manager(system, None);
            for text in ["日本語 中文", "🎧❤️", "한국어", "العربية", "हिन्दी", "ไทย", "♪ →"] {
                let mut b = ParagraphBuilder::new(&ParagraphStyle::new(), c.clone());
                b.add_text(text);
                b.build().layout(1000.0);
            }
            if std::env::var_os("BITCHORD_FRAMES").is_some() { eprintln!("the system's fonts were ready after {:.0} ms", began.elapsed().as_secs_f64() * 1000.0) }
        });
    }
    fn need(&mut self, name: &'static str) {
        if !self.known.insert(name.into()) {
            return;
        }
        if let Some(bytes) = (self.files)(name) {
            // The bytes are part of the program, so nothing needs a copy of them.
            let data = unsafe { Data::new_bytes(bytes) };
            if let Some(face) = FontMgr::new().new_from_data(data, None) {
                self.provider.register_typeface(face, Some(name));
                // The collection remembers which families it failed to find.
                self.collection.clear_caches();
            }
        }
    }
    fn style(&mut self, s: &TS, dp: f32) -> TextStyle {
        let mut t = TextStyle::new();
        t.set_font_size(s.size * dp);
        t.set_letter_spacing(s.ls * dp);
        let slant = if s.italic { Slant::Italic } else { Slant::Upright };
        match file(s.family, s.weight) {
            Some(name) => {
                self.need(name);
                t.set_font_families(&[name]);
                t.set_font_style(FontStyle::new(Weight::NORMAL, Width::NORMAL, slant));
            }
            None => {
                let mono: &[&str] = if s.family == Family::Mono { &["Consolas", "DejaVu Sans Mono", "monospace"] } else { &["Segoe UI", "sans-serif"] };
                t.set_font_families(mono);
                t.set_font_style(FontStyle::new(Weight::from(s.weight), Width::NORMAL, slant));
            }
        }
        if s.lh > 0.0 {
            t.set_height(s.lh / s.size);
            t.set_height_override(true);
            t.set_half_leading(s.centred);
        }
        if s.tabular {
            t.add_font_feature("tnum", 1);
        }
        t.set_font_edging(skia_safe::font::Edging::AntiAlias);
        t.set_subpixel(true);
        t.set_font_hinting(skia_safe::FontHinting::None);
        t
    }
    /// Lays `spans` out in at most `maxw` pixels, taking at least `minw`. The first span's style speaks for the paragraph.
    pub fn lay(&mut self, spans: &[(&str, TS)], minw: f32, maxw: f32, dp: f32) -> Rc<Laid> {
        let mut h = crate::Fx::default();
        for (text, s) in spans {
            text.hash(&mut h);
            s.key(&mut h);
        }
        (minw.to_bits(), maxw.to_bits(), dp.to_bits()).hash(&mut h);
        let key = h.finish();
        if let Some(found) = self.cache.get(&key) {
            found.used.set(self.tick);
            return found.clone();
        }
        let began = self.timed.then(std::time::Instant::now);
        let laid = Rc::new(self.make(spans, minw, maxw, dp));
        if let Some(t) = began.map(|b| b.elapsed().as_secs_f64() * 1000.0).filter(|t| *t > 4.0) { eprintln!("a text took {t:.0} ms: {:.40}", laid.text) }
        self.cache.insert(key, laid.clone());
        laid
    }
    fn make(&mut self, spans: &[(&str, TS)], minw: f32, maxw: f32, dp: f32) -> Laid {
        let first = spans[0].1;
        let mut ps = ParagraphStyle::new();
        let base = self.style(&first, dp);
        ps.set_text_style(&base);
        ps.set_apply_rounding_hack(false);
        let text: String = spans.iter().map(|s| s.0).collect();
        let rtl = first.rtl.or_else(|| text.chars().find_map(|c| match c as u32 {
            0x590..=0x8FF | 0xFB1D..=0xFDFF | 0xFE70..=0xFEFF => Some(true),
            _ if c.is_alphabetic() => Some(false),
            _ => None,
        })) == Some(true);
        ps.set_text_direction(if rtl { TextDirection::RTL } else { TextDirection::LTR });
        ps.set_text_align(match first.align {
            TA::Start => TextAlign::Start,
            TA::Center => TextAlign::Center,
            TA::End => if rtl { TextAlign::Left } else { TextAlign::Right },
            TA::Justify => TextAlign::Justify,
        });
        if first.max > 0 {
            ps.set_max_lines(first.max);
        }
        if first.ellipsis {
            ps.set_ellipsis("\u{2026}");
        }
        if first.lh > 0.0 && !first.centred {
            ps.set_text_height_behavior(TextHeightBehavior::DisableAll);
        }
        let mut b = ParagraphBuilder::new(&ps, self.collection.clone());
        let mut ends = Vec::new();
        for (text, s) in spans {
            let style = self.style(s, dp);
            b.push_style(&style);
            b.add_text(text);
            b.pop();
            ends.push(ends.last().copied().unwrap_or(0) + text.len());
        }
        let mut p = b.build();
        let wrap = if first.wrap || first.ellipsis { maxw } else { INF };
        p.layout(wrap);
        let natural = p.max_intrinsic_width().ceil();
        let shown = if p.did_exceed_max_lines() || p.line_number() > 1 { natural.min(wrap) } else { natural };
        let w = shown.min(maxw).max(minw);
        if first.align != TA::Start || rtl {
            p.layout(if w.is_finite() { w } else { natural });
        }
        let mut runs = Vec::new();
        p.visit(|line, info| {
            let Some(info) = info else { return };
            if info.count() == 0 { return }
            let starts = info.utf8_starts();
            let span_of = |g: usize| ends.iter().position(|&e| (starts[g] as usize) < e).unwrap_or(ends.len() - 1);
            let mut from = 0;
            while from < info.count() {
                let span = span_of(from);
                let mut to = from + 1;
                while to < info.count() && span_of(to) == span { to += 1 }
                let mut tb = TextBlobBuilder::new();
                let (glyphs, points) = tb.alloc_run_pos(info.font(), to - from, None);
                glyphs.copy_from_slice(&info.glyphs()[from..to]);
                points.copy_from_slice(&info.positions()[from..to]);
                if let Some(blob) = tb.make() {
                    let under = spans[span].1.underline.then(|| {
                        let (_, m) = info.font().metrics();
                        let thick = m.underline_thickness().unwrap_or(info.font().size() / 14.0);
                        let down = m.underline_position().unwrap_or(info.font().size() / 9.0);
                        let at = info.positions();
                        // What the run says of its own width can reach to the end of a line that is broken by hand.
                        let mut last = [0f32];
                        info.font().get_widths(&info.glyphs()[to - 1..to], &mut last);
                        let (start, end) = (at[from].x, at[to - 1].x + last[0]);
                        // It stops short of the letters that reach through it.
                        let mut pieces = vec![];
                        let mut x = start;
                        for gap in blob.get_intercepts([down, down + thick], None).chunks_exact(2) {
                            if gap[0] - thick > x { pieces.push((x, gap[0] - thick)) }
                            x = x.max(gap[1] + thick);
                        }
                        if end > x { pieces.push((x, end)) }
                        (down, thick, pieces)
                    });
                    runs.push(Run { blob, x: info.origin().x, y: info.origin().y, span, line, under });
                }
                from = to;
            }
        });
        let mut height = p.height();
        let lines = p.line_number().max(1);
        if text.is_empty() || lines < first.min {
            height = height / lines as f32 * first.min.max(1) as f32;
        }
        Laid {
            w, h: height.ceil(), baseline: p.alphabetic_baseline(), lines, cut: p.did_exceed_max_lines(), runs, text,
            para: RefCell::new(p), used: Cell::new(self.tick),
        }
    }
    /// Forgets what hasn't been drawn for a while.
    pub fn sweep(&mut self) {
        self.tick += 1;
        if self.tick % 120 == 0 {
            let tick = self.tick;
            self.cache.retain(|_, l| tick - l.used.get() < 240);
        }
    }
    pub fn holds(&self) -> usize { self.cache.len() }
    pub fn forget(&mut self) {
        self.cache.clear();
        self.collection.clear_caches();
    }
}
