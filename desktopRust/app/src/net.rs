//! Pictures from the network, kept on disk between runs.
use bcore::model::thumb_fallback;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::LazyLock;

const MOST: u64 = 200 << 20;
static SINCE: AtomicU64 = AtomicU64::new(0);
pub fn picture_dir() -> PathBuf {
    static DIR: LazyLock<PathBuf> = LazyLock::new(|| { let d = crate::cfg::dir().join("cache").join("pictures"); let _ = std::fs::create_dir_all(&d); d });
    DIR.clone()
}
/// Throws away everything kept only to be quicker next time, but for the pictures.
pub fn forget_songs() {
    for f in std::fs::read_dir(crate::cfg::dir().join("cache")).into_iter().flatten().flatten().map(|f| f.path()).filter(|p| *p != picture_dir()) {
        let _ = if f.is_dir() { std::fs::remove_dir_all(f) } else { std::fs::remove_file(f) };
    }
}
pub fn forget_pictures() { for f in std::fs::read_dir(picture_dir()).into_iter().flatten().flatten() { let _ = std::fs::remove_file(f.path()); } }
/// The bytes of a picture on the network or on this computer.
pub fn picture(url: &str) -> Option<Vec<u8>> {
    if let Some(p) = url.strip_prefix("file://") { return std::fs::read(bcore::text::decode(p)).ok() }
    if let Some(p) = url.strip_prefix("cover:") { return crate::local::cover(p) }
    if !url.starts_with("http") { return std::fs::read(url).ok() }
    let mut h = std::hash::DefaultHasher::new();
    std::hash::Hash::hash(url, &mut h);
    let file = picture_dir().join(format!("{:016x}", std::hash::Hasher::finish(&h)));
    if let Ok(b) = std::fs::read(&file) {
        if !b.is_empty() { return Some(b) }
    }
    let get = |u: &str| bcore::http::get(u).timeout(20).send().ok().filter(|r| r.status == 200 && !r.body.is_empty()).map(|r| r.body);
    // The biggest picture of a video often isn't there.
    let bytes = get(url).or_else(|| { let next = thumb_fallback(url)?; get(&next).or_else(|| get(&thumb_fallback(&next)?)) })?;
    if std::fs::write(file.with_extension("part"), &bytes).is_ok() { let _ = std::fs::rename(file.with_extension("part"), &file); }
    if SINCE.fetch_add(bytes.len() as u64, Relaxed) > MOST / 8 {
        SINCE.store(0, Relaxed);
        trim();
    }
    Some(bytes)
}
/// Drops the pictures left longest once they take too much room.
pub fn trim() {
    let Ok(dir) = std::fs::read_dir(picture_dir()) else { return };
    let mut all: Vec<_> = dir.flatten().filter_map(|f| { let m = f.metadata().ok()?; Some((m.modified().ok()?, m.len(), f.path())) }).collect();
    let mut total: u64 = all.iter().map(|f| f.1).sum();
    if total <= MOST { return }
    all.sort_by_key(|f| f.0);
    for (_, size, path) in all {
        if total <= MOST * 3 / 4 { break }
        if std::fs::remove_file(path).is_ok() { total -= size }
    }
}
