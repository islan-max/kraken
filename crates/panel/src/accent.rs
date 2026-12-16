//! The accent colour of Windows itself, like Settings > Personalisation > Colours: what is
//! changed here changes the whole system, not only Kraken.

use kraken_core::config::Rgb;
use kraken_core::win::WideStr;
use windows::Win32::Foundation::{ERROR_SUCCESS, LPARAM, WPARAM};
use windows::Win32::System::LibraryLoader::{
    GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW,
};
use windows::Win32::System::Registry::{
    HKEY_CURRENT_USER, REG_DWORD, RRF_RT_REG_BINARY, RRF_RT_REG_DWORD, RegGetValueW,
    RegSetKeyValueW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    HWND_BROADCAST, SMTO_ABORTIFHUNG, SPI_GETDESKWALLPAPER, SPI_SETDESKWALLPAPER, SPIF_SENDCHANGE,
    SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SendMessageTimeoutW, SystemParametersInfoW,
    WM_SETTINGCHANGE,
};
use windows::core::{PCSTR, w};

const THEMES: &str = r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize";
const HISTORY: &str = r"Software\Microsoft\Windows\CurrentVersion\Themes\History\Colors";
const ACCENT: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\Accent";
const DWM: &str = r"Software\Microsoft\Windows\DWM";
const DESKTOP: &str = r"Control Panel\Desktop";

#[derive(Clone, PartialEq, Debug)]
pub struct Accent {
    /// Windows takes the colour from the wallpaper.
    pub auto: bool,
    pub color: Rgb,
    /// Shown on the Start menu and the taskbar, and on title bars and window borders.
    pub on_start: bool,
    pub on_windows: bool,
}

fn dword(key: &str, name: &str) -> Option<u32> {
    let (mut v, mut size) = (0u32, 4u32);
    let ok = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            WideStr::new(key).pcwstr(),
            WideStr::new(name).pcwstr(),
            RRF_RT_REG_DWORD,
            None,
            Some(&mut v as *mut _ as *mut _),
            Some(&mut size),
        )
    };
    (ok == ERROR_SUCCESS).then_some(v)
}

fn set(key: &str, name: &str, v: u32) {
    unsafe {
        let _ = RegSetKeyValueW(
            HKEY_CURRENT_USER,
            WideStr::new(key).pcwstr(),
            WideStr::new(name).pcwstr(),
            REG_DWORD.0,
            Some(&v as *const _ as *const _),
            4,
        );
    }
}

/// The eight shades Windows makes of the colour, lightest first.
fn palette() -> Option<[Rgb; 8]> {
    let (mut p, mut size) = ([0u8; 32], 32u32);
    let ok = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            WideStr::new(ACCENT).pcwstr(),
            w!("AccentPalette"),
            RRF_RT_REG_BINARY,
            None,
            Some(p.as_mut_ptr() as *mut _),
            Some(&mut size),
        )
    };
    (ok == ERROR_SUCCESS && size >= 32)
        .then(|| std::array::from_fn(|i| Rgb(p[i * 4], p[i * 4 + 1], p[i * 4 + 2])))
}

/// Windows keeps these as 0xAABBGGRR.
fn from_abgr(v: u32) -> Rgb {
    Rgb(v as u8, (v >> 8) as u8, (v >> 16) as u8)
}

fn to_abgr(c: Rgb) -> u32 {
    0xFF00_0000 | (c.2 as u32) << 16 | (c.1 as u32) << 8 | c.0 as u32
}

pub fn apps_use_light() -> bool {
    dword(THEMES, "AppsUseLightTheme") == Some(1)
}

/// The shade programs use: light on the dark theme, dark on the light one.
pub fn shade(light: bool) -> Rgb {
    palette().map_or(Rgb(0, 120, 215), |p| p[if light { 4 } else { 1 }])
}

/// The last colours used in Windows.
pub fn recent() -> Vec<Rgb> {
    let mut found: Vec<Rgb> = Vec::new();
    for i in 0..6 {
        if let Some(v) = dword(HISTORY, &format!("ColorHistory{i}")) {
            let c = from_abgr(v);
            if !found.contains(&c) {
                found.push(c);
            }
        }
    }
    found
}

impl Accent {
    pub fn read() -> Self {
        Accent {
            auto: dword(DESKTOP, "AutoColorization") == Some(1),
            color: palette().map_or(Rgb(0, 120, 215), |p| p[3]),
            on_start: dword(THEMES, "ColorPrevalence") == Some(1),
            on_windows: dword(DWM, "ColorPrevalence") == Some(1),
        }
    }

    /// Writes only what is different from `old`, the state read before.
    pub fn apply(&self, old: &Accent) {
        set(DESKTOP, "AutoColorization", self.auto as u32);
        if self.auto && !old.auto {
            colour_from_wallpaper();
        } else if !self.auto && (old.auto || self.color != old.color) {
            remember(self.color);
            choose(self.color);
        }
        set(THEMES, "ColorPrevalence", self.on_start as u32);
        set(DWM, "ColorPrevalence", self.on_windows as u32);
        tell_everyone();
    }
}

/// Puts the colour first among the recent ones.
fn remember(c: Rgb) {
    let mut all = recent();
    all.retain(|o| *o != c);
    all.insert(0, c);
    for (i, c) in all.iter().take(6).enumerate() {
        set(HISTORY, &format!("ColorHistory{i}"), to_abgr(*c));
    }
}

/// What the Settings app itself calls (uxtheme.dll, function 122): Windows makes the shades
/// and paints everything.
fn choose(c: Rgb) {
    #[repr(C)]
    struct Preference {
        start: u32,
        accent: u32,
    }
    type SetPreference = unsafe extern "system" fn(*const Preference, i32) -> i32;
    let p = Preference {
        start: to_abgr(c),
        accent: to_abgr(c),
    };
    let done = unsafe {
        LoadLibraryExW(w!("uxtheme.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32)
            .ok()
            .and_then(|lib| GetProcAddress(lib, PCSTR(122 as *const u8)))
            .map(|f| {
                std::mem::transmute::<unsafe extern "system" fn() -> isize, SetPreference>(f)(&p, 1)
            })
    };
    if !done.is_some_and(|r| r >= 0) {
        kraken_core::error!("o Windows não aceitou a cor de destaque ({done:?})");
    }
}

/// Windows works the colour out again when the wallpaper is set, even to the same picture.
fn colour_from_wallpaper() {
    let mut path = [0u16; 520];
    unsafe {
        let none = SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0);
        let at = path.as_mut_ptr() as *mut _;
        if SystemParametersInfoW(SPI_GETDESKWALLPAPER, 520, Some(at), none).is_ok() && path[0] != 0
        {
            let _ = SystemParametersInfoW(SPI_SETDESKWALLPAPER, 0, Some(at), SPIF_SENDCHANGE);
        }
    }
}

fn tell_everyone() {
    unsafe {
        SendMessageTimeoutW(
            HWND_BROADCAST,
            WM_SETTINGCHANGE,
            WPARAM(0),
            LPARAM(w!("ImmersiveColorSet").as_ptr() as isize),
            SMTO_ABORTIFHUNG,
            200,
            None,
        );
    }
}
