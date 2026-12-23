//! Work done away from the window's thread, and what follows it.
use crate::state::State;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::{Duration, Instant};

type Done = Box<dyn FnOnce(&mut State) + Send>;
#[derive(Clone)]
pub struct Tasks { tx: Sender<Done>, waker: kit::Waker, clock: Sender<Instant> }
/// Something to do at a moment, on the window's thread.
struct Later { at: Instant, what: Box<dyn FnOnce(&mut State)> }
pub struct Inbox { rx: Receiver<Done>, later: Vec<Later>, clock: Sender<Instant> }

impl Tasks {
    pub fn new(waker: kit::Waker) -> (Tasks, Inbox) {
        let (tx, rx) = channel();
        let (clock, times) = channel::<Instant>();
        let wake = waker.clone();
        // Wakes the app when something is due, even while its window is hidden and draws nothing.
        std::thread::Builder::new().name("clock".into()).stack_size(64 << 10).spawn(move || {
            let mut due: Vec<Instant> = vec![];
            loop {
                let next = due.iter().min().copied();
                let got = match next {
                    None => times.recv().map_err(|_| true),
                    Some(t) => times.recv_timeout(t.saturating_duration_since(Instant::now())).map_err(|e| e == std::sync::mpsc::RecvTimeoutError::Disconnected),
                };
                match got {
                    Ok(t) => due.push(t),
                    Err(true) => return,
                    Err(false) => { due.retain(|t| Some(*t) != next); wake() }
                }
            }
        }).unwrap();
        (Tasks { tx, waker, clock: clock.clone() }, Inbox { rx, later: vec![], clock })
    }
    /// Does `work` on a thread of its own, then `done` with what came of it on the window's.
    pub fn run<T: Send + 'static>(&self, work: impl FnOnce() -> T + Send + 'static, done: impl FnOnce(&mut State, T) + Send + 'static) {
        let me = self.clone();
        std::thread::Builder::new().name("work".into()).stack_size(1 << 20).spawn(move || {
            let out = work();
            me.send(move |st| done(st, out));
        }).unwrap();
    }
    pub fn go(&self, work: impl FnOnce() + Send + 'static) { self.run(work, |_, _| {}) }
    pub fn send(&self, f: impl FnOnce(&mut State) + Send + 'static) {
        let _ = self.tx.send(Box::new(f));
        (self.waker)();
    }
    pub fn wake(&self) { (self.waker)() }
    pub fn waker(&self) -> kit::Waker { self.waker.clone() }
    pub fn clock(&self, at: Instant) { let _ = self.clock.send(at); }
}
impl Inbox {
    pub fn later(&mut self, ms: u64, what: impl FnOnce(&mut State) + 'static) {
        let at = Instant::now() + Duration::from_millis(ms);
        self.later.push(Later { at, what: Box::new(what) });
        let _ = self.clock.send(at);
    }
    /// What is ready to be done now.
    pub fn ready(&mut self) -> Vec<Box<dyn FnOnce(&mut State)>> {
        let now = Instant::now();
        let mut out: Vec<Box<dyn FnOnce(&mut State)>> = vec![];
        while let Ok(d) = self.rx.try_recv() { out.push(d) }
        let (mut due, rest): (Vec<_>, Vec<_>) = std::mem::take(&mut self.later).into_iter().partition(|l| l.at <= now);
        self.later = rest;
        due.sort_by_key(|l| l.at);
        out.extend(due.into_iter().map(|l| l.what));
        out
    }
}
