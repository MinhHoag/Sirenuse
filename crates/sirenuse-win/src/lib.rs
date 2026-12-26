//! Windows integration: SMTC media session, Fullscreen Guard and monitors, tray and
//! hotkeys, Start with Windows, and DirectWrite font enumeration.
#![cfg(windows)]

pub mod apps;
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

/// Validates that `url` is a clean `https://` URL without whitespace or control chars.
pub fn is_safe_https_url(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("https://") else {
        return false;
    };
    if rest.is_empty() || url.bytes().any(|b| b <= 0x20 || b == 0x7f) {
        return false;
    }
    let host_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    !rest[..host_end].is_empty()
}

/// Opens a validated `https://` URL in the user's default browser.
pub fn open_url(url: &str) -> bool {
    if !is_safe_https_url(url) {
        return false;
    }
    let wide_url = wide(url);
    // SAFETY: `wide_url` is null-terminated and lives for the synchronous ShellExecuteW call.
    let res = unsafe {
        windows::Win32::UI::Shell::ShellExecuteW(
            None,
            windows::core::w!("open"),
            windows::core::PCWSTR(wide_url.as_ptr()),
            None,
            None,
            windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL,
        )
    };
    (res.0 as isize) > 32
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

    #[test]
    fn open_url_rejects_non_https() {
        assert!(is_safe_https_url(
            "https://github.com/MinhHoag/Sirenuse/releases/tag/v0.2.0"
        ));
        for bad in [
            "http://github.com/MinhHoag/Sirenuse/releases/tag/v0.2.0",
            "file:///C:/Windows/calc.exe",
            "cmd.exe",
            "",
            "https://",
            "https://github.com/a b",
            "https://github.com/a\r\nb",
        ] {
            assert!(!is_safe_https_url(bad), "expected rejected: {bad:?}");
        }
        assert!(!open_url("file:///C:/Windows/calc.exe"));
    }
}
