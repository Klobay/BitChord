//! Telling YouTube Music what was heard, as its own player does: what it suggests is made out of that.
use crate::state::State;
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
    /// The song that should be told of now, for one still being tried to give up.
    wanted: Arc<Mutex<Option<String>>>,
}
impl History {
    fn say(&mut self, s: Say) {
        let wanted = self.wanted.clone();
        let to = self.teller.get_or_insert_with(|| {
            let (tx, rx) = channel();
            std::thread::Builder::new().name("history".into()).stack_size(1 << 20).spawn(move || tell(rx, wanted)).unwrap();
            tx
        });
        let _ = to.send(s);
    }
}
impl State {
    /// Notices what plays, for the history of whoever is signed in.
    pub fn follow_history(&mut self) {
        let now = self.player.song().map(|s| (s.id.clone(), self.player.playing && !self.player.loading));
        if self.history_told.on == now { return }
        let h = &mut self.history_told;
        let other = h.on.as_ref().map(|o| &o.0) != now.as_ref().map(|n| &n.0);
        if other {
            let at = std::mem::take(&mut h.at);
            *h.wanted.lock().unwrap() = now.as_ref().map(|n| n.0.clone());
            if h.teller.is_some() { h.say(Say::Left(at)) }
        }
        h.on = now.clone();
        h.run += 1;
        let run = h.run;
        let Some((id, true)) = now else { return };
        if !stream::is_video_id(&id) || !client::signed_in() { return }
        self.history_told.say(Say::Plays(id));
        self.later(LOOK, move |st| st.look_history(run));
    }
    fn look_history(&mut self, run: u64) {
        if self.history_told.run != run { return }
        let at = self.player.at() as u64;
        let h = &mut self.history_told;
        h.at = at;
        if let Some((id, _)) = h.on.clone() { h.say(Say::At(id, at)) }
        self.later(LOOK, move |st| st.look_history(run));
    }
}

struct Open { id: String, cpn: String, t: Tracking, told: u64, atr: bool }
fn open(id: &str) -> bcore::Res<Option<Open>> {
    let Some(t) = client::tracking(id, Some(script::timestamp()?))? else { return Ok(None) };
    let cpn = client::new_cpn();
    client::ping_playback(&t.playback, &cpn)?;
    Ok(Some(Open { id: id.into(), cpn, t, told: 0, atr: false }))
}
fn tell(rx: Receiver<Say>, wanted: Arc<Mutex<Option<String>>>) {
    let mut now: Option<Open> = None;
    let noted = |r: bcore::Res<u16>| if let Err(e) = r { log!("history: {e}") };
    while let Ok(s) = rx.recv() {
        match s {
            Say::Plays(id) => {
                if now.as_ref().is_some_and(|o| o.id == id) { continue }
                for n in 1..=TRIES {
                    if wanted.lock().unwrap().as_ref() != Some(&id) { break }
                    match open(&id) {
                        Ok(o) => { now = o; break }
                        Err(e) => { log!("history: {id} was not told ({n} of {TRIES}): {e}"); if n < TRIES { std::thread::sleep(Duration::from_secs(2)) } }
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
