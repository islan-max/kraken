//! The brightness of each screen. The one of a notebook answers to the video driver of Windows
//! (`\\.\LCD`); an external monitor answers to DDC/CI over its cable. DDC/CI is slow (tens of
//! milliseconds for each question, and some monitors do not answer at all), so a thread does
//! it, only while the panel is open, and tells the window when it is done.

use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};

use kraken_core::win::WideStr;
use windows::Win32::Devices::Display::{
    DestroyPhysicalMonitors, GetMonitorBrightness, GetNumberOfPhysicalMonitorsFromHMONITOR,
    GetPhysicalMonitorsFromHMONITOR, PHYSICAL_MONITOR, SetMonitorBrightness,
};
use windows::Win32::Foundation::{
    CloseHandle, GENERIC_READ, GENERIC_WRITE, HANDLE, HWND, LPARAM, WPARAM,
};
use windows::Win32::Graphics::Gdi::HMONITOR;
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
};
use windows::Win32::System::IO::DeviceIoControl;
use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

use crate::WM_BRIGHT;

/// ntddvdeo.h.
const IOCTL_QUERY_BRIGHTNESS: u32 = 0x0023_0498;
const IOCTL_SET_BRIGHTNESS: u32 = 0x0023_049C;
const POLICY_BOTH: u8 = 3;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    /// The panel of a notebook.
    Internal,
    /// A monitor on a cable, by DDC/CI: the number of the monitor and of its physical one.
    Cable(isize, usize),
}

#[derive(Clone, PartialEq, Debug)]
pub struct Screen {
    pub kind: Kind,
    pub name: String,
    /// 0 to 1.
    pub level: f32,
}

enum Order {
    /// Ask every screen: the monitors that exist, as (handle, name).
    Read(Vec<Monitor>),
    Set(Kind, f32),
}

/// A screen of Windows, as the brightness needs it.
#[derive(Clone, Debug)]
pub struct Monitor {
    pub handle: isize,
    pub name: String,
    /// The panel of the notebook.
    pub inside: bool,
}

pub fn monitors() -> Vec<Monitor> {
    kraken_dock::monitors::list()
        .into_iter()
        .map(|m| Monitor {
            handle: m.handle.0 as isize,
            name: m.name,
            inside: m.inside,
        })
        .collect()
}

/// The screen where the panel is: its bar is the one of the main page.
pub struct Here {
    handle: isize,
    inside: bool,
}

impl Here {
    pub fn new(all: &[Monitor], handle: isize) -> Self {
        Here {
            handle,
            inside: all.iter().any(|m| m.handle == handle && m.inside),
        }
    }

    /// Puts the bar of this screen before the others.
    pub fn first(&self, screens: &mut [Screen]) {
        screens.sort_by_key(|s| match s.kind {
            Kind::Internal => !self.inside,
            Kind::Cable(h, _) => self.inside || h != self.handle,
        });
    }
}

/// The thread that talks to the screens, and what it found.
pub struct Bright {
    orders: Sender<Order>,
    pub found: Arc<Mutex<Option<Vec<Screen>>>>,
}

impl Bright {
    pub fn start(notify: HWND, monitors: Vec<Monitor>) -> Self {
        let (orders, inbox) = channel();
        let found = Arc::new(Mutex::new(None));
        let notify = notify.0 as isize;
        let shared = found.clone();
        let _ = std::thread::Builder::new()
            .name("central-brilho".into())
            .spawn(move || work(inbox, shared, notify));
        let _ = orders.send(Order::Read(monitors));
        Bright { orders, found }
    }

    /// Moves one screen; only the last value of a quick drag is sent to the monitor.
    pub fn set(&self, kind: Kind, level: f32) {
        let _ = self.orders.send(Order::Set(kind, level));
    }
}

fn work(inbox: Receiver<Order>, found: Arc<Mutex<Option<Vec<Screen>>>>, notify: isize) {
    while let Ok(mut order) = inbox.recv() {
        // While a monitor is slow to answer, the drag goes on: keep only the newest per screen.
        let mut later: Vec<Order> = Vec::new();
        while let Ok(next) = inbox.try_recv() {
            match (&order, next) {
                (Order::Set(a, _), Order::Set(b, v)) if *a == b => order = Order::Set(b, v),
                (_, next) => later.push(next),
            }
        }
        match order {
            Order::Read(monitors) => {
                *found.lock().unwrap() = Some(read_all(&monitors));
                unsafe {
                    let _ = PostMessageW(
                        Some(HWND(notify as *mut _)),
                        WM_BRIGHT,
                        WPARAM(0),
                        LPARAM(0),
                    );
                }
            }
            Order::Set(kind, level) => set_one(kind, level),
        }
        for o in later {
            // Rare: another screen was moved meanwhile; answer in order.
            match o {
                Order::Set(kind, level) => set_one(kind, level),
                Order::Read(_) => {}
            }
        }
    }
}

fn read_all(monitors: &[Monitor]) -> Vec<Screen> {
    let mut all = Vec::new();
    // The notebook answers with the lid closed too, but nobody sees that screen.
    if monitors.iter().any(|m| m.inside)
        && let Some(level) = internal_read()
    {
        all.push(Screen {
            kind: Kind::Internal,
            name: "Tela do notebook".into(),
            level,
        });
    }
    for screen in monitors.iter().filter(|m| !m.inside) {
        with_monitors(screen.handle, |i, m| {
            let (mut lo, mut now, mut hi) = (0u32, 0u32, 0u32);
            if unsafe { GetMonitorBrightness(m.hPhysicalMonitor, &mut lo, &mut now, &mut hi) } != 0
                && hi > lo
            {
                all.push(Screen {
                    kind: Kind::Cable(screen.handle, i),
                    name: screen.name.clone(),
                    level: (now - lo) as f32 / (hi - lo) as f32,
                });
            }
        });
    }
    all
}

fn set_one(kind: Kind, level: f32) {
    let level = level.clamp(0.0, 1.0);
    match kind {
        Kind::Internal => internal_set(level),
        Kind::Cable(handle, index) => with_monitors(handle, |i, m| {
            if i != index {
                return;
            }
            let (mut lo, mut now, mut hi) = (0u32, 0u32, 0u32);
            unsafe {
                if GetMonitorBrightness(m.hPhysicalMonitor, &mut lo, &mut now, &mut hi) != 0 {
                    let to = lo + (level * (hi - lo) as f32).round() as u32;
                    SetMonitorBrightness(m.hPhysicalMonitor, to);
                }
            }
        }),
    }
}

/// Runs `each` for every physical monitor behind one screen of Windows, then lets go of them.
fn with_monitors(handle: isize, mut each: impl FnMut(usize, &PHYSICAL_MONITOR)) {
    let hmonitor = HMONITOR(handle as *mut _);
    let mut count = 0u32;
    unsafe {
        if GetNumberOfPhysicalMonitorsFromHMONITOR(hmonitor, &mut count).is_err() || count == 0 {
            return;
        }
        let mut list = vec![PHYSICAL_MONITOR::default(); count as usize];
        if GetPhysicalMonitorsFromHMONITOR(hmonitor, &mut list).is_err() {
            return;
        }
        for (i, m) in list.iter().enumerate() {
            each(i, m);
        }
        let _ = DestroyPhysicalMonitors(&list);
    }
}

#[repr(C)]
#[derive(Default)]
struct Brightness {
    policy: u8,
    ac: u8,
    dc: u8,
}

fn lcd() -> Option<HANDLE> {
    unsafe {
        CreateFileW(
            WideStr::new(r"\\.\LCD").pcwstr(),
            GENERIC_READ.0 | GENERIC_WRITE.0,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            None,
            OPEN_EXISTING,
            Default::default(),
            None,
        )
        .ok()
    }
}

fn plugged() -> bool {
    let mut s = SYSTEM_POWER_STATUS::default();
    unsafe { GetSystemPowerStatus(&mut s).is_ok() && s.ACLineStatus == 1 }
}

fn internal_read() -> Option<f32> {
    let h = lcd()?;
    let mut b = Brightness::default();
    let mut got = 0u32;
    let done = unsafe {
        DeviceIoControl(
            h,
            IOCTL_QUERY_BRIGHTNESS,
            None,
            0,
            Some(&mut b as *mut _ as *mut _),
            size_of::<Brightness>() as u32,
            Some(&mut got),
            None,
        )
    };
    unsafe {
        let _ = CloseHandle(h);
    }
    done.ok()?;
    let value = if plugged() { b.ac } else { b.dc };
    Some(value as f32 / 100.0)
}

fn internal_set(level: f32) {
    let Some(h) = lcd() else { return };
    let value = (level * 100.0).round() as u8;
    // Both plans: Windows keeps one level for the plug and another for the battery, and the
    // value of the plan not in use did not stick when only one was written.
    let b = Brightness {
        policy: POLICY_BOTH,
        ac: value,
        dc: value,
    };
    unsafe {
        let _ = DeviceIoControl(
            h,
            IOCTL_SET_BRIGHTNESS,
            Some(&b as *const _ as *const _),
            size_of::<Brightness>() as u32,
            None,
            0,
            None,
            None,
        );
        let _ = CloseHandle(h);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bar_of_this_screen_comes_first() {
        let mk = |handle, inside| Monitor {
            handle,
            name: String::new(),
            inside,
        };
        let all = [mk(1, true), mk(2, false), mk(3, false)];
        let bars = || {
            [Kind::Internal, Kind::Cable(2, 0), Kind::Cable(3, 0)].map(|kind| Screen {
                kind,
                name: String::new(),
                level: 0.5,
            })
        };
        for (handle, wanted) in [
            (1, Kind::Internal),
            (2, Kind::Cable(2, 0)),
            (3, Kind::Cable(3, 0)),
        ] {
            let mut screens = bars();
            Here::new(&all, handle).first(&mut screens);
            assert!(screens[0].kind == wanted);
        }
    }
}
