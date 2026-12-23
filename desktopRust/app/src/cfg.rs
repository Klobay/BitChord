//! Settings, and the other small things kept between runs.
//! The names are the ones the earlier app used, so its settings carry over as they are.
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
pub fn load() {
    if let Some(all) = read_json::<HashMap<String, String>>("settings.json") { *ALL.write().unwrap() = all }
    for f in FLAGS { f.now.store(get(f.name).map_or(f.usual, |v| v == "true"), Relaxed) }
}
pub fn get(name: &str) -> Option<String> { ALL.read().unwrap().get(name).cloned() }
pub fn text(name: &str, usual: &str) -> String { get(name).unwrap_or_else(|| usual.into()) }
pub fn is(name: &str, value: &str) -> bool { ALL.read().unwrap().get(name).is_some_and(|v| v == value) }
pub fn num(name: &str, usual: f32) -> f32 { get(name).and_then(|v| v.parse().ok()).unwrap_or(usual) }
pub fn json<T: serde::de::DeserializeOwned>(name: &str) -> Option<T> { serde_json::from_str(&get(name)?).ok() }
pub fn set(name: &str, value: &str) {
    if is(name, value) { return }
    ALL.write().unwrap().insert(name.into(), value.into());
    CHANGES.fetch_add(1, Relaxed);
    let all = ALL.read().unwrap();
    save_json("settings.json", &*all);
}
pub fn set_json(name: &str, value: &impl serde::Serialize) { set(name, &serde_json::to_string(value).unwrap()) }

pub fn read_json<T: serde::de::DeserializeOwned>(file: &str) -> Option<T> {
    let bytes = std::fs::read(dir().join(file)).ok()?;
    serde_json::from_slice(&bytes).ok()
}
/// Files waiting to be written. A thread writes them a moment later, so many changes make one write.
static WAITING: Mutex<Option<HashMap<String, Vec<u8>>>> = Mutex::new(None);
static MORE: Condvar = Condvar::new();
static WRITING: Mutex<()> = Mutex::new(());
pub fn save_json(file: &str, value: &impl serde::Serialize) {
    if let Ok(bytes) = serde_json::to_vec(value) { save(file, bytes) }
}
pub fn save(file: &str, bytes: Vec<u8>) {
    let mut w = WAITING.lock().unwrap();
    if w.is_none() {
        *w = Some(HashMap::new());
        std::thread::Builder::new().name("saver".into()).stack_size(128 << 10).spawn(|| loop {
            let w = WAITING.lock().unwrap();
            let w = MORE.wait_while(w, |w| w.as_ref().unwrap().is_empty()).unwrap();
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
    let _one = WRITING.lock().unwrap();
    let files = WAITING.lock().unwrap().as_mut().map(std::mem::take).unwrap_or_default();
    for (name, bytes) in files {
        // Written beside and moved over, so a crash can't leave half a file.
        let (to, part) = (dir().join(&name), dir().join(format!("{name}.part")));
        if std::fs::write(&part, bytes).is_ok() { let _ = std::fs::rename(&part, &to); }
    }
}
