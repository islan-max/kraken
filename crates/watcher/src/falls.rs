//! How many times kraken fell, and what to do about it.

use std::time::{Duration, Instant};

/// Falls further apart than this have nothing to do with each other.
const TOGETHER: Duration = Duration::from_secs(600);
const ENOUGH: usize = 3;

#[derive(Debug, PartialEq)]
pub enum Next {
    OpenAgain,
    GiveUp,
}

#[derive(Default)]
pub struct Falls(Vec<Instant>);

impl Falls {
    pub fn fell(&mut self, now: Instant) -> Next {
        self.0.retain(|&t| now.duration_since(t) < TOGETHER);
        self.0.push(now);
        if self.0.len() >= ENOUGH {
            Next::GiveUp
        } else {
            Next::OpenAgain
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gives_up_at_the_third_fall_in_a_row() {
        let now = Instant::now();
        let mut f = Falls::default();
        assert_eq!(f.fell(now), Next::OpenAgain);
        assert_eq!(f.fell(now), Next::OpenAgain);
        assert_eq!(f.fell(now), Next::GiveUp);
    }

    #[test]
    fn old_falls_do_not_count() {
        let start = Instant::now();
        let mut f = Falls::default();
        for n in 0..6 {
            assert_eq!(f.fell(start + TOGETHER / 2 * n), Next::OpenAgain);
        }
    }
}
