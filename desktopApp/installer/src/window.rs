//! The window around [`Ui`]: no frame but the system's shadow and corners, drawn by us all over.

use crate::system;
use crate::work::{self, Failure, Progress};
use bitchord_setup::canvas::SYSTEM_TEXT;
use bitchord_setup::engine;
use bitchord_setup::payload::Payload;
use bitchord_setup::ui::{Action, Job, Key, Page, Ui, HEIGHT, WIDTH};
use std::ffi::c_void;
use std::path::PathBuf;
use std::sync::atomic::Ordering::Relaxed;
use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;
use std::time::Instant;
use tiny_skia::Pixmap;
use windows::core::{w, HSTRING};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::MARGINS;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::{ITaskbarList3, TaskbarList, TBPF_NOPROGRESS, TBPF_NORMAL};
use windows::Win32::UI::WindowsAndMessaging::*;

pub struct Task {
    pub job: Job,
    pub folder: PathBuf,
    pub payload: Option<Payload>,
    pub shortcut: bool,
    pub program: PathBuf,
}

struct Window {
    ui: Ui,
    task: Task,
    picture: Pixmap,
    scale: f32,
    last: Instant,
    progress: Arc<Progress>,
    result: Option<Receiver<Result<(), Failure>>>,
    /// How it went, while the bar still has some way to go.
    outcome: Option<Result<(), Failure>>,
    taskbar: Option<ITaskbarList3>,
    worked: bool,
}

const CLASS: windows::core::PCWSTR = w!("BitChordSetup");
const STYLE: WINDOW_STYLE = WINDOW_STYLE(WS_CAPTION.0 | WS_SYSMENU.0 | WS_MINIMIZEBOX.0);

/// Opens the window and returns when it has closed: 0 if the work was done, 1 if it was not.
pub fn run(task: Task) -> i32 {
    unsafe {
        if let Ok(open) = FindWindowW(CLASS, None) {
            // A second click on the download brings up the first.
            let _ = ShowWindow(open, SW_RESTORE);
            let _ = SetForegroundWindow(open);
            return 1;
        }
        let _ = SYSTEM_TEXT.set(system_text);
        let instance: HINSTANCE = GetModuleHandleW(None).unwrap_or_default().into();
        let icon = LoadIconW(Some(instance), windows::core::PCWSTR(1 as _)).unwrap_or_default();
        let class = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(procedure),
            hInstance: instance,
            hIcon: icon,
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            lpszClassName: CLASS,
            ..Default::default()
        };
        RegisterClassExW(&class);

        let (version, size) = task.payload.as_ref().map(|p| (p.version.clone(), p.size)).unwrap_or_default();
        let mut ui = Ui::new(task.job, version, size, task.folder.display().to_string());
        ui.shortcut = task.shortcut;
        let mut animate = windows::core::BOOL(1);
        let _ = SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            Some(&mut animate as *mut _ as *mut c_void),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        );
        ui.still = !animate.as_bool();
        let title = HSTRING::from(ui.title());
        let state = Box::new(Window {
            ui,
            task,
            picture: Pixmap::new(1, 1).unwrap(),
            scale: 1.0,
            last: Instant::now(),
            progress: Arc::default(),
            result: None,
            outcome: None,
            taskbar: CoCreateInstance(&TaskbarList, None, CLSCTX_INPROC_SERVER).ok(),
            worked: false,
        });
        let state = Box::into_raw(state);
        // On the screen the mouse is on, as Windows starts it, and then to its size once that is known.
        let Ok(window) = CreateWindowExW(
            WS_EX_APPWINDOW, CLASS, &title, STYLE, CW_USEDEFAULT, CW_USEDEFAULT, 800, 500, None, None, Some(instance), None,
        ) else {
            drop(Box::from_raw(state));
            system::message("The window could not be opened.");
            return 1;
        };
        let corners = DWMWCP_ROUND;
        let _ = DwmSetWindowAttribute(window, DWMWA_WINDOW_CORNER_PREFERENCE, &corners as *const _ as _, 4);
        // One pixel of system frame inside the window is what earns it the system's shadow.
        let _ = DwmExtendFrameIntoClientArea(window, &MARGINS { cyTopHeight: 1, ..Default::default() });
        SetWindowLongPtrW(window, GWLP_USERDATA, state as isize);
        (*state).fit(window, true);
        (*state).frame(window);
        let _ = ShowWindow(window, SW_SHOW);
        let _ = SetForegroundWindow(window);
        SetTimer(Some(window), 1, 15, None);

        let mut message = MSG::default();
        while GetMessageW(&mut message, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&message);
            DispatchMessageW(&message);
        }
        let state = Box::from_raw(state);
        !state.worked as i32
    }
}

impl Window {
    /// Sizes the window for its screen: the system's scale, or less if that would not fit.
    unsafe fn fit(&mut self, window: HWND, centre: bool) {
        unsafe {
            let mut screen = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
            let _ = GetMonitorInfoW(MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST), &mut screen);
            let room = screen.rcWork;
            let (wide, high) = ((room.right - room.left) as f32, (room.bottom - room.top) as f32);
            let mut scale = GetDpiForWindow(window) as f32 / 96.0;
            if wide > 0.0 && high > 0.0 {
                scale = scale.min(wide * 0.96 / WIDTH).min(high * 0.96 / HEIGHT);
            }
            self.scale = scale;
            let (w, h) = ((WIDTH * scale).round() as i32, (HEIGHT * scale).round() as i32);
            self.picture = Pixmap::new(w as u32, h as u32).unwrap();
            let place = (room.left + (wide as i32 - w) / 2, room.top + (high as i32 - h) / 2);
            let keep = if centre { SET_WINDOW_POS_FLAGS(0) } else { SWP_NOMOVE };
            let _ = SetWindowPos(window, None, place.0, place.1, w, h, keep | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED);
        }
    }

    unsafe fn frame(&mut self, window: HWND) {
        let now = Instant::now();
        // A stall, or the time spent minimised, is not a jump in the animation.
        self.ui.tick(now.duration_since(self.last).as_secs_f32().min(0.05));
        self.last = now;
        // Asked for rather than waited for: most of the window counts as its title bar, and over that
        // the mouse sends none of the usual messages.
        unsafe {
            let mut at = POINT::default();
            let _ = GetCursorPos(&mut at);
            if WindowFromPoint(at) == window {
                let _ = ScreenToClient(window, &mut at);
                self.ui.move_to(at.x as f32 / self.scale, at.y as f32 / self.scale);
            } else {
                self.ui.leave();
            }
        }
        self.ui.draw(&mut self.picture, self.scale);
        unsafe {
            let screen = GetDC(Some(window));
            self.show(screen);
            ReleaseDC(Some(window), screen);
        }
    }

    unsafe fn show(&self, to: HDC) {
        let (w, h) = (self.picture.width(), self.picture.height());
        let about = BITMAPV4HEADER {
            bV4Size: size_of::<BITMAPV4HEADER>() as u32,
            bV4Width: w as i32,
            bV4Height: -(h as i32),
            bV4Planes: 1,
            bV4BitCount: 32,
            bV4V4Compression: BI_BITFIELDS,
            bV4RedMask: 0x0000FF,
            bV4GreenMask: 0x00FF00,
            bV4BlueMask: 0xFF0000,
            ..Default::default()
        };
        unsafe {
            SetDIBitsToDevice(
                to, 0, 0, w, h, 0, 0, 0, h,
                self.picture.data().as_ptr() as _,
                &about as *const _ as _,
                DIB_RGB_COLORS,
            );
        }
    }

    unsafe fn turn_to(&mut self, window: HWND, page: Page) {
        self.ui.show(page);
        unsafe {
            let _ = SetWindowTextW(window, &HSTRING::from(self.ui.title()));
            if let Some(bar) = &self.taskbar {
                let _ = bar.SetProgressState(window, if *self.ui.page() == Page::Working { TBPF_NORMAL } else { TBPF_NOPROGRESS });
            }
        }
    }

    unsafe fn start(&mut self, window: HWND) {
        self.progress = Arc::default();
        let (send, receive) = channel();
        self.result = Some(receive);
        let progress = self.progress.clone();
        let folder = self.task.folder.clone();
        let (program, payload) = (self.task.program.clone(), self.task.payload.clone());
        let (shortcut, forget) = (self.ui.shortcut, self.ui.forget);
        std::thread::spawn(move || {
            unsafe {
                use windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};
                let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            }
            let result = match payload {
                Some(payload) => work::install(&program, &payload, &folder, shortcut, &progress),
                None => work::uninstall(&folder, forget, &progress),
            };
            let _ = send.send(result);
        });
        unsafe { self.turn_to(window, Page::Working) };
    }

    /// Reads how the work is going, and turns the page when it is over.
    unsafe fn watch(&mut self, window: HWND) {
        let Some(result) = &self.result else { return };
        let part = self.progress.part.load(Relaxed);
        self.ui.progress = part as f32 / 1000.0;
        self.ui.settled = self.progress.settled.load(Relaxed);
        if let Some(bar) = &self.taskbar {
            let _ = unsafe { bar.SetProgressValue(window, part as u64, 1000) };
        }
        if self.outcome.is_none() {
            self.outcome = result.try_recv().ok();
        }
        let Some(result) = self.outcome.take() else { return };
        if result.is_ok() && !self.ui.caught_up() {
            self.outcome = Some(result);
            return;
        }
        self.result = None;
        let page = match result {
            Ok(()) => {
                self.worked = true;
                Page::Done
            }
            Err(Failure::Cancelled) => Page::Ready,
            Err(failure) => {
                let (title, body, again) = failure.words();
                Page::Failed { title, body, again }
            }
        };
        unsafe { self.turn_to(window, page) };
    }

    unsafe fn act(&mut self, window: HWND, action: Action) {
        unsafe {
            match action {
                Action::Minimise => {
                    let _ = ShowWindow(window, SW_MINIMIZE);
                }
                Action::Close | Action::Leave => {
                    if self.result.is_none() {
                        let _ = DestroyWindow(window);
                    }
                }
                Action::Go => {
                    let mut folders = vec![self.task.folder.clone()];
                    if self.task.payload.is_some() {
                        folders.extend(system::msi_folder());
                    }
                    if folders.iter().any(|f| !system::running_in(f).is_empty()) {
                        self.turn_to(window, Page::Open);
                    } else {
                        self.start(window);
                    }
                }
                Action::CloseApp => self.start(window),
                Action::Cancel => self.progress.stop.store(true, Relaxed),
                Action::Launch => match system::launch(&self.task.folder) {
                    Ok(()) => {
                        let _ = DestroyWindow(window);
                    }
                    Err(e) => self.turn_to(window, Page::Failed {
                        title: "BitChord did not open".into(),
                        body: format!("It is installed; try it from the Start menu. {e}"),
                        again: false,
                    }),
                },
                Action::ChooseFolder | Action::Shortcut | Action::Forget => {}
            }
        }
    }
}

fn point(l: LPARAM) -> (i32, i32) {
    (l.0 as i16 as i32, (l.0 >> 16) as i16 as i32)
}

unsafe extern "system" fn procedure(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe {
        let other = || DefWindowProcW(window, message, w, l);
        // Ours all over: no part of the window is left to the system to draw.
        if message == WM_NCCALCSIZE && w.0 != 0 {
            return LRESULT(0);
        }
        let state = GetWindowLongPtrW(window, GWLP_USERDATA) as *mut Window;
        if state.is_null() {
            return other();
        }
        // The folder picker runs a loop of its own, which comes back in here; so nothing below holds
        // on to the state across it.
        if message == WM_APP {
            let from = (*state).task.folder.clone();
            if let Some(chosen) = system::choose_folder(window, &from) {
                let folder = engine::target_for(&chosen);
                (*state).ui.folder = folder.display().to_string();
                (*state).task.folder = folder;
            }
            return LRESULT(0);
        }
        let me = &mut *state;
        let act = |me: &mut Window, action: Option<Action>| match action {
            Some(Action::ChooseFolder) => {
                let _ = PostMessageW(Some(window), WM_APP, WPARAM(0), LPARAM(0));
            }
            Some(action) => me.act(window, action),
            None => {}
        };
        match message {
            WM_TIMER => {
                me.watch(window);
                if !IsIconic(window).as_bool() {
                    me.frame(window);
                }
            }
            WM_PAINT => {
                let mut paint = PAINTSTRUCT::default();
                let to = BeginPaint(window, &mut paint);
                me.show(to);
                let _ = EndPaint(window, &paint);
            }
            WM_ERASEBKGND => return LRESULT(1),
            WM_NCACTIVATE => return LRESULT(1),
            WM_NCHITTEST => {
                let (x, y) = point(l);
                let mut at = POINT { x, y };
                let _ = ScreenToClient(window, &mut at);
                let handle = me.ui.is_handle(at.x as f32 / me.scale, at.y as f32 / me.scale);
                return LRESULT(if handle { HTCAPTION } else { HTCLIENT } as isize);
            }
            WM_MOUSEMOVE | WM_LBUTTONDOWN | WM_LBUTTONUP => {
                let (x, y) = point(l);
                me.ui.move_to(x as f32 / me.scale, y as f32 / me.scale);
                if message == WM_LBUTTONDOWN {
                    SetCapture(window);
                    me.ui.press();
                } else if message == WM_LBUTTONUP {
                    let _ = ReleaseCapture();
                    let action = me.ui.release();
                    act(me, action);
                }
            }
            WM_KEYDOWN => {
                let shift = GetKeyState(VK_SHIFT.0 as i32) < 0;
                let key = match VIRTUAL_KEY(w.0 as u16) {
                    VK_TAB if shift => Key::BackTab,
                    VK_TAB => Key::Tab,
                    // Held down is not pressed again.
                    VK_RETURN | VK_SPACE if l.0 & (1 << 30) == 0 => Key::Press,
                    VK_ESCAPE => Key::Escape,
                    _ => return other(),
                };
                let action = me.ui.key(key);
                act(me, action);
            }
            WM_CLOSE => {
                // Alt+F4, or the taskbar. Mid-copy it is a cancel; past that there is no stopping.
                if me.result.is_some() {
                    me.progress.stop.store(true, Relaxed);
                } else {
                    me.act(window, Action::Close);
                }
            }
            WM_DPICHANGED => {
                let to = &*(l.0 as *const RECT);
                let _ = SetWindowPos(window, None, to.left, to.top, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
                me.fit(window, false);
                me.frame(window);
            }
            WM_DESTROY => PostQuitMessage(0),
            _ => return other(),
        }
        LRESULT(0)
    }
}

/// See [`SYSTEM_TEXT`]: GDI finds a font for any script, which is all that is asked of it.
fn system_text(text: &str, size: f32) -> Option<(Vec<u8>, u32, u32, f32)> {
    unsafe {
        let dc = CreateCompatibleDC(None);
        let font = CreateFontW(
            -(size.round() as i32), 0, 0, 0, 500, 0, 0, 0, DEFAULT_CHARSET, OUT_TT_PRECIS, CLIP_DEFAULT_PRECIS,
            ANTIALIASED_QUALITY, 0, w!("Segoe UI"),
        );
        let old_font = SelectObject(dc, font.into());
        let mut letters: Vec<u16> = text.encode_utf16().collect();
        let mut extent = SIZE::default();
        let mut metrics = TEXTMETRICW::default();
        let _ = GetTextExtentPoint32W(dc, &letters, &mut extent);
        let _ = GetTextMetricsW(dc, &mut metrics);
        let (w, h) = (extent.cx.max(1), extent.cy.max(1));
        let about = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h,
                biPlanes: 1,
                biBitCount: 32,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits: *mut c_void = std::ptr::null_mut();
        let bitmap = CreateDIBSection(Some(dc), &about, DIB_RGB_COLORS, &mut bits, None, 0);
        let mask = bitmap.ok().map(|bitmap| {
            let old = SelectObject(dc, bitmap.into());
            SetTextColor(dc, COLORREF(0xFFFFFF));
            SetBkMode(dc, TRANSPARENT);
            let mut to = RECT { left: 0, top: 0, right: w, bottom: h };
            DrawTextW(dc, &mut letters, &mut to, DT_SINGLELINE | DT_NOPREFIX | DT_NOCLIP);
            let _ = GdiFlush();
            let pixels = std::slice::from_raw_parts(bits as *const u8, (w * h * 4) as usize);
            let mask = pixels.chunks_exact(4).map(|p| p[1]).collect();
            SelectObject(dc, old);
            let _ = DeleteObject(bitmap.into());
            mask
        });
        SelectObject(dc, old_font);
        let _ = DeleteObject(font.into());
        let _ = DeleteDC(dc);
        Some((mask?, w as u32, h as u32, metrics.tmAscent as f32))
    }
}
