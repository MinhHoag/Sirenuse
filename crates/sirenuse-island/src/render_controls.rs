use super::*;

impl Renderer {
    pub(super) fn warm_color(&self, alpha: f32) -> D2D1_COLOR_F {
        let c = self
            .palette
            .first()
            .copied()
            .unwrap_or(sirenuse_core::color_wave::Rgb {
                r: 255,
                g: 230,
                b: 205,
            });
        color(
            0.8 + c.r as f32 / 1275.,
            0.8 + c.g as f32 / 1275.,
            0.8 + c.b as f32 / 1275.,
            alpha,
        )
    }

    pub(super) fn equalizer(
        &self,
        rt: &ID2D1RenderTarget,
        x: f32,
        y: f32,
        time: f32,
        playing: bool,
    ) -> Result<()> {
        unsafe {
            let brush = rt.CreateSolidColorBrush(&self.warm_color(0.8), None)?;
            for i in 0..4 {
                let h = if playing {
                    5. + 13. * (0.5 + 0.5 * (time * (3.4 + i as f32 * 0.43) + i as f32 * 1.7).sin())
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
        s: &Settings,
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
                3 | 4 => {
                    line((-4., 0.), (4., 0.));
                    if index == 4 {
                        line((0., -4.), (0., 4.));
                    }
                }
                6 => {
                    for dy in [-5., 0., 5.] {
                        line((-7., dy), (7., dy));
                    }
                    let dy = if s.behavior.mode == sirenuse_core::settings::BehaviorMode::Classic {
                        5.
                    } else {
                        -5.
                    };
                    rt.FillEllipse(
                        &D2D1_ELLIPSE {
                            point: Vector2 {
                                X: x + 2.,
                                Y: y + dy,
                            },
                            radiusX: 2.7,
                            radiusY: 2.7,
                        },
                        &brush,
                    );
                }
                7 => {
                    for i in 0..8 {
                        let a = i as f32 * std::f32::consts::TAU / 8.;
                        line((a.cos() * 5.5, a.sin() * 5.5), (a.cos() * 8., a.sin() * 8.));
                    }
                    rt.DrawEllipse(
                        &D2D1_ELLIPSE {
                            point: Vector2 { X: x, Y: y },
                            radiusX: 5.5,
                            radiusY: 5.5,
                        },
                        &brush,
                        1.7,
                        &stroke,
                    );
                    rt.DrawEllipse(
                        &D2D1_ELLIPSE {
                            point: Vector2 { X: x, Y: y },
                            radiusX: 2.,
                            radiusY: 2.,
                        },
                        &brush,
                        1.5,
                        &stroke,
                    );
                }
                8 => {
                    for i in 0..24 {
                        let a = (i as f32 / 24. * 1.65 + 0.15) * std::f32::consts::PI;
                        let b = ((i + 1) as f32 / 24. * 1.65 + 0.15) * std::f32::consts::PI;
                        line((a.cos() * 7., a.sin() * 7.), (b.cos() * 7., b.sin() * 7.));
                    }
                    line((5., -7.), (5., -2.));
                    line((5., -2.), (0., -2.));
                }
                9 => {
                    line((-5., -5.), (5., 5.));
                    line((-5., 5.), (5., -5.));
                }
                _ => {}
            }
        }
        Ok(())
    }
}
