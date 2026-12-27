mod flip;
use sirenuse_island::glow;
mod stack;
mod ambience;
mod mini;
use super::*;
use sirenuse_core::{
    model::{Line, LyricsSyncKind, Singer},
    settings::{SecondLineMode, TextAlign, TextColorMode},
};
use std::cell::RefCell;
use windows::{
    Win32::Graphics::{
        Direct2D::{Common::*, *},
        DirectWrite::*,
        Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM,
    },
    core::{Interface, PCWSTR, Result},
};
use windows_numerics::{Matrix3x2, Vector2};

pub(crate) struct ViewState {
    pub drag: Option<u64>,
    pub controls_alpha: f32,
    pub hover: Option<ControlHit>,
    pub popover: Popover,
    pub sources_scroll: usize,
    pub audio_state: Option<sirenuse_win::audio::AudioState>,
    pub audio_scroll: usize,
    pub volume_osd_until: Option<Instant>,
    pub source_pill_w: f32,
    pub mini: Option<Mini>,
    pub windowed: bool,
    pub translating: bool,
    pub anim_phase: f32,
    pub orbit_seconds: f32,
    pub vinyl_angle: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum StageLayout {
    Split,
    Mirrored,
    Poster,
    LyricsOnly,
    Vinyl,
    Stage,
    Captions,
}

impl StageLayout {
    pub fn from_u8(v: u8) -> Self {
        match v {
            0 => Self::Split,
            1 => Self::Mirrored,
            2 => Self::Poster,
            3 => Self::LyricsOnly,
            4 => Self::Vinyl,
            5 => Self::Stage,
            6 => Self::Captions,
            _ => Self::Poster,
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct LyricsBox {
    x: f32,
    width: f32,
    top_limit: f32,
    anchor_y: f32,
    bottom_limit: f32,
    max_prev: usize,
    max_next: usize,
    base_size: f32,
}

#[derive(PartialEq)]
struct TextKey {
    lyric: bool,
    size: u32,
    width: u32,
    height: u32,
    weight: i32,
    align: u8,
    line_spacing: u32,
}

struct CachedText {
    text: String,
    key: TextKey,
    layout: IDWriteTextLayout,
    height: f32,
}

struct WordGeometry {
    layout: IDWriteTextLayout,
    time_ms: u64,
    runs: Vec<Vec<DWRITE_HIT_TEST_METRICS>>,
}

struct Orbit {
    target: ID2D1BitmapRenderTarget,
    bitmap: ID2D1Bitmap,
    last_tick: Option<u64>,
    size: (f32, f32),
}

pub(super) struct Canvas {
    mini: bool,
    factory: ID2D1Factory,
    rt: ID2D1RenderTarget,
    flip: Option<flip::Flip>,
    write: IDWriteFactory,
    wash: Option<ID2D1Bitmap>,
    orbit_mask: Option<ID2D1Bitmap>,
    orbit: RefCell<Option<Orbit>>,
    cover_sharp: Option<ID2D1Bitmap>,
    cover_poster: Option<ID2D1Bitmap>,
    accent: [f32; 3],
    brush: ID2D1SolidColorBrush,
    family: Vec<u16>,
    layouts: RefCell<Vec<CachedText>>,
    layers: RefCell<Vec<stack::SoftLayer>>,
    rows: RefCell<Option<stack::RowCache>>,
    glow: RefCell<Option<glow::Glow>>,
    word_geometry: RefCell<Option<WordGeometry>>,
    sweep_brush: RefCell<Option<(D2D1_COLOR_F, ID2D1LinearGradientBrush)>>,
    icon_formats: RefCell<Vec<(f32, IDWriteTextFormat)>>,
}

fn identity() -> Matrix3x2 {
    Matrix3x2 {
        M11: 1.,
        M22: 1.,
        ..Default::default()
    }
}

fn transform_scale_translate(cx: f32, cy: f32, scale: f32, tx: f32, ty: f32) -> Matrix3x2 {
    Matrix3x2 {
        M11: scale,
        M12: 0.,
        M21: 0.,
        M22: scale,
        M31: cx * (1. - scale) + tx,
        M32: cy * (1. - scale) + ty,
    }
}

fn cue_transform(style: u8, t: f32, cx: f32, cy: f32, em: f32) -> Matrix3x2 {
    let (scale, vertical, dx, dy, skew) = match style {
        4 => (1. - 0.076 * t, 1., 0., 0.45 * t, 0.),
        5 => (1. - 0.12 * t, 1. - 0.34 * t, 0., 0., 0.),
        6 => (1. - 0.03 * t, 1., 1.8 * t, 0., -0.14 * t),
        7 => (1. - 0.28 * t, 1., 0., 0., 0.),
        8 => (
            1.,
            (t * std::f32::consts::FRAC_PI_2).cos().max(0.02),
            0.,
            0.,
            0.,
        ),
        9 => (1. - 0.23 * t, 1., 0., 0.25 * t, 0.),
        11 => (1. - 0.15 * t, 1., 0., 0., 0.),
        _ => (1., 1., 0., 0., 0.),
    };
    let mut m = transform_scale_translate(cx, cy, scale, dx * em, dy * em);
    m.M22 *= vertical;
    m.M32 += cy * scale * (1. - vertical);
    m.M21 = skew;
    m.M31 -= skew * cy;
    m
}

fn transform_rotate(cx: f32, cy: f32, angle_deg: f32) -> Matrix3x2 {
    let rad = angle_deg.to_radians();
    let (sin, cos) = rad.sin_cos();
    Matrix3x2 {
        M11: cos,
        M12: sin,
        M21: -sin,
        M22: cos,
        M31: cx - cx * cos + cy * sin,
        M32: cy - cx * sin - cy * cos,
    }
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

fn rgba(r: f32, g: f32, b: f32, a: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F { r, g, b, a }
}

fn white(a: f32) -> D2D1_COLOR_F {
    rgba(1., 1., 1., a)
}

fn poster_title_y(h: f32, u: f32, alpha: f32) -> f32 {
    let active = (h * 0.755).min(h * 0.892 - 132. * u);
    let idle = h - 158. * u;
    active + (idle - active).max(0.) * (1. - alpha)
}

fn text_shadow_passes(size: f32, alpha: f32) -> [(f32, f32, f32); 2] {
    let a = alpha.clamp(0., 1.);
    [
        (0., (size * 0.040).clamp(0.8, 1.8), (0.10 * a).clamp(0., 0.28)),
        (0., (size * 0.020).clamp(0.45, 1.0), (0.16 * a).clamp(0., 0.48)),
    ]
}

fn align_to_dwrite(align: TextAlign) -> DWRITE_TEXT_ALIGNMENT {
    match align {
        TextAlign::Left => DWRITE_TEXT_ALIGNMENT_LEADING,
        TextAlign::Center => DWRITE_TEXT_ALIGNMENT_CENTER,
        TextAlign::Right => DWRITE_TEXT_ALIGNMENT_TRAILING,
    }
}

fn align_code(align: TextAlign) -> u8 {
    match align {
        TextAlign::Left => 0,
        TextAlign::Center => 1,
        TextAlign::Right => 2,
    }
}

fn poster_width(w: f32) -> f32 {
    (w * 0.46).clamp(360., 820.).min(w * 0.50)
}

fn masked_poster(source: &RgbaImage, w: f32, h: f32) -> RgbaImage {
    let side = source.width().min(source.height());
    let aspect = poster_width(w) / h.max(1.);
    let width = (side as f32 * aspect.min(1.)).round().max(1.) as u32;
    let height = (side as f32 * (1. / aspect).min(1.)).round().max(1.) as u32;
    let mut crop = image::imageops::crop_imm(
        source,
        (source.width() - width) / 2,
        (source.height() - height) / 2,
        width,
        height,
    )
    .to_image();
    for (x, y, pixel) in crop.enumerate_pixels_mut() {
        let right = ((0.98 - x as f32 / width as f32) / 0.53).clamp(0., 1.);
        let bottom = ((1. - y as f32 / height as f32) / 0.42).clamp(0., 1.);
        let alpha = right * bottom;
        for channel in &mut pixel.0 {
            *channel = (*channel as f32 * alpha).round() as u8;
        }
    }
    crop
}

fn lyrics_box(layout: StageLayout, w: f32, h: f32, u: f32) -> LyricsBox {
    match layout {
        StageLayout::Split => LyricsBox {
            x: w * 0.42,
            width: w * 0.51,
            top_limit: h * 0.08,
            anchor_y: h * 0.36,
            bottom_limit: h * 0.80,
            max_prev: 2,
            max_next: 2,
            base_size: 52. * u,
        },
        StageLayout::Mirrored => LyricsBox {
            x: w * 0.07,
            width: w * 0.51,
            top_limit: h * 0.08,
            anchor_y: h * 0.36,
            bottom_limit: h * 0.80,
            max_prev: 2,
            max_next: 2,
            base_size: 52. * u,
        },
        StageLayout::Poster => LyricsBox {
            x: w * 0.37,
            width: w * 0.56,
            top_limit: h * 0.045,
            anchor_y: h * 0.365,
            bottom_limit: h * 0.865,
            max_prev: 2,
            max_next: 2,
            base_size: 54. * u,
        },
        StageLayout::LyricsOnly => LyricsBox {
            x: w * 0.12,
            width: w * 0.76,
            top_limit: h * 0.08,
            anchor_y: h * 0.38,
            bottom_limit: h * 0.80,
            max_prev: 2,
            max_next: 2,
            base_size: 60. * u,
        },
        StageLayout::Vinyl => LyricsBox {
            x: w * 0.43,
            width: w * 0.50,
            top_limit: h * 0.08,
            anchor_y: h * 0.36,
            bottom_limit: h * 0.80,
            max_prev: 2,
            max_next: 2,
            base_size: 52. * u,
        },
        StageLayout::Stage => LyricsBox {
            x: w * 0.12,
            width: w * 0.76,
            top_limit: h * 0.36,
            anchor_y: h * 0.52,
            bottom_limit: h * 0.82,
            max_prev: 1,
            max_next: 2,
            base_size: 52. * u,
        },
        StageLayout::Captions => LyricsBox {
            x: w * 0.10,
            width: w * 0.80,
            top_limit: h * 0.62,
            anchor_y: h * 0.65,
            bottom_limit: h * 0.84,
            max_prev: 0,
            max_next: 1,
            base_size: 46. * u,
        },
    }
}

fn source_palette(
    is_browser: bool,
    alpha: f32,
) -> (D2D1_COLOR_F, D2D1_COLOR_F, D2D1_COLOR_F, D2D1_COLOR_F) {
    if is_browser {
        (
            rgba(0.38, 0.65, 0.98, alpha),
            rgba(0.58, 0.77, 0.99, alpha),
            rgba(0.38, 0.65, 0.98, 0.18 * alpha),
            rgba(0.38, 0.65, 0.98, 0.42 * alpha),
        )
    } else {
        (
            rgba(0.29, 0.87, 0.50, alpha),
            rgba(0.53, 0.94, 0.67, alpha),
            rgba(0.29, 0.87, 0.50, 0.16 * alpha),
            rgba(0.29, 0.87, 0.50, 0.36 * alpha),
        )
    }
}

impl Canvas {
    pub fn new(hwnd: HWND, mini: bool) -> Result<Self> {
        unsafe {
            let factory: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let mut r = RECT::default();
            GetClientRect(hwnd, &mut r)?;
            let width = r.right.max(1) as u32;
            let height = r.bottom.max(1) as u32;
            let direct = if mini { None } else { flip::Flip::new(hwnd, &factory, width, height).ok() };
            let (rt, flip) = if let Some((rt, chain)) = direct {
                (rt, Some(chain))
            } else {
                let target = factory.CreateHwndRenderTarget(
                    &D2D1_RENDER_TARGET_PROPERTIES { dpiX: 96., dpiY: 96., ..Default::default() },
                    &D2D1_HWND_RENDER_TARGET_PROPERTIES {
                        hwnd, pixelSize: D2D_SIZE_U {width, height}, ..Default::default()
                    },
                )?;
                (target.cast()?, None)
            };
            let brush = rt.CreateSolidColorBrush(&white(1.), None)?;
            let write = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            Ok(Self {
                mini,
                flip,
                factory,
                layouts: RefCell::default(),
                layers: RefCell::default(),
                rows: RefCell::default(),
                glow: RefCell::default(),
                word_geometry: RefCell::default(),
                sweep_brush: RefCell::default(),
                icon_formats: RefCell::default(),
                rt,
                write,
                wash: None,
                orbit_mask: None,
                orbit: RefCell::default(),
                cover_sharp: None,
                cover_poster: None,
                accent: ArtSurfaces::default().accent,
                brush,
                family: "Segoe UI\0".encode_utf16().collect(),
            })
        }
    }

    fn glow_renderer(&self) -> glow::Renderer<'_> {
        glow::Renderer { factory: &self.factory, rt: &self.rt, accent: self.accent, glow: &self.glow, compact: false }
    }

    pub fn size(&self) -> (f32, f32) {
        let s = unsafe { self.rt.GetSize() };
        (s.width, s.height)
    }

    pub fn upload(&mut self, c: &Content) -> Result<()> {
        self.orbit.get_mut().take();
        self.glow.get_mut().take();
        self.rows.get_mut().take();
        self.layers.get_mut().clear();
        self.layouts.get_mut().clear();
        self.word_geometry.get_mut().take();
        self.family = c
            .settings
            .typography
            .font_family
            .encode_utf16()
            .chain(Some(0))
            .collect();
        let make_bitmap = |img: &RgbaImage| unsafe {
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
        self.wash = c.art.wash.as_ref().map(make_bitmap).transpose()?;
        self.orbit_mask = c
            .art
            .wash
            .as_ref()
            .filter(|img| {
                !self.mini
                    && img.width().max(img.height()) <= 256
                    && c.settings.appearance.custom_background.is_none()
                    && c.settings.appearance.blur > 0
            })
            .map(|img| {
                let mut mask = img.clone();
                let (w, h) = mask.dimensions();
                for (x, y, pixel) in mask.enumerate_pixels_mut() {
                    let r = (2. * x as f32 / w as f32 - 1.).hypot(2. * y as f32 / h as f32 - 1.);
                    let a = smootherstep((1. - r) / 0.25);
                    for v in &mut pixel.0 {
                        *v = (*v as f32 * a).round() as u8;
                    }
                }
                make_bitmap(&mask)
            })
            .transpose()?;
        self.cover_sharp = c.art.cover_sharp.as_ref().map(make_bitmap).transpose()?;
        self.cover_poster = c
            .art
            .cover_poster
            .as_ref()
            .map(|img| {
                if self.mini {
                    make_bitmap(img)
                } else {
                    let (w, h) = self.size();
                    make_bitmap(&masked_poster(img, w, h))
                }
            })
            .transpose()?;
        self.accent = match c.settings.appearance.accent {
            sirenuse_core::settings::AccentMode::Custom(rgb) => rgb.map(|v| v as f32 / 255.),
            _ => c.art.accent,
        };
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn layout(
        &self,
        text: &str,
        size: f32,
        width: f32,
        height: f32,
        weight: i32,
        align: TextAlign,
        line_spacing: f32,
        lyric: bool,
    ) -> Result<(IDWriteTextLayout, f32)> {
        let key = TextKey {
            lyric,
            size: (size * 10.).round() as u32,
            width: width.round() as u32,
            height: height.round() as u32,
            weight,
            align: align_code(align),
            line_spacing: (line_spacing * 100.).round() as u32,
        };
        let mut cache = self.layouts.borrow_mut();
        if let Some(hit) = cache.iter().find(|e| e.key == key && e.text == text) {
            return Ok((hit.layout.clone(), hit.height));
        }
        unsafe {
            let format = self.write.CreateTextFormat(
                if lyric { PCWSTR(self.family.as_ptr()) } else { w!("Segoe UI") },
                if lyric { sirenuse_win::fonts::collection(&self.family) } else { None },
                DWRITE_FONT_WEIGHT(weight.clamp(100, 900)),
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                size,
                w!("en-us"),
            )?;
            format.SetTextAlignment(align_to_dwrite(align))?;
            let layout = self.write.CreateTextLayout(
                &text.encode_utf16().collect::<Vec<_>>(),
                &format,
                width.max(1.),
                height.max(1.),
            )?;
            let ls = line_spacing.clamp(0.8, 1.5);
            if lyric && !self.mini {
                let _ = layout.SetLineSpacing(
                    DWRITE_LINE_SPACING_METHOD_UNIFORM,
                    size * 1.16 * ls,
                    size * (0.94 + (ls - 1.) * 0.58),
                );
            } else {
                let _ = layout.SetLineSpacing(
                    DWRITE_LINE_SPACING_METHOD_PROPORTIONAL,
                    ls * 1.12,
                    ls * 0.90,
                );
            }
            if !self.mini && lyric && size >= 28. {
                if let Ok(spaced) = layout.cast::<IDWriteTextLayout1>() {
                    let _ = spaced.SetCharacterSpacing(
                        0.,
                        -0.022 * size,
                        0.,
                        DWRITE_TEXT_RANGE {
                            startPosition: 0,
                            length: text.encode_utf16().count() as u32,
                        },
                    );
                }
            }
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
            let measured = metrics.height.min(height);
            if cache.len() >= 48 {
                cache.remove(0);
            }
            cache.push(CachedText {
                text: text.into(),
                key,
                layout: layout.clone(),
                height: measured,
            });
            Ok((layout, measured))
        }
    }

    unsafe fn draw_text_shadow(
        &self,
        layout: &IDWriteTextLayout,
        origin: Vector2,
        size: f32,
        alpha: f32,
    ) {
        if alpha <= 0.01 {
            return;
        }
        unsafe {
            for (dx, dy, sa) in text_shadow_passes(size, alpha) {
                self.brush.SetColor(&rgba(0., 0., 0., sa));
                self.rt.DrawTextLayout(
                    pt(origin.X + dx, origin.Y + dy),
                    layout,
                    &self.brush,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                );
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn text_aligned(
        &self,
        text: &str,
        origin: Vector2,
        size: f32,
        width: f32,
        alpha: f32,
        weight: i32,
        align: TextAlign,
    ) -> Result<()> {
        let (layout, _) = self.layout(text, size, width, size * 1.5, weight, align, 1.0, false)?;
        unsafe {
            self.draw_text_shadow(&layout, origin, size, alpha);
            self.brush.SetColor(&white(alpha));
            self.rt
                .DrawTextLayout(origin, &layout, &self.brush, D2D1_DRAW_TEXT_OPTIONS_CLIP);
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn text_tinted(
        &self,
        text: &str,
        origin: Vector2,
        size: f32,
        width: f32,
        color: D2D1_COLOR_F,
        weight: i32,
        align: TextAlign,
    ) -> Result<()> {
        let (layout, _) = self.layout(text, size, width, size * 1.45, weight, align, 1.0, false)?;
        unsafe {
            self.brush.SetColor(&color);
            self.rt
                .DrawTextLayout(origin, &layout, &self.brush, D2D1_DRAW_TEXT_OPTIONS_CLIP);
        }
        Ok(())
    }

    pub(crate) fn measure_source_pill_width(
        &self,
        sources: &[MediaSourceInfo],
        font_sz: f32,
        min_w: f32,
        max_w: f32,
    ) -> f32 {
        let active_src = sources.iter().find(|src| src.active).or_else(|| sources.first());
        let label = active_src.map_or("No source", |src| src.display_name.as_str());
        let Ok((layout, _)) = self.layout(label, font_sz, 1000., font_sz * 1.45, 650, TextAlign::Left, 1.0, false) else {
            return source_pill_width_for_text(label.chars().count() as f32 * font_sz * 0.56, min_w, max_w);
        };
        let mut metrics = DWRITE_TEXT_METRICS::default();
        if unsafe { layout.GetMetrics(&mut metrics) }.is_err() {
            return source_pill_width_for_text(label.chars().count() as f32 * font_sz * 0.56, min_w, max_w);
        }
        source_pill_width_for_text(
            metrics.width.max(metrics.widthIncludingTrailingWhitespace),
            min_w,
            max_w,
        )
    }

    pub(super) fn draw_source_pill(
        &self,
        r: (f32, f32, f32, f32),
        sources: &[MediaSourceInfo],
        open: bool,
        hover: bool,
        alpha: f32,
        u: f32,
    ) -> Result<()> {
        let active_src = sources.iter().find(|src| src.active).or_else(|| sources.first());
        let (dot_col, _txt_col, fill_col, border_col) = if let Some(src) = active_src {
            source_palette(src.is_browser, alpha)
        } else {
            (
                rgba(0.75, 0.78, 0.82, 0.65 * alpha),
                white(0.86 * alpha),
                rgba(0.08, 0.09, 0.11, 0.66 * alpha),
                white(0.20 * alpha),
            )
        };
        let rr = D2D1_ROUNDED_RECT {
            rect: rect(r.0, r.1, r.0 + r.2, r.1 + r.3),
            radiusX: r.3 * 0.5,
            radiusY: r.3 * 0.5,
        };
        unsafe {
            self.brush.SetColor(&rgba(
                fill_col.r,
                fill_col.g,
                fill_col.b,
                (fill_col.a + if open || hover { 0.10 * alpha } else { 0. }).min(0.65 * alpha),
            ));
            self.rt.FillRoundedRectangle(&rr, &self.brush);
            self.brush.SetColor(&border_col);
            self.rt.DrawRoundedRectangle(&rr, &self.brush, 1., None);
            let dot_r = (3. * u).clamp(2.5, 3.5);
            self.brush.SetColor(&dot_col);
            self.rt.FillEllipse(
                &D2D1_ELLIPSE {
                    point: pt(r.0 + 10., r.1 + r.3 * 0.5),
                    radiusX: dot_r,
                    radiusY: dot_r,
                },
                &self.brush,
            );
        }
        let label = active_src.map_or("No source", |src| src.display_name.as_str());
        let font_sz = (11. * u).clamp(10.5, 12.);
        self.text_tinted(
            label,
            pt(r.0 + 18., r.1 + (r.3 - font_sz * 1.35) * 0.5),
            font_sz,
            (r.2 - 36.).max(1.),
            white(0.95 * alpha),
            650,
            TextAlign::Left,
        )?;
        let cx = r.0 + r.2 - 10.;
        let cy = r.1 + r.3 * 0.5;
        let dir = if open { -1. } else { 1. };
        unsafe {
            self.brush.SetColor(&white(0.76 * alpha));
            self.rt.DrawLine(
                pt(cx - 2.8, cy + 1.4 * dir),
                pt(cx, cy - 1.6 * dir),
                &self.brush,
                1.35,
                None,
            );
            self.rt.DrawLine(
                pt(cx, cy - 1.6 * dir),
                pt(cx + 2.8, cy + 1.4 * dir),
                &self.brush,
                1.35,
                None,
            );
        }
        Ok(())
    }

    pub(super) fn draw_mdl2_icon(
        &self,
        code: u16,
        cx: f32,
        cy: f32,
        size: f32,
        color: D2D1_COLOR_F,
    ) -> Result<()> {
        let format = {
            let mut formats = self.icon_formats.borrow_mut();
            if let Some((_, format)) = formats.iter().find(|(s, _)| *s == size) {
                format.clone()
            } else {
                let format = unsafe {
                    self.write.CreateTextFormat(
                        w!("Segoe MDL2 Assets"),
                        None,
                        DWRITE_FONT_WEIGHT_NORMAL,
                        DWRITE_FONT_STYLE_NORMAL,
                        DWRITE_FONT_STRETCH_NORMAL,
                        size,
                        w!("en-us"),
                    )?
                };
                unsafe {
                    format.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
                    format.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
                }
                if formats.len() >= 12 {
                    formats.clear();
                }
                formats.push((size, format.clone()));
                format
            }
        };
        unsafe {
            self.brush.SetColor(&color);
            self.rt.DrawText(
                &[code],
                &format,
                &rect(cx - size, cy - size, cx + size, cy + size),
                &self.brush,
                D2D1_DRAW_TEXT_OPTIONS_NONE,
                DWRITE_MEASURING_MODE_NATURAL,
            );
        }
        Ok(())
    }

    fn draw_glass_panel(
        &self,
        pop: (f32, f32, f32, f32),
        radius: f32,
        show_rim: bool,
    ) -> Result<()> {
        let rr = D2D1_ROUNDED_RECT {
            rect: rect(pop.0, pop.1, pop.0 + pop.2, pop.1 + pop.3),
            radiusX: radius,
            radiusY: radius,
        };
        let shadow_peak = if show_rim { 0.016 } else { 0.010 };
        unsafe {
            for step in 0..10 {
                let t = step as f32 / 10.;
                let spread = t * 10.;
                let dy = 2. + t * 4.;
                self.brush.SetColor(&rgba(0., 0., 0., shadow_peak * (1. - t)));
                self.rt.FillRoundedRectangle(
                    &D2D1_ROUNDED_RECT {
                        rect: rect(
                            pop.0 - spread * 0.5,
                            pop.1 + dy - spread * 0.35,
                            pop.0 + pop.2 + spread * 0.5,
                            pop.1 + pop.3 + dy + spread * 0.55,
                        ),
                        radiusX: radius + spread * 0.45,
                        radiusY: radius + spread * 0.45,
                    },
                    &self.brush,
                );
            }
            self.brush
                .SetColor(&rgba(0.05, 0.06, 0.08, if show_rim { 0.70 } else { 0.74 }));
            self.rt.FillRoundedRectangle(&rr, &self.brush);
            if show_rim {
                self.brush.SetColor(&white(0.09));
                self.rt.DrawRoundedRectangle(&rr, &self.brush, 0.65, None);
            }
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn draw_source_popover(
        &self,
        pop: (f32, f32, f32, f32),
        title: &str,
        sources: &[MediaSourceInfo],
        pinned: Option<&str>,
        scroll: usize,
        visible_rows: usize,
        row_h: f32,
        gap: f32,
        pad: f32,
        hover: Option<ControlHit>,
        show_rim: bool,
    ) -> Result<()> {
        self.draw_glass_panel(pop, 11., show_rim)?;
        let (auto_rect, list_top, rh, rg) = source_popover_layout(pop, row_h, gap, pad);
        self.text_tinted(
            title,
            pt(pop.0 + pad, pop.1 + pad + 2.),
            11.,
            (auto_rect.0 - (pop.0 + pad) - 6.).max(1.),
            white(0.60),
            650,
            TextAlign::Left,
        )?;
        let auto_active = pinned.is_none();
        let auto_hover = hover == Some(ControlHit::SourceAuto);
        let auto_rr = D2D1_ROUNDED_RECT {
            rect: rect(
                auto_rect.0,
                auto_rect.1,
                auto_rect.0 + auto_rect.2,
                auto_rect.1 + auto_rect.3,
            ),
            radiusX: 6.,
            radiusY: 6.,
        };
        unsafe {
            self.brush.SetColor(&white(if auto_active {
                0.20
            } else if auto_hover {
                0.14
            } else {
                0.08
            }));
            self.rt.FillRoundedRectangle(&auto_rr, &self.brush);
            self.brush
                .SetColor(&white(if auto_active { 0.34 } else { 0.16 }));
            self.rt.DrawRoundedRectangle(&auto_rr, &self.brush, 1., None);
        }
        self.text_tinted(
            "Auto",
            pt(auto_rect.0, auto_rect.1 + 3.),
            10.,
            auto_rect.2,
            white(if auto_active { 0.96 } else { 0.80 }),
            650,
            TextAlign::Center,
        )?;
        if sources.is_empty() {
            self.text_tinted(
                "No active media sessions",
                pt(pop.0 + pad, list_top + 6.),
                11.,
                (pop.2 - pad * 2.).max(1.),
                white(0.52),
                500,
                TextAlign::Left,
            )?;
            return Ok(());
        }
        let scrollable = sources.len() > visible_rows;
        let rw = (pop.2 - pad * 2. - if scrollable { 7. } else { 0. }).max(1.);
        for i in 0..visible_rows {
            let idx = scroll + i;
            let Some(src) = sources.get(idx) else {
                break;
            };
            let ry = list_top + i as f32 * (rh + rg);
            if ry + rh > pop.1 + pop.3 - pad * 0.5 {
                break;
            }
            let (_dot, txt_col, fill_col, border_col) = source_palette(src.is_browser, 1.);
            let row_rr = D2D1_ROUNDED_RECT {
                rect: rect(pop.0 + pad, ry, pop.0 + pad + rw, ry + rh),
                radiusX: 7.,
                radiusY: 7.,
            };
            let hovered = hover == Some(ControlHit::SourceRow(idx));
            unsafe {
                if src.active {
                    self.brush.SetColor(&fill_col);
                    self.rt.FillRoundedRectangle(&row_rr, &self.brush);
                    self.brush.SetColor(&border_col);
                    self.rt.DrawRoundedRectangle(&row_rr, &self.brush, 1., None);
                    let cx = pop.0 + pad + 10.;
                    let cy = ry + rh * 0.5;
                    self.brush.SetColor(&txt_col);
                    self.rt.DrawLine(
                        pt(cx - 3.2, cy + 0.2),
                        pt(cx - 0.7, cy + 2.8),
                        &self.brush,
                        1.6,
                        None,
                    );
                    self.rt.DrawLine(
                        pt(cx - 0.7, cy + 2.8),
                        pt(cx + 3.8, cy - 2.8),
                        &self.brush,
                        1.6,
                        None,
                    );
                } else if hovered {
                    self.brush.SetColor(&white(0.08));
                    self.rt.FillRoundedRectangle(&row_rr, &self.brush);
                }
            }
            let kind = if src.is_browser { "Browser" } else { "Music" };
            let state = match src.status {
                PlaybackStatus::Playing => "Playing",
                PlaybackStatus::Paused => "Paused",
                PlaybackStatus::Stopped => "Idle",
            };
            let badge_w = if src.is_browser { 80. } else { 72. };
            let badge_x = pop.0 + pad + rw - badge_w - 5.;
            let badge_rr = D2D1_ROUNDED_RECT {
                rect: rect(badge_x, ry + 5., badge_x + badge_w, ry + 19.),
                radiusX: 4.,
                radiusY: 4.,
            };
            unsafe {
                self.brush.SetColor(&fill_col);
                self.rt.FillRoundedRectangle(&badge_rr, &self.brush);
            }
            self.text_tinted(
                &format!("{kind} \u{00B7} {state}"),
                pt(badge_x, ry + 5.5),
                9.0,
                badge_w,
                txt_col,
                650,
                TextAlign::Center,
            )?;
            self.text_tinted(
                &src.display_name,
                pt(pop.0 + pad + 20., ry + 4.),
                11.,
                (badge_x - (pop.0 + pad + 24.)).max(1.),
                white(0.95),
                650,
                TextAlign::Left,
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
            self.text_tinted(
                &track_line,
                pt(pop.0 + pad + 20., ry + 20.),
                9.8,
                (rw - 25.).max(1.),
                white(0.58),
                500,
                TextAlign::Left,
            )?;
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn draw_audio_popover(
        &self,
        pop: (f32, f32, f32, f32),
        audio: &sirenuse_win::audio::AudioState,
        scroll: usize,
        visible_rows: usize,
        u: f32,
        hover: Option<ControlHit>,
        show_rim: bool,
    ) -> Result<()> {
        self.draw_glass_panel(pop, 11., show_rim)?;
        let (mute, track, _hit, list_top, row_h, gap, pad) = audio_popover_layout(pop, u);
        self.text_tinted(
            "Audio output",
            pt(pop.0 + pad, pop.1 + pad - 1.),
            (11. * u).clamp(10.5, 12.),
            (pop.2 - pad * 2. - 54.).max(1.),
            white(0.62),
            650,
            TextAlign::Left,
        )?;
        let pct_text = if audio.muted {
            "Muted".to_owned()
        } else if audio.volume_available {
            format!("{}%", (audio.level * 100.).round() as i32)
        } else {
            "-".to_owned()
        };
        self.text_tinted(
            &pct_text,
            pt(pop.0 + pop.2 - pad - 52., pop.1 + pad - 1.),
            (11. * u).clamp(10.5, 12.),
            52.,
            white(0.76),
            600,
            TextAlign::Right,
        )?;
        let mute_rr = D2D1_ROUNDED_RECT {
            rect: rect(mute.0, mute.1, mute.0 + mute.2, mute.1 + mute.3),
            radiusX: 6.,
            radiusY: 6.,
        };
        let mute_hover = hover == Some(ControlHit::AudioMute);
        unsafe {
            self.brush.SetColor(&white(if audio.muted {
                0.22
            } else if mute_hover {
                0.15
            } else {
                0.09
            }));
            self.rt.FillRoundedRectangle(&mute_rr, &self.brush);
            self.brush.SetColor(&white(if audio.muted { 0.34 } else { 0.16 }));
            self.rt.DrawRoundedRectangle(&mute_rr, &self.brush, 1., None);
            let cx = mute.0 + mute.2 * 0.5;
            let cy = mute.1 + mute.3 * 0.5;
            self.brush.SetColor(&white(0.92));
            self.rt.FillRectangle(&rect(cx - 5.5, cy - 2.5, cx - 2.5, cy + 2.5), &self.brush);
            self.rt.DrawLine(pt(cx - 2.5, cy - 2.5), pt(cx + 1.5, cy - 5.5), &self.brush, 1.5, None);
            self.rt.DrawLine(pt(cx + 1.5, cy - 5.5), pt(cx + 1.5, cy + 5.5), &self.brush, 1.5, None);
            self.rt.DrawLine(pt(cx + 1.5, cy + 5.5), pt(cx - 2.5, cy + 2.5), &self.brush, 1.5, None);
            if audio.muted {
                self.rt.DrawLine(pt(cx + 3.5, cy - 3.), pt(cx + 7., cy + 3.), &self.brush, 1.5, None);
                self.rt.DrawLine(pt(cx + 7., cy - 3.), pt(cx + 3.5, cy + 3.), &self.brush, 1.5, None);
            } else {
                self.rt.DrawLine(pt(cx + 4.5, cy - 3.), pt(cx + 4.5, cy + 3.), &self.brush, 1.4, None);
            }
            let frac = if audio.muted { 0. } else { audio.level.clamp(0., 1.) };
            self.brush.SetColor(&white(0.20));
            self.rt.FillRoundedRectangle(
                &D2D1_ROUNDED_RECT {
                    rect: rect(track.0, track.1, track.0 + track.2, track.1 + track.3),
                    radiusX: 2.,
                    radiusY: 2.,
                },
                &self.brush,
            );
            if frac > 0.001 {
                self.brush.SetColor(&white(0.94));
                self.rt.FillRoundedRectangle(
                    &D2D1_ROUNDED_RECT {
                        rect: rect(track.0, track.1, track.0 + track.2 * frac, track.1 + track.3),
                        radiusX: 2.,
                        radiusY: 2.,
                    },
                    &self.brush,
                );
            }
            self.brush.SetColor(&white(0.98));
            self.rt.FillEllipse(
                &D2D1_ELLIPSE {
                    point: pt(track.0 + track.2 * frac, track.1 + track.3 * 0.5),
                    radiusX: 5.5,
                    radiusY: 5.5,
                },
                &self.brush,
            );
        }
        if audio.outputs.is_empty() {
            self.text_tinted(
                "No output devices",
                pt(pop.0 + pad, list_top + 4.),
                11.,
                (pop.2 - pad * 2.).max(1.),
                white(0.54),
                500,
                TextAlign::Left,
            )?;
            return Ok(());
        }
        let scrollable = audio.outputs.len() > visible_rows;
        let rw = (pop.2 - pad * 2. - if scrollable { 7. } else { 0. }).max(1.);
        for i in 0..visible_rows {
            let idx = scroll + i;
            let Some(dev) = audio.outputs.get(idx) else {
                break;
            };
            let ry = list_top + i as f32 * (row_h + gap);
            if ry + row_h > pop.1 + pop.3 - pad * 0.5 {
                break;
            }
            let selected = audio.selected_id.as_deref() == Some(dev.id.as_str());
            let hovered = hover == Some(ControlHit::AudioOutput(idx));
            let row_rr = D2D1_ROUNDED_RECT {
                rect: rect(pop.0 + pad, ry, pop.0 + pad + rw, ry + row_h),
                radiusX: 7.,
                radiusY: 7.,
            };
            unsafe {
                if selected {
                    self.brush.SetColor(&white(0.12));
                    self.rt.FillRoundedRectangle(&row_rr, &self.brush);
                    self.brush.SetColor(&white(0.24));
                    self.rt.DrawRoundedRectangle(&row_rr, &self.brush, 1., None);
                    let cx = pop.0 + pad + 10.;
                    let cy = ry + row_h * 0.5;
                    self.brush.SetColor(&rgba(0.53, 0.94, 0.67, 1.));
                    self.rt.DrawLine(pt(cx - 3.2, cy + 0.2), pt(cx - 0.7, cy + 2.8), &self.brush, 1.6, None);
                    self.rt.DrawLine(pt(cx - 0.7, cy + 2.8), pt(cx + 3.8, cy - 2.8), &self.brush, 1.6, None);
                } else if hovered {
                    self.brush.SetColor(&white(0.08));
                    self.rt.FillRoundedRectangle(&row_rr, &self.brush);
                }
            }
            self.text_tinted(
                &dev.name,
                pt(pop.0 + pad + 21., ry + (row_h - 15.) * 0.5),
                (11. * u).clamp(10.5, 11.8),
                (rw - 26.).max(1.),
                white(if selected { 0.96 } else { 0.80 }),
                if selected { 650 } else { 500 },
                TextAlign::Left,
            )?;
        }
        Ok(())
    }

    pub(super) fn draw_layout_popover(
        &self,
        pop: (f32, f32, f32, f32),
        current_layout: u8,
        u: f32,
        hover: Option<ControlHit>,
    ) -> Result<()> {
        self.draw_glass_panel(pop, 11., true)?;
        let (list_top, row_h, gap, pad) = layout_popover_layout(pop, u);
        self.text_tinted(
            "Stage layout",
            pt(pop.0 + pad, pop.1 + pad),
            (11. * u).clamp(10.5, 12.),
            (pop.2 - pad * 2.).max(1.),
            white(0.62),
            650,
            TextAlign::Left,
        )?;
        let rw = (pop.2 - pad * 2.).max(1.);
        for (i, &(id, name)) in STAGE_LAYOUTS.iter().enumerate() {
            let ry = list_top + i as f32 * (row_h + gap);
            let selected = id == current_layout;
            let hovered = hover == Some(ControlHit::LayoutRow(id));
            let row_rr = D2D1_ROUNDED_RECT {
                rect: rect(pop.0 + pad, ry, pop.0 + pad + rw, ry + row_h),
                radiusX: 7.,
                radiusY: 7.,
            };
            unsafe {
                if selected {
                    self.brush.SetColor(&white(0.12));
                    self.rt.FillRoundedRectangle(&row_rr, &self.brush);
                    self.brush.SetColor(&white(0.24));
                    self.rt.DrawRoundedRectangle(&row_rr, &self.brush, 1., None);
                    let cx = pop.0 + pad + 10.;
                    let cy = ry + row_h * 0.5;
                    self.brush.SetColor(&rgba(0.53, 0.94, 0.67, 1.));
                    self.rt.DrawLine(pt(cx - 3.2, cy + 0.2), pt(cx - 0.7, cy + 2.8), &self.brush, 1.6, None);
                    self.rt.DrawLine(pt(cx - 0.7, cy + 2.8), pt(cx + 3.8, cy - 2.8), &self.brush, 1.6, None);
                } else if hovered {
                    self.brush.SetColor(&white(0.08));
                    self.rt.FillRoundedRectangle(&row_rr, &self.brush);
                }
            }
            self.text_tinted(
                name,
                pt(pop.0 + pad + 21., ry + (row_h - 15.) * 0.5),
                (11. * u).clamp(10.5, 11.8),
                (rw - 26.).max(1.),
                white(if selected { 0.96 } else { 0.80 }),
                if selected { 650 } else { 500 },
                TextAlign::Left,
            )?;
        }
        Ok(())
    }

    pub(super) fn draw_more_popover(
        &self,
        pop: (f32, f32, f32, f32),
        u: f32,
        hover: Option<ControlHit>,
    ) -> Result<()> {
        self.draw_glass_panel(pop, 11., true)?;
        let (list_top, row_h, gap, pad) = more_popover_layout(pop, u);
        let rw = (pop.2 - pad * 2.).max(1.);
        for (i, label) in MORE_ITEMS.iter().enumerate() {
            let ry = list_top + i as f32 * (row_h + gap);
            let hovered = hover == Some(ControlHit::MoreItem(i));
            if hovered {
                unsafe {
                    self.brush.SetColor(&white(0.10));
                    self.rt.FillRoundedRectangle(
                        &D2D1_ROUNDED_RECT {
                            rect: rect(pop.0 + pad, ry, pop.0 + pad + rw, ry + row_h),
                            radiusX: 7.,
                            radiusY: 7.,
                        },
                        &self.brush,
                    );
                }
            }
            self.text_tinted(
                label,
                pt(pop.0 + pad + 10., ry + (row_h - 15.) * 0.5),
                (11.5 * u).clamp(10.5, 12.2),
                (rw - 16.).max(1.),
                white(0.92),
                550,
                TextAlign::Left,
            )?;
        }
        Ok(())
    }

    pub(super) fn draw_volume_osd(
        &self,
        audio: &sirenuse_win::audio::AudioState,
        w: f32,
        top: f32,
    ) -> Result<()> {
        let pw = 164.;
        let ph = 30.;
        let left = (w - pw) * 0.5;
        self.draw_glass_panel((left, top, pw, ph), 15., true)?;
        unsafe {
            let frac = if audio.muted { 0. } else { audio.level.clamp(0., 1.) };
            let bar_l = left + 14.;
            let bar_w = 88.;
            let bar_y = top + ph * 0.5 - 2.;
            self.brush.SetColor(&white(0.22));
            self.rt.FillRoundedRectangle(
                &D2D1_ROUNDED_RECT {
                    rect: rect(bar_l, bar_y, bar_l + bar_w, bar_y + 4.),
                    radiusX: 2.,
                    radiusY: 2.,
                },
                &self.brush,
            );
            if frac > 0.001 {
                self.brush.SetColor(&white(0.95));
                self.rt.FillRoundedRectangle(
                    &D2D1_ROUNDED_RECT {
                        rect: rect(bar_l, bar_y, bar_l + bar_w * frac, bar_y + 4.),
                        radiusX: 2.,
                        radiusY: 2.,
                    },
                    &self.brush,
                );
            }
        }
        let label = if audio.muted {
            "Muted".to_owned()
        } else {
            format!("{}%", (audio.level * 100.).round() as i32)
        };
        self.text_tinted(
            &label,
            pt(left + 108., top + 7.),
            11.,
            44.,
            white(0.92),
            650,
            TextAlign::Right,
        )?;
        Ok(())
    }

    pub fn draw(&self, s: Option<&Sample>, c: Option<&Content>, view: &ViewState) -> Result<()> {
        let (w, h) = self.size();
        let u = control_metrics(w, h).u;
        let defaults;
        let settings = if let Some(c) = c {
            &c.settings
        } else {
            defaults = Settings::default();
            &defaults
        };
        let stage_layout = StageLayout::from_u8(settings.appearance.stage_layout);

        unsafe {
            self.rt.BeginDraw();
            self.rt.SetTransform(&identity());
            if self.orbit_mask.is_none() {
                self.rt.Clear(Some(&rgba(0.055, 0.065, 0.095, 1.)));
            }
            let animated = settings.appearance.animate_background
                && !settings.appearance.low_power
                && !settings.typography.reduced_motion;
            if !animated
                || self.orbit_mask.is_none()
                || self.draw_orbit(w, h, view.orbit_seconds).is_err()
            {
                self.draw_background(w, h, animated, view.anim_phase);
            }
            if let Some(theme) = settings.appearance.scene.filter(|_| {
                !settings.appearance.low_power
                    && settings.appearance.custom_background.is_none()
                    && view.mini.is_none_or(|mini| mini.lyrics && !mini.fallback)
            }) {
                let pulse = if settings.typography.reduced_motion
                    || !settings.appearance.animate_background
                {
                    0.
                } else {
                    s.zip(c.and_then(|c| c.lyrics.as_ref()))
                        .and_then(|(sample, lyrics)| {
                            let pos = sample.position.saturating_add(sample.elapsed());
                            let line = &lyrics.lines[lyrics::active(lyrics, pos)?];
                            let word = line.words.get(line.word_index_at(pos)?)?;
                            Some(
                                (std::f32::consts::PI
                                    * lyrics::progress(pos, word.time_ms, word.end_ms))
                                .sin(),
                            )
                        })
                        .unwrap_or(0.)
                };
                self.ambience(theme, view.anim_phase, pulse)?;
            }
            let result = self.foreground(s, c, settings, stage_layout, view, u);
            self.rt.SetTransform(&identity());
            self.rt.EndDraw(None, None)?;
            if let Some(chain) = &self.flip {
                chain.present()?;
            }
            result
        }
    }

    // The album wash is already blurred. Composite at thumbnail resolution, retaining
    // a sharp poster and full-resolution text on the main target.
    unsafe fn draw_orbit(&self, w: f32, h: f32, seconds: f32) -> Result<()> {
        let (Some(wash), Some(mask)) = (&self.wash, &self.orbit_mask) else {
            return Ok(());
        };
        let mut cache = self.orbit.borrow_mut();
        unsafe {
            if cache.as_ref().is_none_or(|o| o.size != (w, h)) {
                let ratio = (512. / w.max(h)).min(1.);
                let pixels = D2D_SIZE_U {
                    width: (w * ratio).ceil() as u32,
                    height: (h * ratio).ceil() as u32,
                };
                let dims = D2D_SIZE_F {
                    width: w,
                    height: h,
                };
                let target = self.rt.CreateCompatibleRenderTarget(
                    Some(&dims),
                    Some(&pixels),
                    None,
                    D2D1_COMPATIBLE_RENDER_TARGET_OPTIONS_NONE,
                )?;
                *cache = Some(Orbit {
                    bitmap: target.GetBitmap()?,
                    target,
                    last_tick: None,
                    size: (w, h),
                });
            }
            let orbit = cache.as_mut().unwrap();
            let tick = (seconds * 30.) as u64;
            if orbit.last_tick != Some(tick) {
                let side = w.max(h) * 1.9;
                orbit.target.BeginDraw();
                for (period, start, dx, dy, scale, alpha) in [
                    (-150., 0., 0., 0., 1., 1.),
                    (70., 20., -0.20, -0.14, 0.70, 0.85),
                    (-95., 45., 0.22, 0.16, 0.62, 0.70),
                ] {
                    let cx = w * (0.5 + dx);
                    let cy = h * (0.5 + dy);
                    let r = side * scale * 0.5;
                    orbit.target.SetTransform(&transform_rotate(
                        w * 0.5,
                        h * 0.5,
                        360. * (seconds + start) / period,
                    ));
                    orbit.target.DrawBitmap(
                        if dx == 0. { wash } else { mask },
                        Some(&rect(cx - r, cy - r, cx + r, cy + r)),
                        alpha,
                        D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                        None,
                    );
                }
                orbit.target.EndDraw(None, None)?;
                orbit.last_tick = Some(tick);
            }
            self.rt.DrawBitmap(
                &orbit.bitmap,
                Some(&rect(0., 0., w, h)),
                1.,
                D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                None,
            );
        }
        Ok(())
    }

    unsafe fn draw_background(&self, w: f32, h: f32, animate: bool, phase: f32) {
        let Some(wash) = &self.wash else { return };
        unsafe {
            let bmp_size = wash.GetSize();
            let scale_fill = (w / bmp_size.width.max(1.)).max(h / bmp_size.height.max(1.));
            let dw = bmp_size.width * scale_fill;
            let dh = bmp_size.height * scale_fill;
            let dest = rect(
                (w - dw) * 0.5,
                (h - dh) * 0.5,
                (w + dw) * 0.5,
                (h + dh) * 0.5,
            );
            if animate {
                let scale = 1.24 + 0.055 * (phase * 2.).sin();
                let tx = phase.cos() * w * 0.085;
                let ty = phase.sin() * h * 0.075;
                self.rt
                    .SetTransform(&transform_scale_translate(w * 0.5, h * 0.5, scale, tx, ty));
            }
            self.rt.DrawBitmap(
                wash,
                Some(&dest),
                1.,
                D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                None,
            );
            if animate {
                self.rt.SetTransform(&identity());
            }
        }
    }

    fn draw_rounded_cover(&self, bitmap: &ID2D1Bitmap, r: D2D_RECT_F, radius: f32) -> Result<()> {
        unsafe {
            let unit = ((r.right - r.left) / 500.).clamp(0.5, 2.);
            for step in 0..20 {
                let t = step as f32 / 20.;
                let spread = (t * 26. - 5.) * unit;
                let x = -8. * unit;
                let y = 3. * unit;
                self.brush.SetColor(&rgba(0., 0., 0., 0.033 * (1. - t)));
                self.rt.FillRoundedRectangle(
                    &D2D1_ROUNDED_RECT {
                        rect: rect(r.left + x - spread, r.top + y - spread, r.right + x + spread, r.bottom + y + spread),
                        radiusX: radius + spread,
                        radiusY: radius + spread,
                    },
                    &self.brush,
                );
            }
            let geo = self
                .factory
                .CreateRoundedRectangleGeometry(&D2D1_ROUNDED_RECT {
                    rect: r,
                    radiusX: radius,
                    radiusY: radius,
                })?;
            let mut params = D2D1_LAYER_PARAMETERS {
                contentBounds: r,
                geometricMask: std::mem::ManuallyDrop::new(Some(geo.cast()?)),
                maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                maskTransform: identity(),
                opacity: 1.,
                ..Default::default()
            };
            self.rt.PushLayer(&params, None);
            std::mem::ManuallyDrop::drop(&mut params.geometricMask);
            self.rt.DrawBitmap(
                bitmap,
                Some(&r),
                1.,
                D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                None,
            );
            self.rt.PopLayer();
        }
        Ok(())
    }

    fn draw_vinyl(&self, cx: f32, cy: f32, radius: f32, angle_deg: f32, u: f32) -> Result<()> {
        unsafe {
            // Drop shadow
            self.brush.SetColor(&rgba(0., 0., 0., 0.42));
            self.rt.FillEllipse(
                &D2D1_ELLIPSE {
                    point: pt(cx + 6. * u, cy + 12. * u),
                    radiusX: radius,
                    radiusY: radius,
                },
                &self.brush,
            );
            // Outer vinyl disc
            self.brush.SetColor(&rgba(0.06, 0.06, 0.07, 0.96));
            self.rt.FillEllipse(
                &D2D1_ELLIPSE {
                    point: pt(cx, cy),
                    radiusX: radius,
                    radiusY: radius,
                },
                &self.brush,
            );
            // Subtle concentric grooves
            for frac in [0.95f32, 0.88, 0.81, 0.74] {
                self.brush.SetColor(&white(0.07));
                self.rt.DrawEllipse(
                    &D2D1_ELLIPSE {
                        point: pt(cx, cy),
                        radiusX: radius * frac,
                        radiusY: radius * frac,
                    },
                    &self.brush,
                    1.2 * u,
                    None,
                );
            }
            // Rotating circular album art label
            let label_r = radius * 0.65;
            let r = rect(cx - label_r, cy - label_r, cx + label_r, cy + label_r);
            if let Some(cover) = &self.cover_sharp {
                let geo = self.factory.CreateEllipseGeometry(&D2D1_ELLIPSE {
                    point: pt(cx, cy),
                    radiusX: label_r,
                    radiusY: label_r,
                })?;
                let mut params = D2D1_LAYER_PARAMETERS {
                    contentBounds: r,
                    geometricMask: std::mem::ManuallyDrop::new(Some(geo.cast()?)),
                    maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                    maskTransform: identity(),
                    opacity: 1.,
                    ..Default::default()
                };
                self.rt.PushLayer(&params, None);
                std::mem::ManuallyDrop::drop(&mut params.geometricMask);
                self.rt.SetTransform(&transform_rotate(cx, cy, angle_deg));
                self.rt.DrawBitmap(
                    cover,
                    Some(&r),
                    1.,
                    D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                    None,
                );
                self.rt.SetTransform(&identity());
                self.rt.PopLayer();
            }
            // Center spindle ring & hole
            self.brush.SetColor(&rgba(0.08, 0.08, 0.10, 0.95));
            self.rt.FillEllipse(
                &D2D1_ELLIPSE {
                    point: pt(cx, cy),
                    radiusX: radius * 0.07,
                    radiusY: radius * 0.07,
                },
                &self.brush,
            );
            self.brush.SetColor(&white(0.22));
            self.rt.DrawEllipse(
                &D2D1_ELLIPSE {
                    point: pt(cx, cy),
                    radiusX: radius * 0.07,
                    radiusY: radius * 0.07,
                },
                &self.brush,
                1.5 * u,
                None,
            );
        }
        Ok(())
    }

    fn draw_stage_art_and_meta(
        &self,
        layout: StageLayout,
        s: &Sample,
        view: &ViewState,
        w: f32,
        h: f32,
        u: f32,
    ) -> Result<()> {
        let track = s.status.track.as_ref();
        match layout {
            StageLayout::Poster => {
                if let Some(poster) = &self.cover_poster {
                    let dest = rect(0., 0., poster_width(w), h);
                    unsafe {
                        self.rt.DrawBitmap(
                            poster,
                            Some(&dest),
                            1.,
                            D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                            None,
                        );
                    }
                }
                if let Some(t) = track {
                    let width = (w * 0.34).min(560.);
                    let size = (w * 0.034).clamp(28., 54.).min(h * 0.071);
                    let (title, height) = self.layout(
                        &t.title,
                        size,
                        width,
                        size * 2.65,
                        850,
                        TextAlign::Left,
                        0.91,
                        true,
                    )?;
                    let x = w * 0.069;
                    let baseline = (h - 150. - 112. * u)
                        .max(h * 0.42)
                        .min(poster_title_y(h, u, 1.) + 0.04 * h);
                    let top = baseline + 55. * u - height;
                    self.soft_text(&title, pt(x, top + 2. * u), 0.45, 4, rgba(0., 0., 0., 1.));
                    self.soft_text(&title, pt(x, top), 1., 1, white(1.));
                    self.text_aligned(
                        &t.artist,
                        pt(x, baseline + 65. * u),
                        20. * u,
                        width,
                        0.9,
                        600,
                        TextAlign::Left,
                    )?;
                    self.text_aligned(
                        &t.album,
                        pt(x, baseline + 93. * u),
                        15. * u,
                        width,
                        0.54,
                        500,
                        TextAlign::Left,
                    )?;
                }
            }
            StageLayout::Split => {
                let side = (w * 0.28).min(h * 0.48);
                let left = w * 0.075;
                let top = h * 0.16;
                if let Some(cover) = &self.cover_sharp {
                    self.draw_rounded_cover(
                        cover,
                        rect(left, top, left + side, top + side),
                        18. * u,
                    )?;
                }
                if let Some(t) = track {
                    let my = top + side + 26. * u;
                    self.text_aligned(
                        &t.title,
                        pt(left, my),
                        32. * u,
                        side,
                        1.,
                        800,
                        TextAlign::Left,
                    )?;
                    self.text_aligned(
                        &t.artist,
                        pt(left, my + 42. * u),
                        19. * u,
                        side,
                        0.88,
                        600,
                        TextAlign::Left,
                    )?;
                    self.text_aligned(
                        &t.album,
                        pt(left, my + 68. * u),
                        15. * u,
                        side,
                        0.60,
                        500,
                        TextAlign::Left,
                    )?;
                }
            }
            StageLayout::Mirrored => {
                let side = (w * 0.28).min(h * 0.48);
                let left = w - w * 0.075 - side;
                let top = h * 0.16;
                if let Some(cover) = &self.cover_sharp {
                    self.draw_rounded_cover(
                        cover,
                        rect(left, top, left + side, top + side),
                        18. * u,
                    )?;
                }
                if let Some(t) = track {
                    let my = top + side + 26. * u;
                    self.text_aligned(
                        &t.title,
                        pt(left, my),
                        32. * u,
                        side,
                        1.,
                        800,
                        TextAlign::Right,
                    )?;
                    self.text_aligned(
                        &t.artist,
                        pt(left, my + 42. * u),
                        19. * u,
                        side,
                        0.88,
                        600,
                        TextAlign::Right,
                    )?;
                    self.text_aligned(
                        &t.album,
                        pt(left, my + 68. * u),
                        15. * u,
                        side,
                        0.60,
                        500,
                        TextAlign::Right,
                    )?;
                }
            }
            StageLayout::LyricsOnly => {
                if let Some(t) = track {
                    let meta_alpha = 0.55 + 0.45 * view.controls_alpha;
                    self.text_aligned(
                        &t.title,
                        pt(w * 0.055, h * 0.80),
                        24. * u,
                        w * 0.36,
                        meta_alpha,
                        700,
                        TextAlign::Left,
                    )?;
                    self.text_aligned(
                        &t.artist,
                        pt(w * 0.055, h * 0.834),
                        16. * u,
                        w * 0.36,
                        meta_alpha * 0.78,
                        500,
                        TextAlign::Left,
                    )?;
                }
            }
            StageLayout::Vinyl => {
                let radius = (w * 0.145).min(h * 0.26);
                let cx = w * 0.22;
                let cy = h * 0.42;
                self.draw_vinyl(cx, cy, radius, view.vinyl_angle, u)?;
                if let Some(t) = track {
                    let tw = radius * 2.1;
                    let left = cx - tw * 0.5;
                    let my = cy + radius + 28. * u;
                    self.text_aligned(
                        &t.title,
                        pt(left, my),
                        30. * u,
                        tw,
                        1.,
                        800,
                        TextAlign::Center,
                    )?;
                    self.text_aligned(
                        &t.artist,
                        pt(left, my + 38. * u),
                        18. * u,
                        tw,
                        0.86,
                        600,
                        TextAlign::Center,
                    )?;
                }
            }
            StageLayout::Stage => {
                let side = (h * 0.20).min(w * 0.14);
                let left = (w - side) * 0.5;
                let top = h * 0.06;
                if let Some(cover) = &self.cover_sharp {
                    self.draw_rounded_cover(
                        cover,
                        rect(left, top, left + side, top + side),
                        14. * u,
                    )?;
                }
                if let Some(t) = track {
                    let my = top + side + 14. * u;
                    self.text_aligned(
                        &t.title,
                        pt(w * 0.20, my),
                        24. * u,
                        w * 0.60,
                        0.96,
                        800,
                        TextAlign::Center,
                    )?;
                    self.text_aligned(
                        &t.artist,
                        pt(w * 0.20, my + 30. * u),
                        16. * u,
                        w * 0.60,
                        0.76,
                        500,
                        TextAlign::Center,
                    )?;
                }
            }
            StageLayout::Captions => {
                let side = (h * 0.43).min(w * 0.28);
                let left = (w - side) * 0.5;
                let top = h * 0.075;
                if let Some(cover) = &self.cover_sharp {
                    self.draw_rounded_cover(
                        cover,
                        rect(left, top, left + side, top + side),
                        18. * u,
                    )?;
                }
                if let Some(t) = track {
                    let my = top + side + 16. * u;
                    self.text_aligned(
                        &t.title,
                        pt(w * 0.20, my),
                        26. * u,
                        w * 0.60,
                        0.98,
                        800,
                        TextAlign::Center,
                    )?;
                    self.text_aligned(
                        &t.artist,
                        pt(w * 0.20, my + 34. * u),
                        16. * u,
                        w * 0.60,
                        0.76,
                        500,
                        TextAlign::Center,
                    )?;
                }
            }
        }
        Ok(())
    }

    fn foreground(
        &self,
        s: Option<&Sample>,
        c: Option<&Content>,
        settings: &Settings,
        stage_layout: StageLayout,
        view: &ViewState,
        u: f32,
    ) -> Result<()> {
        let (w, h) = self.size();
        if let Some(mini) = view.mini {
            return self.draw_mini(s, c, settings, view, mini);
        }
        let Some(s) = s else {
            // Brief startup frame before first IPC sample arrives; never linger on "Waiting".
            return Ok(());
        };

        if let Some(track) = s.status.track.as_ref().filter(|_| {
            s.status.lyrics_status != "searching"
                && c.is_some_and(|c| c.lyrics.as_ref().is_none_or(|l| l.lines.is_empty()))
        }) {
            let side = (h * 0.49).min(w * 0.58);
            let left = (w - side) / 2.;
            let top = h * 0.38 - side / 2.;
            if let Some(cover) = &self.cover_sharp {
                self.draw_rounded_cover(cover, rect(left, top, left + side, top + side), 18. * u)?;
            }
            if settings.music_when_missing {
                self.text_aligned(
                    "♫",
                    pt(w * 0.1, h * 0.67),
                    56. * u,
                    w * 0.8,
                    1.,
                    700,
                    TextAlign::Center,
                )?;
            } else {
                self.text_aligned(
                    &track.title,
                    pt(w * 0.1, h * 0.66),
                    42. * u,
                    w * 0.8,
                    1.,
                    800,
                    TextAlign::Center,
                )?;
                self.text_aligned(
                    &track.artist,
                    pt(w * 0.1, h * 0.73),
                    24. * u,
                    w * 0.8,
                    0.8,
                    600,
                    TextAlign::Center,
                )?;
            }
            return self.controls(s, view, u, settings.appearance.stage_layout);
        }
        self.draw_stage_art_and_meta(stage_layout, s, view, w, h, u)?;

        let mut lbox = lyrics_box(stage_layout, w, h, u);
        let limit = match stage_layout {
            StageLayout::Poster => 0.044,
            StageLayout::Split | StageLayout::Mirrored | StageLayout::Vinyl => 0.046,
            _ => 0.074,
        };
        lbox.base_size = (settings.typography.stage_font_size as f32 * (w / 2100.).max(1.))
            .min(w * limit)
            .min(h * 0.105);
        if let Some((c, l)) =
            c.and_then(|c| Some((c, c.lyrics.as_ref().filter(|l| !l.lines.is_empty())?)))
        {
            self.context(
                l,
                &c.settings,
                stage_layout,
                lbox,
                s.position.saturating_add(s.elapsed()),
                u,
            )?;
        } else {
            let status = &s.status;
            let fallback = if status.track.is_none() {
                "Play a song to see lyrics"
            } else if status.lyrics_status == "searching" {
                "Finding lyrics..."
            } else if settings.music_when_missing {
                "♫"
            } else {
                ""
            };
            self.text_aligned(
                status.active_line_text.as_deref().unwrap_or(fallback),
                pt(lbox.x, lbox.anchor_y),
                lbox.base_size * 0.85,
                lbox.width,
                0.88,
                settings.typography.font_weight.clamp(100, 900) as i32,
                settings.typography.text_align,
            )?;
        }

        self.controls(s, view, u, settings.appearance.stage_layout)
    }

    fn active_color(&self, settings: &Settings, line: &Line) -> D2D1_COLOR_F {
        let ty = &settings.typography;
        let mut color = match ty.text_color {
            TextColorMode::White => white(1.),
            TextColorMode::AccentTint if !self.mini => {
                let [r, g, b] = self.accent.map(|c| 0.58 + 0.42 * c);
                rgba(r, g, b, 1.)
            }
            TextColorMode::AccentTint | TextColorMode::AlbumGradient => {
                rgba(self.accent[0], self.accent[1], self.accent[2], 1.)
            }
        };
        if ty.duet_colors {
            match line.singer {
                Singer::Left if self.mini => color = rgba(0.68, 0.91, 1., 1.),
                Singer::Right if self.mini => color = rgba(1., 0.74, 0.82, 1.),
                Singer::Left if ty.text_color == TextColorMode::AccentTint => color = white(1.),
                Singer::Right => color = rgba(0.68, 0.91, 0.68, 1.),
                _ => {}
            }
        }
        color
    }

    fn context(
        &self,
        l: &Lyrics,
        settings: &Settings,
        stage_layout: StageLayout,
        lbox: LyricsBox,
        pos: u64,
        u: f32,
    ) -> Result<()> {
        let (_, h) = self.size();
        let ty = &settings.typography;
        let alignment = |singer| match singer {
            Singer::Left => TextAlign::Left,
            Singer::Right => TextAlign::Right,
            Singer::Group => TextAlign::Center,
            _ => ty.text_align,
        };
        let active_weight = ty.font_weight.clamp(100, 900) as i32;
        let dim_weight = (active_weight - 100).clamp(300, 800);
        let sub_weight = (active_weight - 200).clamp(300, 700);
        let spacing = 1.;
        let gap = lbox.base_size * ty.stage_gap_em;
        let show_surrounding = ty.surrounding_lines
            && stage_layout != StageLayout::Captions
            && !matches!(ty.line_motion, 4 | 6 | 7 | 8 | 10);

        if !self.mini && show_surrounding && l.sync != LyricsSyncKind::Plain && ty.line_motion != 1 {
            return self.stack(l, settings, lbox, pos, u);
        }
        let active = lyrics::active(l, pos);
        let index = active.unwrap_or(0);
        let line = &l.lines[index];
        let align = alignment(line.singer);
        let plain = l.sync == LyricsSyncKind::Plain;

        let text = if line.gap { "♪" } else { &line.text };
        let mut active_size = lbox.base_size;
        let available = (lbox.bottom_limit - lbox.anchor_y)
            .min(h * 0.34)
            .max(active_size * 1.5);
        let (layout, height) = loop {
            let measured = self.layout(
                text,
                active_size,
                lbox.width,
                available,
                active_weight,
                align,
                spacing, true,
            )?;
            if measured.1 < available - 1. || active_size <= lbox.base_size * 0.75 {
                break measured;
            }
            active_size *= 0.91;
        };

        let y = if !show_surrounding && stage_layout != StageLayout::Captions {
            let mid = (lbox.top_limit + lbox.bottom_limit) * 0.5;
            (mid - height * 0.5).max(lbox.top_limit)
        } else {
            lbox.anchor_y
        };

        // Single-cue, captions, plain text and fade modes keep their own entrance.
        let phase = if ty.reduced_motion || index == 0 || plain {
            1.
        } else {
            lyrics::line_ease(
                pos.saturating_sub(line.time_ms) as f32 / 440.,
                ty.line_motion,
            )
        };
        let y = if show_surrounding && matches!(ty.line_motion, 0 | 2 | 3 | 5 | 9) {
            y + (1. - phase) * (active_size * 1.16 + gap)
        } else {
            y
        };
        if show_surrounding && lbox.max_prev > 0 {
            let mut top = y - gap;
            for (idx, prev) in l.lines[..index]
                .iter()
                .rev()
                .filter(|l| !l.gap)
                .take(lbox.max_prev)
                .enumerate()
            {
                let (playout, ph) = self.layout(
                    &prev.text,
                    active_size * 0.74,
                    lbox.width,
                    h * 0.13,
                    dim_weight,
                    alignment(prev.singer),
                    spacing, true,
                )?;
                top -= ph;
                if top < lbox.top_limit {
                    break;
                }
                unsafe {
                    let prev_alpha: f32 = if idx == 0 { 0.42 } else { 0.20 };
                    self.brush
                        .SetColor(&rgba(0., 0., 0., (0.36 * prev_alpha).clamp(0., 0.30)));
                    self.rt.DrawTextLayout(
                        pt(lbox.x, top + (active_size * 0.032).clamp(0.8, 1.8)),
                        &playout,
                        &self.brush,
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    );
                    self.brush.SetColor(&white(prev_alpha));
                    self.rt.DrawTextLayout(
                        pt(lbox.x, top),
                        &playout,
                        &self.brush,
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    );
                }
                top -= gap;
            }
        }

        let sweep = ty.word_by_word && active.is_some() && !line.words.is_empty() && !line.gap;
        let color = self.active_color(settings, line);
        let glow_level = ty.glow.min(2);

        unsafe {
            let cx = lbox.x + lbox.width * 0.5;
            let cy = y + height * 0.5;
            let remaining = 1. - phase.clamp(0., 1.);
            let motion = cue_transform(ty.line_motion, remaining, cx, cy, active_size);
            self.rt.SetTransform(&motion);
            if !sweep && glow_level > 0 && (active.is_some() || plain) {
                self.draw_glyph_glow(
                    &layout,
                    pt(lbox.x, y),
                    rect(lbox.x, y, lbox.x + lbox.width, y + height),
                    color,
                    glow_level,
                    0.85,
                    u,
                );
            }
            let fade = if matches!(ty.line_motion, 1 | 4 | 6 | 7 | 8 | 9 | 10 | 11) {
                1. - remaining * 0.88
            } else {
                1.
            };
            let ink = if sweep {
                white(0.40 * fade)
            } else {
                D2D1_COLOR_F {
                    a: if active.is_none() && !plain {
                        0.65
                    } else {
                        fade
                    },
                    ..color
                }
            };
            if ty.line_motion == 10 && remaining > 0. && !line.words.is_empty() {
                self.cascade(&layout, line, pt(lbox.x, y), phase, active_size, ink);
            } else {
                let shadow_alpha = if sweep { 0.85 * fade } else { ink.a };
                self.draw_text_shadow(&layout, pt(lbox.x, y), active_size, shadow_alpha);
                if sweep && !self.mini {
                    self.word_base(&layout, line, pos, pt(lbox.x, y), ink, ty);
                } else {
                    self.brush.SetColor(&ink);
                    self.rt.DrawTextLayout(
                        pt(lbox.x, y),
                        &layout,
                        &self.brush,
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    );
                }
            }
            if sweep {
                self.sweep(&layout, line, pos, pt(lbox.x, y), color, glow_level, u, ty);
            }
            self.rt.SetTransform(&identity());
        }

        let mut bottom = y + height + gap * 0.5;
        let secondary = lyrics::second_line(l, index, ty.second_line);
        let bg = line
            .bg
            .as_ref()
            .filter(|_| ty.bg_vocals)
            .map(|b| b.text.as_str());
        for sub in [secondary, bg].into_iter().flatten() {
            if bottom + 28. * u > lbox.bottom_limit {
                break;
            }
            let (slayout, sh) = self.layout(
                sub,
                active_size * 0.54,
                lbox.width,
                h * 0.10,
                sub_weight,
                align,
                spacing, true,
            )?;
            unsafe {
                self.brush.SetColor(&rgba(0., 0., 0., 0.22));
                self.rt.DrawTextLayout(
                    pt(lbox.x, bottom + (active_size * 0.025).clamp(0.8, 1.5)),
                    &slayout,
                    &self.brush,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                );
                self.brush.SetColor(&white(0.30));
                self.rt.DrawTextLayout(
                    pt(lbox.x, bottom),
                    &slayout,
                    &self.brush,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                );
            }
            bottom += sh + 10. * u * spacing;
        }

        let allow_next = show_surrounding || stage_layout == StageLayout::Captions;
        if allow_next && lbox.max_next > 0 {
            let skip =
                usize::from(secondary.is_some() && ty.second_line == SecondLineMode::NextLine);
            let next_count = if stage_layout == StageLayout::Captions {
                1
            } else if plain {
                5
            } else {
                lbox.max_next
            };
            for (idx, next) in l.lines[index + 1 + skip..]
                .iter()
                .filter(|l| !l.gap)
                .take(next_count)
                .enumerate()
            {
                let (nlayout, nh) = self.layout(
                    &next.text,
                    active_size * 0.70,
                    lbox.width,
                    h * 0.12,
                    dim_weight,
                    alignment(next.singer),
                    spacing, true,
                )?;
                if bottom + nh > lbox.bottom_limit {
                    break;
                }
                let alpha: f32 = if plain {
                    0.72
                } else if idx == 0 {
                    0.31
                } else {
                    0.20
                };
                unsafe {
                    self.brush
                        .SetColor(&rgba(0., 0., 0., (0.36 * alpha).clamp(0., 0.30)));
                    self.rt.DrawTextLayout(
                        pt(
                            lbox.x,
                            bottom + gap * 0.25 + (active_size * 0.032).clamp(0.8, 1.8),
                        ),
                        &nlayout,
                        &self.brush,
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    );
                    self.brush.SetColor(&white(alpha));
                    self.rt.DrawTextLayout(
                        pt(lbox.x, bottom + gap * 0.25),
                        &nlayout,
                        &self.brush,
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    );
                }
                bottom += nh + gap * 0.75;
            }
        }
        Ok(())
    }

    // Two cached spreads keep the bright core and the wider bloom on the same glyphs.
    unsafe fn draw_glyph_glow(
        &self,
        layout: &IDWriteTextLayout,
        origin: Vector2,
        clip: D2D_RECT_F,
        color: D2D1_COLOR_F,
        glow_level: u8,
        intensity: f32,
        u: f32,
    ) {
        if glow_level == 0 || intensity <= 0.01 {
            return;
        }
        if self.mini {
            let rings: &[(f32, f32, usize)] = if glow_level >= 2 {
                &[(1.5, 0.032, 6), (4., 0.014, 8)]
            } else {
                &[(1.6, 0.018, 6)]
            };
            let pad = 5. * u;
            let expanded = rect(
                clip.left - pad,
                clip.top - pad,
                clip.right + pad,
                clip.bottom + pad,
            );
            unsafe {
                self.rt
                    .PushAxisAlignedClip(&expanded, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
                for &(radius, base_alpha, steps) in rings {
                    let r = radius * u;
                    self.brush.SetColor(&D2D1_COLOR_F {
                        a: base_alpha * intensity,
                        ..color
                    });
                    for i in 0..steps {
                        let angle = std::f32::consts::TAU * (i as f32 / steps as f32);
                        let dx = angle.cos() * r;
                        let dy = angle.sin() * r;
                        self.rt.DrawTextLayout(
                            pt(origin.X + dx, origin.Y + dy),
                            layout,
                            &self.brush,
                            D2D1_DRAW_TEXT_OPTIONS_CLIP,
                        );
                    }
                }
                self.rt.PopAxisAlignedClip();
            }
            return;
        }
        let pad = (20. * u).clamp(8., 36.);
        let expanded = rect(
            clip.left - pad,
            clip.top - pad,
            clip.right + pad,
            clip.bottom + pad,
        );
        let power = intensity * if glow_level >= 2 { 1.25 } else { 0.86 };
        unsafe {
            self.rt
                .PushAxisAlignedClip(&expanded, D2D1_ANTIALIAS_MODE_ALIASED);
            self.soft_text(
                layout,
                origin,
                power * 0.78,
                (5. * u).round().max(3.) as u32,
                color,
            );
            self.soft_text(
                layout,
                origin,
                power * 0.55,
                (12. * u).round().max(6.) as u32,
                color,
            );
            self.rt.PopAxisAlignedClip();
        }
    }

    fn prepare_words(&self, layout: &IDWriteTextLayout, line: &Line) {
        let mut cache = self.word_geometry.borrow_mut();
        if cache
            .as_ref()
            .is_some_and(|g| g.layout == *layout && g.time_ms == line.time_ms)
        {
            return;
        }
        let runs = lyrics::word_ranges(line)
            .into_iter()
            .map(|(start, len)| unsafe {
                if len == 0 {
                    return Vec::new();
                }
                let mut count = 0;
                let _ = layout.HitTestTextRange(start, len, 0., 0., None, &mut count);
                let mut hits = vec![DWRITE_HIT_TEST_METRICS::default(); count as usize];
                if layout
                    .HitTestTextRange(start, len, 0., 0., Some(&mut hits), &mut count)
                    .is_err()
                {
                    hits.clear();
                }
                hits
            })
            .collect();
        *cache = Some(WordGeometry {
            layout: layout.clone(),
            time_ms: line.time_ms,
            runs,
        });
    }

    fn cascade(
        &self,
        layout: &IDWriteTextLayout,
        line: &Line,
        origin: Vector2,
        phase: f32,
        em: f32,
        ink: D2D1_COLOR_F,
    ) {
        self.prepare_words(layout, line);
        let cache = self.word_geometry.borrow();
        let runs = &cache.as_ref().unwrap().runs;
        for (i, hits) in runs.iter().enumerate() {
            let delay = i as f32 / runs.len().max(1) as f32 * 0.65;
            let t = ((phase - delay) / (1. - delay)).clamp(0., 1.);
            let y = origin.Y + (1. - t) * em * 0.65;
            unsafe {
                self.brush.SetColor(&D2D1_COLOR_F {
                    a: ink.a * t,
                    ..ink
                });
                for hit in hits {
                    let (x, top) = (origin.X + hit.left, y + hit.top);
                    self.rt.PushAxisAlignedClip(
                        &rect(x, top, x + hit.width, top + hit.height),
                        D2D1_ANTIALIAS_MODE_ALIASED,
                    );
                    self.rt.DrawTextLayout(
                        pt(origin.X, y),
                        layout,
                        &self.brush,
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    );
                    self.rt.PopAxisAlignedClip();
                }
            }
        }
    }
    // DirectWrite supplies visual runs for wrapped words and bidirectional text.
    #[allow(clippy::too_many_arguments)]
    // Leave a hole for moving ink. Drawing the stationary dim word as
    // well produces a double image on Bounce, Pop and Rise.
    fn word_base(
        &self,
        layout: &IDWriteTextLayout,
        line: &Line,
        pos: u64,
        origin: Vector2,
        ink: D2D1_COLOR_F,
        ty: &sirenuse_core::settings::TypographySettings,
    ) {
        use sirenuse_core::settings::WordAnimation::*;
        let draw = || self.soft_text(layout, origin, ink.a, 1, ink);
        if ty.reduced_motion || matches!(ty.word_animation, Glow | Fill | Karaoke | Typewriter) {
            return draw();
        }
        let Some(index) = line
            .words
            .iter()
            .position(|w| w.time_ms <= pos && pos < w.end_ms)
        else {
            return draw();
        };
        self.prepare_words(layout, line);
        let cache = self.word_geometry.borrow();
        let hits = &cache.as_ref().unwrap().runs[index];
        let [hit] = hits.as_slice() else {
            return draw();
        };
        let x = origin.X + hit.left;
        let y = origin.Y + hit.top;
        let right = x + hit.width;
        let bottom = y + hit.height;
        unsafe {
            let l = origin.X - 1.;
            let t = origin.Y - 1.;
            let r = origin.X + layout.GetMaxWidth() + 1.;
            let b = origin.Y + layout.GetMaxHeight() + 1.;
            for clip in [
                rect(l, t, r, y),
                rect(l, y, x, bottom),
                rect(right, y, r, bottom),
                rect(l, bottom, r, b),
            ] {
                if clip.right <= clip.left || clip.bottom <= clip.top {
                    continue;
                }
                self.rt
                    .PushAxisAlignedClip(&clip, D2D1_ANTIALIAS_MODE_ALIASED);
                draw();
                self.rt.PopAxisAlignedClip();
            }
        }
    }

    fn sweep(
        &self,
        layout: &IDWriteTextLayout,
        line: &Line,
        pos: u64,
        origin: Vector2,
        color: D2D1_COLOR_F,
        glow_level: u8,
        u: f32,
        ty: &sirenuse_core::settings::TypographySettings,
    ) {
        if !self.mini
            && !ty.reduced_motion
            && ty.word_animation == sirenuse_core::settings::WordAnimation::Glow
        {
            let mut size = 56.;
            let _ = unsafe { layout.GetFontSize(0, &mut size, None) };
            if self
                .glow_renderer()
                .sing(layout, line, pos, origin, 1., size, glow_level, |lit| {
                    self.soft_text(layout, origin, lit, 1, color)
                })
            {
                return;
            }
        }
        self.prepare_words(layout, line);
        let cache = self.word_geometry.borrow();
        let runs = &cache.as_ref().unwrap().runs;
        unsafe {
            for (index, (word, hits)) in line.words.iter().zip(runs).enumerate() {
                if word.time_ms > pos {
                    break;
                }
                let p = lyrics::progress(pos, word.time_ms, word.end_ms);
                let style = if ty.reduced_motion {
                    sirenuse_core::settings::WordAnimation::Fill
                } else {
                    ty.word_animation
                };
                let frame = lyrics::word_frame(
                    style,
                    p,
                    pos as f32 / 1000.,
                    index,
                    line.words.len(),
                    word.end_ms.saturating_sub(word.time_ms) > 900,
                );
                let glow_strength =
                    if !self.mini && style == sirenuse_core::settings::WordAnimation::Glow {
                        let age = pos.saturating_sub(word.time_ms) as f32;
                        let tail = pos.saturating_sub(word.end_ms) as f32;
                        lyrics::aurora_ease(age / 150.) * (1. - (tail / 360.).min(1.)).powi(2)
                    } else {
                        (p * std::f32::consts::PI).sin() * (1. + frame.glow)
                    };
                let p = if self.mini && style == sirenuse_core::settings::WordAnimation::Typewriter
                {
                    let count = word.text.chars().count().max(1) as f32;
                    (p * count).ceil() / count
                } else if style == sirenuse_core::settings::WordAnimation::Typewriter {
                    p
                } else {
                    frame.fill
                };
                let color = D2D1_COLOR_F {
                    a: frame.alpha,
                    ..color
                };
                let mut fill = hits.iter().map(|m| m.width).sum::<f32>() * p;
                let mut base = identity();
                let moving = !ty.reduced_motion
                    && word.end_ms > pos
                    && !hits.is_empty()
                    && !matches!(
                        style,
                        sirenuse_core::settings::WordAnimation::Fill
                            | sirenuse_core::settings::WordAnimation::Karaoke
                    )
                    && (self.mini || style != sirenuse_core::settings::WordAnimation::Typewriter);
                if moving {
                    let hit = hits[0];
                    self.rt.GetTransform(&mut base);
                    let cx = origin.X + hit.left + hit.width * 0.5;
                    let cy = origin.Y + hit.top + hit.height * 0.8;
                    let mut transform = base;
                    transform.M11 *= frame.x_scale;
                    transform.M22 *= frame.y_scale;
                    transform.M31 += cx * (base.M11 - transform.M11);
                    transform.M32 += cy * (base.M22 - transform.M22)
                        + frame.y_em * hit.height * 0.65 * glow_strength;
                    self.rt.SetTransform(&transform);
                    if !self.mini
                        && hits.len() == 1
                        && style != sirenuse_core::settings::WordAnimation::Glow
                        && line
                            .words
                            .iter()
                            .position(|w| w.time_ms <= pos && pos < w.end_ms)
                            == Some(index)
                    {
                        let x = origin.X + hit.left;
                        let y = origin.Y + hit.top;
                        self.rt.PushAxisAlignedClip(
                            &rect(x, y, x + hit.width, y + hit.height),
                            D2D1_ANTIALIAS_MODE_ALIASED,
                        );
                        self.soft_text(layout, origin, 0.30, 1, color);
                        self.rt.PopAxisAlignedClip();
                    }
                }
                let typewriter = style == sirenuse_core::settings::WordAnimation::Typewriter;
                let light = if ty.reduced_motion || glow_level == 0 {
                    0.
                } else {
                    glow_strength * if glow_level >= 2 { 1.7 } else { 1. }
                };
                if !self.mini && (light > 0.01 || (typewriter && p < 1.)) {
                    let drawn = self.glow_renderer().word_light(
                        layout,
                        line,
                        index,
                        origin,
                        p,
                        light,
                        typewriter,
                        |bounds| {
                            self.rt
                                .PushAxisAlignedClip(&bounds, D2D1_ANTIALIAS_MODE_ALIASED);
                            self.soft_text(layout, origin, color.a, 1, color);
                            self.rt.PopAxisAlignedClip();
                        },
                    );
                    if drawn && typewriter {
                        if moving {
                            self.rt.SetTransform(&base);
                        }
                        continue;
                    }
                }
                for hit in hits {
                    let mut m = *hit;
                    m.left += origin.X;
                    m.top += origin.Y;
                    let width = fill.min(m.width);
                    if width <= 0. {
                        break;
                    }
                    let x = if m.bidiLevel % 2 == 1 {
                        m.left + m.width - width
                    } else {
                        m.left
                    };
                    let clip = rect(x, m.top, x + width, m.top + m.height);
                    if self.mini && glow_level > 0 && glow_strength > 0.01 {
                        self.draw_glyph_glow(
                            layout,
                            origin,
                            clip,
                            color,
                            glow_level,
                            glow_strength,
                            u,
                        );
                    }
                    // Feather the moving edge across the glyph rather than switching a whole word on.
                    if width < m.width {
                        let edge = (m.height * frame.edge_em * 0.66).min(m.width);
                        let advance = (width / m.width) * (m.width + edge);
                        let dir = if m.bidiLevel % 2 == 1 { -1. } else { 1. };
                        let x0 = if dir < 0. { m.left + m.width } else { m.left };
                        let tip = x0 + dir * advance;
                        let mut cached = self.sweep_brush.borrow_mut();
                        if cached
                            .as_ref()
                            .is_none_or(|(c, _)| c.r != color.r || c.g != color.g || c.b != color.b)
                        {
                            let stops = [
                                D2D1_GRADIENT_STOP {
                                    position: 0.,
                                    color: D2D1_COLOR_F { a: 1., ..color },
                                },
                                D2D1_GRADIENT_STOP {
                                    position: 1.,
                                    color: D2D1_COLOR_F { a: 0., ..color },
                                },
                            ];
                            *cached = self
                                .rt
                                .CreateGradientStopCollection(
                                    &stops,
                                    D2D1_GAMMA_2_2,
                                    D2D1_EXTEND_MODE_CLAMP,
                                )
                                .and_then(|stops| {
                                    self.rt.CreateLinearGradientBrush(
                                        &D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES::default(),
                                        None,
                                        &stops,
                                    )
                                })
                                .ok()
                                .map(|b| (color, b));
                        }
                        if let Some((_, gradient)) = cached.as_ref() {
                            gradient.SetOpacity(color.a);
                            gradient.SetStartPoint(pt(tip - dir * edge, m.top));
                            gradient.SetEndPoint(pt(tip, m.top));
                            self.rt.PushAxisAlignedClip(
                                &rect(m.left, m.top, m.left + m.width, m.top + m.height),
                                D2D1_ANTIALIAS_MODE_ALIASED,
                            );
                            self.rt.DrawTextLayout(
                                origin,
                                layout,
                                gradient,
                                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                            );
                            self.rt.PopAxisAlignedClip();
                            break;
                        }
                    }
                    if self.mini {
                        self.brush.SetColor(&color);
                        self.rt
                            .PushAxisAlignedClip(&clip, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
                        self.rt.DrawTextLayout(
                            origin,
                            layout,
                            &self.brush,
                            D2D1_DRAW_TEXT_OPTIONS_CLIP,
                        );
                    } else {
                        self.rt
                            .PushAxisAlignedClip(&clip, D2D1_ANTIALIAS_MODE_ALIASED);
                        self.soft_text(layout, origin, color.a, 1, color);
                    }
                    self.rt.PopAxisAlignedClip();
                    fill -= width;
                }
                if moving {
                    self.rt.SetTransform(&base);
                }
            }
        }
    }

    fn hint(&self, text: &str, cx: f32, top: f32) -> Result<()> {
        let width = text.chars().count() as f32 * 7.5 + 22.;
        let left = (cx - width / 2.).clamp(6., (self.size().0 - width - 6.).max(6.));
        unsafe {
            self.brush.SetColor(&rgba(0.03, 0.03, 0.04, 0.94));
            self.rt.FillRoundedRectangle(
                &D2D1_ROUNDED_RECT {
                    rect: rect(left, top, left + width, top + 27.),
                    radiusX: 7.,
                    radiusY: 7.,
                },
                &self.brush,
            );
        }
        self.text_aligned(
            text,
            pt(left, top + 5.),
            12.,
            width,
            1.,
            600,
            TextAlign::Center,
        )
    }

    fn controls(&self, s: &Sample, view: &ViewState, u: f32, current_layout: u8) -> Result<()> {
        let (w, h) = self.size();
        if view.windowed {
            unsafe {
                for (hit, left, right, fill) in [
                    (ControlHit::Minimize, w - 132., w - 88., white(0.16)),
                    (ControlHit::Maximize, w - 88., w - 44., white(0.16)),
                    (
                        ControlHit::Close,
                        w - 44.,
                        w,
                        rgba(0.77, 0.17, 0.11, 0.92),
                    ),
                ] {
                    if view.hover == Some(hit) {
                        self.brush.SetColor(&fill);
                        self.rt.FillRectangle(&rect(left, 0., right, 38.), &self.brush);
                    }
                }
                let draw_glyphs = |dy: f32, color: D2D1_COLOR_F| {
                    self.brush.SetColor(&color);
                    let stroke = |x1, y1, x2, y2| {
                        self.rt.DrawLine(
                            pt(x1, y1 + dy),
                            pt(x2, y2 + dy),
                            &self.brush,
                            1.3,
                            None,
                        )
                    };
                    stroke(w - 27., 14., w - 17., 24.);
                    stroke(w - 17., 14., w - 27., 24.);
                    self.rt.DrawRectangle(
                        &rect(w - 71., 14. + dy, w - 61., 24. + dy),
                        &self.brush,
                        1.3,
                        None,
                    );
                    stroke(w - 115., 19., w - 105., 19.);
                };
                draw_glyphs(1.0, rgba(0., 0., 0., 0.42));
                draw_glyphs(0.0, white(0.94));
            }
        }
        let m = control_metrics(w, h);
        let duration = s.status.duration_ms;
        let pos = view
            .drag
            .unwrap_or_else(|| s.status.position_ms.saturating_add(s.elapsed()));
        let frac = if duration > 0 {
            (pos as f32 / duration as f32).clamp(0., 1.)
        } else {
            0.
        };
        let alpha = view.controls_alpha;

        // Idle bottom-edge full-width seekable progress bar (visible when controls hide).
        let idle_alpha = (1.0 - alpha).clamp(0., 1.);
        if idle_alpha > 0.01 {
            unsafe {
                let top = h - m.idle_bar_h;
                self.brush.SetColor(&white(0.16 * idle_alpha));
                self.rt.FillRectangle(&rect(0., top, w, h), &self.brush);
                if duration > 0 {
                    self.brush.SetColor(&white(0.90 * idle_alpha));
                    self.rt
                        .FillRectangle(&rect(0., top, w * frac, h), &self.brush);
                }
            }
        }

        if alpha <= 0.01 {
            return Ok(());
        }

        self.amb_vgrad(0., w, h * 0.76, h, [0.; 3], 0., 0.52 * alpha);

        // Seek bar + elapsed & remaining timestamps.
        let at = m.seek_left + (m.seek_right - m.seek_left) * frac;
        let fmt_time = |ms: u64| format!("{}:{:02}", ms / 60000, ms / 1000 % 60);
        self.text_aligned(
            &fmt_time(pos),
            pt(m.seek_left, m.seek_y + 8. * u),
            14. * u,
            90. * u,
            0.84 * alpha,
            500,
            TextAlign::Left,
        )?;
        if duration > 0 {
            self.text_aligned(
                &format!("-{}", fmt_time(duration.saturating_sub(pos))),
                pt(m.seek_right - 90. * u, m.seek_y + 8. * u),
                14. * u,
                90. * u,
                0.84 * alpha,
                500,
                TextAlign::Right,
            )?;
        }

        let bar_half = if view.hover == Some(ControlHit::SeekActive) || view.drag.is_some() {
            3.0 * u
        } else {
            2.2 * u
        };
        unsafe {
            self.brush.SetColor(&white(0.24 * alpha));
            self.rt.FillRoundedRectangle(
                &D2D1_ROUNDED_RECT {
                    rect: rect(
                        m.seek_left,
                        m.seek_y - bar_half,
                        m.seek_right,
                        m.seek_y + bar_half,
                    ),
                    radiusX: bar_half,
                    radiusY: bar_half,
                },
                &self.brush,
            );
            if duration > 0 {
                self.brush.SetColor(&white(0.96 * alpha));
                self.rt.FillRoundedRectangle(
                    &D2D1_ROUNDED_RECT {
                        rect: rect(
                            m.seek_left,
                            m.seek_y - bar_half,
                            at.max(m.seek_left + bar_half),
                            m.seek_y + bar_half,
                        ),
                        radiusX: bar_half,
                        radiusY: bar_half,
                    },
                    &self.brush,
                );
                let knob_r = if view.hover == Some(ControlHit::SeekActive) || view.drag.is_some() {
                    6.5 * u
                } else {
                    4.8 * u
                };
                self.rt.FillEllipse(
                    &D2D1_ELLIPSE {
                        point: pt(at, m.seek_y),
                        radiusX: knob_r,
                        radiusY: knob_r,
                    },
                    &self.brush,
                );
            }

            // Center Play/Pause pill circle.
            let play_r = if view.hover == Some(ControlHit::PlayPause) {
                26. * u
            } else {
                24. * u
            };
            self.brush.SetColor(&white(0.96 * alpha));
            self.rt.FillEllipse(
                &D2D1_ELLIPSE {
                    point: pt(m.play_x, m.row_y),
                    radiusX: play_r,
                    radiusY: play_r,
                },
                &self.brush,
            );

            let buttons = [
                (56. * u, 0xE775, ControlHit::Translate, 22. * u, false),
                (m.prev_x, 0xE892u16, ControlHit::Previous, 18. * u, false),
                (
                    m.play_x,
                    if s.playing() { 0xE769 } else { 0xE768 },
                    ControlHit::PlayPause,
                    20. * u,
                    true,
                ),
                (m.next_x, 0xE893, ControlHit::Next, 18. * u, false),
                (m.layout_x, 0x0000, ControlHit::Layout, 18. * u, false),
                (m.audio_x, 0xE767, ControlHit::Audio, 17. * u, false),
                (m.mini_x, 0xEE49, ControlHit::Stage, 18. * u, false),
                (m.more_x, 0x0000, ControlHit::More, 18. * u, false),
                (m.exit_x, 0xE73F, ControlHit::Exit, 17. * u, false),
            ];
            for (cx, code, hit, size, dark_glyph) in buttons {
                if view.hover == Some(hit) && alpha > 0.85 {
                    let name = match hit {
                        ControlHit::Stage => Some("Mini player"),
                        ControlHit::Translate => Some(if view.translating {
                            "Hide translation"
                        } else {
                            "Translate lyrics"
                        }),
                        ControlHit::Layout => Some("Stage layout"),
                        ControlHit::Audio => Some("Volume and output"),
                        ControlHit::More => Some("More"),
                        ControlHit::Exit => Some(if view.windowed {
                            "Fullscreen"
                        } else {
                            "Windowed"
                        }),
                        _ => None,
                    };
                    if let Some(name) = name {
                        self.hint(name, cx, m.row_y - 27. * u - 30.)?;
                    }
                }
                if !dark_glyph
                    && (view.hover == Some(hit)
                        || (hit == ControlHit::Layout && view.popover == Popover::Layout)
                        || (hit == ControlHit::Audio && view.popover == Popover::Audio)
                        || (hit == ControlHit::More && view.popover == Popover::More)
                        || (hit == ControlHit::Translate && view.translating))
                {
                    self.brush.SetColor(&white(0.16 * alpha));
                    self.rt.FillEllipse(
                        &D2D1_ELLIPSE {
                            point: pt(cx, m.row_y),
                            radiusX: 20. * u,
                            radiusY: 20. * u,
                        },
                        &self.brush,
                    );
                }
                if hit == ControlHit::Layout {
                    let y = m.row_y;
                    self.brush.SetColor(&white(0.94 * alpha));
                    self.rt.DrawRoundedRectangle(
                        &D2D1_ROUNDED_RECT {
                            rect: rect(cx - 9. * u, y - 7. * u, cx + 9. * u, y + 7. * u),
                            radiusX: 2. * u,
                            radiusY: 2. * u,
                        },
                        &self.brush,
                        (1.6 * u).max(1.2),
                        None,
                    );
                    self.rt.DrawLine(
                        pt(cx - 2. * u, y - 7. * u),
                        pt(cx - 2. * u, y + 7. * u),
                        &self.brush,
                        (1.4 * u).max(1.0),
                        None,
                    );
                    continue;
                }
                if hit == ControlHit::More {
                    let y = m.row_y;
                    let r = (1.8 * u).max(1.4);
                    self.brush.SetColor(&white(0.94 * alpha));
                    for dx in [-6. * u, 0., 6. * u] {
                        self.rt.FillEllipse(
                            &D2D1_ELLIPSE {
                                point: pt(cx + dx, y),
                                radiusX: r,
                                radiusY: r,
                            },
                            &self.brush,
                        );
                    }
                    continue;
                }
                if matches!(hit, ControlHit::Island | ControlHit::Stage) {
                    let y = m.row_y;
                    self.brush.SetColor(&white(0.94 * alpha));
                    let island = hit == ControlHit::Island;
                    let half = if island { 5. * u } else { 8. * u };
                    let radius = if island { half } else { 2. * u };
                    self.rt.DrawRoundedRectangle(
                        &D2D1_ROUNDED_RECT {
                            rect: rect(cx - 11. * u, y - half, cx + 11. * u, y + half),
                            radiusX: radius,
                            radiusY: radius,
                        },
                        &self.brush,
                        (1.8 * u).max(1.2),
                        None,
                    );
                    if !island {
                        self.rt
                            .FillRectangle(&rect(cx + u, y, cx + 8. * u, y + 5. * u), &self.brush);
                    }
                    continue;
                }
                let icon_color = if dark_glyph {
                    rgba(0.06, 0.06, 0.08, alpha)
                } else {
                    white(0.94 * alpha)
                };
                self.draw_mdl2_icon(code, cx, m.row_y, size, icon_color)?;
            }
            let pill = fs_source_pill_rect_w(w, h, view.source_pill_w);
            self.draw_source_pill(
                pill,
                &s.status.media_sources,
                view.popover == Popover::Sources,
                view.hover == Some(ControlHit::Sources),
                alpha,
                u,
            )?;
            if let Some(source) = s
                .status
                .lyrics_source
                .as_deref()
                .or(s.status.lyrics_provider.as_deref())
            {
                let badge_x = pill.0 + pill.2 + 12. * u;
                let badge_w = m.seek_left - badge_x - 8. * u;
                if badge_w >= 36. * u {
                    self.text_aligned(
                        source,
                        pt(badge_x, m.row_y - 10. * u),
                        15. * u,
                        badge_w,
                        0.78 * alpha,
                        600,
                        TextAlign::Left,
                    )?;
                }
            }
            match view.popover {
                Popover::Sources => {
                    let pop = fs_source_popover_rect(w, h, s.status.media_sources.len());
                    self.draw_source_popover(
                        pop,
                        "Media sources",
                        &s.status.media_sources,
                        s.status.pinned_source.as_deref(),
                        view.sources_scroll,
                        FS_SOURCES_VISIBLE,
                        40. * u,
                        4. * u,
                        9. * u,
                        view.hover,
                        true,
                    )?;
                }
                Popover::Audio => {
                    if let Some(audio) = view.audio_state.as_ref() {
                        let pop = fs_audio_popover_rect(w, h, audio.outputs.len());
                        self.draw_audio_popover(
                            pop,
                            audio,
                            view.audio_scroll,
                            FS_AUDIO_VISIBLE,
                            u,
                            view.hover,
                            true,
                        )?;
                    }
                }
                Popover::Layout => {
                    self.draw_layout_popover(fs_layout_popover_rect(w, h), current_layout, u, view.hover)?;
                }
                Popover::More => {
                    self.draw_more_popover(fs_more_popover_rect(w, h), u, view.hover)?;
                }
                Popover::None => {}
            }
            if view.popover != Popover::Audio
                && view.volume_osd_until.is_some()
                && let Some(audio) = view.audio_state.as_ref()
            {
                self.draw_volume_osd(audio, w, (h * 0.045).max(18.))?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn motion_settles_without_moving_the_resting_cue() {
        for style in 0..12 {
            assert_eq!(cue_transform(style, 0., 240., 110., 40.), identity());
            for t in [0.25, 0.5, 1.] {
                let m = cue_transform(style, t, 240., 110., 40.);
                assert!(m.M11 > 0. && m.M22 > 0. && m.M31.is_finite() && m.M32.is_finite());
            }
        }
    }

    #[test]
    fn poster_mask_crops_and_fades_in_viewport_space() {
        let img = RgbaImage::from_pixel(1600, 1600, image::Rgba([255; 4]));
        let crop = masked_poster(&img, 1920., 1200.);
        assert_eq!(crop.dimensions(), (1093, 1600));
        assert_eq!(crop.get_pixel(450, 400)[3], 255);
        assert_eq!(crop.get_pixel(1090, 400)[3], 0);
        assert!(crop.get_pixel(20, 1599)[3] < 2);
    }

    #[test]
    fn all_seven_stage_layouts_map_and_produce_valid_boxes() {
        for v in 0u8..=6 {
            let layout = StageLayout::from_u8(v);
            let b = lyrics_box(layout, 1920., 1080., 1.);
            assert!(b.x >= 0. && b.x + b.width <= 1920.);
            assert!(b.top_limit < b.bottom_limit && b.bottom_limit <= 1080.);
            assert!(b.base_size >= 40.);
        }
        assert_eq!(StageLayout::from_u8(99), StageLayout::Poster);
    }

    #[test]
    fn poster_and_controls_fit_desktop_and_ultrawide_displays() {
        for (w,h) in [(1920.,1080.), (3840.,2160.), (3440.,1440.), (5120.,1440.), (2560.,1600.), (620.,410.)] {
            let m = control_metrics(w,h);
            let active = poster_title_y(h, m.u, 1.);
            let idle = poster_title_y(h, m.u, 0.);
            assert!(idle > active && idle + 116. * m.u < h - m.idle_bar_h);
            assert!(active + 116. * m.u < m.seek_y);
            assert!(m.layout_x - m.next_x > 44. * m.u);
            assert_eq!(hit_test(m.layout_x, m.row_y, w, h, true), Some(ControlHit::Layout));
            assert_eq!(hit_test(m.more_x, m.row_y, w, h, true), Some(ControlHit::More));
        }
    }

    #[test]
    fn text_shadow_passes_scale_subtly_with_size_and_alpha() {
        let small = text_shadow_passes(14., 1.0);
        let large = text_shadow_passes(48., 1.0);
        assert!(large[0].1 > small[0].1);
        assert!(large[1].1 > small[1].1);
        assert!(small[1].2 > small[0].2 && small[1].2 <= 0.48);
        let faded = text_shadow_passes(32., 0.0);
        assert_eq!(faded[0].2, 0.0);
        assert_eq!(faded[1].2, 0.0);
    }
}
