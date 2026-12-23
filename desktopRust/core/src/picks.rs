//! Home's Top Picks: a handful of cards chosen from what the person plays.
use crate::artists::normal_name;
use crate::model::*;
use crate::text::{random, re, shuffle};
use crate::{apple, yt, Res};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize, Hash)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum PickKind {
    LatestRelease,
    PersonalStation,
    Mood,
    ArtistAndSimilar,
    FeaturedArtist,
    NewReleaseMix,
    DiscoveryStation,
}
const CHILL: &str = "ggMPOg1uX1JOQWZFeDByc2Jm";
const COMMUTE: &str = "ggMPOg1uX044Z2o5WERLckpU";
const ENERGIZE: &str = "ggMPOg1uX2lRZUZiMnNrQnJW";
const GOOD: &str = "ggMPOg1uXzZQbDB5eThLRTQ3";
const FOCUS: &str = "ggMPOg1uX0NvNGNhWThMYWRh";
const GAMING: &str = "ggMPOg1uX3NmUVV4Vzl3WGQ0";
const PARTY: &str = "ggMPOg1uX0pmQ0s2V0JRclZs";
const ROMANCE: &str = "ggMPOg1uX0FzQ2FhZWtUY211";
const SAD: &str = "ggMPOg1uX0JLQ0gySWZKZVY1";
const SLEEP: &str = "ggMPOg1uX1MxaFQ3Z0JMZkN4";
const WORKOUT: &str = "ggMPOg1uX09LWkhnTjRGRUJh";
macro_rules! moods {
    ($($n:ident $p:ident $w:expr;)*) => {
        #[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize, Hash)]
        #[serde(rename_all = "SCREAMING_SNAKE_CASE")]
        pub enum MoodOf { $($n),* }
        impl MoodOf {
            pub const ALL: &'static [MoodOf] = &[$(MoodOf::$n),*];
            pub fn params(self) -> &'static str { match self { $(MoodOf::$n => $p),* } }
            fn words(self) -> &'static [&'static str] { match self { $(MoodOf::$n => &$w),* } }
        }
    };
}
moods! {
    Energy ENERGIZE [];
    Relax CHILL ["unwind", "peaceful", "relaxing", "laidback"];
    FeelingBlue SAD ["sad", "melanchol", "lonely"];
    FeelGood GOOD [];
    Focus FOCUS [];
    Heartbreak SAD ["heartbreak", "breakup", "break-up", "broken", "heartache"];
    Love ROMANCE [];
    AfterHours CHILL ["deep grooves", "electronic", "jazz", "r&b"];
    AloneTime CHILL ["mellow", "acoustic", "laidback"];
    Chill CHILL ["chill", "chilled"];
    Commuting COMMUTE [];
    EatingCooking CHILL ["coffee", "soul", "jazz", "r&b"];
    Evening CHILL ["unwind", "acoustic", "laidback", "jazz"];
    Fitness WORKOUT ["gym", "cardio", "essentials"];
    Gaming GAMING [];
    Home CHILL ["coffee shop", "chill pop", "laidback"];
    Morning GOOD ["happy", "confident", "pop"];
    Motivation ENERGIZE ["motivation", "power", "beast"];
    Outdoors WORKOUT ["outdoor", "running"];
    Party PARTY [];
    Sleep SLEEP [];
    Social PARTY ["party today", "chill party", "throwback"];
    Sports ENERGIZE ["beast", "power", "hip-hop"];
    Summertime GOOD ["dance", "kicking back", "feel-good pop"];
    Holiday GOOD ["throwback", "happy"];
    Weekend PARTY ["party today", "dance"];
    Wellbeing CHILL ["mindfulness", "meditation", "yoga"];
    Work FOCUS ["flow", "instrumental", "reading"];
}
pub const MOOD_PAGE: &str = "FEmusic_moods_and_genres_category";

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct Pick {
    pub kind: PickKind,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub subtitle: String,
    #[serde(default)]
    pub artist: Option<String>,
    #[serde(default)]
    pub artist_id: Option<String>,
    #[serde(default)]
    pub images: Vec<String>,
    #[serde(default)]
    pub browse: Option<String>,
    #[serde(default)]
    pub watch: Option<Watch>,
    #[serde(default)]
    pub mood: Option<MoodOf>,
    /// Songs a discovery leaves out, having been heard.
    #[serde(default)]
    pub exclude: Vec<String>,
    #[serde(default)]
    pub hints: Vec<String>,
}
impl Pick {
    fn new(kind: PickKind) -> Pick {
        Pick { kind, title: String::new(), subtitle: String::new(), artist: None, artist_id: None, images: vec![], browse: None, watch: None, mood: None, exclude: vec![], hints: vec![] }
    }
    fn sign(&self) -> String { sign(self.kind, self.artist.as_deref().unwrap_or(""), &self.title) }
}
fn sign(kind: PickKind, artist: &str, title: &str) -> String {
    format!("pick:{kind:?}:{}:{}", normal_name(artist), title.trim().to_lowercase())
}
/// What is known of the person's taste on this computer.
#[derive(Clone, Default, Debug)]
pub struct Taste {
    pub artists: Vec<ArtistRef>,
    pub songs: Vec<Song>,
    pub genres: Vec<String>,
    pub plays: HashMap<String, u32>,
}
#[derive(Clone, Default, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Stored {
    pub listener: Option<String>,
    pub day: String,
    pub picks: Vec<Pick>,
    pub photos: HashMap<String, String>,
    pub affinity: HashMap<String, f64>,
    pub recent: Vec<String>,
}
fn chance() -> f64 { (random() >> 11) as f64 / (1u64 << 53) as f64 }
fn any<T: Copy>(v: &[T]) -> T { v[(random() % v.len() as u64) as usize] }

struct Card { page: ArtistPage, id: String, name: String }
impl Card {
    fn related(&self) -> Vec<(String, String)> {
        let own = normal_name(&self.name);
        let mut seen = HashSet::new();
        self.page.sections.iter().find(|s| !s.items.is_empty() && s.items.iter().all(|i| i.browse.as_deref().is_some_and(|b| b.starts_with("UC"))))
            .map_or(vec![], |s| s.items.iter().filter(|i| i.browse.as_deref() != Some(&self.id)).filter(|i| { let k = normal_name(&i.title); !k.is_empty() && k != own && seen.insert(k) })
                .take(4).map(|i| (i.title.clone(), i.browse.clone().unwrap())).collect())
    }
}
/// Chooses today's cards. `hour` is the local one.
pub fn build(home: &[Shelf], taste: &Taste, hour: u32, affinity: &HashMap<String, f64>, recent: &[String]) -> Stored {
    let (history, mixes) = std::thread::scope(|s| {
        let h = s.spawn(|| yt::recent_history().unwrap_or_default());
        let m = find_mixes(home);
        (h.join().unwrap(), m)
    });
    let learned = learn(affinity, &history, taste);
    let shown_artists: HashSet<&str> = recent.iter().filter_map(|r| r.strip_prefix("artist:")).collect();
    let mut ranked = rank(&history, &taste.artists, &learned);
    ranked.truncate(10);
    let picked = select(&ranked, 3, &shown_artists);
    let mut names = HashSet::new();
    let cards: Vec<Card> = yt::together(picked.clone(), |a| {
        let id = a.id?;
        let page = yt::artist(&id).ok()?;
        Some(Card { name: page.name.clone().unwrap_or(a.name), page, id })
    }).into_iter().flatten().filter(|c| names.insert(normal_name(&c.name))).collect();
    let photos = photos(&cards);
    let shown: HashSet<&String> = recent.iter().filter(|r| r.starts_with("pick:")).collect();
    let lead = latest(&cards, &shown);
    let station = mixes.get("supermix").and_then(watch_of).or_else(|| taste.songs.first().or(history.first()).map(|s| Watch { playlist: format!("RDAMVM{}", s.id), video: Some(s.id.clone()), params: None }))
        .map(|w| Pick { watch: Some(w), ..Pick::new(PickKind::PersonalStation) });
    let mood = {
        let mut hints: Vec<String> = vec![];
        for h in taste.genres.iter().map(|g| g.to_lowercase()).chain(region_hints()) { if !hints.contains(&h) { hints.push(h) } }
        Pick { mood: Some(mood_for(hour)), hints, ..Pick::new(PickKind::Mood) }
    };
    let new = mixes.get("new release").map(|m| Pick { title: m.title.clone(), subtitle: m.subtitle.clone(), images: m.thumb.iter().cloned().collect(), watch: watch_of(m), ..Pick::new(PickKind::NewReleaseMix) });
    let discovery = mixes.get("discover").and_then(watch_of).map(|w| Pick { watch: Some(w), ..Pick::new(PickKind::DiscoveryStation) }).or_else(|| {
        let c = cards.first()?;
        Some(Pick { artist: Some(c.name.clone()), watch: Some(c.page.radio.clone()?), exclude: history.iter().take(200).map(|s| s.id.clone()).collect(), ..Pick::new(PickKind::DiscoveryStation) })
    });
    let similar = |i: usize| cards.get(i).and_then(|c| similar(c, &photos));
    let mut used: HashSet<String> = lead.iter().filter_map(|l| l.artist.as_deref().map(normal_name)).collect();
    let mut rest: Vec<Pick> = [station, Some(mood), similar(0), cards.get(1).and_then(|c| featured(c, &photos)), new, similar(2), discovery].into_iter().flatten()
        .filter(|p| p.artist.as_deref().is_none_or(|a| used.insert(normal_name(a)))).collect();
    shuffle(&mut rest);
    let picks: Vec<Pick> = lead.into_iter().chain(rest).collect();
    let mut after: Vec<String> = vec![];
    let ids = picked.iter().filter_map(|a| a.id.as_ref()).filter(|i| i.starts_with("UC")).map(|i| format!("artist:{i}"));
    for r in picks.iter().map(Pick::sign).chain(ids).chain(recent.iter().cloned()) { if after.len() < 60 && !after.contains(&r) { after.push(r) } }
    Stored { picks, affinity: learned, recent: after, photos: apple::snapshot(), ..Stored::default() }
}
fn sample(ranked: &[ArtistRef], n: usize) -> Vec<ArtistRef> {
    let mut pool: Vec<(usize, &ArtistRef)> = ranked.iter().enumerate().collect();
    let mut out = vec![];
    while out.len() < n && !pool.is_empty() {
        let w = |i: usize| (ranked.len() - i) as f64;
        let mut roll = chance() * pool.iter().map(|p| w(p.0)).sum::<f64>();
        let at = pool.iter().position(|p| { roll -= w(p.0); roll <= 0. }).unwrap_or(0);
        out.push(pool.remove(at).1.clone());
    }
    out
}
/// Picks among the favourites, those not shown lately first.
fn select(ranked: &[ArtistRef], n: usize, recent: &HashSet<&str>) -> Vec<ArtistRef> {
    let (stale, fresh): (Vec<_>, Vec<_>) = ranked.iter().cloned().partition(|a| a.id.as_deref().is_some_and(|i| recent.contains(i)));
    let mut out = sample(&fresh, n);
    out.extend(sample(&stale, n - out.len()));
    out
}
fn credited(s: &Song) -> Option<(&str, &str)> {
    s.artists.iter().find_map(|a| Some((a.id.as_deref()?, &*a.name))).or(s.artist_id.as_deref().map(|i| (i, &*s.artist)))
}
fn rank(history: &[Song], local: &[ArtistRef], affinity: &HashMap<String, f64>) -> Vec<ArtistRef> {
    let mut scores: Vec<(String, String, f64)> = vec![];
    let mut credit = |id: &str, name: &str, w: f64| {
        if !id.starts_with("UC") || name.trim().is_empty() || name.eq_ignore_ascii_case("various artists") { return }
        match scores.iter_mut().find(|s| s.0 == id) { Some(s) => { s.1 = name.into(); s.2 += w } None => scores.push((id.into(), name.into(), w)) }
    };
    for (i, s) in history.iter().enumerate() { if let Some((id, name)) = credited(s) { credit(id, name, 1.5 - i as f64 / history.len() as f64 * 0.5) } }
    for (i, a) in local.iter().enumerate() { if let Some(id) = &a.id { credit(id, &a.name, (local.len() - i) as f64 * 0.5) } }
    for s in &mut scores { s.2 += affinity.get(&s.0).copied().unwrap_or(0.).max(0.) * 1.5 }
    scores.sort_by(|a, b| b.2.total_cmp(&a.2));
    scores.into_iter().map(|(id, name, _)| ArtistRef { name, id: Some(id) }).collect()
}
fn learn(before: &HashMap<String, f64>, history: &[Song], taste: &Taste) -> HashMap<String, f64> {
    let mut next: HashMap<String, f64> = before.iter().filter(|(k, v)| k.starts_with("UC") && **v > 0.).map(|(k, v)| (k.clone(), v * 0.6)).collect();
    for (i, s) in history.iter().enumerate() {
        if let Some((id, _)) = credited(s).filter(|c| c.0.starts_with("UC")) { *next.entry(id.into()).or_default() += 1.75 - i as f64 / history.len() as f64 * 0.75 }
    }
    for (i, a) in taste.artists.iter().enumerate() {
        let Some(id) = a.id.as_ref().filter(|i| i.starts_with("UC")) else { continue };
        *next.entry(id.clone()).or_default() += (taste.artists.len() - i) as f64 * 0.5 + taste.plays.get(id).copied().unwrap_or(0).min(50) as f64 * 0.2;
    }
    let mut v: Vec<_> = next.into_iter().filter(|x| x.1 > 0.01).collect();
    v.sort_by(|a, b| b.1.total_cmp(&a.1));
    v.truncate(200);
    v.into_iter().collect()
}
fn watch_of(i: &Item) -> Option<Watch> {
    let b = i.browse.as_deref()?;
    Some(Watch { playlist: b.strip_prefix("VL").unwrap_or(b).into(), ..Watch::default() })
}
fn find_mixes(home: &[Shelf]) -> HashMap<&'static str, Item> {
    let is_mix = |i: &Item| i.browse.as_deref().is_some_and(|b| b.strip_prefix("VL").unwrap_or(b).starts_with("RDTMAK"));
    let mut mixes: Vec<Item> = home.iter().flat_map(|s| &s.items).filter(|i| is_mix(i)).cloned().collect();
    if mixes.is_empty() { mixes = yt::mixes().unwrap_or_default().into_iter().filter(is_mix).collect() }
    let mut out = HashMap::new();
    for m in &mixes {
        let t = m.title.to_lowercase();
        if let Some(k) = ["supermix", "discover", "new release"].into_iter().find(|k| t.contains(k)) { out.entry(k).or_insert_with(|| m.clone()); }
    }
    if let (true, Some(m)) = (out.is_empty(), mixes.first()) { out.insert("supermix", m.clone()); }
    out
}
fn photos(cards: &[Card]) -> HashMap<String, String> {
    let mut jobs: Vec<(String, Result<&ArtistPage, String>)> = vec![];
    for c in cards { if !jobs.iter().any(|j| j.0 == c.name) { jobs.push((c.name.clone(), Ok(&c.page))) } }
    for c in cards { for (n, id) in c.related() { if !jobs.iter().any(|j| j.0 == n) { jobs.push((n, Err(id))) } } }
    let mut out = HashMap::new();
    while !jobs.is_empty() {
        let batch: Vec<_> = jobs.drain(..jobs.len().min(4)).collect();
        out.extend(yt::together(batch, |(name, page)| {
            let url = apple::photo(&name, || match page { Ok(p) => apple::titles_of(p), Err(id) => yt::artist(&id).map(|p| apple::titles_of(&p)).unwrap_or_default() })?;
            Some((name, url))
        }).into_iter().flatten());
    }
    out
}
fn latest(cards: &[Card], shown: &HashSet<&String>) -> Option<Pick> {
    let year = |s: &str| re!(r"\b(19|20)\d{2}\b").find_iter(s).last().and_then(|m| m.as_str().parse::<i32>().ok()).unwrap_or(0);
    let mut all: Vec<(&Card, &Item, i32, bool)> = cards.iter().flat_map(|c| {
        c.page.sections.iter().filter_map(|s| s.items.first()).filter(|i| i.browse.as_deref().is_some_and(|b| b.starts_with("MPRE")))
            .map(move |i| (c, i, year(&i.subtitle), re!(r"\b(Single|EP)\b").is_match(&i.subtitle)))
    }).collect();
    all.sort_by_key(|c| std::cmp::Reverse((c.2, c.3)));
    let (c, i, ..) = all.iter().find(|c| !shown.contains(&sign(PickKind::LatestRelease, &c.0.name, &c.1.title))).or(all.first())?;
    Some(Pick { title: i.title.clone(), subtitle: i.subtitle.clone(), artist: Some(c.name.clone()), images: i.thumb.iter().cloned().collect(), browse: i.browse.clone(), ..Pick::new(PickKind::LatestRelease) })
}
fn similar(c: &Card, photos: &HashMap<String, String>) -> Option<Pick> {
    let face = photos.get(&c.name)?;
    let mut images = vec![face.clone()];
    for (n, _) in c.related() { if let Some(p) = photos.get(&n) { if images.len() < 3 && !images.contains(p) { images.push(p.clone()) } } }
    Some(Pick { title: c.name.clone(), artist: Some(c.name.clone()), artist_id: Some(c.id.clone()), images, watch: Some(c.page.radio.clone()?), ..Pick::new(PickKind::ArtistAndSimilar) })
}
fn featured(c: &Card, photos: &HashMap<String, String>) -> Option<Pick> {
    Some(Pick {
        title: c.name.clone(), subtitle: c.page.listeners.clone().or(c.page.subscribers.clone()).unwrap_or_default(), artist: Some(c.name.clone()), artist_id: Some(c.id.clone()),
        images: vec![photos.get(&c.name)?.clone()], watch: Some(c.page.shuffle.clone().or(c.page.radio.clone())?), ..Pick::new(PickKind::FeaturedArtist)
    })
}
pub fn mood_for(hour: u32) -> MoodOf {
    use MoodOf::*;
    let suited: &[MoodOf] = match hour {
        5..=8 => &[Energy, FeelGood, Focus],
        9..=11 => &[Focus, FeelGood, Energy],
        12..=16 => &[FeelGood, Focus, Energy, Relax],
        17..=19 => &[Energy, FeelGood, Relax],
        20..=22 => &[Love, Relax, Heartbreak, FeelGood],
        _ => &[Relax, FeelingBlue, Heartbreak, Love],
    };
    if chance() < 0.7 { any(suited) } else { any(&MoodOf::ALL[..7]) }
}
pub fn region_hints() -> Vec<String> {
    let l = crate::locale::system();
    let words: &[&str] = match l.split(['_', '-']).next_back().unwrap_or("") {
        "IN" => &["bollywood", "indian", "hindi", "punjabi", "desi"],
        "PK" => &["pakistani", "urdu", "punjabi"],
        "KR" => &["k-pop", "korean"],
        "JP" => &["j-pop", "japanese"],
        "BR" => &["brazil", "sertanejo", "funk"],
        "MX" | "ES" | "AR" | "CO" | "CL" | "PE" => &["latin", "latino", "reggaeton"],
        _ => &[],
    };
    words.iter().map(|w| w.to_string()).collect()
}
pub fn mood_station(mood: MoodOf) -> Pick {
    Pick { mood: Some(mood), hints: region_hints(), ..Pick::new(PickKind::Mood) }
}
/// The songs behind a card.
pub fn queue(p: &Pick) -> Res<Vec<Song>> {
    if p.kind == PickKind::Mood { return mood_queue(p) }
    let w = p.watch.as_ref().ok_or("no queue behind this card")?;
    if matches!(p.kind, PickKind::PersonalStation | PickKind::DiscoveryStation) { station(p, w) } else { yt::watch(w) }
}
fn unique(v: impl IntoIterator<Item = Song>) -> Vec<Song> {
    let mut seen = HashSet::new();
    v.into_iter().filter(|s| seen.insert(s.id.clone())).collect()
}
fn station(p: &Pick, w: &Watch) -> Res<Vec<Song>> {
    std::thread::scope(|sc| {
        let mix = sc.spawn(|| yt::watch(w));
        let history = yt::recent_history().unwrap_or_default();
        let mut seeds: Vec<Song> = history.iter().take(40).cloned().collect();
        shuffle(&mut seeds);
        seeds.truncate(3);
        let none = seeds.is_empty();
        let around: Vec<Song> = yt::together(seeds, |s| yt::watch(&Watch { playlist: format!("RDAMVM{}", s.id), video: Some(s.id), params: None }).unwrap_or_default()).concat();
        let mut mix = match mix.join().unwrap() { Ok(m) => m, Err(e) if none => return Err(e), Err(_) => vec![] };
        let discover = p.kind == PickKind::DiscoveryStation;
        let heard: HashSet<&String> = if discover { history.iter().map(|s| &s.id).chain(&p.exclude).collect() } else { HashSet::new() };
        let seed = p.artist.as_ref().filter(|_| discover).map(|a| a.to_lowercase());
        let keep = |s: &Song| !heard.contains(&s.id) && seed.as_ref().is_none_or(|a| !s.artist.to_lowercase().contains(a));
        let mut core: Vec<Song> = mix.iter().filter(|s| keep(s)).cloned().collect();
        shuffle(&mut core);
        core.truncate(30);
        let have: HashSet<String> = core.iter().map(|s| s.id.clone()).collect();
        let mut extra = unique(around.into_iter().filter(|s| keep(s) && !have.contains(&s.id)));
        shuffle(&mut extra);
        extra.truncate(60 - core.len());
        core.extend(extra);
        shuffle(&mut core);
        if core.len() >= 12 { return Ok(core) }
        if mix.is_empty() { return Err("The station came back empty".into()) }
        shuffle(&mut mix);
        Ok(mix)
    })
}
fn mood_queue(p: &Pick) -> Res<Vec<Song>> {
    let mood = p.mood.ok_or("mood card without a mood")?;
    let lists = |s: &Shelf| s.items.iter().filter(|i| i.browse.as_deref().is_some_and(|b| b.starts_with("VL"))).cloned().collect::<Vec<_>>();
    let shelves: Vec<Shelf> = yt::mood(MOOD_PAGE, Some(mood.params()))?.into_iter().filter(|s| !lists(s).is_empty()).collect();
    let score = |s: &Shelf| { let t = s.title.to_lowercase(); 2 * mood.words().iter().filter(|w| t.contains(**w)).count() + p.hints.iter().filter(|h| !h.trim().is_empty() && t.contains(&**h)).count() };
    let best = shelves.iter().map(score).max().ok_or("no playlists for this mood")?;
    let fit: Vec<&Shelf> = shelves.iter().filter(|s| score(s) == best).collect();
    let mut chosen = lists(any(&fit));
    chosen.truncate(6);
    shuffle(&mut chosen);
    chosen.truncate(3);
    let mut songs = unique(yt::together(chosen, |i| {
        let id = i.browse.unwrap();
        yt::playlist_as_audio(&id[2..]).ok().filter(|s| !s.is_empty()).unwrap_or_else(|| yt::songs(&id).map(|p| p.songs).unwrap_or_default())
    }).concat());
    shuffle(&mut songs);
    songs.truncate(60);
    if songs.is_empty() { Err("the mood's playlists were empty".into()) } else { Ok(songs) }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn a(id: &str) -> ArtistRef { ArtistRef { name: id.into(), id: Some(id.into()) } }
    #[test]
    fn those_not_shown_lately_come_first() {
        let ranked = [a("UC1"), a("UC2"), a("UC3"), a("UC4")];
        for _ in 0..50 {
            let got = select(&ranked, 3, &["UC1", "UC2"].into());
            assert!(got.len() == 3 && got.contains(&a("UC3")) && got.contains(&a("UC4")));
        }
    }
    #[test]
    fn affinity_fades_and_learns() {
        let before = [("UC1".to_string(), 10.), ("x".to_string(), 5.)].into();
        let h = [Song { artist: "Two".into(), artist_id: Some("UC2".into()), ..Song::default() }];
        let next = learn(&before, &h, &Taste::default());
        assert_eq!((next["UC1"], next["UC2"], next.len()), (6., 1.75, 2));
        assert_eq!(rank(&h, &[], &next), [ArtistRef { name: "Two".into(), id: Some("UC2".into()) }]);
    }
}
