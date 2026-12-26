//! Enumerates visible top-level desktop windows and resolves their app IDs.

use crate::from_wide;
use sirenuse_core::players::{friendly_app_name, is_browser_app};
use std::collections::HashSet;
use windows::Win32::Foundation::{CloseHandle, ERROR_SUCCESS, HWND, LPARAM};
use windows::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute};
use windows::Win32::Storage::Packaging::Appx::GetApplicationUserModelId;
use windows::Win32::System::Threading::{
    OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumChildWindows, EnumWindows, GW_OWNER, GWL_EXSTYLE, GetClassNameW, GetWindow,
    GetWindowLongW, GetWindowTextW, GetWindowThreadProcessId, IsWindowVisible, WS_EX_TOOLWINDOW,
};
use windows::core::{BOOL, PWSTR};

const SHELL_CLASSES: [&str; 4] = [
    "Progman",
    "WorkerW",
    "Shell_TrayWnd",
    "Windows.UI.Core.CoreWindow",
];
const IGNORED_EXES: [&str; 8] = [
    "applicationframehost.exe",
    "explorer.exe",
    "textinputhost.exe",
    "shellexperiencehost.exe",
    "searchhost.exe",
    "startmenuexperiencehost.exe",
    "lockapp.exe",
    "systemsettings.exe",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenApp {
    pub app_id: String,
    pub display_name: String,
    pub window_title: String,
    pub is_browser: bool,
}

/// Deduplicates case-insensitively by `app_id` and sorts music/non-browser apps first.
pub fn finalize_open_apps(raw: Vec<OpenApp>) -> Vec<OpenApp> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for app in raw {
        let key = app.app_id.trim().to_ascii_lowercase();
        if key.is_empty() || !seen.insert(key) {
            continue;
        }
        out.push(app);
    }
    out.sort_by(|a, b| {
        a.is_browser
            .cmp(&b.is_browser)
            .then_with(|| {
                a.display_name
                    .to_ascii_lowercase()
                    .cmp(&b.display_name.to_ascii_lowercase())
            })
            .then_with(|| {
                a.app_id
                    .to_ascii_lowercase()
                    .cmp(&b.app_id.to_ascii_lowercase())
            })
    });
    out
}

pub fn enumerate_open_apps() -> Vec<OpenApp> {
    struct Ctx {
        self_pid: u32,
        apps: Vec<OpenApp>,
    }
    unsafe extern "system" fn visit(hwnd: HWND, data: LPARAM) -> BOOL {
        // SAFETY: `data` points to `Ctx` alive for the entire synchronous EnumWindows call.
        let ctx = unsafe { &mut *(data.0 as *mut Ctx) };
        if let Some(app) = inspect_window(hwnd, ctx.self_pid) {
            ctx.apps.push(app);
        }
        BOOL(1)
    }
    let mut ctx = Ctx {
        self_pid: std::process::id(),
        apps: Vec::new(),
    };
    // SAFETY: callback runs synchronously during EnumWindows with a live `&mut Ctx`.
    unsafe {
        let _ = EnumWindows(Some(visit), LPARAM(&mut ctx as *mut Ctx as isize));
    }
    finalize_open_apps(ctx.apps)
}

fn inspect_window(hwnd: HWND, self_pid: u32) -> Option<OpenApp> {
    // SAFETY: read-only window and process metadata queries; invalid handles fail cleanly.
    unsafe {
        if !IsWindowVisible(hwnd).as_bool() {
            return None;
        }
        if (GetWindowLongW(hwnd, GWL_EXSTYLE) as u32) & WS_EX_TOOLWINDOW.0 != 0 {
            return None;
        }
        if GetWindow(hwnd, GW_OWNER).is_ok_and(|owner| !owner.is_invalid()) {
            return None;
        }
        let mut cloaked = 0u32;
        if DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED,
            (&mut cloaked as *mut u32).cast(),
            size_of::<u32>() as u32,
        )
        .is_ok()
            && cloaked != 0
        {
            return None;
        }
        let mut class_buf = [0u16; 128];
        let class_len = GetClassNameW(hwnd, &mut class_buf).max(0) as usize;
        if SHELL_CLASSES.contains(&from_wide(&class_buf[..class_len]).as_str()) {
            return None;
        }
        let mut title_buf = [0u16; 256];
        let title_len = GetWindowTextW(hwnd, &mut title_buf).max(0) as usize;
        let window_title = from_wide(&title_buf[..title_len]).trim().to_owned();
        if window_title.is_empty() {
            return None;
        }
        let mut pid = 0u32;
        let _ = GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if pid == 0 || pid == self_pid {
            return None;
        }
        let resolved_pid = resolve_hosted_pid(hwnd, pid);
        if resolved_pid == 0 || resolved_pid == self_pid {
            return None;
        }
        let app_id = resolve_app_id(resolved_pid)?;
        let lower = app_id.to_ascii_lowercase();
        let basename = lower.rsplit(['\\', '/', '!']).next().unwrap_or(&lower);
        if IGNORED_EXES.contains(&basename) {
            return None;
        }
        let display_name = friendly_app_name(&app_id);
        let is_browser = is_browser_app(&app_id);
        Some(OpenApp {
            app_id,
            display_name,
            window_title,
            is_browser,
        })
    }
}

fn resolve_hosted_pid(hwnd: HWND, host_pid: u32) -> u32 {
    let Some(exe) = process_exe_basename(host_pid) else {
        return host_pid;
    };
    if !exe.eq_ignore_ascii_case("ApplicationFrameHost.exe") {
        return host_pid;
    }
    struct ChildCtx {
        host_pid: u32,
        found_pid: u32,
    }
    unsafe extern "system" fn visit_child(child: HWND, data: LPARAM) -> BOOL {
        // SAFETY: `data` points to `ChildCtx` alive during synchronous EnumChildWindows.
        let ctx = unsafe { &mut *(data.0 as *mut ChildCtx) };
        let mut pid = 0u32;
        unsafe {
            let _ = GetWindowThreadProcessId(child, Some(&mut pid));
        }
        if pid != 0 && pid != ctx.host_pid {
            ctx.found_pid = pid;
            return BOOL(0);
        }
        BOOL(1)
    }
    let mut ctx = ChildCtx {
        host_pid,
        found_pid: host_pid,
    };
    // SAFETY: callback runs synchronously during EnumChildWindows.
    unsafe {
        let _ = EnumChildWindows(
            Some(hwnd),
            Some(visit_child),
            LPARAM(&mut ctx as *mut ChildCtx as isize),
        );
    }
    ctx.found_pid
}

fn resolve_app_id(pid: u32) -> Option<String> {
    // SAFETY: query-only process handle is closed before returning.
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut aumid_len = 260u32;
        let mut aumid_buf = vec![0u16; aumid_len as usize];
        let aumid_rc = GetApplicationUserModelId(
            handle,
            &mut aumid_len,
            Some(PWSTR(aumid_buf.as_mut_ptr())),
        );
        let aumid = if aumid_rc == ERROR_SUCCESS {
            let s = from_wide(&aumid_buf).trim().to_owned();
            (!s.is_empty()).then_some(s)
        } else {
            None
        };
        let exe = if aumid.is_none() {
            let mut path_buf = vec![0u16; 512];
            let mut path_len = path_buf.len() as u32;
            if QueryFullProcessImageNameW(
                handle,
                PROCESS_NAME_WIN32,
                PWSTR(path_buf.as_mut_ptr()),
                &mut path_len,
            )
            .is_ok()
            {
                let full = from_wide(&path_buf[..path_len as usize]);
                full.rsplit(['\\', '/'])
                    .next()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned)
            } else {
                None
            }
        } else {
            None
        };
        let _ = CloseHandle(handle);
        aumid.or(exe)
    }
}

fn process_exe_basename(pid: u32) -> Option<String> {
    // SAFETY: query-only handle is closed immediately after reading process image name.
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut path_buf = vec![0u16; 512];
        let mut path_len = path_buf.len() as u32;
        let out = QueryFullProcessImageNameW(
            handle,
            PROCESS_NAME_WIN32,
            PWSTR(path_buf.as_mut_ptr()),
            &mut path_len,
        )
        .ok()
        .and_then(|()| {
            let full = from_wide(&path_buf[..path_len as usize]);
            full.rsplit(['\\', '/'])
                .next()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
        });
        let _ = CloseHandle(handle);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finalize_dedups_case_insensitively_and_sorts_music_before_browsers() {
        let raw = vec![
            OpenApp {
                app_id: "chrome.exe".into(),
                display_name: "Chrome".into(),
                window_title: "YouTube".into(),
                is_browser: true,
            },
            OpenApp {
                app_id: "Spotify.exe".into(),
                display_name: "Spotify".into(),
                window_title: "Spotify".into(),
                is_browser: false,
            },
            OpenApp {
                app_id: "spotify.exe".into(),
                display_name: "Spotify".into(),
                window_title: "Duplicate".into(),
                is_browser: false,
            },
            OpenApp {
                app_id: "   ".into(),
                display_name: "Blank".into(),
                window_title: "Blank".into(),
                is_browser: false,
            },
            OpenApp {
                app_id: "foobar2000.exe".into(),
                display_name: "foobar2000".into(),
                window_title: "foobar2000".into(),
                is_browser: false,
            },
        ];
        let finalized = finalize_open_apps(raw);
        let ids: Vec<_> = finalized.iter().map(|a| a.app_id.as_str()).collect();
        assert_eq!(ids, ["foobar2000.exe", "Spotify.exe", "chrome.exe"]);
    }

    #[test]
    fn enumerate_open_apps_runs_without_panicking() {
        let _ = enumerate_open_apps();
    }
}
