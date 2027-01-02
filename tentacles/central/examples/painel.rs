//! The Central alone, to try it without touching the kraken that is running:
//! `cargo run -p kraken-central --example painel`. `-- --sair` closes it, `-- --com-gpu` makes the graphics card and the glass first.

use kraken_core::Tentacle;
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
};
use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, GetMessageW, MSG, TranslateMessage,
};

/// The memory that only this program uses.
fn memory() -> usize {
    use windows::Win32::System::ProcessStatus::{
        K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS_EX2,
    };
    use windows::Win32::System::Threading::GetCurrentProcess;
    let mut m = PROCESS_MEMORY_COUNTERS_EX2::default();
    m.cb = size_of_val(&m) as u32;
    unsafe {
        let _ = K32GetProcessMemoryInfo(GetCurrentProcess(), (&raw mut m).cast(), m.cb);
    }
    m.PrivateWorkingSetSize / 1024
}

fn main() -> windows::core::Result<()> {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    }
    // A flag written wrong must not turn on a whole second Central.
    const FLAGS: [&str; 8] = [
        "--sair",
        "--com-gpu",
        "--com-bandeja",
        "--com-ilha",
        "--sem-notificacoes",
        "--sondar",
        "--ler",
        "--foto",
    ];
    if let Some(wrong) =
        std::env::args().find(|a| a.starts_with("--") && !FLAGS.contains(&a.as_str()))
    {
        eprintln!("não conheço {wrong}; existem: {}", FLAGS.join(", "));
        return Ok(());
    }
    if std::env::args().nth(1).as_deref() == Some("--sair") {
        kraken_central::ask_running_to_quit();
        return Ok(());
    }
    // `--com-gpu`: the graphics card and the glass already exist, as inside kraken (the bars
    // made them), so that what is left is the cost of the Central alone.
    if std::env::args().any(|a| a == "--sem-notificacoes") {
        kraken_central::pretend_no_notifications();
    }
    if std::env::args().nth(1).as_deref() == Some("--sondar") {
        print!("{}", kraken_central::probe());
        return Ok(());
    }
    // `--ler <imagem>`: the text of a picture file, how long it takes and what it leaves in memory.
    if std::env::args().nth(1).as_deref() == Some("--ler") {
        let file = std::env::args().nth(2).unwrap_or_default();
        println!("memória antes: {} KB", memory());
        for _ in 0..3 {
            let at = std::time::Instant::now();
            let text = kraken_central::read_picture(&file)?;
            println!("{:?}, memória {} KB", at.elapsed(), memory());
            println!("{}", text.as_deref().unwrap_or("(sem texto)"));
        }
        std::thread::sleep(std::time::Duration::from_secs(10));
        println!("memória depois de 10 s: {} KB", memory());
        return Ok(());
    }
    // `--foto <arquivo.bmp> [pagina] [altura] [escala]`: a picture of the panel, with nothing on
    // the screen.
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().is_some_and(|a| a == "--foto") {
        let at = |i: usize, or: &str| args.get(i).cloned().unwrap_or_else(|| or.into());
        let height = at(3, "1390").parse().unwrap_or(1390);
        let scale = at(4, "1.25").parse().unwrap_or(1.25);
        let r = kraken_central::photo(&at(1, "painel.bmp"), &at(2, ""), height, scale);
        // Let go here: at the very end of the process Direct2D no longer takes it well (0x87A).
        kraken_dock::gpu::Gpu::forget();
        return r;
    }
    let _warm = std::env::args().any(|a| a == "--com-gpu").then(|| {
        // The bars also draw text with this font, so Windows has it loaded already.
        let text = (|| -> windows::core::Result<_> {
            use windows::Win32::Graphics::DirectWrite::*;
            let dw: IDWriteFactory = unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)? };
            let name = kraken_core::win::WideStr::new("Segoe UI Variable Text");
            let loc = kraken_core::win::WideStr::new("pt-BR");
            let f = unsafe {
                dw.CreateTextFormat(
                    name.pcwstr(),
                    None,
                    DWRITE_FONT_WEIGHT_SEMI_BOLD,
                    DWRITE_FONT_STYLE_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    17.0,
                    loc.pcwstr(),
                )?
            };
            let wide: Vec<u16> = "Notificações".encode_utf16().collect();
            let l = unsafe { dw.CreateTextLayout(&wide, &f, 100.0, 30.0)? };
            Ok((dw, f, l))
        })();
        (
            kraken_dock::gpu::Gpu::shared(),
            kraken_dock::glass::Composer::new(),
            text,
        )
    });
    // `--com-bandeja`: hears the icons of the apps, which inside kraken the taskbar does.
    let hears = std::env::args().any(|a| a == "--com-bandeja");
    if hears {
        kraken_dock::progress::start(|| {});
    }
    // `--com-ilha`: offers what needs the island (silence), as if it were here.
    if std::env::args().any(|a| a == "--com-ilha") {
        kraken_core::quiet::set_shower(kraken_core::quiet::Shower::Kraken);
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
    if hears {
        kraken_dock::progress::stop();
    }
    kraken_dock::gpu::Gpu::forget();
    Ok(())
}
