//! The options of an app (right click): what each one does, and the list of apps the user chose
//! to hide. The ones that change the Launchpad itself (hide, rearrange) are done by `lib.rs`.

use std::collections::HashSet;
use std::fs;
use std::path::PathBuf;

use kraken_core::win::{WideStr, from_wide};
use kraken_core::{config, error, log};
use kraken_dock::actions;

use crate::custom;
use windows::Win32::Foundation::PROPERTYKEY;
use windows::Win32::Foundation::{HANDLE, LPARAM, WPARAM};
use windows::Win32::Storage::FileSystem::WIN32_FIND_DATAW;
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, CoCreateInstance, IPersistFile, STGM_READ,
};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData,
};
use windows::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock};
use windows::Win32::UI::Shell::{
    IShellItem, IShellItem2, IShellLinkW, SHCreateItemFromParsingName, SIGDN_FILESYSPATH,
    ShellExecuteW, ShellLink,
};
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowW, PostMessageW, RegisterWindowMessageW, SW_SHOWNORMAL,
};
use windows::core::{GUID, Interface, PCWSTR, w};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Item {
    Open,
    Admin,
    Pin,
    Unpin,
    Location,
    CopyPath,
    Edit,
    Arrange,
    Hide,
    Uninstall,
    // Behind "Editar".
    ChangeIcon,
    Rename,
    Original,
    // On the empty part of the screen.
    AddShortcut,
    SortByName,
    FindNew,
}

/// The squares behind "Editar".
pub const EDIT: [Item; 3] = [Item::ChangeIcon, Item::Rename, Item::Original];
/// The squares of the empty part of the screen.
pub const EMPTY: [Item; 3] = [Item::AddShortcut, Item::SortByName, Item::FindNew];

impl Item {
    /// The name under the symbol.
    pub fn label(self) -> &'static str {
        match self {
            Item::Open => "Abrir",
            Item::Admin => "Admin",
            Item::Pin => "Fixar",
            Item::Unpin => "Soltar",
            Item::Location => "Local",
            Item::CopyPath => "Copiar",
            Item::Edit => "Editar",
            Item::Arrange => "Mover",
            Item::Hide => "Esconder",
            Item::Uninstall => "Remover",
            Item::ChangeIcon => "Trocar ícone",
            Item::Rename => "Renomear",
            Item::Original => "Original",
            Item::AddShortcut => "Adicionar",
            Item::SortByName => "Por nome",
            Item::FindNew => "Achar novos",
        }
    }

    /// The symbol, from Segoe Fluent Icons (the ones of the taskbar's menu where they are the same).
    pub fn glyph(self) -> char {
        match self {
            Item::Open => '\u{E8A7}',
            Item::Admin => '\u{EA18}',
            Item::Pin => '\u{E718}',
            Item::Unpin => '\u{E77A}',
            Item::Location => '\u{E838}',
            Item::CopyPath => '\u{E8C8}',
            Item::Edit => '\u{E70F}',
            Item::Arrange => '\u{E7C2}',
            Item::Hide => '\u{ED1A}',
            Item::Uninstall => '\u{E74D}',
            Item::ChangeIcon => '\u{E91B}',
            Item::Rename => '\u{E8AC}',
            Item::Original => '\u{E72C}',
            Item::AddShortcut => '\u{E710}',
            Item::SortByName => '\u{E8CB}',
            Item::FindNew => '\u{E721}',
        }
    }

    /// What cannot be undone by the user in a click.
    pub fn danger(self) -> bool {
        self == Item::Uninstall
    }
}

/// The items for an app. Where the file is (apps of the Store have none) is asked of Windows.
pub fn items_for(id: &str) -> Vec<Item> {
    let mut items = vec![Item::Open, Item::Admin];
    let path = path_of(id);
    if let Some(exe) = path.as_deref().and_then(program_of) {
        items.push(if pinned(&exe) { Item::Unpin } else { Item::Pin });
    }
    if path.is_some() {
        items.push(Item::Location);
        items.push(Item::CopyPath);
    }
    items.extend([Item::Edit, Item::Arrange, Item::Hide]);
    // An added shortcut is not an installed program: hiding it takes it away.
    if !custom::is_shortcut(id) {
        items.push(Item::Uninstall);
    }
    items
}

/// Where the app is, as far as Windows says: the shortcut or the program from the Apps folder;
/// failing that, the program the item points to (programs that are not in the Start menu as a
/// file); failing that, the folder of the package (apps of the Store).
pub fn path_of(id: &str) -> Option<PathBuf> {
    if custom::is_shortcut(id) {
        return Some(PathBuf::from(id));
    }
    let name = WideStr::new(&custom::parsing_name(id));
    unsafe {
        let item: IShellItem = SHCreateItemFromParsingName(name.pcwstr(), None).ok()?;
        if let Ok(p) = item.GetDisplayName(SIGDN_FILESYSPATH) {
            let text = from_wide(p.as_wide());
            windows::Win32::System::Com::CoTaskMemFree(Some(p.0 as *const _));
            if !text.is_empty() {
                return Some(PathBuf::from(text));
            }
        }
        let item: IShellItem2 = item.cast().ok()?;
        // System.Link.TargetParsingPath, then System.AppUserModel.PackageInstallPath.
        let keys = [
            PROPERTYKEY {
                fmtid: GUID::from_u128(0xB9B4B3FC_2B51_4A42_B5D8_324146AFCF25),
                pid: 2,
            },
            PROPERTYKEY {
                fmtid: GUID::from_u128(0x9F4C2855_9F79_4B39_A8D0_E1D42DE1D5F3),
                pid: 15,
            },
        ];
        for key in keys {
            if let Ok(p) = item.GetString(&key) {
                let text = from_wide(p.as_wide());
                windows::Win32::System::Com::CoTaskMemFree(Some(p.0 as *const _));
                if !text.is_empty() && std::path::Path::new(&text).exists() {
                    return Some(PathBuf::from(text));
                }
            }
        }
        None
    }
}

/// The program behind an app, if it has one: where a bigger icon may be.
pub fn source_of(id: &str) -> Option<String> {
    path_of(id).as_deref().and_then(program_of)
}

/// The program a shortcut points to (or the program itself).
fn program_of(path: &std::path::Path) -> Option<String> {
    let text = path.to_string_lossy().into_owned();
    let lower = text.to_lowercase();
    if lower.ends_with(".exe") {
        return Some(text);
    }
    if !lower.ends_with(".lnk") {
        return None;
    }
    unsafe {
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).ok()?;
        let file: IPersistFile = link.cast().ok()?;
        file.Load(WideStr::new(&text).pcwstr(), STGM_READ).ok()?;
        let mut buf = [0u16; 520];
        let mut data = WIN32_FIND_DATAW::default();
        link.GetPath(&mut buf, &mut data, 0).ok()?;
        let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        let exe = from_wide(&buf[..len]);
        exe.to_lowercase().ends_with(".exe").then_some(exe)
    }
}

/// The items that take the user somewhere else: the Launchpad closes.
pub fn closes(item: Item) -> bool {
    matches!(
        item,
        Item::Open | Item::Admin | Item::Location | Item::Uninstall
    )
}

/// Runs the item. Windows runs a message loop of its own inside some of these (to open an app as
/// administrator, for one), so nothing of the Launchpad may be in use when this is called.
pub fn run(item: Item, id: &str) {
    let target = custom::parsing_name(id);
    match item {
        Item::Open => actions::ask_explorer(&target),
        Item::Admin => {
            let verb = WideStr::new("runas");
            let file = WideStr::new(&target);
            let r = unsafe {
                ShellExecuteW(
                    None,
                    verb.pcwstr(),
                    file.pcwstr(),
                    PCWSTR::null(),
                    PCWSTR::null(),
                    SW_SHOWNORMAL,
                )
            };
            if r.0 as isize <= 32 {
                error!(
                    "o Launchpad não conseguiu abrir como administrador: {}",
                    r.0 as isize
                );
            }
        }
        Item::Location => {
            if let Some(p) = path_of(id) {
                actions::ask_explorer(&format!("/select,\"{}\"", p.display()));
            }
        }
        Item::CopyPath => {
            if let Some(p) = path_of(id) {
                copy(&p.to_string_lossy());
            }
        }
        Item::Pin | Item::Unpin => {
            if let Some(exe) = path_of(id).as_deref().and_then(program_of) {
                set_pin(&exe, item == Item::Pin);
            }
        }
        // The list of programs of the Settings: from there Windows does the rest, with its own
        // confirmation.
        Item::Uninstall => actions::ask_explorer("ms-settings:appsfeatures"),
        // The others change the Launchpad itself: `lib.rs` does them.
        _ => {}
    }
}

fn copy(text: &str) {
    let wide: Vec<u16> = text.encode_utf16().chain(Some(0)).collect();
    unsafe {
        if OpenClipboard(None).is_err() {
            return;
        }
        let _ = EmptyClipboard();
        if let Ok(h) = GlobalAlloc(GMEM_MOVEABLE, wide.len() * 2) {
            let p = GlobalLock(h) as *mut u16;
            if !p.is_null() {
                std::ptr::copy_nonoverlapping(wide.as_ptr(), p, wide.len());
                let _ = GlobalUnlock(h);
                // 13 is CF_UNICODETEXT. After this the clipboard owns the memory.
                let _ = SetClipboardData(13, Some(HANDLE(h.0)));
            }
        }
        let _ = CloseClipboard();
    }
}

fn hidden_path() -> PathBuf {
    log::data_dir().join("launchpad.ocultos")
}

/// The ids of the apps the user hid.
pub fn hidden() -> HashSet<String> {
    fs::read_to_string(hidden_path())
        .map(|t| t.lines().map(str::to_string).collect())
        .unwrap_or_default()
}

pub fn hide(id: &str) {
    let mut all = hidden();
    all.insert(id.to_string());
    let text: String = all.iter().map(|i| format!("{i}\n")).collect();
    let _ = fs::write(hidden_path(), text);
}

// The apps pinned to the taskbar are a file that the taskbar reads (`fixados.txt`, one program
// per line). The panel changes it and then tells the taskbar with a message of Windows; this does
// the same, so the taskbar needs no timer and no new way of listening.

fn pins_path() -> PathBuf {
    log::data_dir().join("fixados.txt")
}

fn pinned(exe: &str) -> bool {
    fs::read_to_string(pins_path()).is_ok_and(|t| {
        t.lines().any(|l| {
            l.split('\t')
                .next()
                .is_some_and(|p| p.eq_ignore_ascii_case(exe))
        })
    })
}

fn set_pin(exe: &str, on: bool) {
    let text = fs::read_to_string(pins_path()).unwrap_or_default();
    let mut lines: Vec<&str> = text
        .lines()
        .filter(|l| !l.trim().is_empty())
        .filter(|l| {
            !l.split('\t')
                .next()
                .is_some_and(|p| p.eq_ignore_ascii_case(exe))
        })
        .collect();
    let added = format!("{exe}\t");
    if on {
        lines.push(&added);
    }
    let out: String = lines.iter().map(|l| format!("{l}\n")).collect();
    if let Err(e) = fs::write(pins_path(), out) {
        error!("o Launchpad não conseguiu salvar os apps fixados: {e}");
        return;
    }
    unsafe {
        if let Ok(dock) = FindWindowW(w!("KrakenDock"), None) {
            let m = RegisterWindowMessageW(WideStr::new(config::CHANGED).pcwstr());
            let _ = PostMessageW(Some(dock), m, WPARAM(0), LPARAM(0));
        }
    }
}
