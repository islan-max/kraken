//! What clicks and menu items do to an app.

use std::collections::HashSet;
use std::path::Path;

use kraken_core::win::WideStr;
use kraken_core::{error, info};
use windows::Win32::Foundation::{CloseHandle, HANDLE, HWND, LPARAM, WPARAM};
use windows::Win32::Security::{
    DuplicateTokenEx, SecurityImpersonation, TOKEN_ALL_ACCESS, TOKEN_DUPLICATE, TOKEN_QUERY,
    TokenPrimary,
};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::Threading::{
    CREATE_PROCESS_LOGON_FLAGS, CreateProcessWithTokenW, OpenProcess, OpenProcessToken,
    PROCESS_CREATION_FLAGS, PROCESS_INFORMATION, PROCESS_QUERY_LIMITED_INFORMATION,
    PROCESS_TERMINATE, STARTUPINFOW, TerminateProcess,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{INPUT, INPUT_MOUSE, SendInput};
use windows::Win32::UI::Shell::{IsUserAnAdmin, ShellExecuteW};
use windows::Win32::UI::WindowsAndMessaging::{
    ASFW_ANY, AllowSetForegroundWindow, GetForegroundWindow, GetShellWindow,
    GetWindowThreadProcessId, IsIconic, PostMessageW, SW_MINIMIZE, SW_RESTORE, SW_SHOWNORMAL,
    SetForegroundWindow, ShowWindow, WM_CLOSE,
};
use windows::core::{PCWSTR, PWSTR};

use crate::apps::{self, AppGroup};
use crate::jumplist;

/// Left click: bring the app forward; minimize it when it is already in front;
/// with several windows, cycle through them.
pub fn activate(group: &AppGroup, minimize: bool) {
    if group.windows.is_empty() {
        // A pinned app with nothing on this monitor: it may be open on another one.
        match apps::windows_of(&group.exe).first() {
            Some(&w) => focus(w),
            None => open(group),
        }
        return;
    }
    let fg = unsafe { GetForegroundWindow() };
    let target = match group.windows.iter().position(|&w| w == fg) {
        Some(i) if group.windows.len() == 1 => {
            if minimize {
                unsafe {
                    let _ = ShowWindow(group.windows[i], SW_MINIMIZE);
                }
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
        // Windows only lets the program that got the last input change the window in front, and
        // it does not always count our click. An empty mouse event (it moves nothing) does.
        let nothing = INPUT {
            r#type: INPUT_MOUSE,
            ..Default::default()
        };
        SendInput(&[nothing], std::mem::size_of::<INPUT>() as i32);
        if !SetForegroundWindow(hwnd).as_bool() {
            info!("barra de tarefas: o Windows não deixou trazer a janela para a frente");
        }
    }
}

/// Opens the app (again): middle click, or a pinned app that is closed.
pub fn open(group: &AppGroup) {
    if jumplist::open_store_app(group) {
        return;
    }
    let dir = Path::new(&group.exe).parent().map(|p| p.to_string_lossy());
    if !run_as_user(&group.exe, "", dir.as_deref().unwrap_or_default()) {
        shell_execute(None, &group.exe, None);
    }
}

/// kraken runs as administrator, and what it starts would too. This starts `exe` with the
/// rights of the Windows shell instead, like a click on the native taskbar. False when it
/// could not (not elevated, no shell running, or the program itself asks for administrator).
pub fn run_as_user(exe: &str, args: &str, dir: &str) -> bool {
    unsafe {
        if !IsUserAnAdmin().as_bool() {
            return false;
        }
        let started = (|| -> windows::core::Result<()> {
            let mut pid = 0;
            GetWindowThreadProcessId(GetShellWindow(), Some(&mut pid));
            let shell = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid)?;
            let (mut theirs, mut token) = (HANDLE::default(), HANDLE::default());
            let opened = OpenProcessToken(shell, TOKEN_DUPLICATE | TOKEN_QUERY, &mut theirs);
            let _ = CloseHandle(shell);
            opened?;
            let copied = DuplicateTokenEx(
                theirs,
                TOKEN_ALL_ACCESS,
                None,
                SecurityImpersonation,
                TokenPrimary,
                &mut token,
            );
            let _ = CloseHandle(theirs);
            copied?;
            let mut line: Vec<u16> = format!("\"{exe}\" {args}\0").encode_utf16().collect();
            let file = WideStr::new(exe);
            let folder = WideStr::new(dir);
            let si = STARTUPINFOW {
                cb: std::mem::size_of::<STARTUPINFOW>() as u32,
                ..Default::default()
            };
            let mut pi = PROCESS_INFORMATION::default();
            let r = CreateProcessWithTokenW(
                token,
                CREATE_PROCESS_LOGON_FLAGS(0),
                file.pcwstr(),
                Some(PWSTR(line.as_mut_ptr())),
                PROCESS_CREATION_FLAGS(0),
                None,
                if dir.is_empty() {
                    PCWSTR::null()
                } else {
                    folder.pcwstr()
                },
                &si,
                &mut pi,
            );
            let _ = CloseHandle(token);
            r?;
            let _ = CloseHandle(pi.hThread);
            let _ = CloseHandle(pi.hProcess);
            Ok(())
        })();
        if let Err(e) = &started {
            info!("não deu para abrir {exe} sem administrador: {e}");
        }
        started.is_ok()
    }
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

/// Opens a page of Windows ("ms-settings:sound").
pub fn open_uri(uri: &str) {
    shell_execute(None, uri, None);
}

/// Opens the settings panel (or brings it to the front: there is only one).
pub fn open_settings() {
    let Some(exe) = std::env::current_exe()
        .ok()
        .map(|p| p.with_file_name("kraken-painel.exe"))
        .filter(|p| p.exists())
    else {
        error!("kraken-painel.exe não está na pasta do kraken");
        return;
    };
    // We got the key or the click: let the panel come to the front.
    unsafe {
        let _ = AllowSetForegroundWindow(ASFW_ANY);
    }
    let exe = exe.to_string_lossy();
    if !run_as_user(&exe, "", "") {
        shell_execute(None, &exe, None);
    }
}

/// Turns the logon task on or off. It runs as administrator, and so must whoever changes it.
pub fn start_with_windows(on: bool) {
    use std::os::windows::process::CommandExt;
    if !unsafe { IsUserAnAdmin() }.as_bool() {
        return;
    }
    const NO_WINDOW: u32 = 0x0800_0000;
    let how = if on { "/ENABLE" } else { "/DISABLE" };
    let done = std::process::Command::new("schtasks")
        .args(["/Change", "/TN", "kraken", how])
        .creation_flags(NO_WINDOW)
        .output();
    if !done.is_ok_and(|o| o.status.success()) {
        error!("não consegui mudar a abertura junto com o Windows");
    }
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

#[cfg(test)]
mod tests {
    use super::*;

    /// Run it as administrator: `cargo test -- --ignored`.
    #[test]
    #[ignore = "precisa de administrador"]
    fn what_we_open_is_not_administrator() {
        let out = std::env::temp_dir().join("kraken-direitos.txt");
        let _ = std::fs::remove_file(&out);
        let args = format!("/c whoami /groups > \"{}\"", out.display());
        assert!(run_as_user(r"C:\Windows\System32\cmd.exe", &args, ""));
        std::thread::sleep(std::time::Duration::from_secs(3));
        let groups = std::fs::read(&out).unwrap_or_default();
        let groups = String::from_utf8_lossy(&groups);
        assert!(
            groups.contains("S-1-16-8192"),
            "não abriu com direitos comuns"
        );
    }
}
