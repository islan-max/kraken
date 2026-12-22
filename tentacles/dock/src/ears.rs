//! Tells the tentacles when the mouse or a window moved, so that none of them has to ask all the
//! time. While something happens there is a beat every [`BEAT_MS`]; when the mouse rests and no
//! window changes, nothing runs at all until Windows reports the next movement. Over a game the
//! mouse never rests and there is nothing of ours to see: only the slow beats go on.

use std::cell::{Cell, RefCell};
use std::time::{Duration, Instant};

use kraken_core::info;
use kraken_core::win::WideStr;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::Graphics::Gdi::{MONITOR_DEFAULTTONEAREST, MonitorFromPoint};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use windows::Win32::UI::Input::{
    RAWINPUTDEVICE, RIDEV_INPUTSINK, RIDEV_REMOVE, RegisterRawInputDevices,
};
use windows::Win32::UI::WindowsAndMessaging::*;

const BEAT_MS: u32 = 40;
/// One beat in this many is for what can wait a little.
const SLOW: u32 = 6;
/// The beats go on this long after the last thing heard.
const REST: Duration = Duration::from_millis(400);
/// Safety net, for whatever Windows did not tell.
const PULSE_MS: u32 = 5000;

const TIMER_BEAT: usize = 1;
const TIMER_PULSE: usize = 2;
const WM_NEWS: u32 = WM_APP + 1;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Beat {
    /// Time for what does not need every beat.
    pub slow: bool,
    /// Windows came, left or changed place since the last slow beat.
    pub windows: bool,
    /// The safety net: look at everything.
    pub pulse: bool,
}

/// Called at each beat. Answers whether it needs the next one even if nothing else happens.
pub type Listener = fn(Beat) -> bool;

/// Decides which beats there are; knows nothing of Windows.
struct Rhythm {
    last_news: Instant,
    count: u32,
    windows: bool,
    /// A game or a video covers the screen where the mouse is.
    covered: bool,
}

impl Rhythm {
    fn new(now: Instant) -> Self {
        Rhythm {
            last_news: now,
            count: 0,
            windows: false,
            covered: false,
        }
    }

    fn news(&mut self, now: Instant, windows: bool) {
        self.last_news = now;
        self.windows |= windows;
    }

    /// The next beat, and whether it is the last one unless somebody asks for more. The first and
    /// the last are slow ones, so that everybody sees how things ended.
    fn beat(&mut self, now: Instant) -> (Beat, bool) {
        let last = now.duration_since(self.last_news) >= REST;
        let slow = last || self.covered || self.count.is_multiple_of(SLOW);
        self.count = self.count.wrapping_add(1);
        let windows = slow && std::mem::take(&mut self.windows);
        let beat = Beat {
            slow,
            windows,
            pulse: false,
        };
        (beat, last)
    }

    /// Milliseconds between one beat and the next.
    fn pace(&self) -> u32 {
        if self.covered {
            BEAT_MS * SLOW
        } else {
            BEAT_MS
        }
    }

    fn rest(&mut self) {
        self.count = 0;
    }
}

struct Ears {
    hwnd: HWND,
    hooks: Vec<HWINEVENTHOOK>,
    /// The thread of the window in front, the only one whose windows are followed as they move.
    front: (HWINEVENTHOOK, u32),
    rhythm: Rhythm,
    beating: bool,
    /// The mouse is heard only while it rests; after that the beats look at it.
    hears_mouse: bool,
    at: POINT,
}

thread_local! {
    static EARS: RefCell<Option<Ears>> = const { RefCell::new(None) };
    static LISTENERS: RefCell<Vec<Listener>> = const { RefCell::new(Vec::new()) };
    /// Somebody is being called: what it changes must not start another round inside this one.
    static INSIDE: Cell<bool> = const { Cell::new(false) };
}

fn with_ears<R>(f: impl FnOnce(&mut Ears) -> R) -> Option<R> {
    EARS.with(|e| e.try_borrow_mut().ok()?.as_mut().map(f))
}

/// Starts calling `l`. All in the same thread: the one with the message loop.
pub fn listen(l: Listener) {
    LISTENERS.with_borrow_mut(|all| {
        all.retain(|&o| !std::ptr::fn_addr_eq(o, l));
        all.push(l);
    });
    if EARS.with_borrow(|e| e.is_none()) {
        match Ears::new() {
            Ok(e) => EARS.set(Some(e)),
            Err(e) => info!("sem escuta do mouse e das janelas: {e}"),
        }
    }
    wake();
}

pub fn forget(l: Listener) {
    let empty = LISTENERS.with_borrow_mut(|all| {
        all.retain(|&o| !std::ptr::fn_addr_eq(o, l));
        all.is_empty()
    });
    if empty {
        // Outside the cell: destroying the window calls it back.
        drop(EARS.take());
    }
}

/// Something changed inside Kraken: beat until it is quiet again.
pub fn wake() {
    with_ears(|e| e.news(false));
}

fn cursor() -> POINT {
    let mut p = POINT::default();
    let _ = unsafe { GetCursorPos(&mut p) };
    p
}

/// Whether something in full screen covers the screen where the mouse is: there our things are
/// hidden.
fn covered() -> bool {
    let monitor = unsafe { MonitorFromPoint(cursor(), MONITOR_DEFAULTTONEAREST) };
    crate::fullscreen(monitor, &crate::monitor_rect(monitor))
}

impl Ears {
    fn new() -> windows::core::Result<Self> {
        let class = WideStr::new("KrakenEars");
        let hwnd = unsafe {
            let instance = GetModuleHandleW(None)?;
            RegisterClassW(&WNDCLASSW {
                lpfnWndProc: Some(wndproc),
                hInstance: instance.into(),
                lpszClassName: class.pcwstr(),
                ..Default::default()
            });
            CreateWindowExW(
                WINDOW_EX_STYLE(0),
                class.pcwstr(),
                class.pcwstr(),
                WS_POPUP,
                0,
                0,
                0,
                0,
                Some(HWND_MESSAGE),
                None,
                Some(instance.into()),
                None,
            )?
        };
        let hooks = [
            (EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND),
            (EVENT_SYSTEM_MOVESIZEEND, EVENT_SYSTEM_MOVESIZEEND),
            (EVENT_SYSTEM_MINIMIZESTART, EVENT_SYSTEM_MINIMIZEEND),
            (EVENT_OBJECT_DESTROY, EVENT_OBJECT_HIDE),
            (EVENT_OBJECT_CLOAKED, EVENT_OBJECT_UNCLOAKED),
        ]
        .into_iter()
        .map(|(from, to)| unsafe {
            SetWinEventHook(
                from,
                to,
                None,
                Some(heard),
                0,
                0,
                WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
            )
        })
        .filter(|h| !h.is_invalid())
        .collect();
        unsafe { SetTimer(Some(hwnd), TIMER_PULSE, PULSE_MS, None) };
        let mut ears = Ears {
            hwnd,
            hooks,
            front: Default::default(),
            rhythm: Rhythm::new(Instant::now()),
            beating: false,
            hears_mouse: false,
            at: cursor(),
        };
        ears.follow_front();
        Ok(ears)
    }

    fn news(&mut self, windows: bool) {
        self.rhythm.news(Instant::now(), windows);
        if !self.beating {
            self.beating = true;
            self.hear_mouse(false);
            unsafe {
                SetTimer(Some(self.hwnd), TIMER_BEAT, self.rhythm.pace(), None);
                // The first one at once.
                let _ = PostMessageW(Some(self.hwnd), WM_NEWS, WPARAM(0), LPARAM(0));
            }
        }
    }

    fn rest(&mut self) {
        self.beating = false;
        self.rhythm.rest();
        let _ = unsafe { KillTimer(Some(self.hwnd), TIMER_BEAT) };
        self.hear_mouse(true);
        // It may have moved between the last look and now.
        if cursor() != self.at {
            self.news(false);
        }
    }

    fn hear_mouse(&mut self, on: bool) {
        if self.hears_mouse == on {
            return;
        }
        let device = RAWINPUTDEVICE {
            usUsagePage: 1,
            usUsage: 2,
            dwFlags: if on { RIDEV_INPUTSINK } else { RIDEV_REMOVE },
            hwndTarget: if on { self.hwnd } else { HWND::default() },
        };
        let size = std::mem::size_of::<RAWINPUTDEVICE>() as u32;
        match unsafe { RegisterRawInputDevices(&[device], size) } {
            Ok(()) => self.hears_mouse = on,
            Err(e) => info!("escuta do mouse: {e}"),
        }
    }

    /// Follows the window in front as it moves or grows. Only its thread: the mouse also counts
    /// as something moving, and hearing every thread would wake us at each step of it.
    fn follow_front(&mut self) {
        let mut pid = 0;
        let thread = unsafe { GetWindowThreadProcessId(GetForegroundWindow(), Some(&mut pid)) };
        if thread == self.front.1 {
            return;
        }
        self.unfollow();
        if thread == 0 || pid == std::process::id() {
            return;
        }
        let hook = unsafe {
            SetWinEventHook(
                EVENT_OBJECT_LOCATIONCHANGE,
                EVENT_OBJECT_LOCATIONCHANGE,
                None,
                Some(heard),
                pid,
                thread,
                WINEVENT_OUTOFCONTEXT,
            )
        };
        if !hook.is_invalid() {
            self.front = (hook, thread);
        }
    }

    fn unfollow(&mut self) {
        let (hook, _) = std::mem::take(&mut self.front);
        if !hook.is_invalid() {
            let _ = unsafe { UnhookWinEvent(hook) };
        }
    }
}

impl Drop for Ears {
    fn drop(&mut self) {
        self.hear_mouse(false);
        self.unfollow();
        for h in self.hooks.drain(..) {
            let _ = unsafe { UnhookWinEvent(h) };
        }
        let _ = unsafe { DestroyWindow(self.hwnd) };
    }
}

unsafe extern "system" fn heard(
    _: HWINEVENTHOOK,
    event: u32,
    hwnd: HWND,
    object: i32,
    child: i32,
    _: u32,
    _: u32,
) {
    if object != OBJID_WINDOW.0 || child != 0 {
        return;
    }
    // Buttons and lists inside a window also come and go. A destroyed one has no parent to ask.
    let whole = event == EVENT_OBJECT_DESTROY || unsafe { GetAncestor(hwnd, GA_ROOT) } == hwnd;
    if !whole {
        return;
    }
    with_ears(|e| {
        if event == EVENT_SYSTEM_FOREGROUND {
            e.follow_front();
        }
        e.news(true);
    });
}

fn call(beat: Beat) -> bool {
    if INSIDE.replace(true) {
        return true;
    }
    let all = LISTENERS.with_borrow(Vec::clone);
    let more = all.into_iter().fold(false, |more, l| l(beat) | more);
    INSIDE.set(false);
    more
}

fn beat() {
    let next = with_ears(|e| {
        if !e.beating {
            return None;
        }
        let now = cursor();
        if std::mem::replace(&mut e.at, now) != now {
            e.rhythm.news(Instant::now(), false);
        }
        Some(e.rhythm.beat(Instant::now()))
    });
    let Some(Some((beat, last))) = next else {
        return;
    };
    let more = call(beat);
    let covered = beat.slow.then(covered);
    with_ears(|e| {
        if let Some(now) = covered.filter(|&c| c != e.rhythm.covered) {
            e.rhythm.covered = now;
            e.rhythm.count = 0;
            if e.beating {
                unsafe { SetTimer(Some(e.hwnd), TIMER_BEAT, e.rhythm.pace(), None) };
            }
        }
        // Listeners may have caused something themselves.
        let quiet = e.rhythm.last_news.elapsed() >= REST;
        if last && quiet && !more && e.beating {
            e.rest();
        }
    });
}

fn pulse() {
    let moved = with_ears(|e| {
        e.follow_front();
        !e.beating && cursor() != e.at
    });
    // Some devices move the mouse without being heard.
    if moved == Some(true) {
        wake();
    }
    if call(Beat {
        slow: true,
        windows: true,
        pulse: true,
    }) {
        wake();
    }
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_TIMER if wp.0 == TIMER_BEAT => beat(),
        WM_TIMER if wp.0 == TIMER_PULSE => pulse(),
        WM_NEWS => beat(),
        WM_INPUT => {
            wake();
            return unsafe { DefWindowProcW(hwnd, msg, wp, lp) };
        }
        _ => return unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
    LRESULT(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn beats_until_it_is_quiet() {
        let start = Instant::now();
        let at = |ms: u64| start + Duration::from_millis(ms);
        let mut r = Rhythm::new(start);
        r.news(start, true);
        // The first beat is for everybody and says that windows changed, once.
        let (first, last) = r.beat(start);
        assert_eq!((first.slow, first.windows, last), (true, true, false));
        for n in 1..6 {
            let (b, last) = r.beat(at(n * 40));
            assert_eq!((b.slow, b.windows, last), (false, false, false));
        }
        assert!(r.beat(at(240)).0.slow);
        // More news: it goes on.
        r.news(at(300), false);
        assert!(!r.beat(at(600)).1);
        // And the last beat is always for everybody.
        let (b, last) = r.beat(at(700));
        assert!(b.slow && last);
    }

    #[test]
    fn over_a_game_only_the_slow_beats_go_on() {
        let start = Instant::now();
        let mut r = Rhythm::new(start);
        r.covered = true;
        r.news(start, false);
        assert!(r.beat(start).0.slow && r.beat(start).0.slow);
        assert_eq!(r.pace(), BEAT_MS * SLOW);
        r.covered = false;
        assert_eq!(r.pace(), BEAT_MS);
    }

    #[test]
    fn no_change_of_windows_is_lost() {
        let start = Instant::now();
        let mut r = Rhythm::new(start);
        r.beat(start);
        r.news(start, true);
        // Not a slow one: it waits.
        assert!(!r.beat(start).0.windows);
        assert!(r.beat(start + REST).0.windows);
    }
}
