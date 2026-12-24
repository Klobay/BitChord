//! Keeping something so that only this user of this computer can read it.

#[cfg(windows)]
mod way {
    use windows::Win32::Foundation::{LocalFree, HLOCAL};
    use windows::Win32::Security::Cryptography::{CryptProtectData, CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB};

    fn blob(b: &[u8]) -> CRYPT_INTEGER_BLOB { CRYPT_INTEGER_BLOB { cbData: b.len() as u32, pbData: b.as_ptr() as *mut u8 } }
    fn taken(out: CRYPT_INTEGER_BLOB) -> Vec<u8> {
        unsafe {
            let v = std::slice::from_raw_parts(out.pbData, out.cbData as usize).to_vec();
            LocalFree(Some(HLOCAL(out.pbData as _)));
            v
        }
    }
    pub fn seal(plain: &[u8]) -> Option<Vec<u8>> {
        let mut out = CRYPT_INTEGER_BLOB::default();
        unsafe { CryptProtectData(&blob(plain), windows::core::PCWSTR::null(), None, None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut out) }.ok()?;
        Some(taken(out))
    }
    pub fn open(sealed: &[u8]) -> Option<Vec<u8>> {
        let mut out = CRYPT_INTEGER_BLOB::default();
        unsafe { CryptUnprotectData(&blob(sealed), None, None, None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut out) }.ok()?;
        Some(taken(out))
    }
}
/// Only Windows has a way that asks the user nothing. Elsewhere the app is only built for trying things out.
#[cfg(not(windows))]
mod way {
    pub fn seal(plain: &[u8]) -> Option<Vec<u8>> { Some(plain.to_vec()) }
    pub fn open(sealed: &[u8]) -> Option<Vec<u8>> { Some(sealed.to_vec()) }
}
pub use way::{open, seal};

#[cfg(test)]
mod tests {
    #[test]
    fn what_is_sealed_opens_again() {
        let sealed = super::seal(b"SAPISID=abc").unwrap();
        assert!(cfg!(not(windows)) || !sealed.windows(3).any(|w| w == b"abc"));
        assert_eq!(super::open(&sealed).unwrap(), b"SAPISID=abc");
        assert!(super::seal(b"").is_some());
    }
}
