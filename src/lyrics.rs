use sirenuse_core::{
    model::{Lyrics, Track},
    settings::{SecondLineMode, Settings},
};
use sirenuse_lyrics::{LyricsEngine, ResolveEvent};
use std::{path::PathBuf, sync::mpsc, time::Duration};

struct Enrichment(tokio::task::JoinHandle<()>);
impl Drop for Enrichment {
    fn drop(&mut self) {
        self.0.abort();
    }
}

pub struct LyricsWorker {
    runtime: tokio::runtime::Handle,
    _stop: tokio::sync::oneshot::Sender<()>,
    received: bool,
    engine: LyricsEngine,
    task: Option<tokio::task::JoinHandle<()>>,
    generation: u64,
    tx: mpsc::Sender<(u64, ResolveEvent)>,
    rx: mpsc::Receiver<(u64, ResolveEvent)>,
    pub lyrics: Option<Lyrics>,
    pub status: &'static str,
}
impl LyricsWorker {
    pub fn new() -> Result<Self, Box<dyn std::error::Error>> {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        let engine = LyricsEngine::new()?;
        let handle = runtime.handle().clone();
        let (stop, stopped) = tokio::sync::oneshot::channel();
        std::thread::Builder::new()
            .name("lyrics".into())
            .spawn(move || {
                let _ = runtime.block_on(stopped);
                runtime.shutdown_timeout(Duration::from_millis(200));
            })?;
        let (tx, rx) = mpsc::channel();
        Ok(Self {
            runtime: handle,
            _stop: stop,
            received: false,
            engine,
            task: None,
            generation: 0,
            tx,
            rx,
            lyrics: None,
            status: "idle",
        })
    }
    pub fn runtime(&self) -> tokio::runtime::Handle {
        self.runtime.clone()
    }
    pub fn fetch(
        &mut self,
        track: Track,
        settings: Settings,
        refresh: bool,
        import: Option<PathBuf>,
        reset: bool,
    ) {
        self.engine.cancel();
        if let Some(task) = self.task.take() {
            task.abort();
        }
        self.generation = self.generation.wrapping_add(1);
        self.received = false;
        if reset || track.title.is_empty() {
            self.lyrics = None;
        }
        self.status = if track.title.is_empty() {
            "idle"
        } else {
            "searching"
        };
        if track.title.is_empty() {
            return;
        }
        let engine = self.engine.clone();
        let tx = self.tx.clone();
        let generation = self.generation;
        self.task = Some(self.runtime.spawn(async move {
            if let Some(path) = import {
                if let Err(e) = sirenuse_lyrics::import_local_lyrics(&track.key(), &path) {
                    let _ = tx.send((
                        generation,
                        ResolveEvent::Complete {
                            not_found: true,
                            errors: vec![e.to_string()],
                        },
                    ));
                    return;
                }
            }
            if refresh {
                engine.invalidate(&track, &settings);
            }
            let mut stream = engine.resolve_stream(track, &settings);
            let mut enrichment: Option<Enrichment> = None;
            while let Some(event) = stream.recv().await {
                if let ResolveEvent::Lyrics(mut enriched) = event {
                    drop(enrichment.take());
                    let mode = settings.typography.second_line;
                    if !matches!(mode, SecondLineMode::Translation | SecondLineMode::Romanization) {
                        let _ = tx.send((generation, ResolveEvent::Lyrics(enriched)));
                        continue;
                    }
                    let _ = tx.send((generation, ResolveEvent::Lyrics(enriched.clone())));
                    let engine = engine.clone();
                    let tx = tx.clone();
                    let language = settings.lyrics.translation_language.clone();
                    enrichment = Some(Enrichment(tokio::spawn(async move {
                        if engine
                            .apply_second_line(&mut enriched, mode, &language)
                            .await
                            .is_ok()
                        {
                            let _ = tx.send((generation, ResolveEvent::Lyrics(enriched)));
                        }
                    })));
                } else {
                    let _ = tx.send((generation, event));
                }
            }
            if let Some(mut task) = enrichment {
                let _ = (&mut task.0).await;
            }
        }));
    }
    pub fn poll(&mut self) -> bool {
        let mut dirty = false;
        for (generation, event) in self.rx.try_iter() {
            if generation != self.generation {
                continue;
            }
            dirty = true;
            match event {
                ResolveEvent::Lyrics(lyrics) => {
                    if !self.received
                        || lyrics.source.as_ref().is_some_and(|source| source.imported)
                        || self.lyrics.as_ref().is_none_or(|current| {
                            !current.source.as_ref().is_some_and(|s| s.imported)
                                && lyrics.quality() >= current.quality()
                        })
                    {
                        self.received = true;
                        self.lyrics = Some(lyrics);
                    }
                    self.status = "loaded";
                }
                ResolveEvent::Complete { not_found, errors } => {
                    if not_found {
                        self.lyrics = None;
                        self.status = if errors.is_empty() {
                            "not_found"
                        } else {
                            "error"
                        };
                    } else {
                        self.status = if self.lyrics.is_some() {
                            "loaded"
                        } else {
                            "idle"
                        };
                    }
                }
                ResolveEvent::Cancelled => {}
            }
        }
        dirty
    }
}
impl Drop for LyricsWorker {
    fn drop(&mut self) {
        self.engine.cancel();
        if let Some(task) = self.task.take() {
            task.abort();
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn quality_is_monotonic_only_within_one_generation() {
        let mut worker = LyricsWorker::new().unwrap();
        let plain = sirenuse_core::lrc::parse_plain("plain");
        let line = sirenuse_core::lrc::parse_lrc("[00:01]line", 5000);
        worker.lyrics = Some(line.clone());
        for (incoming, expected) in [(&plain, &plain), (&line, &line), (&plain, &line)] {
            worker
                .tx
                .send((worker.generation, ResolveEvent::Lyrics(incoming.clone())))
                .unwrap();
            assert!(worker.poll());
            assert_eq!(worker.lyrics.as_ref(), Some(expected));
        }
    }
    #[test]
    fn imported_line_and_plain_replace_provider_word_lyrics() {
        let mut worker = LyricsWorker::new().unwrap();
        for text in ["[00:01]local line", "local plain"] {
            let mut provider =
                sirenuse_core::lrc::parse_lrc("[00:01]<00:01>provider <00:02>words", 5000);
            provider.source = Some(sirenuse_core::model::LyricsSourceInfo {
                provider: "provider".into(),
                imported: false,
            });
            worker.lyrics = Some(provider);
            let mut local = if text.starts_with('[') {
                sirenuse_core::lrc::parse_lrc(text, 5000)
            } else {
                sirenuse_core::lrc::parse_plain(text)
            };
            local.source = Some(sirenuse_core::model::LyricsSourceInfo {
                provider: "local".into(),
                imported: true,
            });
            worker
                .tx
                .send((worker.generation, ResolveEvent::Lyrics(local.clone())))
                .unwrap();
            assert!(worker.poll());
            assert_eq!(worker.lyrics, Some(local));
        }
    }
    #[test]
    fn worker_loads_local_and_discards_stale_generations_without_blocking_ui() {
        let dir = std::env::temp_dir().join(format!("sirenuse-worker-{}", std::process::id()));
        let local = dir.join("local-lyrics");
        std::fs::create_dir_all(&local).unwrap();
        let mut worker = LyricsWorker::new().unwrap();
        worker.engine = LyricsEngine::with_data_dir(dir.clone()).unwrap();
        let mut settings = Settings::default();
        settings.lyrics.providers.clear();
        let track = |title: &str| Track {
            title: title.into(),
            artist: "Test".into(),
            duration_ms: 10000,
            ..Track::default()
        };
        for title in ["stale", "current"] {
            let t = track(title);
            let name = sirenuse_lyrics::local::sanitized_track_key(&t.key());
            std::fs::write(local.join(format!("{name}.lrc")), format!("[00:01]{title}")).unwrap();
            worker.fetch(t, settings.clone(), false, None, true);
        }
        let deadline = std::time::Instant::now() + Duration::from_secs(2);
        while worker.status == "searching" && std::time::Instant::now() < deadline {
            worker.poll();
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(worker.status, "loaded");
        assert_eq!(worker.lyrics.as_ref().unwrap().lines[0].text, "current");
        assert_eq!(
            worker
                .lyrics
                .as_ref()
                .unwrap()
                .source
                .as_ref()
                .unwrap()
                .provider,
            "local"
        );
        worker.fetch(Track::default(), settings, false, None, true);
        assert_eq!(worker.status, "idle");
        assert!(worker.lyrics.is_none());
        let start = std::time::Instant::now();
        drop(worker);
        assert!(start.elapsed() < Duration::from_millis(500));
        std::fs::remove_dir_all(dir).unwrap();
    }
}
