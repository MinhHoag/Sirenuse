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
            .with_inner_size([680.0, 660.0])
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
    appearance: Color32,
    ink: Color32,
    selection: Color32,
    card: Color32,
    border: Color32,
    stripe: Color32,
    muted: Color32,
}
impl Palette {
    fn new(dark: bool) -> Self {
        let c = |d, l| Color32::from_gray(if dark { d } else { l });
        Self {
            dark,
            canvas: c(29, 226),
            surface: c(0, 255),
            appearance: c(34, 255),
            ink: c(255, 25),
            selection: c(48, 222),
            card: c(30, 234),
            border: c(62, 200),
            stripe: c(42, 225),
            muted: c(150, 105),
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
fn select_lyrics_file() -> Result<Option<PathBuf>, String> {
    let mut file = [0u16; 32768];
    let mut dialog = OPENFILENAMEW {
        lStructSize: size_of::<OPENFILENAMEW>() as u32,
        lpstrFilter: w!("Lyrics (*.lrc;*.ttml)\0*.lrc;*.ttml\0\0"),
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
    preview_until: Instant,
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
            preview_until: now,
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
            s.spacing.item_spacing = egui::vec2(10.0, 10.0);
            s.spacing.button_padding = egui::vec2(12.0, 7.0);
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
        match send(request) {
            Ok(IpcResponse::Ok) => {
                self.note = "Done".into();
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
            "Mode",
            &mut b.mode,
            &[
                (BehaviorMode::InvertedSmart, "Inverted Smart"),
                (BehaviorMode::Classic, "Classic"),
            ],
        );
        choice(
            ui,
            "Fullscreen Guard",
            &mut b.fullscreen_rule,
            &[
                (FullscreenRule::Hide, "Hide"),
                (FullscreenRule::ThinLip, "ThinLip"),
                (FullscreenRule::DimClickThrough, "DimClickThrough"),
            ],
        );
        slider(ui, "Dodge zone (px)", &mut b.dodge_zone_px, 0..=200);
        slider(ui, "Edge trigger (px)", &mut b.edge_trigger_px, 1..=8);
        slider(ui, "Dwell open (ms)", &mut b.dwell_open_ms, 0..=2000);
        slider(ui, "Leave retract (ms)", &mut b.leave_retract_ms, 0..=3000);
        slider(ui, "Return delay (ms)", &mut b.return_delay_ms, 0..=3000);
        slider(ui, "Pause retract (sec)", &mut b.pause_retract_sec, 0..=600);
        ui.checkbox(
            &mut b.pause_retract_to_hidden,
            "Retract to hidden when paused",
        );
        slider(ui, "Song peek (sec)", &mut b.song_peek_sec, 0..=30);
        ui.checkbox(&mut b.drag_suppression, "Suppress expansion while dragging");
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
                "Alt+I: {}    Alt+L: {}",
                registration(s.hotkey_status.toggle_controls),
                registration(s.hotkey_status.toggle_fullscreen)
            ));
        } else {
            ui.weak("Hotkey registration status unavailable while offline");
        }
    }
    fn appearance(&mut self, ui: &mut egui::Ui) {
        let a = &mut self.settings.appearance;
        let palette = Palette::new(match a.theme {
            ThemeMode::Dark => true,
            ThemeMode::Light => false,
            ThemeMode::System => self.system_dark,
        });
        caption_group(ui, "Appearance", palette, |ui| {
            ui.radio_value(&mut a.theme, ThemeMode::Dark, "Dark");
            ui.radio_value(&mut a.theme, ThemeMode::Light, "Light");
            ui.radio_value(&mut a.theme, ThemeMode::System, "System");
        });
        slider(ui, "Pill width (px)", &mut a.pill_width, 260..=1200);
        slider(ui, "Pill height (px)", &mut a.pill_height, 24..=120);
        slider(
            ui,
            "Pill radius (px)",
            &mut a.pill_radius,
            0..=a.pill_height / 2,
        );
        ui.add(
            egui::Slider::new(&mut a.opacity, 0.2..=1.0)
                .text("Opacity")
                .custom_formatter(|v, _| format!("{:.0}%", v * 100.0)),
        );
        choice(
            ui,
            "Backdrop",
            &mut a.backdrop,
            &[
                (BackdropMode::LiquidColorWave, "LiquidColorWave"),
                (BackdropMode::SpinningBlur, "SpinningBlur"),
                (BackdropMode::StaticGradient, "StaticGradient"),
                (BackdropMode::SolidDark, "SolidDark"),
            ],
        );
        slider(ui, "Darkening", &mut a.darkening, 0.0..=0.9);
        let mut custom = matches!(a.accent, AccentMode::Custom(_));
        if ui.checkbox(&mut custom, "Custom accent RGB").changed() {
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
            ui.weak("Accent: AlbumAuto");
        }
        ui.checkbox(&mut a.show_cover_art, "Show cover art");
        slider(ui, "Cover art size (px)", &mut a.cover_art_size, 16..=96);
        ui.checkbox(&mut a.show_waveform, "Show waveform bars");
        choice(
            ui,
            "FPS cap",
            &mut a.fps_cap,
            &[(15, "15"), (30, "30"), (60, "60")],
        );
    }
    fn typography(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let t = &mut self.settings.typography;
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
        slider(ui, "Font size", &mut t.font_size, 8.0..=72.0);
        ui.add(
            egui::Slider::new(&mut t.font_weight, 100..=900)
                .step_by(100.0)
                .text("Font weight"),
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
                (TextColorMode::AccentTint, "AccentTint"),
                (TextColorMode::AlbumGradient, "AlbumGradient"),
            ],
        );
        choice(
            ui,
            "Second line",
            &mut t.second_line,
            &[
                (SecondLineMode::Off, "Off"),
                (SecondLineMode::NextLine, "NextLine"),
                (SecondLineMode::Translation, "Translation"),
                (SecondLineMode::Romanization, "Romanization"),
            ],
        );
        ui.checkbox(&mut t.word_by_word, "Word-by-word lyrics");
        choice(
            ui,
            "Word animation",
            &mut t.word_animation,
            &[
                (WordAnimation::Fill, "Fill"),
                (WordAnimation::Glow, "Glow"),
                (WordAnimation::Pop, "Pop"),
                (WordAnimation::Rise, "Rise"),
                (WordAnimation::Karaoke, "Karaoke"),
                (WordAnimation::Focus, "Focus"),
                (WordAnimation::Bounce, "Bounce"),
                (WordAnimation::Wave, "Wave"),
                (WordAnimation::Typewriter, "Typewriter"),
            ],
        );
        ui.checkbox(&mut t.estimate_words, "Estimate word timing");
        ui.checkbox(&mut t.duet_colors, "Duet colors");
        ui.checkbox(&mut t.bg_vocals, "Background vocals");
        if ui.button("Preview animation").clicked() {
            self.preview_until = Instant::now() + Duration::from_secs(3);
        }
        // A short preview only repaints while requested. The island remains the exact DirectWrite preview.
        let remaining = self
            .preview_until
            .saturating_duration_since(Instant::now())
            .as_secs_f32();
        let progress = if remaining > 0.0 {
            (3.0 - remaining) / 3.0
        } else {
            1.0
        };
        ui.weak("Live pill uses your selected Windows font and animation.");
        let (rect, _) =
            ui.allocate_exact_size(egui::vec2(ui.available_width(), 60.0), egui::Sense::hover());
        ui.painter()
            .rect_filled(rect, 10.0, ui.visuals().extreme_bg_color);
        let words = ["Let", "the", "music", "play"];
        for (i, word) in words.iter().enumerate() {
            let active = (progress * 4.0 - i as f32).clamp(0.0, 1.0);
            let pulse = (active * std::f32::consts::PI).sin();
            let dy = match t.word_animation {
                WordAnimation::Rise => 8.0 * (1.0 - active),
                WordAnimation::Bounce => -8.0 * pulse,
                WordAnimation::Wave => 6.0 * (active * std::f32::consts::TAU).sin(),
                _ => 0.0,
            };
            let size = if t.word_animation == WordAnimation::Pop {
                18.0 + 4.0 * pulse
            } else {
                18.0
            };
            let display = if t.word_animation == WordAnimation::Typewriter {
                word.chars()
                    .take((word.len() as f32 * active).ceil() as usize)
                    .collect::<String>()
            } else {
                word.to_string()
            };
            let color = if active > 0.0 {
                ui.visuals().text_color()
            } else {
                ui.visuals().weak_text_color()
            };
            let pos = rect.left_center() + egui::vec2(22.0 + i as f32 * 90.0, dy);
            if t.word_animation == WordAnimation::Glow && pulse > 0.0 {
                ui.painter().circle_filled(
                    pos + egui::vec2(20.0, 0.0),
                    18.0,
                    color.gamma_multiply(0.07 * pulse),
                );
            }
            if t.word_animation == WordAnimation::Karaoke && active > 0.0 {
                ui.painter().rect_filled(
                    egui::Rect::from_min_size(
                        pos - egui::vec2(4.0, 14.0),
                        egui::vec2(72.0 * active, 28.0),
                    ),
                    5.0,
                    ui.visuals().selection.bg_fill,
                );
            }
            ui.painter().text(
                pos,
                egui::Align2::LEFT_CENTER,
                display,
                egui::FontId::proportional(size),
                if t.word_animation == WordAnimation::Focus {
                    color.gamma_multiply(0.4 + 0.6 * active)
                } else {
                    color
                },
            );
        }
        if remaining > 0.0 {
            ctx.request_repaint_after(Duration::from_millis(33));
        }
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
            .add_enabled(self.online, egui::Button::new("Refetch"))
            .clicked()
        {
            self.action(IpcRequest::RefetchLyrics);
        }
        ui.separator();
        ui.label("Providers, first enabled match has priority");
        let mut movement = None;
        let count = self.settings.lyrics.providers.len();
        for (i, p) in self.settings.lyrics.providers.iter_mut().enumerate() {
            ui.horizontal(|ui| {
                ui.checkbox(&mut p.enabled, &p.id);
                if ui.add_enabled(i > 0, egui::Button::new("Up")).clicked() {
                    movement = Some((i, -1));
                }
                if ui
                    .add_enabled(i + 1 < count, egui::Button::new("Down"))
                    .clicked()
                {
                    movement = Some((i, 1));
                }
            });
        }
        if let Some((index, direction)) = movement {
            reorder(&mut self.settings.lyrics.providers, index, direction);
        }
        choice(
            ui,
            "Quality target",
            &mut self.settings.lyrics.quality_target,
            &[
                (QualityTarget::Word, "Word"),
                (QualityTarget::Line, "Line"),
                (QualityTarget::Any, "Any"),
            ],
        );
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
                ui.horizontal(|ui| {
                    if ui.button("-100 ms").clicked() {
                        self.action(IpcRequest::AdjustOffset { delta_ms: -100 });
                    }
                    if ui.button("+100 ms").clicked() {
                        self.action(IpcRequest::AdjustOffset { delta_ms: 100 });
                    }
                    if ui.button("Reset track offset").clicked() {
                        self.action(IpcRequest::ResetOffset);
                    }
                    if ui.button("Import Local .lrc / .ttml").clicked() {
                        match select_lyrics_file() {
                            Ok(Some(path)) => self.action(IpcRequest::ImportLocalLyrics { path }),
                            Ok(None) => {}
                            Err(e) => self.note = e,
                        }
                    }
                });
            },
        );
        if ui
            .add_enabled(self.online, egui::Button::new("Clear All Track Offsets"))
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
        ui.separator();
        ui.horizontal(|ui| {
            ui.label("Browser bridge port");
            ui.add(egui::DragValue::new(&mut self.settings.lyrics.bridge_port).range(1024..=65535));
        });
        ui.weak("Browser timing bridge arrives in Milestone 3. Current timing: SMTC.");
    }
    fn system(&mut self, ui: &mut egui::Ui) {
        ui.label("Preferred media players (comma-separated, empty allows all)");
        if ui.text_edit_singleline(&mut self.players).changed() {
            self.settings.system.preferred_players = parse_players(&self.players);
        }
        let mut startup = self.settings.system.start_with_windows;
        if ui.checkbox(&mut startup, "Start with Windows").changed() {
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
        ui.weak("Audio capture and privacy indicators are planned for later milestones.");
        ui.checkbox(
            &mut self.settings.system.show_mic_indicator,
            "Show microphone indicator (Milestone 4)",
        );
        ui.checkbox(
            &mut self.settings.system.show_camera_indicator,
            "Show camera indicator (Milestone 4)",
        );
        if ui
            .add_enabled(self.online, egui::Button::new("Restart Daemon"))
            .clicked()
        {
            self.action(IpcRequest::RestartDaemon);
        }
        if ui.button("Reset Defaults").clicked() {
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
fn choice<T: Copy + PartialEq>(
    ui: &mut egui::Ui,
    label: &str,
    value: &mut T,
    choices: &[(T, &str)],
) {
    let selected = choices
        .iter()
        .find(|(v, _)| v == value)
        .map(|(_, s)| *s)
        .unwrap_or("Unknown");
    egui::ComboBox::from_label(label)
        .selected_text(selected)
        .show_ui(ui, |ui| {
            for (v, text) in choices {
                ui.selectable_value(value, *v, *text);
            }
        });
}
fn slider<T: egui::emath::Numeric>(
    ui: &mut egui::Ui,
    label: &str,
    value: &mut T,
    range: std::ops::RangeInclusive<T>,
) {
    ui.add(egui::Slider::new(value, range).text(label));
}
fn format_offset(offset: i32) -> String {
    if offset == 0 {
        "0 ms".into()
    } else {
        format!("{offset:+} ms")
    }
}
fn caption_group(ui: &mut egui::Ui, title: &str, p: Palette, contents: impl FnOnce(&mut egui::Ui)) {
    egui::Frame::new()
        .fill(p.appearance)
        .stroke(Stroke::new(1.0_f32, p.border))
        .corner_radius(10)
        .inner_margin(16)
        .show(ui, |ui| {
            ui.label(RichText::new(title).color(p.ink));
            ui.add_space(8.0);
            contents(ui);
        });
}
impl SettingsApp {
    fn show_panels(&mut self, ctx: &egui::Context) {
        egui::TopBottomPanel::top("header").show(ctx, |ui| {
            ui.add_space(6.0);
            ui.heading("Sirenuse");
            ui.label(
                RichText::new(if self.online {
                    "Changes apply live"
                } else {
                    "Daemon offline (saving locally)"
                })
                .color(Palette::new(ctx.style().visuals.dark_mode).muted),
            );
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                ui.spacing_mut().button_padding.x = 8.0;
                for (i, title) in [
                    "Smart & Behavior",
                    "Appearance & Backdrop",
                    "Typography & Words",
                    "Lyrics & Sync",
                    "System",
                ]
                .iter()
                .enumerate()
                {
                    ui.selectable_value(&mut self.tab, i, *title);
                }
            });
            ui.add_space(4.0);
        });
        egui::TopBottomPanel::bottom("status").show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.label(if self.pending.0.is_some() {
                    "Saving..."
                } else {
                    "Saved"
                });
                if !self.note.is_empty() {
                    ui.label(&self.note);
                }
            });
        });
        let palette = Palette::new(ctx.style().visuals.dark_mode);
        egui::CentralPanel::default().show(ctx, |ui| {
            let panel_height = ui.available_height();
            egui::Frame::new()
                .fill(palette.surface)
                .stroke(Stroke::new(1.0_f32, palette.border))
                .corner_radius(10)
                .inner_margin(18)
                .show(ui, |ui| {
                    let content_height = (panel_height - 38.0).max(0.0);
                    ui.set_height(content_height);
                    egui::ScrollArea::vertical()
                        .max_height(content_height)
                        .id_salt(self.tab)
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            ui.set_min_width(ui.available_width());
                            match self.tab {
                                0 => self.behavior(ui),
                                1 => self.appearance(ui),
                                2 => self.typography(ui, ctx),
                                3 => self.lyrics(ui),
                                _ => self.system(ui),
                            }
                        });
                });
            ui.painter().hline(
                ui.min_rect().x_range(),
                ui.min_rect().bottom(),
                Stroke::new(1.0_f32, palette.stripe),
            );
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
        self.flush();
    }
}
#[cfg(test)]
mod tests;
