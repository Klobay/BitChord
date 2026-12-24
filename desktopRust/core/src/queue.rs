//! What plays and what comes after: what was chosen, what was added by hand, and what is suggested after them.
use crate::model::{Song, SourceType, Tier};
use crate::text::{random_name, re, shuffle};
use std::collections::{HashMap, HashSet, VecDeque};

pub const HISTORY: usize = 25;
pub const SUGGESTED: usize = 10;

#[derive(Clone, Default, PartialEq, Debug)]
pub struct Queue { pub songs: Vec<Song>, pub index: usize }

/// Gives a song a place in the queue, and a name of its own there.
pub fn entry(s: Song, tier: Tier) -> Song {
    let id = s.entry_id.clone().unwrap_or_else(|| random_name(24, "0123456789abcdefghijklmnopqrstuvwxyz"));
    Song { tier, entry_id: Some(id), ..s }
}
fn sourced(s: Song) -> Song {
    Song { source: s.source.clone().or_else(|| Some(s.title.clone())), source_type: s.source_type.or(Some(SourceType::Queue)), ..s }
}
pub fn key(s: &Song) -> String { s.entry_id.clone().unwrap_or_else(|| s.id.clone()) }
/// Shuffled, and never in the order it was.
fn mixed(v: Vec<usize>) -> Vec<usize> {
    let mut m = v.clone();
    shuffle(&mut m);
    if m.len() > 1 && m == v { m.rotate_left(1) }
    m
}
impl Queue {
    pub fn current(&self) -> Option<&Song> { self.songs.get(self.index) }
    pub fn has_next(&self) -> bool { self.index + 1 < self.songs.len() }
    pub fn upcoming(&self) -> &[Song] { self.songs.get(self.index + 1..).unwrap_or(&[]) }
    fn by_hand(&self) -> Vec<Song> { if self.current().is_none() { vec![] } else { self.upcoming().iter().filter(|s| s.tier == Tier::User).cloned().collect() } }
    fn of_tier(&self, r: std::ops::Range<usize>, t: Tier) -> impl Iterator<Item = usize> + '_ { r.filter(move |i| self.songs[*i].tier == t) }

    /// A list was played from one of its songs. What was added by hand comes right after it.
    pub fn context(&self, songs: Vec<Song>, at: usize) -> Queue {
        if songs.is_empty() { return Queue::default() }
        let index = at.min(songs.len() - 1);
        let mut all: Vec<Song> = songs.into_iter().map(|s| entry(sourced(s), Tier::Context)).collect();
        let after = all.split_off(index + 1);
        all.extend(self.by_hand());
        all.extend(after);
        Queue { songs: all, index }
    }
    /// One song was played by itself.
    pub fn one(&self, song: Song) -> Queue {
        Queue { songs: std::iter::once(entry(sourced(song), Tier::Context)).chain(self.by_hand()).collect(), index: 0 }
    }
    /// The song at the index first, the rest after it in any order.
    pub fn shuffled_start(&self) -> Queue {
        let Some(c) = self.current().cloned() else { return Queue::default() };
        let rest: Vec<Song> = self.songs.iter().enumerate().filter(|(i, _)| *i != self.index).map(|(_, s)| s.clone()).collect();
        let of = |t: Tier| rest.iter().filter(|s| s.tier == t).cloned().collect::<Vec<_>>();
        let (mut b, mut d) = (of(Tier::Context), of(Tier::Autoplay));
        shuffle(&mut b);
        shuffle(&mut d);
        Queue { songs: [vec![c], of(Tier::User), b, d].concat(), index: 0 }
    }
    pub fn shuffled_ahead(&self) -> Queue {
        let (from, n) = (self.index + 1, self.songs.len());
        if from >= n { return self.clone() }
        let mut order: Vec<usize> = (0..from).chain(self.of_tier(from..n, Tier::User)).collect();
        order.extend(mixed(self.of_tier(from..n, Tier::Context).collect()));
        order.extend(mixed(self.of_tier(from..n, Tier::Autoplay).collect()));
        Queue { songs: order.iter().map(|i| self.songs[*i].clone()).collect(), index: self.index }
    }
    pub fn keys(&self) -> Vec<String> { self.songs.iter().map(key).collect() }
    /// Puts what is ahead back in the order it had. Songs that weren't there then go last.
    pub fn in_order_of(&self, was: &[String]) -> Queue {
        let (from, n) = (self.index + 1, self.songs.len());
        if from >= n { return self.clone() }
        let mut at: HashMap<String, VecDeque<usize>> = HashMap::new();
        for i in from..n { at.entry(key(&self.songs[i])).or_default().push_back(i) }
        let mut order: Vec<usize> = was.iter().filter_map(|k| at.get_mut(k)?.pop_front()).collect();
        let placed: HashSet<usize> = order.iter().copied().collect();
        order.extend((from..n).filter(|i| !placed.contains(i)));
        order.sort_by_key(|i| match self.songs[*i].tier { Tier::User => 0, Tier::Context => 1, Tier::Autoplay => 2 });
        Queue { songs: (0..from).chain(order).map(|i| self.songs[i].clone()).collect(), index: self.index }
    }
    pub fn jump(&self, to: usize) -> Queue {
        let n = self.songs.len();
        if to >= n { return self.clone() }
        if to <= self.index { return Queue { index: to, ..self.clone() }.settled() }
        let (now, tier) = (self.index, self.songs[to].tier);
        let mut order: Vec<usize> = (0..=now).collect();
        let target;
        match tier {
            // Songs passed over in the same list stay behind; what was added by hand doesn't get lost.
            Tier::Context => {
                if self.of_tier(now + 1..to, Tier::User).next().is_none() { return Queue { index: to, ..self.clone() }.settled() }
                order.extend(self.of_tier(now + 1..to, Tier::Context));
                target = order.len();
                order.push(to);
                order.extend(self.of_tier(now + 1..to, Tier::User));
                for t in [Tier::User, Tier::Context, Tier::Autoplay] { order.extend(self.of_tier(to + 1..n, t)) }
            }
            Tier::User => {
                target = order.len();
                order.push(to);
                order.extend(self.of_tier(to + 1..n, Tier::User));
                order.extend(self.of_tier(now + 1..n, Tier::Context));
                order.extend(self.of_tier(now + 1..n, Tier::Autoplay));
            }
            Tier::Autoplay => {
                target = order.len();
                order.push(to);
                order.extend(self.of_tier(now + 1..n, Tier::User));
                order.extend(self.of_tier(to + 1..n, Tier::Autoplay));
            }
        }
        // As in the phone app, what was passed over isn't kept behind.
        let mut songs: Vec<Song> = (0..=now).chain(order[target..].iter().copied()).map(|i| self.songs[i].clone()).collect();
        if tier == Tier::Autoplay { let s = songs[now + 1].clone(); songs[now + 1] = entry(sourced(s), Tier::Context) }
        Queue { songs, index: now + 1 }.settled()
    }
    pub fn next(&self) -> Queue { if self.has_next() { Queue { index: self.index + 1, ..self.clone() }.settled() } else { self.clone() } }
    pub fn previous(&self) -> Queue { Queue { index: self.index.saturating_sub(1), ..self.clone() } }
    pub fn first(&self) -> Queue { Queue { index: 0, ..self.clone() } }
    /// What plays after this one.
    pub fn following(&self, repeat_all: bool) -> Option<&Song> { self.songs.get(self.index + 1).or_else(|| self.songs.first().filter(|_| repeat_all)) }
    /// The next song began by itself.
    pub fn handed_to(&self, k: &str) -> Queue {
        let is = |s: Option<&Song>| s.is_some_and(|s| key(s) == k);
        if is(self.songs.get(self.index + 1)) { return self.next() }
        if is(self.current()) { return self.clone() }
        if !self.has_next() && is(self.songs.first()) { return self.first().settled() }
        match (self.index + 1..self.songs.len()).find(|i| key(&self.songs[*i]) == k) { Some(index) => Queue { index, ..self.clone() }.settled(), None => self.clone() }
    }
    pub fn add(&self, song: Song, next: bool) -> Queue {
        let start = (self.index + 1).min(self.songs.len());
        let at = if next { start } else { (start..self.songs.len()).find(|i| self.songs[*i].tier != Tier::User).unwrap_or(self.songs.len()) };
        let mut q = self.clone();
        q.songs.insert(at, entry(song, Tier::User));
        q
    }
    pub fn append(&self, more: Vec<Song>) -> Queue { Queue { songs: self.songs.iter().cloned().chain(more.into_iter().map(|s| { let t = s.tier; entry(s, t) })).collect(), index: self.index } }
    pub fn remove(&self, at: usize) -> Queue {
        let mut q = self.clone();
        if at >= q.songs.len() || at == q.index { return q }
        q.songs.remove(at);
        if at < q.index { q.index -= 1 }
        q
    }
    pub fn shift(&self, from: usize, to: usize) -> Queue {
        let mut q = self.clone();
        if from >= q.songs.len() || to >= q.songs.len() || from == to { return q }
        let s = q.songs.remove(from);
        q.songs.insert(to, s);
        q.index = if q.index == from { to } else if from < q.index && q.index <= to { q.index - 1 } else if to <= q.index && q.index < from { q.index + 1 } else { q.index };
        q
    }
    fn without(&self, tier: Tier) -> Queue {
        let from = self.index + 1;
        Queue { songs: self.songs.iter().enumerate().filter(|(i, s)| *i < from || s.tier != tier).map(|(_, s)| s.clone()).collect(), index: self.index }
    }
    pub fn without_suggestions(&self) -> Queue { self.without(Tier::Autoplay) }
    pub fn without_added(&self) -> Queue { self.without(Tier::User) }
    /// Songs added by hand are gone once played, and only so many played ones are kept.
    fn settled(mut self) -> Queue {
        if self.index > 0 && self.current().is_some_and(|s| s.tier == Tier::Context) {
            let at = self.index;
            let mut i = 0;
            self.songs.retain(|s| { i += 1; i > at || s.tier != Tier::User });
            self.index = self.current_after(at, i);
        }
        self.trimmed()
    }
    fn current_after(&self, at: usize, was: usize) -> usize { at - (was - self.songs.len()) }
    pub fn trimmed(mut self) -> Queue {
        let extra = self.index.saturating_sub(HISTORY);
        self.songs.drain(..extra);
        self.index -= extra;
        self
    }
    /// Songs kept as they are here, where they are, in the order and the parts of the queue a party has them in.
    fn adopted(&self, wanted: Vec<Song>) -> Vec<Song> {
        let mut here: HashMap<&str, VecDeque<&Song>> = HashMap::new();
        for s in &self.songs { here.entry(&s.id).or_default().push_back(s) }
        wanted.into_iter().map(|w| { let t = w.tier; entry(here.get_mut(w.id.as_str()).and_then(|q| q.pop_front()).cloned().unwrap_or(w), t) }).collect()
    }
    /// A party's running order, standing on one of its songs.
    pub fn party(&self, songs: Vec<Song>, index: usize) -> Queue { Queue { index: index.min(songs.len().saturating_sub(1)), songs: self.adopted(songs) }.trimmed() }
    /// The same with what a party plays next, unless that is there already.
    pub fn party_ahead(&self, wanted: Vec<Song>) -> Option<Queue> {
        self.current()?;
        let ahead = self.upcoming();
        if ahead.len() == wanted.len() && ahead.iter().zip(&wanted).all(|(a, w)| a.id == w.id && a.tier == w.tier) { return None }
        let ahead = Queue { songs: ahead.to_vec(), index: 0 }.adopted(wanted);
        Some(Queue { songs: self.songs[..=self.index].iter().cloned().chain(ahead).collect(), index: self.index })
    }
    /// A song chosen while in a party: only what its people added stays after it.
    pub fn party_pick(&self, song: Song, ahead: Vec<Song>) -> Queue {
        let ahead = ahead.into_iter().filter(|s| s.tier != Tier::Autoplay).map(|s| Song { tier: Tier::User, ..s }).collect();
        let ahead = Queue { songs: self.upcoming().to_vec(), index: 0 }.adopted(ahead);
        Queue { songs: std::iter::once(entry(sourced(song), Tier::Context)).chain(ahead).collect(), index: 0 }
    }
    pub fn restored(songs: Vec<Song>, index: usize) -> Queue { if songs.is_empty() { Queue::default() } else { Queue { index: index.min(songs.len() - 1), songs }.trimmed() } }
}

// ---- What to suggest ----

/// Songs from `offered` that aren't there yet, without letting one artist take over.
pub fn extend(have: &[Song], offered: &[Song], limit: usize) -> Vec<Song> {
    let seeds = have.last().map(|s| artist_set(&s.artist)).unwrap_or_default();
    let mut taken: Vec<&Song> = have.iter().collect();
    let mut per: HashMap<String, usize> = HashMap::new();
    let mut out: Vec<Song> = vec![];
    let only_videos = offered.iter().all(|s| s.is_video);
    for c in offered.iter().filter(|s| only_videos || !s.is_video) {
        if out.len() >= limit { break }
        if taken.iter().any(|t| same_recording(t, c)) { continue }
        let artists = artist_set(&c.artist);
        if let Some(k) = artists.iter().min() {
            let n = per.entry(k.clone()).or_default();
            if *n >= if artists.iter().any(|a| seeds.contains(a)) { 4 } else { 2 } { continue }
            *n += 1;
        }
        taken.push(c);
        out.push(c.clone());
    }
    out
}
pub fn same_recording(a: &Song, b: &Song) -> bool {
    if a.id == b.id { return true }
    let t = plain_title(&a.title);
    if t.is_empty() || t != plain_title(&b.title) { return false }
    let (l, r) = (artist_set(&a.artist), artist_set(&b.artist));
    l.is_empty() || r.is_empty() || l.iter().any(|x| r.contains(x))
}
fn words(s: &str) -> String { s.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ") }
pub fn plain_title(raw: &str) -> String {
    let t = raw.to_lowercase();
    let t = t.split(" | ").next().unwrap_or("");
    words(&re!(r"(?i)\((?:official|lyric|lyrics|lyrical|audio|video|visuali[sz]er|full song|hd|4k)[^)]*\)|\(from[^)]*\)|\[[^\]]*\]|\b(?:official (?:video|audio|music video)|lyrical video|full video|4k video)\b").replace_all(t, " "))
}
pub fn artist_set(raw: &str) -> HashSet<String> {
    let a = raw.to_lowercase();
    let a = re!(r"\s*-\s*topic\b").replace_all(&a, " ");
    re!(r",|&|·|•|;| feat| ft\.| ft | x | with ").split(&a).map(words).filter(|w| !w.is_empty()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    fn s(id: &str, tier: Tier) -> Song { Song { id: id.into(), title: id.into(), artist: format!("by {id}"), entry_id: Some(id.into()), tier, ..Default::default() } }
    fn q(list: &str, index: usize) -> Queue {
        Queue { index, songs: list.split(' ').map(|w| s(w, match &w[..1] { "u" => Tier::User, "a" => Tier::Autoplay, _ => Tier::Context })).collect() }
    }
    fn is(q: &Queue) -> String { q.songs.iter().enumerate().map(|(i, s)| if i == q.index { format!("[{}]", s.id) } else { s.id.clone() }).collect::<Vec<_>>().join(" ") }
    #[test]
    fn playing_a_list_keeps_what_was_added_by_hand() {
        let had = q("c1 u1 c2 u2", 0);
        assert_eq!(is(&had.context(vec![s("x1", Tier::Context), s("x2", Tier::Context), s("x3", Tier::Context)], 1)), "x1 [x2] u1 u2 x3");
        assert_eq!(is(&had.one(s("y", Tier::Context))), "[y] u1 u2");
    }
    #[test]
    fn jumping_ahead() {
        assert_eq!(is(&q("c1 c2 c3", 0).jump(2)), "c1 c2 [c3]");
        assert_eq!(is(&q("c1 u1 c2 c3 u2 c4 a1", 0).jump(3)), "c1 [c3] u1 u2 c4 a1");
        assert_eq!(is(&q("c1 u1 u2 u3 c2 a1", 0).jump(2)), "c1 [u2] u3 c2 a1");
        let j = q("c1 u1 c2 a1 a2 a3", 0).jump(4);
        assert_eq!((is(&j).as_str(), j.current().unwrap().tier), ("c1 [a2] u1 a3", Tier::Context));
        assert_eq!(is(&q("c1 u1 [c2] c3".replace(['[', ']'], "").as_str(), 1).next()), "c1 [c2] c3");
    }
    #[test]
    fn adding_moving_and_removing() {
        assert_eq!(is(&q("c1 u1 u2 c2", 0).add(s("u3", Tier::Context), false)), "[c1] u1 u2 u3 c2");
        assert_eq!(is(&q("c1 u1 u2 c2", 0).add(s("u3", Tier::Context), true)), "[c1] u3 u1 u2 c2");
        assert_eq!(is(&q("a b c d", 1).shift(0, 3)), "[b] c d a");
        assert_eq!(is(&q("a b c d", 1).shift(1, 3)), "a c d [b]");
        assert_eq!(is(&q("a b c d", 2).remove(0)), "b [c] d");
        assert_eq!(is(&q("c1 u1 a1 a2", 0).without_suggestions()), "[c1] u1");
    }
    #[test]
    fn shuffling_and_back() {
        let had = q("c0 c1 u1 c2 c3 c4 a1", 1);
        let keys = had.keys();
        let mixed = had.shuffled_ahead();
        assert_eq!((mixed.songs[2].id.as_str(), mixed.songs[6].id.as_str(), mixed.index), ("u1", "a1", 1));
        assert_ne!(is(&mixed), is(&had));
        assert_eq!(is(&mixed.in_order_of(&keys)), is(&had));
        assert_eq!(had.shuffled_start().songs[0].id, "c1");
    }
    #[test]
    fn following_a_party() {
        let of = |id: &str, tier| Song { entry_id: None, ..s(id, tier) };
        let mut mine = q("a b c", 0);
        mine.songs[2].title = "the one from here".into();
        let same = vec![of("b", mine.songs[1].tier), of("c", mine.songs[2].tier)];
        assert!(mine.party_ahead(same).is_none());
        let next = mine.party_ahead(vec![of("c", Tier::User), of("x", Tier::Autoplay)]).unwrap();
        assert_eq!(is(&next), "[a] c x");
        assert_eq!((next.songs[1].title.as_str(), next.songs[1].tier, next.songs[2].tier), ("the one from here", Tier::User, Tier::Autoplay));
        assert_ne!(next.songs[2].entry_id, None);
        assert!(Queue::default().party_ahead(vec![of("x", Tier::User)]).is_none());
        // The same song twice stays two songs.
        let twice = mine.party(vec![of("b", Tier::Context), of("b", Tier::Context)], 9);
        assert_eq!(is(&twice), "b [b]");
        assert_ne!(twice.songs[0].entry_id, twice.songs[1].entry_id);
        assert_eq!(is(&mine.party(vec![], 0)), "");
    }
    #[test]
    fn choosing_a_song_in_a_party() {
        let picked = q("a b", 0).party_pick(s("n", Tier::Autoplay), vec![s("b", Tier::User), s("c", Tier::Autoplay), s("d", Tier::Context)]);
        assert_eq!(is(&picked), "[n] b d");
        assert!(picked.songs[0].tier == Tier::Context && picked.songs[1..].iter().all(|s| s.tier == Tier::User));
    }
    #[test]
    fn suggestions_are_varied() {
        let by = |id: &str, t: &str, a: &str| Song { id: id.into(), title: t.into(), artist: a.into(), ..Default::default() };
        let have = [by("1", "Hello", "Adele")];
        let more = [by("2", "Hello (Official Video)", "Adele - Topic"), by("3", "One", "B"), by("4", "Two", "B & C"), by("5", "Three", "B"), by("6", "Skyfall", "Adele")];
        assert_eq!(extend(&have, &more, 10).iter().map(|s| s.id.as_str()).collect::<Vec<_>>(), ["3", "4", "6"]);
    }
}
