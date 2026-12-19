//! Start with Windows through the per-user `Run` key.

use crate::{from_wide, wide};
use std::path::Path;
use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS, WIN32_ERROR};
use windows::Win32::System::Registry::{
    HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_SZ, RegDeleteKeyValueW, RegGetValueW, RegSetKeyValueW,
};
use windows::core::{PCWSTR, Result, w};

const RUN_KEY: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
const VALUE_NAME: PCWSTR = w!("Sirenuse");

/// The registered launch command, or `None` when Start with Windows is off.
pub fn get() -> Option<String> {
    let mut bytes = 0u32;
    // SAFETY: size query with no data buffer.
    let err = unsafe { RegGetValueW(HKEY_CURRENT_USER, RUN_KEY, VALUE_NAME, RRF_RT_REG_SZ, None, None, Some(&mut bytes)) };
    if err != ERROR_SUCCESS || bytes == 0 {
        return None;
    }
    let mut buf = vec![0u16; bytes.div_ceil(2) as usize];
    // SAFETY: `buf` holds `bytes` bytes and outlives the call.
    let err = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            RUN_KEY,
            VALUE_NAME,
            RRF_RT_REG_SZ,
            None,
            Some(buf.as_mut_ptr().cast()),
            Some(&mut bytes),
        )
    };
    (err == ERROR_SUCCESS).then(|| from_wide(&buf))
}

/// Registers `command` (see [`command_for`]) to run at sign-in.
pub fn enable(command: &str) -> Result<()> {
    let data = wide(command);
    // SAFETY: `data` is a null-terminated UTF-16 buffer of the stated byte length.
    let err = unsafe {
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            RUN_KEY,
            VALUE_NAME,
            REG_SZ.0,
            Some(data.as_ptr().cast()),
            (data.len() * 2) as u32,
        )
    };
    check(err)
}

/// Removes the entry. Succeeds when it was already absent.
pub fn disable() -> Result<()> {
    // SAFETY: constant key and value names.
    let err = unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN_KEY, VALUE_NAME) };
    if err == ERROR_FILE_NOT_FOUND { Ok(()) } else { check(err) }
}

/// Quoted launch command for an executable path.
pub fn command_for(exe: &Path) -> String {
    format!("\"{}\"", exe.display())
}

fn check(err: WIN32_ERROR) -> Result<()> {
    if err == ERROR_SUCCESS { Ok(()) } else { Err(err.to_hresult().into()) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn read_is_non_destructive() {
        // Only reads; the value may or may not exist on this machine.
        if let Some(cmd) = get() {
            assert!(!cmd.contains('\0'));
        }
    }

    #[test]
    fn command_is_quoted() {
        assert_eq!(command_for(Path::new(r"C:\Program Files\Sirenuse\sirenuse.exe")), r#""C:\Program Files\Sirenuse\sirenuse.exe""#);
    }
}
