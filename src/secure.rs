//! Encrypts secrets with Windows DPAPI (bound to the current Windows user).
//! Stored as `dpapi:<base64>`. Plain values (e.g. imported from ConsoleDeck)
//! are accepted when reading and get encrypted on the next save.

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use windows::Win32::Foundation::{HLOCAL, LocalFree};
use windows::Win32::Security::Cryptography::{
    CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
};
use windows::core::PCWSTR;

const PREFIX: &str = "dpapi:";

pub fn protect(plain: &str) -> String {
    if plain.is_empty() {
        return String::new();
    }
    match crypt(plain.as_bytes(), true) {
        Some(bytes) => format!("{PREFIX}{}", STANDARD.encode(bytes)),
        None => plain.to_string(),
    }
}

pub fn reveal(stored: &str) -> String {
    let Some(b64) = stored.strip_prefix(PREFIX) else {
        return stored.to_string();
    };
    STANDARD
        .decode(b64)
        .ok()
        .and_then(|bytes| crypt(&bytes, false))
        .and_then(|bytes| String::from_utf8(bytes).ok())
        .unwrap_or_default()
}

fn crypt(data: &[u8], encrypt: bool) -> Option<Vec<u8>> {
    let input = CRYPT_INTEGER_BLOB { cbData: data.len() as u32, pbData: data.as_ptr() as *mut u8 };
    let mut output = CRYPT_INTEGER_BLOB::default();
    unsafe {
        let res = if encrypt {
            CryptProtectData(&input, PCWSTR::null(), None, None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut output)
        } else {
            CryptUnprotectData(&input, None, None, None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut output)
        };
        res.ok()?;
        let out = std::slice::from_raw_parts(output.pbData, output.cbData as usize).to_vec();
        let _ = LocalFree(Some(HLOCAL(output.pbData as _)));
        Some(out)
    }
}
