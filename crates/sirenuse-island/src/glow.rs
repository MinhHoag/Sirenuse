//! Light is generated from the actual DirectWrite ink of each word, never a
//! rectangular slice of a blurred sentence. Only the active cue owns masks.
use super::*;
use image::{
    GrayImage, RgbaImage,
    imageops::{FilterType, fast_blur, resize},
};
use unicode_segmentation::UnicodeSegmentation;
use windows::Win32::Graphics::Gdi::*;

fn pt(x: f32, y: f32) -> Vector2 {
    Vector2 { X: x, Y: y }
}
fn bounds_rect(left: f32, top: f32, right: f32, bottom: f32) -> D2D_RECT_F {
    D2D_RECT_F {
        left,
        top,
        right,
        bottom,
    }
}

pub struct Renderer<'a> {
    pub factory: &'a ID2D1Factory,
    pub rt: &'a ID2D1RenderTarget,
    pub accent: [f32; 3],
    pub glow: &'a RefCell<Option<Glow>>,
    pub compact: bool,
}

pub struct Glow {
    letters: bool,
    accent: [f32; 3],
    words: Vec<sirenuse_core::model::Word>,
    layout: IDWriteTextLayout,
    cue: u64,
    parts: Vec<Part>,
}
struct Part {
    word: usize,
    letter: usize,
    count: usize,
    hit: DWRITE_HIT_TEST_METRICS,
    bounds: D2D_RECT_F,
    core: ID2D1Bitmap,
    halo: ID2D1Bitmap,
}

fn phase(p: f32, letter: usize, count: usize) -> (f32, f32) {
    let p = if count > 1 {
        ((p * (count as f32 + 2.6) - letter as f32) / 2.6).clamp(0., 1.)
    } else {
        p
    };
    let e = p * p * (3. - 2. * p);
    (e, (std::f32::consts::PI * e).sin().max(0.))
}

impl Renderer<'_> {
    // A half-size mask works for stage type. Keep full pixel detail at pill sizes.
    fn mask_scale(&self) -> f32 {
        if self.compact { 1. } else { 0.5 }
    }

    // DirectWrite handles the same shaping, bidi and Vietnamese marks as the visible text.
    pub fn coverage(&self, layout: &IDWriteTextLayout) -> Result<GrayImage> {
        unsafe {
            let mut m = DWRITE_TEXT_METRICS::default();
            layout.GetMetrics(&mut m)?;
            let scale = self.mask_scale();
            let w = (m.layoutWidth * scale).ceil() as i32;
            let h = (m.height * scale).ceil() as i32;
            let info = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: w,
                    biHeight: -h,
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let rt = self
                .factory
                .CreateDCRenderTarget(&D2D1_RENDER_TARGET_PROPERTIES {
                    r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
                    pixelFormat: D2D1_PIXEL_FORMAT {
                        format: DXGI_FORMAT_B8G8R8A8_UNORM,
                        alphaMode: D2D1_ALPHA_MODE_IGNORE,
                    },
                    dpiX: 96.,
                    dpiY: 96.,
                    ..Default::default()
                })?;
            let mut bits = std::ptr::null_mut();
            let bitmap = CreateDIBSection(None, &info, DIB_RGB_COLORS, &mut bits, None, 0)?;
            let dc = CreateCompatibleDC(None);
            if dc.is_invalid() {
                let _ = DeleteObject(bitmap.into());
                return Err(windows::core::Error::from_thread());
            }
            let previous = SelectObject(dc, bitmap.into());
            let result = (|| {
                rt.BindDC(
                    dc,
                    &RECT {
                        left: 0,
                        top: 0,
                        right: w,
                        bottom: h,
                    },
                )?;
                let brush = rt.CreateSolidColorBrush(&color(1., 1., 1., 1.), None)?;
                rt.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
                rt.SetTransform(&Matrix3x2 {
                    M11: scale,
                    M22: scale,
                    ..identity()
                });
                rt.BeginDraw();
                rt.Clear(Some(&color(0., 0., 0., 1.)));
                rt.DrawTextLayout(pt(0., 0.), layout, &brush, D2D1_DRAW_TEXT_OPTIONS_NONE);
                rt.EndDraw(None, None)?;
                let _ = GdiFlush();
                // A 32-bit DIB has exactly four bytes per pixel, with no row padding.
                let pixels =
                    std::slice::from_raw_parts(bits.cast::<u32>(), w as usize * h as usize);
                Ok(GrayImage::from_fn(w as u32, h as u32, |x, y| {
                    image::Luma([pixels[(y * w as u32 + x) as usize] as u8])
                }))
            })();
            drop(rt);
            let _ = SelectObject(dc, previous);
            let _ = DeleteDC(dc);
            let _ = DeleteObject(bitmap.into());
            result
        }
    }

    pub fn light_bitmap(&self, mask: &GrayImage, tint: [f32; 3]) -> Result<ID2D1Bitmap> {
        let pixels = RgbaImage::from_fn(mask.width(), mask.height(), |x, y| {
            let a = mask.get_pixel(x, y)[0];
            let [r, g, b] = tint.map(|c| (c * a as f32).round() as u8);
            image::Rgba([b, g, r, a])
        });
        unsafe {
            self.rt.CreateBitmap(
                D2D_SIZE_U {
                    width: mask.width(),
                    height: mask.height(),
                },
                Some(pixels.as_ptr().cast()),
                mask.width() * 4,
                &D2D1_BITMAP_PROPERTIES {
                    pixelFormat: D2D1_PIXEL_FORMAT {
                        format: DXGI_FORMAT_B8G8R8A8_UNORM,
                        alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                    },
                    dpiX: 96.,
                    dpiY: 96.,
                },
            )
        }
    }

    fn glow_parts(
        &self,
        layout: &IDWriteTextLayout,
        line: &Line,
        em: f32,
        letters: bool,
    ) -> Result<Glow> {
        let ink = self.coverage(layout)?;
        let mut parts = Vec::new();
        let tint = self.accent.map(|c| 0.38 + 0.62 * c);
        for (word, (start, len)) in lyrics::word_ranges(line).into_iter().enumerate() {
            let w = &line.words[word];
            let text = w.text.trim();
            let n = text.graphemes(true).count();
            let split = len > 0
                && n > 1
                && (letters || (w.end_ms.saturating_sub(w.time_ms) >= 900 && n <= 16));
            let count = if split { n } else { 1 };
            let mut at = start;
            for (letter, ch) in text.graphemes(true).take(count).enumerate() {
                let length = if split {
                    ch.encode_utf16().count() as u32
                } else {
                    len
                };
                if length == 0 {
                    continue;
                }
                let mut num = 0;
                unsafe {
                    let _ = layout.HitTestTextRange(at, length, 0., 0., None, &mut num);
                }
                at += length;
                if num == 0 {
                    continue;
                }
                let mut hits = vec![DWRITE_HIT_TEST_METRICS::default(); num as usize];
                unsafe {
                    layout.HitTestTextRange(
                        at - length,
                        length,
                        0.,
                        0.,
                        Some(&mut hits),
                        &mut num,
                    )?;
                }
                for hit in hits {
                    let scale = self.mask_scale();
                    let x = (hit.left * scale).round().max(0.) as u32;
                    let y = (hit.top * scale).round().max(0.) as u32;
                    let right = (((hit.left + hit.width) * scale).round() as u32).min(ink.width());
                    let bottom =
                        (((hit.top + hit.height) * scale).round() as u32).min(ink.height());
                    if right <= x || bottom <= y {
                        continue;
                    }
                    let pad = (em * if self.compact { 0.35 } else { 0.55 }).ceil() as u32;
                    let mut local = GrayImage::new(right - x + 2 * pad, bottom - y + 2 * pad);
                    let region = image::imageops::crop_imm(&ink, x, y, right - x, bottom - y);
                    image::imageops::replace(&mut local, &*region, pad as i64, pad as i64);
                    let (core, halo) = if self.compact {
                        // Blur the shaped ink at native resolution. Resampling this
                        // mask at pill size merges adjacent strokes into a haze.
                        (
                            image::imageops::blur(&local, (em * 0.04).max(0.5)),
                            image::imageops::blur(&local, (em * 0.095).max(0.9)),
                        )
                    } else {
                        let small = resize(
                            &local,
                            local.width().div_ceil(3),
                            local.height().div_ceil(3),
                            FilterType::Triangle,
                        );
                        (
                            fast_blur(&local, (em * 0.025).max(0.6)),
                            fast_blur(&small, (em * 0.05).max(0.6)),
                        )
                    };
                    let core = self.light_bitmap(&core, [1.; 3])?;
                    let halo = self.light_bitmap(&halo, tint)?;
                    let bounds = bounds_rect(
                        scale.recip() * (x as f32 - pad as f32),
                        scale.recip() * (y as f32 - pad as f32),
                        scale.recip() * (right + pad) as f32,
                        scale.recip() * (bottom + pad) as f32,
                    );
                    parts.push(Part {
                        word,
                        letter,
                        count,
                        hit,
                        bounds,
                        core,
                        halo,
                    });
                }
            }
        }
        Ok(Glow {
            letters,
            accent: self.accent,
            words: line.words.clone(),
            layout: layout.clone(),
            cue: line.time_ms,
            parts,
        })
    }

    fn parts(
        &self,
        layout: &IDWriteTextLayout,
        line: &Line,
        em: f32,
        letters: bool,
    ) -> Option<std::cell::Ref<'_, Glow>> {
        let mut cache = self.glow.borrow_mut();
        if cache.as_ref().is_none_or(|g| {
            g.letters != letters
                || g.layout != *layout
                || g.cue != line.time_ms
                || g.accent != self.accent
                || g.words != line.words
        }) {
            let Ok(g) = self.glow_parts(layout, line, em, letters) else {
                return None;
            };
            *cache = Some(g);
        }
        let parts = &cache.as_ref().unwrap().parts;
        if parts.is_empty() {
            return None;
        }
        drop(cache);
        Some(std::cell::Ref::map(self.glow.borrow(), |g| {
            g.as_ref().unwrap()
        }))
    }

    // Isolate the ink before blurring. A clipped copy of the whole sentence
    // lights adjacent rows and leaves a rectangular edge at the sweep tip.
    pub fn word_light(
        &self,
        layout: &IDWriteTextLayout,
        line: &Line,
        index: usize,
        origin: Vector2,
        progress: f32,
        strength: f32,
        typewriter: bool,
        draw_letter: impl Fn(D2D_RECT_F),
    ) -> bool {
        let mut em = 56.;
        let _ = unsafe { layout.GetFontSize(0, &mut em, None) };
        let Some(cache) = self.parts(layout, line, em, true) else {
            return false;
        };
        let mut found = false;
        for part in cache.parts.iter().filter(|p| p.word == index) {
            found = true;
            let amount = (progress * part.count as f32 - part.letter as f32).clamp(0., 1.);
            if amount <= 0. {
                continue;
            }
            let hit = part.hit;
            if strength > 0.001 {
                let r = part.bounds;
                let dst = bounds_rect(
                    origin.X + r.left,
                    origin.Y + r.top,
                    origin.X + r.right,
                    origin.Y + r.bottom,
                );
                let power = strength * if typewriter { 1. } else { amount };
                unsafe {
                    for (bitmap, gain) in [(&part.halo, 0.34), (&part.core, 0.30)] {
                        self.rt.DrawBitmap(
                            bitmap,
                            Some(&dst),
                            (power * gain).min(1.),
                            D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                            None,
                        );
                    }
                }
            }
            if typewriter {
                let x = origin.X + hit.left;
                let y = origin.Y + hit.top;
                draw_letter(bounds_rect(x, y, x + hit.width, y + hit.height));
            }
        }
        found
    }

    pub fn sing(
        &self,
        layout: &IDWriteTextLayout,
        line: &Line,
        pos: u64,
        origin: Vector2,
        alpha: f32,
        em: f32,
        level: u8,
        draw_ink: impl Fn(f32),
    ) -> bool {
        let Some(cache) = self.parts(layout, line, em, false) else {
            return false;
        };
        let parts = &cache.parts;
        let k: f32 = match level {
            0 => 0.,
            1 => 1.,
            _ => 1.7,
        };
        let pos = pos.saturating_add(40);
        let mut base = identity();
        unsafe {
            self.rt.GetTransform(&mut base);
        }
        for light in [true, false] {
            for part in parts {
                let word = &line.words[part.word];
                if word.time_ms > pos {
                    continue;
                }
                let p = lyrics::progress(pos, word.time_ms, word.end_ms);
                let (e, hop) = phase(p, part.letter, part.count);
                if e <= 0. {
                    continue;
                }
                let lit = (3. * e).min(1.);
                let hit = part.hit;
                let x = origin.X + hit.left;
                let y = origin.Y + hit.top;
                let mut matrix = base;
                let scale = 1. + 0.04 * hop;
                matrix.M11 *= scale;
                matrix.M22 *= scale;
                matrix.M31 += (x + hit.width * 0.5) * (base.M11 - matrix.M11);
                matrix.M32 += (y + hit.height * 0.8) * (base.M22 - matrix.M22) - em * 0.04 * lit;
                unsafe {
                    self.rt.SetTransform(&matrix);
                    if light {
                        let r = part.bounds;
                        let dst = bounds_rect(
                            origin.X + r.left,
                            origin.Y + r.top,
                            origin.X + r.right,
                            origin.Y + r.bottom,
                        );
                        let g = if p < 1. { k.max(0.6) } else { k };
                        let body = (0.30 + 0.70 * lit) * g * alpha;
                        let (halo_gain, core_gain) = if self.compact {
                            (0.10 + 0.26 * hop, 0.14 + 0.22 * hop)
                        } else if p < 1. {
                            (0.32 + 0.30 * hop, 0.30 + 0.25 * hop)
                        } else {
                            (0.34, 0.32)
                        };
                        // Bloom widens during a held syllable. Expand the light only,
                        // leaving the glyph positions and line breaks untouched.
                        let spread = if self.compact { 0. } else { em * 0.30 * hop };
                        let halo = bounds_rect(
                            dst.left - spread,
                            dst.top - spread,
                            dst.right + spread,
                            dst.bottom + spread,
                        );
                        self.rt.DrawBitmap(
                            &part.halo,
                            Some(&halo),
                            (halo_gain * body).min(1.),
                            D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                            None,
                        );
                        self.rt.DrawBitmap(
                            &part.core,
                            Some(&dst),
                            (core_gain * body).min(1.),
                            D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                            None,
                        );
                    } else {
                        self.rt.PushAxisAlignedClip(
                            &bounds_rect(x, y, x + hit.width, y + hit.height),
                            D2D1_ANTIALIAS_MODE_ALIASED,
                        );
                        draw_ink(lit * alpha);
                        self.rt.PopAxisAlignedClip();
                    }
                }
            }
        }
        unsafe {
            self.rt.SetTransform(&base);
        }
        true
    }
    pub fn ambient_light(
        &self,
        layout: &IDWriteTextLayout,
        light: &std::cell::OnceCell<ID2D1RadialGradientBrush>,
        origin: Vector2,
        em: f32,
        level: u8,
        amount: f32,
    ) {
        unsafe {
            let mut m = DWRITE_TEXT_METRICS::default();
            if layout.GetMetrics(&mut m).is_err() {
                return;
            }
            let center = pt(
                origin.X + m.left + m.width * 0.5,
                origin.Y + m.top + m.height * 0.5,
            );
            let rx = m.width * 0.5 + 1.1 * em;
            let ry = m.height * 0.5 + 0.7 * em;
            if light.get().is_none() {
                let [r, g, b] = self.accent.map(|c| 0.38 + 0.62 * c);
                let stops =
                    [(0., 1.), (0.55, 0.45), (1., 0.)].map(|(position, a)| D2D1_GRADIENT_STOP {
                        position,
                        color: color(r, g, b, a),
                    });
                if let Ok(brush) = self
                    .rt
                    .CreateGradientStopCollection(&stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP)
                    .and_then(|s| {
                        self.rt.CreateRadialGradientBrush(
                            &D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES {
                                center,
                                gradientOriginOffset: pt(0., 0.),
                                radiusX: rx,
                                radiusY: ry,
                            },
                            None,
                            &s,
                        )
                    })
                {
                    let _ = light.set(brush);
                }
            }
            if let Some(brush) = light.get() {
                brush.SetCenter(center);
                brush.SetOpacity(0.13 * amount * if level == 1 { 1. } else { 1.7 });
                self.rt.FillEllipse(
                    &D2D1_ELLIPSE {
                        point: center,
                        radiusX: rx,
                        radiusY: ry,
                    },
                    brush,
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn held_notes_advance_across_letters() {
        assert_eq!(phase(0., 0, 8).0, 0.);
        assert!(phase(0.3, 1, 8).0 > phase(0.3, 2, 8).0);
        assert_eq!(phase(0.3, 5, 8).0, 0.);
        assert!((phase(1., 7, 8).0 - 1.).abs() < 0.001);
    }
}
