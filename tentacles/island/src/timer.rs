//! The stopwatch and the countdown that the island shows. Windows says nothing about the ones of
//! the Clock app, so these are the island's own: whoever starts one tells it here.

use std::sync::Mutex;
use std::time::{Duration, Instant};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    Stopwatch,
    /// Counts down from this long.
    Countdown(Duration),
}

#[derive(Clone, Debug)]
pub struct Timer {
    pub kind: Kind,
    /// The big card, with the buttons.
    pub expanded: bool,
    running_since: Option<Instant>,
    banked: Duration,
    /// Each lap, from the start to the moment it was taken.
    pub laps: Vec<Duration>,
}

impl Timer {
    pub fn new(kind: Kind) -> Self {
        Timer {
            kind,
            expanded: false,
            running_since: Some(Instant::now()),
            banked: Duration::ZERO,
            laps: Vec::new(),
        }
    }

    pub fn running(&self) -> bool {
        self.running_since.is_some()
    }

    fn elapsed(&self) -> Duration {
        self.banked + self.running_since.map_or(Duration::ZERO, |t| t.elapsed())
    }

    /// What the clock shows: the time that went by, or the time that is left.
    pub fn shown(&self) -> Duration {
        match self.kind {
            Kind::Stopwatch => self.elapsed(),
            Kind::Countdown(total) => total.saturating_sub(self.elapsed()),
        }
    }

    pub fn finished(&self) -> bool {
        matches!(self.kind, Kind::Countdown(_)) && self.shown().is_zero()
    }

    fn toggle(&mut self) {
        match self.running_since.take() {
            Some(t) => self.banked += t.elapsed(),
            None => self.running_since = Some(Instant::now()),
        }
    }

    fn lap(&mut self) {
        if self.kind == Kind::Stopwatch && self.running() {
            self.laps.push(self.elapsed());
        }
    }
}

static CURRENT: Mutex<Option<Timer>> = Mutex::new(None);

fn with<R>(f: impl FnOnce(&mut Option<Timer>) -> R) -> R {
    f(&mut CURRENT.lock().unwrap_or_else(|e| e.into_inner()))
}

pub fn now() -> Option<Timer> {
    with(|t| t.clone())
}

pub fn start(kind: Kind) {
    with(|t| *t = Some(Timer::new(kind)));
}

pub fn toggle() {
    with(|t| t.iter_mut().for_each(Timer::toggle));
}

pub fn lap() {
    with(|t| t.iter_mut().for_each(Timer::lap));
}

pub fn end() {
    with(|t| *t = None);
}

pub fn expand(on: bool) {
    with(|t| t.iter_mut().for_each(|t| t.expanded = on));
}

/// `1:05`, or `1:05.42` when the hundredths matter.
pub fn format(d: Duration, exact: bool) -> String {
    let (s, cs) = (d.as_secs(), d.subsec_millis() / 10);
    let (h, m, s) = (s / 3600, s / 60 % 60, s % 60);
    let base = if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m:02}:{s:02}")
    };
    if exact {
        format!("{base}.{cs:02}")
    } else {
        base
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_time_is_written_with_or_without_hundredths() {
        let d = Duration::from_millis(65_420);
        assert_eq!(format(d, false), "01:05");
        assert_eq!(format(d, true), "01:05.42");
        assert_eq!(format(Duration::from_secs(3725), false), "1:02:05");
    }

    #[test]
    fn a_countdown_stops_at_zero_and_a_stopwatch_keeps_laps() {
        let mut c = Timer::new(Kind::Countdown(Duration::from_secs(1)));
        c.banked = Duration::from_secs(5);
        assert!(c.finished());
        assert_eq!(c.shown(), Duration::ZERO);
        let mut s = Timer::new(Kind::Stopwatch);
        s.lap();
        s.toggle();
        assert!(!s.running());
        s.lap();
        assert_eq!(s.laps.len(), 1);
    }
}
