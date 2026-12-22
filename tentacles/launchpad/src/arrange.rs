//! How the person arranged the apps: the order, and the folders. Until something is moved the
//! order is alphabetical; from then on what was arranged is kept in a file, and the apps that
//! come later go to the end.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::PathBuf;

use crate::apps::App;

/// One place of the grid.
#[derive(Clone, Debug, PartialEq)]
pub enum Slot {
    /// An app, by its place in the list of apps.
    App(usize),
    Folder(Folder),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Folder {
    pub name: String,
    pub apps: Vec<usize>,
}

pub const NEW_FOLDER: &str = "Pasta";

/// What is kept in the file: apps by their id, which does not change when others come and go.
enum Saved {
    App(String),
    Folder(String, Vec<String>),
}

fn path() -> PathBuf {
    kraken_core::log::data_dir().join("launchpad.arranjo")
}

fn read() -> Vec<Saved> {
    let Ok(text) = fs::read_to_string(path()) else {
        return Vec::new();
    };
    text.lines().filter_map(parse).collect()
}

fn parse(line: &str) -> Option<Saved> {
    let mut parts = line.split('\t');
    match parts.next()? {
        "A" => Some(Saved::App(parts.next()?.to_string())),
        "F" => {
            let name = parts.next()?.to_string();
            Some(Saved::Folder(name, parts.map(String::from).collect()))
        }
        _ => None,
    }
}

/// The slots with every folder opened: its apps take its place. For when folders are off.
pub fn flatten(slots: Vec<Slot>) -> Vec<Slot> {
    slots
        .into_iter()
        .flat_map(|s| match s {
            Slot::App(a) => vec![Slot::App(a)],
            Slot::Folder(f) => f.apps.into_iter().map(Slot::App).collect(),
        })
        .collect()
}

/// The slots to show: what was arranged first, then the apps nobody placed yet.
pub fn load(apps: &[App]) -> Vec<Slot> {
    build(apps, &read())
}

fn build(apps: &[App], saved: &[Saved]) -> Vec<Slot> {
    let index: HashMap<&str, usize> = apps
        .iter()
        .enumerate()
        .map(|(i, a)| (a.id.as_str(), i))
        .collect();
    let mut used = HashSet::new();
    let mut slots = Vec::new();
    for s in saved {
        match s {
            Saved::App(id) => {
                if let Some(&i) = index.get(id.as_str())
                    && used.insert(i)
                {
                    slots.push(Slot::App(i));
                }
            }
            Saved::Folder(name, ids) => {
                let members: Vec<usize> = ids
                    .iter()
                    .filter_map(|id| index.get(id.as_str()).copied())
                    .filter(|i| used.insert(*i))
                    .collect();
                // An app that went away may leave a folder with one: it is just the app.
                match members.len() {
                    0 => {}
                    1 => slots.push(Slot::App(members[0])),
                    _ => slots.push(Slot::Folder(Folder {
                        name: name.clone(),
                        apps: members,
                    })),
                }
            }
        }
    }
    slots.extend((0..apps.len()).filter(|i| !used.contains(i)).map(Slot::App));
    slots
}

pub fn save(apps: &[App], slots: &[Slot]) {
    let id = |i: &usize| apps[*i].id.as_str();
    let text: String = slots
        .iter()
        .map(|s| match s {
            Slot::App(i) => format!("A\t{}\n", id(i)),
            Slot::Folder(f) => format!(
                "F\t{}\t{}\n",
                f.name,
                f.apps.iter().map(id).collect::<Vec<_>>().join("\t")
            ),
        })
        .collect();
    let path = path();
    let temp = path.with_extension("tmp");
    if fs::write(&temp, text).is_ok() {
        let _ = fs::rename(&temp, &path);
    }
}

/// Puts the slot `from` before the slot `to` (`to` counts the slots as they are now; one past
/// the end puts it last). Returns where it ended up.
pub fn reorder(slots: &mut Vec<Slot>, from: usize, to: usize) -> usize {
    let slot = slots.remove(from);
    let at = if to > from { to - 1 } else { to }.min(slots.len());
    slots.insert(at, slot);
    at
}

/// Drops the app of slot `from` on slot `onto`: on an app it makes a folder with both, on a
/// folder it goes in. Folders do not go inside folders. Returns the slot that holds it now.
pub fn merge(slots: &mut Vec<Slot>, from: usize, onto: usize) -> Option<usize> {
    let Slot::App(app) = slots.get(from)?.clone() else {
        return None;
    };
    if from == onto {
        return None;
    }
    match slots.get_mut(onto)? {
        Slot::Folder(f) => f.apps.push(app),
        Slot::App(other) => {
            let other = *other;
            slots[onto] = Slot::Folder(Folder {
                name: NEW_FOLDER.into(),
                apps: vec![other, app],
            });
        }
    }
    slots.remove(from);
    Some(if from < onto { onto - 1 } else { onto })
}

/// Takes the member `pos` out of the folder in slot `folder` and puts it right after it. A
/// folder left with one app is just that app; with none, it goes away. Returns where the app is.
pub fn take_out(slots: &mut Vec<Slot>, folder: usize, pos: usize) -> Option<usize> {
    let Slot::Folder(f) = slots.get_mut(folder)? else {
        return None;
    };
    if pos >= f.apps.len() {
        return None;
    }
    let app = f.apps.remove(pos);
    let left = f.apps.len();
    let at = match left {
        0 => {
            slots[folder] = Slot::App(app);
            return Some(folder);
        }
        1 => {
            let rest = f.apps[0];
            slots[folder] = Slot::App(rest);
            folder + 1
        }
        _ => folder + 1,
    };
    slots.insert(at, Slot::App(app));
    Some(at)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn apps(n: usize) -> Vec<App> {
        (0..n)
            .map(|i| App::new(format!("App {i}"), format!("id{i}")))
            .collect()
    }

    fn plain(n: usize) -> Vec<Slot> {
        (0..n).map(Slot::App).collect()
    }

    #[test]
    fn nothing_saved_is_alphabetical() {
        assert_eq!(build(&apps(3), &[]), plain(3));
    }

    #[test]
    fn saved_order_wins_and_new_apps_go_last() {
        let saved = [Saved::App("id2".into()), Saved::App("id0".into())];
        assert_eq!(
            build(&apps(4), &saved),
            [Slot::App(2), Slot::App(0), Slot::App(1), Slot::App(3)]
        );
    }

    #[test]
    fn removed_apps_leave_folders_and_the_list() {
        let saved = [
            Saved::Folder("P".into(), vec!["id0".into(), "gone".into()]),
            Saved::App("gone2".into()),
            Saved::Folder("Q".into(), vec!["id1".into(), "id2".into()]),
        ];
        let slots = build(&apps(3), &saved);
        assert_eq!(slots[0], Slot::App(0));
        assert_eq!(
            slots[1],
            Slot::Folder(Folder {
                name: "Q".into(),
                apps: vec![1, 2]
            })
        );
        assert_eq!(slots.len(), 2);
    }

    #[test]
    fn reorder_forward_and_back() {
        let mut s = plain(4);
        assert_eq!(reorder(&mut s, 0, 3), 2);
        assert_eq!(s, [Slot::App(1), Slot::App(2), Slot::App(0), Slot::App(3)]);
        assert_eq!(reorder(&mut s, 3, 0), 0);
        assert_eq!(s[0], Slot::App(3));
        assert_eq!(reorder(&mut s, 0, 4), 3);
        assert_eq!(s[3], Slot::App(3));
    }

    #[test]
    fn app_on_app_makes_a_folder_where_the_target_was() {
        let mut s = plain(4);
        assert_eq!(merge(&mut s, 0, 2), Some(1));
        assert_eq!(s.len(), 3);
        assert_eq!(
            s[1],
            Slot::Folder(Folder {
                name: NEW_FOLDER.into(),
                apps: vec![2, 0]
            })
        );
        // The app goes into the folder that exists.
        assert_eq!(merge(&mut s, 2, 1), Some(1));
        assert!(matches!(&s[1], Slot::Folder(f) if f.apps == [2, 0, 3]));
    }

    #[test]
    fn folders_do_not_nest_and_nothing_merges_with_itself() {
        let mut s = plain(3);
        merge(&mut s, 0, 1);
        assert_eq!(merge(&mut s, 0, 1), None);
        assert_eq!(merge(&mut s, 1, 1), None);
    }

    #[test]
    fn taking_out_dissolves_small_folders() {
        let mut s = plain(3);
        merge(&mut s, 0, 1); // folder [1, 0], app 2
        assert_eq!(take_out(&mut s, 0, 1), Some(1));
        assert_eq!(s, [Slot::App(1), Slot::App(0), Slot::App(2)]);
        let mut s = vec![Slot::Folder(Folder {
            name: "F".into(),
            apps: vec![0, 1, 2],
        })];
        assert_eq!(take_out(&mut s, 0, 0), Some(1));
        assert!(matches!(&s[0], Slot::Folder(f) if f.apps == [1, 2]));
        assert_eq!(s[1], Slot::App(0));
    }
}
