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
