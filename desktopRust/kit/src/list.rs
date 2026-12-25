//! Lists that build only what can be seen, and scroll smoothly.
use crate::anim::*;
use crate::geom::*;
use crate::modifier::*;
use crate::ui::*;
use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::hash::Hash;
use std::rc::Rc;

/// Where a list is scrolled to: the first item in sight, and how many pixels of it are gone.
#[derive(Default)]
pub struct ListState {
    pub first: usize,
    pub offset: f32,
    /// Items on screen in the last frame: number, top, size.
    pub shown: Vec<(usize, f32, f32)>,
    pub count: usize,
    pub view: f32,
    pub back: bool,
    pub on: bool,
    /// Being moved by a person, and when that last was.
    pub touched: f64,
    /// All that a person has ever scrolled it by, px.
    pub travel: f32,
    /// How far the wheel has still to carry it, and how fast that is going, px and px a second.
    pending: f32,
    speed: f32,
    /// What it was moved by beyond whole pixels.
    rest: f32,
    keys: Vec<u64>,
    sizes: HashMap<u64, f32, FxBuild>,
    goal: Option<(usize, f32, Anim, f32)>,
    guess: Option<(usize, f32)>,
    known: HashSet<u64, FxBuild>,
    /// The items aren't the ones they were when they were last put in their places.
    changed: bool,
    glides: HashMap<u64, Glide, FxBuild>,
}
/// An item of a list whose items move to their new places: where it was last, how far from its place it still
/// is, and how much of it shows.
struct Glide { y: Option<f32>, off: Anim, fade: Anim }
const GLIDE: f32 = 200.0;
/// How stiffly a list follows the wheel: nine tenths of the way take about 0.15 s, with no jolt at the start.
const FOLLOW: f32 = 26.0 * 26.0;
impl ListState {
    pub fn at_top(&self) -> bool {
        self.first == 0 && self.offset <= 0.0
    }
    pub fn jump(&mut self, index: usize, offset: f32) {
        (self.first, self.offset, self.goal) = (index, offset.round(), None);
        self.halt();
    }
    /// Glides until item `index` is `offset` pixels past the start.
    pub fn go(&mut self, index: usize, offset: f32, spec: Spec, now: f64) {
        let mut a = Anim::new(0.0);
        a.launch(1.0, 0.0, spec, now);
        self.goal = Some((index, offset, a, 0.0));
        self.halt();
    }
    fn halt(&mut self) { (self.pending, self.speed, self.rest) = (0.0, 0.0, 0.0) }
    /// Moves by whole pixels, so that everything in it and beside it that goes by its place moves as one,
    /// and keeps what is left over for the next time.
    pub fn step(&mut self, px: f32) {
        self.rest += px;
        let whole = self.rest.round();
        self.offset += whole;
        self.rest -= whole;
    }
    pub fn moving(&self) -> bool {
        self.goal.is_some() || self.pending.abs() > 0.5
    }
    pub fn by(&mut self, px: f32) {
        self.pending += px;
        self.goal = None;
    }
    /// How far the list has gone past `px` from its top, 0 to 1.
    pub fn past(&self, px: f32) -> f32 {
        if self.first > 0 { 1.0 } else { (self.offset / px).clamp(0.0, 1.0) }
    }
    fn size(&self, i: usize) -> (f32, bool) {
        if let Some(s) = self.keys.get(i).and_then(|k| self.sizes.get(k)) {
            return (*s, true);
        }
        (self.usual(), false)
    }
    /// What an item not seen yet is taken to measure.
    fn usual(&self) -> f32 { (self.sizes.values().sum::<f32>() / self.sizes.len().max(1) as f32).round() }
    /// Pixels from the start of the list to item `i`, as well as they are known.
    fn upto(&self, i: usize, gap: f32) -> f32 {
        let usual = self.usual();
        (0..i).map(|k| self.keys.get(k).and_then(|k| self.sizes.get(k)).copied().unwrap_or(usual) + gap).sum()
    }
}

#[derive(Clone, Copy)]
pub struct ListOpts {
    pub vertical: bool,
    pub gap: f32,
    /// Room before the first item and after the last, dp.
    pub before: f32,
    pub after: f32,
    /// Room beside the items, dp.
    pub side: f32,
    /// Where the items stand across the list.
    pub align: f32,
    pub enabled: bool,
    /// New items appear softly; and with true, the others move to where they belong now.
    pub glide: Option<bool>,
    /// Heeds the wheel even when there is nothing to scroll to.
    pub always: bool,
}
impl Default for ListOpts {
    fn default() -> Self {
        ListOpts { vertical: true, gap: 0.0, before: 0.0, after: 0.0, side: 0.0, align: START, enabled: true, glide: None, always: false }
    }
}
pub fn col() -> ListOpts {
    ListOpts::default()
}
pub fn row() -> ListOpts {
    ListOpts { vertical: false, ..ListOpts::default() }
}
impl ListOpts {
    pub fn gap(self, gap: f32) -> Self { ListOpts { gap, ..self } }
    pub fn pad(self, before: f32, after: f32) -> Self { ListOpts { before, after, ..self } }
    pub fn side(self, side: f32) -> Self { ListOpts { side, ..self } }
    pub fn align(self, align: f32) -> Self { ListOpts { align, ..self } }
    pub fn enabled(self, enabled: bool) -> Self { ListOpts { enabled, ..self } }
    pub fn glide(self, places: bool) -> Self { ListOpts { glide: Some(places), ..self } }
    pub fn always(self) -> ListOpts { ListOpts { always: true, ..self } }
}

pub struct List {
    id: u64,
    state: Var<ListState>,
    o: ListOpts,
    view: f32,
    cross: f32,
    gap: f32,
    side: f32,
    n: usize,
    y: f32,
    keys: Vec<u64>,
    placed: Vec<(usize, usize, f32, f32)>,
    wide: f32,
    full: bool,
    last_size: f32,
    /// The items that follow come and go in their own way.
    pub plain: bool,
}
impl List {
    pub fn item(&mut self, ui: &mut Ui, key: impl Hash, f: impl FnOnce(&mut Ui)) {
        let i = self.n;
        self.n += 1;
        let key = hash(key);
        self.keys.push(key);
        if self.full || i < self.state.0.borrow().first {
            return;
        }
        if self.y > self.view && !self.placed.is_empty() {
            self.full = true;
            return;
        }
        let con = if self.o.vertical { Con::max(self.cross - 2.0 * self.side, INF) } else { Con::max(INF, self.cross - 2.0 * self.side) };
        let id = hash((self.id, key));
        let shown = self.o.glide.map(|_| {
            let mut s = self.state.0.borrow_mut();
            let s = &mut *s;
            let fresh = !self.plain && !ui.still && !s.known.is_empty() && !s.known.contains(&key);
            let g = s.glides.entry(key).or_insert_with(|| {
                let mut fade = Anim::new(if fresh { 0.0 } else { 1.0 });
                if fresh { fade.launch(1.0, 0.0, tween(GLIDE), ui.now) }
                Glide { y: None, off: Anim::new(0.0), fade }
            });
            if self.plain { g.fade.snap(1.0); g.off.snap(0.0); g.y = None }
            ui.run(&mut g.fade)
        });
        let kids = ui.loose(|ui| ui.within(id, |ui| match shown {
            Some(a) => { ui.stack(m().alpha(a), Al::TL, f); }
            None => f(ui),
        }));
        let mut size = 0.0;
        for k in kids {
            let (w, h) = ui.measure(k, con);
            let (along, across) = if self.o.vertical { (h, w) } else { (w, h) };
            self.placed.push((i, k, self.y + size, across));
            // Whole pixels, so that no two items ever move by different amounts.
            size += along.round();
            self.wide = self.wide.max(across);
        }
        self.state.0.borrow_mut().sizes.insert(key, size);
        self.last_size = size;
        self.y += size + self.gap;
    }
    /// `n` items alike.
    pub fn items<K: Hash>(&mut self, ui: &mut Ui, n: usize, key: impl Fn(usize) -> K, mut f: impl FnMut(&mut Ui, usize)) {
        for i in 0..n {
            self.item(ui, key(i), |ui| f(ui, i));
        }
    }
    /// `n` items in rows of `cols`, `gap` dp apart, the rows `below` dp apart.
    pub fn grid(&mut self, ui: &mut Ui, name: &str, n: usize, cols: usize, gap: f32, below: f32, mut f: impl FnMut(&mut Ui, usize)) {
        let rows = n.div_ceil(cols);
        for r in 0..rows {
            self.item(ui, (name, r), |ui| {
                ui.row(m().fill_w().pad4(0.0, 0.0, 0.0, if r + 1 < rows { below } else { 0.0 }), Arr::Gap(gap), START, |ui| {
                    for c in 0..cols {
                        let i = r * cols + c;
                        ui.key(c, |ui| { ui.stack(m().weight(1.0), Al::TL, |ui| if i < n { f(ui, i) }); });
                    }
                });
            });
        }
    }
}

impl Ui {
    #[track_caller]
    pub fn list_state(&mut self) -> Var<ListState> {
        self.remember(ListState::default)
    }
    #[track_caller]
    pub fn list(&mut self, mods: M, state: &Var<ListState>, o: ListOpts, f: impl FnOnce(&mut Ui, &mut List)) {
        let id = self.id();
        let start = (self.w, self.h);
        let given = self.remember_on(id, || Rc::new(Cell::new(start))).get();
        let (gw, gh) = given.get();
        let (view, cross) = if o.vertical { (gh, gw) } else { (gw, gh) };
        let (gap, before, after, side) = (self.px(o.gap), self.px(o.before), self.px(o.after), self.px(o.side));
        let size = Rc::new(Cell::new((0.0, 0.0)));

        let scrolls = {
            let s = state.0.borrow();
            s.back || s.on || o.always
        };
        let mut wheel = 0.0;
        let mut direct = 0.0;
        for &(who, d, exact) in &self.input.wheel {
            if who == id {
                // A notch is three twentieths of the view, as Windows' own lists go.
                if exact { direct += d } else { wheel += d * (view * 0.15).min(160.0 * self.dp) }
            }
        }
        {
            let mut s = state.0.borrow_mut();
            let s = &mut *s;
            if o.enabled && (wheel != 0.0 || direct != 0.0) {
                s.goal = None;
                s.touched = self.now;
                if s.pending * wheel < 0.0 { (s.pending, s.speed) = (0.0, 0.0) }
                s.pending += wheel;
                s.step(direct);
                s.travel += wheel + direct;
            }
            if s.pending != 0.0 {
                // A spring that never swings back. Another notch while it moves goes on from the speed it has.
                let (left, speed) = if self.still { (0.0, 0.0) } else { spring_at(-s.pending, s.speed, 1.0, FOLLOW, self.dt) };
                let there = self.still || left.abs() < 0.5 && speed.abs() < 30.0;
                s.step(if there { s.pending } else { s.pending + left });
                (s.pending, s.speed) = if there { (0.0, 0.0) } else { (-left, speed) };
                if there { s.rest = 0.0 }
                self.busy = true;
            }
            if let Some((index, to, mut a, was)) = s.goal.take() {
                let index = index.min(s.count.saturating_sub(1));
                let more = a.tick(self.now);
                let here = s.upto(s.first, gap) + s.offset;
                let there = s.upto(index, gap) + to;
                let left = 1.0 - was;
                let part = if left.abs() < 1e-4 || !more { 1.0 } else { 1.0 - (1.0 - a.value) / left };
                s.step((there - here) * part);
                if more {
                    s.goal = Some((index, to, a, a.value));
                    self.busy = true;
                }
            }
            if s.first >= s.count && s.count > 0 {
                (s.first, s.offset) = (s.count - 1, 0.0);
            }
            s.guess = None;
            // Items that have come into sight above the first one.
            while s.first > 0 && before - s.offset > 0.0 {
                let (h, sure) = s.size(s.first - 1);
                s.first -= 1;
                s.offset += h + gap;
                if !sure { s.guess = Some((s.first, h)) }
            }
            if s.first == 0 && s.offset < 0.0 {
                s.offset = 0.0;
                (s.pending, s.speed) = (s.pending.max(0.0), s.speed.max(0.0));
            }
        }
        let offset = state.0.borrow().offset;
        let mut l = List {
            id, state: state.clone(), o, view, cross, gap, side, n: 0, y: before - offset, keys: vec![], placed: vec![],
            wide: 0.0, full: false, last_size: 0.0, plain: false,
        };
        let kind = if o.vertical { hit::SCROLL_V } else { hit::SCROLL_H };
        let mods = if scrolls && o.enabled { mods.hit(id, kind) } else { mods };
        let node = self.node_on(id, NodeKind::Set(size.clone(), given), mods.add(Mod::ClipAlong(o.vertical)), |ui| f(ui, &mut l));

        let mut s = state.0.borrow_mut();
        let s = &mut *s;
        let end = if l.n == 0 { before + after } else { l.y - gap + after };
        let mut shift = 0.0;
        if !l.full && end < view {
            let above = if s.first == 0 { s.offset } else { INF };
            shift = (view - end).min(above).max(0.0).round();
            if shift > 0.0 {
                s.offset -= shift;
                (s.pending, s.speed) = (s.pending.min(0.0), s.speed.min(0.0));
                if s.first > 0 { self.again = true }
            }
        }
        if let Some((i, h)) = s.guess {
            let real = l.placed.iter().filter(|p| p.0 == i).count() > 0;
            let now = l.keys.get(i).and_then(|k| s.sizes.get(k)).copied();
            if let (true, Some(now)) = (real, now) {
                if (now - h).abs() > 0.5 {
                    s.offset += now - h;
                    self.again = true;
                }
            }
        }
        // The item at the top stays there when others come or go above it.
        let was = s.keys.get(s.first).copied();
        let mut moved = false;
        if !(s.first == 0 && s.offset < 1.0) && was.is_some() && l.keys.get(s.first) != was.as_ref() {
            if let Some(i) = l.keys.iter().position(|k| Some(*k) == was) {
                s.first = i;
                moved = true;
                self.again = true;
            }
        }
        s.changed |= s.keys != l.keys;
        let places = o.glide == Some(true) && s.changed && !self.still;
        s.shown.clear();
        for &(i, k, y, across) in &l.placed {
            let y = y + shift;
            let a = Al(o.align, o.align).x(cross.min(if cross.is_finite() { cross } else { l.wide + 2.0 * side }) - 2.0 * side - across);
            let a = if a.is_finite() { a + side } else { side };
            let mut at = y;
            if o.glide.is_some() && !moved {
                if let Some(g) = l.keys.get(i).and_then(|k| s.glides.get_mut(k)) {
                    if let Some(was) = g.y.filter(|was| places && (was - y).abs() > 0.5) {
                        g.off.snap(was - y);
                        g.off.launch(0.0, 0.0, tween(GLIDE), self.now);
                    }
                    at += self.run(&mut g.off);
                    g.y = Some(at);
                }
            }
            let n = &mut self.nodes[k];
            if o.vertical { (n.x, n.y) = (a, at.round()) } else { (n.x, n.y) = (y.round(), a) }
            let along = if o.vertical { n.h } else { n.w };
            match s.shown.last_mut() {
                Some(last) if last.0 == i => last.2 += along,
                _ => s.shown.push((i, y, along)),
            }
            self.adopt(node, k);
        }
        if !moved {
            if o.glide.is_some() {
                if s.changed || s.known.is_empty() { s.known = l.keys.iter().copied().collect() }
                let there: HashSet<usize> = l.placed.iter().map(|p| p.0).collect();
                let there: HashSet<u64> = there.iter().filter_map(|i| l.keys.get(*i)).copied().collect();
                s.glides.retain(|k, _| there.contains(k));
            }
            s.changed = false;
        }
        s.keys = l.keys;
        s.count = l.n;
        s.view = view;
        if s.sizes.len() > s.keys.len() * 2 + 64 {
            let live: std::collections::HashSet<u64> = s.keys.iter().copied().collect();
            s.sizes.retain(|k, _| live.contains(k));
        }
        while s.first + 1 < s.count {
            let Some(h) = s.keys.get(s.first).and_then(|k| s.sizes.get(k)).copied() else { break };
            if before - s.offset + h + gap > 0.0 { break }
            s.offset -= h + gap;
            s.first += 1;
        }
        let (back, on) = (!s.at_top(), l.full || end > view + 0.5);
        if (back || on) != (s.back || s.on) { self.busy = true }
        (s.back, s.on) = (back, on);
        if !on { (s.pending, s.speed) = (s.pending.min(0.0), s.speed.min(0.0)) }
        let long = if l.full || s.first > 0 { view } else { (end + s.offset).min(view) };
        let across = l.wide + 2.0 * side;
        size.set(if o.vertical { (across, long) } else { (long, across) });
    }
    /// A column that scrolls when it is taller than the room it has.
    #[track_caller]
    pub fn scroll(&mut self, mods: M, state: &Var<ListState>, f: impl FnOnce(&mut Ui)) {
        self.list(mods, state, col(), |ui, l| {
            l.item(ui, 0, |ui| {
                ui.col(m().fill_w(), Arr::Start, START, f);
            })
        });
    }
}
