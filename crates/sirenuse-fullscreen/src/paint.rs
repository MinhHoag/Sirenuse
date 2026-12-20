use super::*;
use sirenuse_core::{
    model::{Line, LyricsSyncKind, Singer},
    settings::SecondLineMode,
};
use std::cell::RefCell;
use windows::{
    Win32::Graphics::{
        Direct2D::{Common::*, *},
        DirectWrite::*,
        Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM,
    },
    core::{PCWSTR, Result},
};
use windows_numerics::Vector2;

struct CachedText {
    text: String,
    bounds: (f32, f32, f32, i32),
    layout: IDWriteTextLayout,
    height: f32,
}

pub(super) struct Canvas {
    rt: ID2D1HwndRenderTarget,
    write: IDWriteFactory,
    art: Option<(ID2D1Bitmap, ID2D1Bitmap)>,
    brush: ID2D1SolidColorBrush,
    family: Vec<u16>,
    layouts: RefCell<Vec<CachedText>>,
}

fn rect(left: f32, top: f32, right: f32, bottom: f32) -> D2D_RECT_F {
    D2D_RECT_F {
        left,
        top,
        right,
        bottom,
    }
}
fn pt(x: f32, y: f32) -> Vector2 {
    Vector2 { X: x, Y: y }
}
fn white(a: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: 1.,
        g: 1.,
        b: 1.,
        a,
    }
}

impl Canvas {
    pub fn new(hwnd: HWND) -> Result<Self> {
        unsafe {
            let factory: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let mut r = RECT::default();
            GetClientRect(hwnd, &mut r)?;
            let rt = factory.CreateHwndRenderTarget(
                &D2D1_RENDER_TARGET_PROPERTIES {
                    dpiX: 96.,
                    dpiY: 96.,
                    ..Default::default()
                },
                &D2D1_HWND_RENDER_TARGET_PROPERTIES {
                    hwnd,
                    pixelSize: D2D_SIZE_U {
                        width: r.right as u32,
                        height: r.bottom as u32,
                    },
                    ..Default::default()
                },
            )?;
            let brush = rt.CreateSolidColorBrush(&white(1.), None)?;
            let write = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            Ok(Self {
                layouts: RefCell::default(),
                rt,
                write,
                art: None,
                brush,
                family: "Segoe UI\0".encode_utf16().collect(),
            })
        }
    }
    pub fn size(&self) -> (f32, f32) {
        let s = unsafe { self.rt.GetSize() };
        (s.width, s.height)
    }
    pub fn clear_art(&mut self) {
        self.art = None;
    }
    pub fn upload(&mut self, c: &Content) -> Result<()> {
        self.layouts.get_mut().clear();
        self.family = c
            .settings
            .typography
            .font_family
            .encode_utf16()
            .chain(Some(0))
            .collect();
        let bitmap = |img: &RgbaImage| unsafe {
            self.rt.CreateBitmap(
                D2D_SIZE_U {
                    width: img.width(),
                    height: img.height(),
                },
                Some(img.as_ptr().cast()),
                img.width() * 4,
                &D2D1_BITMAP_PROPERTIES {
                    pixelFormat: D2D1_PIXEL_FORMAT {
                        format: DXGI_FORMAT_B8G8R8A8_UNORM,
                        alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                    },
                    dpiX: 96.,
                    dpiY: 96.,
                },
            )
        };
        self.art = match &c.art {
            Some((a, b)) => Some((bitmap(a)?, bitmap(b)?)),
            None => None,
        };
        Ok(())
    }
    fn layout(
        &self,
        text: &str,
        size: f32,
        width: f32,
        height: f32,
        weight: i32,
    ) -> Result<(IDWriteTextLayout, f32)> {
        let bounds = (size, width, height, weight);
        let mut cache = self.layouts.borrow_mut();
        if let Some(hit) = cache.iter().find(|e| e.bounds == bounds && e.text == text) {
            return Ok((hit.layout.clone(), hit.height));
        }
        unsafe {
            let format = self.write.CreateTextFormat(
                PCWSTR(self.family.as_ptr()),
                None,
                DWRITE_FONT_WEIGHT(weight),
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                size,
                w!("en-us"),
            )?;
            let layout = self.write.CreateTextLayout(
                &text.encode_utf16().collect::<Vec<_>>(),
                &format,
                width,
                height,
            )?;
            let trim = self.write.CreateEllipsisTrimmingSign(&format)?;
            layout.SetTrimming(
                &DWRITE_TRIMMING {
                    granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                    ..Default::default()
                },
                &trim,
            )?;
            let mut metrics = DWRITE_TEXT_METRICS::default();
            layout.GetMetrics(&mut metrics)?;
            let height = metrics.height.min(height);
            if cache.len() >= 32 {
                cache.remove(0);
            }
            cache.push(CachedText {
                text: text.into(),
                bounds,
                layout: layout.clone(),
                height,
            });
            Ok((layout, height))
        }
    }
    fn text(
        &self,
        text: &str,
        origin: Vector2,
        size: f32,
        width: f32,
        alpha: f32,
        weight: i32,
    ) -> Result<()> {
        let (layout, _) = self.layout(text, size, width, size * 1.5, weight)?;
        unsafe {
            self.brush.SetColor(&white(alpha));
            self.rt
                .DrawTextLayout(origin, &layout, &self.brush, D2D1_DRAW_TEXT_OPTIONS_CLIP);
        }
        Ok(())
    }
    pub fn draw(
        &self,
        s: Option<&Sample>,
        c: Option<&Content>,
        drag: Option<u64>,
        hint: bool,
    ) -> Result<()> {
        let (w, h) = self.size();
        let u = (w / 1920.).min(h / 1080.);
        unsafe {
            self.rt.BeginDraw();
            self.rt.Clear(Some(&D2D1_COLOR_F {
                r: 0.065,
                g: 0.075,
                b: 0.10,
                a: 1.,
            }));
            if let Some((wash, cover)) = &self.art {
                let edge = 0.39 * w;
                let side = h.max(edge);
                for (bitmap, dest) in [
                    (wash, rect(0., 0., w, h)),
                    (cover, rect(edge - side, 0., edge, side)),
                ] {
                    self.rt.DrawBitmap(
                        bitmap,
                        Some(&dest),
                        1.,
                        D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                        None,
                    );
                }
            }
            let result = self.foreground(s, c, drag, hint, u);
            self.rt.EndDraw(None, None)?;
            result
        }
    }
    fn foreground(
        &self,
        s: Option<&Sample>,
        c: Option<&Content>,
        drag: Option<u64>,
        hint: bool,
        u: f32,
    ) -> Result<()> {
        let (w, h) = self.size();
        if hint {
            self.text(
                "Esc   Exit full screen",
                pt(w * 0.45, h * 0.045),
                18. * u,
                240. * u,
                0.87,
                600,
            )?;
        }
        let Some(s) = s else {
            return self.text(
                "Waiting for Sirenuse",
                pt(w * 0.37, h * 0.35),
                48. * u,
                w * 0.6,
                1.,
                800,
            );
        };
        let status = &s.status;
        if let Some(t) = &status.track {
            self.text(
                &t.title,
                pt(w * 0.07, h * 0.775),
                46. * u,
                w * 0.55,
                1.,
                900,
            )?;
            self.text(
                &t.artist,
                pt(w * 0.07, h * 0.834),
                20. * u,
                w * 0.53,
                0.9,
                600,
            )?;
            self.text(
                &t.album,
                pt(w * 0.07, h * 0.862),
                16. * u,
                w * 0.53,
                0.62,
                500,
            )?;
        }
        if let Some(source) = status
            .lyrics_source
            .as_deref()
            .or(status.lyrics_provider.as_deref())
        {
            self.text(source, pt(w * 0.07, h * 0.947), 16. * u, w * 0.24, 0.8, 600)?;
        }
        if let Some((c, l)) =
            c.and_then(|c| Some((c, c.lyrics.as_ref().filter(|l| !l.lines.is_empty())?)))
        {
            self.context(l, &c.settings, s.position.saturating_add(s.elapsed()), u)?;
        } else {
            let fallback = if status.track.is_none() {
                "Play a song to see lyrics"
            } else if status.lyrics_status.to_lowercase().contains("loading") {
                "Finding lyrics…"
            } else {
                "Lyrics unavailable"
            };
            self.text(
                status.active_line_text.as_deref().unwrap_or(fallback),
                pt(w * 0.37, h * 0.35),
                46. * u,
                w * 0.58,
                0.9,
                800,
            )?;
        }
        self.controls(s, drag, u)
    }

    fn context(&self, l: &Lyrics, settings: &Settings, pos: u64, u: f32) -> Result<()> {
        let (w, h) = self.size();
        let (x, width) = (w * 0.37, w * 0.56);
        let ty = &settings.typography;
        let active = lyrics::active(l, pos);
        let index = active.unwrap_or(0);
        let line = &l.lines[index];
        let plain = l.sync == LyricsSyncKind::Plain;
        let size = 54. * u;
        let y = h * 0.28;
        let mut top = y - 34. * u;
        for prev in l.lines[..index]
            .iter()
            .rev()
            .filter(|l| !l.gap)
            .take(2)
            .enumerate()
        {
            let (layout, height) = self.layout(&prev.1.text, 41. * u, width, h * 0.115, 800)?;
            top -= height;
            if top < h * 0.065 {
                break;
            }
            unsafe {
                self.brush
                    .SetColor(&white(if prev.0 == 0 { 0.43 } else { 0.2 }));
                self.rt.DrawTextLayout(
                    pt(x, top),
                    &layout,
                    &self.brush,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                );
            }
            top -= 40. * u;
        }
        let text = if line.gap { "♪" } else { &line.text };
        let (layout, height) = self.layout(text, size, width, h * 0.34, 900)?;
        let sweep = ty.word_by_word && active.is_some() && !line.words.is_empty() && !line.gap;
        let mut color = white(1.);
        if ty.duet_colors {
            match line.singer {
                Singer::Left => color.r = 0.70,
                Singer::Right => color.g = 0.76,
                _ => {}
            }
        }
        unsafe {
            self.brush.SetColor(&D2D1_COLOR_F {
                a: if sweep {
                    0.54
                } else if active.is_none() && !plain {
                    0.65
                } else {
                    1.
                },
                ..color
            });
            self.rt
                .DrawTextLayout(pt(x, y), &layout, &self.brush, D2D1_DRAW_TEXT_OPTIONS_CLIP);
            if sweep {
                self.brush.SetColor(&color);
                self.sweep(&layout, line, pos, pt(x, y));
            }
        }
        let mut bottom = y + height + 15. * u;
        let secondary = lyrics::second_line(l, index, ty.second_line);
        let bg = line
            .bg
            .as_ref()
            .filter(|_| ty.bg_vocals)
            .map(|b| b.text.as_str());
        for text in [secondary, bg].into_iter().flatten() {
            let (layout, height) = self.layout(text, 30. * u, width, h * 0.087, 600)?;
            unsafe {
                self.brush.SetColor(&white(0.86));
                self.rt.DrawTextLayout(
                    pt(x, bottom),
                    &layout,
                    &self.brush,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                );
            }
            bottom += height + 10. * u;
        }
        let skip = usize::from(secondary.is_some() && ty.second_line == SecondLineMode::NextLine);
        for next in l.lines[index + 1 + skip..]
            .iter()
            .filter(|l| !l.gap)
            .take(if plain { 5 } else { 1 })
        {
            if bottom + 65. * u > h * 0.76 {
                break;
            }
            self.text(
                &next.text,
                pt(x, bottom + 14. * u),
                37. * u,
                width,
                if plain { 0.72 } else { 0.34 },
                750,
            )?;
            bottom += 66. * u;
        }
        Ok(())
    }

    // DirectWrite supplies visual runs for wrapped words and bidirectional text.
    fn sweep(&self, layout: &IDWriteTextLayout, line: &Line, pos: u64, origin: Vector2) {
        unsafe {
            for (word, (start, len)) in line.words.iter().zip(lyrics::word_ranges(line)) {
                if word.time_ms > pos {
                    break;
                }
                if len == 0 {
                    continue;
                }
                let mut count = 0;
                let _ = layout.HitTestTextRange(start, len, origin.X, origin.Y, None, &mut count);
                let mut hits = vec![DWRITE_HIT_TEST_METRICS::default(); count as usize];
                if layout
                    .HitTestTextRange(start, len, origin.X, origin.Y, Some(&mut hits), &mut count)
                    .is_err()
                {
                    continue;
                }
                let mut fill = hits.iter().map(|m| m.width).sum::<f32>()
                    * lyrics::progress(pos, word.time_ms, word.end_ms);
                for m in hits {
                    let width = fill.min(m.width);
                    if width <= 0. {
                        break;
                    }
                    let x = if m.bidiLevel % 2 == 1 {
                        m.left + m.width - width
                    } else {
                        m.left
                    };
                    self.rt.PushAxisAlignedClip(
                        &rect(x, m.top, x + width, m.top + m.height),
                        D2D1_ANTIALIAS_MODE_ALIASED,
                    );
                    self.rt.DrawTextLayout(
                        origin,
                        layout,
                        &self.brush,
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    );
                    self.rt.PopAxisAlignedClip();
                    fill -= width;
                }
            }
        }
    }

    fn controls(&self, s: &Sample, drag: Option<u64>, u: f32) -> Result<()> {
        let (w, h) = self.size();
        let duration = s.status.duration_ms;
        let pos = drag.unwrap_or_else(|| s.status.position_ms.saturating_add(s.elapsed()));
        let (x, y) = (w * 0.34, h * 0.905);
        let end = w * 0.66;
        let at = x + (end - x) * (pos as f32 / duration.max(1) as f32).min(1.);
        let time = |ms: u64| format!("{}:{:02}", ms / 60000, ms / 1000 % 60);
        self.text(&time(pos), pt(x, y + 6. * u), 15. * u, 100. * u, 0.8, 500)?;
        if duration > 0 {
            self.text(
                &format!("-{}", time(duration.saturating_sub(pos))),
                pt(end - 54. * u, y + 6. * u),
                15. * u,
                100. * u,
                0.8,
                500,
            )?;
        }
        unsafe {
            self.brush.SetColor(&white(0.28));
            self.rt
                .FillRectangle(&rect(x, y - 2. * u, end, y + 2. * u), &self.brush);
            self.brush.SetColor(&white(1.));
            if duration > 0 {
                self.rt
                    .FillRectangle(&rect(x, y - 2. * u, at, y + 2. * u), &self.brush);
                self.rt.FillEllipse(
                    &D2D1_ELLIPSE {
                        point: pt(at, y),
                        radiusX: 5. * u,
                        radiusY: 5. * u,
                    },
                    &self.brush,
                );
            }
            let y = h * 0.958;
            self.rt.FillEllipse(
                &D2D1_ELLIPSE {
                    point: pt(w * 0.5, y),
                    radiusX: 27. * u,
                    radiusY: 27. * u,
                },
                &self.brush,
            );
            for (center, code) in [
                (0.44, 0xE892),
                (0.56, 0xE893),
                (0.93, 0xE8BB),
                (0.5, if s.playing() { 0xE769 } else { 0xE768 }),
            ] {
                let size = if center == 0.5 { 21. * u } else { 17. * u };
                let format = self.write.CreateTextFormat(
                    w!("Segoe MDL2 Assets"),
                    None,
                    DWRITE_FONT_WEIGHT_NORMAL,
                    DWRITE_FONT_STYLE_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    size,
                    w!("en-us"),
                )?;
                format.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
                format.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
                self.brush.SetColor(&if center == 0.5 {
                    D2D1_COLOR_F {
                        a: 1.,
                        ..Default::default()
                    }
                } else {
                    white(0.95)
                });
                self.rt.DrawText(
                    &[code],
                    &format,
                    &rect(w * center - size, y - size, w * center + size, y + size),
                    &self.brush,
                    D2D1_DRAW_TEXT_OPTIONS_NONE,
                    DWRITE_MEASURING_MODE_NATURAL,
                );
            }
        }
        Ok(())
    }
}
