use sirenuse_core::{model::Track, settings::Settings};
use sirenuse_lyrics::{LyricsEngine, ResolveEvent};

#[tokio::test]
#[ignore = "Contacts public lyrics providers using the default resolver"]
async fn reference_recordings_resolve_with_default_settings() {
    let dir = std::env::temp_dir().join(format!("sirenuse-reference-{}", std::process::id()));
    let engine = LyricsEngine::with_data_dir(dir.clone()).unwrap();
    for (artist, title, album, duration_ms, quality) in [
        ("RPT MCK", "IDK", "HVL", 196000, 2),
        (
            "MIN",
            "chẳng phải tình đầu sao đau đến thế",
            "Dear Min",
            283333,
            3,
        ),
    ] {
        let track = Track {
            title: title.into(),
            artist: artist.into(),
            album: album.into(),
            duration_ms,
            ..Default::default()
        };
        let mut stream = engine.resolve_stream(track, &Settings::default());
        let mut rank = 0;
        while let Some(event) = stream.recv().await {
            match event {
                ResolveEvent::Lyrics(lyrics) => {
                    assert!(lyrics.quality() >= rank);
                    rank = lyrics.quality();
                    println!(
                        "{artist}: {:?} via {} ({} lines, {} words)",
                        lyrics.sync,
                        lyrics.source.unwrap().provider,
                        lyrics.lines.iter().filter(|l| !l.gap).count(),
                        lyrics.lines.iter().map(|l| l.words.len()).sum::<usize>()
                    );
                }
                ResolveEvent::Complete { not_found, .. } => {
                    assert!(!not_found);
                    break;
                }
                ResolveEvent::Cancelled => panic!("unexpected cancellation"),
            }
        }
        assert!(rank >= quality);
    }
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
#[ignore = "Contacts public lyrics providers for reported short-duration Spotify tracks"]
async fn spotify_short_duration_tracks_resolve_with_default_settings() {
    let dir = std::env::temp_dir().join(format!("sirenuse-spotify-short-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let engine = LyricsEngine::with_data_dir(dir.clone()).unwrap();
    for (artist, title, album, duration_ms) in [
        ("raph", "summer", "summer", 122484),
        ("Jesse Barrera", "Ambulance", "Gentle Noise", 138821),
        ("JUNNY", "TASTE", "dopamine", 127960),
    ] {
        let track = Track {
            title: title.into(),
            artist: artist.into(),
            album: album.into(),
            duration_ms,
            source_app: "SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify".into(),
        };
        let mut stream = engine.resolve_stream(track, &Settings::default());
        let mut rank = 0;
        let mut not_found = true;
        let mut errors = Vec::new();
        while let Some(event) = stream.recv().await {
            match event {
                ResolveEvent::Lyrics(lyrics) => {
                    assert!(lyrics.quality() >= rank);
                    rank = lyrics.quality();
                    let last_provider = lyrics.source.unwrap().provider;
                    println!(
                        "{artist} - {title}: {:?} via {last_provider} ({} lines, {} words)",
                        lyrics.sync,
                        lyrics.lines.iter().filter(|l| !l.gap).count(),
                        lyrics.lines.iter().map(|l| l.words.len()).sum::<usize>()
                    );
                }
                ResolveEvent::Complete {
                    not_found: nf,
                    errors: errs,
                } => {
                    not_found = nf;
                    errors = errs;
                    break;
                }
                ResolveEvent::Cancelled => panic!("unexpected cancellation"),
            }
        }
        assert!(
            !not_found && rank > 0,
            "missing lyrics for {artist} - {title} (errors={errors:?})"
        );
    }
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
#[ignore = "Translates two original sample lines using the configured translation service"]
async fn live_vietnamese_second_line() {
    use sirenuse_core::{lrc::parse_lrc, settings::SecondLineMode};
    let dir = std::env::temp_dir().join(format!("sirenuse-translation-{}", std::process::id()));
    let engine = LyricsEngine::with_data_dir(dir.clone()).unwrap();
    let mut lyrics = parse_lrc(
        "[00:00]There is a boat on the water\n[00:04]The sun is rising",
        8000,
    );
    engine
        .apply_second_line(&mut lyrics, SecondLineMode::Translation, "vi")
        .await
        .unwrap();
    for line in &lyrics.lines {
        assert!(
            line.translated
                .as_deref()
                .is_some_and(|text| !text.is_empty() && text != line.text)
        );
    }
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
#[ignore = "Checks the reported Spotify recording against live lyric services"]
async fn hao_2340() {
    let dir = std::env::temp_dir().join(format!("sirenuse-hao-{}", std::process::id()));
    let engine = LyricsEngine::with_data_dir(dir.clone()).unwrap();
    let track = Track {
        title: "23:40".into(),
        album: "23:40".into(),
        artist: "Hào".into(),
        duration_ms: 198906,
        source_app: "SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify".into(),
        ..Default::default()
    };
    let mut stream = engine.resolve_stream(track, &Settings::default());
    let mut found = false;
    while let Some(event) = stream.recv().await {
        match event {
            ResolveEvent::Lyrics(l) => {
                found = !l.lines.is_empty();
                println!(
                    "source {:?}, {} lines",
                    l.source.map(|s| s.provider),
                    l.lines.len()
                );
            }
            ResolveEvent::Complete { errors, .. } => {
                println!("{} provider errors", errors.len());
                break;
            }
            ResolveEvent::Cancelled => panic!("cancelled"),
        }
    }
    drop(engine);
    let _ = std::fs::remove_dir_all(dir);
    assert!(found);
}
