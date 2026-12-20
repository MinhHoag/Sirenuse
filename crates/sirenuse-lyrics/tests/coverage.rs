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
