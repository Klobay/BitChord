//! The words of the playing song: finding them, the panel that follows them, and the line above the slider.
use crate::cfg;
use crate::chrome::*;
use crate::icons::*;
use crate::parts::*;
use crate::state::*;
use crate::strings::*;
use crate::swept::{self, voice, Look, Voice};
use bcore::lyrics::{self, Found, Line, Side, Source, Translated, Want};
use bcore::model::Song;
use kit::sk::{canvas::SaveLayerRec, BlendMode, Paint, Rect};
use kit::*;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

type Lines = Rc<Vec<Rc<Line>>>;
const EASE: Ease = Ease::Cubic(0.41, 0.0, 0.12, 0.99);
const SETTLE: f32 = 400.0;
const UNSUNG: f32 = 0.45;
const GLOW_ALPHA: f32 = 0.62;
/// Room around each line, for its glow.
const ROOM: f32 = 10.0;
const GUTTER: f32 = crate::now::SIDE;
pub const OFFSET: &str = "lyrics_offset_ms";
pub const OFFSET_MOST: i64 = 5_000;

// ---- Finding them ----

/// How a translation, or the words in Latin letters, is coming along.
#[derive(Default)]
enum Got { #[default] Idle, Loading, Already, Ready(Lines) }
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
enum Mode { #[default] Original, Translated, Romanized }
/// What the listener chose to have beside the words.
#[derive(Default)]
struct Other { to: String, translated: Got, romanized: Got, mode: Mode, job: u64, turns: u32 }

/// Whether a source had the song's words.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Heard { NotAsked, Asking, Found, NotFound }

#[derive(Default)]
pub struct Words {
    pub song: String,
    /// The song's length as the engine first told it, in ms.
    length: i64,
    /// Everything the last search depended on.
    asked: u64,
    settings: u64,
    sources: Vec<Source>,
    only: Option<Source>,
    pub looking: bool,
    source: Option<String>,
    found: Option<Arc<Found>>,
    pub lines: Lines,
    pub synced: bool,
    duet: bool,
    heard: HashMap<Source, bool>,
    loading: &'static str,
    intro: &'static str,
    other: Other,
    clock: Clock,
}
impl Words {
    pub fn missing(&self) -> bool { !self.looking && self.lines.is_empty() }
    fn sub(&self) -> Option<Lines> {
        let got = match self.other.mode { Mode::Original => return None, Mode::Translated => &self.other.translated, Mode::Romanized => &self.other.romanized };
        match got { Got::Ready(l) => Some(l.clone()), _ => None }
    }
    /// The sources that may be asked, in order, and what each said.
    pub fn sources(&self) -> Vec<(Source, Heard)> {
        self.sources.iter().map(|s| (*s, match self.heard.get(s) {
            _ if self.source.as_deref() == Some(s.label()) => Heard::Found,
            Some(true) => Heard::Found,
            Some(false) => Heard::NotFound,
            None if self.looking => Heard::Asking,
            None => Heard::NotAsked,
        })).collect()
    }
    pub fn current(&self) -> Option<Source> { self.source.as_deref().and_then(Source::named) }
}
/// The sources ticked in Settings, in the order set there.
/// Where words are looked for, in order.
pub fn chosen_sources() -> Vec<Source> {
    let names = |k: &str| cfg::text(k, "").split(',').filter_map(|n| Source::named(n.trim())).collect::<Vec<_>>();
    let order = Source::ordered(&names("lyrics_source_order"));
    if cfg::get("lyrics_sources").is_none() { return order }
    let (ticked, seen) = (names("lyrics_sources"), names("lyrics_sources_seen"));
    order.into_iter().filter(|s| ticked.contains(s) || !seen.contains(s)).collect()
}
fn shared(lines: &[Line]) -> Lines { Rc::new(lines.iter().cloned().map(Rc::new).collect()) }

impl State {
    /// Looks for the playing song's words when it, or how they are looked for, has changed.
    pub fn follow_words(&mut self) {
        let Some(song) = self.player.song() else {
            if !self.words.song.is_empty() { self.words = Words::default() }
            return;
        };
        let w = &mut self.words;
        if w.song != song.id {
            let pick = |r: Rows| { let r = rows(r); r.get(bcore::text::random() as usize % r.len().max(1)).copied().unwrap_or("") };
            *w = Words { song: song.id.clone(), loading: pick(s::LYRICS_LOADING_LINES), intro: pick(s::LYRICS_INTRO_LINES), looking: true, settings: u64::MAX, ..Words::default() };
            cfg::set(OFFSET, "0");
        }
        if w.settings != cfg::changes() { w.settings = cfg::changes(); w.sources = chosen_sources() }
        if w.length <= 0 {
            let told = song.ms() as i64;
            // What the page said is near enough, and spares a second search.
            if let Some(l) = self.player.known_length() { let l = (l * 1000.0) as i64; w.length = if (l - told).abs() < 1_500 { told } else { l } }
        }
        let length = if w.length > 0 { w.length } else { song.ms() as i64 };
        let on = cfg::SYNCED_LYRICS.on();
        let asked = hash((length, on, cfg::PRIORITIZE_SYLLABLES.on(), &w.sources.iter().map(|s| s.name()).collect::<Vec<_>>(), w.only.map(|s| s.name())));
        if w.asked == asked { return }
        w.asked = asked;
        (w.found, w.source, w.lines, w.synced, w.duet, w.other) = (None, None, Lines::default(), false, false, Other::default());
        w.looking = on;
        let sources = w.only.map_or_else(|| w.sources.clone(), |s| vec![s]);
        if sources.is_empty() { w.looking = false }
        if !w.looking || length <= 0 { return }
        let (id, tasks) = (song.id.clone(), self.tasks.clone());
        let want = Want {
            id: id.clone(), title: song.title.clone(), artist: song.artist.clone(), album: song.album.clone(), length, sources,
            words_first: cfg::PRIORITIZE_SYLLABLES.on(),
        };
        let heard = Arc::new(move |source: Source, had: bool| {
            let id = id.clone();
            tasks.send(move |st| if st.words.song == id { st.words.heard.insert(source, had); });
        });
        let id = song.id.clone();
        let file = song.local_path.clone().or(song.local_uri.clone()).filter(|_| w.only.is_none());
        let kept = move || {
            let file = file?;
            let path = file.strip_prefix("file://").map_or(file.clone(), bcore::text::decode);
            lyrics::from_file(&audio::tags::lyrics(path.as_ref())?)
        };
        self.tasks.run(move || kept().or_else(|| lyrics::look_up(&want, heard)), move |st, found| {
            let w = &mut st.words;
            if w.song != id || w.asked != asked { return }
            w.looking = false;
            let Some(f) = found else { return };
            w.source = Some(f.source.clone());
            w.synced = f.timed();
            w.duet = f.lines.iter().any(|l| l.side == Side::End);
            w.lines = shared(&f.lines);
            w.found = Some(f);
        });
    }
    pub fn choose_words(&mut self, from: Source) { self.words.only = Some(from) }
    /// Where the words are at, in ms.
    fn words_at(&mut self, ui: &mut Ui) -> i64 {
        let raw = (self.player.at() * 1000.0 - offset() as f64).max(0.0);
        let speed = if self.player.moving() { self.player.sound.speed() } else { 0.0 };
        self.words.clock.at(raw, speed, ui) as i64
    }
    fn seek_words(&mut self, at: i64) { self.seek((at + offset()).max(0) as f64 / 1000.0) }

    fn translate_words(&mut self, roman: bool) {
        let language = translation_language();
        let name = language_name(&language);
        let w = &mut self.words;
        if w.other.to != language { w.other = Other { to: language.clone(), turns: w.other.turns, ..Other::default() } }
        let o = &mut w.other;
        let (this, that, mode) = if roman { (&mut o.romanized, &mut o.translated, Mode::Romanized) } else { (&mut o.translated, &mut o.romanized, Mode::Translated) };
        let already = move || if roman { tr(s::LYRICS_ALREADY_ROMANIZED).to_string() } else { trf(s::LYRICS_ALREADY_IN_LANGUAGE, &[&name]) };
        match this {
            Got::Loading => return,
            Got::Already => return self.notify(already()),
            Got::Ready(_) => {
                o.mode = if o.mode == mode { Mode::Original } else { mode };
                o.turns += 1;
                return;
            }
            Got::Idle => {}
        }
        let Some(found) = w.found.clone().filter(|f| !f.lines.is_empty()) else { return };
        *this = Got::Loading;
        if matches!(that, Got::Loading) { *that = Got::Idle }
        o.job += 1;
        let (job, id, asked) = (o.job, w.song.clone(), w.asked);
        let song = id.clone();
        self.tasks.run(move || (if roman { lyrics::romanize } else { lyrics::translate })(&song, &found.lines, &language, &cfg::dir().join("cache")), move |st, got| {
            let w = &mut st.words;
            if w.song != id || w.asked != asked || w.other.job != job { return }
            let o = &mut w.other;
            let this = if roman { &mut o.romanized } else { &mut o.translated };
            match got {
                Translated::Lines(l) => { *this = Got::Ready(shared(&l)); o.mode = mode; o.turns += 1 }
                Translated::Already => { *this = Got::Already; st.notify(already()) }
                Translated::Failed => { *this = Got::Idle; st.notify(tr(if roman { s::LYRICS_ROMANIZATION_UNAVAILABLE } else { s::LYRICS_TRANSLATION_UNAVAILABLE })) }
            }
        });
    }
    fn words_status(&self) -> String {
        let w = &self.words;
        let o = &w.other;
        let name = || language_name(&translation_language());
        match (&o.translated, &o.romanized) {
            (Got::Loading, _) => trf(s::TRANSLATING_LYRICS_TO, &[&name()]),
            (_, Got::Loading) => tr(s::ROMANIZING_LYRICS).into(),
            _ if o.mode == Mode::Translated => trf(s::LYRICS_TRANSLATED_TO, &[&name()]),
            _ if o.mode == Mode::Romanized => tr(s::LYRICS_ROMANIZED).into(),
            (Got::Already, _) => trf(s::LYRICS_ALREADY_IN_LANGUAGE, &[&name()]),
            (_, Got::Already) => tr(s::LYRICS_ALREADY_ROMANIZED).into(),
            _ => match &w.source {
                Some(f) if Source::named(f).is_some() => trf(s::LYRICS_BY, &[f]),
                Some(_) => tr(s::LYRICS_SAVED_WITH_DOWNLOAD).into(),
                None if w.looking => w.loading.into(),
                None => tr(s::NO_LYRICS_FOUND).into(),
            },
        }
    }
}
pub fn offset() -> i64 { cfg::num(OFFSET, 0.0) as i64 }
/// The language chosen for translations, or the app's.
fn translation_language() -> String {
    let set = cfg::text("translation_language", "");
    if !set.trim().is_empty() { return set }
    let app = bcore::locale::tag();
    if app.starts_with("zh") { bcore::locale::wire(&app) } else { app }
}
/// What a language is called in the app's own.
const LANGUAGE_NAMES: &str = include_str!("../languages.tsv");
/// The column of a language's names that the app's own language reads.
fn names_at() -> usize { LANGUAGE_NAMES.lines().next().unwrap_or("").split('\t').position(|t| t == language()).unwrap_or(1) }
/// Every language words can be put into: its code, its name here, and its name in English.
pub fn languages() -> Vec<(&'static str, &'static str, &'static str)> {
    let at = names_at();
    LANGUAGE_NAMES.lines().skip(1).filter_map(|l| { let l: Vec<_> = l.split('\t').collect(); Some((*l.first()?, *l.get(at)?, *l.get(1)?)) }).collect()
}
/// All the places words are looked for, ticked or not, in the order they are asked.
pub fn source_order() -> Vec<Source> { Source::ordered(&cfg::text("lyrics_source_order", "").split(',').filter_map(|n| Source::named(n.trim())).collect::<Vec<_>>()) }
pub fn language_name(code: &str) -> String {
    let at = names_at();
    let code = match code { "he" => "iw", "yi" => "yi", "fil" => "tl", "jv" => "jw", "nb" => "no", c => c };
    LANGUAGE_NAMES.lines().skip(1).map(|l| l.split('\t')).find(|l| l.clone().next().is_some_and(|c| c.eq_ignore_ascii_case(code)))
        .and_then(|mut l| l.nth(at)).unwrap_or(code).to_string()
}

/// The song's time, eased over the small steps in which the engine corrects itself.
#[derive(Default)]
struct Clock { at: f64, frame: f64, going: bool }
impl Clock {
    fn at(&mut self, raw: f64, speed: f64, ui: &mut Ui) -> f64 {
        if self.frame == ui.now { return self.at }
        let dt = if self.frame > 0.0 { ui.now - self.frame } else { f64::MAX };
        self.frame = ui.now;
        let going = speed > 0.0;
        // After a rest, or a jump, it is simply where the song is.
        let next = self.at + dt.min(1.0) * 1000.0 * speed;
        let off = raw - next;
        if dt > 0.25 || off.abs() > 2_000.0 || ui.still {
            self.at = raw;
        } else {
            let slow = off.abs() < 80.0;
            let to = next + off * (1.0 - (-dt / if slow { 0.2 } else { 0.07 }).exp());
            self.at = if slow && going && self.going { to.max(self.at) } else { to };
            if off.abs() > 1.0 { ui.animate() }
        }
        self.going = going;
        self.at
    }
}

// ---- What the words need ----

fn is_rtl(text: &str) -> bool {
    let (mut right, mut left) = (0, 0);
    for c in text.chars() {
        match c as u32 {
            0xFB1D..=0xFB4F => return true,
            0x590..=0x8FF | 0xFB50..=0xFDFF | 0xFE70..=0xFEFF if c.is_alphabetic() => right += 1,
            _ if c.is_alphabetic() => left += 1,
            _ => {}
        }
    }
    right > left
}
fn is_arabic(text: &str) -> bool { text.chars().any(|c| matches!(c as u32, 0x600..=0x6FF | 0x750..=0x77F | 0x8A0..=0x8FF | 0xFB50..=0xFDFF | 0xFE70..=0xFEFF)) }
/// The style to set `text` in, and whether it stands on the right.
fn styled(base: TS, text: &str, end: bool, locked: bool) -> (TS, bool) {
    let rtl = is_rtl(text);
    let right = if locked { end } else { rtl };
    let base = if is_arabic(text) { TS { family: Family::Vazirmatn, weight: 400, ..base } } else { base };
    (base.rtl(rtl).align(if right == rtl { TA::Start } else { TA::End }), right)
}
fn glowing(ui: &Ui) -> bool { !ui.still && !cfg::REDUCE_BLUR.on() && cfg::LYRICS_BLUR.on() }

/// The lines being sung: the last to begin, and earlier ones that haven't ended.
fn active(lines: &[Rc<Line>], now: i64) -> Vec<usize> {
    let Some(last) = lines.iter().rposition(|l| l.at <= now) else { return vec![] };
    let mut out: Vec<usize> = (0..last).filter(|&i| { let l = &lines[i]; !l.is_gap() && (l.end_known() || l.behind.as_ref().is_some_and(|b| b.end_known())) && now < l.end() }).collect();
    out.push(last);
    out
}
/// How long before a line the panel sets off to it.
fn lead(lines: &[Rc<Line>], now: i64) -> i64 {
    let Some(i) = lines.iter().rposition(|l| l.at <= now) else { return 350 };
    lines.get(i + 1).map_or(350, |n| (n.at - lines[i].end()).clamp(350, 500))
}
/// Draws on while something moves, and otherwise wakes for what comes next.
fn wake(st: &State, ui: &mut Ui, lines: &[Rc<Line>], now: i64) {
    if !st.player.moving() { return }
    let mut next = i64::MAX;
    let mut soon = |t: i64| if t > now { next = next.min(t) };
    for (i, l) in lines.iter().enumerate() {
        soon(l.at);
        soon(l.end());
        if let Some(n) = lines.get(i + 1) { soon(n.at - (n.at - l.end()).clamp(350, 500)); soon(n.at) }
        let until = if l.is_gap() { lines.get(i + 1).map_or(l.at, |n| n.at) } else { l.moves_until() };
        if (l.is_gap() || l.by_word()) && l.moves_from() <= now && now <= until { return ui.animate() }
        if let Some(b) = &l.behind {
            soon(b.at - 250);
            soon(b.end());
            if b.by_word() && b.moves_from() <= now && now <= b.moves_until() { return ui.animate() }
        }
        if l.by_word() { soon(l.moves_from()) }
    }
    if next < i64::MAX { ui.at_time(ui.now + ((next - now) as f64 / 1000.0 / st.player.sound.speed().max(0.1)).max(0.0) + 0.001) }
}

// ---- The panel ----

pub fn lyrics_pane(st: &mut State, ui: &mut Ui, _song: &Song) {
    let has = !st.words.lines.is_empty();
    ui.col(m().fill(), Arr::Start, START, |ui| {
        if has {
            bleed(ui, m().weight(1.0).fill_w(), GUTTER, |ui| panel(st, ui, false));
        } else {
            let text = if st.words.missing() { tr(s::LYRICS_NOT_AVAILABLE) } else { st.words.loading };
            let style = ui.theme.t.title_medium.c(WHITE.a(0.6)).center();
            ui.stack(m().weight(1.0).fill_w(), Al::C, |ui| { ui.text(m(), text, style); });
        }
        ui.row(m().fill_w().pad4(0.0, 10.0, 0.0, 0.0), Arr::Start, MID, |ui| {
            ui.stack(m().h(34.0).min_w(76.0), Al::CL, |ui| if has {
                let o = &st.words.other;
                if disc(ui, &MD_LANGUAGE, &o.romanized, o.mode == Mode::Romanized, true) { st.translate_words(true) }
            });
            ui.stack(m().weight(1.0).pad2(12.0, 0.0), Al::C, |ui| {
                status(st, ui, m());
            });
            ui.stack(m().h(34.0).min_w(76.0), Al::CR, |ui| {
                let o = &st.words.other;
                if disc(ui, &MD_TRANSLATE, &o.translated, o.mode == Mode::Translated, has) { st.translate_words(false) }
            });
        });
    });
}
#[track_caller]
fn disc(ui: &mut Ui, icon: &'static Icon, got: &Got, showing: bool, on: bool) -> bool {
    let id = ui.id();
    let loading = matches!(got, Got::Loading);
    let active = showing || loading;
    let tint = if !on || matches!(got, Got::Already) { white(0.42) } else if active { WHITE.a(if chrome() { FULL } else { 1.0 }) } else { white(0.78) };
    let back = ui.anim_on(hash((id, "disc")), if active { 0.34 } else { 0.18 }, SPRING);
    let c = ui.click_on(id, on);
    ui.stack(additive(m().size(34.0).clip(CIRCLE)).bg(WHITE.a(back)).tap_plain(&c), Al::C, |ui| {
        if loading { spinner(ui, m().size(16.0), 1.7, tint) } else { ui.icon_sized(icon, 19.0, tint) }
    });
    c.clicked
}

/// The panel's last journey to another line, which the lines after it join one after another.
#[derive(Clone, Copy)]
struct Run { delta: f32, ms: f32, at: f64 }
struct Panel {
    of: (String, u64),
    list: Var<ListState>,
    placed: bool,
    /// The listener is looking around.
    browsing: bool,
    touched: f64,
    /// Since when the list has been still, and since when the line being sung has been in sight as well.
    still: [Option<f64>; 2],
    gone_to: Option<usize>,
    settle: bool,
    run: Run,
    sub: Option<Lines>,
    open: Anim,
    turns: u32,
    sparks: Anim,
}
impl Panel {
    fn new(of: (String, u64), sub: Option<Lines>, turns: u32, list: Var<ListState>) -> Panel {
        let touched = list.with(|l| l.touched);
        Panel {
            of, list, placed: false, browsing: false, touched, still: [None; 2], gone_to: None, settle: false, run: Run { delta: 0.0, ms: SETTLE, at: 0.0 },
            open: Anim::new(if sub.is_some() { 1.0 } else { 0.0 }), sub, turns, sparks: Anim::new(1.0),
        }
    }
    /// What stands under the lines: the old goes away before the new comes.
    fn reveal(&mut self, ui: &mut Ui, want: &Option<Lines>, turns: u32) -> f32 {
        let same = match (&self.sub, want) { (Some(a), Some(b)) => Rc::ptr_eq(a, b), (None, None) => true, _ => false };
        if ui.still {
            self.sub = want.clone();
            self.open.snap(if want.is_some() { 1.0 } else { 0.0 });
        } else if !same {
            if self.sub.is_some() && self.open.target != 0.0 { self.open.to(0.0, tween_with(260.0, FAST_OUT_SLOW_IN), ui.now) }
            if self.sub.is_none() || ui.run(&mut self.open) <= 0.0 && !self.open.running {
                self.sub = want.clone();
                if want.is_some() { self.open.to(1.0, tween_with(460.0, EASE), ui.now) }
            }
        } else if want.is_some() && self.open.target == 0.0 {
            self.open.to(1.0, tween_with(460.0, EASE), ui.now);
        }
        if self.turns != turns {
            self.turns = turns;
            if !ui.still { self.sparks.snap(0.0); self.sparks.to(1.0, Spec::Tween(540.0, 0.0, Ease::Linear), ui.now) }
        }
        ui.run(&mut self.open)
    }
    /// Whether the listener still looks around.
    fn look(&mut self, ui: &mut Ui, focus: Option<usize>, playing: bool) {
        let (touched, moving, seen) = self.list.with(|l| (l.touched, l.moving(), focus.is_some_and(|f| l.shown.iter().any(|s| s.0 == f))));
        if touched != self.touched { (self.touched, self.browsing, self.still) = (touched, true, [None; 2]) }
        if !self.browsing || !playing { self.still = [None; 2]; return }
        let now = ui.now;
        for (since, on, wait) in [(0, !moving, 5.0), (1, !moving && seen, 0.6)] {
            if !on { self.still[since] = None; continue }
            let until = *self.still[since].get_or_insert(now) + wait;
            if now >= until { self.browsing = false } else { ui.at_time(until) }
        }
    }
    /// Goes to the line being sung.
    fn follow(&mut self, ui: &mut Ui, focus: Option<usize>, span: f32, tall: bool) {
        let Some(focus) = focus.filter(|_| !self.browsing) else { self.gone_to = None; return };
        let now = ui.now;
        let mut l = self.list.0.borrow_mut();
        let seen = l.shown.iter().find(|s| s.0 == focus).copied();
        let half = |s: (usize, f32, f32)| if tall { 0.0 } else { s.2 / 2.0 };
        let place = if tall { ui.px(40.0 - ROOM) } else { l.view / 2.0 };
        if !self.placed {
            l.jump(focus, seen.map_or(0.0, half));
            self.placed = seen.is_some();
            self.gone_to = Some(focus);
            if !self.placed { ui.animate() }
        } else if self.gone_to != Some(focus) {
            self.gone_to = Some(focus);
            self.settle = seen.is_none();
            match seen {
                Some(s) => {
                    self.run = Run { delta: s.1 + half(s) - place, ms: span, at: now };
                    l.go(focus, half(s), tween_with(span, EASE), now);
                }
                None => l.go(focus, 0.0, SPRING, now),
            }
        } else if self.settle && !l.moving() {
            self.settle = false;
            if let Some(s) = seen { l.go(focus, half(s), tween_with(SETTLE, EASE), now) }
        }
    }
}

/// The words below the tall player's heading, with what turns them into others while `controls` are shown.
pub fn tall_pane(st: &mut State, ui: &mut Ui, controls: bool) {
    let has = !st.words.lines.is_empty();
    let c = ui.click();
    ui.stack(m().fill().tap_plain(&c), Al::TL, |ui| {
        if has {
            bleed(ui, m().fill(), GUTTER, |ui| panel(st, ui, true));
        } else if st.words.missing() {
            let style = ui.theme.t.title_medium.c(WHITE.a(0.6)).center();
            ui.stack(m().fill(), Al::C, |ui| { ui.text(m(), tr(s::NO_LYRICS_FOR_TRACK), style); });
        } else { skeleton(ui) }
        let a = ui.anim(if controls { 1.0 } else { 0.0 }, tween(if controls { 220.0 } else { 160.0 }));
        if a <= 0.01 { return }
        ui.stack(m().at(Al::BL).alpha(a), Al::TL, |ui| if has {
            let o = &st.words.other;
            if disc(ui, &MD_LANGUAGE, &o.romanized, o.mode == Mode::Romanized, controls) { st.translate_words(true) }
        });
        ui.stack(m().at(Al::BR).alpha(a), Al::TL, |ui| {
            let o = &st.words.other;
            if disc(ui, &MD_TRANSLATE, &o.translated, o.mode == Mode::Translated, has && controls) { st.translate_words(false) }
        });
    });
    if c.clicked && ui.rect(c.id).is_some_and(|b| c.at.1 > (b.1 + b.3) / 2.0) { st.full.tall.show_words() }
}
/// Bars where lines will be.
fn skeleton(ui: &mut Ui) {
    const BLOCKS: [&[f32]; 5] = [&[0.97, 0.54], &[0.92, 0.99, 0.41], &[0.68], &[0.95, 0.73], &[0.89, 0.96, 0.37]];
    let sweep = ui.looped(1400.0, 60.0);
    let id = ui.id();
    let full = ui.rect(id).map_or(ui.w, |b| b.w());
    ui.col(m().fill_w().place(id).pad4(0.0, 40.0, 0.0, 0.0), Arr::Gap(35.0), START, |ui| for rows in BLOCKS {
        ui.col(m().fill_w(), Arr::Gap(15.0), START, |ui| for part in rows {
            ui.space(m().fill_wf(*part).h(26.0).clip(r(4.0)).draw(move |d| {
                let band = full * 0.45;
                let from = -band + sweep * (full + band * 2.0);
                let mut p = fill(WHITE);
                p.set_shader(gradient(Way::Linear((from, 0.0).into(), (from + band, 0.0).into()), &[(0.0, WHITE.a(0.10)), (0.5, WHITE.a(0.26)), (1.0, WHITE.a(0.10))]));
                d.c.draw_rect(d.rect(), &p);
            }));
        });
    });
}
/// Where the words come from, or what is being done to them.
pub fn status(st: &mut State, ui: &mut Ui, mods: M) {
    let c = ui.click();
    let style = ui.theme.t.title_medium.c(white(0.55)).underline().one();
    ui.text(additive(mods.tap_plain(&c)), st.words_status(), style);
    if c.clicked { st.full.drawer = Some(crate::drawer::Drawer::new(crate::drawer::What::Sources(None))) }
}

/// `tall`: the line being sung stands at the top.
fn panel(st: &mut State, ui: &mut Ui, tall: bool) {
    let now = st.words_at(ui);
    let (lines, synced) = (st.words.lines.clone(), st.words.synced);
    let of = (st.words.song.clone(), st.words.asked);
    let (sub, turns) = (st.words.sub(), st.words.other.turns);
    let held = { let of = of.clone(); let sub = sub.clone(); ui.remember(move || Panel::new(of, sub, turns, Var::default())) };
    if held.with(|p| p.of != of) { held.set(Panel::new(of, sub.clone(), turns, Var::default())) }
    let rows = if synced { active(&lines, now) } else { vec![] };
    let scroll = rows.first().copied();
    let span = lead(&lines, now);
    let focus = if synced { active(&lines, now + span).first().copied().or(scroll) } else { None };
    let (list, view, page) = held.with(|p| {
        let open = p.reveal(ui, &sub, turns);
        let sparks = ui.run(&mut p.sparks);
        p.look(ui, focus, st.player.moving());
        p.follow(ui, focus, span as f32, tall);
        let view = p.list.with(|l| l.view);
        let page = Page {
            now, synced, tall, duet: st.words.duet, scroll, focus, browsing: p.browsing, glowing: glowing(ui), run: p.run, open,
            blur: !cfg::REDUCE_BLUR.on() && cfg::LYRICS_BLUR.on(), sparks: (sparks < 1.0).then_some(sparks),
        };
        // Lines that hold back while the rest has gone ahead are still on their way.
        if ui.now < p.run.at + (p.run.ms * 1.18) as f64 / 1000.0 { ui.animate() }
        (p.list.clone(), if view > 0.0 { view } else { ui.h * 0.6 }, page)
    });
    if synced { wake(st, ui, &lines, now) }
    let sub = held.with(|p| p.sub.clone());
    let mut to = None;
    let pad = view / ui.dp;
    let fades = m().fill().draw_with(|d, content| fade_list(d, content, 28.0 * d.dp, 28.0 * d.dp));
    ui.list(fades, &list, col().side(GUTTER - ROOM).pad(if synced && !tall { pad * 0.5 } else { 40.0 - ROOM }, pad * 0.8), |ui, l| {
        l.items(ui, lines.len(), |i| i, |ui, i| {
            let under = sub.as_ref().and_then(|s| s.get(i));
            if row(ui, &lines, i, under, rows.contains(&i), &page) { to = Some(lines[i].at) }
        });
    });
    if tall { st.scrolled(ui, list.with(|l| l.travel)) }
    if let Some(at) = to { st.seek_words(at) }
}
/// What every line of the panel goes by.
struct Page {
    now: i64, synced: bool, tall: bool, duet: bool, scroll: Option<usize>, focus: Option<usize>, browsing: bool, glowing: bool, blur: bool, run: Run, open: f32, sparks: Option<f32>,
}
/// One line; true when it is clicked.
fn row(ui: &mut Ui, lines: &Lines, i: usize, under: Option<&Rc<Line>>, active: bool, p: &Page) -> bool {
    let line = &lines[i];
    if !p.synced && lyrics::is_section(&line.text) {
        let style = TS { size: 11.5, weight: 700, ls: 1.3, ..ui.theme.t.label_medium }.c(WHITE.a(0.9));
        let text = line.text.trim_start_matches('[').trim_end_matches(']').trim().to_uppercase();
        ui.col(m().fill_w().pad4(ROOM, if i == 0 { 6.0 } else { 24.0 }, ROOM, 8.0), Arr::Start, START, |ui| {
            ui.stack(m().clip(r(6.0)).bg(WHITE.a(0.14)).pad2(11.0, 4.0), Al::TL, |ui| { ui.text(m(), text, style); });
        });
        return false;
    }
    if !p.synced && line.is_gap() { ui.gap_h(14.0); return false }
    const ALPHA: [f32; 6] = [1.0, 0.8, 0.7, 0.58, 0.46, 0.46];
    const TALL: [f32; 6] = [1.0, 0.74, 0.6, 0.48, 0.4, 0.34];
    const BLUR: [f32; 5] = [0.0, 1.0, 1.0, 1.7, 2.4];
    let step = p.scroll.map_or(0, |s| s.abs_diff(i).min(5));
    let calm = tween_with(SETTLE, EASE);
    let blur = ui.anim(if !p.synced || !p.blur || p.browsing || active { 0.0 } else { BLUR[step.min(4)] }, calm);
    let alpha = ui.anim(if !p.synced { 0.95 } else if active { 1.0 } else if p.browsing { 0.8 } else if p.tall { TALL[step] } else { ALPHA[step] }, calm);
    if line.is_gap() { return gap(ui, lines, i, active, p, blur, alpha) }

    let end = p.duet && line.side == Side::End;
    let t = ui.theme.t;
    let style = if p.synced { t.headline_large.sz(34.0).lh(41.0).w(800) } else { t.headline_medium.sz(30.0).lh(38.0).w(800) };
    let sung = p.scroll.is_some_and(|s| i < s);
    let c = ui.click_if(p.synced);
    let scale = ui.anim(if c.pressed { 0.96 } else if active { 1.0 } else { 0.98 }, tween_with(if c.pressed { 120.0 } else { SETTLE }, EASE));
    let glow = ui.anim(if active && p.glowing { GLOW_ALPHA } else { 0.0 }, tween(420.0));
    let behind = p.focus.map_or(0, |f| if p.run.delta >= 0.0 { i as i64 - f as i64 } else { f as i64 - i as i64 }).clamp(0, 3) as f32;
    let mut held_back = 0.0;
    if behind > 0.0 && p.run.at > 0.0 {
        let gone = (ui.now - p.run.at) as f32 * 1000.0;
        let at = |t: f32| EASE.at((t / p.run.ms).clamp(0.0, 1.0));
        held_back = p.run.delta * (at(gone) - at(gone - behind * 0.06 * p.run.ms));
    }
    let lane = if p.duet { 44.0 } else { 0.0 };
    let lit = Lit { p, active, sung, end };
    // These move as the brightness of every voice in it does.
    let (begun, done) = (ui.anim(if active { 1.0 } else { 0.0 }, SPRING), ui.anim(if sung { 1.0 } else { 0.0 }, SPRING));
    let due = line.behind.as_ref().is_some_and(|b| if !p.synced { true } else if b.by_word() { p.now >= b.at - 250 && p.now < b.end() } else { active || p.focus == Some(i) });
    let wait = if p.focus.is_some_and(|f| i < f) { p.run.ms } else { 0.0 };
    let open = ui.anim(if due { 1.0 } else { 0.0 }, if due { tween_with(400.0, EASE) } else { Spec::Tween(450.0, wait, FAST_OUT_SLOW_IN) });
    // Everything that can be seen in the line, unless it is moving.
    let voices = [Some(line), under].into_iter().flatten().flat_map(|l| [Some(&**l), l.behind.as_deref()]).flatten();
    let moves = p.sparks.is_some() || voices.clone().any(|l| l.by_word() && l.moves_from() <= p.now && p.now <= l.moves_until());
    let past = voices.fold(0, |n, l| n * 2 + (p.now > l.moves_until()) as u32);
    let keep = if moves { 0 } else { hash((Rc::as_ptr(line) as usize, under.map(|u| Rc::as_ptr(u) as usize), past, [begun, done, open, glow, p.open].map(f32::to_bits))) };
    let layer = Layer { alpha, sx: scale, sy: scale, ty: held_back, origin: (if end { 1.0 } else { 0.0 }, 0.5), blur, keep, words: true, ..Layer::default() };
    let mods = m().fill_w().pad4(if end { lane } else { 0.0 }, 0.0, if end { 0.0 } else { lane }, 0.0).layer(layer).clip(r(10.0)).when(p.synced, |m| m.tap(&c));
    ui.col(mods, Arr::Start, START, |ui| {
        lit.voice(ui, m().fill_w(), line, style, p.duet, ROOM, glow, true, None);
        let small = style.w(700);
        let sparks = p.sparks.filter(|_| if p.synced { p.focus.is_some_and(|f| f.abs_diff(i) <= 1) } else { i < 4 });
        if let Some(u) = under.filter(|u| differs(&u.text, &line.text)) {
            lit.voice(ui, below(p.open, 0.85), u, small.sz(20.0).lh(25.0), true, 0.0, 0.0, false, sparks);
        }
        let Some(b) = &line.behind else { return };
        if open <= 0.0 { return }
        let grow = 0.94 + 0.06 * open;
        let layer = Layer { alpha: (open * 1.6).min(1.0), sx: grow, sy: grow, ty: ui.px(6.0) * (1.0 - open), origin: (if end { 1.0 } else { 0.0 }, 0.0), words: true, ..Layer::default() };
        ui.col(m().fill_w().part(1.0, open, Al::TL).layer(layer), Arr::Start, START, |ui| {
            let foot = m().fill_w().pad4(ROOM, 0.0, ROOM, ROOM);
            let bare = ui.remember_for(&b.text, || Rc::new(bare(b))).get();
            lit.voice(ui, foot.alpha(0.72), &bare, style.sz(23.0).lh(29.0), p.duet, 0.0, 0.0, false, None);
            if let Some(u) = under.and_then(|u| u.behind.as_ref()).filter(|u| differs(&u.text, &b.text)) {
                let u = ui.remember_for(&u.text, || Rc::new(self::bare(u))).get();
                lit.voice(ui, below(p.open, 0.72 * 0.85), &u, small.sz(16.0).lh(21.0), p.duet, 0.0, 0.0, false, None);
            }
        });
    });
    c.clicked
}
/// Slides out from under what is above it.
fn below(open: f32, alpha: f32) -> M {
    m().fill_w().part(1.0, open, Al::TL).add(Mod::Slide((0.0, 0.0), (0.0, -(1.0 - open) * 0.6))).alpha(open * open)
        .pad4(ROOM, 0.0, ROOM, ROOM).offset(0.0, -6.0).alpha(alpha)
}
fn differs(a: &str, b: &str) -> bool { a.trim().to_lowercase() != b.trim().to_lowercase() }
/// Backing vocals without the brackets they are written in.
fn bare(l: &Line) -> Line {
    let mut out = l.clone();
    out.text = l.text.replace(['(', ')'], "").trim().into();
    out.words = l.words.iter().filter_map(|w| w.without(|c| c == '(' || c == ')')).collect();
    out
}
struct Lit<'a> { p: &'a Page, active: bool, sung: bool, end: bool }
impl Lit<'_> {
    fn on(&self, line: &Line) -> bool { self.sung || !line.by_word() && (!self.p.synced || self.active) }
    #[allow(clippy::too_many_arguments)]
    #[track_caller]
    fn voice(&self, ui: &mut Ui, mods: M, line: &Rc<Line>, style: TS, locked: bool, room: f32, glow: f32, rise: bool, sparks: Option<f32>) {
        let lit = ui.anim(if self.on(line) { 1.0 } else { UNSUNG }, SPRING);
        let (style, right) = styled(style, &line.text, self.end, locked);
        voice(ui, mods, line, Voice { style, now: self.p.now, lit, look: Look { dim: lit, glow, feather: self.active, rise }, room, right, sparks });
    }
}
/// Three dots that fill while nobody sings.
fn gap(ui: &mut Ui, lines: &Lines, i: usize, active: bool, p: &Page, blur: f32, alpha: f32) -> bool {
    let from = lines[i].at;
    let until = lines.get(i + 1).map_or(lines[i].end(), |l| l.at);
    let swell = ui.anim(if active { 1.0 } else { 0.0 }, tween_with(if active { 400.0 } else { 350.0 }, EASE));
    let c = ui.click();
    if swell <= 0.0 { ui.gap_h(0.0); return false }
    let through = ((p.now - from) as f32 / (until - from).max(1) as f32).clamp(0.0, 1.0);
    let grow = 0.76 + 0.24 * swell;
    ui.stack(m().h(56.0 * swell).clip_box(), Al::CL, |ui| {
        let layer = Layer { alpha: alpha * swell, sx: grow, sy: grow, origin: (0.0, 0.5), ..Layer::default() };
        let keep = if active { 0 } else { hash((i, swell.to_bits(), alpha.to_bits(), through >= 1.0)) };
        let mods = m().layer(Layer { blur, keep, ..Layer::default() }).clip(r(10.0)).tap(&c).pad(ROOM).size2(49.0, 13.0).layer(layer);
        ui.space(mods.draw(move |d| for k in 0..3 {
            let lit = (through * 3.0 - k as f32).clamp(0.0, 1.0);
            d.circle((6.5 + k as f32 * 18.0) * d.dp, d.h / 2.0, 6.5 * d.dp, WHITE.a(0.25 + 0.75 * lit));
        }));
    });
    c.clicked
}

// ---- The line above the slider ----

/// The line being sung, above the slider.
pub fn strip(st: &mut State, ui: &mut Ui, _song: &Song) {
    let now = st.words_at(ui);
    let lines = st.words.lines.clone();
    let title = ui.theme.t.title_medium;
    let place = m().fill_w().offset(0.0, 6.0);
    if lines.is_empty() {
        let mut seen = 0.55;
        let mut text = st.words.loading;
        if st.words.missing() {
            text = tr(s::LYRICS_NOT_AVAILABLE);
            // Said for a while, then gone.
            let (begun, id) = (ui.now, hash((&st.words.song, "gone")));
            let since = ui.remember_on(id, || begun).get();
            ui.at_time(since + 5.0);
            seen = ui.anim_on(hash((id, 1)), if ui.now < since + 5.0 { 0.55 } else { 0.0 }, tween(900.0));
        }
        ui.stack(place, Al::CL, |ui| { ui.text(m().fill_w().pad2(0.0, 4.0), text, title.c(WHITE.a(seen)).one()); });
        return;
    }
    let c = ui.click();
    let style = TS { centred: true, ..title.lh(20.0) };
    let chevron = |ui: &mut Ui, flip: bool| ui.icon(m().size(14.0).layer(Layer { sx: if flip { -1.0 } else { 1.0 }, ..Layer::default() }), &BC_CHEVRON_RIGHT, WHITE.a(0.5));
    if !st.words.synced {
        ui.stack(place, Al::CL, |ui| {
            ui.row(m().clip(r(8.0)).tap(&c).pad2(0.0, 4.0), Arr::Start, MID, |ui| {
                ui.icon_sized(&BC_INSTRUMENTAL, 16.0, WHITE);
                ui.gap_w(6.0);
                ui.text(m().weight_loose(1.0), tr(s::OPEN_LYRICS), style.one());
                ui.gap_w(6.0);
                chevron(ui, false);
            });
        });
        if c.clicked { st.set_pane(crate::now::Pane::Lyrics) }
        return;
    }
    let index = lines.iter().rposition(|l| l.at <= now);
    let current = index.map(|i| &lines[i]).filter(|l| !l.is_gap());
    let first = lines.iter().position(|l| !l.is_gap());
    let intro = current.is_none() && first.is_some_and(|f| index.is_none_or(|i| i < f));
    let text = match current { Some(l) => l.text.clone(), None if intro => st.words.intro.into(), None => tr(s::INSTRUMENTAL).into() };
    let rtl = is_rtl(&text);
    let glow = if glowing(ui) { GLOW_ALPHA } else { 0.0 };
    let long = (st.player.length() * 1000.0) as i64;
    wake(st, ui, &lines, now);
    let (still, lines, playing) = (ui.still, lines.clone(), st.player.moving());
    let middle = |ui: &mut Ui| {
        let natural = ui.measure_text(&text, styled(style, &text, false, false).0.no_wrap(), INF).w;
        let wide = ui.anim(natural, if still { Spec::Snap } else { tween_with(340.0, FAST_OUT_SLOW_IN) });
        let measure: Measure = Rc::new(move |ui, kids, con| {
            let mut h = 0f32;
            for &k in kids { h = h.max(ui.measure(k, Con::max(con.maxw, con.maxh)).1) }
            (wide.min(con.maxw), h)
        });
        ui.custom(m().weight_loose(1.0), measure, |ui| {
            let slide = tween_with(340.0, FAST_OUT_SLOW_IN);
            ui.swap((index, text.clone()), m(), Al::TL, |_, _| {
                if still { return (Tr::default(), Tr::default()) }
                (Tr::default().and_slide(0.0, 0.35, slide), Tr::fade(slide).and_slide(0.0, -0.35, slide))
            }, |ui, (i, text)| {
                let line = i.and_then(|i| lines.get(i)).filter(|l| !l.is_gap()).cloned();
                let next = lines.get(i.map_or(0, |i| i + 1)).map(|l| l.at);
                strip_line(ui, line, text, style, Told { now, next, long, glow, current: *i == index, playing });
            });
        });
    };
    ui.stack(place, if rtl { Al::CR } else { Al::CL }, |ui| {
        ui.row(m().when(glow <= 0.01, |m| m.clip(r(8.0))).tap(&c).pad2(0.0, 4.0), Arr::Start, MID, |ui| {
            let note = current.is_none();
            if rtl {
                chevron(ui, true);
                ui.gap_w(6.0);
                middle(ui);
                if note { ui.gap_w(6.0); ui.icon_sized(&BC_INSTRUMENTAL, 16.0, WHITE) }
            } else {
                if note { ui.icon_sized(&BC_INSTRUMENTAL, 16.0, WHITE); ui.gap_w(6.0) }
                middle(ui);
                ui.gap_w(6.0);
                chevron(ui, false);
            }
        });
    });
    if c.clicked { st.set_pane(crate::now::Pane::Lyrics) }
}
struct Told { now: i64, next: Option<i64>, long: i64, glow: f32, current: bool, playing: bool }
/// One line of the strip. One too long for it passes by while it is sung, and each fades as it ends.
fn strip_line(ui: &mut Ui, line: Option<Rc<Line>>, text: &str, style: TS, t: Told) {
    let (style, _) = styled(style, text, false, false);
    let rtl = style.rtl == Some(true);
    let held: swept::Held = ui.remember(|| Rc::new(RefCell::new(None))).get();
    let over = ui.remember(|| Rc::new(Cell::new(false))).get();
    let (h, words, o) = (held.clone(), text.to_string(), over.clone());
    let measure: Measure = Rc::new(move |ui, _, con| {
        let s = swept::shape(ui, &h, &words, style.no_wrap(), INF);
        o.set(s.laid.w > con.maxw + 0.5);
        (s.laid.w.min(con.maxw), s.laid.h)
    });
    let Some(line) = line else {
        ui.custom(m().draw(move |d| if let Some(s) = held.borrow().as_ref() {
            d.c.save();
            d.c.clip_rect(d.rect().with_outset((0.0, 10.0 * d.dp)), None, true);
            s.laid.draw_with(d.c, 0.0, 0.0, &fill(WHITE.a(0.5)));
            d.c.restore();
        }), measure, |_| {});
        return;
    };
    let shown_until = t.next.unwrap_or(if t.long > line.at { t.long } else { line.at + 4_000 });
    let fade = ((shown_until - line.at) as f32 * 0.28).clamp(160.0, 700.0);
    let alpha = 0.78 * ((shown_until - t.now) as f32 / fade).clamp(0.0, 1.0);
    let sung_until = line.words.last().map(|w| w.end).filter(|e| *e > line.at).map_or(shown_until, |e| e.min(shown_until));
    let part = ((t.now - line.at) as f32 / (sung_until - line.at).max(1) as f32 - 0.12) / 0.70;
    let part = part.clamp(0.0, 1.0);
    let amount = part * part * (3.0 - 2.0 * part);
    if t.current && t.playing {
        if (shown_until - t.now) as f32 <= fade || over.get() { ui.animate() } else { ui.at_time(ui.now + ((shown_until - t.now) as f64 - fade as f64).max(0.0) / 1000.0) }
    }
    ui.custom(m().draw(move |d| {
        let Some(s) = held.borrow().clone() else { return };
        let range = s.laid.w - d.w;
        let scrolls = range > 0.5;
        let room = 10.0 * d.dp;
        let bounds = Rect::new(if scrolls { 0.0 } else { -room }, -room, if scrolls { d.w } else { d.w + room }, d.h + room);
        let layered = scrolls || line.by_word();
        d.c.save();
        if layered {
            if scrolls { d.c.clip_rect(bounds, None, true); }
            let mut p = Paint::default();
            p.set_alpha_f(alpha);
            d.c.save_layer(&SaveLayerRec::default().bounds(&bounds).paint(&p));
        }
        let gone = range * amount;
        d.c.save();
        if scrolls { d.c.translate((if rtl { gone - range } else { -gone }, 0.0)); }
        if line.by_word() {
            swept::paint(d, &s, &line, t.now, Look { dim: 0.55, glow: if t.current { t.glow } else { 0.0 }, feather: t.current, rise: false });
        } else {
            s.laid.draw_with(d.c, 0.0, 0.0, &fill(WHITE.a(if layered { 1.0 } else { alpha })));
        }
        d.c.restore();
        if scrolls {
            let wide = (22.0 * d.dp).min(d.w / 3.0);
            let (start, end) = ((gone / wide).clamp(0.0, 1.0), ((range - gone) / wide).clamp(0.0, 1.0));
            let (left, right) = if rtl { (end, start) } else { (start, end) };
            let edge = wide / d.w;
            let mut p = fill(WHITE);
            p.set_shader(gradient(Way::Linear((0.0, 0.0).into(), (d.w, 0.0).into()), &[(0.0, WHITE.a(1.0 - left)), (edge, WHITE), (1.0 - edge, WHITE), (1.0, WHITE.a(1.0 - right))]));
            p.set_blend_mode(BlendMode::DstIn);
            d.c.draw_rect(bounds, &p);
        }
        if layered { d.c.restore(); }
        d.c.restore();
    }), measure, |_| {});
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn finds_the_lines_being_sung() {
        let mut a = Line::new(1_000, "first");
        a.sung_until = Some(5_000);
        let all: Vec<Rc<Line>> = vec![a, Line::new(3_000, "second"), Line::new(9_000, "third")].into_iter().map(Rc::new).collect();
        assert!(active(&all, 500).is_empty());
        assert_eq!(active(&all, 3_500), [0, 1]);
        assert_eq!(active(&all, 5_000), [1]);
        assert_eq!(active(&all, 9_100), [2]);
        assert_eq!(lead(&all, 6_000), 500);
    }
    #[test]
    fn languages_have_names() {
        assert_eq!(language_name("es"), "Spanish");
        assert_eq!(language_name("zh-TW"), "Chinese (Traditional)");
        assert_eq!(language_name("he"), "Hebrew");
    }
    #[test]
    fn sides_of_scripts() {
        assert!(is_rtl("سلام دنیا") && !is_rtl("hello سلام there"));
    }
}
