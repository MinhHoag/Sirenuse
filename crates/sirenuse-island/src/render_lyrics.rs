use super::*;
use unicode_segmentation::UnicodeSegmentation;

fn aligned_x(viewport: D2D_RECT_F, layout_width: f32, align: TextAlign) -> f32 {
    let slack = ((viewport.right - viewport.left) - layout_width).max(0.);
    match align {
        TextAlign::Left => viewport.left,
        TextAlign::Center => viewport.left + slack * 0.5,
        TextAlign::Right => viewport.left + slack,
    }
}

impl Renderer {
    pub(super) fn cinematic_size(
        &self,
        text: &str,
        s: &Settings,
        width: f32,
        height: f32,
    ) -> Result<f32> {
        // Measure without trimming. Reserve a separate row for the quiet caption.
        for px in (14..=(s.typography.font_size + 7.).round() as i32).rev() {
            let size = px as f32;
            let (_, m) = self.layout_lines(text, size, s, width, 24)?;
            if m.height + 24. <= height {
                return Ok(size);
            }
        }
        Ok(14.)
    }

    pub(super) fn lyric_layout(
        &self,
        text: &str,
        size: f32,
        s: &Settings,
        width: f32,
    ) -> Result<(IDWriteTextLayout, DWRITE_TEXT_METRICS)> {
        self.layout_lines(
            text,
            size,
            s,
            width,
            if s.typography.single_line {
                1
            } else if self.content == IslandState::ExpandedDrawer {
                5
            } else {
                3
            },
        )
    }
    fn layout_lines(
        &self,
        text: &str,
        size: f32,
        s: &Settings,
        width: f32,
        lines: u32,
    ) -> Result<(IDWriteTextLayout, DWRITE_TEXT_METRICS)> {
        // Keep heavy stage fonts legible in the pill and drawer.
        let weight = s.typography.font_weight.min(700);
        let width = width.max(1.);
        if let Some(entry) = self.layouts.borrow().iter().find(|e| {
            e.text == text
                && e.size.to_bits() == size.to_bits()
                && e.weight == weight
                && e.family == s.typography.font_family
                && e.width.to_bits() == width.to_bits()
                && e.align == s.typography.text_align
                && e.spacing == s.typography.line_spacing
                && e.wrap_lines == lines
        }) {
            return Ok((entry.layout.clone(), entry.metrics));
        }
        unsafe {
            let family: Vec<u16> = s
                .typography
                .font_family
                .encode_utf16()
                .chain(Some(0))
                .collect();
            let format = self.write.CreateTextFormat(
                windows::core::PCWSTR(family.as_ptr()),
                sirenuse_win::fonts::collection(&family),
                DWRITE_FONT_WEIGHT(weight as i32),
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                size,
                w!("en-us"),
            )?;
            format.SetWordWrapping(if lines == 1 {
                DWRITE_WORD_WRAPPING_NO_WRAP
            } else {
                DWRITE_WORD_WRAPPING_WRAP
            })?;
            format.SetTextAlignment(match s.typography.text_align {
                TextAlign::Left => DWRITE_TEXT_ALIGNMENT_LEADING,
                TextAlign::Center => DWRITE_TEXT_ALIGNMENT_CENTER,
                TextAlign::Right => DWRITE_TEXT_ALIGNMENT_TRAILING,
            })?;
            let spacing = size * 1.22 * s.typography.line_spacing.clamp(0.95, 1.5);
            format.SetLineSpacing(DWRITE_LINE_SPACING_METHOD_UNIFORM, spacing, size * 0.95)?;
            let utf: Vec<u16> = text.encode_utf16().collect();
            let layout =
                self.write
                    .CreateTextLayout(&utf, &format, width, spacing * lines as f32)?;
            let mut metrics = DWRITE_TEXT_METRICS::default();
            layout.GetMetrics(&mut metrics)?;
            if lines >= 2 && metrics.lineCount == 2 {
                // Find the narrowest two-line layout to keep the visual lines balanced.
                let (mut low, mut high) = (width * 0.45, width);
                for _ in 0..8 {
                    let mid = (low + high) * 0.5;
                    layout.SetMaxWidth(mid)?;
                    layout.GetMetrics(&mut metrics)?;
                    if metrics.lineCount > 2 {
                        low = mid;
                    } else {
                        high = mid;
                    }
                }
                layout.SetMaxWidth(high)?;
            }
            let ellipsis = self.write.CreateEllipsisTrimmingSign(&format)?;
            layout.SetTrimming(
                &DWRITE_TRIMMING {
                    granularity: DWRITE_TRIMMING_GRANULARITY_WORD,
                    ..Default::default()
                },
                &ellipsis,
            )?;
            layout.GetMetrics(&mut metrics)?;
            let mut cache = self.layouts.borrow_mut();
            if cache.len() >= 24 {
                cache.remove(0);
            }
            cache.push(CachedLayout {
                text: text.into(),
                size,
                weight,
                family: s.typography.font_family.clone(),
                width,
                align: s.typography.text_align,
                layout: layout.clone(),
                metrics,
                spacing: s.typography.line_spacing,
                wrap_lines: lines,
                hits: RefCell::new(HashMap::new()),
            });
            Ok((layout, metrics))
        }
    }
    fn word_rects(
        &self,
        layout: &IDWriteTextLayout,
        start: u32,
        len: u32,
    ) -> Rc<Vec<DWRITE_HIT_TEST_METRICS>> {
        let cache = self.layouts.borrow();
        let entry = cache.iter().find(|entry| entry.layout == *layout);
        if let Some(hits) = entry.and_then(|entry| entry.hits.borrow().get(&(start, len)).cloned())
        {
            return hits;
        }
        if len == 0 {
            return Rc::new(Vec::new());
        }
        unsafe {
            let mut count = 0;
            let _ = layout.HitTestTextRange(start, len, 0., 0., None, &mut count);
            if count == 0 {
                return Rc::new(Vec::new());
            }
            let mut hits = vec![DWRITE_HIT_TEST_METRICS::default(); count as usize];
            if layout
                .HitTestTextRange(start, len, 0., 0., Some(&mut hits), &mut count)
                .is_err()
            {
                return Rc::new(Vec::new());
            }
            hits.truncate(count as usize);
            let hits = Rc::new(hits);
            if let Some(entry) = entry {
                entry.hits.borrow_mut().insert((start, len), hits.clone());
            }
            hits
        }
    }
    pub(super) fn lyric_metrics(
        &self,
        lyrics: &Lyrics,
        index: usize,
        s: &Settings,
        view_width: f32,
    ) -> Result<(
        f32,
        DWRITE_TEXT_METRICS,
        Option<(IDWriteTextLayout, DWRITE_TEXT_METRICS)>,
    )> {
        let line = &lyrics.lines[index];
        let subtitle = lyrics::second_line(lyrics, index, s.typography.second_line)
            .or_else(|| {
                if s.typography.bg_vocals {
                    line.bg.as_ref().map(|b| b.text.as_str())
                } else {
                    None
                }
            })
            .filter(|t| !t.is_empty());
        // Keep the same em size for every cue. Width decides wrapping, never font size.
        let size = s.typography.font_size;
        let metrics = self.lyric_layout(&line.text, size, s, view_width)?.1;
        let sub = subtitle
            .map(|text| {
                self.layout_lines(
                    text,
                    if self.content == IslandState::ExpandedDrawer {
                        12.5
                    } else {
                        (size * 0.69).max(8.)
                    },
                    s,
                    view_width,
                    1,
                )
            })
            .transpose()?;
        Ok((size, metrics, sub))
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
        if self.active_line != Some(index) {
            self.line_entered = if self.active_line.is_none() || !playing {
                now - Duration::from_secs(1)
            } else {
                now
            };
            self.active_line = Some(index);
        }
        let elapsed = if playing && !s.typography.reduced_motion {
            self.line_entered.elapsed().as_secs_f32()
        } else {
            1.
        };
        let (alpha, _) = lyrics::transition(elapsed);

        let mut neutral = s.clone();
        neutral.typography.duet_colors = false;
        if neutral.typography.island_classic_slide {
            neutral.typography.word_animation = WordAnimation::Fill;
        }
        let s = &neutral;
        let height = viewport.bottom - viewport.top;
        let view_width = viewport.right - viewport.left;
        let (size, metrics, subtitle) = self.lyric_metrics(lyrics, index, s, view_width)?;
        let main_height = metrics.height;
        let drawer = self.content == IslandState::ExpandedDrawer;
        let next = if drawer && subtitle.is_none() {
            lyrics.lines[index + 1..]
                .iter()
                .find(|l| !l.gap)
                .map(|line| self.layout_lines(&line.text, 12.5, s, view_width, 1))
                .transpose()?
        } else {
            None
        };
        let content_height = main_height
            + subtitle.as_ref().map_or(0., |(_, m)| m.height + 2.)
            + next.as_ref().map_or(0., |(_, m)| m.height + 2.);
        let y = viewport.top + ((height - content_height) * 0.5).max(0.);
        unsafe {
            let rt: ID2D1RenderTarget = self.context.cast()?;
            let geometry = self.clip_geometry(
                1,
                &D2D1_ROUNDED_RECT {
                    rect: viewport,
                    radiusX: 5.,
                    radiusY: 5.,
                },
            )?;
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
                        let breath =
                            0.5 + 0.5 * (time * std::f32::consts::TAU / 3. - i as f32 * 0.7).sin();
                        let brush = &self.lyric_brushes[0];
                        brush.SetColor(&color(1., 1., 1., 0.2 + fill * 0.6 + breath * 0.12));
                        rt.FillEllipse(
                            &D2D1_ELLIPSE {
                                point: Vector2 {
                                    X: center + (i as f32 - 1.) * 16.,
                                    Y: (viewport.top + viewport.bottom) * 0.5,
                                },
                                radiusX: 3. + breath * 0.5,
                                radiusY: 3. + breath * 0.5,
                            },
                            brush,
                        );
                    }
                } else {
                    let mut original = identity();
                    rt.GetTransform(&mut original);
                    if drawer && elapsed < 0.32 {
                        // Aurora Cinematic rises by .45em and grows from .97 to 1.05.
                        // The resting font already includes the final scale.
                        let remaining = 1. - lyrics::aurora_ease(elapsed / 0.32);
                        let scale = 1. - remaining * (0.08 / 1.05);
                        let cx = viewport.left + view_width * 0.5;
                        let cy = y + main_height * 0.5;
                        rt.SetTransform(&Matrix3x2 {
                            M11: scale,
                            M22: scale,
                            M31: original.M31 + cx * (1. - scale),
                            M32: original.M32 + cy * (1. - scale) + 0.45 * size * remaining,
                            ..original
                        });
                    }
                    let drawn =
                        self.draw_lyric_line(line, viewport, y, size, s, pos, time, alpha, 0.);
                    rt.SetTransform(&original);
                    drawn?;
                    if let Some((layout, metrics)) = next {
                        let origin = Vector2 {
                            X: aligned_x(viewport, metrics.layoutWidth, s.typography.text_align),
                            Y: y + main_height + 2.,
                        };
                        let shadow = &self.lyric_brushes[2];
                        shadow.SetColor(&color(0., 0., 0., alpha * 0.24));
                        rt.DrawTextLayout(
                            Vector2 { X: origin.X, Y: origin.Y + 1. },
                            &layout,
                            shadow,
                            D2D1_DRAW_TEXT_OPTIONS_CLIP,
                        );
                        let brush = &self.lyric_brushes[1];
                        brush.SetColor(&color(1., 1., 1., alpha * 0.29));
                        rt.DrawTextLayout(origin, &layout, brush, D2D1_DRAW_TEXT_OPTIONS_CLIP);
                    }
                    if let Some((layout, metrics)) = subtitle {
                        let origin = Vector2 {
                            X: aligned_x(viewport, metrics.layoutWidth, s.typography.text_align),
                            Y: y + main_height + 2.,
                        };
                        let shadow = &self.lyric_brushes[2];
                        shadow.SetColor(&color(0., 0., 0., alpha * 0.24));
                        rt.DrawTextLayout(
                            Vector2 { X: origin.X, Y: origin.Y + 1. },
                            &layout,
                            shadow,
                            D2D1_DRAW_TEXT_OPTIONS_NONE,
                        );
                        let brush = &self.lyric_brushes[1];
                        brush.SetColor(&color(1., 1., 1., alpha * 0.52));
                        rt.DrawTextLayout(origin, &layout, brush, D2D1_DRAW_TEXT_OPTIONS_NONE);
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
            let view_width = viewport.right - viewport.left;
            let (layout, metrics) = self.lyric_layout(&line.text, size, s, view_width)?;
            let width = metrics.layoutWidth;
            let x = aligned_x(viewport, width, s.typography.text_align) - pan;
            let origin = Vector2 { X: x, Y: y };
            let shadow = &self.lyric_brushes[2];
            shadow.SetColor(&color(0., 0., 0., alpha * 0.22));
            rt.DrawTextLayout(
                Vector2 { X: origin.X, Y: origin.Y + 1. },
                &layout,
                shadow,
                D2D1_DRAW_TEXT_OPTIONS_NONE,
            );
            let hi = color(1., 1., 1., alpha);
            let bright = &self.lyric_brushes[0];
            bright.SetColor(&hi);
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
                    rt.DrawTextLayout(origin, &layout, bright, D2D1_DRAW_TEXT_OPTIONS_NONE);
                }
                return Ok(());
            }
            let dim = &self.lyric_brushes[1];

            let glow = s.typography.word_animation == WordAnimation::Glow
                && !s.typography.reduced_motion && !s.typography.island_classic_slide;
            dim.SetColor(&color(hi.r, hi.g, hi.b, alpha * if glow { 0.42 } else { 0.54 }));
            rt.DrawTextLayout(origin, &layout, dim, D2D1_DRAW_TEXT_OPTIONS_NONE);
            if glow {
                let accent = match s.appearance.accent {
                    sirenuse_core::settings::AccentMode::Custom(rgb) => rgb,
                    _ => self.palette.first().map_or([180, 210, 255], |c| [c.r, c.g, c.b]),
                };
                let renderer = glow::Renderer {
                    factory: &self.factory,
                    rt: &rt,
                    accent: accent.map(|c| c as f32 / 255.),
                    glow: &self.word_glow,
                    compact: true,
                };
                if renderer.sing(
                    &layout, line, pos, origin, alpha, size, s.typography.glow,
                    |lit| {
                        bright.SetColor(&color(hi.r, hi.g, hi.b, lit));
                        rt.DrawTextLayout(origin, &layout, bright, D2D1_DRAW_TEXT_OPTIONS_NONE);
                    },
                ) {
                    return Ok(());
                }
            }
            let ranges = lyrics::word_ranges(line);
            let completed = if s.typography.text_color == TextColorMode::AlbumGradient {
                0
            } else {
                line.words
                    .iter()
                    .take_while(|word| pos >= word.end_ms)
                    .count()
            };
            if completed > 0 {
                let (start, len) = ranges[completed - 1];
                let hits = self.word_rects(&layout, 0, start + len);
                if s.typography.word_animation == WordAnimation::Karaoke {
                    bright.SetColor(&color(
                        hi.r * 0.7 + 0.3,
                        hi.g * 0.7 + 0.3,
                        hi.b * 0.7 + 0.3,
                        alpha,
                    ));
                }
                for hit in hits.iter() {
                    let bounds = rect(x + hit.left, y + hit.top, hit.width, hit.height);
                    rt.PushAxisAlignedClip(&bounds, D2D1_ANTIALIAS_MODE_ALIASED);
                    rt.DrawTextLayout(origin, &layout, bright, D2D1_DRAW_TEXT_OPTIONS_NONE);
                    rt.PopAxisAlignedClip();
                }
            }
            for (i, word) in line.words.iter().enumerate().skip(completed) {
                if pos <= word.time_ms {
                    continue;
                }
                let (start, len) = ranges[i];
                let p = lyrics::progress(pos, word.time_ms, word.end_ms);
                let long = word.end_ms.saturating_sub(word.time_ms) > 900;
                let split = s.typography.word_animation == WordAnimation::Typewriter
                    || (s.typography.word_animation == WordAnimation::Wave && long);
                let segments: Vec<(u32, u32, f32)> = if split {
                    let count = word.text.trim().graphemes(true).count();
                    let wave = if s.typography.word_animation == WordAnimation::Typewriter
                    {
                        1.1
                    } else {
                        2.6
                    };
                    let mut at = start;
                    word.text
                        .trim()
                        .graphemes(true)
                        .enumerate()
                        .map(|(j, ch)| {
                            let n = ch.encode_utf16().count() as u32;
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
                    if frame.fill * frame.alpha <= 0. {
                        continue;
                    }
                    let hits = self.word_rects(&layout, segment_start, segment_len);
                    let total_width: f32 = hits.iter().map(|hit| hit.width).sum();
                    let mut consumed = 0.;
                    for hit in hits.iter() {
                        let mut frame = frame;
                        frame.fill = ((frame.fill * total_width - consumed) / hit.width.max(0.01))
                            .clamp(0., 1.);
                        consumed += hit.width;
                        let bounds = rect(x + hit.left, y + hit.top, hit.width, hit.height);
                        // Both passes keep the same glyph origins, advances, and weight.
                        rt.PushAxisAlignedClip(&bounds, D2D1_ANTIALIAS_MODE_ALIASED);
                        let result = (|| -> Result<()> {
                            // Keep the highlight inside DirectWrite's original glyph mask.
                            let light = s.typography.glow.min(2) as f32 * 0.5;
                            let ink = if s.typography.word_animation == WordAnimation::Karaoke {
                                color(hi.r * 0.7 + 0.3, hi.g * 0.7 + 0.3, hi.b * 0.7 + 0.3, alpha)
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
                            ) && frame.fill < 1.
                            {
                                let edge = (size * (frame.edge_em * 0.42 + light * 0.36))
                                    .min(hit.width * 0.75).max(1.);
                                let boundary = bounds.left + frame.fill * (hit.width + edge);
                                let solid = color(ink.r, ink.g, ink.b, 1.);
                                let mut cached = self.sweep_brush.borrow_mut();
                                if cached.as_ref().is_none_or(|(c, _)| {
                                    c.r != solid.r || c.g != solid.g || c.b != solid.b
                                }) {
                                    let stops = rt.CreateGradientStopCollection(
                                        &[
                                            D2D1_GRADIENT_STOP {
                                                position: 0.,
                                                color: solid,
                                            },
                                            D2D1_GRADIENT_STOP {
                                                position: 0.25,
                                                color: color(ink.r, ink.g, ink.b, 0.84),
                                            },
                                            D2D1_GRADIENT_STOP {
                                                position: 0.75,
                                                color: color(ink.r, ink.g, ink.b, 0.16),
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
                                        &D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES::default(),
                                        None,
                                        &stops,
                                    )?;
                                    *cached = Some((solid, brush));
                                }
                                let brush = cached.as_ref().unwrap().1.clone();
                                brush.SetStartPoint(Vector2 {
                                    X: boundary - edge,
                                    Y: y,
                                });
                                brush.SetEndPoint(Vector2 {
                                    X: boundary.max(boundary - edge + 0.01),
                                    Y: y,
                                });
                                brush.SetOpacity(alpha * frame.alpha);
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
                                    alpha * frame.alpha * (frame.fill + light * 0.35 * frame.fill * (1. - frame.fill)),
                                ));
                                rt.DrawTextLayout(
                                    origin,
                                    &layout,
                                    bright,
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
                                        bright,
                                    );
                                }
                            }
                            Ok(())
                        })();
                        rt.PopAxisAlignedClip();
                        result?;
                    }
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn typewriter_uses_shaped_widths_and_keeps_combining_marks() {
        let mut island = Island::new().unwrap();
        let settings = Settings::default();
        island.configure(&settings, (0, 0, 1920), 96).unwrap();
        let renderer =
            Renderer::new(island.hwnd, island.width, island.height, island.scale).unwrap();
        let line = sirenuse_core::lrc::parse_lrc("[00:01]<00:01>Wi\u{301}<00:03>", 5000)
            .lines.remove(0);
        let layout = renderer.lyric_layout(&line.text, 42., &settings, 340.).unwrap().0;
        let glow = glow::Renderer {
            factory: &renderer.factory,
            rt: &renderer.context,
            accent: [1.; 3],
            glow: &renderer.word_glow,
            compact: false,
        };
        let boxes = RefCell::new(Vec::new());
        for (progress, expected) in [(0., 0), (0.4, 1), (0.8, 2)] {
            boxes.borrow_mut().clear();
            assert!(glow.word_light(&layout, &line, 0, Vector2::default(), progress, 0., true,
                |r| boxes.borrow_mut().push(r.right - r.left)));
            assert_eq!(boxes.borrow().len(), expected);
        }
        assert!(boxes.borrow()[0] > boxes.borrow()[1]);
    }

    #[test]
    fn island_glow_tracks_fullscreen_unless_slide_or_reduced_motion() {
        let mut island = Island::new().unwrap();
        let mut settings = Settings::default();
        settings.typography.word_animation = WordAnimation::Glow;
        island.configure(&settings, (0, 0, 1920), 96).unwrap();
        let mut renderer =
            Renderer::new(island.hwnd, island.width, island.height, island.scale).unwrap();
        let l = sirenuse_core::lrc::parse_lrc("[00:01]<00:01>Hello <00:02>world", 5000);
        for state in [IslandState::LyricsPill, IslandState::ExpandedDrawer] {
            renderer.content = state;
            for (slide, reduced, expected) in [(true,false,false), (false,true,false), (false,false,true)] {
                settings.typography.island_classic_slide = slide;
                settings.typography.reduced_motion = reduced;
                renderer.word_glow.get_mut().take();
                unsafe { renderer.context.BeginDraw() };
                for pos in [1100, 1500, 2200] {
                    assert!(renderer.draw_lyrics(&l, pos, rect(0., 0., 340., 80.),
                        &settings, 1., true).unwrap());
                }
                unsafe { renderer.context.EndDraw(None, None).unwrap() };
                assert_eq!(renderer.word_glow.borrow().is_some(), expected);
                assert_eq!(settings.typography.word_animation, WordAnimation::Glow);
            }
        }
    }

    #[test]
    fn all_word_styles_share_uniform_layout_and_alpha_safe_antialiasing() {
        let mut island = Island::new().unwrap();
        let mut settings = Settings::default();
        island.configure(&settings, (0, 0, 1920), 96).unwrap();
        let renderer =
            Renderer::new(island.hwnd, island.width, island.height, island.scale).unwrap();
        assert_eq!(
            unsafe { renderer.context.GetTextAntialiasMode() },
            D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE
        );
        let text = "Từ giọng nói như rót mật bên tai";
        settings.typography.font_weight = 800;
        let base = renderer.lyric_layout(text, 16., &settings, 340.).unwrap().0;
        let line = sirenuse_core::lrc::parse_lrc("[00:01]<00:01>Hello <00:02>world", 5000)
            .lines
            .remove(0);
        unsafe {
            renderer.context.BeginDraw();
        }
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
            for pos in [1500, 2500, 4500] {
                renderer
                    .draw_lyric_line(
                        &line,
                        rect(0., 0., 340., 60.),
                        5.,
                        16.,
                        &settings,
                        pos,
                        1.,
                        1.,
                        0.,
                    )
                    .unwrap();
            }
            let active = renderer.lyric_layout(text, 16., &settings, 340.).unwrap().0;
            assert_eq!(base, active);
            for position in 0..text.encode_utf16().count() as u32 {
                let mut weight = DWRITE_FONT_WEIGHT::default();
                unsafe {
                    active.GetFontWeight(position, &mut weight, None).unwrap();
                }
                assert_eq!(weight.0, settings.typography.font_weight.min(700) as i32);
            }
        }
        unsafe {
            renderer.context.EndDraw(None, None).unwrap();
        }
    }
    #[test]
    fn wrapped_layout_uses_one_origin_and_canonical_hit_ranges() {
        let mut island = Island::new().unwrap();
        let mut settings = Settings::default();
        settings.typography.font_family = "Segoe UI Variable Display".into();
        island.configure(&settings, (0, 0, 1920), 96).unwrap();
        let renderer =
            Renderer::new(island.hwnd, island.width, island.height, island.scale).unwrap();
        let example = sirenuse_core::lrc::parse_lrc(
            "[00:21]Do you mind me sayin' \"I don't know how to feel?\"",
            25000,
        );
        let index = lyrics::active(&example, 21_100).unwrap();
        assert!(example.lines[index].text.starts_with("Do you mind"));
        let (fixed, m, _) = renderer
            .lyric_metrics(&example, index, &settings, 240.)
            .unwrap();
        assert_eq!(fixed, settings.typography.font_size);
        assert_eq!(m.lineCount, 2);
        assert!(m.width <= 240.);
        let mut preview = settings.clone();
        preview.typography.line_spacing = 0.90;
        preview.typography.single_line = false;
        let cue = "Và rồi ngày em đi mưa lòng anh vẫn còn rơi (bae)";
        let size = renderer.cinematic_size(cue, &preview, 318., 118.).unwrap();
        assert!(size >= 21.);
        let (_, metrics) = renderer
            .layout_lines(cue, size, &preview, 318., 24)
            .unwrap();
        assert!(metrics.height + 24. <= 118. && metrics.lineCount >= 2);
        let text = "Hello world with enough words to wrap cleanly";
        let (layout, metrics) = renderer.lyric_layout(text, 16., &settings, 250.).unwrap();
        assert_eq!(metrics.lineCount, 2);
        let hits = renderer.word_rects(&layout, 0, text.encode_utf16().count() as u32);
        let again = renderer.word_rects(&layout, 0, text.encode_utf16().count() as u32);
        assert!(
            Rc::ptr_eq(&hits, &again),
            "hit rectangles must be reused without allocation"
        );
        assert!(hits.len() >= 2);
        assert!(hits[1].top > hits[0].top);
        for hit in hits.iter() {
            assert!(hit.left >= -0.01);
            assert!(
                hit.left + hit.width <= 250.01,
                "hit {hit:?}, metrics {metrics:?}"
            );
        }
        let again = renderer.lyric_layout(text, 16., &settings, 250.).unwrap().0;
        assert_eq!(
            layout, again,
            "base and highlight must reuse the same native layout"
        );
        let line = sirenuse_core::lrc::parse_lrc("[00:01]<00:01>  Hello <00:02>world ", 5000)
            .lines
            .remove(0);
        let (native, _) = renderer
            .lyric_layout(&line.text, 16., &settings, 250.)
            .unwrap();
        let ranges = lyrics::word_ranges(&line);
        for (start, len) in ranges {
            let hit = renderer.word_rects(&native, start, len)[0];
            let mut x = 0.;
            let mut y = 0.;
            let mut point = DWRITE_HIT_TEST_METRICS::default();
            unsafe {
                native
                    .HitTestTextPosition(start, false, &mut x, &mut y, &mut point)
                    .unwrap();
            }
            assert!((hit.left - x).abs() < 0.01);
            assert!(hit.top.is_finite() && point.top.is_finite());
        }
        // At the narrowest supported capsule, reserved art and equalizer gaps remain clear.
        let capsule = Capsule {
            x: 0.,
            y: 6.,
            w: 260.,
            h: 74.,
            radius: 24.,
        };
        let view = pill_text_viewport(capsule, &settings);
        let art_right = 14. + (settings.appearance.cover_art_size as f32).min(capsule.h - 16.);
        assert_eq!(view.left - art_right, 10.);
        assert_eq!(260. - 32. - view.right, 12.);
        assert_eq!(view.top, 8.);
        assert_eq!(capsule.h - view.bottom, 8.);
        assert!(view.right > view.left);
    }
}
