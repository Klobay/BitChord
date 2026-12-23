//! BitChord's installer, and its uninstaller, which is the same program without the app inside.
//!
//! - `/S` does the job without a window: exit code 0 when it worked.
//! - `/D=<folder>` installs there.

#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(windows)]
mod system;
#[cfg(windows)]
mod window;
#[cfg(windows)]
mod work;

#[cfg(not(windows))]
fn main() {
    eprintln!("The installer runs on Windows. See the pictures and pack programs beside it.");
}

#[cfg(windows)]
fn main() {
    use bitchord_setup::{engine, payload, ui::Job};
    use std::path::PathBuf;

    unsafe {
        use windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    }
    let mut quiet = false;
    let mut chosen: Option<PathBuf> = None;
    let mut remove: Option<PathBuf> = None;
    let mut arguments = std::env::args_os().skip(1);
    while let Some(argument) = arguments.next() {
        let text = argument.to_string_lossy();
        if text.eq_ignore_ascii_case("/s") {
            quiet = true;
        } else if let Some(folder) = text.strip_prefix("/D=") {
            chosen = Some(folder.into());
        } else if text == "--remove" {
            remove = arguments.next().map(PathBuf::from);
        }
    }
    let fail = |text: &str| -> ! {
        if !quiet {
            system::message(text);
        }
        std::process::exit(1)
    };

    let program = std::env::current_exe().unwrap_or_default();
    let found = std::fs::File::open(&program).and_then(|mut f| payload::find(&mut f));

    // The uninstaller: first from the app's folder, then from a copy of itself outside it.
    if let Ok(None) = found {
        if let Some(folder) = remove {
            if !engine::is_install(&folder) {
                fail("BitChord is not installed in that folder.");
            }
            let code = if quiet {
                work::uninstall(&folder, false, &work::Progress::default()).is_err() as i32
            } else {
                let task = window::Task { job: Job::Uninstall, folder, payload: None, shortcut: false, program: program.clone() };
                window::run(task)
            };
            system::sweep_up(&program);
            std::process::exit(code);
        }
        let Some(folder) = system::own_install(&program) else {
            fail("This download is incomplete. Download the BitChord installer again.");
        };
        if system::step_aside(&program, &folder, quiet).is_err() {
            fail("The uninstaller could not start from the temporary folder.");
        }
        return;
    }
    let Ok(Some(payload)) = found else { fail("The installer could not read its own file.") };

    let installed = system::installed();
    let folder = match (&chosen, &installed) {
        (Some(folder), _) => engine::target_for(folder),
        (None, Some((folder, _))) => folder.clone(),
        _ => system::default_folder().unwrap_or_else(|_| fail("Windows did not say where apps go.")),
    };
    let shortcut = match &installed {
        Some((old, _)) => system::has_desktop_shortcut(old),
        None => true,
    };
    if quiet {
        let result = work::install(&program, &payload, &folder, shortcut, &work::Progress::default());
        std::process::exit(result.is_err() as i32);
    }
    let job = if installed.is_some() || system::msi_folder().is_some() { Job::Update } else { Job::Install };
    std::process::exit(window::run(window::Task { job, folder, payload: Some(payload), shortcut, program }));
}
