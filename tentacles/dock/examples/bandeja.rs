//! The icons near the clock, tried with nothing on the screen: this program takes the place of
//! the taskbar for a few seconds, another copy of it (`--app`) puts an icon there, and what
//! it hears of a click is written. `cargo run -p kraken-dock --example bandeja`.
//! `-- --antigo`: the same with an icon of the first version, which hears in another way.
//! `-- --app --fica`: only the app, for 50 seconds, to click on it from the Central.
//! `-- --de discord.exe`: asks an app that is open to put its icon again and says if it came.

use std::cell::Cell;
use std::process::Command;
use std::time::{Duration, Instant};

use kraken_core::win::WideStr;
use kraken_dock::tray::{self, Click};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::ProcessStatus::K32EnumProcesses;
use windows::Win32::UI::Shell::{
    NIF_ICON, NIF_MESSAGE, NIM_ADD, NIM_DELETE, NIM_SETVERSION, NOTIFYICONDATAW, Shell_NotifyIconW,
};
use windows::Win32::UI::WindowsAndMessaging::*;

const OLD: u32 = WM_APP + 1;
const NEW: u32 = WM_APP + 2;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().is_some_and(|a| a == "--app") {
        return app();
    }
    kraken_dock::progress::start(|| {});
    if args.first().is_some_and(|a| a == "--de") {
        for exe in &args[1..] {
            let pids = pids(exe);
            tray::ask(&pids);
            wait(Duration::from_secs(2), || tray::of(&pids).is_some());
            println!("{exe}: {} processos, {:?}", pids.len(), tray::of(&pids));
        }
    } else {
        let me = std::env::current_exe().expect("este programa");
        let mut child = Command::new(me)
            .arg("--app")
            .args(&args)
            .spawn()
            .expect("a outra cópia");
        let pid = [child.id()];
        wait(Duration::from_secs(5), || tray::of(&pid).is_some());
        // The version comes in a call after the icon.
        wait(Duration::from_millis(300), || false);
        for click in [Click::Left, Click::Double, Click::Menu] {
            let Some(icon) = tray::of(&pid) else {
                println!("o ícone não chegou");
                break;
            };
            println!("{click:?} em {icon:?}");
            tray::click(&icon, click);
            wait(Duration::from_millis(300), || false);
        }
        wait(Duration::from_secs(4), || tray::of(&pid).is_none());
        let _ = child.wait();
        println!("depois de o app tirar o ícone: {:?}", tray::of(&pid));
    }
    kraken_dock::progress::stop();
}

fn pids(exe: &str) -> Vec<u32> {
    let mut all = vec![0u32; 4096];
    let mut used = 0;
    unsafe {
        let _ = K32EnumProcesses(all.as_mut_ptr(), (all.len() * 4) as u32, &mut used);
    }
    all.truncate(used as usize / 4);
    all.retain(|&p| {
        kraken_dock::apps::process_path(p).is_some_and(|f| {
            f.to_lowercase()
                .ends_with(&format!("\\{}", exe.to_lowercase()))
        })
    });
    all
}

/// Answers messages until it is so, or the time is over.
fn wait(most: Duration, so: impl Fn() -> bool) {
    let start = Instant::now();
    while start.elapsed() < most && !so() {
        let mut msg = MSG::default();
        while unsafe { PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE) }.as_bool() {
            unsafe { DispatchMessageW(&msg) };
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

thread_local! {
    static ICON: Cell<Option<NOTIFYICONDATAW>> = const { Cell::new(None) };
}

/// Puts the icon and says which version it speaks, as the apps do.
fn put(d: &NOTIFYICONDATAW) {
    let call = |what| unsafe { Shell_NotifyIconW(what, d) }.as_bool();
    println!("  app: pôs o ícone: {}", call(NIM_ADD));
    println!("  app: versão: {}", call(NIM_SETVERSION));
}

fn app() {
    let class = WideStr::new("KrakenBandejaTeste");
    let version = if std::env::args().any(|a| a == "--antigo") {
        0
    } else {
        4
    };
    unsafe {
        let here = GetModuleHandleW(None).unwrap_or_default();
        RegisterClassW(&WNDCLASSW {
            lpfnWndProc: Some(hear),
            hInstance: here.into(),
            lpszClassName: class.pcwstr(),
            ..Default::default()
        });
        let hwnd = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            class.pcwstr(),
            None,
            WS_POPUP,
            0,
            0,
            0,
            0,
            None,
            None,
            Some(here.into()),
            None,
        )
        .expect("a janela");
        let mut d = NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: hwnd,
            uID: 7,
            uFlags: NIF_MESSAGE | NIF_ICON,
            uCallbackMessage: if version == 4 { NEW } else { OLD },
            hIcon: LoadIconW(None, IDI_APPLICATION).unwrap_or_default(),
            ..Default::default()
        };
        d.Anonymous.uVersion = version;
        put(&d);
        ICON.set(Some(d));
        let stay = std::env::args().any(|a| a == "--fica");
        wait(Duration::from_secs(if stay { 50 } else { 3 }), || false);
        println!(
            "  app: tirou: {}",
            Shell_NotifyIconW(NIM_DELETE, &d).as_bool()
        );
    }
}

unsafe extern "system" fn hear(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let name = |e: u32| match e {
        WM_LBUTTONDOWN => "botão esquerdo desceu",
        WM_LBUTTONUP => "botão esquerdo subiu",
        WM_LBUTTONDBLCLK => "clique duplo",
        WM_RBUTTONDOWN => "botão direito desceu",
        WM_RBUTTONUP => "botão direito subiu",
        WM_CONTEXTMENU => "abrir o menu",
        WM_USER => "escolhido",
        _ => "outro",
    };
    if msg == NEW {
        let (x, y) = (wp.0 as i16, (wp.0 >> 16) as i16);
        println!(
            "  app: {} ícone {} em {x},{y}",
            name(lp.0 as u32 & 0xffff),
            lp.0 >> 16
        );
    } else if msg == unsafe { RegisterWindowMessageW(windows::core::w!("TaskbarCreated")) } {
        println!("  app: pediram o ícone de novo");
        if let Some(d) = ICON.get() {
            put(&d);
        }
    } else if msg == OLD {
        println!("  app: {} ícone {}", name(lp.0 as u32), wp.0);
    }
    unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
}
