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
}
pub type Waker = Arc<dyn Fn() + Send + Sync>;

/// Something frames are drawn on.
trait Screen {
    fn draw(&mut self, w: u32, h: u32, f: &mut dyn FnMut(&skia_safe::Canvas)) -> bool;
    /// Lets go of what it can while the window is out of sight.
    fn rest(&mut self) {}
    fn paced(&self) -> bool;
    fn name(&self) -> String;
}

struct Runner<A: App> {
    setup: Setup,
    make: Option<Box<dyn FnOnce(&mut Ui, Waker) -> A>>,
    app: Option<A>,
    ui: Ui,
    window: Option<Arc<Window>>,
    screen: Option<Box<dyn Screen>>,
    start: Instant,
    mods: ModifiersState,
    want: bool,
    next: f64,
    drawn: f64,
    pace: Pace,
    /// How many frames in a row could not be made.
    failed: u32,
    shown: bool,
    occluded: bool,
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
    let waker: Waker = Arc::new(move || { let _ = proxy.lock().unwrap().send_event(()); });
    let ui = Ui::new(Fonts::new(fonts), images(waker.clone()));
    let mut r = Runner {
        setup, make: Some(Box::new(make)), app: None, ui, window: None, screen: None, start: Instant::now(), mods: Default::default(),
        want: true, next: f64::INFINITY, drawn: 0.0, failed: 0, pace: Pace { on: std::env::var_os("BITCHORD_FRAMES").is_some(), ..Pace::default() }, shown: false, occluded: false, resting: false, ime: false, cursor: Cursor::Arrow,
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
                if let Some(s) = &mut self.screen { s.rest() }
            }
            self.commands(el);
            return;
        }
        self.resting = false;
        let now = self.now();
        let dp = window.scale_factor() as f32;
        let Some(app) = &mut self.app else { return };
        self.ui.soft = self.screen.as_ref().is_some_and(|s| !s.paced());
        // A mistake costs a frame, not the music. Only when none comes out any more is it over.
        let done = catch_unwind(AssertUnwindSafe(|| self.ui.frame(now, size.width as f32, size.height as f32, dp, &mut |ui| app.ui(ui))));
        self.failed = match done {
            Ok(()) => 0,
            Err(e) if self.failed >= 20 => resume_unwind(e),
            Err(_) => self.failed + 1,
        };
        if self.failed > 0 {
            self.ui.after_panic();
            self.next = now + 0.05;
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
            // The graphics card went away under it; start again with a new one.
            self.screen = None;
            self.screen = Some(open_screen(&window, &mut self.ui));
            self.want = true;
        }
        self.drawn = now;
        if self.pace.on { let done = self.now(); self.pace.add(now, built, done) }
        if !self.shown {
            self.shown = true;
            if !self.setup.hidden {
                window.set_visible(true);
                window.focus_window();
            }
        }
        if self.ui.busy {
            self.next = if self.screen.as_ref().unwrap().paced() { now } else { now + 1.0 / 60.0 };
        } else if self.ui.wake.is_finite() {
            self.next = self.ui.wake.max(now + 0.004);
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
        self.screen = Some(open_screen(&window, &mut self.ui));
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
            if a.wake(&mut self.ui) || self.ui.images.waiting() { self.want = true }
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

fn open_screen(window: &Arc<Window>, ui: &mut Ui) -> Box<dyn Screen> {
    let _ = &ui;
    #[cfg(windows)]
    {
        let forced = std::env::var("BITCHORD_RENDER").unwrap_or_default();
        for software in [false, true] {
            if software == false && forced == "software" { continue }
            match d3d::Direct::open(window, software) {
                Ok(d) => {
                    ui.images.upload = Some(d.uploader());
                    ui.images.clear();
                    return Box::new(d);
                }
                Err(e) => eprintln!("Direct3D ({}): {e}", if software { "software" } else { "hardware" }),
            }
        }
        panic!("Direct3D 12 can't be opened");
    }
    #[cfg(not(windows))]
    Box::new(soft::Soft::open(window))
}

#[cfg(not(windows))]
mod soft {
    use super::*;
    use skia_safe::{AlphaType, ColorType, ImageInfo};
    pub struct Soft {
        surface: softbuffer::Surface<Arc<Window>, Arc<Window>>,
        size: (u32, u32),
    }
    impl Soft {
        pub fn open(w: &Arc<Window>) -> Soft {
            let c = softbuffer::Context::new(w.clone()).unwrap();
            Soft { surface: softbuffer::Surface::new(&c, w.clone()).unwrap(), size: (0, 0) }
        }
    }
    impl Screen for Soft {
        fn draw(&mut self, w: u32, h: u32, f: &mut dyn FnMut(&skia_safe::Canvas)) -> bool {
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
    use windows::Win32::Foundation::HWND;
    use windows::Win32::Graphics::Direct3D::D3D_FEATURE_LEVEL_11_0;
    use windows::Win32::Graphics::Direct3D12::*;
    use windows::Win32::Graphics::Dxgi::Common::*;
    use windows::Win32::Graphics::Dxgi::*;

    const BUFFERS: u32 = 2;
    pub struct Direct {
        chain: IDXGISwapChain3,
        context: Rc<RefCell<DirectContext>>,
        surfaces: Vec<Surface>,
        size: (u32, u32),
        name: String,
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
                let mut context = gpu::direct_contexts::make_d3d(&back, None).ok_or("the drawing engine refused it")?;
                context.set_resource_cache_limit(96 << 20);
                let s = window.inner_size();
                let size = (s.width.max(1), s.height.max(1));
                let desc = DXGI_SWAP_CHAIN_DESC1 {
                    Width: size.0, Height: size.1, Format: DXGI_FORMAT_R8G8B8A8_UNORM, BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
                    BufferCount: BUFFERS, SwapEffect: DXGI_SWAP_EFFECT_FLIP_DISCARD, Scaling: DXGI_SCALING_NONE,
                    SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 }, ..Default::default()
                };
                let chain: IDXGISwapChain3 = factory.CreateSwapChainForHwnd(&back.queue, hwnd, &desc, None, None).map_err(said)?.cast().map_err(said)?;
                let _ = factory.MakeWindowAssociation(hwnd, DXGI_MWA_NO_ALT_ENTER);
                let mut d = Direct { chain, context: Rc::new(RefCell::new(context)), surfaces: vec![], size, name };
                d.wrap()?;
                Ok(d)
            }
        }
        fn wrap(&mut self) -> Result<(), String> {
            let mut context = self.context.borrow_mut();
            for i in 0..BUFFERS {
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
    impl Screen for Direct {
        fn draw(&mut self, w: u32, h: u32, f: &mut dyn FnMut(&skia_safe::Canvas)) -> bool {
            if self.size != (w, h) {
                self.surfaces.clear();
                let _ = self.context.borrow_mut().flush_submit_and_sync_cpu();
                let ok = unsafe { self.chain.ResizeBuffers(BUFFERS, w, h, DXGI_FORMAT_R8G8B8A8_UNORM, DXGI_SWAP_CHAIN_FLAG(0)) }.is_ok();
                self.size = (w, h);
                if !ok || self.wrap().is_err() { return false }
            }
            let i = unsafe { self.chain.GetCurrentBackBufferIndex() } as usize;
            let s = &mut self.surfaces[i];
            f(s.canvas());
            if self.context.borrow_mut().flush_and_submit_surface(s, None).is_err() { return false }
            if unsafe { self.chain.Present(1, DXGI_PRESENT(0)) }.is_err() { return false }
            let mut c = self.context.borrow_mut();
            c.perform_deferred_cleanup(Duration::from_secs(5), None);
            true
        }
        fn rest(&mut self) {
            let mut c = self.context.borrow_mut();
            let _ = c.flush_submit_and_sync_cpu();
            c.free_gpu_resources();
        }
        fn paced(&self) -> bool { true }
        fn name(&self) -> String { self.name.clone() }
    }
}

/// How long frames take, written once a second when `BITCHORD_FRAMES` is set.
#[derive(Default)]
struct Pace { on: bool, since: f64, frames: u32, build: f64, draw: f64, worst: f64 }
impl Pace {
    fn add(&mut self, start: f64, built: f64, done: f64) {
        self.frames += 1;
        self.build += built - start;
        self.draw += done - built;
        self.worst = self.worst.max(done - start);
        if done - self.since < 1.0 { return }
        let each = |t: f64| t * 1000.0 / self.frames as f64;
        eprintln!("{} frames in {:.1} s: build {:.1} ms, draw {:.1} ms, worst {:.0} ms", self.frames, done - self.since, each(self.build), each(self.draw), self.worst * 1000.0);
        *self = Pace { on: true, since: done, ..Pace::default() };
    }
}
