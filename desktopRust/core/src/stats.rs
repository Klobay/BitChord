//! What was listened to, a month to a file, and what a week, a month, a year or all of it adds up to.
use crate::facts;
use crate::model::Song;
use crate::text::re;
use chrono::{DateTime, Datelike, Days, Local, Months, NaiveDate, Timelike};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard};

const KEEP_MONTHS: usize = 36;
const MOST_TRACKS: usize = 600;
const MOST_NAMES: usize = 400;
/// Something heard for this long each time, and on no album, is a podcast.
const LONG_LISTEN: i64 = 20 * 60_000;

// ---- What is kept ----

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Heard { pub ms: i64, pub plays: i32 }
impl Heard {
    fn add(&mut self, o: Heard) { self.ms += o.ms; self.plays += o.plays }
}
/// What was heard on each date.
type Dates = BTreeMap<String, Heard>;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Track {
    pub id: String, pub title: String, pub artist: String, pub album: Option<String>, pub album_id: Option<String>, pub artist_id: Option<String>,
    pub art: Option<String>, pub ms: i64, pub plays: i32, pub last: i64, pub days: Dates, pub podcast: bool,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Name {
    pub name: String, pub sub: Option<String>, pub art: Option<String>, pub id: Option<String>, pub ms: i64, pub plays: i32, pub key: Option<String>, pub days: Dates,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Month {
    pub version: u32, pub month: String, pub tracks: Vec<Track>, pub artists: Vec<Name>, pub albums: Vec<Name>, pub hours: Vec<i64>, pub days: BTreeMap<u32, i64>,
    pub track_days: Option<Dates>, pub artist_days: Option<Dates>, pub album_days: Option<Dates>,
}

/// Something heard on several dates, that others like it can be added to.
trait Entry: Clone {
    fn heard(&self) -> Heard;
    fn days(&mut self) -> &mut Dates;
    fn days_of(&self) -> &Dates;
    fn count(&mut self, h: Heard);
    fn fill(&mut self, o: &Self);
    fn absorb(&mut self, o: &Self) {
        self.count(o.heard());
        self.fill(o);
        for (d, h) in o.days_of() { self.days().entry(d.clone()).or_default().add(*h) }
    }
    fn listened(&mut self, date: &str, h: Heard) {
        self.count(h);
        self.days().entry(date.into()).or_default().add(h);
    }
    /// How much of it was between two dates; all of it if its dates were not kept.
    fn within(&self, range: Option<&(String, String)>) -> Heard {
        let Some((from, to)) = range.filter(|_| !self.days_of().is_empty()) else { return self.heard() };
        self.days_of().range(from.clone()..=to.clone()).fold(Heard::default(), |mut a, (_, h)| { a.add(*h); a })
    }
}
fn or(a: &mut Option<String>, b: &Option<String>) { if a.is_none() { *a = b.clone() } }
impl Entry for Track {
    fn heard(&self) -> Heard { Heard { ms: self.ms, plays: self.plays } }
    fn days(&mut self) -> &mut Dates { &mut self.days }
    fn days_of(&self) -> &Dates { &self.days }
    fn count(&mut self, h: Heard) { self.ms += h.ms; self.plays += h.plays }
    fn fill(&mut self, o: &Track) {
        self.last = self.last.max(o.last);
        self.podcast |= o.podcast;
        or(&mut self.album, &o.album);
        or(&mut self.album_id, &o.album_id);
        or(&mut self.artist_id, &o.artist_id);
        or(&mut self.art, &o.art);
    }
}
impl Entry for Name {
    fn heard(&self) -> Heard { Heard { ms: self.ms, plays: self.plays } }
    fn days(&mut self) -> &mut Dates { &mut self.days }
    fn days_of(&self) -> &Dates { &self.days }
    fn count(&mut self, h: Heard) { self.ms += h.ms; self.plays += h.plays }
    fn fill(&mut self, o: &Name) {
        or(&mut self.art, &o.art);
        or(&mut self.id, &o.id);
    }
}
impl Track {
    fn is_podcast(&self) -> bool { self.podcast || self.album.is_none() && self.album_id.is_none() && self.ms >= LONG_LISTEN * self.plays.max(1) as i64 }
}

/// Things by a name of theirs, in the order they came.
struct Merged<T> { all: Vec<T>, at: HashMap<String, usize> }
impl<T> Default for Merged<T> { fn default() -> Self { Merged { all: vec![], at: HashMap::new() } } }
impl<T: Entry> Merged<T> {
    fn add(&mut self, key: String, e: &T) {
        match self.at.get(&key) {
            Some(i) => self.all[*i].absorb(e),
            None => { self.at.insert(key, self.all.len()); self.all.push(e.clone()) }
        }
    }
    fn get(&mut self, key: String, new: impl FnOnce() -> T) -> &mut T {
        let i = *self.at.entry(key).or_insert(self.all.len());
        if i == self.all.len() { self.all.push(new()) }
        &mut self.all[i]
    }
}

/// The first artist of a credit.
pub fn first_artist(credit: &str) -> Option<&str> {
    re!(r"(?i)\s*,\s*|\s+&\s+|\s+x\s+|\s+feat\.?\s+|\s+ft\.?\s+|\s+featuring\s+").split(credit).map(str::trim).find(|p| !p.is_empty())
}
fn artist_key(credit: &str) -> String { first_artist(credit).unwrap_or(credit).to_lowercase() }
fn release_key(name: &str, artist: &str) -> String { format!("{}\u{1f}{}", name.to_lowercase(), artist.to_lowercase()) }
fn album_key(id: Option<&str>, name: &str, artist: &str) -> String { id.map_or_else(|| release_key(name, artist), String::from) }
/// A file is the same song wherever it is.
fn track_key(t: &Track) -> String {
    if t.id.starts_with("content://") || t.id.starts_with("file://") { format!("local\u{1f}{}", release_key(&t.title, &t.artist)) } else { t.id.clone() }
}

// ---- Keeping it ----

struct Open { key: String, tracks: Merged<Track>, artists: Merged<Name>, albums: Merged<Name>, hours: [i64; 24], days: BTreeMap<u32, i64>, by: [Dates; 3] }
impl Open {
    fn of(m: Month) -> Open {
        let mut o = Open { key: m.month, tracks: Default::default(), artists: Default::default(), albums: Default::default(), hours: hours(&m.hours), days: m.days,
            by: [m.track_days.unwrap_or_default(), m.artist_days.unwrap_or_default(), m.album_days.unwrap_or_default()] };
        for t in &m.tracks { o.tracks.add(t.id.clone(), t) }
        for a in &m.artists { o.artists.add(artist_key(&a.name), &Name { name: first_artist(&a.name).unwrap_or(&a.name).into(), ..a.clone() }) }
        for a in &m.albums { o.albums.add(album_key(a.id.as_deref(), &a.name, a.sub.as_deref().unwrap_or("")), a) }
        o
    }
    fn month(&self) -> Month {
        let mut m = Month {
            version: 1, month: self.key.clone(), tracks: self.tracks.all.clone(), artists: self.artists.all.clone(), albums: self.albums.all.clone(),
            hours: self.hours.to_vec(), days: self.days.clone(),
            track_days: Some(self.by[0].clone()), artist_days: Some(self.by[1].clone()), album_days: Some(self.by[2].clone()),
        };
        for (e, at) in [(&mut m.artists, &self.artists.at), (&mut m.albums, &self.albums.at)] { for (k, i) in at { e[*i].key = Some(k.clone()) } }
        trim(&mut m.tracks, MOST_TRACKS);
        trim(&mut m.artists, MOST_NAMES);
        trim(&mut m.albums, MOST_NAMES);
        m
    }
}
fn hours(kept: &[i64]) -> [i64; 24] { std::array::from_fn(|i| kept.get(i).copied().unwrap_or(0)) }
fn trim<T: Entry>(all: &mut Vec<T>, most: usize) {
    if all.len() <= most { return }
    let mut ms: Vec<i64> = all.iter().map(|e| e.heard().ms).collect();
    ms.sort_unstable_by(|a, b| b.cmp(a));
    let least = ms[most - 1];
    all.retain(|e| e.heard().ms >= least);
    all.truncate(most);
}

struct Kept { dir: PathBuf, open: Option<Open>, dirty: bool, version: u64, last: Option<(Period, u64, u64, NaiveDate, std::sync::Arc<Summary>)> }
static KEPT: Mutex<Option<Kept>> = Mutex::new(None);
fn kept() -> MutexGuard<'static, Option<Kept>> { KEPT.lock().unwrap_or_else(|e| e.into_inner()) }

/// Where the months are kept.
pub fn start(dir: PathBuf) { *kept() = Some(Kept { dir, open: None, dirty: false, version: 0, last: None }) }
impl Kept {
    fn read(&self, month: &str) -> Option<Month> {
        let raw = std::fs::read(self.dir.join(format!("{month}.json"))).ok()?;
        serde_json::from_slice::<Month>(&raw).map_err(|e| crate::log!("stats: {month} could not be read: {e}")).ok().map(|m| Month { month: month.into(), ..m })
    }
    fn months(&self) -> Vec<String> {
        let mut all: Vec<String> = std::fs::read_dir(&self.dir).into_iter().flatten().flatten()
            .filter_map(|f| Some(f.file_name().to_str()?.strip_suffix(".json")?.to_string())).filter(|m| first_day(m).is_some()).collect();
        all.sort();
        all
    }
    fn write(&mut self) {
        let Some(open) = self.open.as_ref().filter(|_| self.dirty) else { return };
        let (file, new) = (self.dir.join(format!("{}.json", open.key)), self.dir.join(format!("{}.json.tmp", open.key)));
        let done = std::fs::create_dir_all(&self.dir).and_then(|_| std::fs::write(&new, serde_json::to_vec(&open.month())?)).and_then(|_| std::fs::rename(&new, file));
        if let Err(e) = done { crate::log!("stats: could not keep {}: {e}", open.key) }
        self.dirty = false;
        self.version += 1;
    }
    fn month(&mut self, key: &str) -> &mut Open {
        if self.open.as_ref().is_none_or(|o| o.key != key) {
            self.write();
            let was = self.read(key).unwrap_or_else(|| Month { month: key.into(), ..Default::default() });
            self.open = Some(Open::of(was));
            let months = self.months();
            for old in &months[..months.len().saturating_sub(KEEP_MONTHS)] { let _ = std::fs::remove_file(self.dir.join(format!("{old}.json"))); }
        }
        self.open.as_mut().unwrap()
    }
}
fn first_day(month: &str) -> Option<NaiveDate> { NaiveDate::parse_from_str(&format!("{month}-01"), "%Y-%m-%d").ok() }

/// `song` was heard for `ms` more, and `play` if that made it a play.
pub fn heard(song: &Song, ms: i64, play: bool) { heard_at(song, ms, play, Local::now()) }
fn heard_at(song: &Song, ms: i64, play: bool, now: DateTime<Local>) {
    if ms <= 0 && !play || song.id.trim().is_empty() { return }
    let mut all = kept();
    let Some(k) = all.as_mut() else { return };
    let date = now.format("%Y-%m-%d").to_string();
    let h = Heard { ms, plays: play as i32 };
    let o = k.month(&date[..7]);
    let t = o.tracks.get(song.id.clone(), || Track { id: song.id.clone(), title: song.title.clone(), artist: song.artist.clone(), ..Default::default() });
    t.listened(&date, h);
    t.last = now.timestamp_millis();
    or(&mut t.album, &song.album);
    or(&mut t.album_id, &song.album_id);
    or(&mut t.artist_id, &song.artist_id);
    or(&mut t.art, &song.thumb);
    t.podcast |= song.is_podcast;
    o.by[0].entry(date.clone()).or_default().add(h);
    if let Some(name) = first_artist(&song.artist).filter(|_| !song.is_podcast) {
        facts::noticed(name);
        let a = o.artists.get(name.to_lowercase(), || Name { name: name.into(), art: song.thumb.clone(), ..Default::default() });
        a.listened(&date, h);
        or(&mut a.id, &song.artist_id);
        o.by[1].entry(date.clone()).or_default().add(h);
    }
    if let Some(name) = song.album.as_deref().map(str::trim).filter(|n| !n.is_empty() && !song.is_podcast) {
        let a = o.albums.get(album_key(song.album_id.as_deref(), name, &song.artist), || Name { name: name.into(), sub: Some(song.artist.clone()), art: song.thumb.clone(), ..Default::default() });
        a.listened(&date, h);
        or(&mut a.id, &song.album_id);
        o.by[2].entry(date).or_default().add(h);
    }
    o.hours[now.hour() as usize] += ms;
    *o.days.entry(now.day()).or_default() += ms;
    k.dirty = true;
}
/// Writes down what has been heard.
pub fn flush() { if let Some(k) = kept().as_mut() { k.write() } }
/// Every month there is something of, the first of them first.
pub fn months() -> Vec<String> { kept().as_ref().map(Kept::months).unwrap_or_default() }

// ---- What it adds up to ----

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Period { Week, Month, Year, All }
impl Period {
    pub const EVERY: [Period; 4] = [Period::Week, Period::Month, Period::Year, Period::All];
    fn covers(self, month: &str, today: NaiveDate) -> bool {
        match self {
            Period::Week => {
                let Some(first) = first_day(month) else { return false };
                first <= today && first + Months::new(1) > monday(today)
            }
            Period::Month => month == today.format("%Y-%m").to_string(),
            Period::Year => month.starts_with(&today.format("%Y-").to_string()),
            Period::All => true,
        }
    }
}
fn monday(day: NaiveDate) -> NaiveDate { day - Days::new(day.weekday().num_days_from_monday() as u64) }

#[derive(Clone, Debug, PartialEq)]
pub struct Ranked { pub title: String, pub sub: Option<String>, pub art: Option<String>, pub id: Option<String>, pub ms: i64, pub plays: i32 }
#[derive(Clone, Debug)]
pub struct Summary {
    pub period: Period, pub ms: i64, pub plays: i32, pub songs: Vec<(Song, Heard)>, pub artists: Vec<Ranked>, pub albums: Vec<Ranked>, pub genres: Vec<Ranked>,
    pub hours: [i64; 24],
    /// The date most was heard on.
    pub busiest: Option<(String, i64)>,
}
impl Summary {
    pub fn is_empty(&self) -> bool { self.songs.is_empty() }
    pub fn peak_hour(&self) -> Option<usize> {
        let most = *self.hours.iter().max().unwrap();
        (most > 0).then(|| self.hours.iter().position(|h| *h == most).unwrap())
    }
}

/// What was listened to in a period.
pub fn summary(period: Period) -> std::sync::Arc<Summary> {
    let today = Local::now().date_naive();
    let mut all = kept();
    let Some(k) = all.as_mut() else { return Summary::of(vec![], period, today).into() };
    k.write();
    let facts = facts::revision();
    if let Some((_, _, _, _, s)) = k.last.as_ref().filter(|l| (l.0, l.1, l.2, l.3) == (period, k.version, facts, today)) { return s.clone() }
    let months = k.months().iter().filter(|m| period.covers(m, today)).filter_map(|m| k.read(m)).collect();
    let s = std::sync::Arc::new(Summary::of(months, period, today));
    k.last = Some((period, k.version, facts, today, s.clone()));
    s
}
impl Summary {
    fn of(months: Vec<Month>, period: Period, today: NaiveDate) -> Summary {
        let day = |d: NaiveDate| d.format("%Y-%m-%d").to_string();
        let week = (period == Period::Week).then(|| (day(monday(today)), day(today)));
        let (mut tracks, mut artists, mut albums) = (Merged::<Track>::default(), Merged::<Name>::default(), Merged::<Name>::default());
        let mut hour = [0; 24];
        let mut days: BTreeMap<String, i64> = BTreeMap::new();
        for m in &months {
            for t in &m.tracks { tracks.add(track_key(t), t) }
            for a in &m.artists { artists.add(artist_key(&a.name), &Name { name: first_artist(&a.name).unwrap_or(&a.name).into(), ..a.clone() }) }
            for a in &m.albums { albums.add(album_key(a.id.as_deref(), &a.name, a.sub.as_deref().unwrap_or("")), a) }
            if week.is_none() { for (h, ms) in hour.iter_mut().zip(hours(&m.hours)) { *h += ms } }
            for (d, ms) in &m.days {
                let date = format!("{}-{d:02}", m.month);
                if week.as_ref().is_none_or(|(from, to)| *from <= date && date <= *to) { *days.entry(date).or_default() += ms }
            }
        }
        // What was heard in the period, most first.
        fn ranked<T: Entry>(all: Vec<T>, week: Option<&(String, String)>) -> Vec<(T, Heard)> {
            let mut out: Vec<(T, Heard)> = all.into_iter().map(|e| { let h = e.within(week); (e, h) }).filter(|(_, h)| week.is_none() || h.ms > 0).collect();
            out.sort_by_key(|(_, h)| std::cmp::Reverse((h.ms, h.plays)));
            out
        }
        let named = |(n, h): (Name, Heard)| Ranked { title: n.name, sub: n.sub, art: n.art, id: n.id, ms: h.ms, plays: h.plays };

        // Whoever only made podcasts is not an artist.
        let mut shows: HashSet<String> = tracks.all.iter().filter(|t| t.is_podcast()).map(|t| artist_key(&t.artist)).collect();
        for t in tracks.all.iter().filter(|t| !t.is_podcast()) { shows.remove(&artist_key(&t.artist)); }
        let (podcasts, mut music): (Vec<_>, Vec<_>) = ranked(tracks.all, week.as_ref()).into_iter().partition(|(t, _)| t.is_podcast());
        let most = music.iter().fold((1, 1), |m, (_, h)| (m.0.max(h.ms), m.1.max(h.plays)));
        let score = |h: &Heard| h.ms as f64 / most.0 as f64 + h.plays as f64 / most.1 as f64;
        music.sort_by(|a, b| score(&b.1).total_cmp(&score(&a.1)));
        let songs: Vec<(Song, Heard)> = music.into_iter().map(|(t, h)| (Song {
            id: t.id, title: t.title, artist: t.artist, thumb: t.art, artist_id: t.artist_id, album_id: t.album_id, album: t.album, ..Default::default()
        }, h)).collect();

        let artists: Vec<Ranked> = ranked(artists.all, week.as_ref()).into_iter().filter(|(a, _)| !shows.contains(&artist_key(&a.name))).map(|e| {
            let mut a = named(e);
            let (art, id) = facts::card(&a.title);
            a.art = art.or(a.art);
            a.id = a.id.or(id);
            a
        }).collect();
        for a in artists.iter().take(15).filter(|a| a.art.is_none() || a.id.is_none()) { facts::noticed(&a.title) }

        let mut genres: Vec<Ranked> = vec![];
        for a in &artists {
            for g in facts::genres(&a.title) {
                match genres.iter_mut().find(|e| e.title == g) {
                    Some(e) => { e.ms += a.ms; e.plays += a.plays; or(&mut e.art, &a.art) }
                    None => genres.push(Ranked { title: g, sub: None, id: None, ..a.clone() }),
                }
            }
        }
        genres.sort_by_key(|g| std::cmp::Reverse(g.ms));

        // One release under two ids, or one with an id and one without, is still one.
        let mut releases = albums.all;
        releases.sort_by_key(|a| std::cmp::Reverse((a.id.is_some(), a.ms)));
        let mut folded = Merged::<Name>::default();
        for a in &releases { folded.add(release_key(&a.name, a.sub.as_deref().unwrap_or("")), a) }

        let total = |of: &mut dyn Iterator<Item = &Heard>| of.fold(Heard::default(), |mut a, h| { a.add(*h); a });
        let sung = total(&mut songs.iter().map(|s| &s.1));
        Summary {
            period, ms: sung.ms + total(&mut podcasts.iter().map(|p| &p.1)).ms, plays: sung.plays, songs, artists, genres, hours: hour,
            albums: ranked(folded.all, week.as_ref()).into_iter().map(named).collect(),
            busiest: days.into_iter().rev().max_by_key(|d| d.1),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;
    fn song(id: &str, title: &str, artist: &str, album: Option<&str>) -> Song {
        Song { id: id.into(), title: title.into(), artist: artist.into(), album: album.map(String::from), ..Default::default() }
    }
    #[test]
    fn what_was_heard_adds_up() {
        let dir = std::env::temp_dir().join(format!("bitchord-stats-{}", std::process::id()));
        start(dir.clone());
        let at = |m, d, h| Local.with_ymd_and_hms(2026, m, d, h, 0, 0).unwrap();
        let (a, b) = (song("a", "One", "Ann feat. Bob", Some("First")), song("b", "Two", "Cy & Ann", None));
        heard_at(&a, 60_000, true, at(3, 30, 9));
        heard_at(&a, 120_000, true, at(4, 1, 21));
        heard_at(&b, 100_000, true, at(4, 2, 21));
        heard_at(&b, 100_000, true, at(4, 2, 22));
        heard_at(&song("p", "Talk", "Host", None), 40 * 60_000, true, at(4, 2, 7));
        heard_at(&Song { album_id: Some("MP".into()), ..a.clone() }, 10_000, false, at(4, 3, 21));
        flush();
        let (today, of) = (NaiveDate::from_ymd_opt(2026, 4, 3).unwrap(), |p: Period, today| {
            let g = kept();
            let k = g.as_ref().unwrap();
            Summary::of(k.months().iter().filter(|m| p.covers(m, today)).filter_map(|m| k.read(m)).collect(), p, today)
        });
        assert_eq!(months(), ["2026-03", "2026-04"]);
        let all = of(Period::All, today);
        assert_eq!((all.ms, all.plays, all.songs.len()), (390_000 + 40 * 60_000, 4, 2));
        // As many plays, but more time.
        assert_eq!(all.songs.iter().map(|s| (&*s.0.id, s.1.ms)).collect::<Vec<_>>(), [("b", 200_000), ("a", 190_000)]);
        assert_eq!(all.artists.iter().map(|a| &*a.title).collect::<Vec<_>>(), ["Cy", "Ann"]);
        assert_eq!(all.albums.iter().map(|a| (&*a.title, a.id.as_deref(), a.ms)).collect::<Vec<_>>(), [("First", Some("MP"), 190_000)]);
        assert_eq!((all.peak_hour(), all.busiest.unwrap().0.as_str()), (Some(7), "2026-04-02"));
        assert_eq!((of(Period::Month, today).songs[1].1.ms, of(Period::Year, today).songs[1].1.ms), (130_000, 190_000));
        // The week began in March.
        let week = of(Period::Week, today);
        assert_eq!((week.songs[1].1.ms, week.peak_hour()), (190_000, None));
        assert!(of(Period::Week, NaiveDate::from_ymd_opt(2026, 4, 6).unwrap()).is_empty());
        std::fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn the_first_of_a_credit() {
        for (credit, first) in [("A, B & C", "A"), ("Tyler x Kali", "Tyler"), (" , Solo", "Solo"), ("Max Bxx", "Max Bxx"), ("D ft. E", "D")] { assert_eq!(first_artist(credit), Some(first)) }
        assert_eq!(first_artist(" "), None);
    }
}
