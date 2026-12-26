//! The script YouTube's own player runs on: which one it is now, and what of it others must know.
use crate::yt::json::*;
use crate::text::re;
use crate::{http, Res};
use serde_json::Value;
use std::sync::Mutex;
use std::time::{Duration, Instant};

const YOUTUBE: &str = "https://www.youtube.com";
/// What people worked out of each script, kept up to date by them.
const NOTES: &str = "https://raw.githubusercontent.com/ZemerTeam/zemer-cipher/master/library/src/main/assets/player_configs.json";
const KEEP: Duration = Duration::from_secs(6 * 3600);

static TIMESTAMP: Mutex<Option<(i64, Instant)>> = Mutex::new(None);

/// Which script it is, from the page that loads it.
fn hash_in(page: &str) -> Option<String> {
    re!(r"player\\?/([0-9a-f]{8})\\?/").captures(page).map(|c| c[1].to_string())
}
fn noted<'a>(notes: &'a Value, hash: &str) -> Option<&'a Value> {
    let all = notes.get("players")?.as_object()?;
    all.get(hash).or_else(|| all.values().find(|p| p.a("aliases").iter().any(|a| a.as_str() == Some(hash))))
}
fn timestamp_in(script: &str) -> Option<i64> { re!(r"(?:signatureTimestamp|\bsts)\s*:\s*(\d{5})\b").captures(script)?[1].parse().ok() }

/// The number kept did not do: it is looked up again.
pub fn forget() { *TIMESTAMP.lock().unwrap_or_else(|e| e.into_inner()) = None }
/// The number that says which script an address is asked for with.
pub fn timestamp() -> Res<i64> {
    // Held while it is looked up, so that it is looked up once.
    let mut kept = TIMESTAMP.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((n, _)) = kept.filter(|k| k.1.elapsed() < KEEP) { return Ok(n) }
    let page = http::get(format!("{YOUTUBE}/iframe_api")).timeout(15).send()?.ok()?.text();
    let hash = hash_in(&page).ok_or("YouTube's player was not found")?;
    let from_notes = http::get(NOTES).timeout(10).read_json().ok().and_then(|n| noted(&n, &hash)?.n("sts"));
    let n = match from_notes {
        Some(n) => n as i64,
        None => timestamp_in(&http::get(format!("{YOUTUBE}/s/player/{hash}/player_ias.vflset/en_GB/base.js")).timeout(20).send()?.ok()?.text()).ok_or("The player's script has no timestamp")?,
    };
    *kept = Some((n, Instant::now()));
    Ok(n)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn the_script_is_found_and_read() {
        assert_eq!(hash_in(r"var scriptUrl = 'https:\/\/www.youtube.com\/s\/player\/9c249f6f\/www-widgetapi.vflset\/www-widgetapi.js';").as_deref(), Some("9c249f6f"));
        assert_eq!(hash_in("nothing"), None);
        let notes = json!({"players": {"9c249f6f": {"sts": 20602, "aliases": ["a6fc27c5"]}, "4f38b487": {"sts": 20603}}});
        assert_eq!(noted(&notes, "a6fc27c5").n("sts"), Some(20602.0));
        assert_eq!(noted(&notes, "4f38b487").n("sts"), Some(20603.0));
        assert!(noted(&notes, "00000000").is_none());
        assert_eq!(timestamp_in("var a={signatureTimestamp:20611,b:1}"), Some(20611));
        assert_eq!(timestamp_in("ests:123456"), None);
    }
}
