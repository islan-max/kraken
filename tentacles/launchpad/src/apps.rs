//! The apps to show: the same list as "All apps" in the Start menu, which Windows keeps in the
//! Apps folder (programs and Store apps, with the names in the language of the user).
//!
//! The list is kept in a file. The file is deleted when Windows says that something was
//! installed or removed (see `ears.rs`), so it is read again only when needed, never on a timer.

use std::fs;
use std::path::PathBuf;

use kraken_core::win::from_wide;
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::UI::Shell::{
    BHID_EnumItems, FOLDERID_AppsFolder, IEnumShellItems, IShellItem, KF_FLAG_DEFAULT,
    SHGetKnownFolderItem, SIGDN_NORMALDISPLAY, SIGDN_PARENTRELATIVEPARSING,
};
use windows::core::Result;

/// One app of the list.
pub struct App {
    pub name: String,
    /// What the Apps folder calls it: opens with `shell:AppsFolder\<id>`.
    pub id: String,
    lower: String,
}

impl App {
    pub(crate) fn new(name: String, id: String) -> Self {
        App {
            lower: name.to_lowercase(),
            name,
            id,
        }
    }
}

/// Where the list is kept between one opening and the other.
pub fn cache_path() -> PathBuf {
    kraken_core::log::data_dir().join("launchpad.lista")
}

/// Every app, in alphabetical order. From the file when it is there, else from Windows.
pub fn installed() -> Vec<App> {
    let hidden = crate::menu::hidden();
    let mut apps = all();
    apps.extend(
        crate::custom::shortcuts()
            .into_iter()
            .map(|(name, id)| App::new(name, id)),
    );
    apps.retain(|a| !hidden.contains(&a.id));
    let names = crate::custom::names();
    for a in &mut apps {
        if let Some(n) = names.get(&a.id) {
            *a = App::new(n.clone(), std::mem::take(&mut a.id));
        }
    }
    apps.sort_by(|a, b| a.lower.cmp(&b.lower));
    apps
}

fn all() -> Vec<App> {
    if let Some(apps) = read_cache() {
        return apps;
    }
    let apps = from_windows().unwrap_or_default();
    // Nothing found is not worth keeping: the next opening tries again.
    if !apps.is_empty() {
        write_cache(&apps);
    }
    apps
}

fn read_cache() -> Option<Vec<App>> {
    let text = fs::read_to_string(cache_path()).ok()?;
    let apps: Vec<App> = text
        .lines()
        .filter_map(|l| l.split_once('\t'))
        .map(|(name, id)| App::new(name.into(), id.into()))
        .collect();
    (!apps.is_empty()).then_some(apps)
}

fn write_cache(apps: &[App]) {
    let text: String = apps
        .iter()
        .map(|a| format!("{}\t{}\n", a.name, a.id))
        .collect();
    // Written whole and moved into place, so that a reading never sees half of it.
    let path = cache_path();
    let temp = path.with_extension("tmp");
    if fs::write(&temp, text).is_ok() {
        let _ = fs::rename(&temp, &path);
    }
}

/// Windows has no use for these in a list of apps to open.
fn is_noise(name: &str, id: &str) -> bool {
    let n = name.to_lowercase();
    let i = id.to_lowercase();
    // Help files and pages are not programs.
    [".chm", ".url", ".txt", ".pdf", ".html"]
        .iter()
        .any(|e| i.ends_with(e))
        || ["uninstall", "desinstalar", "documentation", "documentação"]
            .iter()
            .any(|w| n.starts_with(w))
}

fn from_windows() -> Result<Vec<App>> {
    unsafe {
        let folder: IShellItem = SHGetKnownFolderItem(&FOLDERID_AppsFolder, KF_FLAG_DEFAULT, None)?;
        let items: IEnumShellItems = folder.BindToHandler(None, &BHID_EnumItems)?;
        let text = |item: &IShellItem, kind| -> Option<String> {
            let p = item.GetDisplayName(kind).ok()?;
            let s = from_wide(p.as_wide());
            CoTaskMemFree(Some(p.0 as *const _));
            Some(s)
        };
        let mut apps = Vec::new();
        loop {
            let mut one = [None];
            let mut got = 0;
            items.Next(&mut one, Some(&mut got))?;
            let Some(item) = one[0].take().filter(|_| got == 1) else {
                break;
            };
            let (Some(name), Some(id)) = (
                text(&item, SIGDN_NORMALDISPLAY),
                text(&item, SIGDN_PARENTRELATIVEPARSING),
            ) else {
                continue;
            };
            if !name.is_empty() && !id.is_empty() && !is_noise(&name, &id) {
                apps.push(App::new(name, id));
            }
        }
        apps.sort_by(|a, b| a.lower.cmp(&b.lower));
        apps.dedup_by(|a, b| a.id == b.id);
        Ok(apps)
    }
}

/// The apps that match `query`: names that start with it first, then the ones that have it.
pub fn filter<'a>(apps: &'a [App], query: &str) -> Vec<&'a App> {
    if query.is_empty() {
        return apps.iter().collect();
    }
    let q = query.to_lowercase();
    let mut found: Vec<&App> = apps.iter().filter(|a| a.lower.starts_with(&q)).collect();
    found.extend(
        apps.iter()
            .filter(|a| !a.lower.starts_with(&q) && a.lower.contains(&q)),
    );
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app(name: &str) -> App {
        App::new(name.into(), String::new())
    }

    #[test]
    fn prefix_comes_before_contains() {
        let apps = [
            app("Calculadora"),
            app("Bloco de Notas"),
            app("Notepad++"),
            app("Notas"),
        ];
        let names: Vec<&str> = filter(&apps, "nota")
            .iter()
            .map(|a| a.name.as_str())
            .collect();
        assert_eq!(names, ["Notas", "Bloco de Notas"]);
    }

    #[test]
    fn empty_query_keeps_everything() {
        let apps = [app("A"), app("B")];
        assert_eq!(filter(&apps, "").len(), 2);
    }

    #[test]
    fn noise_is_left_out() {
        assert!(is_noise("Desinstalar o MPC-HC", "x\\uninst.exe"));
        assert!(is_noise("Documentation for UWP Apps", "x"));
        assert!(is_noise("Ajuda do WinRAR", r"{GUID}\WinRAR\WinRAR.chm"));
        assert!(!is_noise("Git Bash", r"{GUID}\Git\git-bash.exe"));
    }
}
