//! Finds the open app windows and groups them by executable.

use std::cell::RefCell;
use std::collections::HashMap;

use kraken_core::win::from_wide;
use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, RECT};
use windows::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute};
use windows::Win32::Graphics::Gdi::{
    HMONITOR, MONITOR_DEFAULTTONEAREST, MonitorFromRect, MonitorFromWindow,
};
use windows::Win32::System::Threading::{
    OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumChildWindows, EnumWindows, GW_OWNER, GWL_EXSTYLE, GetClassNameW, GetWindow,
    GetWindowLongPtrW, GetWindowPlacement, GetWindowTextLengthW, GetWindowThreadProcessId,
    IsIconic, IsWindowVisible, WINDOWPLACEMENT, WS_EX_APPWINDOW, WS_EX_NOACTIVATE,
    WS_EX_TOOLWINDOW,
};
use windows::core::BOOL;

const FRAME_HOST: &str = "\\applicationframehost.exe";

thread_local! {
    /// Process and executable of each window: they never change, and asking costs the most.
    static OWNERS: RefCell<HashMap<isize, (u32, String)>> = RefCell::new(HashMap::new());
}

/// One app in the dock: an executable and its windows, most recently used first.
#[derive(Clone, Debug, PartialEq)]
pub struct AppGroup {
    /// Full path of the executable, used as the group key.
    pub exe: String,
    pub pids: Vec<u32>,
    pub windows: Vec<HWND>,
}

/// An app window together with the monitor it lives on.
struct AppWindow {
    hwnd: HWND,
    pid: u32,
    exe: String,
    monitor: HMONITOR,
}

/// Returns the app groups whose windows are on `monitor`, in z-order (most recent first).
pub fn groups_on(monitor: HMONITOR) -> Vec<AppGroup> {
    let mut groups: Vec<AppGroup> = Vec::new();
    for w in app_windows() {
        if w.monitor != monitor {
            continue;
        }
        match groups
            .iter_mut()
            .find(|g| g.exe.eq_ignore_ascii_case(&w.exe))
        {
            Some(g) => {
                g.windows.push(w.hwnd);
                if !g.pids.contains(&w.pid) {
                    g.pids.push(w.pid);
                }
            }
            None => groups.push(AppGroup {
                exe: w.exe,
                pids: vec![w.pid],
                windows: vec![w.hwnd],
            }),
        }
    }
    groups
}

/// Windows of an app on any monitor, most recent first.
pub fn windows_of(exe: &str) -> Vec<HWND> {
    app_windows()
        .into_iter()
        .filter(|w| w.exe.eq_ignore_ascii_case(exe))
        .map(|w| w.hwnd)
        .collect()
}

/// Processes with an app window, of any app.
pub fn windowed_pids() -> std::collections::HashSet<u32> {
    app_windows().into_iter().map(|w| w.pid).collect()
}

/// Processes with a window of the app, on any monitor.
pub fn pids_of(exe: &str) -> Vec<u32> {
    let mut pids: Vec<u32> = app_windows()
        .into_iter()
        .filter(|w| w.exe.eq_ignore_ascii_case(exe))
        .map(|w| w.pid)
        .collect();
    pids.dedup();
    pids
}

fn app_windows() -> Vec<AppWindow> {
    let mut list: Vec<HWND> = Vec::new();
    unsafe {
        let _ = EnumWindows(Some(collect), LPARAM(&mut list as *mut _ as isize));
    }
    OWNERS.with(|o| o.borrow_mut().retain(|h, _| list.contains(&HWND(*h as _))));
    list.into_iter()
        .filter(|&h| is_app_window(h))
        .filter_map(|hwnd| {
            let (pid, exe) = owning_process(hwnd)?;
            Some(AppWindow {
                hwnd,
                pid,
                exe,
                monitor: monitor_of(hwnd),
            })
        })
        .collect()
}

unsafe extern "system" fn collect(hwnd: HWND, lparam: LPARAM) -> BOOL {
    let list = unsafe { &mut *(lparam.0 as *mut Vec<HWND>) };
    list.push(hwnd);
    BOOL(1)
}

/// Same rules Alt+Tab uses: visible, not owned, not a tool window, not cloaked, has a title.
fn is_app_window(hwnd: HWND) -> bool {
    unsafe {
        if !IsWindowVisible(hwnd).as_bool() {
            return false;
        }
        if GetWindow(hwnd, GW_OWNER).is_ok_and(|o| !o.is_invalid()) {
            return false;
        }
        let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
        let app = ex & WS_EX_APPWINDOW.0 != 0;
        if !app && (ex & WS_EX_TOOLWINDOW.0 != 0 || ex & WS_EX_NOACTIVATE.0 != 0) {
            return false;
        }
        let mut cloaked: u32 = 0;
        let _ = DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED,
            &mut cloaked as *mut _ as *mut _,
            std::mem::size_of::<u32>() as u32,
        );
        if cloaked != 0 {
            return false;
        }
        if GetWindowTextLengthW(hwnd) == 0 {
            return false;
        }
        let class = class_name(hwnd);
        !matches!(
            class.as_str(),
            "Shell_TrayWnd" | "Shell_SecondaryTrayWnd" | "Progman" | "WorkerW" | "KrakenDock"
        )
    }
}

pub fn class_name(hwnd: HWND) -> String {
    let mut buf = [0u16; 128];
    let n = unsafe { GetClassNameW(hwnd, &mut buf) };
    from_wide(&buf[..n.max(0) as usize])
}

/// Process id and executable path of a window. Store apps hosted by ApplicationFrameHost
/// report the process of their inner CoreWindow instead.
fn owning_process(hwnd: HWND) -> Option<(u32, String)> {
    let key = hwnd.0 as isize;
    if let Some(known) = OWNERS.with(|o| o.borrow().get(&key).cloned()) {
        return Some(known);
    }
    let found = find_owner(hwnd)?;
    // The inner window of a store app may come a moment later: ask again until it does.
    if !found.1.to_ascii_lowercase().ends_with(FRAME_HOST) {
        OWNERS.with(|o| o.borrow_mut().insert(key, found.clone()));
    }
    Some(found)
}

fn find_owner(hwnd: HWND) -> Option<(u32, String)> {
    let mut pid = 0u32;
    unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
    let exe = process_path(pid)?;
    if exe.to_ascii_lowercase().ends_with(FRAME_HOST)
        && let Some(inner) = core_window_pid(hwnd, pid)
        && let Some(p) = process_path(inner)
    {
        return Some((inner, p));
    }
    Some((pid, exe))
}

fn core_window_pid(host: HWND, host_pid: u32) -> Option<u32> {
    struct Find {
        host_pid: u32,
        found: Option<u32>,
    }
    unsafe extern "system" fn each(child: HWND, lparam: LPARAM) -> BOOL {
        let f = unsafe { &mut *(lparam.0 as *mut Find) };
        let mut pid = 0u32;
        unsafe { GetWindowThreadProcessId(child, Some(&mut pid)) };
        if pid != f.host_pid && pid != 0 {
            f.found = Some(pid);
            return BOOL(0);
        }
        BOOL(1)
    }
    let mut f = Find {
        host_pid,
        found: None,
    };
    unsafe {
        let _ = EnumChildWindows(Some(host), Some(each), LPARAM(&mut f as *mut _ as isize));
    }
    f.found
}

pub fn process_path(pid: u32) -> Option<String> {
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = [0u16; 1024];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(
            h,
            PROCESS_NAME_WIN32,
            windows::core::PWSTR(buf.as_mut_ptr()),
            &mut len,
        );
        let _ = CloseHandle(h);
        ok.ok()?;
        Some(from_wide(&buf[..len as usize]))
    }
}

/// Monitor a window belongs to. Minimized windows use their restored position.
pub fn monitor_of(hwnd: HWND) -> HMONITOR {
    unsafe {
        if !IsIconic(hwnd).as_bool() {
            return MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
        }
        let mut wp = WINDOWPLACEMENT {
            length: std::mem::size_of::<WINDOWPLACEMENT>() as u32,
            ..Default::default()
        };
        let rect: RECT = if GetWindowPlacement(hwnd, &mut wp).is_ok() {
            wp.rcNormalPosition
        } else {
            RECT::default()
        };
        MonitorFromRect(&rect, MONITOR_DEFAULTTONEAREST)
    }
}
