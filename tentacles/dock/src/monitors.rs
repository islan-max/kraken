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
            let (id, name) = names
                .get(&port)
                .cloned()
                .unwrap_or_else(|| (port.clone(), "Monitor".into()));
            Monitor {
                handle,
                id,
                name,
                size: (r.right - r.left, r.bottom - r.top),
                primary: mi.monitorInfo.dwFlags & MONITORINFOF_PRIMARY != 0,
            }
        })
        .collect()
}

/// Port ("\\.\DISPLAY1") to permanent id and name.
fn names() -> HashMap<String, (String, String)> {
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
            let mut name = from_wide(&to.monitorFriendlyDeviceName);
            if name.is_empty() {
                let inside = to.outputTechnology == DISPLAYCONFIG_OUTPUT_TECHNOLOGY_INTERNAL;
                name = if inside {
                    "Tela do notebook"
                } else {
                    "Monitor"
                }
                .into();
            }
            let id = from_wide(&to.monitorDevicePath);
            found.insert(from_wide(&from.viewGdiDeviceName), (id, name));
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
