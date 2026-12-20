//! Native fixed-canvas composition island. All window and GPU objects stay on the UI thread.
pub mod lyrics;
mod render_controls;
use render_controls::foreground;
mod render_lyrics;
use sirenuse_core::{
    model::{Line, Lyrics, PlaybackStatus, Track},
    settings::{BackdropMode, Settings, TextAlign, TextColorMode, WordAnimation},
    smart_policy::{IslandState, PolicyOutput},
};
use std::{
    cell::RefCell,
    collections::{HashMap, VecDeque},
    rc::Rc,
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Foundation::*,
        Graphics::{
            Direct2D::{Common::*, *},
            Direct3D::*,
            Direct3D11::*,
            DirectComposition::*,
            DirectWrite::*,
            Dxgi::{Common::*, *},
            Gdi::{CreatePolygonRgn, CreateRoundRectRgn, DeleteObject, SetWindowRgn, WINDING},
        },
        System::LibraryLoader::GetModuleHandleW,
        UI::{
            HiDpi::*,
            Input::KeyboardAndMouse::{ReleaseCapture, SetCapture},
            WindowsAndMessaging::*,
        },
    },
    core::{Interface, Result, w},
};
use windows_numerics::{Matrix3x2, Vector2};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Capsule {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub radius: f32,
}
impl Capsule {
    pub fn contains(self, x: f32, y: f32) -> bool {
        if self.w <= 0.0 || self.h <= 0.0 {
            return false;
        }
        let r = self.radius.min(self.w / 2.0).min(self.h / 2.0);
        let dx = (x - (self.x + self.w / 2.0)).abs() - (self.w / 2.0 - r);
        let dy = (y - (self.y + self.h / 2.0)).abs() - (self.h / 2.0 - r);
        dx.max(0.0).hypot(dy.max(0.0)) + dx.max(dy).min(0.0) <= r
    }
    fn rounded(self) -> D2D1_ROUNDED_RECT {
        D2D1_ROUNDED_RECT {
            rect: rect(self.x, self.y, self.w, self.h),
            radiusX: self.radius,
            radiusY: self.radius,
        }
    }
}
pub fn target(state: IslandState, s: &Settings) -> Capsule {
    let canvas = s.appearance.pill_width.max(468) as f32 + 32.0;
    let (w, h, r) = match state {
        IslandState::Hidden => (0.0, 0.0, 0.0),
        IslandState::ThinLip => (120.0, 2.0, 1.0),
        IslandState::ExpandedDrawer => (468.0, 256.0, 24.0),
        _ => (
            s.appearance.pill_width as f32,
            s.appearance.pill_height.max(48) as f32,
            s.appearance.pill_radius as f32,
        ),
    };
    Capsule {
        x: (canvas - w) / 2.0,
        y: if (s.appearance.attached && !s.behavior.floating) || matches!(state, IslandState::Hidden | IslandState::ThinLip) {
            0.
        } else {
            6.
        },
        w,
        h,
        radius: r.min(h / 2.0),
    }
}
fn fitted(mut c: Capsule, width: f32, height: f32) -> Capsule {
    let w = width.ceil().clamp(120., c.w);
    c.x += (c.w - w) * 0.5;
    c.w = w;
    c.h = c.h.max(height.ceil());
    c
}

// Use the same contour for the D2D mask and the native input region.
fn notch(c: Capsule) -> Vec<Vector2> {
    let mut points = Vec::with_capacity(44);
    let r = c.radius.min(c.h * 0.5);
    let lip = r.min(16.);
    let right = c.x + c.w;
    for (cx, cy, r, start, step) in [
        (c.x - lip, c.y + lip, lip, -1., 1.),
        (c.x + r, c.y + c.h - r, r, 2., -1.),
        (right - r, c.y + c.h - r, r, 1., -1.),
        (right + lip, c.y + lip, lip, 2., 1.),
    ] {
        for i in 0..=10 {
            let a = (start + step * i as f32 / 10.) * std::f32::consts::FRAC_PI_2;
            points.push(Vector2 {
                X: cx + r * a.cos(),
                Y: cy + r * a.sin(),
            });
        }
    }
    points
}
fn pill_text_viewport(c: Capsule, s: &Settings) -> D2D_RECT_F {
    let left = if s.appearance.show_cover_art {
        24. + (s.appearance.cover_art_size as f32).min(c.h - 16.)
    } else {
        14.
    };
    let right = if s.appearance.show_waveform { 44. } else { 14. };
    rect(
        c.x + left,
        8.,
        (c.w - left - right).max(1.),
        (c.h - 16.).max(1.),
    )
}
/// Frame-rate independent exponential ease, with an exact settled endpoint.
pub fn ease(current: f32, target: f32, dt: f32) -> f32 {
    if (current - target).abs() < 0.04 {
        target
    } else {
        // Convert one 60 Hz sample of the Aurora curve to a time-based response.
        let decay = 1. - lyrics::aurora_ease(1. / (60. * 0.205));
        current + (target - current) * (1. - decay.powf(dt.min(0.1) * 60.))
    }
}
fn approach(c: Capsule, target: Capsule, dt: f32, retract: bool) -> Capsule {
    let horizontal = if retract { dt * 1.16 } else { dt };
    let vertical = if retract { dt * 3.4 } else { dt };
    let h = ease(c.h, target.h, vertical);
    Capsule {
        x: ease(c.x, target.x, horizontal),
        y: ease(c.y, target.y, vertical),
        w: ease(c.w, target.w, horizontal),
        h,
        radius: ease(c.radius, target.radius, vertical).min(h * 0.5),
    }
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Action {
    Toggle,
    Previous,
    PlayPause,
    Next,
    Seek(f32),
    Offset(i32),
    ResetOffset,
    Mode,
    Settings,
    RefetchLyrics,
    Fullscreen,
    MiniPlayer,
    Audio,
}
#[derive(Default)]
struct Input {
    capsule: Capsule,
    click_through: bool,
    drawer: bool,
    attached: bool,
    menu: bool,
    scale: f32,
    hover: Option<usize>,
    pressed: Option<usize>,
    scrubbing: bool,
    idle_drag: bool,
    moving: Option<(i32, i32)>,
    move_mode: bool,
    scrub_fraction: f32,
    display_changed: bool,
    frame_dirty: bool,
    idle: bool,
    activity: Option<Instant>,
    actions: VecDeque<Action>,
}
const MORE: usize = 3;
const MENU_START: usize = 6;
const BUTTONS: [(f32, f32, f32, f32, &str); 10] = [
    (150., 204., 44., 40., "Previous"),
    (212., 204., 44., 40., "Play"),
    (274., 204., 44., 40., "Next"),
    (410., 14., 40., 40., "More"),
    (368., 14., 40., 40., "Fullscreen"),
    (326., 14., 40., 40., "Mini player"),
    (274., 56., 174., 32., "Audio devices & volume"),
    (274., 88., 174., 32., "Fullscreen"),
    (274., 120., 174., 32., "Refresh lyrics"),
    (274., 152., 174., 32., "Settings"),
];
const SCRUB_LEFT: f32 = 18.;
const SCRUB_WIDTH: f32 = 432.;
const SCRUB_Y: f32 = 176.;
fn scrub_fraction(x: f32, c: Capsule, idle: bool) -> f32 {
    let (left, width) = if idle {
        (0., c.w)
    } else {
        (SCRUB_LEFT, SCRUB_WIDTH)
    };
    ((x - c.x - left) / width.max(1.)).clamp(0., 1.)
}
fn button(c: Capsule, x: f32, y: f32, menu: bool) -> Option<usize> {
    BUTTONS
        .iter()
        .enumerate()
        .rev()
        .find_map(|(i, &(bx, by, w, h, _))| {
            ((if menu {
                i >= MENU_START || i == MORE
            } else {
                i < MENU_START
            }) && x >= c.x + bx
                && x < c.x + bx + w
                && y >= by
                && y < by + h)
                .then_some(i)
        })
}
unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        let p = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut Input;
        if p.is_null() {
            return DefWindowProcW(hwnd, msg, wp, lp);
        }
        let st = &mut *p;
        if matches!(
            msg,
            WM_MOUSEMOVE | WM_LBUTTONDOWN | WM_LBUTTONUP | WM_MOUSEWHEEL
        ) {
            st.activity = Some(Instant::now());
        }
        let before = (st.hover, st.pressed, st.scrubbing, st.scrub_fraction);
        let xy = || {
            (
                (lp.0 as u16 as i16 as f32) / st.scale,
                ((lp.0 >> 16) as u16 as i16 as f32) / st.scale - st.capsule.y,
            )
        };
        match msg {
            WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
            WM_NCHITTEST => {
                let mut pt = POINT {
                    x: lp.0 as u16 as i16 as i32,
                    y: (lp.0 >> 16) as u16 as i16 as i32,
                };
                let _ = windows::Win32::Graphics::Gdi::ScreenToClient(hwnd, &mut pt);
                return LRESULT(
                    if !st.click_through
                        && (st.attached
                            || st
                                .capsule
                                .contains(pt.x as f32 / st.scale, pt.y as f32 / st.scale))
                    {
                        HTCLIENT as isize
                    } else {
                        HTTRANSPARENT as isize
                    },
                );
            }
            WM_LBUTTONDOWN if st.move_mode => {
                let mut pt = POINT::default();
                if GetCursorPos(&mut pt).is_ok() {
                    st.moving = Some((pt.x, pt.y));
                    SetCapture(hwnd);
                }
                return LRESULT(0);
            }
            WM_LBUTTONUP if st.moving.is_some() => {
                st.moving = None;
                let _ = ReleaseCapture();
                return LRESULT(0);
            }
            WM_LBUTTONDOWN => {
                let (x, y) = xy();
                if !st.drawer {
                    st.actions.push_back(Action::Toggle)
                } else if !st.menu
                    && (if st.idle {
                        199. ..217.
                    } else {
                        SCRUB_Y - 5. ..SCRUB_Y + 7.
                    })
                    .contains(&y)
                    && (st.idle
                        || (x >= st.capsule.x + SCRUB_LEFT
                            && x <= st.capsule.x + SCRUB_LEFT + SCRUB_WIDTH))
                {
                    st.scrubbing = true;
                    st.idle_drag = st.idle;
                    st.hover = Some(BUTTONS.len());
                    st.scrub_fraction = scrub_fraction(x, st.capsule, st.idle_drag);
                    SetCapture(hwnd);
                } else {
                    st.pressed = if st.idle {
                        None
                    } else {
                        button(st.capsule, x, y, st.menu)
                    };
                    SetCapture(hwnd);
                }
            }
            WM_MOUSEMOVE => {
                let (x, y) = xy();
                st.hover = button(st.capsule, x, y, st.menu).or_else(|| {
                    (!st.menu
                        && (SCRUB_Y - 5. ..SCRUB_Y + 7.).contains(&y)
                        && x >= st.capsule.x + SCRUB_LEFT
                        && x <= st.capsule.x + SCRUB_LEFT + SCRUB_WIDTH)
                        .then_some(BUTTONS.len())
                });
                if st.scrubbing {
                    st.scrub_fraction = scrub_fraction(x, st.capsule, st.idle_drag);
                }
            }
            WM_LBUTTONUP => {
                let (x, y) = xy();
                if st.scrubbing {
                    st.actions
                        .push_back(Action::Seek(scrub_fraction(x, st.capsule, st.idle_drag)));
                    st.scrubbing = false;
                } else if st.pressed == button(st.capsule, x, y, st.menu) {
                    let selected = st.pressed;
                    st.menu = selected == Some(MORE) && !st.menu;
                    if let Some(action) = match selected {
                        Some(0) => Some(Action::Previous),
                        Some(1) => Some(Action::PlayPause),
                        Some(2) => Some(Action::Next),
                        Some(4) => Some(Action::Fullscreen),
                        Some(5) => Some(Action::MiniPlayer),
                        Some(6) => Some(Action::Audio),
                        Some(7) => Some(Action::Fullscreen),
                        Some(8) => Some(Action::RefetchLyrics),
                        Some(9) => Some(Action::Settings),
                        _ => None,
                    } {
                        st.actions.push_back(action);
                    }
                    st.frame_dirty = true;
                }
                st.pressed = None;
                let _ = ReleaseCapture();
            }
            WM_CAPTURECHANGED => {
                st.moving = None;
                st.scrubbing = false;
                st.pressed = None;
            }
            WM_DISPLAYCHANGE | WM_DPICHANGED => st.display_changed = true,
            WM_ERASEBKGND => return LRESULT(1),
            WM_PAINT => {
                let mut paint = windows::Win32::Graphics::Gdi::PAINTSTRUCT::default();
                windows::Win32::Graphics::Gdi::BeginPaint(hwnd, &mut paint);
                let _ = windows::Win32::Graphics::Gdi::EndPaint(hwnd, &paint);
                return LRESULT(0);
            }
            _ => {}
        }
        st.frame_dirty |= before != (st.hover, st.pressed, st.scrubbing, st.scrub_fraction);
        DefWindowProcW(hwnd, msg, wp, lp)
    }
}

#[derive(Default, Copy, Clone, PartialEq)]
struct Indicators {
    bands: [f32; 4],
    mic: Option<bool>,
    camera: bool,
}
impl Indicators {
    fn width(self) -> f32 {
        12. * (self.mic.is_some() as u8 + self.camera as u8) as f32
    }
}
pub struct Island {
    hwnd: HWND,
    input: Box<Input>,
    gpu: Option<Renderer>,
    width: u32,
    height: u32,
    scale: f32,
    pub origin: (i32, i32),
    current: Capsule,
    opacity: f32,
    pub dirty: bool,
    hidden: bool,
    foreground: HWND,
    settle: Option<Instant>,
    window_region: Option<Option<[i32; 6]>>,
    indicators: Indicators,
    dwell: f32,
    lyrics: Option<Lyrics>,
    raw_lyrics: Option<Lyrics>,
    lyrics_typography: sirenuse_core::settings::TypographySettings,
    lyrics_status: String,
}
impl Island {
    pub fn new() -> Result<Self> {
        unsafe {
            let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
            let instance = GetModuleHandleW(None)?;
            RegisterClassW(&WNDCLASSW {
                lpfnWndProc: Some(wndproc),
                hInstance: instance.into(),
                lpszClassName: w!("SirenuseIsland"),
                ..Default::default()
            });
            let hwnd = CreateWindowExW(
                WS_EX_TOPMOST
                    | WS_EX_TOOLWINDOW
                    | WS_EX_NOACTIVATE
                    | WS_EX_LAYERED
                    | WS_EX_NOREDIRECTIONBITMAP
                    | WS_EX_TRANSPARENT,
                w!("SirenuseIsland"),
                w!("Sirenuse"),
                WS_POPUP,
                0,
                0,
                1,
                1,
                None,
                None,
                Some(instance.into()),
                None,
            )?;
            SetLayeredWindowAttributes(hwnd, COLORREF(0), 255, LWA_ALPHA)?;
            let mut input = Box::<Input>::default();
            input.scale = 1.;
            input.click_through = true;
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, (&mut *input as *mut Input) as isize);
            Ok(Self {
                hwnd,
                input,
                gpu: None,
                width: 0,
                height: 0,
                scale: 1.,
                origin: (0, 0),
                current: Capsule::default(),
                opacity: 0.,
                dirty: true,
                hidden: true,
                foreground: HWND::default(),
                settle: None,
                window_region: None,
                indicators: Indicators::default(),
                dwell: 0.,
                lyrics: None,
                raw_lyrics: None,
                lyrics_typography: Settings::default().typography,
                lyrics_status: "idle".into(),
            })
        }
    }
    pub fn configure(&mut self, s: &Settings, bounds: (i32, i32, i32), dpi: u32) -> Result<()> {
        unsafe {
            let scale = dpi as f32 / 96.;
            let width = ((s.appearance.pill_width.max(468) + 32) as f32 * scale).ceil() as u32;
            let height = (284. * scale).ceil() as u32;
            let origin = (bounds.0 + (bounds.2 - width as i32) / 2, bounds.1);
            let geometry_changed = self.width != width
                || self.height != height
                || self.scale != scale
                || self.input.display_changed;
            if geometry_changed {
                self.gpu = None;
                self.width = width;
                self.height = height;
                self.scale = scale;
                self.input.scale = scale;
                self.input.display_changed = false;
                self.dirty = true;
            }
            let foreground = GetForegroundWindow();
            let changed = foreground != self.foreground;
            let settled = self.settle.is_some_and(|t| Instant::now() >= t);
            if settled {
                self.settle = None;
            }
            if changed {
                self.settle = Some(Instant::now() + Duration::from_millis(350));
            }
            if self.origin != origin || geometry_changed || changed || settled {
                self.foreground = foreground;
                SetWindowPos(
                    self.hwnd,
                    Some(HWND_TOPMOST),
                    origin.0,
                    origin.1,
                    width as i32,
                    height as i32,
                    SWP_NOACTIVATE,
                )?;
                self.origin = origin;
            }
            Ok(())
        }
    }
    pub fn set_indicators(&mut self, bands: [f32; 4], mic: Option<bool>, camera: bool) {
        let next = Indicators {
            bands: bands.map(|v| v.max(0.).min(1.)),
            mic,
            camera,
        };
        self.dirty |= next != self.indicators;
        self.indicators = next;
    }
    pub fn pill_bounds(&self, s: &Settings) -> Capsule {
        let mut pill = target(IslandState::LyricsPill, s);
        if let Some(desired) = self.gpu.as_ref().and_then(|gpu| gpu.desired_pill) {
            pill = desired;
        }
        pill
    }
    pub fn dock_feedback(&mut self) {
        self.current.w *= 0.92;
        self.current.x = (self.width as f32 / self.scale - self.current.w) * 0.5;
        self.current.y += 5.;
        self.dirty = true;
    }
    pub fn move_mode(&mut self, active: bool) -> Option<(i32, i32)> {
        self.input.move_mode = active || self.input.moving.is_some();
        self.input.moving
    }
    pub fn scrubbing(&self) -> bool {
        self.input.scrubbing
    }
    pub fn preview_position(&self, duration: u64, position: u64) -> u64 {
        if self.input.scrubbing {
            (duration as f32 * self.input.scrub_fraction) as u64
        } else {
            position
        }
    }
    pub fn actions(&mut self) -> Vec<Action> {
        self.input.actions.drain(..).collect()
    }
    pub fn hover(&self) -> (Option<usize>, Option<usize>) {
        (self.input.hover, self.input.pressed)
    }
    pub fn update(&mut self, p: PolicyOutput, s: &Settings, dt: Duration) -> bool {
        unsafe {
            // Limit the first frame after an idle wait.
            let dt = dt.min(Duration::from_millis(34));
            let motion = dt.as_secs_f32();
            let retract = matches!(p.state, IslandState::ThinLip | IslandState::Hidden);
            let mut t = target(p.state, s);
            if matches!(p.state, IslandState::LyricsPill | IslandState::SongPeek) {
                if let Some(gpu) = &self.gpu {
                    t = gpu.desired_pill.unwrap_or(t);
                }
            }
            let old = (self.current, self.opacity, self.dwell);
            let mut pt = POINT::default();
            let on_edge = p.state == IslandState::ThinLip
                && !p.click_through
                && GetCursorPos(&mut pt).is_ok()
                && (0..s.behavior.edge_trigger_px as i32).contains(&(pt.y - self.origin.1))
                && ((pt.x - self.origin.0) as f32 - self.width as f32 / 2.).abs()
                    < s.appearance.pill_width as f32 * self.scale / 2.;
            self.dwell = if on_edge {
                (self.dwell
                    + dt.as_secs_f32().min(0.04) * 1000. / s.behavior.dwell_open_ms.max(1) as f32)
                    .min(1.)
            } else {
                ease(self.dwell, 0., dt.as_secs_f32())
            };
            if p.state == IslandState::ThinLip {
                t.h += self.dwell * 1.5;
                t.radius = t.h / 2.;
            }
            if self.current.w == 0. {
                self.current.x = t.x + t.w / 2.;
            }
            self.current = if s.typography.reduced_motion {
                t
            } else {
                approach(self.current, t, motion, retract)
            };
            self.opacity = ease(self.opacity, p.target_opacity, motion);
            self.input.capsule = self.current;
            if p.state == IslandState::ExpandedDrawer && !self.input.drawer {
                if let Some(gpu) = &mut self.gpu {
                    gpu.track_entered = Instant::now();
                }
                self.input.activity = Some(Instant::now());
            }
            self.input.drawer = p.state == IslandState::ExpandedDrawer;
            self.input.idle = false;
            self.input.attached = s.appearance.attached && !s.behavior.floating;
            if !self.input.drawer {
                self.input.menu = false;
            }
            // A shrinking drawer must release the browser tabs underneath immediately.
            let click_through =
                p.click_through || (p.state == IslandState::ThinLip && self.current.h > t.h + 1.);
            if self.input.click_through != click_through {
                self.dirty = true;
                self.input.click_through = click_through;
                let mut style = GetWindowLongPtrW(self.hwnd, GWL_EXSTYLE) as u32;
                if click_through {
                    style |= WS_EX_TRANSPARENT.0 | WS_EX_LAYERED.0
                } else {
                    style &= !(WS_EX_TRANSPARENT.0 | WS_EX_LAYERED.0)
                }
                SetWindowLongPtrW(self.hwnd, GWL_EXSTYLE, style as isize);
                if click_through {
                    let _ = SetLayeredWindowAttributes(self.hwnd, COLORREF(0), 255, LWA_ALPHA);
                }
            }
            let hidden =
                p.state == IslandState::Hidden && (self.opacity <= 0.04 || self.current.h < 0.1);
            if hidden != self.hidden {
                let _ = ShowWindow(self.hwnd, if hidden { SW_HIDE } else { SW_SHOWNOACTIVATE });
                self.hidden = hidden;
            }
            let c = self.input.capsule;
            let z = self.scale;
            let region_key = if click_through || hidden {
                None
            } else {
                Some([
                    (c.x * z).round() as i32,
                    (c.y * z).round() as i32,
                    ((c.x + c.w) * z).round() as i32 + 1,
                    ((c.y + c.h) * z).round() as i32 + 1,
                    (2. * c.radius * z).round() as i32,
                    if self.input.attached {
                        -1
                    } else {
                        (2. * c.radius * z).round() as i32
                    },
                ])
            };
            if self.window_region != Some(region_key) {
                let applied = if let Some([left, top, right, bottom, rx, ry]) = region_key {
                    let region = if ry < 0 {
                        let points: Vec<_> = notch(c)
                            .iter()
                            .map(|v| POINT {
                                x: (v.X * z).round() as i32,
                                y: (v.Y * z).round() as i32,
                            })
                            .collect();
                        CreatePolygonRgn(&points, WINDING)
                    } else {
                        CreateRoundRectRgn(left, top, right, bottom, rx, ry)
                    };
                    if SetWindowRgn(self.hwnd, Some(region), true) == 0 {
                        let _ = DeleteObject(region.into());
                        false
                    } else {
                        true
                    }
                } else {
                    SetWindowRgn(self.hwnd, None, true) != 0
                };
                if applied {
                    self.window_region = Some(region_key);
                }
            }
            self.dirty |= old != (self.current, self.opacity, self.dwell) || self.input.frame_dirty;
            self.input.frame_dirty = false;
            self.current != t
                || self.opacity != p.target_opacity
                || (on_edge && self.dwell < 1.)
                || (!on_edge && self.dwell > 0.)
        }
    }
    pub fn set_lyrics(&mut self, lyrics: Option<&Lyrics>, status: &str, settings: &Settings) {
        if self.raw_lyrics.as_ref() != lyrics || self.lyrics_typography != settings.typography {
            self.raw_lyrics = lyrics.cloned();
            self.lyrics = lyrics.map(|l| lyrics::prepared(l, settings));
            self.lyrics_typography = settings.typography.clone();
            self.dirty = true;
        }
        if self.lyrics_status != status {
            self.lyrics_status = status.into();
            self.dirty = true;
        }
    }
    pub fn render(
        &mut self,
        s: &Settings,
        p: PolicyOutput,
        track: &Track,
        status: PlaybackStatus,
        pos: u64,
        offset: i32,
        lyric: Option<&str>,
        art: Option<&[u8]>,
        time: f32,
    ) -> Result<()> {
        // Keep the full surface throughout retraction. Resize once at the compact boundary.
        let height =
            if p.state == IslandState::ExpandedDrawer || self.current.h + self.current.y > 132. {
                self.height
            } else {
                (132. * self.scale).ceil() as u32
            };
        if self.gpu.is_none() {
            self.gpu = Some(Renderer::new(self.hwnd, self.width, height, self.scale)?);
        }
        let hover = self.hover();
        let gpu = self.gpu.as_mut().unwrap();
        gpu.idle = self.input.idle;
        gpu.menu = self.input.menu;
        gpu.dwell = self.dwell;
        gpu.indicators = self.indicators;
        let result = gpu.resize(self.width, height, self.scale).and_then(|_| {
            gpu.draw(
                s,
                p,
                self.current,
                self.opacity,
                track,
                status,
                pos,
                offset,
                lyric,
                art,
                time,
                hover,
                self.lyrics.as_ref(),
                &self.lyrics_status,
            )
        });
        if let Err(e) = result {
            self.gpu = None;
            self.dirty = true;
            return Err(e);
        }
        self.dirty = (gpu.marquee && p.state == IslandState::ExpandedDrawer)
            || (matches!(p.state, IslandState::LyricsPill | IslandState::SongPeek)
                && gpu.desired_pill.is_some_and(|next| next != self.current));
        Ok(())
    }
}
impl Drop for Island {
    fn drop(&mut self) {
        self.gpu = None;
        unsafe {
            SetWindowLongPtrW(self.hwnd, GWLP_USERDATA, 0);
            let _ = DestroyWindow(self.hwnd);
        }
    }
}
fn rect(x: f32, y: f32, w: f32, h: f32) -> D2D_RECT_F {
    D2D_RECT_F {
        left: x,
        top: y,
        right: x + w,
        bottom: y + h,
    }
}
fn color(r: f32, g: f32, b: f32, a: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F { r, g, b, a }
}
fn identity() -> Matrix3x2 {
    Matrix3x2 {
        M11: 1.,
        M22: 1.,
        ..Default::default()
    }
}
struct Renderer {
    context: ID2D1DeviceContext,
    factory: ID2D1Factory1,
    write: IDWriteFactory,
    swap: IDXGISwapChain1,
    composition: IDCompositionDevice,
    _target: IDCompositionTarget,
    effect: IDCompositionEffectGroup,
    wave: ID2D1Bitmap,
    shade: ID2D1LinearGradientBrush,
    rim: ID2D1LinearGradientBrush,
    art: Option<ID2D1Bitmap>,
    poster_art: Option<ID2D1Bitmap>,
    blur: Option<ID2D1Bitmap>,
    background_key: (u32, Option<std::path::PathBuf>),
    art_bytes: Vec<u8>,
    palette: Vec<sirenuse_core::color_wave::Rgb>,
    formats: RefCell<Vec<(String, u32, u32, IDWriteTextFormat)>>,
    track_key: sirenuse_core::model::TrackKey,
    track_entered: Instant,
    active_line: Option<usize>,
    line_entered: Instant,
    layouts: RefCell<Vec<CachedLayout>>,
    desired_pill: Option<Capsule>,
    indicators: Indicators,
    menu: bool,
    dwell: f32,
    idle: bool,
    marquee: bool,
    content: IslandState,
    buffer_height: u32,
    ink: D2D1_COLOR_F,
    lyric_brushes: [ID2D1SolidColorBrush; 3],
    sweep_brush: RefCell<Option<(D2D1_COLOR_F, ID2D1LinearGradientBrush)>>,
    clip_geometries: [RefCell<Option<([u32; 6], ID2D1RoundedRectangleGeometry)>>; 2],
}
struct CachedLayout {
    text: String,
    size: f32,
    weight: u32,
    family: String,
    width: f32,
    align: TextAlign,
    layout: IDWriteTextLayout,
    metrics: DWRITE_TEXT_METRICS,
    spacing: f32,
    wrap_lines: u32,
    hits: RefCell<HashMap<(u32, u32), Rc<Vec<DWRITE_HIT_TEST_METRICS>>>>,
}
impl Renderer {
    fn new(hwnd: HWND, width: u32, height: u32, scale: f32) -> Result<Self> {
        unsafe {
            let mut device = None;
            D3D11CreateDevice(
                None,
                D3D_DRIVER_TYPE_HARDWARE,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                None,
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                None,
            )?;
            let dxgi: IDXGIDevice = device.unwrap().cast()?;
            let adapter = dxgi.GetAdapter()?;
            let dx_factory: IDXGIFactory2 = adapter.GetParent()?;
            let swap = dx_factory.CreateSwapChainForComposition(
                &dxgi,
                &DXGI_SWAP_CHAIN_DESC1 {
                    Width: width,
                    Height: height,
                    Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    SampleDesc: DXGI_SAMPLE_DESC {
                        Count: 1,
                        Quality: 0,
                    },
                    BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
                    BufferCount: 2,
                    SwapEffect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
                    AlphaMode: DXGI_ALPHA_MODE_PREMULTIPLIED,
                    ..Default::default()
                },
                None,
            )?;
            let factory: ID2D1Factory1 =
                D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let context = factory
                .CreateDevice(&dxgi)?
                .CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)?;
            Self::bind_surface(&context, &swap, scale)?;
            context.SetDpi(96. * scale, 96. * scale);
            context.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            let composition: IDCompositionDevice = DCompositionCreateDevice(&dxgi)?;
            let ct = composition.CreateTargetForHwnd(hwnd, true)?;
            let visual = composition.CreateVisual()?;
            visual.SetContent(&swap)?;
            ct.SetRoot(&visual)?;
            let effect = composition.CreateEffectGroup()?;
            visual.SetEffect(&effect)?;
            composition.Commit()?;
            let rt: ID2D1RenderTarget = context.cast()?;
            let wave = bitmap(&rt, 48, 12, None)?;
            let stops = rt.CreateGradientStopCollection(
                &[
                    D2D1_GRADIENT_STOP {
                        position: 0.,
                        color: color(0., 0., 0., 0.03),
                    },
                    D2D1_GRADIENT_STOP {
                        position: 0.55,
                        color: color(0., 0., 0., 0.17),
                    },
                    D2D1_GRADIENT_STOP {
                        position: 1.,
                        color: color(0., 0., 0., 0.26),
                    },
                ],
                D2D1_GAMMA_2_2,
                D2D1_EXTEND_MODE_CLAMP,
            )?;
            let shade = rt.CreateLinearGradientBrush(
                &D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                    startPoint: Vector2::default(),
                    endPoint: Vector2::default(),
                },
                None,
                &stops,
            )?;
            let rim_stops = rt.CreateGradientStopCollection(
                &[
                    D2D1_GRADIENT_STOP {
                        position: 0.,
                        color: color(1., 1., 1., 0.24),
                    },
                    D2D1_GRADIENT_STOP {
                        position: 1.,
                        color: color(1., 1., 1., 0.025),
                    },
                ],
                D2D1_GAMMA_2_2,
                D2D1_EXTEND_MODE_CLAMP,
            )?;
            let rim = rt.CreateLinearGradientBrush(
                &D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                    startPoint: Vector2::default(),
                    endPoint: Vector2::default(),
                },
                None,
                &rim_stops,
            )?;

            Ok(Self {
                context,
                factory,
                write: DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?,
                swap,
                composition,
                _target: ct,
                effect,
                wave,
                shade,
                rim,
                art: None,
                poster_art: None,
                blur: None,
                background_key: (u32::MAX, None),
                art_bytes: Vec::new(),
                palette: sirenuse_core::color_wave::FALLBACK_PALETTE.to_vec(),
                formats: RefCell::new(Vec::new()),
                track_key: Default::default(),
                track_entered: Instant::now(),
                active_line: None,
                line_entered: Instant::now() - Duration::from_secs(1),
                layouts: RefCell::new(Vec::new()),
                desired_pill: None,
                indicators: Indicators::default(),
                menu: false,
                dwell: 0.,
                idle: false,
                marquee: false,
                content: IslandState::Hidden,
                buffer_height: height,
                ink: color(1., 1., 1., 1.),
                lyric_brushes: [
                    rt.CreateSolidColorBrush(&color(1., 1., 1., 1.), None)?,
                    rt.CreateSolidColorBrush(&color(1., 1., 1., 1.), None)?,
                    rt.CreateSolidColorBrush(&color(1., 1., 1., 1.), None)?,
                ],
                sweep_brush: RefCell::new(None),
                clip_geometries: std::array::from_fn(|_| RefCell::new(None)),
            })
        }
    }
    fn bind_surface(
        context: &ID2D1DeviceContext,
        swap: &IDXGISwapChain1,
        scale: f32,
    ) -> Result<()> {
        unsafe {
            let surface: IDXGISurface = swap.GetBuffer(0)?;
            let target = context.CreateBitmapFromDxgiSurface(
                &surface,
                Some(&D2D1_BITMAP_PROPERTIES1 {
                    pixelFormat: D2D1_PIXEL_FORMAT {
                        format: DXGI_FORMAT_B8G8R8A8_UNORM,
                        alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                    },
                    dpiX: 96. * scale,
                    dpiY: 96. * scale,
                    bitmapOptions: D2D1_BITMAP_OPTIONS_TARGET | D2D1_BITMAP_OPTIONS_CANNOT_DRAW,
                    ..Default::default()
                }),
            )?;
            context.SetTarget(&target);
        }
        Ok(())
    }
    fn resize(&mut self, width: u32, height: u32, scale: f32) -> Result<()> {
        if height != self.buffer_height {
            unsafe {
                self.context.SetTarget(None);
                self.swap.ResizeBuffers(
                    0,
                    width,
                    height,
                    DXGI_FORMAT_UNKNOWN,
                    DXGI_SWAP_CHAIN_FLAG(0),
                )?;
            }
            Self::bind_surface(&self.context, &self.swap, scale)?;
            self.buffer_height = height;
        }
        Ok(())
    }
    fn clip_geometry(
        &self,
        slot: usize,
        shape: &D2D1_ROUNDED_RECT,
    ) -> Result<ID2D1RoundedRectangleGeometry> {
        let key = [
            shape.rect.left.to_bits(),
            shape.rect.top.to_bits(),
            shape.rect.right.to_bits(),
            shape.rect.bottom.to_bits(),
            shape.radiusX.to_bits(),
            shape.radiusY.to_bits(),
        ];
        let mut cache = self.clip_geometries[slot].borrow_mut();
        if let Some((cached, geometry)) = cache.as_ref() {
            if *cached == key {
                return Ok(geometry.clone());
            }
        }
        let geometry = unsafe { self.factory.CreateRoundedRectangleGeometry(shape)? };
        *cache = Some((key, geometry.clone()));
        Ok(geometry)
    }
    fn text(&self, text: &str, r: D2D_RECT_F, size: f32, muted: bool, s: &Settings) -> Result<()> {
        self.text_aligned(text, r, size, muted, s, false)
    }
    fn text_aligned(
        &self,
        text: &str,
        r: D2D_RECT_F,
        size: f32,
        muted: bool,
        s: &Settings,
        centered: bool,
    ) -> Result<()> {
        unsafe {
            let cached = self
                .formats
                .borrow()
                .iter()
                .find(|(family, weight, bits, _)| {
                    family == &s.typography.font_family
                        && *weight == s.typography.font_weight
                        && *bits == size.to_bits()
                })
                .map(|(_, _, _, format)| format.clone());
            let format = if let Some(format) = cached {
                format
            } else {
                let family: Vec<u16> = s
                    .typography
                    .font_family
                    .encode_utf16()
                    .chain(Some(0))
                    .collect();
                let format = self.write.CreateTextFormat(
                    windows::core::PCWSTR(family.as_ptr()),
                    sirenuse_win::fonts::collection(&family),
                    DWRITE_FONT_WEIGHT(s.typography.font_weight as i32),
                    DWRITE_FONT_STYLE_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    size,
                    w!("en-us"),
                )?;
                format.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
                format.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
                let ellipsis = self.write.CreateEllipsisTrimmingSign(&format)?;
                format.SetTrimming(
                    &DWRITE_TRIMMING {
                        granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                        ..Default::default()
                    },
                    &ellipsis,
                )?;
                let mut formats = self.formats.borrow_mut();
                if formats.len() >= 12 {
                    formats.clear();
                }
                formats.push((
                    s.typography.font_family.clone(),
                    s.typography.font_weight,
                    size.to_bits(),
                    format.clone(),
                ));
                format
            };
            format.SetTextAlignment(if centered {
                DWRITE_TEXT_ALIGNMENT_CENTER
            } else {
                DWRITE_TEXT_ALIGNMENT_LEADING
            })?;
            format.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
            let brush = self
                .context
                .CreateSolidColorBrush(&self.warm_color(if muted { 0.58 } else { 0.96 }), None)?;
            let utf: Vec<u16> = text.encode_utf16().collect();
            self.context.DrawText(
                &utf,
                &format,
                &r,
                &brush,
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                DWRITE_MEASURING_MODE_NATURAL,
            );
            Ok(())
        }
    }
    #[allow(clippy::too_many_arguments)]
    fn draw(
        &mut self,
        s: &Settings,
        p: PolicyOutput,
        c: Capsule,
        opacity: f32,
        track: &Track,
        status: PlaybackStatus,
        pos: u64,
        offset: i32,
        lyric: Option<&str>,
        art: Option<&[u8]>,
        time: f32,
        hover: (Option<usize>, Option<usize>),
        lyrics: Option<&Lyrics>,
        lyrics_status: &str,
    ) -> Result<()> {
        unsafe {
            self.marquee = false;
            let rt: ID2D1RenderTarget = self.context.cast()?;
            let translate = Matrix3x2 {
                M32: c.y,
                ..identity()
            };
            let c = Capsule { y: 0., ..c };
            rt.SetTransform(&translate);
            if self.track_key != track.key() {
                self.track_key = track.key();
                self.track_entered = Instant::now();
                self.active_line = None;
            }
            let bytes = art.unwrap_or_default();
            let changed_art = bytes != self.art_bytes;
            if changed_art {
                self.art_bytes = bytes.to_vec();
                self.palette = sirenuse_core::color_wave::extract_palette(bytes);
                self.art = None;
                self.poster_art = None;
                self.blur = None;
                if let Ok(img) = image::load_from_memory(bytes) {
                    let rgba = img
                        .resize_exact(224, 224, image::imageops::FilterType::Triangle)
                        .to_rgba8();
                    let mut bgra = rgba.into_raw();
                    for p in bgra.chunks_exact_mut(4) {
                        let a = p[3] as u16;
                        let r = p[0];
                        p[0] = (p[2] as u16 * a / 255) as u8;
                        p[1] = (p[1] as u16 * a / 255) as u8;
                        p[2] = (r as u16 * a / 255) as u8;
                    }
                    self.art = Some(bitmap(&rt, 224, 224, Some(&bgra))?);
                    // Feather once in premultiplied space. The poster has its own cached texture.
                    for (i, p) in bgra.chunks_exact_mut(4).enumerate() {
                        let x = (i % 224) as f32;
                        let y = (i / 224) as f32;
                        let smooth = |f: f32| {
                            let t = f.clamp(0., 1.);
                            t * t * (3. - 2. * t)
                        };
                        let a = smooth((145. - x) / 51.) * (1. - 0.78 * smooth((y - 64.) / 90.));
                        for channel in p {
                            *channel = (*channel as f32 * a).round() as u8;
                        }
                    }
                    self.poster_art = Some(bitmap(&rt, 224, 224, Some(&bgra))?);
                }
            }
            let a = &s.appearance;
            if changed_art
                || self.background_key.0 != a.blur
                || self.background_key.1 != a.custom_background
            {
                self.background_key = (a.blur, a.custom_background.clone());
                self.blur = None;
                let custom = a.custom_background.as_ref().and_then(|p| {
                    let mut r = image::ImageReader::open(p)
                        .ok()?
                        .with_guessed_format()
                        .ok()?;
                    let mut limits = image::Limits::default();
                    limits.max_alloc = Some(96 << 20);
                    r.limits(limits);
                    r.decode().ok()
                });
                if let Some(img) = custom.or_else(|| image::load_from_memory(bytes).ok()) {
                    let small = img.resize_to_fill(128, 128, image::imageops::FilterType::Triangle);
                    let b = if a.blur == 0 {
                        small
                    } else {
                        small.blur(a.blur as f32 * 0.36)
                    }
                    .to_rgb8()
                    .pixels()
                    .flat_map(|p| [p[2], p[1], p[0], 255])
                    .collect::<Vec<_>>();
                    self.blur = Some(bitmap(&rt, 128, 128, Some(&b))?);
                }
            }
            self.ink = foreground(s, &self.palette);
            self.effect.SetOpacity2(opacity)?;
            self.context.BeginDraw();
            self.context.Clear(Some(&color(0., 0., 0., 0.)));
            if c.w > 0.1 && c.h > 0.1 {
                let mut shape = c.rounded();
                let geometry: ID2D1Geometry = if s.appearance.attached && !s.behavior.floating {
                    let points = notch(c);
                    let path = self.factory.CreatePathGeometry()?;
                    let sink = path.Open()?;
                    sink.BeginFigure(points[0], D2D1_FIGURE_BEGIN_FILLED);
                    sink.AddLines(&points[1..]);
                    sink.EndFigure(D2D1_FIGURE_END_CLOSED);
                    sink.Close()?;
                    shape.rect.left -= 16.;
                    shape.rect.right += 16.;
                    path.cast()?
                } else {
                    self.clip_geometry(0, &shape)?.cast()?
                };
                let mut layer = D2D1_LAYER_PARAMETERS {
                    contentBounds: shape.rect,
                    geometricMask: std::mem::ManuallyDrop::new(Some(geometry.cast()?)),
                    maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                    maskTransform: identity(),
                    opacity: 1.,
                    ..Default::default()
                };
                rt.PushLayer(&layer, None);
                std::mem::ManuallyDrop::drop(&mut layer.geometricMask);
                let motion_time =
                    if a.animate_background && !a.low_power && !s.typography.reduced_motion {
                        time
                    } else {
                        0.
                    };
                match s.appearance.backdrop {
                    BackdropMode::LiquidColorWave if self.blur.is_some() => {
                        let side = c.w.max(c.h) * 1.18;
                        let x = c.x
                            + (c.w - side) * 0.5
                            + (motion_time * std::f32::consts::TAU / 36.).sin() * c.w * 0.07;
                        let y = (c.h - side) * 0.5
                            + (motion_time * std::f32::consts::PI / 36.).sin()
                                * (side - c.h)
                                * 0.38;
                        rt.DrawBitmap(
                            self.blur.as_ref().unwrap(),
                            Some(&rect(x, y, side, side)),
                            1.,
                            D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                            None,
                        );
                    }
                    BackdropMode::LiquidColorWave => {
                        let mut pixels = [0u8; 48 * 12 * 4];
                        sirenuse_core::color_wave::render_wave(
                            &self.palette,
                            motion_time,
                            0.,
                            &mut pixels,
                        );
                        self.wave
                            .CopyFromMemory(None, pixels.as_ptr().cast(), 48 * 4)?;
                        rt.DrawBitmap(
                            &self.wave,
                            Some(&shape.rect),
                            1.,
                            D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                            None,
                        );
                    }
                    BackdropMode::SpinningBlur if self.blur.is_some() => {
                        let center = Vector2 {
                            X: c.x + c.w / 2.,
                            Y: c.h / 2.,
                        };
                        let angle = motion_time * std::f32::consts::TAU / 120.;
                        let (cos, sin) = (angle.cos(), angle.sin());
                        rt.SetTransform(&Matrix3x2 {
                            M11: cos,
                            M12: sin,
                            M21: -sin,
                            M22: cos,
                            M31: center.X - center.X * cos + center.Y * sin,
                            M32: translate.M32 + center.Y - center.X * sin - center.Y * cos,
                        });
                        let side = c.w.max(c.h) * 1.5;
                        rt.DrawBitmap(
                            self.blur.as_ref().unwrap(),
                            Some(&rect(
                                center.X - side / 2.,
                                center.Y - side / 2.,
                                side,
                                side,
                            )),
                            1.,
                            D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                            None,
                        );
                        rt.SetTransform(&translate);
                    }
                    BackdropMode::StaticGradient => {
                        let stops: Vec<_> =
                            sirenuse_core::color_wave::gradient_stops(&self.palette)
                                .iter()
                                .map(|(position, c)| D2D1_GRADIENT_STOP {
                                    position: *position,
                                    color: color(
                                        c.r as f32 / 255.,
                                        c.g as f32 / 255.,
                                        c.b as f32 / 255.,
                                        1.,
                                    ),
                                })
                                .collect();
                        let stops = rt.CreateGradientStopCollection(
                            &stops,
                            D2D1_GAMMA_2_2,
                            D2D1_EXTEND_MODE_CLAMP,
                        )?;
                        let b = rt.CreateLinearGradientBrush(
                            &D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                                startPoint: Vector2 { X: c.x, Y: 0. },
                                endPoint: Vector2 {
                                    X: c.x + c.w,
                                    Y: c.h,
                                },
                            },
                            None,
                            &stops,
                        )?;
                        rt.FillRectangle(&shape.rect, &b);
                    }
                    _ => {
                        let b = &self.lyric_brushes[0];
                        b.SetColor(&color(0.102, 0.102, 0.11, 1.));
                        rt.FillRectangle(&shape.rect, b);
                    }
                }
                let scrim = &self.lyric_brushes[0];
                scrim.SetColor(&color(0.02, 0.02, 0.025, s.appearance.darkening));
                rt.FillRectangle(&shape.rect, scrim);
                self.shade.SetStartPoint(Vector2 { X: c.x, Y: 0. });
                self.shade.SetEndPoint(Vector2 { X: c.x, Y: c.h });
                rt.FillRectangle(&shape.rect, &self.shade);
                rt.PopLayer();
                self.rim.SetStartPoint(Vector2 { X: c.x, Y: 0. });
                self.rim.SetEndPoint(Vector2 { X: c.x, Y: c.h });
                if !s.appearance.attached || s.behavior.floating {
                    rt.DrawGeometry(&geometry, &self.rim, 1., None);
                }
                if self.dwell > 0. && p.state == IslandState::ThinLip {
                    let glow = &self.lyric_brushes[0];
                    glow.SetColor(&self.warm_color(self.dwell * 0.32));
                    rt.FillGeometry(&geometry, glow, None);
                    rt.DrawGeometry(&geometry, glow, 2., None);
                }
                let playing = status == PlaybackStatus::Playing;
                let effective =
                    pos.saturating_add_signed(offset as i64 + sirenuse_core::clock::MINI_LEAD_MS);
                // Retain the outgoing content until the outline has closed around it.
                if p.state == IslandState::ExpandedDrawer
                    || c.h <= 140.
                        && matches!(p.state, IslandState::LyricsPill | IslandState::SongPeek)
                {
                    self.content = p.state;
                }
                let drawer = self.content == IslandState::ExpandedDrawer;
                let fade = if drawer {
                    ((c.h - 140.) / 70.).clamp(0., 1.)
                } else {
                    ((c.h - 22.) / 24.).clamp(0., 1.)
                };
                let fading = fade > 0. && fade < 1.;
                if fading {
                    let mut layer = D2D1_LAYER_PARAMETERS {
                        contentBounds: shape.rect,
                        geometricMask: std::mem::ManuallyDrop::new(Some(geometry.clone())),
                        maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                        maskTransform: identity(),
                        opacity: fade,
                        ..Default::default()
                    };
                    rt.PushLayer(&layer, None);
                    std::mem::ManuallyDrop::drop(&mut layer.geometricMask);
                }
                if drawer && c.h > 140. {
                    rt.PushAxisAlignedClip(&rect(c.x, 0., c.w, c.h), D2D1_ANTIALIAS_MODE_ALIASED);
                    let left = if s.appearance.show_cover_art {
                        self.poster(&rt, c)?;
                        self.header(
                            &rt,
                            &track.title,
                            rect(c.x + 14., 115., 116., 24.),
                            14.,
                            false,
                            s,
                        )?;
                        self.header(
                            &rt,
                            &track.artist,
                            rect(c.x + 14., 139., 116., 18.),
                            11.,
                            true,
                            s,
                        )?;
                        150.
                    } else {
                        self.header(
                            &rt,
                            &track.title,
                            rect(c.x + 18., 10., 260., 24.),
                            14.,
                            false,
                            s,
                        )?;
                        self.header(
                            &rt,
                            &track.artist,
                            rect(c.x + 18., 32., 260., 18.),
                            11.,
                            true,
                            s,
                        )?;
                        18.
                    };
                    self.dots(&rt, c.x + 310., 34.);
                    let mut shown = false;
                    if let Some(lyrics) = lyrics {
                        let mut preview = s.clone();
                        preview.typography.line_spacing = 0.90;
                        preview.typography.single_line = false;
                        preview.typography.bg_vocals = false;
                        let left = if left > 100. { 134. } else { left };
                        let area = rect(c.x + left, 46., 452. - left, 118.);
                        if let Some(index) = lyrics::active(lyrics, effective) {
                            preview.typography.font_size = self.cinematic_size(
                                &lyrics.lines[index].text,
                                &preview,
                                area.right - area.left,
                                area.bottom - area.top,
                            )?;
                        }
                        shown =
                            self.draw_lyrics(lyrics, effective, area, &preview, time, playing)?;
                    }
                    if !shown {
                        self.text_aligned(
                            &lyrics_badge(&track.source_app, lyrics, lyrics_status),
                            rect(c.x + left, 56., 450. - left, 114.),
                            12.,
                            true,
                            s,
                            true,
                        )?;
                    }
                    if s.appearance.show_waveform {
                        self.waveform(&rt, c.x + 234., 223., playing);
                    }
                    self.controls(&rt, c, hover, playing)?;
                    let bar = Capsule {
                        x: if self.idle { c.x } else { c.x + SCRUB_LEFT },
                        y: if self.idle { c.h - 5. } else { SCRUB_Y },
                        w: if self.idle { c.w } else { SCRUB_WIDTH },
                        h: if self.idle { 3. } else { 4. },
                        radius: 2.,
                    };
                    let brush = rt.CreateSolidColorBrush(&self.warm_color(0.20), None)?;
                    rt.FillRoundedRectangle(&bar.rounded(), &brush);
                    let f = if track.duration_ms > 0 {
                        pos as f32 / track.duration_ms as f32
                    } else {
                        0.
                    }
                    .clamp(0., 1.);
                    brush.SetColor(&self.warm_color(0.83));
                    rt.FillRoundedRectangle(
                        &Capsule {
                            w: bar.w * f,
                            ..bar
                        }
                        .rounded(),
                        &brush,
                    );
                    if !self.idle && (hover.0.is_some() || hover.1.is_some()) {
                        rt.FillEllipse(
                            &D2D1_ELLIPSE {
                                point: Vector2 {
                                    X: bar.x + SCRUB_WIDTH * f,
                                    Y: bar.y + 2.,
                                },
                                radiusX: 3.5,
                                radiusY: 3.5,
                            },
                            &brush,
                        );
                    }
                    if !self.idle {
                        self.text(&stamp(pos), rect(c.x + 18., 182., 90., 20.), 11., true, s)?;
                        self.text_aligned(
                            &format!("-{}", stamp(track.duration_ms.saturating_sub(pos))),
                            rect(c.x + 378., 182., 72., 20.),
                            11.,
                            true,
                            s,
                            true,
                        )?;
                    }
                    if self.menu {
                        self.overflow(&rt, c, hover, s)?;
                    }
                    rt.PopAxisAlignedClip();
                } else if c.h > 22.
                    && c.w >= 110.
                    && matches!(
                        self.content,
                        IslandState::LyricsPill | IslandState::SongPeek
                    )
                {
                    let music_only = s.music_when_missing
                        && lyrics.is_none()
                        && matches!(lyrics_status, "not_found" | "error");
                    let title = lyric.unwrap_or(if music_only {
                        "♫"
                    } else if track.title.is_empty() {
                        "Sirenuse"
                    } else {
                        &track.title
                    });
                    let artist = if music_only {
                        String::new()
                    } else {
                        format!(
                            "{} \u{00B7} {}",
                            track.artist,
                            if playing { "Playing" } else { "Paused" }
                        )
                    };
                    let cap = target(self.content, s);
                    let mut measure = pill_text_viewport(cap, s);
                    measure.right -= self.indicators.width();
                    let available = measure.right - measure.left;
                    let (text_width, text_height) = if let Some((lyrics, index)) =
                        lyrics.and_then(|l| lyrics::active(l, effective).map(|i| (l, i)))
                    {
                        let (_, metrics, subtitle) =
                            self.lyric_metrics(lyrics, index, s, available)?;
                        (
                            metrics.width,
                            metrics.height + subtitle.map_or(0., |(_, m)| m.height + 2.),
                        )
                    } else {
                        (
                            self.lyric_layout(title, s.typography.font_size, s, 10000.)?
                                .1
                                .width,
                            s.typography.font_size * 1.35 + 14.,
                        )
                    };
                    let mut desired =
                        fitted(cap, cap.w - available + text_width + 4., text_height + 16.);
                    // A taller lyric must not change the wrap width by growing its cover.
                    let cover_size = (s.appearance.cover_art_size as f32).min(cap.h - 16.);
                    desired.h = desired.h.min(256.);
                    self.desired_pill = Some(desired);
                    // The glyph layout belongs to the destination, never the in-flight mask.
                    let mut view = pill_text_viewport(
                        Capsule {
                            h: cap.h,
                            ..desired
                        },
                        s,
                    );
                    view.bottom = desired.h - 8.;
                    view.right -= self.indicators.width();
                    if s.appearance.show_cover_art {
                        let z = cover_size.min(c.h - 12.);
                        self.cover(&rt, rect(c.x + 14., (c.h - z) / 2., z, z))?;
                    }
                    if s.appearance.show_waveform {
                        self.equalizer(&rt, c.x + c.w - 32., c.h / 2., playing)?;
                    }
                    self.dots(&rt, view.right + self.indicators.width() + 6., c.h / 2.);
                    if view.right > view.left && c.w >= desired.w - 6. && c.h >= desired.h - 4. {
                        let shown = if let Some(lyrics) = lyrics {
                            self.draw_lyrics(lyrics, effective, view, s, time, playing)?
                        } else {
                            false
                        };
                        if !shown {
                            let width = view.right - view.left;
                            self.text(
                                title,
                                rect(view.left, 4., width, c.h * 0.55),
                                s.typography.font_size,
                                false,
                                s,
                            )?;
                            self.text(
                                &artist,
                                rect(view.left, c.h * 0.54, width, c.h * 0.38),
                                10.,
                                true,
                                s,
                            )?;
                        }
                    }
                } else if p.state == IslandState::ThinLip && c.h >= 1.9 {
                    self.dots(&rt, c.x + (c.w + self.indicators.width()) / 2., c.h / 2.);
                }
                if fading {
                    rt.PopLayer();
                }
            }
            self.context.EndDraw(None, None)?;
            self.swap.Present(1, DXGI_PRESENT(0)).ok()?;
            self.composition.Commit()?;
            Ok(())
        }
    }
    fn poster(&self, rt: &ID2D1RenderTarget, c: Capsule) -> Result<()> {
        if let Some(art) = &self.poster_art {
            unsafe {
                rt.DrawBitmap(
                    art,
                    Some(&rect(c.x, 0., 156., 256.)),
                    1.,
                    D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                    Some(&rect(8., 0., 137., 224.)),
                );
            }
        }
        Ok(())
    }
    fn cover(&self, rt: &ID2D1RenderTarget, r: D2D_RECT_F) -> Result<()> {
        unsafe {
            let geo = self
                .factory
                .CreateRoundedRectangleGeometry(&D2D1_ROUNDED_RECT {
                    rect: r,
                    radiusX: 8.,
                    radiusY: 8.,
                })?;
            let mut params = D2D1_LAYER_PARAMETERS {
                contentBounds: r,
                geometricMask: std::mem::ManuallyDrop::new(Some(geo.cast()?)),
                maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                maskTransform: identity(),
                opacity: 1.,
                ..Default::default()
            };
            rt.PushLayer(&params, None);
            std::mem::ManuallyDrop::drop(&mut params.geometricMask);
            if let Some(art) = &self.art {
                rt.DrawBitmap(
                    art,
                    Some(&r),
                    1.,
                    D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                    None,
                );
            } else {
                let b = rt.CreateSolidColorBrush(&color(0.2, 0.2, 0.22, 1.), None)?;
                rt.FillRectangle(&r, &b);
            }
            rt.PopLayer();
            Ok(())
        }
    }
}
fn bitmap(rt: &ID2D1RenderTarget, w: u32, h: u32, bytes: Option<&[u8]>) -> Result<ID2D1Bitmap> {
    unsafe {
        rt.CreateBitmap(
            D2D_SIZE_U {
                width: w,
                height: h,
            },
            bytes.map(|b| b.as_ptr().cast()),
            w * 4,
            &D2D1_BITMAP_PROPERTIES {
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                },
                dpiX: 96.,
                dpiY: 96.,
            },
        )
    }
}
fn friendly_source(app: &str) -> String {
    let lower = app.to_lowercase();
    for (key, name) in [
        ("spotify", "Spotify"),
        ("msedge", "Edge"),
        ("chrome", "Chrome"),
        ("firefox", "Firefox"),
        ("applemusic", "Apple Music"),
        ("youtubemusic", "YouTube Music"),
    ] {
        if lower.contains(key) {
            return name.into();
        }
    }
    app.split('!')
        .next()
        .unwrap_or(app)
        .split('_')
        .next()
        .unwrap_or(app)
        .rsplit(['\\', '/'])
        .next()
        .unwrap_or(app)
        .trim_end_matches(".exe")
        .to_string()
}
fn lyrics_badge(app: &str, lyrics: Option<&Lyrics>, status: &str) -> String {
    let player = friendly_source(app);
    match lyrics {
        Some(l) => format!(
            "{player} \u{00b7} {} \u{00b7} {:?}",
            l.source.as_ref().map_or("Lyrics", |s| s.provider.as_str()),
            l.sync
        ),
        None => format!(
            "{player} \u{00b7} {}",
            if status == "searching" {
                "Searching..."
            } else {
                "No lyrics"
            }
        ),
    }
}
fn stamp(ms: u64) -> String {
    format!("{}:{:02}", ms / 60000, ms / 1000 % 60)
}
pub fn pump_messages() -> bool {
    unsafe {
        let mut msg = MSG::default();
        while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
            if msg.message == WM_QUIT {
                return false;
            }
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        true
    }
}
pub fn wait(ms: u32) {
    unsafe {
        MsgWaitForMultipleObjectsEx(None, ms, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn estimated_words_keep_true_line_badge() {
        let line = sirenuse_core::lrc::parse_lrc("[00:01]Hello world", 5000);
        let prepared = lyrics::prepared(&line, &Settings::default());
        assert!(prepared.estimated);
        assert!(lyrics_badge("spotify.exe", Some(&prepared), "loaded").ends_with("Line"));
        let word = sirenuse_core::lrc::parse_lrc("[00:01]<00:01>Hello <00:02>world", 5000);
        assert!(lyrics_badge("spotify.exe", Some(&word), "loaded").ends_with("Word"));
    }
    #[test]
    fn friendly_sources() {
        for (raw, expected) in [
            ("SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify", "Spotify"),
            ("spotify.exe", "Spotify"),
            ("msedge", "Edge"),
            ("chrome", "Chrome"),
            ("firefox", "Firefox"),
            ("applemusic", "Apple Music"),
            ("youtubemusic", "YouTube Music"),
            ("Player_hash!App", "Player"),
        ] {
            assert_eq!(friendly_source(raw), expected);
        }
    }
    #[test]
    fn rounded_hit_test_excludes_canvas_and_corners() {
        let c = Capsule {
            x: 16.,
            y: 0.,
            w: 120.,
            h: 40.,
            radius: 20.,
        };
        assert!(c.contains(76., 1.));
        assert!(!c.contains(16., 0.));
        assert!(!c.contains(2., 20.));
        assert!(!Capsule::default().contains(0., 0.));
    }
    #[test]
    fn attached_shoulders_meet_screen_and_round_inward() {
        let mut s = Settings::default();
        s.appearance.attached = true;
        let c = target(IslandState::ExpandedDrawer, &s);
        let points = notch(c);
        assert!(points[0].X < c.x && points[0].Y.abs() < 0.001);
        assert!((points[10].X - c.x).abs() < 0.001 && points[10].Y > 0.);
        assert!(points.last().unwrap().X > c.x + c.w);
        assert!(points.iter().all(|v| v.Y >= -0.001 && v.Y <= c.h + 0.001));
    }
    #[test]
    fn overflow_captures_clicks_and_hides_inactive_rows() {
        let c = target(IslandState::ExpandedDrawer, &Settings::default());
        for (i, &(x, y, w, h, _)) in BUTTONS.iter().enumerate().skip(MENU_START) {
            let x = c.x + x + w / 2.;
            assert_eq!(button(c, x, y + h / 2., true), Some(i));
            assert_eq!(button(c, x, y + h / 2., false), None);
        }
        assert_eq!(button(c, c.x + 234., 184., true), None);
    }
    #[test]
    fn white_ignores_custom_accent_and_hidden_waveform_frees_space() {
        let mut s = Settings::default();
        s.appearance.accent = sirenuse_core::settings::AccentMode::Custom([255, 0, 0]);
        s.typography.text_color = TextColorMode::White;
        let white = foreground(&s, &[]);
        assert_eq!([white.r, white.g, white.b], [1.; 3]);
        s.typography.text_color = TextColorMode::AccentTint;
        let tinted = foreground(&s, &[]);
        assert!(tinted.r > tinted.g && tinted.g == tinted.b);
        let c = target(IslandState::LyricsPill, &s);
        s.appearance.show_waveform = true;
        let with = pill_text_viewport(c, &s);
        s.appearance.show_waveform = false;
        assert_eq!(pill_text_viewport(c, &s).right - with.right, 30.);
    }
    #[test]
    fn compact_layout_hugs_text_and_respects_cap() {
        let mut s = Settings::default();
        let cap = target(IslandState::LyricsPill, &s);
        let compact = fitted(cap, 87., 90.);
        assert!(compact.w < cap.w);
        assert_eq!(compact.h, 90.);
        assert_eq!(compact.x * 2. + compact.w, cap.x * 2. + cap.w);
        assert_eq!(fitted(cap, 1500., 30.), cap);
        s.appearance.attached = true;
        assert_eq!(target(IslandState::ExpandedDrawer, &s).y, 0.);
    }
    #[test]
    fn drawer_has_clear_seek_and_transport_zones() {
        let c = target(IslandState::ExpandedDrawer, &Settings::default());
        for &(x, y, w, h, _) in &BUTTONS[..3] {
            assert!(y > SCRUB_Y + 7. && y + h <= c.h - 12.);
            assert!(button(c, c.x + x + w / 2., y + h / 2., false).is_some());
        }
    }
    #[test]
    fn canvas_stays_fixed_for_all_states() {
        let s = Settings::default();
        for state in [
            IslandState::ThinLip,
            IslandState::LyricsPill,
            IslandState::SongPeek,
            IslandState::ExpandedDrawer,
        ] {
            let c = target(state, &s);
            assert!((2. * c.x + c.w - (s.appearance.pill_width.max(468) + 32) as f32).abs() < 0.01);
            assert!(c.h <= 256.);
        }
    }
    #[test]
    fn retract_closes_height_before_width() {
        let s = Settings::default();
        let lip = target(IslandState::ThinLip, &s);
        assert_eq!(lip.h, 2.);
        let mut c = target(IslandState::ExpandedDrawer, &s);
        for _ in 0..6 {
            c = approach(c, lip, 1. / 60., true);
        }
        assert!(c.h < 3. && c.w > lip.w + 20. && c.w < 468.);
    }
    #[test]
    fn ease_converges_without_overshoot() {
        let mut v = 0.;
        for _ in 0..120 {
            v = ease(v, 168., 1. / 60.);
            assert!((0.0..=168.0).contains(&v));
        }
        assert_eq!(v, 168.);
    }
    #[test]
    fn ease_independent_of_frame_rate() {
        let a = ease(0., 100., 1. / 30.);
        let b = ease(ease(0., 100., 1. / 60.), 100., 1. / 60.);
        assert!((a - b).abs() < 0.001);
    }
    // A separate test process owns the backing window, so same-thread hit testing cannot mask failures.
    #[test]
    fn input_backing_process() {
        let Some(path) = std::env::var_os("SIRENUSE_INPUT_CHILD") else {
            return;
        };
        unsafe {
            let hwnd = CreateWindowExW(
                WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
                w!("STATIC"),
                w!("Sirenuse input test"),
                WS_POPUP | WS_VISIBLE | WINDOW_STYLE(6),
                300,
                300,
                600,
                240,
                None,
                None,
                None,
                None,
            )
            .unwrap();
            std::fs::write(&path, (hwnd.0 as usize).to_string()).unwrap();
            let start = Instant::now();
            while std::path::Path::new(&path).exists() && start.elapsed() < Duration::from_secs(15)
            {
                pump_messages();
                wait(20);
            }
            let _ = DestroyWindow(hwnd);
        }
    }

    #[test]
    fn cross_process_input_regions_and_visible_composition() {
        struct Child {
            process: std::process::Child,
            path: std::path::PathBuf,
        }
        impl Drop for Child {
            fn drop(&mut self) {
                let _ = std::fs::remove_file(&self.path);
                let _ = self.process.kill();
                let _ = self.process.wait();
            }
        }
        let path = std::env::temp_dir().join(format!("sirenuse-input-{}.txt", std::process::id()));
        let process = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "tests::input_backing_process", "--nocapture"])
            .env("SIRENUSE_INPUT_CHILD", &path)
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap();
        let child = Child { process, path };
        let start = Instant::now();
        let backing = loop {
            if let Ok(value) = std::fs::read_to_string(&child.path) {
                if let Ok(value) = value.parse::<usize>() {
                    break HWND(value as *mut _);
                }
            }
            assert!(
                start.elapsed() < Duration::from_secs(3),
                "backing process did not start"
            );
            std::thread::sleep(Duration::from_millis(10));
        };
        let mut island = Island::new().unwrap();
        let settings = Settings::default();
        island.configure(&settings, (300, 300, 600), 96).unwrap();
        let sample = sirenuse_core::lrc::parse_lrc(
            "[00:01]<00:01>I'll be loving you <00:05>that's what I want to do every single day and every night all year long\n[00:10]It seems you don't know",
            180000,
        );
        island.set_lyrics(Some(&sample), "loaded", &settings);
        let foreground = unsafe { GetForegroundWindow() };
        let point = |x, y| POINT { x, y };
        let hit = |x, y| unsafe { WindowFromPoint(point(x, y)) };
        let pixel = |x, y| unsafe {
            use windows::Win32::Graphics::Gdi::*;
            let dc = GetDC(None);
            let value = GetPixel(dc, x, y);
            ReleaseDC(None, dc);
            value
        };
        let baseline = pixel(600, 326);
        let margin = pixel(355, 480);
        for state in [
            IslandState::Hidden,
            IslandState::LyricsPill,
            IslandState::SongPeek,
            IslandState::ExpandedDrawer,
            IslandState::ThinLip,
        ] {
            let output = PolicyOutput {
                state,
                target_opacity: 1.,
                click_through: !matches!(state, IslandState::ExpandedDrawer | IslandState::ThinLip),
                next_timer_ms: None,
            };
            for _ in 0..100 {
                island.update(output, &settings, Duration::from_millis(33));
            }
            for _ in 0..2 {
                for _ in 0..100 {
                    island.update(output, &settings, Duration::from_millis(33));
                }
                island
                    .render(
                        &settings,
                        output,
                        &Track {
                            title: "Loving You".into(),
                            artist: "Michael Jackson".into(),
                            source_app: "spotify.exe".into(),
                            duration_ms: 180000,
                            ..Default::default()
                        },
                        PlaybackStatus::Paused,
                        4000,
                        0,
                        None,
                        None,
                        0.,
                    )
                    .unwrap();
            }
            pump_messages();
            unsafe {
                let _ = windows::Win32::Graphics::Dwm::DwmFlush();
            }
            std::thread::sleep(Duration::from_millis(60));
            match state {
                IslandState::Hidden => assert_eq!(hit(600, 326), backing),
                IslandState::LyricsPill | IslandState::SongPeek => {
                    if state == IslandState::LyricsPill {
                        assert!(
                            island.current.h > settings.appearance.pill_height as f32,
                            "wrapped paused lyrics must breathe taller: {:?}",
                            island.current.h
                        );
                    }
                    assert_eq!(hit(600, 326), backing, "pill must pass cross-process input");
                    assert_ne!(
                        pixel(600, 326),
                        baseline,
                        "DirectComposition pill must remain visible"
                    );
                }
                IslandState::ExpandedDrawer => {
                    assert_eq!(hit(600, 350), island.hwnd);
                    assert_eq!(hit(355, 480), backing);
                    assert_eq!(hit(371, 306), backing, "rounded corner must pass input");
                }
                IslandState::ThinLip => {
                    assert_eq!(hit(600, 301), island.hwnd);
                    assert_eq!(hit(600, 320), backing);
                }
            }
            assert_eq!(
                pixel(355, 480),
                margin,
                "transparent canvas must not show a black box"
            );
            if let Ok(directory) = std::env::var("SIRENUSE_CAPTURE") {
                if matches!(state, IslandState::LyricsPill | IslandState::ExpandedDrawer) {
                    let image = unsafe {
                        use windows::Win32::Graphics::Gdi::*;
                        let dc = GetDC(None);
                        let memory = CreateCompatibleDC(Some(dc));
                        let bitmap = CreateCompatibleBitmap(dc, 600, 240);
                        let old = SelectObject(memory, bitmap.into());
                        BitBlt(
                            memory,
                            0,
                            0,
                            600,
                            240,
                            Some(dc),
                            300,
                            300,
                            SRCCOPY | CAPTUREBLT,
                        )
                        .unwrap();
                        SelectObject(memory, old);
                        let mut info = BITMAPINFO::default();
                        info.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
                        info.bmiHeader.biWidth = 600;
                        info.bmiHeader.biHeight = -240;
                        info.bmiHeader.biPlanes = 1;
                        info.bmiHeader.biBitCount = 32;
                        let mut bytes = vec![0u8; 600 * 240 * 4];
                        assert_ne!(
                            GetDIBits(
                                memory,
                                bitmap,
                                0,
                                240,
                                Some(bytes.as_mut_ptr().cast()),
                                &mut info,
                                DIB_RGB_COLORS
                            ),
                            0
                        );
                        let _ = DeleteObject(bitmap.into());
                        let _ = DeleteDC(memory);
                        ReleaseDC(None, dc);
                        for pixel in bytes.chunks_exact_mut(4) {
                            pixel.swap(0, 2);
                            pixel[3] = 255;
                        }
                        image::RgbaImage::from_raw(600, 240, bytes).unwrap()
                    };
                    image
                        .save(std::path::Path::new(&directory).join(format!("fix-{state:?}.png")))
                        .unwrap();
                }
            }
            assert_eq!(
                unsafe { GetForegroundWindow() },
                foreground,
                "test must not steal focus"
            );
        }
    }

    #[test]
    fn native_composition_renders_states_and_hit_tests() {
        let mut island = Island::new().unwrap();
        let mut settings = Settings::default();
        island.configure(&settings, (0, 0, 1920), 96).unwrap();
        let track = Track {
            title: "Native composition test".into(),
            artist: "Sirenuse".into(),
            duration_ms: 180000,
            ..Default::default()
        };
        let mut encoded = std::io::Cursor::new(Vec::new());
        image::DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(
            32,
            32,
            image::Rgba([100, 60, 160, 255]),
        ))
        .write_to(&mut encoded, image::ImageFormat::Png)
        .unwrap();
        let canvas = (island.width, island.height);
        for backdrop in [
            BackdropMode::LiquidColorWave,
            BackdropMode::SpinningBlur,
            BackdropMode::StaticGradient,
            BackdropMode::SolidDark,
        ] {
            settings.appearance.backdrop = backdrop;
            for state in [
                IslandState::ThinLip,
                IslandState::LyricsPill,
                IslandState::SongPeek,
                IslandState::ExpandedDrawer,
                IslandState::Hidden,
            ] {
                let output = PolicyOutput {
                    state,
                    target_opacity: 1.,
                    click_through: !matches!(
                        state,
                        IslandState::ThinLip | IslandState::ExpandedDrawer
                    ),
                    next_timer_ms: None,
                };
                for _ in 0..100 {
                    island.update(output, &settings, Duration::from_millis(33));
                }
                island
                    .render(
                        &settings,
                        output,
                        &track,
                        PlaybackStatus::Playing,
                        45000,
                        -100,
                        None,
                        Some(encoded.get_ref()),
                        1.,
                    )
                    .unwrap();
                assert_eq!(canvas, (island.width, island.height));
                unsafe {
                    assert_eq!(
                        SendMessageW(island.hwnd, WM_MOUSEACTIVATE, None, None).0,
                        MA_NOACTIVATE as isize
                    );
                    let x = island.origin.0 + (island.current.x + island.current.w / 2.) as i32;
                    let y = island.origin.1 + (island.current.y + island.current.h / 2.) as i32;
                    let point = LPARAM(((y as u32 & 65535) << 16 | x as u32 & 65535) as isize);
                    assert_eq!(
                        SendMessageW(island.hwnd, WM_NCHITTEST, None, Some(point)).0,
                        if output.click_through {
                            HTTRANSPARENT as isize
                        } else {
                            HTCLIENT as isize
                        }
                    );
                    assert_eq!(
                        GetWindowLongPtrW(island.hwnd, GWL_EXSTYLE) as u32 & WS_EX_TRANSPARENT.0
                            != 0,
                        output.click_through
                    );
                }
            }
        }
        let mut native_lyrics = sirenuse_core::lrc::parse_lrc(
            "[00:04]<00:04>Hello <00:05>\u{4e16}\u{754c} <00:06>Ti\u{1ebf}ng Vi\u{1ec7}t \u{1f642} <00:08>a very long lyric phrase that should move comfortably across the viewport<00:12>\n[00:14]Next line",
            20000,
        );
        native_lyrics
            .lines
            .iter_mut()
            .for_each(|line| line.romanized = Some("Secondary lyric line".into()));
        let lyric_output = PolicyOutput {
            state: IslandState::LyricsPill,
            target_opacity: 1.,
            click_through: true,
            next_timer_ms: None,
        };
        for style in [
            WordAnimation::Fill,
            WordAnimation::Glow,
            WordAnimation::Pop,
            WordAnimation::Rise,
            WordAnimation::Karaoke,
            WordAnimation::Focus,
            WordAnimation::Bounce,
            WordAnimation::Wave,
            WordAnimation::Typewriter,
        ] {
            settings.typography.word_animation = style;
            settings.typography.second_line = sirenuse_core::settings::SecondLineMode::Romanization;
            settings.typography.text_color = TextColorMode::AlbumGradient;
            island.set_lyrics(Some(&native_lyrics), "loaded", &settings);
            for _ in 0..100 {
                island.update(lyric_output, &settings, Duration::from_millis(33));
            }
            for pos in [0, 4500, 5500, 7500, 10000, 14000] {
                island
                    .render(
                        &settings,
                        lyric_output,
                        &track,
                        PlaybackStatus::Playing,
                        pos,
                        0,
                        None,
                        None,
                        1.,
                    )
                    .unwrap();
            }
        }
        let output = PolicyOutput {
            state: IslandState::ExpandedDrawer,
            target_opacity: 1.,
            click_through: false,
            next_timer_ms: None,
        };
        for _ in 0..100 {
            island.update(output, &settings, Duration::from_millis(33));
        }
        let click = |x: f32, y: f32| LPARAM(((y as u32) << 16 | x as u32 & 65535) as isize);
        for (i, expected) in [
            Action::Previous,
            Action::PlayPause,
            Action::Next,
            Action::Fullscreen,
            Action::MiniPlayer,
            Action::Audio,
            Action::Fullscreen,
            Action::RefetchLyrics,
            Action::Settings,
        ]
        .into_iter()
        .enumerate()
        {
            let i = if i >= MORE { i + 1 } else { i };
            if i >= MENU_START {
                let (x, y, w, h, _) = BUTTONS[MORE];
                let point = click(island.current.x + x + w / 2., island.current.y + y + h / 2.);
                unsafe {
                    SendMessageW(island.hwnd, WM_LBUTTONDOWN, None, Some(point));
                    SendMessageW(island.hwnd, WM_LBUTTONUP, None, Some(point));
                }
                assert!(island.input.menu);
            }
            let (x, y, w, h, _) = BUTTONS[i];
            let point = click(island.current.x + x + w / 2., island.current.y + y + h / 2.);
            unsafe {
                SendMessageW(island.hwnd, WM_LBUTTONDOWN, None, Some(point));
                SendMessageW(island.hwnd, WM_LBUTTONUP, None, Some(point));
            }
            assert_eq!(island.actions(), vec![expected]);
        }
        unsafe {
            SendMessageW(
                island.hwnd,
                WM_LBUTTONDOWN,
                None,
                Some(click(
                    island.current.x + SCRUB_LEFT + SCRUB_WIDTH * 0.5,
                    island.current.y + SCRUB_Y + 2.,
                )),
            );
            assert!(island.scrubbing());
            assert!(
                island.input.frame_dirty,
                "paused scrub must invalidate frame"
            );
            island.input.frame_dirty = false;
            SendMessageW(
                island.hwnd,
                WM_MOUSEMOVE,
                None,
                Some(click(
                    island.current.x + SCRUB_LEFT + SCRUB_WIDTH * 0.75,
                    island.current.y + SCRUB_Y + 2.,
                )),
            );
            assert!(
                island.input.frame_dirty,
                "fraction change must invalidate frame"
            );
            assert_eq!(island.preview_position(180000, 0), 135000);
            SendMessageW(
                island.hwnd,
                WM_MOUSEMOVE,
                None,
                Some(click(
                    island.current.x + SCRUB_LEFT + SCRUB_WIDTH * 0.5,
                    island.current.y + SCRUB_Y + 2.,
                )),
            );
            assert_eq!(island.preview_position(180000, 0), 90000);
            SendMessageW(
                island.hwnd,
                WM_LBUTTONUP,
                None,
                Some(click(
                    island.current.x + SCRUB_LEFT + SCRUB_WIDTH,
                    island.current.y + SCRUB_Y + 2.,
                )),
            );
        }
        assert!(!island.scrubbing());
        assert_eq!(island.actions(), vec![Action::Seek(1.)]);
    }
}
