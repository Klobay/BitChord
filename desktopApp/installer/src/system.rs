//! What the installer asks of Windows: its list of installed apps, shortcuts, running programs.

use bitchord_setup::engine::{self, MANIFEST, UNINSTALLER};
use std::ffi::OsString;
use std::io;
use std::os::windows::ffi::OsStringExt;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use windows::core::{Interface, GUID, HSTRING, PWSTR};
use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, WAIT_OBJECT_0, WPARAM};
use windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
use windows::Win32::System::ApplicationInstallationAndServicing::MsiEnumRelatedProductsW;
use windows::Win32::System::Com::{
    CoCreateInstance, CoTaskMemFree, IPersistFile, CLSCTX_INPROC_SERVER, STGM_READ,
};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::Registry::*;
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, TerminateProcess, WaitForSingleObject, PROCESS_NAME_WIN32,
    PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE, PROCESS_TERMINATE,
};
use windows::Win32::UI::Shell::{
    FOLDERID_Desktop, FOLDERID_LocalAppData, FOLDERID_Profile, FOLDERID_Programs, FileOpenDialog, IFileOpenDialog,
    IShellItem, IShellLinkW, SHCreateItemFromParsingName, SHGetKnownFolderPath, ShellLink, FOS_FORCEFILESYSTEM,
    FOS_PICKFOLDERS, KF_FLAG_DEFAULT, SIGDN_FILESYSPATH,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetWindowThreadProcessId, IsWindowVisible, PostMessageW, WM_CLOSE,
};

pub const PROGRAM: &str = "BitChord.exe";
const UNINSTALL_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\BitChord";
/// `upgradeUuid` in `desktopApp/build.gradle.kts`, which every MSI of the app carries.
const MSI_FAMILY: &str = "{8F3C1D24-6A2B-4F5E-9C17-2B8D54E0A913}";
/// Where Java keeps the app's preferences, one key for each of its nodes.
const PREFERENCES: &str = r"Software\JavaSoft\Prefs";
const PREFERENCE_NODES: [&str; 2] = ["com.music.bitchord.desktop", "com.music.bitchord.desktop.stats"];
const NO_WINDOW: u32 = 0x0800_0000;

fn error(e: windows::core::Error) -> io::Error {
    io::Error::other(e)
}

pub fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

fn known(id: &GUID) -> io::Result<PathBuf> {
    unsafe {
        let text = SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None).map_err(error)?;
        let path = OsString::from_wide(text.as_wide());
        CoTaskMemFree(Some(text.0 as _));
        Ok(path.into())
    }
}

pub fn home() -> io::Result<PathBuf> {
    known(&FOLDERID_Profile)
}

pub fn default_folder() -> io::Result<PathBuf> {
    Ok(known(&FOLDERID_LocalAppData)?.join("Programs").join(engine::FOLDER))
}

// ── The list of installed apps ──

fn read_value(key: &str, name: &str) -> Option<String> {
    let (key, name) = (HSTRING::from(key), HSTRING::from(name));
    let mut buffer = vec![0u16; 2048];
    let mut bytes = (buffer.len() * 2) as u32;
    let result = unsafe {
        RegGetValueW(HKEY_CURRENT_USER, &key, &name, RRF_RT_REG_SZ, None, Some(buffer.as_mut_ptr() as _), Some(&mut bytes))
    };
    result.is_ok().then(|| {
        let end = buffer.iter().position(|c| *c == 0).unwrap_or(0);
        String::from_utf16_lossy(&buffer[..end])
    })
}

/// The install there already is: where, and which version.
pub fn installed() -> Option<(PathBuf, String)> {
    let folder = PathBuf::from(read_value(UNINSTALL_KEY, "InstallLocation")?);
    let version = read_value(UNINSTALL_KEY, "DisplayVersion").unwrap_or_default();
    engine::is_install(&folder).then_some((folder, version))
}

pub fn register(folder: &Path, version: &str, size: u64) -> io::Result<()> {
    let uninstall = format!("\"{}\"", folder.join(UNINSTALLER).display());
    let today = unsafe { GetLocalTime() };
    let texts = [
        ("DisplayName", "BitChord".to_string()),
        ("DisplayVersion", version.to_string()),
        ("Publisher", "BitChord contributors".to_string()),
        ("DisplayIcon", folder.join(PROGRAM).display().to_string()),
        ("InstallLocation", folder.display().to_string()),
        ("InstallDate", format!("{:04}{:02}{:02}", today.wYear, today.wMonth, today.wDay)),
        ("UninstallString", uninstall.clone()),
        ("QuietUninstallString", format!("{uninstall} /S")),
        ("URLInfoAbout", "https://github.com/Klobay/BitChord".to_string()),
    ];
    let numbers = [("EstimatedSize", (size / 1024) as u32), ("NoModify", 1), ("NoRepair", 1)];
    let key = HSTRING::from(UNINSTALL_KEY);
    for (name, text) in texts {
        let data = wide(&text);
        unsafe {
            RegSetKeyValueW(HKEY_CURRENT_USER, &key, &HSTRING::from(name), REG_SZ.0, Some(data.as_ptr() as _), (data.len() * 2) as u32)
        }
        .ok()
        .map_err(error)?;
    }
    for (name, number) in numbers {
        unsafe {
            RegSetKeyValueW(HKEY_CURRENT_USER, &key, &HSTRING::from(name), REG_DWORD.0, Some(&number as *const u32 as _), 4)
        }
        .ok()
        .map_err(error)?;
    }
    Ok(())
}

/// Takes the app off the list, unless the list is about a copy somewhere else.
pub fn unregister(folder: &Path) {
    if read_value(UNINSTALL_KEY, "InstallLocation").is_some_and(|f| same(Path::new(&f), folder)) {
        unsafe {
            let _ = RegDeleteTreeW(HKEY_CURRENT_USER, &HSTRING::from(UNINSTALL_KEY));
        }
    }
}

pub fn remove_preferences() {
    for node in PREFERENCE_NODES {
        unsafe {
            let _ = RegDeleteTreeW(HKEY_CURRENT_USER, &HSTRING::from(format!(r"{PREFERENCES}\{node}")));
        }
    }
}

fn msi_products() -> Vec<String> {
    let family = HSTRING::from(MSI_FAMILY);
    let mut found = Vec::new();
    for index in 0.. {
        let mut code = [0u16; 39];
        if unsafe { MsiEnumRelatedProductsW(&family, None, index, PWSTR(code.as_mut_ptr())) } != 0 {
            break;
        }
        found.push(String::from_utf16_lossy(&code[..38]));
    }
    found
}

/// Where the MSI put the app, if it is there: the MSI itself, or the setup program this one took
/// over from, which was that MSI in a wrapper.
pub fn msi_folder() -> Option<PathBuf> {
    if msi_products().is_empty() {
        return None;
    }
    Some(known(&FOLDERID_LocalAppData).ok()?.join(engine::FOLDER))
}

/// Takes that copy out, so there are not two. Settings are not part of it and stay.
pub fn remove_msi() {
    let folder = msi_folder();
    for code in msi_products() {
        let _ = Command::new("msiexec").args(["/x", &code, "/qn", "/norestart"]).creation_flags(NO_WINDOW).status();
    }
    // The MSI knows nothing of the one file the app made for itself, and leaves its folder for it.
    if let Some(cache) = folder.map(|f| f.join(engine::CLASS_CACHE)) {
        if engine::remove_file(&cache).is_ok() {
            for left in cache.ancestors().skip(1).take(2) {
                let _ = std::fs::remove_dir(left);
            }
        }
    }
}

// ── Shortcuts ──

fn shortcut_paths() -> io::Result<(PathBuf, PathBuf)> {
    Ok((known(&FOLDERID_Programs)?.join("BitChord.lnk"), known(&FOLDERID_Desktop)?.join("BitChord.lnk")))
}

pub fn has_desktop_shortcut(folder: &Path) -> bool {
    shortcut_paths().is_ok_and(|(_, desktop)| is_ours(&desktop, folder))
}

fn write_shortcut(at: &Path, folder: &Path) -> io::Result<()> {
    unsafe {
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).map_err(error)?;
        let program = folder.join(PROGRAM);
        link.SetPath(&HSTRING::from(program.as_os_str())).map_err(error)?;
        link.SetWorkingDirectory(&HSTRING::from(folder.as_os_str())).map_err(error)?;
        link.SetIconLocation(&HSTRING::from(program.as_os_str()), 0).map_err(error)?;
        link.SetDescription(&HSTRING::from("BitChord")).map_err(error)?;
        let file: IPersistFile = link.cast().map_err(error)?;
        file.Save(&HSTRING::from(at.as_os_str()), true).map_err(error)
    }
}

/// Whether the shortcut `at` opens something in `folder`.
fn is_ours(at: &Path, folder: &Path) -> bool {
    if !at.is_file() {
        return false;
    }
    let target = unsafe {
        (|| -> windows::core::Result<PathBuf> {
            let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
            link.cast::<IPersistFile>()?.Load(&HSTRING::from(at.as_os_str()), STGM_READ)?;
            let mut buffer = [0u16; 1024];
            link.GetPath(&mut buffer, std::ptr::null_mut(), 0)?;
            let end = buffer.iter().position(|c| *c == 0).unwrap_or(0);
            Ok(OsString::from_wide(&buffer[..end]).into())
        })()
    };
    target.is_ok_and(|t| within(&t, folder))
}

pub fn add_shortcuts(folder: &Path, desktop: bool) -> io::Result<()> {
    let (menu, on_desktop) = shortcut_paths()?;
    write_shortcut(&menu, folder)?;
    if desktop {
        write_shortcut(&on_desktop, folder)
    } else {
        if is_ours(&on_desktop, folder) {
            let _ = std::fs::remove_file(on_desktop);
        }
        Ok(())
    }
}

pub fn remove_shortcuts(folder: &Path) {
    if let Ok((menu, desktop)) = shortcut_paths() {
        for link in [menu, desktop] {
            if is_ours(&link, folder) {
                let _ = std::fs::remove_file(link);
            }
        }
    }
}

// ── Running programs ──

fn plain(path: &Path) -> String {
    let text = path.to_string_lossy().replace('/', "\\").to_lowercase();
    text.trim_start_matches(r"\\?\").trim_end_matches('\\').to_string()
}

pub fn same(a: &Path, b: &Path) -> bool {
    plain(a) == plain(b)
}

fn within(path: &Path, folder: &Path) -> bool {
    plain(path).starts_with(&format!("{}\\", plain(folder)))
}

/// The programs running out of `folder`, this one aside.
pub fn running_in(folder: &Path) -> Vec<u32> {
    let mut found = Vec::new();
    unsafe {
        let Ok(all) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return found };
        let mut entry = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut more = Process32FirstW(all, &mut entry).is_ok();
        while more {
            let id = entry.th32ProcessID;
            if id != std::process::id() {
                if let Ok(process) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, id) {
                    let mut name = [0u16; 1024];
                    let mut length = name.len() as u32;
                    if QueryFullProcessImageNameW(process, PROCESS_NAME_WIN32, PWSTR(name.as_mut_ptr()), &mut length).is_ok()
                        && within(Path::new(&OsString::from_wide(&name[..length as usize])), folder)
                    {
                        found.push(id);
                    }
                    let _ = CloseHandle(process);
                }
            }
            more = Process32NextW(all, &mut entry).is_ok();
        }
        let _ = CloseHandle(all);
    }
    found
}

/// Asks the app to close, as its own close button would, and ends it if it has not after a while.
pub fn close_running(folder: &Path) -> bool {
    unsafe extern "system" fn ask(window: HWND, ids: LPARAM) -> windows::core::BOOL {
        let ids = unsafe { &*(ids.0 as *const Vec<u32>) };
        let mut id = 0;
        unsafe {
            GetWindowThreadProcessId(window, Some(&mut id));
            if ids.contains(&id) && IsWindowVisible(window).as_bool() {
                let _ = PostMessageW(Some(window), WM_CLOSE, WPARAM(0), LPARAM(0));
            }
        }
        true.into()
    }
    let ids = running_in(folder);
    if ids.is_empty() {
        return true;
    }
    unsafe {
        let _ = EnumWindows(Some(ask), LPARAM(&ids as *const _ as isize));
    }
    for _ in 0..25 {
        if running_in(folder).is_empty() {
            return true;
        }
        std::thread::sleep(std::time::Duration::from_millis(200));
    }
    for id in running_in(folder) {
        unsafe {
            if let Ok(process) = OpenProcess(PROCESS_TERMINATE | PROCESS_SYNCHRONIZE, false, id) {
                let _ = TerminateProcess(process, 0);
                let _ = WaitForSingleObject(process, 3000) == WAIT_OBJECT_0;
                let _ = CloseHandle(process);
            }
        }
    }
    running_in(folder).is_empty()
}

pub fn launch(folder: &Path) -> io::Result<()> {
    Command::new(folder.join(PROGRAM)).current_dir(folder).spawn().map(drop)
}

/// Free bytes on the drive `path` is or will be on.
pub fn free_space(path: &Path) -> Option<u64> {
    let there = path.ancestors().find(|p| p.is_dir())?;
    let mut free = 0;
    unsafe { GetDiskFreeSpaceExW(&HSTRING::from(there.as_os_str()), Some(&mut free), None, None) }.ok()?;
    Some(free)
}

/// Windows' own folder picker, starting at the nearest folder to `from` that exists.
pub fn choose_folder(owner: HWND, from: &Path) -> Option<PathBuf> {
    unsafe {
        let dialog: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        dialog.SetOptions(dialog.GetOptions().ok()? | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM).ok()?;
        dialog.SetTitle(&HSTRING::from("Choose where to install BitChord")).ok()?;
        if let Some(near) = from.ancestors().find(|p| p.is_dir()) {
            if let Ok(item) = SHCreateItemFromParsingName::<_, _, IShellItem>(&HSTRING::from(near.as_os_str()), None) {
                let _ = dialog.SetFolder(&item);
            }
        }
        dialog.Show(Some(owner)).ok()?;
        let text = dialog.GetResult().ok()?.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let path = OsString::from_wide(text.as_wide());
        CoTaskMemFree(Some(text.0 as _));
        Some(path.into())
    }
}

// ── The uninstaller's own file ──

/// Runs a copy of the uninstaller from the temporary folder, since a program cannot delete itself.
pub fn step_aside(program: &Path, folder: &Path, quiet: bool) -> io::Result<()> {
    let away = std::env::temp_dir().join(format!("BitChord-uninstall-{}", std::process::id()));
    std::fs::create_dir_all(&away)?;
    let copy = away.join(UNINSTALLER);
    std::fs::copy(program, &copy)?;
    let mut command = Command::new(copy);
    command.arg("--remove").arg(folder).current_dir(&away);
    if quiet {
        command.arg("/S");
    }
    command.spawn().map(drop)
}

/// Deletes that copy a moment after it has closed. Only ever this one file and its emptied folder.
pub fn sweep_up(program: &Path) {
    let Some(away) = program.parent() else { return };
    if !away.file_name().is_some_and(|n| n.to_string_lossy().starts_with("BitChord-uninstall-")) {
        return;
    }
    let line = format!(
        "/d /s /c \"ping -n 3 127.0.0.1 >nul & del /q \"{}\" & rmdir \"{}\"\"",
        program.display(),
        away.display()
    );
    let _ = Command::new("cmd").raw_arg(line).current_dir(std::env::temp_dir()).creation_flags(NO_WINDOW).spawn();
}

/// The install this program is the uninstaller of, if it is one.
pub fn own_install(program: &Path) -> Option<PathBuf> {
    let folder = program.parent()?;
    folder.join(MANIFEST).is_file().then(|| folder.to_path_buf())
}

pub fn message(text: &str) {
    use windows::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR};
    unsafe {
        MessageBoxW(None, &HSTRING::from(text), &HSTRING::from("BitChord Setup"), MB_ICONERROR);
    }
}
