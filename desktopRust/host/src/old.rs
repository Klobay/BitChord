//! What the earlier app, which ran on Java, kept: Java writes its preferences to the registry.

/// Everything under one of its names, as it was written. Nothing when it was never there.
pub fn kept(node: &str) -> Vec<(String, String)> { way::read(node) }

/// Java writes capitals, slashes and what isn't ASCII in a way of its own, as the registry doesn't tell
/// all of them apart.
#[cfg_attr(not(windows), allow(dead_code))]
fn plain(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut units: Vec<u16> = vec![];
    let mut rest = s;
    while let Some(c) = rest.chars().next() {
        let after = &rest[c.len_utf8()..];
        let coded = after.strip_prefix('u').filter(|_| c == '/').and_then(|h| h.get(..4)).and_then(|h| u16::from_str_radix(h, 16).ok());
        if let Some(u) = coded { units.push(u); rest = &after[5..]; continue }
        out.extend(char::decode_utf16(units.drain(..)).map(|r| r.unwrap_or('\u{fffd}')));
        let next = after.chars().next();
        rest = after;
        match (c, next) {
            ('/', Some(n)) if n.is_ascii_uppercase() => { out.push(n); rest = &after[1..] }
            ('/', Some('/')) => { out.push('\\'); rest = &after[1..] }
            ('\\', _) => out.push('/'),
            _ => out.push(c),
        }
    }
    out.extend(char::decode_utf16(units).map(|r| r.unwrap_or('\u{fffd}')));
    out
}

#[cfg(windows)]
mod way {
    use windows::core::{HSTRING, PWSTR};
    use windows::Win32::Foundation::ERROR_SUCCESS;
    use windows::Win32::System::Registry::{RegCloseKey, RegEnumValueW, RegOpenKeyExW, RegQueryInfoKeyW, HKEY, HKEY_CURRENT_USER, KEY_READ, REG_SZ};

    pub fn read(node: &str) -> Vec<(String, String)> {
        let mut out = vec![];
        unsafe {
            let mut key = HKEY::default();
            if RegOpenKeyExW(HKEY_CURRENT_USER, &HSTRING::from(format!("Software\\JavaSoft\\Prefs\\{node}")), None, KEY_READ, &mut key) != ERROR_SUCCESS { return out }
            let (mut names, mut values) = (0u32, 0u32);
            if RegQueryInfoKeyW(key, None, None, None, None, None, None, None, Some(&mut names), Some(&mut values), None, None) == ERROR_SUCCESS {
                let mut name = vec![0u16; names as usize + 1];
                let mut value = vec![0u16; values as usize / 2 + 1];
                for i in 0.. {
                    let (mut n, mut v, mut kind) = (name.len() as u32, value.len() as u32 * 2, 0u32);
                    if RegEnumValueW(key, i, Some(PWSTR(name.as_mut_ptr())), &mut n, None, Some(&mut kind), Some(value.as_mut_ptr() as *mut u8), Some(&mut v)) != ERROR_SUCCESS { break }
                    if kind != REG_SZ.0 { continue }
                    let text = |w: &[u16]| super::plain(String::from_utf16_lossy(w).trim_end_matches('\0'));
                    out.push((text(&name[..n as usize]), text(&value[..v as usize / 2])));
                }
            }
            let _ = RegCloseKey(key);
        }
        out
    }
}
/// Elsewhere they are in a file. It is only looked for when told where, for trying this out.
#[cfg(not(windows))]
mod way {
    pub fn read(node: &str) -> Vec<(String, String)> {
        let Some(dir) = std::env::var_os("BITCHORD_OLD") else { return vec![] };
        let all = std::fs::read_to_string(std::path::Path::new(&dir).join(format!("{node}.xml"))).unwrap_or_default();
        let part = |e: &str, k: &str| Some(clean(e.split_once(&format!("{k}=\""))?.1.split_once('"')?.0));
        all.split("<entry ").skip(1).filter_map(|e| Some((part(e, "key")?, part(e, "value")?))).collect()
    }
    fn clean(s: &str) -> String {
        s.replace("&#10;", "\n").replace("&#9;", "\t").replace("&#13;", "\r").replace("&quot;", "\"").replace("&lt;", "<").replace("&gt;", ">").replace("&apos;", "'").replace("&amp;", "&")
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn java_is_read() {
        for (kept, meant) in [("theme_mode.0", "theme_mode.0"), ("/D/A/R/K", "DARK"), ("https:\\\\a.b\\c", "https://a.b/c"), ("/C://a", "C:\\a"), ("n/u00e9e", "née"), ("/ud83d/ude00!", "😀!"), ("a/", "a/"), ("/u00", "/u00")] {
            assert_eq!(super::plain(kept), meant);
        }
    }
}
