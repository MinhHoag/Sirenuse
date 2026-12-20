//! Platform-agnostic Sirenuse core: data model, playback clock, smart island
//! policy, settings, album color engine, and daemon IPC types.

pub mod clock;
pub mod color_wave;
pub mod ipc;
pub mod lrc;
pub mod formats;
pub mod match_track;
pub mod model;
pub mod settings;
pub mod smart_policy;
pub mod store;

/// Shared transparent waveform mark for Settings and the notification area.
pub fn icon_rgba(size: u32) -> Vec<u8> {
    let s = size as f32;
    let rounded_box = |px: f32, py: f32, cx: f32, cy: f32, hw: f32, hh: f32| {
        let r = hw.min(hh);
        let qx = (px - cx).abs() - hw + r;
        let qy = (py - cy).abs() - hh + r;
        qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - r
    };
    let cover = |d: f32| (0.5 - d).clamp(0.0, 1.0);
    let mut out = Vec::with_capacity((size * size * 4) as usize);
    for y in 0..size {
        for x in 0..size {
            let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
            let pill = rounded_box(px, py, s * 0.5, s * 0.5, s * 0.46, s * 0.24);
            let bars = [(-0.18, 0.07), (0.0, 0.13), (0.18, 0.09)]
                .iter()
                .map(|&(dx, hh)| rounded_box(px, py, s * (0.5 + dx), s * 0.5, s * 0.045, s * hh))
                .fold(f32::MAX, f32::min);
            let white = cover(pill) * (1.0 - cover(bars));
            let rim = (cover(pill - 1.0) - cover(pill)).max(0.0) * 0.55;
            let a = white + rim * (1.0 - white);
            let c = if a > 0.0 { (255.0 * white + 25.0 * rim * (1.0 - white)) / a } else { 0.0 };
            let (a, c) = ((a * 255.0).round() as u8, c.round() as u8);
            out.extend([c, c, c, a]);
        }
    }
    out
}
