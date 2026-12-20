//! Smooth playback clock over coarse SMTC ticks, plus per-track lyric offsets.

use crate::model::{PlaybackSnapshot, PlaybackStatus, TrackKey};
use crate::store;
use serde::{Deserialize, Serialize};
use std::io;
use std::path::PathBuf;
use std::time::Instant;

/// Words light up this early to hide frame latency.
pub const MINI_LEAD_MS: i64 = 40;
/// Small drift is corrected over one second. Larger seeks re-anchor immediately.
pub const DRIFT_TOLERANCE_MS: u64 = 300;
/// `LastUpdatedTime` older than this is treated as unknown (bogus or skewed clock).
pub const MAX_STAMP_AGE_MS: i64 = 24 * 60 * 60 * 1000;

/// Interpolates playback position between coarse SMTC readings using an
/// `(anchor_pos_ms, anchor_instant)` pair.
#[derive(Debug, Clone)]
pub struct PlaybackClock {
    key: Option<TrackKey>,
    status: PlaybackStatus,
    duration_ms: u64,
    anchor_pos_ms: u64,
    correction_ms: i64,
    anchor_instant: Instant,
    /// Newest `LastUpdatedTime` applied to the current track.
    timeline_stamp: i64,
    /// After a track change, timelines stamped at or before this belong to the previous track.
    stale_stamp: Option<i64>,
}

impl PlaybackClock {
    pub fn new(now: Instant) -> Self {
        Self {
            key: None,
            status: PlaybackStatus::Stopped,
            duration_ms: 0,
            anchor_pos_ms: 0,
            correction_ms: 0,
            anchor_instant: now,
            timeline_stamp: 0,
            stale_stamp: None,
        }
    }

    pub fn status(&self) -> PlaybackStatus {
        self.status
    }

    pub fn update(&mut self, snap: &PlaybackSnapshot, now: Instant, now_unix_ms: i64) {
        let key = snap.track.key();
        let new_track = self.key.as_ref() != Some(&key);
        if new_track {
            if self.key.is_some() && self.timeline_stamp > 0 {
                self.stale_stamp = Some(self.timeline_stamp);
            }
            self.key = Some(key);
            self.duration_ms = snap.track.duration_ms;
            self.timeline_stamp = 0;
        }

        let stamp = snap.last_updated_unix_ms;
        if !new_track && stamp > 0 && stamp < self.timeline_stamp && self.status == snap.status {
            return;
        }
        let leftover = self.stale_stamp.is_some_and(|s| stamp > 0 && stamp <= s);
        if !leftover && snap.track.duration_ms > 0 {
            self.duration_ms = snap.track.duration_ms;
        }
        let beyond_end = self.duration_ms > 0 && snap.position_ms > self.duration_ms;
        if leftover || beyond_end {
            // Previous track's timeline: run our own clock from 0 (or keep running) until a fresh one arrives.
            let pos = if new_track { 0 } else { self.position_ms(now) };
            self.anchor(pos, now, snap.status);
            return;
        }
        self.stale_stamp = None;
        self.timeline_stamp = self.timeline_stamp.max(stamp);

        let target = if snap.status == PlaybackStatus::Playing {
            let age = valid_age_ms(stamp, now_unix_ms);
            self.clamp_end(snap.position_ms.saturating_add(age))
        } else {
            self.clamp_end(snap.position_ms)
        };

        let steady = !new_track && snap.status == PlaybackStatus::Playing && self.status == PlaybackStatus::Playing;
        let current = self.position_ms(now);
        if steady && current.abs_diff(target) <= DRIFT_TOLERANCE_MS {
            if current.abs_diff(target) > 35 {
                self.anchor(current, now, snap.status);
                self.correction_ms = target as i64 - current as i64;
            }
            return;
        }
        self.anchor(target, now, snap.status);
    }

    /// Extrapolated position while playing, frozen while paused or stopped.
    pub fn position_ms(&self, now: Instant) -> u64 {
        if self.status != PlaybackStatus::Playing {
            return self.anchor_pos_ms;
        }
        let elapsed = now.saturating_duration_since(self.anchor_instant).as_millis() as u64;
        let slew = self.correction_ms * elapsed.min(1000) as i64 / 1000;
        self.clamp_end(self.anchor_pos_ms.saturating_add(elapsed).saturating_add_signed(slew))
    }

    /// Position used to pick lyric lines and words: lead plus resolved offset
    /// (positive offset shows lyrics sooner).
    pub fn lyric_position_ms(&self, now: Instant, offset_ms: i32) -> u64 {
        (self.position_ms(now) as i64 + MINI_LEAD_MS + offset_ms as i64).max(0) as u64
    }

    fn anchor(&mut self, pos: u64, now: Instant, status: PlaybackStatus) {
        self.correction_ms = 0;
        self.anchor_pos_ms = pos;
        self.anchor_instant = now;
        self.status = status;
    }

    fn clamp_end(&self, pos: u64) -> u64 {
        if self.duration_ms > 0 { pos.min(self.duration_ms) } else { pos }
    }
}

fn valid_age_ms(stamp: i64, now_unix_ms: i64) -> u64 {
    let age = now_unix_ms - stamp;
    if stamp <= 0 || !(0..=MAX_STAMP_AGE_MS).contains(&age) { 0 } else { age as u64 }
}

pub const OFFSET_MIN_MS: i32 = -5000;
pub const OFFSET_MAX_MS: i32 = 5000;
/// Per-track offsets kept; the least recently set entry is evicted first.
pub const OFFSET_LIMIT: usize = 200;

pub fn clamp_offset(ms: i64) -> i32 {
    ms.clamp(OFFSET_MIN_MS as i64, OFFSET_MAX_MS as i64) as i32
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct OffsetEntry {
    key: TrackKey,
    offset_ms: i32,
}

/// Per-track lyric offsets, LRU-capped and persisted atomically as JSON.
#[derive(Debug, Clone)]
pub struct OffsetStore {
    /// Oldest first.
    entries: Vec<OffsetEntry>,
    path: PathBuf,
}

impl OffsetStore {
    pub fn default_path() -> PathBuf {
        store::data_dir().join("offsets.json")
    }

    pub fn load(path: PathBuf) -> Self {
        let mut entries: Vec<OffsetEntry> = store::read_json(&path).unwrap_or_default();
        for e in &mut entries {
            e.offset_ms = clamp_offset(e.offset_ms as i64);
        }
        let excess = entries.len().saturating_sub(OFFSET_LIMIT);
        entries.drain(..excess);
        Self { entries, path }
    }

    pub fn get(&self, key: &TrackKey) -> Option<i32> {
        self.entries.iter().find(|e| &e.key == key).map(|e| e.offset_ms)
    }

    /// Stores a clamped offset as the most recent entry and returns it.
    pub fn set(&mut self, key: &TrackKey, offset_ms: i64) -> i32 {
        self.remove(key);
        let offset_ms = clamp_offset(offset_ms);
        self.entries.push(OffsetEntry { key: key.clone(), offset_ms });
        let excess = self.entries.len().saturating_sub(OFFSET_LIMIT);
        self.entries.drain(..excess);
        offset_ms
    }

    pub fn remove(&mut self, key: &TrackKey) {
        self.entries.retain(|e| &e.key != key);
    }

    /// Per-track offset when set, otherwise the global one.
    pub fn resolve(&self, global_ms: i32, key: &TrackKey) -> i32 {
        self.get(key).unwrap_or(clamp_offset(global_ms as i64))
    }

    pub fn clear(&mut self) {
        self.entries.clear();
    }

    pub fn save(&self) -> io::Result<()> {
        store::write_json_atomic(&self.path, &self.entries)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Track;
    use std::time::Duration;

    const NOW_UNIX: i64 = 1_800_000_000_000;

    fn snap(title: &str, status: PlaybackStatus, pos: u64, stamp: i64) -> PlaybackSnapshot {
        PlaybackSnapshot {
            track: Track { title: title.into(), artist: "A".into(), duration_ms: 200_000, ..Track::default() },
            status,
            position_ms: pos,
            last_updated_unix_ms: stamp,
        }
    }

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    #[test]
    fn extrapolates_from_last_updated_time() {
        let t0 = Instant::now();
        let mut c = PlaybackClock::new(t0);
        // Reading was taken 1.5 s ago at 10 s.
        c.update(&snap("x", PlaybackStatus::Playing, 10_000, NOW_UNIX - 1500), t0, NOW_UNIX);
        assert_eq!(c.position_ms(t0), 11_500);
        assert_eq!(c.position_ms(t0 + ms(500)), 12_000);
    }

    #[test]
    fn invalid_stamps_do_not_extrapolate() {
        let t0 = Instant::now();
        for stamp in [0, -11_644_473_600_000, NOW_UNIX + 60_000, NOW_UNIX - MAX_STAMP_AGE_MS - 1] {
            let mut c = PlaybackClock::new(t0);
            c.update(&snap("x", PlaybackStatus::Playing, 5000, stamp), t0, NOW_UNIX);
            assert_eq!(c.position_ms(t0), 5000, "stamp {stamp}");
        }
    }

    #[test]
    fn same_track_duration_correction_clamps() {
        let now = Instant::now();
        let mut clock = PlaybackClock::new(now);
        let mut reading = snap("x", PlaybackStatus::Playing, 900, NOW_UNIX);
        reading.track.duration_ms = 0;
        clock.update(&reading, now, NOW_UNIX);
        reading.track.duration_ms = 1000;
        clock.update(&reading, now, NOW_UNIX);
        assert_eq!(clock.position_ms(now + ms(5000)), 1000);
    }

    #[test]
    fn clamps_to_duration() {
        let t0 = Instant::now();
        let mut c = PlaybackClock::new(t0);
        c.update(&snap("x", PlaybackStatus::Playing, 199_000, NOW_UNIX), t0, NOW_UNIX);
        assert_eq!(c.position_ms(t0 + ms(5000)), 200_000);
    }

    #[test]
    fn small_drift_is_ignored_large_drift_snaps() {
        let t0 = Instant::now();
        let mut c = PlaybackClock::new(t0);
        c.update(&snap("x", PlaybackStatus::Playing, 10_000, NOW_UNIX), t0, NOW_UNIX);
        // Coarse tick 1 s later reports 200 ms behind: keep the smooth clock.
        let t1 = t0 + ms(1000);
        c.update(&snap("x", PlaybackStatus::Playing, 10_800, NOW_UNIX + 1000), t1, NOW_UNIX + 1000);
        assert_eq!(c.position_ms(t1), 11_000);
        // Correct persistent 200 ms drift over a second without a visible jump.
        assert_eq!(c.position_ms(t1 + ms(500)), 11_400);
        assert_eq!(c.position_ms(t1 + ms(1000)), 11_800);
        // A seek far away re-anchors.
        c.update(&snap("x", PlaybackStatus::Playing, 60_000, NOW_UNIX + 1000), t1, NOW_UNIX + 1000);
        assert_eq!(c.position_ms(t1), 60_000);
    }

    #[test]
    fn pause_freezes_and_resume_continues() {
        let t0 = Instant::now();
        let mut c = PlaybackClock::new(t0);
        c.update(&snap("x", PlaybackStatus::Playing, 10_000, NOW_UNIX), t0, NOW_UNIX);
        c.update(&snap("x", PlaybackStatus::Paused, 12_000, NOW_UNIX + 2000), t0 + ms(2000), NOW_UNIX + 2000);
        assert_eq!(c.position_ms(t0 + ms(10_000)), 12_000);
        assert_eq!(c.status(), PlaybackStatus::Paused);
        let t2 = t0 + ms(10_000);
        c.update(&snap("x", PlaybackStatus::Playing, 12_000, NOW_UNIX + 10_000), t2, NOW_UNIX + 10_000);
        assert_eq!(c.position_ms(t2 + ms(250)), 12_250);
    }

    #[test]
    fn track_change_ignores_previous_tracks_timeline() {
        let t0 = Instant::now();
        let mut c = PlaybackClock::new(t0);
        c.update(&snap("old", PlaybackStatus::Playing, 150_000, NOW_UNIX), t0, NOW_UNIX);
        // Metadata flipped to the new song but the timeline still carries the old stamp and position.
        let t1 = t0 + ms(3000);
        c.update(&snap("new", PlaybackStatus::Playing, 150_000, NOW_UNIX), t1, NOW_UNIX + 3000);
        assert_eq!(c.position_ms(t1), 0);
        assert_eq!(c.position_ms(t1 + ms(400)), 400);
        // Still stale on the next tick: keep our own clock running.
        c.update(&snap("new", PlaybackStatus::Playing, 150_000, NOW_UNIX), t1 + ms(500), NOW_UNIX + 3500);
        assert_eq!(c.position_ms(t1 + ms(500)), 500);
        // Fresh timeline arrives.
        c.update(&snap("new", PlaybackStatus::Playing, 900, NOW_UNIX + 3900), t1 + ms(900), NOW_UNIX + 3900);
        assert_eq!(c.position_ms(t1 + ms(900)), 900);
    }

    #[test]
    fn track_change_with_fresh_timeline_applies_immediately() {
        let t0 = Instant::now();
        let mut c = PlaybackClock::new(t0);
        c.update(&snap("old", PlaybackStatus::Playing, 150_000, NOW_UNIX), t0, NOW_UNIX);
        c.update(&snap("new", PlaybackStatus::Playing, 2000, NOW_UNIX + 5000), t0 + ms(5000), NOW_UNIX + 5000);
        assert_eq!(c.position_ms(t0 + ms(5000)), 2000);
    }

    #[test]
    fn position_beyond_new_duration_is_rejected() {
        let t0 = Instant::now();
        let mut c = PlaybackClock::new(t0);
        c.update(&snap("x", PlaybackStatus::Playing, 250_000, 0), t0, NOW_UNIX);
        assert_eq!(c.position_ms(t0), 0);
    }

    #[test]
    fn lyric_position_adds_lead_and_offset() {
        let t0 = Instant::now();
        let mut c = PlaybackClock::new(t0);
        c.update(&snap("x", PlaybackStatus::Paused, 1000, NOW_UNIX), t0, NOW_UNIX);
        assert_eq!(c.lyric_position_ms(t0, 0), 1040);
        assert_eq!(c.lyric_position_ms(t0, 500), 1540);
        assert_eq!(c.lyric_position_ms(t0, -5000), 0);
    }

    #[test]
    fn offset_clamp_and_resolve() {
        assert_eq!(clamp_offset(99_999), 5000);
        assert_eq!(clamp_offset(-99_999), -5000);
        let mut s = OffsetStore::load(store::test_path("none.json"));
        let k = TrackKey::new("a", "b");
        assert_eq!(s.resolve(-200, &k), -200);
        assert_eq!(s.set(&k, 7000), 5000);
        assert_eq!(s.resolve(-200, &k), 5000);
        s.remove(&k);
        assert_eq!(s.get(&k), None);
    }

    #[test]
    fn offset_lru_evicts_oldest_and_persists() {
        let path = store::test_path("offsets.json");
        let mut s = OffsetStore::load(path.clone());
        for i in 0..250 {
            s.set(&TrackKey::new("cap", &i.to_string()), i);
        }
        // Re-setting an old survivor makes it most recent.
        s.set(&TrackKey::new("cap", "50"), 1);
        s.set(&TrackKey::new("cap", "250"), 2);
        s.save().unwrap();
        let loaded = OffsetStore::load(path.clone());
        assert_eq!(loaded.entries.len(), OFFSET_LIMIT);
        assert_eq!(loaded.get(&TrackKey::new("cap", "0")), None);
        assert_eq!(loaded.get(&TrackKey::new("cap", "51")), None);
        assert_eq!(loaded.get(&TrackKey::new("cap", "50")), Some(1));
        assert_eq!(loaded.get(&TrackKey::new("cap", "249")), Some(249));
        std::fs::remove_file(path).unwrap();
    }
}
