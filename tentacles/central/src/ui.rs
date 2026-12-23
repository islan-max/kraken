//! What the controls are and where they sit: a list of items that is made when something
//! changes, drawn from by `paint` and searched by the mouse. Measures are the ones of the plan
//! (central-plano3) at 100%.

use std::sync::Arc;

use crate::apps::{App, Prefs};
use crate::bright::Screen;
use crate::devices::Device;
use crate::net::{Bt, Net};
use crate::notify::{Group, Icon};

pub const TILE_H: f32 = 58.0;
pub const SLIDER_H: f32 = 44.0;
pub const HEADER_H: f32 = 34.0;
pub const ROW_H: f32 = 48.0;
const GAP: f32 = 8.0;
const ARROW_W: f32 = 34.0;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Page {
    Main,
    More,
    Mic,
    Power,
    Awake,
    Project,
    Bright,
    Wifi,
    Bluetooth,
    Sound,
    Apps,
    Clip,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Act {
    Open(Page),
    Back,
    Mic,
    Awake,
    AwakeFor(usize),
    Power(usize),
    Project(usize),
    Volume,
    Bright(usize),
    Capture,
    Lock,
    ClearAll,
    /// An app of the list: opens its menu.
    App(usize),
    AppOpen,
    AppHide,
    AppUp,
    AppDown,
    AppClose,
    /// A copied text: goes back to the clipboard.
    Clip(usize),
    ClipClear,
    Wifi,
    Bluetooth,
    Dark,
    Night,
    /// A network of the list.
    Network(usize),
    Disconnect,
    /// A Bluetooth device of the list.
    Device(usize),
    /// A sound device that comes out / goes in.
    Output(usize),
    Input(usize),
    /// Another month, before (-1) or after (+1).
    Month(i32),
    ClearGroup(usize),
    /// Group, then note.
    Remove(usize, usize),
    OpenNote(usize, usize),
}

/// How long to keep the PC awake, for each choice of the page.
pub const AWAKE: [&str; 4] = ["Até eu desligar", "30 minutos", "1 hora", "3 horas"];

#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.x && x < self.x + self.w && y >= self.y && y < self.y + self.h
    }
}

/// What the person sees, and when it changes the item is made again.
#[derive(Clone, PartialEq, Debug)]
pub struct Awake {
    pub on: bool,
    pub choice: usize,
    /// "14:30", when it stops by itself.
    pub until: Option<String>,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Model {
    pub page: Page,
    /// Level 0–1 and muted, when there is a sound device.
    pub volume: Option<(f32, bool)>,
    /// The microphone is muted.
    pub mic: Option<bool>,
    pub power: Option<usize>,
    pub project: Option<usize>,
    pub screens: Vec<Screen>,
    pub awake: Awake,
    /// What Windows keeps, by app, and whether someone is seeing the screen (then no text).
    pub notes: Vec<Group>,
    pub hide: bool,
    /// How far the list is scrolled, in pixels.
    pub scroll: f32,
    /// Today, and the month that the calendar shows.
    pub apps: Vec<App>,
    pub prefs: Prefs,
    /// The app whose menu is open, and whether "Fechar" was already tapped once.
    pub sel: Option<usize>,
    pub sure: bool,
    pub clips: Vec<String>,
    pub wifi: Option<bool>,
    pub bluetooth: Option<bool>,
    pub dark: Option<bool>,
    pub night: Option<bool>,
    pub nets: Vec<Net>,
    pub bts: Vec<Bt>,
    pub outs: Vec<Device>,
    pub ins: Vec<Device>,
    pub today: (i32, u32, u32),
    pub month: (i32, u32),
}

impl Model {
    pub fn new() -> Self {
        Model {
            page: Page::Main,
            volume: None,
            mic: None,
            power: None,
            project: None,
            screens: Vec::new(),
            awake: Awake {
                on: false,
                choice: 0,
                until: None,
            },
            notes: Vec::new(),
            hide: false,
            scroll: 0.0,
            apps: Vec::new(),
            prefs: Prefs::default(),
            sel: None,
            sure: false,
            clips: Vec::new(),
            wifi: None,
            bluetooth: None,
            dark: None,
            night: None,
            nets: Vec::new(),
            bts: Vec::new(),
            outs: Vec::new(),
            ins: Vec::new(),
            today: (2026, 1, 1),
            month: (2026, 1),
        }
    }
}

#[derive(Clone, PartialEq, Debug)]
pub enum Look {
    /// The title of the page, with its button to go back (or none on the main page).
    Header {
        title: &'static str,
        back: bool,
    },
    Pill(&'static str),
    Tile {
        glyph: char,
        title: &'static str,
        sub: String,
        on: bool,
    },
    Arrow,
    Slider {
        glyph: char,
        label: String,
        level: f32,
    },
    /// One line of a page: a choice (with a check) or a switch.
    Choice {
        label: String,
        checked: bool,
    },
    Switch {
        label: &'static str,
        sub: &'static str,
        on: bool,
    },
    Note(&'static str),
    /// The colour behind the notifications of one app.
    Block([u8; 3]),
    Group {
        app: String,
        count: usize,
        icon: Option<Arc<Icon>>,
    },
    Message {
        title: String,
        text: String,
        time: String,
    },
    /// The small cross that takes away one notification or all of an app.
    Cross,
    /// The month, with its days.
    Month {
        year: i32,
        month: u32,
        today: Option<u32>,
        holidays: Vec<u32>,
    },
    /// A small arrow to the left (true) or to the right.
    Chevron(bool),
    /// Said in the middle of the list.
    Empty(&'static str),
}

#[derive(Clone, Debug)]
pub struct Item {
    /// What can be seen and touched of it: the list is cut at its edges.
    pub clip: Option<Rect>,
    pub rect: Rect,
    pub act: Option<Act>,
    pub look: Look,
}

pub const MIC: char = '\u{E720}';
pub const MIC_OFF: char = '\u{EC54}';
pub const VOLUME: char = '\u{E995}';
pub const VOLUME_OFF: char = '\u{E74F}';
pub const SUN: char = '\u{E706}';
pub const POWER: char = '\u{E945}';
pub const AWAKE_GLYPH: char = '\u{E7B3}';
pub const PROJECT: char = '\u{EE71}';
pub const CAPTURE: char = '\u{E924}';
pub const LOCK: char = '\u{E72E}';
pub const BACK: char = '\u{E72B}';
pub const GO: char = '\u{E76C}';
pub const CHECK: char = '\u{E73E}';
pub const APPS: char = '\u{E71D}';
pub const CLIP: char = '\u{E8C8}';
pub const WIFI: char = '\u{E701}';
pub const BLUETOOTH: char = '\u{E702}';
pub const DARK: char = '\u{E708}';
pub const NIGHT: char = '\u{F08C}';

fn power_sub(m: &Model) -> String {
    m.power.map_or("—", |i| crate::power::MODES[i]).to_string()
}

fn project_sub(m: &Model) -> String {
    m.project
        .map_or("—", |i| crate::project::MODES[i])
        .to_string()
}

fn awake_sub(a: &Awake) -> String {
    match (&a.until, a.on) {
        (_, false) => "Desligado".into(),
        (Some(t), true) => format!("Até às {t}"),
        (None, true) => "Tela não apaga".into(),
    }
}

/// What the main page needs in height (without the title line of the area): for the layout.
pub fn main_height(m: &Model, u: f32) -> f32 {
    let tiles = tile_rows(m) * TILE_H + (tile_rows(m) - 1.0) * GAP;
    let sliders = (m.volume.is_some() as u32 + !m.screens.is_empty() as u32) as f32;
    (HEADER_H + GAP + tiles + sliders * (GAP + SLIDER_H)) * u
}

/// How many rows of buttons: one for each two that exist on this PC.
fn tile_rows(m: &Model) -> f32 {
    (tiles_of(m).len() as f32 / 2.0).ceil()
}

struct Tile {
    glyph: char,
    title: &'static str,
    sub: String,
    on: bool,
    act: Act,
    /// The page of the arrow; no arrow when there is none.
    page: Option<Page>,
}

fn onoff(v: Option<bool>) -> String {
    match v {
        Some(true) => "Ligado".into(),
        Some(false) => "Desligado".into(),
        None => "—".into(),
    }
}

/// The buttons of the main page. What the PC does not have is not there.
fn tiles_of(m: &Model) -> Vec<Tile> {
    let mut t = Vec::new();
    if m.wifi.is_some() {
        let sub = match m.nets.iter().find(|n| n.connected) {
            Some(n) if m.wifi == Some(true) => n.ssid.clone(),
            _ => onoff(m.wifi),
        };
        t.push(Tile {
            glyph: WIFI,
            title: "Wi-Fi",
            sub,
            on: m.wifi == Some(true),
            act: Act::Wifi,
            page: Some(Page::Wifi),
        });
    }
    if m.bluetooth.is_some() {
        let sub = match m.bts.iter().find(|b| b.connected) {
            Some(b) if m.bluetooth == Some(true) => b.name.clone(),
            _ => onoff(m.bluetooth),
        };
        t.push(Tile {
            glyph: BLUETOOTH,
            title: "Bluetooth",
            sub,
            on: m.bluetooth == Some(true),
            act: Act::Bluetooth,
            page: Some(Page::Bluetooth),
        });
    }
    t.push(Tile {
        glyph: if m.mic == Some(true) { MIC_OFF } else { MIC },
        title: "Microfone",
        sub: match m.mic {
            Some(true) => "Mudo".into(),
            Some(false) => "Aberto".into(),
            None => "—".into(),
        },
        on: m.mic == Some(true),
        act: Act::Mic,
        page: Some(Page::Mic),
    });
    t.push(Tile {
        glyph: POWER,
        title: "Energia",
        sub: power_sub(m),
        on: false,
        act: Act::Open(Page::Power),
        page: Some(Page::Power),
    });
    t.push(Tile {
        glyph: AWAKE_GLYPH,
        title: "Acordado",
        sub: awake_sub(&m.awake),
        on: m.awake.on,
        act: Act::Awake,
        page: Some(Page::Awake),
    });
    t.push(Tile {
        glyph: PROJECT,
        title: "Projetar",
        sub: project_sub(m),
        on: false,
        act: Act::Open(Page::Project),
        page: Some(Page::Project),
    });
    if m.dark.is_some() {
        t.push(Tile {
            glyph: DARK,
            title: "Modo escuro",
            sub: onoff(m.dark),
            on: m.dark == Some(true),
            act: Act::Dark,
            page: None,
        });
    }
    if m.night.is_some() {
        t.push(Tile {
            glyph: NIGHT,
            title: "Luz noturna",
            sub: onoff(m.night),
            on: m.night == Some(true),
            act: Act::Night,
            page: None,
        });
    }
    t
}

/// The items of the current page, inside the area `at` (the first one is the header).
pub fn items(m: &Model, at: Rect, u: f32) -> Vec<Item> {
    let mut out = Vec::new();
    let (x, w) = (at.x, at.w);
    let mut y = at.y;
    let header = |title: &'static str, back: bool, y: f32| Item {
        clip: None,
        rect: Rect {
            x,
            y,
            w: if back { w } else { w * 0.5 },
            h: HEADER_H * u,
        },
        act: back.then_some(Act::Back),
        look: Look::Header { title, back },
    };
    match m.page {
        Page::Main => {
            out.push(header("Controles", false, y));
            let more_w = 76.0 * u;
            out.push(Item {
                clip: None,
                rect: Rect {
                    x: x + w - more_w,
                    y: y + 1.0 * u,
                    w: more_w,
                    h: 32.0 * u,
                },
                act: Some(Act::Open(Page::More)),
                look: Look::Pill("Mais"),
            });
            y += (HEADER_H + GAP) * u;
            let col = ((w - GAP * u) / 2.0).floor();
            let tiles = tiles_of(m);
            for (i, t) in tiles.into_iter().enumerate() {
                let (cx, cy) = (i % 2, i / 2);
                let r = Rect {
                    x: x + cx as f32 * (col + GAP * u),
                    y: y + cy as f32 * (TILE_H + GAP) * u,
                    w: col,
                    h: TILE_H * u,
                };
                out.push(Item {
                    clip: None,
                    rect: r,
                    act: Some(t.act),
                    look: Look::Tile {
                        glyph: t.glyph,
                        title: t.title,
                        sub: t.sub,
                        on: t.on,
                    },
                });
                if let Some(page) = t.page {
                    out.push(Item {
                        clip: None,
                        rect: Rect {
                            x: r.x + r.w - ARROW_W * u,
                            w: ARROW_W * u,
                            ..r
                        },
                        act: Some(Act::Open(page)),
                        look: Look::Arrow,
                    });
                }
            }
            let rows = tile_rows(m);
            y += (rows * TILE_H + (rows - 1.0) * GAP) * u;
            if let Some((level, muted)) = m.volume {
                y += GAP * u;
                out.push(Item {
                    clip: None,
                    rect: Rect {
                        x,
                        y,
                        w: w - (ARROW_W + 4.0) * u,
                        h: SLIDER_H * u,
                    },
                    act: Some(Act::Volume),
                    look: Look::Slider {
                        glyph: if muted { VOLUME_OFF } else { VOLUME },
                        label: "Volume".into(),
                        level,
                    },
                });
                out.push(Item {
                    clip: None,
                    rect: Rect {
                        x: x + w - ARROW_W * u,
                        y,
                        w: ARROW_W * u,
                        h: SLIDER_H * u,
                    },
                    act: Some(Act::Open(Page::Sound)),
                    look: Look::Arrow,
                });
                y += SLIDER_H * u;
            }
            if let Some(s) = m.screens.first() {
                y += GAP * u;
                let many = m.screens.len() > 1;
                let sw = if many { w - (ARROW_W + 4.0) * u } else { w };
                out.push(Item {
                    clip: None,
                    rect: Rect {
                        x,
                        y,
                        w: sw,
                        h: SLIDER_H * u,
                    },
                    act: Some(Act::Bright(0)),
                    look: Look::Slider {
                        glyph: SUN,
                        label: if many {
                            format!("Brilho · {}", short(&s.name))
                        } else {
                            "Brilho".into()
                        },
                        level: s.level,
                    },
                });
                if many {
                    out.push(Item {
                        clip: None,
                        rect: Rect {
                            x: x + sw + 4.0 * u,
                            y,
                            w: ARROW_W * u,
                            h: SLIDER_H * u,
                        },
                        act: Some(Act::Open(Page::Bright)),
                        look: Look::Arrow,
                    });
                }
            }
        }
        Page::More => {
            out.push(header("Mais controles", true, y));
            y += (HEADER_H + GAP) * u;
            let col = ((w - GAP * u) / 2.0).floor();
            let tiles = [
                (CAPTURE, "Capturar a tela", "Recortar a tela", Act::Capture),
                (LOCK, "Bloquear o PC", "Win + L", Act::Lock),
                (
                    APPS,
                    "Apps ao fundo",
                    "Abrir, esconder, fechar",
                    Act::Open(Page::Apps),
                ),
                (CLIP, "Copiados", "Os últimos textos", Act::Open(Page::Clip)),
            ];
            for (i, (glyph, title, sub, act)) in tiles.into_iter().enumerate() {
                out.push(Item {
                    clip: None,
                    rect: Rect {
                        x: x + (i % 2) as f32 * (col + GAP * u),
                        y: y + (i / 2) as f32 * (TILE_H + GAP) * u,
                        w: col,
                        h: TILE_H * u,
                    },
                    act: Some(act),
                    look: Look::Tile {
                        glyph,
                        title,
                        sub: sub.into(),
                        on: false,
                    },
                });
            }
        }
        Page::Mic => {
            out.push(header("Microfone", true, y));
            y += (HEADER_H + GAP) * u;
            out.push(Item {
                clip: None,
                rect: Rect {
                    x,
                    y,
                    w,
                    h: ROW_H * u,
                },
                act: Some(Act::Mic),
                look: Look::Switch {
                    label: "Mudo",
                    sub: "Corta o microfone no Windows inteiro",
                    on: m.mic == Some(true),
                },
            });
        }
        Page::Power => {
            out.push(header("Modo de energia", true, y));
            y += (HEADER_H + GAP) * u;
            for (i, label) in crate::power::MODES.iter().enumerate() {
                out.push(choice(
                    x,
                    y,
                    w,
                    u,
                    *label,
                    Act::Power(i),
                    m.power == Some(i),
                ));
                y += ROW_H * u;
            }
        }
        Page::Awake => {
            out.push(header("Manter acordado", true, y));
            y += (HEADER_H + GAP) * u;
            out.push(Item {
                clip: None,
                rect: Rect {
                    x,
                    y,
                    w,
                    h: ROW_H * u,
                },
                act: Some(Act::Awake),
                look: Look::Switch {
                    label: "Manter o PC acordado",
                    sub: "A tela não apaga",
                    on: m.awake.on,
                },
            });
            y += (ROW_H + 10.0) * u;
            out.push(Item {
                clip: None,
                rect: Rect {
                    x,
                    y,
                    w,
                    h: 24.0 * u,
                },
                act: None,
                look: Look::Note("Por quanto tempo"),
            });
            y += 24.0 * u;
            for (i, label) in AWAKE.iter().enumerate() {
                out.push(choice(
                    x,
                    y,
                    w,
                    u,
                    *label,
                    Act::AwakeFor(i),
                    m.awake.choice == i,
                ));
                y += ROW_H * u;
            }
        }
        Page::Project => {
            out.push(header("Projetar", true, y));
            y += (HEADER_H + GAP) * u;
            for (i, label) in crate::project::MODES.iter().enumerate() {
                out.push(choice(
                    x,
                    y,
                    w,
                    u,
                    *label,
                    Act::Project(i),
                    m.project == Some(i),
                ));
                y += ROW_H * u;
            }
            out.push(Item {
                clip: None,
                rect: Rect {
                    x,
                    y: y + 6.0 * u,
                    w,
                    h: 24.0 * u,
                },
                act: None,
                look: Look::Note("O mesmo que o Win + P"),
            });
        }
        Page::Apps => {
            let sel = m.sel.and_then(|i| m.apps.get(i).map(|a| (i, a)));
            out.push(header("Apps ao fundo", true, y));
            y += (HEADER_H + GAP) * u;
            match sel {
                Some((i, a)) => {
                    let hidden = !m.prefs.shown(&a.exe);
                    let mut row = |label: String, act: Act, on: bool, y: &mut f32| {
                        out.push(choice(x, *y, w, u, label, act, on));
                        *y += ROW_H * u;
                    };
                    row(format!("Abrir {}", a.name), Act::AppOpen, false, &mut y);
                    row(
                        if hidden {
                            "Mostrar na lista"
                        } else {
                            "Esconder da lista"
                        }
                        .into(),
                        Act::AppHide,
                        false,
                        &mut y,
                    );
                    if i > 0 {
                        row("Subir".into(), Act::AppUp, false, &mut y);
                    }
                    if i + 1 < m.apps.len() {
                        row("Descer".into(), Act::AppDown, false, &mut y);
                    }
                    let label = if m.sure {
                        "Toque de novo para fechar mesmo"
                    } else {
                        "Fechar o app"
                    };
                    row(label.into(), Act::AppClose, m.sure, &mut y);
                    out.push(note_row(
                        x,
                        y + 6.0 * u,
                        w,
                        u,
                        "Fechar encerra o app: o que não foi salvo se perde",
                    ));
                }
                None => {
                    let mut any = false;
                    for (i, a) in m.apps.iter().enumerate() {
                        any = true;
                        let tag = if m.prefs.shown(&a.exe) {
                            ""
                        } else {
                            "  ·  escondido"
                        };
                        out.push(choice(
                            x,
                            y,
                            w,
                            u,
                            format!("{}{tag}", a.name),
                            Act::App(i),
                            false,
                        ));
                        y += ROW_H * u;
                    }
                    if !any {
                        out.push(note_row(
                            x,
                            y,
                            w,
                            u,
                            "Nenhum app com ícone perto do relógio",
                        ));
                    }
                }
            }
        }
        Page::Clip => {
            out.push(header("Copiados", true, y));
            y += (HEADER_H + GAP) * u;
            if m.clips.is_empty() {
                out.push(note_row(
                    x,
                    y,
                    w,
                    u,
                    "Nada copiado desde que o Kraken abriu",
                ));
            }
            for (i, c) in m.clips.iter().enumerate() {
                let line: String = c.split_whitespace().collect::<Vec<_>>().join(" ");
                let mut short: String = line.chars().take(40).collect();
                if line.chars().count() > 40 {
                    short.push('…');
                }
                out.push(choice(x, y, w, u, short, Act::Clip(i), false));
                y += ROW_H * u;
            }
            if !m.clips.is_empty() {
                out.push(Item {
                    clip: None,
                    rect: Rect {
                        x,
                        y: y + 8.0 * u,
                        w: 130.0 * u,
                        h: 32.0 * u,
                    },
                    act: Some(Act::ClipClear),
                    look: Look::Pill("Limpar"),
                });
                y += 48.0 * u;
            }
            out.push(note_row(
                x,
                y + 6.0 * u,
                w,
                u,
                "Fica só na memória; some ao fechar o Kraken",
            ));
        }
        Page::Wifi => {
            out.push(header("Wi-Fi", true, y));
            y += (HEADER_H + GAP) * u;
            out.push(Item {
                clip: None,
                rect: Rect {
                    x,
                    y,
                    w,
                    h: ROW_H * u,
                },
                act: Some(Act::Wifi),
                look: Look::Switch {
                    label: "Wi-Fi",
                    sub: "Liga e desliga o adaptador",
                    on: m.wifi == Some(true),
                },
            });
            y += (ROW_H + 10.0) * u;
            if m.wifi == Some(true) {
                out.push(note_row(x, y, w, u, "Redes por perto"));
                y += 24.0 * u;
                for (i, n) in m.nets.iter().enumerate() {
                    let tag = match (n.connected, &n.profile) {
                        (true, _) => "  ·  conectada",
                        (false, Some(_)) => "  ·  salva",
                        (false, None) if n.secured => "  ·  pede senha",
                        _ => "",
                    };
                    out.push(choice(
                        x,
                        y,
                        w,
                        u,
                        format!("{}{tag}", n.ssid),
                        Act::Network(i),
                        n.connected,
                    ));
                    y += ROW_H * u;
                }
                if m.nets.iter().any(|n| n.connected) {
                    out.push(Item {
                        clip: None,
                        rect: Rect {
                            x,
                            y: y + 8.0 * u,
                            w: 130.0 * u,
                            h: 32.0 * u,
                        },
                        act: Some(Act::Disconnect),
                        look: Look::Pill("Desconectar"),
                    });
                    y += 48.0 * u;
                }
                out.push(note_row(
                    x,
                    y + 6.0 * u,
                    w,
                    u,
                    "Rede nova: o Windows pede a senha",
                ));
            }
        }
        Page::Bluetooth => {
            out.push(header("Bluetooth", true, y));
            y += (HEADER_H + GAP) * u;
            out.push(Item {
                clip: None,
                rect: Rect {
                    x,
                    y,
                    w,
                    h: ROW_H * u,
                },
                act: Some(Act::Bluetooth),
                look: Look::Switch {
                    label: "Bluetooth",
                    sub: "Liga e desliga o adaptador",
                    on: m.bluetooth == Some(true),
                },
            });
            y += (ROW_H + 10.0) * u;
            if m.bluetooth == Some(true) {
                out.push(note_row(x, y, w, u, "Dispositivos pareados"));
                y += 24.0 * u;
                for (i, b) in m.bts.iter().enumerate() {
                    let tag = if b.connected { "  ·  conectado" } else { "" };
                    let act = if b.audio {
                        Act::Device(i)
                    } else {
                        Act::Open(Page::Bluetooth)
                    };
                    let mut it = choice(x, y, w, u, format!("{}{tag}", b.name), act, b.connected);
                    if !b.audio {
                        it.act = None;
                    }
                    out.push(it);
                    y += ROW_H * u;
                }
                out.push(note_row(
                    x,
                    y + 6.0 * u,
                    w,
                    u,
                    "Toque num fone ou caixa para conectar ou soltar",
                ));
            }
        }
        Page::Sound => {
            out.push(header("Som", true, y));
            y += (HEADER_H + GAP) * u;
            out.push(note_row(x, y, w, u, "Sai por"));
            y += 24.0 * u;
            for (i, d) in m.outs.iter().enumerate() {
                out.push(choice(
                    x,
                    y,
                    w,
                    u,
                    d.name.clone(),
                    Act::Output(i),
                    d.default,
                ));
                y += ROW_H * u;
            }
            y += 10.0 * u;
            out.push(note_row(x, y, w, u, "Entra por"));
            y += 24.0 * u;
            for (i, d) in m.ins.iter().enumerate() {
                out.push(choice(x, y, w, u, d.name.clone(), Act::Input(i), d.default));
                y += ROW_H * u;
            }
            let audio: Vec<(usize, &Bt)> =
                m.bts.iter().enumerate().filter(|(_, b)| b.audio).collect();
            if !audio.is_empty() {
                y += 10.0 * u;
                out.push(note_row(x, y, w, u, "Fones e caixas Bluetooth"));
                y += 24.0 * u;
                for (i, b) in audio {
                    let tag = if b.connected { "  ·  conectado" } else { "" };
                    out.push(choice(
                        x,
                        y,
                        w,
                        u,
                        format!("{}{tag}", b.name),
                        Act::Device(i),
                        b.connected,
                    ));
                    y += ROW_H * u;
                }
            }
        }
        Page::Bright => {
            out.push(header("Brilho", true, y));
            y += (HEADER_H + GAP) * u;
            for (i, s) in m.screens.iter().enumerate() {
                out.push(Item {
                    clip: None,
                    rect: Rect {
                        x,
                        y,
                        w,
                        h: SLIDER_H * u,
                    },
                    act: Some(Act::Bright(i)),
                    look: Look::Slider {
                        glyph: SUN,
                        label: short(&s.name).to_string(),
                        level: s.level,
                    },
                });
                y += (SLIDER_H + GAP) * u;
            }
        }
    }
    out
}

fn note_row(x: f32, y: f32, w: f32, u: f32, text: &'static str) -> Item {
    Item {
        clip: None,
        rect: Rect {
            x,
            y,
            w,
            h: 24.0 * u,
        },
        act: None,
        look: Look::Note(text),
    }
}

#[allow(dead_code)]
fn tiles_page(i: usize) -> Page {
    [Page::Mic, Page::Power, Page::Awake, Page::Project][i]
}

fn choice(
    x: f32,
    y: f32,
    w: f32,
    u: f32,
    label: impl Into<String>,
    act: Act,
    checked: bool,
) -> Item {
    Item {
        clip: None,
        rect: Rect {
            x,
            y,
            w,
            h: ROW_H * u,
        },
        act: Some(act),
        look: Look::Choice {
            label: label.into(),
            checked,
        },
    }
}

/// Windows names a notebook panel "Tela do notebook" and a monitor by its model; both fit.
fn short(name: &str) -> &str {
    name
}

/// The item under the point, from the last one (what is on top) to the first.
pub fn hit(items: &[Item], x: f32, y: f32) -> Option<usize> {
    items.iter().rposition(|i| {
        i.act.is_some() && i.rect.contains(x, y) && i.clip.is_none_or(|c| c.contains(x, y))
    })
}

/// The calendar takes the lower place only while there is little to read above it.
pub fn calendar_shown(m: &Model) -> bool {
    m.notes.iter().map(|g| g.notes.len()).sum::<usize>() <= 2
}

fn total(m: &Model) -> usize {
    m.notes.iter().map(|g| g.notes.len()).sum()
}

/// The calendar inside its area: the month and the two arrows.
pub fn calendar_items(m: &Model, at: Rect, u: f32) -> Vec<Item> {
    let (year, month) = m.month;
    let side = 30.0 * u;
    let top = 4.0 * u + 34.0 * u;
    let arrow = |left: bool, x: f32| Item {
        clip: None,
        rect: Rect {
            x,
            y: at.y + 6.0 * u,
            w: side,
            h: 30.0 * u,
        },
        act: Some(Act::Month(if left { -1 } else { 1 })),
        look: Look::Chevron(left),
    };
    vec![
        arrow(true, at.x + at.w - 2.0 * side - 14.0 * u),
        arrow(false, at.x + at.w - side - 8.0 * u),
        Item {
            clip: None,
            rect: Rect {
                x: at.x + 12.0 * u,
                y: at.y + top,
                w: at.w - 24.0 * u,
                h: (at.h - top - 10.0 * u).max(0.0),
            },
            act: None,
            look: Look::Month {
                year,
                month,
                today: (m.today.0 == year && m.today.1 == month).then_some(m.today.2),
                holidays: crate::calendar::holidays(year, month),
            },
        },
    ]
}

const BLOCK_GAP: f32 = 8.0;
const CROSS: f32 = 28.0;
const NOTE_TITLE_ONLY_H: f32 = 12.0 + 20.0;
const GROUP_H: f32 = 30.0;

/// The items of the notifications, inside the area `at` of the panel, scrolled by `m.scroll`.
/// Also how far it can be scrolled.
pub fn note_items(m: &Model, at: Rect, u: f32) -> (Vec<Item>, f32) {
    let mut out = Vec::new();
    let (pad, head) = (10.0 * u, (4.0 + 34.0) * u);
    if total(m) > 0 {
        let w = 84.0 * u;
        out.push(Item {
            clip: None,
            rect: Rect {
                x: at.x + at.w - w - 12.0 * u,
                y: at.y + 5.0 * u,
                w,
                h: 32.0 * u,
            },
            act: Some(Act::ClearAll),
            look: Look::Pill("Limpar tudo"),
        });
    }
    let list = Rect {
        x: at.x + pad,
        y: at.y + head,
        w: at.w - 2.0 * pad,
        h: (at.h - head - pad).max(0.0),
    };
    if total(m) == 0 {
        out.push(Item {
            clip: Some(list),
            rect: list,
            act: None,
            look: Look::Empty("Nada novo por aqui"),
        });
        return (out, 0.0);
    }
    // Width of the text of a notification: the block, its two margins and the cross.
    let room = list.w - 20.0 * u - 34.0 * u;
    let mut y = 0.0f32;
    let mut layout = Vec::new();
    for (g, group) in m.notes.iter().enumerate() {
        let start = y;
        let mut rows = Vec::new();
        y += (GROUP_H + 6.0) * u;
        for (n, note) in group.notes.iter().enumerate() {
            let h = (NOTE_TITLE_ONLY_H + 17.0 * lines_of(&text_of(m, note), room / u)) * u;
            rows.push((g, n, y, h));
            y += h;
        }
        y += 4.0 * u;
        layout.push((g, start, y - start, rows));
        y += BLOCK_GAP * u;
    }
    let content = (y - BLOCK_GAP * u).max(0.0);
    let max = (content - list.h).max(0.0);
    let top = list.y - m.scroll.clamp(0.0, max);
    let mut add = |rect: Rect, act: Option<Act>, look: Look| {
        out.push(Item {
            clip: Some(list),
            rect,
            act,
            look,
        })
    };
    for (g, start, height, rows) in layout {
        let group = &m.notes[g];
        let block = Rect {
            x: list.x,
            y: top + start,
            w: list.w,
            h: height,
        };
        add(block, None, Look::Block(group.colour));
        add(
            Rect {
                h: GROUP_H * u + 6.0 * u,
                ..block
            },
            None,
            Look::Group {
                app: group.app.clone(),
                count: group.notes.len(),
                icon: group.icon.clone(),
            },
        );
        add(
            Rect {
                x: block.x + block.w - CROSS * u - 6.0 * u,
                y: block.y + 4.0 * u,
                w: CROSS * u,
                h: CROSS * u,
            },
            Some(Act::ClearGroup(g)),
            Look::Cross,
        );
        for (g, n, ry, rh) in rows {
            let note = &group.notes[n];
            let row = Rect {
                x: block.x + 10.0 * u,
                y: top + ry,
                w: block.w - 20.0 * u,
                h: rh,
            };
            add(
                row,
                Some(Act::OpenNote(g, n)),
                Look::Message {
                    title: if m.hide {
                        group.app.clone()
                    } else {
                        note.title.clone()
                    },
                    text: text_of(m, note),
                    time: note.time.clone(),
                },
            );
            add(
                Rect {
                    x: row.x + row.w - CROSS * u + 4.0 * u,
                    y: row.y + 4.0 * u,
                    w: CROSS * u,
                    h: CROSS * u,
                },
                Some(Act::Remove(g, n)),
                Look::Cross,
            );
        }
    }
    (out, max)
}

/// How many lines the text takes, 0 to 2: about 6.8 px a letter at 100%.
fn lines_of(text: &str, width: f32) -> f32 {
    if text.is_empty() {
        return 0.0;
    }
    ((text.chars().count() as f32 * 6.8) / width)
        .ceil()
        .clamp(1.0, 2.0)
}

/// What to read of a notification: nothing of it while the screen is seen by others.
fn text_of(m: &Model, note: &crate::notify::Note) -> String {
    if m.hide {
        "Nova notificação".into()
    } else {
        note.text.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bright::{Kind, Screen};

    fn area() -> Rect {
        Rect {
            x: 10.0,
            y: 10.0,
            w: 400.0,
            h: 600.0,
        }
    }

    fn screen(name: &str) -> Screen {
        Screen {
            kind: Kind::Internal,
            name: name.into(),
            level: 0.5,
        }
    }

    #[test]
    fn the_arrow_of_a_tile_wins_over_the_tile() {
        let m = Model::new();
        let items = items(&m, area(), 1.0);
        // The first tile: its arrow is at the right end, the rest is the main button.
        let tile = items.iter().find(|i| i.act == Some(Act::Mic)).unwrap();
        let arrow = hit(&items, tile.rect.x + tile.rect.w - 5.0, tile.rect.y + 10.0).unwrap();
        assert_eq!(items[arrow].act, Some(Act::Open(Page::Mic)));
        let main = hit(&items, tile.rect.x + 20.0, tile.rect.y + 10.0).unwrap();
        assert_eq!(items[main].act, Some(Act::Mic));
    }

    #[test]
    fn brightness_has_an_arrow_only_with_more_than_one_screen() {
        let mut m = Model::new();
        m.screens = vec![screen("A")];
        let one = items(&m, area(), 1.0);
        assert!(!one.iter().any(|i| i.act == Some(Act::Open(Page::Bright))));
        m.screens.push(screen("B"));
        let two = items(&m, area(), 1.0);
        assert!(two.iter().any(|i| i.act == Some(Act::Open(Page::Bright))));
    }

    #[test]
    fn no_slider_for_what_the_pc_does_not_have() {
        let m = Model::new();
        let all = items(&m, area(), 1.0);
        assert!(!all.iter().any(|i| matches!(i.look, Look::Slider { .. })));
    }

    #[test]
    fn the_main_page_fits_its_height() {
        let mut m = Model::new();
        m.volume = Some((0.5, false));
        m.screens = vec![screen("A"), screen("B")];
        for u in [1.0, 1.25, 1.5] {
            let at = Rect {
                x: 0.0,
                y: 0.0,
                w: 412.0 * u,
                h: main_height(&m, u),
            };
            for i in items(&m, at, u) {
                assert!(i.rect.y + i.rect.h <= at.h + 1.0, "u={u} {:?}", i.look);
            }
        }
    }

    #[test]
    fn every_page_has_a_way_back() {
        let mut m = Model::new();
        m.volume = Some((0.5, false));
        for p in [
            Page::More,
            Page::Mic,
            Page::Power,
            Page::Awake,
            Page::Project,
            Page::Bright,
            Page::Apps,
            Page::Clip,
        ] {
            m.page = p;
            let all = items(&m, area(), 1.0);
            assert!(all.iter().any(|i| i.act == Some(Act::Back)), "{p:?}");
        }
    }

    fn group(app: &str, n: usize) -> Group {
        Group {
            aumid: app.into(),
            app: app.into(),
            colour: [10, 20, 30],
            icon: None,
            notes: (0..n)
                .map(|i| crate::notify::Note {
                    id: i as u32,
                    title: format!("Quem {i}"),
                    text: "Texto secreto da mensagem".into(),
                    time: "10:00".into(),
                    when: i as i64,
                })
                .collect(),
        }
    }

    #[test]
    fn the_calendar_comes_only_with_at_most_two_notifications() {
        let mut m = Model::new();
        assert!(calendar_shown(&m));
        m.notes = vec![group("A", 1), group("B", 1)];
        assert!(calendar_shown(&m));
        m.notes.push(group("C", 1));
        assert!(!calendar_shown(&m));
    }

    #[test]
    fn while_the_screen_is_seen_no_text_and_no_sender_is_shown() {
        let mut m = Model::new();
        m.notes = vec![group("Chat", 2)];
        m.hide = true;
        let at = Rect {
            x: 0.0,
            y: 0.0,
            w: 412.0,
            h: 400.0,
        };
        let (items, _) = note_items(&m, at, 1.0);
        for i in &items {
            if let Look::Message { title, text, .. } = &i.look {
                assert_eq!(title, "Chat");
                assert!(!text.contains("secreto"));
            }
        }
        assert!(items.iter().any(|i| matches!(i.look, Look::Message { .. })));
    }

    #[test]
    fn the_list_scrolls_only_as_far_as_it_goes() {
        let mut m = Model::new();
        m.notes = (0..8).map(|i| group(&format!("App {i}"), 3)).collect();
        let at = Rect {
            x: 0.0,
            y: 0.0,
            w: 412.0,
            h: 400.0,
        };
        let (_, max) = note_items(&m, at, 1.0);
        assert!(max > 0.0);
        m.scroll = max + 500.0;
        // Past the end it is held at the end: the last message is inside the area.
        let (items, again) = note_items(&m, at, 1.0);
        assert_eq!(max, again);
        let last = items
            .iter()
            .rfind(|i| matches!(i.look, Look::Block(_)))
            .unwrap();
        assert!(last.rect.y + last.rect.h <= at.y + at.h);
    }

    #[test]
    fn what_is_cut_by_the_list_cannot_be_touched() {
        let mut m = Model::new();
        m.notes = vec![group("A", 6)];
        let at = Rect {
            x: 0.0,
            y: 0.0,
            w: 412.0,
            h: 300.0,
        };
        let (items, _) = note_items(&m, at, 1.0);
        // The head of the area (the "Limpar tudo") is free; a cross far under the list is not.
        let all = hit(&items, 380.0, 280.0).map(|i| items[i].act);
        assert!(all.is_none_or(|a| a != Some(Act::Remove(0, 5))));
    }
}
