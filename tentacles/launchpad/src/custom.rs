//! What the user changes by hand: shortcuts added to the list, and the name or the icon of an app.
//! Windows' own list is never touched.
//!
//! - Added shortcuts are copies of `.lnk` files in `%LOCALAPPDATA%\kraken\atalhos`.
//! - New names are in `launchpad.nomes` (one `id<TAB>name` per line).
//! - New icons are copies of the chosen file in `icones-proprios`.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use kraken_core::win::{WideStr, from_wide};
use kraken_core::{error, log};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
    CoTaskMemFree, CoUninitialize,
};
use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use windows::Win32::UI::Shell::{
    FOS_FILEMUSTEXIST, FOS_NODEREFERENCELINKS, FileOpenDialog, IFileOpenDialog, SIGDN_FILESYSPATH,
};
use windows::core::PCWSTR;

/// The app to put in focus at the next opening (the one just added or found).
static SHOW: Mutex<Option<String>> = Mutex::new(None);

pub fn show_next(id: String) {
    *SHOW.lock().unwrap() = Some(id);
}

pub fn take_show() -> Option<String> {
    SHOW.lock().unwrap().take()
}

fn shortcuts_dir() -> PathBuf {
    log::data_dir().join("atalhos")
}

fn icons_dir() -> PathBuf {
    log::data_dir().join("icones-proprios")
}

fn names_path() -> PathBuf {
    log::data_dir().join("launchpad.nomes")
}

/// An app that the user added: its id is the path of the copy of the shortcut.
pub fn is_shortcut(id: &str) -> bool {
    let p = Path::new(id);
    p.is_absolute() && p.extension().is_some_and(|e| e.eq_ignore_ascii_case("lnk"))
}

/// What the shell calls the app: an added shortcut is a file, the others are in the Apps folder.
pub fn parsing_name(id: &str) -> String {
    if is_shortcut(id) {
        id.to_string()
    } else {
        format!(r"shell:AppsFolder\{id}")
    }
}

/// The added shortcuts, as (name, id).
pub fn shortcuts() -> Vec<(String, String)> {
    let Ok(dir) = fs::read_dir(shortcuts_dir()) else {
        return Vec::new();
    };
    dir.flatten()
        .filter_map(|f| {
            let path = f.path();
            let id = path.to_str()?.to_string();
            let name = path.file_stem()?.to_str()?.to_string();
            is_shortcut(&id).then_some((name, id))
        })
        .collect()
}

pub fn remove_shortcut(id: &str) {
    if is_shortcut(id) && Path::new(id).starts_with(shortcuts_dir()) {
        let _ = fs::remove_file(id);
    }
}

pub fn names() -> HashMap<String, String> {
    fs::read_to_string(names_path())
        .map(|t| {
            t.lines()
                .filter_map(|l| l.split_once('\t'))
                .map(|(i, n)| (i.to_string(), n.to_string()))
                .collect()
        })
        .unwrap_or_default()
}

/// Gives the app another name; an empty one brings back the name of Windows.
pub fn set_name(id: &str, name: &str) {
    let mut all = names();
    let name = name.trim();
    if name.is_empty() {
        all.remove(id);
    } else {
        all.insert(id.to_string(), name.to_string());
    }
    let text: String = all.iter().map(|(i, n)| format!("{i}\t{n}\n")).collect();
    let _ = fs::write(names_path(), text);
}

fn key(id: &str) -> String {
    // FNV-1a: the name of the file cannot hold what is in an id.
    let mut h: u64 = 0xcbf29ce484222325;
    for b in id.bytes() {
        h = (h ^ b as u64).wrapping_mul(0x100000001b3);
    }
    format!("{h:016x}")
}

/// The picture the user chose for the app, if there is one.
pub fn icon_of(id: &str) -> Option<PathBuf> {
    let name = key(id);
    ["png", "ico", "jpg", "jpeg", "bmp", "exe"]
        .iter()
        .map(|e| icons_dir().join(format!("{name}.{e}")))
        .find(|p| p.exists())
}

pub fn reset_icon(id: &str) {
    while let Some(p) = icon_of(id) {
        if fs::remove_file(p).is_err() {
            break;
        }
    }
}

fn set_icon(id: &str, from: &Path) -> std::io::Result<()> {
    let ext = from
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("png")
        .to_lowercase();
    reset_icon(id);
    fs::create_dir_all(icons_dir())?;
    fs::copy(from, icons_dir().join(format!("{}.{ext}", key(id))))?;
    Ok(())
}

/// What the file window is for.
pub enum Pick {
    /// A shortcut to add to the list.
    Shortcut,
    /// A picture for the app with this id.
    Icon(String),
}

/// Opens the file window of Windows in a thread of its own (the screen never waits for it), does
/// what was chosen and then calls `done`, chosen or not.
pub fn pick(what: Pick, done: impl FnOnce() + Send + 'static) {
    let spawned = std::thread::Builder::new()
        .name("launchpad-arquivo".into())
        .spawn(move || {
            unsafe {
                let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            }
            if let Some(path) = choose(matches!(what, Pick::Shortcut)) {
                match what {
                    Pick::Shortcut => add_shortcut(&path),
                    Pick::Icon(id) => match set_icon(&id, &path) {
                        Ok(()) => {
                            crate::loader::discard(&id);
                            show_next(id);
                        }
                        Err(e) => error!("o Launchpad não guardou o ícone escolhido: {e}"),
                    },
                }
            }
            unsafe { CoUninitialize() };
            done();
        });
    if let Err(e) = spawned {
        error!("o Launchpad não abriu a janela de arquivos: {e}");
    }
}

fn add_shortcut(from: &Path) {
    let Some(name) = from.file_name() else {
        return;
    };
    let to = shortcuts_dir().join(name);
    let copied = fs::create_dir_all(shortcuts_dir()).and_then(|()| fs::copy(from, &to));
    match copied {
        Ok(_) => {
            if let Some(id) = to.to_str() {
                show_next(id.to_string());
            }
        }
        Err(e) => error!("o Launchpad não guardou o atalho: {e}"),
    }
}

/// The path the user chose; `None` if the window was closed.
fn choose(shortcut: bool) -> Option<PathBuf> {
    let (kind, spec) = if shortcut {
        ("Atalhos", "*.lnk")
    } else {
        ("Imagens e ícones", "*.png;*.ico;*.jpg;*.jpeg;*.bmp;*.exe")
    };
    let (kind, spec) = (WideStr::new(kind), WideStr::new(spec));
    unsafe {
        let dialog: IFileOpenDialog =
            CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        let filter = [COMDLG_FILTERSPEC {
            pszName: PCWSTR(kind.pcwstr().0),
            pszSpec: PCWSTR(spec.pcwstr().0),
        }];
        dialog.SetFileTypes(&filter).ok()?;
        let mut options = dialog.GetOptions().ok()? | FOS_FILEMUSTEXIST;
        if shortcut {
            // Without this the window hands back the program the shortcut points to.
            options |= FOS_NODEREFERENCELINKS;
        }
        dialog.SetOptions(options).ok()?;
        dialog.Show(None).ok()?;
        let p = dialog
            .GetResult()
            .ok()?
            .GetDisplayName(SIGDN_FILESYSPATH)
            .ok()?;
        let text = from_wide(p.as_wide());
        CoTaskMemFree(Some(p.0 as *const _));
        Some(PathBuf::from(text))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_full_path_to_a_shortcut_is_a_shortcut() {
        assert!(is_shortcut(r"C:\x\atalhos\Meu app.lnk"));
        assert!(!is_shortcut(r"{6D809377-6AF0}\Git\git.exe"));
        assert!(!is_shortcut("Microsoft.WindowsCalculator!App"));
        assert_eq!(parsing_name("a!App"), r"shell:AppsFolder\a!App");
        assert_eq!(parsing_name(r"C:\a.lnk"), r"C:\a.lnk");
    }
}
