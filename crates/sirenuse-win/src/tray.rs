//! Tray icon, context menu, and global hotkeys on a hidden Win32 window.
//!
//! Create [`Tray`] on a thread that runs a message loop; actions are delivered on that thread.

use crate::wide;
use sirenuse_core::settings::{BehaviorMode, Hotkeys};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateBitmap, CreateDIBSection, DIB_RGB_COLORS, DeleteObject,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    HOT_KEY_MODIFIERS, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, MOD_WIN, RegisterHotKey, UnregisterHotKey,
};
use windows::Win32::UI::Shell::{
    NIF_ICON, NIF_MESSAGE, NIF_SHOWTIP, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_SETVERSION, NIN_SELECT,
    NOTIFY_ICON_MESSAGE, NOTIFYICON_VERSION_4, NOTIFYICONDATAW, Shell_NotifyIconW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreateIconIndirect, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyIcon, DestroyMenu,
    DestroyWindow, GWLP_USERDATA, GetSystemMetrics, GetWindowLongPtrW, HICON, ICONINFO, MF_SEPARATOR,
    MF_STRING, PostMessageW, RegisterClassExW, RegisterWindowMessageW, SM_CXSMICON, SetForegroundWindow,
    SetWindowLongPtrW, TPM_BOTTOMALIGN, TPM_NONOTIFY, TPM_RETURNCMD, TPM_RIGHTBUTTON, TrackPopupMenuEx, WINDOW_EX_STYLE,
    WM_APP, WM_CONTEXTMENU, WM_DESTROY, WM_HOTKEY, WM_NCDESTROY, WM_NULL, WNDCLASSEXW, WS_OVERLAPPED,
};
use windows::core::{PCWSTR, Result, w};

const TRAY_MSG: u32 = WM_APP + 1;
const ICON_ID: u32 = 1;
const HOTKEY_CONTROLS: i32 = 1;
const HOTKEY_FULLSCREEN: i32 = 2;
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
    /// Hotkey only (`Hotkeys::toggle_fullscreen`).
    ToggleFullscreen,
}

impl TrayAction {
    const ALL: [Self; 10] = [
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
    ];

    fn from_id(id: u32) -> Option<Self> {
        Self::ALL.into_iter().find(|a| *a as u32 == id)
    }
}

struct State {
    on_action: RefCell<Box<dyn FnMut(TrayAction)>>,
    mode: Cell<BehaviorMode>,
    controls_hotkey: RefCell<String>,
    icon: HICON,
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
        let _ = unsafe { DestroyIcon(self.icon) };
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
            let state = Rc::new(State {
                on_action: RefCell::new(Box::new(on_action)),
                mode: Cell::new(mode),
                controls_hotkey: RefCell::new(Hotkeys::default().toggle_controls),
                icon: create_icon(size)?,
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
            add_icon(hwnd, state.icon);
            Ok(Self { hwnd, state })
        }
    }

    /// Mode shown in the menu.
    pub fn set_mode(&self, mode: BehaviorMode) {
        self.state.mode.set(mode);
    }

    /// (Re)registers both global hotkeys. Returns the combos that could not be registered
    /// (unparseable or already taken by another app).
    pub fn set_hotkeys(&self, hotkeys: &Hotkeys) -> Vec<String> {
        self.state.controls_hotkey.replace(hotkeys.toggle_controls.clone());
        [(HOTKEY_CONTROLS, &hotkeys.toggle_controls), (HOTKEY_FULLSCREEN, &hotkeys.toggle_fullscreen)]
            .into_iter()
            .filter(|(id, combo)| {
                // SAFETY: hotkeys bound to our own window.
                unsafe {
                    let _ = UnregisterHotKey(Some(self.hwnd), *id);
                    parse_hotkey(combo)
                        .is_none_or(|(mods, vk)| RegisterHotKey(Some(self.hwnd), *id, mods | MOD_NOREPEAT, vk).is_err())
                }
            })
            .map(|(_, combo)| combo.clone())
            .collect()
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
    let mut mods = HOT_KEY_MODIFIERS(0);
    let mut key = None;
    for part in combo.split('+').map(str::trim) {
        match part.to_ascii_lowercase().as_str() {
            "alt" => mods |= MOD_ALT,
            "ctrl" | "control" => mods |= MOD_CONTROL,
            "shift" => mods |= MOD_SHIFT,
            "win" => mods |= MOD_WIN,
            k if key.is_none() => {
                let b = k.as_bytes();
                key = match (b.len(), k.strip_prefix('f').and_then(|n| n.parse::<u32>().ok())) {
                    (1, _) if b[0].is_ascii_alphanumeric() => Some(b[0].to_ascii_uppercase() as u32),
                    (_, Some(n @ 1..=24)) => Some(0x70 + n - 1),
                    _ => return None,
                };
            }
            _ => return None,
        }
    }
    key.map(|vk| (mods, vk))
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

fn show_menu(hwnd: HWND, st: &State, at: POINT) {
    let mode = match st.mode.get() {
        BehaviorMode::InvertedSmart => "Mode: Inverted Smart",
        BehaviorMode::Classic => "Mode: Classic",
    };
    let controls = format!("Toggle Controls ({})", st.controls_hotkey.borrow());
    let items: [Option<(TrayAction, &str)>; 12] = [
        Some((TrayAction::OpenSettings, "Settings...")),
        None,
        Some((TrayAction::ToggleControls, &controls)),
        Some((TrayAction::ToggleMode, mode)),
        None,
        Some((TrayAction::OffsetMinus, "Offset -100ms")),
        Some((TrayAction::OffsetPlus, "Offset +100ms")),
        Some((TrayAction::ResetOffset, "Reset Offset")),
        Some((TrayAction::RefetchLyrics, "Refetch Lyrics")),
        None,
        Some((TrayAction::Restart, "Restart Sirenuse")),
        Some((TrayAction::Quit, "Quit")),
    ];
    // SAFETY: the menu and label buffers live until TrackPopupMenuEx returns.
    let chosen = unsafe {
        let Ok(menu) = CreatePopupMenu() else { return };
        for item in items {
            let _ = match item {
                Some((action, label)) => {
                    let label = wide(label);
                    AppendMenuW(menu, MF_STRING, action as usize, PCWSTR(label.as_ptr()))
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
                        let at = POINT { x: (wp.0 & 0xFFFF) as i16 as i32, y: ((wp.0 >> 16) & 0xFFFF) as i16 as i32 };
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
                    _ => {}
                }
                return LRESULT(0);
            }
            WM_DESTROY => {
                notify(NIM_DELETE, hwnd, st.icon);
                let _ = UnregisterHotKey(Some(hwnd), HOTKEY_CONTROLS);
                let _ = UnregisterHotKey(Some(hwnd), HOTKEY_FULLSCREEN);
            }
            WM_NCDESTROY => {
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                Rc::decrement_strong_count(ptr);
            }
            m if m == st.taskbar_created => add_icon(hwnd, st.icon),
            _ => {}
        }
        DefWindowProcW(hwnd, msg, wp, lp)
    }
}

/// Monochrome Sirenuse mark: a white island pill with three lyric bars cut out and a
/// soft dark rim so it reads on light taskbars. Straight-alpha BGRA, top-down rows.
pub fn icon_pixels(size: i32) -> Vec<u32> {
    let s = size as f32;
    let rounded_box = |px: f32, py: f32, cx: f32, cy: f32, hw: f32, hh: f32| {
        let r = hw.min(hh);
        let qx = (px - cx).abs() - hw + r;
        let qy = (py - cy).abs() - hh + r;
        qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - r
    };
    let cover = |d: f32| (0.5 - d).clamp(0.0, 1.0);
    let mut out = Vec::with_capacity((size * size) as usize);
    for y in 0..size {
        for x in 0..size {
            let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
            let pill = rounded_box(px, py, s * 0.5, s * 0.5, s * 0.46, s * 0.24);
            let bars = [(-0.18, 0.07), (0.0, 0.13), (0.18, 0.09)]
                .iter()
                .map(|&(dx, hh)| rounded_box(px, py, s * (0.5 + dx), s * 0.5, s * 0.045, s * hh))
                .fold(f32::MAX, f32::min);
            let white = cover(pill) * (1.0 - cover(bars));
            let rim = (cover(pill - 1.0) - cover(pill)).max(0.0) * 0.55;
            let a = white + rim * (1.0 - white);
            let c = if a > 0.0 { (255.0 * white + 25.0 * rim * (1.0 - white)) / a } else { 0.0 };
            let (a, c) = ((a * 255.0).round() as u32, c.round() as u32);
            out.push(a << 24 | c << 16 | c << 8 | c);
        }
    }
    out
}

fn create_icon(size: i32) -> Result<HICON> {
    let pixels = icon_pixels(size);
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
    let mask_bits = vec![0u8; ((size as usize + 15) / 16 * 2) * size as usize];
    // SAFETY: the DIB holds exactly size*size 32-bit pixels; bitmaps are freed after the icon copies them.
    unsafe {
        let mut bits = std::ptr::null_mut();
        let color = CreateDIBSection(None, &bmi, DIB_RGB_COLORS, &mut bits, None, 0)?;
        std::ptr::copy_nonoverlapping(pixels.as_ptr(), bits.cast::<u32>(), pixels.len());
        let mask = CreateBitmap(size, size, 1, 1, Some(mask_bits.as_ptr().cast()));
        let info = ICONINFO { fIcon: true.into(), xHotspot: 0, yHotspot: 0, hbmMask: mask, hbmColor: color };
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
        assert_eq!(parse_hotkey("ctrl + shift + f5"), Some((MOD_CONTROL | MOD_SHIFT, 0x74)));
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
        let px = icon_pixels(s);
        let at = |x: i32, y: i32| px[(y * s + x) as usize];
        assert_eq!(px.len(), 1024);
        assert_eq!(at(0, 0) >> 24, 0, "corner transparent");
        assert_eq!(at(5, 16), 0xFFFF_FFFF, "pill body opaque white");
        assert_eq!(at(16, 16) >> 24, 0, "center bar cut out");
    }

    #[test]
    fn hicon_builds() {
        let icon = create_icon(32).unwrap();
        unsafe { DestroyIcon(icon).unwrap() };
    }
}
