//! The top bar alone, to try it without touching the kraken that is running:
//! `cargo run -p kraken-topbar --example barra`. `-- --sair` closes it, `-- --restaurar` gives
//! back the space it took if it was killed.

use kraken_core::Tentacle;
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
};
use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, GetMessageW, MSG, TranslateMessage,
};

fn main() -> windows::core::Result<()> {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    }
    match std::env::args().nth(1).as_deref() {
        Some("--sair") => {
            kraken_topbar::ask_running_to_quit();
            return Ok(());
        }
        Some("--restaurar") => {
            kraken_topbar::restore_work_area();
            return Ok(());
        }
        _ => {}
    }
    std::panic::set_hook(Box::new(|p| {
        eprintln!("{p}");
        kraken_topbar::restore_work_area();
    }));
    // `--com-progresso`: next to the taskbar's own Shell_TrayWnd, as inside kraken.
    if std::env::args().any(|a| a == "--com-progresso") {
        kraken_dock::progress::start(|| {});
    }
    // `--avisos 3`: shows those notices (bits of alerts::Set) instead of the real ones.
    let mut args = std::env::args();
    while let Some(a) = args.next() {
        if a == "--avisos" {
            kraken_topbar::pretend_alerts(args.next().and_then(|v| v.parse().ok()).unwrap_or(0));
        }
    }
    let mut bar = kraken_topbar::TopBar;
    bar.enable()?;
    let mut msg = MSG::default();
    while unsafe { GetMessageW(&mut msg, None, 0, 0) }.as_bool() {
        unsafe {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    bar.disable();
    kraken_dock::gpu::Gpu::forget();
    kraken_dock::progress::stop();
    Ok(())
}
