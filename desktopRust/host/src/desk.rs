//! The app outside of its window: the icon beside the clock, the media keys and Windows' own card of what plays.

/// Something asked for there.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Press { Show, Play, Pause, Toggle, Next, Previous, Seek(f64), Player, Settings, Quit }
/// What Windows shows of what plays.
#[derive(Clone, Default, PartialEq, Debug)]
pub struct Playing { pub title: String, pub artist: String, pub album: String, pub art: String, pub playing: bool, pub at: f64, pub length: f64 }
/// The menu of the icon, in the user's language.
#[derive(Clone, Default, PartialEq, Debug)]
pub struct Words { pub play: String, pub pause: String, pub next: String, pub previous: String, pub open: String, pub settings: String, pub quit: String }

/// Whether this is the only one running. The one that was here first is brought to the front if not.
pub fn first() -> bool { sys::first() }
/// Whether one runs already.
pub fn there() -> bool { sys::there() }
pub fn available() -> bool { cfg!(windows) }

#[derive(Clone)]
pub struct Desk(sys::Desk);
impl Desk {
    pub fn new(press: impl Fn(Press) + Send + 'static) -> Desk { Desk(sys::Desk::new(Box::new(press))) }
    /// The icon beside the clock, or none.
    pub fn icon(&self, words: Option<Words>) { self.0.say(Say::Icon(words)) }
    pub fn playing(&self, p: Option<Playing>) { self.0.say(Say::Playing(p)) }
    /// Takes the icon away before the program goes: Windows leaves it otherwise.
    pub fn close(&self) { self.0.close() }
}
#[cfg_attr(not(windows), allow(dead_code))]
enum Say { Icon(Option<Words>), Playing(Option<Playing>) }

#[cfg(not(windows))]
mod sys {
    pub fn first() -> bool { true }
    pub fn there() -> bool { false }
    #[derive(Clone)]
    pub struct Desk;
    impl Desk {
        pub fn new(_: Box<dyn Fn(super::Press) + Send>) -> Desk { Desk }
        pub fn say(&self, _: super::Say) {}
        pub fn close(&self) {}
    }
}
#[cfg(windows)]
mod sys {
    use super::{Playing, Press, Say, Words};
    use std::cell::RefCell;
    use std::sync::{mpsc, Arc, Mutex};
    use std::time::Duration;
    use windows::core::{factory, w, HSTRING, PCWSTR};
    use windows::Foundation::{TimeSpan, TypedEventHandler, Uri};
    use windows::Media::*;
    use windows::Storage::Streams::RandomAccessStreamReference;
    use windows::Win32::Foundation::*;
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::System::WinRT::*;
    use windows::Win32::UI::Shell::*;
    use windows::Win32::UI::WindowsAndMessaging::*;

    const CLASS: PCWSTR = w!("BitChordDesk");
    const NEWS: u32 = WM_APP + 1;
    const ICON: u32 = WM_APP + 2;
    const FRONT: u32 = WM_APP + 3;
    const END: u32 = WM_APP + 4;

    pub fn there() -> bool { unsafe { FindWindowW(CLASS, None) }.is_ok() }
    pub fn first() -> bool {
        unsafe {
            let Ok(there) = FindWindowW(CLASS, None) else { return true };
            let mut id = 0;
            GetWindowThreadProcessId(there, Some(&mut id));
            let _ = AllowSetForegroundWindow(id);
            PostMessageW(Some(there), FRONT, WPARAM(0), LPARAM(0)).is_err()
        }
    }
    #[derive(Clone)]
    pub struct Desk { hwnd: isize, news: Arc<Mutex<Vec<Say>>> }
    impl Desk {
        pub fn new(press: Box<dyn Fn(Press) + Send>) -> Desk {
            let news = Arc::new(Mutex::new(vec![]));
            let theirs = news.clone();
            let (tx, rx) = mpsc::channel();
            std::thread::Builder::new().name("desk".into()).stack_size(512 << 10).spawn(move || unsafe { run(press, theirs, tx) }).unwrap();
            Desk { hwnd: rx.recv_timeout(Duration::from_secs(5)).unwrap_or(0), news }
        }
        fn post(&self, m: u32) { if self.hwnd != 0 { unsafe { let _ = PostMessageW(Some(HWND(self.hwnd as _)), m, WPARAM(0), LPARAM(0)); } } }
        pub fn say(&self, s: Say) { self.news.lock().unwrap_or_else(|e| e.into_inner()).push(s); self.post(NEWS) }
        pub fn close(&self) {
            self.post(END);
            // Until its window is gone.
            for _ in 0..50 { if !unsafe { IsWindow(Some(HWND(self.hwnd as _))) }.as_bool() { return } std::thread::sleep(Duration::from_millis(10)) }
        }
    }
    struct Here {
        press: Arc<Mutex<Box<dyn Fn(Press) + Send>>>,
        news: Arc<Mutex<Vec<Say>>>,
        keys: Option<SystemMediaTransportControls>,
        words: Option<Words>,
        playing: Option<Playing>,
        /// Said by Windows when its bar began anew, and with it all icons went.
        bar: u32,
    }
    thread_local! { static HERE: RefCell<Option<Here>> = const { RefCell::new(None) }; }

    unsafe fn run(press: Box<dyn Fn(Press) + Send>, news: Arc<Mutex<Vec<Say>>>, tx: mpsc::Sender<isize>) { unsafe {
        let _ = RoInitialize(RO_INIT_SINGLETHREADED);
        let module: HINSTANCE = GetModuleHandleW(None).map(|m| HINSTANCE(m.0)).unwrap_or_default();
        let class = WNDCLASSW { lpfnWndProc: Some(heard), hInstance: module, lpszClassName: CLASS, ..Default::default() };
        RegisterClassW(&class);
        // Never shown: something for the keys and the icon to belong to.
        let Ok(hwnd) = CreateWindowExW(WINDOW_EX_STYLE(0), CLASS, w!("BitChord"), WS_OVERLAPPED, 0, 0, 0, 0, None, None, Some(module), None) else { let _ = tx.send(0); return };
        let press = Arc::new(Mutex::new(press));
        let keys = controls(hwnd, &press).ok();
        HERE.set(Some(Here { press, news, keys, words: None, playing: None, bar: RegisterWindowMessageW(w!("TaskbarCreated")) }));
        let _ = tx.send(hwnd.0 as isize);
        let mut m = MSG::default();
        while GetMessageW(&mut m, None, 0, 0).0 > 0 { let _ = TranslateMessage(&m); DispatchMessageW(&m); }
        if let Some(k) = HERE.take().and_then(|h| h.keys) { let _ = k.SetIsEnabled(false); }
    } }
    fn controls(hwnd: HWND, press: &Arc<Mutex<Box<dyn Fn(Press) + Send>>>) -> windows::core::Result<SystemMediaTransportControls> {
        let c: SystemMediaTransportControls = unsafe { factory::<SystemMediaTransportControls, ISystemMediaTransportControlsInterop>()?.GetForWindow(hwnd)? };
        c.SetIsEnabled(false)?;
        c.SetIsPlayEnabled(true)?;
        c.SetIsPauseEnabled(true)?;
        c.SetIsNextEnabled(true)?;
        c.SetIsPreviousEnabled(true)?;
        c.SetIsStopEnabled(true)?;
        let to = press.clone();
        c.ButtonPressed(&TypedEventHandler::<SystemMediaTransportControls, SystemMediaTransportControlsButtonPressedEventArgs>::new(move |_, a| {
            let Some(a) = a.as_ref() else { return Ok(()) };
            let p = match a.Button()? {
                SystemMediaTransportControlsButton::Play => Press::Play,
                SystemMediaTransportControlsButton::Pause | SystemMediaTransportControlsButton::Stop => Press::Pause,
                SystemMediaTransportControlsButton::Next => Press::Next,
                SystemMediaTransportControlsButton::Previous => Press::Previous,
                _ => return Ok(()),
            };
            to.lock().unwrap_or_else(|e| e.into_inner())(p);
            Ok(())
        }))?;
        let to = press.clone();
        c.PlaybackPositionChangeRequested(&TypedEventHandler::<SystemMediaTransportControls, PlaybackPositionChangeRequestedEventArgs>::new(move |_, a| {
            if let Some(a) = a.as_ref() { to.lock().unwrap_or_else(|e| e.into_inner())(Press::Seek(a.RequestedPlaybackPosition()?.duration as f64 / 1e7)) }
            Ok(())
        }))?;
        Ok(c)
    }
    fn show(c: &SystemMediaTransportControls, p: &Option<Playing>) -> windows::core::Result<()> {
        let Some(p) = p else { return c.SetIsEnabled(false) };
        c.SetIsEnabled(true)?;
        c.SetPlaybackStatus(if p.playing { MediaPlaybackStatus::Playing } else { MediaPlaybackStatus::Paused })?;
        let d = c.DisplayUpdater()?;
        d.SetType(MediaPlaybackType::Music)?;
        let m = d.MusicProperties()?;
        m.SetTitle(&HSTRING::from(&p.title))?;
        m.SetArtist(&HSTRING::from(&p.artist))?;
        m.SetAlbumTitle(&HSTRING::from(&p.album))?;
        // Windows gets the picture itself.
        let art = Uri::CreateUri(&HSTRING::from(&p.art)).and_then(|u| RandomAccessStreamReference::CreateFromUri(&u)).ok();
        d.SetThumbnail(art.as_ref())?;
        d.Update()?;
        let at = |s: f64| TimeSpan { duration: (s * 1e7) as i64 };
        let t = SystemMediaTransportControlsTimelineProperties::new()?;
        t.SetStartTime(at(0.0))?;
        t.SetMinSeekTime(at(0.0))?;
        t.SetPosition(at(p.at))?;
        t.SetMaxSeekTime(at(p.length))?;
        t.SetEndTime(at(p.length))?;
        c.UpdateTimelineProperties(&t)
    }
    /// The program's own picture, as large as asked.
    unsafe fn logo() -> HICON { unsafe {
        let module = GetModuleHandleW(None).map(|m| HINSTANCE(m.0)).ok();
        let size = GetSystemMetrics(SM_CXSMICON);
        LoadImageW(module, PCWSTR(1 as _), IMAGE_ICON, size, size, LR_DEFAULTCOLOR).map(|h| HICON(h.0)).or_else(|_| LoadIconW(None, IDI_APPLICATION)).unwrap_or_default()
    } }
    fn title(p: &Option<Playing>) -> Option<String> { p.as_ref().map(|p| format!("{} — {}", p.title, p.artist)) }
    unsafe fn icon(hwnd: HWND, how: NOTIFY_ICON_MESSAGE, here: &Here) { unsafe {
        let mut d = NOTIFYICONDATAW { cbSize: size_of::<NOTIFYICONDATAW>() as u32, hWnd: hwnd, uID: 1, uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP, uCallbackMessage: ICON, ..Default::default() };
        if how != NIM_DELETE { d.hIcon = logo() }
        let tip = title(&here.playing).map_or("BitChord".to_string(), |t| format!("BitChord — {t}"));
        for (to, c) in d.szTip.iter_mut().zip(tip.encode_utf16().take(127)) { *to = c }
        let _ = Shell_NotifyIconW(how, &d);
        if how != NIM_DELETE { let _ = DestroyIcon(d.hIcon); }
    } }
    /// The icon's menu. Gives what was chosen in it.
    unsafe fn menu(hwnd: HWND, w: &Words, p: &Option<Playing>) -> Option<Press> { unsafe {
        let m = CreatePopupMenu().ok()?;
        let line = || { let _ = AppendMenuW(m, MF_SEPARATOR, 0, None); };
        let row = |id: usize, text: &str| { let _ = AppendMenuW(m, if id == 0 { MF_STRING | MF_GRAYED } else { MF_STRING }, id, &HSTRING::from(text.replace('&', "&&"))); };
        if let Some(t) = title(p) { row(0, &t); line() }
        row(1, if p.as_ref().is_some_and(|p| p.playing) { &w.pause } else { &w.play });
        row(2, &w.next);
        row(3, &w.previous);
        line();
        row(4, &w.open);
        row(5, &w.settings);
        line();
        row(6, &w.quit);
        let mut at = POINT::default();
        let _ = GetCursorPos(&mut at);
        // Without this a click elsewhere would not close it.
        let _ = SetForegroundWindow(hwnd);
        let id = TrackPopupMenu(m, TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON, at.x, at.y, None, hwnd, None).0;
        let _ = PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0));
        let _ = DestroyMenu(m);
        [None, Some(Press::Toggle), Some(Press::Next), Some(Press::Previous), Some(Press::Player), Some(Press::Settings), Some(Press::Quit)].get(id as usize).copied().flatten()
    } }
    fn tell(p: Press) {
        let to = HERE.with_borrow(|h| h.as_ref().map(|h| h.press.clone()));
        if let Some(to) = to { to.lock().unwrap_or_else(|e| e.into_inner())(p) }
    }
    unsafe extern "system" fn heard(hwnd: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT { unsafe {
        match m {
            NEWS => HERE.with_borrow_mut(|h| {
                let Some(h) = h else { return };
                let all = std::mem::take(&mut *h.news.lock().unwrap_or_else(|e| e.into_inner()));
                for s in all { match s {
                    Say::Icon(w) => {
                        let how = match (&h.words, &w) { (None, Some(_)) => Some(NIM_ADD), (Some(_), None) => Some(NIM_DELETE), _ => None };
                        h.words = w;
                        if let Some(how) = how { icon(hwnd, how, h) }
                    }
                    Say::Playing(p) => {
                        h.playing = p;
                        if let Some(k) = &h.keys { let _ = show(k, &h.playing); }
                        if h.words.is_some() { icon(hwnd, NIM_MODIFY, h) }
                    }
                } }
            }),
            ICON => match lp.0 as u32 {
                WM_LBUTTONUP => tell(Press::Player),
                WM_RBUTTONUP => {
                    let now = HERE.with_borrow(|h| h.as_ref().and_then(|h| Some((h.words.clone()?, h.playing.clone()))));
                    if let Some(p) = now.and_then(|(w, p)| menu(hwnd, &w, &p)) { tell(p) }
                }
                _ => {}
            },
            FRONT => tell(Press::Show),
            END => {
                HERE.with_borrow(|h| if let Some(h) = h.as_ref().filter(|h| h.words.is_some()) { icon(hwnd, NIM_DELETE, h) });
                let _ = DestroyWindow(hwnd);
            }
            WM_DESTROY => PostQuitMessage(0),
            _ => {
                let again = HERE.with_borrow(|h| h.as_ref().is_some_and(|h| h.bar == m && h.words.is_some()));
                if again { HERE.with_borrow(|h| if let Some(h) = h { icon(hwnd, NIM_ADD, h) }) } else { return DefWindowProcW(hwnd, m, wp, lp) }
            }
        }
        LRESULT(0)
    } }
}
