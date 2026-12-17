//! The watcher: opens kraken and waits for it. If kraken falls or freezes it opens it again, and
//! when that keeps happening it gives Windows its own pieces back. It is a program apart because
//! nothing inside a frozen program can save it.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod falls;

use std::os::windows::io::AsRawHandle;
use std::path::PathBuf;
use std::process::{Child, Command};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::{Duration, Instant};

use falls::{Falls, Next};
use kraken_core::win::WideStr;
use kraken_core::{WATCHER_MUTEX, error, info};
use windows::Win32::Foundation::{
    ERROR_ALREADY_EXISTS, GetLastError, HANDLE, HWND, LPARAM, LRESULT, WAIT_OBJECT_0, WPARAM,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::{CreateMutexW, INFINITE};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, RegisterHotKey, VK_ESCAPE,
};
use windows::Win32::UI::WindowsAndMessaging::*;

/// Window of kraken that only answers: it exists as long as the message loop does.
const EARS: &str = "KrakenEars";
const CHECK_MS: u32 = 5000;
/// After it did not answer once, ask again sooner.
const CHECK_AGAIN_MS: u32 = 1000;
const ANSWER_MS: u32 = 1500;
/// In a row. With the waits above, between seven and twelve seconds frozen.
const MISSES: u32 = 3;
/// How long a kraken that was asked to close gets.
const CLOSING: Duration = Duration::from_secs(3);
const HOTKEY: i32 = 1;

static CHECK: AtomicBool = AtomicBool::new(false);
static PANIC: AtomicBool = AtomicBool::new(false);
static LEAVING: AtomicBool = AtomicBool::new(false);
static MISSED: AtomicU32 = AtomicU32::new(0);

enum End {
    /// Asked to close.
    Closed,
    Fell(i32),
    Frozen,
    /// The emergency shortcut.
    Panic,
    /// Windows is closing the session.
    Session,
}

fn main() {
    if std::env::args().any(|a| a == "--versao") {
        println!("vigia {}", env!("CARGO_PKG_VERSION"));
        return;
    }
    let _single = unsafe { CreateMutexW(None, true, WideStr::new(WATCHER_MUTEX).pcwstr()) };
    if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
        return;
    }
    let exe = std::env::current_exe().unwrap_or_default();
    let kraken = exe.with_file_name("kraken.exe");
    let window = make_window()
        .inspect_err(|e| error!("vigia: sem janela, não percebe travamentos ({e})"))
        .unwrap_or_default();
    let mut falls = Falls::default();
    loop {
        let mut child = match Command::new(&kraken).spawn() {
            Ok(c) => c,
            Err(e) => {
                error!("vigia: não consegui abrir o Kraken: {e}");
                return;
            }
        };
        let why = match watch(&mut child, window) {
            End::Closed | End::Session => return,
            End::Panic => {
                info!("vigia: atalho de emergência, devolvendo a barra do Windows");
                run(&kraken, "--sair");
                if !ended_in(&mut child, CLOSING) {
                    stop(&mut child);
                    run(&kraken, "--restaurar");
                }
                return;
            }
            End::Frozen => {
                stop(&mut child);
                "travou".to_string()
            }
            End::Fell(code) => format!("caiu (código {code:#x})"),
        };
        match falls.fell(Instant::now()) {
            Next::OpenAgain => info!("vigia: o Kraken {why}, abrindo de novo"),
            Next::GiveUp => {
                error!("vigia: o Kraken {why} de novo, devolvendo a barra do Windows");
                run(&kraken, "--restaurar");
                tell();
                return;
            }
        }
    }
}

/// Waits for kraken to end, or for a reason to end it.
fn watch(child: &mut Child, window: HWND) -> End {
    let handle = HANDLE(child.as_raw_handle());
    MISSED.store(0, Ordering::Relaxed);
    unsafe { SetTimer(Some(window), 1, CHECK_MS, None) };
    loop {
        let woke =
            unsafe { MsgWaitForMultipleObjects(Some(&[handle]), false, INFINITE, QS_ALLINPUT) };
        if woke == WAIT_OBJECT_0 {
            let code = child.wait().ok().and_then(|s| s.code()).unwrap_or(-1);
            // Windows ends the programs in any order.
            if LEAVING.load(Ordering::Relaxed) || unsafe { GetSystemMetrics(SM_SHUTTINGDOWN) } != 0
            {
                return End::Session;
            }
            return if code == 0 {
                End::Closed
            } else {
                End::Fell(code)
            };
        }
        let mut msg = MSG::default();
        while unsafe { PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE) }.as_bool() {
            unsafe { DispatchMessageW(&msg) };
        }
        if LEAVING.load(Ordering::Relaxed) {
            return End::Session;
        }
        if PANIC.swap(false, Ordering::Relaxed) {
            return End::Panic;
        }
        if CHECK.swap(false, Ordering::Relaxed) {
            let missed = if answers(child.id()) {
                MISSED.store(0, Ordering::Relaxed);
                0
            } else {
                MISSED.fetch_add(1, Ordering::Relaxed) + 1
            };
            if missed >= MISSES {
                return End::Frozen;
            }
            let next = if missed > 0 { CHECK_AGAIN_MS } else { CHECK_MS };
            unsafe { SetTimer(Some(window), 1, next, None) };
        }
    }
}

/// Whether the message loop of kraken goes round. Also true while there is nobody to ask: it may
/// still be opening.
fn answers(pid: u32) -> bool {
    let Some(ears) = ears_of(pid) else {
        return true;
    };
    let flags = SMTO_BLOCK;
    let (wp, lp) = (WPARAM(0), LPARAM(0));
    unsafe { SendMessageTimeoutW(ears, WM_NULL, wp, lp, flags, ANSWER_MS, None) }.0 != 0
}

fn ears_of(pid: u32) -> Option<HWND> {
    let class = WideStr::new(EARS);
    let mut last = None;
    loop {
        let ears = unsafe { FindWindowExW(Some(HWND_MESSAGE), last, class.pcwstr(), None) }.ok()?;
        let mut owner = 0;
        unsafe { GetWindowThreadProcessId(ears, Some(&mut owner)) };
        if owner == pid {
            return Some(ears);
        }
        last = Some(ears);
    }
}

fn ended_in(child: &mut Child, wait: Duration) -> bool {
    let start = Instant::now();
    while start.elapsed() < wait {
        if !matches!(child.try_wait(), Ok(None)) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    false
}

fn stop(child: &mut Child) {
    let _ = child.kill();
    let _ = child.wait();
}

/// Asks the kraken program for one thing, and waits for it.
fn run(kraken: &PathBuf, what: &str) {
    if let Err(e) = Command::new(kraken).arg(what).status() {
        error!("vigia: {what} falhou: {e}");
    }
}

fn tell() {
    let text = WideStr::new(
        "O Kraken fechou sozinho três vezes seguidas, então a barra do Windows voltou.\n\n\
         Ele abre de novo na próxima vez que você entrar no Windows. O motivo fica anotado em \
         %LOCALAPPDATA%\\kraken\\kraken.log.",
    );
    let title = WideStr::new("Kraken");
    unsafe {
        MessageBoxW(
            None,
            text.pcwstr(),
            title.pcwstr(),
            MB_OK | MB_ICONWARNING | MB_SETFOREGROUND,
        )
    };
}

/// Not a message-only window: those are not told when the session ends.
fn make_window() -> windows::core::Result<HWND> {
    let class = WideStr::new("KrakenVigia");
    unsafe {
        let instance = GetModuleHandleW(None)?;
        RegisterClassW(&WNDCLASSW {
            lpfnWndProc: Some(wndproc),
            hInstance: instance.into(),
            lpszClassName: class.pcwstr(),
            ..Default::default()
        });
        let hwnd = CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            class.pcwstr(),
            class.pcwstr(),
            WS_POPUP,
            0,
            0,
            0,
            0,
            None,
            None,
            Some(instance.into()),
            None,
        )?;
        let keys = MOD_CONTROL | MOD_ALT | MOD_SHIFT | MOD_NOREPEAT;
        if let Err(e) = RegisterHotKey(Some(hwnd), HOTKEY, keys, VK_ESCAPE.0 as u32) {
            error!("vigia: atalho de emergência indisponível ({e})");
        }
        Ok(hwnd)
    }
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_TIMER => CHECK.store(true, Ordering::Relaxed),
        WM_HOTKEY => PANIC.store(true, Ordering::Relaxed),
        // Waking up is slow for everybody: count again.
        WM_POWERBROADCAST => {
            MISSED.store(0, Ordering::Relaxed);
            return LRESULT(1);
        }
        WM_ENDSESSION if wp.0 != 0 => LEAVING.store(true, Ordering::Relaxed),
        _ => return unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
    LRESULT(0)
}
