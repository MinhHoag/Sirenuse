//! Progressive native lyrics resolution. Call `resolve_stream` on track changes.
pub mod cache;
pub mod local;
pub mod providers;
pub mod romanize;
pub mod translate;

use cache::LyricsCache;
pub use local::import_local_lyrics;
use providers::{ProviderResult, Providers};
use sirenuse_core::{
    match_track::name_key,
    model::{Lyrics, Track},
    settings::{QualityTarget, SecondLineMode, Settings},
    store,
};
use std::{
    collections::HashMap,
    future::Future,
    path::PathBuf,
    sync::{Arc, Mutex},
};
use tokio::sync::{mpsc, watch};

#[derive(Debug, Clone)]
pub enum ResolveEvent {
    Lyrics(Lyrics),
    Complete { not_found: bool, errors: Vec<String> },
    Cancelled,
}

#[cfg(test)]
mod tests {
    use super::*;
    use sirenuse_core::{
        lrc::{parse_lrc, parse_plain},
        settings::ProviderEntry,
    };
    use std::sync::atomic::{AtomicUsize, Ordering};
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    fn setup() -> (LyricsEngine, Track, Settings, PathBuf) {
        let dir = std::env::temp_dir().join(format!(
            "sirenuse-engine-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let engine = LyricsEngine::with_data_dir(dir.clone()).unwrap();
        let track = Track {
            title: "Song".into(),
            artist: "Artist".into(),
            duration_ms: 10000,
            ..Track::default()
        };
        let mut settings = Settings::default();
        settings.lyrics.providers = ["a", "b", "c", "d"]
            .map(|id| ProviderEntry {
                id: id.into(),
                enabled: true,
            })
            .to_vec();
        (engine, track, settings, dir)
    }
    #[tokio::test]
    async fn progressive_upgrades_and_dedup() {
        let (engine, track, settings, dir) = setup();
        let calls = Arc::new(AtomicUsize::new(0));
        let count = calls.clone();
        let mut a = engine.resolve_with(track.clone(), &settings, move |id, _| {
            let count = count.clone();
            async move {
                count.fetch_add(1, Ordering::Relaxed);
                tokio::time::sleep(std::time::Duration::from_millis(10)).await;
                Ok(Some(match id.as_str() {
                    "a" => parse_plain("plain"),
                    "b" => parse_lrc("[00:01]line", 10000),
                    "c" => parse_lrc("[00:01]same rank", 10000),
                    _ => parse_lrc("[00:01]<00:01>word <00:02>sync", 10000),
                }))
            }
        });
        let mut b = engine.resolve_with(track, &settings, |_, _| async { panic!("duplicate fetch") });
        let mut ranks = Vec::new();
        while let Some(event) = a.recv().await {
            if let ResolveEvent::Lyrics(l) = event {
                ranks.push(l.quality());
            }
        }
        let mut second = Vec::new();
        while let Some(event) = b.recv().await {
            if let ResolveEvent::Lyrics(l) = event {
                second.push(l.quality());
            }
        }
        assert_eq!(ranks, [1, 2, 3]);
        assert_eq!(second, ranks);
        assert_eq!(calls.load(Ordering::Relaxed), 4);
        std::fs::remove_dir_all(dir).unwrap();
    }
    #[tokio::test]
    async fn negative_cache_and_provider_flags() {
        let (engine, track, mut settings, dir) = setup();
        settings.lyrics.providers.truncate(1);
        let mut stream = engine.resolve_with(track.clone(), &settings, |_, _| async { Ok(None) });
        while stream.recv().await.is_some() {}
        let mut stream = engine.resolve_with(track.clone(), &settings, |_, _| async { panic!("negative cache hit") });
        assert!(matches!(
            stream.recv().await,
            Some(ResolveEvent::Complete { not_found: true, .. })
        ));
        while stream.recv().await.is_some() {}
        settings.lyrics.providers[0].enabled = false;
        let mut stream = engine.resolve_with(track, &settings, |_, _| async { panic!("disabled provider") });
        while stream.recv().await.is_some() {}
        assert_eq!(std::fs::read_dir(dir.join("cache")).unwrap().count(), 1);
        std::fs::remove_dir_all(dir).unwrap();
    }
    #[tokio::test]
    async fn errors_are_not_negative_cached() {
        let (engine, track, mut settings, dir) = setup();
        settings.lyrics.providers.truncate(1);
        let mut stream = engine.resolve_with(track.clone(), &settings, |_, _| async {
            Err(providers::ProviderError {
                message: "offline".into(),
                skipped: false,
            })
        });
        while stream.recv().await.is_some() {}
        assert!(!dir.join("cache").exists());
        let mut stream = engine.resolve_with(track, &settings, |_, _| async { Ok(Some(parse_plain("retry works"))) });
        assert!(matches!(stream.recv().await, Some(ResolveEvent::Lyrics(_))));
        while stream.recv().await.is_some() {}
        std::fs::remove_dir_all(dir).unwrap();
    }
    #[tokio::test]
    async fn cancellation_and_local_precedence() {
        let (engine, track, settings, dir) = setup();
        let mut stale = engine.resolve_with(track.clone(), &settings, |_, _| async {
            tokio::time::sleep(std::time::Duration::from_secs(30)).await;
            Ok(None)
        });
        let mut other = track.clone();
        other.title = "Other".into();
        let mut fresh = engine.resolve_with(other, &settings, |_, _| async { Ok(None) });
        assert!(matches!(stale.recv().await, Some(ResolveEvent::Cancelled)));
        while fresh.recv().await.is_some() {}
        std::fs::create_dir_all(&dir).unwrap();
        let src = dir.join("source.lrc");
        std::fs::write(&src, "[00:01]local").unwrap();
        local::import_into(&dir.join("local-lyrics"), &track.key(), &src).unwrap();
        let mut stream = engine.resolve_with(track, &settings, |_, _| async { panic!("local takes precedence") });
        match stream.recv().await {
            Some(ResolveEvent::Lyrics(l)) => assert!(l.source.unwrap().imported),
            other => panic!("unexpected {other:?}"),
        }
        while stream.recv().await.is_some() {}
        std::fs::remove_dir_all(dir).unwrap();
    }
    #[tokio::test]
    async fn target_stops_early_and_romanization_is_lazy() {
        let (engine, track, mut settings, dir) = setup();
        settings.lyrics.quality_target = QualityTarget::Any;
        let mut stream = engine.resolve_with(track, &settings, |id, _| async move {
            assert_eq!(id, "a");
            Ok(Some(parse_plain("사랑해")))
        });
        let Some(ResolveEvent::Lyrics(mut lyrics)) = stream.recv().await else {
            panic!("lyrics")
        };
        while stream.recv().await.is_some() {}
        assert!(lyrics.lines[0].romanized.is_none());
        engine
            .apply_second_line(&mut lyrics, SecondLineMode::Romanization, "en")
            .await
            .unwrap();
        assert_eq!(lyrics.lines[0].romanized.as_deref(), Some("saranghae"));
        std::fs::remove_dir_all(dir).unwrap();
    }
    #[tokio::test]
    async fn spotify_retry_bypasses_legacy_negative_cache_and_caches_match() {
        let (engine, mut track, mut settings, dir) = setup();
        track.album = "summer".into();
        track.duration_ms = 122484;
        track.source_app = "SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify".into();
        settings.lyrics.providers.truncate(1);

        settings.lyrics.quality_target=QualityTarget::Line;
        // Pre-populate negative cache under legacy pre-fix key (without |spotify-retry-v1).
        let legacy_key = format!(
            "{}|{}|{}|{}",
            name_key(&track),
            track.album,
            track.duration_ms,
            serde_json::to_string(&settings.lyrics).unwrap_or_default()
        );
        lock(&engine.inner.cache).put(legacy_key, None).unwrap();

        let retry_calls = Arc::new(AtomicUsize::new(0));
        let rc = retry_calls.clone();
        let mut stream = engine.resolve_with_retry(
            track.clone(),
            &settings,
            |_, t| async move {
                if t.duration_ms == 132484 {
                    Ok(Some(parse_lrc("[00:01]summer line", 132484)))
                } else {
                    Ok(None)
                }
            },
            move |_| {
                let rc = rc.clone();
                async move {
                    rc.fetch_add(1, Ordering::Relaxed);
                    Ok(Some(132484))
                }
            },
        );
        let Some(ResolveEvent::Lyrics(lyrics)) = stream.recv().await else {
            panic!("expected retried lyrics");
        };
        assert_eq!(lyrics.lines[0].text, "summer line");
        while stream.recv().await.is_some() {}
        assert_eq!(retry_calls.load(Ordering::Relaxed), 1);

        // Second lookup must hit the positive cache without calling fetch or retry.
        let mut cached = engine.resolve_with_retry(
            track,
            &settings,
            |_, _| async { panic!("should hit positive cache") },
            |_| async { panic!("should hit positive cache") },
        );
        assert!(matches!(cached.recv().await, Some(ResolveEvent::Lyrics(_))));
        while cached.recv().await.is_some() {}
        std::fs::remove_dir_all(dir).unwrap();
    }
    #[tokio::test]
    async fn catalog_retry_upgrades_existing_line_lyrics_for_any_player() {
        let (engine, mut track, mut settings, dir) = setup();
        track.album = "23:40".into();
        track.duration_ms = 198906;
        track.source_app = "MusicBee.exe".into();
        settings.lyrics.providers.truncate(1);
        settings.lyrics.quality_target = QualityTarget::Word;
        let calls = Arc::new(AtomicUsize::new(0));
        let seen = calls.clone();
        let mut stream = engine.resolve_with_retry(track, &settings, move |_, t| {
            let seen = seen.clone();
            async move {
                seen.fetch_add(1, Ordering::Relaxed);
                if t.duration_ms == 224000 {
                    Ok(Some(sirenuse_core::lrc::parse_lrc("[00:01]<00:01>word", 224000)))
                } else {
                    Ok(Some(parse_lrc("[00:01]line", 198906)))
                }
            }
        }, |_| async { Ok(Some(224000)) });
        let mut qualities = Vec::new();
        while let Some(event) = stream.recv().await {
            if let ResolveEvent::Lyrics(lyrics) = event { qualities.push(lyrics.quality()); }
        }
        assert_eq!(qualities, vec![2, 3]);
        assert_eq!(calls.load(Ordering::Relaxed), 2);
        std::fs::remove_dir_all(dir).unwrap();
    }
    #[tokio::test]
    async fn spotify_retry_error_is_not_negative_cached() {
        let (engine, mut track, mut settings, dir) = setup();
        track.album = "dopamine".into();
        track.duration_ms = 127960;
        track.source_app = "Spotify.exe".into();
        settings.lyrics.providers.truncate(1);

        let mut stream = engine.resolve_with_retry(
            track.clone(),
            &settings,
            |_, _| async { Ok(None) },
            |_| async {
                Err(providers::ProviderError {
                    message: "itunes backoff".into(),
                    skipped: true,
                })
            },
        );
        while stream.recv().await.is_some() {}
        assert!(!dir.join("cache").exists());
        if dir.exists(){std::fs::remove_dir_all(dir).unwrap();}
    }
}
struct Flight {
    generation: u64,
    last: Option<Lyrics>,
    subscribers: Vec<mpsc::UnboundedSender<ResolveEvent>>,
}
#[derive(Default)]
struct State {
    active: String,
    generation: u64,
    flights: HashMap<String, Flight>,
}
struct Inner {
    dir: PathBuf,
    providers: Arc<Providers>,
    cache: Mutex<LyricsCache>,
    state: Mutex<State>,
    changed: watch::Sender<u64>,
    second_lines: translate::SecondLineCache,
}
#[derive(Clone)]
pub struct LyricsEngine {
    inner: Arc<Inner>,
}
fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

// Only clean display labels for external searches. Local files, the cache and
// the playback clock continue to use the player's original track.
fn lookup_metadata(mut track: Track) -> Track {
    let artist = track.artist.trim();
    if let Some(name) = artist.strip_suffix(" - Topic").filter(|n| !n.trim().is_empty()) {
        track.artist = name.trim().into();
    }
    let title = track.title.trim();
    let lower = title.to_ascii_lowercase();
    for suffix in [" (official audio)", " [official audio]", " (official lyric video)", " (lyrics)", " [lyrics]"] {
        if lower.ends_with(suffix) && title.len() > suffix.len() {
            track.title = title[..title.len() - suffix.len()].trim_end().into();
            break;
        }
    }
    track
}

#[test]
fn video_display_labels_preserve_recording_qualifiers() {
    let clean = lookup_metadata(Track {
        artist: "Artist - Topic".into(),
        title: "Song (Live Remix) [Official Audio]".into(),
        duration_ms: 199000,
        ..Default::default()
    });
    assert_eq!(clean.artist, "Artist");
    assert_eq!(clean.title, "Song (Live Remix)");
    assert_eq!(clean.duration_ms, 199000);
}

fn cache_key(track: &Track, settings: &Settings) -> String {
    let retry_version = "|catalog-retry-v1";
    format!(
        "{}|{}|{}{}|{}",
        name_key(track),
        track.album,
        track.duration_ms,
        retry_version,
        serde_json::to_string(&settings.lyrics).unwrap_or_default()
    )
}

impl LyricsEngine {
    pub fn new() -> Result<Self, reqwest::Error> {
        Self::with_data_dir(store::data_dir())
    }
    pub fn with_data_dir(dir: PathBuf) -> Result<Self, reqwest::Error> {
        let (changed, _) = watch::channel(0);
        Ok(Self {
            inner: Arc::new(Inner {
                providers: Arc::new(Providers::new(&dir)?),
                cache: Mutex::new(LyricsCache::new(dir.join("cache"))),
                second_lines: translate::SecondLineCache::new(dir.join("cache/second-lines"))?,
                dir,
                state: Mutex::default(),
                changed,
            }),
        })
    }
    /// Bypass the current provider cache on an explicit refetch; local overrides still win.
    pub fn invalidate(&self, track: &Track, settings: &Settings) {
        let key = cache_key(track, settings);
        let mut cache = lock(&self.inner.cache);
        cache.remove(&key);
        for old in ["|spotify-retry-v2|", "|spotify-retry-v1|", "|"] {
            cache.remove(&key.replacen("|catalog-retry-v1|", old, 1));
        }
    }
    pub fn cancel(&self) {
        let mut state = lock(&self.inner.state);
        state.active.clear();
        state.generation = state.generation.wrapping_add(1);
        self.inner.changed.send_replace(state.generation);
        for (_, flight) in state.flights.drain() {
            for sub in flight.subscribers {
                let _ = sub.send(ResolveEvent::Cancelled);
            }
        }
    }
    pub fn resolve_stream(&self, track: Track, settings: &Settings) -> mpsc::UnboundedReceiver<ResolveEvent> {
        let providers = self.inner.providers.clone();
        let retry_providers = providers.clone();
        self.resolve_with_retry(
            track,
            settings,
            move |id, track| {
                let providers = providers.clone();
                async move { providers.fetch(&id, &lookup_metadata(track)).await }
            },
            move |track| {
                let retry_providers = retry_providers.clone();
                async move { retry_providers.catalog_retry_duration(&lookup_metadata(track)).await }
            },
        )
    }
    #[cfg(test)]
    fn resolve_with<F, Fut>(&self, track: Track, settings: &Settings, fetch: F) -> mpsc::UnboundedReceiver<ResolveEvent>
    where
        F: Fn(String, Track) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = ProviderResult> + Send,
    {
        self.resolve_with_retry(track, settings, fetch, |_| async { Ok(None) })
    }
    fn resolve_with_retry<F, Fut, R, RFut>(
        &self,
        track: Track,
        settings: &Settings,
        fetch: F,
        catalog_retry: R,
    ) -> mpsc::UnboundedReceiver<ResolveEvent>
    where
        F: Fn(String, Track) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = ProviderResult> + Send,
        R: Fn(Track) -> RFut + Send + Sync + 'static,
        RFut: Future<Output = Result<Option<u64>, providers::ProviderError>> + Send,
    {
        let (sender, receiver) = mpsc::unbounded_channel();
        let identity = format!("{}|{}|{}", name_key(&track), track.album, track.duration_ms);
        let key = cache_key(&track, settings);
        let mut state = lock(&self.inner.state);
        if state.active != identity {
            state.active = identity;
            state.generation = state.generation.wrapping_add(1);
            self.inner.changed.send_replace(state.generation);
            for (_, flight) in state.flights.drain() {
                for sub in flight.subscribers {
                    let _ = sub.send(ResolveEvent::Cancelled);
                }
            }
        }
        if let Some(flight) = state.flights.get_mut(&key) {
            if let Some(last) = &flight.last {
                let _ = sender.send(ResolveEvent::Lyrics(last.clone()));
            }
            flight.subscribers.push(sender);
            return receiver;
        }
        let generation = state.generation;
        state.flights.insert(
            key.clone(),
            Flight {
                generation,
                last: None,
                subscribers: vec![sender],
            },
        );
        let mut changed = self.inner.changed.subscribe();
        drop(state);
        let engine = self.clone();
        let settings = settings.clone();
        tokio::spawn(async move {
            tokio::select! {biased;_=changed.changed()=>{},_=engine.run(&key,generation,track,&settings,fetch,catalog_retry)=>{},}
            let mut state = lock(&engine.inner.state);
            if state.flights.get(&key).is_some_and(|f| f.generation == generation) {
                state.flights.remove(&key);
            }
        });
        receiver
    }
    fn emit(&self, key: &str, generation: u64, event: ResolveEvent) {
        let mut state = lock(&self.inner.state);
        if state.generation != generation {
            return;
        }
        if let Some(flight) = state.flights.get_mut(key) {
            if let ResolveEvent::Lyrics(l) = &event {
                flight.last = Some(l.clone());
            }
            flight.subscribers.retain(|sub| sub.send(event.clone()).is_ok());
        }
    }
    async fn run<F, Fut, R, RFut>(
        &self,
        key: &str,
        generation: u64,
        track: Track,
        settings: &Settings,
        fetch: F,
        catalog_retry: R,
    ) where
        F: Fn(String, Track) -> Fut,
        Fut: Future<Output = ProviderResult>,
        R: Fn(Track) -> RFut,
        RFut: Future<Output = Result<Option<u64>, providers::ProviderError>>,
    {
        if let Some(lyrics) =
            local::load_local_lyrics(&self.inner.dir.join("local-lyrics"), &track.key(), track.duration_ms)
        {
            self.emit(key, generation, ResolveEvent::Lyrics(lyrics));
            self.emit(
                key,
                generation,
                ResolveEvent::Complete {
                    not_found: false,
                    errors: vec![],
                },
            );
            return;
        }
        let target = match settings.lyrics.quality_target {
            QualityTarget::Word => 3,
            QualityTarget::Line => 2,
            QualityTarget::Any => 1,
        };
        let mut best = None;
        let mut rank = 0;
        let mut upgraded = false;
        let cached = {
            let mut cache = lock(&self.inner.cache);
            cache.get(key).or_else(|| {
                ["|spotify-retry-v2|", "|spotify-retry-v1|", "|"].into_iter().find_map(|old| {
                    cache.get(&key.replacen("|catalog-retry-v1|", old, 1))
                        .filter(|entry| entry.lyrics.is_some())
                })
            })
        };
        if let Some(entry) = cached {
            if let Some(lyrics) = entry.lyrics {
                rank = lyrics.quality();
                best = Some(lyrics.clone());
                self.emit(key, generation, ResolveEvent::Lyrics(lyrics));
            } else {
                self.emit(
                    key,
                    generation,
                    ResolveEvent::Complete {
                        not_found: true,
                        errors: vec![],
                    },
                );
                return;
            }
        }
        let mut errors = Vec::new();
        let mut tried = 0;
        if rank < target {
            for provider in settings.lyrics.providers.iter().filter(|p| p.enabled) {
                tried += 1;
                match fetch(provider.id.clone(), track.clone()).await {
                    Ok(Some(lyrics)) if lyrics.quality() > rank => {
                        upgraded = true;
                        rank = lyrics.quality();
                        best = Some(lyrics.clone());
                        self.emit(key, generation, ResolveEvent::Lyrics(lyrics));
                        if rank >= target {
                            break;
                        }
                    }
                    Ok(_) => {}
                    Err(error) => errors.push(format!("{}: {}", provider.id, error)),
                }
            }
        }
        if tried > 0 && rank < target && track.duration_ms > 0 && !track.album.trim().is_empty() {
            match catalog_retry(track.clone()).await {
                Ok(Some(retry_ms)) if retry_ms != track.duration_ms => {
                    let retry_track = Track {
                        duration_ms: retry_ms,
                        ..track.clone()
                    };
                    for provider in settings.lyrics.providers.iter().filter(|p| p.enabled) {
                        tried += 1;
                        match fetch(provider.id.clone(), retry_track.clone()).await {
                            Ok(Some(lyrics)) if lyrics.quality() > rank => {
                                upgraded = true;
                                rank = lyrics.quality();
                                best = Some(lyrics.clone());
                                self.emit(key, generation, ResolveEvent::Lyrics(lyrics));
                                if rank >= target {
                                    break;
                                }
                            }
                            Ok(_) => {}
                            Err(error) => errors.push(format!("{}: {}", provider.id, error)),
                        }
                    }
                }
                Ok(_) => {}
                Err(error) => {
                    errors.push(format!("itunes: {error}"));
                }
            }
        }
        let not_found = best.is_none();
        if upgraded || (best.is_none() && tried > 0 && errors.is_empty()) {
            let _ = lock(&self.inner.cache).put(key.into(), best);
        }
        self.emit(key, generation, ResolveEvent::Complete { not_found, errors });
    }
    /// Optional enrichment runs only when the caller explicitly requests it.
    pub async fn apply_second_line(
        &self,
        lyrics: &mut Lyrics,
        mode: SecondLineMode,
        target: &str,
    ) -> Result<(), String> {
        self.inner.second_lines.apply(lyrics, mode, target).await
    }
}
