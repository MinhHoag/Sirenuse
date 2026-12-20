//! Read-only privacy indicators. No capture clients or camera handles.
use windows::Win32::{
    Media::Audio::{
        AudioSessionStateActive, DEVICE_STATE_ACTIVE, Endpoints::IAudioEndpointVolume,
        IAudioSessionManager2, IMMDevice, eCapture,
    },
    System::{Com::CLSCTX_ALL, Registry::*},
};
use windows::core::{PCWSTR, PWSTR, w};

/// An active unmuted input takes priority over other muted inputs.
pub fn read() -> (Option<bool>, bool) {
    (microphone(), camera())
}

fn microphone() -> Option<bool> {
    unsafe {
        let devices = crate::audio::enumerator()
            .ok()?
            .EnumAudioEndpoints(eCapture, DEVICE_STATE_ACTIVE)
            .ok()?;
        (0..devices.GetCount().ok()?)
            .filter_map(|i| input(&devices.Item(i).ok()?))
            .max()
    }
}

fn input(device: &IMMDevice) -> Option<bool> {
    unsafe {
        let manager: IAudioSessionManager2 = device.Activate(CLSCTX_ALL, None).ok()?;
        let sessions = manager.GetSessionEnumerator().ok()?;
        if !(0..sessions.GetCount().ok()?).any(|i| {
            sessions.GetSession(i).and_then(|s| s.GetState()).ok() == Some(AudioSessionStateActive)
        }) {
            return None;
        }
        let volume: IAudioEndpointVolume = device.Activate(CLSCTX_ALL, None).ok()?;
        Some(!volume.GetMute().ok()?.as_bool())
    }
}

fn camera() -> bool {
    let root =
        r"Software\Microsoft\Windows\CurrentVersion\CapabilityAccessManager\ConsentStore\webcam";
    [root, &format!(r"{root}\NonPackaged")]
        .into_iter()
        .any(|path| {
            let mut key = HKEY::default();
            unsafe {
                if RegOpenKeyExW(
                    HKEY_CURRENT_USER,
                    PCWSTR(crate::wide(path).as_ptr()),
                    None,
                    KEY_READ,
                    &mut key,
                )
                .is_err()
                {
                    return false;
                }
                let mut name = [0u16; 256];
                let mut active = false;
                for i in 0.. {
                    let mut len = name.len() as u32;
                    if RegEnumKeyExW(
                        key,
                        i,
                        Some(PWSTR(name.as_mut_ptr())),
                        &mut len,
                        None,
                        None,
                        None,
                        None,
                    )
                    .is_err()
                    {
                        break;
                    }
                    let app = PCWSTR(name.as_ptr());
                    let time = |field: PCWSTR| {
                        let mut value = 0u64;
                        let mut size = size_of::<u64>() as u32;
                        RegGetValueW(
                            key,
                            app,
                            field,
                            RRF_RT_REG_QWORD,
                            None,
                            Some((&raw mut value).cast()),
                            Some(&mut size),
                        )
                        .ok()
                        .ok()?;
                        Some(value)
                    };
                    if in_use(time(w!("LastUsedTimeStart")), time(w!("LastUsedTimeStop"))) {
                        active = true;
                        break;
                    }
                }
                let _ = RegCloseKey(key);
                active
            }
        })
}

fn in_use(start: Option<u64>, stop: Option<u64>) -> bool {
    start.is_some_and(|t| t > 0) && stop == Some(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requires_open_usage_interval() {
        assert!(in_use(Some(42), Some(0)));
        assert!(!in_use(Some(42), Some(43)));
        assert!(!in_use(Some(42), None));
        assert!(!in_use(Some(0), Some(0)));
    }
}
