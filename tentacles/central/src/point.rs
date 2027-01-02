//! The top bar asks for one thing of the panel: it opens on the main page and that thing blinks,
//! so that the eyes go straight to it.

use std::time::{Duration, Instant};

use crate::paint::{AREA_RADIUS, Spotlight, TILE_RADIUS};
use crate::shape::{Block, Key, Shape};
use crate::ui::{Act, Item, Look, Page, Rect};

/// What can be pointed at.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Place {
    Network,
    Bluetooth,
    Volume,
    Screen,
    Battery,
}

const ALL: [Place; 5] = [
    Place::Network,
    Place::Bluetooth,
    Place::Volume,
    Place::Screen,
    Place::Battery,
];

/// How long one blink takes, and how many there are.
const BLINK: Duration = Duration::from_millis(500);
const BLINKS: u32 = 3;
/// Time between two drawings of a blink: it only fades, and the whole panel is drawn again.
pub const APART: Duration = Duration::from_millis(30);
/// Wi-Fi and brightness take a moment to answer. Past this the whole block blinks instead.
const LATE: Duration = Duration::from_millis(1200);

impl Place {
    /// It goes from the bar to the panel as the number of a message.
    pub fn of(number: usize) -> Option<Place> {
        ALL.get(number).copied()
    }

    fn act(self) -> Act {
        match self {
            Place::Network => Act::Wifi,
            Place::Bluetooth => Act::Bluetooth,
            Place::Volume => Act::Volume,
            Place::Screen => Act::Bright(0),
            Place::Battery => Act::Open(Page::Power),
        }
    }

    /// The person left it on the main page.
    pub fn seen(self, s: &Shape) -> bool {
        let block = match self {
            Place::Network => s.place_of(Key::Wifi),
            Place::Bluetooth => s.place_of(Key::Bluetooth),
            Place::Battery => s.place_of(Key::Power),
            Place::Volume | Place::Screen => Some(Block::Bars),
        };
        let piece = block.and_then(|b| s.piece(b));
        piece.is_some_and(|p| !p.hidden)
    }

    /// The page about it.
    pub fn page(self) -> Page {
        match self {
            Place::Network => Page::Wifi,
            Place::Bluetooth => Page::Bluetooth,
            Place::Volume => Page::Sound,
            Place::Screen => Page::Bright,
            Place::Battery => Page::Power,
        }
    }

    /// The block where it lives.
    fn block(self) -> &'static str {
        match self {
            Place::Network | Place::Bluetooth => "Conexão",
            Place::Volume => "Som",
            Place::Screen => "Tela",
            Place::Battery => "PC",
        }
    }
}

/// Where it is and how round, when it is there.
fn exact(items: &[Item], place: Place, u: f32) -> Option<(Rect, f32)> {
    let i = items.iter().position(|i| i.act == Some(place.act()))?;
    let r = items[i].rect;
    if !matches!(items[i].look, Look::Round { .. }) {
        return Some((r, AREA_RADIUS * u));
    }
    // A wide button is under its round part, and comes right before it.
    let under = i.checked_sub(1).map(|i| &items[i]);
    if let Some(w) = under.filter(|w| matches!(w.look, Look::Wide { .. })) {
        return Some((w.rect, w.rect.h / 2.0));
    }
    // A round button goes together with its name, which comes right after it.
    let tag = items.get(i + 1).map_or(r, |t| t.rect);
    let top = r.y - 5.0 * u;
    let all = Rect::new(tag.x, top, tag.w, tag.y + tag.h + 2.0 * u - top);
    Some((all, TILE_RADIUS * u))
}

/// The whole block, for what this PC does not have.
fn block(items: &[Item], areas: &[Rect], place: Place, u: f32) -> Option<(Rect, f32)> {
    let name = Look::Title(place.block());
    let t = items.iter().find(|i| i.look == name)?.rect;
    let a = areas.iter().find(|a| a.contains(t.x, t.y))?;
    Some((*a, AREA_RADIUS * u))
}

pub struct Glow {
    place: Place,
    asked: Instant,
    /// Only once the panel is in place and the thing is there to be seen.
    start: Option<Instant>,
}

impl Glow {
    pub fn new(place: Place) -> Self {
        Glow {
            place,
            asked: Instant::now(),
            start: None,
        }
    }

    /// Starts when there is something to show. Gives back how much the page has to scroll for it
    /// to be seen whole.
    pub fn begin(&mut self, items: &[Item], inside: &Rect, u: f32) -> Option<f32> {
        if self.start.is_some() {
            return None;
        }
        let found = exact(items, self.place, u);
        if found.is_none() && self.asked.elapsed() < LATE {
            return None;
        }
        self.start = Some(Instant::now());
        let (r, _) = found?;
        let under = r.y + r.h + 8.0 * u - inside.y - inside.h;
        (under > 0.0).then_some(under)
    }

    pub fn over(&self) -> bool {
        self.start.is_some_and(|s| s.elapsed() >= BLINK * BLINKS)
    }

    pub fn light(&self, items: &[Item], areas: &[Rect], u: f32) -> Option<Spotlight> {
        let t = self.start?.elapsed().as_secs_f32() / BLINK.as_secs_f32();
        spotlight(items, areas, self.place, u, level(t))
    }
}

/// 0 to 1 and back at each blink, softly; `t` counts blinks.
fn level(t: f32) -> f32 {
    if t >= BLINKS as f32 {
        return 0.0;
    }
    (t * std::f32::consts::PI).sin().powi(2)
}

pub fn spotlight(
    items: &[Item],
    areas: &[Rect],
    place: Place,
    u: f32,
    level: f32,
) -> Option<Spotlight> {
    let (rect, radius) = exact(items, place, u).or_else(|| block(items, areas, place, u))?;
    Some(Spotlight {
        rect,
        radius,
        level,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui;

    fn page(m: &ui::Model, h: f32) -> (ui::Main, Rect) {
        let inside = Rect::new(20.0, 20.0, 420.0, h);
        (ui::main_page(m, inside, 1.0), inside)
    }

    #[test]
    fn the_number_of_each_place_leads_back_to_it() {
        for p in ALL {
            assert_eq!(Place::of(p as usize), Some(p));
        }
        assert_eq!(Place::of(ALL.len()), None);
    }

    #[test]
    fn every_place_is_on_the_main_page() {
        let (main, inside) = page(&crate::sample(), 1300.0);
        for p in ALL {
            let (r, _) = exact(&main.items, p, 1.0).unwrap_or_else(|| panic!("falta {p:?}"));
            let area = main.areas.iter().find(|a| a.contains(r.x, r.y)).unwrap();
            assert_eq!(r.cut(area), r, "{p:?} sai do bloco");
            assert_eq!(r.cut(&inside), r, "{p:?} sai do painel");
        }
    }

    #[test]
    fn what_was_hidden_is_known() {
        let mut s = Shape::default();
        assert!(ALL.iter().all(|p| p.seen(&s)));
        s.hide(Key::Wifi);
        s.hide_block(Block::Bars);
        s.hide_block(Block::Pc);
        let seen = ALL.map(|p| p.seen(&s));
        assert_eq!(seen, [false, true, false, false, false]);
    }

    #[test]
    fn a_wide_button_lights_as_a_whole() {
        let mut m = crate::sample();
        m.shape.widen(crate::shape::Key::Wifi);
        let (main, _) = page(&m, 1300.0);
        let (r, _) = exact(&main.items, Place::Network, 1.0).unwrap();
        assert!(r.w > 150.0 && r.h < 50.0, "{r:?}");
    }

    #[test]
    fn what_the_pc_does_not_have_lights_the_block() {
        let (main, _) = page(&ui::Model::new(), 1300.0);
        for p in ALL {
            let s = spotlight(&main.items, &main.areas, p, 1.0, 1.0);
            assert!(s.is_some(), "nada para {p:?}");
        }
        assert!(exact(&main.items, Place::Network, 1.0).is_none());
    }

    #[test]
    fn it_waits_for_what_is_late_and_scrolls_to_what_is_hidden() {
        let (empty, inside) = page(&ui::Model::new(), 1300.0);
        let mut g = Glow::new(Place::Network);
        assert_eq!(g.begin(&empty.items, &inside, 1.0), None);
        assert!(g.start.is_none());
        let (short, inside) = page(&crate::sample(), 420.0);
        let mut g = Glow::new(Place::Battery);
        let by = g.begin(&short.items, &inside, 1.0).unwrap();
        assert!(by > 0.0 && by <= short.max);
        assert!(g.start.is_some() && !g.over());
    }

    #[test]
    fn it_starts_and_ends_dark() {
        assert_eq!(level(0.0), 0.0);
        assert!(level(0.5) > 0.99 && level(1.0) < 1e-6 && level(2.5) > 0.99);
        assert_eq!(level(BLINKS as f32), 0.0);
    }
}
