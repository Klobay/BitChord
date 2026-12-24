//! Telling whether two listings are the same recording.
use crate::model::{duration_ms, Song};
use crate::text::re;
use std::collections::{BTreeSet, HashSet};
use unicode_normalization::{char::is_combining_mark, UnicodeNormalization};

pub const CLOSE: i64 = 30;
const VERSIONS: &[&str] = &[
    "remix", "remixes", "rmx", "refix", "flip", "bootleg", "mashup", "medley", "live", "concert", "unplugged", "acoustic", "instrumental", "karaoke",
    "vocals", "vocal", "acapella", "acappella", "backing", "stems", "stem", "cover", "demo", "reprise", "remake", "rework", "extended", "edit",
    "version", "mix", "dub", "vip", "session", "sessions", "sped", "slowed", "reverb", "nightcore", "lofi", "orchestral", "symphonic",
    "part", "pt", "chapter", "カバー", "カラオケ", "リミックス", "ライブ", "アコースティック", "インスト", "バージョン", "歌ってみた", "踊ってみた", "弾いてみた",
    "翻唱", "现场", "混音", "커버", "라이브", "리믹스",
];
const TAKES: &[&str] = &["instrumental", "karaoke", "acapella", "acappella", "remix", "rmx", "nightcore"];
const NO_VOCALS: &[&str] = &["instrumental", "karaoke", "acapella", "acappella", "backing", "stems", "stem"];
const NEUTRAL: &[&str] = &[
    "albumversion", "originalversion", "originalmix", "singleversion", "radioversion", "radioedit", "stereoversion", "monoversion",
    "studioversion", "fullversion", "standardversion", "explicitversion", "deluxeversion", "originaltrack",
];
const TYPES: &[&str] = &["música", "musica", "vídeo", "video", "song", "album", "álbum", "artista", "artist"];
const NOISE: &[&str] = &[
    "official", "video", "audio", "lyrics", "lyric", "lyrical", "visualizer", "song", "songs", "full", "music", "the", "and", "from", "feat", "ft",
    "featuring", "with", "new", "latest", "free", "download", "remaster", "remastered", "explicit", "clean", "bonus", "track", "deluxe", "original",
    "album", "single", "hd", "hq", "4k", "mp3",
];
const ALBUM_NOISE: &[&str] = &["album", "deluxe", "edition", "expanded", "remaster", "remastered", "version", "explicit", "clean", "bonus", "anniversary"];
const TRAILING: &[&str] = &[
    "song", "songs", "video", "audio", "lyrics", "lyric", "lyrical", "official", "full", "hd", "hq", "4k", "mp3", "ost", "soundtrack",
];

#[derive(Clone, Debug, Default)]
pub struct Target {
    pub title: String,
    pub artist: String,
    pub secs: Option<i64>,
    pub album: Option<String>,
    pub explicit: Option<bool>,
    pub is_video: bool,
}
#[derive(Clone, Debug, Default)]
struct Parts {
    words: Vec<String>,
    core: String,
    versions: BTreeSet<String>,
    context: HashSet<String>,
}
pub fn secs(text: Option<&str>) -> Option<i64> {
    Some(duration_ms(text) / 1000).filter(|s| *s > 0)
}
fn cjk(c: char) -> bool {
    matches!(c, '\u{3040}'..='\u{30ff}' | '\u{4e00}'..='\u{9fff}' | '\u{ac00}'..='\u{d7af}')
}
fn normal(t: &str) -> String {
    let t: String = t.nfkc().collect::<String>().to_lowercase().replace('&', " and ");
    t.chars().map(|c| match c { '「' | '『' | '【' | '〈' | '《' | '〔' | '［' | '｛' => '(', '」' | '』' | '】' | '〉' | '》' | '〕' | '］' | '｝' => ')', c => c }).collect()
}
fn is_latin(c: char) -> bool {
    matches!(c, '\u{aa}' | '\u{ba}' | '\u{c0}'..='\u{d6}' | '\u{d8}'..='\u{f6}' | '\u{f8}'..='\u{2b8}' | '\u{1e00}'..='\u{1eff}')
}
pub fn fold_latin(t: &str) -> String {
    t.chars().flat_map(|c| -> Vec<char> {
        if c == 'ı' { vec!['i'] } else if is_latin(c) { std::iter::once(c).nfd().filter(|x| !is_combining_mark(*x)).collect() } else { vec![c] }
    }).collect()
}
fn words(t: &str) -> Vec<String> {
    t.split(|c: char| c.is_whitespace() || matches!(c, '.' | '·' | '~' | '〜'))
        .map(|w| w.chars().filter(|c| c.is_alphabetic() || c.is_numeric()).collect::<String>()).filter(|w| !w.is_empty()).collect()
}
fn has(list: &[&str], w: &str) -> bool { list.contains(&w) }
fn classify(seg: &str, p: &mut Parts) {
    let w = words(seg);
    if w.is_empty() || has(NEUTRAL, &w.concat()) { return }
    let marks: Vec<&String> = w.iter().filter(|w| has(VERSIONS, w)).collect();
    if !marks.is_empty() { p.versions.extend(marks.into_iter().cloned()); return }
    p.context.extend(w.into_iter().filter(|w| (w.chars().count() > 2 || w.chars().any(cjk)) && !has(NOISE, w)));
}
fn is_artist(t: &str, artist: &str) -> bool {
    let w = words(t);
    let credited = words(&normal(artist));
    !w.is_empty() && w.iter().all(|w| credited.contains(w))
}
fn files_as_latin(t: &str) -> bool {
    words(t).iter().any(|w| w.chars().any(|c| c.is_ascii_alphanumeric()) && !has(VERSIONS, w) && !has(NOISE, w) && !has(TRAILING, w) && w != "and")
}
fn dash(t: &str) -> Option<(&str, &str)> {
    re!(r"\s+[-–—|]+\s+").find(t).map(|m| (&t[..m.start()], &t[m.end()..]))
}
/// Drops Brazilian credits such as "part. Someone", but keeps "part. 2" and "part. ii".
fn without_part_credit(t: &str) -> String {
    let mut out = String::new();
    let mut rest = t;
    while let Some(m) = re!(r"\bpart\.\s+[^)\]]*[)\]]?|\bpart\s+(?:esp\.?|especial)\b[^)\]]*[)\]]?").find(rest) {
        let numbered = re!(r"^part\.\s+(?:\d|[ivx]+\b)").is_match(m.as_str());
        out.push_str(&rest[..m.start()]);
        let end = if numbered { m.start() + 5 } else { m.end() };
        out.push_str(if numbered { "part." } else { " " });
        rest = &rest[end..];
    }
    out + rest
}
fn parse(raw: &str, artist: &str) -> Parts {
    let mut p = Parts::default();
    let mut t = without_part_credit(&normal(raw));
    let brackets = re!(r"[(\[]([^()\[\]]*)[)\]]");
    for _ in 0..3 {
        for c in brackets.captures_iter(&t) { classify(&c[1], &mut p) }
        t = brackets.replace_all(&t, " ").into_owned();
    }
    if let Some(i) = t.find(['(', '[']) { classify(&t[i..].to_string(), &mut p); t.truncate(i) }
    for _ in 0..3 {
        let Some((head, tail)) = dash(&t) else { break };
        let keep_tail = is_artist(head, artist) || (!files_as_latin(head) && files_as_latin(tail) && !is_artist(tail, artist));
        let (keep, drop) = if keep_tail { (tail, head) } else { (head, tail) };
        classify(drop, &mut p);
        t = keep.to_string();
    }
    t = re!(r"\b(feat|ft|featuring|with)\b.*").replace(&t, " ").into_owned();
    let mut w: Vec<String> = words(&t).into_iter().filter(|w| w != "and").collect();
    while w.len() > 1 {
        let last = w.last().unwrap().clone();
        if has(TRAILING, &last) { w.pop(); } else if has(TAKES, &last) { p.versions.insert(last); w.pop(); } else { break }
    }
    p.core = if t.chars().any(cjk) { re!(r"[\s\p{P}・～〜ー-]+").replace_all(&t, "").into_owned() } else { fold_latin(&w.concat()) };
    p.words = w;
    p
}
pub fn searchable(title: &str, artist: &str) -> String {
    let p = parse(title, artist);
    p.words.into_iter().chain(p.versions).collect::<Vec<_>>().join(" ")
}
fn artist_cut() -> &'static regex::Regex {
    re!(r"\s*(?:[,&/;·|、，×]|\band\b|\bx\b|\bvs\.?\b|\bfeat\.?\b|\bft\.?\b|\bfeaturing\b|\bwith\b)\s*")
}
pub fn primary_artist(a: &str) -> String {
    let n = normal(a);
    let first = artist_cut().split(&n).next().unwrap_or("").trim().to_string();
    if has(TYPES, &first) { String::new() } else { first }
}
fn names(a: &str) -> HashSet<Vec<String>> {
    artist_cut().split(&fold_latin(&normal(a))).map(|n| words(n).into_iter().filter(|w| w.chars().count() > 1).collect::<Vec<_>>()).filter(|n| !n.is_empty()).collect()
}
pub fn shares_artist(a: &str, b: &str) -> bool {
    let within = |o: &[String], i: &[String]| o.windows(i.len()).any(|w| w == i);
    let (a, b) = (names(a), names(b));
    a.iter().any(|a| b.iter().any(|b| within(a, b) || within(b, a)))
}
fn artist_score(want: &str, got: &str) -> Option<i64> {
    let (a, b) = (names(want), names(got));
    if a.is_empty() || b.is_empty() { return Some(0) }
    if !shares_artist(want, got) { return None }
    Some(if a == b { 25 } else { 10 })
}
fn translation(a: &Parts, b: &Parts) -> bool {
    let only_cjk = |p: &Parts| p.core.chars().any(cjk) && !files_as_latin(&p.core);
    if !((only_cjk(a) && files_as_latin(&b.core)) || (only_cjk(b) && files_as_latin(&a.core))) { return false }
    // The words in brackets, in whatever order they were met, must spell the other title.
    let spells = |c: &HashSet<String>, core: &str| {
        let v: Vec<String> = c.iter().map(|w| fold_latin(w)).collect();
        !v.is_empty() && v.iter().map(String::len).sum::<usize>() == core.len() && spelled(core, &mut v.clone())
    };
    spells(&a.context, &b.core) || spells(&b.context, &a.core)
}
fn spelled(core: &str, parts: &mut Vec<String>) -> bool {
    if parts.is_empty() { return core.is_empty() }
    (0..parts.len()).any(|i| {
        let w = parts.remove(i);
        let ok = core.strip_prefix(&*w).is_some_and(|rest| spelled(rest, parts));
        parts.insert(i, w);
        ok
    })
}
fn album_key(a: Option<&str>) -> Option<String> {
    let mut t = normal(a?.trim());
    for _ in 0..3 { t = re!(r"[(\[]([^()\[\]]*)[)\]]").replace_all(&t, " ").into_owned() }
    let k: String = words(&t).into_iter().filter(|w| !has(ALBUM_NOISE, w)).collect();
    (!k.is_empty()).then_some(k)
}

impl Target {
    pub fn of(s: &Song) -> Target {
        Target { title: s.title.clone(), artist: s.artist.clone(), secs: secs(s.duration.as_deref()), album: s.album.clone(), explicit: Some(s.explicit), is_video: s.is_video }
    }
    pub fn named(title: &str, artist: &str, secs: Option<i64>) -> Target {
        Target { title: title.into(), artist: artist.into(), secs, ..Target::default() }
    }
    /// What to type into a search, best first.
    pub fn queries(&self) -> Vec<String> {
        let t = searchable(&self.title, &self.artist);
        if t.is_empty() { return vec![] }
        let a = primary_artist(&self.artist);
        let mut out = if a.is_empty() { vec![] } else { vec![format!("{t} {a}")] };
        out.push(t.clone());
        let latin = romaji(&t).trim().to_string();
        let other = Some(latin).filter(|l| !l.is_empty() && *l != t && l.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == ' ')).or_else(|| {
            let n = normal(&self.title);
            let (h, l) = dash(&n)?;
            let (h, l) = (searchable(h, ""), searchable(l, ""));
            if h.is_empty() || l.is_empty() || h == l || !(romaji(&h) == l || romaji(&l) == h) { return None }
            [h, l].into_iter().find(|x| *x != t)
        });
        out.extend(other);
        let mut seen = HashSet::new();
        out.retain(|q| seen.insert(q.clone()));
        out
    }
    pub fn within(&self, s: &Song, by: i64) -> bool {
        matches!((self.secs, secs(s.duration.as_deref())), (Some(a), Some(b)) if (a - b).abs() <= by)
    }
    pub fn score(&self, s: &Song) -> Option<i64> {
        let (want, got) = (parse(&self.title, &self.artist), parse(&s.title, &s.artist));
        if want.core.is_empty() || got.core.is_empty() { return None }
        let short = |p: &Parts| p.core.chars().count() <= 3;
        let same = want.core == got.core || romaji(&want.core) == romaji(&got.core) || translation(&want, &got)
            || (!short(&want) && !short(&got) && (want.core.contains(&got.core) || got.core.contains(&want.core)));
        if !same { return None }
        let marks = s.album.as_deref().filter(|a| !a.trim().is_empty()).map(|a| parse(a, "").versions).unwrap_or_default();
        let versions: BTreeSet<String> = got.versions.iter().cloned().chain(marks.into_iter().filter(|m| has(NO_VOCALS, m) || want.versions.contains(m))).collect();
        if versions != want.versions { return None }
        let credit = artist_score(&self.artist, &s.artist);
        let length = match (self.secs, secs(s.duration.as_deref())) {
            (Some(a), Some(b)) => match (a - b).abs() {
                0..=3 => 40,
                4..=CLOSE => 15,
                d if credit.is_some() && d <= 90 => 0,
                _ => return None,
            },
            _ => 0,
        };
        let artist = credit.or((!self.is_video && self.within(s, 2)).then_some(-30))?;
        let explicit = match self.explicit { None => 0, Some(e) if e == s.explicit => 20, _ => return None };
        let album = match (album_key(self.album.as_deref()), album_key(s.album.as_deref())) { (Some(a), Some(b)) if a == b => 35, _ => 0 };
        let context = if want.context.is_disjoint(&got.context) { 0 } else { 20 };
        Some(100 + artist + length + album + explicit + context)
    }
    pub fn ranked(&self, all: &[Song]) -> Vec<Song> {
        let mut v: Vec<(&Song, i64)> = all.iter().filter_map(|s| Some((s, self.score(s)?))).collect();
        if v.iter().any(|(s, _)| artist_score(&self.artist, &s.artist).is_some()) { v.retain(|(s, _)| artist_score(&self.artist, &s.artist).is_some()) }
        v.sort_by_key(|x| std::cmp::Reverse(x.1));
        v.into_iter().map(|x| x.0.clone()).collect()
    }
    /// The very same recording from another source, best first. Stricter than `ranked`, since it is heard in place of the song.
    pub fn same_recordings(&self, all: &[Song]) -> Vec<Song> {
        let want = parse(&self.title, &self.artist);
        if want.core.is_empty() { return vec![] }
        let unknown = |a: &str| matches!(a.trim().to_lowercase().as_str(), "" | "unknown" | "unknown artist" | "unknown artist(s)");
        let mut v: Vec<(&Song, i64)> = all.iter().filter_map(|s| {
            let got = parse(&s.title, &s.artist);
            if want.core != got.core || want.versions != got.versions { return None }
            let artist = if unknown(&self.artist) || unknown(&s.artist) { 0 } else { match artist_score(&self.artist, &s.artist)? { 0 => 0, 25 => 30, _ => 20 } };
            let length = match (self.secs, secs(s.duration.as_deref())) { (Some(a), Some(b)) => { let d = (a - b).abs(); if d > CLOSE { return None } (20 - d).max(0) } _ => 0 };
            Some((s, 100 + artist + length))
        }).collect();
        v.sort_by_key(|x| std::cmp::Reverse(x.1));
        v.into_iter().map(|x| x.0.clone()).collect()
    }
    pub fn best(&self, all: &[Song]) -> Option<Song> {
        self.ranked(all).into_iter().next()
    }
    /// The song a video is of when their lengths are too far apart for `best`.
    pub fn best_audio_for_video(&self, all: &[Song]) -> Option<Song> {
        let want = parse(&self.title, &self.artist);
        if want.core.is_empty() { return None }
        let mut best: Option<(&Song, i64)> = None;
        for s in all {
            let got = parse(&s.title, &s.artist);
            if want.core != got.core || want.versions != got.versions { continue }
            let Some(a) = artist_score(&self.artist, &s.artist) else { continue };
            let d = self.secs.map_or(0, |w| secs(s.duration.as_deref()).map_or(-120, |g| -(w - g).abs()));
            let score = a * 1000 + d;
            if best.is_none_or(|b| score > b.1) { best = Some((s, score)) }
        }
        best.map(|b| b.0.clone())
    }
    pub fn albums_conflict(&self, all: &[Song]) -> bool {
        if self.album.as_deref().is_some_and(|a| !a.trim().is_empty()) { return false }
        let close: Vec<&Song> = all.iter().filter(|s| self.secs.is_none() || self.within(s, CLOSE)).collect();
        close.iter().filter_map(|s| album_key(s.album.as_deref())).collect::<HashSet<_>>().len() > 1
    }
    pub fn most_credited(&self, all: &[Song]) -> Option<Song> {
        let close: Vec<(&Song, usize)> = all.iter().filter(|s| self.within(s, CLOSE)).map(|s| (s, names(&s.artist).len())).collect();
        let top = close.iter().map(|c| c.1).max()?;
        let won: Vec<_> = close.iter().filter(|c| c.1 == top).collect();
        (close.len() >= 2 && top >= 2 && won.len() == 1).then(|| won[0].0.clone())
    }
}
pub fn matches(s: &Song, title: &str, artist: &str, secs: Option<i64>) -> bool {
    Target::named(title, artist, secs).score(s).is_some()
}
pub fn lengths_disagree(expected: Option<i64>, actual: Option<i64>) -> bool {
    matches!((expected, actual), (Some(a), Some(b)) if (a - b).abs() > CLOSE)
}

fn kana(c: char) -> Option<&'static str> {
    const ROWS: [(&str, &[&str]); 16] = [
        ("あいうえお", &["a", "i", "u", "e", "o"]), ("かきくけこ", &["ka", "ki", "ku", "ke", "ko"]), ("がぎぐげご", &["ga", "gi", "gu", "ge", "go"]),
        ("さしすせそ", &["sa", "shi", "su", "se", "so"]), ("ざじずぜぞ", &["za", "ji", "zu", "ze", "zo"]), ("たちつてと", &["ta", "chi", "tsu", "te", "to"]),
        ("だぢづでど", &["da", "ji", "zu", "de", "do"]), ("なにぬねの", &["na", "ni", "nu", "ne", "no"]), ("はひふへほ", &["ha", "hi", "fu", "he", "ho"]),
        ("ばびぶべぼ", &["ba", "bi", "bu", "be", "bo"]), ("ぱぴぷぺぽ", &["pa", "pi", "pu", "pe", "po"]), ("まみむめも", &["ma", "mi", "mu", "me", "mo"]),
        ("やゆよわをんゔ", &["ya", "yu", "yo", "wa", "wo", "n", "vu"]), ("らりるれろ", &["ra", "ri", "ru", "re", "ro"]),
        ("ぁぃぅぇぉ", &["a", "i", "u", "e", "o"]), ("ゃゅょゎゕゖ", &["ya", "yu", "yo", "wa", "ka", "ke"]),
    ];
    ROWS.iter().find_map(|(k, r)| k.chars().position(|x| x == c).map(|i| r[i]))
}
fn hira(c: char) -> char {
    if ('ァ'..='ヶ').contains(&c) { char::from_u32(c as u32 - 0x60).unwrap() } else { c }
}
/// Kana written in Latin letters; anything else stays.
pub fn romaji(t: &str) -> String {
    let c: Vec<char> = t.chars().map(hira).collect();
    let (mut out, mut twice, mut vowel) = (String::new(), false, None);
    let emit = |out: &mut String, twice: &mut bool, vowel: &mut Option<char>, r: &str| {
        if std::mem::take(twice) {
            let first = if r.starts_with("ch") { 't' } else { r.chars().next().unwrap() };
            out.push(first);
        }
        out.push_str(r);
        *vowel = r.chars().rev().find(|c| "aeiou".contains(*c));
    };
    let mut i = 0;
    while i < c.len() {
        match c[i] {
            'っ' => twice = true,
            'ー' => out.extend(vowel),
            'ん' => {
                let lip = c.get(i + 1).and_then(|n| kana(*n)).is_some_and(|k| k.starts_with(['b', 'm', 'p']));
                emit(&mut out, &mut twice, &mut vowel, if lip { "m" } else { "n" });
            }
            ch => match kana(ch) {
                None => { out.push(ch); vowel = None; twice = false }
                Some(base) => match c.get(i + 1).filter(|n| "ゃゅょぁぃぅぇぉ".contains(**n)).and_then(|n| kana(*n)) {
                    Some(small) => {
                        let cons = [("shi", "sh"), ("chi", "ch"), ("tsu", "ts"), ("fu", "f"), ("ji", "j"), ("zu", "z")].iter().find(|x| base.starts_with(x.0)).map_or(&base[..base.len() - 1], |x| x.1);
                        let glide = if ["sh", "ch", "j"].contains(&cons) { small.strip_prefix('y').unwrap_or(small) } else { small };
                        emit(&mut out, &mut twice, &mut vowel, &format!("{cons}{glide}"));
                        i += 1;
                    }
                    None => emit(&mut out, &mut twice, &mut vowel, base),
                },
            },
        }
        i += 1;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    fn song(title: &str, artist: &str) -> Song { Song { id: title.into(), title: title.into(), artist: artist.into(), ..Song::default() } }
    fn long(id: &str, title: &str, artist: &str, d: &str) -> Song { Song { id: id.into(), duration: Some(d.into()), ..song(title, artist) } }
    const YT: &str = "Tera Mera Rishta -  New Version (From \"Awarapan 2\")";
    const MANY: &str = "Mithoon, Saaj Bhatt, Sayeed Quadri & Mustafa Zahid";
    #[test]
    fn queries_leave_out_the_packaging() {
        assert_eq!(Target::of(&song(YT, MANY)).queries(), ["tera mera rishta version mithoon", "tera mera rishta version"]);
        assert_eq!(searchable("Mithoon - Tera Mera Rishta (Official Video)", "Mithoon"), "tera mera rishta");
        assert_eq!(searchable("Paniyon Sa Full Song", ""), "paniyon sa");
        assert_eq!(searchable("Song", ""), "song");
        assert_eq!(primary_artist("Mithoon, Saaj Bhatt & Sayeed Quadri"), "mithoon");
        assert_eq!(primary_artist("Arijit Singh feat. Someone"), "arijit singh");
    }
    #[test]
    fn takes_must_agree() {
        let t = Target::of(&song(YT, MANY));
        assert!(t.best(&[long("j", "Tera Mera Rishta - New Version", "Mithoon", "6:05")]).is_some());
        assert!(t.best(&[song("Tera Mera Rishta", "Mithoon")]).is_none());
        let (plain, live) = (song("Song Title", "An Artist"), song("Song Title (Live)", "An Artist"));
        assert!(Target::of(&plain).best(&[live.clone()]).is_none());
        assert!(Target::of(&live).best(&[plain.clone()]).is_none());
        assert!(Target::of(&song("Song Title (Album Version)", "An Artist")).best(&[plain]).is_some());
    }
    #[test]
    fn every_copy_is_ranked() {
        let all = [long("a", "Shayar", "Prabhakar Raj", "4:08"), long("b", "Shayar", "Prabhakar Raj, LarkZ", "4:07"), long("c", "Something Else", "Prabhakar Raj", "4:08")];
        let ids: Vec<String> = Target::of(&long("y", "Shayar", "Prabhakar Raj", "4:08")).ranked(&all).into_iter().map(|s| s.id).collect();
        assert_eq!(ids, ["a", "b"]);
    }
    #[test]
    fn accents_and_scripts() {
        assert!(matches(&song("Simarik", "Tarkan"), "Şımarık", "Tarkan", None));
        assert!(matches(&song("Şımarık", "Tarkan"), "Simarik", "Tarkan", None));
        assert!(matches(&song("Nilüfer", "Muslum Gurses"), "Nilüfer", "Müslüm Gürses", None));
        assert!(!matches(&song("Kuzu Kuzu", "Tarkan"), "Şımarık", "Tarkan", None));
        assert_ne!(fold_latin("दिल"), fold_latin("दल"));
        assert!(translation(&parse("東京 (Tōkyō)", ""), &parse("Tōkyō", "")));
        assert_eq!(romaji("キャット ちゅっと しんぶん ラーメン"), "kyatto chutto shimbun raamen");
        assert_eq!(without_part_credit("a part. b (x) part. ii"), "a   part. ii");
    }
}
