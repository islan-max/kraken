//! The monitors of the PC, each with an id that stays the same when the cables or the order
//! change, so a choice made for one never lands on another.

use std::collections::HashMap;

use kraken_core::config::{Dock, Screens};
use kraken_core::win::from_wide;
use windows::Win32::Devices::Display::{
    DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME, DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME,
    DISPLAYCONFIG_OUTPUT_TECHNOLOGY_INTERNAL, DISPLAYCONFIG_SOURCE_DEVICE_NAME,
    DISPLAYCONFIG_TARGET_DEVICE_NAME, DisplayConfigGetDeviceInfo, GetDisplayConfigBufferSizes,
    QDC_ONLY_ACTIVE_PATHS, QueryDisplayConfig,
};
use windows::Win32::Foundation::{LPARAM, RECT};
use windows::Win32::Graphics::Gdi::{
    EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFO, MONITORINFOEXW,
};
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI, MDT_RAW_DPI};
use windows::Win32::UI::WindowsAndMessaging::MONITORINFOF_PRIMARY;
use windows::core::BOOL;

#[derive(Clone, Debug)]
pub struct Monitor {
    pub handle: HMONITOR,
    /// Permanent id given by Windows (the device path), or the port when there is none.
    pub id: String,
    pub name: String,
    pub size: (i32, i32),
    pub primary: bool,
    /// The panel of a notebook. With the lid closed it is not in the list at all.
    pub inside: bool,
}

pub fn list() -> Vec<Monitor> {
    unsafe extern "system" fn each(m: HMONITOR, _: HDC, _: *mut RECT, l: LPARAM) -> BOOL {
        unsafe { (*(l.0 as *mut Vec<HMONITOR>)).push(m) };
        BOOL(1)
    }
    let mut handles: Vec<HMONITOR> = Vec::new();
    unsafe {
        let all = LPARAM(&mut handles as *mut _ as isize);
        let _ = EnumDisplayMonitors(None, None, Some(each), all);
    }
    let names = names();
    handles
        .into_iter()
        .map(|handle| {
            let mut mi = MONITORINFOEXW::default();
            mi.monitorInfo.cbSize = std::mem::size_of::<MONITORINFOEXW>() as u32;
            unsafe {
                let _ = GetMonitorInfoW(handle, &mut mi as *mut _ as *mut MONITORINFO);
            }
            let port = from_wide(&mi.szDevice);
            let r = mi.monitorInfo.rcMonitor;
            let (id, name, inside) = names
                .get(&port)
                .cloned()
                .unwrap_or_else(|| (port.clone(), "Monitor".into(), false));
            Monitor {
                handle,
                id,
                name,
                size: (r.right - r.left, r.bottom - r.top),
                primary: mi.monitorInfo.dwFlags & MONITORINFOF_PRIMARY != 0,
                inside,
            }
        })
        .collect()
}

/// Port ("\\.\DISPLAY1") to permanent id, name and whether it is the panel of the notebook.
fn names() -> HashMap<String, (String, String, bool)> {
    let mut found = HashMap::new();
    unsafe {
        let (mut np, mut nm) = (0, 0);
        if GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut np, &mut nm).is_err() {
            return found;
        }
        let mut paths = vec![Default::default(); np as usize];
        let mut modes = vec![Default::default(); nm as usize];
        if QueryDisplayConfig(
            QDC_ONLY_ACTIVE_PATHS,
            &mut np,
            paths.as_mut_ptr(),
            &mut nm,
            modes.as_mut_ptr(),
            None,
        )
        .is_err()
        {
            return found;
        }
        for p in &paths[..np as usize] {
            let mut from = DISPLAYCONFIG_SOURCE_DEVICE_NAME::default();
            from.header.r#type = DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME;
            from.header.size = std::mem::size_of_val(&from) as u32;
            from.header.adapterId = p.sourceInfo.adapterId;
            from.header.id = p.sourceInfo.id;
            let mut to = DISPLAYCONFIG_TARGET_DEVICE_NAME::default();
            to.header.r#type = DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME;
            to.header.size = std::mem::size_of_val(&to) as u32;
            to.header.adapterId = p.targetInfo.adapterId;
            to.header.id = p.targetInfo.id;
            if DisplayConfigGetDeviceInfo(&mut from.header) != 0
                || DisplayConfigGetDeviceInfo(&mut to.header) != 0
            {
                continue;
            }
            let inside = to.outputTechnology == DISPLAYCONFIG_OUTPUT_TECHNOLOGY_INTERNAL;
            let mut name = from_wide(&to.monitorFriendlyDeviceName);
            if name.is_empty() {
                name = if inside {
                    "Tela do notebook"
                } else {
                    "Monitor"
                }
                .into();
            }
            let id = from_wide(&to.monitorDevicePath);
            found.insert(from_wide(&from.viewGdiDeviceName), (id, name, inside));
        }
    }
    found
}

/// The monitors that get a dock. Never empty while there is a monitor: without a dock the user
/// would have no taskbar at all.
pub fn with_dock(c: &Dock) -> Vec<Monitor> {
    let all = list();
    let wanted = |m: &&Monitor| match c.screens {
        Screens::All => true,
        Screens::Primary => m.primary,
        Screens::Chosen => !c.screens_off.contains(&m.id),
    };
    let chosen: Vec<Monitor> = all.iter().filter(wanted).cloned().collect();
    if chosen.is_empty() {
        let main = all.iter().find(|m| m.primary).or(all.first());
        return main.cloned().into_iter().collect();
    }
    chosen
}

/// The scale of what stays at the top (bar and island): the one of Windows, and some more on big
/// screens. Those are seen from farther away, and Windows gives both a notebook and a 27 inch
/// monitor the same 125%.
pub fn top_scale(m: HMONITOR) -> f32 {
    let dpi = |kind| {
        let (mut x, mut y) = (0, 0);
        let got = unsafe { GetDpiForMonitor(m, kind, &mut x, &mut y) };
        if got.is_ok() { x as f32 } else { 0.0 }
    };
    let mut mi = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    let _ = unsafe { GetMonitorInfoW(m, &mut mi) };
    let r = mi.rcMonitor;
    let pixels = ((r.right - r.left) as f32).hypot((r.bottom - r.top) as f32);
    // The real size comes from the screen itself; some (projectors, for example) do not say it.
    let real = dpi(MDT_RAW_DPI);
    let inches = if real > 0.0 { pixels / real } else { 0.0 };
    dpi(MDT_EFFECTIVE_DPI).max(96.0) / 96.0 * farther(inches)
}

/// From the diagonal of the screen to how much bigger things are drawn.
fn farther(inches: f32) -> f32 {
    const NEAR: (f32, f32) = (17.0, 1.125);
    const FAR: (f32, f32) = (27.0, 1.17);
    let t = ((inches - NEAR.0) / (FAR.0 - NEAR.0)).clamp(0.0, 1.0);
    NEAR.1 + (FAR.1 - NEAR.1) * t
}

/// Every screen there is: which, where and at what scale.
type Setup = Vec<(isize, [i32; 4], u32)>;

fn setup() -> Setup {
    unsafe extern "system" fn each(m: HMONITOR, _: HDC, r: *mut RECT, l: LPARAM) -> BOOL {
        let (mut x, mut y) = (96, 96);
        unsafe {
            let _ = GetDpiForMonitor(m, MDT_EFFECTIVE_DPI, &mut x, &mut y);
            let r = &*r;
            let at = [r.left, r.top, r.right, r.bottom];
            (*(l.0 as *mut Setup)).push((m.0 as isize, at, x));
        }
        BOOL(1)
    }
    let mut all = Setup::new();
    unsafe {
        let to = LPARAM(&mut all as *mut _ as isize);
        let _ = EnumDisplayMonitors(None, None, Some(each), to);
    }
    all
}

/// Says when the screens changed and already settled. Plugging one in makes Windows announce it
/// many times, also in the middle of creating or moving a window; building the windows again
/// right there leaves lost ones behind.
#[derive(Default)]
pub struct Changes {
    built: Setup,
    last: Setup,
    told: bool,
}

impl Changes {
    pub const fn new() -> Self {
        Changes {
            built: Vec::new(),
            last: Vec::new(),
            told: false,
        }
    }

    /// Windows announced a change.
    pub fn tell(&mut self) {
        self.told = true;
    }

    /// The windows were just made for the screens there are now.
    pub fn built(&mut self) {
        self.built = setup();
        self.last = self.built.clone();
        self.told = false;
    }

    /// To ask now and then: true when it is time to make the windows again.
    pub fn settled(&mut self) -> bool {
        self.look(setup())
    }

    fn look(&mut self, now: Setup) -> bool {
        let still = now == self.last;
        self.last = now;
        // With no screen at all there is nowhere to go: wait for one.
        still && !self.last.is_empty() && (self.told || self.last != self.built)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: (isize, [i32; 4], u32) = (1, [0, 0, 1920, 1080], 120);
    const B: (isize, [i32; 4], u32) = (2, [1920, 0, 3520, 900], 96);

    #[test]
    fn big_screens_get_a_bigger_bar() {
        assert_eq!(farther(0.0), 1.125);
        assert_eq!(farther(15.3), 1.125);
        assert!(farther(24.0) > 1.14 && farther(24.0) < 1.17);
        assert!((farther(27.1) - 1.17).abs() < 1e-5);
        assert!((farther(65.0) - 1.17).abs() < 1e-5);
    }

    #[test]
    fn waits_for_the_screens_to_settle() {
        let mut c = Changes::new();
        (c.built, c.last) = (vec![A], vec![A]);
        assert!(!c.look(vec![A]));
        // A second one comes: only the second look in a row counts.
        assert!(!c.look(vec![A, B]));
        assert!(c.look(vec![A, B]));
        // And leaves, going through no screen at all.
        (c.built, c.last) = (vec![A, B], vec![A, B]);
        assert!(!c.look(vec![]));
        assert!(!c.look(vec![]));
        assert!(!c.look(vec![A]));
        assert!(c.look(vec![A]));
    }

    #[test]
    fn a_warning_counts_even_if_all_looks_the_same() {
        let mut c = Changes::new();
        (c.built, c.last) = (vec![A], vec![A]);
        c.tell();
        assert!(c.look(vec![A]));
    }
}
