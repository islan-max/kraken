//! Frames at the pace of the screen, for any window that has something moving. One thread waits
//! for each refresh and sends a message to who asked; it sleeps while nobody does.
//!
//! The window that gets the message calls [`taken`], draws, and calls [`rest`] when nothing moves
//! any more.

use std::sync::{Mutex, MutexGuard, OnceLock};
use std::thread::Thread;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::Graphics::Dwm::DwmFlush;
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

/// Small and slow things get no more frames than this apart: one in two, on fast screens.
const CALM: Duration = Duration::from_millis(11);

struct Client {
    hwnd: isize,
    msg: u32,
    /// A frame is on its way: the next one waits for it to be taken.
    pending: bool,
    /// Its frames are at least this far apart (zero: one at each refresh).
    apart: Duration,
    sent: Instant,
}

impl Client {
    fn wants(&self, now: Instant) -> bool {
        !self.pending && now.duration_since(self.sent) >= self.apart
    }
}

static CLIENTS: Mutex<Vec<Client>> = Mutex::new(Vec::new());
static PACER: OnceLock<Thread> = OnceLock::new();

fn clients() -> MutexGuard<'static, Vec<Client>> {
    CLIENTS.lock().unwrap_or_else(|e| e.into_inner())
}

fn with(hwnd: HWND, f: impl FnOnce(&mut Client)) {
    if let Some(c) = clients().iter_mut().find(|c| c.hwnd == hwnd.0 as isize) {
        f(c);
    }
}

/// Sends `msg` to the window at each refresh of the screen, until it rests or is destroyed.
pub fn run(hwnd: HWND, msg: u32) {
    let hwnd = hwnd.0 as isize;
    {
        let mut all = clients();
        if all.iter().any(|c| c.hwnd == hwnd) {
            return;
        }
        all.push(Client {
            hwnd,
            msg,
            pending: false,
            apart: Duration::ZERO,
            sent: Instant::now(),
        });
    }
    PACER
        .get_or_init(|| {
            std::thread::Builder::new()
                .name("kraken-quadros".into())
                .spawn(pacer)
                .map(|j| j.thread().clone())
                .unwrap_or_else(|_| std::thread::current())
        })
        .unpark();
}

/// The frame arrived: the next one may come.
pub fn taken(hwnd: HWND) {
    with(hwnd, |c| c.pending = false);
}

/// Only small and slow things move now.
pub fn calm(hwnd: HWND, on: bool) {
    apart(hwnd, if on { CALM } else { Duration::ZERO });
}

/// From now on the frames are at least this far apart.
pub fn apart(hwnd: HWND, time: Duration) {
    with(hwnd, |c| c.apart = time);
}

pub fn rest(hwnd: HWND) {
    clients().retain(|c| c.hwnd != hwnd.0 as isize);
}

fn pacer() {
    loop {
        if clients().is_empty() {
            std::thread::park();
            continue;
        }
        if unsafe { DwmFlush() }.is_err() {
            std::thread::sleep(Duration::from_millis(16));
        }
        let now = Instant::now();
        clients().retain_mut(|c| {
            if !c.wants(now) {
                return true;
            }
            (c.pending, c.sent) = (true, now);
            let to = Some(HWND(c.hwnd as *mut _));
            // A window that is gone never answers.
            unsafe { PostMessageW(to, c.msg, WPARAM(0), LPARAM(0)) }.is_ok()
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_frame_at_a_time_and_fewer_when_calm() {
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let mut c = Client {
            hwnd: 0,
            msg: 0,
            pending: false,
            apart: Duration::ZERO,
            sent: start,
        };
        assert!(c.wants(at(7)));
        c.apart = CALM;
        assert!(!c.wants(at(7)) && c.wants(at(14)));
        c.pending = true;
        assert!(!c.wants(at(100)));
    }

    #[test]
    fn a_window_that_is_gone_gets_no_more_frames() {
        run(HWND(0x7fff_fff0 as *mut _), 0);
        std::thread::sleep(Duration::from_millis(200));
        assert!(clients().is_empty());
    }
}
