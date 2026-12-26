//! The sources music is played from: what is kept of them, and the page that arranges them.
use bcore::Held as _;
use crate::asks::Ask;
use crate::cfg;
use crate::icons::*;
use crate::settings::{footer, header, boxed, page_title, rule, switch, GAP, ICON, INSET, TEXT_AT};
use crate::state::State;
use crate::strings::*;
use bcore::sources::{self, Ceiling, Config, Kind};
use bcore::Res;
use kit::*;
use std::collections::{HashMap, HashSet};
use std::sync::Mutex;

const KEPT: &str = "source_configs";
const PINNED: &str = "original_versions";

// ---- What is kept ----

pub fn all() -> Vec<Config> { sources::read(cfg::get(KEPT).as_deref(), cfg::text("source_jiosaavn_enabled", "true") == "true") }
pub fn keep(all: Vec<Config>) { cfg::set_json(KEPT, &sources::in_order(all)); tell() }
fn pinned() -> HashSet<String> { cfg::json(PINNED).unwrap_or_default() }
/// Whether a song is to be played as YouTube has it.
pub fn is_pinned(id: &str) -> bool { pinned().contains(id) }
pub fn pin(id: &str, on: bool) {
    let mut p = pinned();
    if if on { p.insert(id.into()) } else { p.remove(id) } { cfg::set_json(PINNED, &p.into_iter().collect::<Vec<_>>()); tell() }
}
/// Tells the sources what the settings are, when they are others than before.
pub fn tell() {
    static TOLD: Mutex<Option<[Option<String>; 5]>> = Mutex::new(None);
    let mut told = TOLD.held();
    let now = [KEPT, PINNED, "audio_quality", "dolby_atmos", "source_jiosaavn_enabled"].map(cfg::get);
    if told.as_ref() == Some(&now) { return }
    sources::set(sources::Setup {
        sources: all(), ceiling: Ceiling::named(&cfg::text("audio_quality", "LOSSLESS")), atmos: cfg::DOLBY_ATMOS.on(), version: env!("BITCHORD_VERSION"), originals: pinned(),
    });
    *told = Some(now);
}
/// To be called once, before anything is played.
pub fn begin() {
    sources::on_learned(|id, allowed| {
        let mut v = all();
        for c in &mut v { if c.id == id { c.allow_downloads = allowed } }
        cfg::set_json(KEPT, &v);
    });
    tell();
}

// ---- The page ----

/// A row being carried to another place. Rows are not all as high as each other.
struct Carried { id: String, from: usize, moved: f32, shift: f32, high: HashMap<String, f32>, order: Vec<String> }
#[derive(Default)]
pub struct Sources {
    /// What each server last said, and which were asked when.
    health: HashMap<String, Res<String>>,
    asked: Option<(u64, Vec<(String, String)>)>,
    carried: Option<Carried>,
    /// The one being set up.
    pub editing: Option<Config>,
}
impl State {
    fn edit_source(&mut self, c: Config) { let url = c.base_url.clone(); self.sources.editing = Some(c); self.ask_with(Ask::Source, &url) }
    fn ask_how_they_are(&mut self, visit: u64, all: &[Config]) {
        let mine: Vec<(String, String)> = all.iter().filter(|c| c.kind.needs_server()).map(|c| (c.id.clone(), c.base_url.clone())).collect();
        let s = &mut self.sources;
        if s.asked.as_ref().is_some_and(|a| a.0 == visit && a.1.len() == mine.len() && mine.iter().all(|m| a.1.contains(m))) { return }
        if s.asked.as_ref().is_none_or(|a| a.0 != visit) { s.health.clear() }
        s.asked = Some((visit, mine));
        for c in all.iter().filter(|c| c.kind.needs_server() && c.complete()).cloned() {
            let id = c.id.clone();
            self.tasks.run(move || sources::check(&c), move |st, r| if st.sources.asked.as_ref().is_some_and(|a| a.0 == visit) { st.sources.health.insert(id, r); });
        }
    }
}
pub fn save(c: Config) {
    let mut v = all();
    let at = v.iter().position(|x| x.id == c.id);
    v.retain(|x| x.id != c.id && !(c.kind == Kind::Module && x.kind == Kind::Module));
    v.insert(at.unwrap_or(v.len()).min(v.len()), c);
    keep(v);
}
pub fn remove(id: &str) { let mut v = all(); v.retain(|c| c.id != id || !c.kind.mine()); keep(v) }

enum Did { Edit(Config), Turn(String, bool), Add }
pub fn page(st: &mut State, ui: &mut Ui, list: &Var<ListState>) {
    let visit = ui.remember(bcore::text::random).get();
    let all = all();
    st.ask_how_they_are(visit, &all);
    let (top, bottom) = st.edges();
    let ceiling = sources::ceiling();
    let mut did = None;
    ui.list(m().fill(), list, col().pad(top, bottom), |ui, l| {
        l.item(ui, "title", |ui| page_title(ui, tr(s::SOURCE)));
        l.item(ui, "all", |ui| { ui.col(m().fill_w(), Arr::Start, START, |ui| {
            header(ui, Some(tr(s::SOURCES_ORDER_HEADER)), 0.0);
            boxed(ui, |ui| {
                let (mine, fixed): (Vec<&Config>, Vec<&Config>) = all.iter().partition(|c| c.kind.mine());
                if let [one] = mine[..] { row(ui, 1, one, &st.sources, ceiling, None, &mut did); rule(ui, TEXT_AT) } else { arranged(ui, &mine, &mut st.sources, ceiling, &mut did) }
                for (i, c) in fixed.iter().enumerate() {
                    if i > 0 { rule(ui, TEXT_AT) }
                    row(ui, mine.len() + i + 1, c, &st.sources, ceiling, None, &mut did);
                }
                rule(ui, TEXT_AT);
                if add(ui) { did = Some(Did::Add) }
            });
            let more = if ceiling != Ceiling::Lossless { Some(s::SOURCES_QUALITY_CAPPED) } else { (!all.iter().any(|c| c.enabled && c.complete() && c.kind.lossless())).then_some(s::SOURCES_NO_LOSSLESS) };
            footer(ui, &format!("{}{}", tr(s::SOURCES_ORDER_FOOTER), more.map_or(String::new(), |m| format!("\n\n{}", tr(m)))));
            ui.gap_h(32.0);
        }); });
    });
    match did {
        Some(Did::Edit(c)) => st.edit_source(c),
        Some(Did::Add) => st.edit_source(Config::new(&uuid(), Kind::Addon)),
        Some(Did::Turn(id, on)) => { let mut v = all; for c in &mut v { if c.id == id && c.kind != Kind::YouTube { c.enabled = on } } keep(v); ui.animate() }
        None => {}
    }
}
/// The listener's own sources, which can be dragged into another order.
fn arranged(ui: &mut Ui, mine: &[&Config], s: &mut Sources, ceiling: Ceiling, did: &mut Option<Did>) {
    const FAR: f32 = 0.6;
    let order: Vec<String> = s.carried.as_ref().map(|c| c.order.clone()).filter(|o| o.len() == mine.len()).unwrap_or_else(|| mine.iter().map(|c| c.id.clone()).collect());
    let (mut started, mut by, mut ended) = (None, None, false);
    let mut high = HashMap::new();
    for (i, id) in order.iter().enumerate() { ui.key(id, |ui| {
        let Some(c) = mine.iter().find(|c| c.id == *id) else { return };
        let held = s.carried.as_ref().filter(|h| h.id == *id).map(|h| h.moved - h.shift);
        let (all, grip) = (ui.id(), ui.id());
        let g = ui.drag_on(grip);
        if g.started { started = Some((id.clone(), i)) }
        if g.on { by = Some(g.dy) }
        if g.ended { ended = true }
        high.insert(id.clone(), ui.rect(all).map_or(0.0, |b| b.h()));
        ui.col(m().fill_w().z(if held.is_some() { 1.0 } else { 0.0 }).place(all).layer(Layer::shift(0.0, held.unwrap_or(0.0))), Arr::Start, START, |ui| {
            row(ui, i + 1, c, s, ceiling, Some(grip), did);
            rule(ui, TEXT_AT);
        });
    }) }
    if let Some((id, from)) = started { s.carried = Some(Carried { id, from, moved: 0.0, shift: 0.0, high, order }) }
    if let (Some(c), Some(dy)) = (&mut s.carried, by) {
        let others: Vec<f32> = c.order.iter().filter(|o| **o != c.id).map(|o| c.high[o]).collect();
        let up: f32 = others.iter().take(c.from).sum();
        let down: f32 = others.iter().skip(c.from).sum();
        c.moved = (c.moved + dy).clamp(-up, down);
        while let Some(at) = c.order.iter().position(|o| *o == c.id) {
            let off = c.moved - c.shift;
            let below = c.order.get(at + 1).map(|o| c.high[o]).filter(|h| *h > 0.0);
            let above = at.checked_sub(1).map(|a| c.high[&c.order[a]]).filter(|h| *h > 0.0);
            match (below, above) {
                (Some(h), _) if off > h * FAR => { c.order.swap(at, at + 1); c.shift += h }
                (_, Some(h)) if off < -h * FAR => { c.order.swap(at, at - 1); c.shift -= h }
                _ => break,
            }
        }
        ui.animate();
    }
    if ended { if let Some(c) = s.carried.take() {
        let mut v = all();
        v.sort_by_key(|x| (x.kind.rank(), c.order.iter().position(|o| *o == x.id)));
        keep(v);
        ui.animate();
    } }
}
fn status(c: &Config, said: Option<&Res<String>>) -> String {
    let labels = c.kind.labels().iter().take(3).copied().collect::<Vec<_>>().join(" · ");
    match said {
        _ if !c.complete() => tr(s::SOURCE_SETUP_REQUIRED).into(),
        _ if c.kind == Kind::JioSaavn => tr(s::JIOSAAVN_MISMATCH_WARNING).into(),
        _ if !c.kind.needs_server() => labels,
        None => tr(s::CHECKING).into(),
        Some(Ok(v)) if v.trim().is_empty() => labels,
        Some(Ok(v)) => format!("{v} · {labels}"),
        Some(Err(e)) => trf(s::SOURCE_UNREACHABLE, &[e]),
    }
}
fn row(ui: &mut Ui, place: usize, c: &Config, all: &Sources, ceiling: Ceiling, grip: Option<u64>, did: &mut Option<Did>) { ui.key(&c.id, |ui| {
    let t = ui.theme;
    let soft = t.on_surface_variant;
    let said = all.health.get(&c.id);
    let skipped = c.enabled && !ceiling.permits(c.kind);
    let dim = if !c.enabled || skipped { 0.4 } else { 1.0 };
    let k = ui.click_if(c.kind.needs_server());
    ui.row(m().fill_w().tap(&k).min_h(60.0).pad2(INSET, 10.0), Arr::Start, MID, |ui| {
        ui.text(m().w(18.0).alpha(dim), place.to_string(), t.t.body_large.c(soft));
        ui.gap_w(6.0);
        let icon = match c.kind { Kind::JioSaavn => &SF_GRAPHIC_EQ, Kind::YouTube => &SF_PLAY_CIRCLE, _ => &SF_EXTENSION };
        ui.icon(m().size(ICON).alpha(dim), icon, t.on_background);
        ui.gap_w(GAP);
        ui.col(m().weight(1.0).alpha(dim), Arr::Start, START, |ui| {
            ui.text(m(), c.name(), t.t.body_large.one().c(t.on_background));
            let said_so = if skipped { trf(s::SOURCE_SKIPPED_BY_QUALITY, &[&tr(s::AUDIO_QUALITY), &tr(crate::settings::quality_name())]) } else { status(c, said) };
            ui.text(m(), said_so, t.t.body_medium.c(if said.is_some_and(|r| r.is_err()) && !skipped { t.error } else { soft }));
            if c.kind == Kind::Addon && c.complete() {
                ui.row(m().pad4(0.0, 2.0, 0.0, 0.0), Arr::Start, MID, |ui| {
                    ui.icon_sized(if c.allow_downloads { &SF_DOWNLOAD } else { &SF_FILE_DOWNLOAD_OFF }, 14.0, soft);
                    ui.gap_w(4.0);
                    ui.text(m(), tr(if c.allow_downloads { s::SOURCE_DOWNLOADS_ON } else { s::SOURCE_DOWNLOADS_OFF }), t.t.body_small.one().c(soft));
                });
            }
        });
        ui.gap_w(8.0);
        if c.kind == Kind::YouTube { ui.text(m(), tr(s::ALWAYS_ON), t.t.body_medium.c(soft)); }
        else if switch(ui, c.enabled, true) { *did = Some(Did::Turn(c.id.clone(), !c.enabled)) }
        if let Some(g) = grip {
            ui.gap_w(4.0);
            ui.icon(m().size(20.0).hit(g, hit::DRAG), &SF_DRAG_HANDLE, t.on_surface.a(0.35));
        }
    });
    if k.clicked && did.is_none() { *did = Some(Did::Edit(c.clone())) }
}) }
fn add(ui: &mut Ui) -> bool {
    let t = ui.theme;
    let c = ui.click();
    ui.row(m().fill_w().tap(&c).min_h(60.0).pad2(INSET, 10.0), Arr::Start, MID, |ui| {
        ui.gap_w(24.0);
        ui.icon_sized(&SF_ADD, ICON, t.primary);
        ui.gap_w(GAP);
        ui.col(m().weight(1.0), Arr::Start, START, |ui| {
            ui.text(m(), tr(s::ADD_ADDON), t.t.body_large.c(t.primary));
            ui.text(m(), tr(s::ADD_ADDON_DETAIL), t.t.body_medium.clip(2).c(t.on_surface_variant));
        });
    });
    c.clicked
}
/// Finds out what is at an address, and gives the source with that in it, and what to say of it.
pub fn identified(c: &Config, url: &str) -> Res<(Config, String)> {
    use bcore::sources::addon::{identify, Is};
    Ok(match identify(url)? {
        Is::Addon { name, base, downloads } => (Config { kind: Kind::Addon, base_url: base, label: name.clone(), allow_downloads: downloads, ..c.clone() }, name),
        Is::Modules { count, url: at } => (Config { kind: Kind::Module, base_url: if at.trim().is_empty() { url.trim().into() } else { at }, ..c.clone() }, format!("{count} modules")),
        Is::Unknown(why) => return Err(why),
    })
}
/// A source from its address alone, ready to be kept, and what it calls itself.
pub fn added(url: &str) -> Res<(Config, String)> { identified(&Config::new(&uuid(), Kind::Addon), url) }
fn uuid() -> String { [8, 4, 4, 4, 12].map(|n| bcore::text::random_name(n, "0123456789abcdef")).join("-") }
