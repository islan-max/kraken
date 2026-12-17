//! The minimize effect: a window that is minimized shrinks into its icon on the dock.
//!
//! Windows' own minimize animation is turned off while the dock runs (only in memory, put back
//! on exit), and the dock draws its own: a live DWM thumbnail of the window, in a see-through
//! window above everything, moved and shrunk from where the window was to the icon.

use std::cell::RefCell;
use std::time::Instant;

use kraken_core::win::WideStr;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{
    DWM_THUMBNAIL_PROPERTIES, DWM_TNP_OPACITY, DWM_TNP_RECTDESTINATION, DWM_TNP_VISIBLE,
    DwmRegisterThumbnail, DwmUnregisterThumbnail, DwmUpdateThumbnailProperties,
};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::*;

const CLASS: &str = "KrakenMinimize";
/// How long the window takes to reach the icon.
const SECS: f32 = 0.3;

struct Flight {
    win: HWND,
    thumb: isize,
    from: RECT,
    to: RECT,
    /// Area the effect window covers (screen).
    area: RECT,
    start: Instant,
}

thread_local! {
    static FLIGHTS: RefCell<Vec<Flight>> = const { RefCell::new(Vec::new()) };
}

/// Turns Windows' own minimize animation off (in memory only) and remembers how it was.
pub fn take_over() {
    let mut info = animation_info();
    unsafe {
        if SystemParametersInfoW(
            SPI_GETANIMATION,
            info.cbSize,
            Some(&mut info as *mut _ as *mut _),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
        .is_err()
        {
            return;
        }
    }
    // A value saved by a run that fell wins: what is there now was put by that run.
    let original = saved().unwrap_or(info.iMinAnimate);
    let _ = std::fs::write(state_file(), original.to_string());
    if info.iMinAnimate != 0 {
        set_system(0);
    }
}

/// Puts Windows' own minimize animation back as it was.
pub fn give_back() {
    for f in FLIGHTS.with(|f| std::mem::take(&mut *f.borrow_mut())) {
        end(f);
    }
    if let Some(v) = saved()
        && v != 0
    {
        set_system(v);
    }
    let _ = std::fs::remove_file(state_file());
}

fn state_file() -> std::path::PathBuf {
    kraken_core::log::data_dir().join("animacao-nativa.txt")
}

fn saved() -> Option<i32> {
    std::fs::read_to_string(state_file())
        .ok()?
        .trim()
        .parse()
        .ok()
}

fn animation_info() -> ANIMATIONINFO {
    ANIMATIONINFO {
        cbSize: std::mem::size_of::<ANIMATIONINFO>() as u32,
        iMinAnimate: 0,
    }
}

fn set_system(v: i32) {
    let mut info = animation_info();
    info.iMinAnimate = v;
    unsafe {
        // Without SPIF_UPDATEINIFILE: nothing is saved, a new sign-in starts as before.
        let _ = SystemParametersInfoW(
            SPI_SETANIMATION,
            info.cbSize,
            Some(&mut info as *mut _ as *mut _),
            SPIF_SENDCHANGE,
        );
    }
}

/// Where a window is (or was, if it is already minimized) on screen.
pub fn window_rect(hwnd: HWND) -> Option<RECT> {
    unsafe {
        let mut r = RECT::default();
        if GetWindowRect(hwnd, &mut r).is_ok() && r.left > -30000 && r.right > r.left {
            return Some(r);
        }
        let mut wp = WINDOWPLACEMENT {
            length: std::mem::size_of::<WINDOWPLACEMENT>() as u32,
            ..Default::default()
        };
        GetWindowPlacement(hwnd, &mut wp).ok()?;
        let mut mi = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let _ = GetMonitorInfoW(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST), &mut mi);
        if wp.flags.contains(WPF_RESTORETOMAXIMIZED) {
            return Some(mi.rcWork);
        }
        // The restored position is in work-area coordinates.
        let n = wp.rcNormalPosition;
        let (dx, dy) = (
            mi.rcWork.left - mi.rcMonitor.left,
            mi.rcWork.top - mi.rcMonitor.top,
        );
        Some(RECT {
            left: n.left + dx,
            top: n.top + dy,
            right: n.right + dx,
            bottom: n.bottom + dy,
        })
    }
}

/// Starts the effect for `source`, from `from` into `to` (screen). Returns false if it could not.
pub fn launch(source: HWND, from: RECT, to: RECT) -> bool {
    register_class();
    let area = RECT {
        left: from.left.min(to.left),
        top: from.top.min(to.top),
        right: from.right.max(to.right),
        bottom: from.bottom.max(to.bottom),
    };
    let Ok(win) = (unsafe {
        CreateWindowExW(
            WS_EX_NOREDIRECTIONBITMAP
                | WS_EX_TOOLWINDOW
                | WS_EX_TOPMOST
                | WS_EX_NOACTIVATE
                | WS_EX_TRANSPARENT,
            WideStr::new(CLASS).pcwstr(),
            WideStr::new("kraken minimizar").pcwstr(),
            WS_POPUP,
            area.left,
            area.top,
            area.right - area.left,
            area.bottom - area.top,
            None,
            None,
            GetModuleHandleW(None).ok().map(|h| h.into()),
            None,
        )
    }) else {
        return false;
    };
    let Ok(thumb) = (unsafe { DwmRegisterThumbnail(win, source) }) else {
        unsafe {
            let _ = DestroyWindow(win);
        }
        return false;
    };
    let f = Flight {
        win,
        thumb,
        from,
        to,
        area,
        start: Instant::now(),
    };
    place(&f, 0.0);
    unsafe {
        let _ = ShowWindow(win, SW_SHOWNOACTIVATE);
    }
    FLIGHTS.with(|v| v.borrow_mut().push(f));
    true
}

/// Moves every running effect to the current time. True while one is still running.
pub fn step() -> bool {
    let now = Instant::now();
    let done: Vec<Flight> = FLIGHTS.with(|v| {
        let mut v = v.borrow_mut();
        let mut done = Vec::new();
        let mut i = 0;
        while i < v.len() {
            let t = now.duration_since(v[i].start).as_secs_f32() * crate::settings::speed() / SECS;
            if t >= 1.0 {
                done.push(v.remove(i));
            } else {
                place(&v[i], t);
                i += 1;
            }
        }
        done
    });
    for f in done {
        end(f);
    }
    FLIGHTS.with(|v| !v.borrow().is_empty())
}

fn end(f: Flight) {
    unsafe {
        let _ = DwmUnregisterThumbnail(f.thumb);
        let _ = DestroyWindow(f.win);
    }
}

/// Shows the window at time t (0–1): it moves and shrinks with ease-in, and fades at the end.
fn place(f: &Flight, t: f32) {
    let e = t * t * (3.0 - 2.0 * t);
    let lerp = |a: i32, b: i32| a as f32 + (b - a) as f32 * e;
    // Keep the window's proportions while it shrinks, centred on the path.
    let (fw, fh) = (
        (f.from.right - f.from.left) as f32,
        (f.from.bottom - f.from.top) as f32,
    );
    let (tw, th) = (
        (f.to.right - f.to.left) as f32,
        (f.to.bottom - f.to.top) as f32,
    );
    let fit = (tw / fw).min(th / fh);
    let scale = 1.0 + (fit - 1.0) * e;
    let (w, h) = (fw * scale, fh * scale);
    let cx = lerp(f.from.left + f.from.right, f.to.left + f.to.right) / 2.0;
    // The bottom edge leads into the icon.
    let bottom = lerp(f.from.bottom, f.to.bottom);
    let x = cx - w / 2.0 - f.area.left as f32;
    let y = bottom - h - f.area.top as f32;
    let opacity = if t < 0.7 { 1.0 } else { 1.0 - (t - 0.7) / 0.3 };
    let props = DWM_THUMBNAIL_PROPERTIES {
        dwFlags: DWM_TNP_RECTDESTINATION | DWM_TNP_VISIBLE | DWM_TNP_OPACITY,
        rcDestination: RECT {
            left: x.round() as i32,
            top: y.round() as i32,
            right: (x + w).round() as i32,
            bottom: (y + h).round() as i32,
        },
        opacity: (opacity.clamp(0.0, 1.0) * 255.0) as u8,
        fVisible: true.into(),
        ..Default::default()
    };
    unsafe {
        let _ = DwmUpdateThumbnailProperties(f.thumb, &props);
    }
}

fn register_class() {
    let class = WideStr::new(CLASS);
    let wc = WNDCLASSEXW {
        cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
        lpfnWndProc: Some(wndproc),
        hInstance: unsafe { GetModuleHandleW(None) }
            .map(|h| h.into())
            .unwrap_or_default(),
        lpszClassName: class.pcwstr(),
        ..Default::default()
    };
    // Fails harmlessly when it is already registered.
    unsafe { RegisterClassExW(&wc) };
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_NCHITTEST => LRESULT(HTTRANSPARENT as isize),
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        _ => unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
}
