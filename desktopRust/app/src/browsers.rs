//! Being signed in to YouTube Music in a browser of this computer, for signing in here with the same session.
//! Only the Firefox family: the others keep their cookies so that no other program can read them.
use std::path::{Path, PathBuf};

#[derive(Clone, PartialEq, Debug)]
pub struct Browser { pub label: String, pub file: PathBuf }
const FILE: &str = "cookies.sqlite";

fn roots() -> Vec<(&'static str, PathBuf)> {
    if cfg!(windows) {
        let Some(base) = std::env::var_os("APPDATA").map(PathBuf::from) else { return vec![] };
        [("Firefox", "Mozilla/Firefox/Profiles"), ("LibreWolf", "librewolf/Profiles"), ("Waterfox", "Waterfox/Profiles"), ("Zen", "zen/Profiles")].map(|(n, p)| (n, base.join(p))).into()
    } else {
        let Some(base) = std::env::var_os("HOME").map(PathBuf::from) else { return vec![] };
        [("Firefox", ".mozilla/firefox"), ("Firefox", ".var/app/org.mozilla.firefox/.mozilla/firefox"), ("LibreWolf", ".librewolf"), ("Zen", ".zen")].map(|(n, p)| (n, base.join(p))).into()
    }
}
pub fn all() -> Vec<Browser> {
    let mut out: Vec<Browser> = roots().into_iter().flat_map(|(name, root)| {
        std::fs::read_dir(root).into_iter().flatten().flatten().map(|d| d.path()).filter(|d| d.join(FILE).is_file())
            .map(move |d| Browser { label: format!("{name} · {}", d.file_name().unwrap_or_default().to_string_lossy()), file: d.join(FILE) }).collect::<Vec<_>>()
    }).collect();
    out.sort_by(|a, b| a.label.cmp(&b.label));
    out
}
/// The session kept there: nothing when nobody is signed in.
pub fn session(b: &Browser) -> Result<Option<String>, String> {
    let dir = std::env::temp_dir().join(format!("bitchord-cookies-{:x}", bcore::text::random()));
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let out = read(&b.file, &dir);
    let _ = std::fs::remove_dir_all(&dir);
    Ok(out?.filter(|c| bcore::yt::client::can_sign(c)))
}
fn read(file: &Path, dir: &Path) -> Result<Option<String>, String> {
    // The browser may be writing to its own, so a copy is read, with what it has not yet put in its place.
    let copy = dir.join(FILE);
    std::fs::copy(file, &copy).map_err(|e| e.to_string())?;
    let beside = |f: &Path| { let mut n = f.as_os_str().to_owned(); n.push("-wal"); PathBuf::from(n) };
    if beside(file).is_file() { let _ = std::fs::copy(beside(file), beside(&copy)); }
    (|| {
        let db = rusqlite::Connection::open(&copy)?;
        let mut q = db.prepare("SELECT name, value FROM moz_cookies WHERE host LIKE '%youtube.com'")?;
        let all = q.query_map([], |r| Ok(format!("{}={}", r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?.collect::<Result<Vec<_>, _>>()?;
        Ok((!all.is_empty()).then(|| all.join("; ")))
    })().map_err(|e: rusqlite::Error| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn finds_who_is_signed_in() {
        let dir = std::env::temp_dir().join(format!("bitchord-test-{:x}", bcore::text::random()));
        std::fs::create_dir_all(&dir).unwrap();
        let b = Browser { label: "Firefox".into(), file: dir.join(FILE) };
        let db = rusqlite::Connection::open(&b.file).unwrap();
        db.execute_batch("PRAGMA journal_mode=WAL; CREATE TABLE moz_cookies (host TEXT, name TEXT, value TEXT);").unwrap();
        assert_eq!(session(&b), Ok(None));
        db.execute_batch("INSERT INTO moz_cookies VALUES ('.youtube.com','SID','x'), ('.google.com','SAPISID','no');").unwrap();
        assert_eq!(session(&b), Ok(None));
        db.execute_batch("INSERT INTO moz_cookies VALUES ('.youtube.com','SAPISID','a/b');").unwrap();
        assert_eq!(session(&b), Ok(Some("SID=x; SAPISID=a/b".into())));
        drop(db);
        std::fs::remove_dir_all(dir).unwrap();
        assert!(session(&b).is_err());
    }
}
