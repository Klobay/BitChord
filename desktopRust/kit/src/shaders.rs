//! Keeps the graphics card's programs once they are compiled. The drawing engine writes them as source and has
//! Windows compile that whenever something is drawn in a way it wasn't before, in every run anew: for
//! 10 to 100 ms at a time, on the window's thread, with everything standing still. Here each is compiled once.
use std::collections::HashMap;
use std::io::Write;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};

static FILE: OnceLock<PathBuf> = OnceLock::new();
/// The file they are kept in.
pub fn keep_in(file: PathBuf) { let _ = FILE.set(file); }

type Key = (u64, u64);
/// All that is kept, and what has been added to it by this run.
struct Kept { all: HashMap<Key, Vec<u8>>, file: Option<std::fs::File> }
const MARK: &[u8; 8] = b"BCSHADE1";
/// No more than this is kept: it begins anew when it is full.
const MOST: usize = 8 << 20;

fn sum(seed: u64, parts: &[&[u8]]) -> u64 {
    use std::hash::Hasher;
    let mut h = std::hash::DefaultHasher::new();
    h.write_u64(seed);
    for p in parts { h.write_usize(p.len()); h.write(p) }
    h.finish()
}
/// Reads what was kept, up to the first thing that isn't whole. Also how much of the file that was.
fn read(b: &[u8]) -> (HashMap<Key, Vec<u8>>, usize) {
    let mut all = HashMap::new();
    if !b.starts_with(MARK) { return (all, 0) }
    let mut at = MARK.len();
    let word = |i: usize| b.get(i..i + 8).map(|w| u64::from_le_bytes(w.try_into().unwrap()));
    while let (Some(x), Some(y), Some(len), Some(check)) = (word(at), word(at + 8), word(at + 16), word(at + 24)) {
        let from = at + 32;
        let Some(code) = usize::try_from(len).ok().and_then(|n| b.get(from..from.checked_add(n)?)) else { break };
        if sum(x, &[code]) != check { break }
        all.insert((x, y), code.to_vec());
        at = from + code.len();
    }
    (all, at)
}
fn entry(k: Key, code: &[u8]) -> Vec<u8> {
    let mut out = vec![];
    for w in [k.0, k.1, code.len() as u64, sum(k.0, &[code])] { out.extend(w.to_le_bytes()) }
    out.extend(code);
    out
}
impl Kept {
    fn open() -> Kept {
        let Some(path) = FILE.get() else { return Kept { all: HashMap::new(), file: None } };
        let bytes = std::fs::read(path).unwrap_or_default();
        let (all, good) = if bytes.len() > MOST { Default::default() } else { read(&bytes) };
        let fresh = || -> std::io::Result<std::fs::File> {
            if let Some(d) = path.parent() { std::fs::create_dir_all(d)? }
            let mut f = std::fs::OpenOptions::new().create(true).write(true).truncate(false).open(path)?;
            f.set_len(good as u64)?;
            if good == 0 { f.write_all(MARK)? } else { std::io::Seek::seek(&mut f, std::io::SeekFrom::End(0))?; }
            Ok(f)
        };
        Kept { all, file: fresh().ok() }
    }
    fn add(&mut self, k: Key, code: &[u8]) {
        if let Some(f) = &mut self.file { if f.write_all(&entry(k, code)).is_err() { self.file = None } }
        self.all.insert(k, code.to_vec());
    }
}
fn kept() -> &'static Mutex<Kept> {
    static KEPT: OnceLock<Mutex<Kept>> = OnceLock::new();
    KEPT.get_or_init(|| Mutex::new(Kept::open()))
}

#[cfg(windows)]
pub use compile::take_over;
#[cfg(windows)]
mod compile {
    use super::*;
    use std::ffi::{c_char, c_void, CStr};
    use std::sync::atomic::{AtomicU32, Ordering::*};
    use windows::core::{s, w, GUID, HRESULT};
    use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32};

    type Compile = unsafe extern "system" fn(*const c_void, usize, *const c_char, *const c_void, *mut c_void, *const c_char, *const c_char, u32, u32, *mut *mut c_void, *mut *mut c_void) -> HRESULT;
    const FAILED: HRESULT = HRESULT(0x80004005u32 as i32);

    /// An `ID3DBlob` around bytes of our own.
    #[repr(C)]
    struct Blob { table: &'static Table, count: AtomicU32, bytes: Vec<u8> }
    #[repr(C)]
    struct Table {
        query: unsafe extern "system" fn(*mut Blob, *const GUID, *mut *mut c_void) -> HRESULT,
        add: unsafe extern "system" fn(*mut Blob) -> u32,
        release: unsafe extern "system" fn(*mut Blob) -> u32,
        at: unsafe extern "system" fn(*mut Blob) -> *mut c_void,
        size: unsafe extern "system" fn(*mut Blob) -> usize,
    }
    static TABLE: Table = Table { query, add, release, at, size };
    unsafe extern "system" fn query(b: *mut Blob, id: *const GUID, out: *mut *mut c_void) -> HRESULT {
        let known = [GUID::from_u128(0x00000000_0000_0000_c000_000000000046), GUID::from_u128(0x8ba5fb08_5195_40e2_ac58_0d989c3a0102)];
        unsafe {
            if known.contains(&*id) { add(b); *out = b as *mut c_void; HRESULT(0) } else { *out = std::ptr::null_mut(); HRESULT(0x80004002u32 as i32) }
        }
    }
    unsafe extern "system" fn add(b: *mut Blob) -> u32 { unsafe { (*b).count.fetch_add(1, Relaxed) + 1 } }
    unsafe extern "system" fn release(b: *mut Blob) -> u32 {
        let left = unsafe { (*b).count.fetch_sub(1, AcqRel) - 1 };
        if left == 0 { drop(unsafe { Box::from_raw(b) }) }
        left
    }
    unsafe extern "system" fn at(b: *mut Blob) -> *mut c_void { unsafe { (*b).bytes.as_mut_ptr() as *mut c_void } }
    unsafe extern "system" fn size(b: *mut Blob) -> usize { unsafe { (*b).bytes.len() } }

    /// Windows' own compiler, loaded only when there is something to compile.
    fn real() -> Option<Compile> {
        static REAL: OnceLock<Option<Compile>> = OnceLock::new();
        *REAL.get_or_init(|| unsafe {
            let dll = LoadLibraryExW(w!("d3dcompiler_47.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32).ok()?;
            Some(std::mem::transmute::<unsafe extern "system" fn() -> isize, Compile>(GetProcAddress(dll, s!("D3DCompile"))?))
        })
    }
    /// Stands in for the function of this name the drawing engine calls.
    #[no_mangle]
    #[allow(clippy::too_many_arguments)]
    pub unsafe extern "system" fn D3DCompile(
        text: *const c_void, len: usize, name: *const c_char, defines: *const c_void, include: *mut c_void, entry: *const c_char, target: *const c_char,
        flags: u32, more: u32, out: *mut *mut c_void, errors: *mut *mut c_void,
    ) -> HRESULT {
        let compile = |out, errors| match real() { Some(f) => unsafe { f(text, len, name, defines, include, entry, target, flags, more, out, errors) }, None => FAILED };
        if text.is_null() || target.is_null() || out.is_null() || !defines.is_null() || !include.is_null() { return compile(out, errors) }
        let source = unsafe { std::slice::from_raw_parts(text as *const u8, len) };
        let word = |p: *const c_char| if p.is_null() { &[][..] } else { unsafe { CStr::from_ptr(p) }.to_bytes() };
        let how = [flags.to_le_bytes(), more.to_le_bytes()].concat();
        let parts = [source, word(entry), word(target), &how];
        let key = (sum(1, &parts), sum(2, &parts));
        let Ok(mut kept) = kept().lock() else { return compile(out, errors) };
        if let Some(code) = kept.all.get(&key) {
            unsafe {
                *out = Box::into_raw(Box::new(Blob { table: &TABLE, count: AtomicU32::new(1), bytes: code.clone() })) as *mut c_void;
                if !errors.is_null() { *errors = std::ptr::null_mut() }
            }
            return HRESULT(0);
        }
        let began = std::time::Instant::now();
        let done = compile(out, errors);
        if done.is_ok() && !unsafe { *out }.is_null() {
            let code = unsafe {
                let b = *out as *mut Blob;
                std::slice::from_raw_parts(((*b).table.at)(b) as *const u8, ((*b).table.size)(b))
            };
            kept.add(key, code);
            if std::env::var_os("BITCHORD_FRAMES").is_some() { eprintln!("compiled a {} byte program in {:.0} ms", code.len(), began.elapsed().as_secs_f64() * 1000.0) }
        }
        done
    }
    /// Has to be called from somewhere, or the linker would take the function of that name from Windows.
    pub fn take_over() { std::hint::black_box(D3DCompile as *const () as usize); drop(kept().lock()); }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn what_was_kept_comes_back_up_to_what_is_broken() {
        let mut b = MARK.to_vec();
        b.extend(entry((1, 2), b"first"));
        let one = b.len();
        b.extend(entry((3, 4), b"second"));
        let (all, good) = read(&b);
        assert!(all.len() == 2 && good == b.len() && all[&(3, 4)] == b"second");
        // Cut off in the middle, or changed.
        let (all, good) = read(&b[..b.len() - 2]);
        assert!(all.len() == 1 && good == one && all[&(1, 2)] == b"first");
        let last = b.len() - 1;
        b[last] ^= 1;
        assert_eq!(read(&b).1, one);
        assert_eq!(read(b"something else entirely").1, 0);
    }
    #[test]
    fn a_run_adds_to_what_the_last_one_kept() {
        let path = std::env::temp_dir().join(format!("bitchord-shaders-{}", std::process::id())).join("programs");
        keep_in(path.clone());
        Kept::open().add((1, 1), b"one");
        Kept::open().add((2, 2), b"two");
        let k = Kept::open();
        assert!(k.all.len() == 2 && k.all[&(1, 1)] == b"one");
        drop(k);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }
}
