//! The shortcuts, caught before Windows sees them. Windows waits for the answer of this hook at
//! every key pressed in any program, so it has a thread that does nothing else: a bar busy
//! drawing never holds back what is being typed.

use std::cell::Cell;
use std::sync::Mutex;
use std::sync::atomic::{AtomicIsize, Ordering};
use std::sync::mpsc::channel;
use std::thread::JoinHandle;

use kraken_core::config::{Keys, Shortcut};
use kraken_core::info;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::{
    GetCurrentThread, GetCurrentThreadId, SetThreadPriority, THREAD_PRIORITY_HIGHEST,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBD_EVENT_FLAGS, KEYBDINPUT,
    KEYEVENTF_KEYUP, SendInput, VIRTUAL_KEY, VK_CONTROL, VK_LWIN, VK_MENU, VK_RWIN, VK_SHIFT,
};
use windows::Win32::UI::WindowsAndMessaging::*;

/// What a shortcut asks for; 1 to 9 are the apps of the dock.
pub const PANEL: usize = 100;
pub const SHOW: usize = 101;
pub const POWER: usize = 102;

static KEYS: Mutex<Option<Keys>> = Mutex::new(None);
/// The window that does what was asked.
static TARGET: AtomicIsize = AtomicIsize::new(0);

/// The shortcuts of the settings.
pub fn set(keys: &Keys) {
    *KEYS.lock().unwrap_or_else(|e| e.into_inner()) = Some(keys.clone());
}

pub fn tell(hwnd: HWND) {
    TARGET.store(hwnd.0 as isize, Ordering::Relaxed);
}

/// The hook, while it lives.
pub struct Hook {
    thread: Option<JoinHandle<()>>,
    id: u32,
}

impl Hook {
    pub fn new() -> Option<Self> {
        let (send, hear) = channel();
        let thread = std::thread::Builder::new()
            .name("kraken-teclas".into())
            .stack_size(64 * 1024)
            .spawn(move || unsafe {
                // A busy PC must not make the answer late either.
                let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST);
                let module = GetModuleHandleW(None).ok().map(|h| h.into());
                let hook = SetWindowsHookExW(WH_KEYBOARD_LL, Some(pressed), module, 0)
                    .inspect_err(|e| info!("barra de tarefas: sem os atalhos ({e})"));
                let mut msg = MSG::default();
                // Makes the queue, so that the end can be asked for from now on.
                let _ = PeekMessageW(&mut msg, None, 0, 0, PM_NOREMOVE);
                let _ = send.send(hook.is_ok().then(|| GetCurrentThreadId()));
                let Ok(hook) = hook else { return };
                while GetMessageW(&mut msg, None, 0, 0).as_bool() {}
                let _ = UnhookWindowsHookEx(hook);
            })
            .ok()?;
        let id = hear.recv().ok().flatten()?;
        Some(Hook {
            thread: Some(thread),
            id,
        })
    }
}

impl Drop for Hook {
    fn drop(&mut self) {
        unsafe {
            let _ = PostThreadMessageW(self.id, WM_QUIT, WPARAM(0), LPARAM(0));
        }
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

fn is_digit(key: u32) -> bool {
    (0x31..=0x39).contains(&key)
}

/// Whether any shortcut ends in this key: for the others, which are nearly all, nothing more is
/// asked.
fn may_be(keys: &Keys, key: u32) -> bool {
    let ends = |s: &Option<Shortcut>| s.is_some_and(|s| s.key == key);
    ends(&keys.panel)
        || ends(&keys.show_dock)
        || ends(&keys.power)
        || (keys.numbers && is_digit(key))
}

fn command(keys: &Keys, held: Shortcut) -> Option<usize> {
    if keys.panel == Some(held) {
        Some(PANEL)
    } else if keys.show_dock == Some(held) {
        Some(SHOW)
    } else if keys.power == Some(held) {
        Some(POWER)
    } else if is_digit(held.key) && keys.numbers && held.win && !held.ctrl && !held.alt {
        Some((held.key - 0x30) as usize)
    } else {
        None
    }
}

fn held_with(key: u32) -> Shortcut {
    let down = |vk: VIRTUAL_KEY| unsafe { GetAsyncKeyState(vk.0 as i32) } as u16 & 0x8000 != 0;
    Shortcut {
        win: down(VK_LWIN) || down(VK_RWIN),
        ctrl: down(VK_CONTROL),
        alt: down(VK_MENU),
        shift: down(VK_SHIFT),
        key,
    }
}

unsafe extern "system" fn pressed(code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    thread_local! {
        static SWALLOWED: Cell<u32> = const { Cell::new(0) };
    }
    if code == HC_ACTION as i32 {
        let key = unsafe { &*(lp.0 as *const KBDLLHOOKSTRUCT) }.vkCode;
        let down = wp.0 as u32 == WM_KEYDOWN || wp.0 as u32 == WM_SYSKEYDOWN;
        if SWALLOWED.get() == key {
            // Still held from the last time, or let go: Windows saw neither.
            if !down {
                SWALLOWED.set(0);
            }
            return LRESULT(1);
        }
        if down {
            let asked = {
                let keys = KEYS.lock().unwrap_or_else(|e| e.into_inner());
                keys.as_ref().filter(|k| may_be(k, key)).and_then(|k| {
                    let held = held_with(key);
                    Some((command(k, held)?, held.shift))
                })
            };
            if let Some((command, shift)) = asked {
                let target = HWND(TARGET.load(Ordering::Relaxed) as *mut _);
                if !target.is_invalid() {
                    let (what, with) = (WPARAM(command), LPARAM(shift as isize));
                    let _ = unsafe { PostMessageW(Some(target), super::WM_APP_HOTKEY, what, with) };
                }
                // A dummy key so releasing Win alone does not open the Start menu.
                send_dummy_key();
                SWALLOWED.set(key);
                return LRESULT(1);
            }
        }
    }
    unsafe { CallNextHookEx(None, code, wp, lp) }
}

fn send_dummy_key() {
    let key = |flags: KEYBD_EVENT_FLAGS| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: VIRTUAL_KEY(0xE8),
                dwFlags: flags,
                ..Default::default()
            },
        },
    };
    let inputs = [key(KEYBD_EVENT_FLAGS(0)), key(KEYEVENTF_KEYUP)];
    unsafe {
        SendInput(&inputs, std::mem::size_of::<INPUT>() as i32);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn with(win: bool, ctrl: bool, shift: bool, key: u8) -> Shortcut {
        Shortcut {
            win,
            ctrl,
            alt: false,
            shift,
            key: key as u32,
        }
    }

    #[test]
    fn each_shortcut_asks_for_its_own() {
        let keys = Keys::default();
        assert_eq!(command(&keys, with(true, false, true, b'I')), Some(PANEL));
        assert_eq!(command(&keys, with(true, false, false, b'3')), Some(3));
        // Shift with a number opens another window of the app.
        assert_eq!(command(&keys, with(true, false, true, b'9')), Some(9));
        assert_eq!(command(&keys, with(true, true, false, b'3')), None);
        assert_eq!(command(&keys, with(false, false, false, b'3')), None);
        assert_eq!(command(&keys, with(true, false, false, b'0')), None);
        assert_eq!(command(&keys, keys.power.unwrap()), Some(POWER));
    }

    #[test]
    fn typing_is_not_looked_at() {
        let mut keys = Keys::default();
        assert!(may_be(&keys, b'I' as u32) && may_be(&keys, b'5' as u32));
        assert!(!may_be(&keys, b'A' as u32));
        keys.numbers = false;
        assert!(!may_be(&keys, b'5' as u32));
    }

    #[test]
    fn the_hook_comes_and_goes() {
        drop(Hook::new().expect("o gancho"));
    }
}
