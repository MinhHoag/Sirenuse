//! Typed user settings (Blueprint Section 8): defaults, clamping, and atomic JSON persistence.

use crate::clock::clamp_offset;
use crate::store;
use serde::{Deserialize, Serialize};
use std::io;
use std::path::{Path, PathBuf};

/// Known lyrics providers in default priority order.
pub const KNOWN_PROVIDERS: [&str; 7] = ["lyricsplus", "paxsenix", "amll", "unison", "musixmatch", "netease", "lrclib"];
pub const FPS_CAPS: [u32; 3] = [15, 30, 60];

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub music_when_missing: bool,
    pub behavior: BehaviorSettings,
    pub appearance: AppearanceSettings,
    pub typography: TypographySettings,
    pub mini: MiniPlayerSettings,
    pub lyrics: LyricsSettings,
    pub system: SystemSettings,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MiniArtworkStyle {
    #[default]
    Poster,
    Framed,
    Vinyl,
}

impl MiniArtworkStyle {
    pub const fn as_u8(self) -> u8 {
        match self {
            Self::Poster => 0,
            Self::Framed => 1,
            Self::Vinyl => 2,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct MiniPlayerSettings {
    pub always_on_top: bool,
    pub show_lyrics: bool,
    pub artwork_style: MiniArtworkStyle,
    pub show_surrounding_lines: bool,
    pub show_progress_bar: bool,
}

impl Default for MiniPlayerSettings {
    fn default() -> Self {
        Self {
            always_on_top: true,
            show_lyrics: false,
            artwork_style: MiniArtworkStyle::Poster,
            show_surrounding_lines: true,
            show_progress_bar: true,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BehaviorMode {
    #[default]
    InvertedSmart,
    Classic,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FullscreenRule {
    #[default]
    Hide,
    ThinLip,
    DimClickThrough,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Hotkeys {
    pub enabled: bool,
    pub toggle_controls: String,
    pub toggle_fullscreen: String,
    pub toggle_mini: String,
    pub move_island: String,
    pub window_enabled: bool,
    pub play_pause: String,
    pub seek_back: String,
    pub seek_forward: String,
    pub fullscreen_stage: String,
    pub mini_view: String,
}

impl Default for Hotkeys {
    fn default() -> Self {
        Self {
            enabled: false,
            toggle_controls: String::new(),
            toggle_fullscreen: String::new(),
            toggle_mini: String::new(),
            move_island: String::new(),
            window_enabled: true,
            play_pause: "Space".into(),
            seek_back: "Left".into(),
            seek_forward: "Right".into(),
            fullscreen_stage: "F11".into(),
            mini_view: "Tab".into(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BehaviorSettings {
    pub mode: BehaviorMode,
    pub fullscreen_rule: FullscreenRule,
    pub dim_dodge: bool,
    pub dodge_zone_px: u32,
    pub edge_trigger_px: u32,
    pub dwell_open_ms: u32,
    pub leave_retract_ms: u32,
    pub return_delay_ms: u32,
    pub pause_retract_sec: u32,
    pub pause_retract_to_hidden: bool,
    pub song_peek_sec: u32,
    pub drag_suppression: bool,
    pub floating: bool,
    /// Horizontal position on the selected monitor when floating, 0.0..=1.0.
    pub floating_x: f32,
    /// Vertical position on the selected monitor when floating, 0.0..=1.0.
    pub floating_y: f32,
    /// Monitor device name (`\\.\DISPLAY1`); `None` follows the primary monitor.
    pub monitor_id: Option<String>,
    pub hotkeys: Hotkeys,
}

impl Default for BehaviorSettings {
    fn default() -> Self {
        Self {
            mode: BehaviorMode::InvertedSmart,
            fullscreen_rule: FullscreenRule::Hide,
            dim_dodge: false,
            dodge_zone_px: 8,
            edge_trigger_px: 4,
            dwell_open_ms: 140,
            leave_retract_ms: 180,
            return_delay_ms: 220,
            pause_retract_sec: 3,
            pause_retract_to_hidden: false,
            song_peek_sec: 2,
            drag_suppression: true,
            floating: false,
            floating_x: 0.5,
            floating_y: 0.0,
            monitor_id: None,
            hotkeys: Hotkeys::default(),
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ThemeMode {
    #[default]
    Dark,
    Light,
    System,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BackdropMode {
    #[default]
    LiquidColorWave,
    SpinningBlur,
    StaticGradient,
    SolidDark,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AccentMode {
    #[default]
    AlbumAuto,
    Custom([u8; 3]),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppearanceSettings {
    pub theme: ThemeMode,
    pub attached: bool,
    pub stage_layout: u8,
    pub scene: Option<u8>,
    pub animate_background: bool,
    pub blur: u32,
    pub custom_background: Option<PathBuf>,
    pub low_power: bool,
    pub pill_width: u32,
    pub pill_height: u32,
    pub pill_radius: u32,
    /// 0.2..=1.0
    pub opacity: f32,
    pub backdrop: BackdropMode,
    /// Backdrop darkening for text legibility, 0.0..=0.9.
    pub darkening: f32,
    pub accent: AccentMode,
    pub show_cover_art: bool,
    pub cover_art_size: u32,
    pub show_waveform: bool,
    /// One of `FPS_CAPS`.
    pub fps_cap: u32,
}

impl Default for AppearanceSettings {
    fn default() -> Self {
        Self {
            theme: ThemeMode::Dark,
            attached: false,
            stage_layout: 2,
            scene: None,
            animate_background: true,
            blur: 20,
            custom_background: None,
            low_power: false,
            pill_width: 420,
            pill_height: 44,
            pill_radius: 22,
            opacity: 0.92,
            backdrop: BackdropMode::LiquidColorWave,
            darkening: 0.35,
            accent: AccentMode::AlbumAuto,
            show_cover_art: true,
            cover_art_size: 32,
            show_waveform: true,
            fps_cap: 30,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TextAlign {
    #[default]
    Left,
    Center,
    Right,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TextColorMode {
    #[default]
    White,
    AccentTint,
    AlbumGradient,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SecondLineMode {
    #[default]
    Off,
    NextLine,
    Translation,
    Romanization,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WordAnimation {
    #[default]
    Fill,
    Glow,
    Pop,
    Rise,
    Karaoke,
    Focus,
    Bounce,
    Wave,
    Typewriter,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TypographySettings {
    pub font_family: String,
    pub glow: u8,
    pub surrounding_lines: bool,
    pub line_spacing: f32,
    pub single_line: bool,
    pub font_size: f32,
    pub stage_font_size: u32,
    pub stage_gap_em: f32,
    pub mini_font_size: u32,
    pub reduced_motion: bool,
    pub line_motion: u8,
    /// DirectWrite weight, 100..=900.
    pub font_weight: u32,
    pub text_align: TextAlign,
    pub text_color: TextColorMode,
    pub second_line: SecondLineMode,
    pub word_by_word: bool,
    pub word_animation: WordAnimation,
    pub island_classic_slide: bool,
    pub estimate_words: bool,
    pub duet_colors: bool,
    pub bg_vocals: bool,
}

impl Default for TypographySettings {
    fn default() -> Self {
        Self {
            font_family: "Spotify Mix".into(),
            glow: 1,
            surrounding_lines: true,
            line_spacing: 1.,
            single_line: false,
            font_size: 16.0,
            stage_font_size: 56,
            stage_gap_em: 0.55,
            mini_font_size: 19,
            reduced_motion:false,
            line_motion:0,
            font_weight: 800,
            text_align: TextAlign::Left,
            text_color: TextColorMode::White,
            second_line: SecondLineMode::Off,
            word_by_word: true,
            word_animation: WordAnimation::Fill,
            island_classic_slide: false,
            estimate_words: true,
            duet_colors: true,
            bg_vocals: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProviderEntry {
    pub id: String,
    pub enabled: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QualityTarget {
    #[default]
    Word,
    Line,
    Any,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct LyricsSettings {
    /// Priority order; earlier entries are tried first.
    pub providers: Vec<ProviderEntry>,
    pub quality_target: QualityTarget,
    pub global_offset_ms: i32,
    /// Localhost port of the browser timing bridge.
    pub bridge_port: u16,
    pub translation_language: String,
}

impl Default for LyricsSettings {
    fn default() -> Self {
        Self {
            providers: KNOWN_PROVIDERS.iter().map(|id| ProviderEntry { id: (*id).into(), enabled: true }).collect(),
            quality_target: QualityTarget::Word,
            global_offset_ms: 0,
            bridge_port: 47821,
            translation_language: "en".into(),
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlayerFilterMode {
    #[default]
    Curated,
    All,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SystemSettings {
    pub player_filter_mode: PlayerFilterMode,
    /// Curated player slugs disabled by the user when `player_filter_mode` is `Curated`.
    #[serde(default = "crate::players::default_disabled_curated_players")]
    pub disabled_curated_players: Vec<String>,
    /// Custom substrings matched against SMTC `SourceAppUserModelId`.
    pub preferred_players: Vec<String>,
    pub ignore_browsers: bool,
    /// 0.1..=4.0
    pub wasapi_sensitivity: f32,
    pub start_with_windows: bool,
    pub show_mic_indicator: bool,
    pub show_camera_indicator: bool,
    pub check_for_updates: bool,
}

impl Default for SystemSettings {
    fn default() -> Self {
        Self {
            player_filter_mode: PlayerFilterMode::Curated,
            disabled_curated_players: crate::players::default_disabled_curated_players(),
            preferred_players: Vec::new(),
            ignore_browsers: true,
            wasapi_sensitivity: 1.0,
            start_with_windows: false,
            show_mic_indicator: true,
            show_camera_indicator: true,
            check_for_updates: true,
        }
    }
}

fn clamp_f32(v: f32, lo: f32, hi: f32, fallback: f32) -> f32 {
    if v.is_finite() { v.clamp(lo, hi) } else { fallback }
}

impl Settings {
    pub fn default_path() -> PathBuf {
        store::data_dir().join("settings.json")
    }

    /// Loads and validates; a missing or malformed file yields defaults.
    pub fn load(path: &Path) -> Self {
        let mut raw: serde_json::Value = store::read_json(path).unwrap_or_default();
        // Previous releases measured a fixed band from the top of the screen.
        if let Some(b) = raw.get_mut("behavior") {
            if b.get("floating").is_none() && b["dodge_zone_px"] == 48 {
                b["dodge_zone_px"] = BehaviorSettings::default().dodge_zone_px.into();
            }
            // Clear legacy default Alt bindings from pre-Shortcuts settings files.
            if let Some(h) = b.get_mut("hotkeys").and_then(|v| v.as_object_mut())
                && !h.contains_key("enabled")
            {
                if h.get("toggle_controls").and_then(|v| v.as_str()) == Some("Alt+I") {
                    h.insert("toggle_controls".into(), String::new().into());
                }
                if h.get("toggle_fullscreen").and_then(|v| v.as_str()) == Some("Alt+L") {
                    h.insert("toggle_fullscreen".into(), String::new().into());
                }
            }
        }
        if let Some(sys) = raw.get_mut("system").and_then(|v| v.as_object_mut())
            && !sys.contains_key("player_filter_mode")
        {
            let has_custom = sys
                .get("preferred_players")
                .and_then(|v| v.as_array())
                .is_some_and(|arr| {
                    arr.iter()
                        .any(|item| item.as_str().is_some_and(|s| !s.trim().is_empty()))
                });
            if has_custom {
                sys.insert("player_filter_mode".into(), "all".into());
            } else {
                sys.insert("player_filter_mode".into(), "curated".into());
                sys.insert("ignore_browsers".into(), true.into());
            }
        }
        let mut s: Self = serde_json::from_value(raw).unwrap_or_default();
        s.validate();
        s
    }

    pub fn save(&self, path: &Path) -> io::Result<()> {
        store::write_json_atomic(path, self)
    }

    /// Clamps every field into its supported range.
    pub fn validate(&mut self) {
        let b = &mut self.behavior;
        b.dodge_zone_px = b.dodge_zone_px.min(200);
        b.edge_trigger_px = b.edge_trigger_px.clamp(1, 8);
        b.dwell_open_ms = b.dwell_open_ms.min(2000);
        b.leave_retract_ms = b.leave_retract_ms.min(3000);
        b.return_delay_ms = b.return_delay_ms.min(3000);
        b.pause_retract_sec = b.pause_retract_sec.min(600);
        b.song_peek_sec = b.song_peek_sec.min(30);
        b.floating_x = clamp_f32(b.floating_x, 0.0, 1.0, 0.5);
        b.floating_y = clamp_f32(b.floating_y, 0.0, 1.0, 0.0);
        if b.monitor_id.as_deref().is_some_and(|m| m.trim().is_empty()) {
            b.monitor_id = None;
        }
        let clean = |field: &mut String, valid: fn(&crate::hotkeys::ParsedBinding) -> bool| {
            let trimmed = field.trim();
            if trimmed.is_empty() {
                field.clear();
            } else if let Some(parsed) = crate::hotkeys::parse_binding(trimmed).filter(valid) {
                *field = crate::hotkeys::format_binding(parsed);
            } else {
                field.clear();
            }
        };
        clean(&mut b.hotkeys.toggle_controls, crate::hotkeys::ParsedBinding::is_valid_global);
        clean(&mut b.hotkeys.toggle_fullscreen, crate::hotkeys::ParsedBinding::is_valid_global);
        clean(&mut b.hotkeys.toggle_mini, crate::hotkeys::ParsedBinding::is_valid_global);
        clean(&mut b.hotkeys.move_island, crate::hotkeys::ParsedBinding::is_valid_hold);
        clean(&mut b.hotkeys.play_pause, crate::hotkeys::ParsedBinding::is_valid_window);
        clean(&mut b.hotkeys.seek_back, crate::hotkeys::ParsedBinding::is_valid_window);
        clean(&mut b.hotkeys.seek_forward, crate::hotkeys::ParsedBinding::is_valid_window);
        clean(&mut b.hotkeys.fullscreen_stage, crate::hotkeys::ParsedBinding::is_valid_window);
        clean(&mut b.hotkeys.mini_view, crate::hotkeys::ParsedBinding::is_valid_window);

        let a = &mut self.appearance;
        a.stage_layout = a.stage_layout.min(6);
        a.scene = a.scene.filter(|id| *id < 15);
        a.blur = a.blur.min(40);
        a.pill_width = a.pill_width.clamp(260, 1200);
        a.pill_height = a.pill_height.clamp(24, 120);
        a.pill_radius = a.pill_radius.min(a.pill_height / 2);
        a.opacity = clamp_f32(a.opacity, 0.2, 1.0, 0.92);
        a.darkening = clamp_f32(a.darkening, 0.0, 0.9, 0.35);
        a.cover_art_size = a.cover_art_size.clamp(16, 96);
        a.fps_cap = *FPS_CAPS.iter().min_by_key(|f| f.abs_diff(a.fps_cap)).unwrap();

        let t = &mut self.typography;
        if t.font_family.trim().is_empty() {
            t.font_family = TypographySettings::default().font_family;
        }
        t.glow = t.glow.min(2);
        t.line_spacing = clamp_f32(t.line_spacing, 0.8, 1.5, 1.);
        t.font_size = clamp_f32(t.font_size, 8.0, 72.0, 16.0);
        t.font_weight = t.font_weight.clamp(100, 900);
        t.stage_font_size=t.stage_font_size.clamp(24,104);
        t.stage_gap_em=clamp_f32(t.stage_gap_em,0.1,1.5,0.55);
        t.mini_font_size=t.mini_font_size.clamp(14,32);
        t.line_motion = t.line_motion.min(11);

        let l = &mut self.lyrics;
        // Upgrade the old built-in order only. Keep custom ordering and opt-outs intact.
        if l.providers.iter().all(|p| p.enabled) && l.providers.iter().map(|p| p.id.as_str())
            .eq(["paxsenix", "lyricsplus", "unison", "musixmatch", "netease", "lrclib"]) {
            l.providers = LyricsSettings::default().providers;
        }
        let mut seen = Vec::new();
        l.providers.retain(|p| KNOWN_PROVIDERS.contains(&p.id.as_str()) && !seen.contains(&p.id) && {
            seen.push(p.id.clone());
            true
        });
        for id in KNOWN_PROVIDERS {
            if !seen.iter().any(|s| s == id) {
                l.providers.push(ProviderEntry { id: id.into(), enabled: true });
            }
        }
        l.global_offset_ms = clamp_offset(l.global_offset_ms as i64);
        l.bridge_port = l.bridge_port.max(1024);
        if !(2..=10).contains(&l.translation_language.len())
            || !l.translation_language.split('-').all(|part| {
                (2..=4).contains(&part.len()) && part.bytes().all(|b| b.is_ascii_alphabetic())
            })
        {
            l.translation_language = "en".into();
        }

        let s = &mut self.system;
        let mut disabled: Vec<String> = Vec::new();
        for id in &s.disabled_curated_players {
            if let Some(curated) = crate::players::curated_player_by_id(id)
                && !disabled.iter().any(|existing| existing == curated.id)
            {
                disabled.push(curated.id.to_owned());
            }
        }
        s.disabled_curated_players = disabled;
        let mut players: Vec<String> = Vec::new();
        for p in s.preferred_players.iter().map(|p| p.trim()) {
            if !p.is_empty() && !players.iter().any(|q| q.eq_ignore_ascii_case(p)) {
                players.push(p.to_string());
            }
        }
        s.preferred_players = players;
        s.wasapi_sensitivity = clamp_f32(s.wasapi_sensitivity, 0.1, 4.0, 1.0);
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn only_legacy_default_margin_is_migrated() {
        let path = store::test_path("old-margin.json");
        for (json, expected) in [
            (r#"{"behavior":{"dodge_zone_px":48}}"#, 8),
            (r#"{"behavior":{"dodge_zone_px":17}}"#, 17),
            (r#"{"behavior":{"dodge_zone_px":48,"floating":false}}"#, 48),
        ] {
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, json).unwrap();
            assert_eq!(Settings::load(&path).behavior.dodge_zone_px, expected);
        }
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn older_settings_gain_preview_defaults_and_safe_translation() {
        let mut s: Settings = serde_json::from_str(r#"{"lyrics":{"translation_language":"invalid&x"},"appearance":{"pill_width":501}}"#).unwrap();
        s.validate();
        assert_eq!(s.appearance.pill_width, 501);
        assert!(!s.appearance.attached);
        assert_eq!(s.lyrics.translation_language, "en");
        assert_eq!(s.behavior.edge_trigger_px, 4);
    }

    use super::*;

    #[test]
    fn defaults_match_blueprint() {
        let s = Settings::default();
        assert_eq!(s.behavior.mode, BehaviorMode::InvertedSmart);
        assert_eq!(
            (s.behavior.dodge_zone_px, s.behavior.dwell_open_ms, s.behavior.leave_retract_ms, s.behavior.return_delay_ms),
            (8, 140, 180, 220)
        );
        assert!(!s.behavior.floating && !s.behavior.dim_dodge);
        assert_eq!((s.behavior.floating_x, s.behavior.floating_y), (0.5, 0.0));
        assert_eq!(s.typography.text_align, TextAlign::Left);
        assert_eq!(s.behavior.pause_retract_sec, 3);
        assert!(!s.behavior.hotkeys.enabled);
        assert_eq!(s.behavior.hotkeys.toggle_controls, "");
        assert_eq!(s.behavior.hotkeys.toggle_fullscreen, "");
        assert_eq!(s.behavior.hotkeys.toggle_mini, "");
        assert_eq!(s.behavior.hotkeys.move_island, "");
        assert!(s.behavior.hotkeys.window_enabled);
        assert_eq!(s.behavior.hotkeys.play_pause, "Space");
        assert_eq!(s.behavior.hotkeys.seek_back, "Left");
        assert_eq!(s.behavior.hotkeys.seek_forward, "Right");
        assert_eq!(s.behavior.hotkeys.fullscreen_stage, "F11");
        assert_eq!(s.behavior.hotkeys.mini_view, "Tab");
        assert_eq!(s.appearance.backdrop, BackdropMode::LiquidColorWave);
        assert_eq!(s.typography.word_animation, WordAnimation::Fill);
        assert!(!s.typography.island_classic_slide);
        assert!(s.mini.always_on_top);
        assert!(!s.mini.show_lyrics);
        assert_eq!(s.mini.artwork_style, MiniArtworkStyle::Poster);
        assert!(s.mini.show_surrounding_lines);
        assert!(s.mini.show_progress_bar);
        assert!(s.system.ignore_browsers);
        assert_eq!(s.system.player_filter_mode, PlayerFilterMode::Curated);
        assert_eq!(
            s.system.disabled_curated_players,
            vec!["windows_media_player".to_string(), "vlc".to_string()]
        );
        let ids: Vec<_> = s.lyrics.providers.iter().map(|p| p.id.as_str()).collect();
        assert_eq!(ids, KNOWN_PROVIDERS);
        let mut v = s.clone();
        v.validate();
        assert_eq!(v, s, "defaults must already be valid");
    }

    #[test]
    fn json_roundtrip_through_disk() {
        let path = store::test_path("settings.json");
        let mut s = Settings::default();
        s.behavior.mode = BehaviorMode::Classic;
        s.appearance.accent = AccentMode::Custom([10, 20, 30]);
        s.typography.word_animation = WordAnimation::Typewriter;
        s.typography.island_classic_slide = true;
        s.typography.second_line = SecondLineMode::Romanization;
        s.mini.always_on_top = false;
        s.mini.show_lyrics = true;
        s.mini.artwork_style = MiniArtworkStyle::Vinyl;
        s.mini.show_surrounding_lines = false;
        s.mini.show_progress_bar = false;
        s.lyrics.providers[0].enabled = false;
        s.system.preferred_players = vec!["Spotify".into()];
        s.system.ignore_browsers = true;
        s.save(&path).unwrap();
        assert_eq!(Settings::load(&path), s);
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn partial_and_malformed_files_fall_back_to_defaults() {
        let path = store::test_path("partial.json");
        std::fs::write(&path, r#"{"behavior":{"mode":"classic"},"appearance":{"opacity":0.5}}"#).unwrap();
        let s = Settings::load(&path);
        assert_eq!(s.behavior.mode, BehaviorMode::Classic);
        assert_eq!(s.behavior.dodge_zone_px, 8);
        assert_eq!(s.appearance.opacity, 0.5);
        std::fs::write(&path, b"garbage").unwrap();
        assert_eq!(Settings::load(&path), Settings::default());
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn validate_clamps_out_of_range_values() {
        let mut s = Settings::default();
        s.behavior.edge_trigger_px = 0;
        s.behavior.dodge_zone_px = 9999;
        s.behavior.floating_x = 1.8;
        s.behavior.floating_y = f32::NAN;
        s.behavior.monitor_id = Some("  ".into());
        s.behavior.hotkeys.toggle_controls = "ctrl + shift + i".into();
        s.behavior.hotkeys.toggle_fullscreen = "invalid".into();
        s.behavior.hotkeys.move_island = "shift + ctrl".into();
        s.behavior.hotkeys.play_pause = "  ".into();
        s.appearance.pill_width = 165;
        s.appearance.opacity = 0.05;
        s.appearance.darkening = f32::NAN;
        s.appearance.pill_height = 40;
        s.appearance.pill_radius = 99;
        s.appearance.fps_cap = 50;
        s.typography.font_family = " ".into();
        s.typography.font_weight = 1200;
        s.lyrics.global_offset_ms = -9000;
        s.lyrics.bridge_port = 80;
        s.system.wasapi_sensitivity = 10.0;
        s.system.preferred_players = vec![" Spotify ".into(), "spotify".into(), "".into()];
        s.validate();
        assert_eq!(s.behavior.edge_trigger_px, 1);
        assert_eq!(s.behavior.dodge_zone_px, 200);
        assert_eq!(s.behavior.floating_x, 1.0);
        assert_eq!(s.behavior.floating_y, 0.0);
        assert_eq!(s.behavior.monitor_id, None);
        assert_eq!(s.behavior.hotkeys.toggle_controls, "Ctrl+Shift+I");
        assert_eq!(s.behavior.hotkeys.toggle_fullscreen, "");
        assert_eq!(s.behavior.hotkeys.move_island, "Ctrl+Shift");
        assert_eq!(s.behavior.hotkeys.play_pause, "");
        assert_eq!(s.appearance.pill_width, 260);
        assert_eq!(s.appearance.opacity, 0.2);
        assert_eq!(s.appearance.darkening, 0.35);
        assert_eq!(s.appearance.pill_radius, 20);
        assert_eq!(s.appearance.fps_cap, 60);
        assert_eq!(s.typography.font_family, "Spotify Mix");
        assert_eq!(s.typography.font_weight, 900);
        assert_eq!(s.lyrics.global_offset_ms, -5000);
        assert_eq!(s.lyrics.bridge_port, 1024);
        assert_eq!(s.system.wasapi_sensitivity, 4.0);
        assert_eq!(s.system.preferred_players, vec!["Spotify".to_string()]);
    }

    #[test]
    fn validate_repairs_provider_list_keeping_user_order() {
        let mut s = Settings::default();
        s.lyrics.providers = vec![
            ProviderEntry { id: "lrclib".into(), enabled: false },
            ProviderEntry { id: "bogus".into(), enabled: true },
            ProviderEntry { id: "lrclib".into(), enabled: true },
            ProviderEntry { id: "netease".into(), enabled: true },
        ];
        s.validate();
        let ids: Vec<_> = s.lyrics.providers.iter().map(|p| p.id.as_str()).collect();
        assert_eq!(ids, ["lrclib", "netease", "lyricsplus", "paxsenix", "amll", "unison", "musixmatch"]);
        assert!(!s.lyrics.providers[0].enabled);
    }

    #[test]
    fn legacy_alt_hotkeys_are_cleared_on_load_while_custom_combos_stay() {
        let path = store::test_path("legacy-hotkeys.json");
        std::fs::write(
            &path,
            r#"{"behavior":{"hotkeys":{"toggle_controls":"Alt+I","toggle_fullscreen":"Alt+L"}},"appearance":{"opacity":0.8}}"#,
        )
        .unwrap();
        let s = Settings::load(&path);
        assert!(!s.behavior.hotkeys.enabled);
        assert_eq!(s.behavior.hotkeys.toggle_controls, "");
        assert_eq!(s.behavior.hotkeys.toggle_fullscreen, "");
        assert_eq!(s.appearance.opacity, 0.8);

        std::fs::write(
            &path,
            r#"{"behavior":{"hotkeys":{"toggle_controls":"Ctrl+Shift+K","toggle_fullscreen":"Alt+L"}}}"#,
        )
        .unwrap();
        let s = Settings::load(&path);
        assert!(!s.behavior.hotkeys.enabled);
        assert_eq!(s.behavior.hotkeys.toggle_controls, "Ctrl+Shift+K");
        assert_eq!(s.behavior.hotkeys.toggle_fullscreen, "");

        std::fs::write(
            &path,
            r#"{"behavior":{"hotkeys":{"enabled":true,"toggle_controls":"Alt+I","toggle_fullscreen":"Alt+L"}}}"#,
        )
        .unwrap();
        let s = Settings::load(&path);
        assert!(s.behavior.hotkeys.enabled);
        assert_eq!(s.behavior.hotkeys.toggle_controls, "Alt+I");
        assert_eq!(s.behavior.hotkeys.toggle_fullscreen, "Alt+L");
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn enums_serialize_snake_case() {
        assert_eq!(serde_json::to_string(&FullscreenRule::DimClickThrough).unwrap(), r#""dim_click_through""#);
        assert_eq!(serde_json::to_string(&AccentMode::Custom([1, 2, 3])).unwrap(), r#"{"custom":[1,2,3]}"#);
    }

    #[test]
    fn check_for_updates_defaults_true_for_legacy_json() {
        assert!(SystemSettings::default().check_for_updates);
        let legacy: SystemSettings = serde_json::from_str("{}").unwrap();
        assert!(legacy.check_for_updates);
    }

    #[test]
    fn legacy_player_filter_migration_preserves_custom_and_upgrades_untouched() {
        let path = store::test_path("legacy-players.json");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();

        // Untouched legacy config migrates to curated defaults with browsers and hybrid players off.
        std::fs::write(&path, r#"{"system":{"preferred_players":[],"ignore_browsers":false}}"#)
            .unwrap();
        let migrated = Settings::load(&path);
        assert_eq!(migrated.system.player_filter_mode, PlayerFilterMode::Curated);
        assert!(migrated.system.ignore_browsers);
        assert_eq!(
            migrated.system.disabled_curated_players,
            vec!["windows_media_player".to_string(), "vlc".to_string()]
        );

        // Explicit empty disabled_curated_players keeps a user's opt-in intact.
        std::fs::write(
            &path,
            r#"{"system":{"player_filter_mode":"curated","disabled_curated_players":[]}}"#,
        )
        .unwrap();
        let opt_in_all = Settings::load(&path);
        assert!(opt_in_all.system.disabled_curated_players.is_empty());

        // Legacy config with custom preferred_players stays in legacy All mode verbatim.
        std::fs::write(
            &path,
            r#"{"system":{"preferred_players":["Spotify"],"ignore_browsers":false}}"#,
        )
        .unwrap();
        let custom = Settings::load(&path);
        assert_eq!(custom.system.player_filter_mode, PlayerFilterMode::All);
        assert!(!custom.system.ignore_browsers);
        assert_eq!(custom.system.preferred_players, vec!["Spotify".to_string()]);

        // Explicit new-format Curated mode with browsers enabled is respected.
        std::fs::write(
            &path,
            r#"{"system":{"player_filter_mode":"curated","ignore_browsers":false}}"#,
        )
        .unwrap();
        let opted_in = Settings::load(&path);
        assert_eq!(opted_in.system.player_filter_mode, PlayerFilterMode::Curated);
        assert!(!opted_in.system.ignore_browsers);

        // Validate strips bogus and duplicate disabled_curated_players entries.
        let mut s = Settings::default();
        s.system.disabled_curated_players =
            vec!["SPOTIFY".into(), "spotify".into(), "not_real".into(), "vlc".into()];
        s.validate();
        assert_eq!(
            s.system.disabled_curated_players,
            vec!["spotify".to_string(), "vlc".to_string()]
        );

        std::fs::remove_file(path).unwrap();
    }
}

/// Offline sample shared by Settings and the on-island preview.
pub fn sample_translation(language: &str) -> [&'static str; 2] {
    match language {
        "ar" => ["دع الموسيقى تعزف", "حتى الصباح"],
        "zh" => ["让音乐响起", "直到清晨"],
        "nl" => ["Laat de muziek spelen", "Tot de ochtend"],
        "fr" => ["Que la musique joue", "Jusqu’au matin"],
        "de" => ["Lass die Musik spielen", "Bis zum Morgen"],
        "hi" => ["संगीत बजने दो", "सुबह तक"],
        "id" => ["Biarkan musik mengalun", "Sampai pagi"],
        "it" => ["Lascia suonare la musica", "Fino al mattino"],
        "ja" => ["音楽を流して", "朝まで"],
        "ko" => ["음악을 틀어 줘", "아침까지"],
        "pl" => ["Niech gra muzyka", "Aż do rana"],
        "pt" => ["Deixe a música tocar", "Até de manhã"],
        "ru" => ["Пусть звучит музыка", "До утра"],
        "es" => ["Que suene la música", "Hasta la mañana"],
        "th" => ["ปล่อยให้เพลงบรรเลง", "จนถึงเช้า"],
        "tr" => ["Müzik çalsın", "Sabaha kadar"],
        "vi" => ["Cứ để nhạc vang lên", "Cho đến sáng mai"],
        _ => ["Let the music play", "Until the morning"],
    }
}
