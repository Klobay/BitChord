//! Every screen of the installer and the uninstaller, and what the mouse and keyboard do on them.
//!
//! It looks like the phone app's welcome: its moving colour, its type, its white capsules. The part
//! that is this program's own is the logo, whose three lines are strings here. They are played while
//! there is work going on, and answer to the mouse the rest of the time.
//!
//! Nothing in this file knows about Windows, so any screen can be drawn to a picture; see `main.rs`.

use crate::canvas::{kind, rounded, Canvas, Font, Type};
use crate::mesh;
use std::collections::HashMap;
use tiny_skia::{PathBuilder, Pixmap};

pub const WIDTH: f32 = 820.0;
pub const HEIGHT: f32 = 540.0;
/// The strip along the top that moves the window, less the buttons at its end.
pub const CAPTION: f32 = 40.0;
const CAPTION_BUTTON: f32 = 46.0;

/// The share of an install's progress that is copying files; the rest is what comes after.
pub const COPYING: f32 = 0.94;

const EDGE: f32 = 44.0;
const FULL: f32 = WIDTH - EDGE * 2.0;
const WHITE: u32 = 0xFFFFFF;

const TITLE: Type = kind(Font::Bold, 46.0, -1.3);
const LYRIC: Type = kind(Font::Bold, 29.0, -0.7);
const BODY: Type = kind(Font::Regular, 16.0, 0.0);
const LABEL: Type = kind(Font::Medium, 15.0, 0.0);
const SMALL: Type = kind(Font::Medium, 12.5, 0.1);
const BUTTON: Type = kind(Font::Bold, 16.5, -0.1);

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Action {
    /// The window's own two buttons.
    Minimise,
    Close,
    /// A page's button for leaving it at that.
    Leave,
    /// The page's main button: install, uninstall, or try again.
    Go,
    ChooseFolder,
    Shortcut,
    Forget,
    CloseApp,
    Cancel,
    Launch,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Job {
    Install,
    Update,
    Uninstall,
}

#[derive(Clone, PartialEq, Debug)]
pub enum Page {
    /// What is about to happen, and the button that starts it.
    Ready,
    /// BitChord is open, and its files are in use.
    Open,
    Working,
    Done,
    Failed { title: String, body: String, again: bool },
}

pub enum Key {
    Tab,
    BackTab,
    Press,
    Escape,
}

struct Hit {
    action: Action,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
}

pub struct Ui {
    pub job: Job,
    pub version: String,
    pub size: u64,
    pub folder: String,
    pub shortcut: bool,
    pub forget: bool,
    /// How far along the work is.
    pub progress: f32,
    /// Past the point of stopping.
    pub settled: bool,
    /// The system asks for no animation.
    pub still: bool,

    page: Page,
    before: Option<Page>,
    turned: f32,
    time: f32,
    shown: f32,
    line: f32,
    plucked: [f32; 3],
    beat: f32,
    hits: Vec<Hit>,
    hover: Option<Action>,
    pressed: Option<Action>,
    focus: Option<Action>,
    eased: HashMap<(Action, u8), f32>,
    over_strings: Option<usize>,
    mouse: Option<(f32, f32)>,
}

/// The strings and the box they are drawn in, in the logo's own coordinates: the middle line of each
/// of its three strokes, and that stroke's width.
const STRINGS: [([f32; 8], f32); 3] = [
    ([167.8, 32.0, 295.5, 110.0, 455.0, 127.9, 641.8, 85.3], 64.0),
    ([111.9, 175.7, 259.8, 266.7, 480.5, 292.6, 655.1, 239.7], 79.9),
    ([47.9, 341.4, 225.7, 446.9, 512.4, 456.6, 681.7, 405.3], 95.8),
];
const STRINGS_X: f32 = 484.0;
const STRINGS_Y: f32 = 92.0;
const STRINGS_SCALE: f32 = 284.0 / 730.0;

fn bezier(p: &[f32; 8], t: f32) -> (f32, f32) {
    let u = 1.0 - t;
    let w = [u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t];
    ((0..4).map(|i| w[i] * p[i * 2]).sum(), (0..4).map(|i| w[i] * p[i * 2 + 1]).sum())
}

fn towards(value: &mut f32, target: f32, dt: f32, seconds: f32) {
    *value += (target - *value) * (1.0 - (-dt / seconds).exp());
    if (*value - target).abs() < 0.0005 {
        *value = target;
    }
}

fn ease(t: f32) -> f32 {
    1.0 - (1.0 - t.clamp(0.0, 1.0)).powi(3)
}

pub fn megabytes(bytes: u64) -> String {
    format!("{} MB", (bytes as f64 / 1_000_000.0).round())
}

impl Ui {
    pub fn new(job: Job, version: String, size: u64, folder: String) -> Ui {
        Ui {
            job,
            version,
            size,
            folder,
            shortcut: true,
            forget: false,
            progress: 0.0,
            settled: false,
            still: false,
            page: Page::Ready,
            before: None,
            turned: 1.0,
            time: 0.0,
            shown: 0.0,
            line: 0.0,
            plucked: [-10.0; 3],
            beat: 0.0,
            hits: Vec::new(),
            hover: None,
            pressed: None,
            focus: None,
            eased: HashMap::new(),
            over_strings: None,
            mouse: None,
        }
    }

    pub fn page(&self) -> &Page {
        &self.page
    }

    pub fn show(&mut self, page: Page) {
        if page == Page::Working {
            (self.shown, self.line, self.progress, self.settled) = (0.0, 0.0, 0.0, false);
        }
        if page == Page::Done {
            // One last chord.
            self.plucked = [self.time, self.time + 0.07, self.time + 0.14];
        }
        self.before = Some(std::mem::replace(&mut self.page, page));
        self.turned = if self.still { 1.0 } else { 0.0 };
        self.focus = None;
        self.pressed = None;
    }

    /// What the window is called while this page is up, which is what a screen reader reads out.
    pub fn title(&self) -> String {
        match (&self.page, self.job) {
            (Page::Failed { title, .. }, _) => format!("{title} - BitChord Setup"),
            (Page::Working, Job::Uninstall) => "Uninstalling BitChord".into(),
            (Page::Working, _) => "Installing BitChord".into(),
            (Page::Done, Job::Uninstall) => "BitChord is uninstalled".into(),
            (Page::Done, _) => "BitChord is installed".into(),
            (_, Job::Uninstall) => "Uninstall BitChord".into(),
            (_, Job::Update) => "Update BitChord".into(),
            _ => "Install BitChord".into(),
        }
    }

    fn lines(&self) -> &'static [&'static str] {
        match self.job {
            Job::Uninstall => &["Packing up", "Coiling the cables", "Switching off the amps", "Lights out"],
            _ => &["Making room", "Bringing in the band", "Tuning the strings", "Checking the levels", "Dimming the lights", "Ready to play"],
        }
    }

    pub fn tick(&mut self, dt: f32) {
        self.time += if self.still { 0.0 } else { dt };
        if self.turned < 1.0 {
            self.turned = (self.turned + dt / 0.42).min(1.0);
            if self.turned >= 1.0 {
                self.before = None;
            }
        }
        towards(&mut self.shown, self.progress, dt, 0.12);
        let line = (self.shown * self.lines().len() as f32).floor().min(self.lines().len() as f32 - 1.0);
        towards(&mut self.line, line, dt, if self.still { 0.001 } else { 0.18 });
        if self.page == Page::Working && !self.still && self.time - self.beat > 0.42 {
            self.beat = self.time;
            let next = [2, 0, 1, 0][(self.time / 0.42) as usize % 4];
            self.plucked[next] = self.time;
        }
        for (key, value) in self.eased.iter_mut() {
            let on = match key.1 {
                0 => self.hover == Some(key.0),
                1 => self.pressed == Some(key.0) && self.hover == Some(key.0),
                _ => match key.0 {
                    Action::Shortcut => self.shortcut,
                    _ => self.forget,
                },
            };
            towards(value, on as u8 as f32, dt, if key.1 == 0 { 0.06 } else { 0.045 });
        }
    }

    // ── Input ──

    fn hit(&self, x: f32, y: f32) -> Option<Action> {
        self.hits.iter().rev().find(|h| x >= h.x && x < h.x + h.w && y >= h.y && y < h.y + h.h).map(|h| h.action)
    }

    /// Whether a press here moves the window: the top strip and anywhere there is nothing to press.
    pub fn is_handle(&self, x: f32, y: f32) -> bool {
        self.hit(x, y).is_none()
    }

    pub fn move_to(&mut self, x: f32, y: f32) -> bool {
        self.mouse = Some((x, y));
        self.hover = self.hit(x, y);
        let (u, v) = ((x - STRINGS_X) / STRINGS_SCALE, (y - STRINGS_Y) / STRINGS_SCALE);
        let over = STRINGS.iter().position(|(p, width)| {
            (0..=20).any(|i| {
                let (a, b) = bezier(p, i as f32 / 20.0);
                (a - u).abs() < 24.0 && (b - v).abs() < width / 2.0
            })
        });
        if let Some(string) = over.filter(|s| self.over_strings != Some(*s)) {
            self.plucked[string] = self.time;
        }
        self.over_strings = over;
        self.hover.is_some()
    }

    pub fn leave(&mut self) {
        self.mouse = None;
        self.hover = None;
    }

    pub fn press(&mut self) {
        self.pressed = self.hover;
        self.focus = None;
    }

    pub fn release(&mut self) -> Option<Action> {
        let pressed = self.pressed.take();
        self.act(pressed.filter(|_| pressed == self.hover))
    }

    pub fn key(&mut self, key: Key) -> Option<Action> {
        // The window's own buttons are the system's to reach, with Alt+F4 and the rest.
        let order: Vec<Action> = self
            .hits
            .iter()
            .map(|h| h.action)
            .filter(|a| !matches!(a, Action::Minimise | Action::Close))
            .collect();
        let at = self.focus.and_then(|f| order.iter().position(|a| *a == f));
        match key {
            Key::Tab | Key::BackTab if order.is_empty() => None,
            Key::Tab => {
                self.focus = Some(order[at.map_or(0, |i| (i + 1) % order.len())]);
                None
            }
            Key::BackTab => {
                self.focus = Some(order[at.map_or(order.len() - 1, |i| (i + order.len() - 1) % order.len())]);
                None
            }
            Key::Press => {
                let main = [Action::Launch, Action::CloseApp, Action::Go, Action::Leave];
                let action = self.focus.filter(|f| order.contains(f));
                self.act(action.or_else(|| main.into_iter().find(|a| order.contains(a))))
            }
            Key::Escape if self.page == Page::Working => self.act(Some(Action::Cancel).filter(|a| order.contains(a))),
            Key::Escape => Some(Action::Close),
        }
    }

    fn act(&mut self, action: Option<Action>) -> Option<Action> {
        match action {
            Some(Action::Shortcut) => self.shortcut = !self.shortcut,
            Some(Action::Forget) => self.forget = !self.forget,
            _ => return action,
        }
        None
    }

    // ── Drawing ──

    fn eased(&mut self, action: Action, what: u8, now: bool) -> f32 {
        *self.eased.entry((action, what)).or_insert(now as u8 as f32)
    }

    pub fn draw(&mut self, to: &mut Pixmap, scale: f32) {
        // A few seconds in, where the first palette is at its fullest.
        mesh::draw(to, self.time);
        self.hits.clear();
        let mut c = Canvas { to, scale, shift: 0.0, fade: 1.0 };
        self.strings(&mut c);
        let t = self.turned;
        if let Some(before) = self.before.clone() {
            c.fade = 1.0 - ease(t / 0.45);
            c.shift = -60.0 * ease(t);
            if c.fade > 0.0 {
                self.page_of(&mut c, &before);
            }
            self.hits.clear();
        }
        c.fade = ease((t - 0.2) / 0.8);
        c.shift = 60.0 * (1.0 - ease(t));
        let page = self.page.clone();
        self.page_of(&mut c, &page);
        (c.fade, c.shift) = (1.0, 0.0);
        self.caption(&mut c);
        if t < 1.0 && self.before.is_some() {
            // Not until the page has stopped moving under the mouse.
            self.hits.retain(|h| h.y == 0.0);
        }
        // The page can change under a mouse that is keeping still.
        self.hover = self.mouse.and_then(|(x, y)| self.hit(x, y));
    }

    fn page_of(&mut self, c: &mut Canvas, page: &Page) {
        match page {
            Page::Ready => self.ready(c),
            Page::Open => self.open(c),
            Page::Working => self.working(c),
            Page::Done => self.done(c),
            Page::Failed { title, body, again } => {
                self.heading(c, &[title], body);
                let (first, second) = if *again { (Action::Go, "Try again") } else { (Action::Leave, "Close") };
                if *again {
                    self.pair(c, (first, second), (Action::Leave, "Close"));
                } else {
                    self.button(c, first, second, EDGE, FULL, true);
                }
            }
        }
    }

    fn strings(&mut self, c: &mut Canvas) {
        for (i, (points, width)) in STRINGS.iter().enumerate() {
            let since = self.time - self.plucked[i];
            let swing = if since < 0.0 || since > 3.0 {
                0.0
            } else {
                // Thinner strings are quicker and give less.
                let pitch = [8.6, 7.2, 6.0][i];
                [15.0, 18.0, 22.0][i] * (-since * 2.4).exp() * (since * pitch * std::f32::consts::TAU).sin()
            };
            let mut path = PathBuilder::new();
            for step in 0..=36 {
                let t = step as f32 / 36.0;
                let (x, y) = bezier(points, t);
                let y = y + swing * (t * std::f32::consts::PI).sin();
                let (x, y) = (STRINGS_X + x * STRINGS_SCALE, STRINGS_Y + y * STRINGS_SCALE);
                if step == 0 { path.move_to(x, y) } else { path.line_to(x, y) }
            }
            c.line(path.finish(), width * STRINGS_SCALE, WHITE, 1.0);
        }
    }

    fn caption(&mut self, c: &mut Canvas) {
        let working = self.page == Page::Working;
        for (i, action) in [Action::Close, Action::Minimise].into_iter().enumerate() {
            let x = WIDTH - CAPTION_BUTTON * (i as f32 + 1.0);
            let off = working && action == Action::Close;
            let hover = if off { 0.0 } else { self.eased(action, 0, false) };
            let (colour, most) = if action == Action::Close { (0xC42B1C, 1.0) } else { (WHITE, 0.14) };
            c.block(x, 0.0, CAPTION_BUTTON, CAPTION - 4.0, colour, hover * most);
            let (mx, my, r) = (x + CAPTION_BUTTON / 2.0, (CAPTION - 4.0) / 2.0, 5.0);
            let mut p = PathBuilder::new();
            if action == Action::Close {
                p.move_to(mx - r, my - r);
                p.line_to(mx + r, my + r);
                p.move_to(mx + r, my - r);
                p.line_to(mx - r, my + r);
            } else {
                p.move_to(mx - r, my);
                p.line_to(mx + r, my);
            }
            c.line(p.finish(), 1.1, WHITE, if off { 0.3 } else { 1.0 });
            if !off {
                self.hits.push(Hit { action, x, y: 0.0, w: CAPTION_BUTTON, h: CAPTION - 4.0 });
            }
        }
    }

    fn heading(&self, c: &mut Canvas, title: &[&str], body: &str) {
        let mut y = 124.0;
        let title: Vec<String> = title.iter().flat_map(|t| wrap(c, t, TITLE, 420.0)).collect();
        for line in title {
            c.text(EDGE - 2.0, y, &line, TITLE, WHITE, 1.0);
            y += 50.0;
        }
        y -= 12.0;
        for line in wrap(c, body, BODY, 400.0) {
            c.text(EDGE, y, &line, BODY, WHITE, 0.74);
            y += 23.0;
        }
    }

    fn ready(&mut self, c: &mut Canvas) {
        let version = self.version.clone();
        match self.job {
            Job::Uninstall => {
                self.heading(
                    c,
                    &["Uninstall BitChord"],
                    "Songs you downloaded stay in your Music folder.",
                );
                self.card(c, 356.0, 56.0);
                self.switch(c, Action::Forget, 356.0, "Also delete my settings, history and sign-ins");
                self.pair(c, (Action::Go, "Uninstall"), (Action::Leave, "Keep BitChord"));
                return;
            }
            Job::Update => self.heading(
                c,
                &["Update BitChord"],
                &format!("Version {version}. Your settings, history and downloads stay as they are."),
            ),
            Job::Install => self.heading(
                c,
                &["Install BitChord"],
                &format!("Version {version}, {} on disk. Installs for you only, so no administrator is needed.", megabytes(self.size)),
            ),
        }
        self.card(c, 300.0, 112.0);
        c.text(EDGE + 22.0, 334.0, "Folder", LABEL, WHITE, 1.0);
        let change = if self.job == Job::Install { 92.0 } else { 0.0 };
        let folder = c.fitted(&self.folder, LABEL, FULL - 44.0 - 90.0 - change);
        let width = c.measure(&folder, LABEL);
        c.text(EDGE + FULL - 22.0 - change - width, 334.0, &folder, LABEL, WHITE, 0.62);
        if change > 0.0 {
            let (x, y, w, h) = (EDGE + FULL - 14.0 - 76.0, 312.0, 76.0, 32.0);
            let hover = self.eased(Action::ChooseFolder, 0, false);
            c.fill(rounded(x, y, w, h, 16.0), WHITE, 0.16 + 0.10 * hover);
            c.centred(x + w / 2.0, y + 21.0, "Change", kind(Font::Semibold, 13.5, 0.0), WHITE, 1.0);
            self.touch(c, Action::ChooseFolder, x, y, w, h, 16.0);
        }
        c.block(EDGE + 22.0, 356.0, FULL - 22.0, 0.6, WHITE, 0.18);
        self.switch(c, Action::Shortcut, 356.0, "Desktop shortcut");
        let label = if self.job == Job::Update { "Update" } else { "Install" };
        self.button(c, Action::Go, label, EDGE, FULL, true);
    }

    fn open(&mut self, c: &mut Canvas) {
        let what = if self.job == Job::Uninstall { "uninstalled" } else { "updated" };
        self.heading(
            c,
            &["BitChord is open"],
            &format!("It has to close before it can be {what}. What you were playing will stop."),
        );
        self.pair(c, (Action::CloseApp, "Close BitChord"), (Action::Leave, "Not now"));
    }

    fn working(&mut self, c: &mut Canvas) {
        let lines = self.lines();
        for (i, line) in lines.iter().enumerate() {
            let away = i as f32 - self.line;
            let y = 196.0 + away * 46.0;
            // Sung lines go quickly; the ones to come trail off down the page.
            let light = if away < 0.0 { 1.0 + away * 0.62 } else { 1.0 - away.min(1.0) * 0.62 - (away - 1.0).max(0.0) * 0.12 };
            let edge = ((y - 74.0) / 50.0).clamp(0.0, 1.0);
            let alpha = light.max(0.0) * edge;
            if alpha > 0.01 {
                c.soft(EDGE - 1.0, y, line, LYRIC, alpha, away.abs().min(3.0) * 0.8);
            }
        }
        let y = 428.0;
        c.fill(rounded(EDGE, y, FULL, 7.0, 3.5), WHITE, 0.24);
        let width = (FULL * self.shown).max(7.0);
        c.fill(rounded(EDGE, y, width, 7.0, 3.5), WHITE, 1.0);
        c.text(EDGE, y + 28.0, &format!("{}%", (self.shown * 100.0).floor()), SMALL, WHITE, 0.72);
        let right = if self.job == Job::Uninstall {
            "Removing files".into()
        } else if self.settled {
            "Finishing up".into()
        } else {
            // From the bar, so that the two always agree.
            let written = self.size as f32 * (self.shown / COPYING).min(1.0);
            format!("{} of {}", megabytes(written as u64), megabytes(self.size))
        };
        let width = c.measure(&right, SMALL);
        c.text(EDGE + FULL - width, y + 28.0, &right, SMALL, WHITE, 0.72);
        if self.job != Job::Uninstall && !self.settled {
            let (w, h) = (104.0, 38.0);
            let (x, y) = (WIDTH / 2.0 - w / 2.0, y + 40.0);
            let hover = self.eased(Action::Cancel, 0, false);
            c.fill(rounded(x, y, w, h, h / 2.0), WHITE, 0.16 + 0.08 * hover);
            c.centred(x + w / 2.0, y + 24.5, "Cancel", kind(Font::Semibold, 14.5, 0.0), WHITE, 1.0);
            self.touch(c, Action::Cancel, x, y, w, h, h / 2.0);
        }
    }

    fn done(&mut self, c: &mut Canvas) {
        match self.job {
            Job::Uninstall => {
                let body = if self.forget {
                    "Your settings and history are gone too. Downloaded songs are still in your Music folder."
                } else {
                    "Your settings and downloaded songs are still here if you come back."
                };
                self.heading(c, &["BitChord is uninstalled"], body);
                self.button(c, Action::Leave, "Close", EDGE, FULL, true);
            }
            _ => {
                self.heading(c, &["Ready to play"], "BitChord is in your Start menu.");
                self.pair(c, (Action::Launch, "Open BitChord"), (Action::Leave, "Close"));
            }
        }
    }

    // ── Pieces ──

    fn card(&self, c: &mut Canvas, y: f32, h: f32) {
        c.fill(rounded(EDGE, y, FULL, h, 22.0), WHITE, 0.14);
    }

    fn touch(&mut self, c: &mut Canvas, action: Action, x: f32, y: f32, w: f32, h: f32, r: f32) {
        if self.focus == Some(action) {
            c.line(rounded(x - 4.0, y - 4.0, w + 8.0, h + 8.0, r + 4.0), 2.0, WHITE, 0.95);
        }
        self.hits.push(Hit { action, x, y, w, h });
    }

    fn pair(&mut self, c: &mut Canvas, first: (Action, &str), second: (Action, &str)) {
        let half = (FULL - 12.0) / 2.0;
        self.button(c, first.0, first.1, EDGE, half, true);
        self.button(c, second.0, second.1, EDGE + half + 12.0, half, false);
    }

    fn button(&mut self, c: &mut Canvas, action: Action, label: &str, x: f32, w: f32, main: bool) {
        let (y, h) = (440.0, 56.0);
        let hover = self.eased(action, 0, false);
        // The phone's capsules give a little under the thumb.
        let give = 1.0 - 0.02 * self.eased(action, 1, false);
        let (dw, dh) = (w * (1.0 - give) / 2.0, h * (1.0 - give) / 2.0);
        let shape = rounded(x + dw, y + dh, w - dw * 2.0, h - dh * 2.0, h / 2.0);
        c.fill(shape, WHITE, if main { 1.0 - 0.10 * hover } else { 0.16 + 0.08 * hover });
        c.centred(x + w / 2.0, y + 34.0, label, BUTTON, if main { 0 } else { WHITE }, 1.0);
        self.touch(c, action, x, y, w, h, h / 2.0);
    }

    fn switch(&mut self, c: &mut Canvas, action: Action, y: f32, label: &str) {
        let now = if action == Action::Shortcut { self.shortcut } else { self.forget };
        let on = self.eased(action, 2, now);
        c.text(EDGE + 22.0, y + 33.5, label, LABEL, WHITE, 1.0);
        let (w, h) = (50.0, 30.0);
        let (x, top) = (EDGE + FULL - 18.0 - w, y + 13.0);
        c.fill(rounded(x, top, w, h, h / 2.0), WHITE, 0.22 * (1.0 - on));
        c.fill(rounded(x, top, w, h, h / 2.0), 0x34C759, on);
        c.fill(rounded(x + 2.0 + 20.0 * on, top + 2.0, 26.0, 26.0, 13.0), WHITE, 1.0);
        if self.focus == Some(action) {
            c.line(rounded(x - 4.0, top - 4.0, w + 8.0, h + 8.0, h / 2.0 + 4.0), 2.0, WHITE, 0.95);
        }
        // The whole row flips it.
        self.hits.push(Hit { action, x: EDGE, y, w: FULL, h: 56.0 });
    }
}

fn wrap(c: &Canvas, text: &str, t: Type, room: f32) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    for word in text.split_whitespace() {
        match lines.last_mut() {
            Some(line) if c.measure(&format!("{line} {word}"), t) <= room => {
                line.push(' ');
                line.push_str(word);
            }
            _ => lines.push(word.into()),
        }
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    fn drawn(job: Job) -> (Ui, Pixmap) {
        let mut ui = Ui::new(job, "1.0".into(), 5_000_000, "C:\\Apps\\BitChord".into());
        let mut to = Pixmap::new(WIDTH as u32, HEIGHT as u32).unwrap();
        ui.draw(&mut to, 1.0);
        (ui, to)
    }

    #[test]
    fn enter_does_the_pages_main_thing_and_tab_reaches_the_rest() {
        let (mut ui, _) = drawn(Job::Install);
        assert_eq!(ui.key(Key::Press), Some(Action::Go));
        assert_eq!(ui.key(Key::Tab), None);
        assert_eq!(ui.key(Key::Press), Some(Action::ChooseFolder));
        ui.key(Key::Tab);
        assert_eq!(ui.key(Key::Press), None);
        assert!(!ui.shortcut);
    }

    #[test]
    fn work_that_cannot_stop_offers_no_way_to() {
        let (mut ui, mut to) = drawn(Job::Install);
        ui.show(Page::Working);
        ui.tick(1.0);
        ui.draw(&mut to, 1.0);
        assert_eq!(ui.key(Key::Escape), Some(Action::Cancel));
        ui.settled = true;
        ui.draw(&mut to, 1.0);
        assert_eq!(ui.key(Key::Escape), None);
        ui.move_to(WIDTH - 10.0, 10.0);
        ui.press();
        assert_eq!(ui.release(), None, "nor does the window's close button");
    }

    #[test]
    fn a_new_page_answers_a_mouse_that_has_not_moved() {
        let (mut ui, mut to) = drawn(Job::Update);
        ui.move_to(100.0, 460.0);
        ui.show(Page::Open);
        ui.tick(1.0);
        ui.draw(&mut to, 1.0);
        ui.press();
        assert_eq!(ui.release(), Some(Action::CloseApp));
    }

    #[test]
    fn a_press_let_go_elsewhere_does_nothing() {
        let (mut ui, _) = drawn(Job::Uninstall);
        assert!(ui.move_to(100.0, 460.0));
        ui.press();
        ui.move_to(700.0, 460.0);
        assert_eq!(ui.release(), None);
        ui.press();
        assert_eq!(ui.release(), Some(Action::Leave));
    }
}
