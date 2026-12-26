//! Settings, and the other small things kept between runs.
//! The names are the ones the earlier app used, so its settings carry over as they are.
use bcore::Held as _;
use bcore::Shared as _;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::{Condvar, LazyLock, Mutex, RwLock};

/// A switch in Settings.
pub struct Flag {
    pub name: &'static str,
    usual: bool,
    now: AtomicBool,
}
impl Flag {
    const fn new(name: &'static str, usual: bool) -> Flag { Flag { name, usual, now: AtomicBool::new(usual) } }
    pub fn on(&self) -> bool { self.now.load(Relaxed) }
    pub fn set(&self, on: bool) {
        self.now.store(on, Relaxed);
        set(self.name, if on { "true" } else { "false" });
    }
    pub fn flip(&self) { self.set(!self.on()) }
}
macro_rules! flags {
    ($($n:ident $k:literal $v:literal,)*) => {
        $(pub static $n: Flag = Flag::new($k, $v);)*
        static FLAGS: &[&Flag] = &[$(&$n),*];
    };
}
flags! {
    LIQUID_GLASS "liquid_glass" false,
    GLASS_PERFORMANCE "glass_performance" false,
    PROGRESSIVE_BLUR "progressive_blur" false,
    REDUCE_BLUR "reduce_dynamic_blur" false,
    REDUCE_ANIMATION "reduce_animation" false,
    DISABLE_BLEND "disable_blend_effects" false,
    FULL_BLEED_ARTWORK "player_full_bleed_artwork" true,
    PORTRAIT_COVER "portrait_cover_art" false,
    FULL_BLEED_DETAIL "full_bleed_detail_artwork" false,
    SHOW_TOTAL_DURATION "show_total_duration" false,
    HIDE_VOLUME_BAR "hide_volume_bar" false,
    HIDE_PLAYER_HANDLE "hide_player_handle" false,
    HIDE_SONG_STATUS "hide_song_status" false,
    HIDE_LYRICS_PREVIEW "hide_lyrics_preview" false,
    SHOW_QUEUE_HISTORY "show_queue_history" false,
    SHOW_BEST_PART "show_best_part" true,
    SHOW_LISTEN_TOGETHER "show_listen_together_button" false,
    ANIMATED_CANVAS "animated_canvas" true,
    DISABLE_ARTIST_VIDEO "disable_artist_video" false,
    DISABLE_SPOTIFY_CANVAS "disable_spotify_canvas" false,
    AUTOMIX "automix" false,
    AUTOMIX_ON_SKIP "automix_on_skip" false,
    SKIP_SILENCE "skip_silence" false,
    SPATIAL_AUDIO "spatial_audio" false,
    DOLBY_ATMOS "dolby_atmos" true,
    DONT_REPEAT "dont_repeat_suggestions" false,
    NERD_STATS "show_nerd_stats" false,
    FILTER_NON_MUSIC "filter_non_music_audio" false,
    TRAY_ICON "tray_icon" true,
    CLOSE_TO_TRAY "close_to_tray" true,
    SLEEP_FADE "sleep_timer_fade_out" true,
    PREMIUM_AUDIO "youtube_premium_audio" false,
    HIDE_RECENTS "hide_recents" false,
    HIDE_TOP_PICKS "hide_top_picks" false,
    HIDE_HOME_VIDEOS "hide_home_videos" false,
    HIDE_HOME_CHIPS "hide_home_chips" false,
    HIDE_HOME_MOODS "hide_home_moods" false,
    SPEED_DIAL "home_speed_dial" false,
    SWIPE_NEXT "swipe_play_next" false,
    REPLAY_GENRES "replay_genres" true,
    SIGNATURE_API "signature_api_enabled" false,
    SYNCED_LYRICS "synced_lyrics" true,
    LYRICS_BLUR "lyrics_blur" true,
    PRIORITIZE_SYLLABLES "prioritize_syllable_lyrics" false,
    AUTOPLAY "autoplay" true,
    SHUFFLE "shuffle" false,
    RESONANCE "resonance_enabled" false,
    RESONANCE_PRIMARY "resonance_primary_artist_only" false,
    DISCORD_INFO_DISMISSED "discord_info_dismissed" false,
    DISCORD "discord_rpc_enabled" false,
    DISCORD_DETAILS "discord_use_details" false,
    DISCORD_QUALITY "discord_show_audio_quality" true,
    DISCORD_ADVANCED "discord_advanced_mode" false,
    DISCORD_BUTTON_1 "discord_button_1_visible" true,
    DISCORD_BUTTON_2 "discord_button_2_visible" true,
    LASTFM "lastfm_enabled" false,
    LASTFM_SCROBBLE "lastfm_scrobble_enabled" true,
    LASTFM_NOW "lastfm_now_playing" true,
    LASTFM_PRIMARY "lastfm_primary_artist_only" false,
    LISTENBRAINZ "listenbrainz_enabled" false,
    LISTENBRAINZ_PRIMARY "listenbrainz_primary_artist_only" false,
    CONNECT "connect_enabled" true,
    CONNECT_FOLLOW "connect_follow" true,
}

/// What nobody else may read: kept sealed in the file.
fn secret(name: &str) -> bool {
    ["spotify_sp_dc", "discord_token", "lastfm_session_key", "lastfm_api_secret", "listenbrainz_token", "resonance_api_key", "listen_together_token", "source_configs", "connect_phones"].contains(&name) || name.starts_with("google_cookie_")
}
const SEALED: &str = "sealed:";
fn sealed(name: &str, plain: &str) -> Option<String> {
    use base64::Engine;
    // Sealing takes a moment, and everything is written again whenever anything changes.
    static KNOWN: Mutex<Option<HashMap<String, (String, String)>>> = Mutex::new(None);
    let mut known = KNOWN.held();
    let known = known.get_or_insert_with(HashMap::new);
    if let Some((p, s)) = known.get(name) { if p == plain { return Some(s.clone()) } }
    let s = format!("{SEALED}{}", base64::engine::general_purpose::STANDARD.encode(host::secret::seal(plain.as_bytes())?));
    known.insert(name.into(), (plain.into(), s.clone()));
    Some(s)
}
fn opened(kept: &str) -> Option<String> {
    use base64::Engine;
    let Some(s) = kept.strip_prefix(SEALED) else { return Some(kept.into()) };
    String::from_utf8(host::secret::open(&base64::engine::general_purpose::STANDARD.decode(s).ok()?)?).ok()
}
/// Everything as it is written down. A secret that can't be sealed is left out.
fn written(all: &HashMap<String, String>) -> HashMap<String, std::borrow::Cow<'_, str>> {
    let shut = SHUT.held().iter().flatten().filter(|(k, _)| !all.contains_key(*k)).map(|(k, v)| (k.clone(), v.clone().into())).collect::<Vec<_>>();
    all.iter().filter_map(|(k, v)| Some((k.clone(), if secret(k) && !v.is_empty() { sealed(k, v)?.into() } else { v.as_str().into() }))).chain(shut).collect()
}

static ALL: LazyLock<RwLock<HashMap<String, String>>> = LazyLock::new(Default::default);
/// Counts up when any setting changes.
static CHANGES: AtomicU64 = AtomicU64::new(0);
pub fn changes() -> u64 { CHANGES.load(Relaxed) }

/// Where everything the app keeps is.
pub fn dir() -> PathBuf {
    static DIR: LazyLock<PathBuf> = LazyLock::new(|| {
        let base = std::env::var_os("BITCHORD_HOME").map(PathBuf::from)
            .or_else(|| if cfg!(windows) { std::env::var_os("APPDATA").map(|d| PathBuf::from(d).join("BitChord")) }
                else { std::env::var_os("HOME").map(|d| PathBuf::from(d).join(".local/share/bitchord-native")) })
            .unwrap_or_else(|| ".".into());
        let _ = std::fs::create_dir_all(&base);
        base
    });
    DIR.clone()
}
/// Secrets Windows would not open this time. They are written back as they were, so that nobody is signed out for it.
static SHUT: Mutex<Option<HashMap<String, String>>> = Mutex::new(None);
pub fn load() {
    if let Some(all) = read_json::<HashMap<String, String>>("settings.json") {
        let mut shut = HashMap::new();
        *ALL.opened() = all.into_iter().filter_map(|(k, v)| match opened(&v) { Some(o) => Some((k, o)), None => { shut.insert(k, v); None } }).collect();
        *SHUT.held() = Some(shut);
    }
    for f in FLAGS { f.now.store(get(f.name).map_or(f.usual, |v| v == "true"), Relaxed) }
}
/// Settings from elsewhere, all at once, before anything has read one.
pub fn take(all: HashMap<String, String>) { save_json("settings.json", &written(&all)) }
pub fn get(name: &str) -> Option<String> { ALL.seen().get(name).cloned() }
pub fn text(name: &str, usual: &str) -> String { get(name).unwrap_or_else(|| usual.into()) }
pub fn is(name: &str, value: &str) -> bool { ALL.seen().get(name).is_some_and(|v| v == value) }
pub fn num(name: &str, usual: f32) -> f32 { get(name).and_then(|v| v.parse().ok()).unwrap_or(usual) }
pub fn json<T: serde::de::DeserializeOwned>(name: &str) -> Option<T> { serde_json::from_str(&get(name)?).ok() }
pub fn set(name: &str, value: &str) {
    if is(name, value) { return }
    ALL.opened().insert(name.into(), value.into());
    CHANGES.fetch_add(1, Relaxed);
    let all = ALL.seen();
    save_json("settings.json", &written(&all));
}
pub fn remove(name: &str) {
    if let Some(s) = SHUT.held().as_mut() { s.remove(name); }
    if ALL.opened().remove(name).is_none() { return }
    CHANGES.fetch_add(1, Relaxed);
    save_json("settings.json", &written(&ALL.seen()));
}
pub fn set_json(name: &str, value: &impl serde::Serialize) { set(name, &serde_json::to_string(value).unwrap()) }

pub fn read_json<T: serde::de::DeserializeOwned>(file: &str) -> Option<T> {
    // The one before it stands in for a file the power went out on.
    [file.to_string(), format!("{file}.old")].iter().find_map(|f| {
        let bytes = std::fs::read(dir().join(f)).ok()?;
        serde_json::from_slice(&bytes).map_err(|e| bcore::log!("{f} can't be read: {e}")).ok()
    })
}
/// Files waiting to be written. A thread writes them a moment later, so many changes make one write.
static WAITING: Mutex<Option<HashMap<String, Vec<u8>>>> = Mutex::new(None);
static MORE: Condvar = Condvar::new();
static WRITING: Mutex<()> = Mutex::new(());
pub fn save_json(file: &str, value: &impl serde::Serialize) {
    if let Ok(bytes) = serde_json::to_vec(value) { save(file, bytes) }
}
pub fn save(file: &str, bytes: Vec<u8>) {
    let mut w = WAITING.held();
    if w.is_none() {
        *w = Some(HashMap::new());
        std::thread::Builder::new().name("saver".into()).stack_size(128 << 10).spawn(|| loop {
            let w = WAITING.held();
            let w = MORE.wait_while(w, |w| w.as_ref().is_none_or(HashMap::is_empty)).unwrap_or_else(|e| e.into_inner());
            drop(w);
            std::thread::sleep(std::time::Duration::from_millis(250));
            flush();
        }).unwrap();
    }
    w.as_mut().unwrap().insert(file.into(), bytes);
    MORE.notify_one();
}
/// Writes whatever is still waiting, now.
pub fn flush() {
    let _one = WRITING.held();
    let files = WAITING.held().as_mut().map(std::mem::take).unwrap_or_default();
    for (name, bytes) in files {
        // Written beside and moved over, so a crash can't leave half a file; the one before is kept.
        let (to, part, old) = (dir().join(&name), dir().join(format!("{name}.part")), dir().join(format!("{name}.old")));
        let put = || -> std::io::Result<()> {
            let mut f = std::fs::File::create(&part)?;
            std::io::Write::write_all(&mut f, &bytes)?;
            f.sync_all()?;
            drop(f);
            if to.exists() { std::fs::rename(&to, &old)? }
            std::fs::rename(&part, &to)
        };
        // Something that looks through new files may hold on to one for a moment.
        for i in 1..=5 {
            match put() { Ok(()) => break, Err(e) => { bcore::log!("could not keep {name}: {e}"); std::thread::sleep(std::time::Duration::from_millis(40 * i)) } }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn secrets_are_not_written_as_they_are() {
        let all = HashMap::from([("google_cookie_a".to_string(), "SID=x".to_string()), ("theme_mode".into(), "DARK".into()), ("discord_token".into(), String::new())]);
        let w = written(&all);
        assert!(w["google_cookie_a"].starts_with(SEALED) && w["theme_mode"] == "DARK" && w["discord_token"].is_empty());
        assert_eq!(opened(&w["google_cookie_a"]).as_deref(), Some("SID=x"));
        assert_eq!(opened("plain").as_deref(), Some("plain"));
        assert_eq!(opened("sealed:%%"), None);
    }
    #[test]
    fn a_broken_file_gives_way_to_the_one_before() {
        // A folder of its own, as this is about files.
        std::env::set_var("BITCHORD_HOME", std::env::temp_dir().join(format!("bitchord-cfg-{}", std::process::id())));
        assert!(dir().starts_with(std::env::temp_dir()));
        let get = || read_json::<Vec<u32>>("some.json");
        assert_eq!(get(), None);
        for v in [[1, 2], [3, 4]] { save_json("some.json", &v); flush() }
        assert_eq!(get(), Some(vec![3, 4]));
        std::fs::write(dir().join("some.json"), [0u8; 6]).unwrap();
        assert_eq!(get(), Some(vec![1, 2]));
        // And it goes on from there.
        save_json("some.json", &[5]);
        flush();
        assert_eq!(get(), Some(vec![5]));
        // A secret that would not open is still there after something else was changed.
        std::fs::write(dir().join("settings.json"), r#"{"google_cookie_a":"sealed:%%","theme_mode":"DARK"}"#).unwrap();
        load();
        assert_eq!((super::get("google_cookie_a"), super::get("theme_mode").as_deref()), (None, Some("DARK")));
        set("theme_mode", "LIGHT");
        flush();
        assert_eq!(read_json::<HashMap<String, String>>("settings.json").unwrap()["google_cookie_a"], "sealed:%%");
        let _ = std::fs::remove_dir_all(dir());
    }
}
