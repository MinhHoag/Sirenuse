//! Album-derived color engine: dominant palette, Liquid Color Wave frames, pre-blurred
//! cover, gradient stops. All pixel buffers are premultiplied BGRA (Direct2D native).

use image::imageops::FilterType;
use std::f32::consts::PI;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rgb {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

const fn rgb(r: u8, g: u8, b: u8) -> Rgb {
    Rgb { r, g, b }
}

pub const SOLID_DARK: Rgb = rgb(18, 18, 20);
/// Tasteful dark palette used when there is no usable cover art.
pub const FALLBACK_PALETTE: [Rgb; 5] =
    [rgb(35, 38, 74), rgb(58, 35, 64), rgb(22, 58, 64), rgb(42, 47, 58), rgb(64, 32, 42)];

pub const WAVE_W: usize = 48;
pub const WAVE_H: usize = 12;
pub const COVER_SIZE: usize = 32;
const MAX_COLORS: usize = 6;
const MIN_COLORS: usize = 4;
/// Minimum RGB distance between picked palette colors.
const MIN_COLOR_DISTANCE: f32 = 56.0;

/// 4 to 6 vivid but legible colors from PNG/JPEG bytes, or the fallback palette.
pub fn extract_palette(bytes: &[u8]) -> Vec<Rgb> {
    let Ok(img) = image::load_from_memory(bytes) else {
        return FALLBACK_PALETTE.to_vec();
    };
    let small = img.resize_exact(COVER_SIZE as u32, COVER_SIZE as u32, FilterType::Triangle).to_rgba8();

    // 4-bit-per-channel histogram: [r sum, g sum, b sum, count].
    let mut buckets = vec![[0u32; 4]; 4096];
    for p in small.pixels().filter(|p| p[3] >= 128) {
        let bucket = &mut buckets[(p[0] as usize >> 4) << 8 | (p[1] as usize >> 4) << 4 | p[2] as usize >> 4];
        for ch in 0..3 {
            bucket[ch] += p[ch] as u32;
        }
        bucket[3] += 1;
    }
    let mut candidates: Vec<(f32, Rgb)> = buckets
        .iter()
        .filter(|b| b[3] > 0)
        .map(|b| {
            let c = rgb((b[0] / b[3]) as u8, (b[1] / b[3]) as u8, (b[2] / b[3]) as u8);
            (b[3] as f32 * (0.35 + to_hsl(c).1), c)
        })
        .collect();
    candidates.sort_by(|a, b| b.0.total_cmp(&a.0));

    let mut picked: Vec<Rgb> = Vec::with_capacity(MAX_COLORS);
    for (_, c) in candidates {
        if picked.iter().all(|p| distance(*p, c) > MIN_COLOR_DISTANCE) {
            picked.push(c);
            if picked.len() == MAX_COLORS {
                break;
            }
        }
    }
    if picked.is_empty() {
        return FALLBACK_PALETTE.to_vec();
    }
    let mut out: Vec<Rgb> = picked.into_iter().map(enrich).collect();
    // Pad sparse covers with hue/lightness variants so the wave always has motion.
    let base = out.len();
    for k in 0..MIN_COLORS.saturating_sub(base) {
        let (h, s, l) = to_hsl(out[k % base]);
        let step = (k + 1) as f32;
        out.push(from_hsl((h + 0.06 * step).fract(), s, (l - 0.1 * step).clamp(0.15, 0.6)));
    }
    out
}

/// Clamps saturation and lightness so muddy covers get richer and white covers stay legible.
fn enrich(c: Rgb) -> Rgb {
    let (h, s, l) = to_hsl(c);
    if s < 0.08 {
        from_hsl(h, s, l.clamp(0.22, 0.55))
    } else {
        from_hsl(h, s.clamp(0.45, 0.85), l.clamp(0.28, 0.58))
    }
}

fn distance(a: Rgb, b: Rgb) -> f32 {
    let d = |x: u8, y: u8| (x as f32 - y as f32).powi(2);
    (d(a.r, b.r) + d(a.g, b.g) + d(a.b, b.b)).sqrt()
}

/// Returns (hue 0..1, saturation 0..1, lightness 0..1).
fn to_hsl(c: Rgb) -> (f32, f32, f32) {
    let (r, g, b) = (c.r as f32 / 255.0, c.g as f32 / 255.0, c.b as f32 / 255.0);
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let l = (max + min) / 2.0;
    let d = max - min;
    if d == 0.0 {
        return (0.0, 0.0, l);
    }
    let s = d / (1.0 - (2.0 * l - 1.0).abs());
    let h = if max == r {
        ((g - b) / d).rem_euclid(6.0)
    } else if max == g {
        (b - r) / d + 2.0
    } else {
        (r - g) / d + 4.0
    };
    (h / 6.0, s.min(1.0), l)
}

fn from_hsl(h: f32, s: f32, l: f32) -> Rgb {
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let hp = h.rem_euclid(1.0) * 6.0;
    let x = c * (1.0 - (hp % 2.0 - 1.0).abs());
    let (r, g, b) = match hp as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let m = l - c / 2.0;
    let to8 = |v: f32| ((v + m) * 255.0).round().clamp(0.0, 255.0) as u8;
    rgb(to8(r), to8(g), to8(b))
}

/// Renders one `WAVE_W x WAVE_H` Liquid Color Wave frame at time `t_sec` into `out`
/// (opaque premultiplied BGRA). `darkening` (0..1) dims toward black for text contrast.
pub fn render_wave(palette: &[Rgb], t_sec: f32, darkening: f32, out: &mut [u8]) {
    assert_eq!(out.len(), WAVE_W * WAVE_H * 4, "wave buffer must be WAVE_W x WAVE_H BGRA");
    let colors = if palette.is_empty() { &FALLBACK_PALETTE[..] } else { palette };
    let keep = 1.0 - darkening.clamp(0.0, 1.0);
    for (i, px) in out.chunks_exact_mut(4).enumerate() {
        let u = (i % WAVE_W) as f32 / (WAVE_W - 1) as f32;
        let v = (i / WAVE_W) as f32 / (WAVE_H - 1) as f32;
        let (mut acc, mut total) = ([0.0f32; 3], 0.0f32);
        for (k, c) in colors.iter().enumerate() {
            let k = k as f32;
            let phase = k * 1.7;
            let field = 0.5
                + 0.5
                    * (u * (2.0 + 0.6 * k) * PI + t_sec * (0.35 + 0.11 * k) + phase).sin()
                    * (v * (1.2 + 0.3 * k) * PI - t_sec * (0.27 + 0.07 * k) + 0.5 * phase).cos();
            let w = field.powi(4) + 1e-3;
            acc[0] += w * c.r as f32;
            acc[1] += w * c.g as f32;
            acc[2] += w * c.b as f32;
            total += w;
        }
        let ch = |v: f32| (v / total * keep).round() as u8;
        px.copy_from_slice(&[ch(acc[2]), ch(acc[1]), ch(acc[0]), 255]);
    }
}

/// `COVER_SIZE x COVER_SIZE` blurred cover (premultiplied BGRA), computed once per track
/// for the spinning backdrop. `None` when the bytes are not a decodable image.
pub fn blurred_cover(bytes: &[u8]) -> Option<Vec<u8>> {
    let small = image::load_from_memory(bytes)
        .ok()?
        .resize_exact(COVER_SIZE as u32, COVER_SIZE as u32, FilterType::Triangle)
        .to_rgba8();
    let mut px: Vec<[f32; 4]> = small
        .pixels()
        .map(|p| {
            let a = p[3] as f32 / 255.0;
            [p[0] as f32 * a, p[1] as f32 * a, p[2] as f32 * a, p[3] as f32]
        })
        .collect();
    // Three box passes approximate a Gaussian.
    for _ in 0..3 {
        box_blur(&mut px, 3);
    }
    Some(px.iter().flat_map(|p| [p[2], p[1], p[0], p[3]].map(|v| v.round().clamp(0.0, 255.0) as u8)).collect())
}

fn box_blur(px: &mut [[f32; 4]], radius: isize) {
    let n = COVER_SIZE as isize;
    let mut tmp = px.to_vec();
    for horizontal in [true, false] {
        for y in 0..n {
            for x in 0..n {
                let mut sum = [0.0f32; 4];
                for d in -radius..=radius {
                    let (sx, sy) = if horizontal { ((x + d).clamp(0, n - 1), y) } else { (x, (y + d).clamp(0, n - 1)) };
                    let p = px[(sy * n + sx) as usize];
                    for ch in 0..4 {
                        sum[ch] += p[ch];
                    }
                }
                tmp[(y * n + x) as usize] = sum.map(|s| s / (2 * radius + 1) as f32);
            }
        }
        px.copy_from_slice(&tmp);
    }
}

/// Up to three evenly spaced gradient stops for the Static Album Gradient backdrop.
pub fn gradient_stops(palette: &[Rgb]) -> Vec<(f32, Rgb)> {
    let colors = if palette.is_empty() { &FALLBACK_PALETTE[..] } else { palette };
    let picked = &colors[..colors.len().min(3)];
    if picked.len() == 1 {
        return vec![(0.0, picked[0]), (1.0, picked[0])];
    }
    let last = (picked.len() - 1) as f32;
    picked.iter().enumerate().map(|(i, c)| (i as f32 / last, *c)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{ImageFormat, Rgba, RgbaImage};
    use std::io::Cursor;

    fn png(img: RgbaImage) -> Vec<u8> {
        let mut out = Cursor::new(Vec::new());
        img.write_to(&mut out, ImageFormat::Png).unwrap();
        out.into_inner()
    }

    fn solid(c: [u8; 4]) -> Vec<u8> {
        png(RgbaImage::from_pixel(64, 64, Rgba(c)))
    }

    #[test]
    fn hsl_roundtrip() {
        for c in [rgb(255, 0, 0), rgb(12, 200, 99), rgb(128, 128, 128), rgb(30, 58, 110)] {
            let (h, s, l) = to_hsl(c);
            assert!(distance(from_hsl(h, s, l), c) <= 2.0, "{c:?}");
        }
    }

    #[test]
    fn quadrant_cover_yields_each_hue() {
        let quads = [[230, 20, 20, 255], [20, 200, 40, 255], [30, 40, 220, 255], [240, 220, 20, 255]];
        let img = RgbaImage::from_fn(64, 64, |x, y| Rgba(quads[(y / 32 * 2 + x / 32) as usize]));
        let palette = extract_palette(&png(img));
        assert!((MIN_COLORS..=MAX_COLORS).contains(&palette.len()), "{palette:?}");
        for hue in [0.0, 1.0 / 3.0, 2.0 / 3.0, 1.0 / 6.0] {
            let near = palette.iter().any(|c| {
                let d = (to_hsl(*c).0 - hue).abs();
                d.min(1.0 - d) < 0.05
            });
            assert!(near, "missing hue {hue} in {palette:?}");
        }
    }

    #[test]
    fn white_cover_is_toned_down_for_legibility() {
        let palette = extract_palette(&solid([255, 255, 255, 255]));
        assert!(palette.len() >= MIN_COLORS);
        for c in &palette {
            assert!(to_hsl(*c).2 <= 0.6, "{c:?}");
        }
    }

    #[test]
    fn muddy_cover_gets_saturation_boost() {
        let palette = extract_palette(&solid([110, 90, 70, 255]));
        assert!(to_hsl(palette[0]).1 >= 0.44, "{:?}", palette[0]);
        let distinct: std::collections::HashSet<_> = palette.iter().map(|c| (c.r, c.g, c.b)).collect();
        assert_eq!(distinct.len(), palette.len(), "padding adds distinct variants");
    }

    #[test]
    fn undecodable_or_transparent_cover_uses_fallback() {
        assert_eq!(extract_palette(b"not an image"), FALLBACK_PALETTE.to_vec());
        assert_eq!(extract_palette(&solid([255, 0, 0, 0])), FALLBACK_PALETTE.to_vec());
        assert_eq!(blurred_cover(b"nope"), None);
    }

    #[test]
    fn wave_is_opaque_premultiplied_varied_and_animated() {
        let palette = FALLBACK_PALETTE.to_vec();
        let mut a = vec![0u8; WAVE_W * WAVE_H * 4];
        let mut b = a.clone();
        render_wave(&palette, 0.0, 0.0, &mut a);
        render_wave(&palette, 1.5, 0.0, &mut b);
        assert!(a.chunks_exact(4).all(|p| p[3] == 255 && p[..3].iter().all(|&c| c <= p[3])));
        let first = &a[..4];
        assert!(a.chunks_exact(4).any(|p| p != first), "wave must not be flat");
        assert_ne!(a, b, "wave must move over time");
    }

    #[test]
    fn wave_darkening_and_empty_palette() {
        let mut buf = vec![0u8; WAVE_W * WAVE_H * 4];
        render_wave(&[], 0.3, 1.0, &mut buf);
        assert!(buf.chunks_exact(4).all(|p| p == [0, 0, 0, 255]));
    }

    #[test]
    fn blurred_cover_smooths_hard_edges() {
        let checker = RgbaImage::from_fn(64, 64, |x, y| {
            if (x / 8 + y / 8) % 2 == 0 { Rgba([255, 255, 255, 255]) } else { Rgba([0, 0, 0, 255]) }
        });
        let out = blurred_cover(&png(checker)).unwrap();
        assert_eq!(out.len(), COVER_SIZE * COVER_SIZE * 4);
        // Compare horizontal neighbors within each row (not across row wraps).
        let max_step = out
            .chunks_exact(COVER_SIZE * 4)
            .flat_map(|row| row.chunks_exact(4).collect::<Vec<_>>().windows(2).map(|w| w[0][0].abs_diff(w[1][0])).collect::<Vec<_>>())
            .max()
            .unwrap();
        assert!(max_step < 60, "neighbor step {max_step}");
    }

    #[test]
    fn blurred_cover_is_premultiplied() {
        let out = blurred_cover(&solid([255, 40, 0, 128])).unwrap();
        for p in out.chunks_exact(4) {
            assert_eq!(p[3], 128);
            assert!(p[..3].iter().all(|&c| c <= p[3]));
            assert!(p[2].abs_diff(128) <= 1, "red premultiplied by alpha: {p:?}");
        }
    }

    #[test]
    fn gradient_stops_span_zero_to_one() {
        let stops = gradient_stops(&FALLBACK_PALETTE);
        assert_eq!(stops.iter().map(|s| s.0).collect::<Vec<_>>(), [0.0, 0.5, 1.0]);
        let one = gradient_stops(&[SOLID_DARK]);
        assert_eq!(one, vec![(0.0, SOLID_DARK), (1.0, SOLID_DARK)]);
    }
}
