//! The settings pages, the cross-page search and per-page reset.
use super::*;
use egui::Ui;

/// Words each setting can be found by: (page, label, extra search words).
pub const SEARCH: &[(usize, &str, &str)] = &[
    (
        PAGE_STYLES,
        "Style",
        "look theme preset aurora neon minimal karaoke gothic retro synthwave",
    ),
    (PAGE_ISLAND, "Island shape", "notch pill attached floating"),
    (PAGE_STYLES, "Light or dark", "theme windows appearance"),
    (PAGE_STYLES, "Accent color", "colour album custom"),
    (
        PAGE_STYLES,
        "Background",
        "backdrop gradient solid blur album motion image",
    ),
    (PAGE_STYLES, "Background image", "custom picture wallpaper"),
    (PAGE_STYLES, "Darkening", "dim overlay"),
    (PAGE_ISLAND, "Opacity", "transparent see through island"),
    (PAGE_ISLAND, "Cover art", "album picture island"),
    (PAGE_ISLAND, "Waveform bars", "visualizer audio island"),
    (PAGE_ISLAND, "Audio sensitivity", "waveform wasapi island"),
    (
        PAGE_ISLAND,
        "Island words",
        "dynamic island classic slide match fullscreen glow word highlight",
    ),
    (PAGE_ISLAND, "Island size", "width height radius pill cover dimensions"),
    (PAGE_ISLAND, "Pointer and timing", "edge dwell delay retract island"),
    (PAGE_MINI, "Always on top", "mini player pin topmost floating"),
    (
        PAGE_MINI,
        "Show lyrics by default",
        "mini player lyrics view startup",
    ),
    (
        PAGE_MINI,
        "Mini player artwork",
        "poster framed vinyl cover mini",
    ),
    (PAGE_MINI, "Mini player text size", "small player font mini"),
    (
        PAGE_MINI,
        "Mini player nearby lines",
        "surrounding context mini",
    ),
    (
        PAGE_MINI,
        "Idle progress bar",
        "mini player seek progress bottom",
    ),
    (
        PAGE_FULLSCREEN,
        "Full screen layout",
        "split mirrored poster vinyl stage captions",
    ),
    (PAGE_FULLSCREEN, "Singers", "duet colors backing background vocals"),
    (
        PAGE_FULLSCREEN,
        "Full screen text size",
        "fullscreen lyrics font stage",
    ),
    (
        PAGE_FULLSCREEN,
        "Gap between lines",
        "fullscreen stage spacing em line gap",
    ),
    (PAGE_FULLSCREEN, "Nearby lines", "surrounding context stage"),
    (PAGE_TEXT, "Lyric alignment", "left center right stage mini island"),
    (PAGE_TEXT, "Font", "typeface family aa"),
    (PAGE_ISLAND, "Island text size", "font size pill"),
    (PAGE_TEXT, "Weight", "bold heavy black medium"),
    (PAGE_TEXT, "Wrapped line spacing", "leading gap line spacing"),
    (PAGE_TEXT, "Text color", "colour white tint gradient"),
    (PAGE_TEXT, "Glow", "radiant soft singing word"),
    (
        PAGE_TEXT,
        "Second line",
        "translation romanization next lyric subtitle",
    ),
    (PAGE_TEXT, "Translate to", "language google"),
    (
        PAGE_EFFECTS,
        "Line motion",
        "slide fade flow spring animation cinematic wheel swipe zoom flip depth cascade scale",
    ),
    (
        PAGE_EFFECTS,
        "Word effect",
        "fill glow pop rise wave karaoke focus bounce typewriter",
    ),
    (PAGE_EFFECTS, "Highlight each word", "word by word sync"),
    (PAGE_EFFECTS, "Reduce motion", "accessibility animation less"),
    (PAGE_EFFECTS, "Guess word timing", "estimate line synced"),
    (PAGE_LYRICS, "Refresh lyrics", "reload fetch again"),
    (PAGE_LYRICS, "Timing offset", "sync early late delay song global"),
    (PAGE_LYRICS, "Import lyrics file", "lrc ttml own local open"),
    (
        PAGE_LYRICS,
        "When lyrics are missing",
        "music song title artwork none",
    ),
    (
        PAGE_SOURCES,
        "Lyric sources",
        "providers order musixmatch lrclib apple netease",
    ),
    (PAGE_SOURCES, "Preferred timing", "quality word line sync"),
    (PAGE_ISLAND, "Open controls", "hover click dodge tabs"),
    (
        PAGE_ISLAND,
        "In fullscreen",
        "hide strip dim click through another app game video",
    ),
    (PAGE_ISLAND, "Hide when paused", "retract"),
    (PAGE_ISLAND, "Song peek", "seconds show title"),
    (
        PAGE_ISLAND,
        "Monitor",
        "screen display position floating move detach snap top dock",
    ),
    (PAGE_ISLAND, "Hide near pointer", "dodge distance padding margin"),
    (PAGE_SHORTCUTS, "Keyboard shortcuts", "hotkeys keys rebind keybind alt"),
    (PAGE_SHORTCUTS, "Global hotkeys", "enable disable toggle off default"),
    (PAGE_SHORTCUTS, "Hold to move island pill", "alt drag reposition shortcut"),
    (PAGE_SHORTCUTS, "Player window shortcuts", "space arrows f11 tab fullscreen mini volume mute translate layout"),
    (PAGE_SHORTCUTS, "Rebind keys", "clear binding customize shortcut"),
    (PAGE_ADVANCED, "Frame rate", "fps cap performance"),
    (PAGE_ADVANCED, "Save power", "low power battery 15 fps still background"),
    (
        PAGE_ADVANCED,
        "Browser port",
        "bridge extension spotify web youtube",
    ),
    (
        PAGE_GENERAL,
        "Active media sources",
        "live switch follow pin playing session source",
    ),
    (
        PAGE_GENERAL,
        "Allow web browsers",
        "ignore youtube chrome edge firefox brave opera exclude block browser",
    ),
    (
        PAGE_GENERAL,
        "Music apps",
        "curated preferred spotify apple tidal vlc foobar musicbee open windows",
    ),
    (PAGE_GENERAL, "Start with Windows", "startup boot login"),
    (
        PAGE_GENERAL,
        "Check for updates",
        "update version release download auto",
    ),
    (PAGE_GENERAL, "Restart Sirenuse", "daemon"),
    (PAGE_GENERAL, "Restore defaults", "reset everything"),
];

pub fn search_hits(query: &str) -> Vec<(usize, &'static str)> {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return Vec::new();
    }
    SEARCH
        .iter()
        .filter(|(_, label, words)| {
            let text = format!("{label} {words}").to_lowercase();
            q.split_whitespace().all(|term| text.contains(term))
        })
        .map(|&(page, label, _)| (page, label))
        .collect()
}

/// Puts every setting shown on `page` back to its default. Windows startup is left alone.
pub fn reset_page(s: &mut Settings, page: usize) {
    let d = Settings::default();
    match page {
        PAGE_ISLAND => {
            let (a, ad) = (&mut s.appearance, &d.appearance);
            a.attached = ad.attached;
            a.opacity = ad.opacity;
            a.show_cover_art = ad.show_cover_art;
            a.show_waveform = ad.show_waveform;
            a.pill_width = ad.pill_width;
            a.pill_height = ad.pill_height;
            a.pill_radius = ad.pill_radius;
            a.cover_art_size = ad.cover_art_size;
            let (b, defaults) = (&mut s.behavior, d.behavior);
            b.mode = defaults.mode;
            b.floating = defaults.floating;
            b.floating_x = defaults.floating_x;
            b.floating_y = defaults.floating_y;
            b.dodge_zone_px = defaults.dodge_zone_px;
            b.edge_trigger_px = defaults.edge_trigger_px;
            b.dwell_open_ms = defaults.dwell_open_ms;
            b.leave_retract_ms = defaults.leave_retract_ms;
            b.return_delay_ms = defaults.return_delay_ms;
            b.pause_retract_sec = defaults.pause_retract_sec;
            b.pause_retract_to_hidden = defaults.pause_retract_to_hidden;
            b.song_peek_sec = defaults.song_peek_sec;
            b.drag_suppression = defaults.drag_suppression;
            b.monitor_id = defaults.monitor_id;
            b.fullscreen_rule = defaults.fullscreen_rule;
            b.dim_dodge = defaults.dim_dodge;
            s.typography.font_size = d.typography.font_size;
            s.typography.single_line = d.typography.single_line;
            s.typography.island_classic_slide = d.typography.island_classic_slide;
            s.system.wasapi_sensitivity = d.system.wasapi_sensitivity;
        }
        PAGE_MINI => {
            s.mini = d.mini;
            s.typography.mini_font_size = d.typography.mini_font_size;
        }
        PAGE_FULLSCREEN => {
            s.appearance.stage_layout = d.appearance.stage_layout;
            let (t, u) = (&mut s.typography, &d.typography);
            t.stage_font_size = u.stage_font_size;
            t.stage_gap_em = u.stage_gap_em;
            t.surrounding_lines = u.surrounding_lines;
            t.duet_colors = u.duet_colors;
            t.bg_vocals = u.bg_vocals;
        }
        PAGE_STYLES => {
            let (a, b) = (&mut s.appearance, &d.appearance);
            a.theme = b.theme;
            a.scene = b.scene;
            a.animate_background = b.animate_background;
            a.blur = b.blur;
            a.custom_background = b.custom_background.clone();
            a.backdrop = b.backdrop;
            a.darkening = b.darkening;
            a.accent = b.accent;
        }
        PAGE_TEXT => {
            let (t, u) = (&mut s.typography, &d.typography);
            t.font_family = u.font_family.clone();
            t.text_align = u.text_align;
            t.font_weight = u.font_weight;
            t.line_spacing = u.line_spacing;
            t.text_color = u.text_color;
            t.glow = u.glow;
            t.second_line = u.second_line;
            s.lyrics.translation_language = d.lyrics.translation_language;
        }
        PAGE_EFFECTS => {
            let (t, u) = (&mut s.typography, &d.typography);
            t.line_motion = u.line_motion;
            t.word_animation = u.word_animation;
            t.word_by_word = u.word_by_word;
            t.reduced_motion = u.reduced_motion;
            t.estimate_words = u.estimate_words;
        }
        PAGE_LYRICS => {
            s.lyrics.global_offset_ms = d.lyrics.global_offset_ms;
            s.music_when_missing = d.music_when_missing;
        }
        PAGE_SOURCES => {
            s.lyrics.providers = d.lyrics.providers;
            s.lyrics.quality_target = d.lyrics.quality_target;
        }
        PAGE_ADVANCED => {
            s.appearance.fps_cap = d.appearance.fps_cap;
            s.appearance.low_power = d.appearance.low_power;
            s.lyrics.bridge_port = d.lyrics.bridge_port;
        }
        PAGE_SHORTCUTS => {
            s.behavior.hotkeys = Hotkeys::default();
        }
        _ => {
            s.system.player_filter_mode = d.system.player_filter_mode;
            s.system.disabled_curated_players = d.system.disabled_curated_players;
            s.system.preferred_players = d.system.preferred_players;
            s.system.ignore_browsers = d.system.ignore_browsers;
            s.system.check_for_updates = d.system.check_for_updates;
        }
    }
}

struct Look {
    name: &'static str,
    hint: &'static str,
    rgb: [u8; 3],
    custom: bool,
    family: &'static str,
    weight: u32,
    layout: u8,
    glow: u8,
    align: TextAlign,
    ink: TextColorMode,
    word: WordAnimation,
    bg: BackdropMode,
    dark: f32,
    motion: u8,
}

const fn look(
    name: &'static str,
    hint: &'static str,
    rgb: [u8; 3],
    custom: bool,
    family: &'static str,
    weight: u32,
    layout: u8,
    glow: u8,
    align: TextAlign,
    ink: TextColorMode,
    word: WordAnimation,
    bg: BackdropMode,
    dark: f32,
    motion: u8,
) -> Look {
    Look {
        name,
        hint,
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
    }
}

const LOOKS: [Look; 15] = {
    use BackdropMode::*;
    use TextAlign::*;
    use TextColorMode::*;
    use WordAnimation::*;
    [
        look(
            "Aurora",
            "The default look",
            [109, 59, 209],
            false,
            "Spotify Mix",
            800,
            2,
            1,
            Left,
            White,
            Fill,
            LiquidColorWave,
            0.45,
            0,
        ),
        look(
            "Neon",
            "Pink light, bright words",
            [255, 47, 179],
            false,
            "Neon tube",
            700,
            3,
            2,
            Center,
            AccentTint,
            Glow,
            StaticGradient,
            0.35,
            0,
        ),
        look(
            "Minimal",
            "Soft gray, clean type",
            [143, 152, 171],
            false,
            "System",
            700,
            3,
            0,
            Left,
            White,
            Fill,
            LiquidColorWave,
            0.6,
            0,
        ),
        look(
            "Karaoke",
            "Sing along in pink",
            [255, 61, 139],
            true,
            "Rounded",
            900,
            6,
            0,
            Center,
            White,
            Karaoke,
            StaticGradient,
            0.5,
            1,
        ),
        look(
            "Gothic",
            "Crimson, ornate type",
            [194, 31, 63],
            true,
            "Gothic",
            700,
            3,
            1,
            Center,
            White,
            Glow,
            StaticGradient,
            0.62,
            1,
        ),
        look(
            "Black Metal",
            "Icy gray, dark backdrop",
            [174, 191, 205],
            true,
            "Gothic",
            700,
            3,
            1,
            Center,
            White,
            Focus,
            LiquidColorWave,
            0.6,
            1,
        ),
        look(
            "Lounge",
            "Amber, spinning vinyl",
            [227, 163, 90],
            true,
            "Serif",
            700,
            4,
            1,
            Left,
            White,
            Wave,
            LiquidColorWave,
            0.45,
            2,
        ),
        look(
            "Retro",
            "Amber, fixed-width type",
            [255, 176, 0],
            true,
            "Mono",
            700,
            3,
            1,
            Left,
            AccentTint,
            Typewriter,
            SolidDark,
            0.45,
            0,
        ),
        look(
            "Synthwave",
            "Magenta, bold type",
            [255, 79, 216],
            true,
            "Outfit",
            900,
            3,
            1,
            Center,
            White,
            Fill,
            StaticGradient,
            0.3,
            0,
        ),
        look(
            "Zen",
            "Calm green and slow focus",
            [159, 216, 184],
            true,
            "Serif",
            500,
            3,
            1,
            Center,
            White,
            Focus,
            StaticGradient,
            0.55,
            1,
        ),
        look(
            "Sunset",
            "Warm orange, bold type",
            [255, 138, 76],
            true,
            "Inter",
            800,
            2,
            1,
            Left,
            AccentTint,
            Glow,
            StaticGradient,
            0.4,
            3,
        ),
        look(
            "Midnight",
            "Deep blue, clean lines",
            [122, 162, 255],
            true,
            "Inter",
            800,
            2,
            1,
            Left,
            AccentTint,
            Fill,
            StaticGradient,
            0.6,
            0,
        ),
        look(
            "Vaporwave",
            "Pink haze, wide letters",
            [255, 113, 206],
            true,
            "Wide",
            700,
            0,
            1,
            Left,
            White,
            Glow,
            StaticGradient,
            0.3,
            0,
        ),
        look(
            "Ocean",
            "Cool water, soft glow",
            [95, 212, 255],
            true,
            "Rounded",
            800,
            0,
            1,
            Left,
            White,
            Glow,
            StaticGradient,
            0.3,
            2,
        ),
        look(
            "Rain",
            "Grey blue and steady",
            [127, 178, 255],
            false,
            "Inter",
            700,
            3,
            1,
            Center,
            White,
            Glow,
            StaticGradient,
            0.55,
            1,
        ),
    ]
};

impl Look {
    fn active(&self, s: &Settings) -> bool {
        s.typography.font_family == self.family
            && s.typography.word_animation == self.word
            && s.appearance.stage_layout == self.layout
            && s.typography.font_weight == self.weight
            && match s.appearance.accent {
                AccentMode::Custom(c) => self.custom && c == self.rgb,
                _ => !self.custom,
            }
    }
    fn apply(&self, s: &mut Settings) {
        let (a, t) = (&mut s.appearance, &mut s.typography);
        a.accent = if self.custom {
            AccentMode::Custom(self.rgb)
        } else {
            AccentMode::AlbumAuto
        };
        a.stage_layout = self.layout;
        a.backdrop = self.bg;
        a.darkening = self.dark;
        t.font_family = self.family.into();
        t.font_weight = self.weight;
        t.text_align = self.align;
        t.text_color = self.ink;
        t.word_animation = self.word;
        t.line_motion = self.motion;
        t.glow = self.glow;
    }
}

fn alignment(ui: &mut Ui, t: &mut TypographySettings) {
    choice(
        ui,
        "Lyric alignment",
        &mut t.text_align,
        &[
            (TextAlign::Left, "Left"),
            (TextAlign::Center, "Center"),
            (TextAlign::Right, "Right"),
        ],
    );
}

// Map the two halves separately so the default size sits at the midpoint while showing actual px.
fn size_slider(ui: &mut Ui, label: &str, px: &mut f32, default: f32, min: f32, max: f32) {
    let span = if *px < default {
        default - min
    } else {
        max - default
    };
    let mut delta = ((*px - default) / span * 100.).round() as i32;
    ui.horizontal(|ui| {
        let caption = ui
            .allocate_ui(egui::vec2(114., 26.), |ui| {
                ui.set_min_width(114.);
                ui.label(label)
            })
            .inner;
        ui.label("Smaller");
        ui.spacing_mut().slider_width = (ui.available_width() - 144.).max(80.);
        if ui
            .add(egui::Slider::new(&mut delta, -100..=100).show_value(false))
            .labelled_by(caption.id)
            .changed()
        {
            let span = if delta < 0 {
                default - min
            } else {
                max - default
            };
            *px = (default + delta as f32 * span / 100.).round();
        }
        ui.label("Larger");
        if ui
            .add_sized([58., 24.], egui::Button::new(format!("{:.0} px", *px)))
            .on_hover_text(format!("Click to reset to default ({default:.0} px)"))
            .clicked()
        {
            *px = default;
        }
    });
}

impl SettingsApp {
    fn look_page(&mut self, ui: &mut Ui) {
        group(ui, "Style", |ui| {
            let s = &mut self.settings;
            let mut picked = None;
            grid(ui, 3, LOOKS.len(), |ui, i, w| {
                let l = &LOOKS[i];
                let c = Color32::from_rgb(l.rgb[0], l.rgb[1], l.rgb[2]);
                if art_tile(
                    ui,
                    w,
                    40.,
                    l.name,
                    l.hint,
                    s.appearance
                        .scene
                        .map_or_else(|| l.active(s), |id| id as usize == i),
                    |p, r, _| {
                        gradient(p, r, c);
                        font_art(p, r, l.family, Color32::WHITE);
                    },
                ) {
                    picked = Some(i);
                }
            });
            if let Some(i) = picked {
                LOOKS[i].apply(s);
                s.appearance.scene = Some(i as u8);
            }
        });
        group(ui, "Theme and accent", |ui| {
            let a = &mut self.settings.appearance;
            choice(
                ui,
                "Light or dark",
                &mut a.theme,
                &[
                    (ThemeMode::Dark, "Dark"),
                    (ThemeMode::Light, "Light"),
                    (ThemeMode::System, "Follow Windows"),
                ],
            );
            let mut is_custom = matches!(a.accent, AccentMode::Custom(_));
            let was_custom = is_custom;
            choice(
                ui,
                "Accent color",
                &mut is_custom,
                &[(false, "Album color"), (true, "Custom color")],
            );
            if is_custom != was_custom {
                a.accent = if is_custom {
                    AccentMode::Custom([86, 178, 198])
                } else {
                    AccentMode::AlbumAuto
                };
            }
            if let AccentMode::Custom(rgb) = &mut a.accent {
                ui.horizontal(|ui| {
                    ui.color_edit_button_srgb(rgb);
                    ui.weak(format!("RGB {}, {}, {}", rgb[0], rgb[1], rgb[2]));
                });
            }
        });
        group(ui, "Background", |ui| {
            let a = &mut self.settings.appearance;
            let modes = [
                (BackdropMode::LiquidColorWave, "Album motion"),
                (BackdropMode::SpinningBlur, "Spinning blur"),
                (BackdropMode::StaticGradient, "Static gradient"),
                (BackdropMode::SolidDark, "Solid dark"),
            ];
            let mut picked = None;
            grid(ui, 2, modes.len(), |ui, i, w| {
                let (mode, name) = modes[i];
                if art_tile(ui, w, 34., name, "", a.backdrop == mode, |p, r, ink| {
                    backdrop_art(p, r, mode, ink)
                }) {
                    picked = Some(mode);
                }
            });
            if let Some(mode) = picked {
                a.backdrop = mode;
                a.scene = None;
            }
            slider(ui, "Blur", &mut a.blur, 0..=40);
            slider(ui, "Darkening", &mut a.darkening, 0.0..=0.9);
            switch(ui, &mut a.animate_background, "Animate background");
            if let Some(id) = a.scene {
                if let Some(look) = LOOKS.get(id as usize) {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(format!("{} scene", look.name));
                        if ui.button("Use plain background").clicked() {
                            a.scene = None;
                        }
                    });
                }
            }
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
        });
    }

    fn mini_page(&mut self, ui: &mut Ui) {
        group(ui, "Window", |ui| {
            let m = &mut self.settings.mini;
            switch(ui, &mut m.always_on_top, "Always on top");
            switch(ui, &mut m.show_lyrics, "Show lyrics by default");
            switch(ui, &mut m.show_progress_bar, "Show progress bar when idle");
        });
        group(ui, "Artwork style", |ui| {
            const STYLES: [(MiniArtworkStyle, &str, &str); 3] = [
                (MiniArtworkStyle::Poster, "Poster", "Art fills the window"),
                (MiniArtworkStyle::Framed, "Framed", "Rounded album cover"),
                (MiniArtworkStyle::Vinyl, "Vinyl", "Spinning record"),
            ];
            let current = self.settings.mini.artwork_style;
            let mut picked = None;
            grid(ui, 3, STYLES.len(), |ui, i, w| {
                let (style, name, hint) = STYLES[i];
                if art_tile(ui, w, 34., name, hint, current == style, |p, r, ink| {
                    mini_art(p, r, style, ink)
                }) {
                    picked = Some(style);
                }
            });
            if let Some(style) = picked {
                self.settings.mini.artwork_style = style;
            }
        });
        group(ui, "Lyrics", |ui| {
            let mut mini = self.settings.typography.mini_font_size as f32;
            size_slider(ui, "Text size", &mut mini, 19., 14., 32.);
            self.settings.typography.mini_font_size = mini as u32;
            switch(
                ui,
                &mut self.settings.mini.show_surrounding_lines,
                "Show nearby lines",
            );
            ui.weak("Font, alignment, color and word effects are shared in Text and Effects.");
        });
    }

    fn layout_page(&mut self, ui: &mut Ui) {
        group(ui, "Layout", |ui| {
            const ORDER: [(u8, &str, &str); 7] = [
                (0, "Split", "Cover left"),
                (1, "Mirrored", "Cover right"),
                (2, "Poster", "Art fills the screen"),
                (4, "Vinyl", "Spinning record"),
                (5, "Stage", "Cover on top"),
                (6, "Captions", "Big art, 2 lines"),
                (3, "Lyrics only", "Just the words"),
            ];
            let current = self.settings.appearance.stage_layout;
            let mut picked = None;
            grid(ui, 3, ORDER.len(), |ui, i, w| {
                let (index, name, hint) = ORDER[i];
                if art_tile(ui, w, 34., name, hint, current == index, |p, r, ink| {
                    layout_art(p, r, index, ink)
                }) {
                    picked = Some(index);
                }
            });
            if let Some(index) = picked {
                self.settings.appearance.stage_layout = index;
            }
        });
        group(ui, "Lyrics", |ui| {
            let t = &mut self.settings.typography;
            let mut size = t.stage_font_size as f32;
            size_slider(ui, "Text size", &mut size, 56., 24., 104.);
            t.stage_font_size = size as u32;
            slider(ui, "Gap between lines", &mut t.stage_gap_em, 0.1..=1.5);
            switch(ui, &mut t.surrounding_lines, "Show nearby lines");
            ui.weak("Font, alignment, color and motion are shared in Text and Effects.");
        });
        group(ui, "Singers", |ui| {
            let t = &mut self.settings.typography;
            switch(ui, &mut t.duet_colors, "Different color for each singer");
            switch(ui, &mut t.bg_vocals, "Show backing singers");
        });
    }

    fn text_page(&mut self, ui: &mut Ui) {
        group(ui, "Font", |ui| {
            let t = &mut self.settings.typography;
            let mut picked = None;
            grid(
                ui,
                3,
                sirenuse_win::fonts::AURORA_FONTS.len(),
                |ui, i, w| {
                    let name = sirenuse_win::fonts::AURORA_FONTS[i].0;
                    if art_tile(ui, w, 26., name, "", t.font_family == name, |p, r, ink| {
                        font_art(p, r, name, ink)
                    }) {
                        picked = Some(name);
                    }
                },
            );
            if let Some(name) = picked {
                t.font_family = name.into();
            }
        });
        group(ui, "Style and alignment", |ui| {
            let t = &mut self.settings.typography;
            alignment(ui, t);
            slider(ui, "Wrapped line spacing", &mut t.line_spacing, 0.8..=1.5);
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
                "Glow on active word",
                &mut t.glow,
                &[(0, "Off"), (1, "Soft"), (2, "Radiant")],
            );
        });
        group(ui, "Second line", |ui| {
            let t = &mut self.settings.typography;
            choice(
                ui,
                "Show under each lyric",
                &mut t.second_line,
                &[
                    (SecondLineMode::Off, "Nothing"),
                    (SecondLineMode::NextLine, "Next lyric"),
                    (SecondLineMode::Translation, "Translation"),
                    (SecondLineMode::Romanization, "Romanization"),
                ],
            );
            if t.second_line == SecondLineMode::Translation {
                language(ui, &mut self.settings.lyrics.translation_language);
                ui.weak("Translation sends lyric text to Google Translate.");
            }
        });
    }

    fn motion_page(&mut self, ui: &mut Ui) {
        let t = &mut self.settings.typography;
        group(ui, "Line motion", |ui| {
            ui.weak("Used in full screen and mini player lyrics.");
            const MOTIONS: [(&str, &str); 12] = [
                ("Slide", "Smooth scroll"),
                ("Fade", "Soft crossfade"),
                ("Flow", "Spring wave"),
                ("Spring", "Bouncy wave"),
                ("Cinematic", "One line, big"),
                ("Wheel", "Rolling lines"),
                ("Swipe", "Slides sideways"),
                ("Zoom", "Fly through"),
                ("Flip", "Flip into view"),
                ("Depth", "Layered focus"),
                ("Cascade", "Words rise in turn"),
                ("Scale", "Springy focus"),
            ];
            let mut picked = None;
            grid(ui, 3, MOTIONS.len(), |ui, i, w| {
                let (name, hint) = MOTIONS[i];
                if art_tile(
                    ui,
                    w,
                    36.,
                    name,
                    hint,
                    t.line_motion == i as u8,
                    |p, r, ink| motion_art(p, r, i as u8, ink),
                ) {
                    picked = Some(i as u8);
                }
            });
            if let Some(i) = picked {
                t.line_motion = i;
            }
            switch(ui, &mut t.reduced_motion, "Reduce motion");
        });
        group(ui, "Word effect", |ui| {
            ui.weak("Used across all players. You can switch the island to Classic slide in Island.");
            switch(ui, &mut t.word_by_word, "Highlight each word");
            animation_choices(ui, &mut t.word_animation);
            switch(
                ui,
                &mut t.estimate_words,
                "Estimate word timing when only lines are synced",
            );
        });
    }

    fn lyrics_page(&mut self, ui: &mut Ui) {
        self.lyrics(ui);
        group(ui, "When lyrics are missing", |ui| {
            choice(
                ui,
                "Show instead",
                &mut self.settings.music_when_missing,
                &[(true, "Music"), (false, "Song title and artwork")],
            );
        });
    }

    fn island_page(&mut self, ui: &mut Ui) {
        group(ui, "Position", |ui| {
            let b = &mut self.settings.behavior;
            let display = |m: &MonitorInfo| {
                format!(
                    "Display {} ({} x {})",
                    m.name.trim_start_matches(r"\\.\DISPLAY"),
                    m.bounds.right - m.bounds.left,
                    m.bounds.bottom - m.bounds.top
                )
            };
            ui.horizontal(|ui| {
                ui.label("Monitor");
                let selected = self
                    .monitors
                    .iter()
                    .find(|m| Some(&m.name) == b.monitor_id.as_ref())
                    .map(display)
                    .unwrap_or_else(|| {
                        if b.monitor_id.is_none() {
                            "Main display".into()
                        } else {
                            "Disconnected, using main display".into()
                        }
                    });
                egui::ComboBox::from_id_salt("monitor")
                    .selected_text(selected)
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut b.monitor_id, None, "Main display");
                        for m in &self.monitors {
                            ui.selectable_value(
                                &mut b.monitor_id,
                                Some(m.name.clone()),
                                display(m),
                            );
                        }
                    });
            });
            let was_floating = b.floating;
            choice(
                ui,
                "Placement",
                &mut b.floating,
                &[(false, "Attach to top"), (true, "Detach pill")],
            );
            if b.floating && !was_floating && b.floating_y == 0. && b.floating_x == 0.5 {
                b.floating_y = 0.25;
            }
            let move_hint = if b.hotkeys.enabled && !b.hotkeys.move_island.is_empty() {
                format!(
                    "Drag the cover to move it. Double-click to open controls. Hold {} and drag the full pill to move it.",
                    b.hotkeys.move_island
                )
            } else {
                "Drag the cover to move it. Double-click to open controls.".into()
            };
            ui.weak(move_hint);
        });
        group(ui, "Shape and elements", |ui| {
            if self.settings.behavior.floating {
                ui.weak("Drag the cover to the top edge to attach it again.");
            } else {
                shapes(ui, &mut self.settings.appearance.attached);
            }
            let mut percent = (self.settings.appearance.opacity * 100.).round() as i32;
            slider(ui, "Opacity (%)", &mut percent, 20..=100);
            if percent != (self.settings.appearance.opacity * 100.).round() as i32 {
                self.settings.appearance.opacity = percent as f32 / 100.;
            }
            switch(
                ui,
                &mut self.settings.appearance.show_cover_art,
                "Show cover art",
            );
            switch(
                ui,
                &mut self.settings.appearance.show_waveform,
                "Show waveform bars",
            );
            let show_waveform = self.settings.appearance.show_waveform;
            ui.add_enabled_ui(show_waveform, |ui| {
                slider(
                    ui,
                    "Audio sensitivity",
                    &mut self.settings.system.wasapi_sensitivity,
                    0.1..=4.0,
                );
            });
            ui.weak("The waveform follows the sound coming out of your speakers.");
        });
        group(ui, "Lyrics on island", |ui| {
            let t = &mut self.settings.typography;
            size_slider(ui, "Text size", &mut t.font_size, 16., 8., 72.);
            choice(
                ui,
                "Long lyrics on the island",
                &mut t.single_line,
                &[(false, "Wrap to a second line"), (true, "Keep one line")],
            );
            choice(
                ui,
                "Island words",
                &mut t.island_classic_slide,
                &[(false, "Match fullscreen"), (true, "Classic slide")],
            );
            ui.weak("Font, color and word effect are shared in Text and Effects.");
        });
        group(ui, "Playback controls", |ui| {
            let b = &mut self.settings.behavior;
            if b.floating {
                ui.weak("Playback expands the cover. Double-click it to open controls.");
            } else {
                choice(
                    ui,
                    "At the top edge",
                    &mut b.mode,
                    &[
                        (BehaviorMode::InvertedSmart, "Hide on approach"),
                        (BehaviorMode::Classic, "Show a thin strip"),
                    ],
                );
                ui.weak("Hold the pointer at the top edge to open the controls.");
            }
            if b.mode == BehaviorMode::InvertedSmart || b.dim_dodge {
                slider(ui, "Hide distance (px)", &mut b.dodge_zone_px, 0..=200);
            }
            switch(ui, &mut b.pause_retract_to_hidden, "Hide when paused");
            slider(ui, "Song preview (sec)", &mut b.song_peek_sec, 0..=30);
            switch(
                ui,
                &mut b.drag_suppression,
                "Stay closed while dragging files",
            );
            let fs_key = b.hotkeys.enabled && !b.hotkeys.toggle_fullscreen.is_empty();
            ui.horizontal_wrapped(|ui| {
                if fs_key {
                    ui.weak(format!(
                        "{} opens full screen lyrics.",
                        b.hotkeys.toggle_fullscreen
                    ));
                }
                if ui.button("Configure shortcuts").clicked() {
                    self.tab = PAGE_SHORTCUTS;
                }
            });
            if b.hotkeys.enabled
                && let Some(status) = &self.status
            {
                let keys = &status.hotkey_status;
                let conflict = (!b.hotkeys.toggle_controls.is_empty() && !keys.toggle_controls)
                    || (!b.hotkeys.toggle_fullscreen.is_empty() && !keys.toggle_fullscreen)
                    || (!b.hotkeys.toggle_mini.is_empty() && !keys.toggle_mini);
                if conflict {
                    ui.label(
                        "A keyboard shortcut is in use by another app. Use the tray menu instead.",
                    );
                }
            }
        });
        group(ui, "When another app fills the screen", |ui| {
            let b = &mut self.settings.behavior;
            choice(
                ui,
                "Island visibility",
                &mut b.fullscreen_rule,
                &[
                    (FullscreenRule::Hide, "Hide"),
                    (FullscreenRule::ThinLip, "Thin strip"),
                    (FullscreenRule::DimClickThrough, "Dim"),
                ],
            );
            if b.fullscreen_rule == FullscreenRule::DimClickThrough {
                switch(ui, &mut b.dim_dodge, "Hide when the pointer gets close");
                ui.weak("Clicks pass through the dimmed island to the app underneath.");
            }
        });
        group(ui, "Fine-tuning", |ui| {
            egui::CollapsingHeader::new("Island size (width, height, radius, cover art)")
                .default_open(false)
                .show(ui, |ui| {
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
            egui::CollapsingHeader::new("Pointer and timing (edge, dwell, delays)")
                .default_open(false)
                .show(ui, |ui| {
                    let b = &mut self.settings.behavior;
                    slider(ui, "Top edge height (px)", &mut b.edge_trigger_px, 1..=8);
                    slider(ui, "Hold to open (ms)", &mut b.dwell_open_ms, 0..=2000);
                    slider(
                        ui,
                        "Hide after leaving (ms)",
                        &mut b.leave_retract_ms,
                        0..=3000,
                    );
                    slider(ui, "Return delay (ms)", &mut b.return_delay_ms, 0..=3000);
                    slider(
                        ui,
                        "Hide after pausing (sec)",
                        &mut b.pause_retract_sec,
                        0..=600,
                    );
                });
        });
    }

    fn binding_row(
        &mut self,
        ui: &mut Ui,
        label: &str,
        hint: &str,
        field: HotkeyField,
    ) {
        let recording = self.recording == Some(field);
        let current = self.hotkey_field_mut(field).clone();
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.set_max_width((ui.available_width() - 188.).max(140.));
                ui.spacing_mut().item_spacing.y = 1.;
                ui.label(label);
                ui.weak(hint);
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .add_enabled(!current.is_empty(), egui::Button::new("Clear"))
                    .clicked()
                {
                    self.hotkey_field_mut(field).clear();
                    if recording {
                        self.recording = None;
                        self.held_mods = (false, false, false);
                        self.hotkey_hint.clear();
                    }
                }
                let text = if recording {
                    "Press keys...".into()
                } else if current.is_empty() {
                    "Not set".into()
                } else {
                    current
                };
                if ui
                    .add_sized([122., 28.], egui::Button::new(text).corner_radius(7.))
                    .clicked()
                {
                    if recording {
                        self.recording = None;
                        self.held_mods = (false, false, false);
                        self.hotkey_hint.clear();
                    } else {
                        self.recording = Some(field);
                        self.held_mods = (false, false, false);
                        self.hotkey_hint.clear();
                    }
                }
            });
        });
    }

    fn shortcuts_page(&mut self, ui: &mut Ui) {
        group(ui, "Global hotkeys", |ui| {
            let mut enabled = self.settings.behavior.hotkeys.enabled;
            if switch(ui, &mut enabled, "Enable global hotkeys") {
                self.settings.behavior.hotkeys.enabled = enabled;
                if !enabled && self.recording.is_some_and(HotkeyField::is_global) {
                    self.recording = None;
                    self.held_mods = (false, false, false);
                    self.hotkey_hint.clear();
                }
            }
            ui.weak("Off by default so Sirenuse never intercepts keys while you use other apps.");
            ui.add_enabled_ui(enabled, |ui| {
                ui.add_space(4.);
                self.binding_row(
                    ui,
                    "Playback controls",
                    "Show or hide the island controls drawer.",
                    HotkeyField::ToggleControls,
                );
                self.binding_row(
                    ui,
                    "Full screen lyrics",
                    "Open or close the full screen stage.",
                    HotkeyField::ToggleFullscreen,
                );
                self.binding_row(
                    ui,
                    "Mini player",
                    "Open or close the floating mini player.",
                    HotkeyField::ToggleMini,
                );
                self.binding_row(
                    ui,
                    "Hold to move island pill",
                    "Hold while dragging the island pill to reposition it.",
                    HotkeyField::MoveIsland,
                );
            });
            if !self.hotkey_hint.is_empty() && self.recording.is_some_and(HotkeyField::is_global) {
                ui.weak(&self.hotkey_hint);
            }
            if enabled
                && let Some(status) = &self.status
            {
                let h = &self.settings.behavior.hotkeys;
                let keys = &status.hotkey_status;
                let mut conflicts = Vec::new();
                if !h.toggle_controls.is_empty() && !keys.toggle_controls {
                    conflicts.push(h.toggle_controls.as_str());
                }
                if !h.toggle_fullscreen.is_empty() && !keys.toggle_fullscreen {
                    conflicts.push(h.toggle_fullscreen.as_str());
                }
                if !h.toggle_mini.is_empty() && !keys.toggle_mini {
                    conflicts.push(h.toggle_mini.as_str());
                }
                if !conflicts.is_empty() {
                    ui.label(format!(
                        "In use by another app: {}. Pick a different shortcut or use the tray menu.",
                        conflicts.join(", ")
                    ));
                }
            }
        });
        group(ui, "Player window", |ui| {
            switch(
                ui,
                &mut self.settings.behavior.hotkeys.window_enabled,
                "Enable player window shortcuts",
            );
            ui.weak("Active only while the full screen or mini player window is focused. Esc closes popovers or exits. Built-in keys: Up/Down volume, M mute; in full screen, T translate, L cycle layout.");
            let window_enabled = self.settings.behavior.hotkeys.window_enabled;
            ui.add_enabled_ui(window_enabled, |ui| {
                ui.add_space(4.);
                self.binding_row(
                    ui,
                    "Play / pause",
                    "Toggle playback in the focused player window.",
                    HotkeyField::PlayPause,
                );
                self.binding_row(
                    ui,
                    "Seek back 5 seconds",
                    "Jump backward in the current track.",
                    HotkeyField::SeekBack,
                );
                self.binding_row(
                    ui,
                    "Seek forward 5 seconds",
                    "Jump forward in the current track.",
                    HotkeyField::SeekForward,
                );
                self.binding_row(
                    ui,
                    "Toggle full screen",
                    "Switch the stage between full screen and windowed.",
                    HotkeyField::FullscreenStage,
                );
                self.binding_row(
                    ui,
                    "Switch mini player view",
                    "Cycle between artwork and lyrics in the mini player.",
                    HotkeyField::MiniView,
                );
            });
        });
    }

    fn page_body(&mut self, ui: &mut Ui, page: usize) {
        match page {
            PAGE_ISLAND => self.island_page(ui),
            PAGE_MINI => self.mini_page(ui),
            PAGE_FULLSCREEN => self.layout_page(ui),
            PAGE_STYLES => self.look_page(ui),
            PAGE_TEXT => self.text_page(ui),
            PAGE_EFFECTS => self.motion_page(ui),
            PAGE_LYRICS => self.lyrics_page(ui),
            PAGE_SOURCES => group(ui, "Lyric sources", |ui| self.sources(ui)),
            PAGE_SHORTCUTS => self.shortcuts_page(ui),
            PAGE_ADVANCED => self.advanced(ui),
            _ => self.system(ui),
        }
    }

    fn has_preview(page: usize) -> bool {
        matches!(
            page,
            PAGE_ISLAND | PAGE_MINI | PAGE_FULLSCREEN | PAGE_STYLES | PAGE_TEXT | PAGE_EFFECTS
        )
    }

    fn render_preview(&mut self, ui: &mut Ui) {
        match self.tab {
            PAGE_ISLAND => {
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
                    let h = &self.settings.behavior.hotkeys;
                    ui.weak(if h.enabled && !h.toggle_controls.is_empty() {
                        format!("Press {} for playback controls.", h.toggle_controls)
                    } else {
                        "Hold the pointer at the top edge for playback controls.".into()
                    });
                });
            }
            PAGE_MINI => {
                let preview_lyrics = self
                    .mini_preview_lyrics
                    .unwrap_or(self.settings.mini.show_lyrics);
                mini_sample(ui, &self.settings, preview_lyrics);
                ui.horizontal(|ui| {
                    ui.weak("Preview mode");
                    if ui
                        .selectable_label(!preview_lyrics, "Artwork")
                        .clicked()
                    {
                        self.mini_preview_lyrics = Some(false);
                    }
                    if ui
                        .selectable_label(preview_lyrics, "Lyrics")
                        .clicked()
                    {
                        self.mini_preview_lyrics = Some(true);
                    }
                });
            }
            PAGE_FULLSCREEN => fullscreen_sample(ui, &self.settings, false),
            PAGE_STYLES => fullscreen_sample(ui, &self.settings, true),
            PAGE_TEXT => text_sample(ui, &self.settings),
            PAGE_EFFECTS => motion_sample(ui, &self.settings),
            _ => {}
        }
    }

    pub(crate) fn show_panels(&mut self, ctx: &egui::Context) {
        self.handle_hotkey_recording(ctx);
        if self.recording.is_none()
            && !self.search.is_empty()
            && ctx.input(|i| i.key_pressed(egui::Key::Escape))
        {
            self.search.clear();
        }
        let p = Palette::new(ctx.style().visuals.dark_mode);
        egui::SidePanel::left("navigation")
            .exact_width(90.)
            .resizable(false)
            .frame(egui::Frame::new().fill(p.surface).inner_margin(6))
            .show(ctx, |ui| {
                ui.spacing_mut().item_spacing.y = 2.;
                let groups: [&[usize]; 4] = [
                    &[PAGE_ISLAND, PAGE_MINI, PAGE_FULLSCREEN],
                    &[PAGE_STYLES, PAGE_TEXT, PAGE_EFFECTS],
                    &[PAGE_LYRICS, PAGE_SOURCES],
                    &[PAGE_SHORTCUTS, PAGE_GENERAL, PAGE_ADVANCED],
                ];
                for (g, items) in groups.iter().enumerate() {
                    if g > 0 {
                        ui.add_space(2.);
                        ui.separator();
                        ui.add_space(2.);
                    }
                    for &i in *items {
                        let page = PAGES[i];
                        if nav(
                            ui,
                            i,
                            page.0,
                            self.tab == i && self.search.trim().is_empty(),
                        ) {
                            self.tab = i;
                            self.search.clear();
                            self.confirm_page_reset = false;
                            self.mini_preview_lyrics = None;
                            self.recording = None;
                            self.held_mods = (false, false, false);
                            self.hotkey_hint.clear();
                        }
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
                    && self.tab != PAGE_ISLAND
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
                let searching = !self.search.trim().is_empty();
                let (_, title, subtitle) = PAGES[self.tab];
                let mut reset_clicked = false;
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 2.;
                        ui.label(
                            RichText::new(if searching { "Search" } else { title })
                                .size(23.)
                                .strong(),
                        );
                        ui.label(
                            RichText::new(if searching {
                                "Matching settings from every page."
                            } else {
                                subtitle
                            })
                            .color(p.muted),
                        );
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
                        if !searching {
                            reset_clicked = reset_button(ui);
                        }
                        if self.has_available_update() && update_button(ui) {
                            self.update_popup_open = !self.update_popup_open;
                        }
                    });
                });
                if reset_clicked {
                    self.confirm_page_reset = !self.confirm_page_reset;
                }
                if self.confirm_page_reset && !searching {
                    egui::Frame::new()
                        .fill(p.card)
                        .stroke(Stroke::new(1.0_f32, p.border))
                        .corner_radius(9)
                        .inner_margin(egui::Margin::symmetric(10, 6))
                        .show(ui, |ui| {
                            ui.horizontal_wrapped(|ui| {
                                ui.label(format!("Reset {title} settings to defaults?"));
                                if ui.button("Reset page").clicked() {
                                    reset_page(&mut self.settings, self.tab);
                                    if self.tab == PAGE_MINI {
                                        self.mini_preview_lyrics = None;
                                        let _ = std::fs::remove_file(
                                            sirenuse_core::store::data_dir()
                                                .join("mini_window.json"),
                                        );
                                    }
                                    if self.tab == PAGE_GENERAL {
                                        self.custom_player_input.clear();
                                    }
                                    self.note.clear();
                                    self.confirm_page_reset = false;
                                }
                                if ui.button("Cancel").clicked() {
                                    self.confirm_page_reset = false;
                                }
                            });
                        });
                }
                ui.horizontal(|ui| {
                    let clear_w = if self.search.is_empty() { 0. } else { 58. };
                    ui.add(
                        egui::TextEdit::singleline(&mut self.search)
                            .hint_text(RichText::new("Search settings").color(p.muted))
                            .desired_width((ui.available_width() - clear_w).max(120.))
                            .margin(egui::vec2(10., 7.)),
                    );
                    if !self.search.is_empty() && ui.button("Clear").clicked() {
                        self.search.clear();
                    }
                });
                let pin_preview = !searching
                    && Self::has_preview(self.tab)
                    && ui.available_height() >= 340.0;
                if pin_preview {
                    ui.add_space(4.);
                    self.render_preview(ui);
                }
                ui.separator();
                egui::ScrollArea::vertical()
                    .id_salt((self.tab, searching))
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.set_width((ui.available_width() - 12.).max(1.));
                        if searching {
                            let hits = search_hits(&self.search);
                            if hits.is_empty() {
                                ui.weak("Nothing matches that. Try a shorter word.");
                            }
                            for (page, label) in hits {
                                let (rect, response) = ui.allocate_exact_size(
                                    egui::vec2(ui.available_width(), 38.),
                                    egui::Sense::click(),
                                );
                                response.widget_info(|| {
                                    egui::WidgetInfo::labeled(
                                        egui::WidgetType::Button,
                                        true,
                                        format!("{label} ({})", PAGES[page].1),
                                    )
                                });
                                let fill = if response.hovered() {
                                    p.selection
                                } else {
                                    p.card
                                };
                                ui.painter().rect(
                                    rect,
                                    8.,
                                    fill,
                                    Stroke::new(1.0_f32, p.border),
                                    egui::StrokeKind::Inside,
                                );
                                ui.painter().text(
                                    rect.left_center() + egui::vec2(12., 0.),
                                    egui::Align2::LEFT_CENTER,
                                    label,
                                    egui::FontId::proportional(13.5),
                                    p.ink,
                                );
                                ui.painter().text(
                                    rect.right_center() - egui::vec2(12., 0.),
                                    egui::Align2::RIGHT_CENTER,
                                    PAGES[page].1,
                                    egui::FontId::proportional(11.5),
                                    p.muted,
                                );
                                if response.clicked() {
                                    self.tab = page;
                                    self.search.clear();
                                    self.confirm_page_reset = false;
                                }
                            }
                            return;
                        }
                        if !pin_preview && Self::has_preview(self.tab) {
                            self.render_preview(ui);
                        }
                        self.page_body(ui, self.tab);
                        ui.add_space(24.);
                    });
            });
        self.show_update_popup(ctx, p);
    }

    fn show_update_popup(&mut self, ctx: &egui::Context, p: Palette) {
        if !self.update_popup_open || !self.has_available_update() {
            return;
        }
        let Some(update) = self.status.as_ref().map(|s| s.update.clone()) else {
            return;
        };
        let cur = if update.current_version.is_empty() {
            env!("CARGO_PKG_VERSION")
        } else {
            update.current_version.as_str()
        };
        let latest = update.latest_version.as_deref().unwrap_or("");
        let mut close = false;
        let mut install = false;
        egui::Window::new("update_card")
            .title_bar(false)
            .resizable(false)
            .collapsible(false)
            .anchor(egui::Align2::RIGHT_TOP, egui::vec2(-20., 60.))
            .default_width(340.)
            .max_width(340.)
            .frame(
                egui::Frame::new()
                    .fill(p.card)
                    .stroke(Stroke::new(1.0_f32, p.border))
                    .corner_radius(12)
                    .inner_margin(14),
            )
            .show(ctx, |ui| {
                ui.set_width(312.);
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Update available").strong().size(15.));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button("Close").clicked() {
                            close = true;
                        }
                    });
                });
                ui.add_space(4.);
                egui::CollapsingHeader::new(format!("Version details (v{cur} -> v{latest})"))
                    .default_open(true)
                    .show(ui, |ui| {
                        ui.label(format!("Current version: v{cur}"));
                        ui.label(format!("Updated version: v{latest}"));
                        if let Some(notes) = update
                            .release_notes
                            .as_deref()
                            .map(str::trim)
                            .filter(|n| !n.is_empty())
                        {
                            ui.separator();
                            egui::ScrollArea::vertical()
                                .id_salt("update_release_notes")
                                .max_height(150.)
                                .show(ui, |ui| {
                                    ui.label(notes);
                                });
                        }
                    });
                if let Some(msg) = update.message.as_deref() {
                    ui.add_space(4.);
                    ui.weak(msg);
                }
                ui.add_space(6.);
                ui.horizontal_wrapped(|ui| {
                    if update.can_install {
                        let label = match update.phase {
                            UpdatePhase::Updating => "Updating...",
                            UpdatePhase::Restarting => "Restarting...",
                            _ => "Update & restart",
                        };
                        let enabled = self.online
                            && !matches!(
                                update.phase,
                                UpdatePhase::Updating | UpdatePhase::Restarting
                            );
                        if ui
                            .add_enabled(enabled, egui::Button::new(label))
                            .clicked()
                        {
                            install = true;
                        }
                    }
                    if let Some(url) = update.release_url.as_deref()
                        && ui.button("Open on GitHub").clicked()
                    {
                        let _ = sirenuse_win::open_url(url);
                    }
                });
            });
        if close {
            self.update_popup_open = false;
        }
        if install {
            self.action(IpcRequest::InstallUpdate);
        }
    }
}
