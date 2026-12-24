//! What is known about artists beyond what a song says: their picture, their page, and what they play.
use crate::http;
use crate::model::{Filter, Found, Kind};
use crate::text::{encode, now_ms};
use crate::yt;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

const AGENT: &str = "BitChord/1.11.1 ( https://github.com/kushagrasinghx/BitChord )";
const RETRY: i64 = 14 * 24 * 3600 * 1000;
const MOST: usize = 4_000;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Artist { key: String, genres: Vec<String>, genres_at: i64, image: Option<String>, browse_id: Option<String>, card_at: i64 }
#[derive(Serialize, Deserialize)]
struct Stored { version: u32, artists: Vec<Artist> }
#[derive(Default)]
struct Known { all: HashMap<String, Artist>, queued: HashSet<String>, waiting: VecDeque<String>, working: bool }

type Changed = Box<dyn Fn() + Send + Sync>;
static FILE: OnceLock<PathBuf> = OnceLock::new();
static CHANGED: OnceLock<Changed> = OnceLock::new();
static KNOWN: Mutex<Option<Known>> = Mutex::new(None);
static REVISION: AtomicU64 = AtomicU64::new(0);
/// Whether to ask what artists play.
pub static GENRES: AtomicBool = AtomicBool::new(true);

/// Where to keep what is found out, and what to call when something was.
pub fn start(file: PathBuf, changed: impl Fn() + Send + Sync + 'static) {
    let _ = FILE.set(file);
    let _ = CHANGED.set(Box::new(changed));
}
pub fn revision() -> u64 { REVISION.load(Relaxed) }
fn key(artist: &str) -> String { artist.trim().to_lowercase() }
fn known<R>(f: impl FnOnce(&mut Known) -> R) -> R {
    f(KNOWN.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(|| {
        let read = || serde_json::from_slice::<Stored>(&std::fs::read(FILE.get()?).ok()?).ok();
        Known { all: read().map(|s| s.artists.into_iter().map(|a| (a.key.clone(), a)).collect()).unwrap_or_default(), ..Default::default() }
    }))
}
pub fn genres(artist: &str) -> Vec<String> {
    if !GENRES.load(Relaxed) { return vec![] }
    known(|k| k.all.get(&key(artist)).map(|a| a.genres.clone()).unwrap_or_default())
}
/// Their picture and their page.
pub fn card(artist: &str) -> (Option<String>, Option<String>) {
    known(|k| k.all.get(&key(artist)).map(|a| (a.image.clone(), a.browse_id.clone())).unwrap_or_default())
}
/// An artist was heard: finds out about them, one at a time and unhurriedly.
pub fn noticed(artist: &str) {
    let k = key(artist);
    if FILE.get().is_none() || k.is_empty() || k.len() > 120 { return }
    let begin = known(|n| {
        if n.all.get(&k).is_some_and(|a| {
            let now = now_ms();
            !(a.browse_id.is_none() && now - a.card_at > RETRY || GENRES.load(Relaxed) && a.genres.is_empty() && now - a.genres_at > RETRY)
        }) || !n.queued.insert(k.clone()) { return false }
        n.waiting.push_back(artist.trim().into());
        !std::mem::replace(&mut n.working, true)
    });
    if begin { let _ = std::thread::Builder::new().name("artists".into()).spawn(work); }
}
fn work() {
    while let Some(name) = known(|k| { let n = k.waiting.pop_front(); k.working = n.is_some(); n }) {
        let k = key(&name);
        let mut now = known(|n| n.all.get(&k).cloned()).unwrap_or_else(|| Artist { key: k.clone(), ..Default::default() });
        if now.browse_id.is_none() {
            if let Ok(r) = yt::search(&name, Filter::Artists, false) {
                let hit = r.rows.into_iter().find_map(|f| if let Found::Browse(b) = f { Some(b) } else { None });
                if let Some(b) = hit.filter(|b| b.kind == Kind::Artist && b.title.to_lowercase() == k) {
                    now.image = b.thumb.or(now.image);
                    now.browse_id = Some(b.id);
                }
                now.card_at = now_ms();
            }
        }
        if GENRES.load(Relaxed) && now.genres.is_empty() {
            let asked = format!("artist:\"{}\"", name.replace('\\', "\\\\").replace('"', "\\\""));
            let got = http::get(format!("https://musicbrainz.org/ws/2/artist/?fmt=json&limit=5&query={}", encode(&asked))).agent(AGENT).text();
            if let Ok(body) = got { (now.genres, now.genres_at) = (genres_in(&body, &name), now_ms()) }
        }
        known(|n| n.all.insert(k, now));
        save();
        REVISION.fetch_add(1, Relaxed);
        if let Some(f) = CHANGED.get() { f() }
        std::thread::sleep(Duration::from_millis(1_500));
    }
}
fn save() {
    let Some(file) = FILE.get() else { return };
    let mut artists: Vec<Artist> = known(|k| k.all.values().cloned().collect());
    artists.sort_by_key(|a| std::cmp::Reverse(a.card_at.max(a.genres_at)));
    artists.truncate(MOST);
    let kept = serde_json::to_vec(&Stored { version: 2, artists }).unwrap_or_default();
    if let Err(e) = std::fs::write(file, kept) { crate::log!("artists: could not keep them: {e}") }
}
/// The two commonest kinds of music MusicBrainz says `name` makes.
fn genres_in(body: &str, name: &str) -> Vec<String> {
    let Ok(all) = serde_json::from_str::<Value>(body) else { return vec![] };
    let each = |v: &Value| v.as_array().cloned().unwrap_or_default();
    let is = |v: &Value| v.as_str().is_some_and(|n| key(n) == key(name));
    let found = each(&all["artists"]).into_iter().find(|a| is(&a["name"]) || is(&a["sort-name"]) || each(&a["aliases"]).iter().any(|n| is(&n["name"])));
    let mut tags = found.map(|a| each(&a["tags"])).unwrap_or_default();
    tags.sort_by_key(|t| std::cmp::Reverse(t["count"].as_i64().unwrap_or(0)));
    let mut out: Vec<String> = vec![];
    for g in tags.iter().filter_map(|t| genre(t["name"].as_str()?)) { if !out.contains(&g) { out.push(g) } }
    out.truncate(2);
    out
}
/// A tag as one of the kinds of music that are told apart.
fn genre(tag: &str) -> Option<String> {
    let plain: String = tag.trim().to_lowercase().replace('-', " ").replace('&', "and").chars().filter(|c| c.is_ascii_alphanumeric() || *c == ' ').collect();
    let plain = plain.split_whitespace().collect::<Vec<_>>().join(" ");
    let known = |w: &str| GENRE_NAMES.iter().find(|g| **g == w).copied();
    let word = known(&plain).or_else(|| known(OTHER_NAMES.iter().find(|n| n.0 == plain)?.1))?;
    Some(match word {
        "randb" => "R&B".into(), "edm" => "EDM".into(), "lo fi" => "Lo-Fi".into(), "hip hop" => "Hip-Hop".into(), "k pop" => "K-Pop".into(),
        "j pop" => "J-Pop".into(), "j rock" => "J-Rock".into(), "c pop" => "C-Pop".into(), "drum and bass" => "Drum & Bass".into(),
        "singer songwriter" => "Singer-Songwriter".into(), "post punk" => "Post-Punk".into(), "post rock" => "Post-Rock".into(),
        w => w.split(' ').map(|w| w[..1].to_uppercase() + &w[1..]).collect::<Vec<_>>().join(" "),
    })
}
const GENRE_NAMES: &[&str] = &[
    "pop", "rock", "hip hop", "rap", "randb", "soul", "funk", "jazz", "blues", "country", "folk", "indie", "indie pop", "indie rock", "alternative",
    "alternative rock", "metal", "heavy metal", "punk", "punk rock", "hardcore", "electronic", "house", "deep house", "techno", "trance", "dubstep",
    "drum and bass", "edm", "ambient", "lo fi", "synthpop", "disco", "classical", "opera", "soundtrack", "instrumental", "acoustic", "reggae",
    "reggaeton", "dancehall", "ska", "latin", "salsa", "bossa nova", "afrobeats", "afrobeat", "k pop", "j pop", "j rock", "c pop", "bollywood",
    "punjabi", "desi", "bhangra", "hindi", "sufi", "ghazal", "singer songwriter", "emo", "grunge", "shoegaze", "psychedelic", "progressive rock",
    "hard rock", "garage rock", "post punk", "new wave", "gospel", "christian", "world", "experimental", "trap", "drill", "grime", "phonk",
    "hyperpop", "chillout", "downtempo", "jungle", "garage", "bluegrass", "americana", "swing", "big band", "motown", "britpop", "dream pop",
    "art pop", "noise", "industrial", "gothic", "doom metal", "black metal", "death metal", "thrash metal", "metalcore", "post rock", "math rock",
    "jam band", "surf rock", "rockabilly", "boom bap", "cloud rap", "conscious hip hop", "west coast rap", "east coast rap",
];
const OTHER_NAMES: &[(&str, &str)] = &[
    ("rnb", "randb"), ("r and b", "randb"), ("rhythm and blues", "randb"), ("contemporary randb", "randb"), ("hiphop", "hip hop"),
    ("hip hop rap", "hip hop"), ("lofi", "lo fi"), ("lo fi hip hop", "lo fi"), ("chillhop", "lo fi"), ("kpop", "k pop"), ("jpop", "j pop"),
    ("jrock", "j rock"), ("cpop", "c pop"), ("korean", "k pop"), ("dnb", "drum and bass"), ("drum n bass", "drum and bass"),
    ("drumandbass", "drum and bass"), ("electronica", "electronic"), ("electro", "electronic"), ("dance", "electronic"), ("electropop", "synthpop"),
    ("synth pop", "synthpop"), ("indierock", "indie rock"), ("indiepop", "indie pop"), ("alt rock", "alternative rock"),
    ("altrock", "alternative rock"), ("singersongwriter", "singer songwriter"), ("female vocalists", "pop"), ("hindi pop", "bollywood"),
    ("indian", "desi"), ("filmi", "bollywood"), ("afro beats", "afrobeats"), ("afropop", "afrobeats"), ("amapiano", "afrobeats"),
    ("regueton", "reggaeton"), ("latin pop", "latin"), ("trip hop", "downtempo"), ("nu metal", "metal"), ("classic rock", "rock"),
    ("soft rock", "rock"), ("pop rock", "rock"), ("pop punk", "punk"), ("hardcore punk", "hardcore"), ("orchestral", "classical"),
    ("film score", "soundtrack"), ("score", "soundtrack"), ("ost", "soundtrack"), ("chill", "chillout"), ("chillwave", "chillout"),
    ("worship", "christian"), ("rap rock", "rap"), ("gangsta rap", "rap"), ("underground hip hop", "hip hop"),
];

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn genres_come_from_the_artist_of_that_name() {
        let body = r#"{"artists":[{"name":"Other","tags":[{"name":"rock","count":9}]},{"name":"X","aliases":[{"name":"Nova Hart"}],
            "tags":[{"name":"seen live","count":9},{"name":"rnb","count":2},{"name":"hip-hop","count":5},{"name":"Contemporary R&B","count":1},{"name":"jazz","count":1}]}]}"#;
        assert_eq!(genres_in(body, " nova hart"), ["Hip-Hop", "R&B"]);
        assert!(genres_in(body, "Nobody").is_empty());
        assert_eq!(genre("dream-pop").as_deref(), Some("Dream Pop"));
        assert!(OTHER_NAMES.iter().all(|n| GENRE_NAMES.contains(&n.1)));
    }
}
