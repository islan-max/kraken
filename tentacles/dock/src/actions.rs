//! What clicks and menu items do to an app.

use std::collections::HashSet;

use kraken_core::win::WideStr;
use kraken_core::{error, info};
use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, WPARAM};
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::Threading::{OpenProcess, PROCESS_TERMINATE, TerminateProcess};
use windows::Win32::UI::Shell::{SHEmptyRecycleBinW, ShellExecuteW};
use windows::Win32::UI::WindowsAndMessaging::{
    GetForegroundWindow, IsIconic, PostMessageW, SW_MINIMIZE, SW_RESTORE, SW_SHOWNORMAL,
    SetForegroundWindow, ShowWindow, WM_CLOSE,
};
use windows::core::PCWSTR;

use crate::apps::AppGroup;

/// Left click: bring the app forward; minimize it when it is already in front;
/// with several windows, cycle through them.
pub fn activate(group: &AppGroup) {
    let fg = unsafe { GetForegroundWindow() };
    let target = match group.windows.iter().position(|&w| w == fg) {
        Some(i) if group.windows.len() == 1 => {
            unsafe {
                let _ = ShowWindow(group.windows[i], SW_MINIMIZE);
            }
            return;
        }
        // Windows come in z-order, so the next one back is the least recently seen of the rest.
        Some(_) => *group.windows.last().unwrap(),
        None => group.windows[0],
    };
    focus(target);
}

pub fn focus(hwnd: HWND) {
    unsafe {
        if IsIconic(hwnd).as_bool() {
            let _ = ShowWindow(hwnd, SW_RESTORE);
        }
        let _ = SetForegroundWindow(hwnd);
    }
}

/// Middle click: open another instance.
pub fn new_instance(group: &AppGroup) {
    shell_execute(None, &group.exe, None);
}

/// Asks every window of the app to close (same as clicking its X).
pub fn close_all(group: &AppGroup) {
    for &w in &group.windows {
        unsafe {
            let _ = PostMessageW(Some(w), WM_CLOSE, WPARAM(0), LPARAM(0));
        }
    }
}

/// Kills the app's processes and every process they started, no questions asked.
pub fn kill_tree(group: &AppGroup) {
    let mut victims: HashSet<u32> = group.pids.iter().copied().collect();
    let all = process_list();
    // Children can be listed before their parents, so repeat until nothing new shows up.
    loop {
        let before = victims.len();
        for &(pid, parent) in &all {
            if victims.contains(&parent) && pid != 0 {
                victims.insert(pid);
            }
        }
        if victims.len() == before {
            break;
        }
    }
    let me = std::process::id();
    for pid in victims {
        if pid == me {
            continue;
        }
        unsafe {
            match OpenProcess(PROCESS_TERMINATE, false, pid) {
                Ok(h) => {
                    if TerminateProcess(h, 1).is_err() {
                        error!("não consegui finalizar o processo {pid}");
                    }
                    let _ = CloseHandle(h);
                }
                Err(e) => error!("sem acesso ao processo {pid}: {e}"),
            }
        }
    }
    info!("tarefa finalizada: {}", group.exe);
}

fn process_list() -> Vec<(u32, u32)> {
    let mut out = Vec::new();
    unsafe {
        let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return out;
        };
        let mut e = PROCESSENTRY32W {
            dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        if Process32FirstW(snap, &mut e).is_ok() {
            loop {
                out.push((e.th32ProcessID, e.th32ParentProcessID));
                if Process32NextW(snap, &mut e).is_err() {
                    break;
                }
            }
        }
        let _ = CloseHandle(snap);
    }
    out
}

pub fn run_as_admin(group: &AppGroup) {
    shell_execute(Some("runas"), &group.exe, None);
}

pub fn open_file_location(group: &AppGroup) {
    shell_execute(
        None,
        "explorer.exe",
        Some(&format!("/select,\"{}\"", group.exe)),
    );
}

pub fn open_task_manager() {
    shell_execute(None, "taskmgr.exe", None);
}

/// Opens kraken's config file until the settings app exists.
pub fn open_settings() {
    let path = kraken_core::log::data_dir().join("config.json");
    if !path.exists() {
        let _ = std::fs::write(&path, "{}\n");
    }
    shell_execute(
        None,
        "notepad.exe",
        Some(&format!("\"{}\"", path.display())),
    );
}

pub fn open_trash() {
    shell_execute(None, "explorer.exe", Some("shell:RecycleBinFolder"));
}

/// Empties the trash; Windows asks for confirmation first. On its own thread so the dock
/// keeps moving meanwhile.
pub fn empty_trash() {
    std::thread::spawn(|| unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let _ = SHEmptyRecycleBinW(None, PCWSTR::null(), 0);
    });
}

fn shell_execute(verb: Option<&str>, file: &str, params: Option<&str>) {
    let verb = verb.map(WideStr::new);
    let file_w = WideStr::new(file);
    let params = params.map(WideStr::new);
    let r = unsafe {
        ShellExecuteW(
            None,
            verb.as_ref().map_or(PCWSTR::null(), |v| v.pcwstr()),
            file_w.pcwstr(),
            params.as_ref().map_or(PCWSTR::null(), |p| p.pcwstr()),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        )
    };
    if r.0 as isize <= 32 {
        error!("falha ao abrir {file} (código {})", r.0 as isize);
    }
}
