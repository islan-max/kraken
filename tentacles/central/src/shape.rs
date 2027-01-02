//! How the person arranged the main page: the order and the width of the blocks, which buttons
//! each one has, and what is hidden. It is kept in `central-painel.txt`, read once when the
//! Central turns on and written when the person leaves the editing.

use std::path::{Path, PathBuf};

/// A block of the main page. The notifications are not here: they take what is left, at the end.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Block {
    Links,
    /// The volume and the brightness.
    Bars,
    Sound,
    Screen,
    Pc,
    Apps,
}

/// One button of a block.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Key {
    Wifi,
    Bluetooth,
    Cast,
    Quiet,
    Dark,
    Night,
    Project,
    Rate,
    Record,
    ScreenOff,
    Power,
    Awake,
    Mic,
    Clip,
    Off,
    /// The way into the editing: it can go anywhere, and never away.
    Edit,
}

use Block::*;
use Key::*;

/// The name in the file, the one on the screen, whether it fits in half a line, and its buttons
/// before the person changes anything.
const BLOCKS: [(Block, &str, &str, bool, &[Key]); 6] = [
    (
        Links,
        "conexao",
        "Conexão",
        true,
        &[Wifi, Bluetooth, Cast, Quiet],
    ),
    (Bars, "barras", "Volume e brilho", true, &[]),
    (Sound, "som", "Som", false, &[]),
    (
        Screen,
        "tela",
        "Tela",
        true,
        &[Dark, Night, Project, Rate, Record, ScreenOff],
    ),
    (Pc, "pc", "PC", true, &[Power, Awake, Mic, Clip, Off, Edit]),
    (Apps, "apps", "Apps ao fundo", false, &[]),
];

const KEYS: [(Key, &str); 16] = [
    (Wifi, "wifi"),
    (Bluetooth, "bluetooth"),
    (Cast, "tv"),
    (Quiet, "nao-perturbe"),
    (Dark, "escuro"),
    (Night, "luz-noturna"),
    (Project, "projetar"),
    (Rate, "taxa"),
    (Record, "gravar"),
    (ScreenOff, "apagar-tela"),
    (Power, "energia"),
    (Awake, "acordado"),
    (Mic, "microfone"),
    (Clip, "copiados"),
    (Off, "desligar"),
    (Edit, "editar"),
];

const HIDDEN: &str = "escondidos";

impl Block {
    fn row(self) -> &'static (Block, &'static str, &'static str, bool, &'static [Key]) {
        // Every block is in the list; a test goes through them all.
        BLOCKS.iter().find(|b| b.0 == self).unwrap_or(&BLOCKS[0])
    }

    pub fn title(self) -> &'static str {
        self.row().2
    }

    /// It may have half of a line.
    pub fn halves(self) -> bool {
        self.row().3
    }

    /// It is made of buttons, and takes those of the others.
    pub fn has_keys(self) -> bool {
        !self.row().4.is_empty()
    }
}

impl Key {
    /// The block where it is before the person changes anything.
    fn home(self) -> Block {
        BLOCKS
            .iter()
            .find(|b| b.4.contains(&self))
            .map_or(Pc, |b| b.0)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Button {
    pub key: Key,
    /// As wide as two, with how it is written beside it.
    pub wide: bool,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Piece {
    pub block: Block,
    pub half: bool,
    pub hidden: bool,
    pub keys: Vec<Button>,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Shape {
    pub pieces: Vec<Piece>,
    pub hidden: Vec<Button>,
}

impl Default for Shape {
    fn default() -> Self {
        let round = |key: &Key| Button {
            key: *key,
            wide: false,
        };
        Shape {
            pieces: BLOCKS
                .iter()
                .map(|(block, _, _, half, keys)| Piece {
                    block: *block,
                    half: *half,
                    hidden: false,
                    keys: keys.iter().map(round).collect(),
                })
                .collect(),
            hidden: Vec::new(),
        }
    }
}

impl Shape {
    pub fn piece(&self, b: Block) -> Option<&Piece> {
        self.pieces.iter().find(|p| p.block == b)
    }

    fn piece_mut(&mut self, b: Block) -> Option<&mut Piece> {
        self.pieces.iter_mut().find(|p| p.block == b)
    }

    /// The block where this button is, when it is not hidden by itself.
    pub fn place_of(&self, k: Key) -> Option<Block> {
        let has = |p: &&Piece| p.keys.iter().any(|b| b.key == k);
        self.pieces.iter().find(has).map(|p| p.block)
    }

    /// Takes the button out of where it is.
    fn take(&mut self, k: Key) -> Option<Button> {
        let all = self.pieces.iter_mut().map(|p| &mut p.keys);
        for list in all.chain(std::iter::once(&mut self.hidden)) {
            if let Some(i) = list.iter().position(|b| b.key == k) {
                return Some(list.remove(i));
            }
        }
        None
    }

    /// Puts the button in a block, before another one or at the end.
    pub fn put(&mut self, k: Key, into: Block, before: Option<Key>) {
        if !into.has_keys() || before == Some(k) {
            return;
        }
        let Some(b) = self.take(k) else { return };
        if let Some(p) = self.piece_mut(into) {
            let at = before.and_then(|o| p.keys.iter().position(|b| b.key == o));
            p.keys.insert(at.unwrap_or(p.keys.len()), b);
        }
    }

    /// Puts the block before another one or at the end.
    pub fn put_block(&mut self, b: Block, before: Option<Block>) {
        if before == Some(b) {
            return;
        }
        let Some(i) = self.pieces.iter().position(|p| p.block == b) else {
            return;
        };
        let p = self.pieces.remove(i);
        let at = before.and_then(|o| self.pieces.iter().position(|p| p.block == o));
        self.pieces.insert(at.unwrap_or(self.pieces.len()), p);
    }

    pub fn hide(&mut self, k: Key) {
        if k != Edit
            && self.place_of(k).is_some()
            && let Some(b) = self.take(k)
        {
            self.hidden.push(b);
        }
    }

    /// Back to the end of its first block, or of another that can be seen.
    pub fn show(&mut self, k: Key) {
        let seen = |s: &Shape, b: Block| s.piece(b).is_some_and(|p| !p.hidden);
        let home = k.home();
        let to = if seen(self, home) {
            Some(home)
        } else {
            self.other_for_keys(home)
        };
        self.put(k, to.unwrap_or(home), None);
    }

    /// The last block that can be seen and takes buttons, other than `b`.
    fn other_for_keys(&self, b: Block) -> Option<Block> {
        let fits = |p: &&Piece| p.block != b && !p.hidden && p.block.has_keys();
        self.pieces.iter().rfind(fits).map(|p| p.block)
    }

    /// The button of the editing needs somewhere to be.
    pub fn can_hide(&self, b: Block) -> bool {
        self.place_of(Edit) != Some(b) || self.other_for_keys(b).is_some()
    }

    /// The block goes away with its buttons, except the one that brings it back.
    pub fn hide_block(&mut self, b: Block) {
        if self.place_of(Edit) == Some(b) {
            let Some(other) = self.other_for_keys(b) else {
                return;
            };
            self.put(Edit, other, None);
        }
        if let Some(p) = self.piece_mut(b) {
            p.hidden = true;
        }
    }

    pub fn show_block(&mut self, b: Block) {
        if let Some(p) = self.piece_mut(b) {
            p.hidden = false;
        }
    }

    /// Half a line, or all of it.
    pub fn resize(&mut self, b: Block) {
        if let Some(p) = self.piece_mut(b) {
            p.half = !p.half && b.halves();
        }
    }

    pub fn widen(&mut self, k: Key) {
        let all = self.pieces.iter_mut().flat_map(|p| &mut p.keys);
        if let Some(b) = all.chain(&mut self.hidden).find(|b| b.key == k) {
            b.wide = !b.wide;
        }
    }

    fn write(&self) -> String {
        let mut text = String::new();
        let mut keys = |head: String, list: &[Button]| {
            text += &head;
            text.push('\n');
            for b in list {
                let name = KEYS.iter().find(|k| k.0 == b.key).map_or("", |k| k.1);
                text += name;
                text += if b.wide { " largo\n" } else { "\n" };
            }
        };
        for p in &self.pieces {
            let half = if p.half { " metade" } else { "" };
            let hidden = if p.hidden { " escondido" } else { "" };
            keys(format!("bloco {}{half}{hidden}", p.block.row().1), &p.keys);
        }
        keys(HIDDEN.into(), &self.hidden);
        text
    }

    /// What is written there, whatever it is: names that are not known are left out, and what is
    /// missing (a button of a newer version) goes to where it is born.
    fn read(text: &str) -> Self {
        let mut s = Shape {
            pieces: Vec::new(),
            hidden: Vec::new(),
        };
        // Where the next buttons go: a block by its place in the list, or the hidden ones.
        let mut at = None;
        for line in text.lines() {
            let mut words = line.split_whitespace();
            let first = words.next().unwrap_or_default();
            if first == HIDDEN {
                at = Some(None);
            } else if first == "bloco" {
                let name = words.next().unwrap_or_default();
                let known = BLOCKS.iter().find(|b| b.1 == name).map(|b| b.0);
                let new = known.filter(|b| s.piece(*b).is_none());
                at = new.map(|block| {
                    let rest: Vec<&str> = words.collect();
                    s.pieces.push(Piece {
                        block,
                        half: block.halves() && rest.contains(&"metade"),
                        hidden: rest.contains(&"escondido"),
                        keys: Vec::new(),
                    });
                    Some(s.pieces.len() - 1)
                });
            } else if let (Some(to), Some((key, _))) = (at, KEYS.iter().find(|k| k.1 == first)) {
                let there = s.place_of(*key).is_some() || s.hidden.iter().any(|b| b.key == *key);
                let wide = words.next() == Some("largo");
                let b = Button { key: *key, wide };
                match to {
                    _ if there => {}
                    Some(i) if s.pieces[i].block.has_keys() => s.pieces[i].keys.push(b),
                    None if *key != Edit => s.hidden.push(b),
                    _ => {}
                }
            }
        }
        for p in Shape::default().pieces {
            if s.piece(p.block).is_none() {
                s.pieces.push(Piece {
                    keys: Vec::new(),
                    ..p
                });
            }
        }
        for (key, _) in KEYS {
            if s.place_of(key).is_none() && !s.hidden.iter().any(|b| b.key == key) {
                let b = Button { key, wide: false };
                if let Some(p) = s.piece_mut(key.home()) {
                    p.keys.push(b);
                }
            }
        }
        if let Some(b) = s.place_of(Edit) {
            s.show_block(b);
        }
        s
    }

    pub fn load() -> Self {
        Self::load_from(&file())
    }

    fn load_from(file: &Path) -> Self {
        std::fs::read_to_string(file).map_or_else(|_| Shape::default(), |t| Shape::read(&t))
    }

    pub fn save(&self) -> bool {
        self.save_to(&file())
    }

    fn save_to(&self, file: &Path) -> bool {
        let new = file.with_extension("novo");
        std::fs::write(&new, self.write()).is_ok() && std::fs::rename(&new, file).is_ok()
    }
}

fn file() -> PathBuf {
    kraken_core::log::data_dir().join("central-painel.txt")
}

/// One line of blocks, by their numbers.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Line {
    pub first: usize,
    pub second: Option<usize>,
    /// The first one was made for all of the line, or what goes beside it is not on this PC.
    pub whole: bool,
}

/// The blocks in lines: for each one, whether it takes half of a line and whether this PC has it.
/// Those of half a line go in pairs, each one in the first place that is free, so that a whole
/// one in the middle does not leave a hole above it.
pub fn lines(blocks: &[(bool, bool)]) -> Vec<Line> {
    let mut out: Vec<Line> = Vec::new();
    let mut free = None;
    for (i, (half, _)) in blocks.iter().enumerate() {
        if let Some(line) = free.take_if(|_| *half) {
            let line: &mut Line = &mut out[line];
            line.second = Some(i);
            continue;
        }
        if *half {
            free = Some(out.len());
        }
        out.push(Line {
            first: i,
            second: None,
            whole: !half,
        });
    }
    let here = |i: &usize| blocks[*i].1;
    out.retain_mut(|l| {
        let (first, second) = (here(&l.first), l.second.filter(here));
        l.whole |= l.second.is_some() && !(first && second.is_some());
        l.second = second;
        if !first && let Some(other) = l.second.take() {
            l.first = other;
            return true;
        }
        first
    });
    out
}

/// In which line and column each button goes, in `columns` columns, where a wide one takes two;
/// each in the first place where it fits.
pub fn grid(wide: impl Iterator<Item = bool>, columns: usize) -> Vec<(usize, usize)> {
    let mut lines: Vec<u8> = Vec::new();
    wide.map(|w| {
        let size = if w { 2.min(columns) } else { 1 };
        let mask = (1u8 << size) - 1;
        for row in 0.. {
            if row == lines.len() {
                lines.push(0);
            }
            if let Some(col) = (0..=columns - size).find(|c| lines[row] & (mask << c) == 0) {
                lines[row] |= mask << col;
                return (row, col);
            }
        }
        unreachable!("sempre cabe numa linha nova")
    })
    .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keys(s: &Shape, b: Block) -> Vec<Key> {
        s.piece(b).unwrap().keys.iter().map(|b| b.key).collect()
    }

    /// Each button and each block once, and the way back in sight.
    fn whole(s: &Shape) {
        for (k, _) in KEYS {
            let all = s.pieces.iter().flat_map(|p| &p.keys).chain(&s.hidden);
            assert_eq!(all.filter(|b| b.key == k).count(), 1, "{k:?} em {s:?}");
        }
        for (b, ..) in BLOCKS {
            assert_eq!(s.pieces.iter().filter(|p| p.block == b).count(), 1);
        }
        let home = s.place_of(Edit).unwrap();
        assert!(!s.piece(home).unwrap().hidden, "{s:?}");
    }

    #[test]
    fn what_is_written_comes_back_the_same() {
        let mut s = Shape::default();
        assert_eq!(Shape::read(&s.write()), s);
        s.put(Mic, Links, Some(Wifi));
        s.put_block(Apps, Some(Links));
        s.widen(Wifi);
        s.widen(Rate);
        s.hide(Rate);
        s.resize(Screen);
        s.hide_block(Sound);
        whole(&s);
        assert_eq!(Shape::read(&s.write()), s);
    }

    #[test]
    fn a_file_that_makes_no_sense_gives_a_whole_panel() {
        for text in [
            "",
            "lixo",
            "wifi\nbloco\nbloco nada metade\nescuro",
            "bloco pc escondido\neditar\neditar\nwifi\nwifi",
            "escondidos\neditar\nwifi",
            "bloco som metade\nwifi\nbloco som\nbloco conexao\nwifi largo\ncoisa-nova",
        ] {
            let s = Shape::read(text);
            whole(&s);
            assert!(!s.piece(Sound).unwrap().half);
        }
        // A button that this file does not know yet is born in its own block.
        let old = Shape::default().write().replace("gravar\n", "");
        assert_eq!(keys(&Shape::read(&old), Screen).last(), Some(&Record));
    }

    #[test]
    fn a_button_takes_the_place_of_another() {
        let mut s = Shape::default();
        s.put(Quiet, Links, Some(Wifi));
        assert_eq!(keys(&s, Links), [Quiet, Wifi, Bluetooth, Cast]);
        s.put(Quiet, Links, None);
        assert_eq!(keys(&s, Links), [Wifi, Bluetooth, Cast, Quiet]);
        s.put(Wifi, Pc, Some(Awake));
        assert_eq!(keys(&s, Pc)[..3], [Power, Wifi, Awake]);
        // A block with no buttons takes none, and the button stays where it was.
        s.put(Wifi, Sound, None);
        s.put(Wifi, Pc, Some(Wifi));
        assert_eq!(s.place_of(Wifi), Some(Pc));
        whole(&s);
    }

    #[test]
    fn what_was_hidden_comes_back() {
        let mut s = Shape::default();
        s.widen(Dark);
        s.hide(Dark);
        s.hide(Dark);
        assert_eq!((s.hidden.len(), s.place_of(Dark)), (1, None));
        s.show(Dark);
        let last = *s.piece(Screen).unwrap().keys.last().unwrap();
        assert_eq!((last.key, last.wide), (Dark, true));
        // Its own block is hidden: it shows up in one that is not.
        s.hide(Dark);
        s.hide_block(Screen);
        s.show(Dark);
        assert_eq!(s.place_of(Dark), Some(Pc));
        whole(&s);
    }

    #[test]
    fn the_button_of_the_editing_never_goes_away() {
        let mut s = Shape::default();
        s.hide(Edit);
        assert_eq!(s.place_of(Edit), Some(Pc));
        s.hide_block(Pc);
        assert_eq!(s.place_of(Edit), Some(Screen));
        s.hide_block(Screen);
        assert_eq!(s.place_of(Edit), Some(Links));
        assert!(!s.can_hide(Links) && s.can_hide(Sound));
        s.hide_block(Links);
        whole(&s);
        s.show_block(Pc);
        assert!(s.can_hide(Links));
    }

    #[test]
    fn halves_go_in_pairs_with_no_hole_above() {
        let at = |halves: &[bool]| {
            let all: Vec<_> = halves.iter().map(|h| (*h, true)).collect();
            let pair = |l: &Line| (l.first, l.second);
            lines(&all).iter().map(pair).collect::<Vec<_>>()
        };
        assert_eq!(
            at(&[true, true, false, true, true, false]),
            [(0, Some(1)), (2, None), (3, Some(4)), (5, None)]
        );
        assert_eq!(
            at(&[true, false, true, true]),
            [(0, Some(2)), (1, None), (3, None)]
        );
        assert_eq!(at(&[]), []);
    }

    #[test]
    fn beside_what_the_pc_does_not_have_a_block_is_whole() {
        let line = |first, second, whole| Line {
            first,
            second,
            whole,
        };
        let (has, lacks) = ((true, true), (true, false));
        assert_eq!(lines(&[has, lacks]), [line(0, None, true)]);
        assert_eq!(lines(&[lacks, has]), [line(1, None, true)]);
        assert_eq!(lines(&[lacks]), []);
        // Nobody beside it, which is not the same.
        assert_eq!(lines(&[has]), [line(0, None, false)]);
        assert_eq!(lines(&[has, has]), [line(0, Some(1), false)]);
    }

    #[test]
    fn a_wide_button_takes_two_places() {
        let at = |wide: &[bool], n| grid(wide.iter().copied(), n);
        assert_eq!(at(&[false; 3], 2), [(0, 0), (0, 1), (1, 0)]);
        // The round one after it fills the hole that the wide one left.
        assert_eq!(at(&[false, true, false], 2), [(0, 0), (1, 0), (0, 1)]);
        assert_eq!(
            at(&[true, false, true, false], 4),
            [(0, 0), (0, 2), (1, 0), (0, 3)]
        );
    }

    #[test]
    fn it_is_kept_in_a_file() {
        let file = std::env::temp_dir().join(format!("kraken-painel-{}.txt", std::process::id()));
        assert_eq!(Shape::load_from(&file), Shape::default());
        let mut s = Shape::default();
        s.hide(Cast);
        assert!(s.save_to(&file));
        assert_eq!(Shape::load_from(&file), s);
        let _ = std::fs::remove_file(&file);
    }
}
