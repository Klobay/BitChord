//! The system's own window for choosing a folder. Waits until it is closed, so not for the window's thread.
use std::path::PathBuf;

#[cfg(windows)]
pub fn choose_folder(title: &str, from: &str) -> Option<PathBuf> {
    use windows::core::HSTRING;
    use windows::Win32::System::Com::*;
    use windows::Win32::UI::Shell::*;
    unsafe {
        let ready = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let ask = || -> windows::core::Result<PathBuf> {
            let d: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
            d.SetOptions(d.GetOptions()? | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM)?;
            d.SetTitle(&HSTRING::from(title))?;
            if !from.is_empty() {
                if let Ok(at) = SHCreateItemFromParsingName::<_, _, IShellItem>(&HSTRING::from(from), None) { d.SetFolder(&at)? }
            }
            d.Show(None)?;
            let name = d.GetResult()?.GetDisplayName(SIGDN_FILESYSPATH)?;
            let path = PathBuf::from(name.to_hstring().to_os_string());
            CoTaskMemFree(Some(name.0 as _));
            Ok(path)
        };
        let out = ask().ok();
        if ready.is_ok() { CoUninitialize() }
        out
    }
}
#[cfg(not(windows))]
pub fn choose_folder(title: &str, from: &str) -> Option<PathBuf> {
    let mut ask = std::process::Command::new("zenity");
    ask.args(["--file-selection", "--directory", "--title", title]);
    if !from.is_empty() { ask.arg(format!("--filename={from}/")); }
    let out = ask.output().ok().filter(|o| o.status.success())?;
    let path = String::from_utf8(out.stdout).ok()?;
    Some(path.trim_end_matches('\n').into()).filter(|p: &PathBuf| p.is_dir())
}
