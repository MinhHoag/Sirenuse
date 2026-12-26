//! On-demand fullscreen process. Only the window thread owns Direct2D resources.
mod paint;
use image::{DynamicImage, RgbaImage, imageops::FilterType};
use paint::Canvas;
use sirenuse_core::{
    hotkeys::parse_binding,
    ipc::{
        DaemonStatus, IpcEndpoint, IpcRequest, IpcResponse, MediaCommand, MediaSourceInfo,
        send_request,
    },
    model::{Lyrics, PlaybackStatus},
    settings::{Hotkeys, Settings},
};
use sirenuse_island::lyrics;
use std::{
    path::Path,
    sync::mpsc,
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Foundation::*,
        Graphics::Gdi::*,
        System::LibraryLoader::GetModuleHandleW,
        UI::{
            HiDpi::*,
            Input::KeyboardAndMouse::{
                GetKeyState, ReleaseCapture, SetCapture, VK_CONTROL, VK_MENU, VK_SHIFT,
            },
            WindowsAndMessaging::*,
        },
    },
    core::w,
};

const MAX_COVER_PX: u32 = 1600;
const IDLE_HIDE_MS: u64 = 2500;

pub(crate) struct ArtSurfaces {
    pub wash: Option<RgbaImage>,
    pub cover_sharp: Option<RgbaImage>,
    pub cover_poster: Option<RgbaImage>,
    pub accent: [f32; 3],
}

impl Default for ArtSurfaces {
    fn default() -> Self {
        Self {
            wash: None,
            cover_sharp: None,
            cover_poster: None,
            accent: [0.85, 0.90, 1.0],
        }
    }
}

pub(crate) struct Content {
    pub lyrics: Option<Lyrics>,
    pub art: ArtSurfaces,
    pub settings: Settings,
}

pub(crate) struct Sample {
    pub status: DaemonStatus,
    pub position: u64,
    pub at: Instant,
    pub content: Option<Content>,
}

impl Sample {
    pub(crate) fn playing(&self) -> bool {
        self.status.playback == PlaybackStatus::Playing
    }
    pub(crate) fn elapsed(&self) -> u64 {
        if self.playing() {
            self.at.elapsed().as_millis() as u64
        } else {
            0
        }
    }
}

enum PollCommand {
    Media(MediaCommand),
    RefetchLyrics,
    Translate(bool),
    SelectMediaSource(Option<String>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ControlHit {
    Pin,
    Sources,
    SourceAuto,
    SourceRow(usize),
    Island,
    Stage,
    Translate,
    Close,
    Maximize,
    Minimize,
    Artwork,
    Words,
    SeekActive,
    SeekIdle,
    Previous,
    PlayPause,
    Next,
    Audio,
    Equalizer,
    Refetch,
    Settings,
    Exit,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DragMode {
    Active(u64),
    Idle(u64),
}

impl DragMode {
    fn pos(self) -> u64 {
        match self {
            Self::Active(p) | Self::Idle(p) => p,
        }
    }
    fn is_idle(self) -> bool {
        matches!(self, Self::Idle(_))
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct ControlMetrics {
    pub u: f32,
    pub seek_left: f32,
    pub seek_right: f32,
    pub seek_y: f32,
    pub row_y: f32,
    pub prev_x: f32,
    pub play_x: f32,
    pub next_x: f32,
    pub audio_x: f32,
    pub refetch_x: f32,
    pub settings_x: f32,
    pub exit_x: f32,
    pub idle_bar_h: f32,
}

pub(crate) fn control_metrics(w: f32, h: f32) -> ControlMetrics {
    let u = (w / 1920.).min(h / 1080.).max(0.44);
    let seek_left = w * 0.28;
    let seek_right = w * 0.72;
    let seek_y = h * 0.892;
    let row_y = h * 0.948;
    let center = w * 0.50;
    let gap = 72. * u;
    let right_edge = (w - 56. * u).max(center + 220. * u);
    let step = 52. * u;
    ControlMetrics {
        u,
        seek_left,
        seek_right,
        seek_y,
        row_y,
        prev_x: center - gap,
        play_x: center,
        next_x: center + gap,
        audio_x: right_edge - step * 3.,
        refetch_x: right_edge - step * 2.,
        settings_x: right_edge - step,
        exit_x: right_edge,
        idle_bar_h: (3. * u).max(2.5),
    }
}

pub(crate) fn windowed_chrome_hit(x: f32, y: f32, w: f32) -> Option<ControlHit> {
    if !(0.0..38.0).contains(&y) || x < w - 132.0 || x > w {
        return None;
    }
    Some(if x >= w - 44.0 {
        ControlHit::Close
    } else if x >= w - 88.0 {
        ControlHit::Maximize
    } else {
        ControlHit::Minimize
    })
}

pub(crate) const FS_SOURCES_VISIBLE: usize = 4;
pub(crate) const MINI_SOURCES_VISIBLE: usize = 3;
static MINI_PILL_W: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(144.0_f32.to_bits());

pub(crate) fn source_pill_width_for_text(text_w: f32, min_w: f32, max_w: f32) -> f32 {
    (18. + text_w.ceil() + 20.).clamp(min_w, max_w)
}

pub(crate) fn fs_source_pill_rect_w(w: f32, h: f32, pill_w: f32) -> (f32, f32, f32, f32) {
    let m = control_metrics(w, h);
    let u = m.u;
    let max_w = (132. * u).clamp(96., 170.);
    (
        94. * u,
        m.row_y - 13. * u,
        pill_w.clamp(62. * u.max(0.75), max_w),
        26. * u,
    )
}

#[cfg(test)]
pub(crate) fn fs_source_pill_rect(w: f32, h: f32) -> (f32, f32, f32, f32) {
    let u = control_metrics(w, h).u;
    fs_source_pill_rect_w(w, h, (132. * u).clamp(96., 170.))
}

pub(crate) fn fs_source_popover_rect(w: f32, h: f32, rows: usize) -> (f32, f32, f32, f32) {
    let m = control_metrics(w, h);
    let u = m.u;
    let pw = (256. * u).clamp(220., 300.);
    let shown = rows.max(1).min(FS_SOURCES_VISIBLE);
    let row_h = 40. * u;
    let gap = 4. * u;
    let ph = 38. * u + shown as f32 * row_h + shown.saturating_sub(1) as f32 * gap + 12. * u;
    let left = (44. * u).min((w - pw - 12.).max(8.));
    let top = (m.row_y - 26. * u - ph).max(16.);
    (left, top, pw, ph)
}

pub(crate) fn mini_source_pill_rect_w(w: f32, pill_w: f32) -> (f32, f32, f32, f32) {
    let max_w = (w - 90.).clamp(84., 144.);
    (42., 7., pill_w.clamp(62., max_w), 24.)
}

pub(crate) fn mini_source_popover_rect(w: f32, h: f32) -> (f32, f32, f32, f32) {
    (10., 38., (w - 50.).max(140.), (h - 100.).max(110.))
}

pub(crate) fn source_popover_layout(
    r: (f32, f32, f32, f32),
    row_h: f32,
    gap: f32,
    pad: f32,
) -> ((f32, f32, f32, f32), f32, f32, f32) {
    let auto_w = 44.;
    let auto_h = 20.;
    let auto_rect = (r.0 + r.2 - pad - auto_w, r.1 + pad, auto_w, auto_h);
    let list_top = r.1 + pad + auto_h + 8.;
    (auto_rect, list_top, row_h, gap)
}

fn in_rect(x: f32, y: f32, r: (f32, f32, f32, f32)) -> bool {
    x >= r.0 && x <= r.0 + r.2 && y >= r.1 && y <= r.1 + r.3
}

pub(crate) fn hit_source_popover(
    x: f32,
    y: f32,
    pop: (f32, f32, f32, f32),
    row_h: f32,
    gap: f32,
    pad: f32,
    total_rows: usize,
    visible_rows: usize,
    scroll: usize,
) -> Option<ControlHit> {
    if !in_rect(x, y, pop) {
        return None;
    }
    let (auto_rect, list_top, rh, rg) = source_popover_layout(pop, row_h, gap, pad);
    if in_rect(x, y, auto_rect) {
        return Some(ControlHit::SourceAuto);
    }
    let scrollable = total_rows > visible_rows;
    let rw = (pop.2 - pad * 2. - if scrollable { 7. } else { 0. }).max(1.);
    for i in 0..visible_rows {
        let idx = scroll + i;
        if idx >= total_rows {
            break;
        }
        let ry = list_top + i as f32 * (rh + rg);
        if ry + rh > pop.1 + pop.3 - pad * 0.5 {
            break;
        }
        if in_rect(x, y, (pop.0 + pad, ry, rw, rh)) {
            return Some(ControlHit::SourceRow(idx));
        }
    }
    None
}

#[cfg(test)]
pub(crate) fn hit_test(
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    controls_visible: bool,
) -> Option<ControlHit> {
    let u = control_metrics(w, h).u;
    hit_test_with_pill(x, y, w, h, controls_visible, (132. * u).clamp(96., 170.))
}

pub(crate) fn hit_test_with_pill(
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    controls_visible: bool,
    source_pill_w: f32,
) -> Option<ControlHit> {
    let m = control_metrics(w, h);
    let u = m.u;
    // Keep mode switches responsive on the first click as the bar fades in.
    if (y - m.row_y).abs() <= 22. * u {
        for (cx, hit) in [
            (56. * u, ControlHit::Translate),
            (m.audio_x - 156. * u, ControlHit::Equalizer),
            (m.audio_x - 104. * u, ControlHit::Island),
            (m.audio_x - 52. * u, ControlHit::Stage),
        ] {
            if (x - cx).abs() <= 22. * u {
                return Some(hit);
            }
        }
    }
    if !controls_visible {
        if y >= h - 18. * u && (0.0..=w).contains(&x) {
            return Some(ControlHit::SeekIdle);
        }
        return None;
    }
    if in_rect(x, y, fs_source_pill_rect_w(w, h, source_pill_w)) {
        return Some(ControlHit::Sources);
    }
    if (y - m.seek_y).abs() <= 16. * u && x >= m.seek_left - 10. * u && x <= m.seek_right + 10. * u
    {
        return Some(ControlHit::SeekActive);
    }
    let hit_circle = |cx: f32, cy: f32, r: f32| {
        let dx = x - cx;
        let dy = y - cy;
        dx * dx + dy * dy <= r * r
    };
    if hit_circle(m.play_x, m.row_y, 28. * u) {
        return Some(ControlHit::PlayPause);
    }
    if hit_circle(m.prev_x, m.row_y, 24. * u) {
        return Some(ControlHit::Previous);
    }
    if hit_circle(m.next_x, m.row_y, 24. * u) {
        return Some(ControlHit::Next);
    }
    if hit_circle(m.audio_x, m.row_y, 22. * u) {
        return Some(ControlHit::Audio);
    }
    if hit_circle(m.refetch_x, m.row_y, 22. * u) {
        return Some(ControlHit::Refetch);
    }
    if hit_circle(m.settings_x, m.row_y, 22. * u) {
        return Some(ControlHit::Settings);
    }
    if hit_circle(m.exit_x, m.row_y, 22. * u) {
        return Some(ControlHit::Exit);
    }
    if y >= h - 10. * u && (0.0..=w).contains(&x) {
        return Some(ControlHit::SeekIdle);
    }
    None
}

pub(crate) fn seek_active(x: f32, w: f32, h: f32, duration: u64) -> Option<u64> {
    if duration == 0 {
        return None;
    }
    let m = control_metrics(w, h);
    let span = (m.seek_right - m.seek_left).max(1.);
    Some((((x - m.seek_left) / span).clamp(0., 1.) * duration as f32).round() as u64)
}

pub(crate) fn seek_idle(x: f32, w: f32, duration: u64) -> Option<u64> {
    if duration == 0 || w <= 0. {
        return None;
    }
    Some(((x / w).clamp(0., 1.) * duration as f32).round() as u64)
}

pub(crate) fn should_exit_on_disconnect(
    seen_daemon: bool,
    consecutive_failures: u32,
    endpoint_present: bool,
) -> bool {
    if !endpoint_present {
        return true;
    }
    if seen_daemon {
        consecutive_failures >= 2
    } else {
        consecutive_failures >= 3
    }
}

// Decoding and IPC never block Esc or repaint. Send large assets once per revision.
fn poll(tx: mpsc::SyncSender<Sample>, commands: mpsc::Receiver<PollCommand>, mini: bool) {
    let mut cover_track = None;
    let mut pending: Option<mpsc::Receiver<Vec<u8>>> = None;
    let mut upgraded = None;
    let mut revision = 0;
    let mut seen_daemon = false;
    let mut consecutive_failures = 0u32;
    loop {
        if let Some(bytes) = pending.as_ref().and_then(|rx| rx.try_recv().ok()) {
            upgraded = Some(bytes);
            pending = None;
            revision = 0;
        }
        let result = send_request(IpcRequest::Stage { revision });
        let sample = if let Ok(IpcResponse::Stage {
            status,
            revision: next,
            lyrics,
            art,
            settings,
            lyric_position_ms,
        }) = result
        {
            seen_daemon = true;
            consecutive_failures = 0;
            let at = Instant::now();
            let content = (next != revision || revision == 0).then(|| {
                let mut settings = settings.unwrap_or_default();
                sirenuse_win::fonts::resolve_aurora(&mut settings);
                let prepared_lyrics = lyrics.map(|l| {
                    use sirenuse_core::model::Singer;
                    let mut prepared = lyrics::prepared(&l, &settings);
                    if !prepared.lines.iter().any(|l| l.singer == Singer::Right) {
                        for line in &mut prepared.lines {
                            if line.singer == Singer::Left {
                                line.singer = Singer::Unspecified;
                            }
                        }
                    }
                    prepared
                });
                let track = status.track.as_ref().filter(|t| !mini && !t.album.is_empty()
                    && sirenuse_lyrics::providers::is_spotify(t)
                    && settings.lyrics.providers.iter().any(|p| p.id == "amll" && p.enabled));
                let key = track.filter(|_| art.is_some()).map(|t| (t.key(), t.album.clone()));
                if key != cover_track {
                    cover_track = key;
                    upgraded = None;
                    pending = None;
                    if let (Some(t), Some(bytes)) = (track, art.as_deref()) {
                        if image_side(bytes).is_some_and(|side| side < 1200) {
                            let t = t.clone();
                            let (send, recv) = mpsc::channel();
                            pending = Some(recv);
                            std::thread::spawn(move || {
                                let Ok(runtime) = tokio::runtime::Builder::new_current_thread().enable_all().build() else { return };
                                let Ok(provider) = sirenuse_lyrics::providers::Providers::new(&sirenuse_core::store::data_dir()) else { return };
                                if let Some(bytes) = runtime.block_on(provider.album_cover(&t)) {
                                    let _ = send.send(bytes);
                                }
                            });
                        }
                    }
                }
                let better = upgraded.as_deref().filter(|b| image_side(b) > art.as_deref().and_then(image_side));
                let poster = paint::StageLayout::from_u8(settings.appearance.stage_layout) == paint::StageLayout::Poster;
                let make = |bytes| build_surfaces(bytes, &settings, mini || !poster, mini || poster);
                let mut art_surfaces = make(better.or(art.as_deref()));
                if better.is_some() && art_surfaces.cover_sharp.is_none() && art_surfaces.cover_poster.is_none() {
                    art_surfaces = make(art.as_deref());
                }
                Content {
                    lyrics: prepared_lyrics,
                    art: art_surfaces,
                    settings,
                }
            });
            revision = next;
            Some(Sample {
                status,
                position: lyric_position_ms,
                at,
                content,
            })
        } else {
            consecutive_failures = consecutive_failures.saturating_add(1);
            let endpoint_present = IpcEndpoint::load().is_some();
            if should_exit_on_disconnect(seen_daemon, consecutive_failures, endpoint_present) {
                break;
            }
            revision = 0;
            None
        };
        let interval = if sample.as_ref().is_some_and(Sample::playing) {
            150
        } else if sample.is_some() {
            350
        } else {
            250
        };
        if let Some(s) = sample {
            if tx.send(s).is_err() {
                break;
            }
        }
        match commands.recv_timeout(Duration::from_millis(interval)) {
            Ok(PollCommand::Media(command)) => {
                let _ = send_request(IpcRequest::Media { command });
            }
            Ok(PollCommand::Translate(enabled)) => {
                let _ = send_request(IpcRequest::PatchSettings {
                    patch: serde_json::json!({"typography":{"second_line": if enabled {"translation"} else {"off"}}}),
                });
            }
            Ok(PollCommand::RefetchLyrics) => {
                let _ = send_request(IpcRequest::RefetchLyrics);
            }
            Ok(PollCommand::SelectMediaSource(app_id)) => {
                let _ = send_request(IpcRequest::SelectMediaSource { app_id });
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
            Err(mpsc::RecvTimeoutError::Timeout) => {}
        }
    }
}

fn image_side(bytes: &[u8]) -> Option<u32> {
    let (w, h) = image::ImageReader::new(std::io::Cursor::new(bytes))
        .with_guessed_format().ok()?.into_dimensions().ok()?;
    Some(w.min(h))
}

fn decode_image_bytes(bytes: &[u8]) -> Option<DynamicImage> {
    let mut reader = image::ImageReader::new(std::io::Cursor::new(bytes))
        .with_guessed_format()
        .ok()?;
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(96 << 20);
    reader.limits(limits);
    reader.decode().ok()
}

fn decode_custom_bg(path: &Path) -> Option<DynamicImage> {
    let mut reader = image::ImageReader::open(path)
        .ok()?
        .with_guessed_format()
        .ok()?;
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(96 << 20);
    reader.limits(limits);
    reader.decode().ok()
}

fn smootherstep(t: f32) -> f32 {
    let t = t.clamp(0., 1.);
    t * t * t * (t * (t * 6. - 15.) + 10.)
}

fn extract_accent(img: &DynamicImage) -> [f32; 3] {
    let small = img.thumbnail(32, 32).to_rgba8();
    let mut best = [0.85f32, 0.90, 1.0];
    let mut best_score = 0.0f32;
    for p in small.pixels() {
        let r = p[0] as f32 / 255.;
        let g = p[1] as f32 / 255.;
        let b = p[2] as f32 / 255.;
        let max = r.max(g).max(b);
        let min = r.min(g).min(b);
        let sat = if max > 0.01 { (max - min) / max } else { 0. };
        let lum = 0.299 * r + 0.587 * g + 0.114 * b;
        // Favor vibrant mid-bright colors that read well on dark surfaces.
        let score = sat * (1. - (lum - 0.58).abs() * 1.4).max(0.);
        if score > best_score {
            best_score = score;
            // Lift toward pastel-bright so text stays high-contrast.
            best = [
                (r * 0.55 + 0.45).clamp(0.45, 1.0),
                (g * 0.55 + 0.45).clamp(0.45, 1.0),
                (b * 0.55 + 0.45).clamp(0.45, 1.0),
            ];
        }
    }
    best
}

fn make_wash(img: &DynamicImage, blur: u32, darkening: f32, is_custom: bool) -> RgbaImage {
    let blur = blur.min(40);
    let mut surface = if blur == 0 {
        let cap = if is_custom { MAX_COVER_PX } else { 512 };
        if img.width().max(img.height()) > cap {
            img.resize(cap, cap, FilterType::Lanczos3).to_rgba8()
        } else {
            img.to_rgba8()
        }
    } else {
        let sigma = (blur as f32 * 0.45).clamp(0.5, 18.0);
        img.resize(256, 256, FilterType::Triangle)
            .blur(sigma)
            .to_rgba8()
    };
    let shade = (1.0 - darkening.clamp(0.0, 0.9) * 0.85).clamp(0.18, 0.85);
    let (_, h) = surface.dimensions();
    let hf = h.max(1) as f32;
    for (x, y, p) in surface.enumerate_pixels_mut() {
        let _ = x;
        let yf = y as f32 / hf;
        let vignette = 1.0 - 0.52 * yf.powi(3);
        let a = p[3] as f32;
        let gain = (a / 255.) * shade * vignette;
        p.0.swap(0, 2);
        for c in &mut p.0[..3] {
            *c = (*c as f32 * gain).clamp(0., 255.) as u8;
        }
        p[3] = a as u8;
    }
    surface
}

fn make_cover_sharp(img: &DynamicImage) -> RgbaImage {
    let (w, h) = (img.width(), img.height());
    let side = w.min(h).min(MAX_COVER_PX).max(1);
    let mut cover = if w == h && w <= MAX_COVER_PX {
        img.to_rgba8()
    } else {
        img.resize_to_fill(side, side, FilterType::Lanczos3)
            .to_rgba8()
    };
    for p in cover.pixels_mut() {
        let a = p[3] as f32;
        let gain = a / 255.;
        p.0.swap(0, 2);
        for c in &mut p.0[..3] {
            *c = (*c as f32 * gain).clamp(0., 255.) as u8;
        }
        p[3] = a as u8;
    }
    cover
}

fn make_cover_poster(img: &DynamicImage) -> RgbaImage {
    let (w, h) = (img.width(), img.height());
    let mut cover = if w.max(h) > MAX_COVER_PX {
        img.resize(MAX_COVER_PX, MAX_COVER_PX, FilterType::Lanczos3)
            .to_rgba8()
    } else {
        img.to_rgba8()
    };
    // Resample small local thumbnails once before feathering, never per frame.
    if w == h && w < 1000 {
        let side = (w * 3).min(1200);
        cover = image::imageops::resize(&cover, side, side, FilterType::Lanczos3);
        cover = image::imageops::unsharpen(&cover, 1.2, 4);
    }
    let (cw, ch) = cover.dimensions();
    let wf = cw.max(1) as f32;
    let hf = ch.max(1) as f32;
    // Wide 65% C2-continuous smootherstep feather on the right edge eliminates any visible seam.
    for (x, y, p) in cover.enumerate_pixels_mut() {
        let xf = x as f32 / wf;
        let yf = y as f32 / hf;
        let t = (1.0 - xf) / 0.65;
        let fade = smootherstep(t);
        let bottom_scrim = 1.0 - 0.58 * yf.powi(4);
        let a = p[3] as f32 * fade;
        let gain = (a / 255.) * 0.92 * bottom_scrim;
        p.0.swap(0, 2);
        for c in &mut p.0[..3] {
            *c = (*c as f32 * gain).clamp(0., 255.) as u8;
        }
        p[3] = a.clamp(0., 255.) as u8;
    }
    cover
}

#[cfg(test)]
fn build_art(art_bytes: Option<&[u8]>, settings: &Settings) -> ArtSurfaces {
    build_surfaces(art_bytes, settings, true, true)
}

fn build_surfaces(art_bytes: Option<&[u8]>, settings: &Settings, sharp: bool, poster: bool) -> ArtSurfaces {
    let album = art_bytes.and_then(decode_image_bytes);
    let custom = settings
        .appearance
        .custom_background
        .as_deref()
        .and_then(decode_custom_bg);
    let blur = settings.appearance.blur;
    let darkening = settings.appearance.darkening;

    let wash = if let Some(ref bg) = custom {
        Some(make_wash(bg, blur, darkening, true))
    } else {
        album
            .as_ref()
            .map(|img| make_wash(img, blur, darkening, false))
    };

    let (cover_sharp, cover_poster, accent) = if let Some(ref img) = album {
        (
            sharp.then(|| make_cover_sharp(img)),
            poster.then(|| make_cover_poster(img)),
            extract_accent(img),
        )
    } else {
        (None, None, ArtSurfaces::default().accent)
    };

    ArtSurfaces {
        wash,
        cover_sharp,
        cover_poster,
        accent,
    }
}

fn launch_settings() {
    if let Ok(exe) = std::env::current_exe() {
        let _ = std::process::Command::new(exe).arg("--settings").spawn();
    }
}

const CLASS: windows::core::PCWSTR = w!("Sirenuse.Fullscreen.Stage");

const MINI_CLASS: windows::core::PCWSTR = w!("Sirenuse.Mini");
pub fn stage_in_front() -> bool {
    unsafe {
        [CLASS, MINI_CLASS].into_iter().any(|class| {
            FindWindowW(class, None)
                .is_ok_and(|h| IsWindowVisible(h).as_bool() && !IsIconic(h).as_bool())
        })
    }
}
pub fn pause_players(paused: bool) {
    unsafe {
        for class in [CLASS, MINI_CLASS] {
            if let Ok(hwnd) = FindWindowW(class, None) {
                if !IsIconic(hwnd).as_bool() {
                    let _ = ShowWindowAsync(hwnd, if paused { SW_HIDE } else { SW_SHOWNA });
                }
            }
        }
    }
}
#[derive(Clone, Copy, Debug)]
struct Mini {
    pinned: bool,
    art: u8,
    lyrics: bool,
    fallback: bool,
}
impl Default for Mini {
    fn default() -> Self {
        Self {
            pinned: true,
            art: 0,
            lyrics: false,
            fallback: false,
        }
    }
}
impl Mini {
    fn apply_settings(
        &mut self,
        prev: Option<&sirenuse_core::settings::MiniPlayerSettings>,
        next: &sirenuse_core::settings::MiniPlayerSettings,
    ) -> (bool, bool) {
        let mut pin_changed = false;
        let mut lyrics_changed = false;
        if prev.is_none_or(|p| p.always_on_top != next.always_on_top) {
            self.pinned = next.always_on_top;
            pin_changed = true;
        }
        if prev.is_none_or(|p| p.show_lyrics != next.show_lyrics) {
            self.lyrics = next.show_lyrics;
            self.fallback = false;
            lyrics_changed = true;
        }
        if prev.is_none_or(|p| p.artwork_style != next.artwork_style) {
            self.art = next.artwork_style.as_u8();
        }
        (pin_changed, lyrics_changed)
    }
    fn cycle(&mut self) {
        self.lyrics = self.fallback || !self.lyrics;
        self.fallback = false;
    }
    fn update_wait(&mut self, changed: bool, available: bool, elapsed: Duration) {
        if changed || available {
            self.fallback = false;
        } else if elapsed >= Duration::from_secs(8) {
            self.fallback = true;
        }
    }
    fn wide(w: f32, h: f32) -> bool {
        w >= 500. && w >= h * 1.38
    }
    const RAIL: [ControlHit; 5] = [
        ControlHit::Exit, ControlHit::Words, ControlHit::Artwork, ControlHit::Stage, ControlHit::Island,
    ];
    #[cfg(test)]
    fn hit(x: f32, y: f32, w: f32, h: f32) -> Option<ControlHit> {
        Self::hit_with_pill(x, y, w, h, (w - 90.).clamp(84., 144.))
    }
    fn hit_with_pill(x: f32, y: f32, w: f32, h: f32, source_pill_w: f32) -> Option<ControlHit> {
        if x < 40. && y < 38. {
            return Some(ControlHit::Pin);
        }
        if in_rect(x, y, mini_source_pill_rect_w(w, source_pill_w)) {
            return Some(ControlHit::Sources);
        }
        if x >= w - 38. && (0.0..38. * Self::RAIL.len() as f32).contains(&y) {
            return Self::RAIL.get((y / 38.) as usize).copied();
        }
        if (y - (h - 70.)).abs() <= 12. {
            return Some(ControlHit::SeekActive);
        }
        if (y - (h - 34.) * 0.49).abs() < 26. {
            let dx = x - w * 0.5;
            if dx.abs() < 25. {
                return Some(ControlHit::PlayPause);
            }
            if (dx + 60.).abs() < 21. {
                return Some(ControlHit::Previous);
            }
            if (dx - 60.).abs() < 21. {
                return Some(ControlHit::Next);
            }
        }
        None
    }
}
fn seek_bar(mini: bool, x: f32, w: f32, h: f32, duration: u64) -> Option<u64> {
    if mini {
        seek_idle(x - 14., w - 28., duration)
    } else {
        seek_active(x, w, h, duration)
    }
}
fn toggle_stage(
    hwnd: HWND,
    fullscreen: &mut bool,
    restore: &mut Option<RECT>,
) -> windows::core::Result<()> {
    unsafe {
        let mut m = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        GetMonitorInfoW(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST), &mut m).ok()?;
        let (style, r) = if *fullscreen {
            let mut r = m.rcWork;
            let (dx, dy) = ((r.right - r.left) / 6, (r.bottom - r.top) / 6);
            r.left += dx;
            r.right -= dx;
            r.top += dy;
            r.bottom -= dy;
            (WS_POPUP, restore.unwrap_or(r))
        } else {
            if IsZoomed(hwnd).as_bool() {
                let _ = ShowWindow(hwnd, SW_RESTORE);
            }
            let mut r = RECT::default();
            GetWindowRect(hwnd, &mut r)?;
            *restore = Some(r);
            (WS_POPUP, m.rcMonitor)
        };
        SetWindowLongW(hwnd, GWL_STYLE, (style | WS_VISIBLE).0 as i32);
        SetWindowPos(
            hwnd,
            None,
            r.left,
            r.top,
            r.right - r.left,
            r.bottom - r.top,
            SWP_FRAMECHANGED | SWP_NOZORDER,
        )?;
        *fullscreen = !*fullscreen;
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, if *fullscreen { 0 } else { 2 });
        Ok(())
    }
}
unsafe extern "system" fn procedure(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            WM_GETMINMAXINFO => {
                let mini = GetWindowLongPtrW(hwnd, GWLP_USERDATA) == 1;
                (*(l.0 as *mut MINMAXINFO)).ptMinTrackSize = if mini {
                    POINT { x: 284, y: 284 }
                } else {
                    POINT { x: 620, y: 410 }
                };
                LRESULT(0)
            }
            WM_NCHITTEST if GetWindowLongPtrW(hwnd, GWLP_USERDATA) != 0 => {
                let mut r = RECT::default();
                let _ = GetWindowRect(hwnd, &mut r);
                let x = l.0 as i16 as i32 - r.left;
                let y = (l.0 >> 16) as i16 as i32 - r.top;
                let width = r.right - r.left;
                let height = r.bottom - r.top;
                let code = match (x < 6, x >= width - 6, y < 6, y >= height - 6) {
                    (true, _, true, _) => HTTOPLEFT,
                    (_, true, true, _) => HTTOPRIGHT,
                    (true, _, _, true) => HTBOTTOMLEFT,
                    (_, true, _, true) => HTBOTTOMRIGHT,
                    (true, _, _, _) => HTLEFT,
                    (_, true, _, _) => HTRIGHT,
                    (_, _, true, _) => HTTOP,
                    (_, _, _, true) => HTBOTTOM,
                    _ if y < 38
                        && GetWindowLongPtrW(hwnd, GWLP_USERDATA) == 2
                        && x < width - 132 =>
                    {
                        HTCAPTION
                    }
                    _ if y < 38 && GetWindowLongPtrW(hwnd, GWLP_USERDATA) == 1 && {
                        let pill_w = f32::from_bits(MINI_PILL_W.load(std::sync::atomic::Ordering::Relaxed));
                        let (px, _, pw, _) = mini_source_pill_rect_w(width as f32, pill_w);
                        x >= (px + pw).ceil() as i32 && x < width - 42
                    } =>
                    {
                        HTCAPTION
                    }
                    _ => HTCLIENT,
                };
                LRESULT(code as isize)
            }
            WM_DESTROY => {
                PostQuitMessage(0);
                LRESULT(0)
            }
            WM_ERASEBKGND => LRESULT(1),
            _ => DefWindowProcW(hwnd, msg, w, l),
        }
    }
}

pub fn run() -> Result<(), Box<dyn std::error::Error>> {
    open(false, false)
}
pub fn run_mini() -> Result<(), Box<dyn std::error::Error>> {
    open(true, false)
}
pub fn switch_to_mini() -> Result<(), Box<dyn std::error::Error>> {
    open(true, true)
}
pub fn toggle_mini() -> Result<(), Box<dyn std::error::Error>> {
    unsafe {
        if let Ok(existing) = FindWindowW(MINI_CLASS, None) {
            PostMessageW(Some(existing), WM_CLOSE, WPARAM(0), LPARAM(0))?;
            return Ok(());
        }
    }
    open(true, true)
}
fn matches_window_binding(combo: &str, vk: u32, ctrl: bool, alt: bool, shift: bool) -> bool {
    let Some(b) = parse_binding(combo) else {
        return false;
    };
    b.vk == Some(vk) && b.ctrl == ctrl && b.alt == alt && b.shift == shift && !b.win
}
fn open(mini: bool, explicit_switch: bool) -> Result<(), Box<dyn std::error::Error>> {
    let class = if mini { MINI_CLASS } else { CLASS };
    unsafe {
        if mini
            && !explicit_switch
            && FindWindowW(CLASS, None)
                .is_ok_and(|h| IsWindowVisible(h).as_bool() && !IsIconic(h).as_bool())
        {
            return Ok(());
        }
        if let Ok(existing) = FindWindowW(class, None) {
            if mini {
                let _ = ShowWindow(existing, SW_RESTORE);
                let _ = SetForegroundWindow(existing);
            } else {
                PostMessageW(Some(existing), WM_CLOSE, WPARAM(0), LPARAM(0))?;
            }
            return Ok(());
        }
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let mut point = POINT::default();
        GetCursorPos(&mut point)?;
        let mut info = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        GetMonitorInfoW(MonitorFromPoint(point, MONITOR_DEFAULTTOPRIMARY), &mut info).ok()?;
        let r = if mini {
            let r = info.rcWork;
            RECT {
                left: r.right - 374,
                top: r.bottom - 374,
                right: r.right - 24,
                bottom: r.bottom - 24,
            }
        } else {
            info.rcMonitor
        };
        let instance = GetModuleHandleW(None)?.into();
        if RegisterClassW(&WNDCLASSW {
            hInstance: instance,
            lpszClassName: class,
            lpfnWndProc: Some(procedure),
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            ..Default::default()
        }) == 0
        {
            return Err(windows::core::Error::from_thread().into());
        }
        let hwnd = CreateWindowExW(
            WS_EX_APPWINDOW,
            class,
            if mini {
                w!("Sirenuse Mini")
            } else {
                w!("Sirenuse")
            },
            WS_POPUP,
            r.left,
            r.top,
            r.right - r.left,
            r.bottom - r.top,
            None,
            None,
            Some(instance),
            None,
        )?;
        if mini {
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, 1);
        }
        if let Ok(other) = FindWindowW(if mini { CLASS } else { MINI_CLASS }, None) {
            let _ = ShowWindowAsync(other, SW_HIDE);
            let _ = PostMessageW(Some(other), WM_CLOSE, WPARAM(0), LPARAM(0));
        }
        if mini {
            SetWindowPos(
                hwnd,
                Some(HWND_TOPMOST),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE,
            )?;
        }
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = SetForegroundWindow(hwnd);
        let result = stage(hwnd, mini);
        if IsWindow(Some(hwnd)).as_bool() {
            let _ = DestroyWindow(hwnd);
        }
        result?;
        Ok(())
    }
}

fn stage(hwnd: HWND, mini: bool) -> windows::core::Result<()> {
    let (tx, rx) = mpsc::sync_channel(1);
    let (send, commands) = mpsc::channel();
    std::thread::spawn(move || poll(tx, commands, mini));
    let mut canvas = Canvas::new(hwnd)?;
    let mut sample: Option<Sample> = None;
    let mut content: Option<Content> = None;
    let mut drag: Option<DragMode> = None;
    let mut hover: Option<ControlHit> = None;
    let mut sources_open = false;
    let mut sources_scroll = 0usize;
    let mut equalizer = false;
    let mut analyzer = sirenuse_win::audio::Analyzer::new();
    let mut audio_menu: Option<std::thread::JoinHandle<()>> = None;
    let mut dirty = true;
    let started = Instant::now();
    let mut last_tick = started;
    let mut frame = started;
    let mut last_activity = started;
    let mut last_cursor: Option<(i16, i16)> = None;
    let mut controls_alpha: f32 = if mini { 0. } else { 1. };
    let mut fade_start = started;
    let mut fade_from = controls_alpha;
    let mut fade_to = controls_alpha;
    let mut fullscreen = !mini;
    let mut restore = None;
    let mut player = Mini::default();
    let mut last_mini_settings: Option<sirenuse_core::settings::MiniPlayerSettings> = None;
    let mut waiting = started;
    let mut rounded_size = (0, 0);
    let mut anim_phase: f32 = 0.0;
    let mut vinyl_angle: f32 = 0.0;

    loop {
        let mut bounds = RECT::default();
        unsafe {
            GetClientRect(hwnd, &mut bounds)?;
        }
        if bounds.right > 0
            && bounds.bottom > 0
            && canvas.size() != (bounds.right as f32, bounds.bottom as f32)
        {
            canvas.resize(bounds.right as u32, bounds.bottom as u32)?;
            dirty = true;
        }
        let (w, h) = canvas.size();
        let u_now = control_metrics(w, h).u;
        let current_sources = sample
            .as_ref()
            .map(|s| s.status.media_sources.as_slice())
            .unwrap_or(&[]);
        let source_pill_w = if mini {
            let max_w = (w - 90.).clamp(84., 144.);
            let pw = canvas.measure_source_pill_width(current_sources, 11., 62., max_w);
            MINI_PILL_W.store(pw.to_bits(), std::sync::atomic::Ordering::Relaxed);
            pw
        } else {
            let font_sz = (11. * u_now).clamp(10.5, 12.);
            let max_w = (132. * u_now).clamp(96., 170.);
            canvas.measure_source_pill_width(current_sources, font_sz, 62. * u_now.max(0.75), max_w)
        };
        if mini && rounded_size != (w as i32, h as i32) {
            rounded_size = (w as i32, h as i32);
            unsafe {
                let region =
                    CreateRoundRectRgn(0, 0, rounded_size.0 + 1, rounded_size.1 + 1, 36, 36);
                if SetWindowRgn(hwnd, Some(region), true) == 0 {
                    let _ = DeleteObject(region.into());
                }
            }
        }
        let mut msg = MSG::default();
        unsafe {
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                let ix = msg.lParam.0 as i16;
                let iy = (msg.lParam.0 >> 16) as i16;
                let x = ix as f32;
                let y = iy as f32;
                let duration = sample.as_ref().map_or(0, |s| s.status.duration_ms);
                let mut command: Option<PollCommand> = None;
                match msg.message {
                    WM_QUIT => return Ok(()),
                    WM_PAINT => dirty = true,
                    WM_KEYDOWN => {
                        last_activity = Instant::now();
                        dirty = true;
                        let vk = msg.wParam.0 as u32;
                        let repeat = msg.lParam.0 & (1 << 30) != 0;
                        let ctrl = GetKeyState(VK_CONTROL.0 as i32) < 0;
                        let alt = GetKeyState(VK_MENU.0 as i32) < 0;
                        let shift = GetKeyState(VK_SHIFT.0 as i32) < 0;
                        let default_keys = Hotkeys::default();
                        let hotkeys = content
                            .as_ref()
                            .map_or(&default_keys, |c| &c.settings.behavior.hotkeys);
                        if vk == 27 && sources_open && !repeat {
                            sources_open = false;
                        } else if vk == 27 && mini {
                            return Ok(());
                        } else if vk == 27 && !mini && fullscreen && !repeat {
                            toggle_stage(hwnd, &mut fullscreen, &mut restore)?;
                        } else if hotkeys.window_enabled {
                            if !mini
                                && !repeat
                                && matches_window_binding(&hotkeys.fullscreen_stage, vk, ctrl, alt, shift)
                            {
                                toggle_stage(hwnd, &mut fullscreen, &mut restore)?;
                            } else if mini
                                && !repeat
                                && matches_window_binding(&hotkeys.mini_view, vk, ctrl, alt, shift)
                            {
                                player.cycle();
                                waiting = Instant::now();
                            } else if !repeat
                                && matches_window_binding(&hotkeys.play_pause, vk, ctrl, alt, shift)
                            {
                                command = Some(PollCommand::Media(MediaCommand::PlayPause));
                            } else if duration > 0
                                && matches_window_binding(&hotkeys.seek_back, vk, ctrl, alt, shift)
                            {
                                let pos = sample.as_ref().map_or(0, |s| {
                                    s.status.position_ms.saturating_add(s.elapsed())
                                });
                                command = Some(PollCommand::Media(MediaCommand::Seek {
                                    position_ms: pos.saturating_sub(5000).min(duration),
                                }));
                            } else if duration > 0
                                && matches_window_binding(&hotkeys.seek_forward, vk, ctrl, alt, shift)
                            {
                                let pos = sample.as_ref().map_or(0, |s| {
                                    s.status.position_ms.saturating_add(s.elapsed())
                                });
                                command = Some(PollCommand::Media(MediaCommand::Seek {
                                    position_ms: pos.saturating_add(5000).min(duration),
                                }));
                            }
                        }
                    }
                    WM_MOUSEMOVE => {
                        if last_cursor != Some((ix, iy)) {
                            last_cursor = Some((ix, iy));
                            last_activity = Instant::now();
                            dirty = true;
                        }
                        if let Some(mode) = drag {
                            let next = if mode.is_idle() {
                                seek_idle(x, w, duration).map(DragMode::Idle)
                            } else {
                                seek_bar(mini, x, w, h, duration).map(DragMode::Active)
                            };
                            if next.is_some() {
                                drag = next;
                                dirty = true;
                            }
                        } else {
                            let next_hover = if sources_open {
                                let source_count =
                                    sample.as_ref().map_or(0, |s| s.status.media_sources.len());
                                let u = control_metrics(w, h).u;
                                let (pop, rh, gap, pad, vis) = if mini {
                                    (
                                        mini_source_popover_rect(w, h),
                                        38.,
                                        4.,
                                        8.,
                                        MINI_SOURCES_VISIBLE,
                                    )
                                } else {
                                    (
                                        fs_source_popover_rect(w, h, source_count),
                                        40. * u,
                                        4. * u,
                                        9. * u,
                                        FS_SOURCES_VISIBLE,
                                    )
                                };
                                hit_source_popover(
                                    x,
                                    y,
                                    pop,
                                    rh,
                                    gap,
                                    pad,
                                    source_count,
                                    vis,
                                    sources_scroll,
                                )
                                .or_else(|| {
                                    let pill = if mini {
                                        mini_source_pill_rect_w(w, source_pill_w)
                                    } else {
                                        fs_source_pill_rect_w(w, h, source_pill_w)
                                    };
                                    in_rect(x, y, pill).then_some(ControlHit::Sources)
                                })
                            } else if mini {
                                Mini::hit_with_pill(x, y, w, h, source_pill_w)
                            } else {
                                (!fullscreen)
                                    .then(|| windowed_chrome_hit(x, y, w))
                                    .flatten()
                                    .or_else(|| hit_test_with_pill(x, y, w, h, controls_alpha > 0.15, source_pill_w))
                            };
                            if next_hover != hover {
                                hover = next_hover;
                                dirty = true;
                            }
                        }
                    }
                    WM_LBUTTONDOWN => {
                        let was_visible = controls_alpha > 0.15;
                        last_activity = Instant::now();
                        let source_list = sample
                            .as_ref()
                            .map(|s| s.status.media_sources.as_slice())
                            .unwrap_or(&[]);
                        if sources_open {
                            let u = control_metrics(w, h).u;
                            let (pop, rh, gap, pad, vis) = if mini {
                                (
                                    mini_source_popover_rect(w, h),
                                    38.,
                                    4.,
                                    8.,
                                    MINI_SOURCES_VISIBLE,
                                )
                            } else {
                                (
                                    fs_source_popover_rect(w, h, source_list.len()),
                                    40. * u,
                                    4. * u,
                                    9. * u,
                                    FS_SOURCES_VISIBLE,
                                )
                            };
                            match hit_source_popover(
                                x,
                                y,
                                pop,
                                rh,
                                gap,
                                pad,
                                source_list.len(),
                                vis,
                                sources_scroll,
                            ) {
                                Some(ControlHit::SourceAuto) => {
                                    command = Some(PollCommand::SelectMediaSource(None));
                                    sources_open = false;
                                }
                                Some(ControlHit::SourceRow(idx)) => {
                                    if let Some(src) = source_list.get(idx) {
                                        command = Some(PollCommand::SelectMediaSource(Some(
                                            src.app_id.clone(),
                                        )));
                                    }
                                    sources_open = false;
                                }
                                _ => {
                                    if !in_rect(x, y, pop) {
                                        sources_open = false;
                                    }
                                }
                            }
                            if let Some(c) = command.take() {
                                let _ = send.send(c);
                            }
                            dirty = true;
                            continue;
                        }
                        match if mini {
                            Mini::hit_with_pill(x, y, w, h, source_pill_w)
                        } else {
                            (!fullscreen)
                                .then(|| windowed_chrome_hit(x, y, w))
                                .flatten()
                                .or_else(|| hit_test_with_pill(x, y, w, h, was_visible, source_pill_w))
                        } {
                            Some(ControlHit::Pin) => {
                                player.pinned = !player.pinned;
                                SetWindowPos(
                                    hwnd,
                                    Some(if player.pinned {
                                        HWND_TOPMOST
                                    } else {
                                        HWND_NOTOPMOST
                                    }),
                                    0,
                                    0,
                                    0,
                                    0,
                                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                                )?;
                            }
                            Some(ControlHit::Sources) => {
                                sources_open = !sources_open;
                                sources_scroll = 0;
                                last_activity = Instant::now();
                            }
                            Some(ControlHit::SourceAuto | ControlHit::SourceRow(_)) => {}
                            Some(ControlHit::Words) => {
                                player.cycle();
                                waiting = Instant::now();
                            }
                            Some(ControlHit::Island | ControlHit::Close) => return Ok(()),
                            Some(ControlHit::Minimize) => {
                                let _ = ShowWindow(hwnd, SW_MINIMIZE);
                            }
                            Some(ControlHit::Stage) => {
                                if let Ok(exe) = std::env::current_exe() {
                                    let _ = std::process::Command::new(exe)
                                        .arg(if mini {
                                            "--fullscreen"
                                        } else {
                                            "--switch-to-mini"
                                        })
                                        .spawn();
                                }
                            }
                            Some(ControlHit::Translate) => {
                                command=Some(PollCommand::Translate(content.as_ref().is_none_or(|c|c.settings.typography.second_line!=sirenuse_core::settings::SecondLineMode::Translation)));
                            }
                            Some(ControlHit::Artwork) => {
                                if !player.lyrics || Mini::wide(w, h) {
                                    player.art = (player.art + 1) % 3;
                                }
                                player.lyrics = false;
                            }
                            Some(ControlHit::Maximize) => {
                                toggle_stage(hwnd, &mut fullscreen, &mut restore)?
                            }
                            Some(ControlHit::Exit) if !mini => {
                                toggle_stage(hwnd, &mut fullscreen, &mut restore)?
                            }
                            Some(ControlHit::SeekActive) => {
                                last_activity = Instant::now();
                                if let Some(p) = seek_bar(mini, x, w, h, duration) {
                                    drag = Some(DragMode::Active(p));
                                    let _ = SetCapture(hwnd);
                                }
                            }
                            Some(ControlHit::SeekIdle) => {
                                if let Some(p) = seek_idle(x, w, duration) {
                                    drag = Some(DragMode::Idle(p));
                                    let _ = SetCapture(hwnd);
                                }
                            }
                            Some(ControlHit::Previous) => {
                                last_activity = Instant::now();
                                command = Some(PollCommand::Media(MediaCommand::Previous));
                            }
                            Some(ControlHit::PlayPause) => {
                                last_activity = Instant::now();
                                command = Some(PollCommand::Media(MediaCommand::PlayPause));
                            }
                            Some(ControlHit::Next) => {
                                last_activity = Instant::now();
                                command = Some(PollCommand::Media(MediaCommand::Next));
                            }
                            Some(ControlHit::Equalizer) => {
                                equalizer = !equalizer;
                                last_activity = Instant::now();
                            }
                            Some(ControlHit::Audio) => {
                                last_activity = Instant::now();
                                if audio_menu.as_ref().is_none_or(|h| h.is_finished()) {
                                    audio_menu =
                                        Some(std::thread::spawn(sirenuse_win::audio::show_menu));
                                }
                            }
                            Some(ControlHit::Refetch) => {
                                last_activity = Instant::now();
                                command = Some(PollCommand::RefetchLyrics);
                            }
                            Some(ControlHit::Settings) => {
                                last_activity = Instant::now();
                                launch_settings();
                            }
                            Some(ControlHit::Exit) => return Ok(()),
                            None => {
                                last_activity = Instant::now();
                            }
                        }
                        dirty = true;
                    }
                    WM_LBUTTONUP => {
                        if let Some(mode) = drag.take() {
                            let _ = ReleaseCapture();
                            let pos = if mode.is_idle() {
                                seek_idle(x, w, duration)
                            } else {
                                seek_bar(mini, x, w, h, duration)
                            };
                            if let Some(position_ms) = pos {
                                command =
                                    Some(PollCommand::Media(MediaCommand::Seek { position_ms }));
                            }
                            dirty = true;
                        }
                    }
                    WM_RBUTTONDOWN | WM_MOUSEWHEEL => {
                        if msg.message == WM_MOUSEWHEEL && sources_open {
                            let delta = (msg.wParam.0 >> 16) as i16;
                            let count =
                                sample.as_ref().map_or(0, |s| s.status.media_sources.len());
                            let vis = if mini {
                                MINI_SOURCES_VISIBLE
                            } else {
                                FS_SOURCES_VISIBLE
                            };
                            let max_scroll = count.saturating_sub(vis);
                            if max_scroll > 0 {
                                sources_scroll = if delta > 0 {
                                    sources_scroll.saturating_sub(1)
                                } else {
                                    (sources_scroll + 1).min(max_scroll)
                                };
                            }
                        } else if mini && msg.message == WM_MOUSEWHEEL {
                            player.cycle();
                            waiting = Instant::now();
                        }
                        last_activity = Instant::now();
                        dirty = true;
                    }
                    _ => {}
                }
                if let Some(c) = command {
                    let _ = send.send(c);
                }
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }

        match rx.try_recv() {
            Ok(mut next) => {
                if let Some(change) = next.content.take() {
                    if mini {
                        let (pin_changed, lyrics_changed) = player
                            .apply_settings(last_mini_settings.as_ref(), &change.settings.mini);
                        last_mini_settings = Some(change.settings.mini.clone());
                        if pin_changed {
                            unsafe {
                                let _ = SetWindowPos(
                                    hwnd,
                                    Some(if player.pinned {
                                        HWND_TOPMOST
                                    } else {
                                        HWND_NOTOPMOST
                                    }),
                                    0,
                                    0,
                                    0,
                                    0,
                                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                                );
                            }
                        }
                        if lyrics_changed {
                            waiting = Instant::now();
                        }
                    }
                    canvas.upload(&change)?;
                    content = Some(change);
                    dirty = true;
                }
                dirty |= match &sample {
                    Some(old) => {
                        old.playing() != next.playing()
                            || (!next.playing()
                                && (old.status != next.status || old.position != next.position))
                    }
                    None => true,
                };
                if mini {
                    let changed = sample.as_ref().and_then(|v| v.status.track.as_ref())
                        != next.status.track.as_ref();
                    if changed {
                        waiting = Instant::now();
                    }
                    let fallback = player.fallback;
                    player.update_wait(
                        changed,
                        content
                            .as_ref()
                            .and_then(|c| c.lyrics.as_ref())
                            .is_some_and(|l| !l.lines.is_empty()),
                        waiting.elapsed(),
                    );
                    dirty |= fallback != player.fallback;
                }
                sample = Some(next);
            }
            Err(mpsc::TryRecvError::Disconnected) => {
                // Daemon quit or stopped: exit fullscreen cleanly instead of lingering.
                return Ok(());
            }
            Err(mpsc::TryRecvError::Empty) => {}
        }

        let now = Instant::now();
        let dt = now.duration_since(last_tick).as_secs_f32().min(0.1);
        last_tick = now;

        let menu_open = audio_menu.as_ref().is_some_and(|h| !h.is_finished());
        let active_drag = drag.is_some_and(|d| !d.is_idle());
        let idle_delay = Duration::from_millis(if mini { 650 } else { IDLE_HIDE_MS });
        let inside = unsafe {
            let mut pt = POINT::default();
            GetCursorPos(&mut pt).is_ok() && WindowFromPoint(pt) == hwnd
        };
        let near_banner = inside
            && last_cursor
                .is_some_and(|(x, y)| x > 0 && (x as f32) < w && y > 38 && (y as f32) < h - 60.);
        if !inside && hover.take().is_some() {
            dirty = true;
        }
        let over_controls =
            !mini && inside && last_cursor.is_some_and(|(_, y)| y as f32 >= h * 0.85);
        let want_controls = sources_open
            || over_controls
            || menu_open
            || active_drag
            || ((!mini || near_banner) && now.duration_since(last_activity) < idle_delay);
        let target_alpha = if want_controls { 1.0 } else { 0.0 };
        let transitioning = (controls_alpha - target_alpha).abs() > 0.005;
        if fade_to != target_alpha {
            fade_start = now;
            fade_from = controls_alpha;
            fade_to = target_alpha;
        }
        if transitioning {
            let t = lyrics::aurora_ease(
                now.duration_since(fade_start).as_secs_f32() / if mini { 0.18 } else { 0.32 },
            );
            controls_alpha = fade_from + (fade_to - fade_from) * t;
            if controls_alpha <= 0.15
                && !matches!(
                    hover,
                    Some(ControlHit::Minimize | ControlHit::Maximize | ControlHit::Close)
                )
            {
                hover = None;
            }
            dirty = true;
        } else if controls_alpha != target_alpha {
            controls_alpha = target_alpha;
            dirty = true;
        }

        let playing = sample.as_ref().is_some_and(Sample::playing);
        let animate_bg = content.as_ref().is_some_and(|c| {
            c.settings.appearance.animate_background && !c.settings.appearance.low_power
        });
        let is_vinyl = content.as_ref().is_some_and(|c| {
            (if mini {
                player.art == 2
            } else {
                c.settings.appearance.stage_layout == 4
            }) && !c.settings.appearance.low_power
        });
        let reduce = content
            .as_ref()
            .is_some_and(|c| c.settings.typography.reduced_motion);
        if animate_bg && !reduce && (playing || transitioning) {
            anim_phase = (anim_phase + dt * std::f32::consts::TAU / 24.) % std::f32::consts::TAU;
        }
        if is_vinyl && playing && !reduce {
            vinyl_angle = (vinyl_angle + dt * 360. / 7.5) % 360.0;
        }

        if unsafe { !IsWindowVisible(hwnd).as_bool() || IsIconic(hwnd).as_bool() } {
            dirty = true;
            sirenuse_island::wait(150);
            continue;
        }
        let continuous = playing || transitioning;
        if dirty || (continuous && now >= frame) {
            let levels = analyzer.update(equalizer && playing && !reduce,
                content.as_ref().map_or(1., |c| c.settings.system.wasapi_sensitivity));
            let view = paint::ViewState {
                equalizer: equalizer.then_some(levels),
                drag: drag.map(DragMode::pos),
                controls_alpha,
                hover,
                sources_open,
                sources_scroll,
                source_pill_w,
                mini: mini.then_some(player),
                windowed: !mini && !fullscreen,
                translating: content.as_ref().is_some_and(|c| {
                    c.settings.typography.second_line
                        == sirenuse_core::settings::SecondLineMode::Translation
                }),
                anim_phase,
                vinyl_angle,
            };
            if let Err(e) = canvas.draw(sample.as_ref(), content.as_ref(), &view) {
                if e.code() != windows::Win32::Foundation::D2DERR_RECREATE_TARGET {
                    return Err(e);
                }
                canvas = Canvas::new(hwnd)?;
                if let Some(c) = &content {
                    canvas.upload(c)?;
                }
                dirty = true;
                continue;
            }
            dirty = false;
            let fps = sample
                .as_ref()
                .map_or(30, |s| s.status.fps_cap.clamp(15, 60));
            let fps = if content
                .as_ref()
                .is_some_and(|c| c.settings.appearance.low_power)
            {
                15
            } else {
                fps
            };
            frame = now + Duration::from_micros(1_000_000 / fps as u64);
        }
        let wait_ms = if continuous {
            frame.saturating_duration_since(Instant::now()).as_millis() as u32 + 1
        } else if want_controls {
            let remaining = idle_delay.saturating_sub(Instant::now().duration_since(last_activity));
            (remaining.as_millis() as u32).clamp(16, 80)
        } else {
            80
        };
        sirenuse_island::wait(wait_ms);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mini_applies_settings_changes_without_overwriting_unrelated_state() {
        use sirenuse_core::settings::{MiniArtworkStyle, MiniPlayerSettings};
        let mut mini = Mini::default();
        let initial = MiniPlayerSettings {
            always_on_top: false,
            show_lyrics: true,
            artwork_style: MiniArtworkStyle::Vinyl,
            show_surrounding_lines: true,
            show_progress_bar: true,
        };
        assert_eq!(mini.apply_settings(None, &initial), (true, true));
        assert!(!mini.pinned);
        assert!(mini.lyrics);
        assert_eq!(mini.art, 2);

        // Local toggle should persist if subsequent settings patch did not change show_lyrics.
        mini.cycle();
        assert!(!mini.lyrics);
        let mut updated = initial.clone();
        updated.artwork_style = MiniArtworkStyle::Framed;
        assert_eq!(mini.apply_settings(Some(&initial), &updated), (false, false));
        assert!(!mini.lyrics);
        assert_eq!(mini.art, 1);
    }

    fn png_bytes(w: u32, h: u32, rgba: [u8; 4]) -> Vec<u8> {
        let mut bytes = std::io::Cursor::new(Vec::new());
        RgbaImage::from_pixel(w, h, image::Rgba(rgba))
            .write_to(&mut bytes, image::ImageFormat::Png)
            .unwrap();
        bytes.into_inner()
    }

    #[test]
    fn compact_player_routes_modes_and_progress() {
        let mut mini = Mini::default();
        assert!(mini.pinned);
        mini.cycle();
        mini.update_wait(false, false, Duration::from_secs(8));
        assert!(mini.fallback && mini.lyrics);
        mini.update_wait(true, false, Duration::ZERO);
        assert!(!mini.fallback && mini.lyrics);
        for (row, hit) in Mini::RAIL.into_iter().enumerate() {
            assert_eq!(Mini::hit(331., 19. + row as f32 * 38., 350., 350.), Some(hit));
        }
        assert_eq!(Mini::hit(217., 20., 350., 350.), None);
        assert!(!Mini::wide(350., 350.));
        assert!(Mini::wide(620., 340.));
        assert_eq!(Mini::hit(18., 15., 350., 350.), Some(ControlHit::Pin));
        assert_eq!(
            Mini::hit(175., 155., 350., 350.),
            Some(ControlHit::PlayPause)
        );
        assert_eq!(seek_bar(true, 175., 350., 350., 100000), Some(50000));
        let mut p = Mini::default();
        p.cycle();
        assert!(p.lyrics);
    }
    #[test]
    fn scrub_active_and_idle_clamp_and_ignore_unknown_duration() {
        assert_eq!(seek_active(0., 1920., 1080., 0), None);
        assert_eq!(seek_idle(500., 1920., 0), None);
        let m = control_metrics(1920., 1080.);
        assert_eq!(
            seek_active(m.seek_left - 50., 1920., 1080., 120_000),
            Some(0)
        );
        assert_eq!(
            seek_active((m.seek_left + m.seek_right) * 0.5, 1920., 1080., 120_000),
            Some(60_000)
        );
        assert_eq!(
            seek_active(m.seek_right + 50., 1920., 1080., 120_000),
            Some(120_000)
        );
        assert_eq!(seek_idle(0., 1000., 120_000), Some(0));
        assert_eq!(seek_idle(500., 1000., 120_000), Some(60_000));
        assert_eq!(seek_idle(1200., 1000., 120_000), Some(120_000));
    }

    #[test]
    fn bad_art_is_nonfatal() {
        let s = Settings::default();
        let art = build_art(Some(b"corrupt"), &s);
        assert!(art.wash.is_none());
        assert!(art.cover_sharp.is_none());
        assert!(art.cover_poster.is_none());
    }

    #[test]
    fn cover_keeps_native_resolution_up_to_1600_and_poster_feathers_smoothly() {
        let bytes = png_bytes(1200, 1200, [255, 40, 20, 255]);
        let s = Settings::default();
        let art = build_art(Some(&bytes), &s);
        let sharp = art.cover_sharp.unwrap();
        let poster = art.cover_poster.unwrap();
        let wash = art.wash.unwrap();
        assert_eq!(sharp.dimensions(), (1200, 1200));
        assert_eq!(poster.dimensions(), (1200, 1200));
        // Left edge of poster is opaque premultiplied BGRA (red channel is at index 2).
        let left = poster.get_pixel(0, 0);
        assert!(left[2] > 180 && left[3] == 255);
        // Smooth wide feather: midpoint at x = 0.675 should be around half alpha (0.5).
        let mid_alpha = poster.get_pixel(810, 0)[3];
        assert!((100..=155).contains(&mid_alpha), "mid_alpha={mid_alpha}");
        // Right edge dissolves completely to zero.
        assert!(poster.get_pixel(poster.width() - 1, 0)[3] < 2);
        // Wash has bottom vignette.
        assert!(wash.get_pixel(0, 0)[2] > wash.get_pixel(0, wash.height() - 1)[2]);
    }

    #[test]
    fn small_poster_resamples_without_allocating_a_second_full_cover() {
        let bytes = png_bytes(320, 320, [40, 80, 120, 255]);
        let art = build_surfaces(Some(&bytes), &Settings::default(), false, true);
        assert!(art.cover_sharp.is_none());
        assert_eq!(art.cover_poster.unwrap().dimensions(), (960, 960));
    }

    #[test]
    fn oversized_cover_caps_at_1600() {
        let bytes = png_bytes(1800, 1800, [80, 120, 200, 255]);
        let s = Settings::default();
        let art = build_art(Some(&bytes), &s);
        assert_eq!(art.cover_sharp.unwrap().dimensions(), (1600, 1600));
        assert_eq!(art.cover_poster.unwrap().dimensions(), (1600, 1600));
    }

    #[test]
    fn custom_background_overrides_wash_and_respects_blur_zero() {
        let dir = std::env::temp_dir().join(format!("sirenuse_fs_bg_{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("bg.png");
        std::fs::write(&path, png_bytes(64, 36, [0, 200, 0, 255])).unwrap();
        let mut s = Settings::default();
        s.appearance.custom_background = Some(path.clone());
        s.appearance.blur = 0;
        let art = build_art(None, &s);
        let wash = art.wash.unwrap();
        assert_eq!(wash.dimensions(), (64, 36));
        assert!(wash.get_pixel(10, 10)[1] > 80);
        let _ = std::fs::remove_file(&path);
        let _ = std::fs::remove_dir(&dir);
    }

    #[test]
    fn disconnect_policy_exits_promptly_without_lingering() {
        assert!(should_exit_on_disconnect(true, 1, false));
        assert!(should_exit_on_disconnect(false, 1, false));
        assert!(!should_exit_on_disconnect(true, 1, true));
        assert!(should_exit_on_disconnect(true, 2, true));
        assert!(!should_exit_on_disconnect(false, 2, true));
        assert!(should_exit_on_disconnect(false, 3, true));
    }

    #[test]
    fn hit_test_matches_active_and_idle_controls() {
        let m = control_metrics(1920., 1080.);
        assert_eq!(
            hit_test(m.play_x, m.row_y, 1920., 1080., true),
            Some(ControlHit::PlayPause)
        );
        assert_eq!(
            hit_test(m.audio_x, m.row_y, 1920., 1080., true),
            Some(ControlHit::Audio)
        );
        assert_eq!(
            hit_test(m.refetch_x, m.row_y, 1920., 1080., true),
            Some(ControlHit::Refetch)
        );
        assert_eq!(
            hit_test(m.settings_x, m.row_y, 1920., 1080., true),
            Some(ControlHit::Settings)
        );
        assert_eq!(
            hit_test(m.exit_x, m.row_y, 1920., 1080., true),
            Some(ControlHit::Exit)
        );
        assert_eq!(hit_test(m.play_x, m.row_y, 1920., 1080., false), None);
        for (width, height) in [(1280., 720.), (1920., 1080.), (620., 410.)] {
            let m = control_metrics(width, height);
            for visible in [false, true] {
                assert_eq!(
                    hit_test(m.audio_x - 52. * m.u, m.row_y, width, height, visible),
                    Some(ControlHit::Stage)
                );
                assert_eq!(
                    hit_test(m.audio_x - 104. * m.u, m.row_y, width, height, visible),
                    Some(ControlHit::Island)
                );
            }
        }
        assert_eq!(
            hit_test(960., 1076., 1920., 1080., false),
            Some(ControlHit::SeekIdle)
        );
    }

    #[test]
    fn window_binding_matcher_respects_modifiers_and_empty() {
        assert!(matches_window_binding("Space", 0x20, false, false, false));
        assert!(!matches_window_binding("Space", 0x20, true, false, false));
        assert!(matches_window_binding("Ctrl+Right", 0x27, true, false, false));
        assert!(matches_window_binding("F11", 0x7A, false, false, false));
        assert!(!matches_window_binding("", 0x20, false, false, false));
        assert!(!matches_window_binding("Ctrl", 0x11, true, false, false));
    }

    #[test]
    fn windowed_chrome_hit_covers_full_square_regions() {
        let w = 1280.;
        assert_eq!(windowed_chrome_hit(w - 133., 10., w), None);
        assert_eq!(windowed_chrome_hit(w - 132., 0., w), Some(ControlHit::Minimize));
        assert_eq!(windowed_chrome_hit(w - 89., 37., w), Some(ControlHit::Minimize));
        assert_eq!(windowed_chrome_hit(w - 88., 0., w), Some(ControlHit::Maximize));
        assert_eq!(windowed_chrome_hit(w - 45., 37., w), Some(ControlHit::Maximize));
        assert_eq!(windowed_chrome_hit(w - 44., 0., w), Some(ControlHit::Close));
        assert_eq!(windowed_chrome_hit(w, 37., w), Some(ControlHit::Close));
        assert_eq!(windowed_chrome_hit(w - 20., 38., w), None);
    }

    #[test]
    fn source_pills_and_popovers_hit_test_cleanly() {
        assert_eq!(Mini::hit(70., 18., 350., 350.), Some(ControlHit::Sources));
        assert_eq!(Mini::hit(217., 20., 350., 350.), None);

        let (px, py, pw, ph) = fs_source_pill_rect(1920., 1080.);
        assert_eq!(
            hit_test(px + pw * 0.5, py + ph * 0.5, 1920., 1080., true),
            Some(ControlHit::Sources)
        );
        assert_eq!(
            hit_test(px + pw * 0.5, py + ph * 0.5, 1920., 1080., false),
            None
        );

        let pop = fs_source_popover_rect(1920., 1080., 3);
        let (auto, list_top, rh, rg) = source_popover_layout(pop, 40., 4., 9.);
        assert_eq!(
            hit_source_popover(
                auto.0 + auto.2 * 0.5,
                auto.1 + auto.3 * 0.5,
                pop,
                40.,
                4.,
                9.,
                5,
                FS_SOURCES_VISIBLE,
                0
            ),
            Some(ControlHit::SourceAuto)
        );
        assert_eq!(
            hit_source_popover(
                pop.0 + 30.,
                list_top + rh + rg + rh * 0.5,
                pop,
                40.,
                4.,
                9.,
                5,
                FS_SOURCES_VISIBLE,
                1
            ),
            Some(ControlHit::SourceRow(2))
        );

        let short_w = source_pill_width_for_text(36., 62., 144.);
        assert_eq!(short_w, 74.);
        assert_eq!(mini_source_pill_rect_w(350., short_w), (42., 7., 74., 24.));
        assert_eq!(Mini::hit_with_pill(42. + 72., 18., 350., 350., short_w), Some(ControlHit::Sources));
        assert_eq!(Mini::hit_with_pill(42. + 80., 18., 350., 350., short_w), None);
        let fs_pill = fs_source_pill_rect_w(1920., 1080., short_w);
        assert_eq!(fs_pill.2, short_w);
        assert_eq!(hit_test_with_pill(fs_pill.0 + short_w + 6., fs_pill.1 + 10., 1920., 1080., true, short_w), None);
    }
}
