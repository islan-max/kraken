//! App tasks (the "Tarefas" part of the jump list Windows shows on a right click).
//!
//! Ported from FluidWin's jumplist.h (MIT, Copyright (c) 2026 Clooudy): apps write their tasks to
//! %APPDATA%\Microsoft\Windows\Recent\CustomDestinations\<id>.customDestinations-ms, where <id> is the
//! CRC-64 (reflected polynomial 0x92C64265D32139A4, all-ones start, no final xor) of the upper-case
//! AppUserModelID in lower-case hex. File layout: version (2), category count, one skipped value; per
//! category its type (0 named, 1 known Windows category, 2 app tasks), for type 0 the name (length in
//! chars + UTF-16), then the item count; each item is the ShellLink CLSID followed by the saved link
//! (IPersistStream). Each category ends with 0xBABFFBAB. Only reading files: nothing touches other apps.

use std::path::PathBuf;

use kraken_core::win::{WideStr, from_wide};
use windows::Win32::Foundation::{CloseHandle, HWND};
use windows::Win32::Storage::EnhancedStorage::{
    PKEY_AppUserModel_ID, PKEY_AppUserModel_IsDestListSeparator, PKEY_Title,
};
use windows::Win32::Storage::Packaging::Appx::GetApplicationUserModelId;
use windows::Win32::System::Com::StructuredStorage::{
    PROPVARIANT, PropVariantClear, PropVariantToStringAlloc,
};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, CLSCTX_LOCAL_SERVER, CoCreateInstance, CoTaskMemFree, IPersistStream,
    IStream, STREAM_SEEK_CUR,
};
use windows::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
use windows::Win32::UI::Shell::PropertiesSystem::{IPropertyStore, SHGetPropertyStoreForWindow};
use windows::Win32::UI::Shell::{
    ACTIVATEOPTIONS, ApplicationActivationManager, IApplicationActivationManager, ILGetSize,
    IShellLinkW, SEE_MASK_IDLIST, SHCreateMemStream, SHELLEXECUTEINFOW, SHLoadIndirectString,
    ShellExecuteExW, ShellLink,
};
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows::core::{GUID, Interface, PCWSTR, PWSTR};

use crate::apps::AppGroup;

const END_OF_CATEGORY: u32 = 0xBABF_FBAB;
const MAX_FILE: u64 = 2 * 1024 * 1024;
/// CLSID_ShellLink {00021401-0000-0000-C000-000000000046} as stored on disk.
const SHELL_LINK: [u8; 16] = [
    0x01, 0x14, 0x02, 0, 0, 0, 0, 0, 0xC0, 0, 0, 0, 0, 0, 0, 0x46,
];
/// Store apps keep their AppUserModelID and activation context in these link properties.
const KEY_AUMID: windows::Win32::Foundation::PROPERTYKEY =
    windows::Win32::Foundation::PROPERTYKEY {
        fmtid: GUID::from_u128(0x9f4c2855_9f79_4b39_a8d0_e1d42de1d5f3),
        pid: 5,
    };
const KEY_ACTIVATION: windows::Win32::Foundation::PROPERTYKEY =
    windows::Win32::Foundation::PROPERTYKEY {
        fmtid: GUID::from_u128(0x9f4c2855_9f79_4b39_a8d0_e1d42de1d5f3),
        pid: 20,
    };

#[derive(Clone, Debug, Default)]
pub struct Task {
    pub title: String,
    pidl: Vec<u8>,
    path: String,
    args: String,
    dir: String,
    aumid: String,
    activation: String,
    pub separator: bool,
}

/// Tasks of the app, in the order the app wrote them. Empty when it has none.
pub fn tasks(group: &AppGroup) -> Vec<Task> {
    let Some(dir) = folder() else {
        return Vec::new();
    };
    let ids: Vec<String> = group
        .windows
        .iter()
        .filter_map(|&w| window_aumid(w))
        .chain(store_id(group))
        .collect();
    for id in &ids {
        let file = dir.join(format!("{:x}.customDestinations-ms", crc64_upper(id)));
        if file.exists() {
            return read_file(&file);
        }
    }
    if !ids.is_empty() {
        return Vec::new();
    }
    // No identity: use the one file whose commands open this same executable, if exactly one exists.
    let exe = group.exe.to_ascii_lowercase();
    let mut found: Option<Vec<Task>> = None;
    for entry in std::fs::read_dir(&dir)
        .into_iter()
        .flatten()
        .flatten()
        .take(500)
    {
        let p = entry.path();
        if !p
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("customDestinations-ms"))
        {
            continue;
        }
        let list = read_file(&p);
        if list.iter().any(|t| t.path.to_ascii_lowercase() == exe) {
            if found.is_some() {
                return Vec::new(); // ambiguous: show nothing rather than another app's tasks
            }
            found = Some(list);
        }
    }
    found.unwrap_or_default()
}

/// Runs a task the way the taskbar does.
/// Id of the app when it came from the Store (open, or pinned and closed).
pub fn store_id(group: &AppGroup) -> Option<String> {
    let open = group.pids.iter().find_map(|&p| package_aumid(p));
    open.or_else(|| crate::pins::id_of(&group.exe))
}

/// Opens a Store app by its id; false when it is not one.
pub fn open_store_app(group: &AppGroup) -> bool {
    store_id(group).is_some_and(|id| activate(&id, ""))
}

fn activate(id: &str, args: &str) -> bool {
    let (id, act) = (WideStr::new(id), WideStr::new(args));
    let args = if args.is_empty() {
        PCWSTR::null()
    } else {
        act.pcwstr()
    };
    unsafe {
        CoCreateInstance::<_, IApplicationActivationManager>(
            &ApplicationActivationManager,
            None,
            CLSCTX_LOCAL_SERVER,
        )
        .and_then(|am| am.ActivateApplication(id.pcwstr(), args, ACTIVATEOPTIONS(0)))
        .is_ok()
    }
}

pub fn run(t: &Task) {
    unsafe {
        let is_file = !t.path.is_empty() && std::path::Path::new(&t.path).exists();
        if !t.aumid.is_empty() && !is_file && activate(&t.aumid, &t.activation) {
            return;
        }
        if is_file
            && t.path.to_ascii_lowercase().ends_with(".exe")
            && crate::actions::run_as_user(&t.path, &t.args, &t.dir)
        {
            return;
        }
        let args = WideStr::new(&t.args);
        let dir = WideStr::new(&t.dir);
        let file = WideStr::new(&t.path);
        let mut si = SHELLEXECUTEINFOW {
            cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
            nShow: SW_SHOWNORMAL.0,
            lpParameters: if t.args.is_empty() {
                PCWSTR::null()
            } else {
                args.pcwstr()
            },
            lpDirectory: if t.dir.is_empty() {
                PCWSTR::null()
            } else {
                dir.pcwstr()
            },
            ..Default::default()
        };
        if !t.pidl.is_empty() {
            si.fMask = SEE_MASK_IDLIST;
            si.lpIDList = t.pidl.as_ptr() as *mut _;
        } else if !t.path.is_empty() {
            si.lpFile = file.pcwstr();
        } else {
            return;
        }
        if let Err(e) = ShellExecuteExW(&mut si) {
            kraken_core::error!("tarefa \"{}\" não abriu: {e}", t.title);
        }
    }
}

fn folder() -> Option<PathBuf> {
    let p = PathBuf::from(std::env::var_os("APPDATA")?)
        .join(r"Microsoft\Windows\Recent\CustomDestinations");
    p.is_dir().then_some(p)
}

fn crc64_upper(aumid: &str) -> u64 {
    let mut c: u64 = !0;
    for u in aumid.to_uppercase().encode_utf16() {
        for b in u.to_le_bytes() {
            c ^= b as u64;
            for _ in 0..8 {
                c = if c & 1 != 0 {
                    (c >> 1) ^ 0x92C6_4265_D321_39A4
                } else {
                    c >> 1
                };
            }
        }
    }
    c
}

/// AppUserModelID set on the window itself (browsers, Electron apps, Steam...).
fn window_aumid(hwnd: HWND) -> Option<String> {
    unsafe {
        let store: IPropertyStore = SHGetPropertyStoreForWindow(hwnd).ok()?;
        prop_string(&store, &PKEY_AppUserModel_ID).filter(|s| !s.is_empty())
    }
}

/// AppUserModelID of a packaged (Store) app process.
fn package_aumid(pid: u32) -> Option<String> {
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut len = 512u32;
        let mut buf = vec![0u16; len as usize];
        let r = GetApplicationUserModelId(h, &mut len, Some(PWSTR(buf.as_mut_ptr())));
        let _ = CloseHandle(h);
        (r.0 == 0)
            .then(|| from_wide(&buf))
            .filter(|s| !s.is_empty())
    }
}

unsafe fn prop_string(
    store: &IPropertyStore,
    key: &windows::Win32::Foundation::PROPERTYKEY,
) -> Option<String> {
    unsafe {
        let mut v: PROPVARIANT = store.GetValue(key).ok()?;
        let s = PropVariantToStringAlloc(&v).ok();
        let out = s.map(|p| {
            let t = p.to_string().unwrap_or_default();
            CoTaskMemFree(Some(p.0 as *const _));
            t
        });
        let _ = PropVariantClear(&mut v);
        out
    }
}

unsafe fn prop_bool(store: &IPropertyStore, key: &windows::Win32::Foundation::PROPERTYKEY) -> bool {
    unsafe { prop_string(store, key).is_some_and(|s| s == "1" || s.eq_ignore_ascii_case("true")) }
}

/// "@file.dll,-123" or "@{package?ms-resource://...}" titles resolved like the taskbar does.
fn resolve(s: String) -> String {
    if !s.starts_with('@') {
        return s;
    }
    let src = WideStr::new(&s);
    let mut out = [0u16; 512];
    unsafe {
        if SHLoadIndirectString(src.pcwstr(), &mut out, None).is_ok() {
            return from_wide(&out);
        }
    }
    String::new()
}

fn read_file(path: &std::path::Path) -> Vec<Task> {
    let mut tasks = Vec::new();
    let Ok(meta) = std::fs::metadata(path) else {
        return tasks;
    };
    if meta.len() < 12 || meta.len() > MAX_FILE {
        return tasks;
    }
    let Ok(bytes) = std::fs::read(path) else {
        return tasks;
    };
    let Some(stream) = (unsafe { SHCreateMemStream(Some(&bytes)) }) else {
        return tasks;
    };
    let read = |n: usize| -> Option<Vec<u8>> {
        let mut b = vec![0u8; n];
        let mut got = 0u32;
        unsafe {
            stream
                .Read(b.as_mut_ptr() as *mut _, n as u32, Some(&mut got))
                .ok()
                .ok()?
        };
        (got as usize == n).then_some(b)
    };
    let u32_ = |b: Vec<u8>| u32::from_le_bytes([b[0], b[1], b[2], b[3]]);
    let (Some(version), Some(count), Some(_)) = (read(4).map(u32_), read(4).map(u32_), read(4))
    else {
        return tasks;
    };
    if version != 2 {
        return tasks;
    }
    for _ in 0..count.min(32) {
        let Some(kind) = read(4).map(u32_) else { break };
        match kind {
            1 => {
                // Known category (recent, frequent): its items live elsewhere.
                let (Some(_), Some(end)) = (read(4), read(4).map(u32_)) else {
                    break;
                };
                if end != END_OF_CATEGORY {
                    break;
                }
                continue;
            }
            0 => {
                let Some(len) = read(2).map(|b| u16::from_le_bytes([b[0], b[1]])) else {
                    break;
                };
                if len > 256 || read(len as usize * 2).is_none() {
                    break;
                }
            }
            2 => {}
            _ => break,
        }
        let Some(n) = read(4).map(u32_) else { break };
        if n > 100 {
            break;
        }
        let mut items = Vec::new();
        let mut broken = false;
        for _ in 0..n {
            let Some(g) = read(16) else {
                broken = true;
                break;
            };
            if g[..] != SHELL_LINK[..] {
                broken = true;
                break;
            }
            match read_link(&stream) {
                Some(t) => items.push(t),
                None => {
                    broken = true;
                    break;
                }
            }
        }
        if broken || read(4).map(u32_) != Some(END_OF_CATEGORY) {
            break;
        }
        // Only the app's own tasks (type 2): the "Tarefas" part of the native menu.
        if kind == 2 {
            tasks.extend(
                items
                    .into_iter()
                    .filter(|t| t.separator || !t.title.is_empty()),
            );
        }
    }
    tasks
}

/// One saved link from the current stream position (Load leaves the stream at its end).
fn read_link(stream: &IStream) -> Option<Task> {
    unsafe {
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).ok()?;
        let ps: IPersistStream = link.cast().ok()?;
        ps.Load(stream).ok()?;
        let _ = stream.Seek(0, STREAM_SEEK_CUR, None);
        let mut buf = vec![0u16; 32768];
        let mut text = |f: &dyn Fn(&mut [u16]) -> bool| -> String {
            buf[0] = 0;
            if f(&mut buf) {
                from_wide(&buf)
            } else {
                String::new()
            }
        };
        let path = text(&|b| {
            link.GetPath(b, std::ptr::null_mut(), 4 /* SLGP_RAWPATH */)
                .is_ok()
        });
        let args = text(&|b| link.GetArguments(b).is_ok());
        let dir = text(&|b| link.GetWorkingDirectory(b).is_ok());
        let mut t = Task {
            path: expand(&path),
            args,
            dir: expand(&dir),
            ..Default::default()
        };
        if let Ok(id) = link.GetIDList() {
            let n = ILGetSize(Some(id)) as usize;
            if n > 0 && n < 64 * 1024 {
                t.pidl = std::slice::from_raw_parts(id as *const u8, n).to_vec();
            }
            CoTaskMemFree(Some(id as *const _));
        }
        if let Ok(store) = link.cast::<IPropertyStore>() {
            t.title = resolve(prop_string(&store, &PKEY_Title).unwrap_or_default());
            t.separator = prop_bool(&store, &PKEY_AppUserModel_IsDestListSeparator);
            t.aumid = prop_string(&store, &KEY_AUMID).unwrap_or_default();
            t.activation = prop_string(&store, &KEY_ACTIVATION).unwrap_or_default();
        }
        if t.title.chars().count() > 200 {
            t.title = t.title.chars().take(199).collect::<String>() + "…";
        }
        Some(t)
    }
}

fn expand(s: &str) -> String {
    if !s.contains('%') {
        return s.to_string();
    }
    let src = WideStr::new(s);
    let mut out = vec![0u16; 4096];
    let n = unsafe {
        windows::Win32::System::Environment::ExpandEnvironmentStringsW(src.pcwstr(), Some(&mut out))
    };
    if n == 0 || n as usize > out.len() {
        s.to_string()
    } else {
        from_wide(&out)
    }
}
