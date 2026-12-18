//! The apps to show: the shortcuts of the Start menu, read when the Launchpad opens.

use std::fs;
use std::path::Path;

/// One app of the list.
pub struct App {
    pub name: String,
    /// The shortcut, which Explorer opens like a click in the Start menu.
    pub path: String,
    lower: String,
}

/// Every app of the Start menu (all users and this one), in alphabetical order.
pub fn installed() -> Vec<App> {
    let mut apps: Vec<App> = Vec::new();
    for var in ["ProgramData", "APPDATA"] {
        if let Ok(base) = std::env::var(var) {
            let folder = format!(r"{base}\Microsoft\Windows\Start Menu\Programs");
            scan(Path::new(&folder), &mut apps, 0);
        }
    }
    apps.sort_by(|a, b| a.lower.cmp(&b.lower));
    apps.dedup_by(|a, b| a.lower == b.lower);
    apps
}

fn scan(folder: &Path, apps: &mut Vec<App>, depth: u32) {
    let Ok(entries) = fs::read_dir(folder) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if depth < 4 {
                scan(&path, apps, depth + 1);
            }
        } else if path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("lnk"))
            && let Some(name) = path.file_stem().map(|s| s.to_string_lossy().into_owned())
        {
            apps.push(App {
                lower: name.to_lowercase(),
                name,
                path: path.to_string_lossy().into_owned(),
            });
        }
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
        App {
            name: name.into(),
            path: String::new(),
            lower: name.to_lowercase(),
        }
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
}
