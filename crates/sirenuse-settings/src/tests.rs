use super::*;

#[test]
fn palette_matches_reference() {
    let dark = Palette::new(true);
    let light = Palette::new(false);
    assert_eq!(dark.canvas, egui::Color32::from_gray(29));
    assert_eq!(dark.surface, egui::Color32::from_gray(21));
    assert_eq!(dark.selection, egui::Color32::from_gray(48));
    assert_eq!(light.canvas, egui::Color32::from_gray(244));
    assert_eq!(light.surface, egui::Color32::WHITE);
    assert_eq!(light.selection, egui::Color32::from_gray(222));
    let visuals = dark.visuals();
    assert_eq!(visuals.selection.bg_fill, dark.selection);
    assert_eq!(visuals.window_corner_radius, egui::CornerRadius::same(10));
}

#[test]
fn windows_theme_defaults_safely() {
    assert!(dark_from_registry_value(None));
    assert!(dark_from_registry_value(Some(0)));
    assert!(!dark_from_registry_value(Some(1)));
    assert!(dark_from_registry_value(Some(99)));
    let _ = system_is_dark();
}

#[test]
fn diff_contains_only_changed_leaves() {
    let before = Settings::default();
    let mut after = before.clone();
    after.appearance.opacity = 0.5;
    assert_eq!(settings_diff(&before, &before), serde_json::json!({}));
    assert_eq!(
        settings_diff(&before, &after),
        serde_json::json!({"appearance":{"opacity":0.5}})
    );
    after.lyrics.providers.swap(0, 5);
    assert!(settings_diff(&before, &after)["lyrics"]["providers"].is_array());
}

#[test]
fn debounce_batches_and_flushes_at_eighty_ms() {
    let start = Instant::now();
    let mut pending = Pending::default();
    assert!(!pending.due(start));
    pending.edit(start);
    pending.edit(start + Duration::from_millis(60));
    assert!(!pending.due(start + Duration::from_millis(79)));
    assert!(pending.due(start + Duration::from_millis(80)));
    pending.0 = None;
    assert!(!pending.due(start + Duration::from_secs(1)));
}

#[test]
fn reorder_stays_in_bounds() {
    let mut entries = vec![1, 2, 3];
    reorder(&mut entries, 0, -1);
    reorder(&mut entries, 2, 1);
    reorder(&mut entries, 99, -1);
    assert_eq!(entries, [1, 2, 3]);
    reorder(&mut entries, 1, -1);
    assert_eq!(entries, [2, 1, 3]);
}

#[test]
fn player_list_trims_deduplicates_and_skips_empty() {
    assert_eq!(
        parse_players(" Spotify , ,spotify, YouTube "),
        ["Spotify", "YouTube"]
    );
    assert!(parse_players(" , ").is_empty());
}

#[test]
fn queued_patches_keep_all_edits_and_latest_value() {
    let mut patch =
        serde_json::json!({"appearance":{"opacity":0.4},"behavior":{"edge_trigger_px":3}});
    merge_patch(
        &mut patch,
        serde_json::json!({"appearance":{"opacity":0.8,"pill_width":600}}),
    );
    assert_eq!(
        patch,
        serde_json::json!({"appearance":{"opacity":0.8,"pill_width":600},"behavior":{"edge_trigger_px":3}})
    );
}

#[test]
fn zero_offset_has_no_plus_sign() {
    assert_eq!(format_offset(0), "0 ms");
    assert_eq!(format_offset(100), "+100 ms");
    assert_eq!(format_offset(-100), "-100 ms");
}

fn test_app() -> SettingsApp {
    let now = Instant::now();
    let settings = Settings::default();
    SettingsApp {
        saved: settings.clone(),
        settings,
        status: None,
        fallback_fonts: [false; 3],
        monitors: Vec::new(),
        pending: Pending::default(),
        offline_patch: serde_json::json!({}),
        online: false,
        note: String::new(),
        tab: PAGE_ISLAND,
        search: String::new(),
        custom_player_input: String::new(),
        open_apps: Vec::new(),
        open_apps_loaded: false,
        system_dark: true,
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
    }
}

#[test]
fn sidebar_and_settings_fit_both_themes() {
    let ctx = egui::Context::default();
    let mut app = test_app();
    app.online = true;
    app.status = Some(DaemonStatus {
        media_sources: vec![
            sirenuse_core::ipc::MediaSourceInfo {
                app_id: "Spotify.exe".into(),
                display_name: "Spotify".into(),
                title: "Tim Em".into(),
                artist: "Hngle".into(),
                status: sirenuse_core::model::PlaybackStatus::Playing,
                is_browser: false,
                allowed: true,
                active: true,
                pinned: false,
            },
            sirenuse_core::ipc::MediaSourceInfo {
                app_id: "chrome.exe".into(),
                display_name: "Chrome".into(),
                title: "Long live stream title that truncates cleanly".into(),
                artist: "Channel".into(),
                status: sirenuse_core::model::PlaybackStatus::Playing,
                is_browser: true,
                allowed: false,
                active: false,
                pinned: false,
            },
        ],
        pinned_source: None,
        lyrics_source: Some("paxsenix".into()),
        lyrics_sync: "word".into(),
        lyrics_line_count: 55,
        active_line_text: Some("A current lyric line in the status panel".into()),
        hotkey_status: Default::default(),
        update: Default::default(),
        click_through: true,
        mode: BehaviorMode::default(),
        fps_cap: 30,
        duration_ms: 180000,
        lyrics_status: "loaded".into(),
        pid: 1,
        version: "0.1.0".into(),
        track: Some(sirenuse_core::model::Track {
            title: "Tim Em (feat. Bao Anh)".into(),
            artist: "Hngle".into(),
            ..Default::default()
        }),
        playback: sirenuse_core::model::PlaybackStatus::Playing,
        position_ms: 1000,
        island: sirenuse_core::smart_policy::IslandState::LyricsPill,
        lyrics_provider: Some("paxsenix".into()),
        offset_ms: 0,
    });

    for dark in [true, false] {
        app.settings.appearance.theme = if dark {
            ThemeMode::Dark
        } else {
            ThemeMode::Light
        };
        app.apply_theme(&ctx);
        for (tab, title) in [
            "Island",
            "Mini player",
            "Full screen",
            "Styles",
            "Text",
            "Effects",
            "Lyrics",
            "Lyric sources",
            "General",
            "Advanced",
            "Shortcuts",
        ]
        .iter()
        .enumerate()
        {
            app.tab = tab;
            for height in [480., 660., 1800.] {
                for _ in 0..2 {
                    let out = ctx.run(
                        egui::RawInput {
                            screen_rect: Some(egui::Rect::from_min_size(
                                egui::Pos2::ZERO,
                                egui::vec2(680., height),
                            )),
                            ..Default::default()
                        },
                        |ctx| app.show_panels(ctx),
                    );
                    let mut found = false;
                    for clipped in out.shapes {
                        if let egui::Shape::Text(text) = clipped.shape {
                            let label = text.galley.text();
                            found |= label == *title && text.pos.x > 80.;
                            // A moving mask intentionally reveals each word of the live samples.
                            if clipped.clip_rect.height() <= 152.
                                && matches!(
                                    label,
                                    "Let"
                                        | "the"
                                        | "music"
                                        | "play"
                                        | "Hold"
                                        | "silence"
                                        | "in"
                                        | "dark"
                                        | "carry"
                                        | "on"
                                        | "through"
                                        | "every"
                                        | "quiet"
                                        | "night"
                                        | "Every"
                                        | "chorus"
                                        | "finds"
                                        | "a"
                                        | "spark"
                                        | "Until"
                                        | "morning"
                                        | "light"
                                        | "is"
                                        | "drawn"
                                )
                            {
                                continue;
                            }
                            assert!(
                                text.pos.x + text.galley.size().x
                                    <= clipped.clip_rect.right() + 1.0,
                                "{title} overflows: {label}"
                            );
                        }
                    }
                    assert!(found, "missing {title}");
                }
            }
        }
    }

    app.tab = PAGE_ADVANCED;
    let mut visible = false;
    for _ in 0..12 {
        let out = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(680., 480.),
                )),
                events: vec![
                    egui::Event::PointerMoved(egui::pos2(350., 300.)),
                    egui::Event::MouseWheel {
                        unit: egui::MouseWheelUnit::Point,
                        delta: egui::vec2(0., -180.),
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
                ..Default::default()
            },
            |ctx| app.show_panels(ctx),
        );
        for clipped in out.shapes {
            if let egui::Shape::Text(text) = clipped.shape {
                if text.galley.text() == "Browser bridge port" {
                    visible = clipped
                        .clip_rect
                        .contains_rect(egui::Rect::from_min_size(text.pos, text.galley.size()));
                }
            }
        }
    }
    assert!(
        visible,
        "scrolling must reveal the complete bridge port row"
    );
}

#[test]
fn shape_and_language_patch_preserves_other_settings() {
    let before = Settings::default();
    let mut edited = before.clone();
    edited.appearance.attached = !before.appearance.attached;
    edited.lyrics.translation_language = if before.lyrics.translation_language == "vi" {
        "en"
    } else {
        "vi"
    }
    .into();
    assert_eq!(
        settings_diff(&before, &edited),
        serde_json::json!({
            "appearance":{"attached":edited.appearance.attached},
            "lyrics":{"translation_language":edited.lyrics.translation_language}
        })
    );
}

#[test]
fn search_finds_settings_across_pages() {
    assert!(pages::search_hits("  ").is_empty());
    assert!(pages::search_hits("refresh").contains(&(PAGE_LYRICS, "Refresh lyrics")));
    assert!(pages::search_hits("missing").contains(&(PAGE_LYRICS, "When lyrics are missing")));
    assert!(pages::search_hits("singer").iter().any(|h| h.0 == PAGE_FULLSCREEN));
    assert!(pages::search_hits("mini").iter().any(|h| h.0 == PAGE_MINI));
    assert!(pages::search_hits("zzzz").is_empty());
}

#[test]
fn page_reset_only_touches_its_own_page() {
    let mut s = Settings::default();
    s.typography.font_size = 40.;
    s.typography.line_motion = 3;
    s.music_when_missing = true;
    s.appearance.opacity = 0.3;
    s.mini.artwork_style = MiniArtworkStyle::Vinyl;
    pages::reset_page(&mut s, PAGE_EFFECTS);
    assert_eq!(
        s.typography.line_motion,
        Settings::default().typography.line_motion
    );
    assert_eq!(s.typography.font_size, 40.);
    assert!(s.music_when_missing);
    assert_eq!(s.appearance.opacity, 0.3);
    assert_eq!(s.mini.artwork_style, MiniArtworkStyle::Vinyl);
    pages::reset_page(&mut s, PAGE_LYRICS);
    assert!(!s.music_when_missing);
    pages::reset_page(&mut s, PAGE_MINI);
    assert_eq!(s.mini, MiniPlayerSettings::default());
    s.system.disabled_curated_players.clear();
    s.system.ignore_browsers = false;
    pages::reset_page(&mut s, PAGE_GENERAL);
    assert_eq!(
        s.system.disabled_curated_players,
        vec!["windows_media_player".to_string(), "vlc".to_string()]
    );
    assert!(s.system.ignore_browsers);
}

#[test]
fn mic_and_camera_switches_are_hidden() {
    let ctx = egui::Context::default();
    let mut app = test_app();
    app.tab = PAGE_GENERAL;
    let out = ctx.run(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(680., 1800.),
            )),
            ..Default::default()
        },
        |ctx| app.show_panels(ctx),
    );
    for clipped in out.shapes {
        if let egui::Shape::Text(text) = clipped.shape {
            let label = text.galley.text();
            assert!(
                !label.contains("microphone") && !label.contains("camera"),
                "{label}"
            );
        }
    }
}

#[test]
fn text_page_removes_dead_font_dropdown() {
    let ctx = egui::Context::default();
    let mut app = test_app();
    app.tab = PAGE_TEXT;
    let out = ctx.run(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(680., 1800.),
            )),
            ..Default::default()
        },
        |ctx| app.show_panels(ctx),
    );
    for clipped in out.shapes {
        if let egui::Shape::Text(text) = clipped.shape {
            let label = text.galley.text();
            assert!(
                !label.contains("Other fonts")
                    && !label.contains("Type to filter")
                    && !label.starts_with("Using "),
                "dead font dropdown text still present: {label}"
            );
        }
    }
}

#[test]
fn effects_page_uses_multiline_motion_preview_not_island_sample() {
    let ctx = egui::Context::default();
    let mut app = test_app();
    app.tab = PAGE_EFFECTS;
    let out = ctx.run(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(680., 1800.),
            )),
            ..Default::default()
        },
        |ctx| app.show_panels(ctx),
    );
    let mut labels = Vec::new();
    for clipped in out.shapes {
        if let egui::Shape::Text(text) = clipped.shape {
            labels.push(text.galley.text().to_owned());
        }
    }
    assert!(
        labels.iter().any(|l| l.contains("Slide") && l.contains("Fill")),
        "missing motion preview caption"
    );
    assert!(
        !labels.iter().any(|l| l.contains("Preview on island")),
        "effects page should not show island preview button"
    );
}

#[test]
fn shortcuts_page_reset_and_search() {
    assert!(pages::search_hits("shortcut").iter().any(|h| h.0 == PAGE_SHORTCUTS));
    assert!(pages::search_hits("rebind").iter().any(|h| h.0 == PAGE_SHORTCUTS));
    let mut s = Settings::default();
    s.behavior.hotkeys.enabled = true;
    s.behavior.hotkeys.toggle_controls = "Ctrl+Shift+I".into();
    s.behavior.hotkeys.move_island = "Ctrl+Shift".into();
    s.behavior.hotkeys.play_pause = "K".into();
    pages::reset_page(&mut s, PAGE_SHORTCUTS);
    assert_eq!(s.behavior.hotkeys, Hotkeys::default());
}

#[test]
fn ignore_browsers_search_and_reset() {
    assert!(pages::search_hits("browser").iter().any(|h| h.0 == PAGE_GENERAL));
    assert!(pages::search_hits("youtube").iter().any(|h| h.0 == PAGE_GENERAL));
    assert!(pages::search_hits("active").iter().any(|h| h.0 == PAGE_GENERAL));
    assert!(pages::search_hits("curated").iter().any(|h| h.0 == PAGE_GENERAL));
    assert!(pages::search_hits("windows").iter().any(|h| h.0 == PAGE_GENERAL));
    let mut s = Settings::default();
    s.system.ignore_browsers = false;
    s.system.player_filter_mode = PlayerFilterMode::All;
    s.system.disabled_curated_players = vec!["spotify".into()];
    s.system.preferred_players = vec!["Custom.exe".into()];
    pages::reset_page(&mut s, PAGE_GENERAL);
    assert!(s.system.ignore_browsers);
    assert_eq!(s.system.player_filter_mode, PlayerFilterMode::Curated);
    assert_eq!(
        s.system.disabled_curated_players,
        vec!["windows_media_player".to_string(), "vlc".to_string()]
    );
    assert!(s.system.preferred_players.is_empty());
}

#[test]
fn allow_app_handles_curated_single_browser_and_legacy_all_mode() {
    use sirenuse_core::players::PlayerFilter;

    // (a) Re-enables a disabled curated app in Curated mode.
    let mut sys = SystemSettings::default();
    sys.disabled_curated_players = vec!["spotify".into()];
    allow_app_in_settings(&mut sys, "SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify");
    assert!(sys.disabled_curated_players.is_empty());
    assert!(PlayerFilter::from_system(&sys).allows("Spotify.exe"));

    // (b) Allows a single browser in Curated mode without turning on all browsers.
    let mut sys = SystemSettings::default();
    allow_app_in_settings(&mut sys, "chrome.exe");
    assert!(sys.ignore_browsers);
    let filter = PlayerFilter::from_system(&sys);
    assert!(filter.allows("chrome.exe"));
    assert!(!filter.allows("firefox.exe"));

    // (c) Adds a curated app to preferred_players in legacy All mode instead of no-op.
    let mut sys = SystemSettings {
        player_filter_mode: PlayerFilterMode::All,
        preferred_players: vec!["Spotify".into()],
        ignore_browsers: true,
        ..Default::default()
    };
    allow_app_in_settings(&mut sys, "MusicBee.exe");
    assert!(sys.preferred_players.iter().any(|p| p == "MusicBee.exe"));
    assert!(PlayerFilter::from_system(&sys).allows("MusicBee.exe"));
}

#[test]
fn update_search_finds_general_page() {
    assert!(
        pages::search_hits("update")
            .iter()
            .any(|&(page, label)| page == PAGE_GENERAL && label == "Check for updates")
    );
}

#[test]
fn reset_general_restores_check_for_updates() {
    let mut s = Settings::default();
    s.system.check_for_updates = false;
    pages::reset_page(&mut s, PAGE_GENERAL);
    assert!(s.system.check_for_updates);
}

#[test]
fn has_available_update_visibility_rules() {
    let mut app = test_app();
    let set = |app: &mut SettingsApp, phase: UpdatePhase, latest: Option<&str>| {
        app.status = Some(DaemonStatus {
            media_sources: Vec::new(),
            pinned_source: None,
            lyrics_source: None,
            lyrics_sync: "none".into(),
            lyrics_line_count: 0,
            active_line_text: None,
            hotkey_status: Default::default(),
            update: sirenuse_core::ipc::UpdateStatus {
                phase,
                current_version: "0.1.1".into(),
                latest_version: latest.map(str::to_owned),
                ..Default::default()
            },
            click_through: true,
            mode: BehaviorMode::default(),
            fps_cap: 30,
            duration_ms: 0,
            lyrics_status: "idle".into(),
            pid: 1,
            version: "0.1.1".into(),
            track: None,
            playback: sirenuse_core::model::PlaybackStatus::Stopped,
            position_ms: 0,
            island: sirenuse_core::smart_policy::IslandState::Hidden,
            lyrics_provider: None,
            offset_ms: 0,
        });
    };
    for phase in [UpdatePhase::Idle, UpdatePhase::Checking, UpdatePhase::UpToDate] {
        set(&mut app, phase, Some("0.2.0"));
        assert!(!app.has_available_update());
    }
    set(&mut app, UpdatePhase::Error, None);
    assert!(!app.has_available_update());
    for phase in [
        UpdatePhase::Available,
        UpdatePhase::Updating,
        UpdatePhase::Restarting,
        UpdatePhase::Error,
    ] {
        set(&mut app, phase, Some("0.2.0"));
        assert!(app.has_available_update());
    }
}

#[test]
fn island_reset_resets_island_settings_and_keeps_shortcuts() {
    let mut s = Settings::default();
    s.behavior.dwell_open_ms = 1219;
    s.appearance.pill_width = 640;
    s.typography.island_classic_slide = true;
    s.system.wasapi_sensitivity = 2.5;
    s.behavior.hotkeys.toggle_controls = "Alt+J".into();
    s.behavior.song_peek_sec = 26;
    pages::reset_page(&mut s, PAGE_ISLAND);
    assert_eq!(
        s.behavior.dwell_open_ms,
        Settings::default().behavior.dwell_open_ms
    );
    assert_eq!(
        s.appearance.pill_width,
        Settings::default().appearance.pill_width
    );
    assert!(!s.typography.island_classic_slide);
    assert_eq!(
        s.system.wasapi_sensitivity,
        Settings::default().system.wasapi_sensitivity
    );
    assert_eq!(s.behavior.hotkeys.toggle_controls, "Alt+J");
    assert_eq!(
        s.behavior.song_peek_sec,
        Settings::default().behavior.song_peek_sec
    );
}

#[test]
fn player_specific_settings_live_on_their_own_tabs_with_previews() {
    assert!(pages::search_hits("classic slide").iter().all(|h| h.0 == PAGE_ISLAND));
    assert!(pages::search_hits("pill width").iter().all(|h| h.0 == PAGE_ISLAND));
    assert!(pages::search_hits("dwell").iter().all(|h| h.0 == PAGE_ISLAND));
    assert!(pages::search_hits("wasapi").iter().all(|h| h.0 == PAGE_ISLAND));
    assert!(pages::search_hits("save power").iter().all(|h| h.0 == PAGE_ADVANCED));
    assert!(pages::search_hits("gap between lines").iter().all(|h| h.0 == PAGE_FULLSCREEN));

    let ctx = egui::Context::default();
    let collect_labels = |tab: usize| -> Vec<String> {
        let mut app = test_app();
        app.tab = tab;
        let out = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(710., 740.),
                )),
                ..Default::default()
            },
            |ctx| app.show_panels(ctx),
        );
        out.shapes
            .into_iter()
            .filter_map(|s| match s.shape {
                egui::Shape::Text(t) => Some(t.galley.text().to_owned()),
                _ => None,
            })
            .collect()
    };

    let fs_labels = collect_labels(PAGE_FULLSCREEN);
    assert!(
        fs_labels.iter().any(|l| l.contains("Poster") && l.contains("56 px") && l.contains("gap")),
        "full screen tab should render its live stage preview"
    );

    let text_labels = collect_labels(PAGE_TEXT);
    assert!(
        text_labels.iter().any(|l| l.contains("spacing") && l.contains("glow")),
        "text tab should render typography preview"
    );
    assert!(
        !text_labels.iter().any(|l| l.contains("Preview on island")),
        "text tab should not show island preview button"
    );

    let style_labels = collect_labels(PAGE_STYLES);
    assert!(
        style_labels.iter().any(|l| l.contains("Blur") && l.contains("Darkening")),
        "styles tab should render backdrop preview"
    );
    assert!(
        !style_labels.iter().any(|l| l.contains("Preview on island")),
        "styles tab should not show island preview button"
    );

    let mini_labels = collect_labels(PAGE_MINI);
    assert!(mini_labels.iter().any(|l| l == "Pinned"), "mini preview should label always-on-top");
    assert!(
        mini_labels.iter().any(|l| l == "Artwork") && mini_labels.iter().any(|l| l == "Lyrics"),
        "mini preview should offer Artwork/Lyrics preview toggle"
    );
}
