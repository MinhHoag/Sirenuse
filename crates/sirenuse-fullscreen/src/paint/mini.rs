use super::*;

impl Canvas {
    pub(crate) fn resize(&self, width: u32, height: u32) -> Result<()> {
        unsafe { self.rt.Resize(&D2D_SIZE_U { width, height }) }
    }

    pub(super) fn draw_mini(
        &self,
        s: Option<&Sample>,
        c: Option<&Content>,
        settings: &Settings,
        view: &ViewState,
        mini: Mini,
    ) -> Result<()> {
        let (w, h) = self.size();
        let wide = Mini::wide(w, h) && !mini.fallback;
        let show_lyrics = mini.lyrics && !mini.fallback;
        let art_width = if wide { w * 0.43 } else { w };
        let alpha = view.controls_alpha;
        let fill = |r: D2D_RECT_F, color: D2D1_COLOR_F| unsafe {
            self.brush.SetColor(&color);
            self.rt.FillRectangle(&r, &self.brush);
        };
        let label = |text: &str, x: f32, y: f32, width: f32, size: f32, a: f32| {
            self.text_aligned(text, pt(x, y), size, width, a, 650, TextAlign::Center)
        };
        fill(rect(0., 0., w, h), rgba(0.02, 0.03, 0.03, 0.44));
        if wide || !show_lyrics {
            let size = (art_width - 38.).min(h - 114.);
            let cx = art_width * 0.5;
            let cy = (h - 34.) * 0.5;
            match mini.art {
                0 => {
                    if let Some(b) = &self.cover_poster {
                        let side = art_width.max(h).min(art_width * 1.35);
                        unsafe {
                            self.rt.DrawBitmap(
                                b,
                                Some(&rect(0., (h - side) * 0.5, side, (h + side) * 0.5)),
                                1.,
                                D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                                None,
                            );
                        }
                    }
                }
                1 => {
                    if let Some(b) = &self.cover_sharp {
                        self.draw_rounded_cover(
                            b,
                            rect(
                                cx - size / 2.,
                                cy - size / 2.,
                                cx + size / 2.,
                                cy + size / 2.,
                            ),
                            9.,
                        )?;
                    }
                }
                _ => self.draw_vinyl(cx, cy, size * 0.49, view.vinyl_angle, 0.45)?,
            }
        }
        if wide || show_lyrics {
            let left = if wide { art_width + 8. } else { 18. };
            let width = w - left - 18.;
            if let Some((sample, lyrics)) = s.zip(
                c.and_then(|v| v.lyrics.as_ref())
                    .filter(|l| !l.lines.is_empty()),
            ) {
                let b = LyricsBox {
                    x: left,
                    width,
                    top_limit: 36.,
                    bottom_limit: h - 72.,
                    anchor_y: (h - 40.) * 0.5 - 23.,
                    base_size: settings.typography.mini_font_size as f32,
                    max_prev: 3,
                    max_next: 3,
                };
                self.context(
                    lyrics,
                    settings,
                    StageLayout::LyricsOnly,
                    b,
                    sample.position.saturating_add(sample.elapsed()),
                    0.37,
                )?;
            } else {
                label("Waiting for lyrics", left, h * 0.4, width, 16., 0.76)?;
            }
        }
        let track = s.and_then(|s| s.status.track.as_ref());
        for i in 0..32 {
            let f = i as f32 / 32.;
            fill(
                rect(
                    0.,
                    h - 104. + i as f32 * 3.25,
                    w,
                    h - 104. + (i + 1) as f32 * 3.25,
                ),
                rgba(0., 0., 0., 0.66 * f),
            );
        }
        self.text_aligned(
            track.map_or("Sirenuse", |t| &t.title),
            pt(15., h - 56.),
            20.,
            w - 30.,
            1.,
            800,
            TextAlign::Left,
        )?;
        self.text_aligned(
            track.map_or("Play a song", |t| &t.artist),
            pt(16., h - 28.),
            13.,
            w - 32.,
            0.75,
            500,
            TextAlign::Left,
        )?;
        let duration = s.map_or(0, |v| v.status.duration_ms);
        let pos = view
            .drag
            .unwrap_or_else(|| s.map_or(0, |v| v.status.position_ms.saturating_add(v.elapsed())));
        let f = (pos as f32 / duration.max(1) as f32).min(1.);
        if alpha > 0.01 {
            fill(rect(0., 0., w, h - 61.), rgba(0., 0., 0., 0.56 * alpha));
            let cy = (h - 34.) * 0.49;
            for (x, key, glyph) in [
                (w / 2. - 60., ControlHit::Previous, "|◀"),
                (w / 2. + 60., ControlHit::Next, "▶|"),
            ] {
                label(
                    glyph,
                    x - 21.,
                    cy - 12.,
                    42.,
                    17.,
                    alpha * if view.hover == Some(key) { 1. } else { 0.87 },
                )?;
            }
            unsafe {
                self.brush.SetColor(&white(alpha));
                self.rt.FillEllipse(
                    &D2D1_ELLIPSE {
                        point: pt(w / 2., cy),
                        radiusX: 23.,
                        radiusY: 23.,
                    },
                    &self.brush,
                );
                self.brush.SetColor(&rgba(0.05, 0.06, 0.06, alpha));
                if s.is_some_and(Sample::playing) {
                    for x in [-7., 2.] {
                        self.rt.FillRectangle(
                            &rect(w / 2. + x, cy - 8., w / 2. + x + 5., cy + 8.),
                            &self.brush,
                        );
                    }
                } else {
                    for i in 0..14 {
                        let x = w / 2. - 5. + i as f32;
                        let dy = (14 - i) as f32 * 0.65;
                        self.rt
                            .FillRectangle(&rect(x, cy - dy, x + 1.1, cy + dy), &self.brush);
                    }
                }
            }
            let stamp = |ms: u64| format!("{}:{:02}", ms / 60000, ms / 1000 % 60);
            for (x, ms, align) in [
                (14., pos, TextAlign::Left),
                (w - 84., duration, TextAlign::Right),
            ] {
                self.text_aligned(&stamp(ms), pt(x, h - 94.), 12., 70., alpha, 500, align)?;
            }
            fill(rect(14., h - 72., w - 14., h - 68.), white(0.28 * alpha));
            fill(
                rect(14., h - 72., 14. + (w - 28.) * f, h - 68.),
                white(alpha),
            );
        }
        // Keep view switches discoverable even while transport is hidden.
        let a = 0.65 + 0.35 * alpha;
        for (x, key, glyph, on) in [
            (20., ControlHit::Pin, "", mini.pinned),
            (w - 171., ControlHit::Island, "", false),
            (w - 133., ControlHit::Stage, "", false),
            (w - 95., ControlHit::Artwork, "◉", !show_lyrics),
            (w - 57., ControlHit::Words, "≡", show_lyrics),
            (w - 19., ControlHit::Exit, "×", false),
        ] {
            if view.hover == Some(key) || on {
                unsafe {
                    self.brush.SetColor(&white(if on { 0.24 } else { 0.13 }));
                    self.rt.FillRoundedRectangle(
                        &D2D1_ROUNDED_RECT {
                            rect: rect(x - 16., 7., x + 16., 33.),
                            radiusX: 6.,
                            radiusY: 6.,
                        },
                        &self.brush,
                    );
                }
            }
            if glyph.is_empty() {
                unsafe {
                    self.brush.SetColor(&white(a));
                    let stroke = |x1: f32, y1: f32, x2: f32, y2: f32| {
                        self.rt.DrawLine(
                            pt(x + x1, 20. + y1),
                            pt(x + x2, 20. + y2),
                            &self.brush,
                            1.65,
                            None,
                        )
                    };
                    match key {
                        ControlHit::Pin => {
                            for (x1, y1, x2, y2) in [
                                (-5., -7., 5., -7.),
                                (-4., -7., -3., -1.),
                                (4., -7., 3., -1.),
                                (-3., -1., -6., 2.),
                                (3., -1., 6., 2.),
                                (-6., 2., 6., 2.),
                                (0., 2., 0., 8.),
                            ] {
                                stroke(x1, y1, x2, y2);
                            }
                            if !mini.pinned {
                                stroke(-8., -8., 8., 8.);
                            }
                        }
                        ControlHit::Island => self.rt.DrawRoundedRectangle(
                            &D2D1_ROUNDED_RECT {
                                rect: rect(x - 9., 16., x + 9., 24.),
                                radiusX: 4.,
                                radiusY: 4.,
                            },
                            &self.brush,
                            1.7,
                            None,
                        ),
                        _ => {
                            for dx in [-1., 1.] {
                                for dy in [-1., 1.] {
                                    stroke(dx * 8., dy * 7., dx * 3., dy * 7.);
                                    stroke(dx * 8., dy * 7., dx * 8., dy * 2.);
                                }
                            }
                        }
                    }
                }
            } else {
                label(glyph, x - 18., 6., 36., 20., a)?;
            }
        }
        if let Some((text, x)) = match view.hover {
            Some(ControlHit::Pin) => Some((if mini.pinned { "Unpin" } else { "Pin on top" }, 22.)),
            Some(ControlHit::Island) => Some(("Dynamic Island", w - 171.)),
            Some(ControlHit::Stage) => Some(("Fullscreen", w - 133.)),
            Some(ControlHit::Words) => Some((
                if show_lyrics {
                    "Hide lyrics"
                } else {
                    "Show lyrics"
                },
                w - 57.,
            )),
            Some(ControlHit::Artwork) => Some(("Change artwork", w - 95.)),
            _ => None,
        } {
            self.hint(text, x, 39.)?;
        }
        let grip = (40. + w - 190.) * 0.5 - 8.5;
        for i in 0..4 {
            for j in 0..2 {
                let x = grip + i as f32 * 5.;
                let y = 17. + j as f32 * 5.;
                fill(rect(x, y, x + 2., y + 2.), white(0.48));
            }
        }
        if alpha < 1. {
            fill(rect(0., h - 2., w * f, h), white(0.85 * (1. - alpha)));
        }
        Ok(())
    }
}
