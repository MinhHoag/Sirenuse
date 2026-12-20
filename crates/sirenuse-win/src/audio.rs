//! UI-thread WASAPI render loopback and native output controls.
use std::{
    f32::consts::TAU,
    ptr::null,
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Devices::FunctionDiscovery::PKEY_Device_FriendlyName,
        Foundation::{LPARAM, POINT, WPARAM},
        Media::{
            Audio::{Endpoints::IAudioEndpointVolume, *},
            KernelStreaming::*,
            Multimedia::*,
        },
        System::Com::{
            StructuredStorage::{PropVariantClear, PropVariantToStringAlloc},
            *,
        },
        UI::WindowsAndMessaging::*,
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
        Ok(owned_string(name?).replace('&', "&&"))
    }
}

/// Synchronous popup. Only an explicit selection can change system audio.
pub fn show_menu() {
    unsafe {
        let Ok(menu) = CreatePopupMenu() else { return };
        let _ = choose(menu);
        let _ = DestroyMenu(menu);
    }
}

fn choose(menu: HMENU) -> Result<()> {
    unsafe {
        let mut point = POINT::default();
        GetCursorPos(&mut point)?;
        let add = |id, text: &str, flags| {
            AppendMenuW(
                menu,
                MF_STRING | flags,
                id,
                PCWSTR(crate::wide(text).as_ptr()),
            )
        };
        let current = default_device().ok();
        let volume = current.as_ref().and_then(|(d, _)| {
            let v: IAudioEndpointVolume = d.Activate(CLSCTX_ALL, None).ok()?;
            let level = v.GetMasterVolumeLevelScalar().ok()?;
            let muted = v.GetMute().ok()?.as_bool();
            Some((v, level, muted))
        });
        if let Some((_, level, muted)) = &volume {
            add(0, &format!("Volume  {:.0}%", level * 100.), MF_GRAYED)?;
            add(1, "Volume +5%", MF_ENABLED)?;
            add(2, "Volume -5%", MF_ENABLED)?;
            add(3, if *muted { "Unmute" } else { "Mute" }, MF_ENABLED)?;
        } else {
            add(0, "Volume unavailable", MF_GRAYED)?;
        }
        AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null())?;
        let policy: Result<Policy> = CoCreateInstance(
            &GUID::from_u128(0x870af99c_171d_4f9e_af0d_e63df40c2bc9),
            None,
            CLSCTX_ALL,
        );
        let mut outputs = Vec::new();
        if policy.is_ok() {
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
                    let selected = current.as_ref().is_some_and(|(_, default)| default == &id);
                    add(
                        10 + outputs.len(),
                        &name,
                        if selected { MF_CHECKED } else { MF_ENABLED },
                    )?;
                    outputs.push(id);
                }
            }
        }
        if outputs.is_empty() {
            add(0, "Output selection unavailable", MF_GRAYED)?;
        }
        // Use a local owner even when the island has WS_EX_NOACTIVATE.
        let owner = CreateWindowExW(
            WS_EX_TOOLWINDOW,
            w!("STATIC"),
            None,
            WS_POPUP,
            0,
            0,
            0,
            0,
            None,
            None,
            None,
            None,
        )?;
        let _ = SetForegroundWindow(owner);
        let flags = TPM_NONOTIFY | TPM_RETURNCMD | TPM_RIGHTBUTTON;
        let choice = TrackPopupMenuEx(menu, flags.0, point.x, point.y, owner, None).0;
        let _ = PostMessageW(Some(owner), WM_NULL, WPARAM(0), LPARAM(0));
        let _ = DestroyWindow(owner);
        match (choice, volume) {
            (1 | 2, Some((v, _, _))) => {
                let delta = if choice == 1 { 0.05 } else { -0.05 };
                v.SetMasterVolumeLevelScalar(
                    (v.GetMasterVolumeLevelScalar()? + delta).clamp(0., 1.),
                    null(),
                )?;
            }
            (3, Some((v, _, muted))) => v.SetMute(!muted, null())?,
            (n, _) if n >= 10 => {
                if let Some(id) = outputs.get((n - 10) as usize) {
                    let policy = policy?;
                    let id = crate::wide(id);
                    // Preserve the user's separate communications endpoint.
                    for role in [eMultimedia, eConsole] {
                        (policy.vtable().set_default)(policy.as_raw(), PCWSTR(id.as_ptr()), role)
                            .ok()?;
                    }
                }
            }
            _ => {}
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
}
