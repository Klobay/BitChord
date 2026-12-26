//! The window: its pages, the bars around them, and the keys it listens to.
use crate::bars::*;
use crate::cfg;
use crate::home::room;
use crate::state::*;
use crate::{detail, downloads, home, library, menus, narrow, now, prompts, search};
use kit::*;

/// From this width on, the bars reach along the window's edges.
const WIDE: f32 = 900.0;
const TRAVEL: f32 = 36.0;
const SETTLE: Ease = Ease::Cubic(0.2, 0.8, 0.2, 1.0);

pub struct Shell { pub st: State, theme: u64 }
impl Shell {
    pub fn new(ui: &mut Ui, waker: Waker) -> Shell {
        let mut st = State::new(waker);
        dress(ui);
        st.start();
        Shell { st, theme: cfg::changes() }
    }
}
pub fn font() -> Font { match cfg::text("app_font", "").as_str() { "LEGACY" => Font::Legacy, _ => Font::Default } }
/// Colours, letters and movement as the settings ask.
pub fn dress(ui: &mut Ui) {
    let dark = match cfg::text("theme_mode", "DARK").as_str() { "LIGHT" => false, "SYSTEM" => ui.win.dark, _ => true };
    ui.theme = if dark { Theme::dark() } else { Theme::light() }.with_font(font());
    ui.still = cfg::REDUCE_ANIMATION.on();
}
impl App for Shell {
    fn wake(&mut self, ui: &mut Ui) -> bool {
        let st = &mut self.st;
        st.now = ui.now;
        let any = follow(st);
        for c in st.outside.cmds.drain(..) { ui.win.cmd(c) }
        any || !ui.win.cmds.is_empty()
    }
    fn close(&mut self, ui: &mut Ui) { ui.win.cmd(if self.st.stays() { Cmd::Hide } else { Cmd::Quit }) }
    fn ui(&mut self, ui: &mut Ui) {
        let st = &mut self.st;
        st.now = ui.now;
        st.looked_at(ui.input.focused);
        follow(st);
        for c in st.outside.cmds.drain(..) { ui.win.cmd(c) }
        st.follow_words();
        st.follow_best();
        st.slide_done();
        if self.theme != cfg::changes() { self.theme = cfg::changes(); dress(ui) }
        st.wide = room(ui) >= WIDE;
        st.caption = caption(ui);
        let now = ui.now;
        st.gone.retain(|g| now - g.1 < 0.5);
        if !st.gone.is_empty() { ui.at_time(now + 0.5) }
        keys(st, ui);
        let t = ui.theme;
        ui.stack(m().fill().bg(t.background), Al::TL, |ui| {
            let covered = st.full.covers();
            ui.rest(covered);
            if !covered {
                pages(st, ui);
                let color = detail::page_color(st, ui);
                if st.wide {
                    player_bar(st, ui, color);
                    top_bar(st, ui, color);
                } else { narrow::bars(st, ui, color) }
            }
            now::sheet(st, ui);
            if !st.full.up && (st.full.drawer.is_some() || st.full.path) {
                let theme = ui.theme;
                ui.theme = Theme::dark().with_font(theme.font);
                crate::drawer::drawer(st, ui);
                crate::drawer::sound_path(st, ui);
                ui.theme = theme;
            }
            crate::mixview::mix_view(st, ui);
            menus::menus(st, ui);
            crate::replay::story(st, ui);
            prompts::prompts(st, ui);
            crate::spotify::importing(st, ui);
            crate::asks::asks(st, ui);
            crate::accounts::accounts(st, ui);
            crate::phones::pairing(st, ui);
            if st.full.up { window_caption(ui, WHITE, false) } else { window_caption(ui, t.on_background, st.wide) }
        });
    }
    fn stuck(&mut self, times: u32) {
        bcore::log!("the window is stuck after {times} frames");
        // First whatever lies on top, then the page itself.
        if times < 32 && self.st.step_back() { return }
        self.st.full = Default::default();
        self.st.pages.clear();
        self.st.select_tab(HOME);
    }
    fn closed(&mut self, ui: &mut Ui) {
        self.st.close_desk();
        self.st.close_history();
        cfg::set("window_maximized", if ui.win.maximized { "true" } else { "false" });
        if let Some(p) = ui.win.place { cfg::set_json("window_place", &p) }
        cfg::flush();
        bcore::stats::flush();
    }
}
/// What goes on whether or not the window is seen.
fn follow(st: &mut State) -> bool {
    let any = st.settle();
    st.player.look();
    st.follow_heard();
    st.follow_told();
    st.follow_history();
    st.follow_phones();
    st.follow_connect_settings();
    st.follow_desk();
    any
}
/// What is on the screen now, coming and going the way that says where it is.
fn pages(st: &mut State, ui: &mut Ui) {
    let still = ui.still;
    ui.swap(st.dest(), m().fill(), Al::TL, |from, to| {
        if still { return (Tr::default(), Tr::default()) }
        let arrive = Tr::fade(tween(200.0));
        let leave = Tr::fade(tween(120.0));
        let settle = tween_with(380.0, SETTLE);
        let deep = |d: &Dest| match d { Dest::Tab(_) => 0, Dest::Page(_, n) => *n };
        match (from, to) {
            (Dest::Tab(a), Dest::Tab(b)) => (arrive.and_slide_px(if b > a { TRAVEL } else { -TRAVEL }, 0.0, settle), leave),
            _ if matches!(to, Dest::Tab(_)) || deep(to) < deep(from) => (arrive, leave.and_slide_px(0.0, TRAVEL / 2.0, tween(120.0))),
            _ => (arrive.and_slide_px(0.0, TRAVEL, settle), leave),
        }
    }, |ui, dest| match *dest {
        Dest::Tab(HOME) => home::home(st, ui),
        Dest::Tab(EXPLORE) => home::explore(st, ui),
        Dest::Tab(RADIO) => home::radio(st, ui),
        Dest::Tab(LIBRARY) => library::library(st, ui),
        Dest::Tab(_) => search::search(st, ui),
        Dest::Page(id, _) => {
            let Some(p) = st.page(id).cloned() else { return };
            match &p.what {
                What::Mood(mood, shelves) => home::mood_page(st, ui, id, mood, shelves, &p.list),
                What::Moods => home::moods_page(st, ui, &p.list),
                What::ShowAll(sh) => library::show_all(st, ui, sh, &p.list),
                What::History => library::history(st, ui, &p.list),
                What::Downloads => downloads::page(st, ui, id, &p.list),
                What::Detail(_) => detail::page(st, ui, id, &p.list),
                What::Spotify => crate::spotify::page(st, ui, &p.list),
                What::Replay => crate::replay::page(st, ui, &p.list),
                What::Settings(set) => crate::settings::page(st, ui, *set, &p.list),
            }
        }
    });
}
impl State {
    /// One step back, whatever that is now.
    pub fn step_back(&mut self) -> bool {
        if self.pairing_back() || self.accounts_back() || self.ask_back() || self.import_back() || self.prompt_back() || self.close_story() { return true }
        if self.menu_open() { self.close_menu(); return true }
        if self.mix_back() { return true }
        if self.full.up { self.player_back(); return true }
        if std::mem::take(&mut self.full.path) || self.full.drawer.take().is_some() { return true }
        if self.reorder.is_some() && self.detail().is_some_and(|d| self.reordering(&d.id)) { self.reorder = None; return true }
        if let Some(f) = self.detail().map(|d| d.id.clone()).and_then(|id| self.folders.get_mut(&id)).filter(|f| f.choosing()) { f.clear(); return true }
        if self.detail().is_some_and(|d| d.searching) { self.search_detail(false); return true }
        if !self.can_go_back() { return false }
        self.back();
        true
    }
    fn refresh(&mut self) {
        if !self.pages.is_empty() { return }
        match self.tab { HOME => self.load_home(), EXPLORE => self.load_explore(), RADIO => self.load_mixes(), LIBRARY => self.load_library(true), _ => {} }
    }
}
fn keys(st: &mut State, ui: &mut Ui) {
    st.look_ahead();
    let song = st.player.song().is_some();
    if ui.take_key(Key::MediaPlay).is_some() && song { st.toggle_play() }
    if ui.take_key(Key::MediaNext).is_some() { st.next() }
    if ui.take_key(Key::MediaPrevious).is_some() { st.previous() }
    if ui.take_key(Key::F(11)).is_some() { let on = ui.win.fullscreen; ui.win.cmd(Cmd::Fullscreen(!on)) }
    if ui.take_key(Key::BrowserBack).is_some() || ui.input.down.is_some_and(|d| d.0 == 3) { st.step_back(); }
    if ui.take_key(Key::F(5)).is_some() { st.refresh() }
    let mut left = vec![];
    for (k, mods) in std::mem::take(&mut ui.input.keys) {
        match k {
            Key::Left if mods.alt => { st.step_back(); }
            Key::Char('r') if mods.ctrl => st.refresh(),
            Key::Char('f') if mods.ctrl => { if st.tab != SEARCH || !st.pages.is_empty() { st.select_tab(SEARCH) } else { st.find.focus = true } }
            Key::Char(',') if mods.ctrl => st.open_settings(),
            // What is written in a field is the field's, until it has been left.
            Key::Escape if ui.focus != 0 => { ui.focus = 0; st.step_back(); }
            Key::Escape => { st.step_back(); }
            Key::Space if ui.focus == 0 && !mods.ctrl => if song && st.asked.is_none() { st.toggle_play() },
            _ => left.push((k, mods)),
        }
    }
    ui.input.keys = left;
}
