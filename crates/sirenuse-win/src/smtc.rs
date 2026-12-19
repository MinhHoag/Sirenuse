//! SMTC media session on a dedicated WinRT MTA worker thread.

use sirenuse_core::model::{PlaybackSnapshot, PlaybackStatus, Track};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread::JoinHandle;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use windows::Foundation::TypedEventHandler;
use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSession as Session,
    GlobalSystemMediaTransportControlsSessionManager as Manager,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus as WinStatus,
};
use windows::Storage::Streams::{DataReader, IRandomAccessStreamReference};
use windows::Win32::System::WinRT::{RO_INIT_MULTITHREADED, RoInitialize};
use windows::core::Result;

/// 100 ns ticks per millisecond (WinRT `TimeSpan` / `DateTime` unit).
pub const TICKS_PER_MS: i64 = 10_000;
/// WinRT `DateTime` ticks (since 1601-01-01 UTC) at the Unix epoch.
pub const UNIX_EPOCH_TICKS: i64 = 116_444_736_000_000_000;
/// Thumbnails above this size are rejected.
pub const MAX_ARTWORK_BYTES: u64 = 2_000_000;
/// A `LastUpdatedTime` this far in the future is clock skew, not data.
const MAX_FUTURE_SKEW_MS: i64 = 5_000;
const ARTWORK_RETRY: Duration = Duration::from_secs(10);
/// Safety poll for players that miss events.
const POLL: Duration = Duration::from_secs(2);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MediaCommand {
    PlayPause,
    Play,
    Pause,
    Next,
    Previous,
    /// Absolute position in milliseconds.
    Seek(u64),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SmtcEvent {
    /// Current session reading, or `None` when no (preferred) session exists.
    Playback(Option<PlaybackSnapshot>),
    /// Encoded album art (JPEG, PNG, GIF, BMP or WebP) for `track`, or `None` when it has none.
    Artwork { track: Track, bytes: Option<Vec<u8>> },
}

enum Msg {
    Refresh,
    Command(MediaCommand),
    Players(Vec<String>),
    Shutdown,
}

/// Owns the worker thread. Dropping it stops the thread and unsubscribes every event.
pub struct SmtcWorker {
    tx: Sender<Msg>,
    thread: Option<JoinHandle<()>>,
}

impl SmtcWorker {
    /// Starts the worker. `sink` runs on the worker thread and must not block.
    pub fn spawn(preferred_players: Vec<String>, sink: impl FnMut(SmtcEvent) + Send + 'static) -> Self {
        let (tx, rx) = mpsc::channel();
        let worker_tx = tx.clone();
        let thread = std::thread::Builder::new()
            .name("sirenuse-smtc".into())
            .spawn(move || Worker::new(preferred_players, worker_tx, Box::new(sink)).run(rx))
            .expect("spawn SMTC thread");
        Self { tx, thread: Some(thread) }
    }

    pub fn command(&self, cmd: MediaCommand) {
        let _ = self.tx.send(Msg::Command(cmd));
    }

    pub fn set_preferred_players(&self, players: Vec<String>) {
        let _ = self.tx.send(Msg::Players(players));
    }
}

impl Drop for SmtcWorker {
    fn drop(&mut self) {
        let _ = self.tx.send(Msg::Shutdown);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// One blocking reading of the selected session, for tests and diagnostics.
/// Call it from an MTA or plain worker thread, never from a UI (STA) thread.
pub fn snapshot_once(preferred_players: &[String]) -> Result<Option<PlaybackSnapshot>> {
    let manager = Manager::RequestAsync()?.join()?;
    select_session(&manager, preferred_players)?.map(|s| read_snapshot(&s)).transpose()
}

/// WinRT `DateTime::UniversalTime` to Unix ms. 0 means unknown (zero, pre-epoch, or garbage).
pub fn datetime_to_unix_ms(universal_time: i64) -> i64 {
    if universal_time <= UNIX_EPOCH_TICKS { 0 } else { (universal_time - UNIX_EPOCH_TICKS) / TICKS_PER_MS }
}

/// Maps a Unix ms stamp onto the monotonic clock. `None` for unknown, future-skewed,
/// or day-old stamps (see `sirenuse_core::clock::MAX_STAMP_AGE_MS`).
pub fn unix_ms_to_instant(unix_ms: i64, now: Instant, now_unix_ms: i64) -> Option<Instant> {
    let age = now_unix_ms - unix_ms;
    if unix_ms <= 0 || age < -MAX_FUTURE_SKEW_MS || age > sirenuse_core::clock::MAX_STAMP_AGE_MS {
        return None;
    }
    now.checked_sub(Duration::from_millis(age.max(0) as u64))
}

pub fn now_unix_ms() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64)
}

struct Subscription {
    session: Session,
    app: String,
    tokens: [i64; 3],
}

impl Drop for Subscription {
    fn drop(&mut self) {
        let [media, playback, timeline] = self.tokens;
        let _ = self.session.RemoveMediaPropertiesChanged(media);
        let _ = self.session.RemovePlaybackInfoChanged(playback);
        let _ = self.session.RemoveTimelinePropertiesChanged(timeline);
    }
}

struct Worker {
    players: Vec<String>,
    tx: Sender<Msg>,
    sink: Box<dyn FnMut(SmtcEvent) + Send>,
    manager: Option<(Manager, [i64; 2])>,
    subscription: Option<Subscription>,
    last: Option<Option<PlaybackSnapshot>>,
    artwork_track: Option<Track>,
    artwork_retry_at: Option<Instant>,
}

impl Worker {
    fn new(players: Vec<String>, tx: Sender<Msg>, sink: Box<dyn FnMut(SmtcEvent) + Send>) -> Self {
        Self { players, tx, sink, manager: None, subscription: None, last: None, artwork_track: None, artwork_retry_at: None }
    }

    fn run(mut self, rx: Receiver<Msg>) {
        // SAFETY: this thread is dedicated to WinRT; S_FALSE / already-MTA are fine.
        let _ = unsafe { RoInitialize(RO_INIT_MULTITHREADED) };
        loop {
            let msg = match rx.recv_timeout(POLL) {
                Ok(m) => m,
                Err(RecvTimeoutError::Timeout) => Msg::Refresh,
                Err(RecvTimeoutError::Disconnected) => break,
            };
            // Coalesce event bursts into one refresh, but never swallow shutdown or commands.
            if !std::iter::once(msg).chain(rx.try_iter()).all(|m| self.handle(m)) {
                break;
            }
            if self.refresh().is_err() {
                // Manager or session died (player exit, RPC failure): re-acquire on the next tick.
                self.reset();
            }
        }
        self.reset();
    }

    /// Applies one message; `false` means shut down.
    fn handle(&mut self, msg: Msg) -> bool {
        match msg {
            Msg::Shutdown => return false,
            Msg::Command(cmd) => {
                if let Some(s) = &self.subscription {
                    let _ = send_command(&s.session, cmd);
                }
            }
            Msg::Players(p) => self.players = p,
            Msg::Refresh => {}
        }
        true
    }

    fn reset(&mut self) {
        self.subscription = None;
        if let Some((m, [current, sessions])) = self.manager.take() {
            let _ = m.RemoveCurrentSessionChanged(current);
            let _ = m.RemoveSessionsChanged(sessions);
        }
    }

    fn refresh(&mut self) -> Result<()> {
        if self.manager.is_none() {
            let m = Manager::RequestAsync()?.join()?;
            let tokens = [
                m.CurrentSessionChanged(&self.handler())?,
                m.SessionsChanged(&self.handler())?,
            ];
            self.manager = Some((m, tokens));
        }
        let Some((manager, _)) = &self.manager else { return Ok(()) };
        let session = select_session(manager, &self.players)?;

        let app = session.as_ref().map(|s| s.SourceAppUserModelId().map(|h| h.to_string())).transpose()?;
        if self.subscription.as_ref().map(|s| &s.app) != app.as_ref() {
            self.subscription = None;
            if let (Some(session), Some(app)) = (session.clone(), app) {
                let tokens = [
                    session.MediaPropertiesChanged(&self.handler())?,
                    session.PlaybackInfoChanged(&self.handler())?,
                    session.TimelinePropertiesChanged(&self.handler())?,
                ];
                self.subscription = Some(Subscription { session, app, tokens });
            }
        }

        let snap = session.as_ref().map(read_snapshot).transpose()?;
        if self.last.as_ref() != Some(&snap) {
            (self.sink)(SmtcEvent::Playback(snap.clone()));
            self.last = Some(snap.clone());
        }
        if let (Some(session), Some(snap)) = (&session, &snap) {
            self.update_artwork(session, &snap.track);
        }
        Ok(())
    }

    fn update_artwork(&mut self, session: &Session, track: &Track) {
        let new_track = self.artwork_track.as_ref() != Some(track);
        let retry_due = self.artwork_retry_at.is_some_and(|t| Instant::now() >= t);
        if !new_track && !retry_due {
            return;
        }
        let bytes = read_artwork(session);
        self.artwork_retry_at = bytes.is_none().then(|| Instant::now() + ARTWORK_RETRY);
        // Report a missing cover once per track; retries only report success.
        if new_track || bytes.is_some() {
            (self.sink)(SmtcEvent::Artwork { track: track.clone(), bytes });
        }
        self.artwork_track = Some(track.clone());
    }

    fn handler<S: windows::core::RuntimeType + 'static, A: windows::core::RuntimeType + 'static>(
        &self,
    ) -> TypedEventHandler<S, A> {
        let tx = self.tx.clone();
        TypedEventHandler::new(move |_, _| {
            let _ = tx.send(Msg::Refresh);
            Ok(())
        })
    }
}

/// Prefers the current session while it plays, else any playing session, else the current one.
fn select_session(manager: &Manager, players: &[String]) -> Result<Option<Session>> {
    let allowed = |s: &Session| {
        players.is_empty()
            || s.SourceAppUserModelId().is_ok_and(|id| {
                let id = id.to_string().to_lowercase();
                players.iter().any(|p| id.contains(&p.to_lowercase()))
            })
    };
    let playing = |s: &Session| {
        s.GetPlaybackInfo().and_then(|i| i.PlaybackStatus()).is_ok_and(|st| st == WinStatus::Playing)
    };
    let current = manager.GetCurrentSession().ok().filter(allowed);
    if let Some(c) = current.as_ref().filter(|c| playing(c)) {
        return Ok(Some(c.clone()));
    }
    let sessions = manager.GetSessions()?;
    let candidates: Vec<Session> = (0..sessions.Size()?).filter_map(|i| sessions.GetAt(i).ok()).filter(allowed).collect();
    Ok(candidates.iter().find(|s| playing(s)).cloned().or(current).or_else(|| candidates.into_iter().next()))
}

fn read_snapshot(session: &Session) -> Result<PlaybackSnapshot> {
    let media = session.TryGetMediaPropertiesAsync()?.join()?;
    let timeline = session.GetTimelineProperties()?;
    let status = match session.GetPlaybackInfo()?.PlaybackStatus()? {
        WinStatus::Playing => PlaybackStatus::Playing,
        WinStatus::Paused => PlaybackStatus::Paused,
        _ => PlaybackStatus::Stopped,
    };
    let start = timeline.StartTime()?.Duration;
    let ticks_to_ms = |t: i64| (t.max(0) / TICKS_PER_MS) as u64;
    Ok(PlaybackSnapshot {
        track: Track {
            title: media.Title()?.to_string(),
            artist: media.Artist()?.to_string(),
            album: media.AlbumTitle()?.to_string(),
            duration_ms: ticks_to_ms(timeline.EndTime()?.Duration - start),
            source_app: session.SourceAppUserModelId()?.to_string(),
        },
        status,
        position_ms: ticks_to_ms(timeline.Position()?.Duration - start),
        last_updated_unix_ms: datetime_to_unix_ms(timeline.LastUpdatedTime()?.UniversalTime),
    })
}

fn read_artwork(session: &Session) -> Option<Vec<u8>> {
    let thumb: IRandomAccessStreamReference = session.TryGetMediaPropertiesAsync().ok()?.join().ok()?.Thumbnail().ok()?;
    let stream = thumb.OpenReadAsync().ok()?.join().ok()?;
    let size = stream.Size().ok()?;
    if size == 0 || size > MAX_ARTWORK_BYTES {
        return None;
    }
    let reader = DataReader::CreateDataReader(&stream).ok()?;
    if reader.LoadAsync(size as u32).ok()?.join().ok()? as u64 != size {
        return None;
    }
    let mut bytes = vec![0u8; size as usize];
    reader.ReadBytes(&mut bytes).ok()?;
    is_image(&bytes).then_some(bytes)
}

/// Magic-byte check for formats players are known to hand out.
fn is_image(b: &[u8]) -> bool {
    b.starts_with(&[0xFF, 0xD8, 0xFF])
        || b.starts_with(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A])
        || b.starts_with(b"GIF87a")
        || b.starts_with(b"GIF89a")
        || b.starts_with(b"BM")
        || (b.len() >= 12 && &b[..4] == b"RIFF" && &b[8..12] == b"WEBP")
}

fn send_command(session: &Session, cmd: MediaCommand) -> Result<bool> {
    let op = match cmd {
        MediaCommand::PlayPause => session.TryTogglePlayPauseAsync()?,
        MediaCommand::Play => session.TryPlayAsync()?,
        MediaCommand::Pause => session.TryPauseAsync()?,
        MediaCommand::Next => session.TrySkipNextAsync()?,
        MediaCommand::Previous => session.TrySkipPreviousAsync()?,
        MediaCommand::Seek(ms) => {
            let start = session.GetTimelineProperties()?.StartTime()?.Duration;
            session.TryChangePlaybackPositionAsync(start + ms as i64 * TICKS_PER_MS)?
        }
    };
    op.join()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn datetime_conversion_math() {
        assert_eq!(datetime_to_unix_ms(0), 0);
        assert_eq!(datetime_to_unix_ms(UNIX_EPOCH_TICKS), 0);
        assert_eq!(datetime_to_unix_ms(UNIX_EPOCH_TICKS + 15_000), 1);
        // 2024-01-01T00:00:00Z = 1_704_067_200_000 Unix ms.
        assert_eq!(datetime_to_unix_ms(UNIX_EPOCH_TICKS + 1_704_067_200_000 * TICKS_PER_MS), 1_704_067_200_000);
    }

    #[test]
    fn instant_anchor_guards() {
        let now = Instant::now();
        let now_ms = 1_704_067_200_000;
        assert_eq!(unix_ms_to_instant(0, now, now_ms), None);
        assert_eq!(unix_ms_to_instant(now_ms + 60_000, now, now_ms), None);
        assert_eq!(unix_ms_to_instant(now_ms - 2 * sirenuse_core::clock::MAX_STAMP_AGE_MS, now, now_ms), None);
        assert_eq!(unix_ms_to_instant(now_ms + 1_000, now, now_ms), Some(now));
        let past = unix_ms_to_instant(now_ms - 1_500, now, now_ms).unwrap();
        assert_eq!(now - past, Duration::from_millis(1_500));
    }

    #[test]
    fn image_sniffing() {
        assert!(is_image(&[0xFF, 0xD8, 0xFF, 0xE0]));
        assert!(is_image(b"RIFF\0\0\0\0WEBPVP8 "));
        assert!(!is_image(b"RIFF\0\0\0\0WAVE"));
        assert!(!is_image(b"<html>"));
    }

    #[test]
    fn snapshot_once_is_safe_without_players() {
        // Works with or without an active player; must never panic.
        let _ = snapshot_once(&["no-such-player-sirenuse".into()]).map(|s| assert!(s.is_none()));
    }
}
