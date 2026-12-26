//! What Settings asks in the middle of the window: lists to order and tick, a language, an address.
use crate::cfg;
use crate::icons::*;
use crate::parts::*;
use crate::state::*;
use crate::strings::*;
use bcore::lyrics::Source;
use bcore::model::*;
use bcore::party::{self, Server};
use kit::*;

const WIDTH: f32 = 270.0;
const SHAPE: Shape = r(14.0);

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Ask {
    LyricsSources, Home, Language, SpotifyCookie, Signatures, Licenses, ListenBrainz, Lastfm, Resonance, DiscordToken, DiscordStatus, DiscordActivity, DiscordName, Update, PartyServer, Source, ConnectName,
    /// Which of the two buttons under a card.
    DiscordButton(usize),
}
pub const DISCORD_BUTTON_KEYS: [&str; 2] = ["discord_button_1_text", "discord_button_2_text"];
/// A row being carried to another place in its list.
struct Carried { key: String, from: usize, moved: f32, high: f32, order: Vec<String> }
pub struct Asked {
    id: u64,
    what: Ask,
    list: Var<ListState>,
    fields: Vec<Var<Edit>>,
    /// What came of trying it, and whether that was good.
    said: Option<(String, bool)>,
    busy: bool,
    done: bool,
    carried: Option<Carried>,
}
impl State {
    pub fn ask(&mut self, what: Ask) {
        let kept = match what { Ask::Language => vec![""], Ask::SpotifyCookie => vec!["spotify_sp_dc"], Ask::Signatures => vec!["signature_api_url"], Ask::PartyServer => vec!["listen_together_server"], Ask::ConnectName => vec!["connect_name"], Ask::ListenBrainz => vec!["listenbrainz_token"],
            Ask::Lastfm if bcore::scrobble::Key::built_in().is_some() => vec!["lastfm_username", ""], Ask::Lastfm => vec!["lastfm_api_key", "lastfm_api_secret", "lastfm_username", ""],
            Ask::Resonance => vec!["resonance_server", "resonance_username", "resonance_api_key"], Ask::DiscordToken => vec![""], Ask::DiscordName => vec!["discord_activity_name"],
            Ask::DiscordButton(i) => vec![DISCORD_BUTTON_KEYS[i]], _ => vec![],
        };
        let fields = kept.into_iter().map(|k| { let mut e = Edit::default(); if !k.is_empty() { e.set(&cfg::text(k, "")) } Var::new(e) }).collect();
        self.asked = Some(Asked { id: bcore::text::random(), what, list: Var::default(), fields, said: None, busy: false, done: false, carried: None });
    }
    /// The same, with something in its field already.
    pub fn ask_with(&mut self, what: Ask, text: &str) {
        self.ask(what);
        let mut e = Edit::default();
        e.set(text);
        if let Some(a) = &mut self.asked { a.fields = vec![Var::new(e)] }
    }
    /// Away from what is asked. False when nothing is.
    pub fn ask_back(&mut self) -> bool {
        let Some(a) = &self.asked else { return false };
        if !a.busy { self.asked = None }
        true
    }
}

pub fn asks(st: &mut State, ui: &mut Ui) {
    let Some(mut a) = st.asked.take() else { return };
    ui.key(a.id, |ui| {
        // The two lists are a little wider than the rest.
        let wide = matches!(a.what, Ask::LyricsSources | Ask::Home).then(|| ((ui.w / ui.dp - 40.0).min(320.0) * 0.88).max(WIDTH));
        let back = alert(ui, wide, |ui| match a.what {
            Ask::LyricsSources => sources(ui, &mut a),
            Ask::Home => home(st, ui, &mut a),
            Ask::Language => language(ui, &mut a),
            Ask::SpotifyCookie => cookie(ui, &mut a),
            Ask::Signatures => signatures(st, ui, &mut a),
            Ask::PartyServer => party_server(st, ui, &mut a),
            Ask::ConnectName => connect_name(ui, &mut a),
            Ask::Source => source(st, ui, &mut a),
            Ask::Licenses => licenses(ui, &mut a),
            Ask::ListenBrainz => listenbrainz(ui, &mut a),
            Ask::Lastfm => lastfm(st, ui, &mut a),
            Ask::Resonance => resonance(st, ui, &mut a),
            Ask::DiscordToken => discord_token(st, ui, &mut a),
            Ask::DiscordStatus => discord_status(ui, &mut a),
            Ask::DiscordActivity => discord_activity(ui, &mut a),
            Ask::DiscordName => discord_name(ui, &mut a),
            Ask::Update => update(st, ui, &mut a),
            Ask::DiscordButton(i) => discord_button(ui, &mut a, i),
        });
        if back && !a.busy { a.done = true }
    });
    if a.done { ui.focus = 0; ui.animate() } else if st.asked.is_none() { st.asked = Some(a) }
}

// ---- What they are made of ----

/// A small window in the middle of everything. True when what is around it was clicked.
#[track_caller]
pub fn alert(ui: &mut Ui, wide: Option<f32>, f: impl FnOnce(&mut Ui)) -> bool {
    let t = ui.theme;
    let back = ui.click();
    ui.stack(m().fill().bg(BLACK.a(0.28)).block().tap_plain(&back), Al::C, |ui| {
        let mods = m().w(wide.unwrap_or(WIDTH)).clip(SHAPE);
        let mods = if cfg::REDUCE_BLUR.on() { mods.bg(t.surface) } else { mods.frost(Frost::haze(24.0, t.surface.a(if t.dark { 0.80 } else { 0.73 }), 0.15).over(0.28).shape(SHAPE)) };
        ui.col(mods.block(), Arr::Start, START, f);
    });
    back.clicked
}

pub fn rule(ui: &mut Ui) { let c = ui.theme.on_surface.a(0.14); ui.space(m().fill_w().h(0.5).bg(c)) }
#[derive(Clone, Copy, PartialEq)]
pub enum Tone { Strong, Plain, Danger }
pub fn answer(ui: &mut Ui, label: &str, tone: Tone, on: bool) -> bool {
    let t = ui.theme;
    rule(ui);
    let c = ui.click_if(on);
    ui.stack(m().fill_w().h(44.0).bg(t.on_surface.a(if c.pressed { 0.09 } else { 0.0 })).tap_plain(&c), Al::C, |ui| {
        ui.text(m(), label, t.t.body_large.sz(17.0).w(if tone == Tone::Strong { 600 } else { 400 }).c(if tone == Tone::Danger { t.error } else { t.primary }.a(if on { 1.0 } else { 0.4 })));
    });
    c.clicked
}
/// The title and a few words, and under them whatever is filled in.
pub fn head(ui: &mut Ui, title: &str, about: &str, color: Option<Color>, f: impl FnOnce(&mut Ui)) {
    let t = ui.theme;
    ui.col(m().fill_w().pad2(16.0, 19.0), Arr::Start, MID, |ui| {
        ui.text(m(), title, t.t.body_large.sz(17.0).w(600).center().c(t.on_surface));
        ui.text(m().pad4(0.0, 4.0, 0.0, 0.0), about, t.t.body_medium.sz(13.0).lh(17.0).center().c(color.unwrap_or(t.on_surface)));
        f(ui);
    });
}
/// A row to tick: its name, more about it, and a tick when it is on.
fn tick(ui: &mut Ui, mods: M, name: &str, about: Option<&str>, on: bool, lines: usize) {
    let t = ui.theme;
    ui.col(mods.weight(1.0), Arr::Start, START, |ui| {
        ui.text(m(), name, t.t.body_large.sz(15.0).lines(lines).c(t.on_surface));
        if let Some(a) = about { ui.text(m(), a, t.t.body_medium.sz(12.0).lh(15.0).lines(lines).c(t.on_surface.a(0.55))); }
    });
    ui.gap_w(10.0);
    if on { ui.icon_sized(&MD_CHECK, 19.0, t.primary) }
}
fn tickable(ui: &mut Ui, name: &str, about: Option<&str>, on: bool, lines: usize) -> bool {
    let t = ui.theme;
    let c = ui.click();
    ui.row(m().fill_w().min_h(44.0).bg(t.on_surface.a(if c.pressed { 0.09 } else { 0.0 })).tap_plain(&c).pad2(16.0, 9.0), Arr::Start, MID, |ui| tick(ui, m(), name, about, on, lines));
    c.clicked
}

// ---- Lists put in order by hand ----

struct Item { key: String, name: String, about: Option<String>, on: bool, free: bool, faint: bool }
enum Did { No, Ticked(String), Ordered(Vec<String>) }
fn ordered(ui: &mut Ui, a: &mut Asked, all: Vec<Item>) -> Did {
    const FAR: f32 = 0.6;
    const MOST: f32 = 302.4;
    let t = ui.theme;
    let mut did = Did::No;
    let order: Vec<String> = a.carried.as_ref().map_or_else(|| all.iter().map(|i| i.key.clone()).collect(), |c| c.order.clone());
    let (list, mut by, mut ended) = (a.list.clone(), None, false);
    let mut started = None;
    crate::menus::snug(ui, m(), MOST, &list, |ui| { ui.col(m().fill_w(), Arr::Start, START, |ui| for (i, key) in order.iter().enumerate() { ui.key(key, |ui| {
        let Some(x) = all.iter().find(|x| x.key == *key) else { return };
        let held = a.carried.as_ref().filter(|c| c.key == *key);
        let shift = held.map_or(0.0, |c| c.moved - (i as f32 - c.from as f32) * c.high);
        let (row, grip) = (ui.id(), ui.id());
        let g = ui.drag_on(grip);
        if g.started { started = Some(Carried { key: key.clone(), from: i, moved: 0.0, high: ui.rect(row).map_or(0.0, |b| b.h()), order: order.clone() }) }
        if g.on { by = Some(g.dy) }
        if g.ended { ended = true }
        let c = ui.click_if(x.free);
        ui.col(m().fill_w().z(if held.is_some() { 1.0 } else { 0.0 }).place(row).layer(Layer::shift(0.0, shift)), Arr::Start, START, |ui| {
            rule(ui);
            ui.row(m().fill_w().min_h(44.0).tap_plain(&c).pad4(4.0, 9.0, 16.0, 9.0), Arr::Start, MID, |ui| {
                ui.icon(m().pad2(6.0, 0.0).size(18.0).hit(grip, hit::DRAG), &MD_DRAG_HANDLE, t.on_surface.a(0.35));
                ui.col(m().weight(1.0), Arr::Start, START, |ui| {
                    ui.text(m(), x.name.as_str(), t.t.body_large.sz(15.0).one().c(t.on_surface.a(if x.faint { 0.5 } else { 1.0 })));
                    if let Some(d) = &x.about { ui.text(m(), d.as_str(), t.t.body_medium.sz(12.0).lh(15.0).lines(2).c(t.on_surface.a(0.55))); }
                });
                ui.gap_w(10.0);
                if x.on { ui.icon_sized(&MD_CHECK, 19.0, t.primary) }
            });
        });
        if c.clicked { did = Did::Ticked(key.clone()) }
    }) }); });
    if started.is_some() { a.carried = started }
    if let (Some(c), Some(dy)) = (&mut a.carried, by) {
        // The list moves along when the row is held near its end.
        let (view, back, on, past) = list.with(|l| (l.view, l.back, l.on, l.offset));
        let zone = 28.0 * ui.dp;
        let top = c.from as f32 * c.high + c.moved - past;
        let (up, down) = (zone - top, top + c.high - (view - zone));
        let reach = if up > 0.0 && down <= 0.0 && back { -up } else if down > 0.0 && up <= 0.0 && on { down } else { 0.0 };
        let along = if reach == 0.0 { 0.0 } else { reach.signum() * 220.0 * ui.dp * (0.2 + 0.8 * (reach.abs() / zone).min(1.0)) * ui.dt.min(1.0 / 30.0) };
        if along != 0.0 { list.with(|l| l.step(along)); ui.animate() }
        let last = c.order.len() as f32 - 1.0;
        c.moved = (c.moved + dy + along).clamp(-(c.from as f32) * c.high, (last - c.from as f32) * c.high);
        let mut i = c.order.iter().position(|k| *k == c.key).unwrap_or(0);
        while c.high > 0.0 {
            let (went, at) = (c.moved / c.high, i as f32 - c.from as f32);
            if went > at + FAR && i + 1 < c.order.len() { c.order.swap(i, i + 1); i += 1 } else if went < at - FAR && i > 0 { c.order.swap(i, i - 1); i -= 1 } else { break }
        }
    }
    if ended { if let Some(c) = a.carried.take() { did = Did::Ordered(c.order) } }
    did
}
fn sources(ui: &mut Ui, a: &mut Asked) {
    head(ui, tr(s::LYRICS_SOURCES), tr(s::LYRICS_SOURCES_ORDER), None, |_| {});
    let ticked = crate::lyrics::chosen_sources();
    let order = crate::lyrics::source_order();
    let all = order.iter().map(|x| {
        let on = ticked.contains(x);
        let free = !on || ticked.len() > 1;
        Item { key: x.label().into(), name: x.label().into(), about: Some(x.detail().into()), on, free, faint: !free }
    }).collect();
    let keep = |on: &[Source]| {
        let names = |v: &[Source]| v.iter().map(|x| x.label()).collect::<Vec<_>>().join(",");
        cfg::set("lyrics_sources_seen", &names(&Source::ALL));
        cfg::set("lyrics_sources", &names(on));
    };
    match ordered(ui, a, all) {
        Did::Ticked(name) => if let Some(x) = Source::named(&name) {
            let mut on = ticked.clone();
            if ticked.contains(&x) { on.retain(|s| *s != x) } else { on.push(x) }
            keep(&on);
        },
        Did::Ordered(names) => cfg::set("lyrics_source_order", &names.join(",")),
        Did::No => {}
    }
    rule(ui);
    if tickable(ui, tr(s::PRIORITIZE_SYLLABLE_LYRICS), Some(tr(s::PRIORITIZE_SYLLABLE_LYRICS_SUBTITLE)), cfg::PRIORITIZE_SYLLABLES.on(), 9) { cfg::PRIORITIZE_SYLLABLES.flip() }
    if answer(ui, tr(s::RESET_TO_DEFAULT), Tone::Plain, true) {
        cfg::set("lyrics_source_order", &Source::ALL.map(|x| x.label()).join(","));
        keep(&Source::ALL);
        cfg::PRIORITIZE_SYLLABLES.set(false);
    }
    if answer(ui, tr(s::DONE), Tone::Strong, true) { a.done = true }
}
fn home(st: &mut State, ui: &mut Ui, a: &mut Asked) {
    head(ui, tr(s::CUSTOMIZE_HOME), tr(s::CUSTOMIZE_HOME_SUBTITLE), None, |_| {});
    let saved = HomeLayout::now(&cfg::text("home_layout", ""));
    let mut all = editable(&saved, &st.home_natural);
    let items = all.iter().map(|x| {
        let name = match x.key.as_str() { TOP_PICKS => tr(s::HOME_SECTION_TOP_PICKS).into(), FIND_YOUR_MOOD => tr(s::FIND_YOUR_MOOD).into(), RECENTS => tr(s::SHELF_RECENTS).into(), _ => x.title.clone() };
        Item { key: x.key.clone(), name, about: None, on: x.visible, free: true, faint: !x.visible }
    }).collect();
    let keep = |all: Vec<SectionPref>| cfg::set_json("home_layout", &HomeLayout { sections: all });
    match ordered(ui, a, items) {
        Did::Ticked(key) => { for x in &mut all { if x.key == key { x.visible = !x.visible } } keep(all) }
        Did::Ordered(keys) => { all.sort_by_key(|x| keys.iter().position(|k| *k == x.key)); keep(all) }
        Did::No => {}
    }
    if answer(ui, tr(s::RESET_TO_DEFAULT), Tone::Plain, !saved.is_empty()) { cfg::set("home_layout", "{}") }
    if answer(ui, tr(s::DONE), Tone::Strong, true) { a.done = true }
}

// ---- One of many languages ----

fn language(ui: &mut Ui, a: &mut Asked) {
    const TALL: f32 = 340.0;
    let t = ui.theme;
    head(ui, tr(s::TRANSLATION_LANGUAGE), tr(s::TRANSLATION_LANGUAGE_DESCRIPTION), None, |_| {});
    rule(ui);
    let line = t.t.body_large.sz(15.0);
    ui.row(m().fill_w().min_h(44.0).pad2(16.0, 9.0), Arr::Start, MID, |ui| {
        ui.icon_sized(&MD_SEARCH, 16.0, t.on_surface.a(0.45));
        ui.gap_w(8.0);
        let look = FieldLook { text: line.c(t.on_surface), hint: t.on_surface.a(0.45), ..field_look(&t, line) };
        if ui.field(m().weight(1.0), &a.fields[0], tr(s::SEARCH_LANGUAGES), look).changed { a.list.with(|l| l.jump(0, 0.0)) }
    });
    rule(ui);
    let typed = a.fields[0].with(|e| e.text.trim().to_lowercase());
    let now = cfg::text("translation_language", "");
    let shown: Vec<_> = crate::lyrics::languages().into_iter().filter(|l| typed.is_empty() || l.1.to_lowercase().contains(&typed) || l.2.to_lowercase().contains(&typed)).collect();
    let mut to = None;
    let row = |ui: &mut Ui, l: &(&'static str, &'static str, &'static str)| {
        let mut hit = false;
        ui.col(m().fill_w(), Arr::Start, START, |ui| {
            rule(ui);
            hit = tickable(ui, l.1, Some(if l.2.eq_ignore_ascii_case(l.1) { l.0 } else { l.2 }), now.eq_ignore_ascii_case(l.0), 1);
        });
        hit
    };
    // Few enough to be shown whole, the list is only as tall as they are.
    if shown.len() > 7 {
        ui.list(m().fill_w().h(TALL), &a.list.clone(), col(), |ui, l| {
            if typed.is_empty() { l.item(ui, "app", |ui| if tickable(ui, tr(s::TRANSLATION_LANGUAGE_APP_DEFAULT), Some(tr(s::TRANSLATION_LANGUAGE_SUBTITLE)), now.trim().is_empty(), 1) { to = Some("") }) }
            l.items(ui, shown.len(), |i| shown[i].0, |ui, i| if row(ui, &shown[i]) { to = Some(shown[i].0) });
        });
    } else {
        crate::menus::snug(ui, m(), TALL, &a.list.clone(), |ui| { ui.col(m().fill_w(), Arr::Start, START, |ui| {
            for l in &shown { ui.key(l.0, |ui| if row(ui, l) { to = Some(l.0) }) }
            if shown.is_empty() { ui.text(m().fill_w().pad2(0.0, 18.0), tr(s::NO_LANGUAGES_MATCH), t.t.body_medium.sz(13.0).center().c(t.on_surface.a(0.6))); }
        }); });
    }
    if let Some(code) = to { cfg::set("translation_language", code); a.done = true }
    if answer(ui, tr(s::DONE), Tone::Strong, true) { a.done = true }
}

// ---- Something to fill in ----

pub enum Said { No, Save(String), Remove, Cancel }
/// One thing to write down.
pub struct Value<'a> { pub title: &'a str, pub about: &'a str, pub wrong: bool, pub hint: &'a str, pub secret: bool, pub need: bool, pub busy: bool, pub remove: bool }
impl Value<'_> {
    pub const PLAIN: Value<'static> = Value { title: "", about: "", wrong: false, hint: "", secret: false, need: false, busy: false, remove: false };
    #[track_caller]
    pub fn ask(self, ui: &mut Ui, field: &Var<Edit>) -> Said {
        let mut save = false;
        let color = self.wrong.then_some(ui.theme.error);
        head(ui, self.title, self.about, color, |ui| { ui.gap_h(14.0); let f = pill_field(ui, m(), field, self.hint, self.secret, None); begin(ui, &f, field); save = f.enter });
        let typed = field.with(|e| e.text.trim().to_string());
        let on = !self.busy && !(self.need && typed.is_empty());
        save |= answer(ui, tr(if self.busy { s::CHECKING } else { s::SAVE }), Tone::Strong, on);
        let mut said = if save && on { Said::Save(typed) } else { Said::No };
        if self.remove && answer(ui, tr(s::REMOVE), Tone::Plain, true) { said = Said::Remove }
        if answer(ui, tr(s::CANCEL), Tone::Plain, !self.busy) { said = Said::Cancel }
        said
    }
}
/// Writing starts in this field, over what it held, as soon as it is there.
#[track_caller]
pub fn begin(ui: &mut Ui, f: &FieldDid, field: &Var<Edit>) {
    if !ui.changed(()) { return }
    ui.focus = f.id;
    field.with(|e| { e.anchor = 0; e.caret = e.text.len() });
    ui.animate();
}
/// Keeps what was written under a name, or leaves it.
fn kept(a: &mut Asked, said: Said, name: &str) -> Option<String> {
    match said {
        Said::No => return None,
        Said::Save(v) => { cfg::set(name, &v); a.done = true; return Some(v) }
        Said::Remove => cfg::set(name, ""),
        Said::Cancel => {}
    }
    a.done = true;
    None
}
fn cookie(ui: &mut Ui, a: &mut Asked) {
    let about = format!("{}\n\n{}", tr(s::SPOTIFY_CANVAS_SETUP_DESCRIPTION), tr(s::SPOTIFY_CANVAS_SETUP_STEPS));
    let remove = !cfg::text("spotify_sp_dc", "").trim().is_empty();
    let said = Value { title: tr(s::SPOTIFY_CANVAS_SETUP), about: &about, hint: tr(s::SPDC_TOKEN), need: true, remove, ..Value::PLAIN }.ask(ui, &a.fields[0]);
    kept(a, said, "spotify_sp_dc");
}
fn listenbrainz(ui: &mut Ui, a: &mut Asked) {
    let said = Value { title: tr(s::LISTENBRAINZ_TOKEN), about: tr(s::LISTENBRAINZ_TOKEN_DESCRIPTION), hint: tr(s::API_TOKEN), ..Value::PLAIN }.ask(ui, &a.fields[0]);
    if kept(a, said, "listenbrainz_token").is_some_and(|t| !t.is_empty()) { cfg::LISTENBRAINZ.set(true) }
}
fn discord_token(st: &mut State, ui: &mut Ui, a: &mut Asked) {
    let wrong = a.said.as_ref().map(|s| s.0.clone());
    let v = Value { title: tr(s::DISCORD_TOKEN), about: wrong.as_deref().unwrap_or(tr(s::DISCORD_TOKEN_DESCRIPTION)), wrong: wrong.is_some(), hint: tr(s::TOKEN), secret: true, need: true, busy: a.busy, ..Value::PLAIN };
    match v.ask(ui, &a.fields[0]) {
        Said::Save(token) => {
            let id = a.id;
            (a.busy, a.said) = (true, None);
            st.tasks.run(move || (bcore::discord::user(&token), token), move |st, (u, token)| {
                let Some(a) = st.asked.as_mut().filter(|a| a.id == id) else { return };
                a.busy = false;
                match u {
                    Ok(u) => { st.asked = None; st.discord_signed_in(&token, u) }
                    Err(_) => a.said = Some((tr(s::DISCORD_TOKEN_REJECTED).into(), false)),
                }
            });
        }
        Said::Cancel => a.done = true,
        _ => {}
    }
}
fn discord_name(ui: &mut Ui, a: &mut Asked) {
    let said = Value { title: tr(s::NAME), about: &trf(s::ACTIVITY_NAME_MESSAGE, &[&"BitChord"]), hint: "BitChord", ..Value::PLAIN }.ask(ui, &a.fields[0]);
    kept(a, said, "discord_activity_name");
}
fn connect_name(ui: &mut Ui, a: &mut Asked) {
    let said = Value { title: tr(s::CONNECT_THIS_PHONE), about: tr(s::D_CONNECT_NAME), hint: &host::nets::name(), ..Value::PLAIN }.ask(ui, &a.fields[0]);
    kept(a, said, "connect_name");
}
fn discord_button(ui: &mut Ui, a: &mut Asked, i: usize) {
    let said = Value { title: tr([s::FIRST_BUTTON, s::SECOND_BUTTON][i]), about: tr(s::DISCORD_BUTTON_VARIABLES), hint: crate::scrobble::BUTTONS[i], ..Value::PLAIN }.ask(ui, &a.fields[0]);
    kept(a, said, DISCORD_BUTTON_KEYS[i]);
}
pub const DISCORD_STATUSES: [(&str, Str, Str); 3] = [("online", s::STATUS_ONLINE, s::STATUS_ONLINE_DETAIL), ("idle", s::STATUS_IDLE, s::STATUS_IDLE_DETAIL), ("dnd", s::STATUS_DND, s::STATUS_DND_DETAIL)];
pub const DISCORD_ACTIVITIES: [(&str, Str, Str); 4] = [
    ("listening", s::ACTIVITY_LISTENING, s::VERB_LISTENING), ("playing", s::ACTIVITY_PLAYING, s::VERB_PLAYING), ("watching", s::ACTIVITY_WATCHING, s::VERB_WATCHING), ("competing", s::ACTIVITY_COMPETING, s::VERB_COMPETING),
];
/// One of a few, kept under a name.
fn choice(ui: &mut Ui, a: &mut Asked, title: Str, about: Str, name: &str, all: &[(&str, Str, Str)], detail: impl Fn(Str) -> String) {
    head(ui, tr(title), tr(about), None, |_| {});
    let now = all.iter().position(|x| cfg::is(name, x.0)).unwrap_or(0);
    for (i, x) in all.iter().enumerate() { ui.key(x.0, |ui| {
        rule(ui);
        if tickable(ui, tr(x.1), Some(&detail(x.2)), i == now, usize::MAX) { cfg::set(name, x.0); a.done = true }
    }) }
    if answer(ui, tr(s::CANCEL), Tone::Plain, true) { a.done = true }
}
fn discord_status(ui: &mut Ui, a: &mut Asked) { choice(ui, a, s::STATUS, s::STATUS_DIALOG_MESSAGE, "discord_status", &DISCORD_STATUSES, |d| tr(d).into()) }
fn discord_activity(ui: &mut Ui, a: &mut Asked) {
    let name = Some(cfg::text("discord_activity_name", "")).filter(|n| !n.is_empty()).unwrap_or_else(|| "BitChord".into());
    choice(ui, a, s::ACTIVITY, s::ACTIVITY_DIALOG_MESSAGE, "discord_activity_type", &DISCORD_ACTIVITIES, |d| format!("\"{} {name}\"", tr(d)));
}
fn lastfm(st: &mut State, ui: &mut Ui, a: &mut Asked) {
    use bcore::scrobble::{self, Key};
    let own = a.fields.len() > 2;
    let about = if own { "Your password is sent to Last.fm once and never stored. The API key and secret come from last.fm/api." } else { "Your password is sent to Last.fm once and never stored." };
    let hints = [("API key", false), ("API secret", true), (tr(s::USERNAME), false), (tr(s::PASSWORD), true)];
    let did = editor(ui, a, tr(s::D_SIGN_IN_TO_LAST_FM), about, if own { &hints } else { &hints[2..] }, None);
    if !matches!(did, Edited::Test | Edited::Save) { return }
    let typed: Vec<String> = a.fields.iter().map(|f| f.with(|e| e.text.clone())).collect();
    if own { cfg::set("lastfm_api_key", typed[0].trim()); cfg::set("lastfm_api_secret", typed[1].trim()) }
    let (user, password) = (typed[typed.len() - 2].trim().to_string(), typed[typed.len() - 1].clone());
    let key = if own { Some(Key { key: typed[0].trim().into(), secret: typed[1].trim().into() }) } else { Key::built_in() };
    let id = a.id;
    (a.busy, a.said) = (true, None);
    st.tasks.run(move || scrobble::lastfm_sign_in(&key.ok_or("This build has no Last.fm API key")?, &user, &password), move |st, r| {
        let Some(a) = st.asked.as_mut().filter(|a| a.id == id) else { return };
        a.busy = false;
        match r {
            Ok((name, session)) => {
                cfg::set("lastfm_username", &name);
                cfg::set("lastfm_session_key", &session);
                for f in [&cfg::LASTFM, &cfg::LASTFM_SCROBBLE, &cfg::LASTFM_NOW] { f.set(true) }
                st.asked = None;
            }
            Err(e) => a.said = Some((if e.is_empty() { tr(s::LOGIN_FAILED).into() } else { e }, false)),
        }
    });
}
fn resonance(st: &mut State, ui: &mut Ui, a: &mut Asked) {
    use bcore::scrobble::{plain_allowed, Resonance};
    let t = ui.theme;
    let wrong = a.said.as_ref().map(|s| s.0.clone());
    let mut enter = false;
    head(ui, tr(s::RESONANCE_LOGIN), wrong.as_deref().unwrap_or(tr(s::RESONANCE_LOGIN_DESCRIPTION)), wrong.is_some().then_some(t.error), |ui| {
        ui.gap_h(14.0);
        for (i, (hint, secret)) in [(s::RESONANCE_SERVER_HINT, false), (s::USERNAME, false), (s::RESONANCE_API_KEY, true)].into_iter().enumerate() { ui.key(i, |ui| {
            if i > 0 { ui.gap_h(8.0) }
            let f = pill_field(ui, m(), &a.fields[i], tr(hint), secret, None);
            if i == 0 { begin(ui, &f, &a.fields[i]) }
            enter |= f.enter;
        }) }
    });
    let typed: Vec<String> = a.fields.iter().map(|f| f.with(|e| e.text.trim().to_string())).collect();
    let on = !a.busy && typed.iter().all(|t| !t.is_empty());
    let save = answer(ui, tr(if a.busy { s::CHECKING } else { s::SAVE }), Tone::Strong, on) || enter && on;
    if answer(ui, tr(s::CANCEL), Tone::Plain, !a.busy) { a.done = true }
    if !save { return }
    if !plain_allowed(&typed[0]) { a.said = Some((tr(s::RESONANCE_HTTPS_REQUIRED).into(), false)); return }
    let r = Resonance { server: typed[0].clone(), user: typed[1].clone(), key: typed[2].clone() };
    let id = a.id;
    (a.busy, a.said) = (true, None);
    st.tasks.run(move || (r.check().is_ok(), r), move |st, (ok, r)| {
        let Some(a) = st.asked.as_mut().filter(|a| a.id == id) else { return };
        a.busy = false;
        if !ok { a.said = Some((tr(s::RESONANCE_INVALID).into(), false)); return }
        for (k, v) in [("resonance_server", &r.server), ("resonance_username", &r.user), ("resonance_api_key", &r.key)] { cfg::set(k, v) }
        cfg::RESONANCE.set(true);
        st.asked = None;
    });
}
#[derive(PartialEq)]
enum Edited { No, Test, Save, Remove }
/// An address, or the like, that can be tried before it is kept.
fn editor(ui: &mut Ui, a: &mut Asked, title: &str, about: &str, hints: &[(&str, bool)], remove: Option<&str>) -> Edited {
    let t = ui.theme;
    let mut did = Edited::No;
    let color = a.said.as_ref().map(|s| if s.1 { t.primary } else { t.error });
    let text = a.said.as_ref().map_or(about.to_string(), |s| s.0.clone());
    let (mut changed, mut enter) = (false, false);
    head(ui, title, &text, color, |ui| {
        ui.gap_h(14.0);
        for (i, (hint, secret)) in hints.iter().enumerate() { ui.key(i, |ui| {
            if i > 0 { ui.gap_h(8.0) }
            let f = pill_field(ui, m(), &a.fields[i], hint, *secret, None);
            if i == 0 { begin(ui, &f, &a.fields[i]) }
            (changed, enter) = (changed | f.changed, enter | f.enter);
        }) }
    });
    if changed { a.said = None }
    let on = !a.busy && a.fields.iter().all(|f| !f.with(|e| e.text.trim().is_empty()));
    if answer(ui, tr(if a.busy { s::TESTING } else { s::TEST }), Tone::Plain, on) { did = Edited::Test }
    if answer(ui, tr(s::SAVE), Tone::Strong, on) || enter && on { did = Edited::Save }
    if let Some(r) = remove { if answer(ui, r, Tone::Danger, !a.busy) { did = Edited::Remove } }
    if answer(ui, tr(s::CANCEL), Tone::Plain, !a.busy) { a.done = true }
    did
}
fn party_server(st: &mut State, ui: &mut Ui, a: &mut Asked) {
    let kept = !st.together.own_server().is_empty() && !st.party.inside();
    let did = editor(ui, a, tr(s::LISTEN_TOGETHER_CUSTOM_SERVER), tr(s::LISTEN_TOGETHER_CUSTOM_SERVER_FOOTER), &[("https://party.example.com", false)], kept.then(|| tr(s::LISTEN_TOGETHER_REMOVE_SERVER)));
    if did == Edited::No { return }
    let to = if did == Edited::Remove { Ok(String::new()) } else { party::address(&a.fields[0].with(|e| e.text.clone())) };
    let to = match to { Ok(to) => to, Err(e) => { a.said = Some((crate::party::wrong(e).into(), false)); return } };
    let (id, t) = (a.id, st.together.clone());
    (a.busy, a.said) = (true, None);
    if did == Edited::Test {
        return st.tasks.run(move || party::probe(&to, 8), move |st, ms| {
            let Some(a) = st.asked.as_mut().filter(|a| a.id == id) else { return };
            a.busy = false;
            a.said = Some(match ms { Some(ms) => (trf(s::LISTEN_TOGETHER_SERVER_ONLINE, &[&ms]), true), None => (tr(s::LISTEN_TOGETHER_SERVER_OFFLINE).into(), false) });
        });
    }
    st.tasks.run(move || (t.set_own_server(&to), to), move |st, (now, to)| {
        st.notify(tr(match now {
            _ if to.is_empty() => s::LISTEN_TOGETHER_SWITCHED_TO_DEFAULT,
            Server::Online { instead: true, .. } => s::LISTEN_TOGETHER_CUSTOM_SERVER_UNREACHABLE_FALLBACK,
            Server::Online { .. } => s::LISTEN_TOGETHER_CUSTOM_SERVER_CONNECTED,
            _ => s::LISTEN_TOGETHER_STATUS_ALL_OFFLINE,
        }));
        if st.asked.as_ref().is_some_and(|a| a.id == id) { st.asked = None }
    });
}
fn source(st: &mut State, ui: &mut Ui, a: &mut Asked) {
    let Some(c) = st.sources.editing.clone() else { a.done = true; return };
    let new = !crate::sources::all().iter().any(|x| x.id == c.id);
    let title = if new { tr(s::ADD_ADDON).to_string() } else { c.name() };
    let did = editor(ui, a, &title, tr(s::ADDON_URL_DESCRIPTION), &[("https://my-addon.example.com", false)], (!new).then(|| tr(s::REMOVE_SOURCE)));
    if did == Edited::No { return }
    if did == Edited::Remove { crate::sources::remove(&c.id); a.done = true; return }
    let url = a.fields[0].with(|e| e.text.trim().to_string());
    let (id, save) = (a.id, did == Edited::Save);
    (a.busy, a.said) = (true, None);
    st.tasks.run(move || crate::sources::identified(&c, &url), move |st, r| {
        let Some(a) = st.asked.as_mut().filter(|a| a.id == id) else { return };
        a.busy = false;
        let (c, about) = match r { Ok(x) => x, Err(e) => { a.said = Some((if e.trim().is_empty() { tr(s::SOURCE_UNRECOGNISED).into() } else { e }, false)); return } };
        let all = crate::sources::all();
        if let Some(twin) = bcore::sources::duplicate(&all, &c.base_url, &c.id) { a.said = Some((trf(s::SOURCE_ALREADY_ADDED, &[&twin.name()]), false)); return }
        a.said = Some((format!("{} · {about}", tr(s::CONNECTED)), true));
        if save { crate::sources::save(c); st.asked = None }
    });
}
fn signatures(st: &mut State, ui: &mut Ui, a: &mut Asked) {
    let kept = !cfg::text("signature_api_url", "").trim().is_empty();
    let did = editor(ui, a, tr(s::ARTIST_SIGNATURES_URL), tr(s::ARTIST_SIGNATURES_SUBTITLE), &[(tr(s::ARTIST_SIGNATURES_URL_HINT), false)], kept.then(|| tr(s::REMOVE)));
    match did {
        Edited::No => {}
        Edited::Remove => { cfg::set("signature_api_url", ""); a.done = true }
        did => {
            let url: String = a.fields[0].with(|e| e.text.trim().trim_end_matches('/').chars().take(500).collect());
            let (id, save) = (a.id, did == Edited::Save);
            (a.busy, a.said) = (true, None);
            st.tasks.run(move || (bcore::signatures::answers(&url), url), move |st, (ok, url)| {
                let Some(a) = st.asked.as_mut().filter(|a| a.id == id) else { return };
                a.busy = false;
                a.said = Some((tr(if ok { s::CONNECTED } else { s::ARTIST_SIGNATURES_TEST_FAILED }).into(), ok));
                if ok && save { cfg::set("signature_api_url", &url); st.asked = None }
            });
        }
    }
}

// ---- What this is made of ----

type Part = (&'static str, &'static str, &'static str);
const MADE_OF: [(&str, &[Part]); 5] = [
    ("This application", &[("BitChord", "GPL-3.0-or-later", "https://www.gnu.org/licenses/gpl-3.0.html")]),
    ("Audio", &[
        ("Symphonia", "MPL-2.0", "https://github.com/pdeljanov/Symphonia"), ("Opus", "BSD-3-Clause", "https://opus-codec.org"), ("CPAL", "Apache-2.0", "https://github.com/RustAudio/cpal"),
    ]),
    ("Application framework", &[
        ("Rust", "MIT OR Apache-2.0", "https://www.rust-lang.org"), ("Skia", "BSD-3-Clause", "https://skia.org"), ("rust-skia", "MIT", "https://github.com/rust-skia/rust-skia"),
        ("winit", "Apache-2.0", "https://github.com/rust-windowing/winit"), ("ICU", "Unicode-3.0", "https://icu.unicode.org"), ("HarfBuzz", "MIT", "https://harfbuzz.github.io"),
    ]),
    ("Network", &[("ureq", "MIT OR Apache-2.0", "https://github.com/algesten/ureq"), ("rustls", "MIT OR Apache-2.0", "https://github.com/rustls/rustls")]),
    ("Everything else", &[("serde", "MIT OR Apache-2.0", "https://serde.rs"), ("regex", "MIT OR Apache-2.0", "https://github.com/rust-lang/regex"), ("notify", "CC0-1.0", "https://github.com/notify-rs/notify")]),
];
fn update(st: &mut State, ui: &mut Ui, a: &mut Asked) {
    let Some(u) = st.update.clone() else { a.done = true; return };
    let about = u.notes.filter(|n| !n.trim().is_empty()).map_or_else(|| trf(s::UPDATE_AVAILABLE_BODY, &[&u.version]), |n| n.chars().take(600).collect());
    head(ui, &trf(s::UPDATE_AVAILABLE, &[&u.version]), &about, None, |_| {});
    if answer(ui, tr(s::D_DOWNLOAD), Tone::Strong, true) { crate::now::open_link(&u.url); a.done = true }
    if answer(ui, tr(s::CANCEL), Tone::Plain, true) { a.done = true }
}
fn licenses(ui: &mut Ui, a: &mut Asked) {
    let t = ui.theme;
    crate::menus::snug(ui, m(), 440.0, &a.list.clone(), |ui| { ui.col(m().fill_w().pad2(16.0, 19.0), Arr::Start, START, |ui| {
        ui.text(m(), tr(s::D_THIRD_PARTY_LICENSES), t.t.title_medium.c(t.on_surface));
        for (title, parts) in MADE_OF { ui.key(title, |ui| {
            ui.text(m().pad4(0.0, 16.0, 0.0, 4.0), title, t.t.label_large.c(t.on_surface_variant));
            for (name, license, url) in parts { ui.key(name, |ui| {
                ui.text(m(), *name, t.t.body_medium.c(t.on_surface));
                ui.text(m().pad4(0.0, 0.0, 0.0, 8.0), format!("{license} · {url}"), t.t.body_small.c(t.on_surface_variant));
            }) }
        }) }
    }); });
    if answer(ui, tr(s::DONE), Tone::Strong, true) { a.done = true }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::rc::Rc;
    use std::sync::Arc;

    #[test]
    fn what_is_asked_can_be_typed_at_once() {
        let mut ui = Ui::new(Fonts::new(Rc::new(crate::font)), Images::new(Arc::new(crate::net::picture), Arc::new(|| ()), 1));
        let field: Var<Edit> = Var::default();
        field.with(|e| e.set("before"));
        for n in 0..3 {
            ui.frame(n as f64 * 0.02, 800.0, 600.0, 1.0, &mut |ui| { Value { title: "Name", ..Value::PLAIN }.ask(ui, &field); });
        }
        assert_ne!(ui.focus, 0);
        // All of it is chosen, so that what is typed takes its place.
        field.with(|e| assert_eq!((e.anchor, e.caret), (0, 6)));
        ui.focus = 0;
        ui.frame(0.1, 800.0, 600.0, 1.0, &mut |ui| { Value { title: "Name", ..Value::PLAIN }.ask(ui, &field); });
        assert_eq!(ui.focus, 0, "only the first time");
    }
}
