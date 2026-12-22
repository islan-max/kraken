//! What clicks and menu items do to an app.

use std::collections::HashSet;
use std::path::Path;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use kraken_core::win::WideStr;
use kraken_core::{error, info};
use windows::Win32::Foundation::{CloseHandle, HANDLE, HWND, LPARAM, WPARAM};
use windows::Win32::Security::{
    DuplicateTokenEx, SecurityImpersonation, TOKEN_ALL_ACCESS, TOKEN_DUPLICATE, TOKEN_QUERY,
    TokenPrimary,
};
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize};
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
    launch(&group.exe, jumplist::store_id(group).as_deref());
}

/// Opens a program, or the Store app `id` it belongs to.
fn launch(exe: &str, id: Option<&str>) {
    if id.is_some_and(jumplist::open_store_app) {
        return;
    }
    let dir = Path::new(exe).parent().map(|p| p.to_string_lossy());
    if !run_as_user(exe, "", dir.as_deref().unwrap_or_default()) {
        shell_execute(None, exe, None);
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

/// Asks Explorer to open something: a link, a folder, a Store app. What it opens never inherits
/// the rights of kraken.
pub fn ask_explorer(args: &str) {
    // Without the whole path Windows does not find it.
    let folder = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
    let exe = format!(r"{folder}\explorer.exe");
    if unsafe { IsUserAnAdmin() }.as_bool() {
        run_as_user(&exe, args, "");
    } else {
        shell_execute(None, &exe, Some(args));
    }
}

/// How long a restart waits for the windows: the app may be asking about unsaved work. Past
/// that the user chose to stay, and opening it later would come out of nowhere.
const CLOSING: Duration = Duration::from_secs(60);
/// And for the app to end by itself after its last window. What is left after that (helper
/// processes, the part near the clock) is ended, so that it really starts again.
const ENDING: Duration = Duration::from_secs(2);

/// Closes the app, on every monitor, and opens it again. The windows are asked to close: the
/// app can still ask about unsaved work.
pub fn restart(group: &AppGroup) {
    /// Apps on their way: choosing it twice does not open two.
    static BUSY: Mutex<Vec<String>> = Mutex::new(Vec::new());
    let exe = group.exe.clone();
    let id = jumplist::store_id(group);
    let windows = apps::windows_of(&exe);
    if windows.is_empty() {
        return;
    }
    {
        let mut busy = BUSY.lock().unwrap_or_else(|e| e.into_inner());
        if busy.contains(&exe) {
            return;
        }
        busy.push(exe.clone());
    }
    close(&windows);
    let name = exe.clone();
    let waiting = std::thread::Builder::new()
        .name("reiniciar".into())
        .spawn(move || {
            if wait(CLOSING, || apps::windows_of(&exe).is_empty()) {
                if !wait(ENDING, || leftovers(&exe).is_empty()) {
                    terminate(&leftovers(&exe));
                    wait(ENDING, || leftovers(&exe).is_empty());
                }
                unsafe {
                    let com = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
                    launch(&exe, id.as_deref());
                    if com.is_ok() {
                        CoUninitialize();
                    }
                }
                info!("reiniciado: {exe}");
            } else {
                info!("não reiniciado, continuou aberto: {exe}");
            }
            let mut busy = BUSY.lock().unwrap_or_else(|e| e.into_inner());
            busy.retain(|e| *e != exe);
        });
    if let Err(e) = waiting {
        error!("não deu para reiniciar {name}: {e}");
        let mut busy = BUSY.lock().unwrap_or_else(|e| e.into_inner());
        busy.retain(|e| *e != name);
    }
}

/// Waits until `done`; false when it took longer than `most`.
fn wait(most: Duration, done: impl Fn() -> bool) -> bool {
    let start = Instant::now();
    while !done() {
        if start.elapsed() > most {
            return false;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    true
}

/// Asks every window of the app to close (same as clicking its X).
pub fn close_all(group: &AppGroup) {
    close(&group.windows);
}

fn close(windows: &[HWND]) {
    for &w in windows {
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
    terminate(&victims.into_iter().collect::<Vec<_>>());
    info!("tarefa finalizada: {}", group.exe);
}

/// What is still running of the app after its windows closed: processes of its own program, and
/// the ones they started from its folder that have no window of their own. Other apps, even
/// opened by it, stay. Explorer is the Windows shell and is never ended.
fn leftovers(exe: &str) -> Vec<u32> {
    if exe.to_ascii_lowercase().ends_with(r"\explorer.exe") {
        return Vec::new();
    }
    let all: Vec<(u32, u32, String)> = process_list()
        .into_iter()
        .filter_map(|(pid, parent)| Some((pid, parent, apps::process_path(pid)?)))
        .collect();
    part_of(exe, &all, &apps::windowed_pids())
}

/// The processes of `all` (process, parent, program) that belong to the app of `exe`.
fn part_of(exe: &str, all: &[(u32, u32, String)], windowed: &HashSet<u32>) -> Vec<u32> {
    let folder = Path::new(&exe.to_ascii_lowercase())
        .parent()
        .map(|p| p.to_path_buf());
    let mut mine: HashSet<u32> = all
        .iter()
        .filter(|(_, _, path)| path.eq_ignore_ascii_case(exe))
        .map(|(pid, ..)| *pid)
        .collect();
    // Children can be listed before their parents, so repeat until nothing new shows up.
    loop {
        let before = mine.len();
        for (pid, parent, path) in all {
            let inside = folder
                .as_ref()
                .is_some_and(|f| Path::new(&path.to_ascii_lowercase()).starts_with(f));
            if mine.contains(parent) && inside && !windowed.contains(pid) {
                mine.insert(*pid);
            }
        }
        if mine.len() == before {
            break;
        }
    }
    let me = std::process::id();
    mine.into_iter().filter(|&p| p != me && p != 0).collect()
}

fn terminate(pids: &[u32]) {
    let me = std::process::id();
    for &pid in pids {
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

    /// Opens the character map for a moment: `cargo test -- --ignored`.
    #[test]
    #[ignore = "abre uma janela"]
    fn restart_brings_it_back_as_another_process() {
        let exe = r"C:\Windows\System32\charmap.exe";
        assert!(apps::windows_of(exe).is_empty(), "já está aberto");
        let mut first = std::process::Command::new(exe).spawn().unwrap();
        let open = || !apps::windows_of(exe).is_empty();
        assert!(wait(Duration::from_secs(5), open));
        let group = AppGroup {
            exe: exe.into(),
            pids: vec![first.id()],
            windows: apps::windows_of(exe),
        };
        restart(&group);
        restart(&group);
        let other = || apps::pids_of(exe).iter().any(|p| *p != first.id());
        assert!(wait(Duration::from_secs(8), other), "não voltou");
        std::thread::sleep(Duration::from_secs(1));
        assert_eq!(apps::windows_of(exe).len(), 1, "abriu mais de um");
        close(&apps::windows_of(exe));
        let _ = first.wait();
        assert!(wait(Duration::from_secs(5), || !open()));
    }

    #[test]
    fn restart_ends_only_what_is_the_app() {
        let app = r"C:\Apps\Chat\chat.exe";
        let all = [
            (1, 0, r"C:\Windows\explorer.exe".to_string()),
            (10, 1, app.to_string()),
            (11, 10, app.to_string()),
            (12, 10, r"C:\Apps\Chat\helper\update.exe".to_string()),
            // Opened by the app, but another program.
            (13, 10, r"C:\Windows\System32\notepad.exe".to_string()),
            // From its folder, but a window of its own: a game of a launcher.
            (14, 10, r"C:\Apps\Chat\games\game.exe".to_string()),
            (15, 1, r"C:\Apps\Other\other.exe".to_string()),
        ];
        let mut found = part_of(app, &all, &HashSet::from([14]));
        found.sort();
        assert_eq!(found, [10, 11, 12]);
    }
}
