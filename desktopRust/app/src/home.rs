//! Home, Explore, Radio and the pages of moods.
use crate::art;
use crate::cfg;
use crate::icons::*;
use crate::parts::*;
use crate::state::*;
use crate::strings::*;
use bcore::model::*;
use bcore::picks::{MoodOf, Pick, PickKind};
use bcore::yt::RECENTS_TITLE;
use kit::*;
use std::rc::Rc;

/// How wide the window is, less nothing: pages reach from edge to edge.
pub fn room(ui: &Ui) -> f32 { ui.w / ui.dp }
/// Asks for more once the end of a list is near.
pub fn near_end(list: &Var<ListState>, left: usize) -> bool {
    list.with(|l| l.count > 0 && l.shown.last().is_some_and(|s| s.0 + left >= l.count))
}

pub fn home(st: &mut State, ui: &mut Ui) {
    let list = st.lists[HOME].clone();
    let (top, bottom) = st.edges();
    if !cfg::HIDE_TOP_PICKS.on() { st.fresh_picks() }
    let chip = st.chip.clone();
    let feed = if chip.is_some() { st.chip_feed.clone() } else { st.home.clone() };
    let picks_on = !cfg::HIDE_TOP_PICKS.on() && chip.is_none();
    let moods_on = !cfg::HIDE_HOME_MOODS.on() && chip.is_none();
    let layout: Rc<Vec<SectionPref>> = {
        let v = ui.remember(|| (u64::MAX, Rc::new(vec![])));
        if v.with(|v| v.0) != cfg::changes() { v.set((cfg::changes(), Rc::new(HomeLayout::now(&cfg::text("home_layout", ""))))) }
        v.get().1
    };
    let now = st.now_playing();
    let title = !st.wide;
    let busy = feed.loading();
    let room = room(ui);
    let still = !list.with(|l| l.moving()) && !busy;
    art::with_motion(art::moving() && still, || {
        ui.list(m().fill(), &list, col().pad(if title { (top - 28.0).max(0.0) } else { top }, bottom), |ui, l| {
            if title { l.item(ui, "title", |ui| logo_title(ui)) }
            if !st.signed_in() {
                l.item(ui, "sign-in", |ui| if sign_in_banner(ui, m().pad4(0.0, 0.0, 0.0, 8.0)) { st.sign_in() });
            }
            if !cfg::HIDE_HOME_CHIPS.on() && !st.chips.is_empty() { l.item(ui, "chips", |ui| chips(st, ui)) }
            if busy && cfg::SPEED_DIAL.on() && chip.is_none() { l.item(ui, "skeleton:speed", |ui| speed_skeleton(ui, room)) }
            let shown = |key: &str| layout.iter().find(|s| s.key == key).is_none_or(|s| s.visible);
            if feed.get().is_none() && picks_on && shown(TOP_PICKS) { l.item(ui, "picks", |ui| picks(st, ui, room)) }
            let recents = st.recents_loading && chip.is_none() && !cfg::HIDE_RECENTS.on();
            match &feed {
                Load::Loading => {
                    if recents { l.item(ui, "skeleton:recents", |ui| recents_skeleton(ui, room)) }
                    feed_skeleton(ui, l);
                }
                Load::Failed(e) => l.item(ui, "error", |ui| if message(ui, e, Some(tr(s::RETRY))) {
                    if chip.is_some() { st.select_chip(chip.clone()) } else { st.load_home() }
                }),
                Load::Done(all) => {
                    if recents { l.item(ui, "skeleton:recents", |ui| recents_skeleton(ui, room)) }
                    if chip.is_some() && all.is_empty() { l.item(ui, "empty", |ui| { message(ui, tr(s::HOME_CHIP_EMPTY), None); }) }
                    let mut shelves: Vec<Shelf> = if chip.is_none() && cfg::HIDE_RECENTS.on() { all.iter().filter(|s| s.title != RECENTS_TITLE).cloned().collect() } else { (**all).clone() };
                    if cfg::HIDE_HOME_VIDEOS.on() { shelves = without_videos(&shelves) }
                    rows(st, ui, l, &shelves, if chip.is_some() { &[] } else { &layout }, picks_on, moods_on, chip.is_none(), &now, room);
                    if st.home_growing { l.item(ui, "skeleton:more", |ui| shelf_skeleton(ui, 0, 12.0)) }
                }
            }
        });
    });
    if feed.get().is_some() && near_end(&list, 3) { if chip.is_some() { st.more_chip() } else { st.more_home() } }
}
fn logo_title(ui: &mut Ui) {
    let t = ui.theme;
    let h = t.t.display_large.size * 0.9;
    ui.stack(m().pad2(GUTTER, 8.0).pad4(0.0, 0.0, 0.0, 14.0), Al::TL, |ui| ui.icon(m().size2(h * LOGO_ASPECT, h), &IC_LOGO, t.on_background));
}
fn chips(st: &mut State, ui: &mut Ui) {
    let t = ui.theme;
    let all = st.chips.clone();
    let row_state = ui.list_state();
    ui.list(m().fill_w().pad4(0.0, 0.0, 0.0, 14.0), &row_state, row().pad(GUTTER, GUTTER).gap(8.0), |ui, l| l.items(ui, all.len(), |i| i, |ui, i| {
        let on = st.chip.as_ref() == Some(&all[i]);
        let ink = t.on_surface;
        let (back, label) = (ui.anim_color(if on { ink } else { ink.a(0.1) }, SPRING), ui.anim_color(if on { t.surface } else { ink }, SPRING));
        let c = ui.click();
        ui.stack(m().clip(r(8.0)).bg(back).tap(&c).pad2(14.0, 8.0), Al::C, |ui| { ui.text(m(), all[i].title.as_str(), t.t.label_large.no_wrap().c(label)); });
        if c.clicked {
            st.select_chip(if on { None } else { Some(all[i].clone()) });
            st.lists[HOME].with(|l| l.jump(0, 0.0));
        }
    }));
}
/// The shelves that hold what the person keeps coming back to, in the languages YouTube names them.
fn speed_dial_shelf(title: &str) -> bool {
    const NAMES: [&str; 11] = ["Speed dial", "Panggilan cepat", "Quay số nhanh", "スピードダイヤル", "스피드 다이얼", "Listen again", "Nghe lại", "もう一度聴く", "Dengarkan lagi", "Putar ulang", "다시 듣기"];
    NAMES.iter().any(|n| n.to_lowercase() == title.trim().to_lowercase())
}
#[allow(clippy::too_many_arguments)]
fn rows(st: &mut State, ui: &mut Ui, l: &mut List, shelves: &[Shelf], layout: &[SectionPref], picks_on: bool, moods_on: bool, main: bool, now: &Now, room: f32) {
    let pref = |key: String, title: &str| SectionPref { key, title: title.into(), visible: true };
    let dial = if cfg::SPEED_DIAL.on() && main { shelves.iter().find(|s| speed_dial_shelf(&s.title) && !s.items.is_empty()).map(|s| shelf_key(&s.title)) } else { None };
    let mut natural = vec![];
    if picks_on { natural.push(pref(TOP_PICKS.into(), "Top Picks")) }
    for (i, s) in shelves.iter().enumerate() {
        natural.push(pref(shelf_key(&s.title), &s.title));
        if i == 0 && moods_on { natural.push(pref(FIND_YOUR_MOOD.into(), "Find Your Mood")) }
    }
    if shelves.is_empty() && moods_on { natural.push(pref(FIND_YOUR_MOOD.into(), "Find Your Mood")) }
    if main { st.home_natural = Rc::new(natural.clone()) }
    let mut order = arrange(layout, &natural);
    if let Some(key) = &dial {
        if !layout.iter().any(|s| s.key == *key) {
            if let Some(at) = order.iter().position(|s| s.key == *key) { let s = order.remove(at); order.insert(0, s) }
        }
    }
    for part in order {
        if part.key == TOP_PICKS {
            if st.picks.as_ref().is_some_and(|p| !p.is_empty()) || (st.picks.is_none() && st.picks_loading) { l.item(ui, "picks", |ui| picks(st, ui, room)) }
        } else if part.key == FIND_YOUR_MOOD {
            l.item(ui, "moods", |ui| find_your_mood(st, ui));
        } else if let Some(sh) = shelves.iter().find(|s| shelf_key(&s.title) == part.key) {
            l.item(ui, &part.key, |ui| {
                if dial.as_ref() == Some(&part.key) { speed_dial(st, ui, sh, now, room) }
                else if sh.layout == Layout::List || sh.title.eq_ignore_ascii_case(RECENTS_TITLE) { compact_shelf(st, ui, sh, now, room) }
                else { shelf(ui, sh, now, true, |did, item| st.hit(did, item, &sh.title, SourceType::Home, None)) }
            });
        }
    }
}
fn compact_shelf(st: &mut State, ui: &mut Ui, sh: &Shelf, now: &Now, room: f32) {
    ui.col(m().fill_w().pad4(0.0, 0.0, 0.0, 26.0), Arr::Start, START, |ui| {
        let t = ui.theme;
        ui.stack(m().pad2(GUTTER, 10.0).fill_w(), Al::TL, |ui| { ui.text(m(), shelf_title(&sh.title), large_title(&t).one().c(t.on_background)); });
        let on = now.among(&sh.items);
        let w = track_column(room);
        shelf_row(ui, sh.items.len().div_ceil(4), 12.0, None, |ui, c| {
            ui.col(m().w(w), Arr::Start, START, |ui| for (k, item) in sh.items.iter().enumerate().skip(c * 4).take(4) {
                ui.key(k, |ui| {
                    let did = compact_row(ui, &item.title, &item.subtitle, item.thumb.as_deref(), item.is_video, on == Some(k) && now.playing, true);
                    st.hit(did, item, &sh.title, SourceType::Home, None);
                });
            });
        });
    });
}

// ---- Speed dial ----

fn dial_tile(room: f32) -> f32 { ((room - GUTTER - 8.0 * 3.35) / 3.35).min(132.0) }
fn speed_dial(st: &mut State, ui: &mut Ui, sh: &Shelf, now: &Now, room: f32) {
    let t = ui.theme;
    let title = tr(s::SPEED_DIAL);
    let side = dial_tile(room);
    ui.col(m().fill_w().pad4(0.0, 0.0, 0.0, 26.0), Arr::Start, START, |ui| {
        section(ui, title, "", false, true);
        let on = now.among(&sh.items);
        shelf_row(ui, sh.items.len().div_ceil(3), 8.0, None, |ui, c| {
            ui.col(m(), Arr::Gap(8.0), START, |ui| for (k, item) in sh.items.iter().enumerate().skip(c * 3).take(3) {
                ui.key(k, |ui| {
                    let c = ui.click();
                    ui.stack(thumb_edge(m().size(side).clip(r(10.0)), r(10.0), &t).bg(t.surface_variant).tap(&c), Al::C, |ui| {
                        ui.image(m().fill(), &art(item.thumb.as_deref(), CARD_ART), side, Fit::Crop);
                        ui.stack(m().at(Al::BL).fill_w().bg(vertical(&[CLEAR, BLACK.a(0.6)])).pad4(7.0, 10.0, 7.0, 5.0), Al::CL, |ui| {
                            ui.text(m(), item.title.as_str(), t.t.label_medium.one().c(WHITE));
                        });
                        if on == Some(k) && now.playing { playing_bars(ui, m()) }
                    });
                    st.hit(Did::of(&c), item, title, SourceType::Home, None);
                });
            });
        });
    });
}
fn speed_skeleton(ui: &mut Ui, room: f32) {
    let side = dial_tile(room);
    ui.col(m().fill_w().pad4(0.0, 0.0, 0.0, 26.0), Arr::Start, START, |ui| {
        section_skeleton(ui, 0);
        ui.row(m().fill_w().clip_box().pad4(GUTTER, 0.0, 0.0, 0.0).wrap_w(START), Arr::Gap(8.0), START, |ui| for _ in 0..4 {
            ui.col(m(), Arr::Gap(8.0), START, |ui| for _ in 0..3 { shimmer(ui, m().size(side), r(10.0)) });
        });
    });
}

// ---- Top Picks ----

fn picks(st: &mut State, ui: &mut Ui, room: f32) {
    let w = (room * 0.6).min(280.0);
    let all = st.picks.clone();
    if all.as_ref().is_some_and(|p| p.is_empty()) || (all.is_none() && !st.picks_loading) { return }
    ui.col(m().fill_w().pad4(0.0, 0.0, 0.0, 26.0), Arr::Start, START, |ui| {
        let Some(all) = all else {
            section_skeleton(ui, 0);
            ui.row(m().fill_w().clip_box().pad4(GUTTER, 0.0, 0.0, 0.0).wrap_w(START), Arr::Gap(14.0), START, |ui| for _ in 0..2 { shimmer(ui, m().size2(w, w / 0.75), r(12.0)) });
            return;
        };
        section(ui, tr(s::TOP_PICKS_FOR_YOU), "", false, true);
        let name = st.account.as_ref().map(|a| a.name.clone());
        shelf_row(ui, all.len(), 14.0, None, |ui, i| pick_card(st, ui, &all[i], w, name.as_deref()));
    });
}
fn pick_words(p: &Pick, name: Option<&str>) -> (String, String, String) {
    let artist = p.artist.clone().unwrap_or_default();
    let made = || tr(s::TOP_PICK_MADE_FOR_YOU).to_string();
    let with = || trf(s::TOP_PICK_FEATURING, &[&artist]);
    match p.kind {
        PickKind::LatestRelease => (trf(s::TOP_PICK_NEW_FROM, &[&artist]), p.title.clone(), card_subtitle(&p.subtitle)),
        PickKind::PersonalStation => {
            let first = name.and_then(|n| n.split(' ').next()).filter(|n| !n.trim().is_empty());
            (made(), first.map_or_else(|| tr(s::TOP_PICK_YOUR_STATION).to_string(), |n| trf(s::TOP_PICK_NAMED_STATION, &[&n])), String::new())
        }
        PickKind::Mood => { let (t, l) = mood_words(p.mood.unwrap_or(MoodOf::FeelGood)); (tr(s::TOP_PICK_MOOD_FOR_YOU).into(), t.into(), l.into()) }
        PickKind::ArtistAndSimilar => (with(), trf(s::TOP_PICK_AND_SIMILAR, &[&artist]), String::new()),
        PickKind::FeaturedArtist => (with(), p.title.clone(), p.subtitle.clone()),
        PickKind::NewReleaseMix => (made(), p.title.clone(), p.subtitle.clone()),
        PickKind::DiscoveryStation => (made(), tr(s::TOP_PICK_DISCOVERY_STATION).into(), String::new()),
    }
}
/// The address of a picture cut to a shape by the server that has it.
fn cut(url: Option<&String>, w: u32, h: u32) -> String {
    let Some(url) = url else { return String::new() };
    let side = w.max(h);
    if url.contains("mzstatic.com/image/thumb/") { return format!("{}/{side}x{side}cc.jpg", url.rsplit_once('/').map_or("", |u| u.0)) }
    if let Some((base, end)) = url.rsplit_once("=w") {
        let digits = end.bytes().take_while(u8::is_ascii_digit).count();
        if digits > 0 && end[digits..].starts_with("-h") && !end.contains(['/', '?']) { return format!("{base}=w{w}-h{h}-p-l90-rj") }
    }
    art(Some(url), side)
}
fn pick_card(st: &mut State, ui: &mut Ui, p: &Pick, w: f32, name: Option<&str>) {
    let t = ui.theme;
    let (eyebrow, title, sub) = pick_words(p, name);
    let c = ui.click();
    let h = w / 0.75;
    let first = p.images.first();
    let mut tint = WHITE.a(0.62);
    let mut branded = true;
    ui.stack(thumb_edge(m().size2(w, h).clip(r(12.0)), r(12.0), &t).bg(t.surface_variant).tap(&c), Al::TL, |ui| {
        match p.kind {
            PickKind::PersonalStation | PickKind::DiscoveryStation => {
                let mine = p.kind == PickKind::PersonalStation;
                tint = rgb(if mine { 0xFFD2DA } else { 0xCDBDFF });
                let ph = art::phase(ui, 9000.0);
                ui.space(m().fill().draw(move |d| if mine { art::personal(d, ph) } else { art::discovery(d, ph) }));
            }
            PickKind::Mood => {
                let mood = p.mood.unwrap_or(MoodOf::FeelGood);
                let (.., ms, eye) = art::mood_style(mood);
                tint = eye;
                let ph = art::phase(ui, ms);
                ui.space(m().fill().draw(move |d| art::mood(d, mood, ph, false)));
            }
            PickKind::ArtistAndSimilar => {
                let (a, b, eye) = art::collage_colors(p.artist.as_deref().unwrap_or(""));
                tint = eye;
                ui.stack(m().fill().bg(vertical(&[a, b])), Al::TL, |ui| {
                    let slots: &[(f32, f32, f32)] = match p.images.len() {
                        0 => &[],
                        1 => &[(0.5, 0.34, 0.66)],
                        2 => &[(0.40, 0.28, 0.60), (0.72, 0.52, 0.36)],
                        _ => &[(0.37, 0.257, 0.594), (0.76, 0.48, 0.333), (0.457, 0.608, 0.29)],
                    };
                    for ((x, y, k), url) in slots.iter().zip(&p.images) {
                        let side = w * k;
                        let px = if *k > 0.5 { HEADER_ART } else { CARD_ART };
                        ui.image(m().offset(w * x - side / 2.0, h * y - side / 2.0).size(side).clip(CIRCLE).bg(BLACK.a(0.18)), &cut(Some(url), px, px), side, Fit::Crop);
                    }
                });
            }
            PickKind::LatestRelease | PickKind::NewReleaseMix => {
                branded = false;
                let url = cut(first, HEADER_ART, HEADER_ART);
                ui.stack(m().fill().bg(BLACK), Al::TL, |ui| {
                    // The cover's lower part seems to run on under the words, out of focus.
                    ui.image(m().at(Al::BC).fill_w().h(h * 0.42), &soft_url(&url, 48, 3.46, 0.6), 48.0, Fit::Fill);
                    ui.space(m().fill().bg(vertical_at(&[(0.6, BLACK.a(0.08)), (1.0, BLACK.a(0.38))])));
                    ui.image(m().fill_w().aspect(1.0).draw_with(|d, content| {
                        d.c.save_layer(&Default::default());
                        content();
                        let mut p = vertical_at(&[(0.78, BLACK), (1.0, CLEAR)]).paint(d.w, d.h, d.dp);
                        p.set_blend_mode(sk::BlendMode::DstIn);
                        d.c.draw_rect(d.rect(), &p);
                        d.c.restore();
                    }), &url, w, Fit::Crop);
                });
            }
            PickKind::FeaturedArtist => {
                branded = false;
                ui.image(m().fill(), &cut(first, HEADER_ART * 3 / 4, HEADER_ART), w, Fit::Crop);
                ui.space(m().fill().bg(vertical_at(&[(0.45, CLEAR), (0.72, BLACK.a(0.45)), (1.0, BLACK.a(0.82))])));
            }
        }
        if branded { ui.icon(m().at(Al::TR).pad4(0.0, 12.0, 12.0, 0.0).size2(15.0 * LOGO_ASPECT, 15.0), &IC_LOGO, WHITE) }
        ui.col(m().at(Al::BL).fill_w().pad4(16.0, 0.0, 16.0, 16.0), Arr::Start, START, |ui| {
            let small = t.t.body_medium.sz(13.0).lh(16.0);
            ui.text(m(), eyebrow, small.one().c(tint));
            ui.text(m(), title.as_str(), t.t.title_medium.sz(17.0).lh(21.0).w(600).lines(2).c(WHITE));
            if !sub.trim().is_empty() { ui.text(m(), sub, small.lines(2).c(WHITE.a(0.86))); }
        });
    });
    if c.held && p.kind == PickKind::LatestRelease {
        if let Some(id) = &p.browse {
            st.more_item(&Item { title: p.title.clone(), subtitle: p.artist.clone().unwrap_or_default(), thumb: first.cloned(), browse: Some(id.clone()), ..Item::default() }, c.at);
        }
    } else if c.clicked { st.play_pick(p, &title) }
}

// ---- Moods ----

macro_rules! mood_words {
    ($($n:ident $t:ident $l:ident,)*) => {
        fn mood_words(m: MoodOf) -> (&'static str, &'static str) { match m { $(MoodOf::$n => (tr(s::$t), tr(s::$l)),)* } }
    };
}
mood_words! {
    Energy MOOD_ENERGY MOOD_ENERGY_LINE, Relax MOOD_RELAX MOOD_RELAX_LINE, FeelingBlue MOOD_FEELING_BLUE MOOD_FEELING_BLUE_LINE,
    FeelGood MOOD_FEEL_GOOD MOOD_FEEL_GOOD_LINE, Focus MOOD_FOCUS MOOD_FOCUS_LINE, Heartbreak MOOD_HEARTBREAK MOOD_HEARTBREAK_LINE,
    Love MOOD_LOVE MOOD_LOVE_LINE, AfterHours MOOD_AFTER_HOURS MOOD_AFTER_HOURS_LINE, AloneTime MOOD_ALONE_TIME MOOD_ALONE_TIME_LINE,
    Chill MOOD_CHILL MOOD_CHILL_LINE, Commuting MOOD_COMMUTING MOOD_COMMUTING_LINE, EatingCooking MOOD_EATING_COOKING MOOD_EATING_COOKING_LINE,
    Evening MOOD_EVENING MOOD_EVENING_LINE, Fitness MOOD_FITNESS MOOD_FITNESS_LINE, Gaming MOOD_GAMING MOOD_GAMING_LINE,
    Home MOOD_HOME MOOD_HOME_LINE, Morning MOOD_MORNING MOOD_MORNING_LINE, Motivation MOOD_MOTIVATION MOOD_MOTIVATION_LINE,
    Outdoors MOOD_OUTDOORS MOOD_OUTDOORS_LINE, Party MOOD_PARTY MOOD_PARTY_LINE, Sleep MOOD_SLEEP MOOD_SLEEP_LINE,
    Social MOOD_SOCIAL MOOD_SOCIAL_LINE, Sports MOOD_SPORTS MOOD_SPORTS_LINE, Summertime MOOD_SUMMERTIME MOOD_SUMMERTIME_LINE,
    Holiday MOOD_HOLIDAY MOOD_HOLIDAY_LINE, Weekend MOOD_WEEKEND MOOD_WEEKEND_LINE, Wellbeing MOOD_WELLBEING MOOD_WELLBEING_LINE,
    Work MOOD_WORK MOOD_WORK_LINE,
}
fn mood_tile(st: &mut State, ui: &mut Ui, mods: M, mood: MoodOf) {
    let t = ui.theme;
    let title = mood_words(mood).0;
    let c = ui.click();
    ui.col(mods.tap(&c), Arr::Start, START, |ui| {
        ui.stack(thumb_edge(m().fill_w().aspect(1.0).clip(r(12.0)), r(12.0), &t), Al::TL, |ui| {
            let ph = art::still_phase(mood);
            ui.space(m().fill().draw(move |d| art::mood(d, mood, ph, true)));
            ui.icon(m().at(Al::TR).pad4(0.0, 8.0, 8.0, 0.0).size2(11.0 * LOGO_ASPECT, 11.0), &IC_LOGO, WHITE);
        });
        ui.gap_h(10.0);
        ui.text(m(), title, t.t.title_medium.one().c(t.on_background));
    });
    if c.clicked { st.play_mood(mood, title) }
}
fn find_your_mood(st: &mut State, ui: &mut Ui) {
    let seed = st.mood_seed;
    let moods = ui.remember_for(seed, || {
        let mut m: Vec<MoodOf> = MoodOf::ALL[..7].to_vec();
        let mut x = seed | 1;
        for i in (1..m.len()).rev() {
            x ^= x << 13; x ^= x >> 7; x ^= x << 17;
            m.swap(i, x as usize % (i + 1));
        }
        m
    }).get();
    let place = ui.remember_for(seed, ListState::default_var).get();
    ui.col(m().fill_w().pad4(0.0, 0.0, 0.0, 26.0), Arr::Start, START, |ui| {
        if section(ui, tr(s::FIND_YOUR_MOOD), "", true, true) { st.open(What::Moods); }
        shelf_row(ui, moods.len(), 14.0, Some(&place), |ui, i| mood_tile(st, ui, m().w(CARD_W), moods[i]));
    });
}
trait DefaultVar { fn default_var() -> Var<ListState>; }
impl DefaultVar for ListState { fn default_var() -> Var<ListState> { Var::new(ListState::default()) } }
pub fn moods_page(st: &mut State, ui: &mut Ui, list: &Var<ListState>) {
    let (top, bottom) = st.edges();
    let (cols, _) = grid(room(ui) - GUTTER * 2.0);
    ui.list(m().fill(), list, col().pad(top, bottom).side(GUTTER), |ui, l| {
        l.grid(ui, "moods", MoodOf::ALL.len(), cols, 12.0, 20.0, |ui, i| mood_tile(st, ui, m().fill_w(), MoodOf::ALL[i]));
    });
}

// ---- Explore ----

pub fn explore(st: &mut State, ui: &mut Ui) {
    let list = st.lists[EXPLORE].clone();
    if ui.changed(()) && st.explore.get().is_none() { st.load_explore() }
    let (top, bottom) = st.edges();
    let cols = (((room(ui) - GUTTER * 2.0 + 12.0) / 232.0) as usize).clamp(2, 6);
    let all = st.explore.clone();
    ui.list(m().fill(), &list, col().pad(top, bottom), |ui, l| {
        l.item(ui, "title", |ui| page_title(ui, tr(s::EXPLORE)));
        let line = |ui: &mut Ui, f: &mut dyn FnMut(&mut Ui, usize)| {
            ui.row(m().fill_w().pad4(GUTTER, 0.0, GUTTER, 12.0), Arr::Gap(12.0), START, |ui| for c in 0..cols { ui.key(c, |ui| f(ui, c)) });
        };
        match &all {
            Load::Loading => l.items(ui, 6, |i| ("skeleton", i), |ui, _| line(ui, &mut |ui, _| shimmer(ui, m().weight(1.0).aspect(1.72), r(18.0)))),
            Load::Failed(e) => l.item(ui, "error", |ui| if message(ui, e, Some(tr(s::RETRY))) { st.load_explore() }),
            Load::Done(sections) => {
                let mut seen = std::collections::HashSet::new();
                let items: Vec<&Mood> = sections.iter().flat_map(|s| &s.items).filter(|m| seen.insert((&m.browse, &m.params))).collect();
                l.items(ui, items.len().div_ceil(cols), |i| (&items[i * cols].browse, &items[i * cols].params), |ui, i| line(ui, &mut |ui, c| match items.get(i * cols + c) {
                    Some(mood) => {
                        let c = ui.click();
                        mood_sleeve(ui, m().weight(1.0).aspect(1.72).clip(r(18.0)).tap(&c), mood);
                        if c.clicked { st.open_mood((*mood).clone()) }
                    }
                    None => ui.space(m().weight(1.0)),
                }));
            }
        }
    });
}
fn mood_sleeve(ui: &mut Ui, mods: M, mood: &Mood) {
    let t = ui.theme;
    const OWN: [u32; 8] = [0xCC6A55, 0xC07A92, 0x9C8AC0, 0x8090C8, 0xD0A060, 0x6A88B0, 0x7AAED0, 0x86B890];
    let base = mood.stripe.map_or_else(|| rgb(OWN[(art::java_hash(&mood.title) & i32::MAX) as usize % 8]), |c| argb(c as u32));
    let (dark, light) = (base.mix(BLACK, 0.68), base.mix(WHITE, 0.32));
    let url = mood.thumb.clone().unwrap_or_default();
    let image = ui.images.get(&url, 240.0);
    let shown = ui.anim(if image.is_some() { 1.0 } else { 0.0 }, tween_with(180.0, Ease::Linear));
    ui.stack(mods.bg(base.mix(BLACK, 0.08)), Al::TL, |ui| {
        ui.space(m().at(Al::CR).fill_wf(0.72).fill_h().bg(dark.mix(light, 0.45)).draw(move |d| {
            let Some(i) = &image else { return };
            // Two colours in place of all: the picture's shadows in one, its lights in the other.
            let line = |a: f32, b: f32| [(b - a) * 0.299, (b - a) * 0.587, (b - a) * 0.114, 0.0, a];
            let [r, g, b] = [line(dark.r, light.r), line(dark.g, light.g), line(dark.b, light.b)];
            let all: Vec<f32> = [r, g, b, [0.0, 0.0, 0.0, 1.0, 0.0]].concat();
            let mut p = sk::Paint::default();
            p.set_color_filter(sk::color_filters::matrix_row_major(&all.try_into().unwrap(), None));
            p.set_alpha_f(shown);
            d.c.save_layer(&sk::canvas::SaveLayerRec::default().bounds(&d.rect()).paint(&p));
            draw_image(d, i, Fit::Crop, 1.0);
            d.c.restore();
        }));
        ui.space(m().match_parent().bg(vertical_at(&[(0.0, BLACK.a(0.24)), (0.62, CLEAR)])));
        let words = t.t.title_medium.w(700).lines(2);
        ui.stack(m().pad2(14.0, 12.0), Al::TL, |ui| {
            let laid = ui.text(m().draw(|_| {}), mood.title.as_str(), words.c(CLEAR));
            ui.space(m().match_parent().draw(move |d| if let Some(l) = &*laid.borrow() {
                let mut p = fill(BLACK.a(0.35));
                p.set_mask_filter(sk::MaskFilter::blur(sk::BlurStyle::Normal, sigma(6.0), false));
                l.draw_with(d.c, 0.0, 1.0, &p);
                l.draw_with(d.c, 0.0, 0.0, &fill(WHITE));
            }));
        });
    });
}
pub fn mood_page(st: &mut State, ui: &mut Ui, id: u64, mood: &Mood, shelves: &Load<Rc<Vec<Shelf>>>, list: &Var<ListState>) {
    let t = ui.theme;
    let (top, bottom) = st.edges();
    let now = st.now_playing();
    ui.list(m().fill(), list, col().pad(top, bottom), |ui, l| {
        l.item(ui, "title", |ui| { ui.text(m().pad2(GUTTER, 8.0), mood.title.as_str(), t.t.display_large.one().c(t.on_background)); });
        match shelves {
            Load::Loading => feed_skeleton(ui, l),
            Load::Failed(e) => l.item(ui, "error", |ui| if message(ui, e, Some(tr(s::RETRY))) { st.load_mood(id) }),
            Load::Done(all) => l.items(ui, all.len(), |i| &all[i].title, |ui, i| {
                shelf(ui, &all[i], &now, false, |did, item| st.hit(if let Did::More(_) = did { Did::Nothing } else { did }, item, &mood.title, SourceType::Explore, Some(mood.browse.clone())));
            }),
        }
    });
}

// ---- Radio ----

#[derive(Default, Clone)]
struct Mixes { stations: Vec<Item>, yours: Vec<Item>, moods: Vec<(String, Vec<Item>)> }
fn sort_mixes(all: &[(Item, String)]) -> Mixes {
    const SIGNATURE: [&str; 6] = ["my supermix", "discover mix", "new release mix", "replay mix", "archive mix", "liked music"];
    let mut seen = std::collections::HashSet::new();
    let mut stations: Vec<(usize, Item)> = vec![];
    let mut out = Mixes::default();
    let mut moods: Vec<(String, String, Vec<(u32, Item, String)>)> = vec![];
    for (item, en) in all.iter().filter(|(i, _)| seen.insert(i.browse.clone().unwrap_or(i.title.clone()))) {
        let key = en.trim();
        let low = key.to_lowercase();
        let numbered = || {
            let digits = low.bytes().rev().take_while(u8::is_ascii_digit).count();
            let (head, n) = low.split_at(low.len() - digits);
            let name = head.trim_end().strip_suffix("mix")?;
            let trimmed = name.trim_end();
            (digits > 0 && trimmed.len() < name.len() && !trimmed.is_empty()).then(|| (key.get(..trimmed.len()).unwrap_or(trimmed).to_string(), n.parse().unwrap_or(0)))
        };
        let group = match low.strip_suffix("supermix").map(|n| (n, n.trim_end())) {
            _ if SIGNATURE.contains(&&*low) => { stations.push((SIGNATURE.iter().position(|s| *s == low).unwrap(), item.clone())); continue }
            Some((n, t)) if t.len() < n.len() && !t.is_empty() => Some((key.get(..t.len()).unwrap_or(t).to_string(), 0)),
            _ => numbered().filter(|(n, _)| !n.eq_ignore_ascii_case("my")),
        };
        let Some((name, order)) = group else { out.yours.push(item.clone()); continue };
        let entry = (order, item.clone(), key.to_string());
        match moods.iter_mut().find(|m| m.0 == name.to_lowercase()) { Some(m) => m.2.push(entry), None => moods.push((name.to_lowercase(), name, vec![entry])) }
    }
    stations.sort_by_key(|s| s.0);
    out.stations = stations.into_iter().map(|s| s.1).collect();
    out.moods = moods.into_iter().map(|(_, en, mut of)| {
        of.sort_by_key(|m| m.0);
        let first = of[0].1.title.trim().to_string();
        let name = if of.iter().all(|m| m.1.title.trim() == m.2) { en } else {
            let mut n = of.iter().filter(|m| m.0 > 0).map(|m| m.1.title.trim());
            let mut head = n.next().unwrap_or(&first).to_string();
            for t in n { head = head.chars().zip(t.chars()).take_while(|(a, b)| a == b).map(|c| c.0).collect() }
            let head = head.trim_end_matches(|c: char| !c.is_alphabetic()).to_string();
            if head.chars().count() >= 2 { head } else { first }
        };
        (name, of.into_iter().map(|m| m.1).collect())
    }).collect();
    out
}
pub fn radio(st: &mut State, ui: &mut Ui) {
    st.see_mixes();
    let list = st.lists[RADIO].clone();
    let (top, bottom) = st.edges();
    let state = st.mixes.clone();
    let sorted = ui.remember_for(state.get().map_or(0, |m| Rc::as_ptr(m) as usize), || Rc::new(state.get().map(|m| sort_mixes(m)).unwrap_or_default())).get();
    let label = tr(s::RADIO);
    let now = Now::default();
    let room = room(ui);
    ui.list(m().fill(), &list, col().pad(top, bottom), |ui, l| {
        l.item(ui, "title", |ui| page_title(ui, label));
        if !st.signed_in() { return l.item(ui, "sign-in", |ui| if sign_in_banner(ui, m()) { st.sign_in() }) }
        match &state {
            Load::Loading => feed_skeleton(ui, l),
            Load::Failed(e) => l.item(ui, "error", |ui| if message(ui, e, Some(tr(s::RETRY))) { st.load_mixes() }),
            Load::Done(_) => {
                let hit = |st: &mut State, did, item: &Item| st.hit(did, item, label, SourceType::Browse, None);
                if sorted.stations.is_empty() && sorted.yours.is_empty() && sorted.moods.is_empty() { l.item(ui, "empty", |ui| { message(ui, tr(s::MIXES_NONE), None); }) }
                if !sorted.stations.is_empty() {
                    l.item(ui, "stations", |ui| {
                        let cols = if room - GUTTER * 2.0 >= 600.0 { 6 } else { 3 };
                        let rows = sorted.stations.len().div_ceil(cols);
                        ui.col(m().fill_w().pad4(GUTTER, 0.0, GUTTER, 26.0), Arr::Gap(12.0), START, |ui| for r in 0..rows {
                            ui.row(m().fill_w(), Arr::Gap(12.0), START, |ui| for c in 0..cols {
                                ui.key((r, c), |ui| match sorted.stations.get(r * cols + c) {
                                    Some(item) => { let did = station_tile(ui, m().weight(1.0), item); hit(st, did, item) }
                                    None => ui.space(m().weight(1.0)),
                                });
                            });
                        });
                    });
                }
                if !sorted.yours.is_empty() {
                    l.item(ui, "yours", |ui| { ui.col(m().fill_w().pad4(0.0, 0.0, 0.0, 26.0), Arr::Start, START, |ui| {
                        section(ui, tr(s::MIXES_YOURS), "", false, false);
                        shelf_row(ui, sorted.yours.len(), 14.0, None, |ui, i| { let item = &sorted.yours[i]; let did = feature_card(st, ui, item); hit(st, did, item) });
                    }); });
                }
                for (name, items) in &sorted.moods {
                    l.item(ui, ("mood", name), |ui| shelf(ui, &Shelf { title: name.clone(), items: items.clone(), ..Shelf::default() }, &now, false, |did, item| hit(st, did, item)));
                }
            }
        }
    });
}
fn station_tile(ui: &mut Ui, mods: M, item: &Item) -> Did {
    let t = ui.theme;
    let c = ui.click();
    ui.stack(thumb_edge(mods.aspect(1.0).clip(r(12.0)), r(12.0), &t).bg(t.surface_variant).tap(&c), Al::TL, |ui| {
        ui.image(m().fill().scale(1.5), &soft_url(&art(item.thumb.as_deref(), 48), 48, 2.2, 0.0), 48.0, Fit::Crop);
        ui.space(m().fill().bg(BLACK.a(0.18)));
        ui.col(m().fill(), Arr::Start, MID, |ui| {
            ui.stack(m().weight(1.0).fill_w(), Al::C, |ui| ui.icon(m().fill_wf(0.42).aspect(LOGO_ASPECT), &IC_LOGO, WHITE));
            ui.text(m().fill_w().pad2(8.0, 0.0).pad4(0.0, 0.0, 0.0, 9.0), item.title.as_str(), t.t.label_medium.w(600).one().center().c(WHITE));
        });
    });
    Did::of(&c)
}
fn feature_card(st: &mut State, ui: &mut Ui, item: &Item) -> Did {
    let t = ui.theme;
    let url = art(item.thumb.as_deref(), HEADER_ART);
    let tint = st.tint(ui, &url);
    let c = ui.click();
    ui.col(thumb_edge(m().w(240.0).clip(r(14.0)), r(14.0), &t).bg(tint.wash).tap(&c), Arr::Start, START, |ui| {
        ui.image(m().fill_w().aspect(1.0).bg(t.surface_variant), &url, 240.0, Fit::Crop);
        ui.col(m().pad2(12.0, 10.0), Arr::Start, START, |ui| {
            ui.text(m(), item.title.as_str(), t.t.title_medium.one().c(tint.on));
            // Always as tall as two lines, so the cards in a row match.
            let two = ui.measure_text("X\nX", t.t.body_medium, INF).h / ui.dp;
            ui.text(m().min_h(two), card_subtitle(&item.subtitle), t.t.body_medium.lines(2).c(tint.on_soft));
        });
    });
    Did::of(&c)
}
