//! Tray icon, context menu, and global hotkeys on a hidden Win32 window.
//!
//! Create [`Tray`] on a thread that runs a message loop; actions are delivered on that thread.

use crate::wide;
use sirenuse_core::hotkeys::parse_binding;
use sirenuse_core::ipc::HotkeyStatus;
use sirenuse_core::settings::{BehaviorMode, Hotkeys};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use windows::Win32::Foundation::{ERROR_SUCCESS, HINSTANCE, HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateBitmap, CreateDIBSection, DIB_RGB_COLORS,
    DeleteObject,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    HOT_KEY_MODIFIERS, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, MOD_WIN, RegisterHotKey,
    UnregisterHotKey,
};
use windows::Win32::UI::Shell::{
    NIF_ICON, NIF_MESSAGE, NIF_SHOWTIP, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY, NIM_SETVERSION,
    NIN_SELECT, NOTIFY_ICON_MESSAGE, NOTIFYICON_VERSION_4, NOTIFYICONDATAW, Shell_NotifyIconW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreateIconIndirect, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyIcon,
    DestroyMenu, DestroyWindow, GWLP_USERDATA, GetSystemMetrics, GetWindowLongPtrW, HICON,
    ICONINFO, MF_SEPARATOR, MF_STRING, PostMessageW, RegisterClassExW, RegisterWindowMessageW,
    SM_CXSMICON, SetForegroundWindow, SetWindowLongPtrW, TPM_BOTTOMALIGN, TPM_NONOTIFY,
    TPM_RETURNCMD, TPM_RIGHTBUTTON, TrackPopupMenuEx, WINDOW_EX_STYLE, WM_APP, WM_CONTEXTMENU,
    WM_DESTROY, WM_HOTKEY, WM_NCDESTROY, WM_NULL, WM_SETTINGCHANGE, WNDCLASSEXW, WS_OVERLAPPED,
};
use windows::core::{PCWSTR, Result, w};

const TRAY_MSG: u32 = WM_APP + 1;
const ICON_ID: u32 = 1;
const HOTKEY_CONTROLS: i32 = 1;
const HOTKEY_FULLSCREEN: i32 = 2;
const HOTKEY_MINI: i32 = 3;
/// `NIN_SELECT | NINF_KEY` (not exported by the `windows` crate).
const NIN_KEYSELECT: u32 = NIN_SELECT + 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u32)]
pub enum TrayAction {
    OpenSettings = 1,
    ToggleControls,
    ToggleMode,
    OffsetMinus,
    OffsetPlus,
    ResetOffset,
    RefetchLyrics,
    Restart,
    Quit,
    ToggleFullscreen,
    ToggleMini,
    PauseDisplays,
}

impl TrayAction {
    const ALL: [Self; 12] = [
        Self::OpenSettings,
        Self::ToggleControls,
        Self::ToggleMode,
        Self::OffsetMinus,
        Self::OffsetPlus,
        Self::ResetOffset,
        Self::RefetchLyrics,
        Self::Restart,
        Self::Quit,
        Self::ToggleFullscreen,
        Self::ToggleMini,
        Self::PauseDisplays,
    ];

    fn from_id(id: u32) -> Option<Self> {
        Self::ALL.into_iter().find(|a| *a as u32 == id)
    }
}

struct State {
    on_action: RefCell<Box<dyn FnMut(TrayAction)>>,
    mode: Cell<BehaviorMode>,
    paused: Cell<bool>,
    controls_hotkey: RefCell<String>,
    fullscreen_hotkey: RefCell<String>,
    icon: Cell<HICON>,
    icon_size: i32,
    light_taskbar: Cell<bool>,
    taskbar_created: u32,
}

impl State {
    fn emit(&self, action: TrayAction) {
        // A re-entrant action (modal UI pumping messages) is dropped rather than aliased.
        if let Ok(mut f) = self.on_action.try_borrow_mut() {
            f(action);
        }
    }
}

impl Drop for State {
    fn drop(&mut self) {
        // SAFETY: the icon was created by this state and is no longer referenced by the shell.
        let _ = unsafe { DestroyIcon(self.icon.get()) };
    }
}

/// Owns the hidden window. Dropping it removes the icon and unregisters hotkeys.
pub struct Tray {
    hwnd: HWND,
    state: Rc<State>,
}

impl Tray {
    pub fn new(mode: BehaviorMode, on_action: impl FnMut(TrayAction) + 'static) -> Result<Self> {
        // SAFETY: standard window class and window creation on the calling thread.
        unsafe {
            let size = GetSystemMetrics(SM_CXSMICON).max(16);
            let light = taskbar_is_light();
            let state = Rc::new(State {
                on_action: RefCell::new(Box::new(on_action)),
                mode: Cell::new(mode),
                paused: Cell::new(false),
                controls_hotkey: RefCell::new(Hotkeys::default().toggle_controls),
                fullscreen_hotkey: RefCell::new(Hotkeys::default().toggle_fullscreen),
                icon: Cell::new(create_icon(size, light)?),
                icon_size: size,
                light_taskbar: Cell::new(light),
                taskbar_created: RegisterWindowMessageW(w!("TaskbarCreated")),
            });
            let instance: HINSTANCE = GetModuleHandleW(None)?.into();
            let class = w!("SirenuseTrayWindow");
            let wc = WNDCLASSEXW {
                cbSize: size_of::<WNDCLASSEXW>() as u32,
                lpfnWndProc: Some(wndproc),
                hInstance: instance,
                lpszClassName: class,
                ..Default::default()
            };
            // Fails harmlessly when the class already exists.
            RegisterClassExW(&wc);
            // A hidden top-level window (not message-only) so TaskbarCreated broadcasts arrive.
            let hwnd = CreateWindowExW(
                WINDOW_EX_STYLE(0),
                class,
                w!("Sirenuse"),
                WS_OVERLAPPED,
                0,
                0,
                0,
                0,
                None,
                None,
                Some(instance),
                None,
            )?;
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, Rc::into_raw(state.clone()) as isize);
            // The shell may not be up yet at sign-in; TaskbarCreated re-adds the icon later.
            add_icon(hwnd, state.icon.get());
            Ok(Self { hwnd, state })
        }
    }

    pub fn set_paused(&self, paused: bool) {
        self.state.paused.set(paused);
    }

    /// Mode shown in the menu.
    pub fn set_mode(&self, mode: BehaviorMode) {
        self.state.mode.set(mode);
    }

    /// (Re)registers global hotkeys when enabled. Returns per-action status and failed combos.
    pub fn set_hotkeys(&self, hotkeys: &Hotkeys) -> (HotkeyStatus, Vec<String>) {
        // SAFETY: hotkeys bound to our own window.
        unsafe {
            for id in [HOTKEY_CONTROLS, HOTKEY_FULLSCREEN, HOTKEY_MINI] {
                let _ = UnregisterHotKey(Some(self.hwnd), id);
            }
        }
        if !hotkeys.enabled {
            self.state.controls_hotkey.replace(String::new());
            self.state.fullscreen_hotkey.replace(String::new());
            return (
                HotkeyStatus {
                    toggle_controls: true,
                    toggle_fullscreen: true,
                    toggle_mini: true,
                },
                Vec::new(),
            );
        }
        self.state
            .controls_hotkey
            .replace(hotkeys.toggle_controls.trim().to_owned());
        self.state
            .fullscreen_hotkey
            .replace(hotkeys.toggle_fullscreen.trim().to_owned());
        let mut failed = Vec::new();
        let mut register = |id: i32, combo: &str| {
            let trimmed = combo.trim();
            if trimmed.is_empty() {
                return true;
            }
            let ok = parse_hotkey(trimmed).is_some_and(|(mods, vk)| {
                // SAFETY: hotkeys bound to our own window.
                unsafe { RegisterHotKey(Some(self.hwnd), id, mods | MOD_NOREPEAT, vk).is_ok() }
            });
            if !ok {
                failed.push(trimmed.to_owned());
            }
            ok
        };
        let status = HotkeyStatus {
            toggle_controls: register(HOTKEY_CONTROLS, &hotkeys.toggle_controls),
            toggle_fullscreen: register(HOTKEY_FULLSCREEN, &hotkeys.toggle_fullscreen),
            toggle_mini: register(HOTKEY_MINI, &hotkeys.toggle_mini),
        };
        (status, failed)
    }
}

impl Drop for Tray {
    fn drop(&mut self) {
        // SAFETY: our own window, destroyed on its owning thread (Tray is !Send).
        let _ = unsafe { DestroyWindow(self.hwnd) };
    }
}

/// Parses `Alt+I`, `Ctrl+Shift+F5`, `Win+0` style combos into modifiers and a virtual key.
pub fn parse_hotkey(combo: &str) -> Option<(HOT_KEY_MODIFIERS, u32)> {
    let b = parse_binding(combo)?;
    let vk = b.vk?;
    let mut mods = HOT_KEY_MODIFIERS(0);
    if b.alt {
        mods |= MOD_ALT;
    }
    if b.ctrl {
        mods |= MOD_CONTROL;
    }
    if b.shift {
        mods |= MOD_SHIFT;
    }
    if b.win {
        mods |= MOD_WIN;
    }
    Some((mods, vk))
}

fn notify_data(hwnd: HWND, icon: HICON) -> NOTIFYICONDATAW {
    let mut nid = NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: ICON_ID,
        uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP | NIF_SHOWTIP,
        uCallbackMessage: TRAY_MSG,
        hIcon: icon,
        ..Default::default()
    };
    nid.Anonymous.uVersion = NOTIFYICON_VERSION_4;
    let tip = wide("Sirenuse");
    nid.szTip[..tip.len()].copy_from_slice(&tip);
    nid
}

fn notify(msg: NOTIFY_ICON_MESSAGE, hwnd: HWND, icon: HICON) -> bool {
    // SAFETY: fully initialized NOTIFYICONDATAW for our window.
    unsafe { Shell_NotifyIconW(msg, &notify_data(hwnd, icon)).as_bool() }
}

fn add_icon(hwnd: HWND, icon: HICON) {
    if notify(NIM_ADD, hwnd, icon) {
        notify(NIM_SETVERSION, hwnd, icon);
    }
}

// Let Windows keep keyboard navigation, shortcut layout and high-contrast selection.
fn menu_icon(action: TrayAction, paused: bool, size: i32) -> Result<windows::Win32::Graphics::Gdi::HBITMAP> {
    use windows::Win32::Foundation::{COLORREF, RECT};
    use windows::Win32::Graphics::Gdi::*;
    let glyph = match action {
        TrayAction::ToggleControls => 0xE7F4,
        TrayAction::ToggleFullscreen => 0xE740,
        TrayAction::PauseDisplays if paused => 0xE768,
        TrayAction::PauseDisplays => 0xE769,
        TrayAction::RefetchLyrics => 0xE72C,
        TrayAction::OpenSettings => 0xE713,
        TrayAction::Quit => 0xE7E8,
        _ => unreachable!(),
    };
    unsafe {
        let (bitmap, bits) = square_bitmap(size)?;
        let dc = CreateCompatibleDC(None);
        let old = SelectObject(dc, bitmap.into());
        let font = CreateFontW(-size * 3 / 5, 0, 0, 0, 400, 0, 0, 0, DEFAULT_CHARSET,
            OUT_DEFAULT_PRECIS, CLIP_DEFAULT_PRECIS, ANTIALIASED_QUALITY, 0, w!("Segoe MDL2 Assets"));
        let previous = SelectObject(dc, font.into());
        let _ = PatBlt(dc, 0, 0, size, size, BLACKNESS);
        SetBkMode(dc, TRANSPARENT);
        SetTextColor(dc, COLORREF(0xffffff));
        let mut area = RECT { right: size, bottom: size, ..Default::default() };
        DrawTextW(dc, &mut [glyph], &mut area, DT_CENTER | DT_VCENTER | DT_SINGLELINE);
        SelectObject(dc, previous);
        SelectObject(dc, old);
        let _ = DeleteObject(font.into());
        let _ = DeleteDC(dc);
        let _ = GdiFlush();
        // Keep the antialiased glyph coverage as alpha over black.
        for pixel in std::slice::from_raw_parts_mut(bits, (size * size) as usize) {
            *pixel = (*pixel & 255) << 24;
        }
        Ok(bitmap)
    }
}

fn show_menu(hwnd: HWND, st: &State, at: POINT) {
    let controls_key = st.controls_hotkey.borrow();
    let controls = if controls_key.is_empty() {
        "Hover".into()
    } else {
        format!("Hover\t{controls_key}")
    };
    let stage_key = st.fullscreen_hotkey.borrow();
    let stage = if stage_key.is_empty() {
        "Fullscreen".into()
    } else {
        format!("Fullscreen\t{stage_key}")
    };
    let items: [Option<(TrayAction, &str)>; 8] = [
        Some((TrayAction::ToggleControls, &controls)),
        Some((TrayAction::ToggleFullscreen, &stage)),
        Some((TrayAction::PauseDisplays, if st.paused.get() { "Resume Sirenuse" } else { "Pause Sirenuse" })),
        None,
        Some((TrayAction::RefetchLyrics, "Refresh lyrics")),
        Some((TrayAction::OpenSettings, "Settings")),
        None,
        Some((TrayAction::Quit, "Quit Sirenuse")),
    ];
    // SAFETY: the menu and label buffers live until TrackPopupMenuEx returns.
    let chosen = unsafe {
        let Ok(menu) = CreatePopupMenu() else { return };
        use windows::Win32::UI::WindowsAndMessaging::{MENUITEMINFOW, MIIM_BITMAP, SetMenuItemInfoW};
        let mut icons = Vec::new();
        let size = GetSystemMetrics(SM_CXSMICON).max(16) * 3 / 2;
        for item in items {
            let _ = match item {
                Some((action, label)) => {
                    let label = wide(label);
                    let result = AppendMenuW(menu, MF_STRING, action as usize, PCWSTR(label.as_ptr()));
                    if let Ok(icon) = menu_icon(action, st.paused.get(), size) {
                        let info = MENUITEMINFOW {
                            cbSize: size_of::<MENUITEMINFOW>() as u32,
                            fMask: MIIM_BITMAP,
                            hbmpItem: icon,
                            ..Default::default()
                        };
                        let _ = SetMenuItemInfoW(menu, action as u32, false, &info);
                        icons.push(icon);
                    }
                    result
                }
                None => AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null()),
            };
        }
        // Foreground + WM_NULL: without these the menu will not dismiss on outside clicks.
        let _ = SetForegroundWindow(hwnd);
        let flags = TPM_RIGHTBUTTON | TPM_BOTTOMALIGN | TPM_RETURNCMD | TPM_NONOTIFY;
        let id = TrackPopupMenuEx(menu, flags.0, at.x, at.y, hwnd, None).0 as u32;
        let _ = PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0));
        let _ = DestroyMenu(menu);
        for icon in icons {
            let _ = DeleteObject(icon.into());
        }
        id
    };
    if let Some(action) = TrayAction::from_id(chosen) {
        st.emit(action);
    }
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    // SAFETY: GWLP_USERDATA holds one strong `Rc<State>` reference from `Tray::new` until WM_NCDESTROY.
    unsafe {
        let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const State;
        if ptr.is_null() {
            return DefWindowProcW(hwnd, msg, wp, lp);
        }
        // Hold our own reference so an action that drops the Tray cannot free the state mid-call.
        Rc::increment_strong_count(ptr);
        let st = Rc::from_raw(ptr);
        match msg {
            TRAY_MSG => {
                match lp.0 as u32 & 0xFFFF {
                    WM_CONTEXTMENU => {
                        let at = POINT {
                            x: (wp.0 & 0xFFFF) as i16 as i32,
                            y: ((wp.0 >> 16) & 0xFFFF) as i16 as i32,
                        };
                        show_menu(hwnd, &st, at);
                    }
                    NIN_SELECT | NIN_KEYSELECT => st.emit(TrayAction::OpenSettings),
                    _ => {}
                }
                return LRESULT(0);
            }
            WM_HOTKEY => {
                match wp.0 as i32 {
                    HOTKEY_CONTROLS => st.emit(TrayAction::ToggleControls),
                    HOTKEY_FULLSCREEN => st.emit(TrayAction::ToggleFullscreen),
                    HOTKEY_MINI => st.emit(TrayAction::ToggleMini),
                    _ => {}
                }
                return LRESULT(0);
            }
            WM_SETTINGCHANGE => {
                let light = taskbar_is_light();
                if light != st.light_taskbar.get() {
                    if let Ok(next) = create_icon(st.icon_size, light) {
                        let prev = st.icon.replace(next);
                        st.light_taskbar.set(light);
                        notify(NIM_MODIFY, hwnd, next);
                        let _ = DestroyIcon(prev);
                    }
                }
            }
            WM_DESTROY => {
                notify(NIM_DELETE, hwnd, st.icon.get());
                let _ = UnregisterHotKey(Some(hwnd), HOTKEY_CONTROLS);
                let _ = UnregisterHotKey(Some(hwnd), HOTKEY_FULLSCREEN);
                let _ = UnregisterHotKey(Some(hwnd), HOTKEY_MINI);
            }
            WM_NCDESTROY => {
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                Rc::decrement_strong_count(ptr);
            }
            m if m == st.taskbar_created => add_icon(hwnd, st.icon.get()),
            _ => {}
        }
        DefWindowProcW(hwnd, msg, wp, lp)
    }
}

fn light_from_registry_value(value: Option<u32>) -> bool {
    value == Some(1)
}

fn taskbar_is_light() -> bool {
    let mut value = 0u32;
    let mut bytes = 4u32;
    let result = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"),
            w!("SystemUsesLightTheme"),
            RRF_RT_REG_DWORD,
            None,
            Some((&mut value as *mut u32).cast()),
            Some(&mut bytes),
        )
    };
    light_from_registry_value((result == ERROR_SUCCESS && bytes == 4).then_some(value))
}

/// Windows expects premultiplied BGRA pixels for an alpha-blended icon.
pub fn icon_pixels(size: i32) -> Vec<u32> {
    icon_pixels_for_theme(size, taskbar_is_light())
}

fn icon_pixels_for_theme(size: i32, light_taskbar: bool) -> Vec<u32> {
    sirenuse_core::icon_tray_rgba(size as u32, light_taskbar)
        .chunks_exact(4)
        .map(|p| {
            let premul = |c: u8| ((c as u16 * p[3] as u16 + 127) / 255) as u8;
            u32::from_le_bytes([premul(p[2]), premul(p[1]), premul(p[0]), p[3]])
        })
        .collect()
}

fn square_bitmap(size: i32) -> Result<(windows::Win32::Graphics::Gdi::HBITMAP, *mut u32)> {
    let bmi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: size,
            biHeight: -size,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    unsafe {
        let mut bits = std::ptr::null_mut();
        let bitmap = CreateDIBSection(None, &bmi, DIB_RGB_COLORS, &mut bits, None, 0)?;
        Ok((bitmap, bits.cast()))
    }
}

fn create_icon(size: i32, light_taskbar: bool) -> Result<HICON> {
    let pixels = icon_pixels_for_theme(size, light_taskbar);
    let mask_bits = vec![0u8; ((size as usize + 15) / 16 * 2) * size as usize];
    // SAFETY: the DIB holds exactly size*size 32-bit pixels; bitmaps are freed after the icon copies them.
    unsafe {
        let (color, bits) = square_bitmap(size)?;
        std::ptr::copy_nonoverlapping(pixels.as_ptr(), bits.cast::<u32>(), pixels.len());
        let mask = CreateBitmap(size, size, 1, 1, Some(mask_bits.as_ptr().cast()));
        let info = ICONINFO {
            fIcon: true.into(),
            xHotspot: 0,
            yHotspot: 0,
            hbmMask: mask,
            hbmColor: color,
        };
        let icon = CreateIconIndirect(&info);
        let _ = DeleteObject(color.into());
        let _ = DeleteObject(mask.into());
        icon
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hotkey_parsing() {
        assert_eq!(parse_hotkey("Alt+I"), Some((MOD_ALT, b'I' as u32)));
        assert_eq!(
            parse_hotkey("ctrl + shift + f5"),
            Some((MOD_CONTROL | MOD_SHIFT, 0x74))
        );
        assert_eq!(parse_hotkey("Win+0"), Some((MOD_WIN, b'0' as u32)));
        assert_eq!(parse_hotkey("Alt+"), None);
        assert_eq!(parse_hotkey("Alt+I+L"), None);
        assert_eq!(parse_hotkey("Alt+F25"), None);
    }

    #[test]
    fn menu_ids_roundtrip() {
        for a in TrayAction::ALL {
            assert_eq!(TrayAction::from_id(a as u32), Some(a));
        }
        assert_eq!(TrayAction::from_id(0), None);
    }

    #[test]
    fn icon_shape() {
        let s = 32;
        let dark = icon_pixels_for_theme(s, false);
        let light = icon_pixels_for_theme(s, true);
        let at = |px: &[u32], x: i32, y: i32| px[(y * s + x) as usize];
        assert_eq!(dark.len(), 1024);
        assert_eq!(at(&dark, 0, 0) >> 24, 0, "corner transparent");
        assert_eq!(at(&dark, 26, 16) >> 24, 0, "open channel transparent");
        let [db, dg, dr, da] = at(&dark, 10, 8).to_le_bytes();
        assert!(da >= 250 && db == da && dg == da && dr == da, "white on dark taskbar");
        let [lb, lg, lr, la] = at(&light, 10, 8).to_le_bytes();
        assert!(la >= 250 && lr < 30 && lg < 30 && lb < 35, "dark on light taskbar");
        assert!(light_from_registry_value(Some(1)));
        assert!(!light_from_registry_value(Some(0)));
        assert!(!light_from_registry_value(None));
    }

    #[test]
    fn default_hotkeys_register_nothing_and_report_ok() {
        let tray = Tray::new(BehaviorMode::default(), |_| {}).unwrap();
        let (status, failed) = tray.set_hotkeys(&Hotkeys::default());
        assert!(status.toggle_controls && status.toggle_fullscreen && status.toggle_mini);
        assert!(failed.is_empty());
        assert!(tray.state.controls_hotkey.borrow().is_empty());
        assert!(tray.state.fullscreen_hotkey.borrow().is_empty());
    }

    #[test]
    fn hicon_builds() {
        for light in [false, true] {
            let icon = create_icon(32, light).unwrap();
            unsafe { DestroyIcon(icon).unwrap() };
        }
    }
}
