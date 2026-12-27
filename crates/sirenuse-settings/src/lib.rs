//! On-demand native settings. No UI or worker survives closing this process.
use eframe::egui::{self, Color32, RichText, Stroke};
use serde_json::Value;
use sirenuse_core::{
    hotkeys::{ParsedBinding, format_binding, is_function_key},
    ipc::{DaemonStatus, IpcEndpoint, IpcRequest, IpcResponse, MonitorInfo, UpdatePhase},
    settings::*,
};
use std::{
    path::PathBuf,
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, ERROR_SUCCESS, GetLastError, HANDLE},
        System::{
            Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW},
            Threading::CreateMutexW,
        },
        UI::{
            Controls::Dialogs::{
                CommDlgExtendedError, GetOpenFileNameW, OFN_FILEMUSTEXIST, OFN_NOCHANGEDIR,
                OFN_PATHMUSTEXIST, OPENFILENAMEW,
            },
            WindowsAndMessaging::{FindWindowW, SW_RESTORE, SetForegroundWindow, ShowWindow},
        },
    },
    core::{PWSTR, w},
};

mod controls;
mod pages;
use controls::*;

const DEBOUNCE: Duration = Duration::from_millis(80);
const POLL: Duration = Duration::from_millis(1500);
const TITLE: &str = "Sirenuse Settings";

pub fn run_settings_window() -> Result<(), Box<dyn std::error::Error>> {
    let mutex = unsafe { CreateMutexW(None, false, w!("Local\\SirenuseSettingsMutex"))? };
    let _guard = MutexGuard(mutex);
    if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
        // The first process may still be constructing its native window.
        for _ in 0..40 {
            if let Ok(hwnd) = unsafe { FindWindowW(None, w!("Sirenuse Settings")) } {
                unsafe {
                    let _ = ShowWindow(hwnd, SW_RESTORE);
                    let _ = SetForegroundWindow(hwnd);
                }
                return Ok(());
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        return Err("Settings is starting but its window is not responding".into());
    }
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(TITLE)
            .with_icon(egui::IconData {
                rgba: sirenuse_core::icon_rgba(64),
                width: 64,
                height: 64,
            })
            .with_inner_size([710.0, 740.0])
            .with_min_inner_size([680.0, 480.0]),
        renderer: eframe::Renderer::Glow,
        vsync: true,
        ..Default::default()
    };
    eframe::run_native(
        TITLE,
        options,
        Box::new(|cc| Ok(Box::new(SettingsApp::new(&cc.egui_ctx)))),
    )
    .map_err(|e| e.to_string().into())
}
struct MutexGuard(HANDLE);
impl Drop for MutexGuard {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

#[derive(Clone, Copy)]
struct Palette {
    dark: bool,
    canvas: Color32,
    surface: Color32,

    ink: Color32,
    selection: Color32,
    card: Color32,
    border: Color32,

    muted: Color32,
}
impl Palette {
    fn new(dark: bool) -> Self {
        let c = |d, l| Color32::from_gray(if dark { d } else { l });
        Self {
            dark,
            canvas: c(29, 244),
            surface: c(21, 255),

            ink: c(255, 25),
            selection: c(48, 222),
            card: c(39, 255),
            border: c(56, 219),

            muted: c(177, 92),
        }
    }
    fn visuals(self) -> egui::Visuals {
        let mut v = if self.dark {
            egui::Visuals::dark()
        } else {
            egui::Visuals::light()
        };
        v.override_text_color = Some(self.ink);
        v.panel_fill = self.canvas;
        v.window_fill = self.surface;
        v.extreme_bg_color = self.surface;
        v.faint_bg_color = self.card;
        v.window_stroke = Stroke::new(1.0_f32, self.border);
        v.window_corner_radius = egui::CornerRadius::same(10);
        v.selection.bg_fill = self.selection;
        v.selection.stroke = Stroke::new(1.0_f32, self.ink);
        v.hyperlink_color = self.ink;
        for (widget, fill) in [
            (&mut v.widgets.noninteractive, self.surface),
            (
                &mut v.widgets.inactive,
                if self.dark {
                    self.selection
                } else {
                    self.surface
                },
            ),
            (
                &mut v.widgets.hovered,
                if self.dark {
                    Color32::from_gray(73)
                } else {
                    Color32::from_gray(232)
                },
            ),
            (
                &mut v.widgets.active,
                if self.dark {
                    Color32::from_gray(42)
                } else {
                    self.selection
                },
            ),
            (&mut v.widgets.open, self.selection),
        ] {
            widget.bg_fill = fill;
            widget.weak_bg_fill = fill;
            widget.bg_stroke = Stroke::new(1.0_f32, self.border);
            widget.fg_stroke = Stroke::new(1.0_f32, self.ink);
            widget.corner_radius = egui::CornerRadius::same(10);
        }
        // Slider rails stay visible on white panels; plain buttons keep their white fill.
        if !self.dark {
            v.widgets.inactive.bg_fill = self.selection;
        }
        v
    }
}
fn dark_from_registry_value(value: Option<u32>) -> bool {
    value != Some(1)
}
fn system_is_dark() -> bool {
    let mut value = 0u32;
    let mut bytes = 4u32;
    let result = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"),
            w!("AppsUseLightTheme"),
            RRF_RT_REG_DWORD,
            None,
            Some((&mut value as *mut u32).cast()),
            Some(&mut bytes),
        )
    };
    dark_from_registry_value((result == ERROR_SUCCESS && bytes == 4).then_some(value))
}
#[derive(Default)]
struct Pending(Option<Instant>);
impl Pending {
    fn edit(&mut self, now: Instant) {
        self.0.get_or_insert(now);
    }
    fn due(&self, now: Instant) -> bool {
        self.0
            .is_some_and(|t| now.saturating_duration_since(t) >= DEBOUNCE)
    }
}
fn value_diff(before: &Value, after: &Value) -> Value {
    if let (Some(a), Some(b)) = (before.as_object(), after.as_object()) {
        Value::Object(
            b.iter()
                .filter_map(|(k, v)| {
                    if a.get(k) == Some(v) {
                        None
                    } else {
                        Some((k.clone(), value_diff(a.get(k).unwrap_or(&Value::Null), v)))
                    }
                })
                .collect(),
        )
    } else {
        after.clone()
    }
}
fn settings_diff(before: &Settings, after: &Settings) -> Value {
    value_diff(
        &serde_json::to_value(before).expect("valid settings"),
        &serde_json::to_value(after).expect("valid settings"),
    )
}
fn merge_patch(target: &mut Value, patch: Value) {
    if let (Some(target), Some(patch)) = (target.as_object_mut(), patch.as_object()) {
        for (key, value) in patch {
            if value.is_object() {
                merge_patch(
                    target
                        .entry(key.clone())
                        .or_insert_with(|| serde_json::json!({})),
                    value.clone(),
                );
            } else {
                target.insert(key.clone(), value.clone());
            }
        }
    }
}
fn reorder<T>(items: &mut [T], index: usize, direction: isize) {
    if let Some(next) = index.checked_add_signed(direction) {
        if index < items.len() && next < items.len() {
            items.swap(index, next);
        }
    }
}
fn parse_players(text: &str) -> Vec<String> {
    let mut result: Vec<String> = Vec::new();
    for item in text.split(',').map(str::trim).filter(|s| !s.is_empty()) {
        if !result.iter().any(|s| s.eq_ignore_ascii_case(item)) {
            result.push(item.to_owned());
        }
    }
    result
}
fn allow_app_in_settings(system: &mut SystemSettings, app_id: &str) {
    let browser = sirenuse_core::players::is_browser_app(app_id);
    let curated = sirenuse_core::players::match_curated_player(app_id);
    if system.player_filter_mode == PlayerFilterMode::Curated {
        if let Some(c) = curated {
            system
                .disabled_curated_players
                .retain(|id| !id.eq_ignore_ascii_case(c.id));
        } else if !system
            .preferred_players
            .iter()
            .any(|p| p.eq_ignore_ascii_case(app_id))
        {
            system.preferred_players.push(app_id.to_owned());
        }
    } else {
        if browser {
            system.ignore_browsers = false;
        }
        let lower = app_id.to_lowercase();
        if !system.preferred_players.is_empty()
            && !system
                .preferred_players
                .iter()
                .any(|p| lower.contains(&p.trim().to_lowercase()))
        {
            system.preferred_players.push(app_id.to_owned());
        }
    }
}
fn send(request: IpcRequest) -> std::io::Result<IpcResponse> {
    IpcEndpoint::load()
        .ok_or(std::io::ErrorKind::NotFound.into())
        .and_then(|endpoint| endpoint.send(request, Duration::from_millis(250)))
}
fn select_file(image: bool) -> Result<Option<PathBuf>, String> {
    let mut file = [0u16; 32768];
    let mut dialog = OPENFILENAMEW {
        lStructSize: size_of::<OPENFILENAMEW>() as u32,
        lpstrFilter: if image {
            w!("Background (*.png;*.jpg;*.jpeg)\0*.png;*.jpg;*.jpeg\0\0")
        } else {
            w!("Lyrics (*.lrc;*.ttml)\0*.lrc;*.ttml\0\0")
        },
        lpstrFile: PWSTR(file.as_mut_ptr()),
        nMaxFile: file.len() as u32,
        Flags: OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR,
        ..Default::default()
    };
    if let Ok(hwnd) = unsafe { FindWindowW(None, w!("Sirenuse Settings")) } {
        dialog.hwndOwner = hwnd;
    }
    if unsafe { GetOpenFileNameW(&mut dialog) }.as_bool() {
        use std::os::windows::ffi::OsStringExt;
        let end = file.iter().position(|&c| c == 0).unwrap_or(file.len());
        Ok(Some(std::ffi::OsString::from_wide(&file[..end]).into()))
    } else {
        let error = unsafe { CommDlgExtendedError().0 };
        if error == 0 {
            Ok(None)
        } else if image {
            Err("Could not open the image picker. Windows closed the dialog before a file was chosen. Try again.".into())
        } else {
            Err("Could not open the lyrics file picker. Windows closed the dialog before a file was chosen. Try again.".into())
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum HotkeyField {
    ToggleControls,
    ToggleFullscreen,
    ToggleMini,
    MoveIsland,
    PlayPause,
    SeekBack,
    SeekForward,
    FullscreenStage,
    MiniView,
}

impl HotkeyField {
    fn is_global(self) -> bool {
        matches!(
            self,
            Self::ToggleControls | Self::ToggleFullscreen | Self::ToggleMini | Self::MoveIsland
        )
    }
}

fn egui_key_to_vk(key: egui::Key) -> Option<u32> {
    use egui::Key;
    let vk = match key {
        Key::A => 0x41, Key::B => 0x42, Key::C => 0x43, Key::D => 0x44, Key::E => 0x45,
        Key::F => 0x46, Key::G => 0x47, Key::H => 0x48, Key::I => 0x49, Key::J => 0x4A,
        Key::K => 0x4B, Key::L => 0x4C, Key::M => 0x4D, Key::N => 0x4E, Key::O => 0x4F,
        Key::P => 0x50, Key::Q => 0x51, Key::R => 0x52, Key::S => 0x53, Key::T => 0x54,
        Key::U => 0x55, Key::V => 0x56, Key::W => 0x57, Key::X => 0x58, Key::Y => 0x59,
        Key::Z => 0x5A,
        Key::Num0 => 0x30, Key::Num1 => 0x31, Key::Num2 => 0x32, Key::Num3 => 0x33,
        Key::Num4 => 0x34, Key::Num5 => 0x35, Key::Num6 => 0x36, Key::Num7 => 0x37,
        Key::Num8 => 0x38, Key::Num9 => 0x39,
        Key::F1 => 0x70, Key::F2 => 0x71, Key::F3 => 0x72, Key::F4 => 0x73, Key::F5 => 0x74,
        Key::F6 => 0x75, Key::F7 => 0x76, Key::F8 => 0x77, Key::F9 => 0x78, Key::F10 => 0x79,
        Key::F11 => 0x7A, Key::F12 => 0x7B, Key::F13 => 0x7C, Key::F14 => 0x7D, Key::F15 => 0x7E,
        Key::F16 => 0x7F, Key::F17 => 0x80, Key::F18 => 0x81, Key::F19 => 0x82, Key::F20 => 0x83,
        Key::Space => 0x20, Key::Tab => 0x09, Key::Enter => 0x0D, Key::Backspace => 0x08,
        Key::Delete => 0x2E, Key::Insert => 0x2D, Key::Home => 0x24, Key::End => 0x23,
        Key::PageUp => 0x21, Key::PageDown => 0x22,
        Key::ArrowLeft => 0x25, Key::ArrowUp => 0x26, Key::ArrowRight => 0x27, Key::ArrowDown => 0x28,
        Key::Minus => 0xBD, Key::Equals => 0xBB, Key::OpenBracket => 0xDB, Key::CloseBracket => 0xDD,
        Key::Semicolon => 0xBA, Key::Quote => 0xDE, Key::Comma => 0xBC, Key::Period => 0xBE,
        Key::Slash => 0xBF, Key::Backtick => 0xC0, Key::Backslash => 0xDC,
        _ => return None,
    };
    Some(vk)
}

struct SettingsApp {
    settings: Settings,
    saved: Settings,
    status: Option<DaemonStatus>,
    fallback_fonts: [bool; 3],
    monitors: Vec<MonitorInfo>,
    pending: Pending,
    offline_patch: Value,
    online: bool,
    note: String,
    tab: usize,
    search: String,
    custom_player_input: String,
    open_apps: Vec<sirenuse_win::apps::OpenApp>,
    open_apps_loaded: bool,
    system_dark: bool,
    applied_dark: Option<bool>,
    next_poll: Instant,
    preview: bool,
    mini_preview_lyrics: Option<bool>,
    confirm_page_reset: bool,
    confirm_reset: bool,
    confirm_offsets: bool,
    recording: Option<HotkeyField>,
    held_mods: (bool, bool, bool),
    hotkey_hint: String,
    update_popup_open: bool,
    saw_updating: bool,
}
impl SettingsApp {
    fn install_fonts(ctx: &egui::Context, fallback: [bool; 3]) {
        // The bundled egui font lacks Vietnamese glyphs used by real track metadata.
        let windows_dir = std::env::var_os("WINDIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
        if let Ok(bytes) = std::fs::read(windows_dir.join("Fonts/segoeui.ttf")) {
            let mut fonts = egui::FontDefinitions::default();
            fonts
                .font_data
                .insert("Segoe UI".into(), egui::FontData::from_owned(bytes).into());
            fonts
                .families
                .entry(egui::FontFamily::Proportional)
                .or_default()
                .insert(0, "Segoe UI".into());
            for (file, needed) in ["YuGothM.ttc", "malgun.ttf", "msyh.ttc"].into_iter().zip(fallback) {
                if !needed { continue; }
                if let Ok(bytes) = std::fs::read(windows_dir.join("Fonts").join(file)) {
                    fonts
                        .font_data
                        .insert(file.into(), egui::FontData::from_owned(bytes).into());
                    fonts
                        .families
                        .entry(egui::FontFamily::Proportional)
                        .or_default()
                        .push(file.into());
                }
            }
            for &(label, _, data, _) in sirenuse_win::fonts::BUNDLED {
                fonts
                    .font_data
                    .insert(label.into(), egui::FontData::from_static(data).into());
                fonts.families.insert(
                    egui::FontFamily::Name(label.into()),
                    vec![label.into(), "Segoe UI".into()],
                );
            }
            ctx.set_fonts(fonts);
        }
    }

    fn new(ctx: &egui::Context) -> Self {
        Self::install_fonts(ctx, [false; 3]);
        let settings = Settings::load(&Settings::default_path());
        let now = Instant::now();
        let mut app = Self {
            saved: settings.clone(),
            settings,
            status: None,
            fallback_fonts: [false; 3],
            monitors: sirenuse_win::fullscreen::enumerate_monitors()
                .into_iter()
                .map(|m| MonitorInfo {
                    id: m.id,
                    name: m.name,
                    bounds: m.bounds,
                    work_area: m.work_area,
                    dpi: m.dpi,
                    is_primary: m.is_primary,
                })
                .collect(),
            pending: Pending::default(),
            offline_patch: serde_json::json!({}),
            online: false,
            note: String::new(),
            tab: PAGE_ISLAND,
            search: String::new(),
            custom_player_input: String::new(),
            open_apps: Vec::new(),
            open_apps_loaded: false,
            system_dark: system_is_dark(),
            applied_dark: None,
            next_poll: now,
            preview: false,
            mini_preview_lyrics: None,
            confirm_page_reset: false,
            confirm_reset: false,
            confirm_offsets: false,
            recording: None,
            held_mods: (false, false, false),
            hotkey_hint: String::new(),
            update_popup_open: false,
            saw_updating: false,
        };
        app.refresh();
        app.settings.system.start_with_windows = sirenuse_win::startup::get().is_some();
        if app.settings != app.saved {
            app.pending.edit(now);
        }
        app.apply_theme(ctx);
        app
    }
    fn apply_theme(&mut self, ctx: &egui::Context) {
        let dark = match self.settings.appearance.theme {
            ThemeMode::Dark => true,
            ThemeMode::Light => false,
            ThemeMode::System => self.system_dark,
        };
        if self.applied_dark == Some(dark) {
            return;
        }
        ctx.set_theme(if dark {
            egui::Theme::Dark
        } else {
            egui::Theme::Light
        });
        ctx.set_visuals(Palette::new(dark).visuals());
        ctx.style_mut(|s| {
            s.spacing.item_spacing = egui::vec2(8.0, 8.0);
            s.spacing.scroll = egui::style::ScrollStyle::solid();
            s.spacing.scroll.bar_width = 7.;
            s.spacing.button_padding = egui::vec2(10.0, 5.0);
        });
        if let Ok(hwnd) = unsafe { FindWindowW(None, w!("Sirenuse Settings")) } {
            self.applied_dark = Some(dark);
            let value = i32::from(dark);
            unsafe {
                let _ = windows::Win32::Graphics::Dwm::DwmSetWindowAttribute(
                    hwnd,
                    windows::Win32::Graphics::Dwm::DWMWA_USE_IMMERSIVE_DARK_MODE,
                    (&value as *const i32).cast(),
                    4,
                );
            }
        }
    }
    fn refresh(&mut self) {
        self.next_poll = Instant::now() + POLL;
        match send(IpcRequest::GetState) {
            Ok(IpcResponse::State {
                status,
                mut settings,
                installed_fonts: _,
                monitors,
            }) => {
                let phase = status.update.phase;
                match phase {
                    UpdatePhase::Updating => self.saw_updating = true,
                    UpdatePhase::Available
                    | UpdatePhase::UpToDate
                    | UpdatePhase::Idle
                    | UpdatePhase::Error => self.saw_updating = false,
                    UpdatePhase::Checking | UpdatePhase::Restarting => {}
                }
                self.next_poll = Instant::now()
                    + if matches!(
                        phase,
                        UpdatePhase::Checking | UpdatePhase::Updating | UpdatePhase::Restarting
                    ) {
                        Duration::from_millis(200)
                    } else {
                        POLL
                    };
                self.online = true;
                self.status = Some(status);
                self.monitors = monitors;
                if self.offline_patch != serde_json::json!({}) {
                    match send(IpcRequest::PatchSettings {
                        patch: self.offline_patch.clone(),
                    }) {
                        Ok(IpcResponse::Ok) => {
                            let mut value =
                                serde_json::to_value(&settings).expect("valid settings");
                            merge_patch(&mut value, self.offline_patch.clone());
                            if let Ok(merged) = serde_json::from_value(value) {
                                settings = merged;
                            }
                            self.offline_patch = serde_json::json!({});
                            self.note.clear();
                        }
                        Ok(IpcResponse::Error { message }) => {
                            self.note = message;
                            return;
                        }
                        _ => {
                            self.online = false;
                            return;
                        }
                    }
                }
                if self.pending.0.is_none() {
                    self.settings = settings;
                    self.saved = self.settings.clone();
                }
            }
            Ok(IpcResponse::Error { message }) => {
                self.note = message;
            }
            _ => {
                self.online = false;
                self.status = None;
            }
        }
    }
    fn flush(&mut self) {
        if self.pending.0.is_none() {
            return;
        }
        self.settings.validate();
        let patch = settings_diff(&self.saved, &self.settings);
        if patch == serde_json::json!({}) {
            self.pending.0 = None;
            return;
        }
        let mut combined = self.offline_patch.clone();
        merge_patch(&mut combined, patch.clone());
        let result = send(IpcRequest::PatchSettings { patch: combined });
        match result {
            Ok(IpcResponse::Ok) => {
                self.online = true;
                self.offline_patch = serde_json::json!({});
                self.note.clear();
            }
            Ok(IpcResponse::Error { message }) => {
                self.note = format!("Could not save: {message}");
                self.pending.0 = Some(Instant::now() + Duration::from_secs(1));
                return;
            }
            Ok(_) => {
                self.note = "Unexpected save response".into();
                self.pending.0 = Some(Instant::now() + Duration::from_secs(1));
                return;
            }
            Err(_) => {
                self.online = false;
                if let Err(e) = self.settings.save(&Settings::default_path()) {
                    self.note = format!("Could not save locally: {e}");
                    self.pending.0 = Some(Instant::now() + Duration::from_secs(1));
                    return;
                }
                merge_patch(&mut self.offline_patch, patch);
                self.note.clear();
            }
        }
        self.saved = self.settings.clone();
        self.pending.0 = None;
    }
    fn action(&mut self, request: IpcRequest) {
        self.flush();
        if self.pending.0.is_some() {
            return;
        }
        let preview = match &request {
            IpcRequest::Preview { enabled } => Some(*enabled),
            _ => None,
        };
        match send(request) {
            Ok(IpcResponse::Ok) => {
                if let Some(enabled) = preview {
                    self.preview = enabled;
                }
                self.note.clear();
                self.refresh();
            }
            Ok(IpcResponse::Error { message }) => self.note = message,
            _ => {
                self.online = false;
                self.note = "Open Sirenuse to use this action".into();
            }
        }
    }
    fn hotkey_field_mut(&mut self, field: HotkeyField) -> &mut String {
        let h = &mut self.settings.behavior.hotkeys;
        match field {
            HotkeyField::ToggleControls => &mut h.toggle_controls,
            HotkeyField::ToggleFullscreen => &mut h.toggle_fullscreen,
            HotkeyField::ToggleMini => &mut h.toggle_mini,
            HotkeyField::MoveIsland => &mut h.move_island,
            HotkeyField::PlayPause => &mut h.play_pause,
            HotkeyField::SeekBack => &mut h.seek_back,
            HotkeyField::SeekForward => &mut h.seek_forward,
            HotkeyField::FullscreenStage => &mut h.fullscreen_stage,
            HotkeyField::MiniView => &mut h.mini_view,
        }
    }
    fn handle_hotkey_recording(&mut self, ctx: &egui::Context) {
        let Some(field) = self.recording else {
            return;
        };
        let (escape, key_pressed, mods) = ctx.input_mut(|i| {
            let mut esc = false;
            let mut pressed = None;
            for ev in &i.events {
                if let egui::Event::Key {
                    key,
                    pressed: true,
                    repeat: false,
                    modifiers,
                    ..
                } = ev
                {
                    if *key == egui::Key::Escape {
                        esc = true;
                    } else if let Some(vk) = egui_key_to_vk(*key) {
                        pressed = Some((vk, modifiers.ctrl, modifiers.alt, modifiers.shift));
                    }
                }
            }
            for k in [egui::Key::Tab, egui::Key::Space, egui::Key::Enter, egui::Key::Escape] {
                i.consume_key(egui::Modifiers::NONE, k);
                i.consume_key(egui::Modifiers::SHIFT, k);
                i.consume_key(egui::Modifiers::CTRL, k);
                i.consume_key(egui::Modifiers::ALT, k);
            }
            (esc, pressed, (i.modifiers.ctrl, i.modifiers.alt, i.modifiers.shift))
        });
        if escape {
            self.recording = None;
            self.held_mods = (false, false, false);
            self.hotkey_hint.clear();
            return;
        }
        if field == HotkeyField::MoveIsland {
            if let Some((vk, ctrl, alt, shift)) = key_pressed {
                *self.hotkey_field_mut(field) = format_binding(ParsedBinding {
                    ctrl,
                    alt,
                    shift,
                    win: false,
                    vk: Some(vk),
                });
                self.recording = None;
                self.held_mods = (false, false, false);
                self.hotkey_hint.clear();
                return;
            }
            let any_now = mods.0 || mods.1 || mods.2;
            let any_held = self.held_mods.0 || self.held_mods.1 || self.held_mods.2;
            if any_now {
                self.held_mods = (
                    self.held_mods.0 || mods.0,
                    self.held_mods.1 || mods.1,
                    self.held_mods.2 || mods.2,
                );
            } else if any_held {
                let (ctrl, alt, shift) = self.held_mods;
                *self.hotkey_field_mut(field) = format_binding(ParsedBinding {
                    ctrl,
                    alt,
                    shift,
                    win: false,
                    vk: None,
                });
                self.recording = None;
                self.held_mods = (false, false, false);
                self.hotkey_hint.clear();
            }
            return;
        }
        let Some((vk, ctrl, alt, shift)) = key_pressed else {
            return;
        };
        let has_mod = ctrl || alt || shift;
        if field.is_global() && !has_mod && !is_function_key(vk) {
            self.hotkey_hint =
                "Add Ctrl, Shift, or Alt (or use an F-key) for a global shortcut.".into();
            return;
        }
        *self.hotkey_field_mut(field) = format_binding(ParsedBinding {
            ctrl,
            alt,
            shift,
            win: false,
            vk: Some(vk),
        });
        self.recording = None;
        self.held_mods = (false, false, false);
        self.hotkey_hint.clear();
    }
    fn advanced(&mut self, ui: &mut egui::Ui) {
        group(ui, "Performance", |ui| {
            let a = &mut self.settings.appearance;
            choice(
                ui,
                "Frame rate",
                &mut a.fps_cap,
                &[(15, "15 fps"), (30, "30 fps"), (60, "60 fps")],
            );
            switch(
                ui,
                &mut a.low_power,
                "Save power (15 fps, still background)",
            );
        });
        group(ui, "Browser timing", |ui| {
            ui.horizontal(|ui| {
                ui.label("Browser bridge port");
                ui.add(
                    egui::DragValue::new(&mut self.settings.lyrics.bridge_port).range(1024..=65535),
                );
            });
            ui.weak("Match this port in the Sirenuse timing extension for Spotify Web or YouTube Music. Windows timing takes over when the extension is idle.");
        });
    }
    fn lyrics(&mut self, ui: &mut egui::Ui) {
        let has_track = self.status.as_ref().is_some_and(|s| s.track.is_some());
        group(ui, "Current track", |ui| {
            if let Some(s) = &self.status {
                if let Some(t) = &s.track {
                    ui.label(RichText::new(format!("{} - {}", t.artist, t.title)).strong());
                } else {
                    ui.label("No current track");
                }
                let source = s
                    .lyrics_source
                    .as_deref()
                    .or(s.lyrics_provider.as_deref())
                    .unwrap_or("Local file");
                let timing = match s.lyrics_sync.as_str() {
                    "word" => "Word by word",
                    "line" => "Line by line",
                    _ => "Plain text",
                };
                if s.lyrics_line_count > 0 {
                    ui.weak(format!(
                        "{source}   /   {timing}   /   {} lines",
                        s.lyrics_line_count
                    ));
                } else if s.track.is_some() {
                    ui.weak(match s.lyrics_status.as_str() {
                        "not_found" => {
                            "No lyrics found. Try another source or open a lyrics file."
                        }
                        "error" => "Could not load lyrics. Try refreshing in a moment.",
                        _ => "Looking for lyrics...",
                    });
                }
                if let Some(line) = &s.active_line_text {
                    ui.weak(line);
                }
            } else {
                ui.weak("Track and lyrics status unavailable");
            }
            if ui
                .add_enabled(self.online, egui::Button::new("Refresh lyrics"))
                .clicked()
            {
                self.action(IpcRequest::RefetchLyrics);
            }
        });

        group(ui, "This song timing", |ui| {
            let offset = self
                .status
                .as_ref()
                .map(|s| s.offset_ms - self.settings.lyrics.global_offset_ms)
                .unwrap_or(0);
            ui.horizontal(|ui| {
                ui.label("Song offset");
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.strong(format_offset(offset));
                });
            });
            ui.add_enabled_ui(self.online && has_track, |ui| {
                let gap = ui.spacing().item_spacing.x;
                let w = ((ui.available_width() - 2. * gap) / 3.).max(60.);
                ui.horizontal(|ui| {
                    if ui
                        .add_sized([w, 30.], egui::Button::new("Earlier 100 ms"))
                        .clicked()
                    {
                        self.action(IpcRequest::AdjustOffset { delta_ms: 100 });
                    }
                    if ui
                        .add_sized([w, 30.], egui::Button::new("Reset song"))
                        .clicked()
                    {
                        self.action(IpcRequest::ResetOffset);
                    }
                    if ui
                        .add_sized([w, 30.], egui::Button::new("Later 100 ms"))
                        .clicked()
                    {
                        self.action(IpcRequest::AdjustOffset { delta_ms: -100 });
                    }
                });
            });
            ui.weak("Shift lyrics earlier if words arrive late, or later if they arrive early.");
        });

        group(ui, "Local lyrics file", |ui| {
            ui.weak("Load a local .lrc or .ttml file for the current song.");
            if ui
                .add_enabled(
                    self.online && has_track,
                    egui::Button::new("Open lyrics file"),
                )
                .clicked()
            {
                match select_file(false) {
                    Ok(Some(path)) => self.action(IpcRequest::ImportLocalLyrics { path }),
                    Ok(None) => {}
                    Err(e) => self.note = e,
                }
            }
        });

        group(ui, "All songs timing", |ui| {
            slider(
                ui,
                "Global offset (ms)",
                &mut self.settings.lyrics.global_offset_ms,
                -5000..=5000,
            );
            ui.weak("Move right if words appear late across all songs. Move left if they appear early.");
            ui.horizontal_wrapped(|ui| {
                if ui
                    .add_enabled(
                        self.settings.lyrics.global_offset_ms != 0,
                        egui::Button::new("Reset global offset"),
                    )
                    .clicked()
                {
                    self.settings.lyrics.global_offset_ms = 0;
                }
                if ui
                    .add_enabled(self.online, egui::Button::new("Clear saved song offsets"))
                    .clicked()
                {
                    self.confirm_offsets = true;
                }
            });
            if self.confirm_offsets {
                ui.horizontal_wrapped(|ui| {
                    ui.label("Clear all saved per-song offsets?");
                    if ui.button("Clear offsets").clicked() {
                        self.action(IpcRequest::ClearTrackOffsets);
                        self.confirm_offsets = false;
                    }
                    if ui.button("Cancel").clicked() {
                        self.confirm_offsets = false;
                    }
                });
            }
        });
    }
    fn sources(&mut self, ui: &mut egui::Ui) {
        ui.label("Sirenuse tries the first source, then works down the list.");
        let mut movement = None;
        let count = self.settings.lyrics.providers.len();
        for (i, p) in self.settings.lyrics.providers.iter_mut().enumerate() {
            if let Some(direction) = provider(ui, i, count, &p.id, &mut p.enabled) {
                movement = Some((i, direction));
            }
        }
        if let Some((index, direction)) = movement {
            reorder(&mut self.settings.lyrics.providers, index, direction);
        }
        choice(
            ui,
            "Preferred timing",
            &mut self.settings.lyrics.quality_target,
            &[
                (QualityTarget::Word, "Each word"),
                (QualityTarget::Line, "Each line"),
                (QualityTarget::Any, "Any lyrics"),
            ],
        );
    }
    fn system(&mut self, ui: &mut egui::Ui) {
        let dark = ui.visuals().dark_mode;
        let kind_colors = |is_browser: bool| -> (Color32, Color32, Color32, Color32) {
            if is_browser {
                if dark {
                    (
                        Color32::from_rgb(96, 165, 250),
                        Color32::from_rgb(147, 197, 253),
                        Color32::from_rgb(33, 44, 58),
                        Color32::from_rgb(59, 102, 156),
                    )
                } else {
                    (
                        Color32::from_rgb(37, 99, 235),
                        Color32::from_rgb(29, 78, 216),
                        Color32::from_rgb(237, 244, 255),
                        Color32::from_rgb(78, 132, 219),
                    )
                }
            } else if dark {
                (
                    Color32::from_rgb(74, 222, 128),
                    Color32::from_rgb(134, 239, 172),
                    Color32::from_rgb(34, 49, 40),
                    Color32::from_rgb(56, 118, 79),
                )
            } else {
                (
                    Color32::from_rgb(22, 163, 74),
                    Color32::from_rgb(21, 128, 61),
                    Color32::from_rgb(236, 250, 241),
                    Color32::from_rgb(74, 173, 111),
                )
            }
        };

        let mut select_source: Option<Option<String>> = None;
        let sources = self
            .status
            .as_ref()
            .map(|s| s.media_sources.clone())
            .unwrap_or_default();
        let pinned = self
            .status
            .as_ref()
            .and_then(|s| s.pinned_source.clone());

        group(ui, "Active media sources", |ui| {
            ui.horizontal(|ui| {
                ui.weak("Switch or pin the player Sirenuse follows right now.");
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let auto_on = pinned.is_none();
                    if ui
                        .add_enabled(
                            self.online,
                            egui::Button::new("Auto")
                                .fill(if auto_on {
                                    Palette::new(dark).selection
                                } else {
                                    Palette::new(dark).surface
                                })
                                .stroke(Stroke::new(
                                    1.0_f32,
                                    if auto_on {
                                        Palette::new(dark).ink
                                    } else {
                                        Palette::new(dark).border
                                    },
                                )),
                        )
                        .clicked()
                    {
                        select_source = Some(None);
                    }
                });
            });
            if !self.online {
                ui.weak("Open Sirenuse to inspect and switch active media sessions.");
            } else if sources.is_empty() {
                ui.weak("No apps are sending Windows media controls right now.");
            } else {
                for src in &sources {
                    let (dot_col, txt_col, fill_col, border_col) = kind_colors(src.is_browser);
                    let kind_label = if src.is_browser { "Browser" } else { "Music" };
                    let state_label = match src.status {
                        sirenuse_core::model::PlaybackStatus::Playing => "Playing",
                        sirenuse_core::model::PlaybackStatus::Paused => "Paused",
                        sirenuse_core::model::PlaybackStatus::Stopped => "Idle",
                    };
                    egui::Frame::new()
                        .fill(if src.active {
                            fill_col
                        } else {
                            Palette::new(dark).surface
                        })
                        .stroke(Stroke::new(
                            1.0_f32,
                            if src.active {
                                border_col
                            } else {
                                Palette::new(dark).border
                            },
                        ))
                        .corner_radius(8)
                        .inner_margin(8)
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                let (dot_r, _) = ui.allocate_exact_size(
                                    egui::vec2(10., 10.),
                                    egui::Sense::hover(),
                                );
                                ui.painter().circle_filled(dot_r.center(), 4., dot_col);
                                ui.vertical(|ui| {
                                    ui.set_max_width((ui.available_width() - 145.).max(90.));
                                    ui.spacing_mut().item_spacing.y = 1.;
                                    ui.horizontal_wrapped(|ui| {
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new(&src.display_name).strong(),
                                            )
                                            .truncate(),
                                        );
                                        ui.label(
                                            RichText::new(format!("{kind_label} / {state_label}"))
                                                .size(11.)
                                                .color(txt_col),
                                        );
                                    });
                                    let track_info =
                                        if src.title.is_empty() && src.artist.is_empty() {
                                            "No track info".to_owned()
                                        } else if src.artist.is_empty() {
                                            src.title.clone()
                                        } else if src.title.is_empty() {
                                            src.artist.clone()
                                        } else {
                                            format!("{} - {}", src.title, src.artist)
                                        };
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(track_info).weak().size(11.5),
                                        )
                                        .truncate(),
                                    );
                                });
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        let btn_label = if src.pinned {
                                            "Pinned"
                                        } else if src.active {
                                            "Following"
                                        } else {
                                            "Follow"
                                        };
                                        let follow_resp = ui.add_enabled(
                                            self.online,
                                            egui::Button::new(btn_label),
                                        );
                                        follow_resp.widget_info(|| {
                                            egui::WidgetInfo::labeled(
                                                egui::WidgetType::Button,
                                                self.online,
                                                format!("{btn_label} {}", src.display_name),
                                            )
                                        });
                                        if follow_resp.clicked() {
                                            select_source = Some(Some(src.app_id.clone()));
                                        }
                                        if !src.allowed {
                                            let allow_resp = ui.button("Allow");
                                            allow_resp.widget_info(|| {
                                                egui::WidgetInfo::labeled(
                                                    egui::WidgetType::Button,
                                                    true,
                                                    format!("Allow {}", src.display_name),
                                                )
                                            });
                                            if allow_resp.clicked() {
                                                allow_app_in_settings(
                                                    &mut self.settings.system,
                                                    &src.app_id,
                                                );
                                            }
                                        }
                                    },
                                );
                            });
                        });
                }
            }

            ui.add_space(4.);
            let open_hdr = egui::CollapsingHeader::new("Add from open windows")
                .default_open(false)
                .show(ui, |ui| {
                    if !self.open_apps_loaded {
                        self.open_apps = sirenuse_win::apps::enumerate_open_apps();
                        self.open_apps_loaded = true;
                    }
                    if ui.button("Refresh list").clicked() {
                        self.open_apps = sirenuse_win::apps::enumerate_open_apps();
                    }
                    if self.open_apps.is_empty() {
                        ui.weak("No open desktop windows found.");
                    } else {
                        for app in &self.open_apps {
                            let (dot_col, _, _, _) = kind_colors(app.is_browser);
                            let already_allowed =
                                sirenuse_core::players::PlayerFilter::from_system(
                                    &self.settings.system,
                                )
                                .allows(&app.app_id);
                            ui.horizontal(|ui| {
                                let (dot_r, _) = ui.allocate_exact_size(
                                    egui::vec2(10., 10.),
                                    egui::Sense::hover(),
                                );
                                ui.painter().circle_filled(dot_r.center(), 3.8, dot_col);
                                ui.vertical(|ui| {
                                    ui.set_max_width((ui.available_width() - 78.).max(90.));
                                    ui.spacing_mut().item_spacing.y = 0.;
                                    ui.add(egui::Label::new(&app.display_name).truncate());
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(&app.window_title).weak().size(11.),
                                        )
                                        .truncate(),
                                    );
                                });
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if already_allowed {
                                            ui.add_enabled(false, egui::Button::new("Added"));
                                        } else {
                                            let add_resp = ui.button("Add");
                                            add_resp.widget_info(|| {
                                                egui::WidgetInfo::labeled(
                                                    egui::WidgetType::Button,
                                                    true,
                                                    format!("Add {}", app.display_name),
                                                )
                                            });
                                            if add_resp.clicked() {
                                                allow_app_in_settings(
                                                    &mut self.settings.system,
                                                    &app.app_id,
                                                );
                                            }
                                        }
                                    },
                                );
                            });
                        }
                    }
                });
            let _ = open_hdr;
        });
        if let Some(target) = select_source {
            self.action(IpcRequest::SelectMediaSource { app_id: target });
        }

        group(ui, "Music apps", |ui| {
            let mut allow_browsers = !self.settings.system.ignore_browsers;
            if switch(ui, &mut allow_browsers, "Allow web browsers") {
                self.settings.system.ignore_browsers = !allow_browsers;
            }
            ui.weak("Off by default so browser videos and games do not hijack the island.");
            if self.settings.system.player_filter_mode == PlayerFilterMode::All {
                ui.horizontal_wrapped(|ui| {
                    ui.weak("Using legacy custom app filter.");
                    if ui.button("Use curated defaults").clicked() {
                        self.settings.system.player_filter_mode = PlayerFilterMode::Curated;
                        self.settings.system.ignore_browsers = true;
                        self.settings.system.disabled_curated_players =
                            sirenuse_core::players::default_disabled_curated_players();
                    }
                });
            }
            ui.add_space(4.);
            let total_curated = sirenuse_core::players::CURATED_PLAYERS.len();
            let enabled_curated = sirenuse_core::players::CURATED_PLAYERS
                .iter()
                .filter(|p| {
                    !self
                        .settings
                        .system
                        .disabled_curated_players
                        .iter()
                        .any(|d| d.eq_ignore_ascii_case(p.id))
                })
                .count();
            egui::CollapsingHeader::new(format!(
                "Curated music apps ({enabled_curated}/{total_curated})"
            ))
            .default_open(true)
            .show(ui, |ui| {
                let is_curated =
                    self.settings.system.player_filter_mode == PlayerFilterMode::Curated;
                ui.add_enabled_ui(is_curated, |ui| {
                    let col_w = ((ui.available_width() - 12.) * 0.5).max(120.);
                    for pair in sirenuse_core::players::CURATED_PLAYERS.chunks(2) {
                        ui.horizontal(|ui| {
                            for player in pair {
                                let mut checked = !self
                                    .settings
                                    .system
                                    .disabled_curated_players
                                    .iter()
                                    .any(|d| d.eq_ignore_ascii_case(player.id));
                                if ui
                                    .add_sized(
                                        [col_w, 22.],
                                        egui::Checkbox::new(&mut checked, player.name),
                                    )
                                    .changed()
                                {
                                    if checked {
                                        self.settings
                                            .system
                                            .disabled_curated_players
                                            .retain(|d| !d.eq_ignore_ascii_case(player.id));
                                    } else if !self
                                        .settings
                                        .system
                                        .disabled_curated_players
                                        .iter()
                                        .any(|d| d.eq_ignore_ascii_case(player.id))
                                    {
                                        self.settings
                                            .system
                                            .disabled_curated_players
                                            .push(player.id.into());
                                    }
                                }
                            }
                        });
                    }
                });
            });

            ui.add_space(4.);
            ui.label("Custom apps");
            if !self.settings.system.preferred_players.is_empty() {
                let mut remove_idx = None;
                ui.horizontal_wrapped(|ui| {
                    for (idx, p) in self.settings.system.preferred_players.iter().enumerate() {
                        let chip_resp = ui.button(format!("{p}  x"));
                        chip_resp.widget_info(|| {
                            egui::WidgetInfo::labeled(
                                egui::WidgetType::Button,
                                true,
                                format!("Remove {p}"),
                            )
                        });
                        if chip_resp.clicked() {
                            remove_idx = Some(idx);
                        }
                    }
                });
                if let Some(idx) = remove_idx {
                    self.settings.system.preferred_players.remove(idx);
                }
            }
            ui.horizontal(|ui| {
                let edit = ui.add(
                    egui::TextEdit::singleline(&mut self.custom_player_input)
                        .hint_text("Add app name or ID")
                        .desired_width((ui.available_width() - 64.).max(100.)),
                );
                let add_clicked = ui.button("Add").clicked()
                    || (edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)));
                if add_clicked {
                    for entry in parse_players(&self.custom_player_input) {
                        if !self
                            .settings
                            .system
                            .preferred_players
                            .iter()
                            .any(|p| p.eq_ignore_ascii_case(&entry))
                        {
                            self.settings.system.preferred_players.push(entry);
                        }
                    }
                    self.custom_player_input.clear();
                }
            });
        });

        group(ui, "Startup and updates", |ui| {
            let mut startup = self.settings.system.start_with_windows;
            if switch(ui, &mut startup, "Start with Windows") {
                let result = if startup {
                    std::env::current_exe()
                        .map_err(|e| e.to_string())
                        .and_then(|exe| {
                            sirenuse_win::startup::enable(&sirenuse_win::startup::command_for(&exe))
                                .map_err(|e| e.to_string())
                        })
                } else {
                    sirenuse_win::startup::disable().map_err(|e| e.to_string())
                };
                match result {
                    Ok(()) => self.settings.system.start_with_windows = startup,
                    Err(e) => self.note = format!("Startup registration failed: {e}"),
                }
            }
            switch(
                ui,
                &mut self.settings.system.check_for_updates,
                "Check for updates automatically",
            );
            let update = self.status.as_ref().map(|s| s.update.clone());
            let phase = update.as_ref().map_or(UpdatePhase::Idle, |u| u.phase);
            ui.horizontal_wrapped(|ui| {
                if ui
                    .add_enabled(
                        self.online
                            && !matches!(
                                phase,
                                UpdatePhase::Checking
                                    | UpdatePhase::Updating
                                    | UpdatePhase::Restarting
                            ),
                        egui::Button::new("Check for updates"),
                    )
                    .clicked()
                {
                    self.action(IpcRequest::CheckForUpdates);
                }
                match phase {
                    UpdatePhase::Checking => {
                        ui.weak("Checking...");
                    }
                    UpdatePhase::UpToDate => {
                        ui.weak("Up to date");
                    }
                    UpdatePhase::Available => {
                        let latest = update
                            .as_ref()
                            .and_then(|u| u.latest_version.as_deref())
                            .unwrap_or("");
                        ui.label(format!("v{latest} available"));
                        if ui.button("View update").clicked() {
                            self.update_popup_open = true;
                        }
                    }
                    UpdatePhase::Updating => {
                        ui.weak("Updating...");
                    }
                    UpdatePhase::Restarting => {
                        ui.weak("Restarting...");
                    }
                    UpdatePhase::Error => {
                        let msg = update
                            .as_ref()
                            .and_then(|u| u.message.as_deref())
                            .unwrap_or("Update check failed");
                        ui.weak(msg);
                    }
                    UpdatePhase::Idle => {}
                }
            });
        });

        let mut restart_daemon = false;
        group(ui, "App", |ui| {
            ui.horizontal_wrapped(|ui| {
                if ui
                    .add_enabled(self.online, egui::Button::new("Restart Sirenuse"))
                    .clicked()
                {
                    restart_daemon = true;
                }
                if ui.button("Restore all defaults").clicked() {
                    self.confirm_reset = true;
                }
            });
            if self.confirm_reset {
                ui.horizontal_wrapped(|ui| {
                    ui.label("Reset every setting to defaults?");
                    if ui.button("Reset settings").clicked() {
                        match sirenuse_win::startup::disable() {
                            Ok(()) => {
                                let _ = std::fs::remove_file(
                                    sirenuse_core::store::data_dir().join("mini_window.json"),
                                );
                                self.settings = Settings::default();
                                self.custom_player_input.clear();
                                self.pending.edit(Instant::now());
                                self.flush();
                                self.confirm_reset = false;
                            }
                            Err(e) => self.note = format!("Could not disable startup: {e}"),
                        }
                    }
                    if ui.button("Cancel").clicked() {
                        self.confirm_reset = false;
                    }
                });
            }
            ui.add_space(4.);
            ui.weak(format!(
                "Sirenuse {} | Native egui / OpenGL",
                env!("CARGO_PKG_VERSION")
            ));
            ui.weak(
                Settings::default_path()
                    .parent()
                    .unwrap_or(std::path::Path::new(""))
                    .display()
                    .to_string(),
            );
        });
        if restart_daemon {
            self.action(IpcRequest::RestartDaemon);
        }
    }
    fn has_available_update(&self) -> bool {
        self.status.as_ref().is_some_and(|s| {
            s.update.latest_version.is_some()
                && matches!(
                    s.update.phase,
                    UpdatePhase::Available
                        | UpdatePhase::Updating
                        | UpdatePhase::Restarting
                        | UpdatePhase::Error
                )
        })
    }
}
fn slider<T: egui::emath::Numeric>(
    ui: &mut egui::Ui,
    label: &str,
    value: &mut T,
    range: std::ops::RangeInclusive<T>,
) {
    ui.horizontal(|ui| {
        let caption = ui
            .allocate_ui(egui::vec2(158., 26.), |ui| {
                ui.set_min_width(158.);
                ui.label(label)
            })
            .inner;
        ui.spacing_mut().slider_width = (ui.available_width() - 75.).max(80.);
        let mut s = egui::Slider::new(value, range);
        if !T::INTEGRAL {
            s = s.fixed_decimals(2);
        }
        ui.add(s).labelled_by(caption.id);
    });
}
fn format_offset(offset: i32) -> String {
    if offset == 0 {
        "0 ms".into()
    } else {
        format!("{offset:+} ms")
    }
}
impl eframe::App for SettingsApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        let now = Instant::now();
        let minimized = ctx.input(|i| i.viewport().minimized == Some(true));
        if self.pending.due(now) {
            self.flush();
        }
        if ctx.input(|i| i.viewport().close_requested()) {
            self.flush();
            if self.pending.0.is_some() {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            }
        }
        if !minimized && now >= self.next_poll {
            self.refresh();
            if self
                .status
                .as_ref()
                .is_some_and(|s| s.update.phase == UpdatePhase::Restarting)
                || (self.saw_updating && !self.online)
            {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                return;
            }
            // These three Windows font collections total about 45 MiB. Load only
            // scripts the current metadata needs and release them on track change.
            let mut fallback = [false; 3];
            if let Some(t) = self.status.as_ref().and_then(|s| s.track.as_ref()) {
                for c in t.artist.chars().chain(t.title.chars()).chain(t.album.chars()) {
                    match c as u32 {
                        0x3040..=0x30ff | 0x31f0..=0x31ff => fallback[0] = true,
                        0x1100..=0x11ff | 0x3130..=0x318f | 0xac00..=0xd7af => fallback[1] = true,
                        0x3400..=0x9fff | 0xf900..=0xfaff => fallback[2] = true,
                        _ => {}
                    }
                }
            }
            if fallback != self.fallback_fonts {
                Self::install_fonts(ctx, fallback);
                self.fallback_fonts = fallback;
            }
        }
        self.apply_theme(ctx);
        let before = self.settings.clone();
        self.show_panels(ctx);
        if self.settings != before {
            self.pending.edit(now);
        }
        if let Some(start) = self.pending.0 {
            ctx.request_repaint_after((start + DEBOUNCE).saturating_duration_since(Instant::now()));
        }
        if !minimized {
            ctx.request_repaint_after(self.next_poll.saturating_duration_since(Instant::now()));
        }
    }
    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        if self.preview {
            let _ = send(IpcRequest::Preview { enabled: false });
        }
        self.flush();
    }
}
#[cfg(test)]
mod tests;
