//! The apps that run in the background with an icon near the clock. Windows 11 keeps a list of
//! every program that ever put an icon there (`NotifyIconSettings`); the ones of that list that
//! are running now are the ones shown. The person chooses which appear and in which order. A
//! click is the click on the icon of the app (`kraken_dock::tray`), and what else can be done to
//! one is what the taskbar does, with the same code. Closing ends the process, so it is never
//! offered for the system, for Explorer, for Kraken, or for Claude.

use std::path::Path;
use std::sync::{Arc, Mutex};

use kraken_core::win::WideStr;
use kraken_dock::actions;
use kraken_dock::apps::AppGroup;
use windows::Win32::Foundation::{CloseHandle, HANDLE, HWND, LPARAM, SIZE, WPARAM};
use windows::Win32::Graphics::Gdi::{DeleteObject, HGDIOBJ};
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS_EX2};
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_READ, RRF_RT_REG_SZ, RegCloseKey, RegEnumKeyExW, RegGetValueW,
    RegOpenKeyExW,
};
use windows::Win32::System::Threading::{
    OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_TERMINATE,
    QueryFullProcessImageNameW, TerminateProcess,
};
use windows::Win32::UI::Shell::{
    IShellItemImageFactory, SHCreateItemFromParsingName, SIIGBF_BIGGERSIZEOK, SIIGBF_ICONONLY,
};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;
use windows::core::PWSTR;

use crate::WM_APPS;
use crate::notify::{ICON, Icon};

#[derive(Clone, PartialEq, Debug)]
pub struct App {
    /// File name in lower case: what the choices are kept by.
    pub exe: String,
    pub path: String,
    pub name: String,
    pub icon: Option<Arc<Icon>>,
    pub pids: Vec<u32>,
    /// Memory that is only of this app, in bytes, all its processes together.
    pub weight: u64,
}

/// "85 MB", "1,2 GB".
pub fn weight(bytes: u64) -> String {
    let mb = bytes as f64 / (1024.0 * 1024.0);
    if mb < 1000.0 {
        format!("{mb:.0} MB")
    } else {
        format!("{:.1} GB", mb / 1024.0).replace('.', ",")
    }
}

/// What the person chose: the apps that stay out, and the order of all.
#[derive(Clone, Default, PartialEq, Debug)]
pub struct Prefs {
    pub hidden: Vec<String>,
    pub order: Vec<String>,
}

fn file() -> std::path::PathBuf {
    kraken_core::log::data_dir().join("central-apps.txt")
}

impl Prefs {
    pub fn load() -> Self {
        let mut p = Prefs::default();
        if let Ok(text) = std::fs::read_to_string(file()) {
            for line in text.lines() {
                if let Some(e) = line.strip_prefix("oculto ") {
                    p.hidden.push(e.to_string());
                } else if let Some(e) = line.strip_prefix("ordem ") {
                    p.order.push(e.to_string());
                }
            }
        }
        p
    }

    pub fn save(&self) {
        let mut text = String::new();
        for e in &self.order {
            text.push_str(&format!("ordem {e}\n"));
        }
        for e in &self.hidden {
            text.push_str(&format!("oculto {e}\n"));
        }
        let _ = std::fs::write(file(), text);
    }

    pub fn shown(&self, exe: &str) -> bool {
        !self.hidden.iter().any(|h| h == exe)
    }
}

/// Puts the apps in the order that the person chose; the new ones go to the end.
pub fn sort(apps: &mut [App], prefs: &Prefs) {
    apps.sort_by_key(|a| {
        prefs
            .order
            .iter()
            .position(|o| *o == a.exe)
            .unwrap_or(usize::MAX)
    });
}

/// What is never closed from here: the system, the desktop, Kraken itself and Claude.
pub fn protected(path: &str) -> bool {
    let lower = path.to_lowercase();
    let exe = Path::new(&lower)
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let windir = std::env::var("WINDIR")
        .unwrap_or_else(|_| r"C:\Windows".into())
        .to_lowercase();
    lower.starts_with(&windir)
        || exe == "explorer.exe"
        || exe.starts_with("kraken")
        || exe == "painel.exe"
        || exe == "claude.exe"
        || exe == "claude-code.exe"
        || exe.starts_with("claude")
        || exe == "svchost.exe"
        || exe == "dwm.exe"
        || exe == "csrss.exe"
        || exe == "winlogon.exe"
        || exe == "services.exe"
        || exe == "lsass.exe"
        || exe == "securityhealthsystray.exe"
        || exe == "ctfmon.exe"
}

// ---------------------------------------------------------------- reading

/// What the thread found, until the window takes it.
pub static FOUND: Mutex<Option<Vec<App>>> = Mutex::new(None);

pub fn take() -> Option<Vec<App>> {
    FOUND.lock().unwrap_or_else(|e| e.into_inner()).take()
}

/// Reads the list in a thread (it opens every process once) and tells the window.
pub fn spawn(notify: HWND) {
    let tell = notify.0 as isize;
    let _ = std::thread::Builder::new()
        .name("central-apps".into())
        .spawn(move || {
            // The icons are read through COM. Without this the thread would live on the one
            // another thread started, which can end in the middle of the reading.
            unsafe {
                let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            }
            let apps = running();
            // The icons of who was already open when kraken started: asked for once, so that a
            // click here is the click on the icon.
            let pids: Vec<u32> = apps.iter().flat_map(|a| a.pids.iter().copied()).collect();
            kraken_dock::tray::ask(&pids);
            *FOUND.lock().unwrap_or_else(|e| e.into_inner()) = Some(apps);
            unsafe {
                let _ = PostMessageW(Some(HWND(tell as *mut _)), WM_APPS, WPARAM(0), LPARAM(0));
                CoUninitialize();
            }
        });
}

fn string(key: HKEY, name: &str) -> Option<String> {
    let mut buf = [0u16; 520];
    let mut size = (buf.len() * 2) as u32;
    unsafe {
        RegGetValueW(
            key,
            None,
            WideStr::new(name).pcwstr(),
            RRF_RT_REG_SZ,
            None,
            Some(buf.as_mut_ptr() as *mut _),
            Some(&mut size),
        )
    }
    .is_ok()
    .then(|| {
        let end = buf.iter().position(|c| *c == 0).unwrap_or(buf.len());
        String::from_utf16_lossy(&buf[..end])
    })
}

/// The file names of the programs that have put an icon near the clock.
fn with_icon() -> Vec<String> {
    let mut out = Vec::new();
    unsafe {
        let mut root = HKEY::default();
        let path = WideStr::new(r"Control Panel\NotifyIconSettings");
        if RegOpenKeyExW(HKEY_CURRENT_USER, path.pcwstr(), None, KEY_READ, &mut root).is_err() {
            return out;
        }
        let mut name = [0u16; 128];
        for i in 0.. {
            let mut len = name.len() as u32;
            let at = Some(PWSTR(name.as_mut_ptr()));
            if RegEnumKeyExW(root, i, at, &mut len, None, None, None, None).0 != 0 {
                break;
            }
            let mut sub = HKEY::default();
            let child = WideStr::new(&String::from_utf16_lossy(&name[..len as usize]));
            if RegOpenKeyExW(root, child.pcwstr(), None, KEY_READ, &mut sub).is_ok() {
                if let Some(p) = string(sub, "ExecutablePath")
                    && let Some(f) = Path::new(&p.replace('/', "\\"))
                        .file_name()
                        .map(|f| f.to_string_lossy().to_lowercase())
                    && !out.contains(&f)
                {
                    out.push(f);
                }
                let _ = RegCloseKey(sub);
            }
        }
        let _ = RegCloseKey(root);
    }
    out
}

/// The memory that only this process uses (the total also counts files shared by all).
fn weight_of(process: HANDLE) -> u64 {
    let mut m = PROCESS_MEMORY_COUNTERS_EX2 {
        cb: size_of::<PROCESS_MEMORY_COUNTERS_EX2>() as u32,
        ..Default::default()
    };
    let cb = m.cb;
    let got = unsafe { K32GetProcessMemoryInfo(process, &mut m as *mut _ as *mut _, cb) };
    if got.as_bool() {
        m.PrivateWorkingSetSize as u64
    } else {
        0
    }
}

/// Every process of the person, as (file name in lower case, id, full path).
pub(crate) fn processes() -> Vec<(String, u32, String)> {
    let mut out = Vec::new();
    unsafe {
        let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return out;
        };
        let mut e = PROCESSENTRY32W {
            dwSize: size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut more = Process32FirstW(snap, &mut e).is_ok();
        while more {
            if let Ok(h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, e.th32ProcessID) {
                let mut buf = [0u16; 1024];
                let mut len = buf.len() as u32;
                if QueryFullProcessImageNameW(
                    h,
                    PROCESS_NAME_WIN32,
                    PWSTR(buf.as_mut_ptr()),
                    &mut len,
                )
                .is_ok()
                {
                    let path = String::from_utf16_lossy(&buf[..len as usize]);
                    let file = Path::new(&path)
                        .file_name()
                        .map(|f| f.to_string_lossy().to_lowercase())
                        .unwrap_or_default();
                    out.push((file, e.th32ProcessID, path));
                }
                let _ = CloseHandle(h);
            }
            more = Process32NextW(snap, &mut e).is_ok();
        }
        let _ = CloseHandle(snap);
    }
    out
}

pub fn running() -> Vec<App> {
    let wanted = with_icon();
    let all = processes();
    let mut apps: Vec<App> = Vec::new();
    for (file, pid, path) in all {
        if !wanted.contains(&file) || protected(&path) {
            continue;
        }
        let own = unsafe {
            OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).map_or(0, |h| {
                let own = weight_of(h);
                let _ = CloseHandle(h);
                own
            })
        };
        match apps.iter_mut().find(|a| a.exe == file) {
            Some(a) => {
                a.pids.push(pid);
                a.weight += own;
            }
            None => apps.push(App {
                weight: own,
                name: kraken_core::names::of(&path),
                icon: icon(&path),
                exe: file,
                path,
                pids: vec![pid],
            }),
        }
    }
    apps.sort_by_key(|a| a.name.to_lowercase());
    apps
}

pub(crate) fn icon(path: &str) -> Option<Arc<Icon>> {
    unsafe {
        let item: IShellItemImageFactory =
            SHCreateItemFromParsingName(WideStr::new(path).pcwstr(), None).ok()?;
        let side = SIZE {
            cx: ICON as i32,
            cy: ICON as i32,
        };
        let bitmap = item
            .GetImage(side, SIIGBF_ICONONLY | SIIGBF_BIGGERSIZEOK)
            .ok()?;
        let px = crate::notify::pixels(bitmap);
        let _ = DeleteObject(HGDIOBJ(bitmap.0));
        let (px, _) = px?;
        let id = px.iter().fold(0xcbf2_9ce4_8422_2325u64, |h, b| {
            (h ^ *b as u64).wrapping_mul(0x100_0000_01b3)
        });
        Some(Arc::new(Icon { px, id }))
    }
}

// ---------------------------------------------------------------- acting

/// The app as the taskbar knows it.
fn group(app: &App) -> AppGroup {
    AppGroup {
        exe: app.path.clone(),
        pids: app.pids.clone(),
        windows: kraken_dock::apps::windows_of(&app.path),
    }
}

/// Brings the window of the app to the front; an app that has none open is started again, which
/// most of them take as "show yourself".
pub fn open(app: &App) {
    actions::activate(&group(app), false);
}

/// Opens the folder where the program is.
pub fn place(app: &App) {
    actions::open_file_location(&group(app));
}

/// Closes the app and opens it again. One with no window cannot be asked to close: it is ended,
/// which is why the menu asks twice.
pub fn restart(app: &App) {
    let g = group(app);
    if !g.windows.is_empty() {
        actions::restart(&g);
    } else if close(app) {
        actions::open(&g);
    }
}

/// Ends every process of the app. Without a warning to the app: whatever it had not saved is
/// lost, which is why the menu asks twice.
pub fn close(app: &App) -> bool {
    if protected(&app.path) {
        return false;
    }
    let me = std::process::id();
    let mut all = true;
    for pid in &app.pids {
        if *pid == me {
            continue;
        }
        unsafe {
            match OpenProcess(PROCESS_TERMINATE, false, *pid) {
                Ok(h) => {
                    all &= TerminateProcess(h, 1).is_ok();
                    let _ = CloseHandle(h);
                }
                Err(_) => all = false,
            }
        }
    }
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_system_the_desktop_kraken_and_claude_are_never_closed() {
        for p in [
            r"C:\Windows\explorer.exe",
            r"C:\Windows\System32\svchost.exe",
            r"C:\Users\x\AppData\Local\kraken\kraken.exe",
            r"C:\Users\x\AppData\Local\AnthropicClaude\app-1\claude.exe",
            r"D:\tools\Explorer.EXE",
        ] {
            assert!(protected(p), "{p}");
        }
        assert!(!protected(r"C:\Program Files\Discord\Discord.exe"));
    }

    #[test]
    fn the_chosen_order_wins_and_the_new_ones_come_last() {
        let mk = |e: &str| App {
            exe: e.into(),
            path: e.into(),
            name: e.into(),
            icon: None,
            pids: vec![],
            weight: 0,
        };
        let mut apps = vec![mk("a.exe"), mk("b.exe"), mk("c.exe")];
        let prefs = Prefs {
            hidden: vec![],
            order: vec!["c.exe".into(), "a.exe".into()],
        };
        sort(&mut apps, &prefs);
        let names: Vec<_> = apps.iter().map(|a| a.exe.as_str()).collect();
        assert_eq!(names, ["c.exe", "a.exe", "b.exe"]);
    }

    #[test]
    fn the_weight_is_short_to_read() {
        assert_eq!(weight(85 * 1024 * 1024), "85 MB");
        assert_eq!(weight(1_288_490_189), "1,2 GB");
    }

    /// Closes a copy of a harmless program that this test started itself.
    #[test]
    fn close_ends_the_process_of_the_app() {
        let src =
            std::path::Path::new(&std::env::var("WINDIR").unwrap()).join(r"System32\PING.EXE");
        let dir = std::env::temp_dir().join("kraken-central-test");
        let _ = std::fs::create_dir_all(&dir);
        let exe = dir.join("fakeapp.exe");
        std::fs::copy(src, &exe).unwrap();
        let mut child = std::process::Command::new(&exe)
            .args(["-n", "30", "127.0.0.1"])
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap();
        let app = App {
            exe: "fakeapp.exe".into(),
            path: exe.to_string_lossy().into_owned(),
            name: "fakeapp".into(),
            icon: None,
            pids: vec![child.id()],
            weight: 0,
        };
        assert!(close(&app));
        assert!(child.wait().is_ok());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
