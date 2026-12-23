//! Timed lyrics: the lines, their words and what each letter does at a moment.
//! Positions inside a text count UTF-16 units, which is what text layout answers in.

mod find;
mod parse;
mod translate;

pub use find::*;
pub use parse::*;
pub use translate::{romanize, translate, Translated};

use std::ops::Range;
use std::sync::OnceLock;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Syllable {
    pub start: i64,
    pub end: i64,
    pub from: usize,
    pub to: usize,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Word {
    pub start: i64,
    pub end: i64,
    pub text: String,
    pub parts: Vec<Syllable>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Side {
    #[default]
    Start,
    End,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Line {
    pub at: i64,
    pub text: String,
    pub words: Vec<Word>,
    pub sung_until: Option<i64>,
    pub behind: Option<Box<Line>>,
    pub side: Side,
    /// Whose timing drives this line when it has none of its own, as with a translation.
    pub follows: Option<Box<Line>>,
    memo: Memo,
}

/// Things worked out once from a line. Never part of comparing two lines, never copied.
#[derive(Default)]
struct Memo {
    spans: OnceLock<Vec<Range<usize>>>,
    growing: OnceLock<Vec<Growing>>,
    until: OnceLock<i64>,
}
impl Clone for Memo {
    fn clone(&self) -> Self { Memo::default() }
}
impl PartialEq for Memo {
    fn eq(&self, _: &Self) -> bool { true }
}
impl std::fmt::Debug for Memo {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result { f.write_str("_") }
}

pub fn len16(s: &str) -> usize { s.chars().map(char::len_utf16).sum() }

/// The byte place of a UTF-16 place, rounded down to a whole letter.
pub fn byte_of(s: &str, at: usize) -> usize {
    let mut seen = 0;
    for (i, c) in s.char_indices() {
        seen += c.len_utf16();
        if seen > at {
            return i;
        }
    }
    s.len()
}

const RISE: f32 = 700.0;
const RISE_MIN: f32 = 250.0;

fn smooth(f: f32) -> f32 { f * f * (3.0 - 2.0 * f) }

impl Syllable {
    pub fn tidy(parts: &[Syllable], length: usize) -> Vec<Syllable> {
        let mut usable: Vec<Syllable> = parts.iter().copied().filter(|p| p.to > p.from && p.from < length).collect();
        usable.sort_by_key(|p| p.from);
        if usable.len() < 2 {
            return Vec::new();
        }
        let starts: Vec<usize> = usable.iter().map(|p| p.from).collect();
        for (i, p) in usable.iter_mut().enumerate() {
            p.end = p.end.max(p.start);
            if i == 0 {
                p.from = 0;
            }
            p.to = starts.get(i + 1).copied().unwrap_or(length);
        }
        usable
    }
}

impl Word {
    pub fn len(&self) -> usize { len16(&self.text) }
    pub fn is_empty(&self) -> bool { self.text.is_empty() }

    fn sung(&self, now: i64) -> f32 {
        if now <= self.start {
            return 0.0;
        }
        let length = self.len() as f32;
        if now >= self.end {
            return length;
        }
        if self.parts.is_empty() {
            return (now - self.start) as f32 / (self.end - self.start).max(1) as f32 * length;
        }
        for p in &self.parts {
            if now < p.start {
                return p.from as f32;
            }
            if now < p.end {
                let through = (now - p.start) as f32 / (p.end - p.start).max(1) as f32;
                return p.from as f32 + through * (p.to - p.from) as f32;
            }
        }
        length
    }

    fn lift(&self) -> f32 {
        let held = (self.end - self.start) as f32;
        0.25 + 0.75 * smooth(((held - 150.0) / 750.0).clamp(0.0, 1.0))
    }

    /// The word without the letters that `drop` names, or none when nothing is left.
    pub fn without(&self, drop: impl Fn(char) -> bool) -> Option<Word> {
        if !self.text.chars().any(&drop) {
            return Some(self.clone());
        }
        let mut moved = Vec::new();
        let mut kept = String::new();
        let mut n = 0;
        for c in self.text.chars() {
            for _ in 0..c.len_utf16() {
                moved.push(n);
            }
            if !drop(c) {
                kept.push(c);
                n += c.len_utf16();
            }
        }
        moved.push(n);
        let trimmed = kept.trim();
        if trimmed.is_empty() {
            return None;
        }
        let lead = len16(&kept) - len16(kept.trim_start());
        let length = len16(trimmed);
        let parts: Vec<Syllable> = self
            .parts
            .iter()
            .map(|p| Syllable {
                from: moved[p.from].saturating_sub(lead),
                to: moved[p.to].saturating_sub(lead).min(length),
                ..*p
            })
            .collect();
        Some(Word { text: trimmed.into(), parts: Syllable::tidy(&parts, length), ..*self })
    }

    fn can_grow(&self) -> bool {
        let length = self.len();
        if length == 0 || length > 7 {
            return false;
        }
        let held = self.end - self.start;
        let still = |c: char| {
            matches!(c, '-' | '一'..='\u{9FFF}' | '\u{3040}'..='ヿ' | '가'..='\u{D7AF}')
                || matches!(c, '\u{590}'..='\u{1BFF}' | '\u{1CD0}'..='\u{1CFF}' | '\u{A8E0}'..='\u{A8FF}')
                || matches!(c, '\u{200C}'..='\u{200D}')
        };
        if self.text.chars().any(still) {
            return false;
        }
        match length {
            1 => held >= 1_100,
            2 | 3 => held >= 1_360 + (length as i64 - 2) * 140,
            4 => held >= 1_050,
            _ => held >= 900 && held >= length as i64 * 200,
        }
    }
}

impl Line {
    pub fn new(at: i64, text: impl Into<String>) -> Line { Line { at, text: text.into(), ..Line::default() } }
    pub fn worded(at: i64, text: impl Into<String>, words: Vec<Word>) -> Line { Line { words, ..Line::new(at, text) } }

    pub fn is_gap(&self) -> bool { self.text.is_empty() }
    pub fn by_word(&self) -> bool { !self.words.is_empty() }

    pub fn spans(&self) -> &[Range<usize>] {
        self.memo.spans.get_or_init(|| {
            let (mut byte, mut at) = (0, 0);
            self.words
                .iter()
                .map(|w| {
                    let gap = self.text.get(byte..).and_then(|t| t.find(&w.text)).unwrap_or(0);
                    let from = at + self.text.get(byte..byte + gap).map_or(0, len16);
                    byte = (byte + gap + w.text.len()).min(self.text.len());
                    at = from + w.len();
                    from..at
                })
                .collect()
        })
    }

    /// The stretches that light up one after another: syllables where known, else whole words.
    pub fn sweeps(&self) -> Vec<Range<usize>> {
        self.words
            .iter()
            .zip(self.spans())
            .flat_map(|(w, span)| match w.parts.is_empty() {
                true => vec![span.clone()],
                false => w.parts.iter().map(|p| span.start + p.from..span.start + p.to).collect(),
            })
            .collect()
    }

    pub fn is_lifted(&self, now: i64) -> bool {
        let (Some(first), Some(last)) = (self.words.first(), self.words.last()) else { return false };
        now > first.start && ((now as f32) < last.end as f32 + RISE || self.is_growing(now))
    }
    pub fn moves_from(&self) -> i64 { self.words.first().map_or(self.at, |w| w.start.min(self.at)) }
    pub fn moves_until(&self) -> i64 {
        *self.memo.until.get_or_init(|| {
            let end = self.end();
            let settled = self.words.last().map_or(end, |w| w.end + RISE as i64);
            let grown = self.growing().iter().map(|g| g.rests).max().unwrap_or(i64::MIN);
            end.max(settled).max(grown)
        })
    }
    pub fn lift(&self, word: usize, now: i64) -> f32 {
        let Some(w) = self.words.get(word) else { return 0.0 };
        let rise = ((w.end - w.start) as f32).clamp(RISE_MIN, RISE);
        let rising = ((now - w.start) as f32 / rise).clamp(0.0, 1.0);
        let falling = (1.0 - (now - w.end) as f32 / RISE).clamp(0.0, 1.0);
        w.lift() * smooth(rising.min(falling))
    }
    pub fn fall(&self, word: usize, now: i64) -> f32 {
        let Some(w) = self.words.get(word) else { return 0.0 };
        w.lift() * smooth((1.0 - (now - w.end) as f32 / RISE).clamp(0.0, 1.0))
    }
    pub fn end_known(&self) -> bool { self.by_word() || self.sung_until.is_some() }
    pub fn end(&self) -> i64 {
        let lead = self.words.last().map(|w| w.end).or(self.sung_until).unwrap_or(self.at);
        lead.max(self.behind.as_ref().map_or(lead, |b| b.end()))
    }

    /// How much of the text has been sung, in UTF-16 units.
    pub fn sung(&self, now: i64) -> f32 {
        let length = len16(&self.text) as f32;
        if let Some(from) = &self.follows {
            if from.text.is_empty() {
                return 0.0;
            }
            return (from.sung(now) / len16(&from.text) as f32).clamp(0.0, 1.0) * length;
        }
        if self.words.is_empty() {
            return if now >= self.at { length } else { 0.0 };
        }
        let spans = self.spans();
        for (i, (w, span)) in self.words.iter().zip(spans).enumerate() {
            if now < w.start {
                return span.start as f32;
            }
            if now < w.end {
                return span.start as f32 + w.sung(now);
            }
            if let Some(next) = self.words.get(i + 1).filter(|n| now < n.start) {
                let through = (now - w.end) as f32 / (next.start - w.end).max(1) as f32;
                return span.end as f32 + through * (spans[i + 1].start - span.end) as f32;
            }
        }
        length
    }

    pub fn growing(&self) -> &[Growing] {
        self.memo.growing.get_or_init(|| {
            self.words.iter().enumerate().filter(|(_, w)| w.can_grow()).map(|(i, w)| Growing::new(i, w)).collect()
        })
    }
    pub fn grower(&self, word: usize) -> Option<&Growing> { self.growing().iter().find(|g| g.word == word) }
    pub fn is_growing(&self, now: i64) -> bool { self.growing().iter().any(|g| now >= g.start && now <= g.rests) }
}

/// A long held word whose letters swell one after another.
pub struct Growing {
    pub word: usize,
    pub start: i64,
    pub end: i64,
    pub rests: i64,
    peaks: Vec<Growth>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Growth {
    pub scale: f32,
    pub shift: f32,
    pub rise: f32,
    pub bloom: f32,
}

impl Growing {
    fn new(word: usize, w: &Word) -> Growing {
        const TRIM: f32 = 0.98;
        let n = w.len();
        let held = (w.end - w.start).max(1) as f32;
        let earned = ((held - 400.0) / 2_600.0).clamp(0.0, 1.0).powi(3);
        let decay = {
            let mut strength = 0.0;
            if n > 5 {
                strength += ((n - 5) as f32 / 5.0).min(1.0) * 0.4;
            }
            if held < 1_200.0 {
                strength += (1.0 - (held - 800.0) / 400.0).max(0.0) * if n > 3 { 0.3 } else { 0.1 };
            }
            f32::min(strength, 0.7)
        };
        let pace = (held / 1_500.0).min(1.1);
        let spread = match n {
            0..=3 => 0.85,
            4 | 5 => 1.0,
            _ => 1.1,
        };
        let base = if n <= 3 { 0.05 } else { 0.04 };
        let lift = (held / 2_000.0).clamp(0.3, 1.0);
        let peaks = (0..n)
            .map(|i| {
                let place = if n > 1 { i as f32 / (n - 1) as f32 } else { 0.0 };
                let reach = earned * (1.0 - place * decay);
                let scale = 1.0 + base + reach * 0.08;
                let centre = (i as f32 + 0.5) / n as f32;
                Growth {
                    scale: scale * TRIM,
                    bloom: (0.35 + reach * 0.45) * pace * spread,
                    rise: (scale - 1.0) / 0.1 * lift,
                    shift: (centre - 0.5) * 2.0 * (scale - 1.0) * (25.0 / 34.0) * TRIM,
                }
            })
            .collect();
        let last = n.saturating_sub(1) as f32 * 0.09 + 1.5;
        Growing { word, start: w.start, end: w.end, rests: w.start + (held * last) as i64, peaks }
    }

    pub fn at(&self, letter: usize, now: i64) -> Growth {
        let span = (self.end - self.start).max(1) as f32;
        let elapsed = (now - self.start) as f32 - letter as f32 * span * 0.09;
        let phase = (elapsed / (span * 1.5)).clamp(0.0, 1.0);
        let p = self.peaks[letter.min(self.peaks.len() - 1)];
        if phase < 0.25 {
            let t = smooth(phase / 0.25);
            Growth { scale: 1.0 + (p.scale - 1.0) * t, shift: p.shift * t, rise: p.rise * t, bloom: p.bloom * t }
        } else if phase < 0.30 {
            p
        } else if phase < 0.75 {
            let t = smooth((phase - 0.30) / 0.45);
            Growth {
                scale: p.scale + (1.0 - p.scale) * t,
                shift: p.shift * (1.0 - t),
                rise: p.rise + (1.0 - p.rise) * t,
                bloom: p.bloom * (1.0 - t),
            }
        } else {
            Growth { scale: 1.0, shift: 0.0, rise: 1.0, bloom: 0.0 }
        }
    }
}

pub fn is_section(text: &str) -> bool {
    let t = text.trim();
    t.starts_with('[') && t.ends_with(']') && (3..=60).contains(&len16(t))
}

pub(crate) const MIN_GAP: i64 = 4_000;

/// Puts an empty line wherever nobody sings for a while.
pub(crate) fn with_gaps(lines: Vec<Line>) -> Vec<Line> {
    let mut out = Vec::with_capacity(lines.len() + 4);
    if lines.first().is_some_and(|l| l.at >= MIN_GAP) {
        out.push(Line::new(0, ""));
    }
    let starts: Vec<i64> = lines.iter().map(|l| l.at).collect();
    for (i, line) in lines.into_iter().enumerate() {
        let (at, end, known) = (line.at, line.end(), line.end_known());
        out.push(line);
        if let Some(next) = starts.get(i + 1) {
            if known && next - end >= MIN_GAP && end > at {
                out.push(Line::new(end, ""));
            }
        }
    }
    out
}

/// Which side each singer stands on.
pub(crate) fn sides(singers: &[Option<String>], kind: &dyn Fn(&str) -> Option<String>) -> Vec<Side> {
    let mut left = true;
    let mut last: Option<&str> = None;
    let (mut right, mut placed) = (0, 0);
    let out: Vec<Side> = singers
        .iter()
        .map(|singer| {
            let Some(singer) = singer.as_deref().filter(|s| !s.is_empty()) else { return Side::Start };
            let kind = kind(singer).unwrap_or_else(|| {
                match singer {
                    "v1000" => "group",
                    "v2000" => "other",
                    _ => "person",
                }
                .into()
            });
            placed += 1;
            if kind == "group" {
                return Side::Start;
            }
            match last {
                None => left = kind != "other",
                Some(l) if l != singer => left = !left,
                _ => {}
            }
            last = Some(singer);
            if left {
                Side::Start
            } else {
                right += 1;
                Side::End
            }
        })
        .collect();
    if placed == 0 || (right as f32 / placed as f32) < 0.85 {
        return out;
    }
    out.into_iter().map(|s| if s == Side::Start { Side::End } else { Side::Start }).collect()
}

pub(crate) struct Run {
    pub start: i64,
    pub end: i64,
    pub raw: String,
}

fn unspaced(c: char) -> bool {
    matches!(c, '\u{3400}'..='\u{9FFF}' | '\u{3000}'..='\u{30FF}' | '\u{FF00}'..='\u{FFEF}' | '\u{0E00}'..='\u{0E7F}')
}

/// Joins timed pieces into words, keeping the pieces as syllables.
pub(crate) fn words_of(runs: &[Run], spaced: bool) -> Vec<Word> {
    let glue = spaced || runs.iter().any(|r| r.raw.contains(char::is_whitespace));
    let mut words = Vec::new();
    let mut now = Word::default();
    fn flush(now: &mut Word, words: &mut Vec<Word>) {
        let w = std::mem::take(now);
        if !w.text.is_empty() {
            let length = w.len();
            words.push(Word { end: w.end.max(w.start), parts: Syllable::tidy(&w.parts, length), ..w });
        }
    }
    for run in runs {
        let content = run.raw.trim();
        if content.is_empty() {
            flush(&mut now, &mut words);
            continue;
        }
        let joins = glue
            && !now.text.is_empty()
            && !run.raw.starts_with(char::is_whitespace)
            && !now.text.ends_with(unspaced)
            && !content.starts_with(unspaced);
        if !joins {
            flush(&mut now, &mut words);
        }
        if now.text.is_empty() {
            now.start = run.start;
            now.end = run.start;
        }
        let from = now.len();
        now.text.push_str(content);
        let end = run.end.max(run.start);
        now.parts.push(Syllable { start: run.start, end, from, to: from + len16(content) });
        now.end = now.end.max(end);
        if !glue || run.raw.ends_with(char::is_whitespace) {
            flush(&mut now, &mut words);
        }
    }
    flush(&mut now, &mut words);
    words
}

/// Moves a closing bracket at the end of each line into its backing voice.
pub fn with_backing(lines: Vec<Line>) -> Vec<Line> { lines.into_iter().map(split_bracket).collect() }

fn split_bracket(line: Line) -> Line {
    if line.behind.is_some() || line.is_gap() {
        return line;
    }
    let Some(open) = bracket(&line.text) else { return line };
    let lead = line.text[..open].trim_end().to_string();
    let backing = line.text[open..].trim().to_string();
    if lead.is_empty() || !backing.contains(char::is_alphanumeric) {
        return line;
    }
    if line.words.is_empty() {
        let behind = Line { sung_until: line.sung_until, ..Line::new(line.at, backing) };
        return Line { text: lead, behind: Some(behind.into()), ..line };
    }
    let place = len16(&line.text[..open]);
    let mut at = 0;
    let mut split = None;
    for (i, w) in line.words.iter().enumerate() {
        if at == place {
            split = Some(i);
        }
        if at >= place {
            break;
        }
        at += w.len() + 1;
    }
    let Some(split) = split.filter(|&i| i > 0) else { return line };
    let behind = line.words[split..].to_vec();
    Line {
        text: lead,
        words: line.words[..split].to_vec(),
        behind: Some(Line::worded(behind[0].start, backing, behind).into()),
        ..line
    }
}

fn bracket(text: &str) -> Option<usize> {
    if !text.ends_with(')') {
        return None;
    }
    let mut depth = 0;
    for (i, c) in text.char_indices().rev() {
        match c {
            ')' => depth += 1,
            '(' => {
                depth -= 1;
                if depth == 0 {
                    return Some(i).filter(|&i| i > 0);
                }
            }
            _ => {}
        }
    }
    None
}
