//! What the controls are and where they sit: a list of items that is made when something
//! changes, drawn from by `paint` and searched by the mouse. The main page is made of blocks,
//! one for each subject (the plan central-plano4, idea 3); measures are at 100%.

use std::sync::Arc;
use std::time::Instant;

use kraken_core::quiet::{Quiet, Shower, Span, Until};

use crate::apps::{App, Prefs};
use crate::bright::Screen;
use crate::cast;
use crate::clip::Clip;
use crate::devices::Device;
use crate::drives::{Drive, How};
use crate::join::Secret;
use crate::mixer::{AppSound, Mix};
use crate::net::{Bt, Net};
use crate::notify::{Group, Icon};
use crate::pair::Seen;
use crate::picture::Shot;
use crate::record;
use crate::shape::{self, Block, Button, Key, Line, Piece, Shape};
use crate::startup::Start;
use crate::usage::Uses;

pub const SLIDER_H: f32 = 44.0;
pub const HEADER_H: f32 = 34.0;
pub const ROW_H: f32 = 48.0;
/// Between the blocks and between the controls.
pub const GAP: f32 = 8.0;
/// From the edge of a block to what is in it.
pub const PAD: f32 = 12.0;
/// The line with the name of a block.
pub const TITLE_H: f32 = 26.0;
/// A round button, its name under it, and the space to the next one below.
pub const CIRCLE: f32 = 46.0;
pub const TAG_H: f32 = 22.0;
pub const CELL_GAP: f32 = 6.0;
/// The bar of one app that has sound.
pub const SOUND_H: f32 = 38.0;
/// How many of them the main page shows; the page of the sound has them all.
const SOUNDS: usize = 3;
/// An app in the background: the picture and its name.
pub const APP_H: f32 = 64.0;
const APPS_IN_ROW: usize = 6;
const CELL_H: f32 = 34.0;
/// The notifications never get smaller than this: past it the whole panel scrolls.
const NOTES_MIN: f32 = 190.0;
const NOTES_EMPTY: f32 = 96.0;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Page {
    Main,
    Mic,
    Power,
    Awake,
    Project,
    Rate,
    Off,
    Bright,
    Wifi,
    Bluetooth,
    /// The TVs without a cable.
    Cast,
    /// Recording the screen.
    Record,
    Sound,
    Apps,
    /// The apps that open with Windows.
    Startup,
    Clip,
    /// No notification for a while, and the apps that are quiet.
    Quiet,
    /// The main page while the person arranges it.
    Edit,
}

/// What can be held and moved in the editing.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Grip {
    Block(Block),
    Key(Key),
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Act {
    Open(Page),
    Back,
    Mic,
    MicLevel,
    Awake,
    AwakeFor(usize),
    Power(usize),
    Project(usize),
    /// One of the rates of the list.
    Rate(usize),
    /// Shut down (false) or sleep (true), in one of [`OFF`].
    Off(bool, usize),
    OffCancel,
    Volume,
    Mute,
    Bright(usize),
    /// One of the apps with sound.
    AppVolume(usize),
    AppMute(usize),
    /// A TV without a cable of the list; looking for them again; letting go of the one that is on;
    /// the number that it shows is written.
    Tv(usize),
    LookTv,
    TvLeave,
    TvCode,
    /// The person taps where the user is written.
    User,
    /// Recording the screen: all of it or a piece, its end, what is heard, and the last video.
    Record(bool),
    RecordStop,
    RecordSound,
    RecordMic,
    RecordOpen,
    RecordFolder,
    ScreenOff,
    ClearAll,
    /// An app in the background, its menu, and what is in the menu.
    App(usize),
    AppMenu(usize),
    AppOpen,
    /// The menu that the app itself has on its icon.
    AppNative,
    AppPlace,
    AppRestart,
    AppQuiet,
    AppHide,
    AppUp,
    AppDown,
    AppClose,
    CloseAll,
    /// One of the apps that open with Windows: on or off.
    Start(usize),
    /// What was copied: goes back to the clipboard, or is kept for good.
    Clip(usize),
    ClipPin(usize),
    ClipClear,
    /// The person chooses a piece of the screen, and its text is copied.
    ScreenText,
    /// Opens the folder of a pen drive, and lets it be pulled out.
    Drive(usize),
    DriveOut(usize),
    Wifi,
    Bluetooth,
    Dark,
    Night,
    /// A network of the list.
    Network(usize),
    Disconnect,
    /// The password: writes in it, shows it, joins with it.
    Key,
    KeyShow,
    KeyJoin,
    /// A Bluetooth device of the list.
    Device(usize),
    /// One that is near and not paired; looking for them again; is the number the same?
    Near(usize),
    LookNear,
    SameNumber(bool),
    /// A sound device that comes out / goes in.
    Output(usize),
    Input(usize),
    /// The list of where one app may come out, and one of the list (0 follows Windows).
    Route(usize),
    RouteTo(usize),
    ClearGroup(usize),
    /// The notifications of one app: the line that asks for how long it stays quiet, one of
    /// [`HUSH`], and letting it in again.
    Hush(usize),
    HushFor(usize, usize),
    Unhush(usize),
    /// Every notification: on or off, one of [`QUIET`], and one of the quiet apps let in again.
    Quiet,
    QuietFor(usize),
    Heard(usize),
    /// Group, then note.
    Remove(usize, usize),
    OpenNote(usize, usize),
    /// The editing: holds something (by its small button or not), changes the width of a block,
    /// hides it and brings it back, and puts everything as it was at first.
    Grab(Grip, bool),
    Resize(Block),
    HideBlock(Block),
    ShowBlock(Block),
    EditReset,
}

impl Act {
    /// It follows the mouse while the button is down.
    pub fn drags(self) -> bool {
        matches!(
            self,
            Act::Volume | Act::MicLevel | Act::Bright(_) | Act::AppVolume(_)
        )
    }
}

/// How long to keep the PC awake, for each choice of the page.
pub const AWAKE: [&str; 4] = ["Até eu desligar", "30 minutos", "1 hora", "3 horas"];
/// In how long the PC shuts down or sleeps.
pub const OFF: [&str; 3] = ["30 minutos", "1 hora", "2 horas"];
/// For how long one app stays quiet.
pub const HUSH: [(&str, Span); 3] = [
    ("1 hora", Span::Hour),
    ("Hoje", Span::Today),
    ("Sempre", Span::Always),
];
/// And for how long all of them do. The first is what the round button does.
pub const QUIET: [(&str, Span); 3] = [
    ("Até eu desligar", Span::Always),
    ("1 hora", Span::Hour),
    ("Até as 8h da manhã", Span::Morning),
];

#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Rect { x, y, w, h }
    }

    pub fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.x && x < self.x + self.w && y >= self.y && y < self.y + self.h
    }

    pub fn inset(&self, by: f32) -> Rect {
        Rect::new(
            self.x + by,
            self.y + by,
            (self.w - 2.0 * by).max(0.0),
            (self.h - 2.0 * by).max(0.0),
        )
    }

    /// What is inside both; with no height when they do not touch.
    pub fn cut(&self, by: &Rect) -> Rect {
        let (x, y) = (self.x.max(by.x), self.y.max(by.y));
        let right = (self.x + self.w).min(by.x + by.w);
        let bottom = (self.y + self.h).min(by.y + by.h);
        Rect::new(x, y, (right - x).max(0.0), (bottom - y).max(0.0))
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

/// The PC goes off by itself.
#[derive(Clone, PartialEq, Debug)]
pub struct Off {
    /// It sleeps instead of shutting down.
    pub sleep: bool,
    /// "14:30".
    pub at: String,
    pub time: std::time::SystemTime,
    /// It is the last minute, and the panel opened to say so.
    pub soon: bool,
}

/// The network that is being joined.
#[derive(Clone, PartialEq, Debug)]
pub struct Ask {
    pub net: Net,
    /// Of a company; and it is the one being written now.
    pub user: Option<Secret>,
    pub on_user: bool,
    pub key: Secret,
    pub show: bool,
    pub step: Step,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Step {
    Typing,
    Joining,
    Wrong,
    /// The certificate of a company is not known here.
    Unknown,
    Failed,
}

impl Ask {
    pub fn new(net: Net) -> Self {
        let company = net.lock.company();
        Ask {
            net,
            user: company.then(Secret::login),
            on_user: company,
            key: if company {
                Secret::login()
            } else {
                Secret::new()
            },
            show: false,
            step: Step::Typing,
        }
    }

    /// Where the keys go.
    pub fn field(&mut self) -> &mut Secret {
        match &mut self.user {
            Some(u) if self.on_user => u,
            _ => &mut self.key,
        }
    }

    /// What is written may be right.
    pub fn fits(&self) -> bool {
        self.key.fits() && self.user.as_ref().is_none_or(Secret::fits)
    }

    /// There is a field to write in: the network has a password, and the one that Windows keeps
    /// (if it keeps one) did not work.
    pub fn writes(&self) -> bool {
        let tried = matches!(self.step, Step::Wrong | Step::Failed);
        let wrote =
            !self.key.text().is_empty() || self.user.as_ref().is_some_and(|u| !u.text().is_empty());
        self.net.lock.asks() && (self.net.profile.is_none() || tried || wrote)
    }
}

#[derive(Clone, PartialEq, Debug)]
pub struct Model {
    pub page: Page,
    pub shape: Shape,
    /// What is in the hand of the person in the editing.
    pub held: Option<Grip>,
    /// Level 0–1 and muted, when there is a sound device.
    pub volume: Option<(f32, bool)>,
    /// The same for the microphone.
    pub mic: Option<(f32, bool)>,
    pub uses: Uses,
    pub mix: Mix,
    pub power: Option<usize>,
    pub project: Option<usize>,
    /// What Windows would take now, and whether it has just refused a change of the screens.
    pub allowed: [bool; 4],
    pub refused: bool,
    /// The rate of the screen with the panel, and the ones it has.
    pub rate: Option<u32>,
    pub rates: Vec<u32>,
    pub screens: Vec<Screen>,
    pub awake: Awake,
    pub off: Option<Off>,
    /// What Windows keeps, by app, and whether someone is seeing the screen (then no text).
    pub notes: Vec<Group>,
    pub hide: bool,
    /// Who is quiet, and who takes care of the notifications.
    pub quiet: Quiet,
    pub shower: Shower,
    /// The app (as Windows knows it) whose line of silence is open.
    pub hush: Option<String>,
    /// When an app was last silenced or brought back in that line.
    pub hushed: Option<Instant>,
    /// The notifications of which app are under the mouse.
    pub over: Option<usize>,
    /// How far the list of the notifications, or the page, is scrolled, in pixels.
    pub scroll: f32,
    /// How far the whole main page is scrolled.
    pub slide: f32,
    pub apps: Vec<App>,
    pub prefs: Prefs,
    /// The app whose menu is open, and whether it has a menu of its own.
    pub sel: Option<usize>,
    pub native: bool,
    /// What was tapped once and only happens at the second tap.
    pub sure: Option<Act>,
    pub clips: Vec<Clip>,
    /// How the last reading of a piece of the screen went.
    pub read: Option<&'static str>,
    /// What can be pulled out of the PC.
    pub drives: Vec<Drive>,
    /// The apps that open with Windows; `None` while they are being read.
    pub starts: Option<Vec<Start>>,
    pub ask: Option<Ask>,
    /// The app whose way out is being chosen, by its key.
    pub route: Option<String>,
    pub wifi: Option<bool>,
    pub bluetooth: Option<bool>,
    pub dark: Option<bool>,
    pub night: Option<bool>,
    pub nets: Vec<Net>,
    pub bts: Vec<Bt>,
    /// The Bluetooth devices that are not paired, and how a pairing goes.
    pub near: Seen,
    /// The TVs without a cable, and the number that one of them asks for.
    pub cast: cast::Seen,
    pub code: Secret,
    pub record: record::Seen,
    pub outs: Vec<Device>,
    pub ins: Vec<Device>,
}

impl Model {
    pub fn new() -> Self {
        Model {
            page: Page::Main,
            shape: Shape::default(),
            held: None,
            volume: None,
            mic: None,
            uses: Uses::default(),
            mix: Mix::default(),
            power: None,
            project: None,
            allowed: [true; 4],
            refused: false,
            rate: None,
            rates: Vec::new(),
            screens: Vec::new(),
            awake: Awake {
                on: false,
                choice: 0,
                until: None,
            },
            off: None,
            notes: Vec::new(),
            hide: false,
            quiet: Quiet::default(),
            shower: Shower::Nobody,
            hush: None,
            hushed: None,
            over: None,
            scroll: 0.0,
            slide: 0.0,
            apps: Vec::new(),
            prefs: Prefs::default(),
            sel: None,
            native: false,
            sure: None,
            clips: Vec::new(),
            read: None,
            drives: Vec::new(),
            starts: None,
            ask: None,
            route: None,
            wifi: None,
            bluetooth: None,
            dark: None,
            night: None,
            nets: Vec::new(),
            bts: Vec::new(),
            near: Seen::default(),
            cast: cast::Seen::default(),
            code: Secret::new(),
            record: record::Seen::new(),
            outs: Vec::new(),
            ins: Vec::new(),
        }
    }

    /// The keyboard is wanted here.
    pub fn typing(&self) -> bool {
        match self.page {
            Page::Wifi => self.ask.as_ref().is_some_and(Ask::writes),
            Page::Cast => matches!(self.cast.trying, Some((_, cast::Step::Code))),
            _ => false,
        }
    }

    /// No notification is shown, because of the person or of Windows.
    pub fn still(&self) -> bool {
        self.quiet.all.is_some() || self.shower == Shower::Nothing
    }

    /// The one of [`QUIET`] that is on.
    pub fn span(&self) -> Option<usize> {
        let morning = |t: Until| t.clock() == Some((8, 0));
        self.quiet.all.map(|t| match t {
            Until::Always => 0,
            t if morning(t) => 2,
            _ => 1,
        })
    }

    /// The app with sound that is this app of the background.
    pub fn sound_of(&self, app: &App) -> Option<usize> {
        let key = app.path.to_lowercase();
        self.mix.apps.iter().position(|s| s.key == key)
    }
}

/// What is drawn in a round button.
#[derive(Clone, PartialEq, Debug)]
pub enum Mark {
    Glyph(char),
    /// A short number, like the rate of the screen.
    Text(String),
}

#[derive(Clone, PartialEq, Debug)]
pub enum Look {
    /// The title of a page, with its button to go back.
    Header(&'static str),
    /// The name of a block.
    Title(&'static str),
    Pill(String),
    Round {
        mark: Mark,
        on: bool,
    },
    /// The name under a round button.
    Tag(String),
    /// A button as wide as two, with its name and how it is; the round part goes over it.
    Wide {
        name: String,
        sub: String,
    },
    /// Where a block is held.
    Handle,
    /// The small button over another: takes it away (false) or brings it back (true).
    Badge(bool),
    /// An empty place, this round.
    Slot(f32),
    /// A pill that ends something.
    Go(String),
    /// A bar that fills from the bottom, as a block of its own.
    Pillar {
        level: f32,
        label: String,
    },
    /// Only a picture, that lights up under the mouse.
    Spot(char),
    Slider {
        glyph: char,
        label: String,
        level: f32,
    },
    /// The bar of one app.
    Sound {
        icon: Option<Arc<Icon>>,
        name: String,
        level: f32,
        muted: bool,
    },
    AppIcon {
        icon: Option<Arc<Icon>>,
        name: String,
        open: bool,
    },
    /// One choice of the menu of an app.
    Cell {
        text: String,
        danger: bool,
    },
    /// The ground of that menu.
    Tray,
    /// One line of a page: a choice (with a check) or a switch.
    Choice {
        label: String,
        checked: bool,
    },
    /// An app in the list, with its weight.
    AppRow {
        icon: Option<Arc<Icon>>,
        name: String,
        side: String,
    },
    Switch {
        label: String,
        sub: String,
        on: bool,
    },
    Note(String),
    /// A small line that opens something.
    Link(String),
    /// Where the password is written.
    Field {
        key: Secret,
        show: bool,
        /// The keys go here.
        on: bool,
    },
    /// Something with a picture, a name and a line under it.
    Line {
        glyph: char,
        name: String,
        sub: String,
    },
    /// An app with a switch.
    Start {
        icon: Option<Arc<Icon>>,
        name: String,
        sub: String,
        on: bool,
    },
    /// A picture that was copied, with its size.
    Shot(Arc<Shot>, String),
    /// Keeps something for good.
    Pin(bool),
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
    /// A small picture that works like it.
    Tiny(char),
    /// Said in the middle of the list.
    Empty(&'static str),
}

#[derive(Clone, Debug)]
pub struct Item {
    /// What can be seen and touched of it: the list is cut at its edges.
    pub clip: Option<Rect>,
    pub rect: Rect,
    pub act: Option<Act>,
    /// What the right button does.
    pub alt: Option<Act>,
    pub look: Look,
    /// Only to be seen, weaker.
    pub faint: bool,
}

impl Item {
    pub fn new(rect: Rect, act: Option<Act>, look: Look) -> Self {
        Item {
            clip: None,
            rect,
            act,
            alt: None,
            look,
            faint: false,
        }
    }

    pub fn alt(mut self, act: Option<Act>) -> Self {
        self.alt = act;
        self
    }
}

pub const MIC: char = '\u{E720}';
pub const MIC_OFF: char = '\u{EC54}';
pub const VOLUME: char = '\u{E995}';
pub const VOLUME_OFF: char = '\u{E74F}';
pub const SUN: char = '\u{E706}';
pub const POWER: char = '\u{E945}';
pub const AWAKE_GLYPH: char = '\u{E7B3}';
pub const PROJECT: char = '\u{EBC6}';
pub const BACK: char = '\u{E72B}';
/// An app with no picture.
pub const APP: char = '\u{ECAA}';
pub const CHECK: char = '\u{E73E}';
pub const CLIP: char = '\u{E8C8}';
pub const WIFI: char = '\u{E701}';
pub const BLUETOOTH: char = '\u{E702}';
pub const DARK: char = '\u{E708}';
pub const NIGHT: char = '\u{F08C}';
pub const CAST: char = '\u{EC15}';
pub const RECORD: char = '\u{E714}';
pub const STOP: char = '\u{E71A}';
pub const SCREEN_OFF: char = '\u{E7F4}';
pub const OFF_GLYPH: char = '\u{E7E8}';
pub const DRIVE: char = '\u{E88E}';
pub const EYE: char = '\u{E7B3}';
pub const EYE_OFF: char = '\u{ED1A}';
pub const PIN: char = '\u{E718}';
pub const PINNED: char = '\u{E840}';
pub const BELL_OFF: char = '\u{E7ED}';
pub const EDIT: char = '\u{E70F}';
pub const WIDEN: char = '\u{E740}';
pub const NARROW: char = '\u{E73F}';
pub const LESS: char = '\u{E738}';
const DOWN: char = '\u{E70D}';
const UP: char = '\u{E70E}';

/// One button of a block.
pub struct Cell {
    mark: Mark,
    text: String,
    on: bool,
    act: Act,
    /// The page that its name opens; the name does the same as the button when there is none.
    pub page: Option<Page>,
}

fn cell(glyph: char, text: &str, on: bool, act: Act, page: Option<Page>) -> Cell {
    Cell {
        mark: Mark::Glyph(glyph),
        text: text.into(),
        on,
        act,
        page,
    }
}

/// With a capital letter, to begin a line.
pub fn sentence(s: &str) -> String {
    let mut c = s.chars();
    c.next().map_or(String::new(), |f| {
        f.to_uppercase().collect::<String>() + c.as_str()
    })
}

/// The time at which no notification stops being shown, when it was chosen.
fn quiet_end(m: &Model) -> Option<String> {
    let (h, m) = m.quiet.all.and_then(Until::clock)?;
    Some(format!("Até {h:02}:{m:02}"))
}

/// What one of the buttons is now. What the PC does not have is not there.
fn cell_of(m: &Model, k: Key) -> Option<Cell> {
    let opens = |glyph, text: &str, on, page| cell(glyph, text, on, Act::Open(page), Some(page));
    Some(match k {
        Key::Wifi => cell(WIFI, "Wi-Fi", m.wifi?, Act::Wifi, Some(Page::Wifi)),
        Key::Bluetooth => {
            let page = Some(Page::Bluetooth);
            cell(BLUETOOTH, "Bluetooth", m.bluetooth?, Act::Bluetooth, page)
        }
        Key::Cast => opens(CAST, "TV sem fio", m.cast.on.is_some(), Page::Cast),
        Key::Quiet if m.shower == Shower::Nobody => return None,
        Key::Quiet => {
            let text = quiet_end(m).unwrap_or_else(|| "Não perturbe".into());
            cell(BELL_OFF, &text, m.still(), Act::Quiet, Some(Page::Quiet))
        }
        Key::Dark => cell(DARK, "Escuro", m.dark?, Act::Dark, None),
        Key::Night => cell(NIGHT, "Luz noturna", m.night?, Act::Night, None),
        Key::Project => opens(PROJECT, "Projetar", false, Page::Project),
        Key::Rate => Cell {
            mark: Mark::Text(m.rate?.to_string()),
            ..opens(' ', "Hz", false, Page::Rate)
        },
        Key::Record => match m.record.step {
            record::Step::Idle => opens(RECORD, "Gravar tela", false, Page::Record),
            record::Step::Opening => opens(RECORD, "Abrindo…", true, Page::Record),
            record::Step::Saving => opens(RECORD, "Salvando…", true, Page::Record),
            // The button that began it is the one that ends it.
            record::Step::On(s) => {
                let text = format!("Parar {}", record::time(s));
                cell(STOP, &text, true, Act::RecordStop, Some(Page::Record))
            }
        },
        Key::ScreenOff => cell(SCREEN_OFF, "Apagar tela", false, Act::ScreenOff, None),
        Key::Power => opens(POWER, "Energia", false, Page::Power),
        Key::Awake => {
            let text = m.awake.until.as_deref().unwrap_or("Acordado");
            let page = Some(Page::Awake);
            cell(AWAKE_GLYPH, text, m.awake.on, Act::Awake, page)
        }
        Key::Mic => {
            // Lit while it is closed: that is what the person turned on.
            let muted = m.mic?.1;
            let glyph = if muted { MIC_OFF } else { MIC };
            let text = if muted { "Mic mudo" } else { "Microfone" };
            cell(glyph, text, muted, Act::Mic, Some(Page::Mic))
        }
        Key::Clip => opens(CLIP, "Copiados", false, Page::Clip),
        Key::Off => {
            let text = m.off.as_ref().map_or("Desligar", |o| o.at.as_str());
            opens(OFF_GLYPH, text, m.off.is_some(), Page::Off)
        }
        Key::Edit => cell(EDIT, "Editar", false, Act::Open(Page::Edit), None),
    })
}

/// The name and how it is now, for a wide button.
fn words_of(m: &Model, k: Key) -> (&'static str, String) {
    let on = |on: Option<bool>| {
        if on == Some(true) {
            "Ligado"
        } else {
            "Desligado"
        }
    };
    let (name, how) = match k {
        Key::Wifi => ("Wi-Fi", on(m.wifi)),
        Key::Bluetooth => ("Bluetooth", on(m.bluetooth)),
        Key::Cast => ("TV sem fio", m.cast.on.as_deref().unwrap_or("Desconectada")),
        Key::Quiet => {
            let end = quiet_end(m).unwrap_or_else(|| on(Some(m.still())).into());
            return ("Não perturbe", end);
        }
        Key::Dark => ("Escuro", on(m.dark)),
        Key::Night if m.night == Some(true) => ("Luz noturna", "Ligada"),
        Key::Night => ("Luz noturna", "Desligada"),
        Key::Project => {
            let mode = m.project.and_then(|i| crate::project::MODES.get(i));
            ("Projetar", mode.copied().unwrap_or("Segunda tela"))
        }
        Key::Rate => {
            let hz = m.rate.unwrap_or_default();
            return ("Hz", format!("{hz} por segundo"));
        }
        Key::Record => match m.record.step {
            record::Step::Idle => ("Gravar tela", "Parado"),
            record::Step::Opening => ("Gravar tela", "Abrindo…"),
            record::Step::Saving => ("Gravar tela", "Salvando…"),
            record::Step::On(s) => return ("Parar", format!("Gravando {}", record::time(s))),
        },
        Key::ScreenOff => ("Apagar tela", "Agora"),
        Key::Power => {
            let mode = m.power.and_then(|i| crate::power::MODES.get(i));
            ("Energia", mode.copied().unwrap_or("Modo do PC"))
        }
        Key::Awake => match &m.awake.until {
            Some(t) => return ("Acordado", format!("Até {t}")),
            None => ("Acordado", on(Some(m.awake.on))),
        },
        Key::Mic if m.mic.is_some_and(|m| m.1) => ("Microfone", "Mudo"),
        Key::Mic => ("Microfone", "Ligado"),
        Key::Clip => ("Copiados", "O que você copiou"),
        Key::Off => match &m.off {
            Some(o) if o.sleep => return ("Suspender", format!("Às {}", o.at)),
            Some(o) => return ("Desligar", format!("Às {}", o.at)),
            None => ("Desligar", "Ou suspender"),
        },
        Key::Edit => ("Editar", "O painel"),
    };
    (name, how.into())
}

/// The buttons that this PC has, of a list of them.
pub fn cells_of(m: &Model, keys: &[Button]) -> Vec<(Button, Cell)> {
    let have = |b: &Button| Some((*b, cell_of(m, b.key)?));
    keys.iter().filter_map(have).collect()
}

/// The height of a block whose inside, under its name, is this tall.
pub fn block_h(inner: f32) -> f32 {
    2.0 * PAD + TITLE_H + GAP + inner
}

/// The two bars that stand are as tall as two lines of buttons.
pub const BARS_H: f32 = 2.0 * (CIRCLE + TAG_H) + CELL_GAP;

pub fn title(at: &Rect, u: f32, name: &'static str) -> Item {
    let r = Rect::new(
        at.x + (PAD + 4.0) * u,
        at.y + PAD * u,
        at.w - 2.0 * (PAD + 4.0) * u,
        TITLE_H * u,
    );
    Item::new(r, None, Look::Title(name))
}

/// The button at the right of the name of a block.
fn title_pill(at: &Rect, u: f32, text: String, act: Act) -> Item {
    // About 7 px a letter at 100%; what does not fit is cut by the drawing.
    let w = ((text.chars().count() as f32 * 7.0 + 26.0).clamp(64.0, 230.0) * u).round();
    let r = Rect::new(
        at.x + at.w - w - PAD * u,
        at.y + (PAD - 2.0) * u,
        w,
        30.0 * u,
    );
    Item::new(r, Some(act), Look::Pill(text))
}

/// Where each button goes, in pixels from the corner of what is under the name of the block, and
/// how tall they are together (at 100%). A line of only wide ones has no names under it.
pub fn places(wide: &[bool], w: f32, columns: usize, u: f32) -> (Vec<Rect>, f32) {
    let spots = shape::grid(wide.iter().copied(), columns);
    let lines = spots.iter().map(|s| s.0 + 1).max().unwrap_or(0);
    let tall = |line: usize| {
        let round = |(s, w): (&(usize, usize), &bool)| s.0 == line && !w;
        let named = spots.iter().zip(wide).any(round);
        CIRCLE + if named { TAG_H } else { 0.0 }
    };
    let mut tops = Vec::with_capacity(lines);
    let mut y = 0.0;
    for line in 0..lines {
        tops.push((y, tall(line)));
        y += tall(line) + CELL_GAP;
    }
    let w = w / columns as f32;
    let at = |(&(line, column), wide): (&(usize, usize), &bool)| {
        let size = if *wide { 2.0 } else { 1.0 };
        let (y, h) = tops[line];
        Rect::new(column as f32 * w, y * u, size * w, h * u)
    };
    let all = spots.iter().zip(wide).map(at).collect();
    (all, (y - CELL_GAP).max(0.0))
}

/// How many buttons a line of a block has.
pub fn columns(full: bool) -> usize {
    if full { 4 } else { 2 }
}

/// What is under the name of a block.
pub fn under(at: &Rect, u: f32) -> Rect {
    let top = (PAD + TITLE_H + GAP) * u;
    Rect::new(
        at.x + PAD * u,
        at.y + top,
        at.w - 2.0 * PAD * u,
        (at.h - top - PAD * u).max(0.0),
    )
}

/// One button in its place: round with its name under it, or wide with how it is beside it.
pub fn button(out: &mut Vec<Item>, m: &Model, r: Rect, u: f32, (b, c): (Button, Cell)) {
    let side = CIRCLE * u;
    let alt = c.page.map(Act::Open);
    // The arrow says that the name opens a page.
    let arrow = |name: String| {
        if c.page.is_some() {
            format!("{name} ›")
        } else {
            name
        }
    };
    let second = Some(alt.unwrap_or(c.act));
    let round = |x: f32| {
        let look = Look::Round {
            mark: c.mark.clone(),
            on: c.on,
        };
        let at = Rect::new(x.round(), r.y.round(), side, side);
        Item::new(at, Some(c.act), look).alt(alt)
    };
    if b.wide {
        let (name, sub) = words_of(m, b.key);
        let look = Look::Wide {
            name: arrow(name.into()),
            sub,
        };
        let gap = CELL_GAP * u;
        let x = (r.x + gap / 2.0).round();
        let at = Rect::new(x, r.y.round(), r.w - gap, side);
        out.push(Item::new(at, second, look).alt(alt));
        out.push(round(x));
    } else {
        out.push(round(r.x + (r.w - side) / 2.0));
        let at = Rect::new(r.x, r.y + side, r.w, TAG_H * u);
        out.push(Item::new(at, second, Look::Tag(arrow(c.text))).alt(alt));
    }
}

/// The buttons of a block, this many in a line.
fn buttons(
    out: &mut Vec<Item>,
    m: &Model,
    at: &Rect,
    u: f32,
    columns: usize,
    all: Vec<(Button, Cell)>,
) {
    let inside = under(at, u);
    let wide: Vec<bool> = all.iter().map(|(b, _)| b.wide).collect();
    let (spots, _) = places(&wide, inside.w, columns, u);
    for (one, r) in all.into_iter().zip(spots) {
        let r = Rect::new(inside.x + r.x, inside.y + r.y, r.w, r.h);
        button(out, m, r, u, one);
    }
}

/// A bar in the height of its block, with a button at the bottom.
fn pillar(
    out: &mut Vec<Item>,
    at: Rect,
    u: f32,
    bar: (f32, String, Act),
    foot: (char, Option<Act>),
) {
    let (level, label, act) = bar;
    out.push(Item::new(at, Some(act), Look::Pillar { level, label }));
    let side = 44.0 * u;
    let r = Rect::new(
        at.x + (at.w - side) / 2.0,
        at.y + at.h - side - 8.0 * u,
        side,
        side,
    );
    out.push(Item::new(r, foot.1, Look::Spot(foot.0)));
}

/// How many of the two bars this PC has.
pub fn bars(m: &Model) -> usize {
    m.volume.is_some() as usize + !m.screens.is_empty() as usize
}

/// The bars of the volume and of the brightness, side by side; gives back where each one is.
pub fn bars_block(out: &mut Vec<Item>, m: &Model, at: Rect, gap: f32, u: f32) -> Vec<Rect> {
    let w = if bars(m) == 2 {
        ((at.w - gap) / 2.0).floor()
    } else {
        at.w
    };
    let mut areas = Vec::with_capacity(2);
    let mut x = at.x;
    if let Some((level, muted)) = m.volume {
        let at = Rect::new(x, at.y, w, at.h);
        let label = if muted { "Mudo".into() } else { percent(level) };
        let glyph = if muted { VOLUME_OFF } else { VOLUME };
        let shown = if muted { 0.0 } else { level };
        let foot = (glyph, Some(Act::Mute));
        pillar(out, at, u, (shown, label, Act::Volume), foot);
        areas.push(at);
        x += w + gap;
    }
    if let Some(s) = m.screens.first() {
        let at = Rect::new(x, at.y, at.x + at.w - x, at.h);
        let more = (m.screens.len() > 1).then_some(Act::Open(Page::Bright));
        let bar = (s.level, percent(s.level), Act::Bright(0));
        pillar(out, at, u, bar, (SUN, more));
        areas.push(at);
    }
    areas
}

pub fn percent(level: f32) -> String {
    format!("{}%", (level * 100.0).round() as i32)
}

/// The bar of the app number `i` of the mix, with its mute at the left end.
pub fn sound_row(out: &mut Vec<Item>, r: Rect, i: usize, a: &AppSound) {
    out.push(Item::new(
        r,
        Some(Act::AppVolume(i)),
        Look::Sound {
            icon: a.icon.clone(),
            name: a.name.clone(),
            level: a.level,
            muted: a.muted,
        },
    ));
    let mute = Rect::new(r.x, r.y, r.h * 1.1, r.h);
    out.push(Item::new(mute, Some(Act::AppMute(i)), Look::Spot(' ')));
}

/// The main page: its blocks, everything in them, and how far each thing scrolls.
pub struct Main {
    pub areas: Vec<Rect>,
    pub items: Vec<Item>,
    /// Where the wheel is for the list of the notifications.
    pub notes: Rect,
    pub note_max: f32,
    pub max: f32,
}

pub fn main_page(m: &Model, inside: Rect, u: f32) -> Main {
    let gap = (GAP * u).round();
    let half = ((inside.w - gap) / 2.0).floor();
    let (x, w) = (inside.x, inside.w);
    let mut areas = Vec::new();
    let mut out = Vec::new();
    let mut y = inside.y;

    if let Some(o) = m.off.as_ref().filter(|o| o.soon) {
        let at = Rect::new(x, y, w, ((2.0 * PAD + TITLE_H + GAP + CELL_H) * u).round());
        out.push(title(
            &at,
            u,
            if o.sleep {
                "O PC vai suspender em 1 minuto"
            } else {
                "O PC vai desligar em 1 minuto"
            },
        ));
        let cw = (w - 2.0 * PAD * u - gap) / 2.0;
        let cy = at.y + (PAD + TITLE_H + GAP) * u;
        for (i, (text, act)) in [
            ("Cancelar", Act::OffCancel),
            ("Mais 30 minutos", Act::Off(o.sleep, 0)),
        ]
        .into_iter()
        .enumerate()
        {
            let r = Rect::new(x + PAD * u + i as f32 * (cw + gap), cy, cw, CELL_H * u);
            out.push(Item::new(r, Some(act), Look::Pill(text.into())));
        }
        y += at.h + gap;
        areas.push(at);
    }

    // The blocks, as the person arranged them.
    let mut blocks: Vec<(&Piece, Vec<(Button, Cell)>)> = m
        .shape
        .pieces
        .iter()
        .filter(|p| !p.hidden)
        .map(|p| (p, cells_of(m, &p.keys)))
        .filter(|(p, cells)| !p.block.has_keys() || !cells.is_empty())
        .collect();
    let here = |b: Block| b != Block::Bars || bars(m) > 0;
    let halves: Vec<_> = blocks
        .iter()
        .map(|(p, _)| (p.half, here(p.block)))
        .collect();
    let mut drives = !m.drives.is_empty();
    for Line { first, second, .. } in shape::lines(&halves) {
        // A pen drive: only while there is one.
        if drives && blocks[first].0.block == Block::Apps {
            areas.push(drives_block(&mut out, m, Rect::new(x, y, w, 0.0), u));
            y += areas.last().map_or(0.0, |a| a.h) + gap;
            drives = false;
        }
        // With nothing beside it, a block takes the whole line.
        let columns = columns(second.is_none());
        let room = (if second.is_none() { w } else { half }) - 2.0 * PAD * u;
        let tall = |i: usize| match blocks[i].0.block {
            Block::Bars => BARS_H,
            Block::Sound => sound_h(m.mix.apps.len()),
            _ => {
                let wide: Vec<bool> = blocks[i].1.iter().map(|(b, _)| b.wide).collect();
                places(&wide, room, columns, u).1
            }
        };
        let inner = second.map_or(0.0, tall).max(tall(first));
        let h = (block_h(inner) * u).round();
        let left = Rect::new(x, y, if second.is_none() { w } else { half }, h);
        let right = Rect::new(x + half + gap, y, w - half - gap, h);
        let mut low = h;
        for (i, at) in [(Some(first), left), (second, right)] {
            let Some(i) = i else { continue };
            let (piece, cells) = (blocks[i].0, std::mem::take(&mut blocks[i].1));
            match piece.block {
                Block::Bars => {
                    areas.extend(bars_block(&mut out, m, at, gap, u));
                    continue;
                }
                Block::Sound => sound_block(&mut out, m, &at, u, SOUNDS),
                Block::Apps => {
                    let at = apps_block(&mut out, m, at, u);
                    low = at.h;
                    areas.push(at);
                    continue;
                }
                b => {
                    out.push(title(&at, u, b.title()));
                    buttons(&mut out, m, &at, u, columns, cells);
                }
            }
            areas.push(at);
        }
        y += low + gap;
    }
    if drives {
        areas.push(drives_block(&mut out, m, Rect::new(x, y, w, 0.0), u));
        y += areas.last().map_or(0.0, |a| a.h) + gap;
    }

    // The notifications take what is left, and never less than a little.
    let least = if total(m) == 0 {
        NOTES_EMPTY
    } else {
        NOTES_MIN
    };
    let h = (inside.y + inside.h - y).max((least * u).round());
    let notes = Rect::new(x, y, w, h);
    let (more, note_max) = note_items(m, notes, u);
    out.extend(more);
    areas.push(notes);
    y += h;

    let max = (y - inside.y - inside.h).max(0.0);
    let up = m.slide.clamp(0.0, max).round();
    let lift = |r: Rect| Rect::new(r.x, r.y - up, r.w, r.h);
    for i in &mut out {
        i.rect = lift(i.rect);
        i.clip = Some(i.clip.map_or(inside, |c| lift(c).cut(&inside)));
    }
    Main {
        areas: areas.into_iter().map(|a| lift(a).cut(&inside)).collect(),
        items: out,
        notes: lift(notes).cut(&inside),
        note_max,
        max,
    }
}

/// What is inside the block of the sound, with this many apps.
fn sound_h(apps: usize) -> f32 {
    let lines = apps.clamp(1, SOUNDS) as f32;
    lines * SOUND_H + (lines - 1.0) * CELL_GAP
}

/// The sound of each app, up to this many of them.
pub fn sound_block(out: &mut Vec<Item>, m: &Model, at: &Rect, u: f32, most: usize) {
    out.push(title(at, u, Block::Sound.title()));
    // "Fones de ouvido (WH-1000XM4)": the first part is enough here.
    let place = m.mix.out.split(" (").next().unwrap_or_default();
    let place = if place.is_empty() { "Saída" } else { place };
    out.push(title_pill(at, u, place.into(), Act::Open(Page::Sound)));
    let room = under(at, u);
    let row = |i: usize| {
        let y = room.y + i as f32 * (SOUND_H + CELL_GAP) * u;
        Rect::new(room.x, y, room.w, SOUND_H * u)
    };
    for (i, a) in m.mix.apps.iter().take(most).enumerate() {
        sound_row(out, row(i), i, a);
    }
    if m.mix.apps.is_empty() {
        let text = "Nenhum app com som agora";
        out.push(Item::new(row(0), None, Look::Empty(text)));
    }
}

/// What can be pulled out of the PC; gives back the block, now with its height.
fn drives_block(out: &mut Vec<Item>, m: &Model, mut at: Rect, u: f32) -> Rect {
    let h = PAD + TITLE_H + 2.0 + m.drives.len() as f32 * ROW_H + PAD - 4.0;
    at.h = (h * u).round();
    out.push(title(&at, u, "Pendrive"));
    let top = at.y + (PAD + TITLE_H + 2.0) * u;
    for (i, d) in m.drives.iter().enumerate() {
        let r = Rect::new(
            at.x + (PAD - 4.0) * u,
            top + i as f32 * ROW_H * u,
            at.w - 2.0 * (PAD - 4.0) * u,
            ROW_H * u,
        );
        let letters: Vec<String> = d.letters.iter().map(|l| format!("{l}:")).collect();
        let sub = match d.how {
            How::Here => format!("{}  ·  {}", letters.join(" "), crate::drives::room(d.free)),
            How::Leaving => "Ejetando…".into(),
            How::Busy => "Não deu: algum programa está usando".into(),
            How::Safe => "Pode tirar do PC".into(),
        };
        let look = Look::Line {
            glyph: if d.how == How::Safe { CHECK } else { DRIVE },
            name: d.name.clone(),
            sub,
        };
        let there = matches!(d.how, How::Here | How::Busy);
        out.push(Item::new(r, there.then_some(Act::Drive(i)), look));
        if there {
            let (w, h) = (84.0 * u, 30.0 * u);
            let r = Rect::new(
                r.x + r.w - w - 4.0 * u,
                (r.y + (r.h - h) / 2.0).round(),
                w,
                h,
            );
            let look = Look::Pill("Ejetar".into());
            out.push(Item::new(r, Some(Act::DriveOut(i)), look));
        }
    }
    at
}

/// The apps that the person lets in the block, with the number of each one.
fn shown_apps(m: &Model) -> Vec<(usize, &App)> {
    let all = m.apps.iter().enumerate();
    all.filter(|(_, a)| m.prefs.shown(&a.exe)).collect()
}

/// One app in the background, the number `n` of those that are shown in `at`.
fn app_icon(m: &Model, at: &Rect, n: usize, (i, a): (usize, &App), u: f32) -> Item {
    let w = at.w / APPS_IN_ROW as f32;
    let r = Rect::new(
        at.x + (n % APPS_IN_ROW) as f32 * w,
        at.y + (n / APPS_IN_ROW) as f32 * (APP_H + CELL_GAP) * u,
        w,
        APP_H * u,
    );
    let look = Look::AppIcon {
        icon: a.icon.clone(),
        name: a.name.clone(),
        open: m.sel == Some(i),
    };
    Item::new(r, Some(Act::App(i)), look).alt(Some(Act::AppMenu(i)))
}

/// Only the first line of them, or what is said when there is none.
pub fn apps_line(out: &mut Vec<Item>, m: &Model, at: Rect, u: f32) {
    let shown = shown_apps(m);
    for (n, one) in shown.iter().take(APPS_IN_ROW).enumerate() {
        out.push(app_icon(m, &at, n, *one, u));
    }
    if shown.is_empty() {
        out.push(Item::new(at, None, Look::Empty(NO_APPS)));
    }
}

const NO_APPS: &str = "Nenhum app ao fundo agora";

/// The apps in the background; gives back the block, now with its height.
fn apps_block(out: &mut Vec<Item>, m: &Model, mut at: Rect, u: f32) -> Rect {
    let shown = shown_apps(m);
    out.push(title(&at, u, Block::Apps.title()));
    let x = at.x + PAD * u;
    let w = at.w - 2.0 * PAD * u;
    let mut y = at.y + (PAD + TITLE_H + GAP) * u;
    // With none open, what is left to see there is which ones open by themselves.
    let (text, page) = if m.apps.is_empty() {
        ("Abrem com o Windows", Page::Startup)
    } else {
        ("Todos", Page::Apps)
    };
    out.push(title_pill(&at, u, text.into(), Act::Open(page)));
    if shown.is_empty() {
        let r = Rect::new(x, y, w, 28.0 * u);
        out.push(Item::new(r, None, Look::Empty(NO_APPS)));
        y += r.h;
    }
    let icons = Rect::new(x, y, w, 0.0);
    for (n, one) in shown.iter().enumerate() {
        out.push(app_icon(m, &icons, n, *one, u));
    }
    let rows = shown.len().div_ceil(APPS_IN_ROW) as f32;
    if rows > 0.0 {
        y += (rows * APP_H + (rows - 1.0) * CELL_GAP) * u;
    }
    if let Some(a) = m.sel.and_then(|i| m.apps.get(i)) {
        let choices = menu_of(m, a);
        let lines = choices.len().div_ceil(2) as f32;
        let (pad, gap) = (7.0 * u, 5.0 * u);
        y += GAP * u;
        let h = 2.0 * pad + lines * CELL_H * u + (lines - 1.0) * gap;
        out.push(Item::new(Rect::new(x, y, w, h), None, Look::Tray));
        let cw = (w - 2.0 * pad - gap) / 2.0;
        for (n, (text, act, danger)) in choices.into_iter().enumerate() {
            let r = Rect::new(
                x + pad + (n % 2) as f32 * (cw + gap),
                y + pad + (n / 2) as f32 * (CELL_H * u + gap),
                cw,
                CELL_H * u,
            );
            out.push(Item::new(r, Some(act), Look::Cell { text, danger }));
        }
        y += h;
    }
    at.h = (y + PAD * u - at.y).round();
    at
}

/// What can be done to an app in the background: text, act, and whether it is in red.
pub fn menu_of(m: &Model, a: &App) -> Vec<(String, Act, bool)> {
    let again = |act: Act, text: &str| {
        if m.sure == Some(act) {
            "Toque de novo".to_string()
        } else {
            text.to_string()
        }
    };
    let mut c = vec![(format!("Abrir {}", a.name), Act::AppOpen, false)];
    if m.native {
        c.push(("Menu do app".into(), Act::AppNative, false));
    }
    if let Some(i) = m.sound_of(a) {
        let text = if m.mix.apps[i].muted {
            "Tirar do mudo"
        } else {
            "Silenciar"
        };
        c.push((text.into(), Act::AppQuiet, false));
    }
    c.push(("Local do arquivo".into(), Act::AppPlace, false));
    c.push((again(Act::AppRestart, "Reiniciar"), Act::AppRestart, false));
    let text = if m.prefs.shown(&a.exe) {
        "Esconder daqui"
    } else {
        "Mostrar no painel"
    };
    c.push((text.into(), Act::AppHide, false));
    c.push((again(Act::AppClose, "Fechar o app"), Act::AppClose, true));
    c
}

/// The item under the point, from the last one (what is on top) to the first.
pub fn hit(items: &[Item], x: f32, y: f32) -> Option<usize> {
    items.iter().rposition(|i| {
        i.act.is_some() && i.rect.contains(x, y) && i.clip.is_none_or(|c| c.contains(x, y))
    })
}

fn total(m: &Model) -> usize {
    m.notes.iter().map(|g| g.notes.len()).sum()
}

const BLOCK_GAP: f32 = 8.0;
const CROSS: f32 = 28.0;
const NOTE_TITLE_ONLY_H: f32 = 12.0 + 20.0;
const GROUP_H: f32 = 30.0;
/// The line that asks for how long an app stays quiet.
const HUSH_H: f32 = 40.0;

/// The notifications of which app are under the point.
pub fn over(items: &[Item], x: f32, y: f32) -> Option<usize> {
    items
        .iter()
        .filter(|i| matches!(i.look, Look::Block(_)))
        .position(|i| i.rect.contains(x, y) && i.clip.is_none_or(|c| c.contains(x, y)))
}

/// What is said of an app in that line, and its buttons.
fn hush_line(m: &Model, g: usize) -> (String, Vec<(String, Act)>) {
    match m.quiet.app(&m.notes[g].aumid) {
        Some(a) => (
            format!("Silenciado {}", a.until.words()),
            vec![("Desfazer".into(), Act::Unhush(g))],
        ),
        None => (
            "Silenciar".into(),
            (0..HUSH.len())
                .map(|i| (HUSH[i].0.into(), Act::HushFor(g, i)))
                .collect(),
        ),
    }
}

/// The items of the notifications, inside the area `at` of the panel, scrolled by `m.scroll`.
/// Also how far it can be scrolled.
pub fn note_items(m: &Model, at: Rect, u: f32) -> (Vec<Item>, f32) {
    let mut out = vec![title(&at, u, "Notificações")];
    let (pad, head) = (PAD * u, (PAD + TITLE_H + GAP) * u);
    if total(m) > 0 {
        out.push(title_pill(&at, u, "Limpar tudo".into(), Act::ClearAll));
    }
    let list = Rect::new(
        at.x + pad,
        at.y + head,
        at.w - 2.0 * pad,
        (at.h - head - pad).max(0.0),
    );
    if total(m) == 0 {
        let mut none = Item::new(list, None, Look::Empty("Nada novo por aqui"));
        none.clip = Some(list);
        out.push(none);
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
        let asks = m.shower != Shower::Nobody && m.hush.as_ref() == Some(&group.aumid);
        if asks {
            y += HUSH_H * u;
        }
        for (n, note) in group.notes.iter().enumerate() {
            let h = (NOTE_TITLE_ONLY_H + 17.0 * lines_of(&text_of(m, note), room / u)) * u;
            rows.push((g, n, y, h));
            y += h;
        }
        y += 4.0 * u;
        layout.push((g, start, y - start, rows, asks));
        y += BLOCK_GAP * u;
    }
    let content = (y - BLOCK_GAP * u).max(0.0);
    let max = (content - list.h).max(0.0);
    let top = list.y - m.scroll.clamp(0.0, max);
    let mut add = |rect: Rect, act: Option<Act>, look: Look| {
        let mut item = Item::new(rect, act, look);
        item.clip = Some(list);
        out.push(item);
    };
    for (g, start, height, rows, asks) in layout {
        let group = &m.notes[g];
        let block = Rect::new(list.x, top + start, list.w, height);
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
            Rect::new(
                block.x + block.w - CROSS * u - 6.0 * u,
                block.y + 4.0 * u,
                CROSS * u,
                CROSS * u,
            ),
            Some(Act::ClearGroup(g)),
            Look::Cross,
        );
        // The arrow comes with the mouse; who is quiet says it all the time.
        let quiet = m.quiet.app(&group.aumid).is_some();
        if m.shower != Shower::Nobody && (quiet || asks || m.over == Some(g)) {
            let look = match (quiet, asks) {
                (true, false) => BELL_OFF,
                (_, true) => UP,
                _ => DOWN,
            };
            let r = Rect::new(
                block.x + block.w - (56.0 + CROSS) * u,
                block.y + 4.0 * u,
                CROSS * u,
                CROSS * u,
            );
            add(r, Some(Act::Hush(g)), Look::Tiny(look));
        }
        if asks {
            let (text, buttons) = hush_line(m, g);
            let (w, gap) = (76.0 * u, 6.0 * u);
            let y = block.y + (GROUP_H + 8.0) * u;
            let mut x = block.x + block.w - 10.0 * u - buttons.len() as f32 * (w + gap) + gap;
            let left = block.x + 10.0 * u;
            add(
                Rect::new(left, y, x - left - gap, 30.0 * u),
                None,
                Look::Note(text),
            );
            for (text, act) in buttons {
                add(Rect::new(x, y, w, 30.0 * u), Some(act), Look::Pill(text));
                x += w + gap;
            }
        }
        for (g, n, ry, rh) in rows {
            let note = &group.notes[n];
            let row = Rect::new(block.x + 10.0 * u, top + ry, block.w - 20.0 * u, rh);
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
                Rect::new(
                    row.x + row.w - CROSS * u + 4.0 * u,
                    row.y + 4.0 * u,
                    CROSS * u,
                    CROSS * u,
                ),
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

    /// The free part of the owner's monitor at 125%, and of a notebook at 150%.
    fn inside(h: f32) -> Rect {
        Rect::new(20.0, 20.0, 424.0, h)
    }

    fn screen(name: &str) -> Screen {
        Screen {
            kind: Kind::Internal,
            name: name.into(),
            level: 0.5,
        }
    }

    fn app(name: &str) -> App {
        App {
            exe: format!("{name}.exe"),
            path: format!(r"C:\{name}\{name}.exe"),
            name: name.into(),
            icon: None,
            pids: vec![],
            weight: 0,
        }
    }

    fn sound(name: &str) -> AppSound {
        AppSound {
            key: format!(r"c:\{name}\{name}.exe"),
            name: name.into(),
            icon: None,
            level: 0.5,
            muted: false,
            playing: true,
            pids: vec![1],
            to: None,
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

    fn full() -> Model {
        let mut m = Model::new();
        m.volume = Some((0.4, false));
        m.mic = Some((0.8, false));
        m.screens = vec![screen("A"), screen("B")];
        m.wifi = Some(true);
        m.bluetooth = Some(true);
        m.dark = Some(true);
        m.night = Some(false);
        m.rate = Some(144);
        m.mix.apps = (0..5).map(|i| sound(&format!("som{i}"))).collect();
        m.apps = (0..8).map(|i| app(&format!("app{i}"))).collect();
        m.notes = vec![group("A", 2), group("B", 3)];
        m
    }

    #[test]
    fn the_button_acts_and_its_name_opens_the_page() {
        let m = full();
        let p = main_page(&m, inside(1074.0), 1.0);
        let round = p.items.iter().find(|i| i.act == Some(Act::Mic)).unwrap();
        let r = round.rect;
        let at = |y: f32| p.items[hit(&p.items, r.x + r.w / 2.0, y).unwrap()].act;
        assert_eq!(at(r.y + r.h / 2.0), Some(Act::Mic));
        assert_eq!(at(r.y + r.h + 8.0), Some(Act::Open(Page::Mic)));
        assert_eq!(round.alt, Some(Act::Open(Page::Mic)));
    }

    #[test]
    fn brightness_opens_a_page_only_with_more_than_one_screen() {
        let mut m = full();
        let opens = |m: &Model| {
            let p = main_page(m, inside(1074.0), 1.0);
            p.items
                .iter()
                .any(|i| i.act == Some(Act::Open(Page::Bright)))
        };
        assert!(opens(&m));
        m.screens.pop();
        assert!(!opens(&m));
    }

    #[test]
    fn no_bar_for_what_the_pc_does_not_have() {
        let p = main_page(&Model::new(), inside(1074.0), 1.0);
        assert!(
            !p.items
                .iter()
                .any(|i| matches!(i.look, Look::Pillar { .. }))
        );
        // What connects takes the place of the bars.
        assert_eq!(p.areas[0].w, 424.0);
    }

    #[test]
    fn the_blocks_do_not_touch_and_stay_inside() {
        let m = full();
        for (u, h) in [(1.0, 1074.0), (1.25, 1342.0), (1.5, 900.0), (1.0, 600.0)] {
            let all = Rect::new(20.0, 20.0, 424.0 * u, h);
            for slide in [0.0, 200.0, 9000.0] {
                let mut m = m.clone();
                m.slide = slide;
                let p = main_page(&m, all, u);
                for (i, a) in p.areas.iter().enumerate() {
                    assert!(a.h == 0.0 || (a.y >= all.y && a.y + a.h <= all.y + all.h + 0.5));
                    assert!(a.x >= all.x && a.x + a.w <= all.x + all.w + 0.5);
                    for b in &p.areas[i + 1..] {
                        let both = a.cut(b);
                        assert!(both.w == 0.0 || both.h == 0.0, "{a:?} {b:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn a_short_screen_scrolls_to_the_end_of_the_notifications() {
        let mut m = full();
        let tall = main_page(&m, inside(2000.0), 1.0);
        assert_eq!(tall.max, 0.0);
        let short = main_page(&m, inside(600.0), 1.0);
        assert!(short.max > 0.0);
        m.slide = short.max;
        let end = main_page(&m, inside(600.0), 1.0);
        assert!((end.notes.y + end.notes.h - 620.0).abs() < 1.0);
        assert!(end.notes.h >= NOTES_MIN - 1.0);
    }

    #[test]
    fn what_scrolled_away_cannot_be_touched() {
        let mut m = full();
        m.slide = 300.0;
        let p = main_page(&m, inside(600.0), 1.0);
        for i in &p.items {
            let c = i.clip.unwrap();
            if c.w > 0.0 && c.h > 0.0 {
                assert!(c.y >= 20.0 && c.y + c.h <= 620.5);
            } else {
                // Out of the panel as a whole: not even its own middle answers.
                let (x, y) = (i.rect.x + i.rect.w / 2.0, i.rect.y + i.rect.h / 2.0);
                assert!(!c.contains(x, y));
            }
        }
        assert_eq!(hit(&p.items, 100.0, 10.0), None);
    }

    #[test]
    fn the_menu_of_an_app_opens_under_the_icons_and_asks_twice() {
        let mut m = full();
        m.mix.apps.push(sound("app1"));
        m.sel = Some(1);
        let p = main_page(&m, inside(1074.0), 1.0);
        let has = |p: &Main, act: Act| p.items.iter().any(|i| i.act == Some(act));
        assert!(has(&p, Act::AppClose) && has(&p, Act::AppRestart) && has(&p, Act::AppQuiet));
        m.sure = Some(Act::AppClose);
        let p = main_page(&m, inside(1074.0), 1.0);
        let twice = p
            .items
            .iter()
            .filter(|i| matches!(&i.look, Look::Cell { text, .. } if text == "Toque de novo"));
        assert_eq!(twice.count(), 1);
        // An app with no sound has nothing to silence.
        m.sel = Some(2);
        assert!(!has(&main_page(&m, inside(1074.0), 1.0), Act::AppQuiet));
    }

    #[test]
    fn a_pen_drive_has_its_block_only_while_it_is_there() {
        let mut m = full();
        let before = main_page(&m, inside(1074.0), 1.0).areas.len();
        let drive = |how: How| Drive {
            disk: 1,
            letters: vec!['E', 'F'],
            name: "FOTOS".into(),
            free: 0,
            how,
        };
        let acts = |m: &Model| {
            let p = main_page(m, inside(1074.0), 1.0);
            let has = |a: Act| p.items.iter().any(|i| i.act == Some(a));
            (p.areas.len(), has(Act::Drive(0)), has(Act::DriveOut(0)))
        };
        m.drives = vec![drive(How::Here)];
        assert_eq!(acts(&m), (before + 1, true, true));
        // While it leaves, and once it left, there is nothing to ask of it.
        for how in [How::Leaving, How::Safe] {
            m.drives = vec![drive(how)];
            assert_eq!(acts(&m), (before + 1, false, false));
        }
        m.drives = vec![drive(How::Busy)];
        assert_eq!(acts(&m), (before + 1, true, true));
        // The button wins over the line that it is on.
        let p = main_page(&m, inside(1074.0), 1.0);
        let out = p.items.iter().find(|i| i.act == Some(Act::DriveOut(0)));
        let r = out.unwrap().rect;
        let at = hit(&p.items, r.x + 5.0, r.y + 5.0).unwrap();
        assert_eq!(p.items[at].act, Some(Act::DriveOut(0)));
    }

    #[test]
    fn the_last_minute_is_said_on_top_with_a_way_out() {
        let mut m = full();
        let before = main_page(&m, inside(1074.0), 1.0).areas.len();
        m.off = Some(Off {
            sleep: false,
            at: "14:30".into(),
            time: std::time::SystemTime::now(),
            soon: true,
        });
        let p = main_page(&m, inside(1074.0), 1.0);
        assert_eq!(p.areas.len(), before + 1);
        let cancel = p.items.iter().find(|i| i.act == Some(Act::OffCancel));
        assert!(cancel.unwrap().rect.y < 120.0);
    }

    #[test]
    fn while_the_screen_is_seen_no_text_and_no_sender_is_shown() {
        let mut m = Model::new();
        m.notes = vec![group("Chat", 2)];
        m.hide = true;
        let (items, _) = note_items(&m, Rect::new(0.0, 0.0, 412.0, 400.0), 1.0);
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
        let at = Rect::new(0.0, 0.0, 412.0, 400.0);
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

    fn acts(items: &[Item]) -> Vec<Act> {
        items.iter().filter_map(|i| i.act).collect()
    }

    #[test]
    fn the_arrow_comes_with_the_mouse_and_opens_the_line_of_silence() {
        let at = Rect::new(0.0, 0.0, 412.0, 700.0);
        let mut m = Model::new();
        m.notes = vec![group("A", 2), group("B", 1)];
        m.shower = Shower::Kraken;
        let (items, _) = note_items(&m, at, 1.0);
        assert!(!acts(&items).iter().any(|a| matches!(a, Act::Hush(_))));
        // The mouse over the second app.
        let b = items.iter().filter(|i| matches!(i.look, Look::Block(_)));
        let b = b.clone().nth(1).unwrap().rect;
        m.over = over(&items, b.x + 30.0, b.y + 50.0);
        assert_eq!(m.over, Some(1));
        let (items, _) = note_items(&m, at, 1.0);
        assert!(acts(&items).contains(&Act::Hush(1)) && !acts(&items).contains(&Act::Hush(0)));
        // Open, each of its buttons answers where it is drawn, and over no message.
        m.hush = Some("B".into());
        let (items, _) = note_items(&m, at, 1.0);
        for i in 0..HUSH.len() {
            let act = Some(Act::HushFor(1, i));
            let r = items.iter().find(|i| i.act == act).unwrap().rect;
            let hit = hit(&items, r.x + r.w / 2.0, r.y + r.h / 2.0).unwrap();
            assert_eq!(items[hit].act, act);
            let under = items.iter().any(|i| {
                matches!(i.look, Look::Message { .. }) && i.rect.cut(&r).h * i.rect.cut(&r).w > 0.0
            });
            assert!(!under);
        }
    }

    #[test]
    fn a_quiet_app_says_it_without_the_mouse_and_can_come_back() {
        let at = Rect::new(0.0, 0.0, 412.0, 700.0);
        let mut m = Model::new();
        m.notes = vec![group("A", 1)];
        m.shower = Shower::Kraken;
        m.quiet.apps = vec![kraken_core::quiet::App {
            id: "A".into(),
            name: "A".into(),
            until: Until::Always,
        }];
        let (items, _) = note_items(&m, at, 1.0);
        assert!(items.iter().any(|i| i.look == Look::Tiny(BELL_OFF)));
        m.hush = Some("A".into());
        let (items, _) = note_items(&m, at, 1.0);
        let has = acts(&items);
        assert!(has.contains(&Act::Unhush(0)) && !has.contains(&Act::HushFor(0, 0)));
    }

    #[test]
    fn with_the_island_off_nothing_offers_silence() {
        let mut m = full();
        (m.over, m.hush) = (Some(0), Some("A".into()));
        let has = |m: &Model| {
            let all = acts(&main_page(m, inside(1400.0), 1.0).items);
            all.iter()
                .any(|a| matches!(a, Act::Hush(_) | Act::HushFor(..) | Act::Quiet))
        };
        assert!(!has(&m));
        m.shower = Shower::Kraken;
        assert!(has(&m));
    }

    #[test]
    fn what_is_cut_by_the_list_cannot_be_touched() {
        let mut m = Model::new();
        m.notes = vec![group("A", 6)];
        let (items, _) = note_items(&m, Rect::new(0.0, 0.0, 412.0, 300.0), 1.0);
        let all = hit(&items, 380.0, 280.0).map(|i| items[i].act);
        assert!(all.is_none_or(|a| a != Some(Act::Remove(0, 5))));
    }
}
