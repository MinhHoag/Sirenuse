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
fn source_colors(
    is_browser: bool,
    alpha: f32,
) -> (D2D1_COLOR_F, D2D1_COLOR_F, D2D1_COLOR_F, D2D1_COLOR_F) {
    if is_browser {
        (
            color(0.38, 0.65, 0.98, alpha),
            color(0.58, 0.77, 0.99, alpha),
            color(0.38, 0.65, 0.98, 0.18 * alpha),
            color(0.38, 0.65, 0.98, 0.42 * alpha),
        )
    } else {
        (
            color(0.29, 0.87, 0.50, alpha),
            color(0.53, 0.94, 0.67, alpha),
            color(0.29, 0.87, 0.50, 0.16 * alpha),
            color(0.29, 0.87, 0.50, 0.36 * alpha),
        )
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
        for (i, &(x, y, w, h, _)) in BUTTONS[..SOURCES_TRIGGER].iter().enumerate() {
            let (x, y) = (c.x + x + w / 2., y + h / 2.);
            let active = i == SPEAKER && self.side_panel == SidePanel::Audio;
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
                    h: 168.,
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

    pub(super) fn measure_source_pill_width(&self, sources: &[MediaSourceInfo]) -> f32 {
        let active_src = sources.iter().find(|src| src.active).or_else(|| sources.first());
        let label = active_src.map_or("No source", |src| src.display_name.as_str());
        let utf: Vec<u16> = label.encode_utf16().collect();
        let measured = unsafe {
            let Ok(format) = self.write.CreateTextFormat(
                w!("Segoe UI"),
                None,
                DWRITE_FONT_WEIGHT_SEMI_BOLD,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                11.,
                w!("en-us"),
            ) else {
                return estimate_source_pill_width(sources);
            };
            let _ = format.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
            let Ok(layout) = self.write.CreateTextLayout(&utf, &format, 1000., 24.) else {
                return estimate_source_pill_width(sources);
            };
            let mut metrics = DWRITE_TEXT_METRICS::default();
            if layout.GetMetrics(&mut metrics).is_err() {
                return estimate_source_pill_width(sources);
            }
            metrics.width.max(metrics.widthIncludingTrailingWhitespace)
        };
        source_pill_width_from_text(measured, sources.len() > 1)
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn source_trigger(
        &self,
        rt: &ID2D1RenderTarget,
        c: Capsule,
        s: &Settings,
        hover: (Option<usize>, Option<usize>),
        sources: &[MediaSourceInfo],
        _pinned: Option<&str>,
        source_pill_w: f32,
    ) -> Result<()> {
        let active_src = sources.iter().find(|src| src.active).or_else(|| sources.first());
        let is_open = self.side_panel == SidePanel::Sources;
        let hovered = hover.0 == Some(SOURCES_TRIGGER);
        let pressed = hover.1 == Some(SOURCES_TRIGGER);
        let (bx, by, bw, bh) =
            button_rect_with_pill(SOURCES_TRIGGER, s.appearance.show_cover_art, source_pill_w);
        let b = &self.lyric_brushes[0];
        let stroke = unsafe {
            self.factory.CreateStrokeStyle(
                &D2D1_STROKE_STYLE_PROPERTIES1 {
                    startCap: D2D1_CAP_STYLE_ROUND,
                    endCap: D2D1_CAP_STYLE_ROUND,
                    lineJoin: D2D1_LINE_JOIN_ROUND,
                    ..Default::default()
                },
                None,
            )?
        };
        if s.appearance.show_cover_art {
            let pill = Capsule {
                x: c.x + bx,
                y: by,
                w: bw,
                h: bh,
                radius: 12.,
            };
            let (dot_col, _txt_col, fill_col, border_col) = if let Some(src) = active_src {
                source_colors(src.is_browser, 1.)
            } else {
                (
                    color(0.75, 0.78, 0.82, 0.65),
                    color(1., 1., 1., 0.85),
                    color(1., 1., 1., 0.10),
                    color(1., 1., 1., 0.18),
                )
            };
            let boost = if pressed {
                0.14
            } else if is_open || hovered {
                0.08
            } else {
                0.
            };
            unsafe {
                b.SetColor(&color(
                    fill_col.r,
                    fill_col.g,
                    fill_col.b,
                    (fill_col.a + boost).min(0.45),
                ));
                rt.FillRoundedRectangle(&pill.rounded(), b);
                b.SetColor(&border_col);
                rt.DrawRoundedRectangle(&pill.rounded(), b, 1., None);
                b.SetColor(&dot_col);
                rt.FillEllipse(
                    &D2D1_ELLIPSE {
                        point: Vector2 {
                            X: pill.x + 11.,
                            Y: pill.y + pill.h * 0.5,
                        },
                        radiusX: 3.,
                        radiusY: 3.,
                    },
                    b,
                );
            }
            let has_count = sources.len() > 1;
            let name_right = pill.x + pill.w - if has_count { 36. } else { 18. };
            let name_rect = rect(
                pill.x + 19.,
                pill.y,
                (name_right - (pill.x + 19.)).max(1.),
                pill.h,
            );
            let label = active_src.map_or("No source", |src| src.display_name.as_str());
            self.text_styled(
                label,
                name_rect,
                11.,
                self.warm_color(0.95),
                s,
                DWRITE_TEXT_ALIGNMENT_LEADING,
            )?;
            if has_count {
                let badge = Capsule {
                    x: pill.x + pill.w - 33.,
                    y: pill.y + 4.5,
                    w: 16.,
                    h: 15.,
                    radius: 6.,
                };
                unsafe {
                    b.SetColor(&color(1., 1., 1., 0.16));
                    rt.FillRoundedRectangle(&badge.rounded(), b);
                }
                self.text_styled(
                    &sources.len().min(99).to_string(),
                    rect(badge.x, badge.y, badge.w, badge.h),
                    9.5,
                    self.warm_color(0.92),
                    s,
                    DWRITE_TEXT_ALIGNMENT_CENTER,
                )?;
            }
            let cx = pill.x + pill.w - 10.;
            let cy = pill.y + pill.h * 0.5;
            unsafe {
                b.SetColor(&self.warm_color(0.76));
                let dir = if is_open { -1. } else { 1. };
                rt.DrawLine(
                    Vector2 {
                        X: cx - 1.8 * dir,
                        Y: cy - 3.2,
                    },
                    Vector2 {
                        X: cx + 1.8 * dir,
                        Y: cy,
                    },
                    b,
                    1.4,
                    &stroke,
                );
                rt.DrawLine(
                    Vector2 {
                        X: cx + 1.8 * dir,
                        Y: cy,
                    },
                    Vector2 {
                        X: cx - 1.8 * dir,
                        Y: cy + 3.2,
                    },
                    b,
                    1.4,
                    &stroke,
                );
            }
        } else {
            let cx = c.x + bx + bw * 0.5;
            let cy = by + bh * 0.5;
            if is_open || hovered || pressed {
                unsafe {
                    b.SetColor(&color(
                        1.,
                        1.,
                        1.,
                        if pressed {
                            0.25
                        } else if is_open {
                            0.20
                        } else {
                            0.16
                        },
                    ));
                    rt.FillEllipse(
                        &D2D1_ELLIPSE {
                            point: Vector2 { X: cx, Y: cy },
                            radiusX: 19.,
                            radiusY: 19.,
                        },
                        b,
                    );
                }
            }
            unsafe {
                b.SetColor(&self.warm_color(0.86));
                // Three stacked layers glyph.
                for dy in [-4., 0., 4.] {
                    let y = cy + dy;
                    rt.DrawLine(
                        Vector2 { X: cx - 7., Y: y },
                        Vector2 { X: cx, Y: y - 3. },
                        b,
                        1.4,
                        &stroke,
                    );
                    rt.DrawLine(
                        Vector2 { X: cx, Y: y - 3. },
                        Vector2 { X: cx + 7., Y: y },
                        b,
                        1.4,
                        &stroke,
                    );
                    rt.DrawLine(
                        Vector2 { X: cx - 7., Y: y },
                        Vector2 { X: cx, Y: y + 3. },
                        b,
                        1.4,
                        &stroke,
                    );
                    rt.DrawLine(
                        Vector2 { X: cx, Y: y + 3. },
                        Vector2 { X: cx + 7., Y: y },
                        b,
                        1.4,
                        &stroke,
                    );
                }
                if let Some(src) = active_src {
                    let (dot_col, _, _, _) = source_colors(src.is_browser, 1.);
                    b.SetColor(&dot_col);
                    rt.FillEllipse(
                        &D2D1_ELLIPSE {
                            point: Vector2 {
                                X: cx + 9.,
                                Y: cy - 9.,
                            },
                            radiusX: 3.5,
                            radiusY: 3.5,
                        },
                        b,
                    );
                }
            }
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn sources_tab(
        &self,
        rt: &ID2D1RenderTarget,
        c: Capsule,
        s: &Settings,
        alpha: f32,
        sources: &[MediaSourceInfo],
        pinned: Option<&str>,
        hover: (Option<SourcesHit>, Option<SourcesHit>),
    ) -> Result<()> {
        let layout = SourcesTabLayout::compute(c);
        let tab_clip = rect(
            layout.divider_x - 1.,
            0.,
            (c.x + c.w - layout.divider_x + 1.).max(1.),
            c.h,
        );
        unsafe {
            rt.PushAxisAlignedClip(&tab_clip, D2D1_ANTIALIAS_MODE_ALIASED);
            let b = &self.lyric_brushes[0];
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
            self.text_styled(
                "Media sources",
                layout.header,
                11.,
                self.warm_color(0.58 * alpha),
                s,
                DWRITE_TEXT_ALIGNMENT_LEADING,
            )?;
            let auto_active = pinned.is_none();
            let auto_hover = hover.0 == Some(SourcesHit::Auto);
            let auto_pressed = hover.1 == Some(SourcesHit::Auto);
            b.SetColor(&color(
                1.,
                1.,
                1.,
                (if auto_pressed {
                    0.26
                } else if auto_active {
                    0.18
                } else if auto_hover {
                    0.14
                } else {
                    0.07
                }) * alpha,
            ));
            let auto_rr = D2D1_ROUNDED_RECT {
                rect: layout.auto_btn,
                radiusX: 6.,
                radiusY: 6.,
            };
            rt.FillRoundedRectangle(&auto_rr, b);
            b.SetColor(&color(
                1.,
                1.,
                1.,
                (if auto_active { 0.32 } else { 0.16 }) * alpha,
            ));
            rt.DrawRoundedRectangle(&auto_rr, b, 1., None);
            self.text_styled(
                "Auto",
                layout.auto_btn,
                10.,
                self.warm_color((if auto_active { 0.96 } else { 0.78 }) * alpha),
                s,
                DWRITE_TEXT_ALIGNMENT_CENTER,
            )?;

            if sources.is_empty() {
                self.text_styled(
                    "No active media sessions",
                    rect(
                        layout.left,
                        layout.list.top,
                        layout.right - layout.left,
                        36.,
                    ),
                    11.5,
                    self.warm_color(0.48 * alpha),
                    s,
                    DWRITE_TEXT_ALIGNMENT_LEADING,
                )?;
            } else {
                let scrollable = sources.len() > SOURCES_VISIBLE_ROWS;
                for i in 0..SOURCES_VISIBLE_ROWS {
                    let idx = self.sources_scroll + i;
                    let Some(src) = sources.get(idx) else {
                        break;
                    };
                    let row = layout.row(i, scrollable);
                    let hovered = hover.0 == Some(SourcesHit::Row(idx));
                    let pressed = hover.1 == Some(SourcesHit::Row(idx));
                    let (_dot, txt_col, fill_col, border_col) =
                        source_colors(src.is_browser, alpha);
                    let row_rr = D2D1_ROUNDED_RECT {
                        rect: row,
                        radiusX: 7.,
                        radiusY: 7.,
                    };
                    if src.active {
                        b.SetColor(&fill_col);
                        rt.FillRoundedRectangle(&row_rr, b);
                        b.SetColor(&border_col);
                        rt.DrawRoundedRectangle(&row_rr, b, 1., None);
                    } else if hovered || pressed {
                        b.SetColor(&color(
                            1.,
                            1.,
                            1.,
                            (if pressed { 0.16 } else { 0.08 }) * alpha,
                        ));
                        rt.FillRoundedRectangle(&row_rr, b);
                    }
                    if src.active {
                        let check_brush = rt.CreateSolidColorBrush(&txt_col, None)?;
                        let cx = row.left + 12.;
                        let cy = (row.top + row.bottom) * 0.5;
                        rt.DrawLine(
                            Vector2 {
                                X: cx - 3.5,
                                Y: cy + 0.2,
                            },
                            Vector2 {
                                X: cx - 0.8,
                                Y: cy + 3.0,
                            },
                            &check_brush,
                            1.6,
                            &stroke,
                        );
                        rt.DrawLine(
                            Vector2 {
                                X: cx - 0.8,
                                Y: cy + 3.0,
                            },
                            Vector2 {
                                X: cx + 4.2,
                                Y: cy - 3.0,
                            },
                            &check_brush,
                            1.6,
                            &stroke,
                        );
                    }
                    let kind = if src.is_browser { "Browser" } else { "Music" };
                    let state = match src.status {
                        PlaybackStatus::Playing => "Playing",
                        PlaybackStatus::Paused => "Paused",
                        PlaybackStatus::Stopped => "Idle",
                    };
                    let badge_text = format!("{kind} \u{00B7} {state}");
                    let badge_w = if src.is_browser { 84. } else { 76. };
                    let badge = Capsule {
                        x: row.right - badge_w - 6.,
                        y: row.top + 6.,
                        w: badge_w,
                        h: 15.,
                        radius: 4.,
                    };
                    b.SetColor(&fill_col);
                    rt.FillRoundedRectangle(&badge.rounded(), b);
                    self.text_styled(
                        &badge_text,
                        rect(badge.x, badge.y, badge.w, badge.h),
                        9.2,
                        txt_col,
                        s,
                        DWRITE_TEXT_ALIGNMENT_CENTER,
                    )?;
                    self.text_styled(
                        &src.display_name,
                        rect(
                            row.left + 23.,
                            row.top + 4.,
                            (badge.x - row.left - 27.).max(1.),
                            18.,
                        ),
                        11.5,
                        self.warm_color(0.95 * alpha),
                        s,
                        DWRITE_TEXT_ALIGNMENT_LEADING,
                    )?;
                    let track_line = if src.title.is_empty() && src.artist.is_empty() {
                        "No track info".to_owned()
                    } else if src.artist.is_empty() {
                        src.title.clone()
                    } else if src.title.is_empty() {
                        src.artist.clone()
                    } else {
                        format!("{} - {}", src.title, src.artist)
                    };
                    self.text_styled(
                        &track_line,
                        rect(
                            row.left + 23.,
                            row.top + 22.,
                            (row.right - row.left - 30.).max(1.),
                            16.,
                        ),
                        10.2,
                        self.warm_color(0.58 * alpha),
                        s,
                        DWRITE_TEXT_ALIGNMENT_LEADING,
                    )?;
                }
                if scrollable {
                    let list_h = layout.list.bottom - layout.list.top;
                    let thumb_h =
                        (list_h * SOURCES_VISIBLE_ROWS as f32 / sources.len() as f32).max(20.);
                    let max_scroll = sources.len() - SOURCES_VISIBLE_ROWS;
                    let frac = self.sources_scroll as f32 / max_scroll.max(1) as f32;
                    let thumb_top = layout.list.top + (list_h - thumb_h) * frac;
                    b.SetColor(&color(1., 1., 1., 0.24 * alpha));
                    rt.FillRoundedRectangle(
                        &D2D1_ROUNDED_RECT {
                            rect: D2D_RECT_F {
                                left: layout.list.right - 3.5,
                                top: thumb_top,
                                right: layout.list.right - 0.5,
                                bottom: thumb_top + thumb_h,
                            },
                            radiusX: 1.5,
                            radiusY: 1.5,
                        },
                        b,
                    );
                }
            }
            let active_name = sources
                .iter()
                .find(|src| src.active && src.pinned)
                .map(|src| format!("Pinned to {}", src.display_name))
                .unwrap_or_else(|| "Following automatically".into());
            self.text_styled(
                &active_name,
                rect(
                    layout.left,
                    layout.footer.top,
                    (layout.footer.right - layout.footer.left - 54.).max(1.),
                    18.,
                ),
                10.,
                self.warm_color(0.46 * alpha),
                s,
                DWRITE_TEXT_ALIGNMENT_LEADING,
            )?;
            self.text_trailing(
                &format!("{} active", sources.len()),
                layout.footer,
                10.,
                self.warm_color(0.46 * alpha),
                s,
            )?;
            rt.PopAxisAlignedClip();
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
