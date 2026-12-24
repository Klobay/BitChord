//! A browser page nobody sees, for a script that only runs in a real one. Like the sign-in window it is this
//! program started again, with `--page`, so that all of the browser goes when the page does.
//! It is told one script a line, and what the scripts post comes back one a line.
use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{channel, Receiver};
use std::time::Duration;

pub struct Page { child: Child, says: Option<ChildStdin>, hears: Receiver<String>, dir: PathBuf }
impl Page {
    pub fn open(agent: &str) -> Result<Page, String> {
        if !crate::web::available() { return Err("there is no browser on this computer".into()) }
        let dir = crate::web::folder("page").map_err(|e| e.to_string())?;
        let made = Command::new(std::env::current_exe().map_err(|e| e.to_string())?).arg("--page").arg(&dir).arg(agent)
            .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn();
        let mut child = match made { Ok(c) => c, Err(e) => { crate::web::clear(dir); return Err(e.to_string()) } };
        let (tell, hears) = channel();
        let out = child.stdout.take().unwrap();
        std::thread::spawn(move || for l in BufReader::new(out).lines().map_while(Result::ok) { if tell.send(l).is_err() { return } });
        let page = Page { says: child.stdin.take(), child, hears, dir };
        match page.hear(Duration::from_secs(20))?.as_str() { "here" => Ok(page), e => Err(e.into()) }
    }
    pub fn run(&mut self, script: &str) -> Result<(), String> {
        let to = self.says.as_mut().ok_or("the page is closed")?;
        writeln!(to, "{}", script.replace(['\r', '\n'], " ")).and_then(|_| to.flush()).map_err(|e| e.to_string())
    }
    pub fn hear(&self, within: Duration) -> Result<String, String> { self.hears.recv_timeout(within).map_err(|_| "the page said nothing".into()) }
}
impl Drop for Page {
    fn drop(&mut self) {
        // It closes by itself when nothing more can come, and its browser with it.
        self.says = None;
        let gone = (0..20).any(|_| { std::thread::sleep(Duration::from_millis(50)); matches!(self.child.try_wait(), Ok(Some(_))) });
        if !gone { let _ = self.child.kill(); let _ = self.child.wait(); }
        crate::web::clear(std::mem::take(&mut self.dir));
    }
}
/// Runs the page when the program was started for that. False when it was not.
pub fn main() -> bool {
    let args: Vec<_> = std::env::args_os().collect();
    let Some(i) = args.iter().position(|a| a == "--page") else { return false };
    let dir = args.get(i + 1).map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    let agent = args.get(i + 2).map(|a| a.to_string_lossy().into_owned()).unwrap_or_default();
    if let Err(e) = way::run(dir, agent) { println!("{}", e.replace(['\r', '\n'], " ")) }
    true
}

#[cfg(not(windows))]
mod way {
    pub fn run(_: std::path::PathBuf, _: String) -> Result<(), String> { Err("there is no browser on this computer".into()) }
}
#[cfg(windows)]
mod way {
    use std::io::{BufRead, Write};
    use std::path::PathBuf;
    use winit::application::ApplicationHandler;
    use winit::dpi::LogicalSize;
    use winit::event::WindowEvent;
    use winit::event_loop::{ActiveEventLoop, EventLoop, EventLoopProxy};
    use winit::platform::windows::WindowAttributesExtWindows;
    use winit::window::{Window, WindowId};
    use wry::{WebContext, WebView, WebViewBuilder};

    enum Ev { Run(String), Close }
    struct App { tell: EventLoopProxy<Ev>, agent: String, view: Option<WebView>, context: WebContext, window: Option<Window>, failed: Option<String> }
    pub fn run(dir: PathBuf, agent: String) -> Result<(), String> {
        let events = EventLoop::<Ev>::with_user_event().build().map_err(|e| e.to_string())?;
        let mut app = App { tell: events.create_proxy(), agent, view: None, context: WebContext::new(Some(dir)), window: None, failed: None };
        events.run_app(&mut app).map_err(|e| e.to_string())?;
        app.view = None;
        app.failed.map_or(Ok(()), Err)
    }
    fn say(s: &str) {
        let mut out = std::io::stdout().lock();
        let _ = writeln!(out, "{}", s.replace(['\r', '\n'], " ")).and_then(|_| out.flush());
    }
    impl App {
        fn start(&mut self, on: &ActiveEventLoop) -> Result<(), String> {
            let look = Window::default_attributes().with_title("BitChord").with_visible(false).with_skip_taskbar(true).with_active(false).with_inner_size(LogicalSize::new(400.0, 300.0));
            let window = on.create_window(look).map_err(|e| e.to_string())?;
            let made = WebViewBuilder::new_with_web_context(&mut self.context).with_user_agent(&self.agent).with_focused(false)
                .with_html("<!doctype html><title></title><script>ipc.postMessage('here')</script>").with_ipc_handler(|r| say(r.body())).build(&window);
            self.view = Some(made.map_err(|e| e.to_string())?);
            self.window = Some(window);
            let tell = self.tell.clone();
            std::thread::spawn(move || {
                for l in std::io::stdin().lock().lines().map_while(Result::ok) { if tell.send_event(Ev::Run(l)).is_err() { return } }
                let _ = tell.send_event(Ev::Close);
            });
            Ok(())
        }
    }
    impl ApplicationHandler<Ev> for App {
        fn resumed(&mut self, on: &ActiveEventLoop) {
            if self.window.is_some() { return }
            if let Err(e) = self.start(on) { self.failed = Some(e); on.exit() }
        }
        fn window_event(&mut self, _: &ActiveEventLoop, _: WindowId, _: WindowEvent) {}
        fn user_event(&mut self, on: &ActiveEventLoop, e: Ev) {
            match e {
                Ev::Run(script) => if let Some(v) = &self.view { if let Err(e) = v.evaluate_script(&script) { say(&format!("bad {e}")) } },
                Ev::Close => on.exit(),
            }
        }
    }
}
