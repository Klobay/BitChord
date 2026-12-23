//! Everything the app knows how to do apart from drawing: YouTube Music, the queue, lyrics, settings.
pub mod apple;
pub mod artists;
pub mod http;
pub mod locale;
pub mod lyrics;
mod markup;
pub mod matching;
pub mod model;
pub mod palette;
pub mod picks;
pub mod queue;
pub mod stream;
pub mod text;
pub mod yt;

/// What went wrong, in words.
pub type Res<T> = Result<T, String>;

#[macro_export]
macro_rules! log {
    ($($t:tt)*) => { $crate::log_line(format!($($t)*)) };
}
/// Written to the console when `BITCHORD_LOG` is set.
pub fn log_line(line: String) {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    if *ON.get_or_init(|| std::env::var_os("BITCHORD_LOG").is_some()) { eprintln!("{line}") }
}
