//! Turns the native Windows taskbar off and back on.
//!
//! While explorer.exe still runs, its taskbar is set to auto-hide (so it stops reserving
//! screen space) and its windows are hidden. The original state is restored on `restore`.

use std::cell::Cell;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{HWND, LPARAM};
use windows::Win32::UI::Shell::{ABM_GETSTATE, ABM_SETSTATE, APPBARDATA, SHAppBarMessage};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, FindWindowExW, GetWindowThreadProcessId, IsWindowVisible, SW_HIDE, SW_SHOWNA,
    ShowWindow,
};
use windows::core::{BOOL, w};

const ABS_AUTOHIDE: u32 = 0x1;

pub struct NativeTaskbar {
    original_state: Option<u32>,
    /// The taskbar that was told to hide itself: explorer makes another one when it starts again.
    told: isize,
}

impl NativeTaskbar {
    pub const fn new() -> Self {
        NativeTaskbar {
            original_state: None,
            told: 0,
        }
    }

    /// Hides every native taskbar. Safe to call repeatedly (explorer may show it again).
    pub fn hide(&mut self) {
        let Some(main) = main_tray() else { return };
        if self.original_state.is_none() {
            // A state saved by a previous run that was killed wins: that one is the user's real state.
            let state = saved_state().unwrap_or_else(|| get_state(main));
            save_state(state);
            self.original_state = Some(state);
        }
        if std::mem::replace(&mut self.told, main.0 as isize) != main.0 as isize {
            let state = self.original_state.unwrap_or_default();
            if state & ABS_AUTOHIDE == 0 {
                set_state(main, state | ABS_AUTOHIDE);
            }
        }
        for h in trays() {
            if unsafe { IsWindowVisible(h) }.as_bool() {
                unsafe {
                    let _ = ShowWindow(h, SW_HIDE);
                }
            }
        }
    }

    /// For now and then: when the screens change many times in a row, Windows itself may forget
    /// that its taskbar hides and take the strip at the bottom again.
    pub fn check(&mut self) {
        if self.told != 0
            && let Some(main) = main_tray()
            && get_state(main) & ABS_AUTOHIDE == 0
        {
            self.told = 0;
            self.hide();
        }
    }

    /// Gives the native taskbar back exactly as it was.
    pub fn restore(&mut self) {
        self.told = 0;
        let state = self.original_state.take().or_else(saved_state);
        if let Some(main) = main_tray()
            && let Some(state) = state
        {
            set_state(main, state);
        }
        let _ = std::fs::remove_file(state_file());
        for h in trays() {
            unsafe {
                let _ = ShowWindow(h, SW_SHOWNA);
            }
        }
    }
}

/// How long explorer gets to finish its taskbar: 32 s were measured after it was ended by force.
const SETTLE: Duration = Duration::from_secs(120);

/// Explorer's main taskbar while it is still being made. It looks for itself by name at the end,
/// and if it finds kraken's window instead it stays empty until explorer starts again.
pub fn unfinished() -> Option<HWND> {
    thread_local! {
        /// The last one seen, since when, and whether it is done.
        static SEEN: Cell<Option<(isize, Instant, bool)>> = const { Cell::new(None) };
    }
    let tray = main_tray()?;
    let id = tray.0 as isize;
    let (since, done) = match SEEN.get() {
        Some((h, since, done)) if h == id => (since, done),
        _ => (Instant::now(), false),
    };
    // What it shows lives in this child, the last thing to come.
    let content = w!("Windows.UI.Composition.DesktopWindowContentBridge");
    let done = done
        || since.elapsed() > SETTLE
        || unsafe { FindWindowExW(Some(tray), None, content, None) }.is_ok();
    SEEN.set(Some((id, since, done)));
    (!done).then_some(tray)
}

/// Explorer's main taskbar (not kraken's own Shell_TrayWnd).
fn main_tray() -> Option<HWND> {
    trays()
        .into_iter()
        .find(|&h| crate::apps::class_name(h) == "Shell_TrayWnd")
}

/// Main taskbar plus the ones on secondary monitors.
fn trays() -> Vec<HWND> {
    let mut list: Vec<HWND> = Vec::new();
    unsafe extern "system" fn each(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let list = unsafe { &mut *(lparam.0 as *mut Vec<HWND>) };
        let class = crate::apps::class_name(hwnd);
        let mut pid = 0u32;
        unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
        if (class == "Shell_TrayWnd" || class == "Shell_SecondaryTrayWnd")
            && pid != std::process::id()
        {
            list.push(hwnd);
        }
        BOOL(1)
    }
    unsafe {
        let _ = EnumWindows(Some(each), LPARAM(&mut list as *mut _ as isize));
    }
    list
}

fn get_state(tray: HWND) -> u32 {
    let mut abd = APPBARDATA {
        cbSize: std::mem::size_of::<APPBARDATA>() as u32,
        hWnd: tray,
        ..Default::default()
    };
    unsafe { SHAppBarMessage(ABM_GETSTATE, &mut abd) as u32 }
}

fn set_state(tray: HWND, state: u32) {
    let mut abd = APPBARDATA {
        cbSize: std::mem::size_of::<APPBARDATA>() as u32,
        hWnd: tray,
        lParam: LPARAM(state as isize),
        ..Default::default()
    };
    unsafe {
        SHAppBarMessage(ABM_SETSTATE, &mut abd);
    }
}

fn state_file() -> std::path::PathBuf {
    kraken_core::log::data_dir().join("barra-nativa.txt")
}

fn save_state(state: u32) {
    let _ = std::fs::write(state_file(), state.to_string());
}

fn saved_state() -> Option<u32> {
    std::fs::read_to_string(state_file())
        .ok()?
        .trim()
        .parse()
        .ok()
}
