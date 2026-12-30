//! Who is using the microphone and the camera now. Windows writes it down in the registry, where
//! the island also reads it; here it is read once, when the page opens, so that it works with
//! the island off too.

use std::sync::Mutex;

use kraken_core::names;
use kraken_core::win::WideStr;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_READ, RRF_RT_REG_QWORD, RegCloseKey, RegEnumKeyExW, RegGetValueW,
    RegOpenKeyExW,
};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;
use windows::core::PWSTR;

use crate::WM_USES;

const STORE: &str =
    r"Software\Microsoft\Windows\CurrentVersion\CapabilityAccessManager\ConsentStore";

#[derive(Clone, PartialEq, Debug, Default)]
pub struct Uses {
    pub mic: Vec<String>,
    pub camera: Vec<String>,
}

static FOUND: Mutex<Option<Uses>> = Mutex::new(None);

pub fn take() -> Option<Uses> {
    FOUND.lock().unwrap_or_else(|e| e.into_inner()).take()
}

/// Reads in a thread and tells the window.
pub fn spawn(notify: HWND) {
    let tell = notify.0 as isize;
    let _ = std::thread::Builder::new()
        .name("central-uso".into())
        .spawn(move || {
            *FOUND.lock().unwrap_or_else(|e| e.into_inner()) = Some(read());
            unsafe {
                let _ = PostMessageW(Some(HWND(tell as *mut _)), WM_USES, WPARAM(0), LPARAM(0));
            }
        });
}

pub fn read() -> Uses {
    let running: Vec<String> = crate::apps::processes().into_iter().map(|p| p.0).collect();
    Uses {
        mic: users_of("microphone", &running),
        camera: users_of("webcam", &running),
    }
}

fn users_of(what: &str, running: &[String]) -> Vec<String> {
    let base = format!(r"{STORE}\{what}");
    let using = |path: &str| {
        moment(path, "LastUsedTimeStop") == Some(0)
            && moment(path, "LastUsedTimeStart").is_some_and(|t| t > 0)
    };
    let mut out = Vec::new();
    for name in children(&format!(r"{base}\NonPackaged")) {
        if using(&format!(r"{base}\NonPackaged\{name}")) {
            let exe = name.replace('#', "\\");
            let file = exe.rsplit('\\').next().unwrap_or(&exe).to_lowercase();
            // A program that crashed never says that it stopped.
            if running.contains(&file) {
                out.push(names::of(&exe));
            }
        }
    }
    for name in children(&base) {
        // The sound page of Settings opens the microphone only to show its level.
        let settings = name.starts_with("windows.immersivecontrolpanel");
        if name != "NonPackaged" && !settings && using(&format!(r"{base}\{name}")) {
            // "Microsoft.WindowsCamera_8wekyb3d8bbwe".
            let short = name.split('_').next().unwrap_or(&name);
            out.push(short.rsplit('.').next().unwrap_or(short).to_string());
        }
    }
    out.dedup();
    out
}

fn children(path: &str) -> Vec<String> {
    let mut out = Vec::new();
    unsafe {
        let mut k = HKEY::default();
        let path = WideStr::new(path);
        if RegOpenKeyExW(HKEY_CURRENT_USER, path.pcwstr(), None, KEY_READ, &mut k).is_err() {
            return out;
        }
        let mut name = [0u16; 512];
        for i in 0.. {
            let mut len = name.len() as u32;
            let at = Some(PWSTR(name.as_mut_ptr()));
            if RegEnumKeyExW(k, i, at, &mut len, None, None, None, None).is_err() {
                break;
            }
            out.push(String::from_utf16_lossy(&name[..len as usize]));
        }
        let _ = RegCloseKey(k);
    }
    out
}

fn moment(path: &str, value: &str) -> Option<u64> {
    let (mut v, mut size) = (0u64, 8u32);
    unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            WideStr::new(path).pcwstr(),
            WideStr::new(value).pcwstr(),
            RRF_RT_REG_QWORD,
            None,
            Some(&mut v as *mut _ as *mut _),
            Some(&mut size),
        )
    }
    .is_ok()
    .then_some(v)
}
