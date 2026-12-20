//! Windows integration: SMTC media session, Fullscreen Guard and monitors, tray and
//! hotkeys, Start with Windows, and DirectWrite font enumeration.
#![cfg(windows)]

pub mod audio;
pub mod fonts;
pub mod fullscreen;
pub mod privacy;
pub mod smtc;
pub mod startup;
pub mod tray;

/// Encodes a null-terminated UTF-16 string for Win32 calls.
pub(crate) fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Decodes a UTF-16 buffer up to its first null.
pub(crate) fn from_wide(buf: &[u16]) -> String {
    let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..len])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wide_roundtrip() {
        let w = wide("Sơn Tùng");
        assert_eq!(w.last(), Some(&0));
        assert_eq!(from_wide(&w), "Sơn Tùng");
        assert_eq!(from_wide(&[0x41, 0x42]), "AB");
    }
}
