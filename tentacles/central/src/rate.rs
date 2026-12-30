//! How many times a second a screen draws (60, 144 Hz...). Only the rates that Windows lists for
//! the size in use are offered, and each one is tried without applying before it is applied.

use kraken_core::win::{WideStr, from_wide};
use windows::Win32::Graphics::Gdi::{
    CDS_TEST, CDS_UPDATEREGISTRY, ChangeDisplaySettingsExW, DEVMODEW, DISP_CHANGE_SUCCESSFUL,
    DM_DISPLAYFREQUENCY, DM_PELSHEIGHT, DM_PELSWIDTH, ENUM_CURRENT_SETTINGS,
    ENUM_DISPLAY_SETTINGS_MODE, EnumDisplaySettingsW, GetMonitorInfoW, HMONITOR, MONITORINFO,
    MONITORINFOEXW,
};

/// The name that Windows gives to the screen: `\\.\DISPLAY1`.
pub fn device_of(monitor: HMONITOR) -> String {
    let mut info = MONITORINFOEXW::default();
    info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
    unsafe {
        let _ = GetMonitorInfoW(monitor, &mut info as *mut _ as *mut MONITORINFO);
    }
    from_wide(&info.szDevice)
}

fn mode(device: &str, which: ENUM_DISPLAY_SETTINGS_MODE) -> Option<DEVMODEW> {
    let mut d = DEVMODEW {
        dmSize: size_of::<DEVMODEW>() as u16,
        ..Default::default()
    };
    unsafe { EnumDisplaySettingsW(WideStr::new(device).pcwstr(), which, &mut d) }
        .as_bool()
        .then_some(d)
}

/// The rate in use.
pub fn now(device: &str) -> Option<u32> {
    mode(device, ENUM_CURRENT_SETTINGS)
        .map(|d| d.dmDisplayFrequency)
        .filter(|hz| *hz > 1)
}

/// The rates for the size in use, the highest first.
pub fn list(device: &str) -> Vec<u32> {
    let Some(now) = mode(device, ENUM_CURRENT_SETTINGS) else {
        return Vec::new();
    };
    let mut all = Vec::new();
    for i in 0.. {
        let Some(d) = mode(device, ENUM_DISPLAY_SETTINGS_MODE(i)) else {
            break;
        };
        if (d.dmPelsWidth, d.dmPelsHeight, d.dmBitsPerPel)
            == (now.dmPelsWidth, now.dmPelsHeight, now.dmBitsPerPel)
        {
            all.push(d.dmDisplayFrequency);
        }
    }
    tidy(all, now.dmDisplayFrequency)
}

/// Windows lists 59 and 60, or 143 and 144, for the same thing: of two neighbours one is kept,
/// the one in use if it is one of them.
fn tidy(mut all: Vec<u32>, now: u32) -> Vec<u32> {
    all.retain(|hz| *hz > 1);
    all.sort_unstable_by(|a, b| b.cmp(a));
    all.dedup();
    let mut out: Vec<u32> = Vec::new();
    for hz in all {
        match out.last_mut() {
            Some(last) if *last - hz <= 1 => {
                if hz == now {
                    *last = hz;
                }
            }
            _ => out.push(hz),
        }
    }
    out
}

/// Changes the rate and keeps it for the next time. False when Windows refuses.
pub fn set(device: &str, hz: u32) -> bool {
    let Some(mut d) = mode(device, ENUM_CURRENT_SETTINGS) else {
        return false;
    };
    d.dmDisplayFrequency = hz;
    d.dmFields = DM_PELSWIDTH | DM_PELSHEIGHT | DM_DISPLAYFREQUENCY;
    let name = WideStr::new(device);
    [CDS_TEST, CDS_UPDATEREGISTRY].into_iter().all(|how| {
        let got = unsafe { ChangeDisplaySettingsExW(name.pcwstr(), Some(&d), None, how, None) };
        got == DISP_CHANGE_SUCCESSFUL
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn neighbours_are_one_and_the_one_in_use_stays() {
        assert_eq!(tidy(vec![59, 60, 60, 120, 143, 144], 144), [144, 120, 60]);
        assert_eq!(tidy(vec![59, 60, 143, 144], 143), [143, 60]);
        assert_eq!(tidy(vec![0, 1, 60], 60), [60]);
    }
}
