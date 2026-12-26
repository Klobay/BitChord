//! A small browser window to sign in with. It is a program of its own, this same one started again with
//! `--sign-in`, so that nothing of the browser stays in the app's memory once it is closed.
use std::io::Read;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Service { YouTube, Spotify }
impl Service {
    #[cfg_attr(not(windows), allow(dead_code))]
    fn start(self) -> &'static str {
        match self {
            Service::YouTube => "https://accounts.google.com/ServiceLogin?ltmpl=music&service=youtube&passive=true&continue=https%3A%2F%2Fmusic.youtube.com%2F",
            Service::Spotify => "https://accounts.spotify.com/login?continue=https%3A%2F%2Fopen.spotify.com%2F",
        }
    }
    fn name(self) -> &'static str { match self { Service::YouTube => "youtube", Service::Spotify => "spotify" } }
}
/// Whether there can be such a window.
pub fn available() -> bool { cfg!(windows) || std::env::var_os("BITCHORD_WEB").is_some() }

/// A place for a browser to keep its files while it runs.
pub(crate) fn folder(what: &str) -> std::io::Result<PathBuf> {
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
    let dir = std::env::temp_dir().join(format!("bitchord-{what}-{}-{nanos:x}", std::process::id()));
    std::fs::create_dir_all(&dir)?;
    Ok(dir)
}
pub(crate) fn clear(dir: PathBuf) {
    // The browser lets go of its files a little after it has closed.
    std::thread::spawn(move || for _ in 0..40 {
        if std::fs::remove_dir_all(&dir).is_ok() || !dir.exists() { return }
        std::thread::sleep(std::time::Duration::from_millis(250));
    });
}

/// The window while it is open. Any copy of this can close it.
#[derive(Clone)]
pub struct Window { child: Arc<Mutex<Child>>, dir: PathBuf }
impl Window {
    pub fn open(service: Service) -> std::io::Result<Window> {
        let dir = folder("sign-in")?;
        let child = Command::new(std::env::current_exe()?).arg("--sign-in").arg(service.name()).arg(&dir).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn();
        match child {
            Ok(c) => Ok(Window { child: Arc::new(Mutex::new(c)), dir }),
            Err(e) => { clear(dir); Err(e) }
        }
    }
    pub fn close(&self) { let _ = self.child.lock().unwrap_or_else(|e| e.into_inner()).kill(); }
    /// Waits until it is closed. The cookies, or nothing when it was closed without signing in.
    pub fn wait(self) -> Result<Option<String>, String> {
        let out = self.child.lock().unwrap_or_else(|e| e.into_inner()).stdout.take();
        let mut said = String::new();
        if let Some(mut o) = out { let _ = o.read_to_string(&mut said); }
        let _ = self.child.lock().unwrap_or_else(|e| e.into_inner()).wait();
        clear(self.dir);
        match said.trim_end().split_once(' ') { Some(("got", c)) => Ok(Some(c.into())), Some(("failed", e)) => Err(e.into()), _ => Ok(None) }
    }
}
/// Runs the window when the program was started for that. False when it was not.
pub fn main() -> bool {
    let args: Vec<_> = std::env::args_os().collect();
    let Some(i) = args.iter().position(|a| a == "--sign-in") else { return false };
    let service = if args.get(i + 1).is_some_and(|s| s == "spotify") { Service::Spotify } else { Service::YouTube };
    let dir = args.get(i + 2).map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    if let Err(e) = way::run(service, dir) { println!("failed {e}") }
    true
}

#[cfg(not(windows))]
mod way {
    pub fn run(_: super::Service, _: std::path::PathBuf) -> Result<(), String> { Err("There is no sign-in window on this computer.".into()) }
}
#[cfg(windows)]
mod way {
    use super::Service;
    use std::io::Write;
    use std::path::PathBuf;
    use winit::application::ApplicationHandler;
    use winit::dpi::{LogicalPosition, LogicalSize};
    use winit::event::WindowEvent;
    use winit::event_loop::{ActiveEventLoop, EventLoop, EventLoopProxy};
    use winit::window::{Theme, Window, WindowId};
    use wry::{NewWindowResponse, PageLoadEvent, Rect, WebContext, WebView, WebViewBuilder};

    const BAR: f64 = 52.0;
    const BAR_PAGE: &str = r#"<!doctype html><meta charset=utf-8><style>
        html,body{margin:0;height:100%;background:#1c1c1e;color:#fff;font:14px "Segoe UI Variable Text","Segoe UI",sans-serif;overflow:hidden;user-select:none;cursor:default}
        body{display:flex;align-items:center;gap:10px;padding:0 12px;box-sizing:border-box}
        #at{flex:1;text-align:right;color:#8e8e93;white-space:nowrap;overflow:hidden;text-overflow:ellipsis}
        button{height:32px;padding:0 16px;border:0;border-radius:16px;background:#2c2c2e;color:#fff;font:inherit}
        button:hover{background:#3a3a3c} #use{background:#fa2d48;font-weight:600} #use:hover{background:#ff4059} button:disabled{opacity:.4}
        </style><button id=again onclick="ipc.postMessage('again')">Start over</button><div id=at></div><button id=use hidden disabled onclick="ipc.postMessage('use')">Use this profile</button>
        <script>function show(at,ready,can){document.getElementById('at').textContent=at;var b=document.getElementById('use');b.hidden=!can;b.disabled=!ready} ipc.postMessage('here')</script>"#;

    enum Ev { Page(String), Went(String), Open(String), Bar(String) }
    struct App {
        service: Service,
        dir: PathBuf,
        tell: EventLoopProxy<Ev>,
        // Dropped in this order: what is shown before what it is shown in.
        bar: Option<WebView>,
        view: Option<WebView>,
        contexts: Vec<Box<WebContext>>,
        window: Option<Window>,
        times: usize,
        at: String,
        ready: Option<String>,
        failed: Option<String>,
    }
    pub fn run(service: Service, dir: PathBuf) -> Result<(), String> {
        let events = EventLoop::<Ev>::with_user_event().build().map_err(|e| e.to_string())?;
        let mut app = App { service, dir, tell: events.create_proxy(), bar: None, view: None, contexts: vec![], window: None, times: 0, at: String::new(), ready: None, failed: None };
        events.run_app(&mut app).map_err(|e| e.to_string())?;
        app.failed.map_or(Ok(()), Err)
    }
    fn host(url: &str) -> &str { url.split_once("://").map_or("", |u| u.1.split(['/', '?', '#']).next().unwrap_or("")) }
    impl App {
        fn places(&self) -> (Rect, Rect) {
            let w = self.window.as_ref().unwrap();
            let s: LogicalSize<f64> = w.inner_size().to_logical(w.scale_factor());
            let top = (s.height - BAR).max(0.0);
            (Rect { position: LogicalPosition::new(0.0, 0.0).into(), size: LogicalSize::new(s.width, top).into() }, Rect { position: LogicalPosition::new(0.0, top).into(), size: LogicalSize::new(s.width, BAR).into() })
        }
        fn context(&mut self) -> &mut WebContext {
            self.times += 1;
            self.contexts.push(Box::new(WebContext::new(Some(self.dir.join(self.times.to_string())))));
            self.contexts.last_mut().unwrap()
        }
        /// Begins anew, as if nobody ever signed in here.
        fn begin(&mut self) -> wry::Result<()> {
            self.view = None;
            (self.at, self.ready) = (String::new(), None);
            let (place, start) = (self.places().0, self.service.start());
            let window = self.window.take().unwrap();
            let (page, went, opened) = (self.tell.clone(), self.tell.clone(), self.tell.clone());
            let made = WebViewBuilder::new_with_web_context(self.context()).with_bounds(place).with_url(start).with_focused(true)
                .with_on_page_load_handler(move |e, url| { let _ = page.send_event(if matches!(e, PageLoadEvent::Finished) { Ev::Page(url) } else { Ev::Went(url) }); })
                .with_navigation_handler(move |url| { let _ = went.send_event(Ev::Went(url)); true })
                .with_new_window_req_handler(move |url, _| { let _ = opened.send_event(Ev::Open(url)); NewWindowResponse::Deny })
                .build_as_child(&window);
            self.window = Some(window);
            self.view = Some(made?);
            self.show();
            Ok(())
        }
        fn show(&self) {
            let Some(b) = &self.bar else { return };
            let at: String = self.at.chars().filter(|c| c.is_ascii_alphanumeric() || ".-:".contains(*c)).collect();
            let _ = b.evaluate_script(&format!("show('{at}',{},{})", self.ready.is_some(), self.service == Service::YouTube));
        }
        fn cookies(&self, url: &str) -> Vec<(String, String)> {
            self.view.as_ref().and_then(|v| v.cookies_for_url(url).ok()).unwrap_or_default().iter().map(|c| (c.name().to_string(), c.value().to_string())).collect()
        }
        fn done(&mut self, on: &ActiveEventLoop, cookie: &str) {
            println!("got {cookie}");
            let _ = std::io::stdout().flush();
            on.exit();
        }
        fn landed(&mut self, on: &ActiveEventLoop, url: &str) {
            match self.service {
                Service::YouTube => {
                    let all = if url.starts_with("https://music.youtube.com") { self.cookies("https://music.youtube.com/") } else { vec![] };
                    let signs = all.iter().any(|(n, v)| ["SAPISID", "__Secure-3PAPISID", "__Secure-1PAPISID"].contains(&n.as_str()) && !v.is_empty());
                    self.ready = signs.then(|| all.iter().map(|(n, v)| format!("{n}={v}")).collect::<Vec<_>>().join("; "));
                    self.show();
                }
                Service::Spotify => if url.starts_with("https://open.spotify.com") {
                    if let Some((_, v)) = self.cookies("https://open.spotify.com/").into_iter().find(|c| c.0 == "sp_dc" && !c.1.is_empty()) { self.done(on, &v) }
                }
            }
        }
        fn start(&mut self, on: &ActiveEventLoop) -> Result<(), String> {
            let title = if self.service == Service::YouTube { "Sign in to YouTube Music" } else { "Sign in to Spotify" };
            let look = Window::default_attributes().with_title(title).with_inner_size(LogicalSize::new(480.0, 760.0)).with_min_inner_size(LogicalSize::new(360.0, 420.0)).with_theme(Some(Theme::Dark));
            self.window = Some(on.create_window(look).map_err(|e| e.to_string())?);
            let place = self.places().1;
            let window = self.window.take().unwrap();
            let tell = self.tell.clone();
            let bar = WebViewBuilder::new_with_web_context(self.context()).with_bounds(place).with_background_color((28, 28, 30, 255)).with_html(BAR_PAGE)
                .with_ipc_handler(move |r| { let _ = tell.send_event(Ev::Bar(r.body().clone())); }).build_as_child(&window);
            self.window = Some(window);
            self.bar = Some(bar.map_err(|e| format!("The sign-in window needs Microsoft Edge WebView2: {e}"))?);
            self.begin().map_err(|e| e.to_string())
        }
    }
    impl ApplicationHandler<Ev> for App {
        fn resumed(&mut self, on: &ActiveEventLoop) {
            if self.window.is_some() { return }
            if let Err(e) = self.start(on) { self.failed = Some(e.replace(['\r', '\n'], " ")); on.exit() }
        }
        fn window_event(&mut self, on: &ActiveEventLoop, _: WindowId, e: WindowEvent) {
            match e {
                WindowEvent::CloseRequested => on.exit(),
                WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. } if self.window.is_some() => {
                    let (view, bar) = self.places();
                    if let Some(v) = &self.view { let _ = v.set_bounds(view); }
                    if let Some(b) = &self.bar { let _ = b.set_bounds(bar); }
                }
                _ => {}
            }
        }
        fn user_event(&mut self, on: &ActiveEventLoop, e: Ev) {
            match e {
                Ev::Went(url) => { self.at = host(&url).into(); self.show() }
                Ev::Page(url) => { self.at = host(&url).into(); self.show(); self.landed(on, &url) }
                Ev::Open(url) => if let Some(v) = &self.view { let _ = v.load_url(&url); },
                Ev::Bar(said) => match said.as_str() {
                    "again" => if let Err(e) = self.begin() { self.failed = Some(e.to_string()); on.exit() },
                    // What was there when the page came may have changed since.
                    "use" => { self.landed(on, "https://music.youtube.com/"); if let Some(c) = self.ready.clone() { self.done(on, &c) } }
                    _ => self.show(),
                },
            }
        }
    }
}
