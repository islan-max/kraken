//! The icons near the clock, as the apps put them there. `Shell_NotifyIcon` sends what the app
//! asked in a WM_COPYDATA to the first "Shell_TrayWnd", which is ours (see `progress`): from it
//! come the window of the app, the number of the icon and the message by which the app wants to
//! hear of a click. With these a click here is, for the app, the same as one on the taskbar.
//!
//! What comes was written by other programs, some with less rights than kraken: nothing in it is
//! trusted beyond its size, and only messages that apps make up for themselves are ever sent.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use kraken_core::win::WideStr;
use windows::Win32::Foundation::{HWND, LPARAM, POINT, WPARAM};
use windows::Win32::UI::Shell::{
    NIF_GUID, NIF_MESSAGE, NIF_STATE, NIM_ADD, NIM_DELETE, NIM_MODIFY, NIM_SETVERSION, NIN_SELECT,
    NIS_HIDDEN,
};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::BOOL;

/// What `Shell_NotifyIcon` writes in `dwData`, and the first number of its block.
pub(crate) const NOTIFY: usize = 1;
const SIGNATURE: u32 = 0x3475_3423;
/// From here on the shell adds NIN_SELECT and WM_CONTEXTMENU; from version 4 on it also says
/// where the mouse was.
const WITH_MENU: u32 = 3;
const WITH_PLACE: u32 = 4;
/// More icons than any PC has: a program that keeps making them cannot fill the memory.
const MOST: usize = 256;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Click {
    Left,
    /// The second click of a double one.
    Double,
    /// The right button: the app opens its own menu.
    Menu,
}

/// An icon that an app has near the clock.
#[derive(Clone, PartialEq, Debug)]
pub struct Icon {
    hwnd: isize,
    id: u32,
    /// Some apps know their icon by this instead of the number.
    guid: [u8; 16],
    message: u32,
    version: u32,
    pid: u32,
    hidden: bool,
}

struct Known {
    icons: Vec<Icon>,
    /// The programs already asked to put their icons again.
    asked: Vec<u32>,
}

static KNOWN: Mutex<Known> = Mutex::new(Known {
    icons: Vec::new(),
    asked: Vec::new(),
});
/// Our window is there to hear.
static HEARING: AtomicBool = AtomicBool::new(false);

fn known() -> std::sync::MutexGuard<'static, Known> {
    KNOWN.lock().unwrap_or_else(|e| e.into_inner())
}

pub(crate) fn hearing(on: bool) {
    HEARING.store(on, Ordering::Relaxed);
    if !on {
        let mut k = known();
        k.icons.clear();
        k.asked.clear();
    }
}

/// One call of `Shell_NotifyIcon`. Handles come in 32 bits, whatever the program is.
#[derive(Clone, Copy, PartialEq, Debug)]
struct Call {
    what: u32,
    hwnd: isize,
    id: u32,
    flags: u32,
    message: u32,
    state: u32,
    state_mask: u32,
    version: u32,
    guid: [u8; 16],
}

fn parse(b: &[u8]) -> Option<Call> {
    let at =
        |i: usize| -> Option<u32> { Some(u32::from_le_bytes(b.get(i..i + 4)?.try_into().ok()?)) };
    if at(0)? != SIGNATURE {
        return None;
    }
    let flags = at(20)?;
    let guid = match b.get(944..960) {
        Some(g) if flags & NIF_GUID.0 != 0 => g.try_into().ok()?,
        _ => [0; 16],
    };
    Some(Call {
        what: at(4)?,
        hwnd: at(12)? as i32 as isize,
        id: at(16)?,
        flags,
        message: at(24)?,
        state: at(288).unwrap_or(0),
        state_mask: at(292).unwrap_or(0),
        version: at(808).unwrap_or(0),
        guid,
    })
}

fn same(i: &Icon, c: &Call) -> bool {
    if c.guid != [0; 16] {
        i.guid == c.guid
    } else {
        i.hwnd == c.hwnd && i.id == c.id
    }
}

/// Keeps what one call changes. `pid` is who owns the window.
fn learn(icons: &mut Vec<Icon>, c: &Call, pid: u32) {
    let at = icons.iter().position(|i| same(i, c));
    if c.what == NIM_DELETE.0 {
        if let Some(i) = at {
            icons.remove(i);
        }
        return;
    }
    if c.what == NIM_SETVERSION.0 {
        if let Some(i) = at {
            icons[i].version = c.version;
        }
        return;
    }
    if c.what != NIM_ADD.0 && c.what != NIM_MODIFY.0 {
        return;
    }
    // An app that did not say how it wants to hear has nothing to be told.
    let hears = c.flags & NIF_MESSAGE.0 != 0 && c.message >= WM_USER;
    let i = match at {
        Some(i) => &mut icons[i],
        None if hears && c.what == NIM_ADD.0 && icons.len() < MOST => {
            icons.push(Icon {
                hwnd: c.hwnd,
                id: c.id,
                guid: c.guid,
                message: c.message,
                version: 0,
                pid,
                hidden: false,
            });
            icons.last_mut().expect("acabou de entrar")
        }
        None => return,
    };
    if hears {
        i.message = c.message;
    }
    if c.flags & NIF_STATE.0 != 0 && c.state_mask & NIS_HIDDEN.0 != 0 {
        i.hidden = c.state & NIS_HIDDEN.0 != 0;
    }
}

fn owner(h: HWND) -> u32 {
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(h, Some(&mut pid)) };
    pid
}

/// A call of `Shell_NotifyIcon` that came to our window, and what explorer answered to it
/// (`None`: nobody did). Gives back what the app is told.
pub(crate) fn heard(block: &[u8], answer: Option<isize>) -> isize {
    let told = answer.unwrap_or(0);
    let Some(c) = parse(block) else { return told };
    let pid = owner(HWND(c.hwnd as *mut _));
    if pid == 0 && c.what != NIM_DELETE.0 {
        return told;
    }
    let mut k = known();
    learn(&mut k.icons, &c, pid);
    // The app put it again because we asked, and explorer already had it. Told that it failed,
    // the app would stop half way, before saying which version it speaks.
    let again = c.what == NIM_ADD.0 && answer == Some(0) && k.asked.contains(&pid);
    if again { 1 } else { told }
}

/// Asks these programs to put their icons again, each once: what they said before our window
/// existed was not heard. It is the message that explorer sends when it starts again. `pids` is
/// every program that may have an icon, so that the ones that are gone are forgotten.
pub fn ask(pids: &[u32]) {
    if !HEARING.load(Ordering::Relaxed) {
        return;
    }
    let new: Vec<u32> = {
        let mut k = known();
        k.asked.retain(|p| pids.contains(p));
        let new: Vec<u32> = pids
            .iter()
            .copied()
            .filter(|p| !k.asked.contains(p) && !k.icons.iter().any(|i| i.pid == *p))
            .collect();
        k.asked.extend(&new);
        new
    };
    if new.is_empty() {
        return;
    }
    unsafe extern "system" fn each(h: HWND, l: LPARAM) -> BOOL {
        let pids = unsafe { &*(l.0 as *const Vec<u32>) };
        if pids.contains(&owner(h)) {
            unsafe {
                let made = RegisterWindowMessageW(WideStr::new("TaskbarCreated").pcwstr());
                let _ = PostMessageW(Some(h), made, WPARAM(0), LPARAM(0));
            }
        }
        BOOL(1)
    }
    unsafe {
        let _ = EnumWindows(Some(each), LPARAM(&raw const new as isize));
    }
}

/// The icon of an app, by its processes: the first that is there to be seen.
pub fn of(pids: &[u32]) -> Option<Icon> {
    let mut k = known();
    k.icons.retain(|i| owner(HWND(i.hwnd as *mut _)) == i.pid);
    k.icons
        .iter()
        .find(|i| pids.contains(&i.pid) && !i.hidden)
        .cloned()
}

/// What the app hears, in order: the message inside `lParam`.
fn events(click: Click, version: u32) -> Vec<u32> {
    let mut out = match click {
        Click::Left => vec![WM_LBUTTONDOWN, WM_LBUTTONUP],
        Click::Double => vec![WM_LBUTTONDBLCLK, WM_LBUTTONUP],
        Click::Menu => vec![WM_RBUTTONDOWN, WM_RBUTTONUP],
    };
    if version >= WITH_MENU {
        out.push(match click {
            Click::Menu => WM_CONTEXTMENU,
            _ => NIN_SELECT,
        });
    }
    out
}

/// The two numbers of one message. Up to version 3 they are the icon and the event; from 4 on,
/// where the mouse is, and the event with the icon in its upper half.
fn numbers(event: u32, id: u32, version: u32, at: POINT) -> (WPARAM, LPARAM) {
    if version >= WITH_PLACE {
        let place = (at.x as u16 as usize) | (at.y as u16 as usize) << 16;
        let what = (event & 0xffff) | (id & 0xffff) << 16;
        (WPARAM(place), LPARAM(what as isize))
    } else {
        (WPARAM(id as usize), LPARAM(event as isize))
    }
}

/// Clicks on the icon of an app, where the mouse is now.
pub fn click(icon: &Icon, click: Click) {
    let hwnd = HWND(icon.hwnd as *mut _);
    if owner(hwnd) != icon.pid {
        return;
    }
    let mut at = POINT::default();
    unsafe {
        let _ = GetCursorPos(&mut at);
        // The click was on us: without this Windows would not let the app come to the front.
        let _ = AllowSetForegroundWindow(icon.pid);
        for e in events(click, icon.version) {
            let (w, l) = numbers(e, icon.id, icon.version, at);
            let _ = PostMessageW(Some(hwnd), icon.message, w, l);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn block(what: u32, id: u32, flags: u32, message: u32) -> Vec<u8> {
        let mut b = vec![0u8; 964];
        for (at, v) in [
            (0, SIGNATURE),
            (4, what),
            (8, 956),
            (12, 0x1234),
            (16, id),
            (20, flags),
            (24, message),
            (808, 4),
        ] {
            b[at..at + 4].copy_from_slice(&v.to_le_bytes());
        }
        b
    }

    #[test]
    fn a_short_or_strange_block_is_ignored() {
        let b = block(NIM_ADD.0, 7, NIF_MESSAGE.0, 0x8001);
        assert!(parse(&b).is_some());
        assert_eq!(parse(&b[..27]), None);
        assert_eq!(parse(&[0; 964]), None);
        assert_eq!(parse(&[]), None);
        // Cut before the version: what is there still counts.
        assert_eq!(parse(&b[..300]).unwrap().version, 0);
    }

    #[test]
    fn an_icon_is_kept_changed_and_forgotten() {
        let mut icons = Vec::new();
        let mut call = |what, flags, message| {
            learn(
                &mut icons,
                &parse(&block(what, 7, flags, message)).unwrap(),
                99,
            );
            icons.clone()
        };
        let all = call(NIM_ADD.0, NIF_MESSAGE.0, 0x8001);
        assert_eq!((all.len(), all[0].message, all[0].version), (1, 0x8001, 0));
        assert_eq!(call(NIM_SETVERSION.0, 0, 0)[0].version, 4);
        // The same one again, and a change that says nothing of the message.
        assert_eq!(call(NIM_ADD.0, NIF_MESSAGE.0, 0x8002).len(), 1);
        assert_eq!(call(NIM_MODIFY.0, 0, 0)[0].message, 0x8002);
        assert!(call(NIM_DELETE.0, 0, 0).is_empty());
        assert!(call(NIM_MODIFY.0, NIF_MESSAGE.0, 0x8001).is_empty());
    }

    #[test]
    fn a_message_of_windows_is_never_taken() {
        let mut icons = Vec::new();
        for m in [WM_CLOSE, WM_COMMAND, 0] {
            let c = parse(&block(NIM_ADD.0, 7, NIF_MESSAGE.0, m)).unwrap();
            learn(&mut icons, &c, 99);
        }
        assert!(icons.is_empty());
    }

    #[test]
    fn each_version_hears_in_its_own_way() {
        assert_eq!(events(Click::Left, 0), [WM_LBUTTONDOWN, WM_LBUTTONUP]);
        assert_eq!(
            events(Click::Double, 4),
            [WM_LBUTTONDBLCLK, WM_LBUTTONUP, NIN_SELECT]
        );
        assert_eq!(
            events(Click::Menu, 3),
            [WM_RBUTTONDOWN, WM_RBUTTONUP, WM_CONTEXTMENU]
        );
        let at = POINT { x: -5, y: 40 };
        assert_eq!(
            numbers(WM_LBUTTONUP, 7, 0, at),
            (WPARAM(7), LPARAM(WM_LBUTTONUP as isize))
        );
        let (w, l) = numbers(WM_CONTEXTMENU, 7, 4, at);
        assert_eq!((w.0 as u16 as i16, (w.0 >> 16) as i16), (-5, 40));
        assert_eq!((l.0 as u32 & 0xffff, l.0 as u32 >> 16), (WM_CONTEXTMENU, 7));
    }
}
