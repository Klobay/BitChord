//! The tree: built anew each frame by plain functions, laid out as Compose lays out, then painted.
use crate::anim::*;
use crate::geom::*;
use crate::image::Images;
use crate::modifier::*;
use crate::text::*;
use crate::theme::Theme;
use std::any::Any;
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet, VecDeque};
use std::hash::{Hash, Hasher};
use std::panic::Location;
use std::rc::Rc;

pub type Measure = Rc<dyn Fn(&mut Ui, &[usize], Con) -> (f32, f32)>;
pub enum NodeKind {
    Row(Arr, f32),
    Column(Arr, f32),
    Box(Al, bool),
    Text(Rc<Vec<(String, TS)>>, Rc<RefCell<Option<Rc<Laid>>>>),
    Space,
    /// Places its children itself, having measured them.
    Custom(Measure),
    /// Children measured and placed while they were built (lists).
    Set(Rc<Cell<(f32, f32)>>, Rc<Cell<(f32, f32)>>),
}
#[derive(Clone, Copy, Default, Debug)]
pub struct Geo {
    w: f32,
    h: f32,
    dx: f32,
    dy: f32,
}
pub struct Node {
    /// The same from frame to frame, 0 when it has none.
    id: u64,
    kind: NodeKind,
    mods: M,
    geo: Vec<Geo>,
    pub children: Vec<usize>,
    /// Outer size, and place within the parent.
    pub w: f32,
    pub h: f32,
    pub x: f32,
    pub y: f32,
    cw: f32,
    ch: f32,
}

#[derive(Default)]
struct Scope {
    id: u64,
    seen: Vec<(u64, u32)>,
}
struct Held {
    value: Box<dyn Any>,
    seen: u64,
}

/// A remembered value that can be carried into closures.
pub struct Var<T>(pub Rc<RefCell<T>>);
impl<T> Clone for Var<T> {
    fn clone(&self) -> Self {
        Var(self.0.clone())
    }
}
impl<T: Clone> Var<T> {
    pub fn get(&self) -> T {
        self.0.borrow().clone()
    }
}
impl<T: Default> Default for Var<T> {
    fn default() -> Self { Var::new(T::default()) }
}
impl<T> Var<T> {
    pub fn new(v: T) -> Self {
        Var(Rc::new(RefCell::new(v)))
    }
    pub fn set(&self, v: T) {
        *self.0.borrow_mut() = v;
    }
    pub fn with<R>(&self, f: impl FnOnce(&mut T) -> R) -> R {
        f(&mut self.0.borrow_mut())
    }
}

/// What the pointer is doing to one clickable thing.
#[derive(Clone, Copy, Debug)]
pub struct Click {
    pub id: u64,
    pub enabled: bool,
    pub clicked: bool,
    pub double: bool,
    /// Held down for long, or clicked with the other button.
    pub held: bool,
    pub hovered: bool,
    pub pressed: bool,
    pub over: f32,
    pub down: f32,
    pub ink: Color,
    /// Where it was clicked, in the window.
    pub at: (f32, f32),
}
/// What a drag is doing.
#[derive(Clone, Copy, Debug, Default)]
pub struct Drag {
    pub id: u64,
    pub on: bool,
    pub started: bool,
    pub ended: bool,
    /// Moved since the last frame, and since it began.
    pub dx: f32,
    pub dy: f32,
    pub total: (f32, f32),
    pub at: (f32, f32),
    pub speed: (f32, f32),
    pub hovered: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Key {
    Enter, Escape, Space, Tab, Back, Delete, Left, Right, Up, Down, Home, End, PageUp, PageDown,
    F(u8), Char(char), MediaPlay, MediaNext, MediaPrevious, MediaStop, BrowserBack, BrowserForward,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Mods {
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
}
#[derive(Clone, Debug)]
pub enum Event {
    Move(f32, f32),
    Leave,
    /// 0 is the main button, 1 the other, 2 the middle, 3 back, 4 forward.
    Down(u8),
    Up(u8),
    /// Notches from a wheel; pixels from a touchpad.
    Wheel(f32, f32, bool),
    Key(Key, Mods),
    Typed(String),
    /// Being composed in an input method, and the caret in it.
    Compose(String),
    Focus(bool),
}

#[derive(Clone, Copy)]
struct Hot {
    id: u64,
    kind: u8,
    cursor: Cursor,
    rect: Bounds,
    clip: Bounds,
}
/// Left, top, right, bottom, in the window.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Bounds(pub f32, pub f32, pub f32, pub f32);
impl Bounds {
    pub const ALL: Bounds = Bounds(-1e9, -1e9, 1e9, 1e9);
    pub fn has(&self, p: (f32, f32)) -> bool {
        p.0 >= self.0 && p.0 < self.2 && p.1 >= self.1 && p.1 < self.3
    }
    pub fn and(self, o: Bounds) -> Bounds {
        Bounds(self.0.max(o.0), self.1.max(o.1), self.2.min(o.2), self.3.min(o.3))
    }
    pub fn empty(&self) -> bool {
        self.2 <= self.0 || self.3 <= self.1
    }
    pub fn w(&self) -> f32 {
        self.2 - self.0
    }
    pub fn h(&self) -> f32 {
        self.3 - self.1
    }
    pub fn rect(&self) -> skia_safe::Rect {
        skia_safe::Rect::new(self.0, self.1, self.2, self.3)
    }
    pub fn mid(&self) -> (f32, f32) {
        ((self.0 + self.2) / 2.0, (self.1 + self.3) / 2.0)
    }
}

struct Press {
    button: u8,
    tap: u64,
    drag: u64,
    from: (f32, f32),
    last: (f32, f32),
    since: f64,
    dragging: bool,
    just: bool,
    long: bool,
    speed: Speed,
}

/// The pointer and keys, as one build sees them.
#[derive(Default)]
pub struct Input {
    pub at: Option<(f32, f32)>,
    pub keys: Vec<(Key, Mods)>,
    pub typed: Vec<String>,
    pub composing: String,
    pub mods: Mods,
    pub focused: bool,
    /// Any button went down in this build, and where.
    pub down: Option<(u8, (f32, f32))>,
    clicked: Option<(u64, (f32, f32))>,
    double: Option<u64>,
    held: Option<(u64, (f32, f32))>,
    ended: Option<(u64, Drag)>,
    moved: (f32, f32),
    press: Option<Press>,
    last_click: Option<(u64, f64, (f32, f32))>,
    pub(crate) wheel: Vec<(u64, f32, bool)>,
}

/// What was clicked or held last: where it was and, when held, how it looked.
#[derive(Clone)]
pub struct Picked {
    pub id: u64,
    pub rect: Bounds,
    pub held: bool,
    pub image: Option<skia_safe::Image>,
    /// How much of its left and right isn't part of the picture, in dp.
    trim: (f32, f32),
}

pub struct Ui {
    pub nodes: Vec<Node>,
    open: Vec<usize>,
    scopes: Vec<Scope>,
    state: HashMap<u64, Held, FxBuild>,
    overlays: Vec<usize>,
    root: usize,
    pub now: f64,
    /// Seconds since the last frame, no more than a twentieth.
    pub dt: f32,
    /// Seconds between two pictures of the screen.
    pub period: f64,
    pub w: f32,
    pub h: f32,
    /// Pixels per dp.
    pub dp: f32,
    build: u64,
    /// Another frame is wanted: right away, or at some time.
    pub busy: bool,
    pub wake: f64,
    /// This frame must be built again before it is shown.
    pub again: bool,
    hot: Vec<Hot>,
    hovered: HashSet<u64>,
    places: HashMap<u64, Bounds, FxBuild>,
    /// Drawn without a graphics card.
    pub soft: bool,
    /// Layers drawn before, and whether this frame has used them.
    stills: HashMap<u64, (skia_safe::Image, bool), FxBuild>,
    /// How large what is drawn scaled was in the last frame, and whether it was seen in this one.
    scales: HashMap<u64, ((f32, f32), bool), FxBuild>,
    pub input: Input,
    events: VecDeque<Event>,
    pub fonts: Fonts,
    pub images: Images,
    pub theme: Theme,
    /// Text and icon colour where none is given.
    pub ink: Color,
    pub still: bool,
    pub focus: u64,
    pub cursor: Cursor,
    pub clipboard: Option<arboard::Clipboard>,
    /// Where text is being typed, for the input method's window.
    pub caret: Option<Bounds>,
    pub win: crate::window::Win,
    pub picked: Option<Picked>,
    /// Since which build part of the window is left out, and what it remembers is to stay.
    resting: Option<u64>,
    paint_clip: Bounds,
}

#[derive(Default, Clone, Copy)]
pub struct Fx(u64);
impl Hasher for Fx {
    fn finish(&self) -> u64 {
        self.0 ^ (self.0 >> 29)
    }
    fn write(&mut self, bytes: &[u8]) {
        for chunk in bytes.chunks(8) {
            let mut b = [0u8; 8];
            b[..chunk.len()].copy_from_slice(chunk);
            self.write_u64(u64::from_le_bytes(b) ^ ((chunk.len() as u64) << 56));
        }
    }
    fn write_u8(&mut self, v: u8) { self.write_u64(v as u64) }
    fn write_u32(&mut self, v: u32) { self.write_u64(v as u64) }
    fn write_usize(&mut self, v: usize) { self.write_u64(v as u64) }
    fn write_u64(&mut self, v: u64) {
        self.0 = (self.0.rotate_left(23) ^ v).wrapping_mul(0x9E37_79B9_7F4A_7C15);
        self.0 ^= self.0 >> 32;
    }
}
#[derive(Default, Clone, Copy)]
pub struct FxBuild;
impl std::hash::BuildHasher for FxBuild {
    type Hasher = Fx;
    fn build_hasher(&self) -> Fx {
        Fx::default()
    }
}
pub fn hash(v: impl Hash) -> u64 {
    let mut h = Fx::default();
    v.hash(&mut h);
    h.finish()
}

const DOUBLE_CLICK: f64 = 0.4;
const LONG_PRESS: f64 = 0.5;
const SLOP: f32 = 4.0;

impl Ui {
    pub fn new(fonts: Fonts, images: Images) -> Ui {
        Ui {
            nodes: vec![], open: vec![], scopes: vec![], state: Default::default(), overlays: vec![], root: 0, now: 0.0, dt: 0.0, period: 1.0 / 60.0,
            w: 0.0, h: 0.0, dp: 1.0, build: 0, busy: false, wake: f64::INFINITY, again: false, hot: vec![],
            hovered: Default::default(), places: Default::default(), soft: false, stills: Default::default(), scales: Default::default(), input: Input { focused: true, ..Default::default() },
            events: Default::default(), fonts, images, theme: Theme::dark(), ink: WHITE, still: false, focus: 0,
            cursor: Cursor::Arrow, clipboard: None, caret: None, win: Default::default(), picked: None, resting: None, paint_clip: Bounds::ALL,
        }
    }

    // ── Frames ──

    pub fn push(&mut self, e: Event) {
        if let (Event::Move(..), Some(Event::Move(..))) = (&e, self.events.back()) {
            self.events.pop_back();
        }
        self.events.push_back(e);
    }
    /// Builds, once for each click or key that came in and again while something asks for it, then lays out.
    pub fn frame(&mut self, now: f64, w: f32, h: f32, dp: f32, f: &mut dyn FnMut(&mut Ui)) {
        // What begins to move after a rest begins with one step, however long the rest was.
        self.dt = ((now - self.now) as f32).clamp(0.0, if self.busy { 0.05 } else { self.period as f32 });
        self.now = now;
        // Room for what three windows full of pictures take: as much as can be seen, and what was seen last.
        self.images.limit = ((w * h) as usize * 12).clamp(20 << 20, 64 << 20);
        let more = self.images.collect(now);
        (self.w, self.h, self.dp) = (w, h, dp);
        self.busy = more;
        self.wake = f64::INFINITY;
        let mut rounds = 0;
        loop {
            self.take_events();
            self.once(f);
            rounds += 1;
            self.dt = 0.0;
            if self.events.is_empty() && (!self.again || rounds >= 6) {
                break;
            }
        }
        if self.again {
            self.busy = true;
        }
        self.fonts.sweep();
        self.images.sweep(self.now);
    }
    /// What is held on to, for whoever looks for where the memory goes.
    pub(crate) fn holds(&self) -> String {
        format!("pictures {}, texts {}, remembered {}, stills {}", self.images.holds(), self.fonts.holds(), self.state.len(), self.stills.len())
    }
    /// Leaves out what a frame that could not be finished was about, so that the next one doesn't fail on it too.
    /// What was drawn on a graphics card that is gone.
    pub(crate) fn forget_pictures(&mut self) {
        self.stills.clear();
        if let Some(p) = &mut self.picked { p.image = None }
    }
    pub(crate) fn after_panic(&mut self) {
        self.events.clear();
        self.input.keys.clear();
        self.input.typed.clear();
        self.input.wheel.clear();
        self.release();
        self.resting = None;
    }
    fn once(&mut self, f: &mut dyn FnMut(&mut Ui)) {
        self.build += 1;
        self.again = false;
        self.nodes.clear();
        self.open.clear();
        self.overlays.clear();
        self.scopes.clear();
        self.scopes.push(Scope { id: 1, seen: vec![] });
        self.cursor = Cursor::Arrow;
        self.caret = None;
        self.root = 0;
        self.nodes.push(Node::new(NodeKind::Box(Al::TL, false), m()));
        self.open.push(0);
        f(self);
        let all = Con::exact(self.w, self.h);
        self.measure(0, all);
        for i in 0..self.overlays.len() {
            self.measure(self.overlays[i], all);
        }
        self.places.clear();
        self.hot.clear();
        self.walk(None);
        let from = self.resting.unwrap_or(self.build);
        self.state.retain(|_, s| s.seen + 1 >= from);
        self.input.keys.clear();
        self.input.typed.clear();
        self.input.down = None;
        self.input.clicked = None;
        self.input.double = None;
        self.input.held = None;
        self.input.ended = None;
        self.input.moved = (0.0, 0.0);
        self.input.wheel.clear();
        if let Some(p) = &mut self.input.press {
            p.just = false;
        }
        self.point();
    }
    pub fn paint(&mut self, canvas: &skia_safe::Canvas) {
        self.walk(Some(canvas));
        self.stills.retain(|_, s| std::mem::take(&mut s.1));
        self.scales.retain(|_, s| std::mem::take(&mut s.1));
    }
    fn walk(&mut self, canvas: Option<&skia_safe::Canvas>) {
        let nodes = std::mem::take(&mut self.nodes);
        self.paint_clip = Bounds::ALL;
        let at = At { x: 0.0, y: 0.0, s: (1.0, 1.0), clip: Bounds(0.0, 0.0, self.w, self.h) };
        self.paint_node(&nodes, self.root, canvas, at);
        for i in 0..self.overlays.len() {
            self.paint_node(&nodes, self.overlays[i], canvas, at);
        }
        self.nodes = nodes;
    }

    /// While part of the window is covered and not built, keeps what is remembered there for when it is again.
    pub fn rest(&mut self, on: bool) {
        self.resting = if on { self.resting.or(Some(self.build)) } else { None };
    }
    /// Asks for the next frame.
    pub fn animate(&mut self) {
        self.busy = true;
    }
    pub fn at_time(&mut self, t: f64) {
        self.wake = self.wake.min(t);
    }

    // ── Input ──

    /// Takes events up to and including the first that a build must see by itself.
    fn take_events(&mut self) {
        while let Some(e) = self.events.pop_front() {
            match e {
                Event::Move(x, y) => {
                    self.input.at = Some((x, y));
                    let now = self.now;
                    if let Some(p) = &mut self.input.press {
                        p.speed.add(now, x, y);
                        if !p.dragging {
                            let far = (x - p.from.0).hypot(y - p.from.1) > SLOP * self.dp;
                            if far {
                                if p.drag != 0 && !p.long {
                                    p.dragging = true;
                                    p.just = true;
                                    p.last = p.from;
                                }
                            }
                        }
                        if p.dragging {
                            self.input.moved.0 += x - p.last.0;
                            self.input.moved.1 += y - p.last.1;
                            p.last = (x, y);
                        }
                    }
                    self.point();
                    // What it left must hear so before a button goes down.
                    if self.events.front().is_some_and(|e| matches!(e, Event::Down(_))) { return }
                }
                Event::Leave => {
                    if self.input.press.is_none() {
                        self.input.at = None;
                    }
                    self.point();
                }
                Event::Down(button) => {
                    let Some(at) = self.input.at else { continue };
                    self.input.down = Some((button, at));
                    let (mut tap, mut drag, mut grab) = (0, 0, false);
                    for h in self.hot.iter().rev() {
                        if !h.rect.has(at) || !h.clip.has(at) { continue }
                        if h.kind & hit::TAP != 0 && tap == 0 && drag == 0 { tap = h.id }
                        if h.kind & (hit::DRAG | hit::GRAB) != 0 && drag == 0 && (tap == 0 || h.kind & hit::GRAB == 0) {
                            drag = h.id;
                            grab = h.kind & hit::GRAB != 0;
                        }
                        if h.kind & hit::BLOCK != 0 { break }
                    }
                    if button == 1 {
                        if tap != 0 { self.input.held = Some((tap, at)); self.pick(tap, true) }
                    } else if button == 0 {
                        let mut speed = Speed::default();
                        speed.add(self.now, at.0, at.1);
                        self.input.press = Some(Press {
                            button, tap, drag, from: at, last: at, since: self.now, dragging: grab, just: true, long: false, speed,
                        });
                    }
                    return;
                }
                Event::Up(button) => {
                    let Some(at) = self.input.at else { continue };
                    if self.input.press.as_ref().is_some_and(|p| p.button == button) {
                        let p = self.input.press.take().unwrap();
                        if p.dragging {
                            let speed = p.speed.get(self.now);
                            let total = (at.0 - p.from.0, at.1 - p.from.1);
                            self.input.ended = Some((p.drag, Drag { id: p.drag, ended: true, at, total, speed, ..Default::default() }));
                        } else if p.tap != 0 && !p.long && self.over(p.tap, at) {
                            self.input.clicked = Some((p.tap, at));
                            self.pick(p.tap, false);
                            let again = self.input.last_click.is_some_and(|(id, t, w)| {
                                id == p.tap && self.now - t < DOUBLE_CLICK && (w.0 - at.0).hypot(w.1 - at.1) < 8.0 * self.dp
                            });
                            self.input.double = again.then_some(p.tap);
                            self.input.last_click = if again { None } else { Some((p.tap, self.now, at)) };
                        }
                        return;
                    }
                }
                Event::Wheel(x, y, exact) => {
                    let Some(at) = self.input.at else { continue };
                    let (x, y) = if self.input.mods.shift && x == 0.0 { (y, 0.0) } else { (x, y) };
                    for (d, kind) in [(x, hit::SCROLL_H), (y, hit::SCROLL_V)] {
                        if d == 0.0 { continue }
                        for h in self.hot.iter().rev() {
                            if !h.rect.has(at) || !h.clip.has(at) { continue }
                            if h.kind & kind != 0 {
                                self.input.wheel.push((h.id, d, exact));
                                break;
                            }
                            if h.kind & hit::BLOCK != 0 { break }
                        }
                    }
                }
                Event::Key(key, mods) => {
                    self.input.mods = mods;
                    self.input.keys.push((key, mods));
                    return;
                }
                Event::Typed(s) => {
                    self.input.composing.clear();
                    self.input.typed.push(s);
                    return;
                }
                Event::Compose(s) => self.input.composing = s,
                Event::Focus(on) => {
                    self.input.focused = on;
                    if !on { self.input.mods = Mods::default() }
                }
            }
        }
        let now = self.now;
        let mut held = None;
        if let Some(p) = &mut self.input.press {
            if !p.dragging && !p.long && p.tap != 0 {
                if now - p.since >= LONG_PRESS {
                    p.long = true;
                    held = Some((p.tap, p.from));
                } else {
                    self.wake = self.wake.min(p.since + LONG_PRESS);
                }
            }
        }
        if let Some(h) = held {
            if self.over(h.0, h.1) { self.input.held = Some(h); self.pick(h.0, true) }
        }
    }
    fn pick(&mut self, id: u64, held: bool) {
        let Some(h) = self.hot.iter().rev().find(|h| h.id == id) else { return };
        self.picked = Some(Picked { id, rect: h.rect, held, image: None, trim: (0.0, 0.0) });
    }
    /// True while a picture is about to be made of what is held, if that is `id`: what isn't to be on it
    /// is left out then. `trim` is how much of its sides is only room around it.
    pub fn lifting(&mut self, id: u64, trim: (f32, f32)) -> bool {
        match &mut self.picked {
            Some(p) if p.id == id && p.held && p.image.is_none() => { p.trim = trim; true }
            _ => false,
        }
    }
    pub fn set_mods(&mut self, mods: Mods) {
        self.input.mods = mods;
    }
    fn over(&self, id: u64, at: (f32, f32)) -> bool {
        self.hot.iter().any(|h| h.id == id && h.rect.has(at) && h.clip.has(at))
    }
    /// Takes in where the pointer is without a frame, if nothing looks different for it.
    pub fn passes(&mut self, at: (f32, f32)) -> bool {
        if self.input.press.is_some() || !self.events.is_empty() { return false }
        let (now, cursor) = self.under(Some(at));
        if now != self.hovered || cursor != self.cursor { return false }
        self.input.at = Some(at);
        true
    }
    /// Works out what the pointer is over.
    fn point(&mut self) {
        let (now, cursor) = self.under(self.input.at);
        self.cursor = cursor;
        if now != self.hovered {
            self.hovered = now;
            self.busy = true;
        }
    }
    fn under(&self, at: Option<(f32, f32)>) -> (HashSet<u64>, Cursor) {
        let mut now = HashSet::new();
        let mut cursor = Cursor::Arrow;
        if let Some(at) = at {
            let mut tapped = false;
            for h in self.hot.iter().rev() {
                if !h.rect.has(at) || !h.clip.has(at) { continue }
                if h.cursor != Cursor::Arrow && cursor == Cursor::Arrow && !tapped { cursor = h.cursor }
                if h.kind & hit::TAP != 0 {
                    if !tapped { now.insert(h.id); }
                    tapped = true;
                }
                if h.kind & (hit::HOVER | hit::DRAG | hit::GRAB) != 0 { now.insert(h.id); }
                if h.kind & hit::BLOCK != 0 { break }
            }
        }
        (now, cursor)
    }
    pub fn is_over(&self, id: u64) -> bool {
        self.hovered.contains(&id)
    }
    /// Takes a key for itself, so nothing else acts on it.
    pub fn take_key(&mut self, key: Key) -> Option<Mods> {
        let i = self.input.keys.iter().position(|k| k.0 == key)?;
        Some(self.input.keys.remove(i).1)
    }

    #[track_caller]
    pub fn click(&mut self) -> Click {
        let id = self.id();
        self.click_on(id, true)
    }
    #[track_caller]
    pub fn click_if(&mut self, enabled: bool) -> Click {
        let id = self.id();
        self.click_on(id, enabled)
    }
    pub fn click_on(&mut self, id: u64, enabled: bool) -> Click {
        let hovered = enabled && self.hovered.contains(&id);
        let press = self.input.press.as_ref().filter(|p| enabled && p.tap == id && !p.dragging && !p.long);
        let pressed = press.is_some();
        let over = self.anim_on(hash((id, 1)), if hovered { 1.0 } else { 0.0 }, tween(160.0));
        let down = self.anim_on(hash((id, 2)), if pressed { 1.0 } else { 0.0 }, spring(0.6, 700.0));
        let clicked = self.input.clicked.filter(|c| enabled && c.0 == id);
        let held = self.input.held.filter(|c| enabled && c.0 == id);
        Click {
            id, enabled, clicked: clicked.is_some(), double: enabled && self.input.double == Some(id), held: held.is_some(), hovered,
            pressed, over, down, ink: self.theme.on_surface, at: clicked.or(held).map_or((0.0, 0.0), |c| c.1),
        }
    }
    #[track_caller]
    pub fn drag(&mut self) -> Drag {
        let id = self.id();
        self.drag_on(id)
    }
    pub fn drag_on(&mut self, id: u64) -> Drag {
        let hovered = self.hovered.contains(&id);
        if let Some((_, d)) = self.input.ended.filter(|e| e.0 == id) {
            return Drag { hovered, dx: self.input.moved.0, dy: self.input.moved.1, ..d };
        }
        match &self.input.press {
            Some(p) if p.drag == id && p.dragging => {
                let at = self.input.at.unwrap_or(p.last);
                Drag {
                    id, on: true, started: p.just, ended: false, dx: self.input.moved.0, dy: self.input.moved.1,
                    total: (at.0 - p.from.0, at.1 - p.from.1), at, speed: p.speed.get(self.now), hovered,
                }
            }
            _ => Drag { id, hovered, ..Default::default() },
        }
    }
    /// Where the pointer is while its button is down.
    pub fn pressing_at(&self) -> Option<(f32, f32)> { self.input.press.as_ref().map(|p| self.input.at.unwrap_or(p.last)) }
    /// Forgets a button that is held: the system has taken it over.
    pub fn release(&mut self) {
        self.input.press = None;
    }
    /// Whether anything is being dragged or held.
    pub fn pressing(&self) -> bool {
        self.input.press.is_some()
    }

    // ── What is remembered ──

    /// A name for the place in the code that asks, within the part of the tree being built.
    #[track_caller]
    pub fn id(&mut self) -> u64 {
        self.id_at(Location::caller())
    }
    pub fn id_at(&mut self, at: &Location) -> u64 {
        // By what the file is called, not where that is kept: a Windows build holds the name several times over, and
        // what is remembered would be lost, and what moves would jump, whenever another copy of the same code runs.
        let loc = hash((at.file(), at.line(), at.column()));
        let scope = self.scopes.last_mut().unwrap();
        let nth = match scope.seen.iter_mut().find(|s| s.0 == loc) {
            Some(s) => { s.1 += 1; s.1 }
            None => { scope.seen.push((loc, 0)); 0 }
        };
        hash((scope.id, loc, nth))
    }
    /// Everything `f` builds belongs to `key`, wherever in the order it comes.
    pub fn key<R>(&mut self, key: impl Hash, f: impl FnOnce(&mut Ui) -> R) -> R {
        let id = hash((self.scopes.last().unwrap().id, hash(key)));
        self.within(id, f)
    }
    pub fn within<R>(&mut self, id: u64, f: impl FnOnce(&mut Ui) -> R) -> R {
        self.scopes.push(Scope { id, seen: vec![] });
        let out = f(self);
        self.scopes.pop();
        out
    }
    #[track_caller]
    pub fn remember<T: 'static>(&mut self, init: impl FnOnce() -> T) -> Var<T> {
        let id = self.id();
        self.remember_on(id, init)
    }
    pub fn remember_on<T: 'static>(&mut self, id: u64, init: impl FnOnce() -> T) -> Var<T> {
        let build = self.build;
        let id = hash((id, std::any::TypeId::of::<T>()));
        let held = self.state.entry(id).or_insert_with(|| Held { value: Box::new(Var::new(init())), seen: build });
        held.seen = build;
        held.value.downcast_ref::<Var<T>>().unwrap().clone()
    }
    /// Remembers for as long as `key` is the same.
    #[track_caller]
    pub fn remember_for<T: 'static>(&mut self, key: impl Hash, init: impl FnOnce() -> T) -> Var<T> {
        let id = self.id();
        self.remember_on(hash((id, hash(key))), init)
    }
    /// True in the first build of this place, and whenever `key` has changed.
    #[track_caller]
    pub fn changed(&mut self, key: impl Hash) -> bool {
        let id = self.id();
        let key = hash(key);
        let was = self.remember_on(id, || None::<u64>);
        let new = was.get() != Some(key);
        was.set(Some(key));
        new
    }

    /// `animateFloatAsState`.
    #[track_caller]
    pub fn anim(&mut self, target: f32, spec: Spec) -> f32 {
        let id = self.id();
        self.anim_on(id, target, spec)
    }
    pub fn anim_on(&mut self, id: u64, target: f32, spec: Spec) -> f32 {
        let a = self.remember_on(id, || Anim::new(target));
        let mut a = a.0.borrow_mut();
        a.to(target, if self.still { Spec::Snap } else { spec }, self.now);
        self.run(&mut a)
    }
    /// Brings an animation up to now and keeps frames coming while it moves.
    pub fn run(&mut self, a: &mut Anim) -> f32 {
        if a.tick(self.now) {
            self.busy = true;
        }
        a.value
    }
    #[track_caller]
    pub fn anim_color(&mut self, target: Color, spec: Spec) -> Color {
        let id = self.id();
        let ends = self.remember_on(id, || (target, target));
        let (from, to) = ends.get();
        let run = self.remember_on(id, || Anim::new(1.0));
        let mut a = run.0.borrow_mut();
        let now = from.mix(to, a.value);
        if to != target {
            ends.set((now, target));
            a.snap(0.0);
            a.to(1.0, if self.still { Spec::Snap } else { spec }, self.now);
        }
        let t = self.run(&mut a);
        let (from, to) = ends.get();
        from.mix(to, t)
    }
    /// A share of an endless loop, 0 to 1, drawn about `fps` times a second.
    pub fn looped(&mut self, ms: f64, fps: f64) -> f32 {
        if self.still {
            return 0.0;
        }
        self.at_time(self.now + 1.0 / fps);
        ((self.now * 1000.0 / ms) % 1.0) as f32
    }

    // ── Building ──

    #[track_caller]
    pub fn node(&mut self, kind: NodeKind, mods: M, f: impl FnOnce(&mut Ui)) -> usize {
        let id = self.id();
        self.node_on(id, kind, mods, f)
    }
    pub fn node_on(&mut self, id: u64, kind: NodeKind, mods: M, f: impl FnOnce(&mut Ui)) -> usize {
        let n = self.leaf(kind, mods);
        self.nodes[n].id = id;
        self.open.push(n);
        self.within(id, f);
        self.open.pop();
        n
    }
    fn leaf(&mut self, kind: NodeKind, mods: M) -> usize {
        let n = self.nodes.len();
        self.nodes.push(Node::new(kind, mods));
        if let Some(&p) = self.open.last() {
            self.nodes[p].children.push(n);
        }
        n
    }
    /// Builds a subtree that hangs from nothing yet; the caller places it.
    pub fn loose(&mut self, f: impl FnOnce(&mut Ui)) -> Vec<usize> {
        let n = self.nodes.len();
        self.nodes.push(Node::new(NodeKind::Space, m()));
        self.open.push(n);
        f(self);
        self.open.pop();
        std::mem::take(&mut self.nodes[n].children)
    }
    pub fn adopt(&mut self, parent: usize, child: usize) {
        self.nodes[parent].children.push(child);
    }
    #[track_caller]
    pub fn row(&mut self, mods: M, arr: Arr, align: f32, f: impl FnOnce(&mut Ui)) -> usize {
        self.node(NodeKind::Row(arr, align), mods, f)
    }
    #[track_caller]
    pub fn col(&mut self, mods: M, arr: Arr, align: f32, f: impl FnOnce(&mut Ui)) -> usize {
        self.node(NodeKind::Column(arr, align), mods, f)
    }
    #[track_caller]
    pub fn stack(&mut self, mods: M, align: Al, f: impl FnOnce(&mut Ui)) -> usize {
        self.node(NodeKind::Box(align, false), mods, f)
    }
    /// A box that hands its least size on to its children (`propagateMinConstraints`).
    #[track_caller]
    pub fn stack_min(&mut self, mods: M, align: Al, f: impl FnOnce(&mut Ui)) -> usize {
        self.node(NodeKind::Box(align, true), mods, f)
    }
    pub fn space(&mut self, mods: M) {
        self.leaf(NodeKind::Space, mods);
    }
    pub fn gap_h(&mut self, h: f32) {
        self.space(m().h(h));
    }
    pub fn gap_w(&mut self, w: f32) {
        self.space(m().w(w));
    }
    pub fn text(&mut self, mods: M, s: impl Into<String>, style: TS) -> Rc<RefCell<Option<Rc<Laid>>>> {
        self.rich(mods, vec![(s.into(), style)])
    }
    /// Text in several styles; the first says how the whole is set.
    pub fn rich(&mut self, mods: M, spans: Vec<(String, TS)>) -> Rc<RefCell<Option<Rc<Laid>>>> {
        let laid = Rc::new(RefCell::new(None));
        self.leaf(NodeKind::Text(Rc::new(spans), laid.clone()), mods);
        laid
    }
    #[track_caller]
    pub fn custom(&mut self, mods: M, measure: Measure, f: impl FnOnce(&mut Ui)) -> usize {
        self.node(NodeKind::Custom(measure), mods, f)
    }
    /// Over everything else in the window, in the order asked for.
    #[track_caller]
    pub fn overlay(&mut self, f: impl FnOnce(&mut Ui)) {
        let id = self.id();
        let n = self.nodes.len();
        self.nodes.push(Node::new(NodeKind::Box(Al::TL, false), m().fill()));
        self.overlays.push(n);
        let open = std::mem::replace(&mut self.open, vec![n]);
        self.within(id, f);
        self.open = open;
    }
    pub fn with_ink<R>(&mut self, ink: Color, f: impl FnOnce(&mut Ui) -> R) -> R {
        let was = std::mem::replace(&mut self.ink, ink);
        let out = f(self);
        self.ink = was;
        out
    }
    /// Where something marked with `M::place` was in the last frame.
    pub fn rect(&self, id: u64) -> Option<Bounds> {
        self.places.get(&id).copied()
    }
    /// How large text would be.
    pub fn measure_text(&mut self, s: &str, style: TS, maxw: f32) -> Rc<Laid> {
        let dp = self.dp;
        self.fonts.lay(&[(s, style)], 0.0, maxw, dp)
    }
    /// `dp.roundToPx()`.
    pub fn px(&self, dp: f32) -> f32 {
        if dp.is_finite() { (dp * self.dp).round() } else { dp }
    }

    // ── Layout ──

    pub fn measure(&mut self, n: usize, con: Con) -> (f32, f32) {
        let count = self.nodes[n].mods.list.len();
        self.nodes[n].geo.clear();
        self.nodes[n].geo.resize(count, Geo::default());
        let (w, h) = self.measure_from(n, 0, con);
        let node = &mut self.nodes[n];
        (node.w, node.h) = (w, h);
        (w, h)
    }
    fn measure_from(&mut self, n: usize, from: usize, con: Con) -> (f32, f32) {
        let count = self.nodes[n].mods.list.len();
        for i in from..count {
            if let Mod::Lay(lay) = self.nodes[n].mods.list[i] {
                let geo = self.measure_lay(n, i, lay, con);
                self.nodes[n].geo[i] = geo;
                // Those before it that only draw are as large as it is.
                for k in from..i {
                    self.nodes[n].geo[k] = Geo { w: geo.w, h: geo.h, dx: 0.0, dy: 0.0 };
                }
                return (geo.w, geo.h);
            }
        }
        let (w, h) = self.measure_content(n, con);
        let node = &mut self.nodes[n];
        (node.cw, node.ch) = (w, h);
        for k in from..count {
            node.geo[k] = Geo { w, h, dx: 0.0, dy: 0.0 };
        }
        (w, h)
    }
    fn measure_lay(&mut self, n: usize, i: usize, lay: Lay, con: Con) -> Geo {
        let px = |v: f32, dp: f32| if v.is_finite() { (v * dp).round() } else { v };
        let dp = self.dp;
        let inner = |ui: &mut Ui, c: Con| ui.measure_from(n, i + 1, c);
        match lay {
            Lay::Pad(..) | Lay::PadPx(..) => {
                let (l, t, r, b) = match lay {
                    Lay::Pad(l, t, r, b) => (px(l, dp), px(t, dp), px(r, dp), px(b, dp)),
                    Lay::PadPx(l, t, r, b) => (l.round(), t.round(), r.round(), b.round()),
                    _ => unreachable!(),
                };
                let (w, h) = inner(self, con.less(l + r, t + b));
                Geo { w: con.w(w + l + r), h: con.h(h + t + b), dx: l, dy: t }
            }
            Lay::Size(w, h) | Lay::SizePx(w, h) => {
                let exact = matches!(lay, Lay::SizePx(..));
                let at = |v: f32| if exact { v.round() } else { px(v, dp) };
                let mut c = con;
                if let Some(w) = w { let w = con.w(at(w)); (c.minw, c.maxw) = (w, w) }
                if let Some(h) = h { let h = con.h(at(h)); (c.minh, c.maxh) = (h, h) }
                let (iw, ih) = inner(self, c);
                Geo { w: iw, h: ih, dx: 0.0, dy: 0.0 }
            }
            Lay::ReqSize(w, h) => {
                let mut c = con;
                if let Some(w) = w { let w = px(w, dp); (c.minw, c.maxw) = (w, w) }
                if let Some(h) = h { let h = px(h, dp); (c.minh, c.maxh) = (h, h) }
                let (iw, ih) = inner(self, c);
                let (w, h) = (con.w(iw), con.h(ih));
                Geo { w, h, dx: ((w - iw) / 2.0).round(), dy: ((h - ih) / 2.0).round() }
            }
            Lay::Range(a, b, c, d) => {
                let (a, b, c, d) = (px(a, dp), px(b, dp), px(c, dp), px(d, dp));
                let maxw = b.min(con.maxw).max(con.minw);
                let maxh = d.min(con.maxh).max(con.minh);
                let k = Con { minw: a.max(con.minw).min(maxw), maxw, minh: c.max(con.minh).min(maxh), maxh };
                let (w, h) = inner(self, k);
                Geo { w, h, dx: 0.0, dy: 0.0 }
            }
            Lay::FillW(f) => {
                let mut c = con;
                if con.maxw.is_finite() { let w = con.w((con.maxw * f).round()); (c.minw, c.maxw) = (w, w) }
                let (w, h) = inner(self, c);
                Geo { w, h, dx: 0.0, dy: 0.0 }
            }
            Lay::FillH(f) => {
                let mut c = con;
                if con.maxh.is_finite() { let h = con.h((con.maxh * f).round()); (c.minh, c.maxh) = (h, h) }
                let (w, h) = inner(self, c);
                Geo { w, h, dx: 0.0, dy: 0.0 }
            }
            Lay::Aspect(ratio, height_first) => {
                let by_w = |w: f32| (w.is_finite() && w > 0.0).then(|| (w, (w / ratio).round()));
                let by_h = |h: f32| (h.is_finite() && h > 0.0).then(|| ((h * ratio).round(), h));
                let fits = |s: &(f32, f32)| s.0 >= con.minw && s.0 <= con.maxw && s.1 >= con.minh && s.1 <= con.maxh;
                let tries = if height_first {
                    [by_h(con.maxh), by_w(con.maxw), by_h(con.minh), by_w(con.minw)]
                } else {
                    [by_w(con.maxw), by_h(con.maxh), by_w(con.minw), by_h(con.minh)]
                };
                let size = tries.iter().flatten().find(|s| fits(s)).or_else(|| tries.iter().flatten().next()).copied();
                let c = size.map_or(con, |(w, h)| Con::exact(w, h));
                let (w, h) = inner(self, c);
                Geo { w, h, dx: 0.0, dy: 0.0 }
            }
            Lay::Offset(x, y) => {
                let (w, h) = inner(self, con);
                Geo { w, h, dx: px(x, dp), dy: px(y, dp) }
            }
            Lay::OffsetPx(x, y) => {
                let (w, h) = inner(self, con);
                Geo { w, h, dx: x.round(), dy: y.round() }
            }
            Lay::WrapW(at, free) => {
                let c = Con { minw: 0.0, maxw: if free { INF } else { con.maxw }, ..con };
                let (iw, h) = inner(self, c);
                let w = con.w(iw);
                Geo { w, h, dx: Al(at, 0.0).x(w - iw), dy: 0.0 }
            }
            Lay::WrapH(at, free) => {
                let c = Con { minh: 0.0, maxh: if free { INF } else { con.maxh }, ..con };
                let (w, ih) = inner(self, c);
                let h = con.h(ih);
                Geo { w, h, dx: 0.0, dy: Al(0.0, at).y(h - ih) }
            }
            Lay::Part(pw, ph, at) => {
                let (iw, ih) = inner(self, con);
                let (w, h) = ((iw * pw).round(), (ih * ph).round());
                Geo { w, h, dx: at.x(w - iw), dy: at.y(h - ih) }
            }
            Lay::IntrinsicH => {
                let h = inner(self, Con { minh: 0.0, ..con }).1;
                let h = con.h(self.natural_height(n, con.maxw).unwrap_or(h));
                let (w, h) = inner(self, Con { minh: h, maxh: h, ..con });
                Geo { w, h, dx: 0.0, dy: 0.0 }
            }
            Lay::IntrinsicW => {
                let w = con.w(self.natural_width(n));
                let (w, h) = inner(self, Con { minw: w, maxw: w, ..con });
                Geo { w, h, dx: 0.0, dy: 0.0 }
            }
        }
    }
    /// The tallest child when none is told how tall to be.
    fn natural_height(&mut self, n: usize, maxw: f32) -> Option<f32> {
        if !matches!(self.nodes[n].kind, NodeKind::Row(..)) { return None }
        let kids = self.nodes[n].children.clone();
        let mut tall: f32 = 0.0;
        for k in kids {
            if self.nodes[k].mods.list.iter().any(|x| matches!(x, Mod::Lay(Lay::FillH(_)))) { continue }
            tall = tall.max(self.measure(k, Con::max(maxw, INF)).1);
        }
        Some(tall)
    }
    fn natural_width(&mut self, n: usize) -> f32 {
        let row = matches!(self.nodes[n].kind, NodeKind::Row(..));
        let kids = self.nodes[n].children.clone();
        let mut wide: f32 = 0.0;
        for k in kids {
            let w = self.wants_wide(k);
            if row { wide += w } else { wide = wide.max(w) }
        }
        if let NodeKind::Row(Arr::Gap(g) | Arr::GapAt(g, ..), _) = self.nodes[n].kind { wide += (g * self.dp).round() * self.nodes[n].children.len().saturating_sub(1) as f32 }
        wide
    }
    /// How wide one child would be left to itself, its padding counted.
    fn wants_wide(&mut self, k: usize) -> f32 {
        let node = &self.nodes[k];
        let fills = node.mods.weight.is_some() || node.mods.list.iter().any(|x| matches!(x, Mod::Lay(Lay::FillW(_))));
        if !fills || node.children.is_empty() { return self.measure(k, Con::max(INF, INF)).0 }
        let dp = self.dp;
        let pads: f32 = node.mods.list.iter().map(|x| match *x {
            Mod::Lay(Lay::Pad(l, _, r, _)) => (l * dp).round() + (r * dp).round(),
            Mod::Lay(Lay::PadPx(l, _, r, _)) => l.round() + r.round(),
            _ => 0.0,
        }).sum();
        self.natural_width(k) + pads
    }

    fn measure_content(&mut self, n: usize, con: Con) -> (f32, f32) {
        // Taken out while the children are measured, and put back.
        match &self.nodes[n].kind {
            NodeKind::Space => (con.minw, con.minh),
            NodeKind::Text(spans, out) => {
                let (spans, out) = (spans.clone(), out.clone());
                let refs: Vec<(&str, TS)> = spans.iter().map(|(s, t)| (s.as_str(), *t)).collect();
                let laid = self.fonts.lay(&refs, con.minw, con.maxw, self.dp);
                let size = (con.w(laid.w), con.h(laid.h));
                *out.borrow_mut() = Some(laid);
                size
            }
            NodeKind::Custom(f) => {
                let f = f.clone();
                let kids = self.nodes[n].children.clone();
                let (w, h) = f(self, &kids, con);
                (con.w(w), con.h(h))
            }
            NodeKind::Set(size, given) => {
                let (size, room) = (size.get(), (con.maxw, con.maxh));
                if given.replace(room) != room { self.again = true }
                let (w, h) = size;
                (con.w(w), con.h(h))
            }
            &NodeKind::Box(al, hand_on) => {
                let kids = std::mem::take(&mut self.nodes[n].children);
                let inner = if hand_on { con } else { con.loose() };
                let (mut w, mut h) = (con.minw, con.minh);
                let mut later = false;
                for &k in &kids {
                    if self.nodes[k].mods.match_parent { later = true; continue }
                    let s = self.measure(k, inner);
                    w = w.max(s.0);
                    h = h.max(s.1);
                }
                let (w, h) = (con.w(w), con.h(h));
                if later {
                    for &k in &kids {
                        if self.nodes[k].mods.match_parent { self.measure(k, Con::exact(w, h)); }
                    }
                }
                for &k in &kids {
                    let a = self.nodes[k].mods.align.unwrap_or(al);
                    let node = &mut self.nodes[k];
                    node.x = a.x(w - node.w);
                    node.y = a.y(h - node.h);
                }
                self.nodes[n].children = kids;
                (w, h)
            }
            &NodeKind::Row(arr, al) => self.measure_line(n, con, arr, al, true),
            &NodeKind::Column(arr, al) => self.measure_line(n, con, arr, al, false),
        }
    }
    /// `Row` and `Column`, told apart by which way is along.
    fn measure_line(&mut self, n: usize, con: Con, arr: Arr, al: f32, row: bool) -> (f32, f32) {
        let kids = std::mem::take(&mut self.nodes[n].children);
        let (min_main, max_main, min_cross, max_cross) =
            if row { (con.minw, con.maxw, con.minh, con.maxh) } else { (con.minh, con.maxh, con.minw, con.maxw) };
        let make = |a: f32, b: f32, c: f32, d: f32| if row { Con::new(a, b, c, d) } else { Con::new(c, d, a, b) };
        let gap = match arr { Arr::Gap(g) | Arr::GapAt(g, _) => self.px(g), _ => 0.0 };
        let (mut used, mut cross, mut weights) = (0.0f32, 0.0f32, 0.0f32);
        let mut after = 0.0;
        for &k in &kids {
            if let Some((w, _)) = self.nodes[k].mods.weight { weights += w; continue }
            let room = if max_main.is_finite() { (max_main - used).max(0.0) } else { INF };
            let s = self.measure(k, make(0.0, room, 0.0, max_cross));
            let (along, across) = if row { s } else { (s.1, s.0) };
            after = gap.min((room - along).max(0.0));
            used += along + after;
            cross = cross.max(across);
        }
        if weights == 0.0 {
            used -= after;
        } else {
            let count = kids.iter().filter(|&&k| self.nodes[k].mods.weight.is_some()).count() as f32;
            let gaps = gap * (count - 1.0);
            let target = if max_main.is_finite() { max_main } else { min_main };
            let room = (target - used - gaps).max(0.0);
            let unit = room / weights;
            let mut left = room - kids.iter().filter_map(|&k| self.nodes[k].mods.weight).map(|w| (unit * w.0).round()).sum::<f32>();
            let mut taken = 0.0;
            for &k in &kids {
                let Some((w, fill)) = self.nodes[k].mods.weight else { continue };
                let extra = if left > 0.0 { 1.0 } else if left < 0.0 { -1.0 } else { 0.0 };
                left -= extra;
                let main = ((unit * w).round() + extra).max(0.0);
                let c = if max_main.is_finite() || fill { make(if fill { main } else { 0.0 }, main, 0.0, max_cross) } else { make(0.0, INF, 0.0, max_cross) };
                let s = self.measure(k, c);
                let (along, across) = if row { s } else { (s.1, s.0) };
                taken += along;
                cross = cross.max(across);
            }
            used = (used + (taken + gaps).min(target - used)).max(0.0);
        }
        let main = used.max(min_main).min(max_main);
        let cross = cross.max(min_cross).min(max_cross);
        let sizes: Vec<f32> = kids.iter().map(|&k| if row { self.nodes[k].w } else { self.nodes[k].h }).collect();
        let total: f32 = sizes.iter().sum();
        let count = sizes.len() as f32;
        let (mut at, step) = match arr {
            Arr::Start => (0.0, 0.0),
            Arr::Center => ((main - total) / 2.0, 0.0),
            Arr::End => (main - total, 0.0),
            Arr::Between => (0.0, if count > 1.0 { (main - total) / (count - 1.0) } else { 0.0 }),
            Arr::Around => { let g = if count > 0.0 { (main - total) / count } else { 0.0 }; (g / 2.0, g) }
            Arr::Evenly => { let g = (main - total) / (count + 1.0); (g, g) }
            Arr::Gap(_) => (0.0, gap),
            Arr::GapAt(_, a) => ((main - total - gap * (count - 1.0).max(0.0)) / 2.0 * (1.0 + a), gap),
        };
        for (i, &k) in kids.iter().enumerate() {
            let node = &mut self.nodes[k];
            let a = node.mods.align.map_or(al, |a| if row { a.1 } else { a.0 });
            let side = Al(a, a).x(cross - if row { node.h } else { node.w });
            if row { (node.x, node.y) = (at.round(), side) } else { (node.x, node.y) = (side, at.round()) }
            at += sizes[i] + step;
        }
        self.nodes[n].children = kids;
        if row { (main, cross) } else { (cross, main) }
    }
}
impl Node {
    fn new(kind: NodeKind, mods: M) -> Node {
        Node { id: 0, kind, mods, geo: vec![], children: vec![], w: 0.0, h: 0.0, x: 0.0, y: 0.0, cw: 0.0, ch: 0.0 }
    }
}

// ── Painting ──

#[derive(Clone, Copy)]
struct At {
    x: f32,
    y: f32,
    s: (f32, f32),
    clip: Bounds,
}
impl At {
    fn to(self, x: f32, y: f32) -> At {
        At { x: self.x + x * self.s.0, y: self.y + y * self.s.1, ..self }
    }
    /// A move by whole pixels where nothing is scaled. Letters only ever stand on whole pixels, so in anything
    /// that moves by less they would tremble against what is around them.
    fn whole(&self, x: f32, y: f32) -> (f32, f32) { if self.s == (1.0, 1.0) { (x.round(), y.round()) } else { (x, y) } }
    fn bounds(&self, w: f32, h: f32) -> Bounds {
        Bounds(self.x, self.y, self.x + w * self.s.0, self.y + h * self.s.1)
    }
}
/// Scaling about a point.
fn zoom(s: (f32, f32), about: (f32, f32)) -> skia_safe::Matrix {
    skia_safe::Matrix::scale_translate(s, (about.0 - about.0 * s.0, about.1 - about.1 * s.1))
}
fn resized(of: &skia_safe::Matrix) -> Option<skia_safe::ImageFilter> {
    skia_safe::image_filters::matrix_transform(of, skia_safe::SamplingOptions::from(skia_safe::FilterMode::Linear), None)
}
/// Whether there is text in it, and no glass, which has to see what is behind it.
fn has_words(nodes: &[Node], node: &Node, mut found: bool) -> bool {
    let mut left = vec![node];
    while let Some(n) = left.pop() {
        if n.mods.list.iter().any(|m| matches!(m, Mod::Frost(_))) { return false }
        found |= matches!(n.kind, NodeKind::Text(..));
        left.extend(n.children.iter().map(|&k| &nodes[k]));
    }
    found
}
fn clip_to(c: &skia_safe::Canvas, shape: Shape, w: f32, h: f32, dp: f32) {
    match shape.outline(skia_safe::Rect::from_wh(w, h), dp) {
        Outline::Rect(r) => { c.clip_rect(r, None, Some(true)); }
        Outline::RRect(r) => { c.clip_rrect(r, None, Some(true)); }
        Outline::Path(p) => { c.clip_path(&p, None, Some(true)); }
    }
}
pub fn draw_shape(c: &skia_safe::Canvas, shape: Shape, rect: skia_safe::Rect, dp: f32, paint: &skia_safe::Paint) {
    match shape.outline(rect, dp) {
        Outline::Rect(r) => { c.draw_rect(r, paint); }
        Outline::RRect(r) => { c.draw_rrect(r, paint); }
        Outline::Path(p) => { c.draw_path(&p, paint); }
    }
}
/// Compose's blur radius as the engine's sigma.
pub fn sigma(radius: f32) -> f32 {
    if radius > 0.0 { radius * 0.57735 + 0.5 } else { 0.0 }
}

impl Ui {
    fn paint_node(&mut self, nodes: &[Node], n: usize, canvas: Option<&skia_safe::Canvas>, at: At) {
        let node = &nodes[n];
        let at = at.to(node.x, node.y);
        if let Some(c) = canvas {
            c.save();
            c.translate((node.x, node.y));
            self.paint_mod(nodes, node, 0, canvas, at);
            c.restore();
        } else {
            self.paint_mod(nodes, node, 0, None, at);
        }
    }
    /// Whether something with words in it is changing its size. Letters are fitted to the pixels at each size
    /// anew, and would jump about while that goes on; so it is drawn at its own size and the picture of it
    /// scaled, until it rests.
    fn resizes(&mut self, nodes: &[Node], node: &Node, i: usize, s: (f32, f32), words: bool) -> bool {
        if node.id == 0 { return false }
        let was = self.scales.insert(hash((node.id, i)), (s, true));
        if was.is_some_and(|w| w.0 == s) || !has_words(nodes, node, words) { return false }
        // Once more, to be drawn sharp if this was the last of it.
        self.busy = true;
        true
    }
    /// Draws a layer from a picture of it, made when there is none; false when none can be made.
    fn paint_still(&mut self, nodes: &[Node], node: &Node, i: usize, c: &skia_safe::Canvas, l: &Layer, (w, h): (f32, f32)) -> bool {
        // In steps too small to see, so that a changing blur needs few pictures.
        let steps = if l.blur > 0.0 { (l.blur * self.dp * 5.0).round().max(1.0) } else { 0.0 };
        let s = sigma(steps / 5.0);
        let room = (s * 3.0).ceil();
        let id = hash((l.keep, steps as u32, w.to_bits(), h.to_bits()));
        if !self.stills.contains_key(&id) {
            let size = ((w + 2.0 * room).ceil() as i32, (h + 2.0 * room).ceil() as i32);
            if size.0 > 8192 || size.1 > 8192 { return false }
            let info = c.image_info().with_dimensions(size).with_alpha_type(skia_safe::AlphaType::Premul);
            let Some(mut own) = c.new_surface(&info, None) else { return false };
            let d = own.canvas();
            d.clear(skia_safe::Color::TRANSPARENT);
            d.translate((room, room));
            let mut p = skia_safe::Paint::default();
            if s > 0.0 { p.set_image_filter(skia_safe::image_filters::blur((s, s), skia_safe::TileMode::Decal, None, None)); }
            d.save_layer(&skia_safe::canvas::SaveLayerRec::default().paint(&p));
            self.paint_mod(nodes, node, i + 1, Some(d), At { x: 0.0, y: 0.0, s: (1.0, 1.0), clip: Bounds(-1e9, -1e9, 1e9, 1e9) });
            d.restore();
            self.stills.insert(id, (own.image_snapshot(), true));
        }
        let still = self.stills.get_mut(&id).unwrap();
        still.1 = true;
        let mut p = skia_safe::Paint::default();
        p.set_alpha_f(l.alpha.min(1.0));
        p.set_blend_mode(l.blend);
        c.draw_image_with_sampling_options(&still.0, (-room, -room), skia_safe::SamplingOptions::from(skia_safe::FilterMode::Linear), Some(&p));
        true
    }
    /// Keeps how the held thing looks.
    fn take_picture(&mut self, nodes: &[Node], node: &Node, i: usize, c: &skia_safe::Canvas, (w, h): (f32, f32), at: At) {
        let (l, r) = self.picked.as_ref().map_or((0.0, 0.0), |p| (p.trim.0 * self.dp, p.trim.1 * self.dp));
        let b = at.bounds(w, h);
        let size = (((w - l - r).round() as i32).max(1), (h.round() as i32).max(1));
        let info = c.image_info().with_dimensions(size).with_alpha_type(skia_safe::AlphaType::Premul);
        let Some(mut own) = c.new_surface(&info, None) else { return };
        let d = own.canvas();
        d.clear(skia_safe::Color::TRANSPARENT);
        d.translate((-l, 0.0));
        self.paint_mod(nodes, node, i + 1, Some(d), At { x: 0.0, y: 0.0, s: (1.0, 1.0), clip: Bounds(-1e9, -1e9, 1e9, 1e9) });
        if let Some(p) = &mut self.picked { (p.image, p.rect) = (Some(own.image_snapshot()), Bounds(b.0 + l * at.s.0, b.1, b.2 - r * at.s.0, b.3)) }
    }
    /// Glass over a page that stays as it was when the glass came.
    fn frost_kept(&mut self, d: &D, f: &Frost) {
        let at = d.c.local_to_device_as_3x3();
        let id = hash((f.keep, d.w.to_bits(), d.h.to_bits(), "glass"));
        if !self.stills.contains_key(&id) {
            let from = skia_safe::IRect::from_xywh(at.translate_x().round() as i32, at.translate_y().round() as i32, d.w.ceil() as i32, d.h.ceil() as i32);
            // The canvas is the window's own here, and the surface isn't kept.
            let Some(under) = (unsafe { d.c.surface() }).and_then(|mut s| s.image_snapshot_with_bounds(from)) else { return frost(d, f) };
            let Some(mut own) = d.c.new_surface(&d.c.image_info().with_dimensions((under.width(), under.height())), None) else { return frost(d, f) };
            own.canvas().draw_image(&under, (0.0, 0.0), None);
            frost(&D { c: own.canvas(), w: under.width() as f32, h: under.height() as f32, dp: d.dp }, &Frost { alpha: 1.0, keep: 0, ..f.clone() });
            self.stills.insert(id, (own.image_snapshot(), true));
        }
        let still = self.stills.get_mut(&id).unwrap();
        still.1 = true;
        let mut p = skia_safe::Paint::default();
        p.set_alpha_f(f.alpha.min(1.0));
        d.c.draw_image(&still.0, (0.0, 0.0), Some(&p));
    }
    fn paint_mod(&mut self, nodes: &[Node], node: &Node, i: usize, canvas: Option<&skia_safe::Canvas>, at: At) {
        let Some(modifier) = node.mods.list.get(i) else {
            return self.paint_content(nodes, node, canvas, at);
        };
        let geo = node.geo.get(i).copied().unwrap_or_default();
        let (w, h, dp) = (geo.w, geo.h, self.dp);
        match modifier {
            Mod::Lay(_) => {
                if geo.dx == 0.0 && geo.dy == 0.0 {
                    return self.paint_mod(nodes, node, i + 1, canvas, at);
                }
                if let Some(c) = canvas {
                    c.save();
                    c.translate((geo.dx, geo.dy));
                    self.paint_mod(nodes, node, i + 1, canvas, at.to(geo.dx, geo.dy));
                    c.restore();
                } else {
                    self.paint_mod(nodes, node, i + 1, None, at.to(geo.dx, geo.dy));
                }
            }
            Mod::Slide(px, share) => {
                let (x, y) = at.whole(px.0 + share.0 * w, px.1 + share.1 * h);
                if let Some(c) = canvas {
                    c.save();
                    c.translate((x, y));
                }
                self.paint_mod(nodes, node, i + 1, canvas, at.to(x, y));
                if let Some(c) = canvas { c.restore(); }
            }
            Mod::Hit { id, kind, cursor } => {
                if canvas.is_none() {
                    let rect = at.bounds(w, h);
                    if !rect.and(at.clip).empty() {
                        self.hot.push(Hot { id: *id, kind: *kind, cursor: *cursor, rect, clip: at.clip });
                    }
                }
                if let (Some(c), Some(p)) = (canvas, &self.picked) {
                    if p.id == *id && p.held && p.image.is_none() { self.take_picture(nodes, node, i, c, (w, h), at) }
                }
                self.paint_mod(nodes, node, i + 1, canvas, at);
            }
            Mod::Place(id) => {
                if canvas.is_none() {
                    self.places.insert(*id, at.bounds(w, h));
                }
                self.paint_mod(nodes, node, i + 1, canvas, at);
            }
            Mod::Clip(shape) => {
                let clip = at.clip.and(at.bounds(w, h));
                if clip.empty() { return }
                if let Some(c) = canvas {
                    c.save();
                    clip_to(c, *shape, w, h, dp);
                    self.paint_mod(nodes, node, i + 1, canvas, At { clip, ..at });
                    c.restore();
                } else {
                    self.paint_mod(nodes, node, i + 1, None, At { clip, ..at });
                }
            }
            Mod::ClipAlong(vertical) => {
                let b = at.bounds(w, h);
                let clip = at.clip.and(if *vertical { Bounds(-1e9, b.1, 1e9, b.3) } else { Bounds(b.0, -1e9, b.2, 1e9) });
                if clip.empty() { return }
                if let Some(c) = canvas {
                    c.save();
                    let far = 1e5;
                    c.clip_rect(if *vertical { skia_safe::Rect::new(-far, 0.0, far, h) } else { skia_safe::Rect::new(0.0, -far, w, far) }, None, Some(false));
                    self.paint_mod(nodes, node, i + 1, canvas, At { clip, ..at });
                    c.restore();
                } else {
                    self.paint_mod(nodes, node, i + 1, None, At { clip, ..at });
                }
            }
            Mod::Layer(l) => {
                if l.alpha <= 0.0 { return }
                let (ox, oy) = (l.origin.0 * w, l.origin.1 * h);
                let scaled = l.sx != 1.0 || l.sy != 1.0;
                let (tx, ty) = if scaled || l.turn != 0.0 { (l.tx, l.ty) } else { at.whole(l.tx, l.ty) };
                let inner = At { s: (at.s.0 * l.sx, at.s.1 * l.sy), ..at.to(tx + ox - ox * l.sx, ty + oy - oy * l.sy) };
                let inner = if l.clip.is_some() { At { clip: at.clip.and(inner.bounds(w, h)), ..inner } } else { inner };
                let Some(c) = canvas else { return self.paint_mod(nodes, node, i + 1, None, inner) };
                c.save();
                c.translate((tx, ty));
                let of = zoom((l.sx, l.sy), (ox, oy));
                let grows = scaled && l.turn == 0.0 && l.blur <= 0.0 && !(l.keep != 0 && self.soft) && self.resizes(nodes, node, i, (l.sx, l.sy), l.words);
                if l.turn != 0.0 { c.rotate(l.turn, Some((ox, oy).into())); }
                if scaled { c.concat(&of); }
                if let Some(shape) = l.clip { clip_to(c, shape, w, h, dp) }
                if grows { if let Some(back) = of.invert() { c.concat(&back); } }
                let feels = || node.mods.list[i + 1..].iter().any(|m| matches!(m, Mod::Feel { hover, press, .. } if *hover > 0.0 || *press != 0.0));
                if l.keep != 0 && (l.blur > 0.0 || self.soft) && !feels() && self.paint_still(nodes, node, i, c, l, (w, h)) {
                    // Drawn from its picture.
                } else if grows || l.alpha < 1.0 || l.blur > 0.0 || l.blend != skia_safe::BlendMode::SrcOver || l.apart {
                    let mut p = skia_safe::Paint::default();
                    p.set_alpha_f(l.alpha.min(1.0));
                    p.set_blend_mode(l.blend);
                    if l.blur > 0.0 {
                        let s = sigma(l.blur * dp);
                        p.set_image_filter(skia_safe::image_filters::blur((s, s), skia_safe::TileMode::Decal, None, None));
                    }
                    if grows { p.set_image_filter(resized(&of)); }
                    c.save_layer(&skia_safe::canvas::SaveLayerRec::default().paint(&p));
                    self.paint_mod(nodes, node, i + 1, canvas, inner);
                    c.restore();
                } else {
                    self.paint_mod(nodes, node, i + 1, canvas, inner);
                }
                c.restore();
            }
            _ => {
                let Some(c) = canvas else { return self.paint_mod(nodes, node, i + 1, None, at) };
                let d = D { c, w, h, dp };
                match modifier {
                    Mod::Bg(brush, shape) => {
                        if !brush.clear() { draw_shape(c, *shape, d.rect(), dp, &brush.paint(w, h, dp)) }
                        self.paint_mod(nodes, node, i + 1, canvas, at);
                    }
                    Mod::Border(width, brush, shape) => {
                        self.paint_mod(nodes, node, i + 1, canvas, at);
                        let line = (width * dp).max(1.0).ceil().min((w.min(h) / 2.0).ceil());
                        let line = if *width * dp < 1.0 { 1.0 } else { line };
                        let mut p = brush.paint(w, h, dp);
                        p.set_style(skia_safe::PaintStyle::Stroke);
                        p.set_stroke_width(line);
                        let half = line / 2.0;
                        let rect = skia_safe::Rect::new(half, half, w - half, h - half);
                        let shape = match *shape {
                            Shape::Round(a, b, e, f) => { let k = half / dp; Shape::Round(a - k, b - k, e - k, f - k) }
                            Shape::Smooth(a, b, e, f) => { let k = half / dp; Shape::Smooth(a - k, b - k, e - k, f - k) }
                            s => s,
                        };
                        draw_shape(c, shape, rect, dp, &p);
                    }
                    Mod::Draw(f) => {
                        f(&d);
                        self.paint_mod(nodes, node, i + 1, canvas, at);
                    }
                    Mod::Over(f) => {
                        self.paint_mod(nodes, node, i + 1, canvas, at);
                        f(&d);
                    }
                    Mod::With(f) => {
                        let this = RefCell::new(self);
                        f(&d, &|| this.borrow_mut().paint_mod(nodes, node, i + 1, canvas, at));
                    }
                    Mod::Shadow(blur, color, shape, drop) => {
                        let mut p = fill(*color);
                        let s = sigma(blur * dp);
                        p.set_mask_filter(skia_safe::MaskFilter::blur(skia_safe::BlurStyle::Normal, s / 2.0, None));
                        draw_shape(c, *shape, d.rect().with_offset((0.0, drop * dp)), dp, &p);
                        self.paint_mod(nodes, node, i + 1, canvas, at);
                    }
                    Mod::Lift(height, shape, k) => {
                        let path = shape.path(d.rect(), dp);
                        let dark = |a: f32| skia_safe::Color::from_argb((a * k * 255.0).round() as u8, 0, 0, 0);
                        c.save();
                        c.clip_path(&path, skia_safe::ClipOp::Difference, true);
                        c.draw_shadow(&path, (0.0, 0.0, height * dp), (self.w / 2.0, 0.0, 600.0 * dp), 800.0 * dp, dark(0.039), dark(0.19), None);
                        c.restore();
                        self.paint_mod(nodes, node, i + 1, canvas, at);
                    }
                    Mod::Frost(f) => {
                        if f.keep != 0 { self.frost_kept(&d, f) } else { frost(&d, f) }
                        self.paint_mod(nodes, node, i + 1, canvas, at);
                    }
                    Mod::Feel { hover, press, ink } => {
                        if *hover <= 0.0 && *press == 0.0 {
                            self.paint_mod(nodes, node, i + 1, canvas, at);
                        } else if h >= 96.0 * dp && w <= h * 3.0 && !self.still {
                            let s = 1.0 + (8.0 * hover - 11.0 * press) * dp / w.max(h);
                            let of = zoom((s, s), (w / 2.0, h / 2.0));
                            if self.resizes(nodes, node, i, (s, s), false) {
                                let mut p = skia_safe::Paint::default();
                                p.set_image_filter(resized(&of));
                                c.save_layer(&skia_safe::canvas::SaveLayerRec::default().paint(&p));
                            } else {
                                c.save();
                                c.concat(&of);
                            }
                            self.paint_mod(nodes, node, i + 1, canvas, at);
                            c.restore();
                        } else {
                            let inset = if at.x < 1.0 { 8.0 * dp } else { 0.0 };
                            let rect = skia_safe::Rect::from_xywh(inset, 0.0, w - 2.0 * inset, h);
                            d.round(rect, 10.0 * dp, ink.a((0.07 * hover + 0.06 * press).max(0.0)));
                            self.paint_mod(nodes, node, i + 1, canvas, at);
                        }
                    }
                    _ => unreachable!(),
                }
            }
        }
    }
    fn paint_content(&mut self, nodes: &[Node], node: &Node, canvas: Option<&skia_safe::Canvas>, at: At) {
        if let (NodeKind::Text(spans, laid), Some(c)) = (&node.kind, canvas) {
            if let Some(laid) = laid.borrow().as_ref() {
                laid.draw(c, 0.0, 0.0, |s| spans[s].1.color);
            }
        }
        let scrolls = matches!(node.kind, NodeKind::Set(..));
        let child = |ui: &mut Ui, k: usize| {
            if scrolls {
                let b = at.to(nodes[k].x, nodes[k].y).bounds(nodes[k].w, nodes[k].h);
                let slack = 40.0 * ui.dp;
                let c = at.clip;
                if !Bounds(c.0 - slack, c.1 - slack, c.2 + slack, c.3 + slack).and(b).empty() || b.empty() {
                    ui.paint_node(nodes, k, canvas, at);
                }
            } else {
                ui.paint_node(nodes, k, canvas, at);
            }
        };
        if node.children.iter().any(|&k| nodes[k].mods.z != 0.0) {
            let mut order = node.children.clone();
            order.sort_by(|&a, &b| nodes[a].mods.z.total_cmp(&nodes[b].mods.z));
            for k in order { child(self, k) }
        } else {
            for &k in &node.children { child(self, k) }
        }
    }
}

thread_local! {
    /// Fine grain: white, as thick as the grain is bright. It repeats without a seam.
    static NOISE: Option<skia_safe::Image> = {
        let side = 256;
        let luma = skia_safe::ColorMatrix::new(0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.2126, 0.7152, 0.0722, 0.0, 0.0);
        let info = skia_safe::ImageInfo::new_n32_premul((side, side), None);
        // The grain's own opacity thins it as well, which a layer under it turns into plain brightness.
        let bright = skia_safe::shaders::fractal_noise((0.45, 0.45), 4, 2.0, Some((side, side).into())).and_then(|grain| {
            let mut s = skia_safe::surfaces::raster(&info, None, None)?;
            let mut p = skia_safe::Paint::default();
            p.set_shader(grain);
            s.canvas().clear(skia_safe::Color::BLACK).draw_paint(&p);
            Some(s.image_snapshot())
        });
        bright.and_then(|image| {
            let mut s = skia_safe::surfaces::raster(&info, None, None)?;
            let mut p = skia_safe::Paint::default();
            p.set_color_filter(skia_safe::color_filters::matrix(&luma, None));
            p.set_blend_mode(skia_safe::BlendMode::Src);
            s.canvas().draw_image(&image, (0.0, 0.0), Some(&p));
            Some(s.image_snapshot())
        })
    };
}
/// More or less of the colour in a picture, and all of it brighter.
fn vivid(k: f32, more: f32) -> skia_safe::ColorFilter {
    let (r, g, b) = (0.213 * (1.0 - k) * more, 0.715 * (1.0 - k) * more, 0.072 * (1.0 - k) * more);
    let k = k * more;
    let mut m = skia_safe::ColorMatrix::new(r + k, g, b, 0.0, 0.0, r, g + k, b, 0.0, 0.0, r, g, b + k, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0);
    skia_safe::color_filters::matrix(&mut m, None)
}
pub fn frost(d: &D, f: &Frost) {
    if f.alpha <= 0.0 || d.w <= 0.0 || d.h <= 0.0 { return }
    let c = d.c;
    c.save();
    clip_to(c, f.shape, d.w, d.h, d.dp);
    let s = sigma(f.blur * d.dp) * f.coarse;
    let rich = (f.rich != 1.0 || f.dim > 0.0).then(|| skia_safe::image_filters::color_filter(vivid(f.rich, 1.0 / (1.0 - f.dim.min(0.9))), None, None)).flatten();
    let filter = skia_safe::image_filters::blur((s, s), skia_safe::TileMode::Mirror, rich, None);
    let bounds = d.rect();
    let mut whole = skia_safe::Paint::default();
    whole.set_alpha_f(f.alpha.min(1.0));
    let mut rec = skia_safe::canvas::SaveLayerRec::default().bounds(&bounds);
    if let Some(filter) = &filter { rec = rec.backdrop(filter) }
    if f.alpha < 1.0 { rec = rec.paint(&whole) }
    c.save_layer(&rec);
    if f.noise > 0.0 {
        NOISE.with(|n| if let Some(n) = n {
            let mut p = skia_safe::Paint::default();
            let soft = skia_safe::SamplingOptions::from(skia_safe::FilterMode::Linear);
            p.set_shader(n.to_shader((skia_safe::TileMode::Repeat, skia_safe::TileMode::Repeat), soft, &skia_safe::Matrix::scale((f.coarse, f.coarse))));
            p.set_alpha_f(f.noise);
            c.draw_rect(bounds, &p);
        });
    }
    c.draw_rect(bounds, &fill(f.tint));
    if let Some(mask) = &f.mask {
        let mut p = mask.paint(d.w, d.h, d.dp);
        p.set_blend_mode(skia_safe::BlendMode::DstIn);
        c.draw_rect(bounds, &p);
    }
    c.restore();
    c.restore();
}
