//! The queue beside the player's picture: what comes next and why, to be put in another order, taken out
//! or chosen from.
use crate::cfg;
use crate::icons::*;
use crate::now::Pane;
use crate::parts::*;
use crate::player::Repeat;
use crate::state::*;
use crate::strings::*;
use bcore::model::*;
use bcore::queue::{key, Queue};
use kit::*;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

const GUTTER: f32 = crate::now::SIDE;
const FADE: f32 = 28.0;
const TOP: f32 = 2.0;
/// Headings hand over to each other: the old one goes, then the new one comes.
const OUT: f32 = 80.0;
const IN: f32 = 120.0;
const GEOMETRY: Ease = Ease::Cubic(0.35, 0.0, 0.65, 1.0);
const RED: Color = rgb(0xE35B67);

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
enum Part { History, User, Context, Autoplay }
const AHEAD: [Part; 3] = [Part::User, Part::Context, Part::Autoplay];
/// One song of the queue: its place there, and a name that stays with it.
#[derive(Clone, Copy, PartialEq, Debug)]
struct Track { at: usize, key: u64, pick: u64 }
#[derive(Default, Clone, PartialEq, Debug)]
struct Tracks { history: Vec<Track>, user: Vec<Track>, context: Vec<Track>, autoplay: Vec<Track> }
impl Tracks {
    fn of(q: &Queue, history: bool) -> Tracks {
        let mut t = Tracks::default();
        if q.current().is_none() { return t }
        let mut seen: HashMap<String, u32> = HashMap::new();
        for (at, s) in q.songs.iter().enumerate() {
            let name = key(s);
            let n = seen.entry(name.clone()).or_default();
            *n += 1;
            if at == q.index || at < q.index && !history { continue }
            let part = if at < q.index { Part::History } else { match s.tier { Tier::User => Part::User, Tier::Context => Part::Context, Tier::Autoplay => Part::Autoplay } };
            let track = Track { at, key: hash((part, &name, *n)), pick: hash((&name, *n)) };
            match part { Part::History => &mut t.history, Part::User => &mut t.user, Part::Context => &mut t.context, Part::Autoplay => &mut t.autoplay }.push(track);
        }
        t
    }
    fn part(&self, p: Part) -> &Vec<Track> { match p { Part::History => &self.history, Part::User => &self.user, Part::Context => &self.context, Part::Autoplay => &self.autoplay } }
    fn all(&self) -> impl Iterator<Item = &Track> { self.history.iter().chain(&self.user).chain(&self.context).chain(&self.autoplay) }
    /// The item where what comes next begins.
    fn start(&self) -> usize { if self.history.is_empty() { 0 } else { 1 + self.history.len() } }
}

/// What was asked of the queue, done once all of it has been built.
enum Act { Play(Track, Part), Remove(usize), Later(usize), Clear }
/// A row held by its handle.
#[derive(Clone)]
struct Hold { key: u64, grip: u64, part: Part, song: Song, center: f32, size: f32, top: f32, waiting: Option<usize> }
#[derive(Default)]
pub struct QueuePane {
    /// The songs chosen, while choosing.
    pub chosen: Option<HashSet<u64>>,
    hold: Option<Hold>,
    pub notice: Option<Notice>,
    undo: Option<Queue>,
    notices: u64,
    /// How much of the list's foot the player's controls cover, px.
    pub under: f32,
}
impl State {
    fn picked(&self) -> Vec<Track> {
        let Some(c) = &self.full.queue.chosen else { return vec![] };
        Tracks::of(&self.player.queue, cfg::SHOW_QUEUE_HISTORY.on()).all().filter(|t| c.contains(&t.pick)).copied().collect()
    }
    pub fn remove_queued(&mut self, mut at: Vec<usize>) {
        if at.is_empty() || self.blocked() { return }
        let before = self.player.queue.clone();
        let text = match at[..] {
            [one] => trf(s::QUEUE_REMOVED_SONG, &[&before.songs.get(one).map_or("", |s| &s.title)]),
            _ => many(s::QUEUE_REMOVED_COUNT, at.len()),
        };
        at.sort_unstable_by(|a, b| b.cmp(a));
        self.edit_queue(|q| at.iter().fold(q.clone(), |q, i| q.remove(*i)));
        let q = &mut self.full.queue;
        q.notices += 1;
        let id = q.notices;
        q.undo = Some(before);
        q.notice = Some(Notice { id, text });
        self.later(5000, move |st| if st.full.queue.notice.as_ref().is_some_and(|n| n.id == id) { (st.full.queue.notice, st.full.queue.undo) = (None, None) });
    }
    fn undo_queue(&mut self) {
        self.full.queue.notice = None;
        let (Some(was), Some(now)) = (self.full.queue.undo.take(), self.player.queue.current().map(key)) else { return };
        if let Some(index) = was.songs.iter().position(|s| key(s) == now) { self.edit_queue(|_| Queue { index, ..was.clone() }) }
    }
}
/// Where the songs of a list came from, when that has a name.
fn source_name(q: &Queue, t: &Tracks) -> Option<String> {
    let first = &q.songs[t.context.first()?.at];
    if first.source_type == Some(SourceType::Queue) { return None }
    let name = |s: &Song| s.source.clone().filter(|n| !n.trim().is_empty() && s.source_id.as_ref() != Some(n));
    let id = first.source_id.as_ref().filter(|i| !i.trim().is_empty());
    name(first).or_else(|| q.current().filter(|c| id.is_some() && c.source_id.as_ref() == id && c.source_type == first.source_type).and_then(name))
}

pub fn queue_panel(st: &mut State, ui: &mut Ui) {
    let choosing = st.full.queue.chosen.is_some();
    ui.col(m().fill_w(), Arr::Start, START, |ui| {
        pills(st, ui);
        let hand = tween_with(OUT + IN, GEOMETRY);
        ui.visible(choosing, m().fill_w(), Tr::fade(hand).and_grow(false, true, Al::TL, hand), Tr::fade(hand).and_grow(false, true, Al::TL, hand), |ui| choosing_head(st, ui));
bleed(ui, m().weight(1.0).fill_w(), GUTTER, |ui| rows(st, ui));
    });
}

// ---- The switches ----

#[track_caller]
fn pill(ui: &mut Ui, icon: &'static Icon, on: bool, enabled: bool, wait: f64) -> bool {
    let c = ui.click_if(enabled);
    let back = ui.anim_color(WHITE.a(if on { 0.76 } else { 0.14 }), SPRING);
    let ink = ui.anim_color(if on { BLACK.a(0.9) } else { WHITE }, SPRING);
    let last = ui.remember(|| f64::NEG_INFINITY);
    ui.stack(m().weight(1.0).h(48.0).alpha(if enabled { 1.0 } else { 0.38 }).tap_plain(&c), Al::C, |ui| {
        ui.stack(m().fill_w().h(36.0).clip(CIRCLE).bg(back).add(Mod::Feel { hover: c.over, press: c.down, ink }), Al::C, |ui| ui.icon_sized(icon, 24.0, ink));
    });
    let hit = c.clicked && ui.now - last.get() >= wait;
    if hit { last.set(ui.now) }
    hit
}
fn pills(st: &mut State, ui: &mut Ui) {
    ui.row(m().fill_w().pad2(0.0, 4.0), Arr::Gap(8.0), START, |ui| {
        let on = st.player.shuffled();
        if pill(ui, &BC_QUEUE_SHUFFLE, on, true, 0.4) && !st.blocked() { st.set_shuffle(!on) }
        let r = st.player.repeat;
        if pill(ui, if r == Repeat::One { &BC_QUEUE_REPEAT_ONE } else { &BC_QUEUE_REPEAT }, r != Repeat::Off, true, 0.0) { st.cycle_repeat() }
        let on = st.goes_on();
        if pill(ui, &BC_INFINITY, on, true, 0.7) && !st.blocked() { st.set_autoplay(!on) }
        let on = cfg::AUTOMIX.on();
        if pill(ui, &BC_QUEUE_AUTO_MIX, on, !st.party.inside(), 0.0) { cfg::AUTOMIX.set(!on) }
    });
}

// ---- Headings ----

/// Something at a heading's end that takes its room only while it is there.
#[track_caller]
fn action(ui: &mut Ui, shown: bool, f: impl FnOnce(&mut Ui, bool)) {
    let id = ui.id();
    let p = ui.anim_on(id, if shown { 1.0 } else { 0.0 }, if shown { Spec::Tween(IN, OUT, GEOMETRY) } else { tween_with(OUT, GEOMETRY) });
    if !shown && p <= 0.0 { return }
    let measure: Measure = Rc::new(move |ui, kids, con| {
        let s = kids.iter().fold((0f32, 0f32), |s, &k| { let n = ui.measure(k, con); (s.0.max(n.0), s.1.max(n.1)) });
        let room = ((s.0 * p).round(), (s.1 * p).round());
        for &k in kids { (ui.nodes[k].x, ui.nodes[k].y) = (room.0 - s.0, ((room.1 - s.1) / 2.0).round()) }
        room
    });
    ui.custom(m(), measure, |ui| { ui.stack(m().layer(Layer { alpha: p, sx: p, sy: p, origin: (1.0, 0.5), ..Layer::default() }), Al::TL, |ui| f(ui, shown)); });
}
/// A heading's words. New ones wait until the old ones have gone.
#[track_caller]
fn words(ui: &mut Ui, text: &str, style: TS) {
    let kept = ui.remember(|| (Rc::new(text.to_string()), Anim::new(1.0)));
    let (mut shown, mut a) = kept.get();
    if ui.still { shown = Rc::new(text.to_string()); a.snap(1.0) }
    if *shown != text {
        if a.target != 0.0 { a.to(0.0, tween_with(OUT, GEOMETRY), ui.now) }
        if a.value <= 0.0 { shown = Rc::new(text.to_string()); a.to(1.0, tween_with(IN, GEOMETRY), ui.now) }
    } else if a.target != 1.0 { a.to(1.0, tween_with(IN, GEOMETRY), ui.now) }
    let alpha = ui.run(&mut a);
    if *shown != text { ui.animate() }
    ui.text(m().alpha(alpha), shown.as_str(), style);
    kept.set((shown, a));
}
/// Words on the left, buttons on the right. `up` keeps the words where one line of them would be.
#[track_caller]
fn heading(ui: &mut Ui, mods: M, gap: f32, up: bool, text: impl FnOnce(&mut Ui), actions: impl FnOnce(&mut Ui)) {
    let measure: Measure = Rc::new(move |ui, kids, con| {
        let (line, gap) = (ui.px(48.0), ui.px(gap));
        let a = ui.measure(kids[1], Con::max(con.maxw, con.maxh));
        let t = ui.measure(kids[0], Con::max((con.maxw - a.0 - gap).max(0.0), con.maxh));
        let mid = if up { t.1.max(line) } else { t.1.max(a.1) };
        let (y, z) = (((mid - t.1) / 2.0).max(0.0).floor(), ((mid - a.1) / 2.0).max(0.0).floor());
        ui.nodes[kids[0]].y = y;
        (ui.nodes[kids[1]].x, ui.nodes[kids[1]].y) = (con.maxw - a.0, z);
        (con.maxw, (y + t.1).max(z + a.1))
    });
    ui.custom(mods.fill_w(), measure, |ui| {
        ui.col(m(), Arr::Start, START, text);
        ui.row(m(), Arr::Start, MID, actions);
    });
}
/// The last button stands over the rows' handles.
const EDGE: f32 = 16.5 - 10.0 / 3.0;
fn small_button(ui: &mut Ui, mods: M, label: &str, on: bool) -> bool {
    let c = ui.click_if(on);
    let style = ui.theme.t.label_large.c(WHITE.a(if on { 0.75 } else { 0.25 })).lines(2);
    ui.stack(mods.max_w(88.0).clip(CIRCLE).tap(&c).pad2(8.0, 4.0), Al::C, |ui| { ui.text(m(), label, style); });
    c.clicked
}
fn add_all(ui: &mut Ui, on: bool) -> bool {
    icon_button(ui, m(), &MD_PLAYLIST_ADD, 48.0, 20.0, WHITE.a(if on { 0.75 } else { 0.25 }), on).clicked
}
fn choosing_head(st: &mut State, ui: &mut Ui) {
    let t = ui.theme;
    let n = st.picked().len();
    let on = st.full.queue.chosen.is_some();
    let last = ui.remember(|| n);
    if on { last.set(n) }
    heading(ui, m().pad4(0.0, 0.0, 0.0, 4.0), 0.0, false, |ui| words(ui, &trf(s::QUEUE_SELECTED_COUNT, &[&last.get()]), t.t.title_large.c(WHITE)), |ui| action(ui, on, |ui, on| {
        ui.row(m(), Arr::Start, MID, |ui| {
            if text_button(ui, m(), tr(s::QUEUE_SELECT_ALL), WHITE, on) {
                let all = Tracks::of(&st.player.queue, cfg::SHOW_QUEUE_HISTORY.on()).all().map(|t| t.pick).collect();
                st.full.queue.chosen = Some(all);
            }
            if icon_button(ui, m(), &MD_CLOSE, 48.0, 24.0, WHITE, on).clicked { st.full.queue.chosen = None }
        });
    }));
}
/// Songs to be put into a playlist.
fn songs_of(q: &Queue, rows: &[Track]) -> Vec<Song> { rows.iter().map(|t| q.songs[t.at].clone()).collect() }

fn part_head(st: &mut State, ui: &mut Ui, t: &Tracks, part: Option<Part>, primary: bool, shown: bool, act: &mut Option<Act>) {
    let th = ui.theme;
    let none = vec![];
    let rows = part.map_or(&none, |p| t.part(p));
    let q = &st.player.queue;
    let r = st.player.repeat;
    let source = match part {
        Some(Part::Context) => source_name(q, t).map_or_else(|| tr(s::QUEUE_FROM_QUEUE).to_string(), |n| trf(s::QUEUE_FROM_SOURCE, &[&n])),
        Some(Part::Autoplay) => tr(match r { Repeat::All if primary => s::QUEUE_FROM_AUTOPLAY_REPEAT_ALL, Repeat::One if primary => s::QUEUE_FROM_AUTOPLAY_REPEAT_ONE, _ => s::QUEUE_FROM_AUTOPLAY }).into(),
        None => tr(if q.current().is_some() && st.goes_on() && r == Repeat::All { s::QUEUE_FROM_AUTOPLAY_REPEAT_ALL } else { s::QUEUE_IS_EMPTY }).into(),
        _ => tr(s::QUEUE_FROM_QUEUE).into(),
    };
    let last = ui.remember(|| source.clone());
    if shown { last.set(source.clone()) }
    let source = if shown { source } else { last.get() };
    let any = shown && st.full.queue.chosen.is_none() && !rows.is_empty();
    let user = part == Some(Part::User);
    let free = !st.player.fixed();
    let mods = m().pad4(0.0, if primary { TOP } else { 12.0 }, 0.0, 6.0);
    heading(ui, mods, 8.0, primary, |ui| {
        if primary {
            let b = th.t.body_medium;
            words(ui, tr(s::QUEUE_CONTINUE_PLAYING), th.t.title_large.sz(b.size).lh(b.lh).ls(b.ls).c(WHITE).lines(2));
        }
        let style = th.t.body_medium.c(WHITE.a(0.62));
        words(ui, &source, if matches!(part, None | Some(Part::Autoplay)) { style } else { style.lines(2) });
    }, |ui| {
        ui.row(m().offset(EDGE, 0.0), Arr::Start, MID, |ui| {
            action(ui, any && primary, |ui, on| if small_button(ui, m().min_h(48.0), tr(s::QUEUE_SELECT), free && on) { st.full.queue.chosen = Some(HashSet::new()) });
            action(ui, any && user, |ui, on| if small_button(ui, m(), tr(s::CLEAR), free && on) { *act = Some(Act::Clear) });
            action(ui, any, |ui, on| {
                let mut hit = false;
                ui.stack(m().when(user, |m| m.pad4(4.0, 0.0, 0.0, 0.0)), Al::TL, |ui| hit = add_all(ui, free && on));
                if hit { let songs = songs_of(&st.player.queue, rows); st.add_to_playlist(songs, None) }
            });
        });
    });
}

// ---- The rows ----

/// How much of a part of the queue is there, and the rows it had while it goes.
#[derive(Clone)]
struct Coming { song: String, p: Anim, had: Rc<Vec<(Track, Song)>> }

fn rows(st: &mut State, ui: &mut Ui) {
    let history = cfg::SHOW_QUEUE_HISTORY.on();
    let mut t = Tracks::of(&st.player.queue, history);
    if let Some(c) = &mut st.full.queue.chosen {
        let there: HashSet<u64> = t.all().map(|t| t.pick).collect();
        c.retain(|k| there.contains(k));
        st.full.queue.hold = None;
    }
    let playing = st.player.queue.current().map(key).unwrap_or_default();
    let list = ui.remember(ListState::default);
    let foot = ui.id();
    // It opens where what comes next begins, and goes back there with every new song, unless one was picked here.
    let was = ui.remember(|| None::<(String, bool)>);
    let target = t.start();
    match was.get() {
        None => list.with(|l| l.jump(target, 0.0)),
        Some((s, h)) if s != playing || h != history => {
            let away = list.with(|l| l.first != target || l.offset != 0.0);
            if away && st.full.queue.chosen.is_none() && st.full.queue.hold.is_none() { let now = ui.now; list.with(|l| l.go(target, 0.0, spring_px(1.0, 400.0), now)) }
        }
        _ => {}
    }
    was.set(Some((playing.clone(), history)));
    if hold_on(st, ui, &list, &t) { t = Tracks::of(&st.player.queue, history) }
    st.scrolled(ui, list.with(|l| l.travel));

    let (r, auto) = (st.player.repeat, st.goes_on());
    let empty = t.user.is_empty() && t.context.is_empty() && t.autoplay.is_empty();
    let auto_part = !empty && (auto || !t.autoplay.is_empty());
    let primary = AHEAD.into_iter().find(|p| if *p == Part::Autoplay { auto_part } else { !t.part(*p).is_empty() });
    let choosing = st.full.queue.chosen.is_some();
    // Rows glide when the queue changed, but not when what is above them did.
    let geometry = hash((t.history.is_empty(), t.user.is_empty(), t.context.is_empty(), t.autoplay.is_empty(), source_name(&st.player.queue, &t), auto_part, r as u8, auto, choosing));
    let before = ui.remember(|| geometry);
    let glide = before.get() == geometry || st.full.queue.hold.is_some();
    before.set(geometry);

    let under = st.full.queue.under;
    // Room for the controls is made at once, and taken away only when the list has come to rest.
    let kept = ui.remember(|| Anim::new(under));
    let mut k = kept.get();
    if under >= k.value { k.snap(under) } else if !list.with(|l| l.moving()) { k.to(under, tween(220.0), ui.now) }
    let room = ui.run(&mut k).max(under);
    kept.set(k);
    let floor = ui.rect(foot).map_or(0.0, |b| b.h() / ui.dp - under / ui.dp).max(0.0) + room / ui.dp;
    let (list2, dp) = (list.clone(), ui.dp);
    let fades = m().fill_w().draw_with(move |d, content| {
        let top = list2.with(|l| l.shown.iter().find(|s| s.0 == target).map_or(FADE * dp, |s| (TOP * dp + s.1.abs()).min(FADE * dp)));
        if under <= 0.0 { return fade_list(d, content, top, FADE * dp) }
        let seen = D { h: (d.h - under).max(0.0), ..*d };
        d.c.save();
        d.c.clip_rect(seen.rect(), None, false);
        fade_list(&seen, content, top, FADE * dp);
        d.c.restore();
    });
    let mut act = None;
    let coming: Vec<Var<Coming>> = AHEAD.iter().map(|p| {
        let n = t.part(*p).len();
        ui.remember_on(hash((foot, *p)), || Coming { song: playing.clone(), p: Anim::new(if n > 0 { 1.0 } else { 0.0 }), had: Default::default() })
    }).collect();
    ui.list(fades, &list, col().side(GUTTER).pad(0.0, floor).glide(glide).always(), |ui, l| {
        if !t.history.is_empty() {
            l.item(ui, "history", |ui| heading(ui, m().pad4(0.0, 12.0, 0.0, 6.0), 0.0, false, |ui| words(ui, tr(s::PREVIOUSLY_PLAYED), ui.theme.t.title_medium.c(WHITE.a(0.75))), |ui| {
                ui.row(m().offset(EDGE, 0.0), Arr::Start, MID, |ui| action(ui, !choosing, |ui, on| {
                    if add_all(ui, !st.player.fixed() && on) { let songs = songs_of(&st.player.queue, &t.history); st.add_to_playlist(songs, None) }
                }));
            }));
            for tr in &t.history { l.item(ui, tr.key, |ui| row(st, ui, &t, *tr, Part::History, &mut act)) }
        }
        l.plain = true;
        l.item(ui, "first", |ui| part_head(st, ui, &t, primary, true, true, &mut act));
        for (p, came) in AHEAD.into_iter().zip(&coming) {
            let there = t.part(p);
            let shown = Some(p) != primary && if p == Part::Autoplay { auto_part } else { !there.is_empty() };
            l.plain = true;
            l.item(ui, (p, "head"), |ui| {
                let hand = tween_with(OUT + IN, GEOMETRY);
                let tr = Tr::fade(hand).and_grow(false, true, Al::TL, hand);
                ui.visible(shown, m().fill_w(), tr, tr, |ui| part_head(st, ui, &t, Some(p), false, shown, &mut act));
            });
            let mut c = came.get();
            let to = if there.is_empty() { 0.0 } else { 1.0 };
            if c.song != playing || ui.still { c.song = playing.clone(); c.p.snap(to) }
            c.p.to(to, if to > 0.0 { Spec::Tween(OUT + IN - OUT / 2.0, OUT / 2.0, GEOMETRY) } else { tween_with(OUT + IN, GEOMETRY) }, ui.now);
            let part = ui.run(&mut c.p);
            let going = there.is_empty() && p == Part::Autoplay && (r == Repeat::All || !auto) && part > 0.0;
            if p == Part::Autoplay && !going && (c.had.len() != there.len() || !c.had.iter().zip(there).all(|(a, b)| a.0 == *b)) {
                c.had = Rc::new(there.iter().take(40).map(|t| (*t, st.player.queue.songs[t.at].clone())).collect());
            }
            let had = c.had.clone();
            came.set(c);
            l.plain = part < 1.0;
            let presence = |ui: &mut Ui, f: &mut dyn FnMut(&mut Ui)| if part < 1.0 { ui.stack(m().fill_w().alpha(part).clip_box().part(1.0, part, Al::TL), Al::TL, |ui| f(ui)); } else { ui.stack(m().fill_w(), Al::TL, |ui| f(ui)); };
            if going {
                for (tr, song) in had.iter() { l.item(ui, tr.key, |ui| presence(ui, &mut |ui| plain_row(ui, m(), song, None, true, false, None))) }
                continue;
            }
            for tr in there { l.item(ui, tr.key, |ui| presence(ui, &mut |ui| row(st, ui, &t, *tr, p, &mut act))) }
        }
    });
    if let Some(h) = &st.full.queue.hold {
        ui.stack(m().match_parent().clip_box().pad2(GUTTER, 0.0), Al::TL, |ui| plain_row(ui, m().offset_px(0.0, h.top.round()), &h.song, None, true, true, None));
    }
    ui.col(m().at(Al::BC).pad2(GUTTER, 0.0).fill_w().place(foot).pad4(0.0, 0.0, 0.0, under / ui.dp), Arr::Start, MID, |ui| {
        let notice = st.full.queue.notice.clone();
        if crate::bars::notice_host(ui, notice.as_ref(), Some(tr(s::QUEUE_UNDO_ACTION)), true) { st.undo_queue() }
        let on = st.full.queue.chosen.is_some();
        let soft = spring_px(1.0, 400.0);
        let tr = Tr::fade(spring(1.0, 400.0)).and_slide(0.0, 1.0, soft).and_grow(false, true, Al::BL, soft);
        ui.visible(on, m().fill_w(), tr, tr, |ui| chosen_bar(st, ui));
    });
    match act {
        Some(Act::Play(tr, part)) => {
            // The place under the pointer is kept: what follows the song comes to where it was.
            let top = list.with(|l| l.shown.iter().find(|s| s.0 == index_of(&t, tr.key)).map(|s| s.1));
            st.jump(tr.at);
            let start = Tracks::of(&st.player.queue, history).start();
            if let (Some(top), true) = (top, part != Part::History) { list.with(|l| l.jump(start, -top)) }
            was.set(Some((st.player.queue.current().map(key).unwrap_or_default(), history)));
        }
        Some(Act::Remove(at)) => st.remove_queued(vec![at]),
        Some(Act::Later(at)) => st.edit_queue(|q| match q.songs.get(at) { Some(s) => q.remove(at).add(Song { entry_id: None, ..s.clone() }, false), None => q.clone() }),
        Some(Act::Clear) => st.edit_queue(|q| q.without_added()),
        None => {}
    }
}
/// Which item of the list a row is.
fn index_of(t: &Tracks, key: u64) -> usize {
    let mut i = 0;
    if !t.history.is_empty() {
        i += 1;
        if let Some(k) = t.history.iter().position(|t| t.key == key) { return i + k }
        i += t.history.len();
    }
    i += 1;
    for p in AHEAD {
        i += 1;
        if let Some(k) = t.part(p).iter().position(|t| t.key == key) { return i + k }
        i += t.part(p).len();
    }
    usize::MAX
}

fn row(st: &mut State, ui: &mut Ui, t: &Tracks, tr: Track, part: Part, act: &mut Option<Act>) {
    let song = st.player.queue.songs[tr.at].clone();
    let locked = st.player.fixed();
    if let Some(chosen) = &mut st.full.queue.chosen {
        let on = chosen.contains(&tr.pick);
        let c = ui.click_if(!locked);
        plain_row(ui, m(), &song, Some(on), false, on, Some(&c));
        if c.clicked && !chosen.remove(&tr.pick) { chosen.insert(tr.pick); }
        return;
    }
    let held = st.full.queue.hold.as_ref().is_some_and(|h| h.key == tr.key);
    let free = !locked && st.full.queue.hold.is_none();
    let to_front = cfg::SWIPE_NEXT.on();
    let place = if to_front { t.user.first() } else { t.user.last() };
    let queueable = place.is_none_or(|p| p.key != tr.key);
    let id = ui.id();
    let swipe = ui.remember(Swipe::default);
    let mut s = swipe.get();
    let wide = ui.rect(id).map_or(1.0, |b| b.w());
    let d = ui.drag_on(id);
    if d.started { s.mine = free && d.total.0.abs() > d.total.1.abs() }
    if (d.on || d.ended) && !s.mine { crate::now::pull_sheet(st, ui, &d) }
    let gone = s.run(ui, &d, wide, free, queueable);
    let x = s.off.value;
    let shown = s.height.value;
    let red = x < 0.0;
    let c = ui.click_if(!locked && !s.busy());
    let tint = if red { RED } else { ui.theme.primary };
    let mods = m().fill_w().when(held, |m| m.alpha(0.0)).clip(r(8.0)).when(shown < 1.0, |m| m.part(1.0, shown.max(0.001), Al::TL)).place(id);
    ui.stack(mods.when(!locked, |m| m.hit(id, hit::DRAG)), Al::TL, |ui| {
        if x != 0.0 {
            let part = m().match_parent().draw_with(move |d, content| {
                d.c.save();
                let edge = if x > 0.0 { sk::Rect::new(0.0, 0.0, x, d.h) } else { sk::Rect::new(d.w + x, 0.0, d.w, d.h) };
                d.c.clip_rect(edge, None, true);
                content();
                d.c.restore();
            }).bg(tint.a(0.22)).pad2(20.0, 0.0);
            ui.stack(part, if red { Al::CR } else { Al::CL }, |ui| ui.icon_sized(if red { &MD_DELETE } else { &MD_PLAYLIST_ADD }, 24.0, tint));
        }
        let mut grip = None;
        ui.stack(m().fill_w().layer(Layer { tx: x, ..Layer::default() }), Al::TL, |ui| grip = plain_row_with(ui, m(), &song, None, Some(part != Part::History && !locked), false, Some(&c), !s.busy()));
        if let Some(g) = grip { if g.started && free { take(st, tr, g.id, part, &song) } }
    });
    swipe.set(s);
    if c.clicked { *act = Some(Act::Play(tr, part)) }
    if c.held { st.more_song(song.clone(), MenuFrom::Queue) }
    if gone { *act = Some(if red { Act::Remove(tr.at) } else { Act::Later(tr.at) }) }
}
/// A song of the queue as a menu shows it, lifted.
pub fn preview(ui: &mut Ui, song: &Song) { plain_row_with(ui, m(), song, None, None, false, None, true); }
fn plain_row(ui: &mut Ui, mods: M, song: &Song, chosen: Option<bool>, handle: bool, lit: bool, c: Option<&Click>) { plain_row_with(ui, mods, song, chosen, Some(handle), lit, c, true); }
/// A song and what can be done with it. What its handle does, if it has one.
fn plain_row_with(ui: &mut Ui, mods: M, song: &Song, chosen: Option<bool>, handle: Option<bool>, lit: bool, c: Option<&Click>, grips: bool) -> Option<Drag> {
    let t = ui.theme;
    let mut grip = None;
    let mods = mods.fill_w().clip(r(8.0)).bg(if lit { WHITE.a(0.06) } else { CLEAR });
    ui.row(match c { Some(c) => mods.tap(c), None => mods }.pad2(0.0, 6.0), Arr::Start, MID, |ui| {
        if let Some(on) = chosen { ui.stack(m().size(32.0), Al::C, |ui| checkbox(ui, on)); }
        let wide = track_size(44.0, song.is_video);
        ui.image(wide.clip(r(6.0)).then(thumb_edge(m(), r(6.0), &t)).bg(WHITE.a(0.08)), &song.art(ROW_ART), 44.0, Fit::Crop);
        ui.gap_w(12.0);
        ui.col(m().weight(1.0), Arr::Start, START, |ui| {
            song_title(ui, m(), &song.title, song.explicit, t.t.title_medium.c(WHITE.a(0.92)));
            ui.text(m(), song.artist.as_str(), t.t.body_medium.c(WHITE.a(0.55)).one());
        });
        let Some(handle) = handle else { return };
        if !handle || chosen.is_some() { return ui.gap_w(24.0) }
        let id = ui.id();
        let d = ui.drag_on(id);
        ui.icon(m().size(20.0).when(!grips, |m| m.alpha(0.0)).offset(4.0, 0.0).when(grips, |m| m.hit(id, hit::DRAG)), &MD_DRAG_HANDLE, WHITE.a(0.4));
        ui.gap_w(4.0);
        grip = Some(d);
    });
    grip
}
/// Material's box to tick.
fn checkbox(ui: &mut Ui, on: bool) {
    let t = ui.theme;
    let p = ui.anim(if on { 1.0 } else { 0.0 }, tween(if on { 150.0 } else { 100.0 }));
    let full = ui.anim_color(if on { t.primary } else { t.primary.a(0.0) }, tween(if on { 50.0 } else { 100.0 }));
    let edge = ui.anim_color(if on { t.primary } else { t.on_surface_variant }, tween(if on { 50.0 } else { 100.0 }));
    ui.space(m().size(20.0).draw(move |d| {
        let w = 2.0 * d.dp;
        d.round(d.rect().with_inset((1.0 * d.dp, 1.0 * d.dp)), 2.0 * d.dp, full);
        d.c.draw_round_rect(d.rect().with_inset((1.0 * d.dp, 1.0 * d.dp)).with_inset((w / 2.0, w / 2.0)), 1.0 * d.dp, 1.0 * d.dp, &stroke(edge, w, false));
        if p <= 0.0 { return }
        let at = |x: f32, y: f32| (d.w * x, d.h * y);
        let (a, b, c) = (at(0.2, 0.5), at(0.4, 0.7), at(0.8, 0.3));
        let first = (p * 3.0).min(1.0);
        let mut path = sk::PathBuilder::new();
        path.move_to(a);
        path.line_to((lerp(a.0, b.0, first), lerp(a.1, b.1, first)));
        let second = ((p * 3.0 - 1.0) / 2.0).max(0.0);
        if second > 0.0 { path.line_to((lerp(b.0, c.0, second), lerp(b.1, c.1, second))); }
        d.c.draw_path(&path.detach(), &stroke(t.on_primary, w, false));
    }));
}

/// A row pushed aside: far enough to the left it goes, to the right it is queued.
#[derive(Clone, Copy)]
struct Swipe { off: Anim, height: Anim, mine: bool, stage: u8 }
impl Default for Swipe { fn default() -> Swipe { Swipe { off: Anim::new(0.0), height: Anim::new(1.0), mine: false, stage: 0 } } }
impl Swipe {
    fn busy(&self) -> bool { self.stage != 0 || self.off.value != 0.0 }
    /// True once, when it has gone.
    fn run(&mut self, ui: &mut Ui, d: &Drag, wide: f32, on: bool, queueable: bool) -> bool {
        if !on && self.stage != 0 { *self = Swipe::default() }
        if self.mine && self.stage == 0 {
            if d.on { let x = (self.off.value + d.dx).clamp(-wide, wide); self.off.snap(x) }
            if d.ended {
                self.mine = false;
                let far = self.off.value.abs() >= wide * 0.45 && on && (self.off.value < 0.0 || queueable);
                if far { self.stage = 1; self.off.to(wide.copysign(self.off.value), tween(180.0), ui.now) } else { self.off.to(0.0, tween(220.0), ui.now) }
            }
        }
        ui.run(&mut self.off);
        ui.run(&mut self.height);
        if self.stage == 1 && !self.off.running { self.stage = 2; self.height.to(0.0, tween(180.0), ui.now); ui.animate() }
        else if self.stage == 2 && !self.height.running { self.stage = 3; return true }
        // Still here: it wasn't taken after all.
        else if self.stage == 3 { self.stage = 0; self.height.to(1.0, tween(180.0), ui.now); self.off.to(0.0, tween(220.0), ui.now); ui.animate() }
        false
    }
}

// ---- Another order ----

fn take(st: &mut State, tr: Track, grip: u64, part: Part, song: &Song) {
    st.full.queue.hold = Some(Hold { key: tr.key, grip, part, song: song.clone(), center: f32::NAN, size: 0.0, top: 0.0, waiting: None });
}
/// Moves the held row with the pointer, and the others out of its way. True when the order has changed.
fn hold_on(st: &mut State, ui: &mut Ui, list: &Var<ListState>, t: &Tracks) -> bool {
    let Some(mut h) = st.full.queue.hold.take() else { return false };
    let rows = t.part(h.part);
    let item = |key: u64| { let i = index_of(t, key); list.with(|l| l.shown.iter().find(|s| s.0 == i).copied()) };
    let grip = ui.drag_on(h.grip);
    if !grip.on || !rows.iter().any(|r| r.key == h.key) || st.player.fixed() { return false }
    let Some(me) = item(h.key) else { return false };
    if h.center.is_nan() { h.size = me.2; h.center = me.1 + me.2 / 2.0 }
    let half = h.size / 2.0;
    h.center += grip.dy;
    if let Some(a) = rows.first().and_then(|r| item(r.key)) { h.center = h.center.max(a.1 + half) }
    if let Some(b) = rows.last().and_then(|r| item(r.key)) { h.center = h.center.min(b.1 + b.2 - half) }
    let (view, first, back, on) = list.with(|l| (l.view - st.full.queue.under, l.first, l.back, l.on));
    let top = h.center - half;
    let floor = list.with(|l| l.shown.last().map_or(view, |s| (s.1 + s.2).min(view)));
    h.top = top.clamp(0.0, (floor - h.size).max(0.0));
    // Near an edge the list moves along.
    let zone = 40.0 * ui.dp;
    let (above, below) = (zone - top, top + h.size - (view - zone));
    let reach = if above > 0.0 && below <= 0.0 { -above } else if below > 0.0 && above <= 0.0 { below } else { 0.0 };
    let blocked = if reach < 0.0 { rows[0].key == h.key || !back } else { rows[rows.len() - 1].key == h.key || !on };
    if reach != 0.0 && !blocked {
        let speed = 340.0 * ui.dp * (0.2 + 0.8 * (reach.abs() / zone).min(1.0));
        let by = speed.copysign(reach) * ui.dt.min(1.0 / 30.0);
        list.with(|l| l.step(by));
        ui.animate();
    }
    let mut changed = false;
    if h.waiting.is_none_or(|w| w == me.0) {
        h.waiting = None;
        let near = rows.iter().filter(|r| r.key != h.key).filter_map(|r| Some((r, item(r.key)?))).min_by(|a, b| {
            let far = |s: (usize, f32, f32)| (s.1 + s.2 / 2.0 - h.center).abs();
            far(a.1).total_cmp(&far(b.1))
        });
        if let Some((r, s)) = near.filter(|(_, s)| (h.center - s.1 - s.2 / 2.0).abs() <= s.2 / 2.0 && !(s.0 == first && back)) {
            let from = rows.iter().find(|r| r.key == h.key).unwrap().at;
            let to = r.at;
            st.edit_queue(|q| q.shift(from, to));
            h.waiting = Some(s.0);
            changed = true;
        }
    }
    st.full.queue.hold = Some(h);
    changed
}

// ---- What to do with the chosen ----

fn chosen_bar(st: &mut State, ui: &mut Ui) {
    let shape = r(16.0);
    let picked = st.picked();
    let on = !picked.is_empty();
    let style = ui.theme.t.label_medium.center().c(WHITE).one();
    let mods = m().fill_w().clip(shape).frost(Frost::live(24.0, rgb(0x1C1C1E).a(if cfg::DISABLE_BLEND.on() { 0.7 } else { 0.45 })).shape(shape)).border(0.5, WHITE.a(0.10), shape).block();
    let mut did = None;
    ui.stack(mods.pad2(4.0, 6.0), Al::C, |ui| {
        ui.row(m().max_w(520.0).fill_w(), Arr::Start, MID, |ui| for (i, icon, label) in [(0, &BC_PLUS, tr(s::QUEUE_ADD_TO_PLAYLIST)), (1, &MD_DELETE, tr(s::QUEUE_SELECTION_REMOVE)), (2, &BC_DOWNLOAD, tr(s::QUEUE_DOWNLOAD))] {
            ui.key(i, |ui| {
                let c = ui.click_if(on);
                ui.col(m().weight(1.0).clip(r(12.0)).tap(&c).alpha(if on { 1.0 } else { 0.38 }).pad2(4.0, 8.0), Arr::Gap(4.0), MID, |ui| {
                    ui.icon_sized(icon, 22.0, WHITE);
                    ui.text(m(), label, style);
                });
                if c.clicked { did = Some(i) }
            });
        });
    });
    let songs = songs_of(&st.player.queue, &picked);
    match did {
        Some(0) => { st.add_to_playlist(songs, None); st.full.queue.chosen = None }
        Some(1) => { st.remove_queued(picked.iter().map(|t| t.at).collect()); st.full.queue.chosen = None }
        Some(_) => { st.download(songs); st.full.queue.chosen = None }
        None => {}
    }
}
impl State {
    /// One step back within the queue. False when there was none.
    pub fn queue_back(&mut self) -> bool { self.full.pane == Pane::Queue && self.full.queue.chosen.take().is_some() }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn song(id: &str, tier: Tier) -> Song { Song { id: id.into(), title: id.into(), entry_id: Some(format!("e{id}")), tier, ..Song::default() } }
    #[test]
    fn parts_and_places() {
        let q = Queue { songs: vec![song("a", Tier::Context), song("b", Tier::Context), song("c", Tier::User), song("d", Tier::Context), song("e", Tier::Autoplay)], index: 1 };
        let t = Tracks::of(&q, false);
        assert_eq!((t.history.len(), t.user.len(), t.context.len(), t.autoplay.len(), t.start()), (0, 1, 1, 1, 0));
        // The first heading, then each part's own heading and its rows.
        assert_eq!((index_of(&t, t.user[0].key), index_of(&t, t.context[0].key), index_of(&t, t.autoplay[0].key)), (2, 4, 6));
        let h = Tracks::of(&q, true);
        assert_eq!((h.start(), index_of(&h, h.history[0].key), index_of(&h, h.user[0].key)), (2, 1, 4));
        assert_eq!(t.user[0].key, h.user[0].key);
    }
}
