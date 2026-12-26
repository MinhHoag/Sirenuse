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
            let width = w - left - 44.;
            if let Some((sample, lyrics)) = s.zip(
                c.and_then(|v| v.lyrics.as_ref())
                    .filter(|l| !l.lines.is_empty()),
            ) {
                let nearby = if settings.mini.show_surrounding_lines { 3 } else { 0 };
                let b = LyricsBox {
                    x: left,
                    width,
                    top_limit: 36.,
                    bottom_limit: h - 72.,
                    anchor_y: (h - 40.) * 0.5 - 23.,
                    base_size: settings.typography.mini_font_size as f32,
                    max_prev: nearby,
                    max_next: nearby,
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
        self.amb_vgrad(0., w, h - 104., h, [0.; 3], 0., 0.66);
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
        if alpha > 0.01 && view.popover == Popover::None {
            fill(rect(0., 0., w, h), rgba(0., 0., 0., 0.44 * alpha));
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
                self.text_aligned(&stamp(ms), pt(x, h - 97.), 12., 70., alpha, 500, align)?;
            }
            // Subtle hover controls centered between timestamps: Translate, Refresh, Audio.
            let mid_y = h - 90.;
            let muted = view.audio_state.as_ref().is_some_and(|a| a.muted);
            for (dx, key, code) in [
                (-34., ControlHit::Translate, 0xE775u16),
                (0., ControlHit::Refetch, 0xE72Cu16),
                (34., ControlHit::Audio, if muted { 0xE74Fu16 } else { 0xE767u16 }),
            ] {
                let cx = w * 0.5 + dx;
                let active_btn = (key == ControlHit::Translate && view.translating)
                    || (key == ControlHit::Audio && view.popover == Popover::Audio);
                if view.hover == Some(key) || active_btn {
                    unsafe {
                        self.brush.SetColor(&white(if active_btn {
                            0.16 * alpha
                        } else {
                            0.10 * alpha
                        }));
                        self.rt.FillRoundedRectangle(
                            &D2D1_ROUNDED_RECT {
                                rect: rect(cx - 12., mid_y - 11., cx + 12., mid_y + 11.),
                                radiusX: 6.,
                                radiusY: 6.,
                            },
                            &self.brush,
                        );
                    }
                }
                self.draw_mdl2_icon(code, cx, mid_y, 13.5, white(0.92 * alpha))?;
            }
            fill(rect(14., h - 72., w - 14., h - 68.), white(0.28 * alpha));
            fill(
                rect(14., h - 72., 14. + (w - 28.) * f, h - 68.),
                white(alpha),
            );
        }
        // Keep view switches discoverable even while transport is hidden.
        let a = 0.65 + 0.35 * alpha;
        for (x, y, key) in std::iter::once((20., 19., ControlHit::Pin)).chain(
            Mini::RAIL.into_iter().enumerate().map(|(row, key)| (w - 19., 19. + row as f32 * 38., key))
        ) {
            let on = match key {
                ControlHit::Pin => mini.pinned,
                ControlHit::Words => show_lyrics,
                ControlHit::Artwork => !show_lyrics,
                _ => false,
            };
            if view.hover == Some(key) || on {
                unsafe {
                    self.brush.SetColor(&white(if on { 0.24 } else { 0.13 }));
                    self.rt.FillRoundedRectangle(
                        &D2D1_ROUNDED_RECT {
                            rect: rect(x - 15., y - 15., x + 15., y + 15.),
                            radiusX: 6.,
                            radiusY: 6.,
                        },
                        &self.brush,
                    );
                }
            }
            {
                unsafe {
                    self.brush.SetColor(&white(a));
                    let stroke = |x1: f32, y1: f32, x2: f32, y2: f32| {
                        self.rt.DrawLine(
                            pt(x + x1, y + y1),
                            pt(x + x2, y + y2),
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
                        ControlHit::Exit => {
                            stroke(-6., -6., 6., 6.);
                            stroke(6., -6., -6., 6.);
                        }
                        ControlHit::Words => {
                            for dy in [-5., 0., 5.] { stroke(-7., dy, if dy == 5. { 3. } else { 7. }, dy); }
                        }
                        ControlHit::Artwork => {
                            self.rt.DrawEllipse(&D2D1_ELLIPSE { point: pt(x,y), radiusX: 8., radiusY: 8. }, &self.brush, 1.6, None);
                            self.rt.FillEllipse(&D2D1_ELLIPSE { point: pt(x,y), radiusX: 3., radiusY: 3. }, &self.brush);
                        }
                        ControlHit::Island => self.rt.DrawRoundedRectangle(
                            &D2D1_ROUNDED_RECT {
                                rect: rect(x - 9., y - 4., x + 9., y + 4.),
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
            }
        }
        if view.popover == Popover::None
            && let Some(key) = view.hover
        {
            let hint = match key {
                ControlHit::Pin => if mini.pinned { "Unpin" } else { "Pin on top" },
                ControlHit::Island => "Dynamic Island",
                ControlHit::Stage => "Fullscreen",
                ControlHit::Words => if show_lyrics { "Hide lyrics" } else { "Show lyrics" },
                ControlHit::Artwork => "Change artwork",
                ControlHit::Exit => "Close",
                _ => "",
            };
            if let Some(row) = Mini::RAIL.iter().position(|&k| k == key) {
                self.hint(hint, w - 56. - hint.len() as f32 * 3.75, 6. + row as f32 * 38.)?;
            } else if key == ControlHit::Pin {
                self.hint(hint, 44., 38.)?;
            } else if matches!(
                key,
                ControlHit::Translate | ControlHit::Refetch | ControlHit::Audio
            ) && alpha > 0.15
            {
                let (label, dx) = match key {
                    ControlHit::Translate => (
                        if view.translating {
                            "Hide translation"
                        } else {
                            "Translate lyrics"
                        },
                        -34.,
                    ),
                    ControlHit::Refetch => ("Refresh lyrics", 0.),
                    _ => ("Volume and output", 34.),
                };
                self.hint(label, w * 0.5 + dx, h - 134.)?;
            }
        }
        if let Some(sample) = s {
            let pill = mini_source_pill_rect_w(w, view.source_pill_w);
            self.draw_source_pill(
                pill,
                &sample.status.media_sources,
                view.popover == Popover::Sources,
                view.hover == Some(ControlHit::Sources),
                0.96,
                1.0,
            )?;
            match view.popover {
                Popover::Sources => {
                    let pop = mini_source_popover_rect_rows(w, h, sample.status.media_sources.len());
                    self.draw_source_popover(
                        pop,
                        "Sources",
                        &sample.status.media_sources,
                        sample.status.pinned_source.as_deref(),
                        view.sources_scroll,
                        MINI_SOURCES_VISIBLE,
                        38.,
                        4.,
                        8.,
                        view.hover,
                        false,
                    )?;
                }
                Popover::Audio => {
                    if let Some(audio) = view.audio_state.as_ref() {
                        let pop = mini_audio_popover_rect(w, h, audio.outputs.len());
                        self.draw_audio_popover(
                            pop,
                            audio,
                            view.audio_scroll,
                            MINI_AUDIO_VISIBLE,
                            1.0,
                            view.hover,
                            false,
                        )?;
                    }
                }
                _ => {}
            }
        }
        if view.popover != Popover::Audio
            && view.volume_osd_until.is_some()
            && let Some(audio) = view.audio_state.as_ref()
        {
            self.draw_volume_osd(audio, w, 40.)?;
        }
        if alpha < 1. && settings.mini.show_progress_bar {
            fill(rect(0., h - 2., w * f, h), white(0.85 * (1. - alpha)));
        }
        Ok(())
    }
}
