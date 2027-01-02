//! The main page while the person arranges it: blocks and buttons are dragged on the panel itself,
//! a tap makes a button wide or round again, and what is not wanted waits in the tray below.
//!
//! Where a thing would fall is worked out from how the page was when it was picked up and from
//! where the mouse is now, never from the last place it fell: so nothing jumps back and forth.

use std::time::{Duration, Instant};

use crate::paint::{AREA_RADIUS, Ghost, TILE_RADIUS};
use crate::shape::{self, Block, Button, Key, Shape};
use crate::ui::{
    self, APP_H, Act, BARS_H, CELL_GAP, CIRCLE, GAP, Grip, HEADER_H, Item, LESS, Look, Mark, Model,
    NARROW, PAD, Rect, SOUND_H, TAG_H, WIDEN,
};

/// How far the mouse goes, with the button down, before it is a drag and not a tap.
const SLACK: f32 = 6.0;
const HINT_H: f32 = 22.0;
/// The two small buttons at the right of the name of a block.
const TOOL: f32 = 27.0;
/// The one over a button, and what of it can be touched.
const BADGE: f32 = 26.0;
/// Hidden buttons in a line of the tray, and the pills of the hidden blocks.
const TRAY_LINE: usize = 5;
const PILL_H: f32 = 30.0;
/// A new place has to be this much nearer than the one it has.
const NEARER: f32 = 6.0;
/// Near the top or the bottom of what scrolls, the page goes on by itself: how near, and how much
/// in a second.
const EDGE: f32 = 36.0;
const EDGE_SPEED: f32 = 620.0;
/// In this time what moves does two thirds of what is left of its way.
const GLIDE: f32 = 0.055;
/// One picture of the screen, and the longest that two of them can be apart.
const FRAME: Duration = Duration::from_millis(7);
const LONG: Duration = Duration::from_millis(50);

/// What this PC has, of all that could be arranged.
struct Here {
    keys: Vec<Key>,
    bars: bool,
}

impl Here {
    fn of(m: &Model) -> Self {
        let s = &m.shape;
        let all = s.pieces.iter().map(|p| &p.keys).chain([&s.hidden]);
        Here {
            keys: all
                .flat_map(|list| ui::cells_of(m, list))
                .map(|(b, _)| b.key)
                .collect(),
            bars: ui::bars(m) > 0,
        }
    }

    fn has(&self, b: Block) -> bool {
        b != Block::Bars || self.bars
    }
}

/// Where everything is, before the page is scrolled. What is in the tray does not scroll.
struct Plan {
    blocks: Vec<(Block, Rect)>,
    keys: Vec<(Button, Block, Rect)>,
    hidden: Vec<(Button, Rect)>,
    pills: Vec<(Block, Rect)>,
    /// The other half of a line with only one block.
    free: Option<Rect>,
    tray: Rect,
    view: Rect,
    max: f32,
}

impl Plan {
    fn new(here: &Here, s: &Shape, inside: Rect, u: f32) -> Plan {
        let gap = (GAP * u).round();
        let half = ((inside.w - gap) / 2.0).floor();
        let (x, w) = (inside.x, inside.w);
        let (hidden, pills, tray) = Self::tray(here, s, inside, u);
        let top = inside.y + ((HEADER_H + HINT_H + 10.0) * u).round();
        let view = Rect::new(x, top, w, (tray.y - gap - top).max(0.0));

        let seen: Vec<_> = s
            .pieces
            .iter()
            .filter(|p| !p.hidden)
            .map(|p| {
                let have = |b: &&Button| here.keys.contains(&b.key);
                (p, p.keys.iter().filter(have).copied().collect::<Vec<_>>())
            })
            .collect();
        let halves: Vec<_> = seen
            .iter()
            .map(|(p, _)| (p.half, here.has(p.block)))
            .collect();
        let (mut blocks, mut keys, mut free) = (Vec::new(), Vec::new(), None);
        let mut y = top;
        for line in shape::lines(&halves) {
            let (first, second, full) = (line.first, line.second, line.whole);
            let columns = ui::columns(full);
            let room = (if full { w } else { half }) - 2.0 * PAD * u;
            let wide = |i: usize| seen[i].1.iter().map(|b| b.wide).collect::<Vec<_>>();
            let tall = |i: usize| match seen[i].0.block {
                Block::Bars => BARS_H,
                Block::Sound => SOUND_H,
                Block::Apps => APP_H,
                // An empty one still has to be seen, to put something in it.
                _ => ui::places(&wide(i), room, columns, u).1.max(CIRCLE),
            };
            let inner = second.map_or(0.0, tall).max(tall(first));
            let h = (ui::block_h(inner) * u).round();
            let left = Rect::new(x, y, if full { w } else { half }, h);
            let right = Rect::new(x + half + gap, y, w - half - gap, h);
            for (i, at) in [(Some(first), left), (second, right)] {
                let Some(i) = i else { continue };
                let block = seen[i].0.block;
                blocks.push((block, at));
                let under = ui::under(&at, u);
                let spots = ui::places(&wide(i), under.w, columns, u).0;
                for (b, r) in seen[i].1.iter().zip(spots) {
                    let r = Rect::new(under.x + r.x, under.y + r.y, r.w, r.h);
                    keys.push((*b, block, r));
                }
            }
            if !full && second.is_none() {
                free = Some(right);
            }
            y += h + gap;
        }
        Plan {
            blocks,
            keys,
            hidden,
            pills,
            free,
            tray,
            view,
            max: (y - gap - view.y - view.h).max(0.0),
        }
    }

    /// The tray, at the bottom of the panel and as tall as what is in it.
    #[allow(clippy::type_complexity)]
    fn tray(
        here: &Here,
        s: &Shape,
        inside: Rect,
        u: f32,
    ) -> (Vec<(Button, Rect)>, Vec<(Block, Rect)>, Rect) {
        let room = inside.w / u - 2.0 * PAD;
        let cell = room / TRAY_LINE as f32;
        let line = CIRCLE + TAG_H + CELL_GAP;
        let mine = s.hidden.iter().filter(|b| here.keys.contains(&b.key));
        let mut hidden: Vec<(Button, Rect)> = mine
            .enumerate()
            .map(|(i, b)| {
                let (x, y) = ((i % TRAY_LINE) as f32, (i / TRAY_LINE) as f32);
                // Here they are all round; the width comes back with them.
                (*b, Rect::new(x * cell, y * line, cell, CIRCLE + TAG_H))
            })
            .collect();
        let mut y = hidden.len().div_ceil(TRAY_LINE) as f32 * line;
        let (mut pills, mut x) = (Vec::new(), 0.0);
        for p in s.pieces.iter().filter(|p| p.hidden && here.has(p.block)) {
            let w = p.block.title().chars().count() as f32 * 7.0 + 42.0;
            if x > 0.0 && x + w > room {
                (x, y) = (0.0, y + PILL_H + CELL_GAP);
            }
            pills.push((p.block, Rect::new(x, y, w, PILL_H)));
            x += w + CELL_GAP;
        }
        if !pills.is_empty() {
            y += PILL_H + CELL_GAP;
        }
        let inner = (y - CELL_GAP).max(CIRCLE);
        let h = (ui::block_h(inner) * u).round();
        let tray = Rect::new(inside.x, inside.y + inside.h - h, inside.w, h);
        let under = ui::under(&tray, u);
        let real = |r: &mut Rect| {
            *r = Rect::new(under.x + r.x * u, under.y + r.y * u, r.w * u, r.h * u);
        };
        hidden.iter_mut().for_each(|(_, r)| real(r));
        pills.iter_mut().for_each(|(_, r)| real(r));
        (hidden, pills, tray)
    }

    fn spot(&self, g: Grip) -> Option<Rect> {
        match g {
            Grip::Block(b) => self.blocks.iter().find(|s| s.0 == b).map(|s| s.1),
            Grip::Key(k) => self.keys.iter().find(|s| s.0.key == k).map(|s| s.2),
        }
    }
}

/// Something that can be held, with all that is drawn of it.
pub struct Part {
    grip: Grip,
    pub rect: Rect,
    items: Vec<Item>,
    /// The block that a button is in; one of the tray is in none.
    of: Option<Block>,
}

impl Part {
    /// In the hand, by itself or with its block.
    fn held(&self, by: Option<Grip>) -> bool {
        let with = |b: Block| by == Some(Grip::Block(b));
        by == Some(self.grip) || self.of.is_some_and(with)
    }

    fn scrolls(&self) -> bool {
        self.of.is_some() || matches!(self.grip, Grip::Block(_))
    }
}

pub struct Board {
    /// What does not move.
    still: Vec<Item>,
    parts: Vec<Part>,
    pub tray: Rect,
    pub view: Rect,
    pub max: f32,
}

/// Everything of the editing, where it has to be.
pub fn board(m: &Model, inside: Rect, u: f32) -> Board {
    let p = Plan::new(&Here::of(m), &m.shape, inside, u);
    let up = m.slide.clamp(0.0, p.max).round();
    let lift = |r: Rect| Rect::new(r.x, r.y - up, r.w, r.h);
    let mut still = head(m, inside, u);
    if let Some(r) = p.free {
        // What it says: with nothing here, the one at the side grows when the editing ends.
        let r = lift(r);
        let line = |y: f32| Rect::new(r.x, (r.y + r.h / 2.0 + y * u).round(), r.w, 20.0 * u);
        still.push(Item::new(r, None, Look::Slot(AREA_RADIUS)));
        still.push(Item::new(line(-21.0), None, Look::Empty("Espaço livre")));
        let text = "Vazio, o do lado cresce";
        still.push(Item::new(line(1.0), None, Look::Empty(text)));
        let from = still.len() - 3;
        still[from..]
            .iter_mut()
            .for_each(|i| i.clip = Some(p.view.cut(&inside)));
    }
    let mut parts: Vec<Part> = p
        .blocks
        .iter()
        .map(|(b, r)| Part {
            grip: Grip::Block(*b),
            rect: lift(*r),
            items: block(m, *b, lift(*r), u),
            of: None,
        })
        .collect();
    let in_blocks = p.keys.iter().map(|(b, of, r)| (*b, Some(*of), lift(*r)));
    let in_tray = p.hidden.iter().map(|(b, r)| (*b, None, *r));
    for (b, of, rect) in in_blocks.chain(in_tray) {
        parts.push(Part {
            grip: Grip::Key(b.key),
            rect,
            items: key(m, b, of, rect, u),
            of,
        });
    }
    still.extend(tray(m, &p, u));
    Board {
        still,
        parts,
        tray: p.tray,
        view: p.view,
        max: p.max,
    }
}

/// The name of the page, how it works, and the two ways out.
fn head(m: &Model, inside: Rect, u: f32) -> Vec<Item> {
    let mut out = Vec::with_capacity(4);
    let y = inside.y + 2.0 * u;
    let at = |x: f32, w: f32| Rect::new(x, (y + 1.0 * u).round(), w, 32.0 * u);
    let go = 84.0 * u;
    let x = inside.x + inside.w - go - 4.0 * u;
    out.push(Item::new(
        at(x, go),
        Some(Act::Back),
        Look::Go("Pronto".into()),
    ));
    // It throws away what the person did: once to ask, once to do it.
    let sure = m.sure == Some(Act::EditReset);
    let (text, w) = if sure {
        ("Toque de novo", 124.0 * u)
    } else {
        ("Padrão", 84.0 * u)
    };
    let changed = m.shape != Shape::default();
    let act = changed.then_some(Act::EditReset);
    let mut pill = Item::new(at(x - w - 8.0 * u, w), act, Look::Pill(text.into()));
    pill.faint = !changed;
    out.push(pill);
    let left = inside.x + (PAD + 2.0) * u;
    let name = Rect::new(left, y, inside.w / 2.0, HEADER_H * u);
    out.push(Item::new(name, None, Look::Title("Editar painel")));
    let hint = Rect::new(
        left - 2.0 * u,
        y + HEADER_H * u,
        inside.w - 2.0 * PAD * u,
        HINT_H * u,
    );
    let text = "Arraste para mudar de lugar. Toque num botão para alargar.";
    out.push(Item::new(hint, None, Look::Note(text.into())));
    out
}

/// A block: held anywhere that is not one of its buttons. What it has is only to be seen.
fn block(m: &Model, b: Block, r: Rect, u: f32) -> Vec<Item> {
    let grab = Act::Grab(Grip::Block(b), false);
    let mut out = vec![Item::new(r, Some(grab), Look::Handle)];
    // In half a line there is no room for the whole name beside the two buttons.
    let name = match b {
        Block::Bars => "Barras",
        b => b.title(),
    };
    out.push(ui::title(&r, u, name));
    let half = m.shape.piece(b).is_some_and(|p| p.half);
    let size = if half { WIDEN } else { NARROW };
    let tools = [
        m.shape.can_hide(b).then_some((LESS, Act::HideBlock(b))),
        b.halves().then_some((size, Act::Resize(b))),
    ];
    let side = (TOOL * u).round();
    let mut x = r.x + r.w - (PAD - 1.0) * u;
    for (glyph, act) in tools.into_iter().flatten() {
        x -= side;
        let at = Rect::new(x.round(), (r.y + (PAD - 1.0) * u).round(), side, side);
        let look = Look::Round {
            mark: Mark::Glyph(glyph),
            on: false,
        };
        out.push(Item::new(at, Some(act), look));
        x -= 6.0 * u;
    }
    let mut seen = Vec::new();
    match b {
        Block::Bars => {
            ui::bars_block(&mut seen, m, ui::under(&r, u), 6.0 * u, u);
        }
        Block::Sound => ui::sound_block(&mut seen, m, &r, u, 1),
        Block::Apps => ui::apps_line(&mut seen, m, ui::under(&r, u), u),
        _ if m
            .shape
            .piece(b)
            .is_some_and(|p| ui::cells_of(m, &p.keys).is_empty()) =>
        {
            let text = Look::Empty("Solte um botão aqui");
            seen.push(Item::new(ui::under(&r, u), None, text));
        }
        _ => {}
    }
    for mut i in seen {
        // The name is already there, and its button has nothing to do here.
        if !matches!(i.look, Look::Title(_) | Look::Pill(_)) {
            (i.act, i.alt, i.faint) = (None, None, true);
            out.push(i);
        }
    }
    out
}

/// A button, with the small one that takes it away or brings it back.
fn key(m: &Model, b: Button, of: Option<Block>, r: Rect, u: f32) -> Vec<Item> {
    let mut out = Vec::with_capacity(3);
    let wide = b.wide && of.is_some();
    for (_, mut cell) in ui::cells_of(m, &[b]) {
        // Here its name does not open a page.
        cell.page = None;
        let b = Button { wide, ..b };
        ui::button(&mut out, m, r, u, (b, cell));
    }
    let grip = Grip::Key(b.key);
    for i in &mut out {
        (i.act, i.alt) = (Some(Act::Grab(grip, false)), None);
    }
    if b.key != Key::Edit {
        let (x, y) = if wide {
            (r.x + (CELL_GAP / 2.0 + 7.0) * u, r.y + 7.0 * u)
        } else {
            (r.x + r.w / 2.0 - 17.0 * u, r.y + 7.0 * u)
        };
        let side = BADGE * u;
        let at = Rect::new(x - side / 2.0, y - side / 2.0, side, side);
        let look = Look::Badge(of.is_none());
        out.push(Item::new(at, Some(Act::Grab(grip, true)), look));
    }
    out
}

/// What the tray has besides the buttons.
fn tray(m: &Model, p: &Plan, u: f32) -> Vec<Item> {
    let mut out = vec![
        Item::new(p.tray, None, Look::Slot(AREA_RADIUS)),
        ui::title(&p.tray, u, "Escondidos"),
    ];
    for (b, r) in &p.pills {
        let text = format!("+  {}", b.title());
        out.push(Item::new(*r, Some(Act::ShowBlock(*b)), Look::Pill(text)));
    }
    if p.pills.is_empty() && p.hidden.is_empty() {
        let text = if m.held == Some(Grip::Key(Key::Edit)) {
            "O Editar fica sempre no painel"
        } else {
            "Arraste para cá o que não usa"
        };
        out.push(Item::new(ui::under(&p.tray, u), None, Look::Empty(text)));
    }
    out
}

impl Board {
    /// Where something is; nowhere when it is not here.
    pub fn spot(&self, g: Grip) -> Rect {
        let mine = self.parts.iter().find(|p| p.grip == g);
        mine.map_or(Rect::default(), |p| p.rect)
    }

    /// What is drawn, with each thing where `at` says that it is now: also the blocks. The place
    /// of what is in the hand is empty.
    pub fn show(
        self,
        at: impl Fn(Grip) -> Option<Rect>,
        held: Option<Grip>,
    ) -> (Vec<Item>, Vec<Rect>) {
        let (mut items, mut areas) = (self.still, vec![self.tray]);
        for p in self.parts {
            let clip = p.scrolls().then_some(self.view);
            let mut add = |mut i: Item| {
                i.clip = clip;
                items.push(i);
            };
            if p.held(held) {
                if held == Some(p.grip) {
                    let radius = match p.grip {
                        Grip::Block(_) => AREA_RADIUS,
                        Grip::Key(_) => TILE_RADIUS,
                    };
                    add(Item::new(p.rect, None, Look::Slot(radius)));
                }
                continue;
            }
            let now = at(p.grip).unwrap_or(p.rect);
            let (x, y) = (now.x - p.rect.x, now.y - p.rect.y);
            if matches!(p.grip, Grip::Block(_)) {
                areas.push(now.cut(&self.view));
            }
            for mut i in p.items {
                i.rect.x += x;
                i.rect.y += y;
                add(i);
            }
        }
        (items, areas)
    }
}

/// What the person has in the hand: pressed, and from some point on dragged.
pub struct Lift {
    pub grip: Grip,
    /// Pressed on the small button.
    badge: bool,
    from: (f32, f32),
    pub at: (f32, f32),
    /// How everything was.
    base: Shape,
    /// The picture that follows the mouse, and where its things were; only once it is dragged.
    pub ghost: Option<Ghost>,
    parts: Vec<(Grip, Rect)>,
}

impl Lift {
    pub fn new(grip: Grip, badge: bool, at: (f32, f32), base: &Shape) -> Self {
        Lift {
            grip,
            badge,
            from: at,
            at,
            base: base.clone(),
            ghost: None,
            parts: Vec::new(),
        }
    }

    fn by(&self) -> (f32, f32) {
        (self.at.0 - self.from.0, self.at.1 - self.from.1)
    }

    /// The mouse went to `at`; true while it is being dragged. `board` is only asked for when the
    /// drag begins.
    pub fn follow(&mut self, at: (f32, f32), u: f32, board: impl FnOnce() -> Board) -> bool {
        self.at = at;
        let (x, y) = self.by();
        if self.ghost.is_none() && x.hypot(y) >= SLACK * u {
            let mut items = Vec::new();
            for p in board().parts {
                if p.held(Some(self.grip)) {
                    self.parts.push((p.grip, p.rect));
                    items.extend(p.items);
                }
            }
            items.retain(|i| !matches!(i.look, Look::Badge(_)));
            let whole = self.parts.iter().find(|p| p.0 == self.grip);
            self.ghost = whole.map(|(_, sheet)| Ghost {
                sheet: *sheet,
                radius: match self.grip {
                    Grip::Block(_) => AREA_RADIUS,
                    Grip::Key(_) => TILE_RADIUS,
                },
                items,
                by: (x, y),
            });
        }
        if let Some(g) = &mut self.ghost {
            g.by = (x, y);
        }
        self.ghost.is_some()
    }

    /// It was only a tap.
    pub fn tap(&self, s: &mut Shape) {
        if let Grip::Key(k) = self.grip {
            if s.place_of(k).is_none() {
                s.show(k);
            } else if self.badge {
                s.hide(k);
            } else {
                s.widen(k);
            }
        }
    }

    /// How fast the page goes by itself, in pixels a second: the mouse is near one of its ends.
    pub fn edge(&self, view: &Rect, u: f32) -> f32 {
        let y = self.at.1;
        let near = EDGE * u;
        let speed = if y < view.y + near {
            (y - view.y - near) / near
        } else if y < view.y + view.h && y > view.y + view.h - near {
            (y - view.y - view.h + near) / near
        } else {
            0.0
        };
        speed.clamp(-1.0, 1.0) * EDGE_SPEED * u
    }
}

/// How the page gets with what is in the hand where the mouse is.
pub fn aim(m: &Model, inside: Rect, u: f32, l: &Lift) -> Shape {
    let here = Here::of(m);
    let now = Plan::new(&here, &m.shape, inside, u);
    if l.at.1 >= now.tray.y {
        let mut s = l.base.clone();
        match l.grip {
            Grip::Key(k) => s.hide(k),
            Grip::Block(b) => s.hide_block(b),
        }
        return s;
    }
    let Some(g) = &l.ghost else {
        return m.shape.clone();
    };
    let middle = (
        g.sheet.x + g.sheet.w / 2.0 + g.by.0,
        g.sheet.y + g.sheet.h / 2.0 + g.by.1 + m.slide,
    );
    let far = |p: &Plan| {
        let r = p.spot(l.grip)?;
        Some((r.x + r.w / 2.0 - middle.0).hypot(r.y + r.h / 2.0 - middle.1))
    };
    // It stays where it is while no other place is clearly nearer.
    let mut best = m.shape.clone();
    let mut least = far(&now).map_or(f32::MAX, |d| d - NEARER * u);
    let mut consider = |s: Shape| {
        if let Some(d) = far(&Plan::new(&here, &s, inside, u))
            && d < least
        {
            (best, least) = (s, d);
        }
    };
    let seen = l.base.pieces.iter().filter(|p| !p.hidden);
    match l.grip {
        Grip::Key(k) => {
            for p in seen.filter(|p| p.block.has_keys()) {
                let others = p.keys.iter().map(|b| b.key);
                let others = others.filter(|o| *o != k && here.keys.contains(o));
                for before in others.map(Some).chain([None]) {
                    let mut s = l.base.clone();
                    s.put(k, p.block, before);
                    consider(s);
                }
            }
        }
        Grip::Block(b) => {
            let others = seen.map(|p| p.block).filter(|o| *o != b && here.has(*o));
            for before in others.map(Some).chain([None]) {
                let mut s = l.base.clone();
                s.put_block(b, before);
                consider(s);
            }
        }
    }
    best
}

/// Where each thing is seen while it goes to its place.
#[derive(Default)]
pub struct Glide {
    spots: Vec<(Grip, Rect)>,
    slide: f32,
    last: Option<Instant>,
    /// Something is still on its way.
    pub moving: bool,
}

impl Glide {
    /// How long it is since the last step, in seconds; one picture when it was long ago.
    pub fn time(&self) -> f32 {
        let time = self.last.map_or(FRAME, |t| t.elapsed());
        (if time > LONG { FRAME } else { time }).as_secs_f32()
    }

    /// One step for everything, by the time that really passed.
    pub fn step(&mut self, b: &Board, slide: f32) {
        let time = self.time();
        self.last = Some(Instant::now());
        self.go(b, slide, time);
    }

    fn go(&mut self, b: &Board, slide: f32, time: f32) {
        let part = 1.0 - (-time / GLIDE).exp();
        // The page scrolled: what is on it went along, and that is not a move.
        let up = slide - std::mem::replace(&mut self.slide, slide);
        self.moving = false;
        let old = std::mem::take(&mut self.spots);
        for p in &b.parts {
            let to = p.rect;
            let at = old.iter().find(|s| s.0 == p.grip).map_or(to, |s| {
                let mut r = s.1;
                if p.scrolls() {
                    r.y -= up;
                }
                let left = [to.x - r.x, to.y - r.y, to.w - r.w, to.h - r.h];
                if left.iter().all(|d| d.abs() < 0.5) {
                    return to;
                }
                self.moving = true;
                let [x, y, w, h] = left.map(|d| d * part);
                Rect::new(r.x + x, r.y + y, r.w + w, r.h + h)
            });
            self.spots.push((p.grip, at));
        }
    }

    pub fn at(&self, g: Grip) -> Option<Rect> {
        self.spots.iter().find(|s| s.0 == g).map(|s| s.1)
    }

    /// What was in the hand goes to its place from where the hand let it go.
    pub fn let_go(&mut self, l: &Lift) {
        let (x, y) = l.by();
        for (g, r) in &l.parts {
            let at = Rect::new(r.x + x, r.y + y, r.w, r.h);
            self.spots.retain(|s| s.0 != *g);
            self.spots.push((*g, at));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const INSIDE: Rect = Rect {
        x: 20.0,
        y: 20.0,
        w: 424.0,
        h: 1074.0,
    };

    fn editing() -> Model {
        let mut m = crate::sample();
        m.page = ui::Page::Edit;
        m
    }

    fn spot(m: &Model, g: Grip) -> Rect {
        board(m, INSIDE, 1.0).spot(g)
    }

    fn middle(r: Rect) -> (f32, f32) {
        (r.x + r.w / 2.0, r.y + r.h / 2.0)
    }

    /// Takes something by its middle and carries it to a point, in small steps, as a hand does.
    fn drag(m: &mut Model, g: Grip, to: (f32, f32)) {
        let from = middle(spot(m, g));
        let mut l = Lift::new(g, false, from, &m.shape);
        for i in 1..=40 {
            let t = i as f32 / 40.0;
            let at = (from.0 + (to.0 - from.0) * t, from.1 + (to.1 - from.1) * t);
            if l.follow(at, 1.0, || board(m, INSIDE, 1.0)) {
                m.held = Some(g);
                m.shape = aim(m, INSIDE, 1.0, &l);
                // With the hand still, nothing moves any more.
                assert_eq!(aim(m, INSIDE, 1.0, &l), m.shape, "não sossega em {at:?}");
            }
        }
        m.held = None;
    }

    fn keys(m: &Model, b: Block) -> Vec<Key> {
        let p = m.shape.piece(b).unwrap();
        p.keys.iter().map(|b| b.key).collect()
    }

    #[test]
    fn a_button_falls_where_another_was() {
        let mut m = editing();
        let to = middle(spot(&m, Grip::Key(Key::Quiet)));
        drag(&mut m, Grip::Key(Key::Wifi), to);
        use Key::*;
        assert_eq!(keys(&m, Block::Links), [Bluetooth, Cast, Quiet, Wifi]);
        // And to another block, in the middle of its buttons.
        let to = middle(spot(&m, Grip::Key(Awake)));
        drag(&mut m, Grip::Key(Wifi), to);
        assert_eq!(keys(&m, Block::Pc)[..3], [Power, Wifi, Awake]);
        assert_eq!(keys(&m, Block::Links), [Bluetooth, Cast, Quiet]);
    }

    #[test]
    fn a_block_falls_where_another_was() {
        let mut m = editing();
        let order = |m: &Model| m.shape.pieces.iter().map(|p| p.block).collect::<Vec<_>>();
        let to = middle(spot(&m, Grip::Block(Block::Pc)));
        drag(&mut m, Grip::Block(Block::Screen), to);
        use Block::*;
        assert_eq!(order(&m), [Links, Bars, Sound, Pc, Screen, Apps]);
        let to = middle(spot(&m, Grip::Block(Sound)));
        drag(&mut m, Grip::Block(Apps), (to.0, INSIDE.y + 80.0));
        assert_eq!(order(&m)[0], Apps);
    }

    #[test]
    fn the_tray_takes_and_gives_back() {
        let mut m = editing();
        let tray = middle(board(&m, INSIDE, 1.0).tray);
        drag(&mut m, Grip::Key(Key::Rate), tray);
        assert_eq!(m.shape.place_of(Key::Rate), None);
        let to = middle(spot(&m, Grip::Key(Key::Wifi)));
        drag(&mut m, Grip::Key(Key::Rate), to);
        assert_eq!(keys(&m, Block::Links)[0], Key::Rate);
        // The way back into the editing does not go in there.
        let before = m.shape.clone();
        drag(&mut m, Grip::Key(Key::Edit), tray);
        assert_eq!(m.shape, before);
        drag(&mut m, Grip::Block(Block::Sound), tray);
        assert!(m.shape.piece(Block::Sound).unwrap().hidden);
    }

    #[test]
    fn passing_over_the_tray_changes_nothing() {
        let mut m = editing();
        let before = m.shape.clone();
        let g = Grip::Block(Block::Pc);
        let from = middle(spot(&m, g));
        let tray = middle(board(&m, INSIDE, 1.0).tray);
        let mut l = Lift::new(g, false, from, &m.shape);
        for at in [tray, from] {
            assert!(l.follow(at, 1.0, || board(&m, INSIDE, 1.0)));
            m.shape = aim(&m, INSIDE, 1.0, &l);
            assert_eq!(m.shape == before, at == from);
        }
    }

    #[test]
    fn a_tap_widens_hides_or_brings_back() {
        let mut m = editing();
        let tap = |m: &mut Model, badge| {
            let l = Lift::new(Grip::Key(Key::Wifi), badge, (0.0, 0.0), &m.shape);
            l.tap(&mut m.shape);
        };
        tap(&mut m, false);
        assert!(m.shape.piece(Block::Links).unwrap().keys[0].wide);
        tap(&mut m, true);
        assert_eq!(m.shape.place_of(Key::Wifi), None);
        tap(&mut m, true);
        assert_eq!(m.shape.place_of(Key::Wifi), Some(Block::Links));
    }

    #[test]
    fn nothing_is_over_another_in_any_arrangement() {
        let mut m = editing();
        let changes: [fn(&mut Shape); 6] = [
            |_| {},
            |s| {
                [Key::Wifi, Key::Rate, Key::Edit]
                    .into_iter()
                    .for_each(|k| s.widen(k))
            },
            |s| s.resize(Block::Screen),
            |s| s.hide_block(Block::Bars),
            |s| {
                [Key::Wifi, Key::Cast, Key::Quiet]
                    .into_iter()
                    .for_each(|k| s.hide(k))
            },
            |s| s.hide(Key::Bluetooth),
        ];
        for (n, change) in changes.iter().enumerate() {
            change(&mut m.shape);
            for h in [1074.0, 560.0] {
                let inside = Rect { h, ..INSIDE };
                let b = board(&m, inside, 1.0);
                assert!(b.view.y + b.view.h <= b.tray.y, "{n}");
                assert!(b.tray.y + b.tray.h <= inside.y + inside.h + 0.5);
                for (i, p) in b.parts.iter().enumerate() {
                    for q in &b.parts[i + 1..] {
                        let same =
                            std::mem::discriminant(&p.grip) == std::mem::discriminant(&q.grip);
                        let both = p.rect.cut(&q.rect);
                        let seen = p.scrolls() == q.scrolls();
                        let apart = both.w < 0.1 || both.h < 0.1;
                        assert!(!same || !seen || apart, "{n}: {:?} {:?}", p.grip, q.grip);
                    }
                }
            }
        }
    }

    #[test]
    fn the_rest_moves_softly_to_its_place() {
        let mut m = editing();
        let mut g = Glide::default();
        g.go(&board(&m, INSIDE, 1.0), 0.0, 0.007);
        assert!(!g.moving, "nada mudou de lugar");
        let quiet = Grip::Key(Key::Quiet);
        let from = spot(&m, quiet);
        m.shape.put(Key::Quiet, Block::Links, Some(Key::Wifi));
        let to = spot(&m, quiet);
        let mut steps = 0;
        let mut left = from.y - to.y;
        loop {
            g.go(&board(&m, INSIDE, 1.0), 0.0, 0.007);
            let now = g.at(quiet).unwrap().y - to.y;
            assert!(now <= left && now >= 0.0);
            left = now;
            steps += 1;
            if !g.moving {
                break;
            }
        }
        assert_eq!(g.at(quiet), Some(to));
        assert!((10..60).contains(&steps), "{steps} quadros de 7 ms");
    }
}
