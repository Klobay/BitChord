//! Reading lyric files: plain and enhanced LRC, karaoke formats, TTML, and whatever wraps them.
use super::*;
use crate::markup::{self, Node, Tag};
use crate::text::re;
use regex::Captures;
use serde_json::Value;

pub use crate::markup::decode_entities;

fn millis(c: &Captures, first: usize) -> i64 {
    let n = |i: usize| c[first + i].parse::<i64>().unwrap_or(0);
    let fraction = if c[first + 2].len() == 3 { n(2) } else { n(2) * 10 };
    n(0) * 60_000 + n(1) * 1_000 + fraction
}

/// An LRC row with the `[bg:…]` rows that belong under it.
struct Row<'a> {
    line: &'a str,
    behind: Vec<&'a str>,
}
fn rows<'a>(lrc: &'a str, leads: impl Fn(&str) -> bool) -> Vec<Row<'a>> {
    let mut out: Vec<Row> = Vec::new();
    let mut lead = None;
    for line in lrc.lines() {
        if let Some(c) = re!(r"(?i)^\s*\[bg:(.*)\]\s*$").captures(line) {
            if let Some(i) = lead {
                let row: &mut Row = &mut out[i];
                row.behind.push(c.get(1).unwrap().as_str());
            }
            continue;
        }
        if leads(line) {
            lead = Some(out.len());
        }
        out.push(Row { line, behind: vec![] });
    }
    out
}

fn with_behind(line: Line, bodies: &[&str]) -> Line {
    bodies.iter().fold(line, |line, body| {
        let Some(new) = behind_line(body, line.at) else { return line };
        let merged = match line.behind.as_deref() {
            Some(old) => Line::worded(
                old.at.min(new.at),
                format!("{} {}", old.text, new.text),
                match old.by_word() && new.by_word() {
                    true => old.words.iter().chain(&new.words).cloned().collect(),
                    false => vec![],
                },
            ),
            None => new,
        };
        Line { behind: Some(merged.into()), ..line }
    })
}
fn behind_line(body: &str, lead: i64) -> Option<Line> {
    let text = decode_entities(&WORD().replace_all(body, "")).trim().to_string();
    if text.is_empty() {
        return None;
    }
    let words = stamped_words(body);
    Some(Line::worded(words.first().map_or(lead, |w| w.start), text, words))
}

#[allow(non_snake_case)]
fn WORD() -> &'static regex::Regex { re!(r"<(\d{1,3}):(\d{2})[.:](\d{2,3})>") }

/// Empty pieces only matter as the closing stamp of a line.
fn closing(runs: Vec<Run>) -> Vec<Run> {
    let last = runs.len().saturating_sub(1);
    runs.into_iter().enumerate().filter(|(i, r)| !r.raw.is_empty() || *i == last).map(|(_, r)| r).collect()
}

fn stamped_words(body: &str) -> Vec<Word> {
    let marks: Vec<(i64, usize, usize)> = WORD()
        .captures_iter(body)
        .map(|c| (millis(&c, 1), c.get(0).unwrap().start(), c.get(0).unwrap().end()))
        .collect();
    let runs = marks
        .iter()
        .enumerate()
        .map(|(i, m)| {
            let next = marks.get(i + 1);
            Run {
                start: m.0,
                end: next.map_or(m.0, |n| n.0),
                raw: decode_entities(&body[m.2..next.map_or(body.len(), |n| n.1)]),
            }
        })
        .collect();
    words_of(&closing(runs), false)
}

pub fn lrc(text: &str) -> Vec<Line> {
    let stamp = re!(r"\[(\d{1,2}):(\d{2})[.:](\d{2,3})\]");
    let mut sung: Vec<(Option<String>, Line)> = Vec::new();
    for row in rows(text, |l| stamp.is_match(l)) {
        let mut stamps = Vec::new();
        let mut end = None;
        for c in stamp.captures_iter(row.line) {
            let m = c.get(0).unwrap();
            if end.is_some_and(|e: usize| !row.line[e..m.start()].trim().is_empty()) {
                break;
            }
            end = Some(m.end());
            stamps.push(millis(&c, 1));
        }
        let Some(end) = end else { continue };
        let body = &row.line[end..];
        let (body, side) = match body.strip_prefix("<R>") {
            Some(b) => (b, Side::End),
            None => (body, Side::Start),
        };
        let voice = re!(r"(?i)^\s*(v\d+):\s*").captures(body);
        let words = voice.as_ref().map_or(body, |v| &body[v.get(0).unwrap().end()..]);
        let singer = voice.as_ref().map(|v| v[1].to_lowercase());
        let base = Line {
            side,
            ..Line::worded(0, decode_entities(&WORD().replace_all(words, "")).trim(), stamped_words(words))
        };
        let each: Vec<Line> = stamps.iter().map(|&at| Line { at, ..base.clone() }).collect();
        let backed: Vec<Line> = each.iter().map(|l| with_behind(l.clone(), &row.behind)).collect();
        // A timed echo belongs to the one singing it follows, an untimed one to all of them.
        let owner = backed[0].behind.as_ref().filter(|b| b.by_word()).map(|b| {
            backed.iter().rposition(|l| l.at <= b.at).unwrap_or(0)
        });
        for (i, (plain, backed)) in each.into_iter().zip(backed).enumerate() {
            sung.push((singer.clone(), if owner.is_none_or(|o| o == i) { backed } else { plain }));
        }
    }
    sung.sort_by_key(|(_, l)| l.at);
    if sung.iter().any(|(v, _)| v.is_some()) {
        let voices: Vec<Option<String>> = sung.iter().map(|(v, _)| v.clone()).collect();
        for ((voice, line), side) in sung.iter_mut().zip(sides(&voices, &|_| None)) {
            if voice.is_some() {
                line.side = side;
            }
        }
    }
    let starts: Vec<i64> = sung.iter().map(|(_, l)| l.at).collect();
    let mut kept: Vec<Line> = sung
        .into_iter()
        .enumerate()
        .filter(|(i, (_, l))| !l.is_gap() || starts.get(i + 1).is_none_or(|n| n - l.at >= MIN_GAP))
        .map(|(_, (_, l))| l)
        .collect();
    if kept.first().is_some_and(|l| !l.is_gap() && l.at >= MIN_GAP) {
        kept.insert(0, Line::new(0, ""));
    }
    kept
}

/// LRC with a stamp on every word. Empty when no word carries one.
pub fn enhanced(text: &str) -> Vec<Line> {
    struct Read<'a> {
        at: i64,
        words: Vec<(i64, &'a str)>,
        plain: &'a str,
        behind: Vec<&'a str>,
    }
    let shape = re!(r"^\[(\d{1,3}):(\d{2})[.:](\d{2,3})\](.*)$");
    let mut read: Vec<Read> = rows(text, |l| shape.is_match(l.trim()))
        .into_iter()
        .filter_map(|row| {
            let c = shape.captures(row.line.trim())?;
            let body = c.get(4).unwrap().as_str();
            let words = re!(r"<(\d{1,3}):(\d{2})[.:](\d{2,3})>([^<]*)")
                .captures_iter(body)
                .map(|w| (millis(&w, 1), w.get(4).unwrap().as_str()))
                .collect();
            Some(Read { at: millis(&c, 1), words, plain: body.trim(), behind: row.behind })
        })
        .collect();
    read.sort_by_key(|r| r.at);
    if read.iter().all(|r| r.words.is_empty()) {
        return vec![];
    }
    let starts: Vec<i64> = read.iter().map(|r| r.at).collect();
    let lines = read
        .iter()
        .enumerate()
        .filter_map(|(i, row)| {
            if row.words.is_empty() {
                let text = decode_entities(row.plain);
                return (!text.is_empty()).then(|| with_behind(Line::new(row.at, text), &row.behind));
            }
            let end = starts.get(i + 1).copied().unwrap_or(row.words.last().unwrap().0 + 800);
            let runs = row
                .words
                .iter()
                .enumerate()
                .map(|(i, w)| Run {
                    start: w.0,
                    end: row.words.get(i + 1).map_or(end, |n| n.0),
                    raw: decode_entities(w.1),
                })
                .collect();
            let words = words_of(&closing(runs), false);
            let first = words.first()?.start;
            Some(with_behind(Line::worded(row.at.min(first), joined(&words), words), &row.behind))
        })
        .collect();
    with_gaps(lines)
}

fn joined(words: &[Word]) -> String { words.iter().map(|w| w.text.as_str()).collect::<Vec<_>>().join(" ") }

fn karaoke_body(raw: &str) -> std::borrow::Cow<'_, str> {
    match re!(r#"(?i)LyricContent\s*=\s*"([^"]*)""#).captures(raw) {
        Some(c) => decode_entities(c.get(1).unwrap().as_str()).into(),
        None => raw.into(),
    }
}
macro_rules! karaoke_line { () => { re!(r"^\[(\d{1,8}),(\d{1,8})\](.*)$") } }
macro_rules! before { () => { re!(r"\((\d{1,8}),(\d{1,8})(?:,\d{1,8})?\)([^()]*)") } }
macro_rules! after { () => { re!(r"([^()]*)\((\d{1,8}),(\d{1,8})(?:,\d{1,8})?\)") } }

fn is_karaoke(raw: &str) -> bool {
    karaoke_body(raw).lines().any(|l| {
        karaoke_line!().captures(l.trim()).is_some_and(|c| before!().is_match(&c[3]) || after!().is_match(&c[3]))
    })
}
/// The formats of NetEase and QQ Music, with word times in round brackets.
pub fn karaoke(raw: &str) -> Vec<Line> {
    let run = |c: &Captures, start: usize, text: usize| {
        let at = c[start].parse().unwrap_or(0);
        Run { start: at, end: at + c[start + 1].parse::<i64>().unwrap_or(0), raw: decode_entities(&c[text]) }
    };
    let mut lines: Vec<Line> = karaoke_body(raw)
        .lines()
        .filter_map(|source| {
            let c = karaoke_line!().captures(source.trim())?;
            let (start, length): (i64, i64) = (c[1].parse().ok()?, c[2].parse().ok()?);
            let body = &c[3];
            let first = words_of(&before!().captures_iter(body).map(|w| run(&w, 1, 3)).collect::<Vec<_>>(), false);
            let second = words_of(&after!().captures_iter(body).map(|w| run(&w, 2, 1)).collect::<Vec<_>>(), false);
            let size = |w: &[Word]| w.iter().map(Word::len).sum::<usize>();
            let words = if size(&first) >= size(&second) { first } else { second };
            let text = re!(r"\(\d{1,8},\d{1,8}(?:,\d{1,8})?\)").replace_all(body, "");
            Some(Line {
                sung_until: Some(start + length).filter(|_| length > 0),
                ..Line::worded(start.min(words.first()?.start), decode_entities(&text).trim(), words)
            })
        })
        .filter(|l| !l.text.is_empty())
        .collect();
    lines.sort_by_key(|l| l.at);
    with_gaps(lines)
}

/// Apple's timed text.
pub fn ttml(source: &str) -> Vec<Line> {
    let doc = markup::read(source, false);
    let mut sung: Vec<(Line, Option<String>)> = doc
        .find(&|t| t.name == "p")
        .into_iter()
        .filter_map(|p| Some((paragraph(p)?, Some(p.qualified("ttm:agent").to_string()).filter(|a| !a.is_empty()))))
        .collect();
    sung.sort_by_key(|(l, _)| l.at);
    let mut agents = doc.find(&|t| t.name == "ttm:agent");
    if agents.is_empty() {
        agents = doc.find(&|t| t.name == "agent");
    }
    let kind = |id: &str| {
        agents
            .iter()
            .rev()
            .find(|a| a.qualified("xml:id") == id && !a.attr("type").is_empty())
            .map(|a| a.attr("type").to_string())
    };
    let voices: Vec<Option<String>> = sung.iter().map(|(_, a)| a.clone()).collect();
    let at = sides(&voices, &kind);
    with_gaps(sung.into_iter().zip(at).map(|((l, _), side)| Line { side, ..l }).collect())
}

enum Piece {
    Text(String),
    Timed(String, i64, i64),
}

fn paragraph(p: &Tag) -> Option<Line> {
    let (mut lead, mut backing) = (vec![], vec![]);
    collect(p, &mut lead, None, &mut backing);
    let words = merge(&lead);
    let begin = clock(p.attr("begin"));
    if words.is_empty() {
        let text = p.text().trim().to_string();
        let begin = begin?;
        if text.is_empty() {
            return None;
        }
        return Some(Line { sung_until: clock(p.attr("end")).filter(|&e| e > begin), ..Line::new(begin, text) });
    }
    let behind = merge(&backing);
    let first = words[0].start;
    Some(Line {
        behind: (!behind.is_empty()).then(|| Line::worded(behind[0].start, joined(&behind), behind).into()),
        ..Line::worded(begin.unwrap_or(first).min(first), joined(&words), words)
    })
}

/// `into_backing` is set inside a backing voice, where everything timed goes to `backing`.
fn collect(tag: &Tag, lead: &mut Vec<Piece>, into_backing: Option<()>, backing: &mut Vec<Piece>) {
    for kid in &tag.kids {
        match kid {
            Node::Text(t) if t.is_empty() => {}
            Node::Text(t) => if into_backing.is_some() { &mut *backing } else { &mut *lead }.push(Piece::Text(t.clone())),
            Node::Tag(t) => {
                let role = t.qualified("ttm:role");
                if matches!(role, "x-translation" | "x-roman") {
                    continue;
                }
                let into = into_backing.or((role == "x-bg").then_some(()));
                match (clock(t.attr("begin")), clock(t.attr("end"))) {
                    (Some(b), Some(e)) if t.find(&|k| !k.attr("begin").is_empty()).is_empty() => {
                        if into.is_some() { &mut *backing } else { &mut *lead }.push(Piece::Timed(t.text(), b, e))
                    }
                    _ => collect(t, lead, into, backing),
                }
            }
        }
    }
}

fn merge(pieces: &[Piece]) -> Vec<Word> {
    let mut words = Vec::new();
    let mut now = Word::default();
    let mut timed = false;
    fn flush(now: &mut Word, timed: &mut bool, words: &mut Vec<Word>) {
        let w = std::mem::take(now);
        let text = w.text.trim().to_string();
        if !text.is_empty() && *timed {
            let parts = Syllable::tidy(&w.parts, len16(&text));
            words.push(Word { text, parts, ..w });
        }
        *timed = false;
    }
    for piece in pieces {
        match piece {
            Piece::Text(t) if t.trim().is_empty() => flush(&mut now, &mut timed, &mut words),
            Piece::Text(t) if timed => now.text.push_str(t),
            Piece::Text(_) => {}
            Piece::Timed(t, start, end) => {
                if t.trim().is_empty() {
                    continue;
                }
                if t.starts_with(char::is_whitespace) {
                    flush(&mut now, &mut timed, &mut words);
                }
                if now.text.is_empty() {
                    now.start = *start;
                }
                let from = now.len();
                now.text.push_str(t.trim());
                now.parts.push(Syllable { start: *start, end: *end, from, to: now.len() });
                now.end = *end;
                timed = true;
                if t.ends_with(char::is_whitespace) {
                    flush(&mut now, &mut timed, &mut words);
                }
            }
        }
    }
    flush(&mut now, &mut timed, &mut words);
    words
}

fn clock(value: &str) -> Option<i64> {
    let raw = value.trim();
    if raw.is_empty() {
        return None;
    }
    if let Some(ms) = raw.strip_suffix("ms") {
        return ms.parse::<f64>().ok().map(|v| v as i64);
    }
    let parts: Vec<&str> = raw.strip_suffix('s').unwrap_or(raw).split(':').collect();
    if parts.len() > 3 {
        return None;
    }
    let seconds = parts.iter().try_fold(0.0, |t, p| p.parse::<f64>().ok().map(|v| t * 60.0 + v))?;
    Some((seconds * 1000.0) as i64)
}

/// Whatever a provider answered, in any wrapping, as lines.
pub fn provided(raw: &str) -> Option<Vec<Line>> {
    let mut content = unwrap(raw)?;
    if content.to_ascii_lowercase().contains("&lt;tt") {
        content = decode_entities(&content);
    }
    let first = |options: [&dyn Fn() -> Vec<Line>; 3]| options.iter().map(|f| f()).find(|l| !l.is_empty()).unwrap_or_default();
    let lines = if re!(r"(?i)<tt(?:\s|>)|http://www\.w3\.org/ns/ttml").is_match(&content) {
        ttml(&content)
    } else if is_karaoke(&content) {
        karaoke(&content)
    } else if content.trim_start().starts_with('<') {
        vec![]
    } else {
        first([&|| enhanced(&content), &|| lrc(&content), &|| unformatted(&content)])
    };
    lines.iter().any(|l| !l.text.trim().is_empty()).then_some(lines)
}

/// Lines without any times.
pub(crate) fn plain(text: &str) -> Vec<Line> {
    text.lines().map(str::trim).filter(|l| !l.is_empty()).map(|l| Line::new(0, l)).collect()
}
fn unformatted(content: &str) -> Vec<Line> {
    if re!(r"(?i)\b(?:lyrics? (?:not found|unavailable)|error)\b").is_match(content) {
        return vec![];
    }
    let mut lines = plain(content);
    lines.retain(|l| !re!(r"^\[[A-Za-z]+:.*\]$").is_match(&l.text));
    lines
}

fn unwrap(raw: &str) -> Option<String> {
    let mut value = raw.replace('\u{FEFF}', "").trim().to_string();
    if value.starts_with("```") {
        let mut lines: Vec<&str> = value.lines().skip(1).collect();
        if lines.last().is_some_and(|l| l.trim() == "```") {
            lines.pop();
        }
        value = lines.join("\n").trim().to_string();
    }
    if value.is_empty() {
        return None;
    }
    match serde_json::from_str::<Value>(&value) {
        Ok(json) => extract(&json).map(|s| s.trim().to_string()).filter(|s| !s.is_empty()),
        Err(_) => Some(value),
    }
}
fn extract(v: &Value) -> Option<String> {
    match v {
        Value::String(s) => {
            let text = s.trim();
            match serde_json::from_str::<Value>(text) {
                Ok(inner @ (Value::Object(_) | Value::Array(_))) => extract(&inner),
                _ => Some(text.into()),
            }
        }
        Value::Array(a) => {
            Some(a.iter().filter_map(extract).collect::<Vec<_>>().join("\n")).filter(|s| !s.trim().is_empty())
        }
        Value::Object(o) => {
            let says = |k: &str, what: bool| o.get(k).is_some_and(|v| *v == Value::Bool(what) || v.as_str() == Some(if what { "true" } else { "false" }));
            let failed = o.get("error").is_some_and(|e| !matches!(e, Value::Null | Value::Bool(false)) && e.as_str() != Some(""));
            if says("isError", true) || says("ok", false) || failed {
                return None;
            }
            [
                "ttml", "ttmlContent", "lyrics", "lrc", "content", "text", "plainLyrics", "syncedLyrics", "line",
                "lines", "lyric", "data", "result", "response",
            ]
            .iter()
            .find_map(|k| o.get(*k).and_then(extract))
            .or_else(|| o.get("metadata").filter(|m| m.is_object()).and_then(extract))
            .or_else(|| o.get("words").and_then(extract))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sung(lines: Vec<Line>) -> Vec<Line> { lines.into_iter().filter(|l| !l.is_gap()).collect() }
    fn texts(lines: &[Line]) -> Vec<&str> { lines.iter().map(|l| l.text.as_str()).collect() }

    const PRAISE: &str = "[00:17.50]<00:17.50><00:17.50>Praise <00:18.10><00:18.10>the <00:18.40><00:18.40>Lord<00:19.00><00:19.00>\n\
        [bg:<00:19.29><00:19.29>(Let <00:19.584><00:19.584>eve<00:19.822><00:19.822>ry<00:20.034><00:20.034>thing)<00:20.317><00:20.317>]\n\
        [00:21.00]<00:21.00><00:21.00>Next <00:21.50><00:21.50>line<00:22.00><00:22.00>";

    #[test]
    fn backing_rows() {
        for lines in [enhanced(PRAISE), lrc(PRAISE), provided(PRAISE).unwrap()] {
            let lines = sung(lines);
            assert_eq!(texts(&lines), ["Praise the Lord", "Next line"]);
            let b = lines[0].behind.as_ref().unwrap();
            assert_eq!(b.text, "(Let everything)");
            assert_eq!((b.at, b.end()), (19_290, 20_317));
            assert_eq!(b.words[1].parts.iter().map(|p| (p.start, p.end)).collect::<Vec<_>>(), [(19_584, 19_822), (19_822, 20_034), (20_034, 20_317)]);
            assert!(lines[1].behind.is_none());
        }
        let two = sung(lrc("[00:05.00]Lead\n[bg:(ooh)]\n[bg:(aah)]"));
        assert_eq!(two[0].behind.as_ref().unwrap().text, "(ooh) (aah)");
        let echo = sung(lrc("[00:05.00][00:45.00]Chorus\n[bg:<00:46.00>(echo)<00:47.00>]"));
        assert!(echo[0].behind.is_none() && echo[1].behind.is_some());
        assert_eq!(texts(&sung(lrc("[bg:(ooh)]\n[00:05.00]Lead"))), ["Lead"]);
    }

    #[test]
    fn lrc_lines() {
        assert_eq!(lrc("[00:01.00]don&apos;t &amp; &quot;can&#39;t&quot; &amp;apos;")[0].text, "don't & \"can't\" &apos;");
        assert_eq!(decode_entities("fire &#x1F525; &#99999999999; &#x110000;"), "fire 🔥 &#99999999999; &#x110000;");
        let l = &lrc("[00:01.00]<00:01.00>don&apos;t <00:02.00>&lt;00:03.00&gt;")[0];
        assert_eq!((l.text.as_str(), l.words[1].text.as_str()), ("don't <00:03.00>", "<00:03.00>"));
        let l = sung(lrc("[00:12.00] [00:45.00]chorus\n[00:20.00]verse\n[02:03.456] third"));
        assert_eq!(l.iter().map(|l| l.at).collect::<Vec<_>>(), [12_000, 20_000, 45_000, 123_456]);
        let l = lrc("[ar:x]\n[00:10.00]\n[00:12.00] real words");
        assert_eq!(texts(&l), ["", "real words"]);
        let l = lrc("[00:00.00] intro\n[00:05.00]\n[00:30.00] verse\n[04:49.01] ");
        assert_eq!(texts(&l), ["intro", "", "verse", ""]);
        let l = lrc("[00:01.00]v1:One\n[00:02.00]V2: Two\n[00:03.00]v1 is mine");
        assert_eq!(texts(&l), ["One", "Two", "v1 is mine"]);
        assert_eq!(l[1].side, Side::End);
    }

    #[test]
    fn karaoke_and_wrapped() {
        let l = sung(karaoke("[31000,1600](31000,839,0)long (31839,157,0)e(31996,533,0)nough"));
        assert_eq!((l[0].text.as_str(), l[0].words.len(), l[0].words[1].parts.len()), ("long enough", 2, 2));
        let l = sung(karaoke("[1000,900]\u{6211}(1000,300,0)\u{7231}(1300,300,0)\u{4F60}(1600,300,0)"));
        assert_eq!(l[0].words.len(), 3);
        let q = r#"<QrcInfos><LyricInfo LyricContent="[1000,900]sing (1000,400,0)along(1400,500,0)"/></QrcInfos>"#;
        assert_eq!(texts(&sung(provided(q).unwrap())), ["sing along"]);
        let t = r#"{"content":"<tt><body><div><p begin=\"1.0\" end=\"2.0\"><span begin=\"1.0\" end=\"1.4\">sing </span><span begin=\"1.4\" end=\"2.0\">along</span></p></div></body></tt>"}"#;
        let l = sung(provided(t).unwrap());
        assert_eq!((l[0].text.as_str(), l[0].words[1].end), ("sing along", 2_000));
        assert!(provided(r#"{"error":"no"}"#).is_none());
        assert!(provided("Lyrics not found").is_none());
    }

    #[test]
    fn apple_ttml() {
        let t = r#"<?xml version="1.0"?><tt xmlns="http://www.w3.org/ns/ttml" xml:lang="en"><head><metadata>
        <ttm:agent type="person" xml:id="v1"/><ttm:agent type="person" xml:id="v2"/></metadata></head><body>
        <div><p begin="2:19.610" end="2:23.809" ttm:agent="v1"><span begin="2:19.610" end="2:19.899">I'm</span> <span begin="2:19.899" end="2:20.059">cal</span><span begin="2:20.059" end="2:20.353">ling</span> <span ttm:role="x-bg"><span begin="2:21.720" end="2:22.154">(Back</span> <span begin="2:22.154" end="2:22.295">to)</span></span></p>
        <p begin="2:24.0" end="2:25.0" ttm:agent="v2">whole line</p></div></body></tt>"#;
        let l = sung(ttml(t));
        assert_eq!(texts(&l), ["I'm calling", "whole line"]);
        assert_eq!((l[0].at, l[0].words[1].parts.len()), (139_610, 2));
        assert_eq!(l[0].behind.as_ref().unwrap().text, "(Back to)");
        assert_eq!((l[1].side, l[1].sung_until), (Side::End, Some(145_000)));
    }

    #[test]
    fn brackets_at_the_end_are_backing() {
        let l = with_backing(vec![Line::new(5, "Hold on (hold on)"), Line::new(9, "(all of it)")]);
        assert_eq!((l[0].text.as_str(), l[0].behind.as_ref().unwrap().text.as_str()), ("Hold on", "(hold on)"));
        assert!(l[1].behind.is_none());
    }

    #[test]
    fn nothing_moves_outside_the_window() {
        let w = |s, e, t: &str| Word { start: s, end: e, text: t.into(), parts: vec![] };
        let mut lines = vec![
            Line::worded(10_000, "long enough", vec![w(10_000, 10_400, "long"), w(10_400, 11_000, "enough")]),
            Line::worded(20_000, "oh hold", vec![w(20_000, 20_200, "oh"), w(20_200, 22_600, "hold")]),
            Line::worded(29_800, "call me", vec![w(30_000, 30_300, "call"), w(30_300, 30_700, "me")]),
        ];
        lines[2].behind = Some(Line::worded(30_500, "back", vec![w(30_500, 32_000, "back")]).into());
        assert!(!lines[1].growing().is_empty());
        for l in &lines {
            let look = |at| (at >= l.end(), l.sung(at), l.is_lifted(at), l.is_growing(at), l.lift(0, at), l.lift(1, at), l.fall(1, at));
            assert_eq!(look(l.moves_from() - 1), look(0));
            assert_eq!(look(l.moves_until() + 1), look(600_000));
            assert!(!l.is_lifted(l.moves_until() + 1));
        }
        assert_eq!(lines[0].sung(10_700), 8.0);
        assert_eq!(lines[0].spans(), [0..4, 5..11]);
    }
}
