//! Canonical playback and lyrics model (mirrors `aurora-lyrics/src/lrc.js`).

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Track {
    pub title: String,
    pub artist: String,
    pub album: String,
    /// 0 when the player does not report a duration.
    pub duration_ms: u64,
    /// SMTC `SourceAppUserModelId` of the player.
    pub source_app: String,
}

impl Track {
    pub fn key(&self) -> TrackKey {
        TrackKey::new(&self.artist, &self.title)
    }
}

/// Normalized `artist|title` key for per-track offsets and the lyrics cache.
/// Case, punctuation, and spacing differences between players collapse to the same key.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct TrackKey(String);

impl TrackKey {
    pub fn new(artist: &str, title: &str) -> Self {
        Self(format!("{}|{}", normalize(artist), normalize(title)))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

fn normalize(s: &str) -> String {
    let cleaned: String = s
        .chars()
        .map(|c| if c.is_alphanumeric() { c } else { ' ' })
        .flat_map(char::to_lowercase)
        .collect();
    cleaned.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlaybackStatus {
    Playing,
    Paused,
    #[default]
    Stopped,
}

/// One coarse SMTC reading. `position_ms` was true at `last_updated_unix_ms`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PlaybackSnapshot {
    pub track: Track,
    pub status: PlaybackStatus,
    pub position_ms: u64,
    /// SMTC `LastUpdatedTime` as Unix ms. 0 or negative means unknown.
    pub last_updated_unix_ms: i64,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LyricsSyncKind {
    #[default]
    Plain,
    Line,
    Word,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Singer {
    #[default]
    Unspecified,
    Left,
    Right,
    Group,
}

/// One timed word. `text` keeps its trailing whitespace so words join without guessing.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Word {
    pub time_ms: u64,
    pub end_ms: u64,
    pub text: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BgVocal {
    pub text: String,
    pub words: Vec<Word>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Line {
    pub time_ms: u64,
    pub end_ms: u64,
    pub text: String,
    /// Empty for line-synced, plain, and gap lines.
    pub words: Vec<Word>,
    pub bg: Option<BgVocal>,
    pub singer: Singer,
    /// Instrumental gap marker (empty or note-only text).
    pub gap: bool,
    #[serde(default)]
    pub translated: Option<String>,
    #[serde(default)]
    pub romanized: Option<String>,
}

impl Line {
    pub fn gap(time_ms: u64, end_ms: u64) -> Self {
        Self { time_ms, end_ms, gap: true, ..Self::default() }
    }
}

/// Instrumental gap rules shared by every parser.
pub struct GapMarker;

impl GapMarker {
    /// Gaps shorter than this are dropped and the previous line stays active.
    pub const MIN_GAP_MS: u64 = 2500;
    /// A first line later than this gets a leading intro gap.
    pub const INTRO_MS: u64 = 3000;

    /// Empty text or only music notes and whitespace.
    pub fn is_marker_text(text: &str) -> bool {
        text.chars().all(|c| c.is_whitespace() || matches!(c, '♪' | '♫' | '🎵' | '🎶'))
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LyricsSourceInfo {
    /// Provider id such as `paxsenix` or `local`.
    pub provider: String,
    /// True for user-imported `.lrc` / `.ttml` overrides.
    pub imported: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Lyrics {
    pub sync: LyricsSyncKind,
    /// Word timing came from line-to-word estimation.
    pub estimated: bool,
    pub lines: Vec<Line>,
    pub source: Option<LyricsSourceInfo>,
    #[serde(default)]
    pub meta: std::collections::BTreeMap<String, String>,
}

impl Lyrics {
    pub fn quality(&self) -> u8 {
        if self.lines.iter().all(|line| line.gap || line.text.is_empty()) { return 0; }
        match self.sync {
            LyricsSyncKind::Plain => 1,
            LyricsSyncKind::Line => 2,
            LyricsSyncKind::Word if self.estimated => 2,
            LyricsSyncKind::Word => 3,
        }
    }
    /// Index of the last line with `time_ms <= pos_ms`, or `None` before the first line.
    pub fn line_index_at(&self, pos_ms: u64) -> Option<usize> {
        self.lines.partition_point(|l| l.time_ms <= pos_ms).checked_sub(1)
    }
}

impl Line {
    pub fn word_index_at(&self, pos_ms: u64) -> Option<usize> {
        self.words.partition_point(|w| w.time_ms <= pos_ms).checked_sub(1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn track_key_normalizes_case_punctuation_and_spacing() {
        let a = Track { title: "Blinding  Lights!".into(), artist: "The Weeknd".into(), ..Track::default() };
        let b = Track { title: "blinding lights".into(), artist: " THE-weeknd ".into(), ..Track::default() };
        assert_eq!(a.key(), b.key());
        assert_eq!(a.key().as_str(), "the weeknd|blinding lights");
        assert_eq!(TrackKey::new("Sơn Tùng", "Lạc Trôi").as_str(), "sơn tùng|lạc trôi");
    }

    #[test]
    fn gap_marker_text() {
        assert!(GapMarker::is_marker_text(""));
        assert!(GapMarker::is_marker_text(" ♪ ♫ 🎵🎶 "));
        assert!(!GapMarker::is_marker_text("♪ la"));
        let gap = Line::gap(0, 3000);
        assert!(gap.gap && gap.words.is_empty() && gap.text.is_empty());
    }

    #[test]
    fn word_preserves_trailing_space_through_serde() {
        let w = Word { time_ms: 1000, end_ms: 1500, text: "Hello ".into() };
        let back: Word = serde_json::from_str(&serde_json::to_string(&w).unwrap()).unwrap();
        assert_eq!(back.text, "Hello ");
    }

    #[test]
    fn line_index_binary_search() {
        let lyrics = Lyrics {
            lines: [0, 1000, 2000].map(|t| Line { time_ms: t, ..Line::default() }).to_vec(),
            ..Lyrics::default()
        };
        assert_eq!(lyrics.line_index_at(0), Some(0));
        assert_eq!(lyrics.line_index_at(1999), Some(1));
        assert_eq!(lyrics.line_index_at(99_999), Some(2));
        let late = Lyrics { lines: vec![Line { time_ms: 500, ..Line::default() }], ..Lyrics::default() };
        assert_eq!(late.line_index_at(100), None);
    }

    #[test]
    fn sync_kind_orders_by_quality() {
        assert!(LyricsSyncKind::Word > LyricsSyncKind::Line && LyricsSyncKind::Line > LyricsSyncKind::Plain);
    }
}
