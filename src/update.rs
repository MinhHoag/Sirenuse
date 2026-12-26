//! Background GitHub stable-release checker and in-place executable updater.

use ring::digest::{Context, SHA256};
use serde::{Deserialize, Serialize};
use sirenuse_core::ipc::{UpdatePhase, UpdateStatus};
use sirenuse_core::store;
use std::fs::{self, File};
use std::io::{self, Write};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const RELEASES_API: &str = "https://api.github.com/repos/MinhHoag/Sirenuse/releases/latest";
const RELEASES_PAGE_PREFIX: &str = "https://github.com/MinhHoag/Sirenuse/releases/";
const ALLOWED_DOWNLOAD_HOSTS: [&str; 4] = [
    "github.com",
    "objects.githubusercontent.com",
    "release-assets.githubusercontent.com",
    "codeload.github.com",
];
const CHECK_INTERVAL_SECS: u64 = 24 * 60 * 60;
const STARTUP_DELAY: Duration = Duration::from_secs(15);
const MAX_DOWNLOAD_BYTES: u64 = 100 * 1024 * 1024;
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
struct UpdateCache {
    last_checked_unix_s: u64,
    latest_version: Option<String>,
    release_url: Option<String>,
    release_notes: Option<String>,
    asset_url: Option<String>,
    asset_name: Option<String>,
    asset_sha256: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ReleaseAsset {
    name: String,
    url: String,
    sha256: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ReleaseInfo {
    version: String,
    release_url: String,
    release_notes: Option<String>,
    asset: Option<ReleaseAsset>,
}

#[derive(Debug, Deserialize, Default)]
#[serde(default)]
struct GitHubRelease {
    tag_name: String,
    html_url: String,
    body: Option<String>,
    draft: bool,
    prerelease: bool,
    assets: Vec<GitHubAsset>,
}

#[derive(Debug, Deserialize, Default)]
#[serde(default)]
struct GitHubAsset {
    name: String,
    browser_download_url: String,
    digest: Option<String>,
}

#[derive(Debug, PartialEq, Eq)]
enum SwapError {
    PermissionDenied,
    Other(String),
}

enum Event {
    Checked {
        manual: bool,
        result: Result<ReleaseInfo, String>,
    },
    Installed,
    InstallFailed {
        message: String,
    },
}

struct TempDirGuard(PathBuf);
impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

pub struct UpdateWorker {
    runtime: tokio::runtime::Handle,
    current_version: &'static str,
    api_client: reqwest::Client,
    download_client: reqwest::Client,
    auto_check: Arc<AtomicBool>,
    cache: UpdateCache,
    cache_path: PathBuf,
    status: UpdateStatus,
    tx: mpsc::Sender<Event>,
    rx: mpsc::Receiver<Event>,
    task: Option<tokio::task::JoinHandle<()>>,
}

impl UpdateWorker {
    pub fn new(
        runtime: tokio::runtime::Handle,
        current_version: &'static str,
        auto_check: bool,
    ) -> Result<Self, reqwest::Error> {
        let user_agent = format!("Sirenuse/{current_version}");
        let api_client = reqwest::Client::builder()
            .user_agent(&user_agent)
            .timeout(Duration::from_secs(15))
            .build()?;
        let download_client = reqwest::Client::builder()
            .user_agent(&user_agent)
            .timeout(Duration::from_secs(120))
            .redirect(reqwest::redirect::Policy::custom(|attempt| {
                if attempt.previous().len() >= 5 {
                    attempt.error("Too many redirects")
                } else if !is_allowed_download_url(attempt.url().as_str()) {
                    attempt.error("Untrusted download redirect")
                } else {
                    attempt.follow()
                }
            }))
            .build()?;
        let cache_path = store::data_dir().join("update.json");
        let cache: UpdateCache = store::read_json(&cache_path).unwrap_or_default();
        let status = status_from_cache(current_version, &cache);
        let (tx, rx) = mpsc::channel();
        let auto_flag = Arc::new(AtomicBool::new(auto_check));
        let mut worker = Self {
            runtime,
            current_version,
            api_client,
            download_client,
            auto_check: auto_flag,
            cache,
            cache_path,
            status,
            tx,
            rx,
            task: None,
        };
        if auto_check && now_unix_s().saturating_sub(worker.cache.last_checked_unix_s) >= CHECK_INTERVAL_SECS {
            worker.spawn_check(false, Some(STARTUP_DELAY));
        }
        Ok(worker)
    }

    pub fn status(&self) -> &UpdateStatus {
        &self.status
    }

    pub fn set_auto_check(&mut self, enabled: bool) {
        self.auto_check.store(enabled, Ordering::Relaxed);
    }

    pub fn check_now(&mut self) {
        if matches!(
            self.status.phase,
            UpdatePhase::Checking | UpdatePhase::Updating | UpdatePhase::Restarting
        ) {
            return;
        }
        if let Some(t) = self.task.take() {
            t.abort();
        }
        self.status.phase = UpdatePhase::Checking;
        self.status.message = None;
        self.spawn_check(true, None);
    }

    pub fn install_now(&mut self) {
        if matches!(self.status.phase, UpdatePhase::Updating | UpdatePhase::Restarting) {
            return;
        }
        if self.status.latest_version.is_none() {
            return;
        }
        let Some(asset) = self.cached_asset() else {
            if let Some(url) = self.status.release_url.as_deref()
                && is_allowed_release_url(url)
            {
                let _ = sirenuse_win::open_url(url);
                self.status.message = Some("Opened GitHub Releases in your browser.".into());
            } else {
                self.status.phase = UpdatePhase::Error;
                self.status.message = Some("No Windows update package found.".into());
            }
            return;
        };
        let Ok(current_exe) = std::env::current_exe() else {
            self.status.phase = UpdatePhase::Error;
            self.status.message = Some("Could not locate current executable.".into());
            return;
        };
        if let Some(t) = self.task.take() {
            t.abort();
        }
        self.status.phase = UpdatePhase::Updating;
        self.status.message = Some("Downloading update...".into());
        let client = self.download_client.clone();
        let release_url = self.status.release_url.clone();
        let tx = self.tx.clone();
        self.task = Some(self.runtime.spawn(async move {
            let event = match install_update(&client, &asset, &current_exe).await {
                Ok(()) => Event::Installed,
                Err(SwapError::PermissionDenied) => {
                    if let Some(url) = release_url.as_deref()
                        && is_allowed_release_url(url)
                    {
                        let _ = sirenuse_win::open_url(url);
                    }
                    Event::InstallFailed {
                        message: "Install folder is read-only. Opened GitHub Releases in your browser.".into(),
                    }
                }
                Err(SwapError::Other(message)) => Event::InstallFailed { message },
            };
            let _ = tx.send(event);
        }));
    }

    /// Drains worker events. Returns `true` when the new exe is in place and restart is due.
    pub fn poll(&mut self) -> bool {
        let mut restart = false;
        for event in self.rx.try_iter() {
            self.task = None;
            match event {
                Event::Checked { manual, result } => match result {
                    Ok(info) => {
                        let asset = info.asset;
                        self.cache.last_checked_unix_s = now_unix_s();
                        if is_newer(self.current_version, &info.version) {
                            self.cache.latest_version = Some(info.version.clone());
                            self.cache.release_url = Some(info.release_url.clone());
                            self.cache.release_notes = info.release_notes.clone();
                            self.cache.asset_url = asset.as_ref().map(|a| a.url.clone());
                            self.cache.asset_name = asset.as_ref().map(|a| a.name.clone());
                            self.cache.asset_sha256 = asset.as_ref().and_then(|a| a.sha256.clone());
                            self.status = UpdateStatus {
                                phase: UpdatePhase::Available,
                                current_version: self.current_version.into(),
                                latest_version: Some(info.version),
                                release_url: Some(info.release_url),
                                release_notes: info.release_notes,
                                can_install: asset
                                    .as_ref()
                                    .is_some_and(|a| has_valid_sha256(a.sha256.as_deref())),
                                message: None,
                            };
                        } else {
                            self.cache.latest_version = None;
                            self.cache.release_url = None;
                            self.cache.release_notes = None;
                            self.cache.asset_url = None;
                            self.cache.asset_name = None;
                            self.cache.asset_sha256 = None;
                            self.status = UpdateStatus {
                                phase: UpdatePhase::UpToDate,
                                current_version: self.current_version.into(),
                                ..Default::default()
                            };
                        }
                        let _ = store::write_json_atomic(&self.cache_path, &self.cache);
                    }
                    Err(message) => {
                        if manual {
                            self.status.phase = UpdatePhase::Error;
                            self.status.message = Some(message);
                        }
                    }
                },
                Event::Installed => {
                    self.status.phase = UpdatePhase::Restarting;
                    self.status.message = Some("Restarting Sirenuse...".into());
                    restart = true;
                }
                Event::InstallFailed { message } => {
                    self.status.phase = UpdatePhase::Error;
                    self.status.message = Some(message);
                }
            }
        }
        restart
    }

    fn cached_asset(&self) -> Option<ReleaseAsset> {
        let url = self.cache.asset_url.as_ref()?.clone();
        let name = self.cache.asset_name.as_ref()?.clone();
        if !is_allowed_download_url(&url)
            || !has_valid_sha256(self.cache.asset_sha256.as_deref())
        {
            return None;
        }
        Some(ReleaseAsset {
            name,
            url,
            sha256: self.cache.asset_sha256.clone(),
        })
    }

    fn spawn_check(&mut self, manual: bool, delay: Option<Duration>) {
        let client = self.api_client.clone();
        let auto_check = self.auto_check.clone();
        let tx = self.tx.clone();
        self.task = Some(self.runtime.spawn(async move {
            if let Some(d) = delay {
                tokio::time::sleep(d).await;
                if !auto_check.load(Ordering::Relaxed) {
                    return;
                }
            }
            let result = fetch_latest_release(&client).await;
            let _ = tx.send(Event::Checked { manual, result });
        }));
    }
}

impl Drop for UpdateWorker {
    fn drop(&mut self) {
        if let Some(t) = self.task.take() {
            t.abort();
        }
    }
}

async fn fetch_latest_release(client: &reqwest::Client) -> Result<ReleaseInfo, String> {
    let resp = client
        .get(RELEASES_API)
        .header(reqwest::header::ACCEPT, "application/vnd.github+json")
        .send()
        .await
        .map_err(|e| format!("Could not check for updates: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!("Update check returned HTTP {}", resp.status().as_u16()));
    }
    let body = resp
        .text()
        .await
        .map_err(|e| format!("Could not read update response: {e}"))?;
    parse_release(&body)
}

async fn install_update(
    client: &reqwest::Client,
    asset: &ReleaseAsset,
    current_exe: &Path,
) -> Result<(), SwapError> {
    if !is_allowed_download_url(&asset.url) {
        return Err(SwapError::Other("Untrusted update download URL.".into()));
    }
    let expected_sha256 = parse_sha256_digest(asset.sha256.as_deref())
        .map_err(SwapError::Other)?
        .ok_or_else(|| {
            SwapError::Other(
                "Release checksum metadata is missing. Download from GitHub Releases instead."
                    .into(),
            )
        })?;

    let temp_dir = std::env::temp_dir().join(format!(
        "sirenuse-update-{}-{}",
        std::process::id(),
        now_unix_ms()
    ));
    fs::create_dir_all(&temp_dir).map_err(|e| SwapError::Other(format!("Temp dir failed: {e}")))?;
    let _guard = TempDirGuard(temp_dir.clone());

    let mut resp = client
        .get(&asset.url)
        .send()
        .await
        .map_err(|e| SwapError::Other(format!("Download failed: {e}")))?;
    if !resp.status().is_success() {
        return Err(SwapError::Other(format!(
            "Download returned HTTP {}",
            resp.status().as_u16()
        )));
    }
    if resp.content_length().is_some_and(|n| n > MAX_DOWNLOAD_BYTES) {
        return Err(SwapError::Other("Update package is too large.".into()));
    }

    let payload = temp_dir.join("payload");
    let mut file = File::create(&payload)
        .map_err(|e| SwapError::Other(format!("Could not create temp file: {e}")))?;
    let mut hasher = Context::new(&SHA256);
    let mut total = 0u64;
    while let Some(chunk) = resp
        .chunk()
        .await
        .map_err(|e| SwapError::Other(format!("Download interrupted: {e}")))?
    {
        total = total.saturating_add(chunk.len() as u64);
        if total > MAX_DOWNLOAD_BYTES {
            return Err(SwapError::Other("Update package is too large.".into()));
        }
        hasher.update(&chunk);
        file.write_all(&chunk)
            .map_err(|e| SwapError::Other(format!("Could not write temp file: {e}")))?;
    }
    file.flush()
        .map_err(|e| SwapError::Other(format!("Could not flush temp file: {e}")))?;
    drop(file);

    let actual_hex = to_hex(hasher.finish().as_ref());
    verify_sha256(&actual_hex, &expected_sha256).map_err(SwapError::Other)?;

    let staged_exe = if asset.name.to_ascii_lowercase().ends_with(".zip") {
        let extract_dir = temp_dir.join("extract");
        fs::create_dir_all(&extract_dir)
            .map_err(|e| SwapError::Other(format!("Extract dir failed: {e}")))?;
        extract_exe_from_zip(&payload, &extract_dir).map_err(SwapError::Other)?
    } else {
        payload
    };
    swap_executable(current_exe, &staged_exe)
}

fn parse_semver(raw: &str) -> Option<(u64, u64, u64)> {
    let s = raw.trim();
    let s = s.strip_prefix(['v', 'V']).unwrap_or(s);
    if s.contains('-') {
        return None;
    }
    let core = s.split_once('+').map_or(s, |(base, _)| base);
    let mut parts = core.split('.');
    let major = parse_num(parts.next()?)?;
    let minor = parse_num(parts.next()?)?;
    let patch = parse_num(parts.next()?)?;
    if parts.next().is_some() {
        return None;
    }
    Some((major, minor, patch))
}

fn parse_num(s: &str) -> Option<u64> {
    if s.is_empty() || !s.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    s.parse().ok()
}

fn is_newer(current: &str, latest: &str) -> bool {
    match (parse_semver(current), parse_semver(latest)) {
        (Some(c), Some(l)) => l > c,
        _ => false,
    }
}

fn is_allowed_release_url(url: &str) -> bool {
    sirenuse_win::is_safe_https_url(url) && url.starts_with(RELEASES_PAGE_PREFIX)
}

fn is_allowed_download_url(url: &str) -> bool {
    if !sirenuse_win::is_safe_https_url(url) {
        return false;
    }
    let Some(rest) = url.strip_prefix("https://") else {
        return false;
    };
    let authority = &rest[..rest.find(['/', '?', '#']).unwrap_or(rest.len())];
    let host = match authority.split_once(':') {
        Some((h, "443")) => h,
        Some(_) => return false,
        None => authority,
    };
    ALLOWED_DOWNLOAD_HOSTS.contains(&host.to_ascii_lowercase().as_str())
}

fn parse_sha256_digest(raw: Option<&str>) -> Result<Option<String>, String> {
    let Some(s) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(None);
    };
    let hex = if s.len() > 7 && s[..7].eq_ignore_ascii_case("sha256:") {
        &s[7..]
    } else {
        return Err("Invalid release checksum metadata.".into());
    };
    if hex.len() != 64 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("Invalid release checksum metadata.".into());
    }
    Ok(Some(hex.to_ascii_lowercase()))
}

fn has_valid_sha256(raw: Option<&str>) -> bool {
    parse_sha256_digest(raw).ok().flatten().is_some()
}

fn verify_sha256(actual_hex: &str, expected_hex: &str) -> Result<(), String> {
    if !actual_hex.eq_ignore_ascii_case(expected_hex) {
        return Err("Update checksum mismatch.".into());
    }
    Ok(())
}

fn to_hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        use std::fmt::Write;
        let _ = write!(out, "{b:02x}");
    }
    out
}

fn parse_release(json: &str) -> Result<ReleaseInfo, String> {
    let rel: GitHubRelease =
        serde_json::from_str(json).map_err(|e| format!("Invalid release JSON: {e}"))?;
    if rel.draft || rel.prerelease {
        return Err("Latest release is not stable.".into());
    }
    if !is_allowed_release_url(&rel.html_url) {
        return Err("Untrusted release URL.".into());
    }
    let Some((major, minor, patch)) = parse_semver(&rel.tag_name) else {
        return Err("Latest release tag is not a stable version.".into());
    };
    let version = format!("{major}.{minor}.{patch}");
    let release_notes = rel
        .body
        .map(|b| b.trim().to_owned())
        .filter(|b| !b.is_empty());
    let asset = select_asset(&rel.assets);
    Ok(ReleaseInfo {
        version,
        release_url: rel.html_url,
        release_notes,
        asset,
    })
}

fn select_asset(assets: &[GitHubAsset]) -> Option<ReleaseAsset> {
    let valid: Vec<&GitHubAsset> = assets
        .iter()
        .filter(|a| is_allowed_download_url(&a.browser_download_url))
        .collect();
    let pick = valid
        .iter()
        .find(|a| {
            let n = a.name.to_ascii_lowercase();
            n.ends_with(".zip") && n.contains("windows") && (n.contains("x64") || n.contains("win64"))
        })
        .or_else(|| {
            valid.iter().find(|a| {
                let n = a.name.to_ascii_lowercase();
                n.ends_with(".zip")
                    && !["mac", "darwin", "linux", "arm64"]
                        .iter()
                        .any(|skip| n.contains(skip))
            })
        })
        .or_else(|| {
            valid.iter().find(|a| {
                let n = a.name.to_ascii_lowercase();
                n == "sirenuse.exe"
                    || (n.ends_with(".exe") && n.contains("sirenuse") && !n.contains("arm64"))
            })
        })?;
    Some(ReleaseAsset {
        name: pick.name.clone(),
        url: pick.browser_download_url.clone(),
        sha256: pick
            .digest
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned),
    })
}

fn status_from_cache(current_version: &str, cache: &UpdateCache) -> UpdateStatus {
    if let (Some(latest), Some(url)) = (&cache.latest_version, &cache.release_url)
        && is_newer(current_version, latest)
        && is_allowed_release_url(url)
    {
        return UpdateStatus {
            phase: UpdatePhase::Available,
            current_version: current_version.into(),
            latest_version: Some(latest.clone()),
            release_url: Some(url.clone()),
            release_notes: cache.release_notes.clone(),
            can_install: cache
                .asset_url
                .as_deref()
                .is_some_and(is_allowed_download_url)
                && cache.asset_name.is_some()
                && has_valid_sha256(cache.asset_sha256.as_deref()),
            message: None,
        };
    }
    UpdateStatus {
        current_version: current_version.into(),
        ..Default::default()
    }
}

fn tar_path() -> PathBuf {
    let root = std::env::var_os("SystemRoot")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
    let sys_tar = root.join("System32").join("tar.exe");
    if sys_tar.exists() {
        sys_tar
    } else {
        PathBuf::from("tar.exe")
    }
}

fn extract_exe_from_zip(zip_path: &Path, extract_dir: &Path) -> Result<PathBuf, String> {
    let output = Command::new(tar_path())
        .arg("-xf")
        .arg(zip_path)
        .arg("-C")
        .arg(extract_dir)
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|e| format!("Could not run tar.exe: {e}"))?;
    if !output.status.success() {
        return Err("Could not extract update archive.".into());
    }
    find_exe_recursive(extract_dir, 0, 3)
        .ok_or_else(|| "Update package did not contain sirenuse.exe.".into())
}

fn find_exe_recursive(dir: &Path, depth: usize, max_depth: usize) -> Option<PathBuf> {
    let entries = fs::read_dir(dir).ok()?;
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        if meta.file_type().is_symlink() {
            continue;
        }
        if meta.is_file()
            && path
                .file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.eq_ignore_ascii_case("sirenuse.exe"))
        {
            return Some(path);
        }
        if meta.is_dir() && depth < max_depth
            && let Some(found) = find_exe_recursive(&path, depth + 1, max_depth)
        {
            return Some(found);
        }
    }
    None
}

fn sibling_paths(exe: &Path) -> Result<(PathBuf, PathBuf), SwapError> {
    let name = exe
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| SwapError::Other("Invalid executable path.".into()))?;
    let parent = exe
        .parent()
        .ok_or_else(|| SwapError::Other("Invalid executable directory.".into()))?;
    Ok((
        parent.join(format!("{name}.new")),
        parent.join(format!("{name}.old")),
    ))
}

fn map_io_err(ctx: &str, err: io::Error) -> SwapError {
    if err.kind() == io::ErrorKind::PermissionDenied {
        SwapError::PermissionDenied
    } else {
        SwapError::Other(format!("{ctx}: {err}"))
    }
}

fn swap_executable(target: &Path, staged: &Path) -> Result<(), SwapError> {
    swap_executable_with(target, staged, |from, to| fs::rename(from, to))
}

fn swap_executable_with<F>(target: &Path, staged: &Path, rename: F) -> Result<(), SwapError>
where
    F: Fn(&Path, &Path) -> io::Result<()>,
{
    let (new_path, old_path) = sibling_paths(target)?;
    for path in [&new_path, &old_path] {
        if let Err(e) = fs::remove_file(path)
            && e.kind() != io::ErrorKind::NotFound
        {
            return Err(map_io_err("Could not clean previous update file", e));
        }
    }
    fs::copy(staged, &new_path).map_err(|e| map_io_err("Could not stage update", e))?;
    if let Err(e) = rename(target, &old_path) {
        let _ = fs::remove_file(&new_path);
        return Err(map_io_err("Could not replace executable", e));
    }
    if let Err(e) = rename(&new_path, target) {
        // Restore the original executable before reporting failure.
        let _ = rename(&old_path, target);
        let _ = fs::remove_file(&new_path);
        return Err(map_io_err("Could not finalize update", e));
    }
    Ok(())
}

/// Best-effort removes leftover `.new` and `.old` executable files from a prior update.
pub fn cleanup_old_executable(exe: &Path) {
    let Ok((new_path, old_path)) = sibling_paths(exe) else {
        return;
    };
    let _ = fs::remove_file(&new_path);
    match fs::remove_file(&old_path) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(_) => {
            std::thread::spawn(move || {
                for _ in 0..15 {
                    std::thread::sleep(Duration::from_millis(150));
                    match fs::remove_file(&old_path) {
                        Ok(()) => break,
                        Err(e) if e.kind() == io::ErrorKind::NotFound => break,
                        Err(_) => {}
                    }
                }
            });
        }
    }
}

fn now_unix_s() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

fn now_unix_ms() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicU32;

    fn temp_test_dir(name: &str) -> PathBuf {
        static N: AtomicU32 = AtomicU32::new(0);
        let dir = std::env::temp_dir().join(format!(
            "sirenuse-update-test-{}-{}-{name}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn semver_ignores_prereleases_and_compares_numerically() {
        assert_eq!(parse_semver("v0.1.2"), Some((0, 1, 2)));
        assert_eq!(parse_semver("V1.2.3+build.1"), Some((1, 2, 3)));
        assert_eq!(parse_semver("0.2.0-beta.1"), None);
        assert_eq!(parse_semver("0.2"), None);
        assert!(is_newer("0.2.0", "0.10.0"));
        assert!(is_newer("0.1.1", "v0.1.2"));
        assert!(!is_newer("0.1.1", "0.1.1"));
        assert!(!is_newer("0.1.1", "0.2.0-beta.1"));
    }

    #[test]
    fn url_validation_allows_only_github_release_and_download_hosts() {
        assert!(is_allowed_release_url(
            "https://github.com/MinhHoag/Sirenuse/releases/tag/v0.2.0"
        ));
        assert!(!is_allowed_release_url(
            "https://github.com/other/repo/releases/tag/v0.2.0"
        ));
        assert!(!is_allowed_release_url(
            "http://github.com/MinhHoag/Sirenuse/releases/tag/v0.2.0"
        ));
        for ok in [
            "https://github.com/MinhHoag/Sirenuse/releases/download/v0.2.0/Sirenuse-Windows-x64.zip",
            "https://objects.githubusercontent.com/github-production-release-asset/abc",
            "https://release-assets.githubusercontent.com/xyz",
            "https://codeload.github.com/MinhHoag/Sirenuse/zip/refs/tags/v0.2.0",
        ] {
            assert!(is_allowed_download_url(ok), "expected allowed: {ok}");
        }
        for bad in [
            "https://evil.example/Sirenuse-Windows-x64.zip",
            "http://github.com/MinhHoag/Sirenuse/releases/download/v0.2.0/a.zip",
            "https://github.com@evil.example/a.zip",
            "https://github.com:8443/a.zip",
            "file:///C:/Windows/calc.exe",
        ] {
            assert!(!is_allowed_download_url(bad), "expected rejected: {bad}");
        }
    }

    #[test]
    fn parse_release_selects_windows_zip_or_exe_and_skips_prerelease() {
        let draft = r#"{"tag_name":"v0.2.0","html_url":"https://github.com/MinhHoag/Sirenuse/releases/tag/v0.2.0","draft":true}"#;
        assert!(parse_release(draft).is_err());
        let pre = r#"{"tag_name":"v0.2.0","html_url":"https://github.com/MinhHoag/Sirenuse/releases/tag/v0.2.0","prerelease":true}"#;
        assert!(parse_release(pre).is_err());

        let with_zip = r#"{
            "tag_name": "v0.2.0",
            "html_url": "https://github.com/MinhHoag/Sirenuse/releases/tag/v0.2.0",
            "body": "Notes",
            "assets": [
                {"name": "Sirenuse-macOS.zip", "browser_download_url": "https://github.com/MinhHoag/Sirenuse/releases/download/v0.2.0/Sirenuse-macOS.zip"},
                {"name": "Sirenuse-Windows-x64.zip", "browser_download_url": "https://github.com/MinhHoag/Sirenuse/releases/download/v0.2.0/Sirenuse-Windows-x64.zip", "digest": "sha256:0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"}
            ]
        }"#;
        let info = parse_release(with_zip).unwrap();
        assert_eq!(info.version, "0.2.0");
        assert_eq!(info.release_notes.as_deref(), Some("Notes"));
        let asset = info.asset.unwrap();
        assert_eq!(asset.name, "Sirenuse-Windows-x64.zip");
        assert!(asset.sha256.is_some());

        let with_exe = r#"{
            "tag_name": "v0.2.0",
            "html_url": "https://github.com/MinhHoag/Sirenuse/releases/tag/v0.2.0",
            "assets": [
                {"name": "sirenuse.exe", "browser_download_url": "https://github.com/MinhHoag/Sirenuse/releases/download/v0.2.0/sirenuse.exe"}
            ]
        }"#;
        let exe_info = parse_release(with_exe).unwrap();
        assert_eq!(exe_info.asset.as_ref().unwrap().name, "sirenuse.exe");
        assert_eq!(exe_info.asset.unwrap().sha256, None);

        let mac_only = r#"{
            "tag_name": "v0.2.0",
            "html_url": "https://github.com/MinhHoag/Sirenuse/releases/tag/v0.2.0",
            "assets": [
                {"name": "Sirenuse-macOS.zip", "browser_download_url": "https://github.com/MinhHoag/Sirenuse/releases/download/v0.2.0/Sirenuse-macOS.zip"}
            ]
        }"#;
        assert!(parse_release(mac_only).unwrap().asset.is_none());
    }

    #[test]
    fn cache_at_or_below_current_version_does_not_report_available() {
        let cache = UpdateCache {
            last_checked_unix_s: 123,
            latest_version: Some("0.2.0".into()),
            release_url: Some("https://github.com/MinhHoag/Sirenuse/releases/tag/v0.2.0".into()),
            release_notes: Some("Release".into()),
            asset_url: Some("https://github.com/MinhHoag/Sirenuse/releases/download/v0.2.0/Sirenuse-Windows-x64.zip".into()),
            asset_name: Some("Sirenuse-Windows-x64.zip".into()),
            asset_sha256: None,
        };
        assert_eq!(status_from_cache("0.2.0", &cache).phase, UpdatePhase::Idle);
        assert_eq!(status_from_cache("0.3.0", &cache).phase, UpdatePhase::Idle);
        let avail = status_from_cache("0.1.1", &cache);
        assert_eq!(avail.phase, UpdatePhase::Available);
        assert!(!avail.can_install);

        let mut verified_cache = cache;
        verified_cache.asset_sha256 = Some(
            "sha256:0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef".into(),
        );
        let verified = status_from_cache("0.1.1", &verified_cache);
        assert_eq!(verified.phase, UpdatePhase::Available);
        assert!(verified.can_install);
    }

    #[test]
    fn sha256_verification_accepts_match_and_rejects_mismatch() {
        let hex = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
        assert_eq!(
            parse_sha256_digest(Some(&format!("sha256:{hex}"))).unwrap().as_deref(),
            Some(hex)
        );
        assert_eq!(parse_sha256_digest(None).unwrap(), None);
        assert_eq!(parse_sha256_digest(Some("")).unwrap(), None);
        assert!(parse_sha256_digest(Some("md5:abc")).is_err());
        assert!(!has_valid_sha256(None));
        assert!(has_valid_sha256(Some(&format!("sha256:{hex}"))));
        assert!(verify_sha256(hex, &hex.to_ascii_uppercase()).is_ok());
        assert!(verify_sha256(hex, &"f".repeat(64)).is_err());
    }

    #[test]
    fn extract_exe_finds_root_and_nested_and_rejects_missing() {
        let dir = temp_test_dir("zip");
        for (case, rel_path, should_find) in [
            ("root", "sirenuse.exe", true),
            ("nested", "Sirenuse-Windows-x64/sirenuse.exe", true),
            ("missing", "readme.txt", false),
        ] {
            let src = dir.join(format!("{case}-src"));
            let file_path = src.join(rel_path);
            fs::create_dir_all(file_path.parent().unwrap()).unwrap();
            fs::write(&file_path, b"dummy").unwrap();
            let top = rel_path.split('/').next().unwrap();
            let zip_path = dir.join(format!("{case}.zip"));
            let status = Command::new(tar_path())
                .args(["-a", "-cf"])
                .arg(&zip_path)
                .arg("-C")
                .arg(&src)
                .arg(top)
                .creation_flags(CREATE_NO_WINDOW)
                .status()
                .unwrap();
            assert!(status.success(), "tar failed to create {case}.zip");
            let out = dir.join(format!("{case}-out"));
            fs::create_dir_all(&out).unwrap();
            let res = extract_exe_from_zip(&zip_path, &out);
            assert_eq!(res.is_ok(), should_find, "unexpected result for {case}: {res:?}");
            if let Ok(found) = res {
                assert_eq!(fs::read(found).unwrap(), b"dummy");
            }
        }
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn swap_executable_replaces_and_rolls_back_on_error() {
        let dir = temp_test_dir("swap");
        let target = dir.join("sirenuse.exe");
        let staged = dir.join("staged.exe");
        fs::write(&target, b"old-bin").unwrap();
        fs::write(&staged, b"new-bin").unwrap();

        swap_executable(&target, &staged).unwrap();
        assert_eq!(fs::read(&target).unwrap(), b"new-bin");
        assert_eq!(fs::read(dir.join("sirenuse.exe.old")).unwrap(), b"old-bin");

        // Inject failure on the second rename (new -> target) to verify rollback restores old -> target.
        fs::write(&target, b"v1").unwrap();
        fs::write(&staged, b"v2").unwrap();
        let calls = AtomicU32::new(0);
        let res = swap_executable_with(&target, &staged, |from, to| {
            if calls.fetch_add(1, Ordering::Relaxed) == 1 {
                Err(io::Error::new(io::ErrorKind::Other, "simulated failure"))
            } else {
                fs::rename(from, to)
            }
        });
        assert!(res.is_err());
        assert_eq!(fs::read(&target).unwrap(), b"v1");
        assert!(!dir.join("sirenuse.exe.new").exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn cleanup_old_executable_removes_leftovers() {
        let dir = temp_test_dir("cleanup");
        let exe = dir.join("sirenuse.exe");
        let old = dir.join("sirenuse.exe.old");
        let new = dir.join("sirenuse.exe.new");
        fs::write(&exe, b"live").unwrap();
        fs::write(&old, b"old").unwrap();
        fs::write(&new, b"new").unwrap();

        cleanup_old_executable(&exe);
        assert!(exe.exists());
        assert!(!old.exists());
        assert!(!new.exists());
        let _ = fs::remove_dir_all(&dir);
    }
}
