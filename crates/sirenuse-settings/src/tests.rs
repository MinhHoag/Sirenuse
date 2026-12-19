use super::*;

#[test]
fn palette_matches_reference() {
    let dark = Palette::new(true);
    let light = Palette::new(false);
    assert_eq!(dark.canvas, egui::Color32::from_gray(29));
    assert_eq!(dark.surface, egui::Color32::BLACK);
    assert_eq!(dark.selection, egui::Color32::from_gray(48));
    assert_eq!(light.canvas, egui::Color32::from_gray(226));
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

#[test]
fn lyrics_panel_fits_default_window_and_scrolls_when_shorter() {
    let ctx = egui::Context::default();
    let now = Instant::now();
    let settings = Settings::default();
    let mut app = SettingsApp {
        saved: settings.clone(),
        settings,
        status: None,
        fonts: Vec::new(),
        monitors: Vec::new(),
        pending: Pending::default(),
        offline_patch: serde_json::json!({}),
        online: false,
        note: String::new(),
        tab: 3,
        players: String::new(),
        font_filter: String::new(),
        system_dark: true,
        applied_dark: None,
        next_poll: now,
        preview_until: now,
        confirm_reset: false,
        confirm_offsets: false,
    };
    app.status = Some(DaemonStatus {
        lyrics_source: Some("paxsenix".into()),
        lyrics_sync: "word".into(),
        lyrics_line_count: 55,
        active_line_text: Some("A current lyric line in the status panel".into()),
        hotkey_status: Default::default(),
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
    app.apply_theme(&ctx);
    for height in [660., 480.] {
        let mut labels = Vec::new();
        for _ in 0..3 {
            let output = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(680., height),
                    )),
                    ..Default::default()
                },
                |ctx| app.show_panels(ctx),
            );
            labels.clear();
            for clipped in output.shapes {
                if let egui::Shape::Text(text) = clipped.shape {
                    labels.push((text.galley.text().to_owned(), text.pos, clipped.clip_rect));
                }
            }
        }
        let system = labels.iter().find(|(text, _, _)| text == "System").unwrap();
        let first = labels
            .iter()
            .find(|(text, _, _)| text == "Smart & Behavior")
            .unwrap();
        assert!(
            (system.1.y - first.1.y).abs() < 1.,
            "tabs must share one row"
        );
        let saved = labels.iter().find(|(text, _, _)| text == "Saved").unwrap();
        let provider = labels
            .iter()
            .find(|(text, _, _)| text == "paxsenix")
            .unwrap();
        assert!(
            provider.2.bottom() < saved.1.y,
            "scroll clip must end above status"
        );
        if height == 660. {
            for label in [
                "lrclib",
                "Quality target",
                "Global offset (ms)",
                "Current track offset: 0 ms",
                "-100 ms",
                "+100 ms",
                "Reset track offset",
                "Import Local .lrc / .ttml",
                "Clear All Track Offsets",
                "Browser bridge port",
            ] {
                let (_, pos, clip) = labels
                    .iter()
                    .find(|(text, _, _)| text == label)
                    .unwrap_or_else(|| panic!("missing {label}: {labels:?}"));
                assert!(
                    clip.contains(*pos),
                    "{label} is clipped at {pos:?}, clip {clip:?}"
                );
                assert!(pos.y + 16. < clip.bottom(), "{label} bottom is clipped");
            }
        }
    }
}
