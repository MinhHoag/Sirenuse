//! SMTC media session on a dedicated WinRT MTA worker thread.

use sirenuse_core::ipc::MediaSourceInfo;
use sirenuse_core::model::{PlaybackSnapshot, PlaybackStatus, Track};
pub use sirenuse_core::players::is_browser_app;
use sirenuse_core::players::{PlayerFilter, friendly_app_name};
use sirenuse_core::settings::PlayerFilterMode;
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
use windows::core::{Result, Interface, IUnknown};
use windows::Win32::Foundation::{HANDLE, CloseHandle, WAIT_OBJECT_0, ERROR_CANCELLED, ERROR_TIMEOUT};
use windows::Win32::System::Threading::{CreateEventW, SetEvent, WaitForMultipleObjects};
use std::sync::Arc;
use windows_future::{AsyncOperationCompletedHandler, IAsyncInfo, IAsyncOperation};

struct Event(HANDLE);
// SAFETY: kernel event handles support concurrent waits and signals; Arc owns their lifetime.
unsafe impl Send for Event {}
unsafe impl Sync for Event {}
impl Event {
    fn new() -> Result<Arc<Self>> {
        Ok(Arc::new(Self(unsafe { CreateEventW(None, true, false, None)? })))
    }
    fn signal(&self) { unsafe { let _ = SetEvent(self.0); } }
}
impl Drop for Event {
    fn drop(&mut self) { unsafe { let _ = CloseHandle(self.0); } }
}

fn wait_signal(complete: &Event, shutdown: &Event, timeout_ms: u32, cancel: impl FnOnce()) -> Result<()> {
    // Prioritize shutdown even if completion arrives simultaneously.
    let result = unsafe { WaitForMultipleObjects(&[shutdown.0, complete.0], false, timeout_ms) };
    if result.0 == WAIT_OBJECT_0.0 + 1 { return Ok(()); }
    cancel();
    Err(windows::core::Error::from_hresult(if result == WAIT_OBJECT_0 { ERROR_CANCELLED } else { ERROR_TIMEOUT }.to_hresult()))
}

fn wait_async<T: windows::core::RuntimeType + 'static>(op: IAsyncOperation<T>, shutdown: &Event) -> Result<T> {
    wait_async_timeout(op, shutdown, 2000)
}

fn wait_async_timeout<T: windows::core::RuntimeType + 'static>(
    op: IAsyncOperation<T>,
    shutdown: &Event,
    timeout_ms: u32,
) -> Result<T> {
    let complete = Event::new()?;
    let signal = complete.clone();
    op.SetCompleted(&AsyncOperationCompletedHandler::new(move |_, _| { signal.signal(); Ok(()) }))?;
    wait_signal(&complete, shutdown, timeout_ms, || {
        if let Ok(info) = op.cast::<IAsyncInfo>() { let _ = info.Cancel(); }
    })?;
    op.GetResults()
}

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
const TRANSITION_POLL: Duration = Duration::from_millis(240);

fn needs_followup(before: Option<&PlaybackSnapshot>, after: Option<&PlaybackSnapshot>) -> bool {
    match (before, after) {
        (Some(a),Some(b)) => a.track.key()!=b.track.key() || a.status!=b.status ||
            (a.track.key()==b.track.key() && b.position_ms.saturating_add(1500)<a.position_ms && b.position_ms<3000),
        (Some(_),None) | (None,Some(_)) => true,
        _=>false,
    }
}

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
    /// Currently discoverable Windows SMTC sessions plus active pin (if still alive).
    Sources {
        sources: Vec<MediaSourceInfo>,
        pinned: Option<String>,
    },
}

enum Msg {
    Refresh,
    Command(MediaCommand),
    Filter(PlayerFilter),
    Pin(Option<String>),
    Shutdown,
}

/// Owns the worker thread. Dropping it stops the thread and unsubscribes every event.
pub struct SmtcWorker {
    tx: Sender<Msg>,
    thread: Option<JoinHandle<()>>,
    shutdown: Arc<Event>,
}

impl SmtcWorker {
    /// Starts the worker. `sink` runs on the worker thread and must not block.
    pub fn spawn(
        filter: PlayerFilter,
        sink: impl FnMut(SmtcEvent) + Send + 'static,
    ) -> Self {
        let (tx, rx) = mpsc::channel();
        let worker_tx = tx.clone();
        let shutdown = Event::new().expect("create SMTC shutdown event");
        let worker_shutdown = shutdown.clone();
        let thread = std::thread::Builder::new()
            .name("sirenuse-smtc".into())
            .spawn(move || {
                Worker::new(filter, worker_tx, Box::new(sink), worker_shutdown).run(rx)
            })
            .expect("spawn SMTC thread");
        Self { tx, thread: Some(thread), shutdown }
    }

    pub fn command(&self, cmd: MediaCommand) {
        let _ = self.tx.send(Msg::Command(cmd));
    }

    pub fn set_player_filter(&self, filter: PlayerFilter) {
        let _ = self.tx.send(Msg::Filter(filter));
    }

    pub fn set_pinned_source(&self, app_id: Option<String>) {
        let _ = self.tx.send(Msg::Pin(app_id));
    }
}

impl Drop for SmtcWorker {
    fn drop(&mut self) {
        self.shutdown.signal();
        let _ = self.tx.send(Msg::Shutdown);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// One blocking reading of the selected session, for tests and diagnostics.
/// Call it from an MTA or plain worker thread, never from a UI (STA) thread.
pub fn snapshot_once(preferred_players: &[String]) -> Result<Option<PlaybackSnapshot>> {
    let shutdown = Event::new()?;
    let manager = wait_async(Manager::RequestAsync()?, &shutdown)?;
    select_session(&manager, preferred_players, false)?.map(|s| read_snapshot(&s, &shutdown)).transpose()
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
    identity: usize,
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

const NON_SELECTED_META_TTL: Duration = Duration::from_secs(5);

struct CachedMeta {
    status: PlaybackStatus,
    title: String,
    artist: String,
    fetched_at: Instant,
}

fn can_reuse_cached_meta(
    cached_status: PlaybackStatus,
    current_status: PlaybackStatus,
    age: Duration,
    force_refresh: bool,
) -> bool {
    !force_refresh && cached_status == current_status && age < NON_SELECTED_META_TTL
}

struct Worker {
    filter: PlayerFilter,
    pinned: Option<String>,
    tx: Sender<Msg>,
    sink: Box<dyn FnMut(SmtcEvent) + Send>,
    manager: Option<(Manager, [i64; 2])>,
    subscription: Option<Subscription>,
    last: Option<Option<PlaybackSnapshot>>,
    last_sources: Option<(Vec<MediaSourceInfo>, Option<String>)>,
    metadata_cache: std::collections::HashMap<usize, CachedMeta>,
    artwork_track: Option<Track>,
    artwork_retry_at: Option<Instant>,
    shutdown: Arc<Event>,
}

impl Worker {
    fn new(
        filter: PlayerFilter,
        tx: Sender<Msg>,
        sink: Box<dyn FnMut(SmtcEvent) + Send>,
        shutdown: Arc<Event>,
    ) -> Self {
        Self {
            filter,
            pinned: None,
            tx,
            sink,
            manager: None,
            subscription: None,
            last: None,
            last_sources: None,
            metadata_cache: std::collections::HashMap::new(),
            artwork_track: None,
            artwork_retry_at: None,
            shutdown,
        }
    }

    fn run(mut self, rx: Receiver<Msg>) {
        // SAFETY: this thread is dedicated to WinRT; S_FALSE / already-MTA are fine.
        let _ = unsafe { RoInitialize(RO_INIT_MULTITHREADED) };
        let mut followup_until=Instant::now();
        let mut reacquire_at=None;
        loop {
            let now=Instant::now();
            let playing=self.last.as_ref().and_then(Option::as_ref).is_some_and(|s|s.status==PlaybackStatus::Playing);
            let timeout=if now<followup_until {TRANSITION_POLL} else if playing {Duration::from_millis(950)} else {POLL};
            let msg = match rx.recv_timeout(timeout) {
                Ok(m) => m,
                Err(RecvTimeoutError::Timeout) => Msg::Refresh,
                Err(RecvTimeoutError::Disconnected) => break,
            };
            // Coalesce event bursts into one refresh, but never swallow shutdown or commands.
            if !std::iter::once(msg).chain(rx.try_iter()).all(|m| self.handle(m)) {
                break;
            }
            // A player may announce pause or rewind before updating metadata, then omit
            // the next media event. Re-read promptly and renew a stale subscription once.
            let before=self.last.clone().flatten();
            if reacquire_at.is_some_and(|t|Instant::now()>=t) {
                self.reset();
                reacquire_at=None;
            }
            if self.refresh().is_err() {
                self.reset();
                followup_until=Instant::now()+Duration::from_secs(2);
            } else {
                let after=self.last.as_ref().and_then(Option::as_ref);
                if needs_followup(before.as_ref(),after) {
                    followup_until=Instant::now()+Duration::from_secs(3);
                    reacquire_at=after.filter(|s|s.status!=PlaybackStatus::Playing).map(|_|Instant::now()+Duration::from_millis(650));
                }
            }
        }
        self.reset();
    }

    /// Applies one message; `false` means shut down.
    fn handle(&mut self, msg: Msg) -> bool {
        match msg {
            Msg::Shutdown => return false,
            Msg::Command(cmd) => {
                let _ = self.refresh();
                if let Some(s) = &self.subscription {
                    let _ = send_command(&s.session, cmd, &self.shutdown);
                }
            }
            Msg::Filter(filter) => {
                self.filter = filter;
            }
            Msg::Pin(app_id) => {
                self.pinned = app_id.map(|s| s.trim().to_owned()).filter(|s| !s.is_empty());
            }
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
            let m = wait_async(Manager::RequestAsync()?, &self.shutdown)?;
            let tokens = [
                m.CurrentSessionChanged(&self.handler())?,
                m.SessionsChanged(&self.handler())?,
            ];
            self.manager = Some((m, tokens));
        }
        let Some(manager) = self.manager.as_ref().map(|(m, _)| m.clone()) else {
            return Ok(());
        };
        let (session, sources) = self.inspect_sessions(&manager)?;
        let source_state = (sources, self.pinned.clone());
        if self.last_sources.as_ref() != Some(&source_state) {
            (self.sink)(SmtcEvent::Sources {
                sources: source_state.0.clone(),
                pinned: source_state.1.clone(),
            });
            self.last_sources = Some(source_state);
        }

        let identity = session.as_ref().map(|s| s.cast::<IUnknown>().map(|identity| identity.as_raw() as usize)).transpose()?;
        if self.subscription.as_ref().map(|s| s.identity) != identity {
            self.subscription = None;
            if let (Some(session), Some(identity)) = (session.clone(), identity) {
                let tokens = [
                    session.MediaPropertiesChanged(&self.handler())?,
                    session.PlaybackInfoChanged(&self.handler())?,
                    session.TimelinePropertiesChanged(&self.handler())?,
                ];
                self.subscription = Some(Subscription { session, identity, tokens });
            }
        }

        let snap = session.as_ref().map(|s| read_snapshot(s, &self.shutdown)).transpose()?;
        if self.last.as_ref() != Some(&snap) {
            (self.sink)(SmtcEvent::Playback(snap.clone()));
            self.last = Some(snap.clone());
        }
        if let (Some(session), Some(snap)) = (&session, &snap) {
            self.update_artwork(session, &snap.track);
        }
        Ok(())
    }

    fn inspect_sessions(
        &mut self,
        manager: &Manager,
    ) -> Result<(Option<Session>, Vec<MediaSourceInfo>)> {
        let current_id = manager
            .GetCurrentSession()
            .ok()
            .and_then(|s| s.SourceAppUserModelId().ok())
            .map(|id| id.to_string());
        let sessions = manager.GetSessions()?;
        let count = sessions.Size()?;
        let now = Instant::now();
        let mut seen_ids = std::collections::HashSet::with_capacity(count as usize);
        let mut entries: Vec<(Session, SessionCandidate, String, String)> =
            Vec::with_capacity(count as usize);
        for i in 0..count {
            let Ok(s) = sessions.GetAt(i) else { continue };
            let Ok(app_id) = s.SourceAppUserModelId().map(|id| id.to_string()) else {
                continue;
            };
            let id = s.cast::<IUnknown>().ok().map(|u| u.as_raw() as usize);
            if let Some(id) = id {
                seen_ids.insert(id);
            }
            let status = session_status(&s);
            let allowed = self.filter.allows(&app_id);
            let is_current = current_id
                .as_deref()
                .is_some_and(|cid| cid.eq_ignore_ascii_case(&app_id));
            let force_refresh = is_current
                || self
                    .pinned
                    .as_deref()
                    .is_some_and(|p| p.eq_ignore_ascii_case(&app_id))
                || self
                    .subscription
                    .as_ref()
                    .is_some_and(|sub| Some(sub.identity) == id);
            let (title, artist) = if let Some(cached) = id
                .and_then(|key| self.metadata_cache.get(&key))
                .filter(|c| {
                    can_reuse_cached_meta(
                        c.status,
                        status,
                        now.saturating_duration_since(c.fetched_at),
                        force_refresh,
                    )
                }) {
                (cached.title.clone(), cached.artist.clone())
            } else {
                let fetched = s
                    .TryGetMediaPropertiesAsync()
                    .ok()
                    .and_then(|op| wait_async_timeout(op, &self.shutdown, 300).ok())
                    .map_or_else(
                        || (String::new(), String::new()),
                        |media| {
                            (
                                media.Title().map(|t| t.to_string()).unwrap_or_default(),
                                media.Artist().map(|a| a.to_string()).unwrap_or_default(),
                            )
                        },
                    );
                if let Some(key) = id {
                    self.metadata_cache.insert(
                        key,
                        CachedMeta {
                            status,
                            title: fetched.0.clone(),
                            artist: fetched.1.clone(),
                            fetched_at: now,
                        },
                    );
                }
                fetched
            };
            entries.push((
                s,
                SessionCandidate {
                    app_id,
                    status,
                    allowed,
                    is_current,
                },
                title,
                artist,
            ));
        }
        self.metadata_cache.retain(|id, _| seen_ids.contains(id));
        let candidates: Vec<SessionCandidate> = entries.iter().map(|(_, c, _, _)| c.clone()).collect();
        let (selected_idx, pin_active) = pick_session_index(&candidates, self.pinned.as_deref());
        if self.pinned.is_some() && !pin_active {
            self.pinned = None;
        }
        let selected = selected_idx.map(|idx| entries[idx].0.clone());
        let mut sources: Vec<MediaSourceInfo> = entries
            .into_iter()
            .enumerate()
            .map(|(idx, (_, c, title, artist))| {
                let active = selected_idx == Some(idx);
                MediaSourceInfo {
                    display_name: friendly_app_name(&c.app_id),
                    is_browser: is_browser_app(&c.app_id),
                    pinned: active && pin_active,
                    active,
                    allowed: c.allowed,
                    status: c.status,
                    app_id: c.app_id,
                    title,
                    artist,
                }
            })
            .collect();
        sources.sort_by(|a, b| {
            (a.status != PlaybackStatus::Playing)
                .cmp(&(b.status != PlaybackStatus::Playing))
                .then_with(|| a.is_browser.cmp(&b.is_browser))
                .then_with(|| {
                    a.display_name
                        .to_ascii_lowercase()
                        .cmp(&b.display_name.to_ascii_lowercase())
                })
                .then_with(|| a.app_id.to_ascii_lowercase().cmp(&b.app_id.to_ascii_lowercase()))
        });
        Ok((selected, sources))
    }

    fn update_artwork(&mut self, session: &Session, track: &Track) {
        let new_track = self.artwork_track.as_ref() != Some(track);
        let retry_due = self.artwork_retry_at.is_some_and(|t| Instant::now() >= t);
        if !new_track && !retry_due {
            return;
        }
        let bytes = read_artwork(session, &self.shutdown);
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

pub fn session_allowed(app_id: &str, preferred_players: &[String], ignore_browsers: bool) -> bool {
    PlayerFilter {
        mode: PlayerFilterMode::All,
        disabled_curated_players: Vec::new(),
        preferred_players: preferred_players.to_vec(),
        ignore_browsers,
    }
    .allows(app_id)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionCandidate {
    pub app_id: String,
    pub status: PlaybackStatus,
    pub allowed: bool,
    pub is_current: bool,
}

/// Picks the active session index. An explicit pin overrides `allowed` (so browsers can be
/// followed on demand) and reports whether the pin matched a live session.
pub fn pick_session_index(
    candidates: &[SessionCandidate],
    pinned: Option<&str>,
) -> (Option<usize>, bool) {
    if let Some(pin) = pinned.map(str::trim).filter(|s| !s.is_empty()) {
        let playing_pin = candidates
            .iter()
            .position(|c| c.app_id.eq_ignore_ascii_case(pin) && c.status == PlaybackStatus::Playing);
        let any_pin = playing_pin.or_else(|| {
            candidates
                .iter()
                .position(|c| c.app_id.eq_ignore_ascii_case(pin))
        });
        if let Some(idx) = any_pin {
            return (Some(idx), true);
        }
    }
    let idx = candidates
        .iter()
        .position(|c| c.is_current && c.allowed && c.status == PlaybackStatus::Playing)
        .or_else(|| {
            candidates
                .iter()
                .position(|c| c.allowed && c.status == PlaybackStatus::Playing)
        })
        .or_else(|| candidates.iter().position(|c| c.is_current && c.allowed))
        .or_else(|| candidates.iter().position(|c| c.allowed));
    (idx, false)
}

fn session_status(session: &Session) -> PlaybackStatus {
    match session.GetPlaybackInfo().and_then(|i| i.PlaybackStatus()) {
        Ok(WinStatus::Playing) => PlaybackStatus::Playing,
        Ok(WinStatus::Paused) => PlaybackStatus::Paused,
        _ => PlaybackStatus::Stopped,
    }
}

/// Prefers the current session while it plays, else any playing session, else the current one.
fn select_session(manager: &Manager, players: &[String], ignore_browsers: bool) -> Result<Option<Session>> {
    let allowed = |s: &Session| {
        s.SourceAppUserModelId()
            .is_ok_and(|id| session_allowed(&id.to_string(), players, ignore_browsers))
    };
    let playing = |s: &Session| session_status(s) == PlaybackStatus::Playing;
    let current = manager.GetCurrentSession().ok().filter(allowed);
    if let Some(c) = current.as_ref().filter(|c| playing(c)) {
        return Ok(Some(c.clone()));
    }
    let sessions = manager.GetSessions()?;
    let candidates: Vec<Session> = (0..sessions.Size()?).filter_map(|i| sessions.GetAt(i).ok()).filter(allowed).collect();
    Ok(candidates.iter().find(|s| playing(s)).cloned().or(current).or_else(|| candidates.into_iter().next()))
}

fn read_snapshot(session: &Session, shutdown: &Event) -> Result<PlaybackSnapshot> {
    let media = wait_async(session.TryGetMediaPropertiesAsync()?, shutdown)?;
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

fn read_artwork(session: &Session, shutdown: &Event) -> Option<Vec<u8>> {
    let thumb: IRandomAccessStreamReference = wait_async(session.TryGetMediaPropertiesAsync().ok()?, shutdown).ok()?.Thumbnail().ok()?;
    let stream = wait_async(thumb.OpenReadAsync().ok()?, shutdown).ok()?;
    let size = stream.Size().ok()?;
    if size == 0 || size > MAX_ARTWORK_BYTES {
        return None;
    }
    let reader = DataReader::CreateDataReader(&stream).ok()?;
    if wait_async(reader.LoadAsync(size as u32).ok()?.cast::<IAsyncOperation<u32>>().ok()?, shutdown).ok()? as u64 != size {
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

fn send_command(session: &Session, cmd: MediaCommand, shutdown: &Event) -> Result<bool> {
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
    wait_async(op, shutdown)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stalled_wait_is_cancelled_on_shutdown_or_timeout() {
        for shutdown_now in [true, false] {
            let complete = Event::new().unwrap();
            let shutdown = Event::new().unwrap();
            if shutdown_now { shutdown.signal(); }
            let mut cancelled = false;
            let start = Instant::now();
            assert!(wait_signal(&complete, &shutdown, 30, || cancelled = true).is_err());
            assert!(cancelled);
            assert!(start.elapsed() < Duration::from_millis(200));
        }
    }

    #[test]
    fn async_wait_observes_shutdown_while_operation_is_pending() {
        let shutdown = Event::new().unwrap();
        let signal = shutdown.clone();
        let thread = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(20));
            signal.signal();
        });
        let operation = IAsyncOperation::<u32>::spawn(|| {
            std::thread::sleep(Duration::from_millis(250));
            Ok(42)
        });
        let start = Instant::now();
        assert!(wait_async(operation, &shutdown).is_err());
        assert!(start.elapsed() < Duration::from_millis(200));
        thread.join().unwrap();
    }

    #[test]
    fn missed_track_events_get_a_short_recheck_window() {
        let mut old=PlaybackSnapshot::default();
        old.track.title="stuck losing".into();
        old.status=PlaybackStatus::Playing;
        old.position_ms=170000;
        let mut next=old.clone();
        assert!(!needs_followup(Some(&old),Some(&next)));
        next.status=PlaybackStatus::Paused;
        assert!(needs_followup(Some(&old),Some(&next)));
        next.status=PlaybackStatus::Playing;
        next.position_ms=500;
        assert!(needs_followup(Some(&old),Some(&next)));
        next.track.title="Glimpse of Us".into();
        assert!(needs_followup(Some(&old),Some(&next)));
    }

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
    fn browser_filter_matches_browsers_without_blocking_music_apps() {
        for browser in [
            "chrome.exe",
            "Chrome",
            "Google.Chrome.AUMID",
            "msedge.exe",
            "MSEdge",
            "Microsoft.MicrosoftEdge_8wekyb3d8bbwe!MicrosoftEdge",
            "firefox.exe",
            "308046B0AF4A39CB",
            "Mozilla.Firefox_n80bbvh6b1yt2!App",
            "BraveSoftware.Brave-Browser",
            "brave.exe",
            "OperaSoftware.OperaGXWebBrowser",
            "opera_air.exe",
            "Vivaldi.exe",
            "TheBrowserCompany.Arc_ttt1ap7aakyb4!Arc",
            "arc.exe",
            "app.zen-browser.zen",
            "zen.exe",
            "waterfox.exe",
            "librewolf.exe",
        ] {
            assert!(is_browser_app(browser), "expected browser match for {browser}");
            assert!(!session_allowed(browser, &[], true), "expected blocked: {browser}");
            assert!(session_allowed(browser, &[], false), "expected allowed when off: {browser}");
        }
        for player in [
            "SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify",
            "Spotify.exe",
            "AppleInc.AppleMusicWin_nzyj5cx40ttqa!App",
            "TIDALMusic.TIDAL",
            "foobar2000.exe",
            "Microsoft.ZuneMusic_8wekyb3d8bbwe!Microsoft.ZuneMusic",
            "ArcadePlayer.exe",
        ] {
            assert!(!is_browser_app(player), "unexpected browser match for {player}");
            assert!(session_allowed(player, &[], true), "expected allowed: {player}");
        }
        let only_spotify = vec!["Spotify".to_string()];
        assert!(!session_allowed("chrome.exe", &only_spotify, false));
        assert!(session_allowed("Spotify.exe", &only_spotify, true));
        assert!(!session_allowed("Spotify!chrome.exe", &only_spotify, true));
    }

    #[test]
    fn pick_session_prefers_allowed_music_and_honors_pins() {
        let chrome = SessionCandidate {
            app_id: "chrome.exe".into(),
            status: PlaybackStatus::Playing,
            allowed: false,
            is_current: true,
        };
        let spotify = SessionCandidate {
            app_id: "Spotify.exe".into(),
            status: PlaybackStatus::Playing,
            allowed: true,
            is_current: false,
        };
        let apple = SessionCandidate {
            app_id: "AppleInc.AppleMusicWin!App".into(),
            status: PlaybackStatus::Paused,
            allowed: true,
            is_current: false,
        };
        let list = [chrome, spotify, apple];

        // Auto mode skips blocked browser even when Windows marks it current.
        assert_eq!(pick_session_index(&list, None), (Some(1), false));
        // Pinning a blocked browser overrides the browser filter.
        assert_eq!(pick_session_index(&list, Some("CHROME.EXE")), (Some(0), true));
        // Pinning a paused session holds it over a playing session.
        assert_eq!(
            pick_session_index(&list, Some("AppleInc.AppleMusicWin!App")),
            (Some(2), true)
        );
        // Missing pinned app falls back to auto and reports pin inactive.
        assert_eq!(pick_session_index(&list, Some("gone.exe")), (Some(1), false));
        // Empty list returns None.
        assert_eq!(pick_session_index(&[], Some("Spotify.exe")), (None, false));
    }

    #[test]
    fn metadata_cache_reuses_fresh_unchanged_inactive_entries() {
        assert!(can_reuse_cached_meta(
            PlaybackStatus::Paused,
            PlaybackStatus::Paused,
            Duration::from_secs(2),
            false
        ));
        assert!(!can_reuse_cached_meta(
            PlaybackStatus::Paused,
            PlaybackStatus::Playing,
            Duration::from_secs(1),
            false
        ));
        assert!(!can_reuse_cached_meta(
            PlaybackStatus::Paused,
            PlaybackStatus::Paused,
            NON_SELECTED_META_TTL,
            false
        ));
        assert!(!can_reuse_cached_meta(
            PlaybackStatus::Paused,
            PlaybackStatus::Paused,
            Duration::from_millis(10),
            true
        ));
    }

    #[test]
    fn snapshot_once_is_safe_without_players() {
        // Works with or without an active player; must never panic.
        let _ = snapshot_once(&["no-such-player-sirenuse".into()]).map(|s| assert!(s.is_none()));
    }
}
