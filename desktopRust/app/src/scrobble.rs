//! Telling others what plays: Last.fm, ListenBrainz, Resonance, and Discord.
use crate::cfg;
use crate::state::State;
use bcore::discord::{self, Card, Discord};
use bcore::log;
use bcore::model::Song;
use bcore::scrobble::{self, Key, Resonance};
use bcore::text::now_ms;

pub const PROJECT: &str = "https://github.com/kushagrasinghx/BitChord";
pub const BUTTONS: [&str; 2] = ["Listen on YouTube Music", "Visit BitChord"];

#[derive(Default)]
pub struct Told {
    /// The song, whether time passes in it, and how long it is.
    on: Option<(String, bool, i64)>,
    /// When it began, and how much of it was heard before it was last started.
    began: i64,
    heard: i64,
    since: Option<i64>,
    /// Which of the three know that it was heard.
    sent: [bool; 3],
    run: u64,
    /// What Discord shows.
    shown: Option<String>,
    discord: Option<Discord>,
    /// Discord runs on this computer.
    pub local: bool,
}
pub fn lastfm_key() -> Option<Key> {
    let own = Key { key: cfg::text("lastfm_api_key", ""), secret: cfg::text("lastfm_api_secret", "") };
    if own.key.trim().is_empty() || own.secret.trim().is_empty() { Key::built_in() } else { Some(own) }
}
fn lastfm() -> Option<(Key, String)> { let s = cfg::text("lastfm_session_key", ""); if cfg::LASTFM.on() && !s.is_empty() { Some((lastfm_key()?, s)) } else { None } }
fn listenbrainz() -> Option<String> { cfg::get("listenbrainz_token").filter(|t| cfg::LISTENBRAINZ.on() && !t.trim().is_empty()) }
pub fn resonance_kept() -> Resonance { Resonance { server: cfg::text("resonance_server", ""), user: cfg::text("resonance_username", ""), key: cfg::text("resonance_api_key", "") } }
fn resonance() -> Option<Resonance> { Some(resonance_kept()).filter(|r| cfg::RESONANCE.on() && r.ready()) }
fn noted(who: &str, r: bcore::Res<()>) { if let Err(e) = r { log!("{who}: {e}") } }

/// How long a song must be heard before each is told, in the order they are kept. None when it is too short.
fn enough(length: i64) -> [Option<i64>; 3] {
    let most = cfg::num("scrobble_delay_seconds", 180.0) as i64 * 1000;
    let least = cfg::num("scrobble_min_duration", 30.0) as i64 * 1000;
    let last = (length > least).then(|| ((length as f64 * cfg::num("scrobble_delay_percent", 0.5) as f64) as i64).min(most));
    [last, (length > 30_000).then(|| (length / 2).min(240_000)), (length > 0).then(|| length * cfg::num("resonance_threshold_percent", 45.0) as i64 / 100)]
}
impl State {
    /// Notices what plays, and how long for.
    pub fn follow_told(&mut self) {
        let length = (self.player.length() * 1000.0) as i64;
        let now = self.player.heard().map(|s| (s.id.clone(), self.player.playing && !self.player.loading, length));
        if self.told.on == now { return }
        let at = now_ms();
        let t = &mut self.told;
        let new = t.on.as_ref().map(|o| &o.0) != now.as_ref().map(|n| &n.0);
        if let Some(s) = t.since.take() { t.heard += at - s }
        if new { (t.began, t.heard, t.sent) = (at, 0, [false; 3]) }
        let on = now.as_ref().is_some_and(|n| n.1);
        if on { t.since = Some(at) }
        t.on = now;
        t.run += 1;
        let run = t.run;
        if new { self.announce() }
        if on { self.count_heard(run) }
        self.show_presence();
    }
    /// The song that ended begins again.
    pub fn told_again(&mut self) { self.told.on = None }
    fn announce(&self) {
        let Some(song) = self.player.heard().cloned() else { return };
        let (l, b, r) = (lastfm().filter(|_| cfg::LASTFM_NOW.on()), listenbrainz(), resonance());
        if l.is_none() && b.is_none() && r.is_none() { return }
        self.tasks.go(move || {
            let length = song.ms();
            if let Some((k, s)) = l { noted("last.fm", scrobble::lastfm_now(&k, &s, &song, cfg::LASTFM_PRIMARY.on())) }
            if let Some(t) = b { noted("listenbrainz", scrobble::listenbrainz(&t, &song, cfg::LISTENBRAINZ_PRIMARY.on(), length, None)) }
            if let Some(r) = r { noted("resonance", r.now(&song, cfg::RESONANCE_PRIMARY.on(), length)) }
        });
    }
    fn count_heard(&mut self, run: u64) {
        if self.told.run != run { return }
        let (Some((_, true, length)), Some(since), Some(song)) = (self.told.on.clone(), self.told.since, self.player.heard().cloned()) else { return };
        let heard = self.told.heard + now_ms() - since;
        let mut wait = None::<i64>;
        for (i, need) in enough(length).into_iter().enumerate() {
            let Some(need) = need.filter(|_| !self.told.sent[i]) else { continue };
            if heard < need { wait = Some(wait.map_or(need - heard, |w| w.min(need - heard))); continue }
            self.told.sent[i] = true;
            self.tell_heard(i, song.clone(), length, self.told.began / 1000);
        }
        if let Some(w) = wait { self.later(w as u64 + 20, move |st| st.count_heard(run)) }
    }
    fn tell_heard(&self, which: usize, song: Song, length: i64, at: i64) {
        match which {
            0 => if let Some((k, s)) = lastfm().filter(|_| cfg::LASTFM_SCROBBLE.on()) { self.tasks.go(move || noted("last.fm", scrobble::lastfm_heard(&k, &s, &song, cfg::LASTFM_PRIMARY.on(), at))) },
            1 => if let Some(t) = listenbrainz() { self.tasks.go(move || noted("listenbrainz", scrobble::listenbrainz(&t, &song, cfg::LISTENBRAINZ_PRIMARY.on(), length, Some(at)))) },
            _ => if let Some(r) = resonance() { self.tasks.go(move || noted("resonance", r.heard(&song, cfg::RESONANCE_PRIMARY.on(), length, at))) },
        }
    }

    // ---- Discord ----

    fn discord(&mut self) -> &Discord {
        let tasks = self.tasks.clone();
        self.told.discord.get_or_insert_with(|| Discord::new(move |here| tasks.send(move |st| st.told.local = here)))
    }
    /// Whether what plays can be shown on Discord.
    pub fn discord_connected(&self) -> bool { self.told.local || !cfg::text("discord_token", "").is_empty() }
    pub fn look_for_discord(&mut self) { self.discord().look() }
    pub fn show_presence(&mut self) {
        let playing = self.told.on.as_ref().is_some_and(|o| o.1);
        let song = self.player.heard().cloned().filter(|_| playing && cfg::DISCORD.on());
        let Some(song) = song else {
            if self.told.shown.take().is_some() { self.discord().clear() }
            return;
        };
        let speed = self.player.sound.speed().max(0.01);
        let (at, length) = (self.player.at() * 1000.0, self.player.length() * 1000.0);
        let quality = quality_line(self).filter(|_| cfg::DISCORD_QUALITY.on());
        let key = format!("{}|{length:.0}|{speed}|{quality:?}|{}|{:?}", song.id, self.player.sound.seeks, card_settings());
        if self.told.shown.as_ref() == Some(&key) { return }
        self.told.shown = Some(key);
        let now = now_ms();
        let some = |k: &str| cfg::get(k).filter(|t| !t.trim().is_empty());
        let card = Card {
            name: some("discord_activity_name"), kind: match cfg::text("discord_activity_type", "listening").as_str() { "playing" => 0, "watching" => 3, "competing" => 5, _ => 2 },
            title: if (speed - 1.0).abs() > 0.001 { format!("{} [{speed:.2}x]", song.title) } else { song.title.clone() },
            artist: song.artist.clone(), link: watch(&song), art: Some(song.art(480)).filter(|a| a.starts_with("http")), quality, from: now - (at / speed) as i64, until: now + ((length - at).max(0.0) / speed) as i64,
            lead_song: cfg::DISCORD_DETAILS.on(), status: cfg::text("discord_status", "online"),
            buttons: [&cfg::DISCORD_BUTTON_1, &cfg::DISCORD_BUTTON_2].into_iter().enumerate().filter(|(_, f)| f.on()).map(|(i, _)| (button(i, Some(&song)), if i == 0 { watch(&song) } else { PROJECT.into() })).collect(),
        };
        let token = cfg::text("discord_token", "");
        self.discord().show(card, &token);
    }
    pub fn discord_enable(&mut self, on: bool) { cfg::DISCORD.set(on); self.show_presence() }
    pub fn discord_sign_out(&mut self) {
        cfg::DISCORD.set(false);
        for k in ["discord_token", "discord_username", "discord_handle", "discord_avatar"] { cfg::remove(k) }
        self.show_presence();
    }
    pub fn discord_signed_in(&mut self, token: &str, u: discord::User) {
        keep_user(&u);
        cfg::set("discord_token", token);
        self.discord_enable(true);
    }
}
pub fn keep_user(u: &discord::User) {
    cfg::set("discord_username", &u.name);
    cfg::set("discord_handle", &u.username);
    cfg::set("discord_avatar", u.avatar.as_deref().unwrap_or(""));
}
fn card_settings() -> [Option<String>; 9] {
    ["discord_activity_name", "discord_activity_type", "discord_status", "discord_use_details", "discord_button_1_text", "discord_button_1_visible", "discord_button_2_text", "discord_button_2_visible", "discord_token"].map(cfg::get)
}
pub fn watch(s: &Song) -> String { format!("https://music.youtube.com/watch?v={}", s.id) }
/// What a button of the card says, for a song or in general.
pub fn button(i: usize, song: Option<&Song>) -> String {
    let own = cfg::text(["discord_button_1_text", "discord_button_2_text"][i], "");
    let text = if own.is_empty() { BUTTONS[i].to_string() } else { own };
    let Some(s) = song else { return text };
    let out = text.replace("{song_name}", &s.title).replace("{artist_name}", &s.artist).replace("{album_name}", s.album.as_deref().unwrap_or(""));
    // Discord takes no more than this, and nothing empty.
    let out: String = out.trim().chars().take(32).collect();
    if out.is_empty() { BUTTONS[i].into() } else { out }
}
/// How good the sound is, when it is worth telling.
pub fn quality_line(st: &State) -> Option<String> {
    let f = st.player.sound.format.as_ref()?;
    let mut parts = vec![if f.atmos() { "◗◖ Dolby Atmos".to_string() } else if f.hi_res() { "Hi-Res Lossless".into() } else if f.lossless() { "Lossless".into() } else { return None }];
    parts.extend(f.name());
    if let Some(k) = f.kbps.filter(|k| *k > 0) { parts.push(format!("{k} kbps")) }
    if let Some(b) = f.bits.filter(|b| *b > 0) { parts.push(format!("{b}-bit")) }
    if let Some(h) = f.rate.filter(|h| *h > 0) { parts.push(if h >= 1_000_000 { format!("{} MHz", h as f64 / 1e6) } else { format!("{:.1} kHz", h as f32 / 1000.0).replace(".0 ", " ") }) }
    if let Some(n) = f.channels.filter(|n| *n > 0) { parts.push(match n { 1 => "Mono".into(), 2 => "Stereo".into(), n => format!("{n} ch") }) }
    Some(parts.join(" · ").chars().take(128).collect::<String>().trim_end().into())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_song_counts_once_enough_was_heard() {
        assert_eq!(enough(200_000), [Some(100_000), Some(100_000), Some(90_000)]);
        assert_eq!(enough(1_000_000), [Some(180_000), Some(240_000), Some(450_000)]);
        assert_eq!(enough(20_000), [None, None, Some(9_000)]);
        assert_eq!(enough(0), [None, None, None]);
        assert_eq!(button(0, Some(&Song::default())), BUTTONS[0]);
    }
}
