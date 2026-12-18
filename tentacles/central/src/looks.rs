//! The two looks of the screen that Windows keeps in the registry: dark mode and night light.

use kraken_core::win::WideStr;
use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_SET_VALUE, REG_BINARY, REG_DWORD, RRF_RT_REG_BINARY,
    RRF_RT_REG_DWORD, RegCloseKey, RegGetValueW, RegOpenKeyExW, RegSetValueExW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    HWND_BROADCAST, SMTO_ABORTIFHUNG, SendMessageTimeoutW, WM_SETTINGCHANGE,
};

const THEME: &str = r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize";
const NIGHT: &str = r"Software\Microsoft\Windows\CurrentVersion\CloudStore\Store\DefaultAccount\Current\default$windows.data.bluelightreduction.bluelightreductionstate\windows.data.bluelightreduction.bluelightreductionstate";

fn read_dword(path: &str, name: &str) -> Option<u32> {
    let (mut v, mut size) = (0u32, 4u32);
    unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            WideStr::new(path).pcwstr(),
            WideStr::new(name).pcwstr(),
            RRF_RT_REG_DWORD,
            None,
            Some(&mut v as *mut _ as *mut _),
            Some(&mut size),
        )
    }
    .is_ok()
    .then_some(v)
}

fn write(
    path: &str,
    name: &str,
    kind: windows::Win32::System::Registry::REG_VALUE_TYPE,
    data: &[u8],
) -> bool {
    unsafe {
        let mut key = HKEY::default();
        if RegOpenKeyExW(
            HKEY_CURRENT_USER,
            WideStr::new(path).pcwstr(),
            None,
            KEY_SET_VALUE,
            &mut key,
        )
        .is_err()
        {
            return false;
        }
        let ok = RegSetValueExW(key, WideStr::new(name).pcwstr(), None, kind, Some(data)).is_ok();
        let _ = RegCloseKey(key);
        ok
    }
}

/// Windows and the apps are dark.
pub fn dark() -> Option<bool> {
    read_dword(THEME, "AppsUseLightTheme").map(|v| v == 0)
}

/// Changes the apps and the system together, as the setting of Windows does, and tells the
/// windows that are open so that they change at once.
pub fn set_dark(dark: bool) -> bool {
    let v = (!dark as u32).to_le_bytes();
    let ok = write(THEME, "AppsUseLightTheme", REG_DWORD, &v)
        && write(THEME, "SystemUsesLightTheme", REG_DWORD, &v);
    let what = WideStr::new("ImmersiveColorSet");
    unsafe {
        let _ = SendMessageTimeoutW(
            HWND_BROADCAST,
            WM_SETTINGCHANGE,
            WPARAM(0),
            LPARAM(what.pcwstr().0 as isize),
            SMTO_ABORTIFHUNG,
            200,
            None,
        );
    }
    ok
}

fn night_blob() -> Option<Vec<u8>> {
    let mut size = 0u32;
    unsafe {
        let (path, name) = (WideStr::new(NIGHT), WideStr::new("Data"));
        RegGetValueW(
            HKEY_CURRENT_USER,
            path.pcwstr(),
            name.pcwstr(),
            RRF_RT_REG_BINARY,
            None,
            None,
            Some(&mut size),
        )
        .ok()
        .ok()?;
        let mut data = vec![0u8; size as usize];
        RegGetValueW(
            HKEY_CURRENT_USER,
            path.pcwstr(),
            name.pcwstr(),
            RRF_RT_REG_BINARY,
            None,
            Some(data.as_mut_ptr() as *mut _),
            Some(&mut size),
        )
        .ok()
        .ok()?;
        data.truncate(size as usize);
        Some(data)
    }
}

/// Without a function for it in Windows: the state is a small block in the registry, and the
/// settings of Windows change it by adding or taking two bytes and changing one. The two shapes
/// are told apart by the size (43 on, 41 off) and the byte 18 (0x15 / 0x13). Anything else is
/// left alone: the button then does not appear.
pub fn night() -> Option<bool> {
    state_of(&night_blob()?)
}

fn state_of(d: &[u8]) -> Option<bool> {
    match (d.len(), d.get(18)) {
        (43, Some(0x15)) => Some(true),
        (41, Some(0x13)) => Some(false),
        _ => None,
    }
}

/// The block with the state changed, or `None` if it is not one of the two known shapes.
fn toggled(d: &[u8], on: bool) -> Option<Vec<u8>> {
    match (state_of(d)?, on) {
        (false, true) => {
            let mut n = d[..23].to_vec();
            n.extend([0x10, 0x00]);
            n.extend(&d[23..]);
            n[18] = 0x15;
            Some(n)
        }
        (true, false) => {
            let mut n = d[..23].to_vec();
            n.extend(&d[25..]);
            n[18] = 0x13;
            Some(n)
        }
        _ => Some(d.to_vec()),
    }
}

pub fn set_night(on: bool) -> bool {
    let Some(d) = night_blob() else { return false };
    match toggled(&d, on) {
        Some(n) if n != d => write(NIGHT, "Data", REG_BINARY, &n),
        Some(_) => true,
        None => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A block of this PC with the night light on, as Windows wrote it.
    const ON: [u8; 43] = [
        0x43, 0x42, 0x01, 0x00, 0x0a, 0x02, 0x01, 0x00, 0x2a, 0x06, 0xc5, 0x84, 0xfa, 0xd8, 0x06,
        0x2a, 0x2b, 0x0e, 0x15, 0x43, 0x42, 0x01, 0x00, 0x10, 0x00, 0xd0, 0x0a, 0x02, 0xc6, 0x14,
        0xad, 0xeb, 0xf5, 0xad, 0x92, 0xb0, 0xcb, 0xee, 0x01, 0x00, 0x00, 0x00, 0x00,
    ];

    #[test]
    fn off_and_on_again_gives_the_same_block() {
        assert_eq!(state_of(&ON), Some(true));
        let off = toggled(&ON, false).unwrap();
        assert_eq!((off.len(), state_of(&off)), (41, Some(false)));
        assert_eq!(toggled(&off, true).unwrap(), ON);
    }

    #[test]
    fn an_unknown_block_is_left_alone() {
        assert_eq!(state_of(&[1, 2, 3]), None);
        assert_eq!(toggled(&[1, 2, 3], true), None);
    }
}
