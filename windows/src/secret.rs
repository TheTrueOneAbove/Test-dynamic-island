//! API keys at rest: encrypted with Windows DPAPI (CryptProtectData), tied to the current
//! Windows user, so config.json never holds a key in plain text and another account on the
//! same PC can't read it.
use windows::Win32::Foundation::{HLOCAL, LocalFree};
use windows::Win32::Security::Cryptography::*;

const TAG: &str = "dpapi:";

pub fn protect(plain: &str) -> String {
    if plain.is_empty() {
        return String::new();
    }
    unsafe {
        let mut inp = CRYPT_INTEGER_BLOB { cbData: plain.len() as u32, pbData: plain.as_ptr() as *mut u8 };
        let mut out = CRYPT_INTEGER_BLOB::default();
        if CryptProtectData(&mut inp, windows::core::w!("Dynamic Island API key"), None, None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut out).is_err() {
            return String::new();
        }
        let bytes = std::slice::from_raw_parts(out.pbData, out.cbData as usize).to_vec();
        let _ = LocalFree(Some(HLOCAL(out.pbData as *mut _)));
        format!("{TAG}{}", b64_encode(&bytes))
    }
}

pub fn unprotect(stored: &str) -> Option<String> {
    let b = b64_decode(stored.strip_prefix(TAG)?)?;
    unsafe {
        let mut inp = CRYPT_INTEGER_BLOB { cbData: b.len() as u32, pbData: b.as_ptr() as *mut u8 };
        let mut out = CRYPT_INTEGER_BLOB::default();
        CryptUnprotectData(&mut inp, None, None, None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut out).ok()?;
        let s = String::from_utf8(std::slice::from_raw_parts(out.pbData, out.cbData as usize).to_vec()).ok();
        let _ = LocalFree(Some(HLOCAL(out.pbData as *mut _)));
        s
    }
}

const ALPHA: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

pub fn b64_encode(b: &[u8]) -> String {
    let mut s = String::with_capacity((b.len() + 2) / 3 * 4);
    for c in b.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        for i in 0..4 {
            if i <= c.len() {
                s.push(ALPHA[(n >> (18 - 6 * i) & 63) as usize] as char);
            } else {
                s.push('=');
            }
        }
    }
    s
}

pub fn b64_decode(s: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(s.len() / 4 * 3);
    let (mut acc, mut bits) = (0u32, 0);
    for ch in s.bytes().filter(|c| *c != b'=' && !c.is_ascii_whitespace()) {
        let v = ALPHA.iter().position(|a| *a == ch)? as u32;
        acc = acc << 6 | v;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
            acc &= (1 << bits) - 1;
        }
    }
    Some(out)
}

/// "sk-ant-…a1b2" — enough to recognise a key without showing it.
pub fn mask(k: &str) -> String {
    let k = k.trim();
    if k.len() <= 8 {
        return "•".repeat(k.len());
    }
    let head: String = k.chars().take(k.find('-').map_or(3, |_| 7).min(7)).collect();
    let tail: String = k.chars().rev().take(4).collect::<Vec<_>>().into_iter().rev().collect();
    format!("{head}••••••••{tail}")
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn base64_roundtrip() {
        for s in ["", "a", "ab", "abc", "abcd", "hello world!", "\u{1F600}\u{0}\u{ff}"] {
            assert_eq!(b64_decode(&b64_encode(s.as_bytes())).unwrap(), s.as_bytes());
        }
        assert_eq!(b64_encode(b"Man"), "TWFu");
        assert_eq!(b64_encode(b"Ma"), "TWE=");
    }
    #[test]
    fn dpapi_roundtrip() {
        let p = protect("sk-test-123");
        assert!(p.starts_with("dpapi:"));
        assert!(!p.contains("sk-test"));
        assert_eq!(unprotect(&p).as_deref(), Some("sk-test-123"));
    }
    #[test]
    fn masking() {
        assert_eq!(mask("sk-ant-api03-abcdefgh1234"), "sk-ant-••••••••1234");
    }
}
