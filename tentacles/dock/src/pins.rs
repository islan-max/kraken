//! Apps the user pinned: they stay on every dock after being closed. Kept in `fixados.txt`,
//! one per line: the executable and, for Store apps, their id (tab between them).

use std::cell::RefCell;
use std::path::{Path, PathBuf};

use kraken_core::error;

use crate::apps::AppGroup;

#[derive(Clone)]
struct Pin {
    exe: String,
    /// AppUserModelID of a Store app (empty for the others).
    id: String,
}

thread_local! {
    static PINS: RefCell<Vec<Pin>> = const { RefCell::new(Vec::new()) };
}

fn file() -> PathBuf {
    kraken_core::log::data_dir().join("fixados.txt")
}

pub fn load() {
    let text = std::fs::read_to_string(file()).unwrap_or_default();
    let pins = text
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| {
            let (exe, id) = l.split_once('\t').unwrap_or((l, ""));
            Pin {
                exe: updated_path(exe).unwrap_or_else(|| exe.to_string()),
                id: id.to_string(),
            }
        })
        .collect();
    PINS.with(|p| *p.borrow_mut() = pins);
}

fn save() {
    let text: String = PINS.with(|p| {
        p.borrow()
            .iter()
            .map(|p| format!("{}\t{}\n", p.exe, p.id))
            .collect()
    });
    if let Err(e) = std::fs::write(file(), text) {
        error!("não consegui salvar os apps fixados: {e}");
    }
}

/// Store apps live in a folder with their version ("Nome_1.2.3_x64__abc"), which changes at
/// every update: this is the path without it, so the pin survives updates.
fn key(exe: &str) -> String {
    let exe = exe.to_ascii_lowercase();
    let Some((root, rest)) = exe.split_once("\\windowsapps\\") else {
        return exe;
    };
    let (folder, inner) = rest.split_once('\\').unwrap_or((rest, ""));
    let name = folder.split('_').next().unwrap_or_default();
    let publisher = folder.rsplit('_').next().unwrap_or_default();
    format!("{root}\\windowsapps\\{name}__{publisher}\\{inner}")
}

pub fn same(a: &str, b: &str) -> bool {
    a.eq_ignore_ascii_case(b) || key(a) == key(b)
}

/// Where a Store app went after an update, when its saved path is gone.
fn updated_path(exe: &str) -> Option<String> {
    if Path::new(exe).exists() {
        return None;
    }
    let at = exe.to_ascii_lowercase().find("\\windowsapps\\")? + "\\windowsapps\\".len();
    let (root, rest) = exe.split_at(at);
    let (_, inner) = rest.split_once('\\')?;
    std::fs::read_dir(root)
        .ok()?
        .flatten()
        .map(|e| e.path().join(inner).to_string_lossy().into_owned())
        .find(|p| same(p, exe) && Path::new(p).exists())
}

pub fn is_pinned(exe: &str) -> bool {
    PINS.with(|p| p.borrow().iter().any(|p| same(&p.exe, exe)))
}

/// Id of a pinned Store app.
pub fn id_of(exe: &str) -> Option<String> {
    PINS.with(|p| {
        p.borrow()
            .iter()
            .find(|p| same(&p.exe, exe) && !p.id.is_empty())
            .map(|p| p.id.clone())
    })
}

pub fn pin(exe: &str, id: Option<String>) {
    if !is_pinned(exe) {
        PINS.with(|p| {
            p.borrow_mut().push(Pin {
                exe: exe.to_string(),
                id: id.unwrap_or_default(),
            })
        });
        save();
    }
}

pub fn unpin(exe: &str) {
    PINS.with(|p| p.borrow_mut().retain(|p| !same(&p.exe, exe)));
    save();
}

/// Adds to `groups` the pinned apps that are not there, without windows.
pub fn add_closed(groups: &mut Vec<AppGroup>) {
    let mut moved = false;
    PINS.with(|pins| {
        for pin in pins.borrow_mut().iter_mut() {
            match groups.iter().find(|g| same(&g.exe, &pin.exe)) {
                Some(g) if !g.exe.eq_ignore_ascii_case(&pin.exe) => {
                    pin.exe = g.exe.clone();
                    moved = true;
                }
                Some(_) => {}
                None => groups.push(AppGroup {
                    exe: pin.exe.clone(),
                    pids: Vec::new(),
                    windows: Vec::new(),
                }),
            }
        }
    });
    if moved {
        save();
    }
}

/// The pinned executables, in order.
pub fn list() -> Vec<String> {
    PINS.with(|p| p.borrow().iter().map(|p| p.exe.clone()).collect())
}

/// Executable and id of every pinned app, for the settings panel.
pub fn entries() -> Vec<(String, String)> {
    PINS.with(|p| {
        let pins = p.borrow();
        pins.iter().map(|p| (p.exe.clone(), p.id.clone())).collect()
    })
}

/// The settings panel changed the list.
pub fn replace(all: &[(String, String)]) {
    let pins = all.iter().map(|(exe, id)| Pin {
        exe: exe.clone(),
        id: id.clone(),
    });
    PINS.with(|p| *p.borrow_mut() = pins.collect());
    save();
}

/// Keeps the order the user gave by dragging.
pub fn reorder(order: &[String]) {
    let before = list();
    PINS.with(|p| {
        p.borrow_mut()
            .sort_by_key(|p| order.iter().position(|e| same(e, &p.exe)))
    });
    if list() != before {
        save();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn store_app_survives_an_update() {
        let old = r"C:\Program Files\WindowsApps\Claude_1.2.0.0_x64__pzs8\app\Claude.exe";
        let new = r"C:\Program Files\WindowsApps\Claude_1.3.5.0_x64__pzs8\app\claude.exe";
        let other = r"C:\Program Files\WindowsApps\Outro_1.3.5.0_x64__pzs8\app\claude.exe";
        assert!(same(old, new));
        assert!(!same(old, other));
        assert!(!same(r"C:\a\x.exe", r"C:\b\x.exe"));
        assert!(same(r"C:\A\x.exe", r"c:\a\X.exe"));
    }
}
