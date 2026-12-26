//! Who is credited, and telling one artist's name from the words between names.
use crate::Held as _;
use crate::model::ArtistRef;
use crate::text::re;
use regex::Regex;
use std::collections::{HashMap, HashSet};
use std::sync::Mutex;
use unicode_normalization::{char::is_combining_mark, UnicodeNormalization};

pub fn normal_name(raw: &str) -> String {
    let plain: String = raw.nfd().filter(|c| !is_combining_mark(*c)).collect::<String>().to_lowercase();
    plain.split_whitespace().collect::<Vec<_>>().join(" ")
}
pub fn exact_artist(answer: &str, wanted: &str) -> bool {
    let n = normal_name(wanted);
    !n.is_empty() && normal_name(answer) == n
}
#[derive(Clone, PartialEq, Debug)]
pub struct Segment {
    pub text: String,
    pub credit: Option<ArtistRef>,
}
/// Cuts a line of credits into the names in it and what stands between them.
pub fn segments(text: &str, credits: &[ArtistRef]) -> Vec<Segment> {
    let mut names: Vec<&ArtistRef> = vec![];
    let mut seen = HashSet::new();
    for c in credits { if !c.name.trim().is_empty() && seen.insert(normal_name(&c.name)) { names.push(c) } }
    names.sort_by_key(|c| std::cmp::Reverse(c.name.chars().count()));
    let mut out = vec![];
    let mut plain = String::new();
    let mut rest = text;
    while let Some(ch) = rest.chars().next() {
        let hit = names.iter().find_map(|n| starts_with(rest, &n.name).map(|len| (n, len)));
        match hit {
            Some((n, len)) => {
                if !plain.is_empty() { out.push(Segment { text: std::mem::take(&mut plain), credit: None }) }
                out.push(Segment { text: rest[..len].into(), credit: Some((*n).clone()) });
                rest = &rest[len..];
            }
            None => { plain.push(ch); rest = &rest[ch.len_utf8()..] }
        }
    }
    if !plain.is_empty() { out.push(Segment { text: plain, credit: None }) }
    out
}
/// The length in bytes of `prefix` at the start of `s`, whatever its case.
fn starts_with(s: &str, prefix: &str) -> Option<usize> {
    let mut a = s.char_indices();
    for p in prefix.chars() {
        let (_, c) = a.next()?;
        if c != p && !c.to_lowercase().eq(p.to_lowercase()) { return None }
    }
    Some(a.next().map_or(s.len(), |x| x.0))
}

#[derive(Default)]
struct Index {
    channels: HashMap<String, HashSet<String>>,
    joiners: HashSet<String>,
    texts: HashSet<String>,
    sightings: HashMap<String, u32>,
    cutter: Option<Regex>,
}
static INDEX: Mutex<Option<Index>> = Mutex::new(None);
fn index<R>(f: impl FnOnce(&mut Index) -> R) -> R {
    f(INDEX.held().get_or_insert_with(Index::default))
}
const JOINER: &str = r"\s*,\s*|\s*，\s*|\s+&\s+|\s+＆\s+|\s*•\s*|\s*·\s*|\s*・\s*|\s*、\s*";

pub fn record(refs: &[ArtistRef]) {
    index(|x| for r in refs {
        let name = normal_name(&r.name);
        if let (false, Some(id)) = (name.is_empty(), r.id.as_ref().filter(|i| !i.trim().is_empty())) {
            x.channels.entry(name).or_default().insert(id.clone());
        }
    });
}
pub fn forget() {
    index(|x| *x = Index::default());
}
fn record_joiners(x: &mut Index, segs: &[Segment]) {
    let at: Vec<usize> = segs.iter().enumerate().filter(|s| s.1.credit.is_some()).map(|s| s.0).collect();
    if at.len() < 2 { return }
    for s in &segs[at[0] + 1..at[at.len() - 1]] {
        if s.credit.is_some() { continue }
        let key = normal_name(&s.text);
        if key.is_empty() { continue }
        if s.text.chars().any(char::is_alphanumeric) {
            if key.contains(char::is_whitespace) || key.contains(char::is_numeric) { continue }
            let n = x.sightings.entry(key.clone()).or_insert(0);
            *n += 1;
            if *n < 2 { continue }
        }
        x.joiners.insert(key);
        if x.texts.insert(s.text.trim().to_string()) { x.cutter = None }
    }
}
/// Adds pages for names in the line that YouTube left unlinked there but has linked elsewhere.
pub fn complete(line: &str, stated: &[ArtistRef]) -> Vec<ArtistRef> {
    if line.trim().is_empty() || stated.is_empty() { return stated.to_vec() }
    let named: Vec<ArtistRef> = stated.iter().filter(|r| !r.name.trim().is_empty()).cloned().collect();
    let segs = segments(line, &named);
    index(|x| {
        record_joiners(x, &segs);
        if x.cutter.is_none() {
            // Words between names are bounded by spaces or the ends; the match takes the spaces with it.
            let mut parts: Vec<String> = x.texts.iter().filter(|w| !w.trim().is_empty()).map(|w| format!(r"(?:^|\s)\s*{}\s*(?:\s|$)", regex::escape(w))).collect();
            parts.push(JOINER.into());
            x.cutter = Regex::new(&format!("(?i){}", parts.join("|"))).ok();
        }
        let cutter = x.cutter.clone().unwrap_or_else(|| re!(r",").clone());
        let mut used: HashSet<String> = named.iter().filter_map(|r| r.id.clone()).collect();
        let mut placed = HashSet::new();
        let mut out = vec![];
        for s in &segs {
            if let Some(c) = &s.credit {
                if placed.insert(normal_name(&c.name)) { out.push(c.clone()) }
                continue;
            }
            for t in cutter.split(&s.text).map(str::trim).filter(|t| !t.is_empty()) {
                let key = normal_name(t);
                if x.joiners.contains(&key) { continue }
                let Some(ids) = x.channels.get(&key).filter(|i| i.len() == 1) else { continue };
                let id = ids.iter().next().unwrap().clone();
                if used.insert(id.clone()) && placed.insert(key) { out.push(ArtistRef { name: t.into(), id: Some(id) }) }
            }
        }
        for r in &named { if placed.insert(normal_name(&r.name)) { out.push(r.clone()) } }
        out
    })
}
