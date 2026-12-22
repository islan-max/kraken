//! Every choice of the user, in one file (`config.json`) shared by the tentacles and the
//! settings panel. Whatever is missing or unknown in the file falls back to the default.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

/// Name of the message (RegisterWindowMessage) that says the file has changed.
pub const CHANGED: &str = "KrakenConfigMudou";

/// Colour as RGB; "#RRGGBB" in the file.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Rgb(pub u8, pub u8, pub u8);

impl Rgb {
    pub fn parse(s: &str) -> Option<Self> {
        let s = s.trim().trim_start_matches('#');
        if s.len() != 6 {
            return None;
        }
        let n = u32::from_str_radix(s, 16).ok()?;
        Some(Rgb((n >> 16) as u8, (n >> 8) as u8, n as u8))
    }

    /// The order the pixels use.
    pub fn bgr(self) -> [u8; 3] {
        [self.2, self.1, self.0]
    }
}

impl std::fmt::Display for Rgb {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "#{:02X}{:02X}{:02X}", self.0, self.1, self.2)
    }
}

impl From<Rgb> for String {
    fn from(c: Rgb) -> String {
        c.to_string()
    }
}

impl TryFrom<String> for Rgb {
    type Error = String;
    fn try_from(s: String) -> Result<Self, String> {
        Rgb::parse(&s).ok_or_else(|| format!("cor inválida: {s}"))
    }
}

/// Colour of a mark: the one of the theme, the Windows accent or one of the user's.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub enum Tint {
    Theme,
    Accent,
    Own(Rgb),
}

impl From<Tint> for String {
    fn from(t: Tint) -> String {
        match t {
            Tint::Theme => "tema".into(),
            Tint::Accent => "windows".into(),
            Tint::Own(c) => c.to_string(),
        }
    }
}

impl TryFrom<String> for Tint {
    type Error = String;
    fn try_from(s: String) -> Result<Self, String> {
        match s.as_str() {
            "tema" => Ok(Tint::Theme),
            "windows" => Ok(Tint::Accent),
            _ => Rgb::try_from(s).map(Tint::Own),
        }
    }
}

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub start_with_windows: bool,
    pub look: Look,
    pub alerts: Alerts,
    pub keys: Keys,
    pub power: Power,
    pub dock: Dock,
    pub launchpad: Launchpad,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            start_with_windows: true,
            look: Look::default(),
            alerts: Alerts::default(),
            keys: Keys::default(),
            power: Power::default(),
            dock: Dock::default(),
            launchpad: Launchpad::default(),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Debug, Default, Serialize, Deserialize)]
pub enum Theme {
    #[default]
    Windows,
    Light,
    Dark,
}

#[derive(Clone, Copy, PartialEq, Debug, Default, Serialize, Deserialize)]
pub enum Motion {
    #[default]
    Soft,
    Fast,
    Off,
}

#[derive(Clone, Copy, PartialEq, Debug, Default, Serialize, Deserialize)]
pub enum Side {
    #[default]
    Right,
    Left,
}

#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Look {
    pub theme: Theme,
    pub motion: Motion,
    /// Where the menu and the window buttons of the settings panel are.
    pub panel_side: Side,
}

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Alerts {
    pub message: Rgb,
    pub action: Rgb,
    pub error: Rgb,
    pub progress: Rgb,
    /// The icon hops once when its app wants attention.
    pub hop: bool,
    /// Executables that never call for attention.
    pub muted: Vec<String>,
}

impl Default for Alerts {
    fn default() -> Self {
        Alerts {
            message: Rgb(64, 165, 255),
            action: Rgb(255, 184, 36),
            error: Rgb(255, 72, 72),
            progress: Rgb(76, 214, 112),
            hop: true,
            muted: Vec::new(),
        }
    }
}

/// A key with the modifiers held with it.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Shortcut {
    pub win: bool,
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    /// Windows virtual key code.
    pub key: u32,
}

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Keys {
    pub panel: Option<Shortcut>,
    pub show_dock: Option<Shortcut>,
    /// The power screen (sleep, hibernate, restart, shut down).
    pub power: Option<Shortcut>,
    /// Win + 1 to 9 open the apps of the dock.
    pub numbers: bool,
}

impl Default for Keys {
    fn default() -> Self {
        Keys {
            panel: Some(Shortcut {
                win: true,
                shift: true,
                key: b'I' as u32,
                ..Default::default()
            }),
            show_dock: None,
            power: Some(Shortcut {
                win: true,
                key: b'S' as u32,
                ..Default::default()
            }),
            numbers: true,
        }
    }
}

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Power {
    /// Live blur behind the dock and its menus.
    pub blur: bool,
    /// On battery: no blur and only short animations.
    pub save_on_battery: bool,
}

impl Default for Power {
    fn default() -> Self {
        Power {
            blur: true,
            save_on_battery: false,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Debug, Default, Serialize, Deserialize)]
pub enum Hide {
    /// Only when a window touches it.
    #[default]
    Smart,
    Always,
    Never,
}

#[derive(Clone, Copy, PartialEq, Debug, Default, Serialize, Deserialize)]
pub enum Screens {
    #[default]
    All,
    Primary,
    /// All but the ones in `screens_off`.
    Chosen,
}

#[derive(Clone, Copy, PartialEq, Debug, Default, Serialize, Deserialize)]
pub enum Size {
    Small,
    #[default]
    Medium,
    Large,
}

/// Sizes are in pixels of a 100% screen.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Dock {
    /// Height of the dock itself.
    pub height: f32,
    pub icon: f32,
    pub spacing: f32,
    /// Distance to the edge of the screen.
    pub bottom: f32,
    pub radius: f32,
    /// How see-through the glass is, 0–100.
    pub clear: f32,

    /// How much the icon under the mouse grows, and how many neighbours grow with it.
    pub zoom: f32,
    pub reach: f32,
    /// Height of the hop.
    pub hop: f32,
    /// The icon hops when its app opens.
    pub hop_on_open: bool,
    /// Milliseconds at the edge before it shows, and away from it before it hides.
    pub show_delay: f32,
    pub hide_delay: f32,

    /// Marks under the icons.
    pub dots: bool,
    pub dot: f32,
    /// Distance from the icon to the mark.
    pub dot_gap: f32,
    /// The app in front gets a dash instead of a dot.
    pub dash: bool,
    /// None is the usual: the theme for the open apps, the accent for the one in front.
    pub dot_color: Option<Tint>,
    pub front_color: Option<Tint>,

    pub hide: Hide,
    pub screens: Screens,
    /// Monitors (by their permanent id) without a dock.
    pub screens_off: Vec<String>,
    /// The hidden dock comes up to show the app that just opened.
    pub peek: bool,
    pub minimize_on_click: bool,
    pub wheel_volume: bool,

    /// Executables that never show up on the dock.
    pub hidden: Vec<String>,
    pub previews: bool,
    pub preview_size: Size,
}

impl Default for Dock {
    fn default() -> Self {
        Dock {
            height: 77.0,
            icon: 48.0,
            spacing: 13.0,
            bottom: 4.0,
            radius: 24.0,
            clear: 70.0,
            zoom: 16.0,
            reach: 3.5,
            hop: 13.0,
            hop_on_open: true,
            show_delay: 200.0,
            hide_delay: 220.0,
            dots: true,
            dot: 5.0,
            dot_gap: 10.0,
            dash: true,
            dot_color: None,
            front_color: None,
            hide: Hide::Smart,
            screens: Screens::All,
            screens_off: Vec::new(),
            peek: true,
            minimize_on_click: true,
            wheel_volume: true,
            hidden: Vec::new(),
            previews: true,
            preview_size: Size::Medium,
        }
    }
}

impl Dock {
    pub const ICON: (f32, f32) = (24.0, 80.0);
    pub const HEIGHT: (f32, f32) = (42.0, 130.0);
    /// The least the dock is taller than its icons: room for the marks.
    pub const FREE: f32 = 18.0;

    /// Keeps what a hand-written file may have broken within what the dock can draw.
    pub fn fix(&mut self) {
        let keep = |v: &mut f32, lo: f32, hi: f32| {
            *v = if v.is_finite() { v.clamp(lo, hi) } else { lo };
        };
        keep(&mut self.icon, Self::ICON.0, Self::ICON.1);
        keep(
            &mut self.height,
            self.icon + Self::FREE,
            Self::HEIGHT.1.max(self.icon + Self::FREE),
        );
        keep(&mut self.spacing, 2.0, 40.0);
        keep(&mut self.bottom, 0.0, 40.0);
        keep(&mut self.radius, 0.0, 65.0);
        keep(&mut self.clear, 0.0, 100.0);
        keep(&mut self.zoom, 0.0, 48.0);
        keep(&mut self.reach, 1.0, 6.0);
        keep(&mut self.hop, 0.0, 30.0);
        keep(&mut self.show_delay, 0.0, 2000.0);
        keep(&mut self.hide_delay, 0.0, 2000.0);
        keep(&mut self.dot, 2.0, 10.0);
        keep(&mut self.dot_gap, 4.0, 20.0);
    }
}

/// When the name of an app is written under its icon in the Launchpad.
#[derive(Clone, Copy, PartialEq, Debug, Default, Serialize, Deserialize)]
pub enum Names {
    #[default]
    Focus,
    Always,
    Never,
}

/// What holding the left button on an app does.
#[derive(Clone, Copy, PartialEq, Debug, Default, Serialize, Deserialize)]
pub enum Hold {
    /// The apps shake and can be moved or hidden, like on the iPhone.
    #[default]
    Edit,
    Menu,
    Nothing,
}

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Launchpad {
    /// Size of the icons as a percentage of what fits the monitor.
    pub icon: f32,
    /// 0 is what fits the monitor.
    pub columns: u32,
    pub rows: u32,
    pub names: Names,
    /// Folders are off until the user wants them.
    pub folders: bool,
    pub animation: bool,
    pub arrows: bool,
    /// How dark the veil over the blurred screen is, in percent.
    pub veil: f32,
    pub hold: Hold,
    pub close_on_open: bool,
}

impl Default for Launchpad {
    fn default() -> Self {
        Launchpad {
            icon: 134.0,
            columns: 0,
            rows: 0,
            names: Names::Focus,
            folders: false,
            animation: true,
            arrows: true,
            veil: 22.0,
            hold: Hold::Edit,
            close_on_open: true,
        }
    }
}

impl Launchpad {
    pub const ICON: (f32, f32) = (50.0, 150.0);
    pub const COLUMNS: u32 = 12;
    pub const ROWS: u32 = 8;

    pub fn fix(&mut self) {
        self.icon = if self.icon.is_finite() {
            self.icon.clamp(Self::ICON.0, Self::ICON.1)
        } else {
            100.0
        };
        self.veil = if self.veil.is_finite() {
            self.veil.clamp(0.0, 70.0)
        } else {
            12.0
        };
        self.columns = self.columns.min(Self::COLUMNS);
        self.rows = self.rows.min(Self::ROWS);
    }
}

pub fn file() -> PathBuf {
    crate::log::data_dir().join("config.json")
}

impl Config {
    pub fn load() -> Self {
        let text = std::fs::read_to_string(file()).unwrap_or_default();
        if text.trim().is_empty() {
            return Config::default();
        }
        Config::parse(&text).unwrap_or_else(|e| {
            crate::error!("config.json com erro, usando o padrão: {e}");
            Config::default()
        })
    }

    pub fn parse(text: &str) -> Result<Self, serde_json::Error> {
        let mut c: Config = serde_json::from_str(text.trim_start_matches('\u{feff}'))?;
        c.dock.fix();
        c.launchpad.fix();
        Ok(c)
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).unwrap_or_default()
    }

    /// Writes aside and swaps, so nobody ever reads half a file.
    pub fn save(&self) -> std::io::Result<()> {
        let part = file().with_extension("json.novo");
        std::fs::write(&part, self.to_json())?;
        std::fs::rename(part, file())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn survives_the_round_trip() {
        let mut c = Config::default();
        c.alerts.message = Rgb(1, 2, 255);
        c.dock.front_color = Some(Tint::Own(Rgb(9, 8, 7)));
        c.dock.dot_color = Some(Tint::Accent);
        c.keys.panel = None;
        assert_eq!(Config::parse(&c.to_json()).unwrap(), c);
        assert!(c.to_json().contains("#0102FF"));
    }

    #[test]
    fn old_or_broken_files_still_work() {
        assert_eq!(Config::parse("{}").unwrap(), Config::default());
        let c = Config::parse(r#"{"dock":{"icon":500,"height":1},"outro":1}"#).unwrap();
        assert_eq!((c.dock.icon, c.dock.height), (80.0, 98.0));
        // Files from before the theme and the accent could be chosen.
        let c = Config::parse(r##"{"dock":{"dot_color":null,"front_color":"#010203"}}"##).unwrap();
        assert_eq!(c.dock.dot_color, None);
        assert_eq!(c.dock.front_color, Some(Tint::Own(Rgb(1, 2, 3))));
        assert!(Config::parse(r#"{"alerts":{"message":"azul"}}"#).is_err());
    }
}
