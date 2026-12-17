//! The top bar and the island without the rest of kraken:
//! `cargo run -p kraken-island --example ilha`. `-- --sair` closes it. `-- --desenhar pasta`
//! writes a picture of every scene (raw BGRA, with the size in the name).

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
    let args: Vec<String> = std::env::args().collect();
    match args.get(1).map(String::as_str) {
        Some("--sair") => {
            kraken_island::ask_running_to_quit();
            return Ok(());
        }
        Some("--desenhar") => {
            let folder = args.get(2).map_or(".", String::as_str);
            for (i, (w, h, px)) in kraken_island::samples(2.0)?.into_iter().enumerate() {
                let name = format!("{folder}/ilha-{i:02}-{w}x{h}.bgra");
                std::fs::write(name, px).expect("a pasta precisa existir");
            }
            return Ok(());
        }
        _ => {}
    }
    std::panic::set_hook(Box::new(|p| {
        eprintln!("{p}");
        kraken_topbar::restore_work_area();
    }));
    let mut bar = kraken_topbar::TopBar;
    let mut island = kraken_island::Island;
    bar.enable()?;
    island.enable()?;
    let mut msg = MSG::default();
    while unsafe { GetMessageW(&mut msg, None, 0, 0) }.as_bool() {
        unsafe {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    island.disable();
    bar.disable();
    kraken_dock::gpu::Gpu::forget();
    Ok(())
}
