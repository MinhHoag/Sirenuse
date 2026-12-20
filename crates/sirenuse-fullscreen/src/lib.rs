//! On-demand fullscreen process. Only the window thread owns Direct2D resources.
mod paint;
use image::{RgbaImage, imageops::FilterType};
use paint::Canvas;
use sirenuse_core::{
    ipc::{DaemonStatus, IpcRequest, IpcResponse, MediaCommand, send_request},
    model::{Lyrics, PlaybackStatus},
    settings::Settings,
};
use sirenuse_island::lyrics;
use std::{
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
            Input::KeyboardAndMouse::{ReleaseCapture, SetCapture},
            WindowsAndMessaging::*,
        },
    },
    core::w,
};

struct Content {
    lyrics: Option<Lyrics>,
    art: Option<(RgbaImage, RgbaImage)>,
    settings: Settings,
}

struct Sample {
    status: DaemonStatus,
    position: u64,
    at: Instant,
    content: Option<Content>,
}

impl Sample {
    fn playing(&self) -> bool {
        self.status.playback == PlaybackStatus::Playing
    }
    fn elapsed(&self) -> u64 {
        if self.playing() {
            self.at.elapsed().as_millis() as u64
        } else {
            0
        }
    }
}

// Decoding and IPC never block Esc or repaint. Send large assets once per revision.
fn poll(tx: mpsc::SyncSender<Option<Sample>>, commands: mpsc::Receiver<MediaCommand>) {
    let mut revision = 0;
    loop {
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
            let at = Instant::now();
            let content = (next != revision || revision == 0).then(|| {
                let settings = settings.unwrap_or_default();
                Content {
                    lyrics: lyrics.map(|l| lyrics::prepared(&l, &settings)),
                    art: art.as_deref().and_then(artwork),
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
            revision = 0;
            None
        };
        let interval = if sample.as_ref().is_some_and(Sample::playing) {
            150
        } else {
            500
        };
        if tx.send(sample).is_err() {
            break;
        }
        match commands.recv_timeout(Duration::from_millis(interval)) {
            Ok(command) => {
                let _ = send_request(IpcRequest::Media { command });
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
            Err(mpsc::RecvTimeoutError::Timeout) => {}
        }
    }
}

fn artwork(bytes: &[u8]) -> Option<(RgbaImage, RgbaImage)> {
    let mut reader = image::ImageReader::new(std::io::Cursor::new(bytes))
        .with_guessed_format()
        .ok()?;
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(96 << 20);
    reader.limits(limits);
    let image = reader.decode().ok()?;
    let mut wash = image.thumbnail(64, 64).blur(3.).to_rgba8();
    let mut cover = image
        .resize_to_fill(768, 768, FilterType::Triangle)
        .to_rgba8();
    // Premultiply for Direct2D. Dissolve the right edge into the album wash.
    for (surface, sharp) in [(&mut wash, false), (&mut cover, true)] {
        let (w, h) = surface.dimensions();
        for (x, y, p) in surface.enumerate_pixels_mut() {
            let (x, y) = (x as f32 / w as f32, y as f32 / h as f32);
            let fade = if sharp { ((1. - x) * 3.).min(1.) } else { 1. };
            let shade = if sharp { 0.85 } else { 0.61 };
            let a = p[3] as f32 * fade;
            let gain = a / 255. * shade * (1. - 0.72 * y.powi(4));
            p.0.swap(0, 2);
            for c in &mut p.0[..3] {
                *c = (*c as f32 * gain) as u8;
            }
            p[3] = a as u8;
        }
    }
    Some((wash, cover))
}

fn seek(x: f32, width: f32, duration: u64) -> Option<u64> {
    (duration > 0)
        .then(|| (((x / width - 0.34) / 0.32).clamp(0., 1.) * duration as f32).round() as u64)
}

const CLASS: windows::core::PCWSTR = w!("Sirenuse.Fullscreen.Stage");

unsafe extern "system" fn procedure(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe {
        match msg {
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
    unsafe {
        if let Ok(existing) = FindWindowW(CLASS, None) {
            PostMessageW(Some(existing), WM_CLOSE, WPARAM(0), LPARAM(0))?;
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
        let r = info.rcMonitor;
        let instance = GetModuleHandleW(None)?.into();
        if RegisterClassW(&WNDCLASSW {
            hInstance: instance,
            lpszClassName: CLASS,
            lpfnWndProc: Some(procedure),
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            ..Default::default()
        }) == 0
        {
            return Err(windows::core::Error::from_thread().into());
        }
        let hwnd = CreateWindowExW(
            WS_EX_APPWINDOW,
            CLASS,
            w!("Sirenuse"),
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
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = SetForegroundWindow(hwnd);
        let result = stage(hwnd);
        if IsWindow(Some(hwnd)).as_bool() {
            let _ = DestroyWindow(hwnd);
        }
        result?;
        Ok(())
    }
}

fn stage(hwnd: HWND) -> windows::core::Result<()> {
    let (tx, rx) = mpsc::sync_channel(1);
    let (send, commands) = mpsc::channel();
    std::thread::spawn(move || poll(tx, commands));
    let mut canvas = Canvas::new(hwnd)?;
    let mut sample: Option<Sample> = None;
    let mut content = None;
    let mut drag = None;
    let mut dirty = true;
    let mut frame = Instant::now();
    let started = frame;
    let mut hint = true;
    loop {
        let (w, h) = canvas.size();
        let mut msg = MSG::default();
        unsafe {
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                let x = msg.lParam.0 as i16 as f32;
                let y = (msg.lParam.0 >> 16) as i16 as f32;
                let duration = sample.as_ref().map_or(0, |s| s.status.duration_ms);
                let mut command = None;
                match msg.message {
                    WM_QUIT => return Ok(()),
                    WM_PAINT => dirty = true,
                    WM_KEYDOWN => match msg.wParam.0 {
                        27 => return Ok(()),
                        32 if msg.lParam.0 & (1 << 30) == 0 => {
                            command = Some(MediaCommand::PlayPause)
                        }
                        37 | 39 if duration > 0 => {
                            let pos = sample
                                .as_ref()
                                .map_or(0, |s| s.status.position_ms.saturating_add(s.elapsed()));
                            command = Some(MediaCommand::Seek {
                                position_ms: pos
                                    .saturating_add_signed(if msg.wParam.0 == 37 {
                                        -5000
                                    } else {
                                        5000
                                    })
                                    .min(duration),
                            });
                        }
                        _ => {}
                    },
                    WM_LBUTTONDOWN => {
                        if (y / h - 0.905).abs() < 0.022 && (0.33..=0.67).contains(&(x / w)) {
                            drag = seek(x, w, duration);
                            if drag.is_some() {
                                let _ = SetCapture(hwnd);
                            }
                        } else if (y / h - 0.958).abs() < 0.035 {
                            command = match x / w {
                                0.405..0.47 => Some(MediaCommand::Previous),
                                0.47..0.53 => Some(MediaCommand::PlayPause),
                                0.53..0.595 => Some(MediaCommand::Next),
                                0.90..=0.96 => return Ok(()),
                                _ => None,
                            };
                        }
                        dirty = true;
                    }
                    WM_MOUSEMOVE if drag.is_some() => {
                        drag = seek(x, w, duration);
                        dirty = true;
                    }
                    WM_LBUTTONUP if drag.take().is_some() => {
                        let _ = ReleaseCapture();
                        command = seek(x, w, duration)
                            .map(|position_ms| MediaCommand::Seek { position_ms });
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
        if let Ok(mut next) = rx.try_recv() {
            if let Some(change) = next.as_mut().and_then(|s| s.content.take()) {
                canvas.upload(&change)?;
                content = Some(change);
                dirty = true;
            }
            if next.is_none() {
                content = None;
                canvas.clear_art();
            }
            dirty |= match (&sample, &next) {
                (Some(old), Some(new)) => {
                    old.playing() != new.playing()
                        || (!new.playing()
                            && (old.status != new.status || old.position != new.position))
                }
                _ => sample.is_none() != next.is_none(),
            };
            sample = next;
        }
        if hint && started.elapsed().as_secs() >= 3 {
            hint = false;
            dirty = true;
        }
        let playing = sample.as_ref().is_some_and(Sample::playing);
        if dirty || (playing && Instant::now() >= frame) {
            if let Err(e) = canvas.draw(sample.as_ref(), content.as_ref(), drag, hint) {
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
            frame = Instant::now() + Duration::from_micros(1_000_000 / fps as u64);
        }
        sirenuse_island::wait(if playing {
            frame.saturating_duration_since(Instant::now()).as_millis() as u32 + 1
        } else {
            80
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn scrub_clamps_and_ignores_unknown_duration() {
        assert_eq!(seek(0., 1000., 0), None);
        assert_eq!(seek(300., 1000., 120000), Some(0));
        assert_eq!(seek(500., 1000., 120000), Some(60000));
        assert_eq!(seek(700., 1000., 120000), Some(120000));
    }
    #[test]
    fn bad_art_is_nonfatal() {
        assert!(artwork(b"corrupt").is_none());
    }

    #[test]
    fn cover_fades_into_album_wash_and_uses_premultiplied_bgra() {
        let mut bytes = std::io::Cursor::new(Vec::new());
        RgbaImage::from_pixel(8, 8, image::Rgba([255, 0, 0, 128]))
            .write_to(&mut bytes, image::ImageFormat::Png)
            .unwrap();
        let (wash, cover) = artwork(bytes.get_ref()).unwrap();
        let left = cover.get_pixel(0, 0);
        assert_eq!(left[0], 0);
        assert!(left[2] > 0 && left[2] <= left[3]);
        assert!(cover.get_pixel(cover.width() - 1, 0)[3] < 2);
        assert!(wash.get_pixel(0, 0)[2] > wash.get_pixel(0, wash.height() - 1)[2]);
    }
}
