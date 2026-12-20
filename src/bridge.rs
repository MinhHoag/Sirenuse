//! Receive timing only. The browser has no path to daemon commands or credentials.
use sirenuse_core::model::{PlaybackSnapshot, PlaybackStatus, TrackKey};
use std::{
    net::{Ipv4Addr, TcpListener, TcpStream},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};
use tungstenite::{
    Message, accept_hdr_with_config,
    handshake::server::{Request, Response},
    protocol::WebSocketConfig,
};

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Tick {
    title: String,
    artist: String,
    duration: u64,
    position: u64,
    rate: f64,
}

impl Tick {
    fn position_at(&self, snap: &PlaybackSnapshot, age: Duration) -> Option<u64> {
        let track = &snap.track;
        let app = track.source_app.to_ascii_lowercase();
        if age > Duration::from_millis(1600)
            || snap.status != PlaybackStatus::Playing
            || ![
                "chrome",
                "msedge",
                "microsoftedge",
                "brave",
                "chromium",
                "vivaldi",
                "opera",
            ]
            .iter()
            .any(|id| app.contains(id))
            || self.title.trim().is_empty()
            || self.artist.trim().is_empty()
            || self.duration == 0
            || self.position > self.duration
            || !(0.1..=4.0).contains(&self.rate)
            || (track.duration_ms != 0 && track.duration_ms.abs_diff(self.duration) > 2500)
            || (TrackKey::new(&self.artist, &self.title) != track.key()
                && !(sirenuse_core::match_track::title_matches(&self.title, &track.title)
                    && sirenuse_core::match_track::artist_matches(
                        &track.artist,
                        std::slice::from_ref(&self.artist),
                    )))
        {
            return None;
        }
        Some(
            self.position
                .saturating_add((age.as_secs_f64() * self.rate * 1000.) as u64)
                .min(self.duration),
        )
    }
}

fn valid_origin(origin: &str) -> bool {
    origin
        .strip_prefix("chrome-extension://")
        .is_some_and(|id| id.len() == 32 && id.bytes().all(|b| (b'a'..=b'p').contains(&b)))
}

type Latest = Arc<Mutex<Option<(Instant, Tick)>>>;
pub struct Bridge {
    latest: Latest,
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Bridge {
    pub fn new(port: u16) -> Self {
        let latest = Latest::default();
        let stop = Arc::new(AtomicBool::new(false));
        let flag = stop.clone();
        let timing = latest.clone();
        let thread = std::thread::spawn(move || {
            while !flag.load(Ordering::Relaxed) {
                let Ok(listener) = TcpListener::bind((Ipv4Addr::LOCALHOST, port)) else {
                    std::thread::park_timeout(Duration::from_secs(10));
                    continue;
                };
                if listener.set_nonblocking(true).is_err() {
                    break;
                }
                while !flag.load(Ordering::Relaxed) {
                    match listener.accept() {
                        Ok((stream, _)) => {
                            if Arc::strong_count(&timing) < 6 {
                                let slot = timing.clone();
                                let stop = flag.clone();
                                std::thread::spawn(move || receive(stream, slot, stop));
                            }
                        }
                        Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                            std::thread::park_timeout(Duration::from_millis(150))
                        }
                        Err(_) => break,
                    }
                }
            }
        });
        Self {
            latest,
            stop,
            thread: Some(thread),
        }
    }

    pub fn position(&self, snap: &PlaybackSnapshot, now: Instant) -> Option<u64> {
        let mut guard = self.latest.lock().ok()?;
        let (when, tick) = guard.as_ref()?;
        let result = tick.position_at(snap, now.saturating_duration_since(*when));
        if result.is_none() {
            *guard = None;
        }
        result
    }
}

impl Drop for Bridge {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            thread.thread().unpark();
            let _ = thread.join();
        }
    }
}

fn receive(stream: TcpStream, latest: Latest, stop: Arc<AtomicBool>) {
    let timeout = Some(Duration::from_secs(3));
    if stream.set_nonblocking(false).is_err()
        || stream.set_read_timeout(timeout).is_err()
        || stream.set_write_timeout(timeout).is_err()
    {
        return;
    }
    let config = WebSocketConfig::default()
        .read_buffer_size(4096)
        .write_buffer_size(1024)
        .max_frame_size(Some(4096))
        .max_message_size(Some(4096));
    let Ok(mut ws) = accept_hdr_with_config(
        stream,
        |req: &Request, resp: Response| {
            if req.uri().path() == "/timing"
                && req
                    .headers()
                    .get("origin")
                    .and_then(|v| v.to_str().ok())
                    .is_some_and(valid_origin)
            {
                Ok(resp)
            } else {
                Err(tungstenite::http::Response::builder()
                    .status(403)
                    .body(None)
                    .unwrap())
            }
        },
        Some(config),
    ) else {
        return;
    };
    while !stop.load(Ordering::Relaxed) {
        match ws.read() {
            Ok(Message::Text(json)) => {
                let Ok(tick) = serde_json::from_str::<Tick>(&json) else {
                    break;
                };
                if let Ok(mut slot) = latest.lock() {
                    *slot = Some((Instant::now(), tick));
                }
            }
            Ok(Message::Close(_)) => {
                let _ = ws.flush();
                break;
            }
            Ok(Message::Pong(_) | Message::Ping(_)) => {}
            _ => break,
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rejects_stale_different_and_native_sessions() {
        let now = Instant::now();
        let mut snap = PlaybackSnapshot::default();
        snap.track.title = "One".into();
        snap.track.artist = "Two".into();
        snap.track.source_app = "chrome.exe".into();
        snap.track.duration_ms = 120_000;
        snap.status = PlaybackStatus::Playing;
        let tick = Tick {
            title: "One".into(),
            artist: "Two".into(),
            duration: 120_000,
            position: 2300,
            rate: 1.0,
        };
        assert_eq!(
            tick.position_at(&snap, Duration::from_millis(80)),
            Some(2380)
        );
        assert_eq!(tick.position_at(&snap, Duration::from_secs(2)), None);
        snap.track.artist = "Three".into();
        assert_eq!(tick.position_at(&snap, now.elapsed()), None);
        snap.track.artist = "Two".into();
        snap.track.source_app = "Spotify.exe".into();
        assert_eq!(tick.position_at(&snap, now.elapsed()), None);
    }
    #[test]
    fn extension_round_trip() {
        use tungstenite::client::IntoClientRequest;
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let addr = listener.local_addr().unwrap();
        let latest = Latest::default();
        let slot = latest.clone();
        let server = std::thread::spawn(move || {
            receive(
                listener.accept().unwrap().0,
                slot,
                Arc::new(AtomicBool::new(false)),
            );
        });
        let mut request = format!("ws://{addr}/timing").into_client_request().unwrap();
        request.headers_mut().insert(
            "Origin",
            "chrome-extension://abcdefghijklmnopabcdefghijklmnop"
                .parse()
                .unwrap(),
        );
        let (mut ws, _) = tungstenite::client(request, TcpStream::connect(addr).unwrap()).unwrap();
        ws.send(Message::text(
            r#"{"title":"Song","artist":"Singer","duration":180000,"position":41321,"rate":1}"#,
        ))
        .unwrap();
        ws.close(None).unwrap();
        assert!(matches!(ws.read(), Ok(Message::Close(_))));
        server.join().unwrap();
        assert_eq!(latest.lock().unwrap().as_ref().unwrap().1.position, 41321);
    }

    #[test]
    fn web_pages_cannot_publish_timing() {
        assert!(!valid_origin("https://open.spotify.com"));
        assert!(!valid_origin("chrome-extension://bad"));
        assert!(valid_origin(
            "chrome-extension://abcdefghijklmnopabcdefghijklmnop"
        ));
    }
}
