//! The mark under each icon: a dot when the app is open, a short dash when it is the one in
//! front, a coloured dot that beats when it wants something, and a thin bar while it reports
//! progress. Every state has its own beat, so it can be told apart without reading the colour:
//! the more urgent, the faster.

use crate::progress;

// Colours are BGR.
const BLUE: [u8; 3] = [255, 165, 64];
const AMBER: [u8; 3] = [36, 184, 255];
const RED: [u8; 3] = [72, 72, 255];
const GREEN: [u8; 3] = [112, 214, 76];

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

/// What to draw, in pixels of a 60 px place.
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

const DOT: f32 = 5.0;
const DASH: f32 = 15.0;
const ALERT: f32 = 7.0;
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

    fn width(&self) -> f32 {
        match self {
            State::Closed => 0.0,
            State::Open => DOT,
            State::Focused => DASH,
            State::Alert(_) => ALERT,
            State::Progress(..) => BAR,
        }
    }

    /// How it looks `t` seconds into its life. `idle` and `accent` come from the theme.
    pub fn mark(&self, live: Live, t: f32, idle: ([u8; 3], f32), accent: [u8; 3]) -> Mark {
        let mut m = Mark {
            width: live.width,
            height: DOT.min(live.width),
            color: idle.0,
            alpha: idle.1,
            halo: 0.0,
            fill: None,
            glide: None,
            busy: false,
        };
        match *self {
            State::Closed | State::Open => {}
            State::Focused => {
                m.height = 4.0;
                (m.color, m.alpha) = (accent, 1.0);
            }
            State::Alert(a) => {
                let (color, period) = match a {
                    Alert::Message => (BLUE, 2.4),
                    Alert::Action => (AMBER, 1.1),
                };
                let b = beat(t, period);
                m.width = live.width * (0.85 + 0.3 * b);
                m.height = m.width;
                (m.color, m.alpha, m.halo) = (color, 0.6 + 0.4 * b, b);
            }
            State::Progress(state, _) => {
                m.height = 4.0;
                m.fill = Some(live.fill);
                match state {
                    progress::ERROR => {
                        (m.color, m.alpha) = (RED, 0.4 + 0.6 * beat(t, 0.6));
                        m.halo = beat(t, 0.6) * 0.5;
                    }
                    progress::PAUSED => (m.color, m.alpha) = (AMBER, 0.45 + 0.55 * beat(t, 2.4)),
                    progress::INDETERMINATE => {
                        (m.color, m.alpha, m.busy) = (accent, 1.0, true);
                        m.glide = Some(beat(t, 1.5));
                    }
                    _ => {
                        (m.color, m.alpha) = (GREEN, 1.0);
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
    pub fn at(state: &State) -> Self {
        Live {
            width: state.width(),
            fill: 0.0,
        }
    }

    /// Follows the state for `dt` seconds; true while it has not arrived.
    pub fn step(&mut self, state: &State, dt: f32) -> bool {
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
        go(&mut self.width, state.width(), SHAPE_SECS, 0.1);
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
        let state = State::Progress(progress::NORMAL, 0.5);
        let mut live = Live::at(&State::Open);
        let mut frames = 0;
        while live.step(&state, 1.0 / 60.0) {
            frames += 1;
            assert!(frames < 120, "não para de se mexer");
        }
        assert_eq!((live.width, live.fill), (BAR, 0.5));
    }
}
