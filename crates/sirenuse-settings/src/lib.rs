//! On-demand native settings. No UI or worker survives closing this process.
use eframe::egui::{self, Color32, RichText, Stroke};
use serde_json::Value;
use sirenuse_core::{
    ipc::{DaemonStatus, IpcEndpoint, IpcRequest, IpcResponse, MonitorInfo},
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
        } else {
            Err(format!("File dialog failed: {error}"))
        }
    }
}

struct SettingsApp {
    settings: Settings,
    saved: Settings,
    status: Option<DaemonStatus>,
    fonts: Vec<String>,
    monitors: Vec<MonitorInfo>,
    pending: Pending,
    offline_patch: Value,
    online: bool,
    note: String,
    tab: usize,
    players: String,
    font_filter: String,
    system_dark: bool,
    applied_dark: Option<bool>,
    next_poll: Instant,
    preview: bool,
    confirm_reset: bool,
    confirm_offsets: bool,
}
impl SettingsApp {
    fn new(ctx: &egui::Context) -> Self {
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
            for file in ["YuGothM.ttc", "malgun.ttf", "msyh.ttc"] {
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
            ctx.set_fonts(fonts);
        }
        let settings = Settings::load(&Settings::default_path());
        let now = Instant::now();
        let mut app = Self {
            saved: settings.clone(),
            settings,
            status: None,
            fonts: sirenuse_win::fonts::system_font_families().unwrap_or_default(),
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
            tab: 0,
            players: String::new(),
            font_filter: String::new(),
            system_dark: system_is_dark(),
            applied_dark: None,
            next_poll: now,
            preview: false,
            confirm_reset: false,
            confirm_offsets: false,
        };
        app.refresh();
        app.settings.system.start_with_windows = sirenuse_win::startup::get().is_some();
        if app.settings != app.saved {
            app.pending.edit(now);
        }
        app.players = app.settings.system.preferred_players.join(", ");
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
                installed_fonts,
                monitors,
            }) => {
                self.online = true;
                self.status = Some(status);
                self.fonts = installed_fonts;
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
                    self.players = self.settings.system.preferred_players.join(", ");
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
                self.note = "This action requires the running daemon".into();
            }
        }
    }
    fn behavior(&mut self, ui: &mut egui::Ui) {
        let b = &mut self.settings.behavior;
        choice(
            ui,
            "Open controls",
            &mut b.mode,
            &[
                (BehaviorMode::InvertedSmart, "Auto-dodge tabs"),
                (BehaviorMode::Classic, "Click or hover"),
            ],
        );
        ui.weak(match b.mode {
            BehaviorMode::InvertedSmart => {
                "Move toward your tabs to hide the island. Hold at the top edge to open it."
            }
            BehaviorMode::Classic => "Point at the island or click it to open playback controls.",
        });
        ui.separator();
        choice(
            ui,
            "In fullscreen",
            &mut b.fullscreen_rule,
            &[
                (FullscreenRule::Hide, "Hide"),
                (FullscreenRule::ThinLip, "Show a thin strip"),
                (FullscreenRule::DimClickThrough, "Dim and ignore clicks"),
            ],
        );
        switch(
            ui,
            &mut b.pause_retract_to_hidden,
            "Retract to hidden when paused",
        );
        slider(ui, "Song peek (sec)", &mut b.song_peek_sec, 0..=30);
        switch(
            ui,
            &mut b.drag_suppression,
            "Suppress expansion while dragging",
        );
        egui::ComboBox::from_label("Monitor")
            .selected_text(b.monitor_id.as_deref().unwrap_or("Primary monitor"))
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut b.monitor_id, None, "Primary monitor");
                for m in &self.monitors {
                    ui.selectable_value(
                        &mut b.monitor_id,
                        Some(m.name.clone()),
                        format!("{} ({} DPI)", m.name, m.dpi),
                    );
                }
            });
        ui.separator();
        if let Some(s) = &self.status {
            ui.label(format!(
                "Controls  {} ({})     Fullscreen  {} ({})",
                b.hotkeys.toggle_controls,
                registration(s.hotkey_status.toggle_controls),
                b.hotkeys.toggle_fullscreen,
                registration(s.hotkey_status.toggle_fullscreen)
            ));
        } else {
            ui.weak("Hotkey registration status unavailable while offline");
        }
    }
    fn appearance(&mut self, ui: &mut egui::Ui) {
        let a = &mut self.settings.appearance;
        let t = &mut self.settings.typography;
        ui.label("Aurora looks");
        ui.horizontal_wrapped(|ui| {
            // Map the Aurora look recipes to native rendering options.
            for (
                name,
                rgb,
                custom,
                family,
                weight,
                layout,
                glow,
                align,
                ink,
                word,
                bg,
                dark,
                motion,
            ) in [
                (
                    "Aurora",
                    [109, 59, 209],
                    false,
                    "Spotify Mix",
                    800,
                    2,
                    1,
                    TextAlign::Left,
                    TextColorMode::White,
                    WordAnimation::Fill,
                    BackdropMode::LiquidColorWave,
                    0.45,
                    0,
                ),
                (
                    "Neon",
                    [255, 47, 179],
                    false,
                    "Neon tube",
                    700,
                    3,
                    2,
                    TextAlign::Center,
                    TextColorMode::AccentTint,
                    WordAnimation::Glow,
                    BackdropMode::StaticGradient,
                    0.35,
                    0,
                ),
                (
                    "Minimal",
                    [143, 152, 171],
                    false,
                    "System",
                    700,
                    3,
                    0,
                    TextAlign::Left,
                    TextColorMode::White,
                    WordAnimation::Fill,
                    BackdropMode::LiquidColorWave,
                    0.6,
                    0,
                ),
                (
                    "Karaoke",
                    [255, 61, 139],
                    true,
                    "Rounded",
                    900,
                    6,
                    0,
                    TextAlign::Center,
                    TextColorMode::White,
                    WordAnimation::Karaoke,
                    BackdropMode::StaticGradient,
                    0.5,
                    1,
                ),
                (
                    "Gothic",
                    [194, 31, 63],
                    true,
                    "Gothic",
                    700,
                    3,
                    1,
                    TextAlign::Center,
                    TextColorMode::White,
                    WordAnimation::Glow,
                    BackdropMode::StaticGradient,
                    0.62,
                    1,
                ),
                (
                    "Black Metal",
                    [174, 191, 205],
                    true,
                    "Gothic",
                    700,
                    3,
                    1,
                    TextAlign::Center,
                    TextColorMode::White,
                    WordAnimation::Focus,
                    BackdropMode::LiquidColorWave,
                    0.6,
                    1,
                ),
                (
                    "Lounge",
                    [227, 163, 90],
                    true,
                    "Serif",
                    700,
                    4,
                    1,
                    TextAlign::Left,
                    TextColorMode::White,
                    WordAnimation::Wave,
                    BackdropMode::LiquidColorWave,
                    0.45,
                    2,
                ),
                (
                    "Retro",
                    [255, 176, 0],
                    true,
                    "Mono",
                    700,
                    3,
                    1,
                    TextAlign::Left,
                    TextColorMode::AccentTint,
                    WordAnimation::Typewriter,
                    BackdropMode::SolidDark,
                    0.45,
                    0,
                ),
                (
                    "Synthwave",
                    [255, 79, 216],
                    true,
                    "Outfit",
                    900,
                    3,
                    1,
                    TextAlign::Center,
                    TextColorMode::White,
                    WordAnimation::Fill,
                    BackdropMode::StaticGradient,
                    0.3,
                    0,
                ),
                (
                    "Zen",
                    [159, 216, 184],
                    true,
                    "Serif",
                    500,
                    3,
                    1,
                    TextAlign::Center,
                    TextColorMode::White,
                    WordAnimation::Focus,
                    BackdropMode::StaticGradient,
                    0.55,
                    1,
                ),
                (
                    "Sunset",
                    [255, 138, 76],
                    true,
                    "Inter",
                    800,
                    2,
                    1,
                    TextAlign::Left,
                    TextColorMode::AccentTint,
                    WordAnimation::Glow,
                    BackdropMode::StaticGradient,
                    0.4,
                    3,
                ),
                (
                    "Midnight",
                    [122, 162, 255],
                    true,
                    "Inter",
                    800,
                    2,
                    1,
                    TextAlign::Left,
                    TextColorMode::AccentTint,
                    WordAnimation::Fill,
                    BackdropMode::StaticGradient,
                    0.6,
                    0,
                ),
                (
                    "Vaporwave",
                    [255, 113, 206],
                    true,
                    "Wide",
                    700,
                    0,
                    1,
                    TextAlign::Left,
                    TextColorMode::White,
                    WordAnimation::Glow,
                    BackdropMode::StaticGradient,
                    0.3,
                    0,
                ),
                (
                    "Ocean",
                    [95, 212, 255],
                    true,
                    "Rounded",
                    800,
                    0,
                    1,
                    TextAlign::Left,
                    TextColorMode::White,
                    WordAnimation::Glow,
                    BackdropMode::StaticGradient,
                    0.3,
                    2,
                ),
                (
                    "Rain",
                    [127, 178, 255],
                    false,
                    "Inter",
                    700,
                    3,
                    1,
                    TextAlign::Center,
                    TextColorMode::White,
                    WordAnimation::Glow,
                    BackdropMode::StaticGradient,
                    0.55,
                    1,
                ),
            ] {
                let color = egui::Color32::from_rgb(rgb[0], rgb[1], rgb[2]);
                if ui
                    .add(egui::Button::new(name).stroke(egui::Stroke::new(1_f32, color)))
                    .clicked()
                {
                    a.accent = if custom {
                        AccentMode::Custom(rgb)
                    } else {
                        AccentMode::AlbumAuto
                    };
                    a.stage_layout = layout;
                    a.backdrop = bg;
                    a.darkening = dark;
                    t.font_family = family.into();
                    t.font_weight = weight;
                    t.text_align = align;
                    t.text_color = ink;
                    t.word_animation = word;
                    t.line_motion = motion;
                    t.glow = glow;
                }
            }
        });
        ui.horizontal(|ui| {
            if ui.button("Album accent").clicked() {
                a.accent = AccentMode::AlbumAuto;
            }
            let mut rgb = if let AccentMode::Custom(c) = a.accent {
                c
            } else {
                [255; 3]
            };
            if ui.color_edit_button_srgb(&mut rgb).changed() {
                a.accent = AccentMode::Custom(rgb);
            }
            ui.label("Custom accent");
        });
        ui.label("Fullscreen layout");
        ui.horizontal_wrapped(|ui| {
            for (i, name) in [
                "Split",
                "Mirrored",
                "Poster",
                "Lyrics only",
                "Vinyl",
                "Stage",
                "Captions",
            ]
            .iter()
            .enumerate()
            {
                ui.selectable_value(&mut a.stage_layout, i as u8, *name);
            }
        });
        choice(
            ui,
            "Theme",
            &mut a.theme,
            &[
                (ThemeMode::Dark, "Dark"),
                (ThemeMode::Light, "Light"),
                (ThemeMode::System, "Follow Windows"),
            ],
        );
        let mut percent = (a.opacity * 100.).round() as i32;
        slider(ui, "Opacity (%)", &mut percent, 20..=100);
        if percent != (a.opacity * 100.).round() as i32 {
            a.opacity = percent as f32 / 100.;
        }
        choice(
            ui,
            "Backdrop",
            &mut a.backdrop,
            &[
                (BackdropMode::LiquidColorWave, "Album motion"),
                (BackdropMode::SpinningBlur, "Spinning blur"),
                (BackdropMode::StaticGradient, "Static gradient"),
                (BackdropMode::SolidDark, "Solid dark"),
            ],
        );
        slider(ui, "Blur", &mut a.blur, 0..=40);
        switch(ui, &mut a.animate_background, "Animate background");
        ui.horizontal_wrapped(|ui| {
            if ui.button("Choose background image").clicked() {
                match select_file(true) {
                    Ok(Some(p)) => a.custom_background = Some(p),
                    Err(e) => self.note = e,
                    _ => {}
                }
            }
            if a.custom_background.is_some() && ui.button("Use album art").clicked() {
                a.custom_background = None;
            }
        });
        if let Some(p) = &a.custom_background {
            ui.weak(p.file_name().unwrap_or_default().to_string_lossy());
        }
        switch(
            ui,
            &mut a.low_power,
            "Save power (15 fps, still background)",
        );
        slider(ui, "Darkening", &mut a.darkening, 0.0..=0.9);
        switch(ui, &mut a.show_cover_art, "Show cover art");
        switch(ui, &mut a.show_waveform, "Show waveform bars");
    }
    fn advanced(&mut self, ui: &mut egui::Ui) {
        group(ui, "Island size", |ui| {
            let a = &mut self.settings.appearance;
            slider(ui, "Pill width (px)", &mut a.pill_width, 260..=1200);
            slider(ui, "Pill height (px)", &mut a.pill_height, 24..=120);
            slider(
                ui,
                "Pill radius (px)",
                &mut a.pill_radius,
                0..=a.pill_height / 2,
            );
            slider(ui, "Cover art size (px)", &mut a.cover_art_size, 16..=96);
        });
        group(ui, "Color and performance", |ui| {
            let a = &mut self.settings.appearance;
            let mut custom = matches!(a.accent, AccentMode::Custom(_));
            if switch(ui, &mut custom, "Custom accent RGB") {
                a.accent = if custom {
                    AccentMode::Custom([180, 180, 180])
                } else {
                    AccentMode::AlbumAuto
                };
            }
            if let AccentMode::Custom(rgb) = &mut a.accent {
                ui.horizontal(|ui| {
                    ui.color_edit_button_srgb(rgb);
                    ui.label(format!("RGB {}, {}, {}", rgb[0], rgb[1], rgb[2]));
                });
            } else {
                ui.weak("Use the album color");
            }
            choice(
                ui,
                "FPS cap",
                &mut a.fps_cap,
                &[(15, "15"), (30, "30"), (60, "60")],
            );
        });
        group(ui, "Pointer and timing", |ui| {
            let b = &mut self.settings.behavior;
            slider(ui, "Dodge zone (px)", &mut b.dodge_zone_px, 0..=200);
            slider(ui, "Edge trigger (px)", &mut b.edge_trigger_px, 1..=8);
            slider(ui, "Dwell open (ms)", &mut b.dwell_open_ms, 0..=2000);
            slider(ui, "Leave retract (ms)", &mut b.leave_retract_ms, 0..=3000);
            slider(ui, "Return delay (ms)", &mut b.return_delay_ms, 0..=3000);
            slider(ui, "Pause retract (sec)", &mut b.pause_retract_sec, 0..=600);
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
    fn typography(&mut self, ui: &mut egui::Ui) {
        let t = &mut self.settings.typography;
        ui.horizontal(|ui| {
            ui.label("Presets");
            for (label, size, weight, second) in [
                ("Compact", 14., 500, SecondLineMode::Off),
                ("Bold", 19., 700, SecondLineMode::Off),
                ("Two lines", 16., 600, SecondLineMode::NextLine),
            ] {
                if ui.button(label).clicked() {
                    t.font_size = size;
                    t.font_weight = weight;
                    t.second_line = second;
                }
            }
        });
        ui.horizontal(|ui| {
            ui.label("Filter fonts");
            ui.text_edit_singleline(&mut self.font_filter);
        });
        egui::ComboBox::from_label("Font family")
            .selected_text(&t.font_family)
            .height(230.0)
            .show_ui(ui, |ui| {
                let filter = self.font_filter.to_lowercase();
                for family in self
                    .fonts
                    .iter()
                    .filter(|f| f.to_lowercase().contains(&filter))
                {
                    ui.selectable_value(&mut t.font_family, family.clone(), family);
                }
            });
        ui.horizontal_wrapped(|ui| {
            for &(family, _) in sirenuse_win::fonts::AURORA_FONTS {
                ui.selectable_value(&mut t.font_family, family.to_string(), family);
            }
        });
        ui.weak(format!(
            "Windows font · {}",
            sirenuse_win::fonts::resolved_family(&t.font_family, &self.fonts)
        ));
        choice(
            ui,
            "Singing word glow",
            &mut t.glow,
            &[(0, "Off"), (1, "Soft"), (2, "Radiant")],
        );
        choice(
            ui,
            "Long pill lyrics",
            &mut t.single_line,
            &[(false, "Wrap at width"), (true, "One line")],
        );
        switch(
            ui,
            &mut t.surrounding_lines,
            "Surrounding lyrics in fullscreen",
        );
        slider(ui, "Stage size (px)", &mut t.stage_font_size, 24..=104);
        slider(ui, "Stage gap (em)", &mut t.stage_gap_em, 0.1..=1.5);
        slider(ui, "Mini size (px)", &mut t.mini_font_size, 14..=32);
        slider(ui, "Pill spacing", &mut t.line_spacing, 0.8..=1.5);
        slider(ui, "Pill size (px)", &mut t.font_size, 8.0..=72.0);
        choice(
            ui,
            "Weight",
            &mut t.font_weight,
            &[
                (500, "Medium"),
                (700, "Bold"),
                (800, "Heavy"),
                (900, "Black"),
            ],
        );
        choice(
            ui,
            "Alignment",
            &mut t.text_align,
            &[
                (TextAlign::Left, "Left"),
                (TextAlign::Center, "Center"),
                (TextAlign::Right, "Right"),
            ],
        );
        choice(
            ui,
            "Text color",
            &mut t.text_color,
            &[
                (TextColorMode::White, "White"),
                (TextColorMode::AccentTint, "Accent tint"),
                (TextColorMode::AlbumGradient, "Album gradient"),
            ],
        );
        choice(
            ui,
            "Second line",
            &mut t.second_line,
            &[
                (SecondLineMode::Off, "Off"),
                (SecondLineMode::NextLine, "Next lyric"),
                (SecondLineMode::Translation, "Translation"),
                (SecondLineMode::Romanization, "Romanization"),
            ],
        );
        if t.second_line == SecondLineMode::Translation {
            language(ui, &mut self.settings.lyrics.translation_language);
            ui.weak("Translation sends lyric text to Google Translate.");
        }
    }
    fn motion(&mut self, ui: &mut egui::Ui) {
        let t = &mut self.settings.typography;
        switch(ui, &mut t.word_by_word, "Highlight each word");
        choice(
            ui,
            "Line motion",
            &mut t.line_motion,
            &[(0, "Slide"), (1, "Fade"), (2, "Flow"), (3, "Spring")],
        );
        switch(ui, &mut t.reduced_motion, "Reduce motion");
        animation_choices(ui, &mut t.word_animation);
        switch(
            ui,
            &mut t.estimate_words,
            "Estimate timing for line-synced lyrics",
        );
        switch(ui, &mut t.duet_colors, "Use separate colors for duets");
        switch(ui, &mut t.bg_vocals, "Show background vocals");
    }
    fn lyrics(&mut self, ui: &mut egui::Ui) {
        ui.spacing_mut().item_spacing.y = 5.0;
        ui.spacing_mut().button_padding.y = 3.0;
        if let Some(s) = &self.status {
            if let Some(t) = &s.track {
                ui.label(RichText::new(format!("{} - {}", t.artist, t.title)).strong());
            } else {
                ui.label("No current track");
            }
            ui.label(format!(
                "{} | Provider: {} | Sync: {} | {} lines",
                s.lyrics_status,
                s.lyrics_source
                    .as_deref()
                    .or(s.lyrics_provider.as_deref())
                    .unwrap_or("none"),
                s.lyrics_sync,
                s.lyrics_line_count
            ));
            if let Some(line) = &s.active_line_text {
                ui.weak(line);
            }
        } else {
            ui.weak("Track and lyrics status unavailable");
        }
        if ui
            .add_enabled(self.online, egui::Button::new("Reload lyrics"))
            .clicked()
        {
            self.action(IpcRequest::RefetchLyrics);
        }
        ui.separator();
        slider(
            ui,
            "Global offset (ms)",
            &mut self.settings.lyrics.global_offset_ms,
            -5000..=5000,
        );
        ui.weak("Positive offsets show lyrics earlier.");
        let offset = self
            .status
            .as_ref()
            .map(|s| s.offset_ms - self.settings.lyrics.global_offset_ms)
            .unwrap_or(0);
        ui.label(format!("Current track offset: {}", format_offset(offset)));
        ui.add_enabled_ui(
            self.online && self.status.as_ref().is_some_and(|s| s.track.is_some()),
            |ui| {
                ui.horizontal_wrapped(|ui| {
                    if ui.button("-100 ms").clicked() {
                        self.action(IpcRequest::AdjustOffset { delta_ms: -100 });
                    }
                    if ui.button("+100 ms").clicked() {
                        self.action(IpcRequest::AdjustOffset { delta_ms: 100 });
                    }
                    if ui.button("Reset track offset").clicked() {
                        self.action(IpcRequest::ResetOffset);
                    }
                    if ui.button("Import .lrc or .ttml").clicked() {
                        match select_file(false) {
                            Ok(Some(path)) => self.action(IpcRequest::ImportLocalLyrics { path }),
                            Ok(None) => {}
                            Err(e) => self.note = e,
                        }
                    }
                });
            },
        );
        if ui
            .add_enabled(self.online, egui::Button::new("Clear all track offsets"))
            .clicked()
        {
            self.confirm_offsets = true;
        }
        if self.confirm_offsets {
            ui.horizontal(|ui| {
                ui.label("Clear all saved track offsets?");
                if ui.button("Clear offsets").clicked() {
                    self.action(IpcRequest::ClearTrackOffsets);
                    self.confirm_offsets = false;
                }
                if ui.button("Cancel").clicked() {
                    self.confirm_offsets = false;
                }
            });
        }
    }
    fn sources(&mut self, ui: &mut egui::Ui) {
        ui.label("Try enabled sources from top to bottom.");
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
            "Keep searching until",
            &mut self.settings.lyrics.quality_target,
            &[
                (QualityTarget::Word, "Word sync"),
                (QualityTarget::Line, "Line sync"),
                (QualityTarget::Any, "Any lyrics"),
            ],
        );
    }
    fn system(&mut self, ui: &mut egui::Ui) {
        ui.label("Preferred media players (comma-separated, empty allows all)");
        if ui.text_edit_singleline(&mut self.players).changed() {
            self.settings.system.preferred_players = parse_players(&self.players);
        }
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
        slider(
            ui,
            "Audio sensitivity",
            &mut self.settings.system.wasapi_sensitivity,
            0.1..=4.0,
        );
        ui.weak("The waveform follows your audio output. Amber shows microphone use, gray means muted, and blue shows camera use.");
        switch(
            ui,
            &mut self.settings.system.show_mic_indicator,
            "Show microphone use",
        );
        switch(
            ui,
            &mut self.settings.system.show_camera_indicator,
            "Show camera use",
        );
        if ui
            .add_enabled(self.online, egui::Button::new("Restart Sirenuse"))
            .clicked()
        {
            self.action(IpcRequest::RestartDaemon);
        }
        if ui.button("Restore defaults").clicked() {
            self.confirm_reset = true;
        }
        if self.confirm_reset {
            ui.horizontal(|ui| {
                ui.label("Reset settings to defaults?");
                if ui.button("Reset settings").clicked() {
                    match sirenuse_win::startup::disable() {
                        Ok(()) => {
                            self.settings = Settings::default();
                            self.players.clear();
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
        ui.separator();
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
    }
}
fn registration(registered: bool) -> &'static str {
    if registered {
        "registered"
    } else {
        "unavailable / in use"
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
            .allocate_ui(egui::vec2(148., 26.), |ui| {
                ui.set_min_width(148.);
                ui.label(label)
            })
            .inner;
        ui.spacing_mut().slider_width = (ui.available_width() - 75.).max(80.);
        ui.add(egui::Slider::new(value, range))
            .labelled_by(caption.id);
    });
}
fn format_offset(offset: i32) -> String {
    if offset == 0 {
        "0 ms".into()
    } else {
        format!("{offset:+} ms")
    }
}
impl SettingsApp {
    fn show_panels(&mut self, ctx: &egui::Context) {
        let p = Palette::new(ctx.style().visuals.dark_mode);
        egui::SidePanel::left("navigation")
            .exact_width(86.)
            .resizable(false)
            .frame(egui::Frame::new().fill(p.surface).inner_margin(6))
            .show(ctx, |ui| {
                ui.spacing_mut().item_spacing.y = 4.;
                for i in [0, 7, 1, 2, 3, 4, 5, 6] {
                    let label = PAGES[i].0;
                    if nav(ui, i, label, self.tab == i) {
                        self.tab = i;
                    }
                }
            });
        egui::TopBottomPanel::bottom("status").show(ctx, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label(if self.pending.0.is_some() {
                    "Saving..."
                } else if self.online {
                    "Saved"
                } else {
                    "Offline, saving locally"
                });
                if self.preview
                    && !matches!(self.tab, 0 | 1 | 7)
                    && ui.button("Stop preview").clicked()
                {
                    self.action(IpcRequest::Preview { enabled: false });
                }
                if !self.note.is_empty() {
                    ui.label(&self.note);
                }
            });
        });
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(p.canvas).inner_margin(16))
            .show(ctx, |ui| {
                let (_, title, subtitle) = PAGES[self.tab];
                ui.label(RichText::new(title).size(23.).strong());
                ui.label(RichText::new(subtitle).color(p.muted));
                ui.separator();
                egui::ScrollArea::vertical()
                    .id_salt(self.tab)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.set_width((ui.available_width() - 12.).max(1.));
                        if matches!(self.tab, 0 | 1 | 7) {
                            sample(ui, &self.settings);
                            ui.horizontal_wrapped(|ui| {
                                if ui
                                    .add_enabled(
                                        self.online || self.preview,
                                        egui::Button::new(if self.preview {
                                            "Stop sample"
                                        } else {
                                            "Preview on island"
                                        }),
                                    )
                                    .clicked()
                                {
                                    self.action(IpcRequest::Preview {
                                        enabled: !self.preview,
                                    });
                                }
                                ui.weak(format!(
                                    "Hold at the top edge or press {} for controls.",
                                    self.settings.behavior.hotkeys.toggle_controls
                                ));
                            });
                        }
                        match self.tab {
                            0 => {
                                group(ui, "Island shape", |ui| {
                                    shapes(ui, &mut self.settings.appearance.attached)
                                });
                                group(ui, "Appearance", |ui| self.appearance(ui));
                            }
                            7 => group(ui, "Typography", |ui| self.typography(ui)),
                            1 => group(ui, "Word animation", |ui| self.motion(ui)),
                            2 => group(ui, "Lyrics and timing", |ui| self.lyrics(ui)),
                            3 => group(ui, "Provider order", |ui| self.sources(ui)),
                            4 => group(ui, "Island controls", |ui| self.behavior(ui)),
                            5 => self.advanced(ui),
                            _ => group(ui, "Windows and playback", |ui| self.system(ui)),
                        }
                        ui.add_space(24.);
                    });
            });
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
