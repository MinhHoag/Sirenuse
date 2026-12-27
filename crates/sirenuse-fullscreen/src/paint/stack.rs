use super::*;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn depth_is_symmetric_and_levels_off() {
        for (i, sigma) in [0., 0.8, 1.5, 2.2, 2.8, 2.8].into_iter().enumerate() {
            assert_eq!(depth(i as i32), sigma);
            assert_eq!(depth(-(i as i32)), sigma);
        }
    }

    #[test]
    fn flow_leads_from_above_and_settles() {
        assert_eq!(travel(2, 0, 72.), 0.);
        assert!(travel(2, -1, 180.) > travel(2, 0, 180.));
        assert!(travel(2, 0, 180.) > travel(2, 1, 180.));
        assert_eq!(travel(2, 5, 1400.), 1.);
    }

    #[test]
    fn wrapped_duet_starts_at_its_previous_position() {
        let heights = [60., 160., 100.];
        let old = centers(&heights, 0, 30., 400.);
        let new = centers(&heights, 1, 30., 400.);
        for i in 0..3 {
            assert_eq!(old[i], new[i] + 140.);
        }
        assert_eq!(new[1], 400.);
    }
}

fn travel(style: u8, offset: i32, elapsed: f32) -> f32 {
    let (duration, stagger) = match style {
        2 => (1050., 36.),
        3 => (1150., 42.),
        5 => (900., 0.),
        9 => (1150., 22.),
        11 => (950., 14.),
        _ => (850., 0.),
    };
    let delay = (offset + 2).clamp(0, 8) as f32 * stagger;
    lyrics::line_ease((elapsed - delay) / duration, style)
}

fn centers(heights: &[f32], focus: usize, gap: f32, anchor: f32) -> Vec<f32> {
    let mut y =
        anchor - heights[..focus].iter().sum::<f32>() - gap * focus as f32 - heights[focus] * 0.5;
    heights
        .iter()
        .map(|h| {
            let center = y + h * 0.5;
            y += h + gap;
            center
        })
        .collect()
}

pub(super) struct RowCache {
    index: usize,
    size: (f32, f32),
    rows: Vec<Row>,
    ys: Vec<f32>,
}

fn depth(d: i32) -> f32 {
    [0., 0.8, 1.5, 2.2, 2.8][d.unsigned_abs().min(4) as usize]
}

struct Row {
    faded: [std::cell::OnceCell<Vec<Faded>>; 4],
    light: std::cell::OnceCell<ID2D1RadialGradientBrush>,
    main: IDWriteTextLayout,
    inset: f32,
    height: f32,
    size: f32,
    align: TextAlign,
    subs: Vec<(IDWriteTextLayout, f32)>,
    total: f32,
}

impl Canvas {
    pub(super) fn stack(
        &self,
        l: &Lyrics,
        settings: &Settings,
        b: LyricsBox,
        pos: u64,
        u: f32,
    ) -> Result<()> {
        let ty = &settings.typography;
        let active = lyrics::active(l, pos);
        let index = active.unwrap_or(0);
        let first = index.saturating_sub(6);
        let last = (index + 8).min(l.lines.len());
        let focus = index - first;
        let weight = ty.font_weight.clamp(100, 900) as i32;
        let gap = b.base_size * ty.stage_gap_em;
        let anchor = b.anchor_y;
        let space = (anchor - b.top_limit).min(b.bottom_limit - anchor) * 2.;
        // Content uploads invalidate this cache. Only a cue change or resize
        // needs new DirectWrite measurements while the song plays.
        let mut cache = self.rows.borrow_mut();
        let viewport = self.size();
        if cache
            .as_ref()
            .is_none_or(|c| c.index != index || c.size != viewport)
        {
            // Preserve overlapping layouts and masks across cues. Upload clears
            // the cache when the lyrics, font, palette or settings change.
            let previous = cache.take().filter(|c| c.size == viewport);
            let mut reuse = previous.map(|c| {
                let offset = c.index.saturating_sub(6);
                c.rows
                    .into_iter()
                    .enumerate()
                    .map(move |(i, row)| (offset + i, row))
                    .peekable()
            });
            let mut rows = Vec::with_capacity(last - first);
            for (i, line) in l.lines[first..last].iter().enumerate() {
                if let Some(old) = reuse.as_mut() {
                    while old.peek().is_some_and(|(n, _)| *n < first + i) {
                        old.next();
                    }
                    if let Some((_, row)) = old.next_if(|(n, _)| *n == first + i) {
                        rows.push(row);
                        continue;
                    }
                }
                let align = match line.singer {
                    Singer::Left => TextAlign::Left,
                    Singer::Right => TextAlign::Right,
                    Singer::Group => TextAlign::Center,
                    _ => ty.text_align,
                };
                let sub = if ty.second_line == SecondLineMode::NextLine {
                    None
                } else {
                    lyrics::second_line(l, first + i, ty.second_line)
                };
                let bg = line
                    .bg
                    .as_ref()
                    .filter(|_| ty.bg_vocals)
                    .map(|v| v.text.as_str());
                let mut size = b.base_size;
                let text = if line.gap { "♪" } else { &line.text };
                loop {
                    let (main, height) = self.layout(
                        text,
                        size,
                        b.width,
                        space,
                        weight,
                        align,
                        ty.line_spacing,
                        true,
                    )?;
                    let mut total = height;
                    let mut subs = Vec::new();
                    for text in [sub, bg].into_iter().flatten().filter(|s| !s.is_empty()) {
                        let sub = self.layout(
                            text,
                            size * 0.43,
                            b.width,
                            space * 0.32,
                            (weight - 200).max(400),
                            align,
                            1.,
                            true,
                        )?;
                        total += sub.1 + size * 0.12;
                        subs.push(sub);
                    }
                    if total < space - 1. || size <= b.base_size * 0.67 {
                        // Like CSS text-wrap: balance, find the narrowest width that
                        // preserves the line count. Anchor the block to its singer.
                        let mut metrics = DWRITE_TEXT_METRICS::default();
                        unsafe {
                            main.GetMetrics(&mut metrics)?;
                        }
                        let mut width = unsafe { main.GetMaxWidth() };
                        if (2..=6).contains(&metrics.lineCount)
                            && width >= b.width - 1.
                            && height < space - 1.
                        {
                            let mut lo = width / metrics.lineCount as f32;
                            let lines = metrics.lineCount;
                            unsafe {
                                for _ in 0..9 {
                                    let trial = (lo + width) * 0.5;
                                    main.SetMaxWidth(trial)?;
                                    main.GetMetrics(&mut metrics)?;
                                    if metrics.lineCount > lines || metrics.height > height + 0.1 {
                                        lo = trial;
                                    } else {
                                        width = trial;
                                    }
                                }
                                width = width.ceil().min(b.width);
                                main.SetMaxWidth(width)?;
                            }
                        }
                        let inset = (b.width - width)
                            * match align {
                                TextAlign::Left => 0.,
                                TextAlign::Center => 0.5,
                                TextAlign::Right => 1.,
                            };
                        rows.push(Row {
                            faded: Default::default(),
                            light: Default::default(),
                            inset,
                            main,
                            height,
                            size,
                            align,
                            subs,
                            total,
                        });
                        break;
                    }
                    size *= 0.9;
                }
            }
            let heights: Vec<_> = rows.iter().map(|r| r.total).collect();
            let ys = centers(&heights, focus, gap, anchor);
            *cache = Some(RowCache {
                index,
                size: viewport,
                rows,
                ys,
            });
        }
        let RowCache { rows, ys, .. } = cache.as_ref().unwrap();
        let style = ty.line_motion;
        let elapsed = pos.saturating_sub(l.lines[index].time_ms) as f32;
        let still = ty.reduced_motion || index == 0;
        let blend = if still {
            1.
        } else {
            lyrics::aurora_ease(elapsed / 700.)
        };
        let opacity =
            |d: i32| [1., 0.36, 0.24, 0.17, 0.13, 0.08, 0.04, 0.][d.unsigned_abs().min(7) as usize];
        let mut prepared = false;
        for (i, row) in rows.iter().enumerate() {
            let line = &l.lines[first + i];
            let d = i as i32 - focus as i32;
            let mut center = ys[i];
            // Sum unfinished cue distances so a rapid second cue never resets the first glide.
            if !still {
                for k in (1..=focus).rev() {
                    let age = pos.saturating_sub(l.lines[first + k].time_ms) as f32;
                    if age > 1500. {
                        break;
                    }
                    center += (ys[k] - ys[k - 1]) * (1. - travel(style, i as i32 - k as i32, age));
                }
            }
            let top = center - row.total * 0.5;
            let h = (viewport.1 - 96.).max(1.);
            let start = b.top_limit.max(72_f32.min(h * 0.15));
            let end = b.bottom_limit.min(h * 0.93);
            let color = self.active_color(settings, line);
            let masks_for = |offset: i32| {
                row.faded[offset.unsigned_abs().min(4) as usize - 1].get_or_init(|| {
                    std::iter::once((&row.main, color))
                        .chain(row.subs.iter().map(|(sub, _)| (sub, white(1.))))
                        .map(|(layout, ink)| self.faded(layout, ink, depth(offset), start, end, h))
                        .collect::<Result<Vec<_>>>()
                        .unwrap_or_default()
                })
            };
            // Amortize the next transition across frames. Never prepare a
            // second row in the same frame, or masks beyond the next viewport.
            if !prepared
                && elapsed > 250.
                && d != 1
                && focus + 1 < ys.len()
                && top + row.total >= start
                && top <= end + ys[focus + 1] - ys[focus]
                && row.faded[(d - 1).unsigned_abs().min(4) as usize - 1]
                    .get()
                    .is_none()
            {
                masks_for(d - 1);
                prepared = true;
            }
            if top + row.total < start || top > end {
                continue;
            }
            let alpha = opacity(d + 1) * (1. - blend) + opacity(d) * blend;
            let distance = ((center - anchor) / b.base_size.max(1.)).abs();
            let pivot = match row.align {
                TextAlign::Left => b.x,
                TextAlign::Right => b.x + b.width,
                TextAlign::Center => b.x + b.width * 0.5,
            };
            let amount = (distance * 0.65).min(1.);
            let scale = 1.
                - amount
                    * match style {
                        11 => 0.18,
                        9 => 0.12,
                        5 => 0.09,
                        _ => 0.04,
                    };
            let mut matrix = transform_scale_translate(pivot, center, scale, 0., 0.);
            if style == 5 {
                let squash = (distance * 0.105).min(0.48) * scale;
                matrix.M22 -= squash;
                matrix.M32 += center * squash;
                matrix.M21 = (center - anchor) / space * 0.18;
                matrix.M31 -= center * matrix.M21;
            }
            let origin = pt(b.x + row.inset, top);
            let sweep = d == 0
                && active.is_some()
                && ty.word_by_word
                && !line.words.is_empty()
                && !line.gap;
            unsafe {
                self.rt.SetTransform(&matrix);
                if d != 0 {
                    let masks = masks_for(d);
                    if !masks.is_empty() {
                        let aa = self.rt.GetAntialiasMode();
                        self.rt.SetAntialiasMode(D2D1_ANTIALIAS_MODE_ALIASED);
                        let draw = |masks: &[Faded], strength: f32| {
                            let mut y = top;
                            for (j, mask) in masks.iter().enumerate() {
                                let (x, a) = if j == 0 {
                                    (origin.X, alpha)
                                } else {
                                    (b.x, alpha * 0.72)
                                };
                                let size = mask.bitmap.GetSize();
                                let dst = rect(
                                    x - 10.,
                                    y - 10.,
                                    x - 10. + size.width * 2.,
                                    y - 10. + size.height * 2.,
                                );
                                mask.brush.SetOpacity(a * strength);
                                mask.brush
                                    .SetStartPoint(pt(0., (start - matrix.M32) / matrix.M22));
                                mask.brush
                                    .SetEndPoint(pt(0., (end - matrix.M32) / matrix.M22));
                                self.rt.FillOpacityMask(
                                    &mask.bitmap,
                                    &mask.brush,
                                    D2D1_OPACITY_MASK_CONTENT_GRAPHICS,
                                    Some(&dst),
                                    None,
                                );
                                y += row.size * 0.12
                                    + if j == 0 {
                                        row.height
                                    } else {
                                        row.subs[j - 1].1
                                    };
                            }
                        };
                        if blend < 1. && d == -1 {
                            self.soft_text(&row.main, origin, alpha * (1. - blend), 1, color);
                            draw(masks, blend);
                        } else if blend < 1. && depth(d + 1) != depth(d) {
                            draw(masks_for(d + 1), 1. - blend);
                            draw(masks, blend);
                        } else {
                            draw(masks, 1.);
                        }
                        self.rt.SetAntialiasMode(aa);
                        self.rt.SetTransform(&identity());
                        continue;
                    }
                }
                if d == 0 {
                    if ty.glow > 0 && active.is_some() && !line.gap {
                        self.glow_renderer().ambient_light(
                            &row.main,
                            &row.light,
                            origin,
                            row.size,
                            ty.glow,
                            if still {
                                1.
                            } else {
                                lyrics::aurora_ease(elapsed / 1200.)
                            },
                        );
                    }
                    if !sweep && active.is_some() && ty.glow > 0 {
                        self.draw_glyph_glow(
                            &row.main,
                            origin,
                            rect(b.x, top, b.x + b.width, top + row.height),
                            color,
                            ty.glow,
                            alpha,
                            u,
                        );
                    }
                    let ink = if sweep {
                        D2D1_COLOR_F { a: 0.30, ..color }
                    } else {
                        D2D1_COLOR_F { a: alpha, ..color }
                    };
                    if sweep {
                        self.word_base(&row.main, line, pos, origin, ink, ty);
                        self.sweep(&row.main, line, pos, origin, color, ty.glow, u, ty);
                    } else {
                        self.soft_text(&row.main, origin, ink.a, 1, ink);
                    }
                } else {
                    self.soft_text(
                        &row.main,
                        origin,
                        alpha,
                        if d.abs() == 1 { 2 } else { 3 },
                        color,
                    );
                }
                let mut bottom = top + row.height;
                for (layout, h) in &row.subs {
                    bottom += row.size * 0.12;
                    let at = pt(b.x, bottom);
                    if d == 0 {
                        self.soft_text(layout, at, alpha * 0.87, 1, white(1.));
                    } else {
                        self.soft_text(layout, at, alpha * 0.72, 2, white(1.));
                    }
                    bottom += h;
                }
                self.rt.SetTransform(&identity());
            }
        }
        Ok(())
    }
}

// Render one small grayscale layer per layout and spread, then filter it on the GPU.
// Downsampling before enlargement softens the glyphs without per-frame CPU blur.
pub(super) struct SoftLayer {
    layout: IDWriteTextLayout,
    spread: u32,
    color: D2D1_COLOR_F,
    bitmap: ID2D1Bitmap,
    width: f32,
    height: f32,
}

impl Canvas {
    pub(super) fn soft_text(
        &self,
        layout: &IDWriteTextLayout,
        origin: Vector2,
        alpha: f32,
        spread: u32,
        color: D2D1_COLOR_F,
    ) {
        if alpha <= 0.001 {
            return;
        }
        let mut layers = self.layers.borrow_mut();
        let found = layers.iter().position(|v| {
            v.layout == *layout
                && v.spread == spread
                && v.color.r == color.r
                && v.color.g == color.g
                && v.color.b == color.b
        });
        let pad = spread as f32;
        let slot = if let Some(i) = found {
            i
        } else {
            let make = || -> Result<SoftLayer> {
                unsafe {
                    let mut metrics = DWRITE_TEXT_METRICS::default();
                    layout.GetMetrics(&mut metrics)?;
                    let width = metrics.layoutWidth.ceil() + 2. * pad;
                    let height = metrics.height.ceil() + 2. * pad;
                    let dims = D2D_SIZE_F { width, height };
                    let pixels = D2D_SIZE_U {
                        width: (width / pad).ceil() as u32,
                        height: (height / pad).ceil() as u32,
                    };
                    let layer = self.rt.CreateCompatibleRenderTarget(
                        Some(&dims),
                        Some(&pixels),
                        None,
                        D2D1_COMPATIBLE_RENDER_TARGET_OPTIONS_NONE,
                    )?;
                    let brush =
                        layer.CreateSolidColorBrush(&D2D1_COLOR_F { a: 1., ..color }, None)?;
                    layer.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
                    layer.BeginDraw();
                    layer.Clear(Some(&white(0.)));
                    layer.DrawTextLayout(pt(pad, pad), layout, &brush, D2D1_DRAW_TEXT_OPTIONS_NONE);
                    layer.EndDraw(None, None)?;
                    Ok(SoftLayer {
                        layout: layout.clone(),
                        bitmap: layer.GetBitmap()?,
                        width,
                        height,
                        spread,
                        color,
                    })
                }
            };
            let Ok(layer) = make() else {
                unsafe {
                    self.brush.SetColor(&D2D1_COLOR_F { a: alpha, ..color });
                    self.rt.DrawTextLayout(
                        origin,
                        layout,
                        &self.brush,
                        D2D1_DRAW_TEXT_OPTIONS_NONE,
                    );
                }
                return;
            };
            // Cap GPU surfaces by pixel count too, especially on 4K monitors.
            let pixels = |v: &SoftLayer| v.width * v.height / (v.spread * v.spread) as f32;
            let mut area = pixels(&layer) + layers.iter().map(pixels).sum::<f32>();
            while !layers.is_empty() && (layers.len() >= 48 || area > 6_000_000.) {
                area -= pixels(&layers.remove(0));
            }
            layers.push(layer);
            layers.len() - 1
        };
        let layer = &layers[slot];
        let x = origin.X - pad;
        let y = origin.Y - pad;
        unsafe {
            self.rt.DrawBitmap(
                &layer.bitmap,
                Some(&rect(x, y, x + layer.width, y + layer.height)),
                alpha.min(1.),
                D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                None,
            );
        }
    }
}

// Cache the blurred ink once per visible cue. The gradient stays in stage
// coordinates so even a wrapped line fades continuously as it scrolls.
struct Faded {
    bitmap: ID2D1Bitmap,
    brush: ID2D1LinearGradientBrush,
}

impl Canvas {
    fn faded(
        &self,
        layout: &IDWriteTextLayout,
        color: D2D1_COLOR_F,
        sigma: f32,
        start: f32,
        end: f32,
        h: f32,
    ) -> Result<Faded> {
        let ink = self.glow_renderer().coverage(layout)?;
        let mut padded = image::GrayImage::new(ink.width() + 10, ink.height() + 10);
        image::imageops::replace(&mut padded, &ink, 5, 5);
        let mask = image::imageops::blur(&padded, sigma * 0.5);
        let bitmap = self.glow_renderer().light_bitmap(&mask, [1.; 3])?;
        let span = (end - start).max(1.);
        let stops = [
            (0., 0.),
            ((0.13 * h / span).min(0.45), 1.),
            ((1. - 0.21 * h / span).max(0.55), 1.),
            (1., 0.),
        ]
        .map(|(position, a)| D2D1_GRADIENT_STOP {
            position,
            color: D2D1_COLOR_F { a, ..color },
        });
        unsafe {
            let stops = self.rt.CreateGradientStopCollection(
                &stops,
                D2D1_GAMMA_2_2,
                D2D1_EXTEND_MODE_CLAMP,
            )?;
            let brush = self
                .rt
                .CreateLinearGradientBrush(&Default::default(), None, &stops)?;
            Ok(Faded { bitmap, brush })
        }
    }
}
