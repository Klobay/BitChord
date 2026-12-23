//! Putting the app's files in place and taking them away again.
//!
//! Nothing here deletes a file it did not put there. An install writes down all that it made, in
//! [`MANIFEST`], and both an update and the uninstaller go by that list; anything else found in the
//! folder is the user's and is left where it is.

use crate::payload::{self, Payload};
use std::collections::BTreeSet;
use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};

pub const MANIFEST: &str = "installed-files.txt";
pub const UNINSTALLER: &str = "Uninstall.exe";
/// What Java keeps of the app's classes so that it opens faster. It comes with the app, and the app
/// writes it anew if it doesn't fit, so it is ours whether or not it was unpacked. The name is the
/// one in the app's build file.
pub const CLASS_CACHE: &str = "app/bitchord.jsa";
/// The folder the app goes in, unless the chosen one is already an install of it.
pub const FOLDER: &str = "BitChord";

/// Renames, giving a virus scanner a moment to let go of files that were written a second ago.
fn rename(from: &Path, to: &Path) -> io::Result<()> {
    let mut tries = 0;
    loop {
        match fs::rename(from, to) {
            Err(e) if e.kind() == io::ErrorKind::PermissionDenied && tries < 12 => {
                tries += 1;
                std::thread::sleep(std::time::Duration::from_millis(250));
            }
            done => return done,
        }
    }
}

/// Deletes a file, marked read-only or not: Java marks [`CLASS_CACHE`] so.
pub fn remove_file(path: &Path) -> io::Result<()> {
    let Err(e) = fs::remove_file(path) else { return Ok(()) };
    if e.kind() != io::ErrorKind::PermissionDenied {
        return Err(e);
    }
    let mut permissions = fs::metadata(path)?.permissions();
    #[allow(clippy::permissions_set_readonly_false)]
    permissions.set_readonly(false);
    fs::set_permissions(path, permissions)?;
    fs::remove_file(path)
}

fn lines(path: &Path) -> io::Result<Vec<String>> {
    Ok(fs::read_to_string(path)?.lines().filter(|l| !l.is_empty()).map(String::from).collect())
}

pub fn is_install(folder: &Path) -> bool {
    folder.join(MANIFEST).is_file()
}

/// Where the app goes when the user picks `chosen`: a folder of its own, so that choosing the
/// desktop or a drive never scatters files across it.
pub fn target_for(chosen: &Path) -> PathBuf {
    let own = chosen.file_name().is_some_and(|n| n.eq_ignore_ascii_case(FOLDER));
    if own || is_install(chosen) {
        chosen.to_path_buf()
    } else {
        chosen.join(FOLDER)
    }
}

/// A folder beside `target` that did not exist a moment ago, so what is in it is ours.
fn beside(target: &Path, what: &str) -> io::Result<PathBuf> {
    let parent = target.parent().ok_or_else(|| io::Error::from(io::ErrorKind::InvalidInput))?;
    fs::create_dir_all(parent)?;
    let name = target.file_name().unwrap_or_default().to_string_lossy().into_owned();
    for n in 0.. {
        let path = parent.join(format!("{name}.{what}-{}-{n}", std::process::id()));
        match fs::create_dir(&path) {
            Ok(()) => return Ok(path),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
    unreachable!()
}

/// Clears folders [`beside`] made for an install that was cut short, or that a program kept a file
/// of open. An old version's folder goes by its list like any other.
fn clear_leftovers(target: &Path) {
    let Some(entries) = target.parent().and_then(|p| fs::read_dir(p).ok()) else { return };
    let name = target.file_name().unwrap_or_default().to_string_lossy();
    for entry in entries.flatten() {
        let file_name = entry.file_name();
        let numbered = |what: &str| {
            let rest = file_name.to_str()?.strip_prefix(&*name)?.strip_prefix(what)?;
            let (process, n) = rest.split_once('-')?;
            let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
            (digits(process) && digits(n)).then_some(())
        };
        if numbered(".installing-").is_some() {
            let _ = fs::remove_dir_all(entry.path());
        } else if numbered(".previous-").is_some() {
            let _ = remove_listed(&entry.path(), &mut |_, _| {});
        }
    }
}

/// The new version, unpacked beside the old one, which is still untouched. Dropping it without
/// [`Staged::commit`] removes it again.
pub struct Staged {
    folder: PathBuf,
    committed: bool,
}

impl Drop for Staged {
    fn drop(&mut self) {
        if !self.committed {
            let _ = fs::remove_dir_all(&self.folder);
        }
    }
}

impl Staged {
    pub fn unpack(
        exe: &mut File,
        payload: &Payload,
        target: &Path,
        on_bytes: &mut dyn FnMut(u64) -> bool,
    ) -> io::Result<Staged> {
        clear_leftovers(target);
        let staged = Staged { folder: beside(target, "installing")?, committed: false };
        let mut files = payload::unpack(exe, payload, &staged.folder, on_bytes)?;
        // The uninstaller is this program without the app inside it.
        use std::io::{Read, Seek};
        exe.rewind()?;
        io::copy(&mut exe.take(payload.start), &mut File::create(staged.folder.join(UNINSTALLER))?)?;
        files.push(UNINSTALLER.into());
        if !files.iter().any(|name| name == CLASS_CACHE) {
            files.push(CLASS_CACHE.into());
        }
        files.push(MANIFEST.into());
        fs::write(staged.folder.join(MANIFEST), files.join("\n"))?;
        Ok(staged)
    }

    /// Swaps the new version in. Two renames, so a failure leaves the old one as it was.
    pub fn commit(mut self, target: &Path) -> io::Result<()> {
        if !target.exists() {
            rename(&self.folder, target)?;
            self.committed = true;
            return Ok(());
        }
        let previous = beside(target, "previous")?;
        fs::remove_dir(&previous)?;
        rename(target, &previous)?;
        if let Err(e) = rename(&self.folder, target) {
            rename(&previous, target)?;
            return Err(e);
        }
        self.committed = true;
        // The new version is in place whatever happens below; a file that will not go is litter.
        let _ = remove_listed(&previous, &mut |_, _| {});
        let _ = move_into(&previous, target);
        Ok(())
    }
}

/// Moves what is left in `from` to the same place in `to`, never over anything there.
fn move_into(from: &Path, to: &Path) -> io::Result<()> {
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let there = to.join(entry.file_name());
        if !there.exists() {
            fs::rename(entry.path(), there)?;
        } else if entry.file_type()?.is_dir() && there.is_dir() {
            move_into(&entry.path(), &there)?;
        }
    }
    fs::remove_dir(from)
}

/// Deletes the files on `folder`'s list and the folders that empties. Returns how many files would
/// not go. The list itself goes last, and stays if anything did, so the uninstaller can be run again.
pub fn remove_listed(folder: &Path, on_file: &mut dyn FnMut(usize, usize)) -> io::Result<usize> {
    let files = lines(&folder.join(MANIFEST))?;
    let mut folders = BTreeSet::new();
    let mut stuck = 0;
    for (index, name) in files.iter().enumerate() {
        // A folder is listed with a slash at its end, since one can come empty.
        let (path, is_folder) = name.strip_suffix('/').map_or((name.as_str(), false), |n| (n, true));
        let Ok(relative) = payload::safe_relative(path) else { continue };
        for parent in relative.ancestors().skip(1).filter(|p| !p.as_os_str().is_empty()) {
            folders.insert(parent.to_path_buf());
        }
        if is_folder {
            folders.insert(relative);
        } else if name != MANIFEST {
            let path = folder.join(&relative);
            match remove_file(&path) {
                Ok(()) => {}
                Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                Err(_) => stuck += 1,
            }
        }
        on_file(index + 1, files.len());
    }
    // Children sort after their parents, so backwards empties from the inside out.
    for relative in folders.iter().rev() {
        let _ = fs::remove_dir(folder.join(relative));
    }
    if stuck == 0 {
        fs::remove_file(folder.join(MANIFEST))?;
        let _ = fs::remove_dir(folder);
    }
    Ok(stuck)
}

/// The app's own settings, history and cache, under `home`. Downloaded songs are in Music and are
/// not among them.
pub fn data_folders(home: &Path) -> [PathBuf; 3] {
    [".local/share/bitchord", ".local/state/bitchord", ".cache/bitchord"].map(|p| home.join(p))
}

pub fn remove_data(home: &Path) -> io::Result<()> {
    for folder in data_folders(home) {
        match fs::remove_dir_all(&folder) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
            _ => {}
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};

    struct Temp(PathBuf);
    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn temp() -> Temp {
        static N: AtomicU32 = AtomicU32::new(0);
        let n = N.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!("bitchord-setup-test-{}-{n}", std::process::id()));
        fs::create_dir_all(&path).unwrap();
        Temp(path)
    }

    fn put(folder: &Path, name: &str, text: &str) {
        let path = folder.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn read(folder: &Path, name: &str) -> String {
        fs::read_to_string(folder.join(name)).unwrap()
    }

    /// A setup.exe holding `files`.
    fn setup(root: &Path, version: &str, files: &[(&str, &str)]) -> PathBuf {
        let app = root.join(format!("app-{version}"));
        for (name, text) in files {
            put(&app, name, text);
            let when = std::time::UNIX_EPOCH + std::time::Duration::new(1_600_000_001, 5_000_000);
            File::options().write(true).open(app.join(name)).unwrap().set_modified(when).unwrap();
        }
        put(root, "program", "the program");
        let out = root.join(format!("setup-{version}.exe"));
        payload::pack(&root.join("program"), &app, version, &out, 3).unwrap();
        out
    }

    fn install(setup: &Path, target: &Path) -> io::Result<()> {
        let mut exe = File::open(setup)?;
        let payload = payload::find(&mut exe)?.expect("a payload");
        Staged::unpack(&mut exe, &payload, target, &mut |_| true)?.commit(target)
    }

    fn names(folder: &Path) -> Vec<String> {
        let mut all: Vec<_> =
            fs::read_dir(folder).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
        all.sort();
        all
    }

    #[test]
    fn installs_every_file_and_the_uninstaller() {
        let t = temp();
        let exe = setup(&t.0, "1.0", &[("BitChord.exe", "one"), ("app/lib/a.jar", "jar"), ("empty.txt", "")]);
        let target = t.0.join("Programs/BitChord");
        install(&exe, &target).unwrap();
        assert_eq!(read(&target, "BitChord.exe"), "one");
        assert_eq!(read(&target, "app/lib/a.jar"), "jar");
        assert_eq!(read(&target, "empty.txt"), "");
        // As old as it was when it was packed, to the second.
        let changed = |f: PathBuf| fs::metadata(f).unwrap().modified().unwrap().duration_since(std::time::UNIX_EPOCH).unwrap();
        assert_eq!(changed(target.join("app/lib/a.jar")).as_secs(), 1_600_000_001);
        assert_eq!(read(&target, UNINSTALLER), "the program");
        assert_eq!(names(target.parent().unwrap()), ["BitChord"]);
        // And the uninstaller knows it is one.
        assert_eq!(payload::find(&mut File::open(target.join(UNINSTALLER)).unwrap()).unwrap(), None);
    }

    #[test]
    fn an_update_drops_old_files_and_keeps_the_users() {
        let t = temp();
        let target = t.0.join("BitChord");
        install(&setup(&t.0, "1", &[("BitChord.exe", "one"), ("app/old.jar", "x"), ("app/same.jar", "1")]), &target).unwrap();
        put(&target, "app/mine.txt", "mine");
        put(&target, "notes/todo.txt", "todo");
        install(&setup(&t.0, "2", &[("BitChord.exe", "two"), ("app/same.jar", "2")]), &target).unwrap();
        assert_eq!(read(&target, "BitChord.exe"), "two");
        assert_eq!(read(&target, "app/same.jar"), "2");
        assert!(!target.join("app/old.jar").exists());
        assert_eq!(read(&target, "app/mine.txt"), "mine");
        assert_eq!(read(&target, "notes/todo.txt"), "todo");
        assert!(!names(&t.0).iter().any(|n| n.contains("previous") || n.contains("installing")));
    }

    #[test]
    fn cancelling_leaves_the_old_version_alone() {
        let t = temp();
        let target = t.0.join("BitChord");
        install(&setup(&t.0, "1", &[("BitChord.exe", "one")]), &target).unwrap();
        let mut exe = File::open(setup(&t.0, "2", &[("BitChord.exe", "two")])).unwrap();
        let payload = payload::find(&mut exe).unwrap().unwrap();
        let stopped = Staged::unpack(&mut exe, &payload, &target, &mut |_| false).err().unwrap();
        assert_eq!(stopped.kind(), io::ErrorKind::Interrupted);
        assert_eq!(read(&target, "BitChord.exe"), "one");
        assert!(!names(&t.0).iter().any(|n| n.contains("installing")));
    }

    #[test]
    fn a_damaged_download_changes_nothing() {
        let t = temp();
        let target = t.0.join("BitChord");
        install(&setup(&t.0, "1", &[("BitChord.exe", "one")]), &target).unwrap();
        let exe = setup(&t.0, "2", &[("BitChord.exe", &"two".repeat(5000))]);
        let mut bytes = fs::read(&exe).unwrap();
        let middle = "the program".len() + 25;
        bytes[middle] ^= 0x55;
        fs::write(&exe, &bytes).unwrap();
        assert_eq!(install(&exe, &target).unwrap_err().kind(), io::ErrorKind::InvalidData);
        assert_eq!(read(&target, "BitChord.exe"), "one");
        // Cut short, it is not an installer at all.
        fs::write(&exe, &bytes[..bytes.len() - 40]).unwrap();
        assert_eq!(payload::find(&mut File::open(&exe).unwrap()).unwrap(), None);
    }

    #[test]
    fn a_signature_after_the_payload_is_fine() {
        let t = temp();
        let exe = setup(&t.0, "3.1-beta1", &[("a", "b")]);
        let mut bytes = fs::read(&exe).unwrap();
        bytes.extend([7u8; 9000]);
        fs::write(&exe, bytes).unwrap();
        let found = payload::find(&mut File::open(&exe).unwrap()).unwrap().unwrap();
        assert_eq!((found.version.as_str(), found.size), ("3.1-beta1", 1));
    }

    #[test]
    fn uninstalling_takes_only_what_was_installed() {
        let t = temp();
        let target = t.0.join("BitChord");
        let exe = setup(&t.0, "1", &[("BitChord.exe", "one"), ("app/lib/a.jar", "jar")]);
        install(&exe, &target).unwrap();
        put(&target, "app/mine.txt", "mine");
        // The app has been opened and closed since.
        put(&target, CLASS_CACHE, "classes");
        let mut cache = fs::metadata(target.join(CLASS_CACHE)).unwrap().permissions();
        cache.set_readonly(true);
        fs::set_permissions(target.join(CLASS_CACHE), cache).unwrap();
        let mut last = (0, 0);
        assert_eq!(remove_listed(&target, &mut |a, b| last = (a, b)).unwrap(), 0);
        assert_eq!(last, (7, 7));
        assert_eq!(names(&target), ["app"]);
        assert_eq!(names(&target.join("app")), ["mine.txt"]);
        // With nothing of the user's in it, the folder goes too.
        let clean = t.0.join("Other/BitChord");
        install(&exe, &clean).unwrap();
        remove_listed(&clean, &mut |_, _| {}).unwrap();
        assert!(!clean.exists());
    }

    #[test]
    fn a_tampered_list_cannot_reach_outside_the_folder() {
        let t = temp();
        put(&t.0, "precious.txt", "keep");
        let target = t.0.join("BitChord");
        put(&target, MANIFEST, "../precious.txt\nC:/x\n/etc/x\na\\..\\..\\precious.txt");
        remove_listed(&target, &mut |_, _| {}).unwrap();
        assert_eq!(read(&t.0, "precious.txt"), "keep");
        assert!(remove_listed(&t.0, &mut |_, _| {}).is_err(), "no list, nothing to remove");
    }

    #[test]
    fn a_chosen_folder_gets_one_of_its_own_inside() {
        let t = temp();
        assert_eq!(target_for(&t.0), t.0.join("BitChord"));
        assert_eq!(target_for(&t.0.join("bitchord")), t.0.join("bitchord"));
        put(&t.0.join("Music app"), MANIFEST, "a");
        assert_eq!(target_for(&t.0.join("Music app")), t.0.join("Music app"));
    }

    #[test]
    fn forgetting_the_user_leaves_everything_else_in_home() {
        let t = temp();
        for name in [".local/share/bitchord/a/b", ".local/state/bitchord/log", ".cache/bitchord/media/x"] {
            put(&t.0, name, "x");
        }
        for name in [".local/share/other/x", "Music/BitChord/song.flac", ".cache/y"] {
            put(&t.0, name, "keep");
        }
        remove_data(&t.0).unwrap();
        remove_data(&t.0).unwrap();
        assert!(data_folders(&t.0).iter().all(|f| !f.exists()));
        for name in [".local/share/other/x", "Music/BitChord/song.flac", ".cache/y"] {
            assert_eq!(read(&t.0, name), "keep");
        }
    }

    #[test]
    fn leftovers_of_an_earlier_install_are_cleared_and_nothing_else() {
        let t = temp();
        let target = t.0.join("BitChord");
        put(&t.0, "BitChord.installing-12-0/half.jar", "x");
        put(&t.0, "BitChord.previous-12-0/old.jar", "x");
        put(&t.0, "BitChord.previous-12-0/notes.txt", "mine");
        put(&t.0, &format!("BitChord.previous-12-0/{MANIFEST}"), &format!("old.jar\n{MANIFEST}"));
        put(&t.0, "BitChord.previous-copy/old.jar", "mine");
        put(&t.0, "BitChord.installing-mine/half.jar", "mine");
        clear_leftovers(&target);
        assert!(!t.0.join("BitChord.installing-12-0").exists());
        assert!(!t.0.join("BitChord.previous-12-0/old.jar").exists());
        assert_eq!(read(&t.0, "BitChord.previous-12-0/notes.txt"), "mine");
        assert_eq!(read(&t.0, "BitChord.previous-copy/old.jar"), "mine");
        assert_eq!(read(&t.0, "BitChord.installing-mine/half.jar"), "mine");
    }

    #[test]
    fn a_folder_that_came_empty_goes_too() {
        let t = temp();
        let target = t.0.join("BitChord");
        let app = t.0.join("app");
        put(&app, "BitChord.exe", "one");
        fs::create_dir_all(app.join("runtime/empty/deeper")).unwrap();
        fs::write(t.0.join("program"), "the program").unwrap();
        let exe = t.0.join("setup.exe");
        payload::pack(&t.0.join("program"), &app, "1", &exe, 1).unwrap();
        install(&exe, &target).unwrap();
        assert!(target.join("runtime/empty/deeper").is_dir());
        assert_eq!(remove_listed(&target, &mut |_, _| {}).unwrap(), 0);
        assert!(!target.exists());
    }
}
