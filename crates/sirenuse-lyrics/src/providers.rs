//! Native provider requests with bounded timeouts and independent backoff.
use reqwest::{Client, RequestBuilder, StatusCode};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sirenuse_core::{
    formats::*,
    lrc::{parse_lrc, parse_plain},
    match_track::*,
    model::{Lyrics, LyricsSourceInfo, Track},
    store,
};
use std::{
    collections::{HashMap, VecDeque},
    path::PathBuf,
    sync::Mutex,
    time::{Duration, Instant},
};

pub type ProviderResult = Result<Option<Lyrics>, ProviderError>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProviderError {
    pub message: String,
    pub skipped: bool,
}
impl ProviderError {
    fn error(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            skipped: false,
        }
    }
    fn skipped(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            skipped: true,
        }
    }
}
impl std::fmt::Display for ProviderError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}
impl std::error::Error for ProviderError {}

#[derive(Default, Serialize, Deserialize)]
struct Tokens {
    active: Option<String>,
    bad: VecDeque<String>,
}

pub struct Providers {
    client: Client,
    backoff: Mutex<HashMap<String, Instant>>,
    apple_ids: Mutex<HashMap<String, Option<u64>>>,
    tokens: tokio::sync::Mutex<Tokens>,
    token_path: PathBuf,
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}
fn s(value: &Value) -> &str {
    value.as_str().unwrap_or_default()
}
fn n(value: &Value) -> u64 {
    value.as_u64().unwrap_or_else(|| {
        value
            .as_f64()
            .filter(|n| n.is_finite() && *n > 0.0)
            .unwrap_or(0.0)
            .round() as u64
    })
}
fn list(value: &Value) -> &[Value] {
    value.as_array().map(Vec::as_slice).unwrap_or_default()
}
fn primary(track: &Track) -> &str {
    track.artist.split(',').next().unwrap_or_default().trim()
}
fn seconds(track: &Track) -> String {
    ((track.duration_ms as f64 / 1000.0).round() as u64).to_string()
}
fn found(lyrics: Lyrics) -> Option<Lyrics> {
    (lyrics.quality() > 0).then_some(lyrics)
}
fn candidate(title: &Value, artist: &Value, duration_ms: u64) -> Candidate {
    Candidate {
        title: s(title).into(),
        artists: vec![s(artist).into()],
        duration_ms,
    }
}

fn musixmatch_params(track: &Track, token: &str) -> Vec<(&'static str, String)> {
    let mut params = vec![
        ("format", "json".into()),
        ("namespace", "lyrics_richsynched".into()),
        ("subtitle_format", "mxm".into()),
        ("q_track", track.title.clone()),
        ("q_artist", primary(track).into()),
        ("q_artists", track.artist.clone()),
        ("app_id", "mac-ios-v2.0".into()),
        ("optional_calls", "track.richsync".into()),
        ("richsync_compact_type", "words".into()),
        ("usertoken", token.into()),
    ];
    if !track.album.is_empty() {
        params.push(("q_album", track.album.clone()));
    }
    if track.duration_ms > 0 {
        params.push(("q_duration", (track.duration_ms as f64 / 1000.0).to_string()));
        params.push(("f_subtitle_length", (track.duration_ms / 1000).to_string()));
    }
    params
}

const SPOTIFY_SHORT_DELTA_MS: u64 = 10_000;
const SPOTIFY_SHORT_TOLERANCE_MS: u64 = 1_500;

pub fn is_spotify(track: &Track) -> bool {
    track.source_app.to_ascii_lowercase().contains("spotify")
}

// A different outro or edit can still share the exact same sleeve. The fullscreen
// caller also checks the image against the player's thumbnail before replacing it.
fn cover_song<'a>(songs: &'a [Value], track: &Track) -> Option<&'a Value> {
    songs.iter().filter(|v| {
        s(&v["kind"]) == "song"
            && album_matches(&track.album, s(&v["collectionName"]))
            && same_song(track, &candidate(&v["trackName"], &v["artistName"], 0), 0)
    }).min_by_key(|v| track.duration_ms.abs_diff(n(&v["trackTimeMillis"])))
}

fn album_matches(track_album: &str, candidate_album: &str) -> bool {
    let strip = |s: &str| {
        let trimmed = s.trim();
        let lower = trimmed.to_ascii_lowercase();
        let base = if lower.ends_with(" - single") {
            &trimmed[..trimmed.len() - " - single".len()]
        } else if lower.ends_with(" - ep") {
            &trimmed[..trimmed.len() - " - ep".len()]
        } else {
            trimmed
        };
        normalize_title(base)
    };
    let wanted = normalize_title(track_album);
    !wanted.is_empty() && wanted == strip(candidate_album)
}

fn apple_id_key(track: &Track) -> String {
    format!("{}|{}|{}", name_key(track), track.album, track.duration_ms)
}

impl Providers {
    pub fn new(data_dir: &std::path::Path) -> Result<Self, reqwest::Error> {
        let token_path = data_dir.join("cache/musixmatch-token.json");
        Ok(Self {
            client: Client::builder()
                .user_agent("Sirenuse/0.1.0")
                .timeout(Duration::from_secs(7))
                .build()?,
            backoff: Mutex::default(),
            apple_ids: Mutex::default(),
            tokens: tokio::sync::Mutex::new(store::read_json(&token_path).unwrap_or_default()),
            token_path,
        })
    }

    fn paused(&self, id: &str) -> bool {
        lock(&self.backoff).get(id).is_some_and(|until| *until > Instant::now())
    }
    fn pause(&self, id: &str, seconds: u64) {
        lock(&self.backoff).insert(id.into(), Instant::now() + Duration::from_secs(seconds.min(86400)));
    }

    async fn response(&self, id: &str, request: RequestBuilder) -> Result<Option<reqwest::Response>, ProviderError> {
        let response = request
            .send()
            .await
            .map_err(|_| ProviderError::error(format!("{id}: network request failed or timed out")))?;
        let status = response.status();
        if status == StatusCode::NOT_FOUND {
            return Ok(None);
        }
        if matches!(status.as_u16(), 429 | 502 | 503 | 504) {
            let retry = response
                .headers()
                .get("retry-after")
                .and_then(|v| v.to_str().ok())
                .and_then(|v| v.parse::<u64>().ok())
                .filter(|n| *n > 0);
            let seconds = match id {
                "musixmatch" | "netease" => 300,
                "unison" => 60,
                "lrclib" => retry.unwrap_or(60),
                "itunes" => 60,
                _ => retry.unwrap_or(5).clamp(3, 30),
            };
            self.pause(id, seconds);
            return Err(ProviderError::skipped(format!(
                "{id}: HTTP {status}, paused {seconds}s"
            )));
        }
        if id == "itunes" && status == StatusCode::FORBIDDEN {
            self.pause(id, 60);
            return Err(ProviderError::skipped("iTunes: paused 60s"));
        }
        if !status.is_success() {
            return Err(ProviderError::error(format!("{id}: HTTP {status}")));
        }
        Ok(Some(response))
    }

    async fn json(&self, id: &str, request: RequestBuilder) -> Result<Option<Value>, ProviderError> {
        let Some(response) = self.response(id, request).await? else {
            return Ok(None);
        };
        response
            .json()
            .await
            .map(Some)
            .map_err(|_| ProviderError::error(format!("{id}: invalid JSON")))
    }

    pub async fn fetch(&self, id: &str, track: &Track) -> ProviderResult {
        if self.paused(id) {
            return Err(ProviderError::skipped(format!("{id}: backoff active")));
        }
        if track.title.trim().is_empty() {
            return Err(ProviderError::skipped("Missing track title"));
        }
        let mut result = match id {
            "paxsenix" => self.paxsenix(track).await,
            "amll" => self.amll(track).await,
            "lyricsplus" => self.lyricsplus(track).await,
            "unison" => self.unison(track).await,
            "musixmatch" => self.musixmatch(track).await,
            "netease" => self.netease(track).await,
            "lrclib" => self.lrclib(track).await,
            _ => Err(ProviderError::skipped(format!("Unknown provider: {id}"))),
        };
        if let Ok(Some(lyrics)) = &mut result {
            lyrics.source = Some(LyricsSourceInfo {
                provider: id.into(),
                imported: false,
            });
        }
        result
    }

    async fn itunes_search(&self, track: &Track, country: &str) -> Result<Option<Value>, ProviderError> {
        if self.paused("itunes") {
            return Err(ProviderError::skipped("iTunes backoff active"));
        }
        self.json(
            "itunes",
            self.client.get("https://itunes.apple.com/search").query(&[
                ("term", format!("{} {}", track.title, primary(track))),
                ("entity", "song".into()),
                ("country", country.into()),
                ("limit", "15".into()),
            ]),
        )
        .await
    }

    /// Only use the exact album edition. A best-effort song match can have a different cover.
    pub async fn album_cover(&self, track: &Track) -> Option<Vec<u8>> {
        let search = self.itunes_search(track, "us").await.ok()??;
        let song = cover_song(list(&search["results"]), track)?;
        let url = s(&song["artworkUrl100"]);
        let (base, _) = url.rsplit_once('/')?;
        if !base.starts_with("https://") || !base.split('/').nth(2)?.ends_with(".mzstatic.com") {
            return None;
        }
        let mut response = self.client.get(format!("{base}/1600x1600bb.jpg"))
            .send().await.ok()?.error_for_status().ok()?;
        let mut bytes = Vec::new();
        while let Some(chunk) = response.chunk().await.ok()? {
            if bytes.len() + chunk.len() > 6 * 1024 * 1024 { return None; }
            bytes.extend_from_slice(&chunk);
        }
        Some(bytes)
    }

    async fn apple_id(&self, track: &Track) -> Result<Option<u64>, ProviderError> {
        let key = apple_id_key(track);
        if let Some(id) = lock(&self.apple_ids).get(&key).copied() {
            return Ok(id);
        }
        let mut id = None;
        for country in ["us", "vn"] {
            let Some(search) = self.itunes_search(track, country).await? else {
                continue;
            };
            id = pick_itunes_song(list(&search["results"]), track).and_then(|v| v["trackId"].as_u64());
            if id.is_some() {
                break;
            }
        }
        let mut ids = lock(&self.apple_ids);
        if ids.len() >= 150 {
            ids.clear();
        }
        ids.insert(key, id);
        Ok(id)
    }

    /// Recover a duration only when catalog metadata identifies the same recording.
    pub(crate) async fn catalog_retry_duration(&self, track: &Track) -> Result<Option<u64>, ProviderError> {
        if track.duration_ms == 0 || track.album.trim().is_empty() {
            return Ok(None);
        }
        for country in ["us", "vn"] {
            let Some(search) = self.itunes_search(track, country).await? else {
                continue;
            };
            let results = list(&search["results"]);
            if pick_itunes_song(results, track).is_some() {
                return Ok(None);
            }
            if let Some(song) = pick_itunes_retry_song(results, track) {
                let duration_ms = n(&song["trackTimeMillis"]);
                if let Some(id) = song["trackId"].as_u64() {
                    let retry_track = Track {
                        duration_ms,
                        ..track.clone()
                    };
                    let mut ids = lock(&self.apple_ids);
                    if ids.len() >= 150 {
                        ids.clear();
                    }
                    ids.insert(apple_id_key(&retry_track), Some(id));
                }
                return Ok(Some(duration_ms));
            }
        }
        Ok(None)
    }

    async fn amll(&self, track: &Track) -> ProviderResult {
        let Some(id) = self.apple_id(track).await? else {
            return Ok(None);
        };
        let request = self.client.get(format!(
            "https://raw.githubusercontent.com/amll-dev/amll-ttml-db/main/am-lyrics/{id}.ttml"
        ));
        let Some(response) = self.response("amll", request).await? else {
            return Ok(None);
        };
        let text = response.text().await.map_err(|_| ProviderError::error("AMLL: invalid response"))?;
        Ok(found(parse_ttml(&text, track.duration_ms)))
    }

    async fn paxsenix(&self, track: &Track) -> ProviderResult {
        let Some(id) = self.apple_id(track).await? else {
            return Ok(None);
        };
        // The TTML store is independent of the overloaded live lyrics endpoint.
        let response = self
            .client
            .get("https://lyrics.paxsenix.org/apple-music/lyrics")
            .query(&[("id", id)])
            .send()
            .await;
        let busy = response
            .as_ref()
            .map_or(true, |r| matches!(r.status().as_u16(), 429 | 502 | 503 | 504));
        if busy {
            let retry = response
                .as_ref()
                .ok()
                .and_then(|r| r.headers().get("retry-after"))
                .and_then(|v| v.to_str().ok())
                .and_then(|s| s.parse::<u64>().ok())
                .unwrap_or(5)
                .clamp(3, 30);
            let cache = self
                .client
                .get(format!("https://lyrics.paxsenix.org/apple-music/cache/{id}"))
                .timeout(Duration::from_secs(6));
            if let Ok(Some(response)) = self.response("paxsenix-cache", cache).await {
                if let Ok(text) = response.text().await {
                    if let Some(lyrics) = found(parse_ttml(&text, track.duration_ms)) {
                        return Ok(Some(lyrics));
                    }
                }
            }
            self.pause("paxsenix", retry);
            return Err(ProviderError::skipped("Paxsenix busy; TTML cache unavailable"));
        }
        let response = response.map_err(|_| ProviderError::error("Paxsenix network error"))?;
        if matches!(response.status().as_u16(), 400 | 404) {
            return Ok(None);
        }
        if !response.status().is_success() {
            return Err(ProviderError::error(format!("Paxsenix HTTP {}", response.status())));
        }
        let value = response
            .json()
            .await
            .map_err(|_| ProviderError::error("Paxsenix invalid JSON"))?;
        Ok(found(parse_paxsenix(&value, track.duration_ms)))
    }

    async fn lyricsplus(&self, track: &Track) -> ProviderResult {
        let mut params = vec![
            ("title", track.title.clone()),
            ("artist", primary(track).into()),
            ("source", "apple".into()),
        ];
        if !track.album.is_empty() {
            params.push(("album", track.album.clone()));
        }
        if track.duration_ms > 0 {
            params.push(("duration", seconds(track)));
        }
        // Retry without release metadata, but validate against the original recording.
        loop {
            let request = self.client
                .get("https://lyricsplus.binimum.org/v2/lyrics/get")
                .timeout(Duration::from_secs(12))
                .query(&params);
            if let Some(value) = self.json("lyricsplus", request).await? {
                let meta = &value["metadata"];
                let song = candidate(
                    &meta["title"],
                    &meta["artist"],
                    parse_clock(s(&meta["totalDuration"])).unwrap_or(0),
                );
                if same_song(track, &song, 5000) {
                    return Ok(found(parse_lyricsplus(&value, track.duration_ms)));
                }
            }
            if params.len() == 3 {
                return Ok(None);
            }
            params.truncate(3);
        }
    }

    async fn unison(&self, track: &Track) -> ProviderResult {
        let mut params = vec![
            ("song", track.title.clone()),
            ("artist", primary(track).into()),
            ("duration", seconds(track)),
        ];
        if !track.album.is_empty() {
            params.push(("album", track.album.clone()));
        }
        for attempt in 0..2 {
            if let Some(value) = self
                .json(
                    "unison",
                    self.client
                        .get("https://unison.boidu.dev/lyrics")
                        .header("Accept", "application/json")
                        .query(&params),
                )
                .await?
            {
                let data = &value["data"];
                if same_song(track, &candidate(&data["song"], &data["artist"], 0), 0) {
                    if let Some(lyrics) = found(parse_unison(&value, track.duration_ms)) {
                        return Ok(Some(lyrics));
                    }
                }
            }
            if attempt > 0 || !params.iter().any(|(k, _)| *k == "album") {
                break;
            }
            params.retain(|(k, _)| *k != "album");
        }
        Ok(None)
    }

    async fn token(&self) -> Result<String, ProviderError> {
        let mut tokens = self.tokens.lock().await;
        if let Some(token) = &tokens.active {
            if valid_token(token) && !tokens.bad.contains(token) {
                return Ok(token.clone());
            }
        }
        if self.paused("musixmatch-token") {
            return Err(ProviderError::skipped("Musixmatch token backoff active"));
        }
        let response = self
            .json(
                "musixmatch",
                self.client
                    .get("https://apic-appmobile.musixmatch.com/ws/1.1/token.get")
                    .query(&[("app_id", "mac-ios-v2.0")]),
            )
            .await;
        if let Ok(Some(value)) = response {
            let token = s(&value["message"]["body"]["user_token"]);
            if value["message"]["header"]["status_code"] == 200
                && valid_token(token)
                && !tokens.bad.iter().any(|s| s == token)
            {
                tokens.active = Some(token.into());
                let _ = store::write_json_atomic(&self.token_path, &*tokens);
                return Ok(token.into());
            }
        }
        self.pause("musixmatch-token", 900);
        Err(ProviderError::skipped(
            "Musixmatch token unavailable; paused 15 minutes",
        ))
    }

    async fn reject_token(&self, token: String) {
        let mut tokens = self.tokens.lock().await;
        if tokens.active.as_ref() == Some(&token) {
            tokens.active = None;
        }
        tokens.bad.retain(|s| s != &token);
        tokens.bad.push_back(token);
        while tokens.bad.len() > 10 {
            tokens.bad.pop_front();
        }
        let _ = store::write_json_atomic(&self.token_path, &*tokens);
    }

    async fn musixmatch(&self, track: &Track) -> ProviderResult {
        for _ in 0..2 {
            let token = self.token().await?;
            let params = musixmatch_params(track, &token);
            let response = self
                .client
                .get("https://apic-appmobile.musixmatch.com/ws/1.1/macro.subtitles.get")
                .query(&params)
                .send()
                .await
                .map_err(|_| ProviderError::error("Musixmatch network error"))?;
            if response.status() == StatusCode::UNAUTHORIZED {
                self.reject_token(token).await;
                continue;
            }
            if matches!(response.status().as_u16(), 429 | 502 | 503 | 504) {
                self.pause("musixmatch", 300);
                return Err(ProviderError::skipped("Musixmatch rate limited or busy"));
            }
            if !response.status().is_success() {
                return Err(ProviderError::error(format!("Musixmatch HTTP {}", response.status())));
            }
            let value: Value = response
                .json()
                .await
                .map_err(|_| ProviderError::error("Musixmatch invalid JSON"))?;
            let message = &value["message"];
            let calls = &message["body"]["macro_calls"];
            let code = n(&calls["matcher.track.get"]["message"]["header"]["status_code"]);
            if message["header"]["status_code"] == 401 || code == 401 {
                self.reject_token(token).await;
                continue;
            }
            if code == 404 {
                return Ok(None);
            }
            if code != 200 {
                return Err(ProviderError::error(format!("Musixmatch matcher status {code}")));
            }
            let matched = &calls["matcher.track.get"]["message"]["body"]["track"];
            if !same_song(
                track,
                &candidate(
                    &matched["track_name"],
                    &matched["artist_name"],
                    n(&matched["track_length"]).saturating_mul(1000),
                ),
                6000,
            ) {
                return Ok(None);
            }
            if matched["instrumental"] == 1 || calls["track.lyrics.get"]["message"]["body"]["lyrics"]["restricted"] == 1
            {
                return Ok(None);
            }
            return Ok(found(parse_musixmatch(&message["body"], track.duration_ms)));
        }
        Err(ProviderError::skipped("Musixmatch token rejected twice"))
    }

    async fn netease(&self, track: &Track) -> ProviderResult {
        let Some(search) = self
            .json(
                "netease",
                self.client.get("https://music.163.com/api/search/get").query(&[
                    ("s", format!("{} {}", track.title, primary(track))),
                    ("type", "1".into()),
                    ("limit", "15".into()),
                ]),
            )
            .await?
        else {
            return Ok(None);
        };
        if search["code"] != 200 {
            self.pause("netease", 300);
            return Err(ProviderError::skipped("NetEase search failed; paused 5 minutes"));
        }
        let Some(song) = pick_netease_song(list(&search["result"]["songs"]), track) else {
            return Ok(None);
        };
        let Some(value) = self
            .json(
                "netease",
                self.client.get("https://music.163.com/api/song/lyric").query(&[
                    ("id", n(&song["id"]).to_string()),
                    ("lv", "1".into()),
                    ("yv", "1".into()),
                    ("tv", "-1".into()),
                ]),
            )
            .await?
        else {
            return Ok(None);
        };
        if value["code"].as_u64().is_some_and(|c| c != 200) {
            self.pause("netease", 300);
            return Err(ProviderError::skipped("NetEase lyrics failed; paused 5 minutes"));
        }
        let lrc = s(&value["lrc"]["lyric"]);
        if value["nolyric"].as_bool() == Some(true)
            || value["uncollected"].as_bool() == Some(true)
            || is_netease_instrumental(lrc)
        {
            return Ok(None);
        }
        Ok(found(parse_yrc(s(&value["yrc"]["lyric"]), lrc, track.duration_ms)))
    }

    async fn lrclib(&self, track: &Track) -> ProviderResult {
        let query = [
            ("track_name", track.title.clone()),
            ("artist_name", primary(track).into()),
        ];
        if track.duration_ms > 0 {
            let Some(value) = self
                .json(
                    "lrclib",
                    self.client
                        .get("https://lrclib.net/api/get")
                        .header("x-user-agent", "Sirenuse/0.1.0")
                        .query(&query)
                        .query(&[("album_name", track.album.clone()), ("duration", seconds(track))]),
                )
                .await?
            else {
                return self.lrclib_search(track, &query).await;
            };
            if lrclib_matches(track, &value) {
                if value["instrumental"].as_bool() == Some(true) {
                    return Ok(None);
                }
                if let Some(lyrics) = lrclib_lyrics(&value, track.duration_ms) {
                    return Ok(Some(lyrics));
                }
            }
        }
        self.lrclib_search(track, &query).await
    }

    async fn lrclib_search(&self, track: &Track, query: &[(&str, String)]) -> ProviderResult {
        let Some(values) = self
            .json(
                "lrclib",
                self.client
                    .get("https://lrclib.net/api/search")
                    .header("x-user-agent", "Sirenuse/0.1.0")
                    .query(query),
            )
            .await?
        else {
            return Ok(None);
        };
        let best = list(&values)
            .iter()
            .filter(|v| lrclib_matches(track, v))
            .max_by(|a, b| lrclib_score(track, a).total_cmp(&lrclib_score(track, b)));
        // Spotify can report a shortened timeline. Require independent release
        // metadata before trusting a longer recording for lyric lookup.
        if best.is_none()
            && is_spotify(track)
            && track.duration_ms > 0
            && !track.album.trim().is_empty()
        {
            if let Some(entry) = list(&values).iter().find(|v| longer_recording(track, v)) {
                let alternate = Track {
                    duration_ms: (entry["duration"].as_f64().unwrap_or_default() * 1000.).round()
                        as u64,
                    ..track.clone()
                };
                if let Some(search) = self.itunes_search(track, "us").await? {
                    if list(&search["results"]).iter().any(|song| {
                        s(&song["kind"]) == "song"
                            && n(&song["trackTimeMillis"]).abs_diff(alternate.duration_ms) <= 1500
                            && normalize_title(s(&song["trackName"]))
                                == normalize_title(&track.title)
                            && normalize_artist(s(&song["artistName"]))
                                == normalize_artist(&track.artist)
                            && album_matches(&track.album, s(&song["collectionName"]))
                    }) {
                        return Ok(lrclib_lyrics(entry, alternate.duration_ms));
                    }
                }
            }
        }
        Ok(best
            .filter(|v| v["instrumental"].as_bool() != Some(true))
            .and_then(|v| lrclib_lyrics(v, track.duration_ms)))
    }
}

fn valid_token(token: &str) -> bool {
    !token.is_empty() && !token.starts_with("UpgradeOnly") && !token.chars().all(|c| c == '0')
}

fn pick_itunes_retry_song<'a>(songs: &'a [Value], track: &Track) -> Option<&'a Value> {
    if track.duration_ms == 0 || track.album.trim().is_empty() || pick_itunes_song(songs, track).is_some() {
        return None;
    }
    let mut matches = songs.iter().filter(|v| {
        let duration = n(&v["trackTimeMillis"]);
        s(&v["kind"]) == "song"
            && (5001..=30000).contains(&duration.abs_diff(track.duration_ms))
            && (duration.abs_diff(track.duration_ms) <= track.duration_ms / 6
                || (is_spotify(track) && duration.saturating_sub(track.duration_ms).abs_diff(SPOTIFY_SHORT_DELTA_MS) <= SPOTIFY_SHORT_TOLERANCE_MS))
            && title_matches(&track.title, s(&v["trackName"]))
            && normalize_artist(&track.artist) == normalize_artist(s(&v["artistName"]))
            && !normalize_artist(&track.artist).is_empty()
            && album_matches(&track.album, s(&v["collectionName"]))
    });
    let first = matches.next()?;
    // Multiple catalog recordings are safe only if their durations agree.
    if matches.any(|v| n(&v["trackTimeMillis"]).abs_diff(n(&first["trackTimeMillis"])) > 3000) {
        return None;
    }
    Some(first)
}

pub fn pick_itunes_spotify_short_song<'a>(songs: &'a [Value], track: &Track) -> Option<&'a Value> {
    if !is_spotify(track) || track.duration_ms == 0 || track.album.trim().is_empty() {
        return None;
    }
    if pick_itunes_song(songs, track).is_some() {
        return None;
    }
    songs
        .iter()
        .filter(|v| {
            let candidate_ms = n(&v["trackTimeMillis"]);
            let Some(delta) = candidate_ms.checked_sub(track.duration_ms) else {
                return false;
            };
            s(&v["kind"]) == "song"
                && delta.abs_diff(SPOTIFY_SHORT_DELTA_MS) <= SPOTIFY_SHORT_TOLERANCE_MS
                && title_matches(&track.title, s(&v["trackName"]))
                && artist_matches(&track.artist, &[s(&v["artistName"]).into()])
                && album_matches(&track.album, s(&v["collectionName"]))
        })
        .min_by(|a, b| {
            let score = |v: &Value| {
                let delta = n(&v["trackTimeMillis"]).saturating_sub(track.duration_ms);
                (
                    delta.abs_diff(SPOTIFY_SHORT_DELTA_MS),
                    normalize_title(s(&v["trackName"])) != normalize_title(&track.title),
                    normalize_title(s(&v["collectionName"])) != normalize_title(&track.album),
                )
            };
            score(a).cmp(&score(b))
        })
}

pub fn pick_itunes_song<'a>(songs: &'a [Value], track: &Track) -> Option<&'a Value> {
    songs
        .iter()
        .filter(|v| {
            s(&v["kind"]) == "song"
                && same_song(
                    track,
                    &candidate(&v["trackName"], &v["artistName"], n(&v["trackTimeMillis"])),
                    3000,
                )
        })
        .max_by(|a, b| {
            let score = |v: &Value| {
                let diff = if track.duration_ms > 0 && n(&v["trackTimeMillis"]) > 0 {
                    track.duration_ms.abs_diff(n(&v["trackTimeMillis"]))
                } else {
                    0
                };
                -(diff as f64) / 1000.0
                    + if normalize_title(s(&v["trackName"])) == normalize_title(&track.title) {
                        3.0
                    } else {
                        0.0
                    }
                    + if normalize_title(s(&v["collectionName"])) == normalize_title(&track.album) {
                        1.0
                    } else {
                        0.0
                    }
            };
            score(a).total_cmp(&score(b))
        })
}

pub fn pick_netease_song<'a>(songs: &'a [Value], track: &Track) -> Option<&'a Value> {
    let score = |v: &Value| -> Option<f64> {
        let duration = n(&v["duration"]);
        let diff = if track.duration_ms > 0 && duration > 0 {
            track.duration_ms.abs_diff(duration)
        } else {
            0
        };
        if diff > 3000 || !title_matches(&track.title, s(&v["name"])) {
            return None;
        }
        let artists = if v["artists"].is_array() {
            &v["artists"]
        } else {
            &v["ar"]
        };
        let artist_ok = artist_matches(
            &track.artist,
            &list(artists).iter().map(|a| s(&a["name"]).into()).collect::<Vec<_>>(),
        );
        let exact = normalize_title(&track.title) == normalize_title(s(&v["name"]));
        if !artist_ok {
            return None;
        }
        let album = if v["album"].is_object() {
            &v["album"]["name"]
        } else {
            &v["al"]["name"]
        };
        Some(
            if artist_ok { 5.0 } else { 0.0 } - diff as f64 / 1000.0
                + if exact { 2.0 } else { 0.0 }
                + if normalize_title(s(album)) == normalize_title(&track.album) {
                    1.0
                } else {
                    0.0
                },
        )
    };
    songs
        .iter()
        .filter_map(|v| score(v).map(|s| (v, s)))
        .max_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(v, _)| v)
}
fn longer_recording(track: &Track, entry: &Value) -> bool {
    let ms = (entry["duration"].as_f64().unwrap_or_default() * 1000.).round() as u64;
    let delta = ms.saturating_sub(track.duration_ms);
    (5001..=30000).contains(&delta)
        && delta <= track.duration_ms / 6
        && !track.artist.trim().is_empty()
        && normalize_title(&track.title) == normalize_title(s(&entry["trackName"]))
        && normalize_artist(&track.artist) == normalize_artist(s(&entry["artistName"]))
        && album_matches(&track.album, s(&entry["albumName"]))
        && entry["instrumental"] != true
        && !s(&entry["syncedLyrics"]).is_empty()
}
fn lrclib_matches(track: &Track, value: &Value) -> bool {
    same_song(
        track,
        &candidate(
            &value["trackName"],
            &value["artistName"],
            (value["duration"].as_f64().unwrap_or(0.0) * 1000.0).round() as u64,
        ),
        5000,
    )
}
fn lrclib_score(track: &Track, v: &Value) -> f64 {
    -(track.duration_ms as f64 / 1000.0 - v["duration"].as_f64().unwrap_or(0.0)).abs() * 0.5
        + if normalize_title(&track.title) == normalize_title(s(&v["trackName"])) {
            2.0
        } else {
            0.0
        }
        + if !s(&v["syncedLyrics"]).is_empty() { 2.0 } else { 0.0 }
}
fn lrclib_lyrics(v: &Value, duration: u64) -> Option<Lyrics> {
    found(parse_lrc(s(&v["syncedLyrics"]), duration)).or_else(|| found(parse_plain(s(&v["plainLyrics"]))))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn cover_edits_do_not_relax_lyric_matching() {
        let track = Track { title: "Day".into(), artist: "Lead".into(), album: "Day".into(), duration_ms: 300135, ..Track::default() };
        let mut songs = [json!({"kind":"song", "trackName":"Day", "artistName":"Lead & Guest", "collectionName":"Day - Single", "trackTimeMillis":308500})];
        assert!(pick_itunes_song(&songs, &track).is_none());
        assert!(cover_song(&songs, &track).is_some());
        songs[0]["collectionName"] = json!("Other");
        assert!(cover_song(&songs, &track).is_none());
    }

    #[test]
    fn musixmatch_omits_unknown_album_and_duration() {
        let track = Track { title: "23:40".into(), artist: "H\u{e0}o".into(), ..Track::default() };
        let params = musixmatch_params(&track, "test-token");
        for key in ["q_album", "q_duration", "f_subtitle_length"] {
            assert!(!params.iter().any(|(name, _)| *name == key));
        }
        let track = Track { album: "23:40".into(), duration_ms: 224500, ..track };
        let params = musixmatch_params(&track, "test-token");
        assert!(params.contains(&("q_album", "23:40".into())));
        assert!(params.contains(&("q_duration", "224.5".into())));
        assert!(params.contains(&("f_subtitle_length", "224".into())));
    }
    #[test]
    fn longer_spotify_release_requires_matching_metadata() {
        let track = Track {
            title: "23:40".into(),
            artist: "Hào".into(),
            album: "23:40".into(),
            duration_ms: 198906,
            ..Default::default()
        };
        let entry = json!({"trackName":"23:40","artistName":"Hào","albumName":"23:40","duration":224,"syncedLyrics":"[00:01] sample"});
        assert!(longer_recording(&track, &entry));
        for (field, value) in [
            ("artistName", json!("Other")),
            ("albumName", json!("Live")),
            ("trackName", json!("23:40 (Instrumental)")),
            ("duration", json!(270)),
            ("instrumental", json!(true)),
        ] {
            let mut other = entry.clone();
            other[field] = value;
            assert!(!longer_recording(&track, &other));
        }
    }
    #[test]
    fn vietnamese_recording_guard() {
        let mut track = Track {
            title: "chẳng phải tình đầu sao đau đến thế".into(),
            artist: "MIN".into(),
            duration_ms: 283333,
            ..Track::default()
        };
        let songs = [
            json!({"kind":"song","trackName":track.title,"artistName":"Tún Prince Mix","trackTimeMillis":73187}),
            json!({"kind":"song","trackName":track.title,"artistName":"MIN, Dangrangto & antransax","trackTimeMillis":283333}),
        ];
        assert_eq!(pick_itunes_song(&songs, &track), Some(&songs[1]));
        track.duration_ms = 263000;
        assert!(pick_itunes_song(&songs, &track).is_none());
        track.duration_ms = 0;
        assert!(pick_itunes_song(&songs[..1], &track).is_none());
    }
    #[test]
    fn matching_guards_and_token_validation() {
        let track = Track {
            title: "Blinding Lights".into(),
            artist: "The Weeknd".into(),
            duration_ms: 200040,
            ..Track::default()
        };
        let songs = vec![
            json!({"kind":"song","trackName":"Blinding Lights","artistName":"Cover Band","trackTimeMillis":200040}),
            json!({"kind":"song","trackName":"Blinding Lights","artistName":"The Weeknd","trackTimeMillis":201000}),
        ];
        assert_eq!(pick_itunes_song(&songs, &track), Some(&songs[1]));
        let songs = vec![
            json!({"name":"Blinding Lights","artists":[{"name":"Alias"}],"duration":201000}),
            json!({"name":"Wrong","artists":[{"name":"The Weeknd"}],"duration":200040}),
        ];
        assert!(pick_netease_song(&songs, &track).is_none());
        assert!(!valid_token("UpgradeOnly123"));
        assert!(!valid_token("00000"));
        assert!(valid_token("abc123"));
    }
    #[test]
    fn catalog_retry_requires_same_unambiguous_recording() {
        let track = Track { title: "23:40".into(), artist: "H\u{e0}o".into(), album: "23:40".into(), duration_ms: 198906, source_app: "MusicBee.exe".into() };
        let song = json!({"kind":"song", "trackName":"23:40", "artistName":"Hao", "collectionName":"23:40 - Single", "trackTimeMillis":224000});
        assert!(pick_itunes_retry_song(&[song.clone()], &track).is_some());
        for (key, value) in [("artistName", json!("Other")), ("trackName", json!("23:40 - Live")), ("trackName", json!("23:40 (Sped Up)")), ("trackName", json!("23:40 Remix")), ("trackName", json!("23:40 Cover")), ("collectionName", json!("Other"))] {
            let mut bad = song.clone();
            bad[key] = value;
            assert!(pick_itunes_retry_song(&[bad], &track).is_none());
        }
        let mut other = song.clone();
        other["trackTimeMillis"] = json!(218000);
        assert!(pick_itunes_retry_song(&[song, other], &track).is_none());
    }
    #[test]
    fn spotify_short_duration_match_and_guards() {
        let base = Track {
            title: "summer".into(),
            artist: "raph".into(),
            album: "summer".into(),
            duration_ms: 122484,
            source_app: "SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify".into(),
        };
        let exact_album = vec![json!({"kind":"song","trackId":1,"trackName":"summer","artistName":"raph","collectionName":"summer","trackTimeMillis":132484})];
        assert_eq!(pick_itunes_spotify_short_song(&exact_album, &base), Some(&exact_album[0]));
        let single_album = vec![json!({"kind":"song","trackId":2,"trackName":"summer","artistName":"raph","collectionName":"summer - Single","trackTimeMillis":132484})];
        assert_eq!(pick_itunes_spotify_short_song(&single_album, &base), Some(&single_album[0]));
        let ep_album = vec![json!({"kind":"song","trackId":3,"trackName":"summer","artistName":"raph","collectionName":"summer - EP","trackTimeMillis":132484})];
        assert_eq!(pick_itunes_spotify_short_song(&ep_album, &base), Some(&ep_album[0]));

        // Prefer exact recording first when available.
        let with_exact = vec![
            json!({"kind":"song","trackId":10,"trackName":"summer","artistName":"raph","collectionName":"summer","trackTimeMillis":122484}),
            json!({"kind":"song","trackId":11,"trackName":"summer","artistName":"raph","collectionName":"summer","trackTimeMillis":132484}),
        ];
        assert!(pick_itunes_spotify_short_song(&with_exact, &base).is_none());

        // Reject non-Spotify source or empty album.
        let non_spotify = Track {
            source_app: "MusicBee.exe".into(),
            ..base.clone()
        };
        assert!(pick_itunes_spotify_short_song(&exact_album, &non_spotify).is_none());
        let no_album = Track {
            album: "".into(),
            ..base.clone()
        };
        assert!(pick_itunes_spotify_short_song(&exact_album, &no_album).is_none());

        // Reject mismatched album, artist, or title.
        for bad in [
            json!({"kind":"song","trackId":4,"trackName":"summer","artistName":"raph","collectionName":"summer - Deluxe","trackTimeMillis":132484}),
            json!({"kind":"song","trackId":5,"trackName":"summer","artistName":"raph","collectionName":"other","trackTimeMillis":132484}),
            json!({"kind":"song","trackId":6,"trackName":"winter","artistName":"raph","collectionName":"summer","trackTimeMillis":132484}),
            json!({"kind":"song","trackId":7,"trackName":"summer","artistName":"someone else","collectionName":"summer","trackTimeMillis":132484}),
        ] {
            assert!(pick_itunes_spotify_short_song(&[bad], &base).is_none());
        }

        // Reject unrelated durations.
        for ms in [0u64, 112484, 122484, 127484, 130484, 134484, 142484, 152484] {
            let song = json!({"kind":"song","trackId":8,"trackName":"summer","artistName":"raph","collectionName":"summer","trackTimeMillis":ms});
            assert!(
                pick_itunes_spotify_short_song(&[song], &base).is_none(),
                "should reject duration {ms} for reported {}",
                base.duration_ms
            );
        }

        // Prefer delta closest to 10000ms.
        let multi = vec![
            json!({"kind":"song","trackId":20,"trackName":"summer","artistName":"raph","collectionName":"summer","trackTimeMillis":133484}),
            json!({"kind":"song","trackId":21,"trackName":"summer","artistName":"raph","collectionName":"summer","trackTimeMillis":132500}),
        ];
        assert_eq!(pick_itunes_spotify_short_song(&multi, &base), Some(&multi[1]));
    }
    #[tokio::test]
    async fn http_backoff_is_independent_and_retry_after_is_clamped() {
        use std::io::{Read, Write};
        for status in [429, 503] {
            let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            let address = listener.local_addr().unwrap();
            let server = std::thread::spawn(move || {
                let (mut stream, _) = listener.accept().unwrap();
                stream.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
                let mut buf = [0; 2048];
                let count = stream.read(&mut buf).unwrap();
                let request = String::from_utf8_lossy(&buf[..count]);
                assert!(request.contains("source=apple"));
                assert!(request.to_lowercase().contains("user-agent: sirenuse/0.1.0"));
                write!(
                    stream,
                    "HTTP/1.1 {status} Busy\r\nRetry-After: 1\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                )
                .unwrap();
            });
            let providers = Providers::new(&std::env::temp_dir()).unwrap();
            let error = providers
                .json(
                    "lyricsplus",
                    providers
                        .client
                        .get(format!("http://{address}/lyrics"))
                        .query(&[("source", "apple")]),
                )
                .await
                .unwrap_err();
            assert!(error.skipped);
            assert!(providers.paused("lyricsplus"));
            assert!(!providers.paused("unison"));
            let remaining = lock(&providers.backoff)["lyricsplus"].saturating_duration_since(Instant::now());
            assert!(remaining <= Duration::from_secs(3) && remaining > Duration::from_secs(1));
            server.join().unwrap();
        }
    }
    #[tokio::test]
    #[ignore = "Fetches a known public AMLL file by verified Apple catalog ID"]
    async fn live_amll_word_sync() {
        let providers = Providers::new(&std::env::temp_dir().join("sirenuse-live-test")).unwrap();
        let track = Track {
            title: "我不離開 (with A-Lin)".into(),
            artist: "戴愛玲".into(),
            duration_ms: 258165,
            ..Track::default()
        };
        let key = format!("{}|{}|{}", name_key(&track), track.album, track.duration_ms);
        lock(&providers.apple_ids).insert(key, Some(1010728767));
        let lyrics = providers.fetch("amll", &track).await.unwrap().unwrap();
        assert_eq!(lyrics.quality(), 3);
        assert!(lyrics.lines.iter().filter(|l| !l.words.is_empty()).count() > 10);
    }
    #[tokio::test]
    #[ignore = "Calls public Apple lyrics, AMLL and LRCLIB endpoints"]
    async fn live_provider_smoke() {
        for (title, artist, album, duration_ms) in [
            ("IDK", "RPT MCK", "HVL", 196000),
            ("chẳng phải tình đầu sao đau đến thế", "MIN", "Dear Min", 283333),
        ] {
            let providers = Providers::new(&std::env::temp_dir().join("sirenuse-live-test")).unwrap();
            let track = Track {
                title: title.into(),
                artist: artist.into(),
                album: album.into(),
                duration_ms,
                ..Track::default()
            };
            println!("TRACK {title} / {artist}");
            let mut best = 0;
            for id in ["lyricsplus", "paxsenix", "amll", "lrclib"] {
                match providers.fetch(id, &track).await {
                    Ok(Some(l)) => {
                        best = best.max(l.quality());
                        assert!(l.quality() > 0);
                        assert!(l.lines.windows(2).all(|pair| pair[0].time_ms <= pair[1].time_ms));
                        assert!(
                            l.lines
                                .iter()
                                .flat_map(|line| &line.words)
                                .all(|word| word.end_ms >= word.time_ms)
                        );
                        println!(
                            "{id}: {:?}, lines={}, words={}",
                            l.sync,
                            l.lines.iter().filter(|l| !l.gap).count(),
                            l.lines.iter().map(|l| l.words.len()).sum::<usize>()
                        );
                    }
                    Ok(None) => println!("{id}: notfound"),
                    Err(e) => println!("{id}: {e}"),
                }
            }
            assert!(best >= 2, "no timed lyrics for {title}");
            let wrong = Track { duration_ms: duration_ms - 20000, ..track };
            assert!(providers.fetch("lyricsplus", &wrong).await.unwrap().is_none());
        }
    }
}
