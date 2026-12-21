//! The options of an app (right click, or the left button held): what each one does, and the list
//! of apps the user chose to hide.

use std::collections::HashSet;
use std::fs;
use std::path::PathBuf;

use kraken_core::win::{WideStr, from_wide};
use kraken_core::{error, log};
use kraken_dock::actions;
use windows::Win32::Foundation::HANDLE;
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData,
};
use windows::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock};
use windows::Win32::UI::Shell::{
    IShellItem, SHCreateItemFromParsingName, SIGDN_FILESYSPATH, ShellExecuteW,
};
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows::core::PCWSTR;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Item {
    Open,
    Admin,
    Location,
    CopyPath,
    Hide,
    Uninstall,
}

impl Item {
    pub fn label(self) -> &'static str {
        match self {
            Item::Open => "Abrir",
            Item::Admin => "Abrir como administrador",
            Item::Location => "Abrir local do arquivo",
            Item::CopyPath => "Copiar caminho",
            Item::Hide => "Esconder da lista",
            Item::Uninstall => "Desinstalar",
        }
    }
}

/// The items for an app. Where the file is (apps of the Store have none) is asked of Windows.
pub fn items_for(id: &str) -> Vec<Item> {
    let mut items = vec![Item::Open, Item::Admin];
    if path_of(id).is_some() {
        items.push(Item::Location);
        items.push(Item::CopyPath);
    }
    items.push(Item::Hide);
    items.push(Item::Uninstall);
    items
}

/// The file Windows has for the app in the Apps folder (the shortcut or the program).
pub fn path_of(id: &str) -> Option<PathBuf> {
    let name = WideStr::new(&format!(r"shell:AppsFolder\{id}"));
    unsafe {
        let item: IShellItem = SHCreateItemFromParsingName(name.pcwstr(), None).ok()?;
        let p = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let text = from_wide(p.as_wide());
        windows::Win32::System::Com::CoTaskMemFree(Some(p.0 as *const _));
        (!text.is_empty()).then(|| PathBuf::from(text))
    }
}

/// Runs the item. True if the Launchpad should close.
pub fn run(item: Item, id: &str) -> bool {
    let target = format!(r"shell:AppsFolder\{id}");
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
        Item::Hide => hide(id),
        // The list of programs of the Settings: from there Windows does the rest, with its own
        // confirmation.
        Item::Uninstall => actions::ask_explorer("ms-settings:appsfeatures"),
    }
    true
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

fn hide(id: &str) {
    let mut all = hidden();
    all.insert(id.to_string());
    let text: String = all.iter().map(|i| format!("{i}\n")).collect();
    let _ = fs::write(hidden_path(), text);
}
