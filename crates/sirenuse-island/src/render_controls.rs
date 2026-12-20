use super::*;

use sirenuse_core::color_wave::Rgb;

pub(super) fn tint(s: &Settings, palette: &[Rgb]) -> D2D1_COLOR_F {
    let rgb = match s.appearance.accent {
        sirenuse_core::settings::AccentMode::Custom(rgb) => rgb,
        _ => palette.first().map_or([180, 210, 255], |c| [c.r, c.g, c.b]),
    };
    let [r, g, b] = rgb.map(|v| 0.72 + 0.28 * v as f32 / 255.);
    color(r, g, b, 1.)
}
pub(super) fn foreground(s: &Settings, palette: &[Rgb]) -> D2D1_COLOR_F {
    if s.typography.text_color == TextColorMode::White {
        color(1., 1., 1., 1.)
    } else {
        tint(s, palette)
    }
}
impl Renderer {
    pub(super) fn warm_color(&self, alpha: f32) -> D2D1_COLOR_F {
        D2D1_COLOR_F {
            a: alpha,
            ..self.ink
        }
    }

    pub(super) fn header(
        &mut self,
        rt: &ID2D1RenderTarget,
        text: &str,
        r: D2D_RECT_F,
        size: f32,
        muted: bool,
        s: &Settings,
    ) -> Result<()> {
        let width = self.lyric_layout(text, size, s, 10000.)?.1.width.ceil() + 3.;
        if width <= r.right - r.left {
            return self.text(text, r, size, muted, s);
        }
        self.marquee = true;
        let stride = width + 32.;
        let shift =
            ((self.track_entered.elapsed().as_secs_f32() * 28.) % (stride + 36.) - 36.).max(0.);
        unsafe {
            rt.PushAxisAlignedClip(&r, D2D1_ANTIALIAS_MODE_ALIASED);
        }
        let result = [0., stride].into_iter().try_for_each(|dx| {
            self.text(
                text,
                rect(r.left + dx - shift, r.top, width, r.bottom - r.top),
                size,
                muted,
                s,
            )
        });
        unsafe {
            rt.PopAxisAlignedClip();
        }
        result
    }
    pub(super) fn dots(&self, rt: &ID2D1RenderTarget, mut x: f32, y: f32) {
        let mic = self.indicators.mic.map(|active| {
            if active {
                color(1., 0.61, 0.12, 1.)
            } else {
                color(0.74, 0.76, 0.79, 1.)
            }
        });
        let camera = self.indicators.camera.then_some(color(0.26, 0.64, 1., 1.));
        let radius = (y - 0.25).min(3.25);
        for (ink, muted) in [(camera, false), (mic, self.indicators.mic == Some(false))] {
            let Some(ink) = ink else { continue };
            x -= 6.;
            unsafe {
                let b = &self.lyric_brushes[0];
                b.SetColor(&ink);
                if muted && radius >= 3. {
                    rt.FillRoundedRectangle(
                        &Capsule {
                            x: x - 1.8,
                            y: y - 5.,
                            w: 3.6,
                            h: 6.,
                            radius: 1.8,
                        }
                        .rounded(),
                        b,
                    );
                    let point = |dx, dy| Vector2 {
                        X: x + dx,
                        Y: y + dy,
                    };
                    rt.DrawLine(point(-3.5, 0.), point(0., 3.), b, 1.2, None);
                    rt.DrawLine(point(0., 3.), point(3.5, 0.), b, 1.2, None);
                    rt.DrawLine(point(0., 3.), point(0., 5.), b, 1.2, None);
                    rt.DrawLine(point(-4.5, -4.5), point(4.5, 4.5), b, 1.6, None);
                    x -= 6.;
                    continue;
                }
                rt.FillEllipse(
                    &D2D1_ELLIPSE {
                        point: Vector2 { X: x, Y: y },
                        radiusX: radius,
                        radiusY: radius,
                    },
                    b,
                );
            }
            x -= 6.;
        }
    }
    pub(super) fn waveform(&self, rt: &ID2D1RenderTarget, x: f32, y: f32, playing: bool) {
        unsafe {
            let b = &self.lyric_brushes[0];
            b.SetColor(&color(0.8, 0.8, 0.8, 0.19));
            rt.FillRectangle(&rect(x - 210., y - 0.5, 420., 1.), b);
            b.SetColor(&color(0.84, 0.86, 0.88, 0.23));
            for i in -52i32..=52 {
                let t = i.abs() as f32 / 52.;
                let band = (i as f32 * 0.31).sin().abs() * 3.;
                let k = band as usize;
                let amp = self.indicators.bands[k]
                    + (self.indicators.bands[(k + 1).min(3)] - self.indicators.bands[k])
                        * band.fract();
                let h = 2.
                    + if playing {
                        43. * (amp * 2.2).min(1.).sqrt()
                            * (1. - t * t)
                            * (0.48 + 0.52 * (i as f32 * 2.39).cos().abs())
                    } else {
                        0.
                    };
                rt.FillRoundedRectangle(
                    &Capsule {
                        x: x + i as f32 * 4. - 1.,
                        y: y - h * 0.5,
                        w: 2.,
                        h,
                        radius: 1.,
                    }
                    .rounded(),
                    b,
                );
            }
        }
    }
    pub(super) fn controls(
        &self,
        rt: &ID2D1RenderTarget,
        c: Capsule,
        hover: (Option<usize>, Option<usize>),
        playing: bool,
    ) -> Result<()> {
        for (i, &(x, y, w, h, _)) in BUTTONS[..MENU_START].iter().enumerate() {
            let (x, y) = (c.x + x + w / 2., y + h / 2.);
            if i == 1 || hover.0 == Some(i) || hover.1 == Some(i) {
                unsafe {
                    let b = &self.lyric_brushes[0];
                    b.SetColor(&color(
                        1.,
                        1.,
                        1.,
                        if hover.1 == Some(i) {
                            0.25
                        } else if hover.0 == Some(i) {
                            0.18
                        } else {
                            0.1
                        },
                    ));
                    rt.FillEllipse(
                        &D2D1_ELLIPSE {
                            point: Vector2 { X: x, Y: y },
                            radiusX: 19.,
                            radiusY: 19.,
                        },
                        b,
                    );
                }
            }
            self.control(rt, i, x, y, playing)?;
        }
        Ok(())
    }
    pub(super) fn overflow(
        &self,
        rt: &ID2D1RenderTarget,
        c: Capsule,
        hover: (Option<usize>, Option<usize>),
        s: &Settings,
    ) -> Result<()> {
        unsafe {
            let b = &self.lyric_brushes[0];
            b.SetColor(&color(0.09, 0.09, 0.1, 0.99));
            rt.FillRoundedRectangle(
                &Capsule {
                    x: c.x + 270.,
                    y: 52.,
                    w: 182.,
                    h: 136.,
                    radius: 13.,
                }
                .rounded(),
                b,
            );
            for (i, &(x, y, w, h, label)) in BUTTONS.iter().enumerate().skip(MENU_START) {
                if hover.0 == Some(i) || hover.1 == Some(i) {
                    b.SetColor(&color(1., 1., 1., 0.12));
                    rt.FillRoundedRectangle(
                        &Capsule {
                            x: c.x + x,
                            y,
                            w,
                            h,
                            radius: 9.,
                        }
                        .rounded(),
                        b,
                    );
                }
                self.text(label, rect(c.x + x + 10., y, w - 20., h), 12., false, s)?;
            }
        }
        Ok(())
    }
    pub(super) fn equalizer(
        &self,
        rt: &ID2D1RenderTarget,
        x: f32,
        y: f32,
        playing: bool,
    ) -> Result<()> {
        unsafe {
            let brush = rt.CreateSolidColorBrush(&self.warm_color(0.8), None)?;
            for i in 0..4 {
                let h = if playing {
                    3. + 17. * self.indicators.bands[i].sqrt()
                } else {
                    3.
                };
                rt.FillRoundedRectangle(
                    &Capsule {
                        x: x + i as f32 * 5.,
                        y: y - h / 2.,
                        w: 3.,
                        h,
                        radius: 1.5,
                    }
                    .rounded(),
                    &brush,
                );
            }
        }
        Ok(())
    }

    fn polygon(
        &self,
        rt: &ID2D1RenderTarget,
        points: &[Vector2],
        brush: &ID2D1SolidColorBrush,
    ) -> Result<()> {
        unsafe {
            let path = self.factory.CreatePathGeometry()?;
            let sink = path.Open()?;
            sink.BeginFigure(points[0], D2D1_FIGURE_BEGIN_FILLED);
            sink.AddLines(&points[1..]);
            sink.EndFigure(D2D1_FIGURE_END_CLOSED);
            sink.Close()?;
            rt.FillGeometry(&path, brush, None);
        }
        Ok(())
    }

    pub(super) fn control(
        &self,
        rt: &ID2D1RenderTarget,
        index: usize,
        x: f32,
        y: f32,
        playing: bool,
    ) -> Result<()> {
        unsafe {
            let brush = rt.CreateSolidColorBrush(&self.warm_color(0.85), None)?;
            let stroke = self.factory.CreateStrokeStyle(
                &D2D1_STROKE_STYLE_PROPERTIES1 {
                    startCap: D2D1_CAP_STYLE_ROUND,
                    endCap: D2D1_CAP_STYLE_ROUND,
                    lineJoin: D2D1_LINE_JOIN_ROUND,
                    ..Default::default()
                },
                None,
            )?;
            let line = |a: (f32, f32), b: (f32, f32)| {
                rt.DrawLine(
                    Vector2 {
                        X: x + a.0,
                        Y: y + a.1,
                    },
                    Vector2 {
                        X: x + b.0,
                        Y: y + b.1,
                    },
                    &brush,
                    1.7,
                    &stroke,
                )
            };
            match index {
                0 | 2 => {
                    let direction = if index == 0 { -1. } else { 1. };
                    for dx in [-4.5, 4.5] {
                        self.polygon(
                            rt,
                            &[
                                Vector2 {
                                    X: x + dx + direction * 4.5,
                                    Y: y,
                                },
                                Vector2 {
                                    X: x + dx - direction * 4.5,
                                    Y: y - 6.,
                                },
                                Vector2 {
                                    X: x + dx - direction * 4.5,
                                    Y: y + 6.,
                                },
                            ],
                            &brush,
                        )?;
                    }
                }
                1 if playing => {
                    for dx in [-5., 2.] {
                        rt.FillRoundedRectangle(
                            &Capsule {
                                x: x + dx,
                                y: y - 7.,
                                w: 4.,
                                h: 14.,
                                radius: 1.3,
                            }
                            .rounded(),
                            &brush,
                        );
                    }
                }
                1 => self.polygon(
                    rt,
                    &[
                        Vector2 {
                            X: x - 4.,
                            Y: y - 8.,
                        },
                        Vector2 { X: x + 8., Y: y },
                        Vector2 {
                            X: x - 4.,
                            Y: y + 8.,
                        },
                    ],
                    &brush,
                )?,
                MORE => {
                    for dx in [-6., 0., 6.] {
                        rt.FillEllipse(
                            &D2D1_ELLIPSE {
                                point: Vector2 { X: x + dx, Y: y },
                                radiusX: 1.8,
                                radiusY: 1.8,
                            },
                            &brush,
                        );
                    }
                }
                4 => {
                    for (dx, dy) in [(-1., -1.), (1., -1.), (-1., 1.), (1., 1.)] {
                        line((7. * dx, 7. * dy), (2. * dx, 7. * dy));
                        line((7. * dx, 7. * dy), (7. * dx, 2. * dy));
                    }
                }
                5 => {
                    rt.DrawRoundedRectangle(
                        &Capsule {
                            x: x - 9.,
                            y: y - 7.,
                            w: 18.,
                            h: 14.,
                            radius: 2.,
                        }
                        .rounded(),
                        &brush,
                        1.7,
                        None,
                    );
                    line((1., 1.), (6., 1.));
                    line((1., 4.), (6., 4.));
                }
                _ => {}
            }
        }
        Ok(())
    }
}
