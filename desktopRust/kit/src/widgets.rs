//! What the screens are made of beyond boxes and text.
use crate::anim::*;
use crate::geom::*;
use crate::modifier::*;
use crate::text::*;
use crate::ui::*;
use skia_safe::{Image, Paint, Path, Rect, SamplingOptions};
use std::cell::RefCell;
use std::collections::HashMap;

/// A vector picture: its size, and path data with opacity and whether holes follow the even-odd rule.
pub struct Icon {
    pub w: f32,
    pub h: f32,
    pub paths: &'static [IconPath],
}
pub struct IconPath {
    pub d: &'static str,
    /// How solidly it is filled; zero for not at all.
    pub fill: f32,
    /// The width of its outline; zero for none.
    pub stroke: f32,
    pub butt: bool,
    pub miter: bool,
    pub even_odd: bool,
    /// Its own colour, whatever the icon is tinted.
    pub color: u32,
    /// Scale and offset.
    pub m: [f32; 4],
    /// Shapes it is only drawn within, in the icon's own measure.
    pub within: &'static [&'static str],
}
impl IconPath {
    pub const PLAIN: IconPath = IconPath { d: "", fill: 0.0, stroke: 0.0, butt: false, miter: false, even_odd: false, color: 0, m: [1.0, 1.0, 0.0, 0.0], within: &[] };
}
thread_local! {
    static PATHS: RefCell<HashMap<usize, Vec<Path>>> = Default::default();
}
/// Draws an icon to fill a box, keeping its shape.
pub fn draw_icon(d: &D, icon: &'static Icon, color: Color) {
    PATHS.with(|all| {
        let mut all = all.borrow_mut();
        let paths = all.entry(icon as *const Icon as usize).or_insert_with(|| {
            icon.paths.iter().map(|p| {
                let path = skia_safe::utils::parse_path::from_svg(p.d).unwrap_or_default();
                let path = if p.even_odd { path.with_fill_type(skia_safe::PathFillType::EvenOdd) } else { path };
                if p.m == IconPath::PLAIN.m { path } else { path.with_transform(&skia_safe::Matrix::scale_translate((p.m[0], p.m[1]), (p.m[2], p.m[3]))) }
            }).collect()
        });
        let s = (d.w / icon.w).min(d.h / icon.h);
        d.c.save();
        d.c.translate(((d.w - icon.w * s) / 2.0, (d.h - icon.h * s) / 2.0));
        d.c.scale((s, s));
        let depth = d.c.save_count();
        for (path, p) in paths.iter().zip(icon.paths) {
            let color = if p.color != 0 { argb(p.color).fade(color.a) } else { color };
            d.c.restore_to_count(depth);
            if !p.within.is_empty() {
                d.c.save();
                for w in p.within { if let Some(w) = skia_safe::utils::parse_path::from_svg(w) { d.c.clip_path(&w, None, true); } }
            }
            if p.stroke > 0.0 {
                let mut line = stroke(color, p.stroke * p.m[0], !p.butt);
                if p.miter { line.set_stroke_join(skia_safe::PaintJoin::Miter); }
                // One shape, so a see-through tint isn't darker where fill and outline overlap.
                if p.fill > 0.0 && color.a < 1.0 {
                    line.set_style(skia_safe::PaintStyle::StrokeAndFill);
                    d.c.draw_path(path, &line);
                    continue;
                }
                d.c.draw_path(path, &line);
            }
            if p.fill > 0.0 { d.c.draw_path(path, &fill(color.fade(p.fill))); }
        }
        d.c.restore_to_count(depth);
        d.c.restore();
    });
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Fit {
    /// Fills the box, cutting off what sticks out.
    Crop,
    Inside,
    Fill,
}
pub fn draw_image(d: &D, image: &Image, fit: Fit, alpha: f32) {
    let (iw, ih) = (image.width() as f32, image.height() as f32);
    let mut p = Paint::default();
    p.set_alpha_f(alpha);
    p.set_anti_alias(true);
    let sampling = SamplingOptions::new(skia_safe::FilterMode::Linear, skia_safe::MipmapMode::Linear);
    let place = |s: f32| Rect::from_xywh((d.w - iw * s) / 2.0, (d.h - ih * s) / 2.0, iw * s, ih * s);
    match fit {
        Fit::Crop => {
            let s = (d.w / iw).max(d.h / ih);
            let src = Rect::from_xywh((iw - d.w / s) / 2.0, (ih - d.h / s) / 2.0, d.w / s, d.h / s);
            d.c.draw_image_rect_with_sampling_options(image, Some((&src, skia_safe::canvas::SrcRectConstraint::Fast)), d.rect(), sampling, &p);
        }
        Fit::Inside => { d.c.draw_image_rect_with_sampling_options(image, None, place((d.w / iw).min(d.h / ih)), sampling, &p); }
        Fit::Fill => { d.c.draw_image_rect_with_sampling_options(image, None, d.rect(), sampling, &p); }
    }
}

/// How something comes or goes. What isn't set stays as it is.
#[derive(Clone, Copy, Default)]
pub struct Tr {
    /// The opacity it comes from or goes to.
    pub fade: Option<(f32, Spec)>,
    /// The size it comes from or goes to, and the point it grows from.
    pub scale: Option<(f32, Spec, (f32, f32))>,
    /// Where from or to, in pixels, then in shares of its own size.
    pub slide: Option<((f32, f32), (f32, f32), Spec)>,
    /// Takes its room gradually: width, height, and which part shows.
    pub grow: Option<(bool, bool, Al, Spec)>,
}
impl Tr {
    pub fn fade(spec: Spec) -> Tr { Tr { fade: Some((0.0, spec)), ..Tr::default() } }
    pub fn and_scale(self, from: f32, spec: Spec) -> Tr { Tr { scale: Some((from, spec, (0.5, 0.5))), ..self } }
    pub fn from_point(mut self, at: (f32, f32)) -> Tr {
        if let Some(s) = &mut self.scale { s.2 = at }
        self
    }
    pub fn and_slide_px(self, x: f32, y: f32, spec: Spec) -> Tr { Tr { slide: Some(((x, y), (0.0, 0.0), spec)), ..self } }
    pub fn and_slide(self, x: f32, y: f32, spec: Spec) -> Tr { Tr { slide: Some(((0.0, 0.0), (x, y), spec)), ..self } }
    pub fn and_grow(self, w: bool, h: bool, at: Al, spec: Spec) -> Tr { Tr { grow: Some((w, h, at, spec)), ..self } }
}
#[derive(Clone, Copy)]
struct Show {
    fade: Anim,
    scale: Anim,
    slide: Anim,
    grow: Anim,
    on: bool,
    enter: Tr,
    exit: Tr,
}
impl Show {
    fn new(p: f32, enter: Tr, exit: Tr) -> Show {
        let a = Anim::new(p);
        Show { fade: a, scale: a, slide: a, grow: a, on: p > 0.5, enter, exit }
    }
    fn go(&mut self, on: bool, ui: &Ui) {
        self.on = on;
        let to = if on { 1.0 } else { 0.0 };
        let t = if on { self.enter } else { self.exit };
        let still = ui.still;
        let go = |a: &mut Anim, spec: Option<Spec>| match spec {
            Some(s) if !still => a.to(to, s, ui.now),
            Some(_) => a.snap(to),
            None => a.snap(1.0),
        };
        go(&mut self.fade, t.fade.map(|x| x.1));
        go(&mut self.scale, t.scale.map(|x| x.1));
        go(&mut self.slide, t.slide.map(|x| x.2));
        go(&mut self.grow, t.grow.map(|x| x.3));
    }
    fn tick(&mut self, ui: &mut Ui) -> bool {
        let mut more = false;
        for a in [&mut self.fade, &mut self.scale, &mut self.slide, &mut self.grow] {
            ui.run(a);
            more |= a.running;
        }
        more
    }
    fn mods(&self) -> M {
        let t = if self.on { self.enter } else { self.exit };
        let mut l = Layer::default();
        if let Some((from, _)) = t.fade { l.alpha = lerp(from, 1.0, self.fade.value).clamp(0.0, 1.0) }
        if let Some((from, _, at)) = t.scale {
            l.sx = lerp(from, 1.0, self.scale.value).max(0.0);
            l.sy = l.sx;
            l.origin = at;
        }
        let mut out = m();
        if let Some((px, share, _)) = t.slide {
            let left = 1.0 - self.slide.value;
            if left != 0.0 { out = out.add(Mod::Slide((px.0 * left, px.1 * left), (share.0 * left, share.1 * left))) }
        }
        out = out.layer(l);
        if let Some((w, h, at, _)) = t.grow {
            let p = self.grow.value;
            if p < 1.0 { out = out.clip_box().part(if w { p.max(0.0) } else { 1.0 }, if h { p.max(0.0) } else { 1.0 }, at) }
        }
        out
    }
}

impl Ui {
    pub fn icon(&mut self, mods: M, icon: &'static Icon, color: Color) {
        self.space(mods.draw(move |d| draw_icon(d, icon, color)));
    }
    /// An icon of `size` dp.
    pub fn icon_sized(&mut self, icon: &'static Icon, size: f32, color: Color) {
        self.icon(m().size(size), icon, color);
    }
    /// A picture that fades in once it has arrived, over `under` until then.
    #[track_caller]
    pub fn image(&mut self, mods: M, url: &str, px: f32, fit: Fit) -> bool {
        let id = self.id();
        self.image_on(id, mods, url, px, fit)
    }
    pub fn image_on(&mut self, id: u64, mods: M, url: &str, px: f32, fit: Fit) -> bool {
        let image = self.images.get(url, px);
        let there = image.is_some();
        // A new address fades in anew.
        let alpha = self.anim_on(hash((id, url)), if there { 1.0 } else { 0.0 }, tween_with(180.0, Ease::Linear));
        self.space(mods.draw(move |d| if let Some(i) = &image { draw_image(d, i, fit, alpha) }));
        there
    }

    /// `AnimatedVisibility`. Returns whether anything of it is there.
    #[track_caller]
    pub fn visible(&mut self, on: bool, mods: M, enter: Tr, exit: Tr, f: impl FnOnce(&mut Ui)) -> bool {
        let id = self.id();
        let state = self.remember_on(id, || Show::new(if on { 1.0 } else { 0.0 }, enter, exit));
        let mut s = state.get();
        (s.enter, s.exit) = (enter, exit);
        if s.on != on { s.go(on, self) }
        let more = s.tick(self);
        state.set(s);
        if !on && !more { return false }
        self.node_on(id, NodeKind::Box(Al::TL, false), mods.then(s.mods()), f);
        true
    }
    /// `AnimatedContent`: builds `f` for the value now, and for earlier ones until they have gone.
    /// `tr` gives how the new comes and the old goes.
    #[track_caller]
    pub fn swap<T: Clone + PartialEq + 'static>(
        &mut self, value: T, mods: M, align: Al, tr: impl FnOnce(&T, &T) -> (Tr, Tr), mut f: impl FnMut(&mut Ui, &T),
    ) {
        let id = self.id();
        let state = self.remember_on(id, || (0u32, vec![(0u32, value.clone(), Show::new(1.0, Tr::default(), Tr::default()))]));
        let (mut next, mut all) = state.get();
        let old = all.last().unwrap().1.clone();
        if old != value {
            let (enter, exit) = tr(&old, &value);
            for s in &mut all {
                s.2.exit = exit;
                s.2.go(false, self);
            }
            if let Some(i) = all.iter().position(|s| s.1 == value) {
                // Turned back before it had gone.
                let mut s = all.remove(i);
                s.2.enter = enter;
                s.2.go(true, self);
                all.push(s);
            } else {
                next += 1;
                let mut s = Show::new(0.0, enter, exit);
                s.go(true, self);
                all.push((next, value.clone(), s));
            }
        }
        let last = all.len() - 1;
        let mut i = 0;
        let mut kept = vec![];
        for mut s in all {
            let more = s.2.tick(self);
            if i == last || more { kept.push(s) }
            i += 1;
        }
        state.set((next, kept.clone()));
        self.node_on(id, NodeKind::Box(align, false), mods, |ui| {
            for (n, v, s) in &kept {
                ui.key(n, |ui| { ui.stack(s.mods(), align, |ui| f(ui, v)); });
            }
        });
    }
    /// One thing dissolving into the next.
    #[track_caller]
    pub fn crossfade<T: Clone + PartialEq + 'static>(&mut self, value: T, mods: M, ms: f32, f: impl FnMut(&mut Ui, &T)) {
        self.swap(value, mods, Al::TL, |_, _| (Tr::fade(tween(ms)), Tr::fade(tween(ms))), f);
    }
}

/// A line of text being edited.
#[derive(Clone, Default)]
pub struct Edit {
    pub text: String,
    /// Bytes: the caret, and where the selection began.
    pub caret: usize,
    pub anchor: usize,
    scroll: f32,
    moved: f64,
    undo: Vec<(String, usize)>,
}
impl Edit {
    pub fn new(text: &str) -> Edit {
        Edit { text: text.into(), caret: text.len(), anchor: text.len(), ..Edit::default() }
    }
    pub fn set(&mut self, text: &str) {
        self.text = text.into();
        self.caret = text.len();
        self.anchor = self.caret;
    }
    fn range(&self) -> std::ops::Range<usize> {
        self.caret.min(self.anchor)..self.caret.max(self.anchor)
    }
    fn put(&mut self, s: &str) {
        if self.undo.len() > 99 { self.undo.remove(0); }
        self.undo.push((self.text.clone(), self.caret));
        let r = self.range();
        self.text.replace_range(r.clone(), s);
        self.caret = r.start + s.len();
        self.anchor = self.caret;
    }
    fn step(&self, from: usize, back: bool, word: bool) -> usize {
        let t = &self.text;
        let prev = |i: usize| t[..i].char_indices().next_back().map_or(0, |c| c.0);
        let next = |i: usize| t[i..].chars().next().map_or(t.len(), |c| i + c.len_utf8());
        let mut i = from;
        if !word { return if back { prev(i) } else { next(i) } }
        let solid = |i: usize| t[i..].chars().next().is_some_and(char::is_alphanumeric);
        if back {
            while i > 0 && !solid(prev(i)) { i = prev(i) }
            while i > 0 && solid(prev(i)) { i = prev(i) }
        } else {
            while i < t.len() && solid(i) { i = next(i) }
            while i < t.len() && !solid(i) { i = next(i) }
        }
        i
    }
}
#[derive(Clone, Copy)]
pub struct FieldLook {
    pub text: TS,
    pub hint: Color,
    pub caret: Color,
    pub select: Color,
    pub password: bool,
    pub multi: bool,
}
#[derive(Default, Clone, Copy)]
pub struct FieldDid {
    pub changed: bool,
    pub enter: bool,
    pub focused: bool,
    pub id: u64,
}

impl Ui {
    /// `BasicTextField`: only the text and caret; what is around it is the caller's.
    #[track_caller]
    pub fn field(&mut self, mods: M, edit: &Var<Edit>, hint: &str, look: FieldLook) -> FieldDid {
        let id = self.id();
        self.field_on(id, mods, edit, hint, look)
    }
    pub fn field_on(&mut self, id: u64, mods: M, edit: &Var<Edit>, hint: &str, look: FieldLook) -> FieldDid {
        let mut did = FieldDid { id, ..Default::default() };
        let mut e = edit.0.borrow_mut();
        let e = &mut *e;
        e.caret = e.caret.min(e.text.len());
        e.anchor = e.anchor.min(e.text.len());
        while !e.text.is_char_boundary(e.caret) { e.caret -= 1 }
        while !e.text.is_char_boundary(e.anchor) { e.anchor -= 1 }
        let shown = |t: &str| if look.password { "\u{2022}".repeat(t.chars().count()) } else { t.to_string() };
        let to_shown = |t: &str, i: usize| if look.password { t[..i].chars().count() * 3 } else { i };
        let from_shown = |t: &str, i: usize| if look.password { t.char_indices().nth(i / 3).map_or(t.len(), |c| c.0) } else { i };
        let style = TS { wrap: look.multi, max: if look.multi { 0 } else { 1 }, ..look.text };
        let place = self.rect(id);
        let wide = place.map_or(INF, |b| b.w());

        let drag = self.drag_on(id);
        let click = self.click_on(id, true);
        if let Some((0, at)) = self.input.down {
            if place.is_some_and(|b| b.has(at)) && drag.hovered {
                self.focus = id;
                let laid = self.measure_text(&shown(&e.text), style, if look.multi { wide } else { INF });
                let b = place.unwrap();
                e.caret = from_shown(&e.text, laid.at(at.0 - b.0 + e.scroll, at.1 - b.1));
                if !self.input.mods.shift { e.anchor = e.caret }
                e.moved = self.now;
            }
        }
        if drag.on || drag.ended {
            if let Some(b) = place {
                let laid = self.measure_text(&shown(&e.text), style, if look.multi { wide } else { INF });
                e.caret = from_shown(&e.text, laid.at(drag.at.0 - b.0 + e.scroll, drag.at.1 - b.1));
                e.moved = self.now;
            }
        }
        if click.double {
            e.anchor = e.step(e.step(e.caret, false, false), true, true);
            e.caret = e.text[e.anchor..].find(|c: char| !c.is_alphanumeric()).map_or(e.text.len(), |i| e.anchor + i);
        }
        let focused = self.focus == id && self.input.focused;
        if self.focus == id {
            for s in std::mem::take(&mut self.input.typed) {
                let s: String = s.chars().filter(|c| !c.is_control()).collect();
                if !s.is_empty() {
                    e.put(&s);
                    did.changed = true;
                    e.moved = self.now;
                }
            }
            let keys = std::mem::take(&mut self.input.keys);
            for (key, mods) in keys {
                let was = e.text.clone();
                let mut kept = false;
                let mut to = None;
                match key {
                    Key::Left => to = Some(if e.caret != e.anchor && !mods.shift { e.range().start } else { e.step(e.caret, true, mods.ctrl) }),
                    Key::Right => to = Some(if e.caret != e.anchor && !mods.shift { e.range().end } else { e.step(e.caret, false, mods.ctrl) }),
                    Key::Home => to = Some(0),
                    Key::End => to = Some(e.text.len()),
                    Key::Back => {
                        if e.caret == e.anchor { e.anchor = e.step(e.caret, true, mods.ctrl) }
                        if e.caret != e.anchor { e.put("") }
                    }
                    Key::Delete => {
                        if e.caret == e.anchor { e.anchor = e.step(e.caret, false, mods.ctrl) }
                        if e.caret != e.anchor { e.put("") }
                    }
                    Key::Enter if look.multi && !mods.ctrl => e.put("\n"),
                    Key::Enter => did.enter = true,
                    Key::Char('a') if mods.ctrl => { e.anchor = 0; e.caret = e.text.len() }
                    Key::Char(c @ ('c' | 'x')) if mods.ctrl => {
                        let r = e.range();
                        if !r.is_empty() && !look.password {
                            self.copy(&e.text[r]);
                            if c == 'x' { e.put("") }
                        }
                    }
                    Key::Char('v') if mods.ctrl => {
                        if let Some(s) = self.pasted() {
                            let s = if look.multi { s.replace('\r', "") } else { s.replace(['\r', '\n'], " ") };
                            e.put(s.trim_end_matches('\n'));
                        }
                    }
                    Key::Char('z') if mods.ctrl => {
                        if let Some((t, c)) = e.undo.pop() { (e.text, e.caret, e.anchor) = (t, c, c) }
                    }
                    Key::Space if !mods.ctrl => {}
                    Key::Char(_) if !mods.ctrl && !mods.alt => {}
                    _ => kept = true,
                }
                if let Some(to) = to {
                    e.caret = to;
                    if !mods.shift { e.anchor = to }
                }
                if kept { self.input.keys.push((key, mods)) } else { e.moved = self.now }
                did.changed |= e.text != was;
            }
        }
        did.focused = focused;

        let composing = if focused { self.input.composing.clone() } else { String::new() };
        let mut text = shown(&e.text);
        let at = to_shown(&e.text, e.caret);
        text.insert_str(at, &composing);
        let laid = self.measure_text(&text, style, if look.multi { wide } else { INF });
        let caret_at = at + composing.len();
        let x = |laid: &Laid, i: usize| -> (f32, f32, f32) {
            if i == 0 || text.is_empty() {
                let h = laid.h / laid.lines as f32;
                return (0.0, 0.0, h);
            }
            let from = text[..i].char_indices().next_back().map_or(0, |c| c.0);
            laid.rects(from..i).last().map_or((0.0, 0.0, laid.h), |r| (r.right, r.top, r.bottom))
        };
        let (cx, ct, cb) = x(&laid, caret_at);
        if wide.is_finite() && !look.multi {
            let most = (laid.w + 2.0 * self.dp - wide).max(0.0);
            if cx - e.scroll > wide - 2.0 * self.dp { e.scroll = cx - wide + 2.0 * self.dp }
            if cx < e.scroll { e.scroll = cx }
            e.scroll = e.scroll.clamp(0.0, most);
        } else {
            e.scroll = 0.0;
        }
        let scroll = e.scroll;
        let r = e.range();
        let marks = if r.is_empty() || !composing.is_empty() { vec![] } else { laid.rects(to_shown(&e.text, r.start)..to_shown(&e.text, r.end)) };
        let blink = focused && (self.now - e.moved) % 1.0 < 0.5;
        if focused {
            let since = (self.now - e.moved) % 0.5;
            self.at_time(self.now + 0.5 - since + 0.005);
            if let Some(b) = place {
                self.caret = Some(Bounds(b.0 + cx - scroll, b.1 + ct, b.0 + cx - scroll + 1.0, b.1 + cb));
            }
        }
        let empty = text.is_empty();
        let hint_laid = empty.then(|| self.measure_text(hint, TS { ellipsis: true, max: 1, ..style }, wide));
        let tall = laid.h.max(hint_laid.as_ref().map_or(0.0, |h| h.h));
        let under = (!composing.is_empty()).then(|| laid.rects(at..caret_at)).unwrap_or_default();
        let color = look.text.color;
        self.space(
            mods.place(id).hit_with(id, hit::GRAB | hit::TAP, Cursor::Text).clip_box().fill_w().h_px(tall).draw(move |d| {
                d.c.translate((-scroll, 0.0));
                for r in &marks { d.c.draw_rect(r, &fill(look.select)); }
                if let Some(h) = &hint_laid { h.draw(d.c, 0.0, 0.0, |_| look.hint) }
                laid.draw(d.c, 0.0, 0.0, |_| color);
                for r in &under { d.line((r.left, r.bottom), (r.right, r.bottom), d.dp, false, color) }
                if blink {
                    let w = (1.5 * d.dp).round().max(1.0);
                    d.c.draw_rect(Rect::new(cx, ct, cx + w, cb), &fill(look.caret));
                }
            }),
        );
        did
    }
    pub fn copy(&mut self, s: &str) {
        if let Some(c) = self.clip() { let _ = c.set_text(s.to_string()); }
    }
    pub fn pasted(&mut self) -> Option<String> {
        self.clip()?.get_text().ok()
    }
    fn clip(&mut self) -> Option<&mut arboard::Clipboard> {
        if self.clipboard.is_none() { self.clipboard = arboard::Clipboard::new().ok() }
        self.clipboard.as_mut()
    }
}
