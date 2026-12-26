//! Native fixed-canvas composition island. All window and GPU objects stay on the UI thread.
pub mod lyrics;
mod render_controls;
use render_controls::foreground;
mod render_lyrics;
use sirenuse_core::{
    ipc::MediaSourceInfo,
    model::{Line, Lyrics, PlaybackStatus, Track},
    settings::{BackdropMode, Settings, TextAlign, TextColorMode, WordAnimation},
    smart_policy::{IslandState, PolicyOutput},
};
use sirenuse_win::audio::AudioState;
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
const COVER_INSET: f32 = 9.;

fn album_side(s: &Settings) -> f32 {
    (s.appearance.cover_art_size as f32).min(s.appearance.pill_height.max(48) as f32 - 16.)
}

pub fn target(state: IslandState, s: &Settings) -> Capsule {
    let canvas = s.appearance.pill_width.max(468) as f32 + 32.0;
    let (w, h, r) = match state {
        IslandState::Hidden => (0.0, 0.0, 0.0),
        IslandState::ThinLip => (120.0, 2.0, 1.0),
        IslandState::Cover => {
            let side = album_side(s) + 2. * COVER_INSET;
            (side, side, 8. + COVER_INSET)
        }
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
/// Clamp a placement center X so the given capsule (including any open right-side audio tab)
/// stays within `[min_left, max_right]` in physical pixels.
pub fn clamp_drawer_center(
    center_x: i32,
    capsule: Capsule,
    s: &Settings,
    scale: f32,
    min_left: i32,
    max_right: i32,
) -> i32 {
    let base_width = ((s.appearance.pill_width.max(468) + 32) as f32 * scale).ceil() as i32;
    let origin_x = center_x - base_width / 2;
    let left = origin_x + (capsule.x * scale).floor() as i32;
    let right = origin_x + ((capsule.x + capsule.w) * scale).ceil() as i32;
    let mut delta = 0;
    if right > max_right {
        delta -= right - max_right;
    }
    if left + delta < min_left {
        delta += min_left - (left + delta);
    }
    center_x + delta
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
    Sources,
    ToggleDock,
    SetVolume(f32),
    ToggleMute,
    SelectAudioOutput(usize),
    SelectMediaSource(usize),
    ClearPinnedSource,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum SidePanel {
    #[default]
    None,
    Audio,
    Sources,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum AudioHit {
    Mute,
    Slider,
    Output(usize),
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SourcesHit {
    Auto,
    Row(usize),
}
const DRAWER_W: f32 = 468.;
pub const AUDIO_TAB_W: f32 = 248.;
const AUDIO_VISIBLE_ROWS: usize = 4;
const AUDIO_ROW_H: f32 = 30.;
const AUDIO_ROW_GAP: f32 = 4.;
const SOURCES_VISIBLE_ROWS: usize = 4;
const SOURCES_ROW_H: f32 = 42.;
const SOURCES_ROW_GAP: f32 = 4.;
#[derive(Clone, Copy, Debug)]
struct SourcesTabLayout {
    divider_x: f32,
    left: f32,
    right: f32,
    header: D2D_RECT_F,
    auto_btn: D2D_RECT_F,
    list: D2D_RECT_F,
    footer: D2D_RECT_F,
}
impl SourcesTabLayout {
    fn compute(c: Capsule) -> Self {
        let divider_x = c.x + DRAWER_W;
        let left = divider_x + 14.;
        let right = divider_x + AUDIO_TAB_W - 14.;
        let w = (right - left).max(1.);
        let header = rect(left, 15., w, 20.);
        let auto_btn = rect(right - 44., 15., 44., 20.);
        let list_h = SOURCES_VISIBLE_ROWS as f32 * SOURCES_ROW_H
            + (SOURCES_VISIBLE_ROWS - 1) as f32 * SOURCES_ROW_GAP;
        let list = rect(left, 43., w, list_h);
        let footer = rect(left, 230., w, 18.);
        Self {
            divider_x,
            left,
            right,
            header,
            auto_btn,
            list,
            footer,
        }
    }
    fn row(&self, visible_idx: usize, scrollable: bool) -> D2D_RECT_F {
        let top = self.list.top + visible_idx as f32 * (SOURCES_ROW_H + SOURCES_ROW_GAP);
        let right = if scrollable {
            self.list.right - 8.
        } else {
            self.list.right
        };
        rect(
            self.list.left,
            top,
            (right - self.list.left).max(1.),
            SOURCES_ROW_H,
        )
    }
    fn hit_test(
        &self,
        c: Capsule,
        x: f32,
        y: f32,
        source_count: usize,
        scroll: usize,
    ) -> Option<SourcesHit> {
        if c.w < DRAWER_W + 40. || x < self.divider_x || x > c.x + c.w {
            return None;
        }
        if rect_contains(self.auto_btn, x, y) {
            return Some(SourcesHit::Auto);
        }
        if source_count > 0 && rect_contains(self.list, x, y) {
            let scrollable = source_count > SOURCES_VISIBLE_ROWS;
            for i in 0..SOURCES_VISIBLE_ROWS {
                let idx = scroll + i;
                if idx >= source_count {
                    break;
                }
                if rect_contains(self.row(i, scrollable), x, y) {
                    return Some(SourcesHit::Row(idx));
                }
            }
        }
        None
    }
}
#[derive(Clone, Copy, Debug)]
struct AudioTabLayout {
    divider_x: f32,
    left: f32,
    right: f32,
    vol_header: D2D_RECT_F,
    mute_btn: D2D_RECT_F,
    slider_hit: D2D_RECT_F,
    slider_track: D2D_RECT_F,
    h_divider_y: f32,
    out_header: D2D_RECT_F,
    out_list: D2D_RECT_F,
}
fn rect_contains(r: D2D_RECT_F, x: f32, y: f32) -> bool {
    x >= r.left && x <= r.right && y >= r.top && y <= r.bottom
}
impl AudioTabLayout {
    fn compute(c: Capsule) -> Self {
        let divider_x = c.x + DRAWER_W;
        let left = divider_x + 14.;
        let right = divider_x + AUDIO_TAB_W - 14.;
        let w = (right - left).max(1.);
        let vol_header = rect(left, 16., w, 18.);
        let mute_btn = rect(left, 39., 28., 28.);
        let track_left = left + 38.;
        let track_right = right - 4.;
        let track_cy = 53.;
        let slider_hit = rect(track_left - 6., 36., (track_right - track_left) + 12., 34.);
        let slider_track = rect(track_left, track_cy - 2., (track_right - track_left).max(1.), 4.);
        let h_divider_y = 78.;
        let out_header = rect(left, 86., w, 18.);
        let list_h = AUDIO_VISIBLE_ROWS as f32 * AUDIO_ROW_H
            + (AUDIO_VISIBLE_ROWS - 1) as f32 * AUDIO_ROW_GAP;
        let out_list = rect(left, 108., w, list_h);
        Self {
            divider_x,
            left,
            right,
            vol_header,
            mute_btn,
            slider_hit,
            slider_track,
            h_divider_y,
            out_header,
            out_list,
        }
    }
    fn output_row(&self, visible_idx: usize, scrollable: bool) -> D2D_RECT_F {
        let top = self.out_list.top + visible_idx as f32 * (AUDIO_ROW_H + AUDIO_ROW_GAP);
        let right = if scrollable {
            self.out_list.right - 8.
        } else {
            self.out_list.right
        };
        rect(self.out_list.left, top, (right - self.out_list.left).max(1.), AUDIO_ROW_H)
    }
    fn slider_value(&self, x: f32) -> f32 {
        let span = (self.slider_track.right - self.slider_track.left).max(1.);
        ((x - self.slider_track.left) / span).clamp(0., 1.)
    }
    fn hit_test(
        &self,
        c: Capsule,
        x: f32,
        y: f32,
        volume_available: bool,
        output_count: usize,
        scroll: usize,
    ) -> Option<AudioHit> {
        if c.w < DRAWER_W + 40. || x < self.divider_x || x > c.x + c.w {
            return None;
        }
        if volume_available {
            if rect_contains(self.mute_btn, x, y) {
                return Some(AudioHit::Mute);
            }
            if rect_contains(self.slider_hit, x, y) {
                return Some(AudioHit::Slider);
            }
        }
        if output_count > 0 && rect_contains(self.out_list, x, y) {
            let scrollable = output_count > AUDIO_VISIBLE_ROWS;
            for i in 0..AUDIO_VISIBLE_ROWS {
                let idx = scroll + i;
                if idx >= output_count {
                    break;
                }
                if rect_contains(self.output_row(i, scrollable), x, y) {
                    return Some(AudioHit::Output(idx));
                }
            }
        }
        None
    }
}
#[derive(Default)]
struct Input {
    capsule: Capsule,
    click_through: bool,
    drawer: bool,
    attached: bool,
    menu: bool,
    side_panel: SidePanel,
    show_cover_art: bool,
    source_pill_w: f32,
    audio_hover: Option<AudioHit>,
    audio_pressed: Option<AudioHit>,
    sources_hover: Option<SourcesHit>,
    sources_pressed: Option<SourcesHit>,
    sources_scroll: usize,
    sources_count: usize,
    volume_dragging: bool,
    audio_scroll: usize,
    audio_volume_available: bool,
    audio_output_count: usize,
    audio_level: f32,
    scale: f32,
    hover: Option<usize>,
    pressed: Option<usize>,
    scrubbing: bool,
    idle_drag: bool,
    moving: Option<(i32, i32)>,
    move_mode: bool,
    cover: bool,
    cover_press: Option<(i32, i32)>,
    released_drag: Option<((i32, i32), (i32, i32))>,
    scrub_fraction: f32,
    display_changed: bool,
    frame_dirty: bool,
    idle: bool,
    activity: Option<Instant>,
    actions: VecDeque<Action>,
}
const MORE: usize = 3;
const SPEAKER: usize = 6;
const SOURCES_TRIGGER: usize = 7;
const MENU_START: usize = 8;
const MENU_SOURCES: usize = 9;
const BUTTONS: [(f32, f32, f32, f32, &str); 13] = [
    (150., 204., 44., 40., "Previous"),
    (212., 204., 44., 40., "Play"),
    (274., 204., 44., 40., "Next"),
    (410., 14., 40., 40., "More"),
    (368., 14., 40., 40., "Fullscreen"),
    (326., 14., 40., 40., "Mini player"),
    (284., 14., 40., 40., "Audio"),
    (150., 22., 126., 24., "Sources"),
    (274., 56., 174., 32., "Audio devices & volume"),
    (274., 88., 174., 32., "Media sources"),
    (274., 120., 174., 32., "Detach pill"),
    (274., 152., 174., 32., "Refresh lyrics"),
    (274., 184., 174., 32., "Settings"),
];
const SOURCE_PILL_MAX_W: f32 = 126.;
const SOURCE_PILL_MIN_W: f32 = 62.;

fn source_pill_width_from_text(text_w: f32, has_count: bool) -> f32 {
    (19. + text_w.ceil() + if has_count { 40. } else { 20. })
        .clamp(SOURCE_PILL_MIN_W, SOURCE_PILL_MAX_W)
}

fn estimate_source_pill_width(sources: &[MediaSourceInfo]) -> f32 {
    let active_src = sources.iter().find(|src| src.active).or_else(|| sources.first());
    let label = active_src.map_or("No source", |src| src.display_name.as_str());
    source_pill_width_from_text(label.chars().count() as f32 * 6.2, sources.len() > 1)
}

fn button_rect_with_pill(index: usize, show_cover_art: bool, source_pill_w: f32) -> (f32, f32, f32, f32) {
    if index == SOURCES_TRIGGER {
        if show_cover_art {
            (150., 22., source_pill_w.clamp(SOURCE_PILL_MIN_W, SOURCE_PILL_MAX_W), 24.)
        } else {
            (242., 14., 40., 40.)
        }
    } else {
        let (x, y, w, h, _) = BUTTONS[index];
        (x, y, w, h)
    }
}

#[cfg(test)]
fn button_rect(index: usize, show_cover_art: bool) -> (f32, f32, f32, f32) {
    button_rect_with_pill(index, show_cover_art, SOURCE_PILL_MAX_W)
}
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
#[cfg(test)]
fn button(c: Capsule, x: f32, y: f32, menu: bool) -> Option<usize> {
    button_with_cover(c, x, y, menu, true)
}
#[cfg(test)]
fn button_with_cover(c: Capsule, x: f32, y: f32, menu: bool, show_cover_art: bool) -> Option<usize> {
    button_with_cover_and_pill(c, x, y, menu, show_cover_art, SOURCE_PILL_MAX_W)
}
fn button_with_cover_and_pill(
    c: Capsule,
    x: f32,
    y: f32,
    menu: bool,
    show_cover_art: bool,
    source_pill_w: f32,
) -> Option<usize> {
    (0..BUTTONS.len()).rev().find(|&i| {
        let (bx, by, w, h) = button_rect_with_pill(i, show_cover_art, source_pill_w);
        (if menu {
            i >= MENU_START || i == MORE
        } else {
            i < MENU_START
        }) && x >= c.x + bx
            && x < c.x + bx + w
            && y >= by
            && y < by + h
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
        let before = (
            st.hover,
            st.pressed,
            st.scrubbing,
            st.scrub_fraction,
            st.audio_hover,
            st.audio_pressed,
            st.sources_hover,
            st.sources_pressed,
            st.sources_scroll,
            st.volume_dragging,
            st.audio_scroll,
            st.side_panel,
        );
        let xy = || {
            (
                (lp.0 as u16 as i16 as f32) / st.scale,
                ((lp.0 >> 16) as u16 as i16 as f32) / st.scale - st.capsule.y,
            )
        };
        let audio_layout = || AudioTabLayout::compute(st.capsule);
        let sources_layout = || SourcesTabLayout::compute(st.capsule);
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
            WM_LBUTTONDBLCLK if st.cover => {
                st.actions.push_back(Action::Toggle);
                return LRESULT(0);
            }
            WM_LBUTTONDOWN if st.cover => {
                let mut pt = POINT::default();
                if GetCursorPos(&mut pt).is_ok() {
                    st.cover_press = Some((pt.x, pt.y));
                    SetCapture(hwnd);
                }
                return LRESULT(0);
            }
            WM_MOUSEMOVE if st.cover_press.is_some() => {
                let start = st.cover_press.unwrap();
                let mut pt = POINT::default();
                if GetCursorPos(&mut pt).is_ok()
                    && ((pt.x - start.0).abs() >= GetSystemMetrics(SM_CXDRAG)
                        || (pt.y - start.1).abs() >= GetSystemMetrics(SM_CYDRAG))
                {
                    st.moving = Some(start);
                }
                return LRESULT(0);
            }
            WM_LBUTTONDOWN | WM_LBUTTONDBLCLK if st.move_mode => {
                let mut pt = POINT::default();
                if GetCursorPos(&mut pt).is_ok() {
                    st.moving = Some((pt.x, pt.y));
                    SetCapture(hwnd);
                }
                return LRESULT(0);
            }
            WM_LBUTTONUP if st.moving.is_some() || st.cover_press.is_some() => {
                let mut pt = POINT::default();
                if let Some(start) = st.moving && GetCursorPos(&mut pt).is_ok() {
                    st.released_drag = Some((start, (pt.x, pt.y)));
                }
                st.cover_press = None;
                st.moving = None;
                let _ = ReleaseCapture();
                return LRESULT(0);
            }
            WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
                let (x, y) = xy();
                if !st.drawer {
                    st.actions.push_back(Action::Toggle)
                } else if st.side_panel == SidePanel::Audio && !st.menu && !st.idle {
                    let layout = audio_layout();
                    if let Some(hit) = layout.hit_test(
                        st.capsule,
                        x,
                        y,
                        st.audio_volume_available,
                        st.audio_output_count,
                        st.audio_scroll,
                    ) {
                        match hit {
                            AudioHit::Slider => {
                                st.volume_dragging = true;
                                st.audio_hover = Some(AudioHit::Slider);
                                let val = layout.slider_value(x);
                                st.audio_level = val;
                                st.actions.push_back(Action::SetVolume(val));
                            }
                            AudioHit::Mute | AudioHit::Output(_) => {
                                st.audio_pressed = Some(hit);
                            }
                        }
                        st.frame_dirty = true;
                        SetCapture(hwnd);
                    } else if (SCRUB_Y - 5. ..SCRUB_Y + 7.).contains(&y)
                        && x >= st.capsule.x + SCRUB_LEFT
                        && x <= st.capsule.x + SCRUB_LEFT + SCRUB_WIDTH
                    {
                        st.scrubbing = true;
                        st.idle_drag = false;
                        st.hover = Some(BUTTONS.len());
                        st.scrub_fraction = scrub_fraction(x, st.capsule, false);
                        SetCapture(hwnd);
                    } else {
                        st.pressed = button_with_cover_and_pill(st.capsule, x, y, st.menu, st.show_cover_art, st.source_pill_w);
                        SetCapture(hwnd);
                    }
                } else if st.side_panel == SidePanel::Sources && !st.menu && !st.idle {
                    let layout = sources_layout();
                    if let Some(hit) =
                        layout.hit_test(st.capsule, x, y, st.sources_count, st.sources_scroll)
                    {
                        st.sources_pressed = Some(hit);
                        st.frame_dirty = true;
                        SetCapture(hwnd);
                    } else if (SCRUB_Y - 5. ..SCRUB_Y + 7.).contains(&y)
                        && x >= st.capsule.x + SCRUB_LEFT
                        && x <= st.capsule.x + SCRUB_LEFT + SCRUB_WIDTH
                    {
                        st.scrubbing = true;
                        st.idle_drag = false;
                        st.hover = Some(BUTTONS.len());
                        st.scrub_fraction = scrub_fraction(x, st.capsule, false);
                        SetCapture(hwnd);
                    } else {
                        st.pressed = button_with_cover_and_pill(st.capsule, x, y, st.menu, st.show_cover_art, st.source_pill_w);
                        SetCapture(hwnd);
                    }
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
                        button_with_cover_and_pill(st.capsule, x, y, st.menu, st.show_cover_art, st.source_pill_w)
                    };
                    SetCapture(hwnd);
                }
            }
            WM_MOUSEMOVE => {
                let (x, y) = xy();
                if st.volume_dragging {
                    let val = audio_layout().slider_value(x);
                    if (val - st.audio_level).abs() > 0.001 {
                        st.audio_level = val;
                        st.actions.push_back(Action::SetVolume(val));
                        st.frame_dirty = true;
                    }
                    st.audio_hover = Some(AudioHit::Slider);
                } else {
                    st.hover = button_with_cover_and_pill(st.capsule, x, y, st.menu, st.show_cover_art, st.source_pill_w).or_else(|| {
                        (!st.menu
                            && (SCRUB_Y - 5. ..SCRUB_Y + 7.).contains(&y)
                            && x >= st.capsule.x + SCRUB_LEFT
                            && x <= st.capsule.x + SCRUB_LEFT + SCRUB_WIDTH)
                            .then_some(BUTTONS.len())
                    });
                    st.audio_hover =
                        if st.drawer && st.side_panel == SidePanel::Audio && !st.menu && !st.idle {
                            audio_layout().hit_test(
                                st.capsule,
                                x,
                                y,
                                st.audio_volume_available,
                                st.audio_output_count,
                                st.audio_scroll,
                            )
                        } else {
                            None
                        };
                    st.sources_hover = if st.drawer
                        && st.side_panel == SidePanel::Sources
                        && !st.menu
                        && !st.idle
                    {
                        sources_layout().hit_test(
                            st.capsule,
                            x,
                            y,
                            st.sources_count,
                            st.sources_scroll,
                        )
                    } else {
                        None
                    };
                    if st.scrubbing {
                        st.scrub_fraction = scrub_fraction(x, st.capsule, st.idle_drag);
                    }
                }
            }
            WM_LBUTTONUP => {
                let (x, y) = xy();
                if st.volume_dragging {
                    let layout = audio_layout();
                    let val = layout.slider_value(x);
                    st.audio_level = val;
                    st.actions.push_back(Action::SetVolume(val));
                    st.volume_dragging = false;
                    st.audio_hover = layout.hit_test(
                        st.capsule,
                        x,
                        y,
                        st.audio_volume_available,
                        st.audio_output_count,
                        st.audio_scroll,
                    );
                    st.frame_dirty = true;
                } else if let Some(pressed_audio) = st.audio_pressed.take() {
                    let hit = audio_layout().hit_test(
                        st.capsule,
                        x,
                        y,
                        st.audio_volume_available,
                        st.audio_output_count,
                        st.audio_scroll,
                    );
                    if hit == Some(pressed_audio) {
                        match pressed_audio {
                            AudioHit::Mute => st.actions.push_back(Action::ToggleMute),
                            AudioHit::Output(idx) => {
                                st.actions.push_back(Action::SelectAudioOutput(idx))
                            }
                            AudioHit::Slider => {}
                        }
                        st.frame_dirty = true;
                    }
                } else if let Some(pressed_source) = st.sources_pressed.take() {
                    let hit = sources_layout().hit_test(
                        st.capsule,
                        x,
                        y,
                        st.sources_count,
                        st.sources_scroll,
                    );
                    if hit == Some(pressed_source) {
                        match pressed_source {
                            SourcesHit::Auto => st.actions.push_back(Action::ClearPinnedSource),
                            SourcesHit::Row(idx) => {
                                st.actions.push_back(Action::SelectMediaSource(idx))
                            }
                        }
                        st.frame_dirty = true;
                    }
                } else if st.scrubbing {
                    st.actions
                        .push_back(Action::Seek(scrub_fraction(x, st.capsule, st.idle_drag)));
                    st.scrubbing = false;
                } else if st.pressed == button_with_cover_and_pill(st.capsule, x, y, st.menu, st.show_cover_art, st.source_pill_w) {
                    let selected = st.pressed;
                    st.menu = selected == Some(MORE) && !st.menu;
                    if matches!(selected, Some(SPEAKER) | Some(MENU_START)) {
                        st.side_panel = if st.side_panel == SidePanel::Audio {
                            SidePanel::None
                        } else {
                            SidePanel::Audio
                        };
                    } else if matches!(selected, Some(SOURCES_TRIGGER) | Some(MENU_SOURCES)) {
                        st.side_panel = if st.side_panel == SidePanel::Sources {
                            SidePanel::None
                        } else {
                            SidePanel::Sources
                        };
                    }
                    if let Some(action) = match selected {
                        Some(0) => Some(Action::Previous),
                        Some(1) => Some(Action::PlayPause),
                        Some(2) => Some(Action::Next),
                        Some(4) => Some(Action::Fullscreen),
                        Some(5) => Some(Action::MiniPlayer),
                        Some(SPEAKER) | Some(MENU_START) => Some(Action::Audio),
                        Some(SOURCES_TRIGGER) | Some(MENU_SOURCES) => Some(Action::Sources),
                        Some(10) => Some(Action::ToggleDock),
                        Some(11) => Some(Action::RefetchLyrics),
                        Some(12) => Some(Action::Settings),
                        _ => None,
                    } {
                        st.actions.push_back(action);
                    }
                    st.frame_dirty = true;
                }
                st.pressed = None;
                let _ = ReleaseCapture();
            }
            WM_MOUSEWHEEL => {
                if st.drawer && st.side_panel != SidePanel::None && !st.menu && !st.idle {
                    let mut pt = POINT {
                        x: lp.0 as u16 as i16 as i32,
                        y: (lp.0 >> 16) as u16 as i16 as i32,
                    };
                    let _ = windows::Win32::Graphics::Gdi::ScreenToClient(hwnd, &mut pt);
                    let x = pt.x as f32 / st.scale;
                    let y = pt.y as f32 / st.scale - st.capsule.y;
                    let delta = (wp.0 >> 16) as i16;
                    if st.side_panel == SidePanel::Audio {
                        let layout = audio_layout();
                        if x >= layout.divider_x && x <= st.capsule.x + st.capsule.w {
                            let max_scroll = st.audio_output_count.saturating_sub(AUDIO_VISIBLE_ROWS);
                            if max_scroll > 0 && rect_contains(layout.out_list, x, y) {
                                st.audio_scroll = if delta > 0 {
                                    st.audio_scroll.saturating_sub(1)
                                } else {
                                    (st.audio_scroll + 1).min(max_scroll)
                                };
                                st.frame_dirty = true;
                            } else if st.audio_volume_available {
                                let step = if delta > 0 { 0.05 } else { -0.05 };
                                st.audio_level = (st.audio_level + step).clamp(0., 1.);
                                st.actions.push_back(Action::SetVolume(st.audio_level));
                                st.frame_dirty = true;
                            }
                        }
                    } else if st.side_panel == SidePanel::Sources {
                        let layout = sources_layout();
                        let max_scroll = st.sources_count.saturating_sub(SOURCES_VISIBLE_ROWS);
                        if max_scroll > 0 && rect_contains(layout.list, x, y) {
                            st.sources_scroll = if delta > 0 {
                                st.sources_scroll.saturating_sub(1)
                            } else {
                                (st.sources_scroll + 1).min(max_scroll)
                            };
                            st.frame_dirty = true;
                        }
                    }
                }
            }
            WM_CAPTURECHANGED => {
                st.cover_press = None;
                st.moving = None;
                st.scrubbing = false;
                st.volume_dragging = false;
                st.pressed = None;
                st.audio_pressed = None;
                st.sources_pressed = None;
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
        st.frame_dirty |= before
            != (
                st.hover,
                st.pressed,
                st.scrubbing,
                st.scrub_fraction,
                st.audio_hover,
                st.audio_pressed,
                st.sources_hover,
                st.sources_pressed,
                st.sources_scroll,
                st.volume_dragging,
                st.audio_scroll,
                st.side_panel,
            );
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
    base_width: u32,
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
    audio: AudioState,
    media_sources: Vec<MediaSourceInfo>,
    pinned_source: Option<String>,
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
                style: CS_DBLCLKS,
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
            input.show_cover_art = true;
            input.source_pill_w = estimate_source_pill_width(&[]);
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, (&mut *input as *mut Input) as isize);
            Ok(Self {
                hwnd,
                input,
                gpu: None,
                base_width: 0,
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
                audio: AudioState::default(),
                media_sources: Vec::new(),
                pinned_source: None,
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
            let base_width = ((s.appearance.pill_width.max(468) + 32) as f32 * scale).ceil() as u32;
            let width =
                ((s.appearance.pill_width.max(468) as f32 + 32. + AUDIO_TAB_W) * scale).ceil()
                    as u32;
            let height = (284. * scale).ceil() as u32;
            let origin = (bounds.0 + (bounds.2 - base_width as i32) / 2, bounds.1);
            let geometry_changed = self.base_width != base_width
                || self.width != width
                || self.height != height
                || self.scale != scale
                || self.input.display_changed;
            if geometry_changed {
                self.gpu = None;
                self.base_width = base_width;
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
    pub fn current_capsule(&self) -> Capsule {
        self.current
    }
    pub fn drawer_bounds(&self, s: &Settings) -> Capsule {
        let mut c = target(IslandState::ExpandedDrawer, s);
        if self.input.side_panel != SidePanel::None {
            c.w += AUDIO_TAB_W;
        }
        c
    }
    /// Expanded drawer hover hitbox covering the base drawer, side wing, and any active transition.
    pub fn drawer_hover_bounds(&self, s: &Settings) -> Capsule {
        let mut c = self.drawer_bounds(s);
        if self.current.w > c.w {
            let right = (c.x + c.w).max(self.current.x + self.current.w);
            let left = c.x.min(self.current.x);
            c.x = left;
            c.w = right - left;
        }
        c
    }
    pub fn audio_open(&self) -> bool {
        self.input.side_panel == SidePanel::Audio
    }
    pub fn sources_open(&self) -> bool {
        self.input.side_panel == SidePanel::Sources
    }
    pub fn set_audio_open(&mut self, open: bool) {
        let next = if open && self.input.drawer {
            SidePanel::Audio
        } else if self.input.side_panel == SidePanel::Audio {
            SidePanel::None
        } else {
            self.input.side_panel
        };
        if self.input.side_panel != next {
            self.input.side_panel = next;
            if next != SidePanel::Audio {
                self.input.audio_hover = None;
                self.input.audio_pressed = None;
                self.input.volume_dragging = false;
                self.input.audio_scroll = 0;
            }
            self.dirty = true;
        }
    }
    pub fn set_media_sources(&mut self, sources: Vec<MediaSourceInfo>, pinned: Option<String>) {
        let max_scroll = sources.len().saturating_sub(SOURCES_VISIBLE_ROWS);
        self.input.sources_scroll = self.input.sources_scroll.min(max_scroll);
        self.input.sources_count = sources.len();
        self.input.source_pill_w = estimate_source_pill_width(&sources);
        if self.media_sources != sources || self.pinned_source != pinned {
            self.media_sources = sources;
            self.pinned_source = pinned;
            self.dirty = true;
        }
    }
    pub fn set_audio_state(&mut self, state: AudioState) {
        let max_scroll = state.outputs.len().saturating_sub(AUDIO_VISIBLE_ROWS);
        self.input.audio_scroll = self.input.audio_scroll.min(max_scroll);
        self.input.audio_volume_available = state.volume_available;
        self.input.audio_output_count = state.outputs.len();
        if !self.input.volume_dragging {
            self.input.audio_level = state.level;
        }
        if self.audio != state {
            self.audio = state;
            self.dirty = true;
        }
    }
    pub fn dock_feedback(&mut self) {
        self.current.w *= 0.92;
        self.current.x = (self.base_width as f32 / self.scale - self.current.w) * 0.5;
        self.current.y += 5.;
        self.dirty = true;
    }
    pub fn released_drag(&mut self) -> Option<((i32, i32), (i32, i32))> {
        self.input.released_drag.take()
    }
    pub fn move_mode(&mut self, active: bool) -> Option<(i32, i32)> {
        self.input.move_mode = active || self.input.moving.is_some();
        self.input.moving
    }
    pub fn scrubbing(&self) -> bool {
        self.input.scrubbing || self.input.volume_dragging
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
            self.input.show_cover_art = s.appearance.show_cover_art;
            if p.state == IslandState::ExpandedDrawer && self.input.side_panel != SidePanel::None {
                t.w += AUDIO_TAB_W;
            }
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
                && ((pt.x - self.origin.0) as f32 - self.base_width as f32 / 2.).abs()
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
            self.input.cover = p.state == IslandState::Cover;
            self.input.attached = !self.input.cover && s.appearance.attached && !s.behavior.floating;
            if !self.input.drawer {
                self.input.menu = false;
                if self.input.side_panel != SidePanel::None || self.input.volume_dragging {
                    self.input.side_panel = SidePanel::None;
                    self.input.audio_hover = None;
                    self.input.audio_pressed = None;
                    self.input.sources_hover = None;
                    self.input.sources_pressed = None;
                    self.input.volume_dragging = false;
                    self.input.audio_scroll = 0;
                    self.input.sources_scroll = 0;
                    self.dirty = true;
                }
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
                        CreateRoundRectRgn(left - 2, top - 2, right + 2, bottom + 2, rx + 4, ry + 4)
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
        let audio_hover = (self.input.audio_hover, self.input.audio_pressed);
        let sources_hover = (self.input.sources_hover, self.input.sources_pressed);
        let gpu = self.gpu.as_mut().unwrap();
        gpu.idle = self.input.idle;
        gpu.menu = self.input.menu;
        gpu.side_panel = self.input.side_panel;
        if gpu.side_panel != SidePanel::None {
            gpu.last_side_panel = gpu.side_panel;
        }
        gpu.volume_dragging = self.input.volume_dragging;
        gpu.audio_scroll = self.input.audio_scroll;
        gpu.sources_scroll = self.input.sources_scroll;
        gpu.dwell = self.dwell;
        gpu.indicators = self.indicators;
        let source_pill_w = gpu.measure_source_pill_width(&self.media_sources);
        self.input.source_pill_w = source_pill_w;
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
                audio_hover,
                &self.audio,
                sources_hover,
                &self.media_sources,
                self.pinned_source.as_deref(),
                source_pill_w,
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
    formats: RefCell<Vec<(u32, IDWriteTextFormat)>>,
    track_key: sirenuse_core::model::TrackKey,
    track_entered: Instant,
    active_line: Option<usize>,
    line_entered: Instant,
    layouts: RefCell<Vec<CachedLayout>>,
    desired_pill: Option<Capsule>,
    indicators: Indicators,
    menu: bool,
    side_panel: SidePanel,
    last_side_panel: SidePanel,
    volume_dragging: bool,
    audio_scroll: usize,
    sources_scroll: usize,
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
                side_panel: SidePanel::None,
                last_side_panel: SidePanel::None,
                volume_dragging: false,
                audio_scroll: 0,
                sources_scroll: 0,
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
    fn text_trailing(
        &self,
        text: &str,
        r: D2D_RECT_F,
        size: f32,
        tint: D2D1_COLOR_F,
        s: &Settings,
    ) -> Result<()> {
        self.text_styled(text, r, size, tint, s, DWRITE_TEXT_ALIGNMENT_TRAILING)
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
        self.text_styled(
            text,
            r,
            size,
            self.warm_color(if muted { 0.58 } else { 0.96 }),
            s,
            if centered {
                DWRITE_TEXT_ALIGNMENT_CENTER
            } else {
                DWRITE_TEXT_ALIGNMENT_LEADING
            },
        )
    }
    fn text_styled(
        &self,
        text: &str,
        r: D2D_RECT_F,
        size: f32,
        tint: D2D1_COLOR_F,
        _s: &Settings,
        alignment: DWRITE_TEXT_ALIGNMENT,
    ) -> Result<()> {
        unsafe {
            let cached = self
                .formats
                .borrow()
                .iter()
                .find(|(bits, _)| *bits == size.to_bits())
                .map(|(_, format)| format.clone());
            let format = if let Some(format) = cached {
                format
            } else {
                let format = self.write.CreateTextFormat(
                    w!("Segoe UI"),
                    None,
                    DWRITE_FONT_WEIGHT_SEMI_BOLD,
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
                formats.push((size.to_bits(), format.clone()));
                format
            };
            format.SetTextAlignment(alignment)?;
            format.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
            let brush = self.context.CreateSolidColorBrush(&tint, None)?;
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
        audio_hover: (Option<AudioHit>, Option<AudioHit>),
        audio_state: &AudioState,
        sources_hover: (Option<SourcesHit>, Option<SourcesHit>),
        media_sources: &[MediaSourceInfo],
        pinned_source: Option<&str>,
        source_pill_w: f32,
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
                        .resize_exact(384, 384, image::imageops::FilterType::Lanczos3)
                        .to_rgba8();
                    let mut bgra = rgba.into_raw();
                    for p in bgra.chunks_exact_mut(4) {
                        let a = p[3] as u16;
                        let r = p[0];
                        p[0] = (p[2] as u16 * a / 255) as u8;
                        p[1] = (p[1] as u16 * a / 255) as u8;
                        p[2] = (r as u16 * a / 255) as u8;
                    }
                    self.art = Some(bitmap(&rt, 384, 384, Some(&bgra))?);
                    // Feather once in premultiplied space. The poster has its own cached texture.
                    for (i, p) in bgra.chunks_exact_mut(4).enumerate() {
                        let x = (i % 384) as f32 * (224. / 384.);
                        let y = (i / 384) as f32 * (224. / 384.);
                        let smooth = |f: f32| {
                            let t = f.clamp(0., 1.);
                            t * t * (3. - 2. * t)
                        };
                        let a = smooth((145. - x) / 51.) * (1. - 0.78 * smooth((y - 64.) / 90.));
                        for channel in p {
                            *channel = (*channel as f32 * a).round() as u8;
                        }
                    }
                    self.poster_art = Some(bitmap(&rt, 384, 384, Some(&bgra))?);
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
                let geometry: ID2D1Geometry = if p.state != IslandState::Cover && s.appearance.attached && !s.behavior.floating {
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
                // Artwork must share the antialiased silhouette, including during expansion.
                if s.appearance.show_cover_art && c.h > 140. {
                    self.poster(&rt, c, ((c.h - 140.) / 70.).clamp(0., 1.))?;
                }
                rt.PopLayer();
                self.rim.SetStartPoint(Vector2 { X: c.x, Y: 0. });
                self.rim.SetEndPoint(Vector2 { X: c.x, Y: c.h });
                if p.state == IslandState::Cover || !s.appearance.attached || s.behavior.floating {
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
                let wrapping = p.state == IslandState::Cover;
                if wrapping && c.h <= 140. {
                    self.content = IslandState::Cover;
                }
                let drawer = self.content == IslandState::ExpandedDrawer;
                let side = album_side(s);
                let compact = ((120. - c.w) / (120. - side - 2. * COVER_INSET)).clamp(0., 1.);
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
                        self.header(
                            &rt,
                            &track.title,
                            rect(c.x + 20., 113., 108., 24.),
                            14.,
                            false,
                            s,
                        )?;
                        self.header(
                            &rt,
                            &track.artist,
                            rect(c.x + 20., 137., 108., 18.),
                            11.,
                            true,
                            s,
                        )?;
                        150.
                    } else {
                        self.header(
                            &rt,
                            &track.title,
                            rect(c.x + 18., 10., 218., 24.),
                            14.,
                            false,
                            s,
                        )?;
                        self.header(
                            &rt,
                            &track.artist,
                            rect(c.x + 18., 32., 218., 18.),
                            11.,
                            true,
                            s,
                        )?;
                        18.
                    };
                    self.dots(
                        &rt,
                        c.x + if s.appearance.show_cover_art { 280. } else { 236. },
                        34.,
                    );
                    let mut shown = false;
                    if let Some(lyrics) = lyrics {
                        let mut preview = s.clone();
                        preview.typography.line_spacing = 0.90;
                        preview.typography.single_line = false;
                        preview.typography.bg_vocals = false;
                        let left = if left > 100. { 150. } else { left };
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
                    self.controls(&rt, c, hover, playing, audio_state)?;
                    self.source_trigger(&rt, c, s, hover, media_sources, pinned_source, source_pill_w)?;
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
                    if c.w > DRAWER_W + 4. {
                        let tab_alpha = ((c.w - DRAWER_W - 8.) / 140.).clamp(0., 1.);
                        let panel = if self.side_panel != SidePanel::None {
                            self.side_panel
                        } else {
                            self.last_side_panel
                        };
                        match panel {
                            SidePanel::Sources => self.sources_tab(
                                &rt,
                                c,
                                s,
                                tab_alpha,
                                media_sources,
                                pinned_source,
                                sources_hover,
                            )?,
                            SidePanel::Audio | SidePanel::None => {
                                self.audio_tab(&rt, c, s, tab_alpha, audio_state, audio_hover)?
                            }
                        }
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
                    let cover_size = album_side(s);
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
                    if s.appearance.show_cover_art && !wrapping && (!s.behavior.floating || c.w >= 120.) {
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
                // Slide the existing artwork inward as the shell closes around it.
                let unfolding = s.behavior.floating && c.w >= side + 2. * COVER_INSET && (p.state == IslandState::ExpandedDrawer && self.art.is_some()
                    || compact > 0. && matches!(p.state, IslandState::LyricsPill | IslandState::SongPeek));
                if (wrapping || unfolding) && c.h > 10. && c.h <= 140. && c.w > 10. {
                    let z = side.min(c.h - 10.).min(c.w - 10.);
                    let inset = (14. + (COVER_INSET - 14.) * compact).min((c.w - z) * 0.5);
                    if self.art.is_some() {
                        self.cover(&rt, rect(c.x + inset, (c.h - z) * 0.5, z, z))?;
                    }
                }
            }
            self.context.EndDraw(None, None)?;
            self.swap.Present(1, DXGI_PRESENT(0)).ok()?;
            self.composition.Commit()?;
            Ok(())
        }
    }
    fn poster(&self, rt: &ID2D1RenderTarget, c: Capsule, opacity: f32) -> Result<()> {
        if let Some(art) = &self.poster_art {
            unsafe {
                rt.DrawBitmap(
                    art,
                    Some(&rect(c.x, 0., 156., 256.)),
                    opacity,
                    D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                    Some(&rect(14., 0., 234., 384.)),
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
        let mut artwork = std::io::Cursor::new(Vec::new());
        image::DynamicImage::ImageRgba8(image::RgbaImage::from_fn(64, 64, |x, y| {
            image::Rgba([(x * 4) as u8, (y * 4) as u8, 160, 255])
        })).write_to(&mut artwork, image::ImageFormat::Png).unwrap();
        let baseline = pixel(600, 326);
        let margin = pixel(355, 480);
        for state in [
            IslandState::Hidden,
            IslandState::LyricsPill,
            IslandState::SongPeek,
            IslandState::ExpandedDrawer,
            IslandState::ThinLip,
            IslandState::Cover,
        ] {
            let output = PolicyOutput {
                state,
                target_opacity: 1.,
                click_through: !matches!(state, IslandState::ExpandedDrawer | IslandState::ThinLip | IslandState::Cover),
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
                        Some(artwork.get_ref()),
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
                IslandState::Cover => {
                    assert_eq!(hit(600, 330), island.hwnd);
                    assert_eq!(hit(560, 330), backing);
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
                if matches!(state, IslandState::LyricsPill | IslandState::ExpandedDrawer | IslandState::Cover) {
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
                IslandState::Cover,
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
                        IslandState::ThinLip | IslandState::Cover | IslandState::ExpandedDrawer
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
                    if state == IslandState::Cover {
                        assert_eq!(island.current.w, island.current.h);
                        assert_eq!(island.current.w, album_side(&settings) + 2. * COVER_INSET);
                        SendMessageW(island.hwnd, WM_LBUTTONDOWN, None, None);
                        assert!(island.input.cover_press.is_some());
                        SendMessageW(island.hwnd, WM_LBUTTONUP, None, None);
                        assert!(island.actions().is_empty());
                        SendMessageW(island.hwnd, WM_LBUTTONDBLCLK, None, None);
                        SendMessageW(island.hwnd, WM_LBUTTONUP, None, None);
                        assert_eq!(island.actions(), vec![Action::Toggle]);
                    }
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
            Action::Sources,
            Action::Audio,
            Action::Sources,
            Action::ToggleDock,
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

    #[test]
    fn audio_tab_layout_and_hit_tests() {
        let base = target(IslandState::ExpandedDrawer, &Settings::default());
        let open = Capsule {
            w: base.w + AUDIO_TAB_W,
            ..base
        };
        let layout = AudioTabLayout::compute(open);
        assert_eq!(layout.divider_x, open.x + DRAWER_W);
        // Closed width rejects audio hits.
        assert_eq!(
            layout.hit_test(
                base,
                (layout.mute_btn.left + layout.mute_btn.right) * 0.5,
                (layout.mute_btn.top + layout.mute_btn.bottom) * 0.5,
                true,
                3,
                0
            ),
            None
        );
        // Open width hits mute, slider, and scrolled output rows.
        assert_eq!(
            layout.hit_test(
                open,
                (layout.mute_btn.left + layout.mute_btn.right) * 0.5,
                (layout.mute_btn.top + layout.mute_btn.bottom) * 0.5,
                true,
                6,
                0
            ),
            Some(AudioHit::Mute)
        );
        assert_eq!(
            layout.hit_test(
                open,
                (layout.slider_track.left + layout.slider_track.right) * 0.5,
                (layout.slider_track.top + layout.slider_track.bottom) * 0.5,
                true,
                6,
                0
            ),
            Some(AudioHit::Slider)
        );
        assert_eq!(layout.slider_value(layout.slider_track.left - 10.), 0.);
        assert_eq!(layout.slider_value(layout.slider_track.right + 10.), 1.);
        let mid = (layout.slider_track.left + layout.slider_track.right) * 0.5;
        assert!((layout.slider_value(mid) - 0.5).abs() < 1e-4);
        let row0 = layout.output_row(0, true);
        assert_eq!(
            layout.hit_test(
                open,
                (row0.left + row0.right) * 0.5,
                (row0.top + row0.bottom) * 0.5,
                true,
                6,
                2
            ),
            Some(AudioHit::Output(2))
        );
        // Unavailable volume disables mute and slider targets.
        assert_eq!(
            layout.hit_test(
                open,
                (layout.mute_btn.left + layout.mute_btn.right) * 0.5,
                (layout.mute_btn.top + layout.mute_btn.bottom) * 0.5,
                false,
                6,
                0
            ),
            None
        );
    }

    #[test]
    fn clamp_drawer_center_keeps_right_audio_tab_on_screen() {
        let s = Settings::default();
        let base = target(IslandState::ExpandedDrawer, &s);
        let open = Capsule {
            w: base.w + AUDIO_TAB_W,
            ..base
        };
        // Centered on 1920px display needs no shift.
        assert_eq!(clamp_drawer_center(960, open, &s, 1., 0, 1920), 960);
        // Floating flush to right edge shifts left by AUDIO_TAB_W so right edge stays at 1920.
        let right_edge_center = 1920 - (DRAWER_W * 0.5) as i32;
        let clamped = clamp_drawer_center(right_edge_center, open, &s, 1., 0, 1920);
        assert_eq!(clamped, right_edge_center - AUDIO_TAB_W as i32);
        // Negative-origin secondary monitor clamps inside [-1920, 0].
        let sec_center = -(DRAWER_W * 0.5) as i32;
        assert_eq!(
            clamp_drawer_center(sec_center, open, &s, 1., -1920, 0),
            sec_center - AUDIO_TAB_W as i32
        );
    }

    #[test]
    fn audio_side_tab_extends_right_handles_controls_and_closes_on_unhover() {
        let mut island = Island::new().unwrap();
        let settings = Settings::default();
        island.configure(&settings, (0, 0, 1920), 96).unwrap();
        let drawer_out = PolicyOutput {
            state: IslandState::ExpandedDrawer,
            target_opacity: 1.,
            click_through: false,
            next_timer_ms: None,
        };
        for _ in 0..100 {
            island.update(drawer_out, &settings, Duration::from_millis(33));
        }
        let base_capsule = island.current;
        assert!(!island.audio_open());

        island.set_audio_state(AudioState {
            volume_available: true,
            level: 0.5,
            muted: false,
            outputs: (0..6)
                .map(|i| sirenuse_win::audio::AudioOutput {
                    id: format!("dev-{i}"),
                    name: format!("Speaker {i}"),
                })
                .collect(),
            selected_id: Some("dev-0".into()),
        });

        let click = |x: f32, y: f32| LPARAM(((y as u32) << 16 | x as u32 & 65535) as isize);
        let (sx, sy, sw, sh, _) = BUTTONS[SPEAKER];
        let sp = click(
            island.current.x + sx + sw / 2.,
            island.current.y + sy + sh / 2.,
        );
        unsafe {
            SendMessageW(island.hwnd, WM_LBUTTONDOWN, None, Some(sp));
            SendMessageW(island.hwnd, WM_LBUTTONUP, None, Some(sp));
        }
        assert!(island.audio_open());
        assert_eq!(island.actions(), vec![Action::Audio]);

        for _ in 0..100 {
            island.update(drawer_out, &settings, Duration::from_millis(33));
        }
        // Extended to the RIGHT while keeping left edge anchored.
        assert!((island.current.x - base_capsule.x).abs() < 0.01);
        assert!((island.current.w - (base_capsule.w + AUDIO_TAB_W)).abs() < 0.01);

        // Render with audio side tab open.
        island
            .render(
                &settings,
                drawer_out,
                &Track {
                    title: "Audio Tab Test".into(),
                    artist: "Sirenuse".into(),
                    duration_ms: 180000,
                    ..Default::default()
                },
                PlaybackStatus::Playing,
                10000,
                0,
                None,
                None,
                0.,
            )
            .unwrap();

        // Hit-test mute, slider drag, and output click inside the side tab.
        let layout = AudioTabLayout::compute(island.current);
        let mute_pt = click(
            (layout.mute_btn.left + layout.mute_btn.right) * 0.5,
            island.current.y + (layout.mute_btn.top + layout.mute_btn.bottom) * 0.5,
        );
        unsafe {
            SendMessageW(island.hwnd, WM_LBUTTONDOWN, None, Some(mute_pt));
            SendMessageW(island.hwnd, WM_LBUTTONUP, None, Some(mute_pt));
        }
        assert_eq!(island.actions(), vec![Action::ToggleMute]);

        let slider_mid = click(
            (layout.slider_track.left + layout.slider_track.right) * 0.5,
            island.current.y + (layout.slider_track.top + layout.slider_track.bottom) * 0.5,
        );
        unsafe {
            SendMessageW(island.hwnd, WM_LBUTTONDOWN, None, Some(slider_mid));
            assert!(island.scrubbing());
            SendMessageW(island.hwnd, WM_LBUTTONUP, None, Some(slider_mid));
        }
        assert!(!island.scrubbing());
        assert!(island
            .actions()
            .iter()
            .any(|a| matches!(a, Action::SetVolume(v) if (*v - 0.5).abs() < 0.05)));

        let row1 = layout.output_row(1, true);
        let row_pt = click(
            (row1.left + row1.right) * 0.5,
            island.current.y + (row1.top + row1.bottom) * 0.5,
        );
        unsafe {
            SendMessageW(island.hwnd, WM_LBUTTONDOWN, None, Some(row_pt));
            SendMessageW(island.hwnd, WM_LBUTTONUP, None, Some(row_pt));
        }
        assert_eq!(island.actions(), vec![Action::SelectAudioOutput(1)]);

        // Unhovering collapses drawer and resets audio side tab so re-hover starts closed.
        let pill_out = PolicyOutput {
            state: IslandState::LyricsPill,
            target_opacity: 1.,
            click_through: true,
            next_timer_ms: None,
        };
        island.update(pill_out, &settings, Duration::from_millis(33));
        assert!(!island.audio_open());

        for _ in 0..100 {
            island.update(drawer_out, &settings, Duration::from_millis(33));
        }
        assert!(!island.audio_open());
        assert!((island.current.w - base_capsule.w).abs() < 0.01);
    }

    #[test]
    fn sources_tab_layout_trigger_fallback_and_mutual_exclusion() {
        // Option A trigger rect switches between top-center pill and top-right icon.
        assert_eq!(button_rect(SOURCES_TRIGGER, true), (150., 22., 126., 24.));
        assert_eq!(button_rect(SOURCES_TRIGGER, false), (242., 14., 40., 40.));
        let base = target(IslandState::ExpandedDrawer, &Settings::default());
        assert_eq!(
            button_with_cover(base, base.x + 190., 34., false, true),
            Some(SOURCES_TRIGGER)
        );
        assert_eq!(
            button_with_cover(base, base.x + 190., 34., false, false),
            None
        );
        assert_eq!(
            button_with_cover(base, base.x + 262., 34., false, false),
            Some(SOURCES_TRIGGER)
        );

        let open = Capsule {
            w: base.w + AUDIO_TAB_W,
            ..base
        };
        let layout = SourcesTabLayout::compute(open);
        assert_eq!(
            layout.hit_test(
                base,
                (layout.auto_btn.left + layout.auto_btn.right) * 0.5,
                (layout.auto_btn.top + layout.auto_btn.bottom) * 0.5,
                5,
                0
            ),
            None
        );
        assert_eq!(
            layout.hit_test(
                open,
                (layout.auto_btn.left + layout.auto_btn.right) * 0.5,
                (layout.auto_btn.top + layout.auto_btn.bottom) * 0.5,
                5,
                0
            ),
            Some(SourcesHit::Auto)
        );
        let row1 = layout.row(1, true);
        assert_eq!(
            layout.hit_test(
                open,
                (row1.left + row1.right) * 0.5,
                (row1.top + row1.bottom) * 0.5,
                6,
                2
            ),
            Some(SourcesHit::Row(3))
        );

        // Mutual exclusion between Audio and Sources side wings.
        let mut island = Island::new().unwrap();
        let settings = Settings::default();
        island.configure(&settings, (0, 0, 1920), 96).unwrap();
        let drawer_out = PolicyOutput {
            state: IslandState::ExpandedDrawer,
            target_opacity: 1.,
            click_through: false,
            next_timer_ms: None,
        };
        for _ in 0..100 {
            island.update(drawer_out, &settings, Duration::from_millis(33));
        }
        island.set_media_sources(
            vec![
                MediaSourceInfo {
                    app_id: "Spotify.exe".into(),
                    display_name: "Spotify".into(),
                    title: "Song".into(),
                    artist: "Artist".into(),
                    status: PlaybackStatus::Playing,
                    is_browser: false,
                    allowed: true,
                    active: true,
                    pinned: false,
                },
                MediaSourceInfo {
                    app_id: "chrome.exe".into(),
                    display_name: "Chrome".into(),
                    title: "Video".into(),
                    artist: "Channel".into(),
                    status: PlaybackStatus::Playing,
                    is_browser: true,
                    allowed: false,
                    active: false,
                    pinned: false,
                },
            ],
            None,
        );
        let click = |x: f32, y: f32| LPARAM(((y as u32) << 16 | x as u32 & 65535) as isize);
        let src_pt = click(island.current.x + 190., island.current.y + 34.);
        unsafe {
            SendMessageW(island.hwnd, WM_LBUTTONDOWN, None, Some(src_pt));
            SendMessageW(island.hwnd, WM_LBUTTONUP, None, Some(src_pt));
        }
        assert!(island.sources_open() && !island.audio_open());
        assert_eq!(island.actions(), vec![Action::Sources]);

        let sp = BUTTONS[SPEAKER];
        let sp_pt = click(
            island.current.x + sp.0 + sp.2 * 0.5,
            island.current.y + sp.1 + sp.3 * 0.5,
        );
        unsafe {
            SendMessageW(island.hwnd, WM_LBUTTONDOWN, None, Some(sp_pt));
            SendMessageW(island.hwnd, WM_LBUTTONUP, None, Some(sp_pt));
        }
        assert!(island.audio_open() && !island.sources_open());
    }

    #[test]
    fn source_pill_wraps_text_and_respects_hit_rect() {
        let one = |name: &str| {
            vec![MediaSourceInfo {
                app_id: format!("{name}.exe"),
                display_name: name.into(),
                ..MediaSourceInfo::default()
            }]
        };
        let spotify_w = estimate_source_pill_width(&one("Spotify"));
        assert!(spotify_w < 90., "expected wrapped width < 90, got {spotify_w}");
        let mut two = one("Spotify");
        two.push(MediaSourceInfo {
            app_id: "chrome.exe".into(),
            display_name: "Chrome".into(),
            is_browser: true,
            ..MediaSourceInfo::default()
        });
        assert!(estimate_source_pill_width(&two) > spotify_w);
        assert_eq!(source_pill_width_from_text(500., false), SOURCE_PILL_MAX_W);
        assert_eq!(source_pill_width_from_text(2., false), SOURCE_PILL_MIN_W);

        let base = target(IslandState::ExpandedDrawer, &Settings::default());
        let rect = button_rect_with_pill(SOURCES_TRIGGER, true, spotify_w);
        assert_eq!(rect, (150., 22., spotify_w, 24.));
        assert_eq!(
            button_with_cover_and_pill(base, base.x + 150. + spotify_w - 2., 34., false, true, spotify_w),
            Some(SOURCES_TRIGGER)
        );
        assert_eq!(
            button_with_cover_and_pill(base, base.x + 150. + spotify_w + 4., 34., false, true, spotify_w),
            None
        );
    }
}
