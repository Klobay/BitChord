//! Settings: the pages, what each row does, and the equaliser.
use crate::asks::Ask;
use crate::bars::Slid;
use crate::cfg::{self, Flag};
use crate::icons::*;
use crate::parts::*;
use crate::state::*;
use crate::strings::*;
use audio::dsp::{BANDS_HZ, RANGE_DB, TONE_STEPS};
use bcore::lyrics::Source;
use kit::*;
use std::rc::Rc;

pub const GROUP: Shape = r(14.0);
pub const INSET: f32 = 16.0;
pub const ICON: f32 = 22.0;
pub const GAP: f32 = 14.0;
pub const TEXT_AT: f32 = INSET + ICON + GAP;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Section { Downloads, Playback, Content, Look, Local, Storage, Data, Other, Language }
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Pick { Quality, DownloadQuality, Automix, Font, Language }
/// One page of Settings.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Set { Main, Section(Section), Pick(Pick), Equalizer, Presets, Accounts, Discord, Together, Sources, Connect }

const SECTIONS: [(Section, Str, &Icon); 9] = [
    (Section::Downloads, s::DOWNLOADS, &SF_DOWNLOAD), (Section::Playback, s::PLAYBACK, &SF_PLAY_CIRCLE), (Section::Content, s::CONTENT_PREFERENCES, &SF_VIDEO),
    (Section::Look, s::APPEARANCE, &SF_APPEARANCE), (Section::Local, s::LOCAL_MUSIC, &SF_LIBRARY_MUSIC), (Section::Storage, s::STORAGE, &SF_STORAGE),
    (Section::Data, s::YOUR_DATA, &SF_YOUR_DATA), (Section::Other, s::MISCELLANEOUS, &SF_MISCELLANEOUS), (Section::Language, s::LANGUAGE, &SF_LANGUAGE),
];
impl Section { fn title(self) -> Str { SECTIONS.iter().find(|x| x.0 == self).unwrap().1 } }
impl Pick {
    fn title(self) -> Str {
        match self { Pick::Quality => s::AUDIO_QUALITY, Pick::DownloadQuality => s::DOWNLOAD_QUALITY, Pick::Automix => s::AUTOMIX_PERFORMANCE, Pick::Font => s::FONT, Pick::Language => s::APP_LANGUAGE }
    }
}
/// A thing to choose from: what it is kept as, its name, and more about it.
struct Way { kept: &'static str, name: Str, about: Option<(&'static str, &'static str)> }
const fn way(kept: &'static str, name: Str) -> Way { Way { kept, name, about: None } }
const QUALITIES: [Way; 4] = [
    Way { kept: "LOW", name: s::LOW, about: Some(("~64 kbps · smallest download", "29 MB/hr")) },
    Way { kept: "MEDIUM", name: s::MEDIUM, about: Some(("Best available · ~171 kbps Opus", "77 MB/hr")) },
    Way { kept: "HIGH", name: s::HIGH, about: Some(("JioSaavn up to 320kbps, YouTube fallback", "144 MB/hr")) },
    Way { kept: "LOSSLESS", name: s::LOSSLESS, about: Some(("Your addons + JioSaavn, bit-exact where available", "300+ MB/hr")) },
];
const DOWNLOAD_QUALITIES: [Way; 3] = [
    Way { kept: "STANDARD", name: s::STANDARD, about: Some(("~128 kbps Opus · fits more on the device", "~4 MB")) },
    Way { kept: "HIGH", name: s::HIGH, about: Some(("Best audio on offer; source quality first", "~8 MB")) },
    Way { kept: "LOSSLESS", name: s::LOSSLESS, about: Some(("Bit-exact if a source has it, best Opus if not", "~35 MB")) },
];
const AUTOMIX: [(Way, Str); 3] = [
    (way("EFFICIENT", s::AUTOMIX_MODE_EFFICIENT), s::AUTOMIX_MODE_EFFICIENT_SUBTITLE), (way("BALANCED", s::AUTOMIX_MODE_BALANCED), s::AUTOMIX_MODE_BALANCED_SUBTITLE),
    (way("PERFORMANCE", s::AUTOMIX_MODE_PERFORMANCE), s::AUTOMIX_MODE_PERFORMANCE_SUBTITLE),
];
const FONTS: [(Way, Str); 2] = [(way("DEFAULT", s::FONT_DEFAULT), s::FONT_DEFAULT_SUBTITLE), (way("LEGACY", s::FONT_LEGACY), s::FONT_LEGACY_SUBTITLE)];
const THEMES: [Way; 3] = [way("SYSTEM", s::SYSTEM), way("LIGHT", s::LIGHT), way("DARK", s::DARK)];
const PLAYERS: [(Way, Str); 3] = [
    (way("DEFAULT", s::PLAYER_THEME_DEFAULT), s::PLAYER_THEME_DEFAULT_SUBTITLE), (way("LEGACY", s::PLAYER_THEME_LEGACY), s::PLAYER_THEME_LEGACY_SUBTITLE),
    (way("SIMPLE", s::PLAYER_THEME_SIMPLE), s::PLAYER_THEME_SIMPLE_SUBTITLE),
];
/// Which of the ways is chosen.
fn now<'a>(key: &str, usual: usize, all: impl ExactSizeIterator<Item = &'a Way>) -> usize {
    let v = cfg::get(key);
    all.into_iter().position(|w| v.as_deref() == Some(w.kept)).unwrap_or(usual)
}

// ---- Rows, and the groups they stand in ----

pub type Act = Box<dyn FnOnce(&mut State, &mut Ui)>;
pub enum End { None, Go(String), Switch(bool) }
pub enum Below {
    None,
    Segments { names: Vec<&'static str>, on: usize, left: f32, pick: fn(usize) },
    Slider { value: String, at: f32, from: f32, to: f32, steps: u32, set: fn(f32) },
}
/// What stands in a group, when it is not a row like the others.
#[derive(Clone, Copy, PartialEq)]
pub enum Shaped { Plain, Danger, Card }
pub struct Row {
    pub icon: Option<&'static Icon>, pub photo: Option<String>, pub title: String, pub about: Option<String>, pub badge: Option<String>, pub end: End, pub below: Below,
    pub act: Option<Act>,
    /// What its switch does, when that is not what a click on the row does.
    pub flip: Option<Act>,
    pub enabled: bool, pub small: Option<f32>, pub shaped: Shaped,
    /// Whether the line over it reaches all the way.
    pub far: bool,
}
impl Row {
    pub fn new(icon: &'static Icon, title: impl Into<String>) -> Row {
        Row { icon: Some(icon), photo: None, title: title.into(), about: None, badge: None, end: End::None, below: Below::None, act: None, flip: None, enabled: true, small: None, shaped: Shaped::Plain, far: false }
    }
    pub fn about(self, a: impl Into<String>) -> Row { Row { about: Some(a.into()), ..self } }
    pub fn value(self, v: impl Into<String>) -> Row { Row { end: End::Go(v.into()), ..self } }
    pub fn go(self, f: impl FnOnce(&mut State, &mut Ui) + 'static) -> Row {
        let end = match self.end { End::None => End::Go(String::new()), e => e };
        Row { end, act: Some(Box::new(f)), ..self }
    }
    pub fn open(self, set: Set) -> Row { self.go(move |st, _| { st.open(What::Settings(set)); }) }
    pub fn switch(self, on: bool, f: impl FnOnce(&mut State, &mut Ui) + 'static) -> Row { Row { end: End::Switch(on), act: Some(Box::new(f)), ..self } }
    pub fn flag(self, f: &'static Flag) -> Row { self.switch(f.on(), move |_, _| f.flip()) }
    pub fn slide(self, value: String, at: f32, from: f32, to: f32, steps: u32, set: fn(f32)) -> Row { Row { below: Below::Slider { value, at, from, to, steps, set }, ..self } }
    /// A switch that does something else than a click on the row does.
    pub fn also(self, on: bool, f: impl FnOnce(&mut State, &mut Ui) + 'static) -> Row { Row { end: End::Switch(on), flip: Some(Box::new(f)), ..self } }
    /// Something that ends what was set up, over the whole width.
    pub fn danger(title: impl Into<String>, f: impl FnOnce(&mut State, &mut Ui) + 'static) -> Row {
        Row { icon: None, act: Some(Box::new(f)), shaped: Shaped::Danger, far: true, ..Row::new(&SF_CLOSE, title) }
    }
    /// A lesser row belonging to the one above it, with this much air over it.
    pub fn small(self) -> Row { Row { small: Some(0.0), ..self } }
}
/// What is being looked for, and whether anything was found.
struct Find { needle: String, page: bool, any: bool }
struct Group<'a> { find: &'a mut Find, header: Option<&'static str>, rows: Vec<(bool, Row)> }
impl Group<'_> {
    fn row(&mut self, also: &str, row: Row) {
        let has = |t: &str| t.to_lowercase().contains(&self.find.needle);
        let hit = self.find.needle.is_empty() || self.header.is_some_and(has) || has(&row.title) || also.split(", ").any(has);
        if hit { self.find.any = true; self.rows.push((row.small.is_none(), row)) }
    }
}
pub fn header(ui: &mut Ui, title: Option<&str>, space: f32) {
    let t = ui.theme;
    match title {
        Some(h) => { ui.text(m().pad4(INSET + 4.0, 26.0, INSET, 8.0), h.to_uppercase(), t.t.label_small.c(t.on_surface_variant)); }
        None => ui.gap_h(space),
    }
}
pub fn footer(ui: &mut Ui, text: &str) {
    let t = ui.theme;
    ui.text(m().pad4(INSET + 4.0, 8.0, INSET + 4.0, 0.0), text, t.t.body_medium.c(t.on_surface_variant));
}
pub fn boxed(ui: &mut Ui, f: impl FnOnce(&mut Ui)) {
    let back = ui.theme.surface_variant;
    ui.col(m().fill_w().pad2(INSET, 0.0).clip(GROUP).bg(back), Arr::Start, START, f);
}
pub fn rule(ui: &mut Ui, left: f32) { let c = ui.theme.outline; crate::detail::divider(ui, left, c) }

pub fn group(st: &mut State, ui: &mut Ui, g: Vec<(bool, Row)>, head: Option<&str>, space: f32, foot: Option<&str>) {
    let mut act = None;
    ui.col(m().fill_w(), Arr::Start, START, |ui| {
        header(ui, head, space);
        boxed(ui, |ui| for (i, (divided, row)) in g.into_iter().enumerate() {
            if i > 0 && divided { rule(ui, if row.far { 0.0 } else { TEXT_AT }) }
            if i == 0 && !divided { ui.gap_h(10.0) }
            let key = row.title.clone();
            ui.key(key, |ui| if let Some(a) = draw(ui, row) { act = Some(a) });
        });
        if let Some(f) = foot { footer(ui, f) }
    });
    if let Some(a) = act { a(st, ui); ui.animate() }
}
pub fn chevron(ui: &mut Ui) { let c = ui.theme.on_surface_variant.a(0.7); ui.icon_sized(&SF_CHEVRON_RIGHT, 20.0, c) }
pub fn badge(ui: &mut Ui, text: &str) {
    let t = ui.theme;
    ui.text(m().bg_in(t.primary.a(0.16), r(5.0)).pad2(6.0, 2.0), text.to_uppercase(), t.t.label_small.c(t.primary));
}
/// A row by itself. True when it was clicked.
pub fn line(ui: &mut Ui, row: Row) -> bool { let key = row.title.clone(); ui.key(key, |ui| draw(ui, row).is_some()) }
/// One row. Gives what it does, when it was clicked.
fn draw(ui: &mut Ui, row: Row) -> Option<Act> {
    let t = ui.theme;
    let ink = t.on_background;
    let soft = t.on_surface_variant;
    match row.shaped {
        Shaped::Danger => {
            let c = ui.click_if(row.enabled);
            ui.stack(m().fill_w().tap(&c).pad2(0.0, 15.0), Al::C, |ui| { ui.text(m(), row.title, t.t.body_large.c(t.primary)); });
            return if c.clicked { row.act } else { None };
        }
        Shaped::Card => return card(ui, row),
        Shaped::Plain => {}
    }
    let Row { icon, photo, title, about, badge: tag, end, below, act, flip, enabled, small, .. } = row;
    if let Below::Slider { value, at, from, to, steps, set } = below {
        ui.col(m().fill_w().pad4(INSET, 12.0, INSET, 4.0), Arr::Start, START, |ui| {
            ui.row(m().fill_w(), Arr::Start, MID, |ui| {
                ui.icon_sized(icon.unwrap(), ICON, ink);
                ui.gap_w(GAP);
                ui.col(m().weight(1.0), Arr::Start, START, |ui| {
                    ui.text(m(), title, t.t.body_large.c(ink));
                    if let Some(a) = about { ui.text(m(), a, t.t.body_medium.c(soft)); }
                });
                ui.gap_w(12.0);
                ui.text(m(), value, t.t.body_large.c(soft));
            });
            if let Slid::To(v) | Slid::Done(v) = bar(ui, m().fill_w().pad4(ICON + GAP, 0.0, 0.0, 0.0), (at - from) / (to - from), steps) { set(from + (to - from) * v) }
        });
        return None;
    }
    let c = ui.click_if(enabled && act.is_some());
    let (mut hit, mut flipped) = (c.clicked, false);
    let dim = if enabled { 1.0 } else { 0.45 };
    let mods = m().fill_w().tap(&c).alpha(dim);
    let mods = if let Some(top) = small { mods.pad4(INSET, top, INSET, 10.0) } else { mods.min_h(52.0).pad2(INSET, 12.0) };
    ui.row(mods, Arr::Start, MID, |ui| {
        if small.is_none() {
            match (photo, icon) {
                (Some(p), _) => { ui.image(m().size(ICON).clip(CIRCLE), &p, ICON, Fit::Crop); }
                (None, Some(i)) => ui.icon_sized(i, ICON, ink),
                _ => {}
            }
            ui.gap_w(GAP);
        }
        ui.col(m().weight(1.0), Arr::Start, START, |ui| {
            ui.row(m(), Arr::Start, MID, |ui| {
                ui.text(m().weight_loose(1.0), title, t.t.body_large.one().c(ink));
                if let Some(b) = tag { ui.gap_w(8.0); badge(ui, &b) }
            });
            if let Some(a) = about { ui.text(m(), a, t.t.body_medium.clip(5).c(soft)); }
        });
        if small.is_none() { ui.gap_w(12.0) }
        match end {
            End::None => {}
            End::Go(v) => {
                if !v.is_empty() { ui.text(m(), v, t.t.body_large.no_wrap().c(soft)); ui.gap_w(4.0) }
                chevron(ui);
            }
            End::Switch(on) => flipped = switch(ui, on, enabled),
        }
    });
    if let Below::Segments { names, on, left, pick } = below {
        let wide = crate::home::room(ui) - 2.0 * INSET - left - INSET;
        ui.stack(m().pad4(left, 0.0, INSET, 14.0), Al::TL, |ui| if let Some(i) = segments(ui, m(), wide, &names, on, true, &[]) { pick(i) });
    }
    if flipped { if let Some(f) = flip { return Some(f) } hit = true }
    if hit { act } else { None }
}
/// Who is signed in, with a bigger picture.
fn card(ui: &mut Ui, row: Row) -> Option<Act> {
    let t = ui.theme;
    let c = ui.click_if(row.act.is_some());
    ui.row(m().fill_w().tap(&c).pad2(14.0, 12.0), Arr::Start, MID, |ui| {
        match &row.photo {
            Some(p) => { let mods = thumb_edge(m().size(52.0).clip(CIRCLE), CIRCLE, &t); ui.image(mods, p, 52.0, Fit::Crop); }
            None => { ui.stack(m().size(52.0).clip(CIRCLE).bg(t.outline), Al::C, |ui| ui.icon_sized(&SF_PERSON, 24.0, t.on_surface_variant)); }
        }
        ui.gap_w(14.0);
        ui.col(m().weight(1.0), Arr::Start, START, |ui| {
            ui.text(m(), row.title, t.t.title_large.one().c(t.on_background));
            ui.gap_h(2.0);
            if let Some(a) = row.about { ui.text(m(), a, t.t.body_medium.one().c(t.on_surface_variant)); }
        });
        if matches!(row.end, End::Go(_)) { ui.gap_w(8.0); chevron(ui) }
    });
    if c.clicked { row.act } else { None }
}
/// The app's switch. True when it was clicked.
pub fn switch(ui: &mut Ui, on: bool, enabled: bool) -> bool {
    const TRACK: (f32, f32) = (64.0, 28.0);
    const THUMB: (f32, f32) = (40.0, 24.0);
    let t = ui.theme;
    let c = ui.click_if(enabled);
    let at = ui.anim(if on { 1.0 } else { 0.0 }, spring(0.78, 700.0));
    let stretch = ui.anim(if c.pressed { 1.18 } else { 1.0 }, spring(0.7, 900.0));
    let track = ui.anim_color(match (on, t.dark) { (true, true) => rgb(0x30D158), (true, false) => rgb(0x34C759), (_, d) => rgb(0x8E8E93).a(if d { 0.36 } else { 0.22 }) }, SPRING);
    let x = 2.0 + (TRACK.0 - THUMB.0 - 4.0) * at;
    ui.stack(m().min_h(48.0).tap_plain(&c).alpha(if enabled { 1.0 } else { 0.45 }), Al::C, |ui| {
        ui.stack(m().size2(TRACK.0, TRACK.1).clip(CIRCLE).bg(track), Al::CL, |ui| {
            let look = Layer { sx: stretch, origin: (if on { 1.0 } else { 0.0 }, 0.5), ..Layer::default() };
            ui.space(m().offset(x, 0.0).layer(look).size2(THUMB.0, THUMB.1).lift(2.0, CIRCLE).bg_in(WHITE, CIRCLE));
        });
    });
    c.clicked
}
/// Material's slider, from 0 to 1, resting at `steps` places between its ends.
pub fn bar(ui: &mut Ui, mods: M, value: f32, steps: u32) -> Slid {
    let t = ui.theme;
    let id = ui.id();
    let g = ui.drag_on(id);
    let thumb = if g.on { 2.0 } else { 4.0 };
    let v = value.clamp(0.0, 1.0);
    let (ink, rest) = (t.primary, t.outline);
    ui.space(mods.h(48.0).place(id).hit(id, hit::GRAB).draw(move |d| {
        let (dp, high, half) = (d.dp, 16.0 * d.dp, thumb * d.dp / 2.0);
        let (from, to) = (half, d.w - half);
        let x = from + (to - from) * v;
        let gap = 6.0 * dp + half;
        let (top, bottom) = (d.h / 2.0 - high / 2.0, d.h / 2.0 + high / 2.0);
        let part = |a: f32, b: f32, left: f32, right: f32, c: Color| {
            let corner = |r: f32| sk::Point::new(r, r);
            d.c.draw_rrect(sk::RRect::new_rect_radii(sk::Rect::new(a, top, b, bottom), &[corner(left), corner(right), corner(right), corner(left)]), &fill(c));
        };
        if x < to - gap - high / 2.0 { part(x + gap, to, 2.0 * dp, high / 2.0, rest) }
        if x - gap - from > high / 2.0 { part(from, x - gap, high / 2.0, 2.0 * dp, ink) }
        d.round(sk::Rect::new(x - half, d.h / 2.0 - 22.0 * dp, x + half, d.h / 2.0 + 22.0 * dp), half, ink);
    }));
    if !g.on && !g.ended { return Slid::No }
    let half = 2.0 * ui.dp;
    let at = ui.rect(id).map_or(v, |b| ((g.at.0 - b.0 - half) / (b.w() - 2.0 * half)).clamp(0.0, 1.0));
    let n = (steps + 1) as f32;
    let at = if steps > 0 { (at * n).round() / n } else { at };
    if g.ended { Slid::Done(at) } else { Slid::To(at) }
}

// ---- The pages ----

pub fn page_title(ui: &mut Ui, text: &str) {
    let t = ui.theme;
    ui.text(m().pad4(20.0, 8.0, 20.0, 14.0), text, t.t.display_large.c(t.on_background));
}

pub fn page(st: &mut State, ui: &mut Ui, set: Set, list: &Var<ListState>) {
    match set {
        Set::Main => main(st, ui, None, list),
        Set::Section(x) => main(st, ui, Some(x), list),
        Set::Pick(p) => pick(st, ui, p, list),
        Set::Equalizer => equalizer(st, ui, list),
        Set::Presets => presets(st, ui, list),
        Set::Accounts => crate::linked::accounts(st, ui, list),
        Set::Discord => crate::linked::discord(st, ui, list),
        Set::Together => crate::party::page(st, ui, list),
        Set::Sources => crate::sources::page(st, ui, list),
        Set::Connect => crate::phones::page(st, ui, list),
    }
}
fn main(st: &mut State, ui: &mut Ui, only: Option<Section>, list: &Var<ListState>) {
    let t = ui.theme;
    let (top, bottom) = st.edges();
    let typed = if only.is_none() { st.settings_find.with(|e| e.text.clone()) } else { String::new() };
    let mut find = Find { needle: typed.trim().to_lowercase(), page: only.is_some(), any: false };
    let searching = !find.needle.is_empty();
    ui.list(m().fill(), list, col().pad(top, bottom), |ui, l| {
        l.item(ui, "title", |ui| page_title(ui, tr(only.map_or(s::SETTINGS, Section::title))));
        if only.is_none() {
            l.item(ui, "find", |ui| {
                let id = ui.id();
                let edit = st.settings_find.clone();
                if search_field(ui, m().pad4(20.0, 0.0, 20.0, 4.0), id, &edit, tr(s::SETTINGS_SEARCH_HINT), false).changed { list.with(|l| l.jump(0, 0.0)) }
            });
            let g = you(st, &mut find);
            if !g.is_empty() { l.item(ui, "you", |ui| group(st, ui, g, None, 26.0, None)) }
            let g = quality(&mut find);
            if !g.is_empty() { l.item(ui, "quality", |ui| group(st, ui, g, Some(tr(s::AUDIO_QUALITY)), 26.0, None)) }
            if !searching {
                let all = SECTIONS.iter().map(|x| (true, Row::new(x.2, tr(x.1)).open(Set::Section(x.0)))).collect();
                l.item(ui, "sections", |ui| group(st, ui, all, None, 26.0, None));
            }
        }
        for (x, name, _) in SECTIONS {
            if !searching && only != Some(x) { continue }
            let mut g = Group { find: &mut find, header: Some(tr(name)), rows: vec![] };
            section(st, ui, x, &mut g);
            let (rows, page) = (g.rows, g.find.page);
            if !rows.is_empty() { l.item(ui, name.0, |ui| group(st, ui, rows, (!page).then(|| tr(name)), 0.0, None)) }
        }
        if searching && !find.any { l.item(ui, "none", |ui| { message(ui, &trf(s::SETTINGS_SEARCH_EMPTY, &[&typed]), None); }) }
        if only.is_none() && !searching { l.item(ui, "about", |ui| { about(ui, t); }) }
    });
}
fn about(ui: &mut Ui, t: Theme) {
    const LINKS: [(&str, &str); 4] = [
        ("GitHub", "https://github.com/kushagrasinghx/BitChord"), ("Developer", "https://github.com/kushagrasinghx"), ("Discord", "https://discord.gg/pDdKfrdHY6"), ("Website", "https://bitchord.kushagrasingh.in/"),
    ];
    let style = t.t.label_small.center().c(t.on_surface_variant);
    let mut spans = vec![(format!("bitchord {}  ", env!("BITCHORD_VERSION")), style)];
    let mut at = vec![];
    for (i, (name, url)) in LINKS.into_iter().enumerate() {
        if i > 0 { spans.push(("  ".into(), style)) }
        let from: usize = spans.iter().map(|s| s.0.len()).sum();
        at.push((from..from + name.len(), url));
        spans.push((name.into(), style.c(t.primary).underline()));
    }
    spans.push(("\n~YouTube Music & Listen Together Backend".into(), style));
    // Where the links are is known from how the text was laid out before.
    let laid = ui.remember(|| None::<Rc<Laid>>);
    ui.stack(m().fill_w().pad4(0.0, 24.0, 0.0, 8.0), Al::TL, |ui| {
        let now = ui.rich(m().fill_w(), spans);
        if let Some(l) = laid.get() {
            for (range, url) in at { for b in l.rects(range) { ui.key(url, |ui| {
                let c = ui.click();
                ui.space(m().offset_px(b.left, b.top).w_px(b.width()).h_px(b.height()).tap_plain(&c).hit_with(c.id, hit::HOVER, Cursor::Hand));
                if c.clicked { crate::now::open_link(url) }
            }) } }
        }
        let laid = laid.clone();
        ui.space(m().draw(move |_| if let Some(l) = &*now.borrow() { laid.set(Some(l.clone())) }));
    });
}
fn you(st: &State, find: &mut Find) -> Vec<(bool, Row)> {
    let mut g = Group { find, header: None, rows: vec![] };
    let who = st.account.as_ref().filter(|_| st.signed_in());
    let mail = who.map(|a| a.email.clone()).filter(|e| !e.trim().is_empty());
    let mut row = Row::new(&SF_PERSON, tr(s::ACCOUNT_INTEGRATIONS)).about(mail.unwrap_or_else(|| tr(if st.signed_in() { s::SIGNED_IN } else { s::NOT_SIGNED_IN }).into())).open(Set::Accounts);
    row.photo = who.and_then(|a| a.thumb.clone());
    g.row("scrobbling, last.fm, listenbrainz", row);
    g.row("jam, party, sync, friends", Row {
        badge: Some(st.party.members.len()).filter(|n| st.party.inside() && *n > 1).map(|n| n.to_string()),
        ..Row::new(&SF_GROUPS, tr(s::LISTEN_TOGETHER)).about(st.party.code.as_ref().map_or_else(|| tr(s::LISTEN_TOGETHER_SUBTITLE).to_string(), |c| trf(s::LISTEN_TOGETHER_IN_PARTY, &[c]))).go(|st, _| st.open_party())
    });
    g.row("phone, connect, pair, devices, remote, wi-fi", Row::new(&SF_PHONE, tr(s::D_CONNECT)).about(crate::phones::summary(st)).open(Set::Connect));
    g.rows
}
pub fn quality_name() -> Str { QUALITIES[now("audio_quality", 3, QUALITIES.iter())].name }
fn quality(find: &mut Find) -> Vec<(bool, Row)> {
    let mut g = Group { find, header: Some(tr(s::AUDIO_QUALITY)), rows: vec![] };
    let about = tr(s::SOURCES_SUBTITLE);
    g.row(&format!("{about}, addon, lossless"), Row::new(&SF_EXTENSION, tr(s::SOURCE)).about(about).open(Set::Sources));
    g.row("wi-fi, streaming quality", Row::new(&SF_GRAPHIC_EQ, tr(s::AUDIO_QUALITY)).value(tr(QUALITIES[now("audio_quality", 3, QUALITIES.iter())].name)).open(Set::Pick(Pick::Quality)));
    g.row("surround, e-ac-3", Row::new(&IC_DOLBY_BOX, tr(s::DOLBY_ATMOS)).about(tr(s::DOLBY_ATMOS_SUBTITLE)).flag(&cfg::DOLBY_ATMOS));
    g.rows
}
/// What the sound card is given, in a few words.
fn output(st: &State) -> String {
    let Some(w) = &st.player.sound.way else { return "Not started".into() };
    let depth = if w.float { "32-bit float".into() } else { format!("{}-bit", w.bits) };
    let kilo = format!("{:?}", w.rate as f64 / 1000.0);
    format!("{depth} · {kilo} kHz · {}", if w.channels == 2 { "stereo".into() } else { format!("{} ch", w.channels) })
}
fn section(st: &mut State, ui: &mut Ui, x: Section, g: &mut Group) {
    match x {
        Section::Downloads => {
            let q = &DOWNLOAD_QUALITIES[now("download_quality", 2, DOWNLOAD_QUALITIES.iter())];
            g.row("offline, lossless", Row::new(&SF_DOWNLOAD, tr(s::DOWNLOAD_QUALITY)).about(trf(s::DOWNLOAD_QUALITY_SUBTITLE, &[&q.about.unwrap().1])).value(tr(q.name)).open(Set::Pick(Pick::DownloadQuality)));
        }
        Section::Playback => {
            let mut row = Row::new(&SF_GRAPHIC_EQ, tr(s::OUTPUT_PRECISION)).about(output(st));
            row.below = Below::Segments { names: vec!["16-bit PCM", "32-bit float"], on: cfg::is("output_precision", "FLOAT_32") as usize, left: TEXT_AT, pick: |i| cfg::set("output_precision", ["PCM_16", "FLOAT_32"][i]) };
            g.row("pcm, bit depth, sample rate, dac", row);
            if !cfg::AUTOMIX.on() {
                let n = cfg::num("crossfade_seconds", 0.0).clamp(0.0, 12.0);
                let mut row = Row::new(&SF_WAVES, tr(s::CROSSFADE)).about(tr(s::CROSSFADE_SUBTITLE));
                row.below = Below::Slider { value: if n == 0.0 { tr(s::OFF).into() } else { format!("{n}s") }, at: n, from: 0.0, to: 12.0, steps: 11, set: |v| cfg::set("crossfade_seconds", &(v.round() as i32).to_string()) };
                g.row("fade, gapless", row);
            }
            let mut row = Row::new(&SF_AUTO_AWESOME, tr(s::AUTOMIX)).about(tr(if cfg::AUTOMIX.on() { s::AUTOMIX_ENABLED_SUBTITLE } else { s::AUTOMIX_DISABLED_SUBTITLE })).flag(&cfg::AUTOMIX);
            row.badge = Some(tr(s::BETA).into());
            g.row("crossfade, smart fade, mix, beta", row);
            if cfg::AUTOMIX.on() { g.row("automix, skip, next", Row::new(&SF_TUNE, "Automix on skip").flag(&cfg::AUTOMIX_ON_SKIP).small()) }
            let mode = &AUTOMIX[now("automix_performance", 1, AUTOMIX.iter().map(|a| &a.0))].0;
            g.row("cpu, battery", Row::new(&SF_TUNE, tr(s::AUTOMIX_PERFORMANCE)).about(tr(s::AUTOMIX_PERFORMANCE_SUBTITLE)).value(tr(mode.name)).open(Set::Pick(Pick::Automix)));
            g.row("silence", Row::new(&SF_VOLUME_OFF, tr(s::SKIP_SILENCE)).about(tr(s::SKIP_SILENCE_SUBTITLE)).flag(&cfg::SKIP_SILENCE));
            let v = cfg::num("playback_speed", 1.0).clamp(0.5, 2.0);
            let mut row = Row::new(&SF_PERFORMANCE, tr(s::D_PLAYBACK_SPEED));
            row.below = Below::Slider { value: format!("{v:?}×"), at: v, from: 0.5, to: 2.0, steps: 29, set: |v| cfg::set("playback_speed", &format!("{:?}", (v * 20.0).round() / 20.0)) };
            g.row("speed, tempo, rate", row);
            g.row("sleep, timer, fade", Row::new(&SF_SLEEP_TIMER, tr(s::SLEEP_TIMER_FADE_OUT)).about(tr(s::SLEEP_TIMER_FADE_OUT_SUBTITLE)).flag(&cfg::SLEEP_FADE));
            g.row("surround, 3d", Row::new(&SF_SURROUND_SOUND, tr(s::SPATIAL_AUDIO)).about(tr(s::SPATIAL_AUDIO_SUBTITLE)).flag(&cfg::SPATIAL_AUDIO));
            g.row("eq, bass, treble", Row::new(&SF_TUNE, tr(s::EQUALIZER)).about(tr(s::EQUALIZER_SUBTITLE)).open(Set::Equalizer));
        }
        Section::Content => {
            g.row("home, feed, sections, reorder, layout", Row::new(&SF_APPS, tr(s::CUSTOMIZE_HOME)).about(tr(s::CUSTOMIZE_HOME_SUBTITLE)).go(|st, _| st.ask(Ask::Home)));
            g.row("speed dial, listen again, most played, grid, home, feed", Row::new(&SF_APPS, tr(s::SPEED_DIAL)).about(tr(s::SPEED_DIAL_SUBTITLE)).flag(&cfg::SPEED_DIAL));
            g.row("recents, recent, history, feed, home", Row::new(&SF_VISIBILITY_OFF, tr(s::HIDE_RECENTS)).flag(&cfg::HIDE_RECENTS));
            g.row("video, music video, feed, home", Row::new(&SF_VISIBILITY_OFF, tr(s::HIDE_HOME_VIDEOS)).about(tr(s::HIDE_HOME_VIDEOS_SUBTITLE)).flag(&cfg::HIDE_HOME_VIDEOS));
            g.row("top picks, recommendations, feed, home", Row::new(&SF_AUTO_AWESOME, tr(s::HIDE_TOP_PICKS)).flag(&cfg::HIDE_TOP_PICKS));
            g.row("mood, moods, find your mood, feed, home", Row::new(&SF_STAR, tr(s::HIDE_HOME_MOODS)).flag(&cfg::HIDE_HOME_MOODS));
            g.row("chips, categories, tabs, podcasts, relax, feed, home", Row::new(&SF_VISIBILITY_OFF, tr(s::HIDE_HOME_CHIPS)).flag(&cfg::HIDE_HOME_CHIPS));
        }
        Section::Look => look(ui, g),
        Section::Local => {
            let folder = cfg::text("local_music_folder", "");
            let set = !folder.trim().is_empty();
            g.row("folder, offline, files", Row::new(&SF_FOLDER, tr(s::LOCAL_MUSIC_FOLDER)).about(if set { folder.clone() } else { tr(s::ALL_AUDIO_FOLDERS).into() }).go(move |st, _| {
                st.tasks.run(move || kit::files::choose_folder("Local music folder", &folder), |st, f| if let Some(f) = f { cfg::set("local_music_folder", &f.to_string_lossy()); st.find_local() });
            }));
            if set { g.row("folder", Row::new(&SF_LIBRARY_MUSIC, tr(s::USE_ALL_AUDIO_FOLDERS)).about(tr(s::USE_ALL_AUDIO_FOLDERS_SUBTITLE)).go(|st, _| { cfg::set("local_music_folder", ""); st.find_local() })) }
            g.row("podcast, recording", Row::new(&SF_FILTER_ALT, tr(s::FILTER_NON_MUSIC_AUDIO)).about(tr(s::FILTER_NON_MUSIC_AUDIO_SUBTITLE)).switch(cfg::FILTER_NON_MUSIC.on(), |st, _| { cfg::FILTER_NON_MUSIC.flip(); st.find_local() }));
        }
        Section::Storage => {
            g.row("cache, free space", Row::new(&SF_DELETE_SWEEP, tr(s::CLEAR_SONG_CACHE)).about(tr(s::CLEAR_SONG_CACHE_SUBTITLE)).go(|st, _| st.prompt(crate::prompts::What::ClearCache)));
            g.row("cache, artwork, free space", Row::new(&SF_DELETE_SWEEP, tr(s::CLEAR_IMAGE_CACHE)).about(tr(s::CLEAR_IMAGE_CACHE_SUBTITLE)).go(|st, ui| {
                ui.images.clear();
                st.tasks.run(crate::net::forget_pictures, |_, _| {});
                st.notify(tr(s::IMAGE_CACHE_CLEARED));
            }));
        }
        Section::Data => {
            g.row("stats, history, wrapped", Row::new(&SF_BAR_CHART, tr(s::REPLAY)).about(tr(s::REPLAY_SUBTITLE)).go(|st, _| st.open_replay()));
            g.row("genre, replay", Row::new(&SF_LOCAL_OFFER, tr(s::WORK_OUT_GENRES)).about(tr(if cfg::REPLAY_GENRES.on() { s::REPLAY_GENRES_ENABLED_SUBTITLE } else { s::REPLAY_GENRES_DISABLED_SUBTITLE })).flag(&cfg::REPLAY_GENRES));
        }
        Section::Other => {
            g.row("swipe, queue", Row::new(&SF_PLAYLIST_PLAY, tr(s::PLAY_NEXT_ON_SWIPE)).about(tr(if cfg::SWIPE_NEXT.on() { s::SWIPE_PLAYS_NEXT } else { s::SWIPE_ADDS_TO_QUEUE })).flag(&cfg::SWIPE_NEXT));
            g.row("radio, suggestions", Row::new(&SF_HISTORY, tr(s::DONT_REPEAT_SONGS)).about(tr(s::DONT_REPEAT_SONGS_SUBTITLE)).flag(&cfg::DONT_REPEAT));
            g.row("volume, player", Row::new(&SF_VOLUME_OFF, tr(s::HIDE_VOLUME_BAR)).about(tr(s::HIDE_VOLUME_BAR_SUBTITLE)).flag(&cfg::HIDE_VOLUME_BAR));
            g.row("handle, dash, pill, grabber, player", Row::new(&SF_DRAG_HANDLE, tr(s::HIDE_PLAYER_HANDLE)).about(tr(s::HIDE_PLAYER_HANDLE_SUBTITLE)).flag(&cfg::HIDE_PLAYER_HANDLE));
            g.row("party, jam, output, headphones, player", Row::new(&SF_GROUPS, tr(s::SHOW_LISTEN_TOGETHER_BUTTON)).about(tr(s::SHOW_LISTEN_TOGETHER_BUTTON_SUBTITLE)).flag(&cfg::SHOW_LISTEN_TOGETHER));
            g.row("player, queue, history, previously played", Row::new(&SF_HISTORY, tr(s::SHOW_QUEUE_HISTORY)).about(tr(s::SHOW_QUEUE_HISTORY_SUBTITLE)).flag(&cfg::SHOW_QUEUE_HISTORY));
            g.row("player, playing from, played by", Row::new(&SF_VISIBILITY_OFF, tr(s::HIDE_SONG_STATUS)).about(tr(s::HIDE_SONG_STATUS_SUBTITLE)).flag(&cfg::HIDE_SONG_STATUS));
            g.row("best part, chorus, skip, replayed, highlight", Row::new(&SF_MUSIC_NOTE, tr(s::SHOW_BEST_PART)).about(tr(s::SHOW_BEST_PART_SUBTITLE)).flag(&cfg::SHOW_BEST_PART));
            g.row("debug, bitrate, codec", Row::new(&SF_BAR_CHART, tr(s::SHOW_NERD_STATS)).about(tr(s::SHOW_NERD_STATS_SUBTITLE)).flag(&cfg::NERD_STATS));
            g.row("tray, icon, background", Row::new(&SF_MISCELLANEOUS, tr(s::D_TRAY_ICON)).about(tr(s::D_SHOW_BITCHORD_IN_THE_SYSTEM_TRAY_WITH_PLAYBACK_CONTROLS)).flag(&cfg::TRAY_ICON));
            if cfg::TRAY_ICON.on() { g.row("tray, close, background", Row::new(&SF_MISCELLANEOUS, tr(s::D_KEEP_PLAYING_WHEN_CLOSED)).flag(&cfg::CLOSE_TO_TRAY).small()) }
            g.row("license, about, open source", Row::new(&SF_NOTES, tr(s::D_THIRD_PARTY_LICENSES)).go(|st, _| st.ask(Ask::Licenses)));
        }
        Section::Language => {
            let tag = cfg::text("app_language", "");
            let name = LANGUAGES.iter().find(|l| l.0 == tag).unwrap_or(&LANGUAGES[0]).1;
            g.row("locale, translate", Row::new(&SF_LANGUAGE, tr(s::APP_LANGUAGE)).about(name).open(Set::Pick(Pick::Language)));
        }
    }
}
fn look(ui: &mut Ui, g: &mut Group) {
    let mut row = Row::new(&MD_BRIGHTNESS4, tr(s::THEME));
    row.below = Below::Segments { names: THEMES.iter().map(|w| tr(w.name)).collect(), on: now("theme_mode", 2, THEMES.iter()), left: INSET, pick: |i| cfg::set("theme_mode", THEMES[i].kept) };
    g.row("dark mode, light mode", row);
    let (font, about) = &FONTS[now("app_font", 0, FONTS.iter().map(|f| &f.0))];
    g.row("typeface, sf pro, legacy", Row::new(&SF_FONT, tr(s::FONT)).about(tr(*about)).value(tr(font.name)).open(Set::Pick(Pick::Font)));
    g.row("motion", Row::new(&SF_MOTION_PHOTOS_OFF, tr(s::REDUCE_ANIMATION)).about(tr(s::REDUCE_ANIMATION_SUBTITLE)).flag(&cfg::REDUCE_ANIMATION));
    g.row("blur, performance", Row::new(&SF_BLUR_OFF, tr(s::REDUCE_DYNAMIC_BLUR)).about(tr(s::REDUCE_DYNAMIC_BLUR_SUBTITLE)).flag(&cfg::REDUCE_BLUR));
    g.row("blend, blending, colour, color, tint, player, menu", Row::new(&SF_GRADIENT, tr(s::DISABLE_BLEND_EFFECTS)).about(tr(s::DISABLE_BLEND_EFFECTS_SUBTITLE)).flag(&cfg::DISABLE_BLEND));
    let glass = tr(s::LIQUID_GLASS_SUBTITLE);
    let first = glass.char_indices().find(|c| ['.', '。', '।'].contains(&c.1)).map_or(glass, |(i, c)| &glass[..i + c.len_utf8()]);
    g.row("glass, blur", Row::new(&SF_AUTO_AWESOME, tr(s::LIQUID_GLASS)).about(first).flag(&cfg::LIQUID_GLASS));
    if cfg::LIQUID_GLASS.on() {
        g.row("glass, performance, refraction, frosted, lag", Row::new(&SF_TUNE, tr(s::GLASS_PERFORMANCE)).flag(&cfg::GLASS_PERFORMANCE).small());
        g.row("blur, status bar, top", Row::new(&SF_TUNE, tr(s::PROGRESSIVE_BLUR)).flag(&cfg::PROGRESSIVE_BLUR).small());
    }
    let wide = ui.w / ui.dp;
    if !(620.0..700.0).contains(&wide) || wide <= 620.0 {
        g.row("artwork, player", Row::new(&SF_FULLSCREEN, tr(s::FULL_SCREEN_COVER_ART)).about(tr(s::FULL_SCREEN_COVER_ART_SUBTITLE)).flag(&cfg::FULL_BLEED_ARTWORK));
        if cfg::FULL_BLEED_ARTWORK.on() { g.row("4:3, 3:4, portrait, artwork, cover", Row::new(&SF_FULLSCREEN, tr(s::PORTRAIT_COVER_ART)).flag(&cfg::PORTRAIT_COVER).small()) }
    }
    g.row("artwork, album, playlist, cover", Row::new(&SF_FULLSCREEN, tr(s::FULL_SCREEN_DETAIL_COVER)).about(tr(s::FULL_SCREEN_DETAIL_COVER_SUBTITLE)).flag(&cfg::FULL_BLEED_DETAIL));
    g.row("seek bar, remaining time, duration, song length", Row::new(&SF_CLOCK, tr(s::SHOW_TOTAL_DURATION)).about(tr(s::SHOW_TOTAL_DURATION_SUBTITLE)).flag(&cfg::SHOW_TOTAL_DURATION));
    let on = now("player_theme", 0, PLAYERS.iter().map(|p| &p.0));
    let mut row = Row::new(&SF_GRADIENT, tr(s::PLAYER_THEME)).about(tr(PLAYERS[on].1));
    row.below = Below::Segments { names: PLAYERS.iter().map(|p| tr(p.0.name)).collect(), on, left: INSET, pick: |i| cfg::set("player_theme", PLAYERS[i].0.kept) };
    g.row("background, player, mesh, gradient, legacy, simple, blur", row);
    g.row("canvas, video, spotify", Row::new(&SF_ANIMATION, tr(s::ANIMATED_COVER_ART)).about(tr(s::ANIMATED_COVER_ART_SUBTITLE)).flag(&cfg::ANIMATED_CANVAS));
    g.row("artist, video, motion", Row::new(&SF_VIDEO, tr(s::DISABLE_ARTIST_VIDEO)).about(tr(s::DISABLE_ARTIST_VIDEO_SUBTITLE)).flag(&cfg::DISABLE_ARTIST_VIDEO));
    let under = |title: String, ask: Ask| Row { small: Some(4.0), ..Row::new(&SF_TUNE, title).go(move |st, _| st.ask(ask)) };
    if cfg::ANIMATED_CANVAS.on() { g.row("spotify, canvas", under(tr(s::INTEGRATE_SPOTIFY_CANVAS).into(), Ask::SpotifyCookie)) }
    g.row("signature, artist, logo", Row::new(&SF_DRAW, tr(s::ARTIST_SIGNATURES)).about(tr(s::ARTIST_SIGNATURES_SUBTITLE)).flag(&cfg::SIGNATURE_API));
    if cfg::SIGNATURE_API.on() {
        let url = cfg::text("signature_api_url", "");
        g.row(&format!("{}, signature, api, url", tr(s::ARTIST_SIGNATURES_URL)), under(if url.trim().is_empty() { tr(s::ARTIST_SIGNATURES_UNCONFIGURED).into() } else { url }, Ask::Signatures));
    }
    let hidden = cfg::HIDE_LYRICS_PREVIEW.on() || !cfg::SYNCED_LYRICS.on();
    g.row("lyrics, hide, preview, synced, translation, lrclib", Row::new(&SF_VISIBILITY_OFF, tr(s::HIDE_LYRICS_PREVIEW)).about(tr(s::HIDE_LYRICS_PREVIEW_SUBTITLE)).switch(hidden, move |_, _| {
        cfg::HIDE_LYRICS_PREVIEW.set(!hidden);
        if hidden { cfg::SYNCED_LYRICS.set(true) }
    }));
    if !cfg::SYNCED_LYRICS.on() { return }
    g.row("lyrics, blur", Row::new(&SF_BLUR_ON, tr(s::BLUR_UNFOCUSED_LYRICS)).about(tr(s::BLUR_UNFOCUSED_LYRICS_SUBTITLE)).flag(&cfg::LYRICS_BLUR));
    let ticked = crate::lyrics::chosen_sources();
    let names: Vec<&str> = Source::ALL.iter().filter(|x| ticked.contains(x)).map(|x| x.label()).collect();
    g.row("lyrics, lrclib", Row::new(&SF_LANGUAGE, tr(s::LYRICS_SOURCES)).about(if names.is_empty() { tr(s::NO_LYRICS_SOURCES_ENABLED).into() } else { names.join(", ") }).go(|st, _| st.ask(Ask::LyricsSources)));
    let to = cfg::text("translation_language", "");
    g.row("lyrics, translate", Row::new(&SF_TRANSLATE, tr(s::TRANSLATION_LANGUAGE)).about(if to.trim().is_empty() { tr(s::TRANSLATION_LANGUAGE_SUBTITLE).into() } else { crate::lyrics::language_name(&to) }).go(|st, _| st.ask(Ask::Language)));
}

// ---- Choosing one of a few ----

struct Choice { name: String, about: Option<String>, on: bool, enabled: bool }
fn choices(ui: &mut Ui, all: &[Choice]) -> Option<usize> {
    let t = ui.theme;
    let mut hit = None;
    boxed(ui, |ui| for (i, x) in all.iter().enumerate() { ui.key(i, |ui| {
        if i > 0 { rule(ui, INSET) }
        let c = ui.click_if(x.enabled);
        ui.row(m().fill_w().tap(&c).alpha(if x.enabled { 1.0 } else { 0.45 }).min_h(52.0).pad2(INSET, 12.0), Arr::Start, MID, |ui| {
            ui.col(m().weight(1.0), Arr::Start, START, |ui| {
                ui.text(m(), x.name.as_str(), t.t.body_large.c(t.on_background));
                if let Some(a) = &x.about { ui.text(m(), a.as_str(), t.t.body_medium.c(t.on_surface_variant)); }
            });
            if x.on { ui.gap_w(12.0); ui.icon_sized(&SF_CHECK, 20.0, t.primary) }
        });
        if c.clicked { hit = Some(i) }
    }) });
    hit
}
fn choice_page(st: &mut State, ui: &mut Ui, list: &Var<ListState>, title: Str, all: &[Choice], foot: Option<Str>) -> Option<usize> {
    let (top, bottom) = st.edges();
    let mut hit = None;
    ui.list(m().fill(), list, col().pad(top, bottom), |ui, l| {
        l.item(ui, "title", |ui| page_title(ui, tr(title)));
        l.item(ui, "all", |ui| { ui.col(m().fill_w(), Arr::Start, START, |ui| { hit = choices(ui, all); if let Some(f) = foot { footer(ui, tr(f)) } }); });
        l.item(ui, "end", |ui| ui.gap_h(32.0));
    });
    if hit.is_some() { st.back() }
    hit
}
fn pick(st: &mut State, ui: &mut Ui, p: Pick, list: &Var<ListState>) {
    let title = p.title();
    let one = |w: &Way, about: String, on: bool| Choice { name: tr(w.name).into(), about: Some(about), on, enabled: true };
    match p {
        Pick::Quality => {
            let on = now("audio_quality", 3, QUALITIES.iter());
            let all: Vec<Choice> = QUALITIES.iter().enumerate().rev().map(|(i, w)| { let a = w.about.unwrap(); one(w, trf(s::QUALITY_HOURLY, &[&a.0, &a.1]), i == on) }).collect();
            if let Some(i) = choice_page(st, ui, list, title, &all, None) { cfg::set("audio_quality", QUALITIES[3 - i].kept) }
        }
        Pick::DownloadQuality => {
            let on = now("download_quality", 2, DOWNLOAD_QUALITIES.iter());
            let all: Vec<Choice> = DOWNLOAD_QUALITIES.iter().enumerate().rev().map(|(i, w)| { let a = w.about.unwrap(); one(w, trf(s::QUALITY_PER_TRACK, &[&a.0, &a.1]), i == on) }).collect();
            if let Some(i) = choice_page(st, ui, list, title, &all, Some(s::DOWNLOAD_QUALITY_DIALOG_SUBTITLE)) { cfg::set("download_quality", DOWNLOAD_QUALITIES[2 - i].kept) }
        }
        Pick::Automix => {
            let on = now("automix_performance", 1, AUTOMIX.iter().map(|a| &a.0));
            let all: Vec<Choice> = AUTOMIX.iter().enumerate().map(|(i, w)| one(&w.0, tr(w.1).into(), i == on)).collect();
            if let Some(i) = choice_page(st, ui, list, title, &all, Some(s::AUTOMIX_PERFORMANCE_WARNING)) { cfg::set("automix_performance", AUTOMIX[i].0.kept) }
        }
        Pick::Font => {
            let on = now("app_font", 0, FONTS.iter().map(|a| &a.0));
            let all: Vec<Choice> = FONTS.iter().enumerate().map(|(i, w)| one(&w.0, tr(w.1).into(), i == on)).collect();
            if let Some(i) = choice_page(st, ui, list, title, &all, Some(s::FONT_FOOTER)) { cfg::set("app_font", FONTS[i].0.kept) }
        }
        Pick::Language => {
            let tag = cfg::text("app_language", "");
            let on = LANGUAGES.iter().position(|l| l.0 == tag).unwrap_or(0);
            let all: Vec<Choice> = LANGUAGES.iter().enumerate().map(|(i, l)| Choice { name: l.1.into(), about: None, on: i == on, enabled: true }).collect();
            if let Some(i) = choice_page(st, ui, list, title, &all, None) { cfg::set("app_language", LANGUAGES[i].0); choose(LANGUAGES[i].0) }
        }
    }
}

// ---- The equaliser ----

const PRESETS: [(Str, [f32; 7]); 16] = [
    (s::EQ_PRESET_FLAT, [0.0; 7]), (s::EQ_PRESET_ACOUSTIC, [3.0, 1.5, 0.0, 1.5, 2.5, 2.0, 1.0]), (s::EQ_PRESET_BASS_BOOST, [6.0, 4.0, 1.5, 0.0, 0.0, 0.0, 0.0]),
    (s::EQ_PRESET_BASS_CUT, [-6.0, -4.0, -1.5, 0.0, 0.0, 0.0, 0.0]), (s::EQ_PRESET_VOCAL, [-3.0, -1.5, 1.0, 3.5, 3.0, 1.0, -1.0]), (s::EQ_PRESET_TREBLE_BOOST, [0.0, 0.0, 0.0, 0.0, 1.5, 3.5, 5.0]),
    (s::EQ_PRESET_TREBLE_CUT, [0.0, 0.0, 0.0, 0.0, -1.5, -3.5, -5.0]), (s::EQ_PRESET_LOUDNESS, [6.0, 3.5, 0.0, -1.5, -1.0, 2.0, 5.0]), (s::EQ_PRESET_SPOKEN_WORD, [-5.0, -2.5, 1.5, 4.0, 3.5, 1.5, -2.0]),
    (s::EQ_PRESET_ELECTRONIC, [5.0, 3.0, -1.0, 0.0, 1.0, 3.0, 4.0]), (s::EQ_PRESET_ROCK, [4.0, 2.5, -1.0, -1.5, 1.0, 3.0, 3.5]), (s::EQ_PRESET_HIP_HOP, [6.0, 4.0, 0.5, -1.0, 0.5, 2.0, 2.5]),
    (s::EQ_PRESET_JAZZ, [3.0, 1.5, 0.0, 1.0, 1.5, 2.0, 2.5]), (s::EQ_PRESET_CLASSICAL, [3.0, 2.0, 0.0, 0.0, 1.0, 2.5, 3.0]), (s::EQ_PRESET_SMALL_SPEAKERS, [5.0, 4.0, 2.0, 0.5, 0.0, -1.0, -2.0]),
    (s::EQ_PRESET_LATE_NIGHT, [3.0, 1.0, 0.0, 1.5, 1.0, -1.0, -3.0]),
];
fn bands() -> [f32; 7] {
    let mut out = [0.0; 7];
    for (o, v) in out.iter_mut().zip(cfg::text("equalizer_bands", "").split(',').filter_map(|v| v.trim().parse::<f32>().ok())) { *o = v.clamp(-RANGE_DB, RANGE_DB) }
    out
}
fn set_bands(b: &[f32; 7]) { cfg::set("equalizer_bands", &b.map(|v| format!("{v:?}")).join(",")) }
fn preset(b: &[f32; 7]) -> Option<usize> { PRESETS.iter().position(|p| p.1.iter().zip(b).all(|(a, b)| (a - b).abs() < 0.05)) }
fn presets(st: &mut State, ui: &mut Ui, list: &Var<ListState>) {
    let on = preset(&bands());
    let mut all: Vec<Choice> = PRESETS.iter().enumerate().map(|(i, p)| Choice { name: tr(p.0).into(), about: None, on: on == Some(i), enabled: true }).collect();
    if on.is_none() { all.push(Choice { name: tr(s::EQ_PRESET_CUSTOM).into(), about: None, on: true, enabled: false }) }
    if let Some(i) = choice_page(st, ui, list, s::EQUALIZER_PRESET, &all, None) { set_bands(&PRESETS[i].1) }
}
fn equalizer(st: &mut State, ui: &mut Ui, list: &Var<ListState>) {
    let (top, bottom) = st.edges();
    let on = cfg::is("equalizer_enabled", "true");
    let manual = cfg::is("equalizer_mode", "MANUAL");
    let seen = ui.anim(if on { 1.0 } else { 0.38 }, tween(220.0));
    ui.list(m().fill(), list, col().pad(top, bottom), |ui, l| {
        l.item(ui, "title", |ui| page_title(ui, tr(s::EQUALIZER)));
        l.item(ui, "on", |ui| {
            let row = Row::new(&SF_TUNE, tr(s::EQUALIZER)).switch(on, move |_, _| cfg::set("equalizer_enabled", if on { "false" } else { "true" }));
            group(st, ui, vec![(true, row)], None, 0.0, Some(tr(s::EQUALIZER_FOOTER)));
        });
        l.item(ui, "mode", |ui| { ui.col(m().fill_w().alpha(seen), Arr::Start, START, |ui| {
            ui.gap_h(18.0);
            let wide = crate::home::room(ui) - 2.0 * INSET;
            ui.stack(m().pad2(INSET, 0.0), Al::TL, |ui| if let Some(i) = segments(ui, m(), wide, &[tr(s::EQUALIZER_DYNAMIC), tr(s::EQUALIZER_MANUAL)], manual as usize, on, &[]) { cfg::set("equalizer_mode", ["DYNAMIC", "MANUAL"][i]) });
        }); });
        if manual {
            l.item(ui, "preset", |ui| { ui.stack(m().fill_w().alpha(seen), Al::TL, |ui| {
                let mut row = Row::new(&SF_GRAPHIC_EQ, tr(s::EQUALIZER_PRESET)).value(tr(preset(&bands()).map_or(s::EQ_PRESET_CUSTOM, |i| PRESETS[i].0))).open(Set::Presets);
                row.enabled = on;
                group(st, ui, vec![(true, row)], None, 26.0, None);
            }); });
            l.item(ui, "bands", |ui| { ui.col(m().fill_w().alpha(seen), Arr::Start, START, |ui| {
                header(ui, Some(tr(s::EQUALIZER_BANDS)), 0.0);
                boxed(ui, |ui| {
                    faders(ui, on);
                    rule(ui, TEXT_AT);
                    let t = ui.theme;
                    let c = ui.click_if(on);
                    ui.stack(m().fill_w().tap(&c).pad2(0.0, 15.0), Al::C, |ui| { ui.text(m(), tr(s::EQUALIZER_RESET), t.t.body_large.c(t.primary)); });
                    if c.clicked { set_bands(&PRESETS[0].1) }
                });
                footer(ui, tr(s::EQUALIZER_BANDS_FOOTER));
            }); });
        } else {
            l.item(ui, "tone", |ui| { ui.col(m().fill_w().alpha(seen), Arr::Start, START, |ui| tone(ui, on)); });
        }
        l.item(ui, "balance", |ui| { ui.col(m().fill_w().alpha(seen), Arr::Start, START, |ui| {
            header(ui, Some(tr(s::EQUALIZER_BALANCE)), 0.0);
            boxed(ui, |ui| balance(ui, on));
            footer(ui, tr(s::EQUALIZER_BALANCE_FOOTER));
        }); });
        l.item(ui, "system", |ui| {
            let row = Row::new(&SF_GRAPHIC_EQ, tr(s::SYSTEM_EQUALIZER)).about(tr(s::SYSTEM_EQUALIZER_SUBTITLE)).go(|st, _| {
                let ok = cfg!(windows) && std::process::Command::new("control").arg("mmsys.cpl,,0").spawn().is_ok();
                if !ok { st.notify(tr(s::NO_EQUALIZER)) }
            });
            group(st, ui, vec![(true, row)], None, 26.0, Some(tr(s::SYSTEM_EQUALIZER_FOOTER)));
        });
        l.item(ui, "end", |ui| ui.gap_h(32.0));
    });
}
/// Something moved by pressing anywhere on it: gives where, in pixels from its corner, and how big it is.
fn held(ui: &mut Ui, id: u64, on: bool) -> Option<((f32, f32), (f32, f32))> {
    let g = ui.drag_on(id);
    if !on || !g.on { return None }
    let b = ui.rect(id)?;
    Some(((g.at.0 - b.0, g.at.1 - b.1), (b.w(), b.h())))
}
fn tone(ui: &mut Ui, on: bool) {
    const PUCK: f32 = 19.0;
    let t = ui.theme;
    let step = |k: &str| (cfg::num(k, 0.0) as i32).clamp(-TONE_STEPS, TONE_STEPS);
    let (mut x, mut y) = (step("equalizer_tone_x"), step("equalizer_tone_y"));
    let focused = cfg::is("equalizer_focused", "true");
    header(ui, Some(tr(s::EQUALIZER_TONE)), 0.0);
    boxed(ui, |ui| {
        let id = ui.id();
        let n = (TONE_STEPS * 2) as f32;
        if let Some((at, size)) = held(ui, id, on) {
            let edge = PUCK * ui.dp;
            let part = |v: f32, all: f32| (((v - edge) / (all - 2.0 * edge).max(1.0)).clamp(0.0, 1.0) * n).round() as i32;
            (x, y) = (part(at.0, size.0) - TONE_STEPS, TONE_STEPS - part(at.1, size.1));
            cfg::set("equalizer_tone_x", &x.to_string());
            cfg::set("equalizer_tone_y", &y.to_string());
        }
        let (px, py) = (ui.anim(x as f32, spring(0.75, 10_000.0)), ui.anim(y as f32, spring(0.75, 10_000.0)));
        let (dot, puck) = (t.on_surface_variant, t.background);
        ui.space(m().fill_w().pad2(INSET, 18.0).h(230.0).place(id).hit(id, hit::GRAB).draw(move |d| {
            let edge = PUCK * d.dp;
            let (w, h) = (d.w - 2.0 * edge, d.h - 2.0 * edge);
            for c in 0..=TONE_STEPS * 2 { for row in 0..=TONE_STEPS * 2 {
                let axis = c == TONE_STEPS || row == TONE_STEPS;
                d.circle(edge + w * c as f32 / n, edge + h * row as f32 / n, 2.5 * d.dp, dot.a(if axis { 0.55 } else { 0.3 }));
            } }
            let at = (edge + w * (px + TONE_STEPS as f32) / n, edge + h * (TONE_STEPS as f32 - py) / n);
            for ring in [3.0, 2.0, 1.0] { d.circle(at.0, at.1 + ring, edge + ring * 2.0, BLACK.a(0.16 / ring)) }
            d.circle(at.0, at.1, edge, puck);
        }));
        ui.row(m().fill_w().pad4(0.0, 0.0, 0.0, 14.0), Arr::Center, MID, |ui| {
            let say = |v: i32| if v > 0 { format!("+{v}") } else { v.to_string() };
            ui.icon_sized(&SF_WAVES, 20.0, t.on_background);
            ui.gap_w(8.0);
            ui.text(m(), say(x), t.t.body_large.c(t.on_background));
            ui.gap_w(22.0);
            ui.icon_sized(&SF_SHOW_CHART, 20.0, t.on_background);
            ui.gap_w(8.0);
            ui.text(m(), say(y), t.t.body_large.c(t.on_background));
        });
        for (name, tick, value) in [(s::EQUALIZER_BROAD, !focused, "false"), (s::EQUALIZER_FOCUSED, focused, "true")] { ui.key(value, |ui| {
            rule(ui, TEXT_AT);
            let c = ui.click_if(on);
            ui.row(m().fill_w().tap(&c).pad2(INSET, 15.0), Arr::Start, MID, |ui| {
                ui.text(m().weight(1.0), tr(name), t.t.body_large.c(t.on_background));
                if tick { ui.icon_sized(&SF_CHECK, 22.0, t.primary) }
            });
            if c.clicked { cfg::set("equalizer_focused", value) }
        }) }
    });
    footer(ui, tr(if focused { s::EQUALIZER_FOCUSED_FOOTER } else { s::EQUALIZER_BROAD_FOOTER }));
}
const KNOB: f32 = 10.0;
fn gain(v: f32) -> String {
    let n = if (v - v.round()).abs() < 0.05 { format!("{}", v.round() as i32) } else { format!("{v:.1}") };
    if v.abs() < 0.05 { "0".into() } else if v > 0.0 { format!("+{n}") } else { n }
}
fn hertz(v: f32) -> String { if v < 1000.0 { format!("{}", v as i32) } else if v % 1000.0 == 0.0 { format!("{}k", (v / 1000.0) as i32) } else { format!("{:.1}k", v / 1000.0) } }
fn faders(ui: &mut Ui, on: bool) {
    let t = ui.theme;
    let mut all = bands();
    let mut moved = false;
    ui.row(m().fill_w().pad2(INSET - 4.0, 14.0), Arr::Between, START, |ui| for (i, hz) in BANDS_HZ.into_iter().enumerate() { ui.key(i, |ui| {
        let id = ui.id();
        if let Some((at, size)) = held(ui, id, on) {
            let edge = KNOB * ui.dp;
            let raw = (1.0 - ((at.1 - edge) / (size.1 - 2.0 * edge).max(1.0)).clamp(0.0, 1.0) * 2.0) * RANGE_DB;
            let to = if raw.abs() < 0.6 { 0.0 } else { (raw * 2.0).round() / 2.0 };
            if (to - all[i]).abs() > 0.001 { all[i] = to; moved = true }
        }
        let v = all[i];
        ui.col(m().weight(1.0), Arr::Start, MID, |ui| {
            ui.text(m(), gain(v), t.t.label_small.no_wrap().c(if v.abs() < 0.05 { t.on_surface_variant } else { t.primary }));
            ui.gap_h(8.0);
            let (line, ink, knob) = (t.outline, t.primary, t.background);
            ui.space(m().size2(34.0, 150.0).place(id).hit(id, hit::GRAB).draw(move |d| {
                let (edge, thick, x) = (KNOB * d.dp, 5.0 * d.dp, d.w / 2.0);
                let room = d.h - 2.0 * edge;
                let (mid, y) = (edge + room / 2.0, edge + room * (1.0 - (v / RANGE_DB + 1.0) / 2.0));
                let bar = |from: f32, to: f32, c: Color| d.round(sk::Rect::new(x - thick / 2.0, from, x + thick / 2.0, to), thick / 2.0, c);
                bar(edge, edge + room, line);
                if v.abs() > 0.05 { bar(mid.min(y), mid.max(y), ink) }
                d.line((x - thick, mid), (x + thick, mid), 1.0, false, line.a(0.9));
                d.circle(x, y + 1.5, edge + 1.5, BLACK.a(0.18));
                d.circle(x, y, edge, knob);
            }));
            ui.gap_h(8.0);
            ui.text(m(), hertz(hz), t.t.label_small.no_wrap().c(t.on_surface_variant));
        });
    }) });
    if moved { set_bands(&all) }
}
fn balance(ui: &mut Ui, on: bool) {
    let t = ui.theme;
    let mut v = cfg::num("equalizer_balance", 0.0).clamp(-1.0, 1.0);
    let id = ui.id();
    if let Some((at, size)) = held(ui, id, on) {
        let edge = KNOB * ui.dp;
        let raw = ((at.0 - edge) / (size.0 - 2.0 * edge).max(1.0)).clamp(0.0, 1.0) * 2.0 - 1.0;
        let to = if raw.abs() < 0.04 { 0.0 } else { raw };
        if (to - v).abs() > 0.004 { v = to; cfg::set("equalizer_balance", &format!("{v:?}")) }
    }
    ui.col(m().fill_w().pad2(INSET, 14.0), Arr::Start, START, |ui| {
        ui.row(m().fill_w(), Arr::Start, MID, |ui| {
            ui.text(m(), tr(s::EQUALIZER_BALANCE_LEFT), t.t.body_large.c(t.on_background));
            ui.text(m().weight(1.0), format!("{v:.2}"), t.t.body_large.center().c(t.on_surface_variant));
            ui.text(m(), tr(s::EQUALIZER_BALANCE_RIGHT), t.t.body_large.c(t.on_background));
        });
        ui.gap_h(10.0);
        let (line, ink, knob) = (t.outline, t.primary, t.background);
        ui.space(m().fill_w().h(KNOB * 2.0 + 8.0).place(id).hit(id, hit::GRAB).draw(move |d| {
            let (edge, thick, y) = (KNOB * d.dp, 5.0 * d.dp, d.h / 2.0);
            let room = d.w - 2.0 * edge;
            let (mid, x) = (edge + room / 2.0, edge + room * (v + 1.0) / 2.0);
            let bar = |from: f32, to: f32, c: Color| d.round(sk::Rect::new(from, y - thick / 2.0, to, y + thick / 2.0), thick / 2.0, c);
            bar(edge, edge + room, line);
            if v.abs() > 0.004 { bar(mid.min(x), mid.max(x), ink) }
            d.circle(x, y + 1.5, edge + 1.5, BLACK.a(0.18));
            d.circle(x, y, edge, knob);
        }));
    });
}
impl State {
    pub fn open_settings(&mut self) {
        self.close_player();
        if !self.in_settings() { self.settings_find = Var::default(); self.open(What::Settings(Set::Main)); }
    }
    /// Whether the page shown is Settings, or was opened from it.
    pub fn in_settings(&self) -> bool { self.pages.iter().any(|p| matches!(p.what, What::Settings(_))) }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn gains_and_bands_read_as_they_should() {
        assert_eq!([gain(0.0), gain(3.0), gain(-1.5), gain(0.5)], ["0", "+3", "-1.5", "+0.5"]);
        assert_eq!([hertz(60.0), hertz(1000.0), hertz(2500.0)], ["60", "1k", "2.5k"]);
        assert_eq!((preset(&PRESETS[4].1), preset(&[1.0; 7])), (Some(4), None));
    }
}
