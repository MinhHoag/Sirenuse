//! UI-thread WASAPI render loopback and native output controls.
use std::{
    f32::consts::TAU,
    ptr::null,
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Devices::FunctionDiscovery::PKEY_Device_FriendlyName,
        Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, WPARAM},
        Graphics::{
            Direct2D::{Common::*, *},
            DirectWrite::*,
            Dwm::*,
            Gdi::*,
        },
        Media::{
            Audio::{Endpoints::IAudioEndpointVolume, *},
            KernelStreaming::*,
            Multimedia::*,
        },
        System::{
            Com::{
                StructuredStorage::{PropVariantClear, PropVariantToStringAlloc},
                *,
            },
            LibraryLoader::GetModuleHandleW,
        },
        UI::{
            HiDpi::GetDpiForWindow,
            Input::KeyboardAndMouse::{
                ReleaseCapture, SetCapture, TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent,
            },
            WindowsAndMessaging::*,
        },
    },
    core::{GUID, HRESULT, IUnknown, IUnknown_Vtbl, Interface, PCWSTR, PWSTR, Result, w},
};

struct Apartment(bool);
impl Drop for Apartment {
    fn drop(&mut self) {
        if self.0 {
            unsafe { CoUninitialize() }
        }
    }
}

pub(crate) fn enumerator() -> Result<IMMDeviceEnumerator> {
    // A caller with an existing STA can still use CoreAudio.
    thread_local! {
        static COM: Apartment = Apartment(unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).is_ok() });
    }
    COM.with(|_| unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) })
}

fn owned_string(value: PWSTR) -> String {
    unsafe {
        let s = value.to_string().unwrap_or_default();
        CoTaskMemFree(Some(value.0.cast()));
        s
    }
}

fn default_device() -> Result<(IMMDevice, String)> {
    unsafe {
        let device = enumerator()?.GetDefaultAudioEndpoint(eRender, eMultimedia)?;
        let id = owned_string(device.GetId()?);
        Ok((device, id))
    }
}

#[derive(Default)]
pub struct Analyzer {
    stream: Option<Stream>,
    check: Option<Instant>,
    last: Option<Instant>,
    levels: [f32; 4],
}

impl Analyzer {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn update(&mut self, playing: bool, sensitivity: f32) -> [f32; 4] {
        if !playing {
            *self = Self::default();
            return self.levels;
        }
        let now = Instant::now();
        if self
            .last
            .is_some_and(|last| now.duration_since(last) < Duration::from_millis(32))
        {
            return self.levels;
        }
        self.last = Some(now);
        if self.check.is_none_or(|next| now >= next) {
            self.check = Some(now + Duration::from_secs(1));
            match default_device() {
                Ok((device, id)) => {
                    if self.stream.as_ref().is_none_or(|s| s.id != id) {
                        self.stream = Stream::open(device, id);
                    }
                }
                Err(_) => self.stream = None,
            }
        }
        if let Some(stream) = self.stream.as_mut() {
            match stream.poll(sensitivity) {
                Ok(bars) => {
                    for (level, bar) in self.levels.iter_mut().zip(bars) {
                        *level = bar.max(*level * 0.80);
                    }
                    return self.levels;
                }
                Err(_) => self.stream = None,
            }
        }
        self.levels = [0.; 4];
        self.levels
    }
}

const N: usize = 2048;
struct Stream {
    id: String,
    capture: IAudioCaptureClient,
    client: IAudioClient,
    format: Format,
    samples: [f32; N],
    cursor: usize,
}

struct Format {
    rate: u32,
    channels: usize,
    bytes: usize,
    float: bool,
}

impl Format {
    unsafe fn parse(ptr: *const WAVEFORMATEX) -> Option<Self> {
        let f = unsafe { *ptr };
        let tag = match u32::from(f.wFormatTag) {
            WAVE_FORMAT_EXTENSIBLE if f.cbSize >= 22 => {
                let subtype = unsafe { (*ptr.cast::<WAVEFORMATEXTENSIBLE>()).SubFormat };
                if subtype == KSDATAFORMAT_SUBTYPE_IEEE_FLOAT {
                    WAVE_FORMAT_IEEE_FLOAT
                } else if subtype == KSDATAFORMAT_SUBTYPE_PCM {
                    WAVE_FORMAT_PCM
                } else {
                    return None;
                }
            }
            tag => tag,
        };
        let float = match (tag, f.wBitsPerSample) {
            (WAVE_FORMAT_IEEE_FLOAT, 32) => true,
            (WAVE_FORMAT_PCM, 16 | 24 | 32) => false,
            _ => return None,
        };
        let channels = f.nChannels as usize;
        let bytes = f.wBitsPerSample as usize / 8;
        (channels > 0 && f.nSamplesPerSec > 0 && channels * bytes == f.nBlockAlign as usize)
            .then_some(Self {
                rate: f.nSamplesPerSec,
                channels,
                bytes,
                float,
            })
    }

    fn mono(&self, frame: &[u8]) -> f32 {
        frame
            .chunks_exact(self.bytes)
            .map(|sample| {
                let mut data = [0; 4];
                data[4 - self.bytes..].copy_from_slice(sample);
                if self.float {
                    f32::from_le_bytes(data).clamp(-1., 1.)
                } else {
                    i32::from_le_bytes(data) as f32 / 2147483648.
                }
            })
            .sum::<f32>()
            / self.channels as f32
    }
}

impl Stream {
    fn open(device: IMMDevice, id: String) -> Option<Self> {
        unsafe {
            let client: IAudioClient = device.Activate(CLSCTX_ALL, None).ok()?;
            let mix = client.GetMixFormat().ok()?;
            let format = Format::parse(mix).and_then(|format| {
                client
                    .Initialize(
                        AUDCLNT_SHAREMODE_SHARED,
                        AUDCLNT_STREAMFLAGS_LOOPBACK,
                        1_000_000,
                        0,
                        mix,
                        None,
                    )
                    .ok()?;
                Some(format)
            });
            CoTaskMemFree(Some(mix.cast()));
            let format = format?;
            let capture = client.GetService().ok()?;
            client.Start().ok()?;
            Some(Self {
                id,
                capture,
                client,
                format,
                samples: [0.; N],
                cursor: 0,
            })
        }
    }

    fn poll(&mut self, sensitivity: f32) -> Result<[f32; 4]> {
        let mut received = false;
        unsafe {
            // Bound work even if the UI fell behind during a modal menu.
            for _ in 0..32 {
                if self.capture.GetNextPacketSize()? == 0 {
                    break;
                }
                let (mut data, mut frames, mut flags) = (std::ptr::null_mut(), 0, 0);
                self.capture
                    .GetBuffer(&mut data, &mut frames, &mut flags, None, None)?;
                if frames == 0 {
                    break;
                }
                if flags & AUDCLNT_BUFFERFLAGS_DATA_DISCONTINUITY.0 as u32 != 0 {
                    self.samples.fill(0.);
                }
                let stride = self.format.channels * self.format.bytes;
                let silent = data.is_null() || flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0;
                for i in 0..frames as usize {
                    self.samples[self.cursor] = if silent {
                        0.
                    } else {
                        self.format
                            .mono(std::slice::from_raw_parts(data.add(i * stride), stride))
                    };
                    self.cursor = (self.cursor + 1) % N;
                }
                self.capture.ReleaseBuffer(frames)?;
                received = true;
            }
        }
        if !received {
            self.samples.fill(0.);
            return Ok([0.; 4]);
        }
        Ok(spectrum(
            &self.samples,
            self.cursor,
            self.format.rate,
            sensitivity,
        ))
    }
}

impl Drop for Stream {
    fn drop(&mut self) {
        unsafe {
            let _ = self.client.Stop();
        }
    }
}

// Hann window, bit-reversed input, then in-place radix-2 FFT.
fn spectrum(samples: &[f32; N], cursor: usize, rate: u32, gain: f32) -> [f32; 4] {
    let mut fft = [(0., 0.); N];
    for i in 0..N {
        let window = 0.5 - 0.5 * (TAU * i as f32 / N as f32).cos();
        fft[i.reverse_bits() >> (usize::BITS - N.ilog2())].0 = samples[(cursor + i) % N] * window;
    }
    for power in 1..=N.ilog2() {
        let size = 1 << power;
        let (sin, cos) = (-TAU / size as f32).sin_cos();
        for chunk in fft.chunks_exact_mut(size) {
            let (mut re, mut im) = (1., 0.);
            for i in 0..size / 2 {
                let (x, y) = chunk[i];
                let (a, b) = chunk[i + size / 2];
                let (u, v) = (a * re - b * im, a * im + b * re);
                chunk[i] = (x + u, y + v);
                chunk[i + size / 2] = (x - u, y - v);
                (re, im) = (re * cos - im * sin, re * sin + im * cos);
            }
        }
    }
    // Half-octave bands from 62.5 Hz to 16 kHz, four bands per bar.
    let mut bands = [0f32; 16];
    for (i, &(x, y)) in fft[..N / 2].iter().enumerate().skip(1) {
        let hz = i as f32 * rate as f32 / N as f32;
        if (40.0..16000.0).contains(&hz) {
            let band = ((hz / 62.5).log2() * 2.) as usize;
            if let Some(energy) = bands.get_mut(band) {
                *energy += x * x + y * y;
            }
        }
    }
    std::array::from_fn(|i| {
        let peak = bands[i * 4..i * 4 + 4]
            .iter()
            .copied()
            .fold(0., f32::max)
            .sqrt();
        (peak * (4. / N as f32) * gain).sqrt().clamp(0., 1.)
    })
}

// Undocumented IPolicyConfig. Only expose the output choices if this IID exists.
// https://github.com/amate/SetDefaultAudioDevice/blob/master/PolicyConfig.h
#[repr(transparent)]
#[derive(Clone)]
struct Policy(IUnknown);
#[repr(C)]
struct PolicyVtbl {
    base: IUnknown_Vtbl,
    unused: [usize; 10],
    set_default: unsafe extern "system" fn(*mut std::ffi::c_void, PCWSTR, ERole) -> HRESULT,
}
unsafe impl Interface for Policy {
    type Vtable = PolicyVtbl;
    const IID: GUID = GUID::from_u128(0xf8679f50_850a_41cf_9c72_430f290290c8);
}

fn label(device: &IMMDevice) -> Result<String> {
    unsafe {
        let mut value = device
            .OpenPropertyStore(STGM_READ)?
            .GetValue(&PKEY_Device_FriendlyName)?;
        let name = PropVariantToStringAlloc(&value);
        let _ = PropVariantClear(&mut value);
        Ok(owned_string(name?))
    }
}

const POPOUT_CLASS: PCWSTR = w!("Sirenuse.AudioPopout");
const WM_MOUSELEAVE: u32 = 0x02A3;
const POPOUT_WIDTH: f32 = 368.0;
const POPOUT_PAD: f32 = 12.0;
const VOLUME_HEADER_H: f32 = 20.0;
const VOLUME_ROW_H: f32 = 36.0;
const DIVIDER_GAP: f32 = 17.0;
const OUTPUT_HEADER_H: f32 = 20.0;
const OUTPUT_ROW_H: f32 = 34.0;
const OUTPUT_ROW_GAP: f32 = 4.0;
const MAX_VISIBLE_OUTPUTS: usize = 7;

#[derive(Clone, Copy, Debug, PartialEq)]
struct RectF {
    left: f32,
    top: f32,
    right: f32,
    bottom: f32,
}

impl RectF {
    const fn new(left: f32, top: f32, right: f32, bottom: f32) -> Self {
        Self {
            left,
            top,
            right,
            bottom,
        }
    }

    fn contains(self, x: f32, y: f32) -> bool {
        x >= self.left && x <= self.right && y >= self.top && y <= self.bottom
    }

    fn d2d(self) -> D2D_RECT_F {
        D2D_RECT_F {
            left: self.left,
            top: self.top,
            right: self.right,
            bottom: self.bottom,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PopoutHit {
    Mute,
    Slider,
    Output(usize),
}

#[derive(Clone, Copy, Debug)]
struct PopoutLayout {
    width: f32,
    height: f32,
    volume_header: RectF,
    mute_btn: RectF,
    slider_hit: RectF,
    slider_track: RectF,
    divider_y: f32,
    output_header: RectF,
    output_list: RectF,
    visible_rows: usize,
    total_outputs: usize,
}

impl PopoutLayout {
    fn compute(output_count: usize) -> Self {
        let width = POPOUT_WIDTH;
        let inner_left = POPOUT_PAD;
        let inner_right = width - POPOUT_PAD;

        let vol_hdr_top = POPOUT_PAD;
        let volume_header = RectF::new(
            inner_left,
            vol_hdr_top,
            inner_right,
            vol_hdr_top + VOLUME_HEADER_H,
        );

        let vol_row_top = volume_header.bottom + 4.0;
        let mute_btn = RectF::new(
            inner_left,
            vol_row_top + 2.0,
            inner_left + 32.0,
            vol_row_top + 34.0,
        );
        let track_left = mute_btn.right + 12.0;
        let track_right = inner_right - 4.0;
        let track_cy = vol_row_top + VOLUME_ROW_H * 0.5;
        let slider_hit = RectF::new(
            track_left - 6.0,
            vol_row_top,
            track_right + 6.0,
            vol_row_top + VOLUME_ROW_H,
        );
        let slider_track = RectF::new(track_left, track_cy - 2.0, track_right, track_cy + 2.0);

        let divider_y = vol_row_top + VOLUME_ROW_H + 8.0;
        let out_hdr_top = vol_row_top + VOLUME_ROW_H + DIVIDER_GAP;
        let output_header = RectF::new(
            inner_left,
            out_hdr_top,
            inner_right,
            out_hdr_top + OUTPUT_HEADER_H,
        );

        let list_top = output_header.bottom + 6.0;
        let visible_rows = output_count.clamp(1, MAX_VISIBLE_OUTPUTS);
        let list_h = if output_count == 0 {
            OUTPUT_ROW_H
        } else {
            visible_rows as f32 * OUTPUT_ROW_H
                + visible_rows.saturating_sub(1) as f32 * OUTPUT_ROW_GAP
        };
        let output_list = RectF::new(inner_left, list_top, inner_right, list_top + list_h);
        let height = output_list.bottom + POPOUT_PAD;

        Self {
            width,
            height,
            volume_header,
            mute_btn,
            slider_hit,
            slider_track,
            divider_y,
            output_header,
            output_list,
            visible_rows,
            total_outputs: output_count,
        }
    }

    fn output_row(&self, visible_idx: usize) -> RectF {
        let top = self.output_list.top + visible_idx as f32 * (OUTPUT_ROW_H + OUTPUT_ROW_GAP);
        let right = if self.total_outputs > self.visible_rows {
            self.output_list.right - 8.0
        } else {
            self.output_list.right
        };
        RectF::new(self.output_list.left, top, right, top + OUTPUT_ROW_H)
    }

    fn hit_test(&self, x: f32, y: f32, has_volume: bool, scroll: usize) -> Option<PopoutHit> {
        if has_volume {
            if self.mute_btn.contains(x, y) {
                return Some(PopoutHit::Mute);
            }
            if self.slider_hit.contains(x, y) {
                return Some(PopoutHit::Slider);
            }
        }
        if self.total_outputs > 0 && self.output_list.contains(x, y) {
            for i in 0..self.visible_rows {
                let idx = scroll + i;
                if idx >= self.total_outputs {
                    break;
                }
                if self.output_row(i).contains(x, y) {
                    return Some(PopoutHit::Output(idx));
                }
            }
        }
        None
    }

    fn slider_value(&self, x: f32) -> f32 {
        let span = (self.slider_track.right - self.slider_track.left).max(1.0);
        ((x - self.slider_track.left) / span).clamp(0.0, 1.0)
    }
}

fn place_popout(
    cursor: (i32, i32),
    size: (i32, i32),
    work: (i32, i32, i32, i32),
    margin: i32,
    offset: i32,
) -> (i32, i32) {
    let (cx, cy) = cursor;
    let (w, h) = size;
    let (left, top, right, bottom) = work;
    let min_x = left + margin;
    let max_x = (right - margin - w).max(min_x);
    let x = (cx - w / 2).clamp(min_x, max_x);

    let mid_y = top + (bottom - top) / 2;
    let preferred_y = if cy >= mid_y {
        cy - h - offset
    } else {
        cy + offset
    };
    let min_y = top + margin;
    let max_y = (bottom - margin - h).max(min_y);
    let y = preferred_y.clamp(min_y, max_y);
    (x, y)
}

struct OutputItem {
    id: String,
    name: String,
}

struct PopoutRenderer {
    rt: ID2D1HwndRenderTarget,
    brush: ID2D1SolidColorBrush,
    title_fmt: IDWriteTextFormat,
    value_fmt: IDWriteTextFormat,
    row_fmt: IDWriteTextFormat,
    icon_fmt: IDWriteTextFormat,
    check_fmt: IDWriteTextFormat,
}

impl PopoutRenderer {
    fn new(hwnd: HWND, px_w: u32, px_h: u32, dpi: f32) -> Result<Self> {
        unsafe {
            let factory: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let rt = factory.CreateHwndRenderTarget(
                &D2D1_RENDER_TARGET_PROPERTIES {
                    dpiX: dpi,
                    dpiY: dpi,
                    ..Default::default()
                },
                &D2D1_HWND_RENDER_TARGET_PROPERTIES {
                    hwnd,
                    pixelSize: D2D_SIZE_U {
                        width: px_w.max(1),
                        height: px_h.max(1),
                    },
                    ..Default::default()
                },
            )?;
            let brush = rt.CreateSolidColorBrush(&rgba(1., 1., 1., 1.), None)?;
            let write: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;

            let make_fmt = |family: PCWSTR,
                            weight: i32,
                            size: f32,
                            align: DWRITE_TEXT_ALIGNMENT,
                            trim_ellipsis: bool|
             -> Result<IDWriteTextFormat> {
                let fmt = write.CreateTextFormat(
                    family,
                    None,
                    DWRITE_FONT_WEIGHT(weight),
                    DWRITE_FONT_STYLE_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    size,
                    w!("en-us"),
                )?;
                fmt.SetTextAlignment(align)?;
                fmt.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
                fmt.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
                if trim_ellipsis {
                    let sign = write.CreateEllipsisTrimmingSign(&fmt)?;
                    fmt.SetTrimming(
                        &DWRITE_TRIMMING {
                            granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                            ..Default::default()
                        },
                        &sign,
                    )?;
                }
                Ok(fmt)
            };

            let title_fmt = make_fmt(
                w!("Segoe UI"),
                600,
                11.5,
                DWRITE_TEXT_ALIGNMENT_LEADING,
                false,
            )?;
            let value_fmt = make_fmt(
                w!("Segoe UI"),
                600,
                12.0,
                DWRITE_TEXT_ALIGNMENT_TRAILING,
                false,
            )?;
            let row_fmt = make_fmt(
                w!("Segoe UI"),
                400,
                13.0,
                DWRITE_TEXT_ALIGNMENT_LEADING,
                true,
            )?;
            let icon_fmt = make_fmt(
                w!("Segoe MDL2 Assets"),
                400,
                15.0,
                DWRITE_TEXT_ALIGNMENT_CENTER,
                false,
            )?;
            let check_fmt = make_fmt(
                w!("Segoe MDL2 Assets"),
                400,
                12.0,
                DWRITE_TEXT_ALIGNMENT_CENTER,
                false,
            )?;

            Ok(Self {
                rt,
                brush,
                title_fmt,
                value_fmt,
                row_fmt,
                icon_fmt,
                check_fmt,
            })
        }
    }

    fn paint(&self, state: &PopoutState) {
        let l = &state.layout;
        unsafe {
            self.rt.BeginDraw();
            self.rt.Clear(Some(&rgba(0.078, 0.082, 0.102, 1.0)));

            // Subtle inner hairline border for crisp separation on dark wallpapers and Win10.
            self.brush.SetColor(&rgba(1.0, 1.0, 1.0, 0.10));
            self.rt.DrawRoundedRectangle(
                &D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: 0.5,
                        top: 0.5,
                        right: l.width - 0.5,
                        bottom: l.height - 0.5,
                    },
                    radiusX: 8.0,
                    radiusY: 8.0,
                },
                &self.brush,
                1.0,
                None,
            );

            // Section 1: Volume header
            self.draw_text(
                "Volume",
                &self.title_fmt,
                l.volume_header,
                rgba(1.0, 1.0, 1.0, 0.60),
            );
            if state.volume.is_some() {
                let pct = format!("{}%", (state.level * 100.0).round() as u32);
                let readout = if state.muted { "Muted" } else { pct.as_str() };
                let color = if state.muted {
                    rgba(0.96, 0.54, 0.55, 0.94)
                } else {
                    rgba(1.0, 1.0, 1.0, 0.92)
                };
                self.draw_text(readout, &self.value_fmt, l.volume_header, color);

                // Mute toggle button
                let mute_hover = state.hover == Some(PopoutHit::Mute);
                if state.muted {
                    self.brush.SetColor(&rgba(
                        0.92,
                        0.36,
                        0.38,
                        if mute_hover { 0.30 } else { 0.22 },
                    ));
                    self.rt.FillRoundedRectangle(
                        &D2D1_ROUNDED_RECT {
                            rect: l.mute_btn.d2d(),
                            radiusX: 7.0,
                            radiusY: 7.0,
                        },
                        &self.brush,
                    );
                    self.brush.SetColor(&rgba(0.96, 0.48, 0.50, 0.40));
                    self.rt.DrawRoundedRectangle(
                        &D2D1_ROUNDED_RECT {
                            rect: l.mute_btn.d2d(),
                            radiusX: 7.0,
                            radiusY: 7.0,
                        },
                        &self.brush,
                        1.0,
                        None,
                    );
                } else if mute_hover {
                    self.brush.SetColor(&rgba(1.0, 1.0, 1.0, 0.11));
                    self.rt.FillRoundedRectangle(
                        &D2D1_ROUNDED_RECT {
                            rect: l.mute_btn.d2d(),
                            radiusX: 7.0,
                            radiusY: 7.0,
                        },
                        &self.brush,
                    );
                }

                let glyph = if state.muted {
                    0xE74Fu16
                } else if state.level <= 0.005 {
                    0xE992
                } else if state.level < 0.33 {
                    0xE993
                } else if state.level < 0.66 {
                    0xE994
                } else {
                    0xE995
                };
                let glyph_color = if state.muted {
                    rgba(0.98, 0.60, 0.61, 0.98)
                } else {
                    rgba(1.0, 1.0, 1.0, 0.92)
                };
                self.brush.SetColor(&glyph_color);
                self.rt.DrawText(
                    &[glyph],
                    &self.icon_fmt,
                    &l.mute_btn.d2d(),
                    &self.brush,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    DWRITE_MEASURING_MODE_NATURAL,
                );

                // Volume slider track
                let tr = l.slider_track;
                self.brush.SetColor(&rgba(1.0, 1.0, 1.0, 0.18));
                self.rt.FillRoundedRectangle(
                    &D2D1_ROUNDED_RECT {
                        rect: tr.d2d(),
                        radiusX: 2.0,
                        radiusY: 2.0,
                    },
                    &self.brush,
                );

                let thumb_x = tr.left + (tr.right - tr.left) * state.level.clamp(0.0, 1.0);
                let fill_color = if state.muted {
                    rgba(1.0, 1.0, 1.0, 0.34)
                } else {
                    rgba(0.96, 0.97, 1.0, 0.94)
                };
                if thumb_x > tr.left + 0.5 {
                    self.brush.SetColor(&fill_color);
                    self.rt.FillRoundedRectangle(
                        &D2D1_ROUNDED_RECT {
                            rect: D2D_RECT_F {
                                left: tr.left,
                                top: tr.top,
                                right: thumb_x.max(tr.left + 4.0),
                                bottom: tr.bottom,
                            },
                            radiusX: 2.0,
                            radiusY: 2.0,
                        },
                        &self.brush,
                    );
                }

                // Slider thumb (drawn as rounded rect with radius == half-size)
                let active = state.dragging || state.hover == Some(PopoutHit::Slider);
                let r = if active { 7.5 } else { 6.5 };
                let cy = (tr.top + tr.bottom) * 0.5;
                let thumb_rect = D2D_RECT_F {
                    left: thumb_x - r,
                    top: cy - r,
                    right: thumb_x + r,
                    bottom: cy + r,
                };
                self.brush.SetColor(&rgba(0.04, 0.04, 0.06, 0.55));
                self.rt.FillRoundedRectangle(
                    &D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F {
                            left: thumb_rect.left - 1.0,
                            top: thumb_rect.top,
                            right: thumb_rect.right + 1.0,
                            bottom: thumb_rect.bottom + 1.5,
                        },
                        radiusX: r + 1.0,
                        radiusY: r + 1.0,
                    },
                    &self.brush,
                );
                self.brush.SetColor(&if state.muted {
                    rgba(0.75, 0.77, 0.80, 1.0)
                } else {
                    rgba(0.98, 0.99, 1.0, 1.0)
                });
                self.rt.FillRoundedRectangle(
                    &D2D1_ROUNDED_RECT {
                        rect: thumb_rect,
                        radiusX: r,
                        radiusY: r,
                    },
                    &self.brush,
                );
            } else {
                let row = RectF::new(
                    l.volume_header.left,
                    l.volume_header.bottom + 4.0,
                    l.volume_header.right,
                    l.volume_header.bottom + 4.0 + VOLUME_ROW_H,
                );
                self.draw_text(
                    "Volume unavailable",
                    &self.row_fmt,
                    row,
                    rgba(1.0, 1.0, 1.0, 0.46),
                );
            }

            // Hairline divider
            self.brush.SetColor(&rgba(1.0, 1.0, 1.0, 0.09));
            self.rt.FillRectangle(
                &D2D_RECT_F {
                    left: POPOUT_PAD,
                    top: l.divider_y,
                    right: l.width - POPOUT_PAD,
                    bottom: l.divider_y + 1.0,
                },
                &self.brush,
            );

            // Section 2: Output device picker
            self.draw_text(
                "Output device",
                &self.title_fmt,
                l.output_header,
                rgba(1.0, 1.0, 1.0, 0.60),
            );
            if state.outputs.is_empty() {
                self.draw_text(
                    "Output selection unavailable",
                    &self.row_fmt,
                    l.output_list,
                    rgba(1.0, 1.0, 1.0, 0.46),
                );
            } else {
                for i in 0..l.visible_rows {
                    let idx = state.scroll + i;
                    let Some(item) = state.outputs.get(idx) else {
                        break;
                    };
                    let row = l.output_row(i);
                    let selected = state.selected_id.as_deref() == Some(item.id.as_str());
                    let hovered = state.hover == Some(PopoutHit::Output(idx));

                    if selected {
                        self.brush.SetColor(&rgba(
                            1.0,
                            1.0,
                            1.0,
                            if hovered { 0.15 } else { 0.11 },
                        ));
                        self.rt.FillRoundedRectangle(
                            &D2D1_ROUNDED_RECT {
                                rect: row.d2d(),
                                radiusX: 7.0,
                                radiusY: 7.0,
                            },
                            &self.brush,
                        );
                        self.brush.SetColor(&rgba(1.0, 1.0, 1.0, 0.14));
                        self.rt.DrawRoundedRectangle(
                            &D2D1_ROUNDED_RECT {
                                rect: row.d2d(),
                                radiusX: 7.0,
                                radiusY: 7.0,
                            },
                            &self.brush,
                            1.0,
                            None,
                        );
                    } else if hovered {
                        self.brush.SetColor(&rgba(1.0, 1.0, 1.0, 0.08));
                        self.rt.FillRoundedRectangle(
                            &D2D1_ROUNDED_RECT {
                                rect: row.d2d(),
                                radiusX: 7.0,
                                radiusY: 7.0,
                            },
                            &self.brush,
                        );
                    }

                    let check_rect =
                        RectF::new(row.left + 6.0, row.top, row.left + 26.0, row.bottom);
                    if selected {
                        self.brush.SetColor(&rgba(0.98, 0.99, 1.0, 0.96));
                        self.rt.DrawText(
                            &[0xE73Eu16],
                            &self.check_fmt,
                            &check_rect.d2d(),
                            &self.brush,
                            D2D1_DRAW_TEXT_OPTIONS_CLIP,
                            DWRITE_MEASURING_MODE_NATURAL,
                        );
                    }

                    let text_rect =
                        RectF::new(row.left + 28.0, row.top, row.right - 10.0, row.bottom);
                    let text_color = if selected {
                        rgba(1.0, 1.0, 1.0, 0.96)
                    } else if hovered {
                        rgba(1.0, 1.0, 1.0, 0.90)
                    } else {
                        rgba(1.0, 1.0, 1.0, 0.76)
                    };
                    self.draw_text(&item.name, &self.row_fmt, text_rect, text_color);
                }

                // Subtle scrollbar indicator when there are more devices than visible rows.
                if state.outputs.len() > l.visible_rows {
                    let list_h = l.output_list.bottom - l.output_list.top;
                    let thumb_h =
                        (list_h * l.visible_rows as f32 / state.outputs.len() as f32).max(20.0);
                    let max_scroll = state.outputs.len() - l.visible_rows;
                    let frac = state.scroll as f32 / max_scroll.max(1) as f32;
                    let thumb_top = l.output_list.top + (list_h - thumb_h) * frac;
                    self.brush.SetColor(&rgba(1.0, 1.0, 1.0, 0.24));
                    self.rt.FillRoundedRectangle(
                        &D2D1_ROUNDED_RECT {
                            rect: D2D_RECT_F {
                                left: l.output_list.right - 3.5,
                                top: thumb_top,
                                right: l.output_list.right - 0.5,
                                bottom: thumb_top + thumb_h,
                            },
                            radiusX: 1.5,
                            radiusY: 1.5,
                        },
                        &self.brush,
                    );
                }
            }

            let _ = self.rt.EndDraw(None, None);
        }
    }

    unsafe fn draw_text(
        &self,
        text: &str,
        fmt: &IDWriteTextFormat,
        bounds: RectF,
        color: D2D1_COLOR_F,
    ) {
        let wide: Vec<u16> = text.encode_utf16().collect();
        unsafe {
            self.brush.SetColor(&color);
            self.rt.DrawText(
                &wide,
                fmt,
                &bounds.d2d(),
                &self.brush,
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                DWRITE_MEASURING_MODE_NATURAL,
            );
        }
    }
}

fn rgba(r: f32, g: f32, b: f32, a: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F { r, g, b, a }
}

struct PopoutState {
    layout: PopoutLayout,
    scale: f32,
    volume: Option<IAudioEndpointVolume>,
    level: f32,
    muted: bool,
    policy: Option<Policy>,
    outputs: Vec<OutputItem>,
    selected_id: Option<String>,
    hover: Option<PopoutHit>,
    dragging: bool,
    tracking_leave: bool,
    scroll: usize,
    renderer: PopoutRenderer,
}

impl PopoutState {
    fn apply_volume(&mut self, level: f32) {
        let level = level.clamp(0.0, 1.0);
        if let Some(v) = &self.volume {
            unsafe {
                if v.SetMasterVolumeLevelScalar(level, null()).is_ok() {
                    self.level = level;
                    if self.muted && level > 0.005 && v.SetMute(false, null()).is_ok() {
                        self.muted = false;
                    }
                }
            }
        }
    }

    fn toggle_mute(&mut self) {
        if let Some(v) = &self.volume {
            let next = !self.muted;
            unsafe {
                if v.SetMute(next, null()).is_ok() {
                    self.muted = next;
                }
            }
        }
    }

    fn select_output(&mut self, index: usize) {
        let Some(item) = self.outputs.get(index) else {
            return;
        };
        let Some(policy) = &self.policy else {
            return;
        };
        let wide_id = crate::wide(&item.id);
        let mut ok = true;
        unsafe {
            // Preserve the user's separate communications endpoint.
            for role in [eMultimedia, eConsole] {
                if (policy.vtable().set_default)(policy.as_raw(), PCWSTR(wide_id.as_ptr()), role)
                    .is_err()
                {
                    ok = false;
                }
            }
        }
        if ok {
            self.selected_id = Some(item.id.clone());
            self.refresh_default_volume();
        }
    }

    fn refresh_default_volume(&mut self) {
        let current = default_device().ok();
        if let Some((_, id)) = &current {
            self.selected_id = Some(id.clone());
        }
        let vol = current.and_then(|(d, _)| unsafe {
            let v: IAudioEndpointVolume = d.Activate(CLSCTX_ALL, None).ok()?;
            let level = v.GetMasterVolumeLevelScalar().ok()?;
            let muted = v.GetMute().ok()?.as_bool();
            Some((v, level, muted))
        });
        if let Some((v, level, muted)) = vol {
            self.volume = Some(v);
            self.level = level.clamp(0.0, 1.0);
            self.muted = muted;
        } else {
            self.volume = None;
        }
    }

    fn max_scroll(&self) -> usize {
        self.outputs.len().saturating_sub(self.layout.visible_rows)
    }

    fn dip(&self, lparam: LPARAM) -> (f32, f32) {
        let x = (lparam.0 as i16) as f32 / self.scale;
        let y = ((lparam.0 >> 16) as i16) as f32 / self.scale;
        (x, y)
    }
}

fn load_audio_snapshot() -> (
    Option<IAudioEndpointVolume>,
    f32,
    bool,
    Option<Policy>,
    Vec<OutputItem>,
    Option<String>,
) {
    let current = default_device().ok();
    let selected_id = current.as_ref().map(|(_, id)| id.clone());
    let (volume, level, muted) = current
        .as_ref()
        .and_then(|(d, _)| unsafe {
            let v: IAudioEndpointVolume = d.Activate(CLSCTX_ALL, None).ok()?;
            let level = v.GetMasterVolumeLevelScalar().ok()?.clamp(0.0, 1.0);
            let muted = v.GetMute().ok()?.as_bool();
            Some((Some(v), level, muted))
        })
        .unwrap_or((None, 0.0, false));

    let policy: Option<Policy> = unsafe {
        CoCreateInstance(
            &GUID::from_u128(0x870af99c_171d_4f9e_af0d_e63df40c2bc9),
            None,
            CLSCTX_ALL,
        )
        .ok()
    };
    let mut outputs = Vec::new();
    if policy.is_some() {
        unsafe {
            if let Ok(list) =
                enumerator().and_then(|e| e.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE))
            {
                for i in 0..list.GetCount().unwrap_or(0) {
                    let Ok(device) = list.Item(i) else { continue };
                    let (Ok(id), Ok(name)) = (device.GetId().map(owned_string), label(&device))
                    else {
                        continue;
                    };
                    if id.is_empty() || name.is_empty() {
                        continue;
                    }
                    outputs.push(OutputItem { id, name });
                }
            }
        }
    }
    (volume, level, muted, policy, outputs, selected_id)
}

unsafe extern "system" fn popout_proc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe {
        let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut PopoutState;
        if ptr.is_null() {
            return match msg {
                WM_ERASEBKGND => LRESULT(1),
                WM_DESTROY => {
                    PostQuitMessage(0);
                    LRESULT(0)
                }
                _ => DefWindowProcW(hwnd, msg, w, l),
            };
        }
        let state = &mut *ptr;
        match msg {
            WM_ERASEBKGND => LRESULT(1),
            WM_PAINT => {
                let mut ps = PAINTSTRUCT::default();
                let _ = BeginPaint(hwnd, &mut ps);
                state.renderer.paint(state);
                let _ = EndPaint(hwnd, &ps);
                LRESULT(0)
            }
            WM_MOUSEMOVE => {
                if !state.tracking_leave {
                    let mut tme = TRACKMOUSEEVENT {
                        cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE,
                        hwndTrack: hwnd,
                        dwHoverTime: 0,
                    };
                    if TrackMouseEvent(&mut tme).is_ok() {
                        state.tracking_leave = true;
                    }
                }
                let (x, y) = state.dip(l);
                if state.dragging {
                    let val = state.layout.slider_value(x);
                    state.apply_volume(val);
                    let _ = InvalidateRect(Some(hwnd), None, false);
                } else {
                    let next = state
                        .layout
                        .hit_test(x, y, state.volume.is_some(), state.scroll);
                    if next != state.hover {
                        state.hover = next;
                        let _ = InvalidateRect(Some(hwnd), None, false);
                    }
                }
                LRESULT(0)
            }
            WM_MOUSELEAVE => {
                state.tracking_leave = false;
                if !state.dragging && state.hover.take().is_some() {
                    let _ = InvalidateRect(Some(hwnd), None, false);
                }
                LRESULT(0)
            }
            WM_LBUTTONDOWN => {
                let (x, y) = state.dip(l);
                match state
                    .layout
                    .hit_test(x, y, state.volume.is_some(), state.scroll)
                {
                    Some(PopoutHit::Mute) => {
                        state.toggle_mute();
                        let _ = InvalidateRect(Some(hwnd), None, false);
                    }
                    Some(PopoutHit::Slider) => {
                        state.dragging = true;
                        let _ = SetCapture(hwnd);
                        let val = state.layout.slider_value(x);
                        state.apply_volume(val);
                        let _ = InvalidateRect(Some(hwnd), None, false);
                    }
                    Some(PopoutHit::Output(idx)) => {
                        state.select_output(idx);
                        let _ = InvalidateRect(Some(hwnd), None, false);
                    }
                    None => {}
                }
                LRESULT(0)
            }
            WM_LBUTTONUP => {
                if state.dragging {
                    state.dragging = false;
                    let _ = ReleaseCapture();
                    let (x, y) = state.dip(l);
                    let val = state.layout.slider_value(x);
                    state.apply_volume(val);
                    state.hover = state
                        .layout
                        .hit_test(x, y, state.volume.is_some(), state.scroll);
                    let _ = InvalidateRect(Some(hwnd), None, false);
                }
                LRESULT(0)
            }
            WM_CAPTURECHANGED => {
                if state.dragging {
                    state.dragging = false;
                    let _ = InvalidateRect(Some(hwnd), None, false);
                }
                LRESULT(0)
            }
            WM_MOUSEWHEEL => {
                let delta = (w.0 >> 16) as i16;
                let max_scroll = state.max_scroll();
                let mut pt = POINT {
                    x: l.0 as i16 as i32,
                    y: (l.0 >> 16) as i16 as i32,
                };
                let _ = ScreenToClient(hwnd, &mut pt);
                let over_list = max_scroll > 0
                    && state
                        .layout
                        .output_list
                        .contains(pt.x as f32 / state.scale, pt.y as f32 / state.scale);
                if over_list {
                    let next = if delta > 0 {
                        state.scroll.saturating_sub(1)
                    } else {
                        (state.scroll + 1).min(max_scroll)
                    };
                    if next != state.scroll {
                        state.scroll = next;
                        let _ = InvalidateRect(Some(hwnd), None, false);
                    }
                } else if state.volume.is_some() {
                    let step = if delta > 0 { 0.05 } else { -0.05 };
                    state.apply_volume(state.level + step);
                    let _ = InvalidateRect(Some(hwnd), None, false);
                }
                LRESULT(0)
            }
            WM_KEYDOWN => {
                match w.0 as u32 {
                    27 => {
                        let _ = DestroyWindow(hwnd);
                    }
                    37 => {
                        state.apply_volume(state.level - 0.05);
                        let _ = InvalidateRect(Some(hwnd), None, false);
                    }
                    39 => {
                        state.apply_volume(state.level + 0.05);
                        let _ = InvalidateRect(Some(hwnd), None, false);
                    }
                    77 => {
                        state.toggle_mute();
                        let _ = InvalidateRect(Some(hwnd), None, false);
                    }
                    _ => {}
                }
                LRESULT(0)
            }
            WM_ACTIVATE if (w.0 & 0xFFFF) as u32 == WA_INACTIVE => {
                if state.dragging {
                    state.dragging = false;
                    let _ = ReleaseCapture();
                }
                let _ = DestroyWindow(hwnd);
                LRESULT(0)
            }
            WM_DESTROY => {
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                PostQuitMessage(0);
                LRESULT(0)
            }
            _ => DefWindowProcW(hwnd, msg, w, l),
        }
    }
}

/// Public snapshot of a single active render endpoint for inline island audio controls.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AudioOutput {
    pub id: String,
    pub name: String,
}

/// Public snapshot of current default volume, mute state, and selectable render devices.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AudioState {
    pub volume_available: bool,
    pub level: f32,
    pub muted: bool,
    pub outputs: Vec<AudioOutput>,
    pub selected_id: Option<String>,
}

/// Stateful UI-thread controller for inline native volume, mute, and output device switching.
#[derive(Default)]
pub struct AudioController {
    volume: Option<IAudioEndpointVolume>,
    policy: Option<Policy>,
    state: AudioState,
    last_refresh: Option<Instant>,
}

impl AudioController {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn state(&self) -> &AudioState {
        &self.state
    }

    pub fn refresh(&mut self) -> bool {
        let (volume, level, muted, policy, outputs, selected_id) = load_audio_snapshot();
        self.volume = volume;
        self.policy = policy;
        self.last_refresh = Some(Instant::now());
        let next = AudioState {
            volume_available: self.volume.is_some(),
            level,
            muted,
            outputs: outputs
                .into_iter()
                .map(|o| AudioOutput {
                    id: o.id,
                    name: o.name,
                })
                .collect(),
            selected_id,
        };
        let changed = next != self.state;
        self.state = next;
        changed
    }

    pub fn poll(&mut self) -> bool {
        let now = Instant::now();
        if self
            .last_refresh
            .is_some_and(|t| now.duration_since(t) < Duration::from_millis(500))
        {
            return false;
        }
        self.refresh()
    }

    pub fn set_volume(&mut self, level: f32) -> bool {
        let level = level.clamp(0.0, 1.0);
        if self.volume.is_none() {
            self.refresh();
        }
        let Some(v) = &self.volume else {
            return false;
        };
        unsafe {
            if v.SetMasterVolumeLevelScalar(level, null()).is_ok() {
                let mut changed = (self.state.level - level).abs() > 0.0005;
                self.state.level = level;
                if self.state.muted && level > 0.005 && v.SetMute(false, null()).is_ok() {
                    self.state.muted = false;
                    changed = true;
                }
                return changed;
            }
        }
        false
    }

    pub fn toggle_mute(&mut self) -> bool {
        if self.volume.is_none() {
            self.refresh();
        }
        let Some(v) = &self.volume else {
            return false;
        };
        let next = !self.state.muted;
        unsafe {
            if v.SetMute(next, null()).is_ok() {
                self.state.muted = next;
                return true;
            }
        }
        false
    }

    pub fn select_output(&mut self, index: usize) -> bool {
        let Some(id) = self.state.outputs.get(index).map(|o| o.id.clone()) else {
            return false;
        };
        let Some(policy) = &self.policy else {
            return false;
        };
        let wide_id = crate::wide(&id);
        let mut ok = true;
        unsafe {
            // Preserve the user's separate communications endpoint.
            for role in [eMultimedia, eConsole] {
                if (policy.vtable().set_default)(policy.as_raw(), PCWSTR(wide_id.as_ptr()), role)
                    .is_err()
                {
                    ok = false;
                }
            }
        }
        if ok {
            self.refresh();
            true
        } else {
            false
        }
    }
}

/// Synchronous dark audio popout. Only explicit user interaction changes system audio.
pub fn show_menu() {
    let _ = show_popout();
}

fn show_popout() -> Result<()> {
    unsafe {
        let mut cursor = POINT::default();
        GetCursorPos(&mut cursor)?;
        let mut info = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        GetMonitorInfoW(
            MonitorFromPoint(cursor, MONITOR_DEFAULTTONEAREST),
            &mut info,
        )
        .ok()?;

        let (volume, level, muted, policy, outputs, selected_id) = load_audio_snapshot();
        let layout = PopoutLayout::compute(outputs.len());

        let instance = GetModuleHandleW(None)?.into();
        let _ = RegisterClassW(&WNDCLASSW {
            hInstance: instance,
            lpszClassName: POPOUT_CLASS,
            lpfnWndProc: Some(popout_proc),
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            ..Default::default()
        });

        let hwnd = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
            POPOUT_CLASS,
            w!("Audio"),
            WS_POPUP | WS_CLIPCHILDREN,
            cursor.x,
            cursor.y,
            layout.width.ceil() as i32,
            layout.height.ceil() as i32,
            None,
            None,
            Some(instance),
            None,
        )?;

        let dpi = GetDpiForWindow(hwnd).max(96) as f32;
        let scale = dpi / 96.0;
        let px_w = (layout.width * scale).ceil() as i32;
        let px_h = (layout.height * scale).ceil() as i32;
        let margin = (10.0 * scale).round() as i32;
        let offset = (12.0 * scale).round() as i32;
        let work = (
            info.rcWork.left,
            info.rcWork.top,
            info.rcWork.right,
            info.rcWork.bottom,
        );
        let (x, y) = place_popout((cursor.x, cursor.y), (px_w, px_h), work, margin, offset);
        let _ = SetWindowPos(hwnd, Some(HWND_TOPMOST), x, y, px_w, px_h, SWP_NOACTIVATE);

        let dark: i32 = 1;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            (&raw const dark).cast(),
            std::mem::size_of::<i32>() as u32,
        );
        let corner = DWMWCP_ROUND;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            (&raw const corner).cast(),
            std::mem::size_of::<DWM_WINDOW_CORNER_PREFERENCE>() as u32,
        );
        let border = COLORREF(0x00423838);
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_BORDER_COLOR,
            (&raw const border).cast(),
            std::mem::size_of::<COLORREF>() as u32,
        );

        let renderer = match PopoutRenderer::new(hwnd, px_w as u32, px_h as u32, dpi) {
            Ok(r) => r,
            Err(err) => {
                let _ = DestroyWindow(hwnd);
                return Err(err);
            }
        };

        let mut state = PopoutState {
            layout,
            scale,
            volume,
            level,
            muted,
            policy,
            outputs,
            selected_id,
            hover: None,
            dragging: false,
            tracking_leave: false,
            scroll: 0,
            renderer,
        };
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, (&raw mut state) as isize);
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = SetForegroundWindow(hwnd);
        let _ = InvalidateRect(Some(hwnd), None, false);

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        if IsWindow(Some(hwnd)).as_bool() {
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
            let _ = DestroyWindow(hwnd);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "requires a live Windows render endpoint"]
    fn live_read_only() {
        let (device, id) = default_device().unwrap();
        assert!(!id.is_empty() && !label(&device).unwrap().is_empty());
        let volume: IAudioEndpointVolume = unsafe { device.Activate(CLSCTX_ALL, None).unwrap() };
        assert!((0.0..=1.0).contains(&unsafe { volume.GetMasterVolumeLevelScalar().unwrap() }));
        let _ = crate::privacy::read();
        let mut analyzer = Analyzer::new();
        analyzer.update(true, 1.);
        std::thread::sleep(Duration::from_millis(60));
        let levels = analyzer.update(true, 1.);
        assert!(analyzer.stream.is_some());
        assert!(levels.iter().all(|x| (0.0..=1.0).contains(x)));
        assert_eq!(analyzer.update(false, 1.), [0.; 4]);
        assert!(analyzer.stream.is_none());
    }

    #[test]
    fn four_tones_and_gain() {
        for (bar, hz) in [125., 500., 2000., 8000.].into_iter().enumerate() {
            let wave = std::array::from_fn(|i| 0.25 * (TAU * i as f32 * hz / 48000.).sin());
            let bars = spectrum(&wave, 0, 48000, 1.);
            assert!(bars[bar] > 0.4 && bars[bar] < 0.65, "{bars:?}");
            assert!(bars.iter().enumerate().all(|(i, &v)| i == bar || v < 0.05));
            assert!(spectrum(&wave, 0, 48000, 2.)[bar] > bars[bar]);
        }
        assert_eq!(spectrum(&[0.; N], 0, 44100, 4.), [0.; 4]);
    }

    #[test]
    fn pause_clears_levels_and_retry_timer() {
        let mut analyzer = Analyzer {
            levels: [1.; 4],
            check: Some(Instant::now()),
            ..Analyzer::new()
        };
        assert_eq!(analyzer.update(false, 1.), [0.; 4]);
        assert!(analyzer.check.is_none());
    }

    #[test]
    fn pcm_downmix() {
        let f = Format {
            rate: 48000,
            channels: 2,
            bytes: 3,
            float: false,
        };
        assert_eq!(f.mono(&[0, 0, 128, 0, 0, 0]), -0.5);
    }

    #[test]
    fn popout_anchors_below_top_cursor_and_above_bottom_cursor_and_clamps() {
        let work = (0, 0, 1920, 1040);
        // Island click near top center opens below cursor.
        let (x, y) = place_popout((960, 48), (304, 260), work, 10, 12);
        assert_eq!(x, 960 - 152);
        assert_eq!(y, 60);

        // Player click near bottom right opens above cursor and clamps inside right margin.
        let (x, y) = place_popout((1890, 1010), (304, 260), work, 10, 12);
        assert_eq!(x, 1920 - 10 - 304);
        assert_eq!(y, 1010 - 260 - 12);

        // Extreme top-left corner clamps cleanly within margin.
        let (x, y) = place_popout((4, 4), (304, 260), work, 10, 12);
        assert_eq!(x, 10);
        assert_eq!(y, 16);

        // Negative-origin secondary monitor clamps inside its own work area.
        let (x, y) = place_popout((-1900, 1000), (304, 260), (-1920, 0, 0, 1040), 10, 12);
        assert_eq!(x, -1910);
        assert_eq!(y, 1000 - 260 - 12);
    }

    #[test]
    fn popout_layout_hits_controls_and_maps_slider_range() {
        let layout = PopoutLayout::compute(9);
        assert_eq!(layout.visible_rows, MAX_VISIBLE_OUTPUTS);
        assert_eq!(
            layout.hit_test(
                (layout.mute_btn.left + layout.mute_btn.right) * 0.5,
                (layout.mute_btn.top + layout.mute_btn.bottom) * 0.5,
                true,
                0,
            ),
            Some(PopoutHit::Mute)
        );
        assert_eq!(
            layout.hit_test(
                (layout.slider_track.left + layout.slider_track.right) * 0.5,
                (layout.slider_track.top + layout.slider_track.bottom) * 0.5,
                true,
                0,
            ),
            Some(PopoutHit::Slider)
        );
        assert_eq!(layout.slider_value(layout.slider_track.left - 20.0), 0.0);
        assert_eq!(layout.slider_value(layout.slider_track.right + 20.0), 1.0);
        let mid = (layout.slider_track.left + layout.slider_track.right) * 0.5;
        assert!((layout.slider_value(mid) - 0.5).abs() < 1e-4);

        let row0 = layout.output_row(0);
        assert_eq!(
            layout.hit_test(
                (row0.left + row0.right) * 0.5,
                (row0.top + row0.bottom) * 0.5,
                true,
                2,
            ),
            Some(PopoutHit::Output(2))
        );
        // Unavailable volume disables mute/slider hit targets.
        assert_eq!(
            layout.hit_test(
                (layout.mute_btn.left + layout.mute_btn.right) * 0.5,
                (layout.mute_btn.top + layout.mute_btn.bottom) * 0.5,
                false,
                0,
            ),
            None
        );
    }
}
