//! The order of the icons on each screen. Kept in `ordem.txt`, one screen per line, so that a
//! dock made again (screens that changed, kraken that fell) has every icon where it was.

use std::cell::RefCell;
use std::path::PathBuf;

use kraken_core::error;

/// Screen, then the executables; tabs between them.
type Orders = Vec<(String, Vec<String>)>;

thread_local! {
    static ORDERS: RefCell<Orders> = const { RefCell::new(Vec::new()) };
}

fn file() -> PathBuf {
    kraken_core::log::data_dir().join("ordem.txt")
}

pub fn load() {
    ORDERS.set(read(&std::fs::read_to_string(file()).unwrap_or_default()));
}

/// The list of pinned apps was changed by hand: it decides.
pub fn forget() {
    ORDERS.set(Vec::new());
}

pub fn of(screen: &str) -> Vec<String> {
    ORDERS.with_borrow(|all| {
        let found = all.iter().find(|(s, _)| s == screen);
        found.map(|(_, o)| o.clone()).unwrap_or_default()
    })
}

pub fn keep(screen: &str, order: &[String]) {
    let text = ORDERS.with_borrow_mut(|all| put(all, screen, order).then(|| write(all)));
    if let Some(text) = text
        && let Err(e) = std::fs::write(file(), text)
    {
        error!("não consegui salvar a ordem dos ícones: {e}");
    }
}

/// True if it was another one before.
fn put(all: &mut Orders, screen: &str, order: &[String]) -> bool {
    match all.iter_mut().find(|(s, _)| s == screen) {
        Some((_, o)) if o == order => return false,
        Some((_, o)) => *o = order.to_vec(),
        None => all.push((screen.to_string(), order.to_vec())),
    }
    true
}

fn read(text: &str) -> Orders {
    let line = |l: &str| {
        let mut parts = l.split('\t').map(str::to_string);
        Some((parts.next()?, parts.collect()))
    };
    text.lines().filter_map(line).collect()
}

fn write(all: &Orders) -> String {
    all.iter()
        .map(|(s, o)| format!("{s}\t{}\n", o.join("\t")))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_screen_keeps_its_order() {
        let order = |s: &str| s.split(' ').map(str::to_string).collect::<Vec<_>>();
        let mut all = Orders::new();
        assert!(put(&mut all, "cima", &order("b a")));
        assert!(put(&mut all, "baixo", &order("a")));
        assert!(!put(&mut all, "cima", &order("b a")));
        assert!(put(&mut all, "cima", &order("c b a")));
        assert_eq!(read(&write(&all)), all);
        assert_eq!(all.len(), 2);
    }
}
