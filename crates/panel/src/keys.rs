//! Shortcuts: recording a new one and writing it for people.

use std::cell::Cell;

use kraken_core::config::Shortcut;
use kraken_core::win::from_wide;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, GetKeyNameTextW, MAPVK_VK_TO_VSC, MapVirtualKeyW, VIRTUAL_KEY, VK_BACK,
    VK_CONTROL, VK_ESCAPE, VK_F1, VK_F24, VK_LWIN, VK_MENU, VK_RWIN, VK_SHIFT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, HC_ACTION, HHOOK, KBDLLHOOKSTRUCT, PostMessageW, SetWindowsHookExW,
    UnhookWindowsHookEx, WH_KEYBOARD_LL, WM_APP, WM_KEYDOWN, WM_SYSKEYDOWN,
};

/// Posted to the window when the keys were pressed.
pub const WM_RECORDED: u32 = WM_APP + 1;

#[derive(Clone, Copy)]
pub enum Heard {
    Key(Shortcut),
    None,
    Cancelled,
}

thread_local! {
    static HOOK: Cell<Option<HHOOK>> = const { Cell::new(None) };
    static HEARD: Cell<Heard> = const { Cell::new(Heard::Cancelled) };
    static WINDOW: Cell<isize> = const { Cell::new(0) };
}

pub fn set_window(hwnd: HWND) {
    WINDOW.set(hwnd.0 as isize);
}

/// Listens to the next keys before Windows does, so that Win + something can be chosen.
pub fn record() {
    stop();
    let hook = unsafe { SetWindowsHookExW(WH_KEYBOARD_LL, Some(listen), None, 0) };
    HOOK.set(hook.ok());
}

pub fn stop() {
    if let Some(h) = HOOK.take() {
        unsafe {
            let _ = UnhookWindowsHookEx(h);
        }
    }
}

pub fn heard() -> Heard {
    HEARD.get()
}

unsafe extern "system" fn listen(code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let down = matches!(wp.0 as u32, WM_KEYDOWN | WM_SYSKEYDOWN);
    if code == HC_ACTION as i32 && down {
        let vk = unsafe { &*(lp.0 as *const KBDLLHOOKSTRUCT) }.vkCode;
        // Shift, Ctrl, Alt and Win alone, left and right, are only held.
        let holding = matches!(vk, 0x10..=0x12 | 0x5B | 0x5C | 0xA0..=0xA5);
        if !holding {
            let held = |k: VIRTUAL_KEY| unsafe { GetAsyncKeyState(k.0 as i32) } as u16 >> 15 == 1;
            let key = Shortcut {
                win: held(VK_LWIN) || held(VK_RWIN),
                ctrl: held(VK_CONTROL),
                alt: held(VK_MENU),
                shift: held(VK_SHIFT),
                key: vk,
            };
            let alone = !key.win && !key.ctrl && !key.alt;
            let function = (VK_F1.0 as u32..=VK_F24.0 as u32).contains(&vk);
            let heard = if alone && vk == VK_ESCAPE.0 as u32 {
                Some(Heard::Cancelled)
            } else if alone && vk == VK_BACK.0 as u32 {
                Some(Heard::None)
            } else {
                // A plain letter would stop working everywhere else.
                (!alone || function).then_some(Heard::Key(key))
            };
            if let Some(h) = heard {
                HEARD.set(h);
                let to = HWND(WINDOW.get() as *mut _);
                unsafe {
                    let _ = PostMessageW(Some(to), WM_RECORDED, WPARAM(0), LPARAM(0));
                }
            }
            return LRESULT(1);
        }
    }
    unsafe { CallNextHookEx(None, code, wp, lp) }
}

/// "Win + Shift + I".
pub fn name(k: Shortcut) -> String {
    let mut parts: Vec<String> = [
        (k.win, "Win"),
        (k.ctrl, "Ctrl"),
        (k.alt, "Alt"),
        (k.shift, "Shift"),
    ]
    .into_iter()
    .filter(|p| p.0)
    .map(|p| p.1.to_string())
    .collect();
    parts.push(match k.key {
        c @ (0x30..=0x39 | 0x41..=0x5A) => (c as u8 as char).to_string(),
        c @ 0x70..=0x87 => format!("F{}", c - 0x6F),
        c => unsafe {
            let mut buf = [0u16; 40];
            let code = MapVirtualKeyW(c, MAPVK_VK_TO_VSC);
            // Arrows, Home, Delete and the like are told apart from the number pad by this bit.
            let extended = matches!(c, 0x21..=0x2E) as u32;
            let n = GetKeyNameTextW((code << 16 | extended << 24) as i32, &mut buf);
            if n > 0 {
                from_wide(&buf)
            } else {
                format!("tecla {c}")
            }
        },
    });
    parts.join(" + ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_for_people() {
        let k = |key, win, shift| Shortcut {
            win,
            shift,
            key,
            ..Default::default()
        };
        assert_eq!(name(k(0x49, true, true)), "Win + Shift + I");
        assert_eq!(name(k(0x7B, false, false)), "F12");
    }
}
