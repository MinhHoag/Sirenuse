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
        let mut ui = s.clone();
        ui.typography.font_family = "Segoe UI".into();
        ui.typography.font_weight = 600;
        let width = self.lyric_layout(text, size, &ui, 10000.)?.1.width.ceil() + 3.;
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
        audio: &AudioState,
    ) -> Result<()> {
        for (i, &(x, y, w, h, _)) in BUTTONS[..MENU_START].iter().enumerate() {
            let (x, y) = (c.x + x + w / 2., y + h / 2.);
            let active = i == SPEAKER && self.audio_open;
            if i == 1 || active || hover.0 == Some(i) || hover.1 == Some(i) {
                unsafe {
                    let b = &self.lyric_brushes[0];
                    b.SetColor(&color(
                        1.,
                        1.,
                        1.,
                        if hover.1 == Some(i) {
                            0.25
                        } else if active {
                            if hover.0 == Some(i) { 0.24 } else { 0.18 }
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
            self.control(rt, i, x, y, playing, audio)?;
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
                let label = if label == "Detach pill" && s.behavior.floating { "Attach to top" } else { label };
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

    fn speaker_icon(
        &self,
        rt: &ID2D1RenderTarget,
        x: f32,
        y: f32,
        muted: bool,
        level: f32,
        brush: &ID2D1SolidColorBrush,
        stroke: &ID2D1StrokeStyle1,
    ) -> Result<()> {
        unsafe {
            // Speaker body + cone
            self.polygon(
                rt,
                &[
                    Vector2 { X: x - 7.5, Y: y - 2.6 },
                    Vector2 { X: x - 4.2, Y: y - 2.6 },
                    Vector2 { X: x - 0.5, Y: y - 6.0 },
                    Vector2 { X: x - 0.5, Y: y + 6.0 },
                    Vector2 { X: x - 4.2, Y: y + 2.6 },
                    Vector2 { X: x - 7.5, Y: y + 2.6 },
                ],
                brush,
            )?;
            if muted {
                rt.DrawLine(
                    Vector2 { X: x + 2.2, Y: y - 3.2 },
                    Vector2 { X: x + 7.6, Y: y + 3.2 },
                    brush,
                    1.6,
                    stroke,
                );
                rt.DrawLine(
                    Vector2 { X: x + 7.6, Y: y - 3.2 },
                    Vector2 { X: x + 2.2, Y: y + 3.2 },
                    brush,
                    1.6,
                    stroke,
                );
            } else {
                let waves = if level <= 0.005 {
                    0
                } else if level < 0.45 {
                    1
                } else {
                    2
                };
                for w in 0..waves {
                    let r = 3.2 + w as f32 * 3.0;
                    let path = self.factory.CreatePathGeometry()?;
                    let sink = path.Open()?;
                    let a0 = -0.68f32;
                    let a1 = 0.68f32;
                    sink.BeginFigure(
                        Vector2 {
                            X: x + 0.5 + r * a0.cos(),
                            Y: y + r * a0.sin(),
                        },
                        D2D1_FIGURE_BEGIN_HOLLOW,
                    );
                    sink.AddArc(&D2D1_ARC_SEGMENT {
                        point: Vector2 {
                            X: x + 0.5 + r * a1.cos(),
                            Y: y + r * a1.sin(),
                        },
                        size: D2D_SIZE_F { width: r, height: r },
                        rotationAngle: 0.,
                        sweepDirection: D2D1_SWEEP_DIRECTION_CLOCKWISE,
                        arcSize: D2D1_ARC_SIZE_SMALL,
                    });
                    sink.EndFigure(D2D1_FIGURE_END_OPEN);
                    sink.Close()?;
                    rt.DrawGeometry(&path, brush, 1.5, stroke);
                }
            }
        }
        Ok(())
    }

    pub(super) fn audio_tab(
        &self,
        rt: &ID2D1RenderTarget,
        c: Capsule,
        s: &Settings,
        alpha: f32,
        audio: &AudioState,
        hover: (Option<AudioHit>, Option<AudioHit>),
    ) -> Result<()> {
        let layout = AudioTabLayout::compute(c);
        let tab_clip = rect(
            layout.divider_x - 1.,
            0.,
            (c.x + c.w - layout.divider_x + 1.).max(1.),
            c.h,
        );
        unsafe {
            rt.PushAxisAlignedClip(&tab_clip, D2D1_ANTIALIAS_MODE_ALIASED);
            let b = &self.lyric_brushes[0];
            // Vertical divider separating main drawer and audio side tab.
            b.SetColor(&color(1., 1., 1., 0.12 * alpha));
            rt.FillRectangle(&rect(layout.divider_x, 18., 1., (c.h - 36.).max(1.)), b);

            if alpha <= 0.02 {
                rt.PopAxisAlignedClip();
                return Ok(());
            }

            let stroke = self.factory.CreateStrokeStyle(
                &D2D1_STROKE_STYLE_PROPERTIES1 {
                    startCap: D2D1_CAP_STYLE_ROUND,
                    endCap: D2D1_CAP_STYLE_ROUND,
                    lineJoin: D2D1_LINE_JOIN_ROUND,
                    ..Default::default()
                },
                None,
            )?;

            // Section 1: Volume header
            self.text_styled(
                "Volume",
                layout.vol_header,
                11.,
                self.warm_color(0.58 * alpha),
                s,
                DWRITE_TEXT_ALIGNMENT_LEADING,
            )?;
            if audio.volume_available {
                let pct = format!("{}%", (audio.level * 100.).round() as u32);
                let readout = if audio.muted { "Muted" } else { pct.as_str() };
                let readout_color = if audio.muted {
                    color(0.96, 0.56, 0.57, 0.94 * alpha)
                } else {
                    self.warm_color(0.92 * alpha)
                };
                self.text_trailing(readout, layout.vol_header, 11., readout_color, s)?;

                // Mute button
                let mute_hover = hover.0 == Some(AudioHit::Mute);
                let mute_pressed = hover.1 == Some(AudioHit::Mute);
                if audio.muted {
                    b.SetColor(&color(
                        0.92,
                        0.36,
                        0.38,
                        (if mute_pressed {
                            0.34
                        } else if mute_hover {
                            0.28
                        } else {
                            0.20
                        }) * alpha,
                    ));
                    rt.FillRoundedRectangle(
                        &D2D1_ROUNDED_RECT {
                            rect: layout.mute_btn,
                            radiusX: 7.,
                            radiusY: 7.,
                        },
                        b,
                    );
                } else if mute_hover || mute_pressed {
                    b.SetColor(&color(
                        1.,
                        1.,
                        1.,
                        (if mute_pressed { 0.22 } else { 0.14 }) * alpha,
                    ));
                    rt.FillRoundedRectangle(
                        &D2D1_ROUNDED_RECT {
                            rect: layout.mute_btn,
                            radiusX: 7.,
                            radiusY: 7.,
                        },
                        b,
                    );
                }
                let icon_brush = rt.CreateSolidColorBrush(
                    &if audio.muted {
                        color(0.98, 0.60, 0.61, 0.96 * alpha)
                    } else {
                        self.warm_color(0.90 * alpha)
                    },
                    None,
                )?;
                self.speaker_icon(
                    rt,
                    (layout.mute_btn.left + layout.mute_btn.right) * 0.5,
                    (layout.mute_btn.top + layout.mute_btn.bottom) * 0.5,
                    audio.muted,
                    audio.level,
                    &icon_brush,
                    &stroke,
                )?;

                // Volume slider track
                let tr = layout.slider_track;
                b.SetColor(&self.warm_color(0.20 * alpha));
                rt.FillRoundedRectangle(
                    &D2D1_ROUNDED_RECT {
                        rect: tr,
                        radiusX: 2.,
                        radiusY: 2.,
                    },
                    b,
                );
                let frac = audio.level.clamp(0., 1.);
                let thumb_x = tr.left + (tr.right - tr.left) * frac;
                if thumb_x > tr.left + 0.5 {
                    b.SetColor(&self.warm_color((if audio.muted { 0.36 } else { 0.88 }) * alpha));
                    rt.FillRoundedRectangle(
                        &D2D1_ROUNDED_RECT {
                            rect: D2D_RECT_F {
                                left: tr.left,
                                top: tr.top,
                                right: thumb_x.max(tr.left + 4.),
                                bottom: tr.bottom,
                            },
                            radiusX: 2.,
                            radiusY: 2.,
                        },
                        b,
                    );
                }
                let active_slider = self.volume_dragging || hover.0 == Some(AudioHit::Slider);
                let r = if active_slider { 6. } else { 5. };
                let cy = (tr.top + tr.bottom) * 0.5;
                b.SetColor(&self.warm_color((if audio.muted { 0.72 } else { 0.98 }) * alpha));
                rt.FillEllipse(
                    &D2D1_ELLIPSE {
                        point: Vector2 { X: thumb_x, Y: cy },
                        radiusX: r,
                        radiusY: r,
                    },
                    b,
                );
            } else {
                self.text_styled(
                    "Volume unavailable",
                    rect(layout.left, 38., layout.right - layout.left, 30.),
                    11.5,
                    self.warm_color(0.46 * alpha),
                    s,
                    DWRITE_TEXT_ALIGNMENT_LEADING,
                )?;
            }

            // Horizontal hairline divider
            b.SetColor(&color(1., 1., 1., 0.10 * alpha));
            rt.FillRectangle(
                &rect(layout.left, layout.h_divider_y, layout.right - layout.left, 1.),
                b,
            );

            // Section 2: Output device selector
            self.text_styled(
                "Output",
                layout.out_header,
                11.,
                self.warm_color(0.58 * alpha),
                s,
                DWRITE_TEXT_ALIGNMENT_LEADING,
            )?;

            if audio.outputs.is_empty() {
                self.text_styled(
                    "No output devices",
                    rect(layout.left, layout.out_list.top, layout.right - layout.left, 30.),
                    11.5,
                    self.warm_color(0.46 * alpha),
                    s,
                    DWRITE_TEXT_ALIGNMENT_LEADING,
                )?;
            } else {
                let scrollable = audio.outputs.len() > AUDIO_VISIBLE_ROWS;
                let check_brush = rt.CreateSolidColorBrush(&self.warm_color(0.95 * alpha), None)?;
                for i in 0..AUDIO_VISIBLE_ROWS {
                    let idx = self.audio_scroll + i;
                    let Some(item) = audio.outputs.get(idx) else {
                        break;
                    };
                    let row = layout.output_row(i, scrollable);
                    let selected = audio.selected_id.as_deref() == Some(item.id.as_str());
                    let hovered = hover.0 == Some(AudioHit::Output(idx));
                    let pressed = hover.1 == Some(AudioHit::Output(idx));

                    if selected || hovered || pressed {
                        let fill_alpha = if pressed {
                            0.20
                        } else if selected {
                            if hovered { 0.16 } else { 0.12 }
                        } else {
                            0.08
                        };
                        b.SetColor(&color(1., 1., 1., fill_alpha * alpha));
                        rt.FillRoundedRectangle(
                            &D2D1_ROUNDED_RECT {
                                rect: row,
                                radiusX: 7.,
                                radiusY: 7.,
                            },
                            b,
                        );
                    }

                    if selected {
                        let cx = row.left + 12.;
                        let cy = (row.top + row.bottom) * 0.5;
                        rt.DrawLine(
                            Vector2 { X: cx - 3.5, Y: cy + 0.2 },
                            Vector2 { X: cx - 0.8, Y: cy + 3.0 },
                            &check_brush,
                            1.6,
                            &stroke,
                        );
                        rt.DrawLine(
                            Vector2 { X: cx - 0.8, Y: cy + 3.0 },
                            Vector2 { X: cx + 4.2, Y: cy - 3.0 },
                            &check_brush,
                            1.6,
                            &stroke,
                        );
                    }

                    let text_rect = rect(
                        row.left + 24.,
                        row.top,
                        (row.right - row.left - 32.).max(1.),
                        row.bottom - row.top,
                    );
                    let text_alpha = if selected {
                        0.96
                    } else if hovered {
                        0.90
                    } else {
                        0.74
                    };
                    self.text_styled(
                        &item.name,
                        text_rect,
                        11.5,
                        self.warm_color(text_alpha * alpha),
                        s,
                        DWRITE_TEXT_ALIGNMENT_LEADING,
                    )?;
                }

                if scrollable {
                    let list_h = layout.out_list.bottom - layout.out_list.top;
                    let thumb_h =
                        (list_h * AUDIO_VISIBLE_ROWS as f32 / audio.outputs.len() as f32).max(20.);
                    let max_scroll = audio.outputs.len() - AUDIO_VISIBLE_ROWS;
                    let frac = self.audio_scroll as f32 / max_scroll.max(1) as f32;
                    let thumb_top = layout.out_list.top + (list_h - thumb_h) * frac;
                    b.SetColor(&color(1., 1., 1., 0.24 * alpha));
                    rt.FillRoundedRectangle(
                        &D2D1_ROUNDED_RECT {
                            rect: D2D_RECT_F {
                                left: layout.out_list.right - 3.5,
                                top: thumb_top,
                                right: layout.out_list.right - 0.5,
                                bottom: thumb_top + thumb_h,
                            },
                            radiusX: 1.5,
                            radiusY: 1.5,
                        },
                        b,
                    );
                }
            }

            rt.PopAxisAlignedClip();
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
        audio: &AudioState,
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
                SPEAKER => {
                    let level = if audio.volume_available {
                        audio.level
                    } else {
                        0.7
                    };
                    self.speaker_icon(rt, x, y, audio.muted, level, &brush, &stroke)?;
                }
                _ => {}
            }
        }
        Ok(())
    }
}
