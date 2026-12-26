//! Lyrics in another language, or in Latin letters, line by line.
use crate::Held as _;
use super::{is_section, len16, Line, Word};
use crate::http;
use crate::locale;
use crate::text::re;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::path::Path;
use std::sync::Mutex;

#[derive(Debug)]
pub enum Translated {
    Lines(Vec<Line>),
    /// They are in that language already, or in Latin letters already.
    Already,
    Failed,
}

const URL: &str = "https://translate.googleapis.com/translate_a/single";
const KEYS_URL: &str = "https://inputtools.google.com/request";
const FOLDER: &str = "lyrics_translation_v3";
const VERSION: i32 = 3;
const MOST_BYTES: u64 = 2 * 1024 * 1024;
const MOST_CHARS: usize = 3_500;

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Kept {
    version: i32,
    source_language: String,
    target_language: String,
    texts: Vec<String>,
}
static MEMORY: Mutex<Vec<(String, Kept)>> = Mutex::new(Vec::new());

struct Slot {
    line: usize,
    behind: bool,
    text: String,
    section: bool,
}
struct Answer {
    texts: Vec<String>,
    from: String,
    weight: usize,
}

/// `id` names the song; `cache` is the folder answers are kept in.
pub fn translate(id: &str, lines: &[Line], to: &str, cache: &Path) -> Translated {
    let to = to.trim();
    let slots = flatten(lines);
    if to.is_empty() || slots.is_empty() {
        return Translated::Failed;
    }
    let key = key(id, to, &slots);
    let kept = kept(&key, slots.len(), cache).or_else(|| {
        let batches = batches(&slots);
        let answers = ask(&batches, |b| request(&b.1, to, "auto", false, b.0.len()))?;
        let from = main_language(&answers);
        if from.is_empty() {
            return None;
        }
        let mut texts: Vec<String> = answers.into_iter().flat_map(|a| a.texts).collect();
        let whole: usize = slots.iter().map(|s| len16(&s.text)).sum();
        if !locale_same(&from, to) && mostly_latin(&slots) && unchanged(&slots, &texts) * 3 >= whole {
            // Written in Latin letters although its language isn't: ask again in its own script.
            let again = (from != "en").then(|| {
                ask(&batches, |b| request(&own_script(&b.1, &from)?, to, &from, false, b.0.len()))
            });
            if let Some(Some(again)) = again {
                let again: Vec<String> = again.into_iter().flat_map(|a| a.texts).collect();
                if again.len() == slots.len() && unchanged(&slots, &again) < unchanged(&slots, &texts) {
                    texts = again;
                }
            }
        }
        let new = Kept { version: VERSION, source_language: from, target_language: to.into(), texts };
        keep(&key, &new, cache);
        Some(new)
    });
    match kept {
        None => Translated::Failed,
        Some(k) if locale_same(&k.source_language, to) => Translated::Already,
        Some(k) => Translated::Lines(rebuild(lines, &slots, &k.texts)),
    }
}

pub fn romanize(id: &str, lines: &[Line], to: &str, cache: &Path) -> Translated {
    let slots = flatten(lines);
    if slots.is_empty() {
        return Translated::Failed;
    }
    if !slots.iter().any(|s| re!(r"[\p{L}--\p{Latin}]").is_match(&s.text)) {
        return Translated::Already;
    }
    let to = if to.trim().is_empty() { "en" } else { to.trim() };
    let key = key(id, "romanize", &slots);
    let kept = kept(&key, slots.len(), cache).or_else(|| {
        let answers = ask(&batches(&slots), |b| request(&b.1, to, "auto", true, b.0.len()))?;
        let from = main_language(&answers);
        let texts: Vec<String> = answers.into_iter().flat_map(|a| a.texts).collect();
        if from.is_empty() || unchanged(&slots, &texts) == slots.iter().map(|s| len16(&s.text)).sum::<usize>() {
            return None;
        }
        let new = Kept { version: VERSION, source_language: from, target_language: "Latn".into(), texts };
        keep(&key, &new, cache);
        Some(new)
    });
    match kept {
        None => Translated::Failed,
        Some(k) => Translated::Lines(rebuild(lines, &slots, &k.texts)),
    }
}

fn flatten(lines: &[Line]) -> Vec<Slot> {
    let mut out = Vec::new();
    for (i, l) in lines.iter().enumerate() {
        if !l.text.trim().is_empty() {
            let section = is_section(&l.text);
            let text = match section {
                true => l.text.trim_start_matches('[').trim_end_matches(']').trim().into(),
                false => l.text.clone(),
            };
            out.push(Slot { line: i, behind: false, text, section });
        }
        if let Some(b) = l.behind.as_ref().filter(|b| !b.text.trim().is_empty()) {
            out.push(Slot { line: i, behind: true, text: b.text.clone(), section: false });
        }
    }
    out
}

type Batch<'a> = (&'a [Slot], String);
/// Lines sent together, with marks between them that come back untouched.
fn batches(slots: &[Slot]) -> Vec<Batch<'_>> {
    let mut out = Vec::new();
    let (mut from, mut length) = (0, 0);
    let batch = |s: &[Slot]| {
        let mut p = String::new();
        for (i, slot) in s.iter().enumerate() {
            if i > 0 {
                p.push_str(&format!("\n\u{E000}{i:04}\u{E001}\n"));
            }
            p.push_str(&slot.text);
        }
        p
    };
    for (i, s) in slots.iter().enumerate() {
        let added = len16(&s.text) + if i == from { 0 } else { 8 };
        if i > from && length + added > MOST_CHARS {
            out.push((&slots[from..i], batch(&slots[from..i])));
            (from, length) = (i, 0);
        }
        length += added;
    }
    out.push((&slots[from..], batch(&slots[from..])));
    out
}
fn split(body: &str) -> Vec<String> {
    re!("\u{E000}[^\u{E000}\u{E001}]*[\u{E000}\u{E001}]").split(body).map(|s| s.trim().to_string()).collect()
}

/// Two batches at a time; none when any of them fails.
fn ask(all: &[Batch], f: impl Fn(&Batch) -> Option<Answer> + Sync) -> Option<Vec<Answer>> {
    let mut out = Vec::new();
    for two in all.chunks(2) {
        let got: Vec<Option<Answer>> = std::thread::scope(|s| {
            let runs: Vec<_> = two.iter().map(|b| s.spawn(|| f(b))).collect();
            runs.into_iter().map(|r| r.join().ok().flatten()).collect()
        });
        for g in got {
            out.push(g?);
        }
    }
    Some(out)
}

fn request(text: &str, to: &str, from: &str, roman: bool, count: usize) -> Option<Answer> {
    let root = http::post(URL)
        .agent("BitChord/1.7.1")
        .header("Accept", "application/json")
        .form(&[("client", "dict-chrome-ex"), ("sl", from), ("tl", to), ("dt", if roman { "rm" } else { "t" }), ("q", text)])
        .timeout(12)
        .read_json()
        .ok()?;
    answer(&root, roman, count, len16(text))
}
fn answer(root: &Value, roman: bool, count: usize, weight: usize) -> Option<Answer> {
    let body: String = root.get(0)?.as_array()?.iter().filter_map(|s| s.get(if roman { 3 } else { 0 })?.as_str()).collect();
    let from = root.get(2).and_then(Value::as_str).unwrap_or("").to_string();
    let texts = split(&body);
    if texts.len() != count || texts.iter().any(|t| t.is_empty()) || roman && from.trim().is_empty() {
        return None;
    }
    Some(Answer { texts, from, weight })
}
/// The words in the script their language is written in.
fn own_script(text: &str, language: &str) -> Option<String> {
    let kind = format!("{language}-t-i0-und");
    let root = http::post(KEYS_URL)
        .agent("BitChord/1.7.1")
        .header("Accept", "application/json")
        .form(&[("text", text), ("itc", &kind), ("num", "1"), ("cp", "0"), ("cs", "1"), ("ie", "utf-8"), ("oe", "utf-8")])
        .timeout(12)
        .read_json()
        .ok()?;
    if root.get(0)?.as_str()? != "SUCCESS" {
        return None;
    }
    root.get(1)?.get(0)?.get(1)?.get(0)?.as_str().filter(|s| !s.trim().is_empty()).map(Into::into)
}

/// The language most of the text is in.
fn main_language(all: &[Answer]) -> String {
    let mut sums: Vec<(String, usize)> = Vec::new();
    for a in all {
        let l = canonical(&a.from);
        match sums.iter_mut().find(|s| s.0 == l) {
            Some(s) => s.1 += a.weight,
            None => sums.push((l, a.weight)),
        }
    }
    sums.into_iter().rev().max_by_key(|s| s.1).map(|s| s.0).unwrap_or_default()
}
fn canonical(tag: &str) -> String {
    if tag.trim().is_empty() {
        return String::new();
    }
    locale::normal(tag).split('-').next().unwrap_or("").to_string()
}
fn locale_same(a: &str, b: &str) -> bool { canonical(a) == canonical(b) }

fn mostly_latin(slots: &[Slot]) -> bool {
    let count = |r: &regex::Regex| slots.iter().map(|s| r.find_iter(&s.text).count()).sum::<usize>();
    let latin = count(re!(r"[\p{L}&&\p{Latin}]"));
    let other = count(re!(r"[\p{L}--\p{Latin}]"));
    latin > 0 && latin >= other * 4
}
fn unchanged(slots: &[Slot], now: &[String]) -> usize {
    let plain = |s: &str| s.to_lowercase().split_whitespace().collect::<Vec<_>>().join(" ");
    slots.iter().zip(now).filter(|(s, t)| plain(&s.text) == plain(t)).map(|(s, _)| len16(&s.text)).sum()
}

fn rebuild(lines: &[Line], slots: &[Slot], texts: &[String]) -> Vec<Line> {
    let find = |line: usize, behind: bool| slots.iter().zip(texts).find(|(s, _)| s.line == line && s.behind == behind);
    let timed = |from: &Line, text: String| {
        let words = match (from.words.first(), from.words.last()) {
            (Some(a), Some(b)) if !text.is_empty() => vec![Word { start: a.start, end: b.end, text: text.clone(), parts: vec![] }],
            _ => vec![],
        };
        Line { text, words, follows: from.by_word().then(|| Box::new(from.clone())), ..from.clone() }
    };
    lines
        .iter()
        .enumerate()
        .map(|(i, l)| {
            let lead = find(i, false).map_or_else(|| l.text.clone(), |(s, t)| if s.section { format!("[{t}]") } else { t.clone() });
            let behind = l.behind.as_ref().map(|b| Box::new(timed(b, find(i, true).map_or_else(|| b.text.clone(), |(_, t)| t.clone()))));
            Line { behind, ..timed(l, lead) }
        })
        .collect()
}

// ---- What is kept ----

fn key(id: &str, to: &str, slots: &[Slot]) -> String {
    let mut h = Sha256::new();
    h.update(id);
    h.update([0]);
    h.update(to);
    for s in slots {
        h.update([0]);
        h.update(&s.text);
    }
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}
fn kept(key: &str, count: usize, cache: &Path) -> Option<Kept> {
    let fits = |k: &Kept| k.version == VERSION && k.texts.len() == count;
    if let Some(k) = MEMORY.held().iter().find(|m| m.0 == key).map(|m| m.1.clone()) {
        return Some(k).filter(fits);
    }
    let file = cache.join(FOLDER).join(format!("{key}.json"));
    let k: Kept = serde_json::from_slice(&std::fs::read(&file).ok()?).ok()?;
    if !fits(&k) {
        return None;
    }
    if let Ok(f) = std::fs::File::options().write(true).open(&file) {
        let _ = f.set_modified(std::time::SystemTime::now());
    }
    remember(key, &k);
    Some(k)
}
fn remember(key: &str, k: &Kept) {
    let mut m = MEMORY.held();
    m.retain(|e| e.0 != key);
    m.push((key.into(), k.clone()));
    if m.len() > 12 {
        m.remove(0);
    }
}
fn keep(key: &str, k: &Kept, cache: &Path) {
    remember(key, k);
    let folder = cache.join(FOLDER);
    let (Ok(()), Ok(bytes)) = (std::fs::create_dir_all(&folder), serde_json::to_vec(k)) else { return };
    let part = folder.join(format!("{key}.part"));
    if std::fs::write(&part, bytes).is_err() || std::fs::rename(&part, folder.join(format!("{key}.json"))).is_err() {
        let _ = std::fs::remove_file(&part);
        return;
    }
    let mut files: Vec<_> = std::fs::read_dir(&folder)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|f| f.path().extension().is_some_and(|e| e == "json"))
        .filter_map(|f| { let m = f.metadata().ok()?; Some((m.modified().ok()?, m.len(), f.path())) })
        .collect();
    files.sort_by_key(|f| std::cmp::Reverse(f.0));
    let mut total = 0;
    for (_, size, path) in files {
        total += size;
        if total > MOST_BYTES {
            let _ = std::fs::remove_file(path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn song() -> Vec<Line> {
        let word = |a, b, t: &str| Word { start: a, end: b, text: t.into(), parts: vec![] };
        let mut one = Line::worded(1000, "hola mundo", vec![word(1000, 1500, "hola"), word(1500, 2000, "mundo")]);
        one.behind = Some(Box::new(Line::new(1800, "(oye)")));
        vec![Line::new(0, ""), one, Line::new(0, "[Coro]")]
    }

    #[test]
    fn takes_an_answer_apart() {
        let lines = song();
        let slots = flatten(&lines);
        assert_eq!(slots.len(), 3);
        let b = batches(&slots);
        assert_eq!(b.len(), 1);
        assert_eq!(b[0].1, "hola mundo\n\u{E000}0001\u{E001}\n(oye)\n\u{E000}0002\u{E001}\nCoro");
        let reply = serde_json::json!([[["hello world\n\u{E000}0001\u{E001}\n(hey)\n"], ["\u{E000}0002\u{E001}\nChorus"]], null, "es"]);
        let a = answer(&reply, false, 3, 10).unwrap();
        assert_eq!(a.from, "es");
        let new = rebuild(&lines, &slots, &a.texts);
        assert_eq!(new[1].text, "hello world");
        assert_eq!(new[1].behind.as_ref().unwrap().text, "(hey)");
        assert_eq!(new[2].text, "[Chorus]");
        assert_eq!(new[1].words.len(), 1);
        // It lights up with the line it stands for.
        assert_eq!(new[1].sung(1500), lines[1].sung(1500) / 10.0 * 11.0);
        assert!(new[2].follows.is_none());
    }

    #[test]
    fn long_songs_go_in_parts() {
        let lines: Vec<Line> = (0..200).map(|i| Line::new(i, "a line that is forty characters long yes")).collect();
        let slots = flatten(&lines);
        let b = batches(&slots);
        assert_eq!(b.iter().map(|b| b.0.len()).sum::<usize>(), 200);
        assert!(b.len() == 3 && b.iter().all(|b| len16(&b.1) <= MOST_CHARS + 90 * 2));
    }

    #[test]
    fn knows_scripts() {
        let s = |t: &str| flatten(&[Line::new(0, t)]);
        assert!(mostly_latin(&s("tum hi ho")) && !mostly_latin(&s("तुम ही हो")));
        let dir = std::env::temp_dir();
        assert!(matches!(romanize("x", &[Line::new(0, "plain words")], "en", &dir), Translated::Already));
    }
}
