//! Deterministic island visibility policy: Inverted Smart, Classic, and the Fullscreen Guard.
//!
//! The caller samples the cursor and playback state, calls [`SmartPolicy::step`], applies the
//! output, and steps again on the next sample or after `next_timer_ms`.

use crate::model::PlaybackStatus;
use crate::settings::{BehaviorMode, FullscreenRule, Settings};
use serde::{Deserialize, Serialize};

/// Extra horizontal reach of the dodge zone beyond the pill edges.
pub const DODGE_X_MARGIN_PX: i32 = 48;
/// Faster cursors are passing through the top rail, not dwelling on it.
pub const MAX_DWELL_SPEED_PX_PER_MS: f32 = 0.6;
/// Opacity multiplier for the `DimClickThrough` fullscreen rule.
pub const FULLSCREEN_DIM: f32 = 0.5;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IslandState {
    #[default]
    Hidden,
    ThinLip,
    LyricsPill,
    SongPeek,
    ExpandedDrawer,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FullscreenKind {
    #[default]
    None,
    Exclusive,
    Borderless,
    BrowserVideo,
}

/// Screen rectangle in physical pixels, right/bottom exclusive.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl Rect {
    pub fn contains(&self, x: i32, y: i32) -> bool {
        x >= self.left && x < self.right && y >= self.top && y < self.bottom
    }

    pub fn covers(&self, other: &Rect) -> bool {
        self.left <= other.left && self.top <= other.top && self.right >= other.right && self.bottom >= other.bottom
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CursorSample {
    pub x: i32,
    pub y: i32,
    pub left_button_down: bool,
}

/// Interactions that keep the drawer open while the cursor is away.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct OverlayLocks {
    pub scrubbing: bool,
    pub menu_open: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PolicyInput {
    pub now_ms: u64,
    pub status: PlaybackStatus,
    pub cursor: CursorSample,
    pub fullscreen: FullscreenKind,
    pub locks: OverlayLocks,
    /// Lyrics pill bounds; its top edge is the monitor top. Drives the dodge zone and top rail.
    pub pill: Rect,
    /// Expanded drawer bounds, used to detect the cursor leaving it.
    pub drawer: Rect,
    /// The track changed since the previous step.
    pub track_changed: bool,
    /// Lip click or `Alt+I` since the previous step.
    pub toggle: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PolicyOutput {
    pub state: IslandState,
    pub target_opacity: f32,
    pub click_through: bool,
    /// Step again after this many ms even without new input.
    pub next_timer_ms: Option<u64>,
}

#[derive(Debug, Clone, Default)]
pub struct SmartPolicy {
    expanded: bool,
    /// The cursor has been inside the open drawer, so leaving it may retract.
    entered_drawer: bool,
    dwell_since: Option<u64>,
    leave_since: Option<u64>,
    last_dodge_ms: Option<u64>,
    paused_since: Option<u64>,
    peek_until: Option<u64>,
    last_cursor: Option<(i32, i32, u64)>,
    speed: f32,
}

impl SmartPolicy {
    pub fn step(&mut self, input: &PolicyInput, settings: &Settings) -> PolicyOutput {
        let b = &settings.behavior;
        let now = input.now_ms;
        let c = input.cursor;
        let mut timers = Timers { now, next: None };
        self.track_speed(c, now);

        if input.track_changed && b.song_peek_sec > 0 {
            self.peek_until = Some(now + b.song_peek_sec as u64 * 1000);
        }
        if input.status == PlaybackStatus::Playing {
            self.paused_since = None;
        } else {
            self.paused_since.get_or_insert(now);
        }
        let retracted = match self.paused_since {
            Some(t) => timers.elapsed(t, b.pause_retract_sec as u64 * 1000),
            None => false,
        };
        let retract_state = if b.pause_retract_to_hidden { IslandState::Hidden } else { IslandState::ThinLip };
        let opacity = settings.appearance.opacity;

        if input.fullscreen != FullscreenKind::None {
            self.collapse();
            self.dwell_since = None;
            let (state, target_opacity) = match b.fullscreen_rule {
                FullscreenRule::Hide => (IslandState::Hidden, 0.0),
                FullscreenRule::ThinLip => (IslandState::ThinLip, opacity),
                FullscreenRule::DimClickThrough if retracted => (retract_state, opacity * FULLSCREEN_DIM),
                FullscreenRule::DimClickThrough => (IslandState::LyricsPill, opacity * FULLSCREEN_DIM),
            };
            let target_opacity = if state == IslandState::Hidden { 0.0 } else { target_opacity };
            return PolicyOutput { state, target_opacity, click_through: true, next_timer_ms: timers.due() };
        }

        if input.toggle {
            if self.expanded {
                self.collapse();
            } else {
                self.expand(input.drawer.contains(c.x, c.y));
            }
        }

        let dragging = b.drag_suppression && c.left_button_down;
        let rel_y = c.y - input.pill.top;
        let near_x = c.x >= input.pill.left - DODGE_X_MARGIN_PX && c.x < input.pill.right + DODGE_X_MARGIN_PX;
        let in_dodge = near_x && rel_y >= 0 && b.dodge_zone_px > 0 && c.y < input.pill.bottom.saturating_add(b.dodge_zone_px as i32);
        let held = self.last_dodge_ms.is_some_and(|t| now < t + b.return_delay_ms as u64);
        if in_dodge || (dragging && held) {
            self.last_dodge_ms = Some(now);
        }

        if self.expanded {
            if input.drawer.contains(c.x, c.y) {
                self.entered_drawer = true;
                self.leave_since = None;
            } else if input.locks.scrubbing || input.locks.menu_open || !self.entered_drawer {
                self.leave_since = None;
            } else {
                let since = *self.leave_since.get_or_insert(now);
                if timers.elapsed(since, b.leave_retract_ms as u64) {
                    self.collapse();
                }
            }
        } else {
            let on_rail = rel_y >= 0 && rel_y <= b.edge_trigger_px as i32
                && c.x >= input.pill.left
                && c.x < input.pill.right
                && !dragging
                && self.speed <= MAX_DWELL_SPEED_PX_PER_MS;
            if on_rail {
                let since = *self.dwell_since.get_or_insert(now);
                if timers.elapsed(since, b.dwell_open_ms as u64) {
                    self.expand(true);
                }
            } else {
                self.dwell_since = None;
            }
        }

        // The return delay only matters for a collapsed island; an open drawer must not
        // schedule wakeups for it.
        let returning = !self.expanded && self.last_dodge_ms.is_some_and(|t| !timers.elapsed(t, b.return_delay_ms as u64));
        let dodged = !self.expanded && (in_dodge || returning);
        let peeking = self.peek_until.is_some_and(|t| !timers.elapsed(t, 0));
        let state = if self.expanded {
            IslandState::ExpandedDrawer
        } else if retracted {
            retract_state
        } else if dodged {
            IslandState::ThinLip
        } else if peeking {
            IslandState::SongPeek
        } else {
            match b.mode {
                BehaviorMode::InvertedSmart => IslandState::LyricsPill,
                BehaviorMode::Classic => IslandState::ThinLip,
            }
        };
        let target_opacity = match state {
            IslandState::Hidden => 0.0,
            IslandState::ExpandedDrawer => 1.0,
            _ => opacity,
        };
        let click_through = !matches!(state, IslandState::ThinLip | IslandState::ExpandedDrawer);
        PolicyOutput { state, target_opacity, click_through, next_timer_ms: timers.due() }
    }

    fn expand(&mut self, cursor_inside: bool) {
        self.expanded = true;
        self.entered_drawer = cursor_inside;
        self.dwell_since = None;
        self.leave_since = None;
    }

    fn collapse(&mut self) {
        self.expanded = false;
        self.entered_drawer = false;
        self.leave_since = None;
    }

    fn track_speed(&mut self, c: CursorSample, now: u64) {
        if let Some((x, y, t)) = self.last_cursor
            && now > t
        {
            let dist = ((c.x - x) as f32).hypot((c.y - y) as f32);
            self.speed = dist / (now - t) as f32;
        }
        self.last_cursor = Some((c.x, c.y, now));
    }
}

/// Collects the earliest pending deadline while checking elapsed timers.
struct Timers {
    now: u64,
    next: Option<u64>,
}

impl Timers {
    /// True once `since + delay` has passed; otherwise records it as a pending deadline.
    fn elapsed(&mut self, since: u64, delay: u64) -> bool {
        let at = since + delay;
        if self.now >= at {
            return true;
        }
        self.next = Some(self.next.map_or(at, |n| n.min(at)));
        false
    }

    fn due(&self) -> Option<u64> {
        self.next.map(|at| at - self.now)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PILL: Rect = Rect { left: 750, top: 0, right: 1170, bottom: 44 };
    const DRAWER: Rect = Rect { left: 700, top: 0, right: 1220, bottom: 220 };
    const FAR: CursorSample = CursorSample { x: 300, y: 600, left_button_down: false };

    fn input(now_ms: u64, cursor: CursorSample) -> PolicyInput {
        PolicyInput {
            now_ms,
            status: PlaybackStatus::Playing,
            cursor,
            pill: PILL,
            drawer: DRAWER,
            ..PolicyInput::default()
        }
    }

    fn at(x: i32, y: i32) -> CursorSample {
        CursorSample { x, y, left_button_down: false }
    }

    fn no_peek() -> Settings {
        let mut s = Settings::default();
        s.behavior.song_peek_sec = 0;
        s
    }

    /// Moves to the top rail, rests, and dwells until the drawer opens; returns the open time.
    fn open_by_dwell(p: &mut SmartPolicy, s: &Settings, start: u64) -> u64 {
        let rail = at(960, 0);
        p.step(&input(start, rail), s);
        p.step(&input(start + 20, rail), s);
        let out = p.step(&input(start + 200, rail), s);
        assert_eq!(out.state, IslandState::ExpandedDrawer);
        start + 200
    }

    #[test]
    fn playing_shows_click_through_pill_at_user_opacity() {
        let s = no_peek();
        let out = SmartPolicy::default().step(&input(0, FAR), &s);
        assert_eq!(out.state, IslandState::LyricsPill);
        assert!(out.click_through);
        assert_eq!(out.target_opacity, s.appearance.opacity);
        assert_eq!(out.next_timer_ms, None);
    }

    #[test]
    fn dodge_zone_retracts_immediately_and_returns_after_delay() {
        let s = no_peek();
        let mut p = SmartPolicy::default();
        p.step(&input(0, FAR), &s);
        let out = p.step(&input(10, at(960, PILL.bottom + 38)), &s);
        assert_eq!(out.state, IslandState::ThinLip);
        assert_eq!(out.next_timer_ms, Some(220));
        // Margin past the pill edge still dodges; far left does not.
        assert_eq!(p.step(&input(20, at(PILL.right + 46, 10)), &s).state, IslandState::ThinLip);
        let left = at(100, 10);
        let out = p.step(&input(100, left), &s);
        assert_eq!(out.state, IslandState::ThinLip, "held for return delay");
        assert_eq!(out.next_timer_ms, Some(140));
        assert_eq!(p.step(&input(240, left), &s).state, IslandState::LyricsPill);
    }

    #[test]
    fn cursor_on_monitor_above_never_dodges_or_opens() {
        let s = no_peek();
        let mut p = SmartPolicy::default();
        for t in [0, 100, 1000] {
            assert_eq!(p.step(&input(t, at(960, -100)), &s).state, IslandState::LyricsPill);
        }
    }

    #[test]
    fn below_dodge_zone_keeps_pill() {
        let s = no_peek();
        let out = SmartPolicy::default().step(&input(0, at(960, PILL.bottom + 48)), &s);
        assert_eq!(out.state, IslandState::LyricsPill);
    }

    #[test]
    fn top_rail_dwell_opens_interactive_drawer() {
        let s = no_peek();
        let mut p = SmartPolicy::default();
        let out = p.step(&input(0, at(960, 0)), &s);
        assert_eq!(out.state, IslandState::ThinLip);
        assert_eq!(out.next_timer_ms, Some(140));
        assert_eq!(p.step(&input(100, at(960, 1)), &s).state, IslandState::ThinLip);
        let out = p.step(&input(140, at(960, 1)), &s);
        assert_eq!(out.state, IslandState::ExpandedDrawer);
        assert!(!out.click_through);
        assert_eq!(out.target_opacity, 1.0);
    }

    #[test]
    fn fast_cursor_on_rail_does_not_dwell() {
        let s = no_peek();
        let mut p = SmartPolicy::default();
        let mut x = 760;
        for t in (0..=400).step_by(16) {
            let out = p.step(&input(t, at(x, 0)), &s);
            assert_ne!(out.state, IslandState::ExpandedDrawer);
            x += 20;
            if x >= PILL.right {
                x = 760;
            }
        }
    }

    #[test]
    fn drag_guard_blocks_expansion_and_stays_yielded() {
        let s = no_peek();
        let mut p = SmartPolicy::default();
        let drag = |x, y| CursorSample { x, y, left_button_down: true };
        for t in (0..=600).step_by(50) {
            assert_eq!(p.step(&input(t, drag(960, 0)), &s).state, IslandState::ThinLip);
        }
        // Dragging a window below the zone keeps the pill yielded until release.
        for t in (700..=1500).step_by(100) {
            assert_eq!(p.step(&input(t, drag(960, 400)), &s).state, IslandState::ThinLip);
        }
        assert_eq!(p.step(&input(1600, at(960, 400)), &s).state, IslandState::ThinLip);
        assert_eq!(p.step(&input(1720, at(960, 400)), &s).state, IslandState::LyricsPill);
    }

    #[test]
    fn drag_suppression_off_allows_dwell_with_button_down() {
        let mut s = no_peek();
        s.behavior.drag_suppression = false;
        let mut p = SmartPolicy::default();
        let c = CursorSample { x: 960, y: 0, left_button_down: true };
        p.step(&input(0, c), &s);
        assert_eq!(p.step(&input(180, c), &s).state, IslandState::ExpandedDrawer);
    }

    #[test]
    fn leaving_drawer_retracts_after_delay() {
        let s = no_peek();
        let mut p = SmartPolicy::default();
        let t = open_by_dwell(&mut p, &s, 0);
        assert_eq!(p.step(&input(t + 50, at(960, 150)), &s).state, IslandState::ExpandedDrawer);
        let out = p.step(&input(t + 100, FAR), &s);
        assert_eq!(out.state, IslandState::ExpandedDrawer);
        assert_eq!(out.next_timer_ms, Some(180));
        // Coming back cancels the retract.
        p.step(&input(t + 200, at(960, 150)), &s);
        p.step(&input(t + 300, FAR), &s);
        assert_eq!(p.step(&input(t + 479, FAR), &s).state, IslandState::ExpandedDrawer);
        assert_eq!(p.step(&input(t + 480, FAR), &s).state, IslandState::LyricsPill);
    }

    #[test]
    fn scrubbing_and_menu_locks_hold_drawer_open() {
        let s = no_peek();
        let mut p = SmartPolicy::default();
        let t = open_by_dwell(&mut p, &s, 0);
        let locks = [OverlayLocks { scrubbing: true, menu_open: false }, OverlayLocks { scrubbing: false, menu_open: true }];
        for (k, lock) in (1..).zip(locks) {
            let mut i = input(t + 2000 * k, FAR);
            i.locks = lock;
            p.step(&i, &s);
            i.now_ms += 1500;
            assert_eq!(p.step(&i, &s).state, IslandState::ExpandedDrawer);
        }
        p.step(&input(t + 6000, FAR), &s);
        assert_eq!(p.step(&input(t + 6180, FAR), &s).state, IslandState::LyricsPill);
    }

    #[test]
    fn hotkey_toggles_drawer_without_leave_retract_until_entered() {
        let s = no_peek();
        let mut p = SmartPolicy::default();
        let mut i = input(0, FAR);
        i.toggle = true;
        assert_eq!(p.step(&i, &s).state, IslandState::ExpandedDrawer);
        assert_eq!(p.step(&input(5000, FAR), &s).state, IslandState::ExpandedDrawer);
        i.now_ms = 6000;
        assert_eq!(p.step(&i, &s).state, IslandState::LyricsPill);
    }

    #[test]
    fn pause_retracts_after_delay_and_resume_restores() {
        let s = no_peek();
        let mut p = SmartPolicy::default();
        let paused = |t| PolicyInput { status: PlaybackStatus::Paused, ..input(t, FAR) };
        let out = p.step(&paused(0), &s);
        assert_eq!(out.state, IslandState::LyricsPill);
        assert_eq!(out.next_timer_ms, Some(3000));
        assert_eq!(p.step(&paused(2999), &s).state, IslandState::LyricsPill);
        let out = p.step(&paused(3000), &s);
        assert_eq!(out.state, IslandState::ThinLip);
        assert!(!out.click_through, "lip stays clickable");
        assert_eq!(p.step(&input(4000, FAR), &s).state, IslandState::LyricsPill);
    }

    #[test]
    fn pause_can_retract_to_hidden() {
        let mut s = no_peek();
        s.behavior.pause_retract_to_hidden = true;
        let mut p = SmartPolicy::default();
        let stopped = |t| PolicyInput { status: PlaybackStatus::Stopped, ..input(t, FAR) };
        p.step(&stopped(0), &s);
        let out = p.step(&stopped(3000), &s);
        assert_eq!((out.state, out.target_opacity, out.click_through), (IslandState::Hidden, 0.0, true));
    }

    #[test]
    fn track_change_peeks_then_returns() {
        let mut s = Settings::default();
        s.behavior.mode = BehaviorMode::InvertedSmart;
        let mut p = SmartPolicy::default();
        let mut i = input(0, FAR);
        i.track_changed = true;
        let out = p.step(&i, &s);
        assert_eq!(out.state, IslandState::SongPeek);
        assert_eq!(out.next_timer_ms, Some(2000));
        // Peek still yields to the dodge zone.
        assert_eq!(p.step(&input(500, at(960, 10)), &s).state, IslandState::ThinLip);
        assert_eq!(p.step(&input(2000, FAR), &s).state, IslandState::LyricsPill);
    }

    #[test]
    fn zero_peek_seconds_disables_peek() {
        let s = no_peek();
        let mut i = input(0, FAR);
        i.track_changed = true;
        assert_eq!(SmartPolicy::default().step(&i, &s).state, IslandState::LyricsPill);
    }

    #[test]
    fn classic_mode_rests_on_lip_peeks_and_expands() {
        let mut s = Settings::default();
        s.behavior.mode = BehaviorMode::Classic;
        let mut p = SmartPolicy::default();
        assert_eq!(p.step(&input(0, FAR), &s).state, IslandState::ThinLip);
        let mut i = input(100, FAR);
        i.track_changed = true;
        assert_eq!(p.step(&i, &s).state, IslandState::SongPeek);
        assert_eq!(p.step(&input(2100, FAR), &s).state, IslandState::ThinLip);
        open_by_dwell(&mut p, &s, 3000);
        let mut i = input(4000, FAR);
        i.toggle = true;
        assert_eq!(p.step(&i, &s).state, IslandState::ThinLip);
        i.now_ms = 5000;
        assert_eq!(p.step(&i, &s).state, IslandState::ExpandedDrawer, "lip click / Alt+I expands");
    }

    #[test]
    fn fullscreen_guard_rules() {
        let mut s = no_peek();
        let fs = |kind, t| PolicyInput { fullscreen: kind, ..input(t, FAR) };
        let cases = [
            (FullscreenRule::Hide, IslandState::Hidden, 0.0),
            (FullscreenRule::ThinLip, IslandState::ThinLip, s.appearance.opacity),
            (FullscreenRule::DimClickThrough, IslandState::LyricsPill, s.appearance.opacity * FULLSCREEN_DIM),
        ];
        for (rule, state, opacity) in cases {
            s.behavior.fullscreen_rule = rule;
            for kind in [FullscreenKind::Exclusive, FullscreenKind::Borderless, FullscreenKind::BrowserVideo] {
                let out = SmartPolicy::default().step(&fs(kind, 0), &s);
                assert_eq!((out.state, out.target_opacity, out.click_through), (state, opacity, true), "{rule:?} {kind:?}");
            }
        }
    }

    #[test]
    fn fullscreen_collapses_drawer_and_ignores_rail() {
        let mut s = no_peek();
        s.behavior.fullscreen_rule = FullscreenRule::DimClickThrough;
        let mut p = SmartPolicy::default();
        let t = open_by_dwell(&mut p, &s, 0);
        let fs = |t, c| PolicyInput { fullscreen: FullscreenKind::Borderless, ..input(t, c) };
        assert_eq!(p.step(&fs(t + 10, at(960, 0)), &s).state, IslandState::LyricsPill);
        assert_eq!(p.step(&fs(t + 500, at(960, 0)), &s).state, IslandState::LyricsPill);
        assert_eq!(p.step(&input(t + 600, FAR), &s).state, IslandState::LyricsPill);
    }

    #[test]
    fn fullscreen_dim_still_retracts_on_pause() {
        let mut s = no_peek();
        s.behavior.fullscreen_rule = FullscreenRule::DimClickThrough;
        let mut p = SmartPolicy::default();
        let i = |t| PolicyInput { fullscreen: FullscreenKind::Exclusive, status: PlaybackStatus::Paused, ..input(t, FAR) };
        assert_eq!(p.step(&i(0), &s).next_timer_ms, Some(3000));
        assert_eq!(p.step(&i(3000), &s).state, IslandState::ThinLip);
    }

    #[test]
    fn rect_helpers() {
        assert!(PILL.contains(750, 0) && !PILL.contains(1170, 0));
        assert!(DRAWER.covers(&PILL) && !PILL.covers(&DRAWER));
    }
}
