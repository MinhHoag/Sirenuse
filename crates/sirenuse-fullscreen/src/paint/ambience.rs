//! Native Direct2D theme ambience, drawn over the album wash and behind the foreground.
//!
//! One painter per theme, in the order of the aurora-lyrics themes. Only solid brushes, stacked
//! ellipses and rectangles are used, so a frame costs a few hundred cheap primitives. Every
//! periodic motion uses a whole number of cycles per `phase` loop (0..TAU), so the 24 second
//! loop has no seam. Alphas stay low and a vignette keeps the centre calm for the lyrics.

use super::*;
use std::f32::consts::TAU;

type Rgb = [f32; 3];

fn col(c: Rgb, a: f32) -> D2D1_COLOR_F {
    rgba(c[0], c[1], c[2], a.clamp(0., 1.))
}

fn mix(a: Rgb, b: Rgb, t: f32) -> Rgb {
    [
        a[0] + (b[0] - a[0]) * t,
        a[1] + (b[1] - a[1]) * t,
        a[2] + (b[2] - a[2]) * t,
    ]
}

fn lift(c: Rgb, v: f32) -> Rgb {
    mix(c, [1., 1., 1.], v)
}

/// Deterministic 0..1 hash for scattered elements.
fn hash(i: u32) -> f32 {
    ((i as f32 * 127.1 + 311.7).sin() * 43758.5453).fract().abs()
}

fn cycle(seed: f32, k: f32, phase: f32) -> f32 {
    (seed + k * phase / TAU).fract()
}

/// Shared per-frame values handed to each theme painter.
struct Scene {
    w: f32,
    h: f32,
    u: f32,
    p: f32,
    pulse: f32,
    acc: Rgb,
}

impl Canvas {
    pub(super) fn ambience(&self, theme: u8, phase: f32, pulse: f32) -> Result<()> {
        let (w, h) = self.size();
        let s = Scene {
            w,
            h,
            u: (w / 1920.).min(h / 1080.).max(0.5),
            p: phase.rem_euclid(TAU),
            pulse: pulse.clamp(0., 1.),
            acc: self.accent,
        };
        match theme {
            0 => self.amb_aurora(&s),
            1 => self.amb_neon(&s),
            2 => self.amb_minimal(&s),
            3 => self.amb_karaoke(&s),
            4 => self.amb_gothic(&s),
            5 => self.amb_black_metal(&s),
            6 => self.amb_lounge(&s),
            7 => self.amb_retro(&s),
            8 => self.amb_synthwave(&s),
            9 => self.amb_zen(&s),
            10 => self.amb_sunset(&s),
            11 => self.amb_midnight(&s),
            12 => self.amb_vaporwave(&s),
            13 => self.amb_ocean(&s),
            _ => self.amb_rain(&s),
        }
        self.amb_vignette(&s);
        unsafe { self.rt.SetTransform(&identity()) };
        Ok(())
    }

    // ---- primitives -------------------------------------------------------------------------

    fn amb_fill(&self, r: D2D_RECT_F, c: D2D1_COLOR_F) {
        unsafe {
            self.brush.SetColor(&c);
            self.rt.FillRectangle(&r, &self.brush);
        }
    }

    fn amb_disc(&self, x: f32, y: f32, rx: f32, ry: f32, c: D2D1_COLOR_F) {
        unsafe {
            self.brush.SetColor(&c);
            self.rt.FillEllipse(
                &D2D1_ELLIPSE {
                    point: pt(x, y),
                    radiusX: rx,
                    radiusY: ry,
                },
                &self.brush,
            );
        }
    }

    fn amb_glow(&self, x: f32, y: f32, rx: f32, ry: f32, c: Rgb, a: f32) {
        unsafe {
            let Ok(stops) = self.rt.CreateGradientStopCollection(
                &[D2D1_GRADIENT_STOP { position: 0., color: col(c, a * 1.45) },
                  D2D1_GRADIENT_STOP { position: 0.55, color: col(c, a * 0.52) },
                  D2D1_GRADIENT_STOP { position: 1., color: col(c, 0.) }],
                D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP) else { return };
            let Ok(brush) = self.rt.CreateRadialGradientBrush(
                &D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES {
                    center: pt(x,y), gradientOriginOffset: pt(0.,0.), radiusX: rx, radiusY: ry,
                }, None, &stops) else { return };
            self.rt.FillEllipse(&D2D1_ELLIPSE { point: pt(x,y), radiusX: rx, radiusY: ry }, &brush);
        }
    }

    fn amb_ring(&self, x: f32, y: f32, r: f32, width: f32, c: D2D1_COLOR_F) {
        unsafe {
            self.brush.SetColor(&c);
            self.rt.DrawEllipse(
                &D2D1_ELLIPSE {
                    point: pt(x, y),
                    radiusX: r,
                    radiusY: r,
                },
                &self.brush,
                width,
                None,
            );
        }
    }

    /// Vertical gradient over `y0..y1` from alpha `a0` to `a1`.
    pub(super) fn amb_vgrad(&self, x0: f32, x1: f32, y0: f32, y1: f32, c: Rgb, a0: f32, a1: f32) {
        self.fade_rect(rect(x0,y0,x1,y1), false, col(c,a0), col(c,a1));
    }

    fn fade_rect(&self, r: D2D_RECT_F, horizontal: bool, from: D2D1_COLOR_F, to: D2D1_COLOR_F) {
        unsafe {
            let Ok(stops) = self.rt.CreateGradientStopCollection(
                &[D2D1_GRADIENT_STOP { position: 0., color: from },
                  D2D1_GRADIENT_STOP { position: 1., color: to }],
                D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP) else { return };
            let Ok(brush) = self.rt.CreateLinearGradientBrush(
                &D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                    startPoint: pt(r.left,r.top),
                    endPoint: if horizontal { pt(r.right,r.top) } else { pt(r.left,r.bottom) },
                }, None, &stops) else { return };
            self.rt.FillRectangle(&r, &brush);
        }
    }

    /// Rectangle rotated about its own centre (degrees).
    fn amb_slab(&self, cx: f32, cy: f32, w: f32, h: f32, deg: f32, c: D2D1_COLOR_F) {
        unsafe { self.rt.SetTransform(&transform_rotate(cx, cy, deg)) };
        self.amb_fill(rect(cx - w * 0.5, cy - h * 0.5, cx + w * 0.5, cy + h * 0.5), c);
        unsafe { self.rt.SetTransform(&identity()) };
    }

    /// Darkens the edges so the centre, where lyrics sit, stays calm and readable.
    fn amb_vignette(&self, s: &Scene) {
        let (w,h) = (s.w,s.h);
        let edge = rgba(0.,0.,0.,0.20);
        let clear = rgba(0.,0.,0.,0.);
        self.fade_rect(rect(0.,0.,w * 0.20,h), true, edge, clear);
        self.fade_rect(rect(w * 0.80,0.,w,h), true, clear, edge);
        self.fade_rect(rect(0.,0.,w,h * 0.20), false, edge, clear);
        self.fade_rect(rect(0.,h * 0.80,w,h), false, clear, edge);
    }

    // ---- themes -----------------------------------------------------------------------------

    /// 0: slow green, teal and violet curtains hanging from the top.
    fn amb_aurora(&self, s: &Scene) {
        let tones = [
            mix(s.acc, [0.2, 1., 0.65], 0.55),
            mix(s.acc, [0.25, 0.8, 1.], 0.5),
            mix(s.acc, [0.62, 0.4, 1.], 0.5),
        ];
        for (i, t) in tones.iter().enumerate() {
            let f = i as f32;
            for j in 0..5 {
                let x = s.w * (0.1 + 0.2 * j as f32 + 0.06 * (s.p + f * 2. + j as f32).sin());
                let sway = (s.p * 2. + f + j as f32 * 1.3).sin();
                let rx = s.w * (0.09 + 0.02 * sway);
                let ry = s.h * (0.34 + 0.08 * (s.p + f * 1.7).cos() + 0.06 * s.pulse);
                self.amb_glow(x, s.h * (0.12 + 0.05 * f), rx, ry, *t, 0.075 + 0.03 * s.pulse);
            }
        }
        self.amb_vgrad(0., s.w, 0., s.h * 0.4, [0.4, 1., 0.8], 0.05, 0.);
    }

    /// 1: dark tint with two glowing neon tubes and a drifting magenta and cyan haze.
    fn amb_neon(&self, s: &Scene) {
        let a = lift(s.acc, 0.1);
        let b = mix([0.1, 0.9, 1.], s.acc, 0.2);
        self.amb_fill(rect(0., 0., s.w, s.h), rgba(0.01, 0., 0.04, 0.38));
        self.amb_glow(s.w * (0.2 + 0.05 * s.p.sin()), s.h * 0.8, s.w * 0.35, s.h * 0.3, a, 0.1);
        self.amb_glow(s.w * (0.82 + 0.04 * s.p.cos()), s.h * 0.2, s.w * 0.3, s.h * 0.3, b, 0.1);
        let flicker = 0.85 + 0.15 * (s.p * 12.).sin().max(0.);
        let lvl = (0.5 + 0.35 * s.pulse) * flicker;
        for (y, c) in [(s.h * 0.06, a), (s.h * 0.94, b)] {
            for i in 0..6 {
                let t = 1. + i as f32 * 5. * s.u;
                self.amb_fill(
                    rect(s.w * 0.06, y - t, s.w * 0.94, y + t),
                    col(c, 0.035 * lvl),
                );
            }
            self.amb_fill(rect(s.w * 0.06, y - 1.5, s.w * 0.94, y + 1.5), col(lift(c, 0.5), lvl * 0.8));
        }
    }

    /// 2: almost nothing: a faint accent drift and one hairline.
    fn amb_minimal(&self, s: &Scene) {
        let x = s.w * (0.5 + 0.1 * s.p.sin());
        self.amb_glow(x, s.h * 0.5, s.w * 0.5, s.h * 0.5, s.acc, 0.05 + 0.02 * s.pulse);
        self.amb_fill(rect(s.w * 0.08, s.h * 0.92, s.w * 0.92, s.h * 0.92 + 1.), white(0.1));
    }

    /// 3: stage spotlights sweeping in pink, cyan and violet, with a pulsing floor glow.
    fn amb_karaoke(&self, s: &Scene) {
        let tones = [
            mix(s.acc, [1., 0.24, 0.55], 0.5),
            [0.37, 0.88, 1.],
            [0.7, 0.55, 1.],
        ];
        self.amb_fill(rect(0., 0., s.w, s.h), rgba(0.03, 0., 0.06, 0.3));
        for i in 0..6 {
            let t = tones[i % 3];
            let f = i as f32;
            let ox = s.w * (0.08 + 0.168 * f);
            let ang = 14. * (s.p * (1. + (i % 2) as f32) + f * 1.1).sin();
            let len = s.h * 1.4;
            for k in 0..3 {
                let wd = (46. + k as f32 * 38.) * s.u;
                self.amb_slab(
                    ox + (ang.to_radians()).sin() * len * 0.5,
                    len * 0.5 - s.h * 0.1,
                    wd,
                    len,
                    ang,
                    col(t, 0.022 + 0.01 * s.pulse),
                );
            }
            self.amb_glow(ox, -s.h * 0.02, 70. * s.u, 40. * s.u, lift(t, 0.4), 0.3);
        }
        self.amb_glow(s.w * 0.5, s.h * 1.02, s.w * 0.55, s.h * 0.22, tones[0], 0.14 + 0.08 * s.pulse);
    }

    /// 4: crimson dark, tall arched windows of dim light and flickering candles.
    fn amb_gothic(&self, s: &Scene) {
        let red = mix(s.acc, [0.75, 0.08, 0.1], 0.7);
        self.amb_fill(rect(0., 0., s.w, s.h), rgba(0.07, 0.0, 0.02, 0.45));
        for i in 0..5 {
            let cx = s.w * (0.1 + 0.2 * i as f32);
            let ww = s.w * 0.075;
            let top = s.h * 0.12;
            let c = col(red, 0.05 + 0.02 * s.pulse);
            self.amb_fill(rect(cx - ww, top + ww, cx + ww, s.h * 0.78), c);
            self.amb_disc(cx, top + ww, ww, ww, c);
            self.amb_fill(rect(cx - 2., top, cx + 2., s.h * 0.78), rgba(0., 0., 0., 0.35));
        }
        for i in 0..4u32 {
            let x = s.w * (0.07 + 0.286 * i as f32);
            let fl = 0.7 + 0.3 * (s.p * (6. + i as f32 * 2.) + i as f32 * 2.).sin();
            self.amb_glow(x, s.h * 0.9, 150. * s.u, 190. * s.u, [1., 0.55, 0.2], 0.16 * fl);
            self.amb_disc(x, s.h * 0.9, 3. * s.u, 8. * s.u * fl, col([1., 0.85, 0.5], 0.7));
        }
        self.amb_vgrad(0., s.w, s.h * 0.7, s.h, [0., 0., 0.], 0., 0.28);
    }

    /// 5: cold grey moon, slow fog, black spruce silhouettes.
    fn amb_black_metal(&self, s: &Scene) {
        let moon = [0.78, 0.82, 0.88];
        self.amb_fill(rect(0., 0., s.w, s.h), rgba(0.02, 0.025, 0.035, 0.5));
        self.amb_glow(s.w * 0.78, s.h * 0.2, s.h * 0.34, s.h * 0.34, moon, 0.1);
        self.amb_disc(s.w * 0.78, s.h * 0.2, s.h * 0.045, s.h * 0.045, col(moon, 0.35));
        for i in 0..4 {
            let f = i as f32;
            let x = s.w * (0.5 + 0.35 * (s.p + f * 1.7).sin());
            self.amb_glow(x, s.h * (0.55 + 0.1 * f), s.w * 0.45, s.h * 0.07, [0.6, 0.65, 0.72], 0.06);
        }
        for i in 0..40u32 {
            let x = s.w * i as f32 / 40.;
            let th = s.h * (0.1 + 0.14 * hash(i));
            let bw = s.w / 40. * 0.55;
            self.amb_fill(rect(x, s.h - th, x + bw * 0.12, s.h), rgba(0., 0., 0., 0.8));
            for k in 0..4 {
                let y = s.h - th + th * 0.22 * k as f32;
                let hw = bw * (0.15 + 0.2 * k as f32);
                self.amb_fill(rect(x + bw * 0.06 - hw, y, x + bw * 0.06 + hw, y + th * 0.12), rgba(0., 0., 0., 0.8));
            }
        }
        self.amb_fill(rect(0., 0., s.w, s.h), rgba(0.8, 0.85, 1., 0.012 * s.pulse));
    }

    /// 6: warm amber bokeh drifting over a brass glow.
    fn amb_lounge(&self, s: &Scene) {
        let amber = [1., 0.62, 0.2];
        let brass = [0.9, 0.7, 0.3];
        self.amb_fill(rect(0., 0., s.w, s.h), rgba(0.1, 0.03, 0.0, 0.3));
        self.amb_glow(s.w * 0.5, s.h * 1.05, s.w * 0.6, s.h * 0.4, amber, 0.2 + 0.06 * s.pulse);
        for i in 0..16u32 {
            let f = i as f32;
            let r = (26. + 70. * hash(i + 3)) * s.u;
            let x = s.w * (hash(i) + 0.03 * (s.p + f).sin());
            let y = s.h * (hash(i + 40) + 0.035 * (s.p * 2. + f * 1.3).cos());
            let c = if i % 3 == 0 { brass } else { amber };
            self.amb_disc(x, y, r, r, col(c, 0.028 + 0.012 * s.pulse));
            self.amb_ring(x, y, r, 1.2, col(c, 0.05));
        }
    }

    /// 7: phosphor terminal: scanlines, a rolling bar, a dim grid and a screen glow.
    fn amb_retro(&self, s: &Scene) {
        let g = mix([1., 0.69, 0.], s.acc, 0.35);
        self.amb_fill(rect(0., 0., s.w, s.h), rgba(0.02, 0.012, 0., 0.5));
        self.amb_glow(s.w * 0.5, s.h * 0.5, s.w * 0.6, s.h * 0.6, g, 0.07 + 0.04 * s.pulse);
        let step = 5. * s.u.max(0.8);
        let n = (s.h / step) as u32 + 1;
        for i in 0..n {
            let y = i as f32 * step;
            self.amb_fill(rect(0., y, s.w, y + step * 0.4), rgba(0., 0., 0., 0.12));
        }
        let by = cycle(0., 2., s.p) * (s.h * 1.3) - s.h * 0.15;
        self.amb_vgrad(0., s.w, by - s.h * 0.08, by, g, 0., 0.05);
        self.amb_vgrad(0., s.w, by, by + s.h * 0.08, g, 0.05, 0.);
        for i in 1..12 {
            let x = s.w * i as f32 / 12.;
            self.amb_fill(rect(x, 0., x + 1., s.h), col(g, 0.025));
        }
    }

    /// 8: striped sun over a perspective grid that scrolls toward the viewer.
    fn amb_synthwave(&self, s: &Scene) {
        let hor = s.h * 0.62;
        let pink = mix(s.acc, [1., 0.2, 0.6], 0.6);
        let cyan = [0.2, 0.85, 1.];
        self.amb_fill(rect(0., 0., s.w, s.h), rgba(0.04, 0., 0.1, 0.4));
        self.amb_vgrad(0., s.w, 0., hor, [0.6, 0.15, 0.7], 0., 0.14);
        let sr = s.h * 0.19;
        self.amb_glow(s.w * 0.5, hor - sr * 0.2, sr * 1.8, sr * 1.6, [1., 0.4, 0.5], 0.14 + 0.06 * s.pulse);
        // Sun body in horizontal slices, with gaps that widen toward the horizon.
        let slices = 18;
        for i in 0..slices {
            let t = i as f32 / slices as f32;
            let y = hor - sr * 2. * (1. - t);
            let yc = (y - (hor - sr)).abs().min(sr);
            let half = (sr * sr - yc * yc).max(0.).sqrt();
            let gap = if t > 0.45 { (t - 0.45) * 0.9 } else { 0. };
            let sh = sr * 2. / slices as f32 * (1. - gap);
            if y + sh <= hor {
                let c = mix([1., 0.8, 0.3], pink, t);
                self.amb_fill(rect(s.w * 0.5 - half, y, s.w * 0.5 + half, y + sh), col(c, 0.28));
            }
        }
        self.amb_fill(rect(0., hor, s.w, s.h), rgba(0.02, 0., 0.06, 0.55));
        // Horizontal grid lines in perspective, scrolling once per loop step.
        let sc = cycle(0., 3., s.p);
        for i in 0..12 {
            let t = ((i as f32 + sc) / 12.).powf(2.2);
            let y = hor + (s.h - hor) * t;
            self.amb_fill(rect(0., y, s.w, y + 1. + 2. * t), col(cyan, 0.05 + 0.12 * t));
        }
        // Vertical lines converge on the horizon centre.
        for i in -10..=10 {
            let slope = i as f32 * 0.14;
            let len = (s.h - hor) * 1.1;
            let dx = slope * (s.h - hor);
            let deg = (dx / (s.h - hor)).atan().to_degrees();
            self.amb_slab(
                s.w * 0.5 + dx * 0.5,
                hor + (s.h - hor) * 0.5,
                1.4,
                len,
                -deg,
                col(cyan, 0.08),
            );
        }
        self.amb_fill(rect(0., hor - 1., s.w, hor + 1.), col(pink, 0.4 + 0.2 * s.pulse));
    }

    /// 9: paper tone, a slow ensō ring and ripples of ink.
    fn amb_zen(&self, s: &Scene) {
        let ink = [0.06, 0.07, 0.07];
        let cx = s.w * 0.5;
        let cy = s.h * 0.5;
        let r = s.h * (0.3 + 0.01 * s.p.sin() + 0.015 * s.pulse);
        self.amb_fill(rect(0., 0., s.w, s.h), rgba(0.85, 0.82, 0.72, 0.04));
        for i in 0..9 {
            let a = 0.06 * (1. - i as f32 / 9.);
            self.amb_ring(cx, cy, r + i as f32 * 1.6 * s.u, 5. * s.u, col(ink, a));
        }
        for i in 0..3 {
            let t = cycle(i as f32 / 3., 1., s.p);
            self.amb_ring(cx, cy, r * (1. + 0.6 * t), 1.4, col(s.acc, 0.12 * (1. - t)));
        }
        self.amb_glow(s.w * 0.15, s.h * 0.85, s.w * 0.3, s.h * 0.2, ink, 0.1);
    }

    /// 10: banded horizon, low sun and long cloud streaks.
    fn amb_sunset(&self, s: &Scene) {
        let hor = s.h * 0.68;
        let top = [0.25, 0.12, 0.4];
        let mid = mix(s.acc, [1., 0.38, 0.35], 0.6);
        let low = [1., 0.7, 0.3];
        self.amb_vgrad(0., s.w, 0., hor * 0.6, top, 0.24, 0.12);
        self.amb_vgrad(0., s.w, hor * 0.6, hor, mix(mid, low, 0.4), 0.12, 0.26);
        let sy = hor - s.h * 0.02 + s.h * 0.01 * s.p.sin();
        self.amb_glow(s.w * 0.5, sy, s.w * 0.4, s.h * 0.35, low, 0.2 + 0.05 * s.pulse);
        self.amb_disc(s.w * 0.5, sy, s.h * 0.08, s.h * 0.08, col([1., 0.85, 0.5], 0.32));
        for i in 0..5u32 {
            let f = i as f32;
            let x = s.w * (cycle(hash(i), 1., s.p) * 1.5 - 0.25);
            let y = s.h * (0.15 + 0.1 * f);
            self.amb_glow(x, y, s.w * 0.22, s.h * 0.018, mix(mid, [1., 0.8, 0.8], 0.4), 0.14);
        }
        self.amb_fill(rect(0., hor, s.w, s.h), rgba(0.08, 0.03, 0.12, 0.45));
        for i in 0..10 {
            let t = i as f32 / 10.;
            let y = hor + (s.h - hor) * t * t;
            self.amb_fill(rect(0., y, s.w, y + 1.5), col(low, 0.05 * (1. - t)));
        }
    }

    /// 11: deep blue night, a pale moon and twinkling stars.
    fn amb_midnight(&self, s: &Scene) {
        self.amb_fill(rect(0., 0., s.w, s.h), rgba(0.01, 0.02, 0.1, 0.45));
        self.amb_vgrad(0., s.w, 0., s.h, [0.1, 0.15, 0.4], 0.15, 0.0);
        let mx = s.w * 0.82;
        let my = s.h * 0.18;
        self.amb_glow(mx, my, s.h * 0.3, s.h * 0.3, [0.6, 0.7, 1.], 0.12);
        self.amb_disc(mx, my, s.h * 0.05, s.h * 0.05, col([0.9, 0.93, 1.], 0.34));
        self.amb_disc(mx + s.h * 0.02, my - s.h * 0.008, s.h * 0.044, s.h * 0.044, rgba(0.02, 0.03, 0.12, 0.6));
        for i in 0..70u32 {
            let x = s.w * hash(i + 7);
            let y = s.h * hash(i + 91) * 0.85;
            let k = 2. + (i % 5) as f32;
            let tw = 0.5 + 0.5 * (s.p * k + i as f32).sin();
            let r = (0.8 + 1.6 * hash(i + 5)) * s.u;
            self.amb_disc(x, y, r, r, col([0.85, 0.9, 1.], (0.12 + 0.4 * tw) * (0.7 + 0.3 * s.pulse)));
        }
        self.amb_glow(s.w * 0.2, s.h * 0.95, s.w * 0.5, s.h * 0.2, [0.2, 0.3, 0.7], 0.12);
    }

    /// 12: pink and cyan dusk, a banded sun, floating shapes and a pastel floor.
    fn amb_vaporwave(&self, s: &Scene) {
        let pink = [1., 0.45, 0.8];
        let cyan = [0.35, 0.95, 1.];
        let vio = [0.6, 0.45, 1.];
        self.amb_vgrad(0., s.w, 0., s.h, vio, 0.18, 0.04);
        self.amb_vgrad(0., s.w, s.h * 0.55, s.h, pink, 0., 0.14);
        let sx = s.w * 0.5;
        let sy = s.h * 0.4 + s.h * 0.012 * s.p.sin();
        let r = s.h * 0.2;
        for i in 0..12 {
            let t = i as f32 / 12.;
            let y0 = sy - r + 2. * r * t;
            let yc = (y0 + r / 12. - sy).abs().min(r);
            let half = (r * r - yc * yc).max(0.).sqrt();
            let gap = if t > 0.5 { (t - 0.5) * 0.9 } else { 0. };
            self.amb_fill(
                rect(sx - half, y0, sx + half, y0 + 2. * r / 12. * (1. - gap)),
                col(mix([1., 0.85, 0.4], pink, t), 0.22 + 0.06 * s.pulse),
            );
        }
        for i in 0..5u32 {
            let f = i as f32;
            let x = s.w * (0.1 + 0.2 * f + 0.02 * (s.p + f).sin());
            let y = s.h * (0.2 + 0.5 * hash(i + 21) + 0.03 * (s.p * 2. + f).cos());
            let c = if i % 2 == 0 { cyan } else { pink };
            self.amb_ring(x, y, (24. + 30. * hash(i + 2)) * s.u, 2. * s.u, col(c, 0.2));
        }
        for i in 0..9 {
            let y = s.h * 0.75 + (s.h * 0.25) * (i as f32 / 9.).powi(2);
            self.amb_fill(rect(0., y, s.w, y + 1.5), col(cyan, 0.12));
        }
    }

    /// 13: deep water: caustic light bands from above, drifting plankton and bubbles.
    fn amb_ocean(&self, s: &Scene) {
        let aqua = mix(s.acc, [0.37, 0.83, 1.], 0.6);
        let teal = [0.2, 0.85, 0.75];
        self.amb_fill(rect(0., 0., s.w, s.h), rgba(0.0, 0.05, 0.12, 0.4));
        self.amb_vgrad(0., s.w, 0., s.h, aqua, 0.14, 0.0);
        for i in 0..7u32 {
            let f = i as f32;
            let x = s.w * (0.05 + 0.15 * f) + s.w * 0.03 * (s.p + f * 1.4).sin();
            let ang = 12. * (s.p * 2. + f).sin() - 8.;
            self.amb_slab(x, s.h * 0.3, (50. + 30. * hash(i)) * s.u, s.h * 0.9, ang, col(aqua, 0.04 + 0.015 * s.pulse));
        }
        for i in 0..4u32 {
            let f = i as f32;
            let y = s.h * (0.25 + 0.2 * f) + s.h * 0.015 * (s.p * 3. + f).sin();
            self.amb_glow(s.w * (0.3 + 0.4 * (s.p + f * 2.).sin().abs()), y, s.w * 0.4, s.h * 0.02, teal, 0.08);
        }
        for i in 0..26u32 {
            let k = 1. + (i % 3) as f32;
            let t = cycle(hash(i + 9), k, s.p);
            let y = s.h * (1.05 - 1.1 * t);
            let x = s.w * hash(i) + 14. * s.u * (s.p * 4. + i as f32).sin();
            let r = (2. + 5. * hash(i + 50)) * s.u;
            self.amb_ring(x, y, r, 1.1, col([0.8, 0.95, 1.], 0.2));
        }
        self.amb_glow(s.w * 0.5, s.h * 1.1, s.w * 0.6, s.h * 0.2, [0.7, 0.2, 0.9], 0.07 + 0.04 * s.pulse);
    }

    /// 14: slanted rain over a grey blue dark, with ripples on the floor.
    fn amb_rain(&self, s: &Scene) {
        let blue = mix([0.55, 0.7, 0.85], s.acc, 0.2);
        self.amb_fill(rect(0., 0., s.w, s.h), rgba(0.02, 0.04, 0.07, 0.42));
        self.amb_vgrad(0., s.w, 0., s.h * 0.5, [0.35, 0.45, 0.55], 0.1, 0.);
        for i in 0..90u32 {
            let k = 14. + (i % 7) as f32 * 2.;
            let t = cycle(hash(i + 1), k, s.p);
            let len = (40. + 70. * hash(i + 30)) * s.u;
            let y = -len + t * (s.h + len * 2.);
            let x = s.w * hash(i + 60) - y * 0.2;
            let near = hash(i + 80);
            let a = (0.05 + 0.1 * near) * (0.8 + 0.4 * s.pulse);
            self.amb_slab(x, y, (1. + near) * s.u.max(0.8), len, 11., col(blue, a));
        }
        for i in 0..8u32 {
            let t = cycle(hash(i + 100), 6., s.p);
            let x = s.w * hash(i + 120);
            let y = s.h * (0.8 + 0.18 * hash(i + 140));
            unsafe {
                self.brush.SetColor(&col(blue, 0.16 * (1. - t)));
                self.rt.DrawEllipse(
                    &D2D1_ELLIPSE {
                        point: pt(x, y),
                        radiusX: (8. + 70. * t) * s.u,
                        radiusY: (3. + 20. * t) * s.u,
                    },
                    &self.brush,
                    1.2,
                    None,
                );
            }
        }
        self.amb_vgrad(0., s.w, s.h * 0.75, s.h, blue, 0., 0.08);
    }
}
