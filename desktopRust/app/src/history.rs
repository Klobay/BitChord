//! Telling YouTube Music what was heard, as its own player does: what it suggests is made out of that.
use crate::state::State;
use crate::tasks::Tasks;
use bcore::yt::client::{self, Tracking};
use bcore::{log, script, stream};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const EVERY: u64 = 30;
const TRIES: u32 = 3;
const LOOK: u64 = 5000;

enum Say { Plays(String), At(String, u64), Left(u64) }
#[derive(Default)]
pub struct History {
    /// The song, whether it plays, and how far it had got when last looked.
    on: Option<(String, bool)>,
    at: u64,
    run: u64,
    teller: Option<Sender<Say>>,
    /// Hears when the teller is through with everything.
    ended: Option<Receiver<()>>,
    /// The song that should be told of now, for one still being tried to give up.
    wanted: Arc<Mutex<Option<String>>>,
}
impl History {
    fn say(&mut self, tasks: &Tasks, s: Say) {
        let tasks = tasks.clone();
        let wanted = self.wanted.clone();
        let to = self.teller.get_or_insert_with(|| {
            let (tx, rx) = channel();
            let (end, ended) = channel();
            self.ended = Some(ended);
            let made = std::thread::Builder::new().name("history".into()).stack_size(1 << 20).spawn(move || { tell(rx, wanted, tasks); drop::<Sender<()>>(end) });
            if let Err(e) = made { log!("history: {e}") }
            tx
        });
        let _ = to.send(s);
    }
}
impl State {
    /// Notices what plays, for the history of whoever is signed in.
    pub fn follow_history(&mut self) {
        let now = self.player.heard().map(|s| (s.id.clone(), self.player.playing && !self.player.loading));
        if self.history_told.on == now { return }
        let h = &mut self.history_told;
        let other = h.on.as_ref().map(|o| &o.0) != now.as_ref().map(|n| &n.0);
        if other {
            let at = std::mem::take(&mut h.at);
            *h.wanted.lock().unwrap_or_else(|e| e.into_inner()) = now.as_ref().map(|n| n.0.clone());
            if h.teller.is_some() { h.say(&self.tasks, Say::Left(at)) }
        }
        h.on = now.clone();
        h.run += 1;
        let run = h.run;
        let Some((id, true)) = now else { return };
        if !stream::is_video_id(&id) || !client::signed_in() { return }
        self.history_told.say(&self.tasks, Say::Plays(id));
        self.later(LOOK, move |st| st.look_history(run));
    }
    /// The song played to its end. Begun again, it is heard another time.
    pub fn history_over(&mut self) {
        let at = self.player.length().max(self.player.at()) as u64;
        let h = &mut self.history_told;
        if h.on.take().is_none() { return }
        h.at = 0;
        h.run += 1;
        if h.teller.is_some() { h.say(&self.tasks, Say::Left(at)) }
    }
    /// The app goes: how far the last song got is still said, if that doesn't take long.
    pub fn close_history(&mut self) {
        let at = self.player.at() as u64;
        let h = &mut self.history_told;
        if h.on.take().is_some() && h.teller.is_some() { h.say(&self.tasks, Say::Left(at)) }
        *h.wanted.lock().unwrap_or_else(|e| e.into_inner()) = None;
        h.teller = None;
        if let Some(e) = h.ended.take() { let _ = e.recv_timeout(Duration::from_millis(1500)); }
    }
    fn look_history(&mut self, run: u64) {
        if self.history_told.run != run { return }
        let at = self.player.at() as u64;
        let h = &mut self.history_told;
        h.at = at;
        if let Some((id, _)) = h.on.clone() { h.say(&self.tasks, Say::At(id, at)) }
        self.later(LOOK, move |st| st.look_history(run));
    }
}

struct Open { id: String, cpn: String, t: Tracking, told: u64, atr: bool }
fn open(id: &str) -> bcore::Res<Open> {
    let Some(t) = client::tracking(id, Some(script::timestamp()?))? else {
        // With a number that is no longer the right one, YouTube answers as if nothing were wrong and leaves this out.
        script::forget();
        return Err("YouTube gave nothing to tell it with".into());
    };
    let cpn = client::new_cpn();
    client::ping_playback(&t.playback, &cpn)?;
    Ok(Open { id: id.into(), cpn, t, told: 0, atr: false })
}
fn tell(rx: Receiver<Say>, wanted: Arc<Mutex<Option<String>>>, tasks: Tasks) {
    let mut now: Option<Open> = None;
    let noted = |r: bcore::Res<u16>| if let Err(e) = r { log!("history: {e}") };
    while let Ok(s) = rx.recv() {
        match s {
            Say::Plays(id) => {
                if now.as_ref().is_some_and(|o| o.id == id) { continue }
                for n in 1..=TRIES {
                    if wanted.lock().unwrap_or_else(|e| e.into_inner()).as_ref() != Some(&id) { break }
                    match open(&id) {
                        // The lists of what was heard are no longer right.
                        Ok(o) => { now = Some(o); tasks.send(|st| st.heard_something(3000)); break }
                        Err(e) => {
                            log!("history: {id} was not told ({n} of {TRIES}): {e}");
                            if n < TRIES { std::thread::sleep(Duration::from_secs(2)) } else { tasks.send(|st| st.check_account()) }
                        }
                    }
                }
            }
            Say::At(id, at) => {
                let Some(o) = now.as_mut().filter(|o| o.id == id) else { continue };
                if !o.atr && at >= o.t.atr_after {
                    o.atr = true;
                    if let Some(u) = &o.t.atr { noted(client::ping_atr(u, &o.cpn)) }
                }
                if at < o.told + EVERY { continue }
                if let Some(u) = &o.t.watchtime { noted(client::ping_watchtime(u, &o.cpn, at, false).inspect(|_| o.told = at)) }
            }
            Say::Left(at) => if let Some(o) = now.take() {
                if let Some(u) = &o.t.watchtime { noted(client::ping_watchtime(u, &o.cpn, at, true)) }
            }
        }
    }
}
