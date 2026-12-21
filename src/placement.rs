use sirenuse_core::settings::Settings;
use sirenuse_island::{Capsule, Island};
use sirenuse_win::fullscreen::MonitorInfo;

#[derive(Default)]
pub struct Placement {
    drag: Option<Drag>,
    floating: bool,
}

struct Drag {
    start: (i32, i32),
    position: (f32, f32),
    docked: bool,
}

fn snap(pixel: i32, span: i32, margin: i32) -> f32 {
    if span <= 0 {
        return 0.5;
    }
    if pixel <= margin {
        0.
    } else if pixel >= span - margin {
        1.
    } else if (pixel - span / 2).abs() <= margin {
        0.5
    } else {
        pixel as f32 / span as f32
    }
}

fn drag_position(x: i32, y: i32, dx: i32, dy: i32, margin: i32) -> (f32, f32) {
    let y = snap(y, dy, margin);
    if y == 0. { (0.5, 0.) } else { (snap(x, dx, margin), y) }
}

impl Placement {
    // Position the visible capsule, not its larger transparent composition window.
    // Store fractions of the usable travel so a wrapped line stays on screen.
    pub fn update(
        &mut self,
        settings: &mut Settings,
        mon: &MonitorInfo,
        frame: Capsule,
        pressed: Option<(i32, i32)>,
        cursor: (i32, i32),
        scale: f32,
        island: &mut Island,
    ) -> (i32, i32) {
        let area = mon.work_area;
        let w = (frame.w * scale).ceil() as i32;
        let h = (frame.h * scale).ceil() as i32;
        let dx = (area.right - area.left - w).max(0);
        let dy = (area.bottom - area.top - h).max(0);
        let b = &mut settings.behavior;
        let mut position = (b.floating_x, b.floating_y);
        let mut docked = !b.floating;
        if let Some(start) = pressed {
            let drag = self.drag.get_or_insert_with(|| Drag {
                start: (
                    island.origin.0 + (frame.x * scale).round() as i32 - area.left - start.0,
                    island.origin.1 + (frame.y * scale).round() as i32 - area.top - start.1,
                ),
                position,
                docked,
            });
            let margin = (14. * scale).round() as i32;
            position = drag_position(cursor.0 + drag.start.0, cursor.1 + drag.start.1, dx, dy, margin);
            docked = position == (0.5, 0.);
            drag.position = position;
            drag.docked = docked;
        } else if let Some(drag) = self.drag.take() {
            position = drag.position;
            docked = drag.docked;
            b.floating = !docked;
            (b.floating_x, b.floating_y) = position;
            if let Err(err) = settings.save(&Settings::default_path()) {
                eprintln!("Could not save island position: {err}");
            }
        }
        if self.floating && docked && !settings.typography.reduced_motion {
            island.dock_feedback();
        }
        self.floating = !docked;
        if docked {
            ((mon.bounds.left + mon.bounds.right) / 2, mon.bounds.top)
        } else {
            (
                area.left + (dx as f32 * position.0).round() as i32 + w / 2,
                area.top + (dy as f32 * position.1 - frame.y * scale).round() as i32,
            )
        }
    }
}

#[test]
fn snap_preserves_free_positions_and_handles_small_displays() {
    assert_eq!(drag_position(32, 10, 1500, 900, 14), (0.5, 0.));
    assert_eq!(drag_position(1490, -5, 1500, 900, 14), (0.5, 0.));
    assert_eq!(drag_position(32, 90, 1500, 900, 14), (32. / 1500., 0.1));
    assert_eq!(snap(-90, 500, 14), 0.);
    assert_eq!(snap(245, 500, 14), 0.5);
    assert_eq!(snap(490, 500, 14), 1.);
    assert_eq!(snap(200, 500, 14), 0.4);
    assert_eq!(snap(42, 0, 14), 0.5);
}
