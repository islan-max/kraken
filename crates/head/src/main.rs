//! kraken head: starts the tentacles, runs the message loop and gives Windows
//! its native pieces back on exit or crash.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use kraken_core::win::WideStr;
use kraken_core::{Tentacle, WATCHER_MUTEX, error, info};
use windows::Win32::Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, GetLastError};
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
use windows::Win32::System::Diagnostics::Debug::{SEM_NOGPFAULTERRORBOX, SetErrorMode};
use windows::Win32::System::Threading::{
    CreateMutexW, GetCurrentProcess, OpenMutexW, SYNCHRONIZATION_SYNCHRONIZE, TerminateProcess,
};
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
};
use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, GetMessageW, MSG, TranslateMessage,
};

/// The watcher is there: it decides what happens after a fall.
fn watched() -> bool {
    let name = WideStr::new(WATCHER_MUTEX);
    let open = unsafe { OpenMutexW(SYNCHRONIZATION_SYNCHRONIZE, false, name.pcwstr()) };
    open.map(|h| unsafe { CloseHandle(h) }).is_ok()
}

fn main() {
    // `kraken --restaurar`: gives the native Windows pieces back (after a crash or a kill).
    if std::env::args().any(|a| a == "--restaurar") {
        kraken_dock::restore_native_taskbar();
        kraken_topbar::restore_work_area();
        kraken_island::restore_notifications();
        return;
    }
    if std::env::args().any(|a| a == "--versao") {
        println!("kraken {}", env!("CARGO_PKG_VERSION"));
        println!("dock {}", kraken_dock::VERSION);
        println!("barra de cima {}", kraken_topbar::VERSION);
        println!("ilha {}", kraken_island::VERSION);
        println!("central {}", kraken_central::VERSION);
        println!("launchpad {}", kraken_launchpad::VERSION);
        return;
    }
    if std::env::args().any(|a| a == "--listar") {
        unsafe {
            let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        }
        kraken_dock::print_apps();
        return;
    }
    let args: Vec<String> = std::env::args().collect();
    if cfg!(debug_assertions) && args.get(1).is_some_and(|a| a == "--desenhar") {
        unsafe {
            let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        }
        let mouse = args.get(3).and_then(|v| v.parse().ok());
        let light = args.iter().any(|a| a == "claro");
        kraken_dock::render_sample(args.get(2).map_or("doca.bmp", |s| s.as_str()), mouse, light);
        return;
    }
    // `kraken --sair`: asks the running kraken to close cleanly.
    if std::env::args().any(|a| a == "--sair") {
        kraken_dock::ask_running_to_quit();
        return;
    }

    // One kraken at a time.
    let _single = unsafe { CreateMutexW(None, true, WideStr::new("kraken-head").pcwstr()) };
    if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
        return;
    }

    std::panic::set_hook(Box::new(|p| {
        error!("kraken travou: {p}");
        if watched() {
            // At once, without Windows gathering a report first: it opens again sooner.
            let _ = unsafe { TerminateProcess(GetCurrentProcess(), 101) };
        }
        kraken_dock::restore_native_taskbar();
        kraken_island::restore_notifications();
    }));
    if watched() {
        unsafe { SetErrorMode(SEM_NOGPFAULTERRORBOX) };
    }

    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    }

    info!(
        "kraken {} iniciando (barra de tarefas {}, barra de cima {}, ilha {}, central {})",
        env!("CARGO_PKG_VERSION"),
        kraken_dock::VERSION,
        kraken_topbar::VERSION,
        kraken_island::VERSION,
        kraken_central::VERSION
    );
    let mut tentacles: Vec<Box<dyn Tentacle>> = vec![
        Box::new(kraken_dock::Dock::new()),
        Box::new(kraken_topbar::TopBar),
        Box::new(kraken_island::Island),
        Box::new(kraken_central::Central),
        Box::new(kraken_launchpad::Launchpad::new()),
    ];
    for t in tentacles.iter_mut() {
        if let Err(e) = t.enable() {
            error!("não consegui ligar {}: {e}", t.name());
            t.disable();
        }
    }

    let mut msg = MSG::default();
    while unsafe { GetMessageW(&mut msg, None, 0, 0) }.as_bool() {
        unsafe {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }

    for t in tentacles.iter_mut().rev() {
        t.disable();
    }
    // Windows calls it a crash when the program ends still holding the graphics card.
    kraken_dock::gpu::Gpu::forget();
    info!("kraken encerrado");
}
