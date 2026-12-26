//! Whose YouTube Music this is: the accounts kept, the one listened as, and signing in to another.
use crate::browsers::{self, Browser};
use crate::cfg;
use crate::icons::*;
use crate::parts::*;
use crate::state::*;
use crate::strings::*;
use bcore::model::{Account as Shown, Channel};
use bcore::yt::client::{self, Acting, Opened};
use bcore::{log, yt};
use host::web::{Service, Window};
use kit::*;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::rc::Rc;
use std::sync::{Arc, Mutex};

/// A channel of an account. The names are those the earlier app wrote.
#[derive(Clone, Default, PartialEq, Debug, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Profile {
    pub profile_id: String,
    pub name: String,
    pub handle: String,
    pub avatar: Option<String>,
    pub page_id: Option<String>,
    pub data_sync_id: Option<String>,
    pub auth_user: String,
    pub is_brand_account: bool,
}
#[derive(Clone, Default, PartialEq, Debug, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Google {
    pub account_id: String,
    pub name: String,
    pub email: String,
    pub avatar: Option<String>,
    pub profiles: Vec<Profile>,
    pub active_profile_id: Option<String>,
    /// The browser file the session came from, for taking a newer one from it.
    pub source_profile: Option<String>,
}
const ALL: &str = "google_accounts_v1";
const ACCOUNT: &str = "active_google_account_v1";
const PROFILE: &str = "active_google_profile_v1";
fn cookie_key(id: &str) -> String { format!("google_cookie_{id}") }
pub fn digest(s: &str, n: usize) -> String { bcore::text::hex(&Sha256::digest(s))[..n].to_string() }
fn some(s: String) -> Option<String> { Some(s).filter(|s| !s.trim().is_empty()) }

pub fn all() -> Vec<Google> { cfg::json(ALL).unwrap_or_default() }
fn keep(all: &[Google]) { cfg::set_json(ALL, &all) }
/// The account and the channel listened as.
pub fn active() -> Option<(Google, Profile)> {
    let mut all = all();
    let id = cfg::text(ACCOUNT, "");
    let i = all.iter().position(|a| a.account_id == id).unwrap_or(0);
    if i >= all.len() { return None }
    let a = all.swap_remove(i);
    let wanted = cfg::text(PROFILE, "");
    let p = a.profiles.iter().find(|p| p.profile_id == wanted).or_else(|| a.profiles.iter().find(|p| Some(&p.profile_id) == a.active_profile_id.as_ref())).or(a.profiles.first())?.clone();
    Some((a, p))
}
/// What requests are made with from now on.
fn apply() {
    let now = active().and_then(|(a, p)| Some((some(cfg::text(&cookie_key(&a.account_id), ""))?, p)));
    let Some((cookie, p)) = now else { return client::set_cookie(None) };
    client::set_cookie(Some(cookie));
    // The account's own channel is whatever YouTube says it is; only a brand's has to be asked for.
    client::act_as(p.page_id.clone().map(|page| Acting { page_id: Some(page), sync_id: p.data_sync_id, auth_user: some(p.auth_user) }));
}
/// An account as it is kept after signing in.
fn made(cookie: &str, o: &Opened, shown: Option<Shown>, channels: Vec<Channel>, source: Option<String>) -> Google {
    let id = o.scope.sync_id.clone().unwrap_or_else(|| digest(cookie, 24));
    let shown = shown.unwrap_or_default();
    let user = o.scope.auth_user.clone();
    let mut profiles: Vec<Profile> = channels.into_iter().map(|c| Profile {
        profile_id: c.page_id.clone().or(c.sync_id.clone()).unwrap_or_else(|| format!("profile:{}", digest(&c.name, 16))),
        is_brand_account: c.page_id.is_some(), name: c.name, handle: c.subtitle, avatar: c.thumb, page_id: c.page_id, data_sync_id: c.sync_id, auth_user: user.clone(),
    }).collect();
    if profiles.is_empty() {
        profiles.push(Profile {
            profile_id: o.scope.page_id.clone().or(o.scope.sync_id.clone()).unwrap_or_else(|| id.clone()), name: some(shown.name.clone()).unwrap_or_else(|| "YouTube Music".into()),
            handle: shown.email.clone(), avatar: shown.thumb.clone(), page_id: o.scope.page_id.clone(), data_sync_id: o.scope.sync_id.clone(), auth_user: user, is_brand_account: o.scope.page_id.is_some(),
        });
    }
    let chosen = profiles.iter().find(|p| p.page_id.is_some() && p.page_id == o.scope.page_id).or_else(|| profiles.iter().find(|p| p.data_sync_id.is_some() && p.data_sync_id == o.scope.sync_id)).unwrap_or(&profiles[0]);
    Google { active_profile_id: Some(chosen.profile_id.clone()), account_id: id, name: shown.name, email: shown.email, avatar: shown.thumb, profiles, source_profile: source }
}
fn save(mut a: Google, cookie: &str) {
    let mut all = all();
    let old = all.iter().position(|x| x.account_id == a.account_id).map(|i| all.remove(i));
    a.source_profile = a.source_profile.or(old.and_then(|o| o.source_profile));
    cfg::set(&cookie_key(&a.account_id), cookie);
    choose(&a.account_id, a.active_profile_id.as_deref());
    all.push(a);
    keep(&all);
}
fn choose(account: &str, profile: Option<&str>) {
    cfg::set(ACCOUNT, account);
    cfg::set(PROFILE, profile.unwrap_or(""));
}
fn change(id: &str, f: impl FnOnce(&mut Google)) {
    let mut all = all();
    if let Some(a) = all.iter_mut().find(|a| a.account_id == id) { f(a); keep(&all) }
}

// ---- At the start ----

/// Before anything is asked of YouTube: as whom.
pub fn begin() {
    match std::env::var("BITCHORD_COOKIE") { Ok(c) => client::set_cookie(Some(c)), _ => apply() }
}
/// Whether the session kept still holds, and a newer one from the browser it came from when it does not.
/// Nothing when nothing changed; else whether somebody is still signed in.
fn checked() -> Option<bool> {
    let (a, p) = active()?;
    let cookie = client::cookie()?;
    client::ensure_scope();
    if client::cookie().as_ref() != Some(&cookie) { return None }
    if !client::session_over() {
        let s = client::scope()?;
        if p.page_id.is_none() && (p.data_sync_id != s.sync_id || p.auth_user != s.auth_user) && s.sync_id.is_some() {
            change(&a.account_id, |a| {
                if let Some(p) = a.profiles.iter_mut().find(|x| x.profile_id == p.profile_id) { (p.data_sync_id, p.auth_user) = (s.sync_id, s.auth_user) }
            });
        }
        return None;
    }
    log!("the session is over; looking for a newer one in the browser it came from");
    let from = |b: &Browser| Some(b.file.to_string_lossy().into_owned()) == a.source_profile;
    let mut all = browsers::all();
    all.sort_by_key(|b| !from(b));
    for b in all {
        let Ok(Some(c)) = browsers::session(&b) else { continue };
        let Ok(o) = client::open_with(&c) else { continue };
        if !o.signed_in || !(from(&b) || o.scope.sync_id.as_ref() == Some(&a.account_id)) { continue }
        if client::cookie().as_ref() != Some(&cookie) { return None }
        cfg::set(&cookie_key(&a.account_id), &c);
        change(&a.account_id, |a| a.source_profile = Some(b.file.to_string_lossy().into_owned()));
        apply();
        client::adopt(o.scope, o.visitor, true);
        log!("took a newer session from {}", b.label);
        return Some(true);
    }
    log!("no newer session: going on as a guest until signed in again");
    client::set_cookie(None);
    Some(false)
}

// ---- Signing in ----

#[derive(Default)]
pub struct Accounts {
    /// The list to choose from, and whether its accounts are being removed.
    pub open: bool,
    managing: bool,
    list: Var<ListState>,
    pub sign: Option<Sign>,
    /// When it was last looked whether the session still holds.
    checked: Option<std::time::Instant>,
}
pub struct Sign {
    id: u64,
    browsers: Option<Rc<Vec<Browser>>>,
    /// What is being tried, by the name of its row.
    busy: Option<String>,
    run: u64,
    window: Arc<Mutex<Option<Window>>>,
    error: Option<String>,
    pasting: bool,
    pasted: Var<Edit>,
    list: Var<ListState>,
}
const WEB: &str = "Google";
const PASTED: &str = "the cookie you pasted";
type Entered = (String, Opened, Option<Shown>, Vec<Channel>);
fn enter(cookie: String, label: &str) -> Result<Entered, String> {
    let o = client::open_with(&cookie)?;
    if !o.signed_in { return Err(format!("{label} is not signed in to YouTube Music.")) }
    client::set_cookie(Some(cookie.clone()));
    client::act_as(None);
    client::adopt(o.scope.clone(), o.visitor.clone(), true);
    Ok((cookie, o, yt::account().ok(), yt::channels().unwrap_or_default()))
}
impl State {
    pub fn start_accounts(&mut self) { self.tasks.run(checked, |st, r| st.checked_out(r)) }
    /// YouTube would not take something as from the listener: is it because the session is over?
    pub fn check_account(&mut self) {
        if self.accounts.checked.is_some_and(|c| c.elapsed() < std::time::Duration::from_secs(600)) { return }
        self.accounts.checked = Some(std::time::Instant::now());
        self.tasks.run(|| { client::refresh_scope(); checked() }, |st, r| st.checked_out(r));
    }
    fn checked_out(&mut self, r: Option<bool>) {
        if r.is_some() { self.listener_changed() }
        if r == Some(false) { self.notify(tr(s::D_SESSION_OVER)) }
    }
    /// Who is shown as signed in.
    pub fn shown_account(&self) -> Option<Shown> {
        let (a, p) = active()?;
        Some(Shown { name: some(p.name).unwrap_or_else(|| a.name.clone()), email: a.email, thumb: p.avatar.or(a.avatar) })
    }
    pub fn sign_in(&mut self) { if all().is_empty() { self.ask_sign_in() } else { self.open_accounts() } }
    pub fn open_accounts(&mut self) { (self.accounts.open, self.accounts.managing) = (true, false) }
    fn ask_sign_in(&mut self) {
        let id = bcore::text::random();
        self.accounts.sign = Some(Sign { id, browsers: None, busy: None, run: 0, window: Default::default(), error: None, pasting: false, pasted: Var::default(), list: Var::default() });
        self.tasks.run(browsers::all, move |st, all| if let Some(s) = st.accounts.sign.as_mut().filter(|s| s.id == id) { s.browsers = Some(Rc::new(all)) });
    }
    fn listen_as(&mut self, account: &str, profile: &str) {
        choose(account, Some(profile));
        change(account, |a| a.active_profile_id = Some(profile.into()));
        apply();
        self.listener_changed();
    }
    pub fn sign_out(&mut self, account: &str) {
        cfg::remove(&cookie_key(account));
        let mut left = all();
        left.retain(|a| a.account_id != account);
        keep(&left);
        let next = left.first();
        choose(next.map_or("", |a| &a.account_id), next.and_then(|a| a.active_profile_id.as_deref()));
        apply();
        self.listener_changed();
    }
    /// Signs in with what `get` finds: a session, and the browser file it is from.
    fn enter(&mut self, label: String, get: impl FnOnce() -> Result<Option<(String, Option<String>)>, String> + Send + 'static) {
        let Some(s) = self.accounts.sign.as_mut() else { return };
        s.run += 1;
        (s.busy, s.error) = (Some(label.clone()), None);
        let (id, run) = (s.id, s.run);
        let work = move || {
            let Some((cookie, source)) = get()? else { return Ok(None) };
            enter(cookie, &label).map(|e| Some((e, source)))
        };
        self.tasks.run(work, move |st, r: Result<Option<(Entered, Option<String>)>, String>| {
            let Some(s) = st.accounts.sign.as_mut().filter(|s| s.id == id && s.run == run) else {
                // Given up meanwhile: everything stays as it was.
                if matches!(r, Ok(Some(_))) { apply(); st.listener_changed() }
                return;
            };
            s.busy = None;
            match r {
                Ok(None) => {}
                Err(e) => { log!("could not sign in: {e}"); s.error = Some(some(e).unwrap_or_else(|| "Could not complete the sign-in.".into())) }
                Ok(Some(((cookie, o, shown, channels), source))) => {
                    save(made(&cookie, &o, shown, channels, source), &cookie);
                    // The same session goes on, now as the channel chosen.
                    if let Some((_, p)) = active() { client::act_as(p.page_id.clone().map(|page| Acting { page_id: Some(page), sync_id: p.data_sync_id, auth_user: some(p.auth_user) })) }
                    (st.accounts.sign, st.accounts.open) = (None, false);
                    st.listener_changed();
                }
            }
        });
    }
    /// Away from the accounts, or from signing in. False when neither is shown.
    pub fn accounts_back(&mut self) -> bool {
        if let Some(s) = &mut self.accounts.sign {
            if s.pasting { s.pasting = false } else if s.busy.is_none() { self.accounts.sign = None }
            return true;
        }
        std::mem::take(&mut self.accounts.open)
    }
}

// ---- What is seen ----

pub fn accounts(st: &mut State, ui: &mut Ui) {
    if st.accounts.open { ui.key("accounts", |ui| selector(st, ui)) }
    let Some(mut s) = st.accounts.sign.take() else { return };
    let (id, mut shut) = (s.id, false);
    ui.key(id, |ui| {
        let back = crate::asks::alert(ui, None, |ui| if s.pasting { paste(st, ui, &mut s) } else { shut = sign(st, ui, &mut s) });
        if back { if s.pasting { s.pasting = false } else { shut |= s.busy.is_none() } }
    });
    if shut {
        ui.focus = 0;
        ui.animate();
        if let Some(w) = s.window.lock().unwrap().take() { w.close() }
    } else if st.accounts.sign.is_none() { st.accounts.sign = Some(s) }
    // What a row began was begun while the alert was away.
    if let Some(go) = st.accounts_wait.take() { go(st); ui.animate() }
}
fn sign(st: &mut State, ui: &mut Ui, s: &mut Sign) -> bool {
    let t = ui.theme;
    let web = host::web::available();
    let about = if web { "Sign in with Google in a BitChord window, then choose \"Use this profile\"." } else { tr(s::D_GOOGLE_SIGNS_IN_INSIDE_A_BROWSER) };
    crate::asks::head(ui, tr(s::SIGN_IN_YOUTUBE_MUSIC), s.error.as_deref().unwrap_or(about), s.error.as_ref().map(|_| t.error), |_| {});
    let row = |ui: &mut Ui, label: &str, working: bool, on: bool| {
        let c = ui.click_if(on);
        crate::asks::rule(ui);
        ui.row(m().fill_w().min_h(44.0).tap(&c).pad2(16.0, 9.0), Arr::Start, MID, |ui| {
            ui.text(m().weight(1.0), label, t.t.body_large.sz(15.0).c(t.on_surface));
            if working { spinner(ui, m().size(16.0), 2.0, t.primary) }
        });
        c.clicked
    };
    let busy = s.busy.clone();
    let free = busy.is_none();
    let mut go: Option<Box<dyn FnOnce(&mut State)>> = None;
    crate::menus::snug(ui, m(), 300.0, &s.list.clone(), |ui| { ui.col(m().fill_w(), Arr::Start, START, |ui| {
        if web && ui.key("web", |ui| row(ui, "Sign in with Google", busy.as_deref() == Some(WEB), free)) {
            let held = s.window.clone();
            go = Some(Box::new(|st| st.enter(WEB.into(), move || {
                let w = Window::open(Service::YouTube).map_err(|e| e.to_string())?;
                *held.lock().unwrap() = Some(w.clone());
                let got = w.wait();
                held.lock().unwrap().take();
                Ok(got?.map(|c| (c, None)))
            })));
        }
        match &s.browsers {
            None => { ui.key("looking", |ui| row(ui, tr(s::D_LOOKING_FOR_BROWSERS), true, false)); }
            Some(all) => for b in all.iter() {
                if ui.key(&b.label, |ui| row(ui, &b.label, busy.as_ref() == Some(&b.label), free)) {
                    let b = b.clone();
                    go = Some(Box::new(|st| st.enter(b.label.clone(), move || match browsers::session(&b) {
                        Ok(Some(c)) => Ok(Some((c, Some(b.file.to_string_lossy().into_owned())))),
                        Ok(None) => Err(format!("{} is not signed in.", b.label)),
                        Err(e) => Err(format!("{}: {e}.", b.label)),
                    })));
                }
            },
        }
        if ui.key("paste", |ui| row(ui, tr(s::D_PASTE_A_COOKIE_INSTEAD), false, free)) { s.pasting = true }
    }); });
    st.accounts_wait = go;
    crate::asks::answer(ui, tr(s::CANCEL), crate::asks::Tone::Plain, true)
}
fn paste(st: &mut State, ui: &mut Ui, s: &mut Sign) {
    let about = s.error.clone().unwrap_or_else(|| tr(s::D_PASTE_THE_COOKIE_HEADER_FOR_MUSIC_YOUTUBE_COM).into());
    let said = crate::asks::Value { title: tr(s::SIGN_IN_YOUTUBE_MUSIC), about: &about, hint: "Cookie", need: true, busy: s.busy.is_some(), ..crate::asks::Value::PLAIN }.ask(ui, &s.pasted);
    match said {
        crate::asks::Said::Save(c) => if client::can_sign(&c) {
            s.error = None;
            st.accounts_wait = Some(Box::new(|st| st.enter(PASTED.into(), move || Ok(Some((c, None))))));
        } else { s.error = Some("That cookie has no signing secret in it — copy the whole header.".into()) },
        crate::asks::Said::Cancel => s.pasting = false,
        _ => {}
    }
}
fn selector(st: &mut State, ui: &mut Ui) {
    const SHAPE: Shape = r(28.0);
    let t = ui.theme;
    let all = all();
    let now = active();
    enum Do { Choose(String, String), Out(String), Add, Manage, Settings }
    let mut act = None;
    let back = ui.click();
    let managing = st.accounts.managing;
    let most = (ui.h / ui.dp - 56.0).max(0.0);
    ui.col(m().fill().bg(BLACK.a(0.48)).block().tap_plain(&back), Arr::Start, MID, |ui| {
        // The pointer shows on the whole of it, as on what can be clicked.
        let own = ui.id();
        let over = ui.is_over(own);
        let over = ui.anim(if over { 1.0 } else { 0.0 }, tween(160.0));
        let mods = m().fill_w().clip(SHAPE);
        // Two veils on top of each other, as one.
        let veil = if t.dark { t.surface.a(0.65).mix(BLACK, 0.38 / 0.783).a(0.783) } else { t.surface.a(0.60).mix(WHITE, 0.40 / 0.76).a(0.76) };
        let mods = if cfg::REDUCE_BLUR.on() { mods.bg(t.surface) } else { mods.frost(Frost::haze(24.0, veil, 0.15).over(0.48).shape(SHAPE)) };
        let mods = mods.border(0.5, if t.dark { WHITE.a(0.10) } else { BLACK.a(0.10) }, SHAPE);
        ui.stack(m().pad4(20.0, 56.0, 20.0, 0.0).fill_w(), Al::TL, |ui| { ui.stack(mods.bg(t.on_surface.a(0.07 * over)).block().hover(own), Al::TL, |ui| {
            crate::menus::snug(ui, m(), most, &st.accounts.list.clone(), |ui| { ui.col(m().fill_w().pad4(0.0, 0.0, 0.0, 14.0), Arr::Start, START, |ui| {
                ui.text(m().pad4(20.0, 18.0, 20.0, 8.0), tr(s::SWITCH_ACCOUNT), t.t.title_large.c(t.on_surface));
                for a in &all { ui.key(&a.account_id, |ui| {
                    let label = [a.email.as_str(), a.name.as_str(), tr(s::ACCOUNTS)].into_iter().find(|s| !s.trim().is_empty()).unwrap_or("");
                    ui.text(m().pad4(20.0, 12.0, 20.0, 4.0), label, t.t.label_large.c(t.on_surface_variant));
                    for p in &a.profiles { ui.key(&p.profile_id, |ui| {
                        let on = now.as_ref().is_some_and(|n| n.0.account_id == a.account_id && n.1.profile_id == p.profile_id);
                        let c = ui.click();
                        ui.row(m().fill_w().min_h(56.0).tap(&c).pad2(20.0, 8.0), Arr::Start, MID, |ui| {
                            match &p.avatar {
                                Some(url) => { ui.image(m().size(38.0).clip(SHAPE), url, 38.0, Fit::Inside); }
                                None => ui.icon_sized(&SF_ACCOUNT_PLACEHOLDER, 38.0, t.on_surface_variant),
                            }
                            ui.gap_w(12.0);
                            ui.col(m().weight(1.0), Arr::Start, START, |ui| {
                                ui.text(m(), p.name.as_str(), t.t.body_large.one().c(t.on_surface));
                                let under = if p.handle.trim().is_empty() { tr(if p.is_brand_account { s::BRAND_ACCOUNT } else { s::PERSONAL }) } else { &p.handle };
                                ui.text(m(), under, t.t.body_small.c(t.on_surface_variant));
                            });
                            if managing { ui.text(m(), tr(s::SIGN_OUT), t.t.body_large.c(t.error)); } else if on { ui.icon_sized(&MD_CHECK, 24.0, t.primary) }
                        });
                        if c.clicked { act = Some(if managing { Do::Out(a.account_id.clone()) } else { Do::Choose(a.account_id.clone(), p.profile_id.clone()) }) }
                    }) }
                }) }
                for (icon, label, what) in [(&SF_ADD, s::ADD_ACCOUNT, Do::Add), (&SF_CLOSE, s::MANAGE_ACCOUNTS, Do::Manage), (&SF_SETTINGS, s::SETTINGS, Do::Settings)] { ui.key(label.0, |ui| {
                    let c = ui.click();
                    ui.row(m().fill_w().min_h(52.0).tap(&c).pad2(20.0, 0.0), Arr::Start, MID, |ui| {
                        ui.stack(m().w(38.0), Al::C, |ui| ui.icon_sized(icon, 24.0, t.on_surface));
                        ui.gap_w(12.0);
                        ui.text(m(), tr(label), t.t.body_large.c(t.on_surface));
                    });
                    if c.clicked { act = Some(what) }
                }) }
            }); });
        }); });
    });
    if back.clicked { st.accounts.open = false; ui.animate() }
    let Some(act) = act else { return };
    ui.animate();
    st.accounts.open = matches!(act, Do::Out(_) | Do::Manage);
    match act {
        Do::Choose(a, p) => st.listen_as(&a, &p),
        Do::Out(a) => st.sign_out(&a),
        Do::Add => st.ask_sign_in(),
        Do::Manage => st.accounts.managing = !managing,
        Do::Settings => st.open_settings(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bcore::yt::client::Scope;
    #[test]
    fn an_account_is_made_of_what_youtube_says() {
        let o = Opened { signed_in: true, scope: Scope { sync_id: Some("me".into()), page_id: None, auth_user: "1".into(), version: None }, ..Opened::default() };
        let c = |name: &str, page: Option<&str>, sync: Option<&str>| Channel { name: name.into(), page_id: page.map(Into::into), sync_id: sync.map(Into::into), ..Channel::default() };
        let a = made("SID=x", &o, None, vec![c("Brand", Some("p1"), Some("b")), c("Me", None, Some("me"))], None);
        assert_eq!((a.account_id.as_str(), a.active_profile_id.as_deref(), a.profiles[0].is_brand_account, a.profiles[1].auth_user.as_str()), ("me", Some("me"), true, "1"));
        let alone = made("SID=x", &Opened { signed_in: true, ..Opened::default() }, None, vec![], None);
        assert_eq!((alone.account_id.len(), alone.profiles.len(), alone.profiles[0].name.as_str()), (24, 1, "YouTube Music"));
        // Read back as the earlier app wrote it.
        let old: Vec<Google> = serde_json::from_str(r#"[{"accountId":"a","profiles":[{"profileId":"p","name":"N","dataSyncId":"d","authUser":"0"}],"activeProfileId":"p"}]"#).unwrap();
        assert_eq!((old[0].profiles[0].data_sync_id.as_deref(), old[0].email.as_str()), (Some("d"), ""));
    }
}
