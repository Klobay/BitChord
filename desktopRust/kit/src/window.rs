//! The window: events in, frames out, and nothing at all while nothing changes.
use crate::geom::*;
use crate::image::Images;
use crate::modifier::Cursor;
use crate::text::Fonts;
use crate::ui::*;
use std::collections::VecDeque;
use std::rc::Rc;
use std::panic::{catch_unwind, resume_unwind, AssertUnwindSafe};
use std::sync::Arc;
use std::time::{Duration, Instant};
use winit::application::ApplicationHandler;
use winit::dpi::{LogicalPosition, LogicalSize, PhysicalPosition, PhysicalSize};
use winit::event::{ElementState, Ime, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::keyboard::{KeyCode, ModifiersState, NamedKey, PhysicalKey};
use winit::window::{CursorIcon, Fullscreen, Icon as WinIcon, ResizeDirection, Window, WindowId};

/// What the app wants of its window.
#[derive(Clone, Debug)]
pub enum Cmd {
    Minimize,
    Maximize(bool),
    Fullscreen(bool),
    Close,
    Hide,
    Show,
    Quit,
    Title(String),
    /// Takes hold of the window, as by its title bar.
    Drag,
    Size(f32, f32),
    LeastSize(f32, f32),
    OnTop(bool),
}
#[derive(Default)]
pub struct Win {
    pub cmds: VecDeque<Cmd>,
    pub maximized: bool,
    pub minimized: bool,
    pub fullscreen: bool,
    pub hidden: bool,
    /// The window's own handle, for what only the system can do.
    pub handle: isize,
    /// The system asks for dark windows.
    pub dark: bool,
    /// Where it is, dp.
    pub place: Option<(i32, i32, u32, u32)>,
    pub gpu: String,
}
impl Win {
    pub fn cmd(&mut self, c: Cmd) {
        self.cmds.push_back(c);
    }
}

pub struct Setup {
    pub title: String,
    pub size: (f32, f32),
    pub least: (f32, f32),
    /// Physical position and size from the last time, and whether it filled the screen.
    pub place: Option<(i32, i32, u32, u32)>,
    pub maximized: bool,
    /// Draws its own title bar.
    pub frameless: bool,
    pub icon: Option<(Vec<u8>, u32, u32)>,
    pub background: Color,
    pub hidden: bool,
}
pub trait App {
    /// Something woke the app: take in what other threads finished. True if the screen may have changed.
    fn wake(&mut self, ui: &mut Ui) -> bool;
    fn ui(&mut self, ui: &mut Ui);
    /// The window is to be closed: by its button, or by the system.
    fn close(&mut self, ui: &mut Ui) { ui.win.cmd(Cmd::Quit) }
    fn closed(&mut self, _ui: &mut Ui) {}
    /// Frames keep failing, this many in a row: whatever is shown should be left.
    fn stuck(&mut self, _times: u32) {}
}
pub type Waker = Arc<dyn Fn() + Send + Sync>;

/// Something frames are drawn on.
trait Screen {
    fn draw(&mut self, w: u32, h: u32, f: &mut dyn FnMut(&skia_safe::Canvas)) -> bool;
    /// What it holds on to, bytes.
    fn holds(&self) -> usize { 0 }
    /// How long the screen shows each picture, s.
    fn rate(&mut self, _period: f64) {}
    /// As if the graphics card had gone, for trying that out.
    fn lose(&mut self) {}
    /// Lets go of what it can while the window is out of sight.
    fn rest(&mut self) {}
    fn paced(&self) -> bool;
    fn name(&self) -> String;
}
/// The time things move by. The screen shows pictures at even distances, but the moment one is begun wavers by
/// some milliseconds; moving by that moment would make everything tremble a little. So time goes on by whole
/// pictures while they follow each other, and is only nudged towards the real one.
struct Clock { at: f64 }
impl Clock {
    fn step(&mut self, real: f64, period: f64) -> f64 {
        let since = real - self.at;
        self.at = if !(-0.05..0.1).contains(&since) { real.max(self.at) } else {
            let next = self.at + (since / period).round().max(1.0) * period;
            next + (real - next) * 0.08
        };
        self.at
    }
}
/// When to draw again for something wanted at `wake`: with a whole picture of the screen, so that what asks for
/// frames now and then gets them evenly, and several that ask get the same one.
fn whole(now: f64, wake: f64, period: f64) -> f64 { now + (((wake - now) / period - 0.1).ceil().max(1.0) * period) }

struct Runner<A: App> {
    setup: Setup,
    make: Option<Box<dyn FnOnce(&mut Ui, Waker) -> A>>,
    app: Option<A>,
    ui: Ui,
    window: Option<Arc<Window>>,
    screen: Option<Box<dyn Screen>>,
    /// When there was nothing to draw on any more, and how often one was asked for since.
    lost: Option<(f64, u32)>,
    /// When to lose it on purpose: `BITCHORD_LOSE`, in seconds.
    break_at: Option<f64>,
    start: Instant,
    mods: ModifiersState,
    want: bool,
    next: f64,
    drawn: f64,
    clock: Clock,
    /// When it was last asked how often the screen shows a picture.
    rated: f64,
    pace: Pace,
    /// How many frames in a row could not be made.
    failed: u32,
    shown: bool,
    occluded: bool,
    /// Whether other windows hid it all when last looked, and when that was.
    under: (bool, f64),
    resting: bool,
    ime: bool,
    cursor: Cursor,
    edge: Option<ResizeDirection>,
    edge_icon: bool,
    waker: Waker,
}

pub fn run<A: App + 'static>(
    setup: Setup, fonts: Rc<dyn Fn(&str) -> Option<&'static [u8]>>, images: impl FnOnce(Waker) -> Images,
    make: impl FnOnce(&mut Ui, Waker) -> A + 'static,
) {
    let events = EventLoop::<()>::with_user_event().build().expect("no display");
    let proxy: EventLoopProxy<()> = events.create_proxy();
    let proxy = std::sync::Mutex::new(proxy);
    let waker: Waker = Arc::new(move || { let _ = proxy.lock().unwrap_or_else(|e| e.into_inner()).send_event(()); });
    let fonts = Fonts::new(fonts);
    if cfg!(windows) { fonts.warm_up() }
    let ui = Ui::new(fonts, images(waker.clone()));
    let mut r = Runner {
        setup, make: Some(Box::new(make)), app: None, ui, window: None, screen: None, lost: None, break_at: std::env::var("BITCHORD_LOSE").ok().and_then(|s| s.parse().ok()), start: Instant::now(), mods: Default::default(),
        want: true, next: f64::INFINITY, drawn: 0.0, clock: Clock { at: 0.0 }, rated: f64::NEG_INFINITY, failed: 0, pace: Pace { on: std::env::var_os("BITCHORD_FRAMES").is_some(), ..Pace::default() }, shown: false, occluded: false, under: (false, 0.0), resting: false, ime: false, cursor: Cursor::Arrow,
        edge: None, edge_icon: false, waker,
    };
    events.run_app(&mut r).expect("the window's loop failed");
    if let Some(a) = &mut r.app {
        a.closed(&mut r.ui);
    }
}

impl<A: App> Runner<A> {
    fn now(&self) -> f64 {
        self.start.elapsed().as_secs_f64()
    }
    fn push(&mut self, e: Event) {
        self.ui.push(e);
        self.ask();
    }
    fn ask(&mut self) {
        self.want = true;
    }
    fn close(&mut self) {
        if let Some(a) = &mut self.app { a.close(&mut self.ui) }
    }
    fn scale(&self) -> f32 {
        self.window.as_ref().map_or(1.0, |w| w.scale_factor() as f32)
    }
    /// Whether nothing of it can be seen for other windows. Then it only keeps up with what it shows, a few times
    /// a second: enough for its small picture in the taskbar.
    fn covered(&mut self, window: &Window) -> bool {
        let now = self.now();
        if self.ui.input.focused { self.under = (false, now) } else if !(0.0..0.24).contains(&(now - self.under.1)) { self.under = (hidden_by_others(window), now) }
        self.under.0
    }
    /// The graphics card went away under it: its driver was changed or gave up, or the computer slept. All that was
    /// on it is gone, and has to be let go of before anything new can draw in this window.
    fn lose(&mut self) {
        self.ui.images.upload = None;
        self.ui.images.clear();
        self.ui.forget_pictures();
        self.screen = None;
        self.lost = Some((self.now(), 0));
    }
    /// Another to draw on, once there is one: it may take the system some seconds. Until then it is asked twice a
    /// second, and the slow way of drawing is only taken when the quick one stays away.
    fn find_screen(&mut self, window: &Arc<Window>) -> bool {
        let (now, (since, tries)) = (self.now(), self.lost.unwrap_or_default());
        match open_screen(window, &mut self.ui, tries >= 6) {
            Some(s) => {
                eprintln!("drawing again after {:.1} s, on {}", now - since, s.name());
                self.ui.win.gpu = s.name();
                self.screen = Some(s);
                (self.lost, self.rated) = (None, f64::NEG_INFINITY);
                true
            }
            None => {
                self.lost = Some((since, tries + 1));
                self.next = now + 0.5;
                false
            }
        }
    }
    fn out_of_sight(&self) -> bool {
        self.ui.win.minimized || self.ui.win.hidden || self.occluded
    }
    fn frame(&mut self, el: &ActiveEventLoop) {
        let Some(window) = self.window.clone() else { return };
        self.want = false;
        self.next = f64::INFINITY;
        let size = window.inner_size();
        self.ui.win.maximized = window.is_maximized();
        self.ui.win.fullscreen = window.fullscreen().is_some();
        if !self.ui.win.maximized && !self.ui.win.fullscreen && size.width > 0 {
            if let Ok(p) = window.outer_position() {
                self.ui.win.place = Some((p.x, p.y, size.width, size.height));
            }
        }
        if size.width == 0 || size.height == 0 || self.out_of_sight() {
            if !self.resting {
                self.resting = true;
                self.ui.images.clear();
                self.ui.fonts.forget();
                if let Some(s) = &mut self.screen { s.rest() }
                skia_safe::graphics::purge_all_caches();
                crate::memory::sleep();
            }
            self.commands(el);
            return;
        }
        self.resting = false;
        if self.screen.is_none() && !self.find_screen(&window) { return }
        let paced = self.screen.as_ref().is_some_and(|s| s.paced());
        let real = self.now();
        if real - self.rated > 5.0 {
            self.rated = real;
            let rate = window.current_monitor().and_then(|m| m.refresh_rate_millihertz()).filter(|_| paced);
            self.ui.period = 1000.0 / rate.map_or(60_000.0, |r| r.clamp(24_000, 500_000) as f64);
            if let Some(s) = &mut self.screen { s.rate(self.ui.period) }
        }
        let now = if paced { self.clock.step(real, self.ui.period) } else { real };
        let dp = window.scale_factor() as f32;
        let Some(app) = &mut self.app else { return };
        if self.break_at.is_some_and(|t| real > t) { self.break_at = None; if let Some(s) = &mut self.screen { s.lose() } }
        self.ui.soft = self.screen.as_ref().is_some_and(|s| !s.paced());
        // A mistake costs a frame, not the music. Only when none comes out any more is it over.
        let done = catch_unwind(AssertUnwindSafe(|| self.ui.frame(now, size.width as f32, size.height as f32, dp, &mut |ui| app.ui(ui))));
        self.failed = match done {
            Ok(()) => 0,
            Err(e) if self.failed >= 40 => resume_unwind(e),
            Err(_) => self.failed + 1,
        };
        if self.failed > 0 {
            self.ui.after_panic();
            if self.failed % 8 == 0 { let _ = catch_unwind(AssertUnwindSafe(|| app.stuck(self.failed))); }
            self.next = real + 0.05;
            return
        }
        let built = self.start.elapsed().as_secs_f64();
        let ui = &mut self.ui;
        let back = self.setup.background;
        let ok = self.screen.as_mut().unwrap().draw(size.width, size.height, &mut |c| {
            c.clear(back);
            if catch_unwind(AssertUnwindSafe(|| ui.paint(c))).is_err() { c.restore_to_count(1); }
        });
        if !ok {
            self.lose();
            self.next = real + 0.05;
            return
        }
        self.drawn = real;
        if self.pace.on { let done = self.now(); if self.pace.add(real, built, done, self.ui.period, self.ui.busy) {
            let heap = crate::memory::heap().map(|(used, held)| format!(", heap {} of {} MB", used >> 20, held >> 20)).unwrap_or_default();
            eprintln!("      {}, graphics {} MB{heap}", self.ui.holds(), self.screen.as_ref().map_or(0, |s| s.holds()) >> 20);
        } }
        if !self.shown {
            self.shown = true;
            crate::memory::keep_tidy();
            if !self.setup.hidden {
                window.set_visible(true);
                window.focus_window();
            }
        }
        crate::memory::MOVING.store(self.ui.busy, std::sync::atomic::Ordering::Relaxed);
        if self.ui.busy {
            self.next = if self.covered(&window) { real + 0.25 } else if paced { real } else { real + 1.0 / 60.0 };
        } else if self.ui.wake.is_finite() {
            // A little early: the wait is never shorter than asked for.
            self.next = real + (whole(now, self.ui.wake, self.ui.period) - now) - 0.001;
            if self.next < real + 0.25 && self.covered(&window) { self.next = real + 0.25 }
        }
        if self.edge.is_none() && (self.ui.cursor != self.cursor || self.edge_icon) {
            self.cursor = self.ui.cursor;
            self.edge_icon = false;
            window.set_cursor_visible(self.cursor != Cursor::None);
            window.set_cursor(match self.cursor {
                Cursor::Hand => CursorIcon::Pointer,
                Cursor::Text => CursorIcon::Text,
                _ => CursorIcon::Default,
            });
        }
        if self.ui.caret.is_some() != self.ime {
            self.ime = self.ui.caret.is_some();
            window.set_ime_allowed(self.ime);
        }
        if let Some(b) = self.ui.caret {
            window.set_ime_cursor_area(PhysicalPosition::new(b.0, b.1), PhysicalSize::new(b.w().max(1.0), b.h().max(1.0)));
        }
        self.commands(el);
    }
    fn commands(&mut self, el: &ActiveEventLoop) {
        let Some(window) = self.window.clone() else { return };
        while let Some(c) = self.ui.win.cmds.pop_front() {
            match c {
                Cmd::Minimize => window.set_minimized(true),
                Cmd::Maximize(on) => window.set_maximized(on),
                Cmd::Fullscreen(on) => window.set_fullscreen(on.then_some(Fullscreen::Borderless(None))),
                Cmd::Close => self.close(),
                Cmd::Hide => { self.ui.win.hidden = true; window.set_visible(false); self.ask() }
                Cmd::Show => {
                    self.ui.win.hidden = false;
                    window.set_visible(true);
                    window.set_minimized(false);
                    window.focus_window();
                    self.ask();
                }
                Cmd::Quit => el.exit(),
                Cmd::Title(t) => window.set_title(&t),
                Cmd::Drag => { let _ = window.drag_window(); self.ui.release() }
                Cmd::Size(w, h) => { let _ = window.request_inner_size(LogicalSize::new(w, h)); }
                Cmd::LeastSize(w, h) => window.set_min_inner_size(Some(LogicalSize::new(w, h))),
                Cmd::OnTop(on) => window.set_window_level(if on { winit::window::WindowLevel::AlwaysOnTop } else { winit::window::WindowLevel::Normal }),
            }
        }
    }
    /// Which edge of a frameless window the pointer is at.
    fn edge_at(&self, x: f32, y: f32) -> Option<ResizeDirection> {
        let window = self.window.as_ref()?;
        if !self.setup.frameless || window.is_maximized() || window.fullscreen().is_some() { return None }
        let s = window.inner_size();
        let (w, h, e) = (s.width as f32, s.height as f32, 5.0 * self.scale());
        let c = e * 2.5;
        use ResizeDirection::*;
        let (l, r, t, b) = (x < e, x >= w - e, y < e, y >= h - e);
        let (nl, nr, nt, nb) = (x < c, x >= w - c, y < c, y >= h - c);
        Some(match () {
            _ if (l && nt) || (t && nl) => NorthWest,
            _ if (r && nt) || (t && nr) => NorthEast,
            _ if (l && nb) || (b && nl) => SouthWest,
            _ if (r && nb) || (b && nr) => SouthEast,
            _ if l => West,
            _ if r => East,
            _ if t => North,
            _ if b => South,
            _ => return None,
        })
    }
}

fn key_of(e: &winit::event::KeyEvent) -> Option<Key> {
    use winit::keyboard::Key as K;
    if let K::Named(n) = &e.logical_key {
        let k = match n {
            NamedKey::Enter => Key::Enter, NamedKey::Escape => Key::Escape, NamedKey::Space => Key::Space, NamedKey::Tab => Key::Tab,
            NamedKey::Backspace => Key::Back, NamedKey::Delete => Key::Delete, NamedKey::ArrowLeft => Key::Left,
            NamedKey::ArrowRight => Key::Right, NamedKey::ArrowUp => Key::Up, NamedKey::ArrowDown => Key::Down,
            NamedKey::Home => Key::Home, NamedKey::End => Key::End, NamedKey::PageUp => Key::PageUp, NamedKey::PageDown => Key::PageDown,
            NamedKey::F1 => Key::F(1), NamedKey::F5 => Key::F(5), NamedKey::F11 => Key::F(11),
            NamedKey::MediaPlayPause => Key::MediaPlay, NamedKey::MediaTrackNext => Key::MediaNext,
            NamedKey::MediaTrackPrevious => Key::MediaPrevious, NamedKey::MediaStop => Key::MediaStop,
            NamedKey::BrowserBack => Key::BrowserBack, NamedKey::BrowserForward => Key::BrowserForward,
            _ => return None,
        };
        return Some(k);
    }
    // Shortcuts go by where the key is when the layout has no Latin letters.
    if let K::Character(s) = &e.logical_key {
        let c = s.chars().next()?;
        if c.is_ascii() { return Some(Key::Char(c.to_ascii_lowercase())) }
    }
    let PhysicalKey::Code(code) = e.physical_key else { return None };
    let name = format!("{code:?}");
    if let Some(c) = name.strip_prefix("Key") { return Some(Key::Char(c.chars().next()?.to_ascii_lowercase())) }
    if let Some(c) = name.strip_prefix("Digit") { return Some(Key::Char(c.chars().next()?)) }
    match code { KeyCode::Comma => Some(Key::Char(',')), KeyCode::Slash => Some(Key::Char('/')), _ => None }
}

impl<A: App> ApplicationHandler<()> for Runner<A> {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        if self.window.is_some() { return }
        let s = &self.setup;
        let mut a = Window::default_attributes().with_title(&s.title).with_visible(false).with_decorations(!s.frameless)
            .with_min_inner_size(LogicalSize::new(s.least.0, s.least.1));
        // A place on a screen that has since gone would leave the window out of reach.
        let on_screen = s.place.filter(|p| {
            el.available_monitors().any(|m| {
                let (at, size) = (m.position(), m.size());
                p.0 + p.2 as i32 > at.x + 60 && p.0 < at.x + size.width as i32 - 60 && p.1 >= at.y - 10 && p.1 < at.y + size.height as i32 - 60
            })
        });
        if let Some((x, y, w, h)) = on_screen {
            a = a.with_position(PhysicalPosition::new(x, y)).with_inner_size(PhysicalSize::new(w, h));
        } else {
            a = a.with_inner_size(LogicalSize::new(s.size.0, s.size.1));
            if let Some(m) = el.primary_monitor() {
                let k = m.scale_factor();
                let (mw, mh) = (m.size().width as f64 / k, m.size().height as f64 / k);
                let (w, h) = ((s.size.0 as f64).min(mw * 0.94), (s.size.1 as f64).min(mh * 0.9));
                a = a.with_inner_size(LogicalSize::new(w, h))
                    .with_position(LogicalPosition::new(m.position().x as f64 / k + (mw - w) / 2.0, m.position().y as f64 / k + ((mh - h) / 2.0).max(0.0)));
            }
        }
        if s.maximized { a = a.with_maximized(true) }
        if let Some((px, w, h)) = &s.icon { a = a.with_window_icon(WinIcon::from_rgba(px.clone(), *w, *h).ok()) }
        #[cfg(windows)]
        {
            use winit::platform::windows::WindowAttributesExtWindows;
            use winit::platform::windows::IconExtWindows;
            // The program's own picture, for the taskbar and for switching windows.
            if s.icon.is_none() { a = a.with_window_icon(WinIcon::from_resource(1, None).ok()).with_taskbar_icon(WinIcon::from_resource(1, Some(PhysicalSize::new(256, 256))).ok()) }
            a = a.with_undecorated_shadow(true).with_no_redirection_bitmap(false);
        }
        let window = Arc::new(el.create_window(a).expect("no window"));
        self.screen = Some(open_screen(&window, &mut self.ui, true).expect("Direct3D 12 can't be opened"));
        self.ui.win.gpu = self.screen.as_ref().unwrap().name();
        #[cfg(windows)]
        {
            use raw_window_handle::{HasWindowHandle, RawWindowHandle};
            if let Ok(h) = window.window_handle() {
                if let RawWindowHandle::Win32(h) = h.as_raw() { self.ui.win.handle = h.hwnd.get() }
            }
        }
        self.ui.win.dark = window.theme() != Some(winit::window::Theme::Light);
        self.window = Some(window);
        self.app = Some((self.make.take().unwrap())(&mut self.ui, self.waker.clone()));
        self.frame(el);
    }
    fn user_event(&mut self, _: &ActiveEventLoop, _: ()) {
        let now = self.now();
        self.ui.now = self.ui.now.max(now.min(self.ui.now + 0.0));
        if let Some(a) = &mut self.app {
            let any = catch_unwind(AssertUnwindSafe(|| a.wake(&mut self.ui))).unwrap_or(true);
            if any || self.ui.images.waiting() { self.want = true }
        }
    }
    fn about_to_wait(&mut self, el: &ActiveEventLoop) {
        let now = self.now();
        // Without the screen's own pace, no more than sixty a second.
        let paced = self.screen.as_ref().is_some_and(|s| s.paced());
        let soonest = if paced { 0.0 } else { self.drawn + 1.0 / 60.0 };
        if (self.want && now >= soonest) || now >= self.next {
            self.frame(el);
        }
        let now = self.now();
        let soonest = if paced { 0.0 } else { self.drawn + 1.0 / 60.0 };
        let next = if self.want { soonest } else { self.next };
        if self.want && !self.ui.win.cmds.is_empty() { self.commands(el) }
        el.set_control_flow(if next <= now {
            ControlFlow::Poll
        } else if next.is_finite() {
            ControlFlow::WaitUntil(self.start + Duration::from_secs_f64(next))
        } else {
            ControlFlow::Wait
        });
    }
    fn window_event(&mut self, el: &ActiveEventLoop, _: WindowId, e: WindowEvent) {
        match e {
            WindowEvent::CloseRequested => { self.close(); self.commands(el) }
            WindowEvent::Resized(s) => {
                self.ui.win.minimized = s.width == 0 || s.height == 0 || self.window.as_ref().and_then(|w| w.is_minimized()) == Some(true);
                self.ask();
                // While an edge is being dragged the loop only hands out events, so it draws here.
                self.frame(el);
            }
            WindowEvent::Moved(_) => self.ask(),
            WindowEvent::ScaleFactorChanged { .. } => { self.ui.fonts.forget(); self.ask() }
            WindowEvent::ThemeChanged(t) => { self.ui.win.dark = t == winit::window::Theme::Dark; self.ask() }
            WindowEvent::RedrawRequested => self.ask(),
            WindowEvent::Occluded(on) => { self.occluded = on; self.ask() }
            WindowEvent::Focused(on) => {
                if on { self.ui.win.minimized = false }
                self.push(Event::Focus(on));
            }
            WindowEvent::CursorMoved { position, .. } => {
                let (x, y) = (position.x as f32, position.y as f32);
                let edge = if self.ui.pressing() { None } else { self.edge_at(x, y) };
                if edge != self.edge {
                    self.edge = edge;
                    if let (Some(e), Some(w)) = (edge, &self.window) {
                        self.edge_icon = true;
                        w.set_cursor(CursorIcon::from(e));
                    }
                }
                if edge.is_none() && !self.edge_icon && !self.want && self.ui.passes((x, y)) { return }
                self.push(if edge.is_some() { Event::Leave } else { Event::Move(x, y) });
            }
            WindowEvent::CursorLeft { .. } => self.push(Event::Leave),
            WindowEvent::MouseInput { state, button, .. } => {
                let b = match button {
                    MouseButton::Left => 0, MouseButton::Right => 1, MouseButton::Middle => 2, MouseButton::Back => 3, MouseButton::Forward => 4,
                    MouseButton::Other(_) => return,
                };
                if let (Some(e), 0, true, Some(w)) = (self.edge, b, state == ElementState::Pressed, &self.window) {
                    let _ = w.drag_resize_window(e);
                    self.edge = None;
                    self.edge_icon = true;
                    return;
                }
                self.push(if state == ElementState::Pressed { Event::Down(b) } else { Event::Up(b) });
            }
            WindowEvent::MouseWheel { delta, .. } => self.push(match delta {
                MouseScrollDelta::LineDelta(x, y) => Event::Wheel(-x, -y, false),
                MouseScrollDelta::PixelDelta(p) => Event::Wheel(-p.x as f32, -p.y as f32, true),
            }),
            WindowEvent::ModifiersChanged(m) => {
                self.mods = m.state();
                self.ui.set_mods(mods(self.mods));
            }
            WindowEvent::KeyboardInput { event, is_synthetic: false, .. } if event.state == ElementState::Pressed => {
                let m = mods(self.mods);
                if let Some(k) = key_of(&event) {
                    if !event.repeat || matches!(k, Key::Left | Key::Right | Key::Up | Key::Down | Key::Back | Key::Delete | Key::PageDown | Key::PageUp) {
                        self.push(Event::Key(k, m));
                    }
                }
                // AltGr arrives as Ctrl and Alt together and still types.
                if m.ctrl == m.alt {
                    if let Some(t) = event.text { self.push(Event::Typed(t.to_string())) }
                }
            }
            WindowEvent::Ime(Ime::Preedit(s, _)) => self.push(Event::Compose(s)),
            WindowEvent::Ime(Ime::Commit(s)) => self.push(Event::Typed(s)),
            _ => {}
        }
    }
}
fn mods(m: ModifiersState) -> Mods {
    Mods { ctrl: m.control_key(), shift: m.shift_key(), alt: m.alt_key() }
}

#[cfg(not(windows))]
fn hidden_by_others(_: &Window) -> bool { false }
/// Looks at places all over the window for one where it is on top.
#[cfg(windows)]
fn hidden_by_others(window: &Window) -> bool {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows::Win32::Foundation::{HWND, POINT};
    use windows::Win32::Graphics::Gdi::{MonitorFromPoint, MONITOR_DEFAULTTONULL};
    use windows::Win32::UI::WindowsAndMessaging::*;
    let Ok(RawWindowHandle::Win32(h)) = window.window_handle().map(|h| h.as_raw()) else { return false };
    let own = HWND(h.hwnd.get() as *mut _);
    let (Ok(at), size) = (window.outer_position(), window.outer_size()) else { return false };
    const ACROSS: i32 = 9;
    const DOWN: i32 = 7;
    for i in 0..ACROSS * DOWN {
        let part = |n: i32, of: i32, long: u32| 4 + (long as i32 - 8).max(0) * n / (of - 1);
        let p = POINT { x: at.x + part(i % ACROSS, ACROSS, size.width), y: at.y + part(i / ACROSS, DOWN, size.height) };
        unsafe {
            if MonitorFromPoint(p, MONITOR_DEFAULTTONULL).is_invalid() { continue }
            let top = GetAncestor(WindowFromPoint(p), GA_ROOT);
            // One that can be seen through hides nothing.
            let clear = WS_EX_LAYERED.0 | WS_EX_NOREDIRECTIONBITMAP.0 | WS_EX_TRANSPARENT.0;
            if top == own || top.is_invalid() || GetWindowLongW(top, GWL_EXSTYLE) as u32 & clear != 0 { return false }
        }
    }
    true
}

/// `slow`: without a graphics card it will do too.
fn open_screen(window: &Arc<Window>, ui: &mut Ui, slow: bool) -> Option<Box<dyn Screen>> {
    let _ = (&ui, slow);
    #[cfg(windows)]
    {
        let forced = std::env::var("BITCHORD_RENDER").unwrap_or_default();
        crate::shaders::take_over();
        for software in [false, true] {
            if !software && forced == "software" || software && !slow && forced != "software" { continue }
            match d3d::Direct::open(window, software) {
                Ok(d) => {
                    ui.images.upload = Some(d.uploader());
                    ui.images.clear();
                    return Some(Box::new(d));
                }
                Err(e) => eprintln!("Direct3D ({}): {e}", if software { "software" } else { "hardware" }),
            }
        }
        None
    }
    #[cfg(not(windows))]
    Some(Box::new(soft::Soft::open(window)))
}

#[cfg(not(windows))]
mod soft {
    use super::*;
    use skia_safe::{AlphaType, ColorType, ImageInfo};
    pub struct Soft {
        surface: softbuffer::Surface<Arc<Window>, Arc<Window>>,
        size: (u32, u32),
        gone: bool,
    }
    impl Soft {
        pub fn open(w: &Arc<Window>) -> Soft {
            let c = softbuffer::Context::new(w.clone()).unwrap();
            Soft { surface: softbuffer::Surface::new(&c, w.clone()).unwrap(), size: (0, 0), gone: false }
        }
    }
    impl Screen for Soft {
        fn draw(&mut self, w: u32, h: u32, f: &mut dyn FnMut(&skia_safe::Canvas)) -> bool {
            if self.gone { return false }
            if self.size != (w, h) {
                self.surface.resize(w.try_into().unwrap(), h.try_into().unwrap()).unwrap();
                self.size = (w, h);
            }
            let mut buffer = self.surface.buffer_mut().unwrap();
            {
                let info = ImageInfo::new((w as i32, h as i32), ColorType::BGRA8888, AlphaType::Opaque, None);
                let bytes = unsafe { std::slice::from_raw_parts_mut(buffer.as_mut_ptr() as *mut u8, buffer.len() * 4) };
                let mut s = skia_safe::surfaces::wrap_pixels(&info, bytes, w as usize * 4, None).unwrap();
                f(s.canvas());
            }
            buffer.present().is_ok()
        }
        fn lose(&mut self) { self.gone = true }
        fn paced(&self) -> bool { false }
        fn name(&self) -> String { "software".into() }
    }
}

#[cfg(windows)]
mod d3d {
    use super::*;
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use skia_safe::gpu::d3d::{BackendContext, TextureResourceInfo};
    use skia_safe::gpu::{self, DirectContext, Protected, SurfaceOrigin};
    use skia_safe::{ColorType, Surface};
    use std::cell::RefCell;
    use windows::core::Interface;
    use windows::Win32::Foundation::{CloseHandle, HANDLE, HWND, WAIT_OBJECT_0};
    use windows::Win32::System::Threading::WaitForSingleObjectEx;
    use windows::Win32::Graphics::Direct3D::D3D_FEATURE_LEVEL_11_0;
    use windows::Win32::Graphics::Direct3D12::*;
    use windows::Win32::Graphics::Dxgi::Common::*;
    use windows::Win32::Graphics::Dxgi::*;

    /// The chain says when it has room for another picture, which is when the screen has taken the last one.
    const FLAGS: DXGI_SWAP_CHAIN_FLAG = DXGI_SWAP_CHAIN_FLAG_FRAME_LATENCY_WAITABLE_OBJECT;
    pub struct Direct {
        chain: IDXGISwapChain3,
        /// Told whenever the screen has taken a picture.
        room: HANDLE,
        /// The last picture wasn't waited for to the end.
        owed: bool,
        first: bool,
        /// How many pictures may be on their way: one, so that what is shown is as new as can be; two when the
        /// graphics card needs more than its share of the time and would otherwise miss every other one.
        ahead: u32,
        late: u32,
        good: u32,
        last: Instant,
        period: f64,
        context: Rc<RefCell<DirectContext>>,
        surfaces: Vec<Surface>,
        size: (u32, u32),
        name: String,
        gone: bool,
    }
    impl Direct {
        pub fn open(window: &Arc<Window>, software: bool) -> Result<Direct, String> {
            let hwnd = match window.window_handle().map_err(|e| e.to_string())?.as_raw() {
                RawWindowHandle::Win32(h) => HWND(h.hwnd.get() as *mut _),
                _ => return Err("not a Windows window".into()),
            };
            let said = |e: windows::core::Error| e.message().to_string();
            unsafe {
                let factory: IDXGIFactory4 = CreateDXGIFactory1().map_err(said)?;
                let mut found: Option<(IDXGIAdapter1, ID3D12Device, String)> = None;
                if software {
                    let a: IDXGIAdapter1 = factory.EnumWarpAdapter().map_err(said)?;
                    let mut d = None;
                    D3D12CreateDevice(&a, D3D_FEATURE_LEVEL_11_0, &mut d).map_err(said)?;
                    found = d.map(|d| (a, d, "software".into()));
                } else {
                    // The one that saves power is quick enough and leaves the other to games.
                    let six = factory.cast::<IDXGIFactory6>().ok();
                    for i in 0..8 {
                        let a: Result<IDXGIAdapter1, _> = match &six {
                            Some(f) => f.EnumAdapterByGpuPreference(i, DXGI_GPU_PREFERENCE_MINIMUM_POWER),
                            None => factory.EnumAdapters1(i),
                        };
                        let Ok(a) = a else { break };
                        let Ok(desc) = a.GetDesc1() else { continue };
                        if desc.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 != 0 { continue }
                        let mut d = None;
                        if D3D12CreateDevice(&a, D3D_FEATURE_LEVEL_11_0, &mut d).is_ok() {
                            let end = desc.Description.iter().position(|c| *c == 0).unwrap_or(desc.Description.len());
                            found = d.map(|d| (a, d, String::from_utf16_lossy(&desc.Description[..end])));
                            break;
                        }
                    }
                }
                let (adapter, device, name) = found.ok_or("no graphics card for it")?;
                let queue: ID3D12CommandQueue = device.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC::default()).map_err(said)?;
                let back = BackendContext { adapter, device, queue, memory_allocator: None, protected_context: Protected::No };
                let context = gpu::direct_contexts::make_d3d(&back, None).ok_or("the drawing engine refused it")?;
                let s = window.inner_size();
                let size = (s.width.max(1), s.height.max(1));
                let desc = DXGI_SWAP_CHAIN_DESC1 {
                    Width: size.0, Height: size.1, Format: DXGI_FORMAT_R8G8B8A8_UNORM, BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
                    BufferCount: 2, SwapEffect: DXGI_SWAP_EFFECT_FLIP_DISCARD, Scaling: DXGI_SCALING_NONE, Flags: FLAGS.0 as u32,
                    SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 }, ..Default::default()
                };
                let chain: IDXGISwapChain3 = factory.CreateSwapChainForHwnd(&back.queue, hwnd, &desc, None, None).map_err(said)?.cast().map_err(said)?;
                let _ = factory.MakeWindowAssociation(hwnd, DXGI_MWA_NO_ALT_ENTER);
                chain.SetMaximumFrameLatency(1).map_err(said)?;
                let room = chain.GetFrameLatencyWaitableObject();
                let mut d = Direct { chain, room, owed: true, first: true, ahead: 1, late: 0, good: 0, last: Instant::now(), period: 1.0 / 60.0, context: Rc::new(RefCell::new(context)), surfaces: vec![], size, name, gone: false };
                d.wrap()?;
                d.room_for(size);
                Ok(d)
            }
        }
        fn wrap(&mut self) -> Result<(), String> {
            let mut context = self.context.borrow_mut();
            for i in 0..self.ahead + 1 {
                let resource = unsafe { self.chain.GetBuffer(i) }.map_err(|e| e.message().to_string())?;
                let target = gpu::backend_render_targets::make_d3d((self.size.0 as i32, self.size.1 as i32), &TextureResourceInfo {
                    resource, alloc: None, resource_state: D3D12_RESOURCE_STATE_COMMON, format: DXGI_FORMAT_R8G8B8A8_UNORM,
                    sample_count: 1, level_count: 1, sample_quality_pattern: 0, protected: Protected::No,
                });
                let s = gpu::surfaces::wrap_backend_render_target(&mut context, &target, SurfaceOrigin::TopLeft, ColorType::RGBA8888, None, None)
                    .ok_or("the window's picture can't be drawn on")?;
                self.surfaces.push(s);
            }
            Ok(())
        }
        pub fn uploader(&self) -> Box<dyn Fn(&skia_safe::Image) -> Option<skia_safe::Image>> {
            let context = self.context.clone();
            Box::new(move |i| gpu::images::texture_from_image(&mut context.borrow_mut(), i, gpu::Mipmapped::Yes, gpu::Budgeted::No))
        }
    }
    impl Direct {
        fn fit(&mut self, w: u32, h: u32) -> bool {
            self.surfaces.clear();
            let _ = self.context.borrow_mut().flush_submit_and_sync_cpu();
            self.size = (w, h);
            self.room_for((w, h));
            unsafe { self.chain.ResizeBuffers(self.ahead + 1, w, h, DXGI_FORMAT_R8G8B8A8_UNORM, FLAGS) }.is_ok() && self.wrap().is_ok()
        }
        /// What the drawing engine may keep to use again: six pictures as large as the window, and never so little that it
        /// makes the same things over and over. What isn't used goes after a few seconds anyway.
        fn room_for(&self, (w, h): (u32, u32)) { self.context.borrow_mut().set_resource_cache_limit((w as usize * h as usize * 24).clamp(96 << 20, 192 << 20)) }
        /// Until the screen has taken a picture, but no longer than this: a window nobody sees may never be told.
        fn wait(&mut self, ms: u32) { self.owed = unsafe { WaitForSingleObjectEx(self.room, ms, false) } != WAIT_OBJECT_0 }
        /// Watches whether pictures come late though they were asked for in time.
        fn watch(&mut self, began: Instant, asked: Instant) {
            let done = Instant::now();
            // Only while one follows another.
            if self.ahead == 1 && (began - self.last).as_secs_f64() < 0.004 {
                let (all, own) = ((done - self.last).as_secs_f64(), (asked - self.last).as_secs_f64());
                if all > self.period * 1.5 && own < self.period * 0.9 { self.late += 1; self.good = 0 } else { self.good += 1 }
                if self.good > 120 { self.late = 0 }
                if self.late >= 6 {
                    self.ahead = 2;
                    unsafe { let _ = self.chain.SetMaximumFrameLatency(2); }
                    let (w, h) = self.size;
                    self.fit(w, h);
                }
            }
            self.last = done;
        }
    }
    impl Drop for Direct {
        fn drop(&mut self) {
            self.surfaces.clear();
            // One that went away never finishes what it was given, and would keep the window's pictures for it.
            self.context.borrow_mut().abandon();
            unsafe { let _ = CloseHandle(self.room); }
        }
    }
    impl Screen for Direct {
        fn draw(&mut self, w: u32, h: u32, f: &mut dyn FnMut(&skia_safe::Canvas)) -> bool {
            let began = Instant::now();
            if self.gone { return false }
            if self.size != (w, h) && !self.fit(w, h) { return false }
            if self.owed { self.wait(100) }
            let i = unsafe { self.chain.GetCurrentBackBufferIndex() } as usize;
            let Some(s) = self.surfaces.get_mut(i) else { return false };
            f(s.canvas());
            if self.context.borrow_mut().flush_and_submit_surface(s, None).is_err() { return false }
            if unsafe { self.chain.Present(1, DXGI_PRESENT(0)) }.is_err() { return false }
            self.context.borrow_mut().perform_deferred_cleanup(Duration::from_secs(5), None);
            let asked = Instant::now();
            // Waited for here, so that whatever comes in meanwhile is part of the next picture.
            if self.first { self.first = false; self.owed = true } else { self.wait(50) }
            self.watch(began, asked);
            true
        }
        fn lose(&mut self) {
            self.gone = true;
            let Ok(b) = (unsafe { self.chain.GetBuffer::<ID3D12Resource>(0) }) else { return };
            let mut d: Option<ID3D12Device5> = None;
            unsafe { if b.GetDevice(&mut d).is_ok() { if let Some(d) = d { d.RemoveDevice() } } }
        }
        fn rate(&mut self, period: f64) { self.period = period }
        fn holds(&self) -> usize { self.context.borrow().resource_cache_usage().resource_bytes }
        fn rest(&mut self) {
            let mut c = self.context.borrow_mut();
            let _ = c.flush_submit_and_sync_cpu();
            c.free_gpu_resources();
        }
        fn paced(&self) -> bool { true }
        fn name(&self) -> String { self.name.clone() }
    }
}

/// How long frames take, written once a second when `BITCHORD_FRAMES` is set: also how many pictures of the screen
/// went by without one while something moved, and the longest that lasted.
#[derive(Default)]
struct Pace { on: bool, since: f64, frames: u32, build: f64, draw: f64, worst: f64, last: Option<f64>, missed: u32, gap: f64 }
impl Pace {
    fn add(&mut self, start: f64, built: f64, done: f64, period: f64, busy: bool) -> bool {
        self.frames += 1;
        self.build += built - start;
        self.draw += done - built;
        self.worst = self.worst.max(done - start);
        if built - start > 0.02 { eprintln!("a frame took {:.0} ms to build", (built - start) * 1000.0) }
        if let Some(last) = self.last {
            self.missed += ((done - last) / period - 0.5).floor().max(0.0) as u32;
            self.gap = self.gap.max(done - last);
        }
        self.last = busy.then_some(done);
        if done - self.since < 1.0 { return false }
        let each = |t: f64| t * 1000.0 / self.frames as f64;
        eprintln!("{} frames in {:.1} s: build {:.1} ms, draw {:.1} ms, worst {:.0} ms, missed {}, longest wait {:.0} ms", self.frames, done - self.since, each(self.build), each(self.draw), self.worst * 1000.0, self.missed, self.gap * 1000.0);
        *self = Pace { on: true, since: done, last: self.last, ..Pace::default() };
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn time_goes_on_evenly() {
        let period = 1.0 / 60.0;
        let mut c = Clock { at: 0.0 };
        let mut last = c.step(5.0, period);
        assert_eq!(last, 5.0);
        // Begun up to five milliseconds late, a different bit each time.
        for i in 1..600u32 {
            let real = 5.0 + i as f64 * period + (i * 7919 % 11) as f64 * 0.0005;
            let t = c.step(real, period);
            assert!((t - last - period).abs() < 0.0007, "{i}: {}", t - last);
            assert!((t - real).abs() < 0.008);
            last = t;
        }
        // Two pictures were missed.
        let t = c.step(last + 3.0 * period, period);
        assert!((t - last - 3.0 * period).abs() < 0.001);
        // A screen that isn't quite as quick as it says.
        for i in 1..600 { let real = t + i as f64 * 0.0168; let now = c.step(real, period); assert!((now - real).abs() < 0.004); }
    }
    #[test]
    fn timed_frames_come_with_the_screen() {
        let p = 1.0 / 60.0;
        for (wake, frames) in [(0.0, 1.0), (p, 1.0), (0.018, 1.0), (0.025, 2.0), (2.0 * p, 2.0), (1.0, 60.0)] { assert!((whole(3.0, 3.0 + wake, p) - 3.0 - frames * p).abs() < 1e-9, "{wake}") }
    }
}
