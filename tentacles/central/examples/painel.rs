//! The Central alone, to try it without touching the kraken that is running:
//! `cargo run -p kraken-central --example painel`. `-- --sair` closes it.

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
    if std::env::args().nth(1).as_deref() == Some("--sair") {
        kraken_central::ask_running_to_quit();
        return Ok(());
    }
    let mut central = kraken_central::Central;
    central.enable()?;
    let mut msg = MSG::default();
    while unsafe { GetMessageW(&mut msg, None, 0, 0) }.as_bool() {
        unsafe {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    central.disable();
    kraken_dock::gpu::Gpu::forget();
    Ok(())
}
