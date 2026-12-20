//! The settings pages, the cross-page search and per-page reset.
use super::*;
use egui::Ui;

/// Words each setting can be found by: (page, label, extra search words).
pub const SEARCH: &[(usize, &str, &str)] = &[
    (
        0,
        "Style",
        "look theme preset aurora neon minimal karaoke gothic retro synthwave",
    ),
    (0, "Island shape", "notch pill attached floating"),
    (0, "Light or dark", "theme windows appearance"),
    (0, "Accent color", "colour album custom"),
    (
        0,
        "Background",
        "backdrop gradient solid blur album motion image",
    ),
    (0, "Background image", "custom picture wallpaper"),
    (0, "Darkening", "dim overlay"),
    (0, "Opacity", "transparent see through"),
    (0, "Cover art", "album picture"),
    (0, "Waveform bars", "visualizer audio"),
    (
        1,
        "Full screen layout",
        "split mirrored poster vinyl stage captions",
    ),
    (1, "Singers", "duet colors backing background vocals"),
    (1, "Stage text size", "fullscreen lyrics font"),
    (1, "Mini player text size", "small player"),
    (1, "Nearby lines", "surrounding context"),
    (1, "Lyric alignment", "left center right stage mini"),
    (2, "Font", "typeface family aa"),
    (2, "Island text size", "font size pill"),
    (2, "Weight", "bold heavy black medium"),
    (2, "Line spacing", "leading gap"),
    (2, "Text color", "colour white tint gradient"),
    (2, "Glow", "radiant soft singing word"),
    (
        2,
        "Second line",
        "translation romanization next lyric subtitle",
    ),
    (2, "Translate to", "language google"),
    (
        3,
        "Line motion",
        "slide fade flow spring animation cinematic wheel swipe zoom flip depth cascade scale",
    ),
    (
        3,
        "Word effect",
        "fill glow pop rise wave karaoke focus bounce typewriter",
    ),
    (3, "Highlight each word", "word by word sync"),
    (3, "Reduce motion", "accessibility animation less"),
    (3, "Guess word timing", "estimate line synced"),
    (4, "Refresh lyrics", "reload fetch again"),
    (4, "Timing offset", "sync early late delay"),
    (4, "Import lyrics file", "lrc ttml own local"),
    (
        4,
        "When lyrics are missing",
        "music song title artwork none",
    ),
    (
        5,
        "Lyric sources",
        "providers order musixmatch lrclib apple netease",
    ),
    (5, "Keep searching until", "quality word line sync"),
    (6, "Open controls", "hover click dodge tabs"),
    (6, "In fullscreen", "hide strip dim click through"),
    (6, "Hide when paused", "retract"),
    (6, "Song peek", "seconds show title"),
    (6, "Monitor", "screen display"),
    (6, "Hotkeys", "shortcut keys"),
    (7, "Island size", "width height radius pill cover"),
    (7, "Frame rate", "fps cap"),
    (7, "Pointer and timing", "dodge edge dwell delay"),
    (7, "Browser port", "bridge extension spotify web youtube"),
    (8, "Media players", "preferred spotify"),
    (8, "Start with Windows", "startup boot login"),
    (8, "Audio sensitivity", "waveform wasapi"),
    (8, "Restart Sirenuse", "daemon"),
    (8, "Restore defaults", "reset everything"),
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
        0 => {
            let (a, b) = (&mut s.appearance, &d.appearance);
            a.theme = b.theme;
            a.scene = b.scene;
            a.attached = b.attached;
            a.animate_background = b.animate_background;
            a.blur = b.blur;
            a.custom_background = b.custom_background.clone();
            a.low_power = b.low_power;
            a.opacity = b.opacity;
            a.backdrop = b.backdrop;
            a.darkening = b.darkening;
            a.accent = b.accent;
            a.show_cover_art = b.show_cover_art;
            a.show_waveform = b.show_waveform;
        }
        1 => {
            s.appearance.stage_layout = d.appearance.stage_layout;
            let (t, u) = (&mut s.typography, &d.typography);
            t.stage_font_size = u.stage_font_size;
            t.stage_gap_em = u.stage_gap_em;
            t.mini_font_size = u.mini_font_size;
            t.surrounding_lines = u.surrounding_lines;
            t.duet_colors = u.duet_colors;
            t.bg_vocals = u.bg_vocals;
            t.text_align = u.text_align;
        }
        2 => {
            let (t, u) = (&mut s.typography, &d.typography);
            t.font_family = u.font_family.clone();
            t.font_size = u.font_size;
            t.font_weight = u.font_weight;
            t.line_spacing = u.line_spacing;
            t.text_color = u.text_color;
            t.glow = u.glow;
            t.second_line = u.second_line;
            t.single_line = u.single_line;
            s.lyrics.translation_language = d.lyrics.translation_language;
        }
        3 => {
            let (t, u) = (&mut s.typography, &d.typography);
            t.line_motion = u.line_motion;
            t.word_animation = u.word_animation;
            t.word_by_word = u.word_by_word;
            t.reduced_motion = u.reduced_motion;
            t.estimate_words = u.estimate_words;
        }
        4 => {
            s.lyrics.global_offset_ms = d.lyrics.global_offset_ms;
            s.music_when_missing = d.music_when_missing;
        }
        5 => {
            s.lyrics.providers = d.lyrics.providers;
            s.lyrics.quality_target = d.lyrics.quality_target;
        }
        6 => {
            let (b, defaults) = (&mut s.behavior, d.behavior);
            b.mode = defaults.mode;
            b.fullscreen_rule = defaults.fullscreen_rule;
            b.pause_retract_to_hidden = defaults.pause_retract_to_hidden;
            b.song_peek_sec = defaults.song_peek_sec;
            b.drag_suppression = defaults.drag_suppression;
            b.monitor_id = defaults.monitor_id;
        }
        7 => {
            let (a, b) = (&mut s.appearance, &d.appearance);
            a.pill_width = b.pill_width;
            a.pill_height = b.pill_height;
            a.pill_radius = b.pill_radius;
            a.cover_art_size = b.cover_art_size;
            a.fps_cap = b.fps_cap;
            let (x, y) = (&mut s.behavior, &d.behavior);
            x.dodge_zone_px = y.dodge_zone_px;
            x.edge_trigger_px = y.edge_trigger_px;
            x.dwell_open_ms = y.dwell_open_ms;
            x.leave_retract_ms = y.leave_retract_ms;
            x.return_delay_ms = y.return_delay_ms;
            x.pause_retract_sec = y.pause_retract_sec;
            s.lyrics.bridge_port = d.lyrics.bridge_port;
        }
        _ => {
            s.system.preferred_players = d.system.preferred_players;
            s.system.wasapi_sensitivity = d.system.wasapi_sensitivity;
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
        group(ui, "Island shape", |ui| {
            shapes(ui, &mut self.settings.appearance.attached);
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
        });
        group(ui, "Colors", |ui| {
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
            ui.horizontal(|ui| {
                ui.label("Accent color");
                if ui.button("Use the album color").clicked() {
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
            });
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
            grid(ui, 4, modes.len(), |ui, i, w| {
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
            switch(
                ui,
                &mut a.low_power,
                "Save power (15 fps, still background)",
            );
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

    fn layout_page(&mut self, ui: &mut Ui) {
        group(ui, "Full screen layout", |ui| {
            const ORDER: [(u8, &str, &str); 7] = [
                (0, "Split", "Cover left"),
                (1, "Mirrored", "Cover right"),
                (2, "Poster", "Full bleed art"),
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
        group(ui, "Stage and mini player", |ui| {
            let t = &mut self.settings.typography;
            ui.weak("These only change the full screen stage and the mini player. The island stays centered.");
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
            slider(ui, "Fullscreen text size", &mut t.stage_font_size, 24..=104);
            slider(ui, "Line spacing", &mut t.stage_gap_em, 0.1..=1.5);
            slider(ui, "Mini text size (px)", &mut t.mini_font_size, 14..=32);
            switch(ui, &mut t.surrounding_lines, "Show nearby lines");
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
            ui.horizontal(|ui| {
                ui.label("Other fonts");
                ui.add(
                    egui::TextEdit::singleline(&mut self.font_filter)
                        .hint_text("Type to filter")
                        .desired_width(130.),
                );
            });
            egui::ComboBox::from_id_salt("font_family")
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
            ui.weak(format!(
                "Windows font: {}",
                sirenuse_win::fonts::resolved_family(&t.font_family, &self.fonts)
            ));
        });
        group(ui, "Size and style", |ui| {
            let t = &mut self.settings.typography;
            slider(ui, "Island text size (px)", &mut t.font_size, 8.0..=72.0);
            slider(ui, "Line spacing", &mut t.line_spacing, 0.8..=1.5);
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
                "Glow on the word being sung",
                &mut t.glow,
                &[(0, "Off"), (1, "Soft"), (2, "Radiant")],
            );
            choice(
                ui,
                "Long lyrics on the island",
                &mut t.single_line,
                &[(false, "Wrap to a second line"), (true, "Keep one line")],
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
        group(ui, "Lyrics and timing", |ui| self.lyrics(ui));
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
        group(ui, "Island controls", |ui| {
            let b = &mut self.settings.behavior;
            choice(
                ui,
                "Open controls",
                &mut b.mode,
                &[
                    (BehaviorMode::InvertedSmart, "Auto dodge tabs"),
                    (BehaviorMode::Classic, "Click or hover"),
                ],
            );
            ui.weak(match b.mode {
                BehaviorMode::InvertedSmart => {
                    "Move toward your tabs to hide the island. Hold at the top edge to open it."
                }
                BehaviorMode::Classic => {
                    "Point at the island or click it to open playback controls."
                }
            });
            ui.separator();
            choice(
                ui,
                "In fullscreen",
                &mut b.fullscreen_rule,
                &[
                    (FullscreenRule::Hide, "Hide"),
                    (FullscreenRule::ThinLip, "Thin strip"),
                    (FullscreenRule::DimClickThrough, "Dim, ignore clicks"),
                ],
            );
            switch(ui, &mut b.pause_retract_to_hidden, "Hide when paused");
            slider(ui, "Song preview (seconds)", &mut b.song_peek_sec, 0..=30);
            switch(ui, &mut b.drag_suppression, "Stay closed while dragging");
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
                ui.weak("Hotkey status is unavailable while Sirenuse is offline");
            }
        });
    }

    fn page_body(&mut self, ui: &mut Ui, page: usize) {
        match page {
            0 => self.look_page(ui),
            1 => self.layout_page(ui),
            2 => self.text_page(ui),
            3 => self.motion_page(ui),
            4 => self.lyrics_page(ui),
            5 => group(ui, "Lyric sources", |ui| self.sources(ui)),
            6 => self.island_page(ui),
            7 => self.advanced(ui),
            _ => group(ui, "Windows and playback", |ui| self.system(ui)),
        }
    }

    pub(crate) fn show_panels(&mut self, ctx: &egui::Context) {
        let p = Palette::new(ctx.style().visuals.dark_mode);
        egui::SidePanel::left("navigation")
            .exact_width(86.)
            .resizable(false)
            .frame(egui::Frame::new().fill(p.surface).inner_margin(6))
            .show(ctx, |ui| {
                ui.spacing_mut().item_spacing.y = 4.;
                for (i, page) in PAGES.iter().enumerate() {
                    if nav(
                        ui,
                        i,
                        page.0,
                        self.tab == i && self.search.trim().is_empty(),
                    ) {
                        self.tab = i;
                        self.search.clear();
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
                    && !matches!(self.tab, 0 | 2 | 3)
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
                let mut reset = false;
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
                            reset = reset_button(ui);
                        }
                    });
                });
                if reset {
                    reset_page(&mut self.settings, self.tab);
                    if self.tab == 8 {
                        self.players.clear();
                    }
                    self.note.clear();
                }
                ui.add(
                    egui::TextEdit::singleline(&mut self.search)
                        .hint_text("Search settings")
                        .desired_width(f32::INFINITY)
                        .margin(egui::vec2(10., 7.)),
                );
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
                                if ui
                                    .add_sized(
                                        [ui.available_width(), 34.],
                                        egui::Button::new(format!(
                                            "{label}   in {}",
                                            PAGES[page].1
                                        ))
                                        .corner_radius(9.),
                                    )
                                    .clicked()
                                {
                                    self.tab = page;
                                    self.search.clear();
                                }
                            }
                            return;
                        }
                        if matches!(self.tab, 0 | 2 | 3) {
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
                        self.page_body(ui, self.tab);
                        ui.add_space(24.);
                    });
            });
    }
}
