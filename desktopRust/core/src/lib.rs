//! Everything the app knows how to do apart from drawing: YouTube Music, the queue, lyrics, settings.
pub mod apple;
pub mod artists;
pub mod best;
pub mod canvas;
pub mod cipher;
pub mod connect;
pub mod discord;
pub mod http;
pub mod locale;
pub mod lyrics;
mod markup;
pub mod matching;
pub mod model;
pub mod palette;
pub mod party;
pub mod picks;
pub mod pieces;
pub mod pot;
pub mod queue;
pub mod facts;
pub mod scrobble;
pub mod js;
pub mod script;
pub mod signatures;
pub mod songinfo;
pub mod sources;
pub mod spotify;
pub mod stats;
pub mod stream;
pub mod text;
pub mod update;
pub mod ws;
pub mod yt;

/// What went wrong, in words.
pub type Res<T> = Result<T, String>;

/// Locks that stay usable when whoever held one went wrong: what they guard is always whole here, and one mistake
/// on one thread must not take every other one down.
pub trait Held { type Is: ?Sized; fn held(&self) -> std::sync::MutexGuard<'_, Self::Is>; }
impl<T: ?Sized> Held for std::sync::Mutex<T> { type Is = T; fn held(&self) -> std::sync::MutexGuard<'_, T> { self.lock().unwrap_or_else(|e| e.into_inner()) } }
pub trait Shared {
    type Is: ?Sized;
    fn seen(&self) -> std::sync::RwLockReadGuard<'_, Self::Is>;
    fn opened(&self) -> std::sync::RwLockWriteGuard<'_, Self::Is>;
}
impl<T: ?Sized> Shared for std::sync::RwLock<T> {
    type Is = T;
    fn seen(&self) -> std::sync::RwLockReadGuard<'_, T> { self.read().unwrap_or_else(|e| e.into_inner()) }
    fn opened(&self) -> std::sync::RwLockWriteGuard<'_, T> { self.write().unwrap_or_else(|e| e.into_inner()) }
}

#[macro_export]
macro_rules! log {
    ($($t:tt)*) => { $crate::log_line(format!($($t)*)) };
}
static LINES: std::sync::Mutex<std::collections::VecDeque<String>> = std::sync::Mutex::new(std::collections::VecDeque::new());
/// Kept for a while, for reporting what went wrong; and written to the console when `BITCHORD_LOG` is set.
pub fn log_line(line: String) {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    if *ON.get_or_init(|| std::env::var_os("BITCHORD_LOG").is_some()) { eprintln!("{line}") }
    let mut all = LINES.lock().unwrap_or_else(|e| e.into_inner());
    if all.len() >= 400 { all.pop_front(); }
    all.push_back(line);
}
/// The last things that were logged.
pub fn log_tail() -> String { LINES.lock().unwrap_or_else(|e| e.into_inner()).iter().map(|l| format!("{l}\n")).collect() }
