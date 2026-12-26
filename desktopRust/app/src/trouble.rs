//! What is left of a mistake: a note beside the settings, and a new start when the window could not go on.
use crate::cfg;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Said to a program that takes over from one that broke.
pub const AGAIN: &str = "--again";
const NOTE: &str = "problems.txt";

/// Writes down every mistake with what led to it.
pub fn watch() {
    std::panic::set_hook(Box::new(|p| {
        bcore::log!("something went wrong: {p}");
        let when = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
        let thread = std::thread::current().name().unwrap_or("?").to_string();
        note(&format!("{} BitChord {}, {thread}: {p}\n{}\n", when_of(when), env!("BITCHORD_VERSION"), last(&bcore::log_tail(), 25)));
    }));
}
fn note(text: &str) {
    let at = cfg::dir().join(NOTE);
    let old = std::fs::read_to_string(&at).unwrap_or_default();
    // The same mistake sixty times a second shouldn't fill the disk.
    if old.len() > 256 << 10 && std::fs::rename(&at, cfg::dir().join("problems.old.txt")).is_err() { return }
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&at) { let _ = std::io::Write::write_all(&mut f, text.as_bytes()); }
}
fn last(all: &str, n: usize) -> String {
    let lines: Vec<&str> = all.lines().collect();
    lines[lines.len().saturating_sub(n)..].iter().map(|l| format!("    {l}\n")).collect()
}
/// A moment in seconds, as a date and time (UTC).
fn when_of(s: u64) -> String {
    let (days, t) = (s as i64 / 86400, s % 86400);
    let z = days + 719468;
    let (era, doe) = (z.div_euclid(146097), z.rem_euclid(146097));
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let (d, m) = (doy - (153 * mp + 2) / 5 + 1, if mp < 10 { mp + 3 } else { mp - 9 });
    format!("{}-{m:02}-{d:02} {:02}:{:02}:{:02}", yoe + era * 400 + (m <= 2) as i64, t / 3600, t / 60 % 60, t % 60)
}
/// The window can't go on. Everything is written down and the program opened anew, unless it broke as soon as it began.
pub fn start_again(ran: Duration) {
    cfg::flush();
    bcore::stats::flush();
    if ran < Duration::from_secs(20) { return }
    if let Ok(me) = std::env::current_exe() { let _ = std::process::Command::new(me).arg(AGAIN).spawn(); }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn the_note_says_when() {
        assert_eq!(when_of(0), "1970-01-01 00:00:00");
        assert_eq!(when_of(1_709_210_096), "2024-02-29 12:34:56");
        assert_eq!(when_of(1_798_329_599), "2026-12-26 23:59:59");
        assert_eq!(last("a\nb\nc", 2), "    b\n    c\n");
    }
}
