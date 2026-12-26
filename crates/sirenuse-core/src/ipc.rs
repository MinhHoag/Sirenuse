//! Newline-delimited JSON IPC between the daemon and `--settings` / `--status` processes
//! over `127.0.0.1`, authenticated by a per-run token stored in `ipc.json`.

use crate::model::{PlaybackStatus, Track};
use crate::settings::Settings;
use crate::smart_policy::IslandState;
use crate::store;
use ring::rand::{SecureRandom, SystemRandom};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::collections::hash_map::RandomState;
use std::hash::BuildHasher;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::path::PathBuf;
use std::time::{Duration, Instant, SystemTime};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "cmd", rename_all = "snake_case")]
pub enum MediaCommand {
    PlayPause,
    Play,
    Pause,
    Next,
    Previous,
    Seek { position_ms: u64 },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum IpcRequest {
    Status,
    GetState,
    Preview { enabled: bool },
    Stage { revision: u64 },
    PatchSettings {
        patch: serde_json::Value,
    },
    ResetSettings,
    RestartDaemon,
    ImportLocalLyrics {
        path: PathBuf,
    },
    ClearTrackOffsets,
    Media {
        command: MediaCommand,
    },
    /// Live preview of edited settings; the daemon applies without saving.
    ApplySettings {
        settings: Settings,
    },
    /// Settings were saved to disk; the daemon reloads them.
    ReloadSettings,
    ToggleControls,
    ToggleMode,
    Shutdown,
    AdjustOffset {
        delta_ms: i32,
    },
    ResetOffset,
    RefetchLyrics,
    SelectMediaSource {
        app_id: Option<String>,
    },
    CheckForUpdates,
    InstallUpdate,
    Quit,
}

/// Request plus the auth token, one JSON object per line.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct IpcEnvelope {
    pub token: String,
    pub request: IpcRequest,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum IpcResponse {
    Ok,
    Status {
        status: DaemonStatus,
    },
    Stage {
        status: DaemonStatus,
        revision: u64,
        lyrics: Option<crate::model::Lyrics>,
        art: Option<Vec<u8>>,
        settings: Option<Settings>,
        lyric_position_ms: u64,
    },
    State {
        status: DaemonStatus,
        settings: Settings,
        installed_fonts: Vec<String>,
        monitors: Vec<MonitorInfo>,
    },
    Error {
        message: String,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MonitorInfo {
    pub id: isize,
    pub name: String,
    pub bounds: crate::smart_policy::Rect,
    pub work_area: crate::smart_policy::Rect,
    pub dpi: u32,
    pub is_primary: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct HotkeyStatus {
    pub toggle_controls: bool,
    pub toggle_fullscreen: bool,
    #[serde(default)]
    pub toggle_mini: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UpdatePhase {
    #[default]
    Idle,
    Checking,
    UpToDate,
    Available,
    Updating,
    Restarting,
    Error,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct UpdateStatus {
    pub phase: UpdatePhase,
    pub current_version: String,
    pub latest_version: Option<String>,
    pub release_url: Option<String>,
    pub release_notes: Option<String>,
    pub can_install: bool,
    pub message: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct MediaSourceInfo {
    pub app_id: String,
    pub display_name: String,
    pub title: String,
    pub artist: String,
    pub status: PlaybackStatus,
    pub is_browser: bool,
    pub allowed: bool,
    pub active: bool,
    pub pinned: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DaemonStatus {
    #[serde(default)]
    pub media_sources: Vec<MediaSourceInfo>,
    #[serde(default)]
    pub pinned_source: Option<String>,
    #[serde(default)]
    pub lyrics_source: Option<String>,
    #[serde(default)]
    pub lyrics_sync: String,
    #[serde(default)]
    pub lyrics_line_count: usize,
    #[serde(default)]
    pub active_line_text: Option<String>,
    #[serde(default)]
    pub hotkey_status: HotkeyStatus,
    #[serde(default)]
    pub update: UpdateStatus,
    pub click_through: bool,
    pub mode: crate::settings::BehaviorMode,
    pub fps_cap: u32,
    pub duration_ms: u64,
    pub lyrics_status: String,
    pub pid: u32,
    pub version: String,
    pub track: Option<Track>,
    #[serde(rename = "playback_status")]
    pub playback: PlaybackStatus,
    pub position_ms: u64,
    #[serde(rename = "state")]
    pub island: IslandState,
    pub lyrics_provider: Option<String>,
    pub offset_ms: i32,
}

/// Where the running daemon listens, published in `%LOCALAPPDATA%\Sirenuse\ipc.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IpcEndpoint {
    pub port: u16,
    pub token: String,
}

impl IpcEndpoint {
    pub fn default_path() -> PathBuf {
        store::data_dir().join("ipc.json")
    }

    /// New endpoint for `port` with a CSPRNG per-run token.
    pub fn with_random_token(port: u16) -> Self {
        let mut bytes = [0u8; 16];
        let token = if SystemRandom::new().fill(&mut bytes).is_ok() {
            let mut out = String::with_capacity(32);
            for b in bytes {
                use std::fmt::Write;
                let _ = write!(out, "{b:02x}");
            }
            out
        } else {
            let nanos = SystemTime::now()
                .duration_since(SystemTime::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos();
            (0..2)
                .map(|i| {
                    format!(
                        "{:016x}",
                        RandomState::new().hash_one((nanos, std::process::id(), i))
                    )
                })
                .collect()
        };
        Self { port, token }
    }

    pub fn load() -> Option<Self> {
        store::read_json(&Self::default_path())
    }

    pub fn save(&self) -> io::Result<()> {
        store::write_json_atomic(&Self::default_path(), self)
    }

    pub fn remove() -> io::Result<()> {
        match std::fs::remove_file(Self::default_path()) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        }
    }

    /// Sends one request and waits for the response line.
    pub fn send(&self, request: IpcRequest, timeout: Duration) -> io::Result<IpcResponse> {
        let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, self.port));
        let mut stream = TcpStream::connect_timeout(&addr, timeout)?;
        stream.set_read_timeout(Some(timeout))?;
        stream.set_write_timeout(Some(timeout))?;
        write_line(
            &mut stream,
            &IpcEnvelope {
                token: self.token.clone(),
                request,
            },
        )?;
        read_line(&mut BufReader::new(stream))
    }
}

/// Sends a request to the running daemon, if any.
pub fn send_request(request: IpcRequest) -> io::Result<IpcResponse> {
    IpcEndpoint::load()
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "Sirenuse is not running"))?
        .send(request, Duration::from_secs(2))
}

/// Writes `value` as one JSON line.
pub fn write_line<T: Serialize>(w: &mut impl Write, value: &T) -> io::Result<()> {
    let mut buf = serde_json::to_vec(value)?;
    buf.push(b'\n');
    w.write_all(&buf)?;
    w.flush()
}

/// Reads a bounded request, observing shutdown between short socket waits.
pub fn read_request<T: DeserializeOwned>(
    stream: &mut TcpStream,
    stop: &std::sync::atomic::AtomicBool,
) -> io::Result<T> {
    stream.set_read_timeout(Some(Duration::from_millis(50)))?;
    let deadline = Instant::now() + Duration::from_millis(1000);
    let mut bytes = Vec::new();
    loop {
        if stop.load(std::sync::atomic::Ordering::Relaxed) {
            return Err(io::ErrorKind::Interrupted.into());
        }
        if Instant::now() >= deadline {
            return Err(io::ErrorKind::TimedOut.into());
        }
        let mut chunk = [0u8; 1024];
        match stream.read(&mut chunk) {
            Ok(0) => return Err(io::ErrorKind::UnexpectedEof.into()),
            Ok(n) => {
                if Instant::now() >= deadline {
                    return Err(io::ErrorKind::TimedOut.into());
                }
                let end = chunk[..n].iter().position(|&b| b == b'\n');
                bytes.extend_from_slice(&chunk[..end.unwrap_or(n)]);
                if bytes.len() >= 65536 {
                    return Err(io::ErrorKind::InvalidData.into());
                }
                if end.is_some() {
                    return Ok(serde_json::from_slice(&bytes)?);
                }
            }
            Err(e)
                if matches!(
                    e.kind(),
                    io::ErrorKind::TimedOut
                        | io::ErrorKind::WouldBlock
                        | io::ErrorKind::Interrupted
                ) => {}
            Err(e) => return Err(e),
        }
    }
}

/// Reads one JSON line. EOF before a line is `UnexpectedEof`.
pub fn read_line<T: DeserializeOwned>(r: &mut impl BufRead) -> io::Result<T> {
    let mut line = String::new();
    if r.read_line(&mut line)? == 0 {
        return Err(io::ErrorKind::UnexpectedEof.into());
    }
    Ok(serde_json::from_str(&line)?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    fn status() -> DaemonStatus {
        DaemonStatus {
            media_sources: Vec::new(),
            pinned_source: None,
            lyrics_source: None,
            lyrics_sync: "none".into(),
            lyrics_line_count: 0,
            active_line_text: None,
            hotkey_status: HotkeyStatus::default(),
            update: UpdateStatus::default(),
            click_through: true,
            mode: crate::settings::BehaviorMode::InvertedSmart,
            fps_cap: 30,
            duration_ms: 0,
            lyrics_status: "pending".into(),
            pid: 42,
            version: "0.1.0".into(),
            track: Some(Track {
                title: "Song".into(),
                artist: "Artist".into(),
                ..Track::default()
            }),
            playback: PlaybackStatus::Playing,
            position_ms: 1234,
            island: IslandState::LyricsPill,
            lyrics_provider: Some("lrclib".into()),
            offset_ms: -100,
        }
    }

    #[test]
    fn requests_roundtrip_as_single_lines() {
        let requests = [
            IpcRequest::Status,
            IpcRequest::Media {
                command: MediaCommand::Seek {
                    position_ms: 90_000,
                },
            },
            IpcRequest::ApplySettings {
                settings: Settings::default(),
            },
            IpcRequest::AdjustOffset { delta_ms: -100 },
            IpcRequest::Quit,
        ];
        for request in requests {
            let env = IpcEnvelope {
                token: "t".into(),
                request,
            };
            let mut buf = Vec::new();
            write_line(&mut buf, &env).unwrap();
            assert_eq!(buf.iter().filter(|&&b| b == b'\n').count(), 1);
            assert_eq!(read_line::<IpcEnvelope>(&mut buf.as_slice()).unwrap(), env);
        }
    }

    #[test]
    fn state_commands_roundtrip_and_status_accepts_old_fields() {
        for request in [IpcRequest::GetState, IpcRequest::ClearTrackOffsets, IpcRequest::RefetchLyrics, IpcRequest::SelectMediaSource { app_id: Some("Spotify.exe".into()) }, IpcRequest::SelectMediaSource { app_id: None }, IpcRequest::CheckForUpdates, IpcRequest::InstallUpdate, IpcRequest::ResetSettings, IpcRequest::RestartDaemon, IpcRequest::ImportLocalLyrics { path: PathBuf::from("lyrics.lrc") }, IpcRequest::PatchSettings { patch: serde_json::json!({"typography":{"estimate_words":false}}) }] {
            let json = serde_json::to_string(&request).unwrap();
            assert_eq!(serde_json::from_str::<IpcRequest>(&json).unwrap(), request);
        }
        let mut value = serde_json::to_value(status()).unwrap();
        for field in ["media_sources", "pinned_source", "lyrics_source", "lyrics_sync", "lyrics_line_count", "active_line_text", "hotkey_status", "update"] { value.as_object_mut().unwrap().remove(field); }
        let old: DaemonStatus = serde_json::from_value(value).unwrap();
        assert!(old.media_sources.is_empty());
        assert_eq!(old.pinned_source, None);
        assert_eq!(old.lyrics_line_count, 0);
        assert_eq!(old.hotkey_status, HotkeyStatus::default());
        assert_eq!(old.update.phase, UpdatePhase::Idle);
    }

    #[test]
    fn wire_format_is_tagged_snake_case() {
        let json = serde_json::to_string(&IpcRequest::Media {
            command: MediaCommand::PlayPause,
        })
        .unwrap();
        assert_eq!(json, r#"{"type":"media","command":{"cmd":"play_pause"}}"#);
        let resp: IpcResponse =
            serde_json::from_str(r#"{"type":"error","message":"bad token"}"#).unwrap();
        assert_eq!(
            resp,
            IpcResponse::Error {
                message: "bad token".into()
            }
        );
    }

    #[test]
    fn read_line_reports_eof_and_garbage() {
        assert_eq!(
            read_line::<IpcResponse>(&mut &b""[..]).unwrap_err().kind(),
            io::ErrorKind::UnexpectedEof
        );
        assert_eq!(
            read_line::<IpcResponse>(&mut &b"{oops\n"[..])
                .unwrap_err()
                .kind(),
            io::ErrorKind::InvalidData
        );
    }

    #[test]
    fn tokens_are_long_and_unique() {
        let a = IpcEndpoint::with_random_token(1);
        let b = IpcEndpoint::with_random_token(1);
        assert_eq!(a.token.len(), 32);
        assert_ne!(a.token, b.token);
    }

    #[test]
    fn client_talks_to_a_local_server() {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let endpoint = IpcEndpoint::with_random_token(listener.local_addr().unwrap().port());
        let token = endpoint.token.clone();
        let server = std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let env: IpcEnvelope = read_line(&mut reader).unwrap();
            let resp = if env.token != token {
                IpcResponse::Error {
                    message: "bad token".into(),
                }
            } else {
                IpcResponse::Status { status: status() }
            };
            write_line(&mut &stream, &resp).unwrap();
        });
        let resp = endpoint
            .send(IpcRequest::Status, Duration::from_secs(2))
            .unwrap();
        server.join().unwrap();
        assert_eq!(resp, IpcResponse::Status { status: status() });
    }

    #[test]
    fn dribbling_request_observes_shutdown_and_total_deadline() {
        for shutdown in [true, false] {
            let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
            let address = listener.local_addr().unwrap();
            let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
            let flag = stop.clone();
            let server = std::thread::spawn(move || {
                let (mut stream, _) = listener.accept().unwrap();
                read_request::<IpcEnvelope>(&mut stream, &flag)
                    .unwrap_err()
                    .kind()
            });
            let mut client = TcpStream::connect(address).unwrap();
            let writer = std::thread::spawn(move || {
                for _ in 0..30 {
                    if client.write_all(b"x").is_err() {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(60));
                }
            });
            let start = Instant::now();
            if shutdown {
                std::thread::sleep(Duration::from_millis(120));
                stop.store(true, std::sync::atomic::Ordering::Relaxed);
            }
            assert_eq!(
                server.join().unwrap(),
                if shutdown {
                    io::ErrorKind::Interrupted
                } else {
                    io::ErrorKind::TimedOut
                }
            );
            assert!(start.elapsed() < Duration::from_millis(if shutdown { 500 } else { 1400 }));
            writer.join().unwrap();
        }
    }

    #[test]
    fn endpoint_json_roundtrip() {
        let path = store::test_path("ipc.json");
        let e = IpcEndpoint {
            port: 50_000,
            token: "abc".into(),
        };
        store::write_json_atomic(&path, &e).unwrap();
        assert_eq!(store::read_json::<IpcEndpoint>(&path), Some(e));
        std::fs::remove_file(path).unwrap();
    }
}
