//! Runs scripts others wrote. They can't reach anything but what is handed to them.
use crate::Res;
use rquickjs::{CatchResultExt, Context, Ctx, FromJs, Function, Runtime};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub struct Js { cx: Context, until: Arc<Mutex<Option<Instant>>> }
impl Js {
    pub fn new() -> Res<Js> {
        let bad = |e: rquickjs::Error| e.to_string();
        #[cfg(windows)]
        let run = Runtime::new_with_alloc(own::Heap::new().ok_or("no memory for scripts")?).map_err(bad)?;
        #[cfg(not(windows))]
        let run = Runtime::new().map_err(bad)?;
        run.set_memory_limit(256 << 20);
        run.set_max_stack_size(1 << 20);
        let until: Arc<Mutex<Option<Instant>>> = Default::default();
        let u = until.clone();
        run.set_interrupt_handler(Some(Box::new(move || u.lock().unwrap().is_some_and(|t| Instant::now() > t))));
        let cx = Context::full(&run).map_err(bad)?;
        Ok(Js { cx, until })
    }
    /// Lets scripts call something of ours. What it can't do is thrown there.
    pub fn give(&self, name: &str, f: impl Fn(Vec<Option<String>>) -> Res<String> + Send + 'static) -> Res<()> {
        self.cx.with(|c| {
            let call = move |c: Ctx<'_>, a: rquickjs::function::Rest<Option<rquickjs::Coerced<String>>>| -> rquickjs::Result<String> {
                f(a.0.into_iter().map(|s| s.map(|s| s.0)).collect()).map_err(|e| rquickjs::Exception::throw_message(&c, &e))
            };
            c.globals().set(name, Function::new(c.clone(), call)?)
        }).map_err(|e| e.to_string())
    }
    pub fn eval<T: for<'a> FromJs<'a>>(&self, code: &str, within: Duration) -> Res<T> { self.run(code, within, true) }
    /// The same for a script that wasn't written for strict mode.
    pub fn loose<T: for<'a> FromJs<'a>>(&self, code: &str, within: Duration) -> Res<T> { self.run(code, within, false) }
    fn run<T: for<'a> FromJs<'a>>(&self, code: &str, within: Duration, strict: bool) -> Res<T> {
        *self.until.lock().unwrap() = Some(Instant::now() + within);
        let mut how = rquickjs::context::EvalOptions::default();
        how.strict = strict;
        let r = self.cx.with(|c| c.eval_with_options::<T, _>(code, how).catch(&c).map_err(|e| match e {
            rquickjs::CaughtError::Exception(e) => e.message().unwrap_or_else(|| "It failed without saying why".into()),
            e => e.to_string(),
        }));
        *self.until.lock().unwrap() = None;
        r
    }
    /// An expression's value as text, waited for if it is a promise. What isn't text is written as JSON.
    pub fn settled(&self, expression: &str, within: Duration) -> Res<String> {
        let end = Instant::now() + within;
        self.eval::<()>(&format!("var __done = false, __out = null, __bad = null;
            Promise.resolve({expression}).then(
                function(v) {{ __out = v === undefined ? 'null' : typeof v === 'string' ? v : JSON.stringify(v); __done = true; }},
                function(e) {{ __bad = e && e.message ? e.message : String(e); __done = true; }});"), within)?;
        *self.until.lock().unwrap() = Some(end);
        // One that throws where nobody listens leaves the rest to go on.
        while self.cx.with(|c| c.drain_jobs()).is_err() { if Instant::now() > end { return Err("The script took too long".into()) } }
        if !self.eval::<bool>("__done", within)? { return Err(if Instant::now() > end { "The script took too long" } else { "The script never answered" }.into()) }
        match self.eval::<Option<String>>("__bad", within)? { Some(e) => Err(e), None => Ok(self.eval::<Option<String>>("__out", within)?.unwrap_or_default()) }
    }
}
/// Memory for one script alone. A large one asks for hundreds of thousands of small pieces; were they the program's, it
/// would go on holding most of that long after. This way all of it goes back at once.
#[cfg(windows)]
mod own {
    use std::ffi::c_void;
    #[link(name = "kernel32")]
    extern "system" {
        fn HeapCreate(how: u32, first: usize, most: usize) -> *mut c_void;
        fn HeapDestroy(h: *mut c_void) -> i32;
        fn HeapAlloc(h: *mut c_void, how: u32, n: usize) -> *mut c_void;
        fn HeapReAlloc(h: *mut c_void, how: u32, p: *mut c_void, n: usize) -> *mut c_void;
        fn HeapFree(h: *mut c_void, how: u32, p: *mut c_void) -> i32;
    }
    const ZERO: u32 = 8;
    /// In front of each piece, its size.
    const HEAD: usize = 16;
    pub struct Heap(*mut c_void);
    impl Heap {
        pub fn new() -> Option<Heap> { let h = unsafe { HeapCreate(0, 0, 0) }; (!h.is_null()).then_some(Heap(h)) }
        fn get(&self, how: u32, n: usize) -> *mut u8 {
            let Some(all) = n.checked_add(HEAD) else { return std::ptr::null_mut() };
            unsafe { headed(HeapAlloc(self.0, how, all), n) }
        }
    }
    impl Drop for Heap { fn drop(&mut self) { unsafe { HeapDestroy(self.0); } } }
    unsafe fn headed(p: *mut c_void, n: usize) -> *mut u8 {
        if p.is_null() { return std::ptr::null_mut() }
        p.cast::<usize>().write(n);
        p.cast::<u8>().add(HEAD)
    }
    unsafe impl rquickjs::allocator::Allocator for Heap {
        fn alloc(&mut self, n: usize) -> *mut u8 { self.get(0, n) }
        fn calloc(&mut self, count: usize, n: usize) -> *mut u8 { count.checked_mul(n).map_or(std::ptr::null_mut(), |n| self.get(ZERO, n)) }
        unsafe fn dealloc(&mut self, p: *mut u8) { HeapFree(self.0, 0, p.sub(HEAD).cast()); }
        unsafe fn realloc(&mut self, p: *mut u8, n: usize) -> *mut u8 {
            let Some(all) = n.checked_add(HEAD) else { return std::ptr::null_mut() };
            headed(HeapReAlloc(self.0, 0, p.sub(HEAD).cast(), all), n)
        }
        unsafe fn usable_size(p: *mut u8) -> usize { p.sub(HEAD).cast::<usize>().read() }
    }
}
/// Text as it is written in a script.
pub fn quoted(s: &str) -> String { serde_json::to_string(s).unwrap().replace('\u{2028}', "\\u2028").replace('\u{2029}', "\\u2029") }

#[cfg(test)]
mod tests {
    use super::*;
    const S: Duration = Duration::from_secs(5);
    #[test]
    fn scripts_run_and_are_stopped() {
        let j = Js::new().unwrap();
        j.give("shout", |a| match &a[0] { Some(s) if a.get(1).is_some_and(|b| b.is_none()) => Ok(s.to_uppercase()), _ => Err("nothing to shout".into()) }).unwrap();
        assert_eq!(j.settled("(async function() { var a = await shout('hi', null); return {a: a, n: 1} })()", S).unwrap(), r#"{"a":"HI","n":1}"#);
        assert_eq!(j.settled("shout('x')", S).unwrap_err(), "nothing to shout");
        assert_eq!(j.settled("(async function() { throw new Error('no') })()", S).unwrap_err(), "no");
        assert_eq!(j.settled("undefined", S).unwrap(), "null");
        assert!(j.settled("new Promise(function() {})", S).is_err());
        let t = Instant::now();
        assert!(j.eval::<()>("for (;;) {}", Duration::from_millis(200)).is_err() && t.elapsed() < S);
        assert_eq!(j.eval::<String>(&quoted("a\"\n\u{2028}é"), S).unwrap(), "a\"\n\u{2028}é");
    }
}
