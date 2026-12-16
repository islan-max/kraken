//! The mark under each icon: a dot when the app is open, a short dash when it is the one in
//! front, a coloured dot that beats when it wants something, and a thin bar while it reports
//! progress. Every state has its own beat, so it can be told apart without reading the colour:
//! the more urgent, the faster.

use kraken_core::config::{Config, Tint};

use crate::progress;

/// What the user chose about the marks. Colours are BGR.
#[derive(Clone, Copy)]
pub struct Style {
    message: [u8; 3],
    action: [u8; 3],
    error: [u8; 3],
    progress: [u8; 3],
    open: Tint,
    front: Tint,
    /// Apps that are just open get a dot.
    dots: bool,
    dot: f32,
    dash: bool,
}

impl Style {
    pub fn new(c: &Config) -> Self {
        Style {
            message: c.alerts.message.bgr(),
            action: c.alerts.action.bgr(),
            error: c.alerts.error.bgr(),
            progress: c.alerts.progress.bgr(),
            open: c.dock.dot_color.unwrap_or(Tint::Theme),
            front: c.dock.front_color.unwrap_or(Tint::Accent),
            dots: c.dock.dots,
            dot: c.dock.dot,
            dash: c.dock.dash,
        }
    }
}

/// Why an app wants attention.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Alert {
    /// Someone wrote: a messaging app.
    Message,
    /// Any other app asking for the user.
    Action,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum State {
    Closed,
    Open,
    Focused,
    Alert(Alert),
    /// Progress state (see progress.rs) and value, 0–1.
    Progress(u32, f32),
}

/// What to draw, in pixels of the settings.
#[derive(Clone, Copy)]
pub struct Mark {
    pub width: f32,
    pub height: f32,
    pub color: [u8; 3],
    pub alpha: f32,
    /// Light around the dot, 0–1.
    pub halo: f32,
    /// Part of the bar that is filled; None = not a bar.
    pub fill: Option<f32>,
    /// Where a light (or the moving piece of a bar without value) is along the bar, 0–1.
    pub glide: Option<f32>,
    /// The bar has no value: only the moving piece is shown.
    pub busy: bool,
}

/// The mark of one icon as it is on screen, following its state.
#[derive(Clone, Copy, Default)]
pub struct Live {
    width: f32,
    fill: f32,
}

/// Times the size of a dot.
const DASH: f32 = 3.0;
const ALERT: f32 = 1.4;
const BAR: f32 = 40.0;
/// Seconds to change shape, and for the bar to reach a new value.
const SHAPE_SECS: f32 = 0.07;
const FILL_SECS: f32 = 0.18;

/// Windows only says "this app wants attention", not why: apps made for messages count as a
/// message, the rest as something to do.
pub fn alert_of(exe: &str) -> Alert {
    const CHAT: [&str; 16] = [
        "whatsapp",
        "telegram",
        "discord",
        "teams",
        "slack",
        "outlook",
        "olk",
        "thunderbird",
        "signal",
        "skype",
        "messenger",
        "viber",
        "element",
        "wechat",
        "instagram",
        "mail",
    ];
    let name = exe.rsplit('\\').next().unwrap_or(exe).to_ascii_lowercase();
    if CHAT.iter().any(|c| name.contains(c)) {
        Alert::Message
    } else {
        Alert::Action
    }
}

/// Beat that goes 0 → 1 → 0 once every `period` seconds.
fn beat(t: f32, period: f32) -> f32 {
    0.5 - 0.5 * (std::f32::consts::TAU * t / period).cos()
}

impl State {
    /// Moves by itself all the time.
    pub fn beats(&self) -> bool {
        matches!(self, State::Alert(_) | State::Progress(..))
    }

    fn width(&self, s: &Style) -> f32 {
        match self {
            State::Closed => 0.0,
            State::Open | State::Focused if !s.dots => 0.0,
            State::Focused if s.dash => s.dot * DASH,
            State::Open | State::Focused => s.dot,
            State::Alert(_) => s.dot * ALERT,
            State::Progress(..) => BAR,
        }
    }

    /// How it looks `t` seconds into its life. `idle` and `accent` come from the theme.
    pub fn mark(
        &self,
        live: Live,
        t: f32,
        s: &Style,
        idle: ([u8; 3], f32),
        accent: [u8; 3],
    ) -> Mark {
        let paint = |t: Tint| match t {
            Tint::Theme => idle,
            Tint::Accent => (accent, 1.0),
            Tint::Own(c) => (c.bgr(), 1.0),
        };
        let open = paint(s.open);
        let mut m = Mark {
            width: live.width,
            height: s.dot.min(live.width),
            color: open.0,
            alpha: open.1,
            halo: 0.0,
            fill: None,
            glide: None,
            busy: false,
        };
        match *self {
            State::Closed | State::Open => {}
            State::Focused => {
                if s.dash {
                    m.height = (s.dot * 0.8).min(live.width);
                }
                (m.color, m.alpha) = (paint(s.front).0, 1.0);
            }
            State::Alert(a) => {
                let (color, period) = match a {
                    Alert::Message => (s.message, 2.4),
                    Alert::Action => (s.action, 1.1),
                };
                let b = beat(t, period);
                m.width = live.width * (0.85 + 0.3 * b);
                m.height = m.width;
                (m.color, m.alpha, m.halo) = (color, 0.6 + 0.4 * b, 0.5 * b);
            }
            State::Progress(state, _) => {
                m.height = 4.0;
                m.fill = Some(live.fill);
                match state {
                    progress::ERROR => {
                        (m.color, m.alpha) = (s.error, 0.4 + 0.6 * beat(t, 0.6));
                        m.halo = beat(t, 0.6) * 0.25;
                    }
                    progress::PAUSED => (m.color, m.alpha) = (s.action, 0.45 + 0.55 * beat(t, 2.4)),
                    progress::INDETERMINATE => {
                        (m.color, m.alpha, m.busy) = (accent, 1.0, true);
                        m.glide = Some(beat(t, 1.5));
                    }
                    _ => {
                        (m.color, m.alpha) = (s.progress, 1.0);
                        m.glide = Some((t / 1.4).fract());
                    }
                }
            }
        }
        m
    }
}

impl Live {
    /// Starts already in its final shape.
    pub fn at(state: &State, s: &Style) -> Self {
        Live {
            width: state.width(s),
            fill: 0.0,
        }
    }

    /// Follows the state for `dt` seconds; true while it has not arrived.
    pub fn step(&mut self, state: &State, s: &Style, dt: f32) -> bool {
        let mut moving = false;
        let mut go = |v: &mut f32, goal: f32, secs: f32, near: f32| {
            if *v == goal {
                return;
            }
            *v += (goal - *v) * (1.0 - (-dt / secs).exp());
            if (*v - goal).abs() < near {
                *v = goal;
            }
            moving = true;
        };
        go(&mut self.width, state.width(s), SHAPE_SECS, 0.1);
        let fill = match *state {
            // A bar that just failed or paused at zero would be invisible.
            State::Progress(progress::ERROR | progress::PAUSED, v) => v.max(0.12),
            State::Progress(_, v) => v,
            _ => 0.0,
        };
        go(&mut self.fill, fill, FILL_SECS, 0.004);
        moving
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chat_apps_are_messages() {
        assert_eq!(
            alert_of(r"C:\x\WhatsApp.Root_1\WhatsApp.exe"),
            Alert::Message
        );
        assert_eq!(alert_of(r"C:\x\ms-teams.exe"), Alert::Message);
        assert_eq!(alert_of(r"C:\Outlook\setup.exe"), Alert::Action);
    }

    #[test]
    fn the_mark_arrives_and_stops() {
        let style = Style::new(&Config::default());
        let state = State::Progress(progress::NORMAL, 0.5);
        let mut live = Live::at(&State::Open, &style);
        let mut frames = 0;
        while live.step(&state, &style, 1.0 / 60.0) {
            frames += 1;
            assert!(frames < 120, "não para de se mexer");
        }
        assert_eq!((live.width, live.fill), (BAR, 0.5));
    }
}
