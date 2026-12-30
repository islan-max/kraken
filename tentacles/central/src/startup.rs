//! The apps that open with Windows, the same ones of the Task Manager and in the same places:
//! the two lists of the registry, the two folders and the apps of the Store. Turning one off
//! deletes nothing: Windows keeps, beside each list, whether each app may open, and only that is
//! written. Those of the whole PC need administrator. Everything runs in a thread.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use kraken_core::info;
use kraken_core::win::{WideStr, from_wide};
use windows::Win32::Foundation::{ERROR_SUCCESS, HWND, LPARAM, WPARAM};
use windows::Win32::Storage::Packaging::Appx::{
    ClosePackageInfo, FindPackagesByPackageFamily, GetPackageApplicationIds,
    OpenPackageInfoByFullName,
};
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize};
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, REG_BINARY, REG_DWORD,
    RRF_RT_REG_BINARY, RRF_RT_REG_DWORD, RRF_RT_REG_SZ, RegCloseKey, RegEnumValueW, RegGetValueW,
    RegOpenKeyExW, RegSetKeyValueW,
};
use windows::Win32::System::SystemInformation::GetSystemTimeAsFileTime;
use windows::Win32::UI::Shell::{IShellItem, SHCreateItemFromParsingName, SIGDN_NORMALDISPLAY};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;
use windows::core::PWSTR;

use crate::WM_STARTUP;
use crate::notify::{Icon, children};

const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const RUN_32: &str = r"Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Run";
const FOLDER: &str = r"Microsoft\Windows\Start Menu\Programs\Startup";
const APPROVED: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved";
const STORE: &str = r"Software\Classes\Local Settings\Software\Microsoft\Windows\CurrentVersion\AppModel\SystemAppData";

/// `StartupTaskState`: turned off by the person, turned on, and the two that a company decides.
const TASK_OFF: u32 = 1;
const TASK_ON: u32 = 2;
const TASK_FIXED: [u32; 2] = [3, 4];

/// Where Windows keeps whether it may open.
#[derive(Clone, PartialEq, Debug)]
enum Place {
    /// For everyone or only for this person, which list, and its name there.
    List {
        all: bool,
        list: &'static str,
        name: String,
    },
    Task(String),
}

#[derive(Clone, PartialEq, Debug)]
pub struct Start {
    pub name: String,
    pub icon: Option<Arc<Icon>>,
    pub on: bool,
    /// Decided by who takes care of the PC: it cannot be changed.
    pub fixed: bool,
    place: Place,
}

impl Start {
    pub fn whose(&self) -> &'static str {
        match &self.place {
            _ if self.fixed => "Quem cuida do PC decidiu",
            Place::List { all: true, .. } => "Para todos do PC",
            Place::List { .. } => "Só para você",
            Place::Task(_) => "App da loja",
        }
    }

    /// A made up one, for the pictures.
    pub fn sample(name: &str, icon: Option<Arc<Icon>>, on: bool, all: bool) -> Self {
        Start {
            name: name.into(),
            icon,
            on,
            fixed: false,
            place: Place::List {
                all,
                list: "Run",
                name: name.into(),
            },
        }
    }
}

#[derive(Default)]
pub struct Found {
    pub all: Vec<Start>,
    /// Windows did not let the last one be changed.
    pub refused: bool,
}

static FOUND: Mutex<Option<Found>> = Mutex::new(None);

pub fn take() -> Option<Found> {
    FOUND.lock().unwrap_or_else(|e| e.into_inner()).take()
}

/// Reads the list, after turning one on or off when it is given.
pub fn spawn(notify: HWND, change: Option<(Start, bool)>) {
    let tell = notify.0 as isize;
    let _ = std::thread::Builder::new()
        .name("central-inicio".into())
        .spawn(move || {
            unsafe {
                let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            }
            let refused = change.is_some_and(|(s, on)| !set(&s, on));
            let all = list();
            *FOUND.lock().unwrap_or_else(|e| e.into_inner()) = Some(Found { all, refused });
            unsafe {
                let _ = PostMessageW(Some(HWND(tell as *mut _)), WM_STARTUP, WPARAM(0), LPARAM(0));
                CoUninitialize();
            }
        });
}

/// Puts `new` in the order of `old`; what was not there goes to the end.
pub fn keep_order(new: &mut [Start], old: &[Start]) {
    new.sort_by_key(|n| {
        old.iter()
            .position(|o| o.place == n.place)
            .unwrap_or(usize::MAX)
    });
}

pub fn list() -> Vec<Start> {
    let mut out = Vec::new();
    for all in [false, true] {
        for (path, list) in [(RUN, "Run"), (RUN_32, "Run32")] {
            for name in values(hive(all), path) {
                let Some(command) = text(hive(all), path, &name) else {
                    continue;
                };
                let exe = program(&command);
                out.push(Start {
                    name: name_of(&exe, &name),
                    icon: crate::apps::icon(&exe),
                    on: approved(all, list, &name),
                    fixed: false,
                    place: Place::List { all, list, name },
                });
            }
        }
        let files = folder(all).and_then(|f| std::fs::read_dir(f).ok());
        for file in files.into_iter().flatten().flatten() {
            let name = file.file_name().to_string_lossy().into_owned();
            if name.eq_ignore_ascii_case("desktop.ini") {
                continue;
            }
            let path = file.path();
            out.push(Start {
                name: path
                    .file_stem()
                    .map_or_else(|| name.clone(), |s| s.to_string_lossy().into_owned()),
                icon: crate::apps::icon(&path.to_string_lossy()),
                on: approved(all, "StartupFolder", &name),
                fixed: false,
                place: Place::List {
                    all,
                    list: "StartupFolder",
                    name,
                },
            });
        }
    }
    out.extend(store());
    out.sort_by_key(|s| (!s.on, s.name.to_lowercase()));
    out
}

/// Writes only the mark of Windows, and reads it again to know that it took it.
fn set(s: &Start, on: bool) -> bool {
    if s.fixed {
        return false;
    }
    let done = match &s.place {
        Place::List { all, list, name } => {
            let path = format!(r"{APPROVED}\{list}");
            let mark = mark(first(*all, &path, name), on);
            write(hive(*all), &path, name, REG_BINARY.0, &mark) && approved(*all, list, name) == on
        }
        Place::Task(path) => {
            let state = if on { TASK_ON } else { TASK_OFF };
            let took = write(
                HKEY_CURRENT_USER,
                path,
                "State",
                REG_DWORD.0,
                &state.to_le_bytes(),
            );
            took && number(HKEY_CURRENT_USER, path, "State") == Some(state)
        }
    };
    if !done {
        info!("central: o Windows não deixou mudar um app que abre junto");
    }
    done
}

/// Even is on, odd is off; the other bits are of Windows and stay. When it is off, the moment
/// goes along, as the Task Manager does.
fn mark(before: Option<u8>, on: bool) -> [u8; 12] {
    let mut m = [0u8; 12];
    let old = before.unwrap_or(2);
    if on {
        m[0] = old & !1;
    } else {
        m[0] = old | 1;
        let now = unsafe { GetSystemTimeAsFileTime() };
        m[4..8].copy_from_slice(&now.dwLowDateTime.to_le_bytes());
        m[8..].copy_from_slice(&now.dwHighDateTime.to_le_bytes());
    }
    m
}

/// Never marked is on.
fn approved(all: bool, list: &str, name: &str) -> bool {
    first(all, &format!(r"{APPROVED}\{list}"), name).is_none_or(|b| b & 1 == 0)
}

fn hive(all: bool) -> HKEY {
    if all {
        HKEY_LOCAL_MACHINE
    } else {
        HKEY_CURRENT_USER
    }
}

fn folder(all: bool) -> Option<PathBuf> {
    let base = std::env::var_os(if all { "ProgramData" } else { "APPDATA" })?;
    Some(Path::new(&base).join(FOLDER))
}

/// The program of a command line: what is between quotes, or up to the end of ".exe".
fn program(command: &str) -> String {
    let c = command.trim();
    if let Some(rest) = c.strip_prefix('"') {
        return rest.split('"').next().unwrap_or_default().into();
    }
    match c.to_ascii_lowercase().find(".exe") {
        Some(i) => c[..i + 4].into(),
        None => c.split_whitespace().next().unwrap_or_default().into(),
    }
}

/// The name that the program gives itself. For one that only opens others, the name in the list
/// says more.
fn name_of(exe: &str, listed: &str) -> String {
    let file = Path::new(exe)
        .file_name()
        .map(|f| f.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    let opener = [
        "rundll32.exe",
        "cmd.exe",
        "powershell.exe",
        "wscript.exe",
        "update.exe",
        "",
    ];
    if opener.contains(&file.as_str()) || !Path::new(exe).exists() {
        listed.into()
    } else {
        kraken_core::names::of(exe)
    }
}

// ---------------------------------------------------------------- the apps of the Store

fn store() -> Vec<Start> {
    let mut out = Vec::new();
    for family in children(HKEY_CURRENT_USER, STORE) {
        for task in children(HKEY_CURRENT_USER, &format!(r"{STORE}\{family}")) {
            let path = format!(r"{STORE}\{family}\{task}");
            let Some(state) = number(HKEY_CURRENT_USER, &path, "State") else {
                continue;
            };
            // Of an app that is no longer there, the note stays but nothing opens.
            let Some(app) = app_of(&family) else { continue };
            let shown = shown(&app).unwrap_or_else(|| task.clone());
            out.push(Start {
                name: shown,
                icon: crate::notify::icon(&app).ok(),
                on: state == TASK_ON || state == TASK_FIXED[1],
                fixed: TASK_FIXED.contains(&state),
                place: Place::Task(path),
            });
        }
    }
    out
}

/// The first app of an installed package, by the name that Windows opens it with.
fn app_of(family: &str) -> Option<String> {
    /// PACKAGE_FILTER_HEAD
    const HEAD: u32 = 0x10;
    let family = WideStr::new(family);
    unsafe {
        let (mut count, mut len) = (0, 0);
        // The first time of each only says how much room it needs.
        let _ = FindPackagesByPackageFamily(
            family.pcwstr(),
            HEAD,
            &mut count,
            None,
            &mut len,
            None,
            None,
        );
        if count == 0 || len == 0 {
            return None;
        }
        let mut names = vec![PWSTR::null(); count as usize];
        let mut room = vec![0u16; len as usize];
        FindPackagesByPackageFamily(
            family.pcwstr(),
            HEAD,
            &mut count,
            Some(names.as_mut_ptr()),
            &mut len,
            Some(PWSTR(room.as_mut_ptr())),
            None,
        )
        .ok()
        .ok()?;
        let mut package = std::ptr::null_mut();
        OpenPackageInfoByFullName(*names.first()?, None, &mut package)
            .ok()
            .ok()?;
        let mut size = 0;
        let _ = GetPackageApplicationIds(package, &mut size, None, None);
        // A list of pointers with the texts after it: aligned for the pointers.
        let mut ids = vec![0u64; (size as usize).div_ceil(8)];
        let mut found = 0;
        let got = GetPackageApplicationIds(
            package,
            &mut size,
            Some(ids.as_mut_ptr().cast()),
            Some(&mut found),
        );
        let _ = ClosePackageInfo(package);
        (got == ERROR_SUCCESS && found > 0)
            .then(|| (*ids.as_ptr().cast::<PWSTR>()).to_string().ok())
            .flatten()
    }
}

/// The name of an app in the start menu.
fn shown(app: &str) -> Option<String> {
    let path = WideStr::new(&format!(r"shell:AppsFolder\{app}"));
    unsafe {
        let item: IShellItem = SHCreateItemFromParsingName(path.pcwstr(), None).ok()?;
        let name = crate::own(item.GetDisplayName(SIGDN_NORMALDISPLAY).ok()?);
        (!name.is_empty()).then_some(name)
    }
}

// ---------------------------------------------------------------- the registry

fn values(hive: HKEY, path: &str) -> Vec<String> {
    let mut out = Vec::new();
    unsafe {
        let mut k = HKEY::default();
        if RegOpenKeyExW(hive, WideStr::new(path).pcwstr(), None, KEY_READ, &mut k).is_err() {
            return out;
        }
        let mut name = [0u16; 1024];
        for i in 0.. {
            let mut len = name.len() as u32;
            let at = Some(PWSTR(name.as_mut_ptr()));
            if RegEnumValueW(k, i, at, &mut len, None, None, None, None) != ERROR_SUCCESS {
                break;
            }
            if len > 0 {
                out.push(String::from_utf16_lossy(&name[..len as usize]));
            }
        }
        let _ = RegCloseKey(k);
    }
    out
}

/// A text, with the variables like %ProgramFiles% already changed by Windows.
fn text(hive: HKEY, path: &str, name: &str) -> Option<String> {
    let mut buf = [0u16; 2048];
    let mut size = size_of_val(&buf) as u32;
    unsafe {
        RegGetValueW(
            hive,
            WideStr::new(path).pcwstr(),
            WideStr::new(name).pcwstr(),
            RRF_RT_REG_SZ,
            None,
            Some(buf.as_mut_ptr().cast()),
            Some(&mut size),
        )
    }
    .is_ok()
    .then(|| from_wide(&buf))
}

/// The first byte of a mark.
fn first(all: bool, path: &str, name: &str) -> Option<u8> {
    let mut buf = [0u8; 64];
    let mut size = buf.len() as u32;
    let got = unsafe {
        RegGetValueW(
            hive(all),
            WideStr::new(path).pcwstr(),
            WideStr::new(name).pcwstr(),
            RRF_RT_REG_BINARY,
            None,
            Some(buf.as_mut_ptr().cast()),
            Some(&mut size),
        )
    };
    (got.is_ok() && size > 0).then_some(buf[0])
}

fn number(hive: HKEY, path: &str, name: &str) -> Option<u32> {
    let (mut v, mut size) = (0u32, 4u32);
    unsafe {
        RegGetValueW(
            hive,
            WideStr::new(path).pcwstr(),
            WideStr::new(name).pcwstr(),
            RRF_RT_REG_DWORD,
            None,
            Some((&raw mut v).cast()),
            Some(&mut size),
        )
    }
    .is_ok()
    .then_some(v)
}

fn write(hive: HKEY, path: &str, name: &str, kind: u32, data: &[u8]) -> bool {
    unsafe {
        RegSetKeyValueW(
            hive,
            WideStr::new(path).pcwstr(),
            WideStr::new(name).pcwstr(),
            kind,
            Some(data.as_ptr().cast()),
            data.len() as u32,
        )
    }
    .is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::System::Registry::{REG_SZ, RegDeleteKeyValueW};

    #[test]
    fn the_program_is_found_in_every_way_of_writing_it() {
        assert_eq!(program(r#""C:\A b\c.exe" --x"#), r"C:\A b\c.exe");
        assert_eq!(program(r"C:\A b\c.EXE /tray"), r"C:\A b\c.EXE");
        assert_eq!(program("nada"), "nada");
        assert_eq!(program(""), "");
    }

    #[test]
    fn the_mark_changes_only_whether_it_opens() {
        assert_eq!(mark(None, true)[0], 2);
        assert_eq!(mark(None, false)[0], 3);
        assert_eq!(mark(Some(7), true)[0], 6);
        assert_eq!(mark(Some(6), false)[0], 7);
        assert_eq!(mark(Some(3), true), [2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        assert_ne!(mark(None, false)[4..], [0; 8]);
    }

    /// Puts a made up app in the list of this person, turns it off and on, and takes it away.
    #[test]
    #[ignore = "escreve e apaga um app inventado na lista dos que abrem com o Windows"]
    fn an_app_is_turned_off_and_on_and_the_list_says_so() {
        const NAME: &str = "kraken-teste-inventado";
        // It does not exist: even left behind by a crash it would open nothing.
        let command: Vec<u8> = r"C:\nao-existe\inventado.exe"
            .encode_utf16()
            .chain(Some(0))
            .flat_map(u16::to_le_bytes)
            .collect();
        assert!(write(HKEY_CURRENT_USER, RUN, NAME, REG_SZ.0, &command));
        let mine = || list().into_iter().find(|s| s.name == NAME);
        let seen = (|| {
            let first = mine()?;
            let off = set(&first, false) && !mine()?.on;
            let on = set(&first, true) && mine()?.on;
            Some((first.on, off, on))
        })();
        for path in [RUN.to_string(), format!(r"{APPROVED}\Run")] {
            unsafe {
                let _ = RegDeleteKeyValueW(
                    HKEY_CURRENT_USER,
                    WideStr::new(&path).pcwstr(),
                    WideStr::new(NAME).pcwstr(),
                );
            }
        }
        assert_eq!(seen, Some((true, true, true)));
        assert!(mine().is_none(), "ficou para trás");
        assert!(first(false, &format!(r"{APPROVED}\Run"), NAME).is_none());
    }
}
