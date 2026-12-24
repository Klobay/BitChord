//! Asking every lyrics source at once and taking the first good answer in the listener's order.
use super::*;
use crate::http;
use crate::markup::{self, Node, Tag};
use crate::text::re;
use crate::yt::{client, json::{every, J}};
use base64::Engine;
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};
use unicode_normalization::UnicodeNormalization;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Source {
    LrcRed,
    Bini,
    Better,
    Portato,
    Plus,
    Simp,
    Unison,
    Captions,
    YouTube,
    Megalobiz,
    KuGou,
    LrcLib,
    Genius,
}

impl Source {
    /// Those offered to the listener, best first.
    pub const ALL: [Source; 11] = [
        Source::LrcRed,
        Source::Bini,
        Source::Better,
        Source::Portato,
        Source::Plus,
        Source::Unison,
        Source::Captions,
        Source::YouTube,
        Source::KuGou,
        Source::LrcLib,
        Source::Genius,
    ];
    pub fn label(self) -> &'static str { self.about().0 }
    pub fn detail(self) -> &'static str { self.about().1 }
    pub fn by_word(self) -> bool { self.about().2 }
    fn about(self) -> (&'static str, &'static str, bool) {
        match self {
            Source::LrcRed => ("lrc.red", "Apple timings by recording, syllable by syllable", true),
            Source::Bini => ("BiniLyrics", "The same Apple timings, matched on the recording itself", true),
            Source::Better => ("BetterLyrics", "Apple Music timings, word by word", true),
            Source::Portato => ("BetterLyrics Portato", "QQ Music karaoke timings through BetterLyrics", true),
            Source::Plus => ("LyricsPlus", "Syllable by syllable, on community mirrors", true),
            Source::Simp => ("SimpMusic", "Matched on the video, so never the wrong edit", true),
            Source::Unison => ("Unison", "Contributed by listeners, so it has what nobody licensed", true),
            Source::Captions => ("YouTube captions", "Timed captions matched to the exact playing video", false),
            Source::YouTube => ("YouTube Music", "Timed lyrics from the playing video's Lyrics tab", false),
            Source::Megalobiz => ("Megalobiz", "Community-made, whole-line LRC", false),
            Source::KuGou => ("KuGou", "Whole lines, strong outside the English catalogue", false),
            Source::LrcLib => ("LRCLIB", "Whole lines only, and always up", false),
            Source::Genius => ("Genius", "Plain text fallback, massive web catalogue", false),
        }
    }
    /// The name it is saved under, the same as the phone app's.
    pub fn name(self) -> &'static str {
        match self {
            Source::LrcRed => "LRC_RED",
            Source::Bini => "BINI_LYRICS",
            Source::Better => "BETTER_LYRICS",
            Source::Portato => "BETTER_LYRICS_PORTATO",
            Source::Plus => "LYRICS_PLUS",
            Source::Simp => "SIMP_MUSIC",
            Source::Unison => "UNISON",
            Source::Captions => "YOUTUBE_TRANSCRIPT",
            Source::YouTube => "YOUTUBE_MUSIC",
            Source::Megalobiz => "MEGALOBIZ",
            Source::KuGou => "KUGOU",
            Source::LrcLib => "LRCLIB",
            Source::Genius => "GENIUS",
        }
    }
    pub fn named(name: &str) -> Option<Source> {
        Source::ALL.into_iter().find(|s| s.name() == name || s.label() == name)
    }
    /// A saved order with sources it doesn't know put after their usual neighbour.
    pub fn ordered(saved: &[Source]) -> Vec<Source> {
        let mut out: Vec<Source> = Vec::new();
        for s in saved {
            if Source::ALL.contains(s) && !out.contains(s) {
                out.push(*s);
            }
        }
        for (i, s) in Source::ALL.iter().enumerate() {
            if out.contains(s) {
                continue;
            }
            let before = Source::ALL[..i].iter().rev().find_map(|b| out.iter().position(|o| o == b));
            out.insert(before.map_or(0, |b| b + 1), *s);
        }
        out
    }
}

#[derive(Clone, Debug)]
pub struct Found {
    /// The source's label, or `Downloaded` for lyrics inside the file.
    pub source: String,
    pub lines: Vec<Line>,
}
impl Found {
    pub fn by_word(&self) -> bool { self.lines.iter().any(Line::by_word) }
    pub fn timed(&self) -> bool { self.lines.iter().any(|l| l.at > 0) }
    pub fn text(&self) -> String { self.lines.iter().map(|l| l.text.as_str()).collect::<Vec<_>>().join("\n") }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Want {
    pub id: String,
    pub title: String,
    pub artist: String,
    pub album: Option<String>,
    pub length: i64,
    /// Which to ask, in order.
    pub sources: Vec<Source>,
    /// Keep looking for word timing after whole lines were found.
    pub words_first: bool,
}

const KEPT: Duration = Duration::from_secs(12 * 3600);
const MISSED: Duration = Duration::from_secs(600);

type Kept = HashMap<Want, (Instant, Option<Arc<Found>>)>;
fn kept() -> &'static Mutex<Kept> {
    static KEPT: OnceLock<Mutex<Kept>> = OnceLock::new();
    KEPT.get_or_init(Mutex::default)
}

/// Looks the song up. `heard` is told what each source had while the search runs.
pub fn look_up(want: &Want, heard: Arc<dyn Fn(Source, bool) + Send + Sync>) -> Option<Arc<Found>> {
    if let Some((at, found)) = kept().lock().unwrap().get(want) {
        if at.elapsed() < if found.is_some() { KEPT } else { MISSED } {
            return found.clone();
        }
    }
    let found = search(want, heard).map(|(s, lines)| Arc::new(Found { source: s.label().into(), lines }));
    let mut all = kept().lock().unwrap();
    if all.len() > 60 {
        all.clear();
    }
    all.insert(want.clone(), (Instant::now(), found.clone()));
    found
}

/// The words kept in the song's own file.
pub fn from_file(raw: &str) -> Option<Arc<Found>> {
    let lines = with_backing(lrc(raw));
    lines.iter().any(|l| !l.is_gap()).then(|| Arc::new(Found { source: "Downloaded".into(), lines }))
}

fn search(want: &Want, heard: Arc<dyn Fn(Source, bool) + Send + Sync>) -> Option<(Source, Vec<Line>)> {
    let mut sources: Vec<Source> = Vec::new();
    for s in &want.sources {
        if !sources.contains(s) {
            sources.push(*s);
        }
    }
    let mut ask = Ask {
        id: want.id.clone(),
        title: search_title(&want.title),
        artist: search_artist(&want.artist),
        album: want.album.clone().filter(|a| !a.trim().is_empty()),
        length: want.length,
        isrc: isrcs().lock().unwrap().get(&want.id).cloned(),
        hit: None,
        pages: Mutex::default(),
    };
    if ask.isrc.is_none() && sources.contains(&Source::Bini) {
        ask.hit = identify(&ask, 2_500);
        ask.isrc = ask.hit.as_ref().and_then(|h| h.isrc.clone());
        remember(&ask.id, ask.isrc.as_deref());
    }
    let ask = Arc::new(ask);
    let over = Arc::new(AtomicBool::new(false));
    let start = |source: Source| {
        let (tell, answer) = mpsc::channel();
        let (ask, over, heard) = (ask.clone(), over.clone(), heard.clone());
        std::thread::spawn(move || {
            let found = fetch(source, &ask).filter(|l| !l.is_empty() && !is_notice(l)).map(with_backing);
            if !over.load(Relaxed) {
                heard(source, found.is_some());
            }
            let _ = tell.send(found);
        });
        answer
    };
    let racing: Vec<_> = sources.iter().map(|&s| (s, (s != Source::Genius).then(|| start(s)))).collect();
    let found = pick(
        racing.into_iter().map(|(s, answer)| {
            let start = &start;
            (s, move || answer.unwrap_or_else(|| start(s)).recv().ok().flatten())
        }),
        want.words_first,
    );
    over.store(true, Relaxed);
    found
}

fn pick<F: FnOnce() -> Option<Vec<Line>>>(
    racing: impl Iterator<Item = (Source, F)>,
    words_first: bool,
) -> Option<(Source, Vec<Line>)> {
    let (mut by_line, mut plain) = (None, None);
    for (source, wait) in racing {
        if source == Source::Genius && (by_line.is_some() || plain.is_some()) {
            continue;
        }
        let Some(lines) = wait() else { continue };
        if lines.iter().any(Line::by_word) {
            return Some((source, lines));
        }
        if lines.iter().any(|l| l.at > 0) {
            if !words_first {
                return Some((source, lines));
            }
            by_line.get_or_insert((source, lines));
        } else {
            plain.get_or_insert((source, lines));
        }
    }
    by_line.or(plain)
}

struct Ask {
    id: String,
    title: String,
    artist: String,
    album: Option<String>,
    length: i64,
    isrc: Option<String>,
    hit: Option<Hit>,
    /// Documents two sources point at are fetched once.
    pages: Mutex<HashMap<String, Arc<OnceLock<Option<String>>>>>,
}
impl Ask {
    fn seconds(&self) -> i64 { self.length / 1000 }
    fn page(&self, url: &str) -> Option<String> {
        let slot = self.pages.lock().unwrap().entry(url.into()).or_default().clone();
        slot.get_or_init(|| get(http::get(url))).clone()
    }
}

const AGENT: &str = "BitChord (https://github.com/bitchord)";

fn get(req: http::Req) -> Option<String> {
    req.agent(AGENT).header("Accept", "application/json").timeout(6).text().ok()
}
fn get_json(req: http::Req) -> Option<Value> { serde_json::from_str(&get(req)?).ok() }

trait Maybe {
    fn some(self, k: &str, v: Option<impl ToString>) -> Self;
}
impl Maybe for http::Req {
    fn some(self, k: &str, v: Option<impl ToString>) -> Self {
        match v {
            Some(v) => self.query(k, v),
            None => self,
        }
    }
}

fn isrcs() -> &'static Mutex<HashMap<String, String>> {
    static KNOWN: OnceLock<Mutex<HashMap<String, String>>> = OnceLock::new();
    KNOWN.get_or_init(Mutex::default)
}
fn remember(id: &str, isrc: Option<&str>) {
    let Some(isrc) = isrc.filter(|i| !i.trim().is_empty() && !id.is_empty()) else { return };
    let mut all = isrcs().lock().unwrap();
    if all.len() > 100 {
        all.clear();
    }
    all.insert(id.into(), isrc.into());
}

fn fetch(source: Source, ask: &Ask) -> Option<Vec<Line>> {
    let seconds = Some(ask.seconds()).filter(|&s| s > 0);
    match source {
        Source::LrcRed => lrc_red(ask),
        Source::Better | Source::Portato => {
            let base = match source {
                Source::Better => "https://lyrics-api.boidu.dev/getLyrics",
                _ => "https://lyrics-api.boidu.dev/qq/getLyrics",
            };
            let req = http::get(base).query("s", &ask.title).query("a", &ask.artist);
            provided(&get(req.some("d", seconds).some("al", ask.album.as_ref()))?)
        }
        Source::Plus => plus(ask),
        Source::Bini => {
            let own = ask.hit.is_none().then(|| identify(ask, 6_000)).flatten();
            let hit = ask.hit.as_ref().or(own.as_ref())?;
            let lines = ttml(&ask.page(hit.url.as_deref()?)?);
            remember(&ask.id, hit.isrc.as_deref());
            Some(lines)
        }
        Source::Unison => {
            let req = http::get("https://unison.boidu.dev/lyrics").query("song", &ask.title).query("artist", &ask.artist);
            let r = get_json(req.some("album", ask.album.as_ref()).some("duration", seconds))?;
            if (&r).b("success") != Some(true) {
                return None;
            }
            unison((&r).o("data")?)
        }
        Source::Simp => simp(ask),
        Source::Captions => {
            if !is_video(&ask.id) {
                return None;
            }
            captions(&client::transcript(&ask.id).ok()?)
        }
        Source::YouTube => youtube(&ask.id),
        Source::LrcLib => lrclib(ask),
        Source::KuGou => kugou(ask),
        Source::Megalobiz => megalobiz(ask),
        Source::Genius => genius(&ask.title, &ask.artist),
    }
}

fn is_video(id: &str) -> bool { re!(r"^[A-Za-z0-9_-]{11}$").is_match(id) }

// ---- Names a catalogue would know --------------------------------------------------------------

pub fn search_title(title: &str) -> String {
    let mut name = title.to_string();
    for credit in [
        re!(r"(?i)\s*[(\[]\s*(feat|ft|featuring|with)\b[^)\]]*[)\]]"),
        re!(r"(?i)\s+(feat|ft|featuring)\.?\s+.*$"),
        re!(r"(?i)\s*[(\[]\s*(official\s*)?(music\s*)?(video|audio|visuali[sz]er|lyrics?\s*video|lyrics?|m/?v|hd|hq|4k|full\s*song)\s*[)\]]"),
        re!(r"(?i)\s*[(\[]\s*official\s*[)\]]"),
    ] {
        name = credit.replace_all(&name, " ").into_owned();
    }
    let name = re!(r"\s+").replace_all(&name, " ");
    let name = name.trim().trim_end_matches([',', '-', '–', '—']).trim();
    if name.is_empty() { title.trim().into() } else { name.into() }
}
pub fn search_artist(artist: &str) -> String {
    let name = artist.strip_suffix(" - Topic").unwrap_or(artist).trim();
    if name.is_empty() { artist.trim().into() } else { name.into() }
}

// ---- Matching a recording ----------------------------------------------------------------------

#[derive(Clone, Debug)]
struct Hit {
    isrc: Option<String>,
    title: Option<String>,
    artist: Option<String>,
    length: Option<f64>,
    url: Option<String>,
}

fn red_page(isrc: &str) -> Option<String> {
    let isrc = isrc.trim().to_uppercase();
    re!(r"^[A-Z]{2}[A-Z0-9]{3}[0-9]{7}$").is_match(&isrc).then(|| format!("https://lrc.red/s/{isrc}.ttml"))
}

fn best<'a>(hits: &'a [Hit], title: &str, artist: &str, length: i64) -> Option<&'a Hit> {
    let (core, version, artists) = (core_of(title), version_of(title), artists_of(artist));
    let far = |h: &Hit| h.length.filter(|_| length > 0).map_or(0.0, |l| (l - length as f64 / 1000.0).abs());
    hits.iter()
        .filter(|h| {
            let Some(name) = &h.title else { return false };
            h.isrc.as_deref().and_then(red_page).is_some()
                && core_of(name) == core
                && version_of(name) == version
                && (artists.is_empty()
                    || !artists_of(h.artist.as_deref().unwrap_or("")).is_disjoint(&artists))
                && far(h) <= 3.0
        })
        .min_by(|a, b| far(a).total_cmp(&far(b)))
}
macro_rules! bracketed { () => { re!(r"[(\[][^)\]]*[)\]]") } }
fn core_of(title: &str) -> String {
    let bare = bracketed!().replace_all(title, " ");
    let core = normal(bare.split(" - ").next().unwrap_or(""));
    if core.is_empty() { normal(title) } else { core }
}
fn version_of(title: &str) -> HashSet<String> {
    const WORDS: [&str; 20] = [
        "live", "remix", "remixed", "mix", "acoustic", "unplugged", "instrumental", "karaoke", "cappella",
        "acapella", "demo", "edit", "version", "cover", "sped", "slowed", "reverb", "nightcore", "lofi", "orchestral",
    ];
    let mut extras: Vec<&str> = bracketed!().find_iter(title).map(|m| m.as_str()).collect();
    extras.extend(title.split_once(" - ").map(|(_, r)| r));
    normal(&extras.join(" ")).split(' ').filter(|w| WORDS.contains(w) || *w == "extended").map(String::from).collect()
}
fn artists_of(artist: &str) -> HashSet<String> {
    re!(r"(?i)\s*(?:,|&|;|/|\s+and\s+|\s+x\s+|\s+with\s+|\s+feat\.?\s+|\s+ft\.?\s+)\s*")
        .split(artist)
        .map(normal)
        .filter(|a| !a.is_empty())
        .collect()
}
fn normal(s: &str) -> String {
    let plain: String = s
        .nfd()
        .filter(|&c| !unicode_normalization::char::is_combining_mark(c))
        .flat_map(char::to_lowercase)
        .map(|c| if c.is_alphanumeric() { c } else { ' ' })
        .collect();
    plain.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn lrc_red(ask: &Ask) -> Option<Vec<Line>> {
    let known = ask.isrc.as_deref().and_then(red_page);
    let read = |url: &str| ask.page(url).map(|p| ttml(&p)).filter(|l| !l.is_empty());
    if let Some(lines) = known.as_deref().and_then(read) {
        return Some(lines);
    }
    let q = format!("{} {}", ask.title, ask.artist);
    let page = get_json(http::get("https://lrc.red/search.json").query("q", q.trim()))?;
    let hits = red_hits(&page);
    let url = best(&hits, &ask.title, &ask.artist, ask.length)?.isrc.as_deref().and_then(red_page)?;
    if Some(&url) == known.as_ref() { None } else { read(&url) }
}
fn red_hits(page: &Value) -> Vec<Hit> {
    let read = |h: &Value| Hit { isrc: h.s("isrc"), title: h.s("title"), artist: h.s("artist"), length: h.n("duration"), url: None };
    page.a("hits").iter().map(read).collect()
}
fn bini_hits(page: &Value) -> Vec<Hit> {
    let read = |h: &Value| Hit {
        isrc: h.s("isrc"),
        title: h.s("track_name"),
        artist: h.s("artist_name"),
        length: h.n("duration"),
        url: h.s("lyricsUrl").filter(|u| !u.trim().is_empty()),
    };
    page.a("results").iter().map(read).collect()
}
fn identify(ask: &Ask, within: u64) -> Option<Hit> {
    let mut req = http::get("https://lyrics-api.binimum.org/");
    if let Some(isrc) = &ask.isrc {
        req = req.query("isrc", isrc);
    } else {
        req = req.query("track", &ask.title).query("artist", &ask.artist).some("album", ask.album.as_ref());
        req = req.some("duration", Some(ask.seconds()).filter(|&s| s > 0));
    }
    let (tell, answer) = mpsc::channel();
    std::thread::spawn(move || tell.send(get_json(req)));
    let hits = bini_hits(&answer.recv_timeout(Duration::from_millis(within)).ok()??);
    match ask.isrc {
        Some(_) => hits.first(),
        None => best(&hits, &ask.title, &ask.artist, ask.length),
    }
    .cloned()
}

// ---- The other sources -------------------------------------------------------------------------

fn lrclib(ask: &Ask) -> Option<Vec<Line>> {
    let clean = |s: &str| {
        let t = re!(r"(?i)\((?:from|feat\.?|official|lyrical|video|audio|remix)[^)]*\)|\[[^\]]*\]|\b(?:official (?:video|audio|music video)|lyrical|full song|4k video)\b")
            .replace_all(s, " ");
        let t = re!(r"\s+").replace_all(t.split(" | ").next().unwrap_or(""), " ").trim().to_string();
        if t.is_empty() { s.to_string() } else { t }
    };
    let (title, artist) = (clean(&ask.title), clean(&ask.artist));
    let ask_for = |path: &str| {
        http::get(format!("https://lrclib.net/api/{path}"))
            .query("track_name", &title)
            .query("artist_name", &artist)
            .agent(AGENT)
    };
    let exact = ask_for("get").query("duration", ask.seconds()).read_json().ok().and_then(|r| (&r).s("syncedLyrics"));
    let synced = exact.or_else(|| {
        let hits = ask_for("search").read_json().ok()?;
        let far = |h: &&Value| (h.n("duration").unwrap_or(0.0) - ask.seconds() as f64).abs();
        hits.as_array()?
            .iter()
            .filter(|h| h.s("syncedLyrics").is_some_and(|s| !s.trim().is_empty()))
            .min_by(|a, b| far(a).total_cmp(&far(b)))?
            .s("syncedLyrics")
    });
    Some(lrc(&synced?))
}

fn plus(ask: &Ask) -> Option<Vec<Line>> {
    const MIRRORS: [&str; 6] = [
        "https://lyricsplus.prjktla.my.id",
        "https://lyricsplus.atomix.one",
        "https://lyricsplus.binimum.org",
        "https://lyricsplus.prjktla.workers.dev",
        "https://lyricsplus-seven.vercel.app",
        "https://lyrics-plus-backend.vercel.app",
    ];
    let (tell, answers) = mpsc::channel();
    for host in MIRRORS {
        let req = http::get(format!("{host}/v2/lyrics/get")).query("title", &ask.title).query("artist", &ask.artist);
        let req = req.some("duration", Some(ask.seconds()).filter(|&s| s > 0));
        let req = req.some("album", ask.album.as_ref()).some("isrc", ask.isrc.as_ref());
        let tell = tell.clone();
        std::thread::spawn(move || {
            let lines = get_json(req).map(|r| plus_lines(&r)).filter(|l| !l.is_empty());
            let _ = tell.send(lines);
        });
    }
    drop(tell);
    answers.into_iter().flatten().next()
}
fn plus_lines(r: &Value) -> Vec<Line> {
    let whole = |v: &Value, k: &str| v.n(k).map(|n| n as i64);
    let mut sung: Vec<(Line, Option<String>, bool)> = r
        .a("lyrics")
        .iter()
        .filter_map(|l| {
            let start = whole(l, "time")?;
            let runs: Vec<Run> = l
                .a("syllabus")
                .iter()
                .filter_map(|s| {
                    let at = whole(s, "time")?;
                    Some(Run { start: at, end: at + whole(s, "duration").unwrap_or(0), raw: s.s("text")? })
                })
                .collect();
            let words = words_of(&runs, true);
            let line = match words.first() {
                Some(first) => {
                    let text = words.iter().map(|w| w.text.as_str()).collect::<Vec<_>>().join(" ");
                    Line::worded(start.min(first.start), text, words)
                }
                None => {
                    let text = l.s("text").filter(|t| !t.trim().is_empty())?;
                    let until = whole(l, "duration").filter(|&d| d > 0).map(|d| start + d);
                    Line { sung_until: until, ..Line::new(start, text.trim()) }
                }
            };
            let opposite = l.a("element").iter().any(|t| matches!(t.as_str(), Some("opposite" | "right")));
            Some((line, l.o("element").s("singer"), opposite))
        })
        .collect();
    sung.sort_by_key(|(l, _, _)| l.at);
    let agents = r.p("metadata.agents");
    let kind = |id: &str| {
        agents?.as_object()?.iter().find(|(k, a)| a.s("alias").as_ref().unwrap_or(k) == id).and_then(|(_, a)| a.s("type"))
    };
    let voices: Vec<Option<String>> = sung.iter().map(|s| s.1.clone()).collect();
    let at = sides(&voices, &kind);
    let set = |((l, _, opposite), side): ((Line, _, bool), Side)| Line { side: if opposite { Side::End } else { side }, ..l };
    with_gaps(sung.into_iter().zip(at).map(set).collect())
}

fn unison(entry: &Value) -> Option<Vec<Line>> {
    let text = entry.s("lyrics").filter(|t| !t.trim().is_empty())?;
    let is = |k: &str, what: &str| entry.s(k).is_some_and(|v| v.eq_ignore_ascii_case(what));
    Some(if is("format", "ttml") {
        ttml(&text)
    } else if is("syncType", "plain") {
        plain(&text)
    } else {
        Some(enhanced(&text)).filter(|l| !l.is_empty()).unwrap_or_else(|| lrc(&text))
    })
    .filter(|l| !l.is_empty())
}

fn simp(ask: &Ask) -> Option<Vec<Line>> {
    let r = get_json(http::get(format!("https://api-lyrics.simpmusic.org/v1/{}", ask.id)))?;
    if (&r).b("success") != Some(true) {
        return None;
    }
    let far = |t: &&Value| (t.n("duration").unwrap_or(0.0) as i64 - ask.seconds()).abs();
    let track = (&r).a("data").iter().filter(|t| ask.seconds() <= 0 || far(t) <= 10).min_by_key(far)?;
    let read = |k: &str, how: fn(&str) -> Vec<Line>| track.s(k).map(|t| how(&t)).filter(|l| !l.is_empty());
    read("richSyncLyrics", enhanced).or_else(|| read("syncedLyrics", lrc))
}

/// All the words in a piece of YouTube's JSON.
fn strings(v: &Value, out: &mut String) {
    match v {
        Value::String(s) => out.push_str(s),
        Value::Number(n) => out.push_str(&n.to_string()),
        Value::Array(a) => a.iter().for_each(|v| strings(v, out)),
        Value::Object(o) => match v.s("text").or_else(|| v.s("simpleText")) {
            Some(s) => out.push_str(&s),
            None => o.values().for_each(|v| strings(v, out)),
        },
        _ => {}
    }
}
fn words_in(v: Option<&Value>) -> String {
    let mut out = String::new();
    if let Some(v) = v {
        strings(v, &mut out);
    }
    out
}

fn youtube(id: &str) -> Option<Vec<Line>> {
    if !is_video(id) {
        return None;
    }
    let next = client::next(id).ok()?;
    let tabs = every(Some(&next), "tabRenderer");
    let end = |t: &Value| every(Some(t), "browseEndpoint").first().map(|e| (*e).clone());
    let named = tabs.iter().find(|t| words_in(t.get("title")).eq_ignore_ascii_case("lyrics")).and_then(|t| end(t));
    let endpoint = named.or_else(|| tabs.iter().skip(1).find_map(|t| end(t)))?;
    let (page, params) = ((&endpoint).s("browseId")?, (&endpoint).s("params"));
    if let Ok(mobile) = client::browse_mobile(&page, params.as_deref()) {
        if let Some(lines) = timed_tab(&mobile).or_else(|| plain_tab(&mobile)) {
            return Some(lines);
        }
    }
    plain_tab(&client::browse(&page, params.as_deref()).ok()?)
}
fn timed_tab(page: &Value) -> Option<Vec<Line>> {
    fn find(v: &Value) -> Option<&Vec<Value>> {
        match v {
            Value::Object(o) => o.get("timedLyricsData").and_then(Value::as_array).or_else(|| o.values().find_map(find)),
            Value::Array(a) => a.iter().find_map(find),
            _ => None,
        }
    }
    let mut lines: Vec<Line> = find(page)?
        .iter()
        .filter_map(|l| {
            let text = l.s("lyricLine").unwrap_or_default().trim().to_string();
            let cue = l.o("cueRange");
            let at = cue.n("startTimeMilliseconds")? as i64;
            let until = cue.n("endTimeMilliseconds").map(|n| n as i64);
            (!text.is_empty()).then(|| Line { sung_until: until, ..Line::new(at, text) })
        })
        .collect();
    lines.sort_by_key(|l| l.at);
    (!lines.is_empty()).then_some(lines)
}
fn plain_tab(page: &Value) -> Option<Vec<Line>> {
    let shelf = *every(Some(page), "musicDescriptionShelfRenderer").first()?;
    Some(plain(&words_in(shelf.get("description")))).filter(|l| !l.is_empty())
}
fn captions(page: &Value) -> Option<Vec<Line>> {
    let mut lines: Vec<Line> = every(Some(page), "transcriptCueRenderer")
        .iter()
        .filter_map(|c| {
            let text = words_in(c.get("cue"));
            let text = text.trim_matches([' ', '\n', '♪']);
            Some(Line::new(c.n("startOffsetMs")? as i64, text)).filter(|l| !l.text.is_empty())
        })
        .collect();
    lines.sort_by_key(|l| l.at);
    (!lines.is_empty()).then_some(lines)
}

fn kugou(ask: &Ask) -> Option<Vec<Line>> {
    let bare = |s: &str| {
        let t = re!(r"[(（].*?[)）]").replace_all(s, "").trim().to_string();
        if t.is_empty() { s.to_string() } else { t }
    };
    let mut keyword = format!("{} - {}", bare(&ask.title), bare(&ask.artist));
    if let Some(album) = &ask.album {
        keyword.push(' ');
        keyword.push_str(album);
    }
    let seconds = ask.seconds();
    let search = |k: &str, v: &str, length: Option<i64>| {
        let req = http::get("https://lyrics.kugou.com/search").query("ver", 1).query("man", "yes").query("client", "pc");
        let r = get_json(req.query(k, v).some("duration", length))?;
        let c = (&r).a("candidates").first()?;
        Some((c.s("id")?, c.s("accesskey")?))
    };
    let songs = http::get("https://mobileservice.kugou.com/api/v3/search/song")
        .query("version", 9108)
        .query("plat", 0)
        .query("pagesize", 8)
        .query("showtype", 0)
        .query("keyword", &keyword);
    let songs = get_json(songs);
    let far = |s: &&Value| (s.n("duration").unwrap_or(-1.0) as i64 - seconds).abs();
    let mut near: Vec<&Value> =
        songs.as_ref().p("data").a("info").iter().filter(|s| seconds <= 0 || far(s) <= 8).collect();
    near.sort_by_key(far);
    let (id, key) = near
        .iter()
        .filter_map(|s| s.s("hash"))
        .find_map(|h| search("hash", &h, None))
        .or_else(|| search("keyword", &keyword, Some(seconds * 1000).filter(|&s| s > 0)))?;
    let file = http::get("https://lyrics.kugou.com/download")
        .query("fmt", "lrc")
        .query("charset", "utf8")
        .query("client", "pc")
        .query("ver", 1)
        .query("id", id)
        .query("accesskey", key);
    let content = (&get_json(file)?).s("content")?;
    let text = String::from_utf8(base64::engine::general_purpose::STANDARD.decode(content).ok()?).ok()?;
    Some(lrc(&without_credits(&text)))
}
fn without_credits(text: &str) -> String {
    let stamped = re!(r"^\[[0-9]{2}:[0-9]{2}\.[0-9]{2,3}\].*$");
    let credit = re!(r"^.+\][^\[]+[:：].+$");
    let lines: Vec<&str> = text.lines().filter(|l| stamped.is_match(l)).collect();
    // Only the first half, so that credits at the end of a short song do not take the song with them.
    let head = lines.iter().take(31.min(lines.len() / 2 + 1)).rposition(|l| credit.is_match(l)).map_or(0, |i| i + 1);
    let body = &lines[head..];
    let tail = body.iter().rev().take(31).position(|l| credit.is_match(l)).map_or(0, |i| i + 1);
    body[..body.len() - tail].join("\n")
}
/// "Pure music, please enjoy": what Chinese catalogues write for an instrumental.
fn is_notice(lines: &[Line]) -> bool {
    let mut sung = lines.iter().map(|l| l.text.trim()).filter(|t| !t.is_empty()).peekable();
    sung.peek().is_some() && sung.all(|t| re!(r"纯音乐.*欣赏").is_match(t))
}

fn megalobiz(ask: &Ask) -> Option<Vec<Line>> {
    let base = "https://www.megalobiz.com";
    let q = format!("{} {}", ask.artist, ask.title);
    let results = get(http::get(format!("{base}/searchall")).query("qry", q.trim()))?;
    let path = re!(r#"(?i)href=["'](/lrc/maker/download/[^"']+)["']"#).captures(&results)?[1].replace("&amp;", "&");
    let page = get(http::get(format!("{base}{path}")))?;
    let raw = &re!(r#"(?is)id=["']lrc_[^"']*_details["'][^>]*>(.*?)</span>"#).captures(&page)?[1];
    let text = re!(r"(?i)<br\s*/?>").replace_all(raw, "\n");
    let lines = lrc(&re!(r"<[^>]+>").replace_all(&text, ""));
    lines.iter().any(|l| !l.text.trim().is_empty()).then_some(lines)
}

// ---- Genius ------------------------------------------------------------------------------------

fn genius(title: &str, artist: &str) -> Option<Vec<Line>> {
    let clean = |s: &str| {
        let t = re!(r"[♪♫★☆【】《》「」~_]").replace_all(s, " ");
        let t = re!(r"(?i)\s*[(\[]\s*(?:from|feat\.?|ft\.?|featuring|with|prod\.?|produced by|official|lyrical|video|audio|remix|music video|visualizer|mv|hd|4k|hq|full song)[^)\]]*[)\]]|\s*\b(?:official\s+(?:music\s+)?(?:video|audio)|lyrical(?:\s+video)?|full\s+song|4k\s+video|hd\s+video|music\s+video)\b")
            .replace_all(&t, " ")
            .into_owned();
        let t = re!(r"(?i)\b(?:prod(?:uced)?\.?(?:\s+by)?)\s+.*$").replace_all(&t, " ").into_owned();
        let t = re!(r"\s+").replace_all(t.split(" | ").next().unwrap_or(""), " ").trim().to_string();
        if t.is_empty() { s.trim().to_string() } else { t }
    };
    let (title, artist) = (clean(title), clean(artist));
    let same = |a: &str, b: &str| a.trim().to_lowercase() == b.trim().to_lowercase();
    // "Artist - Title" or "Title - Artist" in one string.
    let (song, singer) = match re!(r"\s*[-–—:]\s*").splitn(&title, 2).collect::<Vec<_>>()[..] {
        [a, b] if same(a, &artist) => (b.trim().to_string(), artist.clone()),
        [a, b] if same(b, &artist) => (a.trim().to_string(), artist.clone()),
        [a, b] => {
            let song = if a.trim().is_empty() || b.trim().is_empty() { title.clone() } else { b.trim().to_string() };
            (song, if artist.is_empty() { a.trim().to_string() } else { artist.clone() })
        }
        _ => (title.clone(), artist.clone()),
    };
    let bare = re!(r"\s*[(\[].*?[)\]]").replace_all(&song, " ").into_owned();
    let bare = re!(r"[^\p{L}\p{N}\s]").replace_all(&bare, " ").into_owned();
    let bare = re!(r"\s+").replace_all(&bare, " ").trim().to_string();
    let mut tries: Vec<(String, &str, &str)> = vec![];
    if !singer.is_empty() && !song.is_empty() {
        tries.push((format!("{singer} {song}"), &song, &singer));
    }
    if !singer.is_empty() && !bare.is_empty() && bare != song {
        tries.push((format!("{singer} {bare}"), &bare, &singer));
    }
    if title != song {
        tries.push((format!("{artist} {title}").trim().into(), &title, &artist));
        tries.push((title.clone(), &song, &singer));
    }
    if !bare.is_empty() {
        tries.push((bare.clone(), &bare, &singer));
    } else if !song.is_empty() {
        tries.push((song.clone(), &song, &singer));
    }
    let page = |url: String| {
        http::get(url)
            .agent("BitChord")
            .header("Accept", "text/html,application/xhtml+xml,application/xml;q=0.9,application/json,*/*;q=0.8")
            .header("Accept-Language", "en-US,en;q=0.9")
            .timeout(8)
            .text()
            .ok()
    };
    let mut asked = HashSet::new();
    let url = tries.into_iter().filter(|t| asked.insert(t.0.clone())).find_map(|(q, song, singer)| {
        let r: Value = serde_json::from_str(&page(http::get("https://genius.com/api/search/multi").query("q", q).url)?).ok()?;
        let songs = r.p("response").a("sections").iter().find(|s| s.s("type").as_deref() == Some("song"))?;
        genius_best(songs.a("hits"), song, singer)?.s("url")
    })?;
    genius_page(&page(url)?)
}
fn genius_best<'a>(hits: &'a [Value], title: &str, artist: &str) -> Option<&'a Value> {
    let (title, artist) = (title.to_lowercase(), artist.to_lowercase());
    let mut best: Option<(i32, &Value)> = None;
    for hit in hits.iter().filter_map(|h| h.o("result")) {
        let low = |k: &str| hit.s(k).unwrap_or_default().to_lowercase();
        let (t, a, path) = (low("title"), low("artist_names"), low("path"));
        let near = |have: &str, want: &str| !want.is_empty() && (have.contains(want) || want.contains(have));
        let (t_near, a_near) = (near(&t, &title), near(&a, &artist));
        if !t_near && !a_near {
            continue;
        }
        let mut score = if t == title { 50 } else if t_near { 25 } else { 0 };
        score += if !a_near { 0 } else if a == artist { 40 } else { 20 };
        if path.contains("translation") && !title.contains("translation") {
            score -= 30;
        }
        if path.contains("türkçe") || path.contains("polskie-tlumaczenie") {
            score -= 40;
        }
        if path.contains("tracklist") || path.contains("album-art") {
            score -= 50;
        }
        if score > 0 && best.is_none_or(|(b, _)| score > b) {
            best = Some((score, hit));
        }
    }
    best.map(|b| b.1)
}
fn genius_page(html: &str) -> Option<Vec<Line>> {
    fn has(t: &Tag, class: &str) -> bool { t.attr("class").split_whitespace().any(|c| c == class) }
    fn text(t: &Tag, out: &mut String) {
        for k in &t.kids {
            match k {
                Node::Text(s) => out.push_str(s),
                Node::Tag(t) if t.name == "br" => out.push('\n'),
                Node::Tag(t) => {
                    let skip = t.attr("data-exclude-from-selection") == "true"
                        || ["LyricsHeader__Container", "SongBioPreview__Container", "InreadAd__Container"].iter().any(|c| has(t, c))
                        || matches!(t.name.as_str(), "button" | "script" | "style");
                    if skip {
                        continue;
                    }
                    if t.name == "p" {
                        out.push('\n');
                    }
                    text(t, out);
                }
            }
        }
    }
    let doc = markup::read(html, true);
    let mut parts = doc.find(&|t| t.name == "div" && t.attr("data-lyrics-container") == "true");
    if parts.is_empty() {
        parts = doc.find(&|t| t.name == "div" && has(t, "lyrics"));
    }
    let mut raw = String::new();
    for p in parts {
        let mut one = String::new();
        text(p, &mut one);
        if !one.trim().is_empty() {
            raw += &one;
            raw.push('\n');
        }
    }
    let raw = raw.replace(['\u{A0}', '\u{200B}', '\u{FEFF}'], " ");
    let raw = re!(r"(?i)\d*You might also like").replace_all(&raw, "");
    let tail = re!(r"(?i)\d*Embed\s*$");
    let raw = tail.replace(raw.trim(), "");
    let mut lines: Vec<Line> = Vec::new();
    for l in raw.trim().lines() {
        let l = tail.replace(l.trim(), "").trim().to_string();
        if !l.is_empty() || lines.last().is_some_and(|p| !p.is_gap()) {
            lines.push(Line::new(0, l));
        }
    }
    while lines.last().is_some_and(Line::is_gap) {
        lines.pop();
    }
    (!lines.is_empty()).then_some(lines)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn order_keeps_new_sources_in_place() {
        let mut saved = vec![Source::LrcLib, Source::Simp];
        saved.extend(Source::ALL.into_iter().filter(|s| !matches!(s, Source::LrcRed | Source::LrcLib)));
        let ordered = Source::ordered(&saved);
        assert_eq!(ordered[..3], [Source::LrcRed, Source::LrcLib, Source::Bini]);
        assert_eq!(ordered.len(), Source::ALL.len());
        let without: Vec<_> = Source::ALL.into_iter().filter(|s| *s != Source::Portato).collect();
        assert_eq!(Source::ordered(&without), Source::ALL);
    }

    #[test]
    fn picks_timed_over_plain() {
        let at = |t: i64| move || Some(vec![Line::new(t, "line")]);
        let two = [(Source::YouTube, at(0)), (Source::LrcLib, at(1000))];
        assert_eq!(pick(two.into_iter(), true).unwrap().0, Source::LrcLib);
        assert_eq!(pick([(Source::YouTube, at(0))].into_iter(), true).unwrap().0, Source::YouTube);
        let genius = [(Source::YouTube, at(0)), (Source::Genius, at(5))];
        assert_eq!(pick(genius.into_iter(), false).unwrap().0, Source::YouTube);
    }

    #[test]
    fn titles_for_searching() {
        for t in ["Dracula (feat. JENNIE)", "Dracula (with JENNIE)", "Dracula [ft. JENNIE]", "Dracula feat. JENNIE", "Dracula featuring JENNIE"] {
            assert_eq!(search_title(t), "Dracula");
        }
        for t in ["Blinding Lights (Official Video)", "Blinding Lights (Official Music Video)", "Blinding Lights [Lyrics]", "Blinding Lights (4K)"] {
            assert_eq!(search_title(t), "Blinding Lights");
        }
        for t in ["Dracula (JENNIE Remix)", "Everlong (Acoustic)", "Song 2 (Live)", "Nights (Sped Up)", "(Official Video)"] {
            assert_eq!(search_title(t), t);
        }
        assert_eq!(search_title("Levitating (feat. DaBaby) [Official Video]"), "Levitating");
        assert_eq!(search_artist("Tame Impala - Topic"), "Tame Impala");
    }

    #[test]
    fn matches_the_right_recording() {
        let page = json!({"hits": [
            {"isrc": "GBUM71100986", "title": "Bohemian Rhapsody (Operatic Section / 2011 A Cappella Mix)", "artist": "Queen", "duration": 64.969},
            {"isrc": "GBUM71029604", "title": "Bohemian Rhapsody (Remastered 2011)", "artist": "Queen", "duration": 356.52},
            {"isrc": "GBCEG0100046", "title": "Bohemian Rhapsody (Live)", "artist": "Queen", "duration": 352.04},
            {"isrc": "INS181303031", "title": "Tum Hi Ho (From \"Aashiqui 2\")", "artist": "Arijit Singh", "duration": 261.974},
            {"isrc": "GB8KE2422340", "title": "Tum Hi Ho", "artist": "Imazee", "duration": 163.699}]});
        let hits = red_hits(&page);
        let isrc = |t, a, l| best(&hits, t, a, l).and_then(|h| h.isrc.clone());
        assert_eq!(isrc("Bohemian Rhapsody", "Queen", 355_000).as_deref(), Some("GBUM71029604"));
        assert_eq!(isrc("Bohemian Rhapsody (Live)", "Queen", 352_000).as_deref(), Some("GBCEG0100046"));
        assert_eq!(isrc("Bohemian Rhapsody", "Queen", 352_000), None);
        assert_eq!(isrc("Tum Hi Ho", "Mithoon, Arijit Singh", 262_000).as_deref(), Some("INS181303031"));
        assert_eq!(isrc("Tum Hi Ho", "Imazee Fan", 163_000), None);
        assert_eq!(red_page(" gbum71029604 ").as_deref(), Some("https://lrc.red/s/GBUM71029604.ttml"));
        assert_eq!(red_page("../search.json?q=x"), None);
    }

    #[test]
    fn youtube_tabs() {
        let page = json!({"x": [{"timedLyricsData": [
            {"lyricLine": "later", "cueRange": {"startTimeMilliseconds": "5000"}},
            {"lyricLine": " ", "cueRange": {"startTimeMilliseconds": "1"}},
            {"lyricLine": "sooner", "cueRange": {"startTimeMilliseconds": 1000, "endTimeMilliseconds": "3400"}}]}]});
        let lines = timed_tab(&page).unwrap();
        assert_eq!(lines.iter().map(|l| l.text.as_str()).collect::<Vec<_>>(), ["sooner", "later"]);
        assert_eq!(lines[0].sung_until, Some(3400));
        let page = json!({"contents": {"musicDescriptionShelfRenderer": {"description": {"runs": [{"text": "first line\nsecond line"}]}}}});
        assert!(timed_tab(&page).is_none());
        assert_eq!(plain_tab(&page).unwrap()[1], Line::new(0, "second line"));
    }

    #[test]
    fn plus_and_genius() {
        let r = json!({"lyrics": [
            {"time": 5000, "duration": 900, "text": "x", "element": {"singer": "v1"}, "syllabus": [
                {"time": 5000, "duration": 300, "text": "long "}, {"time": 5300, "duration": 100, "text": "e"}, {"time": 5400, "duration": 300, "text": "nough"}]},
            {"time": 7000, "duration": 500, "text": "two", "element": {"singer": "v2"}, "syllabus": []}]});
        let lines = plus_lines(&r);
        assert!(lines[0].is_gap());
        assert_eq!(lines[1].words.iter().map(|w| w.text.as_str()).collect::<Vec<_>>(), ["long", "enough"]);
        assert_eq!(lines[1].words[1].parts.len(), 2);
        assert_eq!((lines[1].side, lines[2].side), (Side::Start, Side::End));
        let html = r#"<html><script>if (a<b) {}</script><div class="x"><div data-lyrics-container="true" class="L"><div data-exclude-from-selection="true">12 Contributors</div>[Verse 1]<br/>Don&#x27;t <a href="/1"><span>stop</span></a><br>now<br><br><br>End5Embed</div></div></html>"#;
        let text: Vec<String> = genius_page(html).unwrap().into_iter().map(|l| l.text).collect();
        assert_eq!(text, ["[Verse 1]", "Don't stop", "now", "", "End"]);
    }

    #[test]
    fn credits_go_and_notices_are_nothing() {
        let t = "[00:00.10]词：某\n[00:01.00]曲：某\n[00:05.00]words\n[00:09.00]more\n[00:12.00]制作：某";
        assert_eq!(without_credits(t), "[00:05.00]words\n[00:09.00]more");
        assert!(is_notice(&[Line::new(0, "纯音乐，请欣赏")]));
        assert!(!is_notice(&[Line::new(0, "")]));
    }
}
