//! The recorder's own SHA-256, written into each recording's header (m9 of step 0's review), so a golden stream
//! names the exact build that made it. Windows' own hash (`BCryptHash` with its SHA-256 provider), no crate.

use windows_sys::Win32::Security::Cryptography::{BCRYPT_SHA256_ALG_HANDLE, BCryptHash};

/// SHA-256 of `data`, or `None` when Windows refused (data over 4 GiB included).
pub fn sha256(data: &[u8]) -> Option<[u8; 32]> {
    let len = u32::try_from(data.len()).ok()?;
    let mut out = [0u8; 32];
    // SAFETY: the provider's pseudo-handle (Windows 10 and later); `data` holds `len` bytes, `out` 32.
    let status = unsafe {
        BCryptHash(
            BCRYPT_SHA256_ALG_HANDLE,
            std::ptr::null(),
            0,
            data.as_ptr(),
            len,
            out.as_mut_ptr(),
            out.len() as u32,
        )
    };
    (status >= 0).then_some(out)
}

/// `bytes` in lower-case hex.
pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// The running executable's SHA-256 in hex, or `unknown`.
pub fn own_executable() -> String {
    std::env::current_exe()
        .and_then(std::fs::read)
        .ok()
        .and_then(|bytes| sha256(&bytes))
        .map_or_else(|| "unknown".into(), |d| hex(&d))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sha256_gives_the_standards_vectors() {
        assert_eq!(
            hex(&sha256(b"abc").unwrap()),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(
            hex(&sha256(b"").unwrap()),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
    }

    #[test]
    fn the_test_binary_itself_is_hashed() {
        let h = own_executable();
        assert_eq!(h.len(), 64, "{h}");
    }
}
