//! Fullscreen Guard detection and monitor enumeration.

use crate::from_wide;
use sirenuse_core::smart_policy::{FullscreenKind, Rect};
use windows::Win32::Foundation::{HWND, LPARAM, RECT};
use windows::Win32::Graphics::Gdi::{
    EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITOR_DEFAULTTONULL, MONITORINFO, MONITORINFOEXW,
    MonitorFromWindow,
};
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::Shell::{QUNS_BUSY, QUNS_PRESENTATION_MODE, QUNS_RUNNING_D3D_FULL_SCREEN, SHQueryUserNotificationState};
use windows::Win32::UI::WindowsAndMessaging::{GetClassNameW, GetWindowTextW, GetForegroundWindow, GetWindowRect, IsIconic, IsWindowVisible, IsZoomed, GetWindowLongPtrW, GWL_STYLE, WS_CAPTION, WS_THICKFRAME, MONITORINFOF_PRIMARY};
use windows::core::BOOL;

/// Desktop and shell surfaces that span a monitor without being a fullscreen app.
const SHELL_CLASSES: [&str; 4] = ["Progman", "WorkerW", "Shell_TrayWnd", "Windows.UI.Core.CoreWindow"];
/// Browser top-level classes whose fullscreen is almost always video.
const BROWSER_CLASSES: [&str; 2] = ["Chrome_WidgetWin_1", "MozillaWindowClass"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MonitorInfo {
    /// Raw `HMONITOR`; stable while the display configuration is unchanged.
    pub id: isize,
    /// GDI device name such as `\\.\DISPLAY1`.
    pub name: String,
    /// Physical pixels (requires a per-monitor DPI aware process).
    pub bounds: Rect,
    pub work_area: Rect,
    /// Effective DPI (96 = 100%).
    pub dpi: u32,
    pub is_primary: bool,
}

/// What the foreground app is doing right now.
pub fn detect_fullscreen() -> FullscreenKind {
    detect_on_monitor(None)
}

pub fn detect_on_monitor(selected: Option<isize>) -> FullscreenKind {
    // SAFETY: read-only queries on the foreground window; a stale HWND only makes them fail.
    unsafe {
        let hwnd = GetForegroundWindow();
        if hwnd.is_invalid() || !IsWindowVisible(hwnd).as_bool() || IsIconic(hwnd).as_bool() {
            return FullscreenKind::None;
        }
        let mut title = [0u16; 128];
        let len = GetWindowTextW(hwnd, &mut title).max(0) as usize;
        if from_wide(&title[..len]) == "Sirenuse Settings" {
            return FullscreenKind::None;
        }
        // Auto-hidden taskbars can make the shell report BUSY for a maximized window.
        let zoomed = IsZoomed(hwnd).as_bool();
        let style = GetWindowLongPtrW(hwnd, GWL_STYLE) as u32;
        if zoomed && style & (WS_CAPTION.0 | WS_THICKFRAME.0) != 0 {
            return FullscreenKind::None;
        }
        let display = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONULL);
        if selected.is_some_and(|id| id != display.0 as isize) {
            return FullscreenKind::None;
        }
        if SHQueryUserNotificationState().is_ok_and(|s| matches!(s, QUNS_RUNNING_D3D_FULL_SCREEN | QUNS_BUSY | QUNS_PRESENTATION_MODE)) {
            return FullscreenKind::Exclusive;
        }
        let Some(monitor) = monitor_info(display) else {
            return FullscreenKind::None;
        };
        let mut rect = RECT::default();
        if GetWindowRect(hwnd, &mut rect).is_err() {
            return FullscreenKind::None;
        }
        classify_window(&class_name(hwnd), to_rect(rect), monitor.bounds, zoomed, style)
    }
}

/// Pure decision used by [`detect_fullscreen`].
pub fn classify(class: &str, window: Rect, monitor: Rect) -> FullscreenKind {
    classify_window(class, window, monitor, false, 0)
}

fn classify_window(class: &str, window: Rect, monitor: Rect, zoomed: bool, style: u32) -> FullscreenKind {
    if (zoomed && style & (WS_CAPTION.0 | WS_THICKFRAME.0) != 0) || SHELL_CLASSES.contains(&class) || !window.covers(&monitor) {
        FullscreenKind::None
    } else if BROWSER_CLASSES.contains(&class) {
        FullscreenKind::BrowserVideo
    } else {
        FullscreenKind::Borderless
    }
}

/// All attached monitors in system enumeration order.
pub fn enumerate_monitors() -> Vec<MonitorInfo> {
    unsafe extern "system" fn collect(hmon: HMONITOR, _: HDC, _: *mut RECT, data: LPARAM) -> BOOL {
        // SAFETY: `data` is the `&mut Vec` passed below, alive for the whole enumeration.
        let list = unsafe { &mut *(data.0 as *mut Vec<MonitorInfo>) };
        list.extend(monitor_info(hmon));
        BOOL(1)
    }
    let mut list = Vec::new();
    // SAFETY: the callback only runs during this call.
    unsafe {
        let _ = EnumDisplayMonitors(None, None, Some(collect), LPARAM(&mut list as *mut Vec<MonitorInfo> as isize));
    }
    list
}

fn monitor_info(hmon: HMONITOR) -> Option<MonitorInfo> {
    if hmon.is_invalid() {
        return None;
    }
    let mut info = MONITORINFOEXW::default();
    info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
    let (mut dpi, mut dpi_y) = (96u32, 96u32);
    // SAFETY: `info` is a correctly sized MONITORINFOEXW; DPI out-pointers are live locals.
    unsafe {
        if !GetMonitorInfoW(hmon, &mut info as *mut MONITORINFOEXW as *mut MONITORINFO).as_bool() {
            return None;
        }
        if GetDpiForMonitor(hmon, MDT_EFFECTIVE_DPI, &mut dpi, &mut dpi_y).is_err() {
            dpi = 96;
        }
    }
    Some(MonitorInfo {
        id: hmon.0 as isize,
        name: from_wide(&info.szDevice),
        bounds: to_rect(info.monitorInfo.rcMonitor),
        work_area: to_rect(info.monitorInfo.rcWork),
        dpi,
        is_primary: info.monitorInfo.dwFlags & MONITORINFOF_PRIMARY != 0,
    })
}

fn class_name(hwnd: HWND) -> String {
    let mut buf = [0u16; 256];
    // SAFETY: fixed local buffer.
    let len = unsafe { GetClassNameW(hwnd, &mut buf) }.max(0) as usize;
    from_wide(&buf[..len])
}

fn to_rect(r: RECT) -> Rect {
    Rect { left: r.left, top: r.top, right: r.right, bottom: r.bottom }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MON: Rect = Rect { left: 0, top: 0, right: 1920, bottom: 1080 };

    #[test]
    fn classify_rules() {
        let covering = Rect { left: -8, top: -8, right: 1928, bottom: 1088 };
        let windowed = Rect { left: 100, top: 100, right: 900, bottom: 700 };
        assert_eq!(classify("UnityWndClass", covering, MON), FullscreenKind::Borderless);
        assert_eq!(classify("Chrome_WidgetWin_1", MON, MON), FullscreenKind::BrowserVideo);
        assert_eq!(classify("MozillaWindowClass", windowed, MON), FullscreenKind::None);
        for shell in SHELL_CLASSES {
            assert_eq!(classify(shell, MON, MON), FullscreenKind::None);
        }
    }

    #[test]
    fn maximized_window_is_not_fullscreen() {
        let bounds = Rect { left: -8, top: -8, right: 1928, bottom: 1088 };
        for style in [WS_CAPTION.0, WS_THICKFRAME.0] {
            assert_eq!(classify_window("Chrome_WidgetWin_1", bounds, MON, true, style), FullscreenKind::None);
        }
        assert_eq!(classify_window("Chrome_WidgetWin_1", MON, MON, false, WS_CAPTION.0), FullscreenKind::BrowserVideo);
        assert_eq!(classify_window("Chrome_WidgetWin_1", MON, MON, true, 0), FullscreenKind::BrowserVideo);
        assert_eq!(classify_window("Game", MON, MON, true, 0), FullscreenKind::Borderless);
    }

    #[test]
    fn enumerates_monitors_with_one_primary() {
        let monitors = enumerate_monitors();
        assert!(!monitors.is_empty());
        assert_eq!(monitors.iter().filter(|m| m.is_primary).count(), 1);
        for m in &monitors {
            assert!(m.dpi >= 96 && m.name.starts_with(r"\\.\"));
            assert!(m.bounds.covers(&m.work_area));
        }
    }

    #[test]
    fn detection_does_not_panic() {
        let _ = detect_fullscreen();
    }
}
