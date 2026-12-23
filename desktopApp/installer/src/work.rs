//! The jobs themselves, start to finish, on a thread of their own. The window only watches.

use crate::system;
use bitchord_setup::engine::{self, Staged};
use bitchord_setup::payload::Payload;
use bitchord_setup::ui;
use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};

/// Room asked for beyond the app itself.
const SPARE: u64 = 50_000_000;

#[derive(Default)]
pub struct Progress {
    /// Thousandths.
    pub part: AtomicU32,
    pub settled: AtomicBool,
    pub stop: AtomicBool,
}

pub enum Failure {
    Cancelled,
    NoSpace(u64),
    InUse,
    NotAllowed(PathBuf),
    Damaged,
    Other(io::Error),
}

impl Failure {
    /// A heading, what to do about it, and whether trying again could help.
    pub fn words(&self) -> (String, String, bool) {
        let (title, body, again): (&str, String, bool) = match self {
            Failure::Cancelled => ("Cancelled", "Nothing was changed.".into(), true),
            Failure::NoSpace(bytes) => (
                "Not enough space",
                format!("BitChord needs {} free on this drive.", ui::megabytes(*bytes)),
                true,
            ),
            Failure::InUse => (
                "Some files are in use",
                "Close BitChord and any window that is showing its folder, then try again.".into(),
                true,
            ),
            Failure::NotAllowed(folder) => (
                "That folder is off limits",
                format!("Windows will not let BitChord write to {}. Start again and choose another folder.", folder.display()),
                false,
            ),
            Failure::Damaged => (
                "The download is damaged",
                "Download the installer again. Nothing on this PC was changed.".into(),
                false,
            ),
            Failure::Other(e) => ("Something went wrong", format!("{e}"), true),
        };
        (title.into(), body, again)
    }
}

fn why(e: io::Error, folder: &Path) -> Failure {
    match (e.kind(), e.raw_os_error()) {
        (io::ErrorKind::Interrupted, None) => Failure::Cancelled,
        // Sharing and lock violations.
        (_, Some(32 | 33)) => Failure::InUse,
        (io::ErrorKind::StorageFull, _) | (_, Some(39 | 112)) => Failure::NoSpace(SPARE),
        (io::ErrorKind::PermissionDenied, _) => Failure::NotAllowed(folder.to_path_buf()),
        (io::ErrorKind::InvalidData | io::ErrorKind::UnexpectedEof, _) => Failure::Damaged,
        _ => Failure::Other(e),
    }
}

pub fn install(program: &Path, payload: &Payload, folder: &Path, desktop: bool, progress: &Progress) -> Result<(), Failure> {
    let needed = payload.size + SPARE;
    if system::free_space(folder).is_some_and(|free| free < needed) {
        return Err(Failure::NoSpace(needed));
    }
    let explain = |e| why(e, folder);
    let mut exe = File::open(program).map_err(explain)?;
    let staged = Staged::unpack(&mut exe, payload, folder, &mut |bytes| {
        let copied = bytes as f32 / payload.size.max(1) as f32;
        progress.part.store((copied * ui::COPYING * 1000.0) as u32, Relaxed);
        !progress.stop.load(Relaxed)
    })
    .map_err(explain)?;
    progress.settled.store(true, Relaxed);
    let moved = system::installed().map(|(old, _)| old).filter(|old| !system::same(old, folder));
    if let Some(old) = system::msi_folder() {
        if !system::close_running(&old) {
            return Err(Failure::InUse);
        }
        system::remove_msi();
    }
    progress.part.store(960, Relaxed);
    if !system::running_in(folder).is_empty() && !system::close_running(folder) {
        return Err(Failure::InUse);
    }
    staged.commit(folder).map_err(|e| match why(e, folder) {
        // The folder took the new files a moment ago, so it is not a matter of permission.
        Failure::NotAllowed(_) => Failure::InUse,
        other => other,
    })?;
    progress.part.store(980, Relaxed);
    if let Some(old) = moved {
        // The list below can only name one copy, so the other would be left with no way to remove it.
        system::remove_shortcuts(&old);
        if system::close_running(&old) {
            let _ = engine::remove_listed(&old, &mut |_, _| {});
        }
    }
    system::add_shortcuts(folder, desktop).map_err(explain)?;
    system::register(folder, &payload.version, payload.size).map_err(explain)?;
    progress.part.store(1000, Relaxed);
    Ok(())
}

pub fn uninstall(folder: &Path, forget: bool, progress: &Progress) -> Result<(), Failure> {
    progress.settled.store(true, Relaxed);
    if !system::close_running(folder) {
        return Err(Failure::InUse);
    }
    // Before the files, while the shortcuts can still be told to be this copy's.
    system::remove_shortcuts(folder);
    let stuck = engine::remove_listed(folder, &mut |done, all| {
        progress.part.store((done * 940 / all.max(1)) as u32, Relaxed);
    })
    .map_err(|e| why(e, folder))?;
    if stuck > 0 {
        return Err(Failure::InUse);
    }
    system::unregister(folder);
    if forget {
        system::remove_preferences();
        system::home().and_then(|home| engine::remove_data(&home)).map_err(|e| why(e, folder))?;
    }
    progress.part.store(1000, Relaxed);
    Ok(())
}
