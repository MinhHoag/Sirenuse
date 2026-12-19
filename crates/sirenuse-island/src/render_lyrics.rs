use super::*;

impl Renderer {
    fn lyric_layout(
        &self,
        text: &str,
        size: f32,
        s: &Settings,
    ) -> Result<(IDWriteTextLayout, f32)> {
        if let Some((_, _, _, _, layout, width)) =
            self.layouts.borrow().iter().find(|(t, z, w, f, _, _)| {
                t == text
                    && *z == size.to_bits()
                    && *w == s.typography.font_weight
                    && f == &s.typography.font_family
            })
        {
            return Ok((layout.clone(), *width));
        }
        unsafe {
            let family: Vec<u16> = s
                .typography
                .font_family
                .encode_utf16()
                .chain(Some(0))
                .collect();
            let format = self
                .write
                .CreateTextFormat(
                    windows::core::PCWSTR(family.as_ptr()),
                    None,
                    DWRITE_FONT_WEIGHT(s.typography.font_weight as i32),
                    DWRITE_FONT_STYLE_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    size,
                    w!("en-us"),
                )
                .or_else(|_| {
                    self.write.CreateTextFormat(
                        w!("Segoe UI"),
                        None,
                        DWRITE_FONT_WEIGHT_NORMAL,
                        DWRITE_FONT_STYLE_NORMAL,
                        DWRITE_FONT_STRETCH_NORMAL,
                        size,
                        w!("en-us"),
                    )
                })?;
            format.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
            let utf: Vec<u16> = text.encode_utf16().collect();
            let layout = self
                .write
                .CreateTextLayout(&utf, &format, 32768., size * 1.5)?;
            let mut metrics = DWRITE_TEXT_METRICS::default();
            layout.GetMetrics(&mut metrics)?;
            let width = metrics.widthIncludingTrailingWhitespace;
            let mut cache = self.layouts.borrow_mut();
            if cache.len() >= 16 {
                cache.remove(0);
            }
            cache.push((
                text.into(),
                size.to_bits(),
                s.typography.font_weight,
                s.typography.font_family.clone(),
                layout.clone(),
                width,
            ));
            Ok((layout, width))
        }
    }
    fn word_rects(
        layout: &IDWriteTextLayout,
        start: u32,
        len: u32,
    ) -> Vec<DWRITE_HIT_TEST_METRICS> {
        unsafe {
            let mut count = 0;
            let _ = layout.HitTestTextRange(start, len, 0., 0., None, &mut count);
            if count == 0 {
                return Vec::new();
            }
            let mut hits = vec![DWRITE_HIT_TEST_METRICS::default(); count as usize];
            if layout
                .HitTestTextRange(start, len, 0., 0., Some(&mut hits), &mut count)
                .is_err()
            {
                return Vec::new();
            }
            hits.truncate(count as usize);
            hits
        }
    }
    pub(super) fn draw_lyrics(
        &mut self,
        lyrics: &Lyrics,
        pos: u64,
        viewport: D2D_RECT_F,
        s: &Settings,
        time: f32,
        playing: bool,
    ) -> Result<bool> {
        let Some(index) = lyrics::active(lyrics, pos) else {
            return Ok(false);
        };
        let line = &lyrics.lines[index];
        let now = Instant::now();
        let dt = now.duration_since(self.lyric_frame).as_secs_f32();
        self.lyric_frame = now;
        if self.active_line != Some(index) {
            self.previous_line = self.active_line.and_then(|i| lyrics.lines.get(i)).cloned();
            self.line_entered = if self.active_line.is_none() || !playing {
                now - Duration::from_secs(1)
            } else {
                now
            };
            self.active_line = Some(index);
            self.pan = 0.;
        }
        let (alpha, lift) = lyrics::transition(if playing {
            self.line_entered.elapsed().as_secs_f32()
        } else {
            1.
        });
        let height = viewport.bottom - viewport.top;
        let second = lyrics::second_line(lyrics, index, s.typography.second_line);
        let bg = if s.typography.bg_vocals {
            line.bg.as_ref().map(|b| b.text.as_str())
        } else {
            None
        };
        let subtitle = second.or(bg).filter(|t| !t.is_empty());
        let two = subtitle.is_some() && height >= 30.;
        let size = s
            .typography
            .font_size
            .min(if two { height / 2.65 } else { height / 1.65 })
            .max(8.);
        let main_height = if two { height * 0.61 } else { height };
        let y = viewport.top + (main_height - size * 1.35).max(0.) * 0.5;
        unsafe {
            let rt: ID2D1RenderTarget = self.context.cast()?;
            let geometry = self
                .factory
                .CreateRoundedRectangleGeometry(&D2D1_ROUNDED_RECT {
                    rect: viewport,
                    radiusX: 5.,
                    radiusY: 5.,
                })?;
            let mut layer = D2D1_LAYER_PARAMETERS {
                contentBounds: viewport,
                geometricMask: std::mem::ManuallyDrop::new(Some(geometry.cast()?)),
                maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                maskTransform: identity(),
                opacity: 1.,
                ..Default::default()
            };
            rt.PushLayer(&layer, None);
            std::mem::ManuallyDrop::drop(&mut layer.geometricMask);
            // Always pop the text clip, including a failed DirectWrite allocation.
            let result = (|| -> Result<()> {
                if line.gap {
                    let p = lyrics::progress(pos, line.time_ms, line.end_ms);
                    let center = (viewport.left + viewport.right) * 0.5;
                    for i in 0..3 {
                        let fill = (p * 3. - i as f32).clamp(0., 1.);
                        let breath = 0.5 + 0.5 * (time * 3. - i as f32 * 0.7).sin();
                        let brush = rt.CreateSolidColorBrush(
                            &color(1., 1., 1., 0.2 + fill * 0.6 + breath * 0.12),
                            None,
                        )?;
                        rt.FillEllipse(
                            &D2D1_ELLIPSE {
                                point: Vector2 {
                                    X: center + (i as f32 - 1.) * 16.,
                                    Y: (viewport.top + viewport.bottom) * 0.5,
                                },
                                radiusX: 3. + breath * 0.5,
                                radiusY: 3. + breath * 0.5,
                            },
                            &brush,
                        );
                    }
                } else {
                    let (layout, width) = self.lyric_layout(&line.text, size, s)?;
                    let view_width = viewport.right - viewport.left;
                    if width > view_width {
                        let word = line
                            .word_index_at(pos)
                            .and_then(|i| line.words.get(i).map(|w| (i, w)));
                        let (left, right) = if let Some((i, word)) = word {
                            let start = line.words[..i]
                                .iter()
                                .map(|w| w.text.encode_utf16().count() as u32)
                                .sum();
                            let hits = Self::word_rects(
                                &layout,
                                start,
                                word.text.encode_utf16().count() as u32,
                            );
                            hits.first().map_or((0., 0.), |h| {
                                if h.width > view_width - 32. {
                                    let sung = h.left
                                        + lyrics::progress(pos, word.time_ms, word.end_ms)
                                            * h.width;
                                    (sung, sung + size)
                                } else {
                                    (h.left, h.left + h.width)
                                }
                            })
                        } else {
                            let x = lyrics::progress(pos, line.time_ms, line.end_ms) * width;
                            (x, x + size)
                        };
                        let target = lyrics::pan_target(width, view_width, left, right);
                        self.pan = if !playing {
                            target
                        } else {
                            ease(self.pan, target, dt)
                        };
                        // Snap only when interpolation would hide a newly active word.
                        if right - self.pan > view_width {
                            self.pan = (right - view_width + 8.).min((width - view_width).max(0.));
                        }
                        if left < self.pan {
                            self.pan = left.max(0.);
                        }
                    } else {
                        self.pan = 0.;
                    }
                    if alpha < 1. {
                        if let Some(previous) = &self.previous_line {
                            if !previous.gap {
                                self.draw_lyric_line(
                                    previous,
                                    viewport,
                                    y - (10. - lift),
                                    size,
                                    s,
                                    pos,
                                    time,
                                    1. - alpha,
                                    0.,
                                )?;
                            }
                        }
                    }
                    self.draw_lyric_line(
                        line,
                        viewport,
                        y + lift,
                        size,
                        s,
                        pos,
                        time,
                        alpha,
                        self.pan,
                    )?;
                    if two {
                        let sub = subtitle.unwrap();
                        let (layout, width) = self.lyric_layout(sub, (size * 0.72).max(8.), s)?;
                        let brush =
                            rt.CreateSolidColorBrush(&color(1., 1., 1., 0.55 * alpha), None)?;
                        rt.DrawTextLayout(
                            Vector2 {
                                X: viewport.left + ((view_width - width) * 0.5).max(0.),
                                Y: viewport.top + main_height,
                            },
                            &layout,
                            &brush,
                            D2D1_DRAW_TEXT_OPTIONS_NONE,
                        );
                    }
                }
                Ok(())
            })();
            rt.PopLayer();
            result?;
        }
        Ok(true)
    }
    #[allow(clippy::too_many_arguments)]
    fn draw_lyric_line(
        &self,
        line: &Line,
        viewport: D2D_RECT_F,
        y: f32,
        size: f32,
        s: &Settings,
        pos: u64,
        time: f32,
        alpha: f32,
        pan: f32,
    ) -> Result<()> {
        unsafe {
            let rt: ID2D1RenderTarget = self.context.cast()?;
            let (layout, width) = self.lyric_layout(&line.text, size, s)?;
            let available = (viewport.right - viewport.left - width).max(0.);
            let align =
                if s.typography.duet_colors && line.singer == sirenuse_core::model::Singer::Right {
                    TextAlign::Right
                } else {
                    s.typography.text_align
                };
            let x = viewport.left - pan
                + match align {
                    TextAlign::Left => 0.,
                    TextAlign::Center => available * 0.5,
                    TextAlign::Right => available,
                };
            let origin = Vector2 { X: x, Y: y };
            let rgb = match s.appearance.accent {
                sirenuse_core::settings::AccentMode::Custom(rgb) => rgb,
                _ => self
                    .palette
                    .first()
                    .map_or([180, 210, 255], |c| [c.r, c.g, c.b]),
            };
            let accent = color(
                0.45 + rgb[0] as f32 / 255. * 0.55,
                0.45 + rgb[1] as f32 / 255. * 0.55,
                0.45 + rgb[2] as f32 / 255. * 0.55,
                alpha,
            );
            let tinted = s.typography.text_color != TextColorMode::White
                || (s.typography.duet_colors && line.singer == sirenuse_core::model::Singer::Right);
            let hi = if tinted {
                accent
            } else {
                color(1., 1., 1., alpha)
            };
            let bright = rt.CreateSolidColorBrush(&hi, None)?;
            if !s.typography.word_by_word || line.words.is_empty() {
                if s.typography.text_color == TextColorMode::AlbumGradient {
                    let stops: Vec<_> = sirenuse_core::color_wave::gradient_stops(&self.palette)
                        .iter()
                        .map(|(position, c)| D2D1_GRADIENT_STOP {
                            position: *position,
                            color: color(
                                0.45 + c.r as f32 / 255. * 0.55,
                                0.45 + c.g as f32 / 255. * 0.55,
                                0.45 + c.b as f32 / 255. * 0.55,
                                alpha,
                            ),
                        })
                        .collect();
                    let stops = rt.CreateGradientStopCollection(
                        &stops,
                        D2D1_GAMMA_2_2,
                        D2D1_EXTEND_MODE_CLAMP,
                    )?;
                    let brush = rt.CreateLinearGradientBrush(
                        &D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                            startPoint: origin,
                            endPoint: Vector2 {
                                X: x + width.max(1.),
                                Y: y,
                            },
                        },
                        None,
                        &stops,
                    )?;
                    rt.DrawTextLayout(origin, &layout, &brush, D2D1_DRAW_TEXT_OPTIONS_NONE);
                } else {
                    rt.DrawTextLayout(origin, &layout, &bright, D2D1_DRAW_TEXT_OPTIONS_NONE);
                }
                return Ok(());
            }
            let mut base = identity();
            rt.GetTransform(&mut base);
            let mut start = 0u32;
            for (i, word) in line.words.iter().enumerate() {
                let len = word.text.encode_utf16().count() as u32;
                let p = lyrics::progress(pos, word.time_ms, word.end_ms);
                let long = word.end_ms.saturating_sub(word.time_ms) > 900;
                let split = s.typography.word_animation == WordAnimation::Typewriter
                    || (s.typography.word_animation == WordAnimation::Wave && long);
                let segments: Vec<(u32, u32, f32)> = if split {
                    let count = word.text.chars().count();
                    let wave = if s.typography.word_animation == WordAnimation::Typewriter {
                        1.1
                    } else {
                        2.6
                    };
                    let mut at = start;
                    word.text
                        .chars()
                        .enumerate()
                        .map(|(j, ch)| {
                            let n = ch.len_utf16() as u32;
                            let item = (
                                at,
                                n,
                                ((p * (count as f32 + wave) - j as f32) / wave).clamp(0., 1.),
                            );
                            at += n;
                            item
                        })
                        .collect()
                } else {
                    vec![(start, len, p)]
                };
                for (segment_start, segment_len, segment_p) in segments {
                    let frame = lyrics::word_frame(
                        s.typography.word_animation,
                        segment_p,
                        time,
                        i,
                        line.words.len(),
                        long,
                    );
                    let hits = Self::word_rects(&layout, segment_start, segment_len);
                    for hit in hits {
                        let bounds = rect(x + hit.left, y + hit.top, hit.width, hit.height);
                        let cx = bounds.left + hit.width * 0.5;
                        let cy = bounds.top + hit.height * 0.9;
                        let transform = Matrix3x2 {
                            M11: frame.x_scale,
                            M22: frame.y_scale,
                            M31: base.M31 + cx * (1. - frame.x_scale),
                            M32: base.M32 + cy * (1. - frame.y_scale) + frame.y_em * size,
                            ..Default::default()
                        };
                        rt.SetTransform(&transform);
                        rt.PushAxisAlignedClip(&bounds, D2D1_ANTIALIAS_MODE_ALIASED);
                        let result = (|| -> Result<()> {
                            let dim_alpha =
                                if s.typography.word_animation == WordAnimation::Typewriter {
                                    0.16
                                } else {
                                    0.38
                                };
                            let dim = rt.CreateSolidColorBrush(
                                &color(hi.r, hi.g, hi.b, alpha * frame.alpha * dim_alpha),
                                None,
                            )?;
                            rt.DrawTextLayout(origin, &layout, &dim, D2D1_DRAW_TEXT_OPTIONS_NONE);
                            if frame.glow > 0. {
                                let halo = rt.CreateSolidColorBrush(
                                    &color(accent.r, accent.g, accent.b, frame.glow * alpha * 0.22),
                                    None,
                                )?;
                                for (dx, dy) in [(-1.5, 0.), (1.5, 0.), (0., -1.5), (0., 1.5)] {
                                    rt.DrawTextLayout(
                                        Vector2 {
                                            X: x + dx,
                                            Y: y + dy,
                                        },
                                        &layout,
                                        &halo,
                                        D2D1_DRAW_TEXT_OPTIONS_NONE,
                                    );
                                }
                            }
                            let ink = if s.typography.word_animation == WordAnimation::Karaoke {
                                color(
                                    accent.r * 0.7 + 0.3,
                                    accent.g * 0.7 + 0.3,
                                    accent.b * 0.7 + 0.3,
                                    alpha,
                                )
                            } else if s.typography.text_color == TextColorMode::AlbumGradient {
                                let f = (hit.left / width.max(1.)).clamp(0., 1.)
                                    * self.palette.len().saturating_sub(1) as f32;
                                let a = self.palette[f.floor() as usize];
                                let b =
                                    self.palette[(f.ceil() as usize).min(self.palette.len() - 1)];
                                let t = f.fract();
                                let mix = |a: u8, b: u8| {
                                    0.45 + (a as f32 + (b as f32 - a as f32) * t) / 255. * 0.55
                                };
                                color(mix(a.r, b.r), mix(a.g, b.g), mix(a.b, b.b), alpha)
                            } else {
                                hi
                            };
                            if matches!(
                                s.typography.word_animation,
                                WordAnimation::Fill | WordAnimation::Rise | WordAnimation::Karaoke
                            ) {
                                let edge = size * frame.edge_em;
                                let boundary = bounds.left + frame.fill * (hit.width + edge);
                                let stops = rt.CreateGradientStopCollection(
                                    &[
                                        D2D1_GRADIENT_STOP {
                                            position: 0.,
                                            color: color(ink.r, ink.g, ink.b, alpha * frame.alpha),
                                        },
                                        D2D1_GRADIENT_STOP {
                                            position: 1.,
                                            color: color(ink.r, ink.g, ink.b, 0.),
                                        },
                                    ],
                                    D2D1_GAMMA_2_2,
                                    D2D1_EXTEND_MODE_CLAMP,
                                )?;
                                let brush = rt.CreateLinearGradientBrush(
                                    &D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                                        startPoint: Vector2 {
                                            X: boundary - edge,
                                            Y: y,
                                        },
                                        endPoint: Vector2 {
                                            X: boundary.max(boundary - edge + 0.01),
                                            Y: y,
                                        },
                                    },
                                    None,
                                    &stops,
                                )?;
                                rt.DrawTextLayout(
                                    origin,
                                    &layout,
                                    &brush,
                                    D2D1_DRAW_TEXT_OPTIONS_NONE,
                                );
                            } else {
                                bright.SetColor(&color(
                                    ink.r,
                                    ink.g,
                                    ink.b,
                                    alpha * frame.alpha * frame.fill,
                                ));
                                rt.DrawTextLayout(
                                    origin,
                                    &layout,
                                    &bright,
                                    D2D1_DRAW_TEXT_OPTIONS_NONE,
                                );
                                if s.typography.word_animation == WordAnimation::Typewriter
                                    && pos >= word.time_ms
                                    && p < 1.
                                {
                                    let caret_alpha =
                                        (segment_p * (1. - segment_p) * 8.).clamp(0., 1.) * alpha;
                                    bright.SetColor(&color(ink.r, ink.g, ink.b, caret_alpha));
                                    rt.FillRectangle(
                                        &rect(
                                            bounds.right - size * 0.07,
                                            bounds.top + size * 0.12,
                                            size * 0.07,
                                            size,
                                        ),
                                        &bright,
                                    );
                                }
                            }
                            Ok(())
                        })();
                        rt.PopAxisAlignedClip();
                        rt.SetTransform(&base);
                        result?;
                    }
                }
                start += len;
            }
        }
        Ok(())
    }
}
