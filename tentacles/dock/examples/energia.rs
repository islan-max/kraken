//! The power screen alone, to try it without touching the kraken that is running:
//! `cargo run -p kraken-dock --example energia`. It only says what was picked; nothing is done.

use kraken_dock::glass::Composer;
use kraken_dock::gpu::Gpu;
use kraken_dock::power;
use windows::Win32::Foundation::{POINT, RECT};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MONITOR_DEFAULTTOPRIMARY, MONITORINFO, MonitorFromPoint,
};
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
};

fn main() {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    }
    let gpu = Gpu::shared().expect("placa de vídeo");
    let composer = Composer::new().ok();
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    let mon = unsafe { MonitorFromPoint(POINT::default(), MONITOR_DEFAULTTOPRIMARY) };
    let _ = unsafe { GetMonitorInfoW(mon, &mut info) };
    let rect: RECT = info.rcMonitor;
    let light = std::env::args().any(|a| a == "--claro");
    let scale = std::env::args()
        .skip_while(|a| a != "--escala")
        .nth(1)
        .and_then(|v| v.parse().ok())
        .unwrap_or(1.5);
    println!(
        "{:?}",
        power::show(&gpu, composer.as_ref(), light, scale, rect)
    );
}
