//! The pages of Settings about who is signed in where.
use crate::accounts;
use crate::asks::{Ask, DISCORD_ACTIVITIES, DISCORD_STATUSES};
use crate::cfg::{self, Flag};
use crate::icons::*;
use crate::now::open_link;
use crate::parts::*;
use crate::scrobble;
use crate::settings::{self, *};
use crate::state::*;
use crate::strings::*;
use bcore::model::{clock, CARD_ART};
use kit::*;

/// A setting that is a number: how it is shown, where it is between, and in how many steps.
fn number(name: Str, about: Str, key: &str, usual: f32, (from, to, steps): (f32, f32, u32), shown: impl Fn(f32) -> String, set: fn(f32)) -> Row {
    let v = cfg::num(key, usual).clamp(from, to);
    Row::new(&SF_TUNE, tr(name)).about(tr(about)).slide(shown(v), v, from, to, steps, set)
}
fn flag(icon: &'static Icon, name: Str, about: Str, f: &'static Flag) -> Row { Row::new(icon, tr(name)).about(tr(about)).flag(f) }
fn all(rows: Vec<Row>) -> Vec<(bool, Row)> { rows.into_iter().map(|r| (true, r)).collect() }
fn has(key: &str) -> bool { !cfg::text(key, "").is_empty() }

pub fn accounts(st: &mut State, ui: &mut Ui, list: &Var<ListState>) {
    let (top, bottom) = st.edges();
    ui.list(m().fill(), list, col().pad(top, bottom), |ui, l| {
        l.item(ui, "title", |ui| settings::page_title(ui, tr(s::ACCOUNT_INTEGRATIONS)));
        l.item(ui, "account", |ui| { let g = youtube(st); group(st, ui, all(g), None, 0.0, st.signed_in().then(|| tr(s::ACCOUNT_PROFILES_HELP))) });
        l.item(ui, "spotify", |ui| {
            let on = has("spotify_sp_dc");
            let mut g = vec![Row::new(&IC_SPOTIFY, tr(s::SPOTIFY)).about(tr(if on { s::CONNECTED } else { s::TAP_TO_CONNECT })).go(|st, _| st.import_spotify())];
            if on { g.push(Row::danger(tr(s::SPOTIFY_DISCONNECT), |_, _| cfg::remove("spotify_sp_dc"))) }
            group(st, ui, all(g), Some(tr(s::SPOTIFY)), 0.0, Some(tr(s::SPOTIFY_CONNECT_SUBTITLE)))
        });
        l.item(ui, "discord", |ui| {
            let name = cfg::text("discord_handle", "");
            let about = if !has("discord_token") { tr(s::TAP_TO_CONNECT).into() } else if !cfg::DISCORD.on() { tr(s::CONNECTED_PRESENCE_OFF).into() } else if !name.is_empty() { trf(s::SHARING_AS, &[&name]) } else { tr(s::SHARING_LISTENS).into() };
            group(st, ui, all(vec![Row::new(&IC_DISCORD, tr(s::DISCORD)).about(about).open(Set::Discord)]), Some(tr(s::RICH_PRESENCE)), 0.0, Some(tr(s::RICH_PRESENCE_FOOTER)))
        });
        l.item(ui, "scrobbling", |ui| { let g = scrobbling(); group(st, ui, all(g), Some(tr(s::SCROBBLING)), 0.0, Some(tr(s::SCROBBLING_FOOTER))) });
        if cfg::LASTFM.on() && has("lastfm_session_key") {
            l.item(ui, "timing", |ui| {
                let g = vec![
                    number(s::MIN_SONG_DURATION, s::MIN_SONG_DURATION_SUBTITLE, "scrobble_min_duration", 30.0, (15.0, 120.0, 20), |v| format!("{v:.0}s"), |v| cfg::set("scrobble_min_duration", &format!("{v:.0}"))),
                    number(s::SCROBBLE_DELAY, s::SCROBBLE_DELAY_SUBTITLE, "scrobble_delay_percent", 0.5, (0.1, 1.0, 8), |v| format!("{:.0}%", v * 100.0), |v| cfg::set("scrobble_delay_percent", &format!("{v:.3}"))),
                    number(s::MAX_DELAY, s::MAX_DELAY_SUBTITLE, "scrobble_delay_seconds", 180.0, (30.0, 300.0, 26), |v| format!("{v:.0}s"), |v| cfg::set("scrobble_delay_seconds", &format!("{v:.0}"))),
                ];
                group(st, ui, all(g), Some(tr(s::SCROBBLE_TIMING)), 0.0, None)
            });
        }
        l.item(ui, "end", |ui| ui.gap_h(24.0));
    });
}
fn youtube(st: &State) -> Vec<Row> {
    let on = st.signed_in();
    let a = st.account.as_ref().filter(|_| on);
    let who = Row { photo: a.and_then(|a| a.thumb.clone()), shaped: Shaped::Card, ..Row::new(&SF_PERSON, a.map(|a| a.name.clone()).unwrap_or_else(|| tr(if on { s::SIGNED_IN } else { s::NOT_SIGNED_IN }).into())) }
        .about(a.map(|a| a.email.clone()).filter(|e| !e.trim().is_empty()).unwrap_or_else(|| tr(if on { s::YOUTUBE_MUSIC_ACCOUNT } else { s::TAP_TO_SIGN_IN_GOOGLE }).into()));
    if !on { return vec![who.go(|st, _| st.sign_in())] }
    let mut who = who.go(|st, _| st.open_accounts());
    who.end = End::None;
    let active = accounts::active();
    let channel = active.as_ref().filter(|(a, _)| a.profiles.len() > 1).map(|(_, p)| p.name.clone()).unwrap_or_else(|| tr(s::DEFAULT_YOUTUBE_PROFILE).into());
    vec![
        who,
        Row { far: true, ..Row::new(&SF_SWITCH_ACCOUNT, tr(s::LISTEN_AS)).about(channel).go(|st, _| st.open_accounts()) },
        flag(&SF_AUTO_AWESOME, s::YOUTUBE_PREMIUM_AUDIO, s::YOUTUBE_PREMIUM_AUDIO_SUBTITLE, &cfg::PREMIUM_AUDIO),
        Row::danger(tr(s::SIGN_OUT), move |st, _| if let Some((a, _)) = active { st.sign_out(&a.account_id) }),
    ]
}
fn scrobbling() -> Vec<Row> {
    let mut g = vec![];
    let ready = has("listenbrainz_token");
    let on = ready && cfg::LISTENBRAINZ.on();
    g.push(Row::new(&SF_CLOUD, "ListenBrainz").about(tr(if on { s::CONNECTED } else { s::ENTER_TOKEN_TO_ENABLE })).go(|st, _| st.ask(Ask::ListenBrainz))
        .also(on, move |st, _| if !on && !ready { st.ask(Ask::ListenBrainz) } else { cfg::LISTENBRAINZ.set(!on) }));
    if on { g.push(flag(&SF_GRAPHIC_EQ, s::SCROBBLE_PRIMARY_ARTIST_ONLY, s::SCROBBLE_PRIMARY_ARTIST_ONLY_SUBTITLE, &cfg::LISTENBRAINZ_PRIMARY)) }

    let known = has("lastfm_session_key");
    let on = known && cfg::LASTFM.on();
    let name = cfg::text("lastfm_username", "");
    g.push(Row::new(&SF_HISTORY, "Last.fm").about(if known && !name.is_empty() { trf(s::SIGNED_IN_AS, &[&name]) } else { tr(s::TAP_TO_SIGN_IN).into() }).go(move |st, _| {
        if !known { return st.ask(Ask::Lastfm) }
        for k in ["lastfm_session_key", "lastfm_username"] { cfg::remove(k) }
        for f in [&cfg::LASTFM, &cfg::LASTFM_SCROBBLE, &cfg::LASTFM_NOW] { f.set(false) }
    }).also(on, move |st, _| if !on && !known { st.ask(Ask::Lastfm) } else { cfg::LASTFM.set(!on) }));
    if on {
        g.push(flag(&SF_GRAPHIC_EQ, s::SCROBBLE_TRACKS, s::SCROBBLE_TRACKS_SUBTITLE, &cfg::LASTFM_SCROBBLE));
        g.push(flag(&SF_GRAPHIC_EQ, s::SCROBBLE_PRIMARY_ARTIST_ONLY, s::SCROBBLE_PRIMARY_ARTIST_ONLY_SUBTITLE, &cfg::LASTFM_PRIMARY));
        g.push(flag(&SF_GRAPHIC_EQ, s::NOW_PLAYING, s::LASTFM_NOW_PLAYING_SUBTITLE, &cfg::LASTFM_NOW));
    }

    let r = scrobble::resonance_kept();
    let known = r.ready();
    let on = known && cfg::RESONANCE.on();
    g.push(Row::new(&SF_CLOUD, tr(s::RESONANCE)).about(if known { trf(s::SIGNED_IN_AS, &[&r.user]) } else { tr(s::RESONANCE_ENTER_DETAILS).into() }).go(move |st, _| {
        if !known { return st.ask(Ask::Resonance) }
        for k in ["resonance_server", "resonance_username", "resonance_api_key"] { cfg::remove(k) }
        cfg::RESONANCE.set(false);
    }).also(on, move |st, _| if !on && !known { st.ask(Ask::Resonance) } else { cfg::RESONANCE.set(!on) }));
    if on {
        g.push(flag(&SF_GRAPHIC_EQ, s::SCROBBLE_PRIMARY_ARTIST_ONLY, s::SCROBBLE_PRIMARY_ARTIST_ONLY_SUBTITLE, &cfg::RESONANCE_PRIMARY));
        g.push(number(s::RESONANCE_THRESHOLD, s::RESONANCE_THRESHOLD_SUBTITLE, "resonance_threshold_percent", 45.0, (10.0, 100.0, 17), |v| format!("{v:.0}%"), |v| cfg::set("resonance_threshold_percent", &format!("{v:.0}"))));
    }
    g
}

// ---- Discord ----

pub fn discord(st: &mut State, ui: &mut Ui, list: &Var<ListState>) {
    // Who the token is may have changed since the page was last seen.
    let seen = ui.remember(|| false);
    if !seen.get() {
        seen.set(true);
        st.look_for_discord();
        let token = cfg::text("discord_token", "");
        if !token.is_empty() { st.tasks.run(move || (bcore::discord::user(&token), token), |_, (u, token)| if let (Ok(u), true) = (u, cfg::is("discord_token", &token)) { scrobble::keep_user(&u) }) }
    }
    let signed = has("discord_token");
    let connected = st.discord_connected();
    let on = connected && cfg::DISCORD.on();
    let (top, bottom) = st.edges();
    ui.list(m().fill(), list, col().pad(top, bottom), |ui, l| {
        l.item(ui, "title", |ui| settings::page_title(ui, tr(s::DISCORD)));
        l.item(ui, "account", |ui| who(st, ui, connected));
        if !connected {
            l.item(ui, "token", |ui| group(st, ui, all(vec![Row::new(&SF_KEY, tr(s::ENTER_TOKEN_INSTEAD)).about(tr(s::ENTER_TOKEN_INSTEAD_SUBTITLE)).go(|st, _| st.ask(Ask::DiscordToken))]), None, 26.0, Some(tr(s::DISCORD_SIGN_IN_FOOTER))));
        }
        l.item(ui, "notice", |ui| { shown(ui, !cfg::DISCORD_INFO_DISMISSED.on(), notice); });
        l.item(ui, "presence", |ui| {
            let needs = |mut r: Row| { r.enabled = on; r };
            let mut show = Row::new(&IC_DISCORD, tr(s::SHOW_WHAT_PLAYING)).switch(on, move |st, _| st.discord_enable(!on));
            if !connected { show = show.about(tr(s::CONNECT_ACCOUNT_FIRST)); show.enabled = false }
            let g = vec![
                show,
                needs(flag(&SF_LABEL, s::LEAD_WITH_SONG, s::LEAD_WITH_SONG_SUBTITLE, &cfg::DISCORD_DETAILS)),
                needs(flag(&SF_GRAPHIC_EQ, s::DISCORD_SHOW_AUDIO_QUALITY, s::DISCORD_SHOW_AUDIO_QUALITY_SUBTITLE, &cfg::DISCORD_QUALITY)),
                needs(flag(&SF_TUNE, s::CUSTOMIZE_CARD, s::CUSTOMIZE_CARD_SUBTITLE, &cfg::DISCORD_ADVANCED)),
            ];
            group(st, ui, all(g), Some(tr(s::RICH_PRESENCE)), 0.0, Some(tr(s::DISCORD_PRESENCE_FOOTER)))
        });
        l.item(ui, "card", |ui| { shown(ui, on && cfg::DISCORD_ADVANCED.on(), |ui| card(st, ui)); });
        l.item(ui, "preview", |ui| { ui.col(m().fill_w(), Arr::Start, START, |ui| {
            header(ui, Some(tr(s::PREVIEW)), 0.0);
            boxed(ui, |ui| preview(st, ui));
            if st.player.song().is_none() { footer(ui, tr(s::PLAY_TO_PREVIEW)) }
        }); });
        if signed { l.item(ui, "leave", |ui| group(st, ui, all(vec![Row::danger(tr(s::DISCONNECT), |st, _| st.discord_sign_out())]), None, 26.0, None)) }
        l.item(ui, "end", |ui| ui.gap_h(24.0));
    });
}
/// Something that opens and closes in its place.
#[track_caller]
fn shown(ui: &mut Ui, on: bool, f: impl FnOnce(&mut Ui)) -> bool {
    let grow = spring_px(1.0, 400.0);
    let tr = Tr::fade(SPRING).and_grow(false, true, Al::BC, grow);
    ui.visible(on, m().fill_w(), tr, tr, f)
}
fn one(all: &'static [(&'static str, Str, Str)], key: &str) -> &'static (&'static str, Str, Str) { all.iter().find(|x| cfg::is(key, x.0)).unwrap_or(&all[0]) }
fn who(st: &mut State, ui: &mut Ui, connected: bool) {
    let t = ui.theme;
    let c = ui.click_if(!connected);
    let (name, user, photo) = (cfg::text("discord_username", ""), cfg::text("discord_handle", ""), cfg::text("discord_avatar", ""));
    ui.row(m().fill_w().pad2(INSET, 0.0).clip(GROUP).bg(t.surface_variant).tap(&c).pad2(14.0, 12.0), Arr::Start, MID, |ui| {
        ui.stack(m().size(52.0), Al::BR, |ui| {
            if photo.is_empty() { ui.stack(m().size(52.0).clip(CIRCLE).bg(t.outline), Al::C, |ui| ui.icon_sized(&IC_DISCORD, 26.0, t.on_surface_variant)); }
            else { let mods = thumb_edge(m().size(52.0).clip(CIRCLE), CIRCLE, &t); ui.image(mods, &photo, 52.0, Fit::Crop); }
            if connected {
                let c = match one(&DISCORD_STATUSES, "discord_status").0 { "idle" => if t.dark { rgb(0xEFB8C8) } else { rgb(0x7D5260) }, "dnd" => t.error, _ => t.primary };
                ui.stack(m().size(15.0).bg_in(t.surface_variant, CIRCLE), Al::C, |ui| ui.space(m().size(10.0).bg_in(c, CIRCLE)));
            }
        });
        ui.gap_w(14.0);
        ui.col(m().weight(1.0), Arr::Start, START, |ui| {
            let title = if !connected { tr(s::NOT_CONNECTED).into() } else if name.is_empty() { tr(s::CONNECTED).into() } else { name };
            ui.text(m(), title, t.t.title_large.one().c(t.on_background));
            ui.gap_h(2.0);
            let about = if !user.is_empty() { format!("@{user}") } else { tr(if connected { s::DISCORD_ACCOUNT } else { s::TAP_TO_SIGN_IN_DISCORD }).into() };
            ui.text(m(), about, t.t.body_medium.one().c(t.on_surface_variant));
        });
        if !connected { ui.gap_w(8.0); chevron(ui) }
    });
    if c.clicked { st.ask(Ask::DiscordToken) }
}
fn notice(ui: &mut Ui) {
    let t = ui.theme;
    ui.col(m().fill_w().pad4(INSET, 26.0, INSET, 0.0).clip(GROUP).bg(t.surface_variant).pad4(16.0, 14.0, 16.0, 4.0), Arr::Start, START, |ui| {
        ui.text(m(), tr(s::DISCORD_TOKEN_WARNING), t.t.body_medium.c(t.on_surface_variant));
        ui.stack(m().fill_w(), Al::TR, |ui| {
            let c = ui.click();
            ui.text(m().clip(r(8.0)).tap(&c).pad2(8.0, 10.0), tr(s::GOT_IT), t.t.body_large.c(t.primary));
            if c.clicked { cfg::DISCORD_INFO_DISMISSED.set(true) }
        });
    });
}
fn activity_name() -> String { Some(cfg::text("discord_activity_name", "")).filter(|n| !n.is_empty()).unwrap_or_else(|| "BitChord".into()) }
fn card(st: &mut State, ui: &mut Ui) {
    ui.col(m().fill_w(), Arr::Start, START, |ui| {
        let g = vec![
            Row::new(&SF_RADIO_BUTTON_CHECKED, tr(s::STATUS)).value(tr(one(&DISCORD_STATUSES, "discord_status").1)).go(|st, _| st.ask(Ask::DiscordStatus)),
            Row::new(&SF_TUNE, tr(s::ACTIVITY)).value(tr(one(&DISCORD_ACTIVITIES, "discord_activity_type").1)).go(|st, _| st.ask(Ask::DiscordActivity)),
            Row::new(&SF_LABEL, tr(s::NAME)).about(activity_name()).go(|st, _| st.ask(Ask::DiscordName)),
        ];
        group(st, ui, all(g), Some(tr(s::PRESENCE)), 0.0, None);
        let button = |i: usize, name: Str, f: &'static Flag| Row::new(&SF_SMART_BUTTON, tr(name)).about(scrobble::button(i, None)).go(move |st, _| st.ask(Ask::DiscordButton(i))).also(f.on(), move |_, _| f.flip());
        group(st, ui, all(vec![button(0, s::FIRST_BUTTON, &cfg::DISCORD_BUTTON_1), button(1, s::SECOND_BUTTON, &cfg::DISCORD_BUTTON_2)]), Some(tr(s::BUTTONS)), 0.0, Some(tr(s::DISCORD_BUTTONS_FOOTER)));
    });
}
/// The card as Discord shows it.
fn preview(st: &mut State, ui: &mut Ui) {
    let t = ui.theme;
    let song = st.player.song().cloned();
    let lead = cfg::DISCORD_DETAILS.on();
    let weight = |on: bool| if on { 700 } else { 400 };
    let (title, artist) = song.as_ref().map_or_else(|| (tr(s::WIDGET_PREVIEW_TITLE).to_string(), tr(s::WIDGET_PREVIEW_ARTIST).to_string()), |s| (s.title.clone(), s.artist.clone()));
    let art = song.as_ref().filter(|s| s.thumb.is_some()).map(|s| s.art(CARD_ART));
    let quality = scrobble::quality_line(st).filter(|_| song.is_some() && cfg::DISCORD_QUALITY.on());
    let (at, length) = if song.is_some() { (st.player.at(), st.player.length()) } else { (0.0, 0.0) };
    if st.player.moving() { let now = ui.now; ui.at_time(now + 0.5) }
    ui.col(m().fill_w().pad(16.0), Arr::Start, START, |ui| {
        ui.text(m(), format!("{} {}", tr(one(&DISCORD_ACTIVITIES, "discord_activity_type").2), activity_name()).to_uppercase(), t.t.label_small.w(700).c(t.on_background));
        ui.gap_h(12.0);
        ui.row(m().fill_w(), Arr::Start, START, |ui| {
            let mods = m().size(84.0).clip(r(6.0));
            match &art { Some(a) => { ui.image(thumb_edge(mods, r(6.0), &t), a, 84.0, Fit::Crop); } None => { ui.space(mods.bg(t.outline)); } }
            ui.gap_w(12.0);
            ui.col(m().weight(1.0), Arr::Start, START, |ui| {
                ui.text(m(), title, t.t.body_large.sz(15.0).w(weight(lead)).one().c(t.on_background));
                ui.text(m(), artist, t.t.body_medium.sz(14.0).w(weight(!lead)).one().c(t.on_surface_variant));
                if let Some(q) = quality { ui.text(m(), q, t.t.body_medium.sz(13.0).one().c(t.on_surface_variant)); }
                ui.gap_h(8.0);
                let part = if length > 0.0 { (at / length).clamp(0.0, 1.0) as f32 } else { 0.0 };
                ui.stack(m().fill_w().h(4.0).clip(r(2.0)).bg(t.outline), Al::CL, |ui| ui.space(m().fill_wf(part).h(4.0).bg(t.primary)));
                ui.gap_h(4.0);
                ui.row(m().fill_w(), Arr::Between, MID, |ui| for v in [at, length] { ui.text(m(), clock(v as i64), t.t.label_small.c(t.on_surface_variant)); });
            });
        });
        for (i, f) in [&cfg::DISCORD_BUTTON_1, &cfg::DISCORD_BUTTON_2].into_iter().enumerate().filter(|(_, f)| f.on()) { ui.key(i, |ui| {
            let _ = f;
            ui.gap_h(if i == 0 { 12.0 } else { 8.0 });
            let on = i == 1 || song.is_some();
            let c = ui.click_if(on);
            ui.stack(m().fill_w().clip(r(8.0)).bg(t.outline.a(if on { 0.9 } else { 0.4 })).tap(&c).pad2(0.0, 9.0), Al::C, |ui| {
                ui.text(m(), scrobble::button(i, song.as_ref()), t.t.body_medium.sz(13.0).one().c(t.on_background.a(if on { 1.0 } else { 0.5 })));
            });
            if c.clicked { match song.as_ref().filter(|_| i == 0) { Some(s) => open_link(&scrobble::watch(s)), None => open_link(scrobble::PROJECT) } }
        }) }
    });
}
