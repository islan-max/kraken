//! Taskbar progress (downloads, file copies) received directly, without explorer.exe.
//!
//! ITaskbarList3 looks for the first "Shell_TrayWnd" window and sends progress to the window in
//! its "TaskbandHWND" property (seen with a probe on 2026-12-14):
//! - WM_USER + 65: SetProgressState, wParam = app window, lParam = TBPF flags
//!   (0 none, 1 indeterminate, 2 normal, 4 error, 8 paused);
//! - WM_USER + 64: SetProgressValue, wParam = app window, lParam = value scaled to 0..0xFFFF.
//!
//! kraken creates its own Shell_TrayWnd in front, pointing TaskbandHWND to a receiver window.
//! Everything else sent to it (tray icons, app bars) is passed on to explorer's taskbar while
//! explorer still runs, so nothing else changes; the tray icons are also kept (see `tray`).
//!
//! kraken runs as administrator, and Windows blocks what a common program sends to such a window
//! (seen on 2026-12-27: `Shell_NotifyIcon` failed with "access denied" for every app opened after
//! kraken). The messages that apps need are let through one by one.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;

use kraken_core::win::WideStr;
use windows::Win32::Foundation::{HANDLE, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::BOOL;

const MSG_VALUE: u32 = WM_USER + 64;
const MSG_STATE: u32 = WM_USER + 65;

pub const NONE: u32 = 0;
pub const INDETERMINATE: u32 = 1;
pub const NORMAL: u32 = 2;
pub const ERROR: u32 = 4;
pub const PAUSED: u32 = 8;

#[derive(Clone, Copy, Default)]
pub struct Progress {
    pub state: u32,
    pub value: f32,
}

struct Receiver {
    tray: HWND,
    recv: HWND,
    /// Called when some progress changes.
    on_change: fn(),
    map: HashMap<isize, Progress>,
}

thread_local! {
    static RECEIVER: RefCell<Option<Receiver>> = const { RefCell::new(None) };
}

/// Starts receiving progress; `on_change` runs whenever something changes.
pub fn start(on_change: fn()) {
    let instance = unsafe { GetModuleHandleW(None) }.unwrap_or_default();
    let tray_class = WideStr::new("Shell_TrayWnd");
    let recv_class = WideStr::new("KrakenProgress");
    unsafe {
        let wc = WNDCLASSW {
            lpfnWndProc: Some(tray_proc),
            hInstance: instance.into(),
            lpszClassName: tray_class.pcwstr(),
            ..Default::default()
        };
        RegisterClassW(&wc);
        let wc = WNDCLASSW {
            lpfnWndProc: Some(recv_proc),
            hInstance: instance.into(),
            lpszClassName: recv_class.pcwstr(),
            ..Default::default()
        };
        RegisterClassW(&wc);
        let Ok(recv) = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            recv_class.pcwstr(),
            None,
            WS_POPUP,
            0,
            0,
            0,
            0,
            None,
            None,
            Some(instance.into()),
            None,
        ) else {
            return;
        };
        let Ok(tray) = CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE,
            tray_class.pcwstr(),
            None,
            WS_POPUP,
            -32000,
            -32000,
            1,
            1,
            None,
            None,
            Some(instance.into()),
            None,
        ) else {
            let _ = DestroyWindow(recv);
            return;
        };
        let _ = SetPropW(
            tray,
            WideStr::new("TaskbandHWND").pcwstr(),
            Some(HANDLE(recv.0)),
        );
        for (window, msg) in [(tray, WM_COPYDATA), (recv, MSG_VALUE), (recv, MSG_STATE)] {
            let _ = ChangeWindowMessageFilterEx(window, msg, MSGFLT_ALLOW, None);
        }
        // Visible (off screen) and topmost so FindWindow finds ours before explorer's.
        let _ = SetWindowPos(
            tray,
            Some(HWND_TOPMOST),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW,
        );
        RECEIVER.with(|r| {
            *r.borrow_mut() = Some(Receiver {
                tray,
                recv,
                on_change,
                map: HashMap::new(),
            })
        });
    }
    crate::tray::hearing(true);
    keep_in_front();
}

pub fn stop() {
    crate::tray::hearing(false);
    if let Some(r) = RECEIVER.with(|r| r.borrow_mut().take()) {
        unsafe {
            let _ = RemovePropW(r.tray, WideStr::new("TaskbandHWND").pcwstr());
            let _ = DestroyWindow(r.tray);
            let _ = DestroyWindow(r.recv);
        }
    }
}

/// Progress of a window, if it reports any.
pub fn of(hwnd: HWND) -> Option<Progress> {
    RECEIVER
        .with(|r| r.borrow().as_ref()?.map.get(&(hwnd.0 as isize)).copied())
        .filter(|p| p.state != NONE)
}

/// Puts our Shell_TrayWnd back in front of any other (other shells may raise theirs), but behind
/// explorer's while that one is being made.
pub fn keep_in_front() {
    let tray = RECEIVER.with(|r| r.borrow().as_ref().map(|r| r.tray));
    if let Some(tray) = tray {
        if let Some(explorers) = crate::taskbar::unfinished() {
            unsafe {
                let _ = SetWindowPos(
                    tray,
                    Some(explorers),
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                );
            }
            return;
        }
        let first = unsafe { FindWindowW(WideStr::new("Shell_TrayWnd").pcwstr(), None) };
        if first.is_ok_and(|f| f != tray) {
            unsafe {
                let _ = SetWindowPos(
                    tray,
                    Some(HWND_TOPMOST),
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                );
            }
        }
    }
}

/// Runs `f` with our Shell_TrayWnd behind explorer's. Requests for a strip of the screen carry
/// memory meant for whoever owns the window in front, so they cannot be passed on by us.
pub fn step_aside<R>(f: impl FnOnce() -> R) -> R {
    let tray = RECEIVER.with(|r| r.borrow().as_ref().map(|r| r.tray));
    let put = |after: HWND| {
        if let Some(tray) = tray {
            unsafe {
                let _ = SetWindowPos(
                    tray,
                    Some(after),
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                );
            }
        }
    };
    put(HWND_BOTTOM);
    let r = f();
    put(crate::taskbar::unfinished().unwrap_or(HWND_TOPMOST));
    r
}

/// Forgets windows that no longer exist.
pub fn prune() {
    RECEIVER.with(|r| {
        if let Some(r) = r.borrow_mut().as_mut() {
            r.map
                .retain(|&h, _| unsafe { IsWindow(Some(HWND(h as *mut _))) }.as_bool());
        }
    });
}

unsafe extern "system" fn recv_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if msg == MSG_STATE || msg == MSG_VALUE {
        let notify = RECEIVER.with(|r| {
            let mut b = r.borrow_mut();
            let r = b.as_mut()?;
            let p = r.map.entry(wp.0 as isize).or_default();
            let before = *p;
            if msg == MSG_STATE {
                p.state = lp.0 as u32;
            } else {
                p.value = (lp.0 as u32 & 0xFFFF) as f32 / 65535.0;
                if p.state == NONE {
                    p.state = 2; // a value without a state means normal progress
                }
            }
            let changed = before.state != p.state || (before.value - p.value).abs() >= 0.01;
            if changed && cfg!(debug_assertions) {
                kraken_core::info!(
                    "progresso da janela {:#x}: estado {} valor {:.2}",
                    wp.0,
                    p.state,
                    p.value
                );
            }
            changed.then_some(r.on_change)
        });
        if let Some(f) = notify {
            f();
        }
        return LRESULT(0);
    }
    unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
}

/// Our Shell_TrayWnd: anything that is not ours goes on to the other taskbar (explorer's), if one exists.
unsafe extern "system" fn tray_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    thread_local! {
        static FORWARDING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    }
    if msg == WM_COPYDATA || msg >= WM_USER {
        // Another shell may forward back to us: never bounce a message around.
        if FORWARDING.with(|f| f.get()) {
            return LRESULT(0);
        }
        let answer = explorer_tray(hwnd).and_then(|real| {
            FORWARDING.with(|f| f.set(true));
            let mut result = 0usize;
            let got = unsafe {
                SendMessageTimeoutW(
                    real,
                    msg,
                    wp,
                    lp,
                    SMTO_ABORTIFHUNG | SMTO_NORMAL,
                    200,
                    Some(&mut result),
                )
            };
            FORWARDING.with(|f| f.set(false));
            (got.0 != 0).then_some(result as isize)
        });
        if msg == WM_COPYDATA
            && let Some(block) = unsafe { notify_block(lp) }
        {
            return LRESULT(crate::tray::heard(block, answer));
        }
        return LRESULT(answer.unwrap_or(0));
    }
    unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
}

/// The bytes of a call of `Shell_NotifyIcon`, if that is what came. Windows copied them to this
/// process, where they stay until the message is answered.
unsafe fn notify_block<'a>(lp: LPARAM) -> Option<&'a [u8]> {
    let d = unsafe { (lp.0 as *const COPYDATASTRUCT).as_ref()? };
    (d.dwData == crate::tray::NOTIFY && !d.lpData.is_null())
        .then(|| unsafe { std::slice::from_raw_parts(d.lpData as *const u8, d.cbData as usize) })
}

/// Explorer's taskbar: the one with the clock inside, so that a second kraken (the tests open
/// one) is not taken for it.
fn explorer_tray(ours: HWND) -> Option<HWND> {
    thread_local! {
        /// Apps change their icons often: the window is only looked for again when it is gone.
        static LAST: Cell<HWND> = const { Cell::new(HWND(std::ptr::null_mut())) };
    }
    let clock =
        |h: HWND| unsafe { FindWindowExW(Some(h), None, windows::core::w!("TrayNotifyWnd"), None) };
    if !LAST.get().is_invalid() && clock(LAST.get()).is_ok() {
        return Some(LAST.get());
    }
    struct Find {
        ours: HWND,
        found: Vec<HWND>,
    }
    unsafe extern "system" fn each(h: HWND, l: LPARAM) -> BOOL {
        let f = unsafe { &mut *(l.0 as *mut Find) };
        if h != f.ours && crate::apps::class_name(h) == "Shell_TrayWnd" {
            f.found.push(h);
        }
        BOOL(1)
    }
    let mut f = Find {
        ours,
        found: Vec::new(),
    };
    unsafe {
        let _ = EnumWindows(Some(each), LPARAM(&mut f as *mut _ as isize));
    }
    let real = f.found.iter().copied().find(|&h| clock(h).is_ok());
    if let Some(h) = real {
        LAST.set(h);
    }
    real.or(f.found.first().copied())
}
