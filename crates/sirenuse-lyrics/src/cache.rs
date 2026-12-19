use serde::{Deserialize, Serialize};
use sirenuse_core::{model::Lyrics, store};
use std::{
    collections::VecDeque,
    path::PathBuf,
    time::{SystemTime, UNIX_EPOCH},
};

pub const TTL_FOUND: u64 = 30 * 24 * 60 * 60;
pub const TTL_NOT_FOUND: u64 = 12 * 60 * 60;
pub(crate) fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}
pub(crate) fn hash(text: &str) -> u64 {
    text.bytes()
        .fold(5381u64, |h, b| h.wrapping_mul(33).wrapping_add(u64::from(b)))
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CacheEntry {
    pub key: String,
    pub saved_at: u64,
    /// `None` is a successful search with no result, never an error.
    pub lyrics: Option<Lyrics>,
}
impl CacheEntry {
    pub fn is_fresh_at(&self, time: u64) -> bool {
        time >= self.saved_at
            && time - self.saved_at
                < if self.lyrics.is_some() {
                    TTL_FOUND
                } else {
                    TTL_NOT_FOUND
                }
    }
}
pub struct LyricsCache {
    dir: PathBuf,
    memory: VecDeque<CacheEntry>,
}
impl LyricsCache {
    pub fn new(dir: PathBuf) -> Self {
        Self {
            dir,
            memory: VecDeque::new(),
        }
    }
    fn path(&self, key: &str) -> PathBuf {
        self.dir.join(format!("cache3-{:016x}.json", hash(key)))
    }
    pub fn remove(&mut self, key: &str) {
        self.memory.retain(|e| e.key != key);
        let _ = std::fs::remove_file(self.path(key));
    }
    pub fn get(&mut self, key: &str) -> Option<CacheEntry> {
        let entry = if let Some(i) = self.memory.iter().position(|e| e.key == key) {
            self.memory.remove(i)
        } else {
            store::read_json::<CacheEntry>(&self.path(key)).filter(|e| e.key == key)
        }?;
        if !entry.is_fresh_at(now()) {
            let _ = std::fs::remove_file(self.path(key));
            return None;
        }
        self.remember(entry.clone());
        Some(entry)
    }
    fn remember(&mut self, entry: CacheEntry) {
        self.memory.retain(|e| e.key != entry.key);
        self.memory.push_back(entry);
        while self.memory.len() > 150 {
            self.memory.pop_front();
        }
    }
    pub fn put(&mut self, key: String, lyrics: Option<Lyrics>) -> std::io::Result<()> {
        let entry = CacheEntry {
            key,
            saved_at: now(),
            lyrics,
        };
        store::write_json_atomic(&self.path(&entry.key), &entry)?;
        self.remember(entry);
        if let Ok(files) = std::fs::read_dir(&self.dir) {
            let mut files: Vec<_> = files
                .flatten()
                .filter(|f| f.file_name().to_string_lossy().starts_with("cache3-"))
                .filter_map(|f| Some((f.metadata().ok()?.modified().ok()?, f.path())))
                .collect();
            files.sort_by_key(|(time, _)| *time);
            let count = files.len().saturating_sub(150);
            for (_, path) in files.into_iter().take(count) {
                let _ = std::fs::remove_file(path);
            }
        }
        Ok(())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn disk_hit_negative_and_ttl() {
        let dir = std::env::temp_dir().join(format!("sirenuse-cache-{}-{}", std::process::id(), now()));
        let mut cache = LyricsCache::new(dir.clone());
        cache
            .put("positive".into(), Some(sirenuse_core::lrc::parse_plain("hello")))
            .unwrap();
        cache.put("negative".into(), None).unwrap();
        let mut disk = LyricsCache::new(dir.clone());
        assert_eq!(disk.get("positive").unwrap().lyrics.unwrap().lines[0].text, "hello");
        assert!(disk.get("negative").unwrap().lyrics.is_none());
        assert!(disk.get("missing").is_none());
        let e = CacheEntry {
            key: "ttl".into(),
            saved_at: 100,
            lyrics: None,
        };
        assert!(e.is_fresh_at(100 + TTL_NOT_FOUND - 1));
        assert!(!e.is_fresh_at(100 + TTL_NOT_FOUND));
        assert!(!e.is_fresh_at(99));
        let e = CacheEntry {
            lyrics: Some(Lyrics::default()),
            ..e
        };
        assert!(e.is_fresh_at(100 + TTL_FOUND - 1));
        assert!(!e.is_fresh_at(100 + TTL_FOUND));
        std::fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn bounded_lru() {
        let mut cache = LyricsCache::new(PathBuf::new());
        for n in 0..160 {
            cache.remember(CacheEntry {
                key: n.to_string(),
                saved_at: now(),
                lyrics: None,
            });
        }
        assert_eq!(cache.memory.len(), 150);
        assert_eq!(cache.memory.front().unwrap().key, "10");
    }
}
