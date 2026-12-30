//! The power mode of Windows (the one of Settings > System > Power): Economia, Equilibrado and
//! Desempenho. Windows 11 has functions for it in powrprof.h (SDK 26100), asked for by name so
//! that an older Windows only loses the button and kraken still starts. They answer for the
//! power source in use now, plugged in (AC) or on the battery (DC).
//! Windows tells when the mode changes, through `PowerRegisterForEffectivePowerModeNotifications`
//! (windows-rs has it), and that is registered only while the panel is open.

use std::ffi::c_void;

use kraken_core::win::WideStr;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows::Win32::System::Power::{
    EFFECTIVE_POWER_MODE, EFFECTIVE_POWER_MODE_V2, GetSystemPowerStatus,
    PowerRegisterForEffectivePowerModeNotifications,
    PowerUnregisterFromEffectivePowerModeNotifications, SYSTEM_POWER_STATUS,
};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;
use windows::core::{GUID, PCSTR};

use crate::WM_POWER;

pub const MODES: [&str; 3] = ["Economia", "Equilibrado", "Desempenho"];

/// GUID_POWER_MODE_BEST_EFFICIENCY, GUID_POWER_MODE_NONE (the default, balanced) and
/// GUID_POWER_MODE_BEST_PERFORMANCE, from winnt.h.
const GUIDS: [GUID; 3] = [
    GUID::from_u128(0x961cc777_2547_4f9d_8174_7d86181b8a7a),
    GUID::zeroed(),
    GUID::from_u128(0xded574b5_45a0_4f42_8737_46345c09c238),
];
/// GUID_POWER_MODE_PERFORMANCE, deprecated: counts as Desempenho.
const OLD_PERFORMANCE: GUID = GUID::from_u128(0x3af9b8d9_7c97_431d_ad78_34a8bfea439f);

type Get = unsafe extern "system" fn(*mut GUID) -> u32;
type Set = unsafe extern "system" fn(*const GUID) -> u32;

fn plugged() -> bool {
    let mut s = SYSTEM_POWER_STATUS::default();
    unsafe { GetSystemPowerStatus(&mut s).is_ok() && s.ACLineStatus == 1 }
}

fn function(name: &str) -> Option<*const c_void> {
    let lib = unsafe { LoadLibraryW(WideStr::new("powrprof.dll").pcwstr()) }.ok()?;
    let c = std::ffi::CString::new(name).ok()?;
    unsafe { GetProcAddress(lib, PCSTR(c.as_ptr() as *const u8)) }.map(|f| f as *const c_void)
}

/// Index in [`MODES`] of what the person chose for the power source in use now.
pub fn read() -> Option<usize> {
    let name = if plugged() {
        "PowerGetUserConfiguredACPowerMode"
    } else {
        "PowerGetUserConfiguredDCPowerMode"
    };
    let get: Get = unsafe { std::mem::transmute(function(name)?) };
    let mut g = GUID::zeroed();
    if unsafe { get(&mut g) } != 0 {
        return None;
    }
    if g == OLD_PERFORMANCE {
        return Some(2);
    }
    GUIDS.iter().position(|m| *m == g)
}

/// Changes it at once; false when Windows does not have the function or refused.
pub fn set(mode: usize) -> bool {
    let name = if plugged() {
        "PowerSetUserConfiguredACPowerMode"
    } else {
        "PowerSetUserConfiguredDCPowerMode"
    };
    let (Some(f), Some(g)) = (function(name), GUIDS.get(mode)) else {
        return false;
    };
    let set: Set = unsafe { std::mem::transmute(f) };
    unsafe { set(g) == 0 }
}

static TARGET: std::sync::atomic::AtomicIsize = std::sync::atomic::AtomicIsize::new(0);

unsafe extern "system" fn changed(_: EFFECTIVE_POWER_MODE, _: *const c_void) {
    let h = TARGET.load(std::sync::atomic::Ordering::SeqCst);
    if h != 0 {
        unsafe {
            let _ = PostMessageW(Some(HWND(h as *mut _)), WM_POWER, WPARAM(0), LPARAM(0));
        }
    }
}

/// Windows tells the window when the mode changes, while this lives.
pub struct Watch(*mut c_void);

impl Watch {
    pub fn new(notify: HWND) -> Option<Self> {
        TARGET.store(notify.0 as isize, std::sync::atomic::Ordering::SeqCst);
        let mut handle = std::ptr::null_mut();
        unsafe {
            PowerRegisterForEffectivePowerModeNotifications(
                EFFECTIVE_POWER_MODE_V2,
                Some(changed),
                None,
                &mut handle,
            )
            .ok()?;
        }
        Some(Watch(handle))
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        unsafe {
            let _ = PowerUnregisterFromEffectivePowerModeNotifications(self.0);
        }
        TARGET.store(0, std::sync::atomic::Ordering::SeqCst);
    }
}
