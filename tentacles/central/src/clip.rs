//! What was copied: the last texts, kept in memory only (nothing is written to a file) and lost
//! when Kraken closes. Windows says by a message when the clipboard changes, so nothing runs
//! while nothing is copied. Whatever a program marks as not to be kept (the password managers
//! do) is not kept either.

use std::cell::{Cell, RefCell};

use kraken_core::win::WideStr;
use windows::Win32::Foundation::{HANDLE, HGLOBAL, HWND};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, IsClipboardFormatAvailable, OpenClipboard,
    RegisterClipboardFormatW, SetClipboardData,
};
use windows::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock};
use windows::Win32::System::Ole::CF_UNICODETEXT;

/// How many texts are kept, and how long each may be.
const KEEP: usize = 10;
const LONG: usize = 2000;

thread_local! {
    static LIST: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    /// The next change of the clipboard is ours (a text put back by a tap).
    static OURS: Cell<u32> = const { Cell::new(0) };
}

pub fn list() -> Vec<String> {
    LIST.with(|l| l.borrow().clone())
}

pub fn clear() {
    LIST.with(|l| l.borrow_mut().clear());
}

/// The text goes to the front; a copy of the same text only moves it.
pub fn remember(text: &str) {
    let text: String = text.chars().take(LONG).collect();
    if text.trim().is_empty() {
        return;
    }
    LIST.with(|l| {
        let mut l = l.borrow_mut();
        l.retain(|t| *t != text);
        l.insert(0, text);
        l.truncate(KEEP);
    });
}

/// The clipboard changed: reads the text, if it is one that may be kept.
pub fn changed(owner: HWND) {
    if OURS.get() > 0 {
        OURS.set(OURS.get() - 1);
        return;
    }
    unsafe {
        if OpenClipboard(Some(owner)).is_err() {
            return;
        }
        // The password managers mark what they copy as not to be kept by any history.
        let flag = RegisterClipboardFormatW(
            WideStr::new("ExcludeClipboardContentFromMonitorProcessing").pcwstr(),
        );
        let secret = flag != 0 && IsClipboardFormatAvailable(flag).is_ok();
        if !secret
            && IsClipboardFormatAvailable(CF_UNICODETEXT.0 as u32).is_ok()
            && let Ok(h) = GetClipboardData(CF_UNICODETEXT.0 as u32)
        {
            let g = HGLOBAL(h.0);
            let p = GlobalLock(g) as *const u16;
            if !p.is_null() {
                let mut len = 0;
                while *p.add(len) != 0 && len < 100_000 {
                    len += 1;
                }
                let text = String::from_utf16_lossy(std::slice::from_raw_parts(p, len));
                let _ = GlobalUnlock(g);
                remember(&text);
            }
        }
        let _ = CloseClipboard();
    }
}

/// Puts a text back on the clipboard, to paste it.
pub fn put(owner: HWND, text: &str) -> bool {
    let wide: Vec<u16> = text.encode_utf16().chain(Some(0)).collect();
    unsafe {
        if OpenClipboard(Some(owner)).is_err() {
            return false;
        }
        let ok = (|| {
            let g = GlobalAlloc(GMEM_MOVEABLE, wide.len() * 2).ok()?;
            let p = GlobalLock(g) as *mut u16;
            if p.is_null() {
                return None;
            }
            std::ptr::copy_nonoverlapping(wide.as_ptr(), p, wide.len());
            let _ = GlobalUnlock(g);
            let _ = EmptyClipboard();
            SetClipboardData(CF_UNICODETEXT.0 as u32, Some(HANDLE(g.0))).ok()?;
            Some(())
        })()
        .is_some();
        let _ = CloseClipboard();
        if ok {
            OURS.set(OURS.get() + 1);
            remember(text);
        }
        ok
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_last_ones_are_kept_the_newest_first_without_repeats() {
        clear();
        for i in 0..12 {
            remember(&format!("texto {i}"));
        }
        remember("texto 5");
        let l = list();
        assert_eq!(l.len(), KEEP);
        assert_eq!(l[0], "texto 5");
        assert_eq!(l.iter().filter(|t| *t == "texto 5").count(), 1);
        assert!(!l.contains(&"texto 0".to_string()));
    }

    #[test]
    fn empty_and_blank_texts_are_ignored() {
        clear();
        remember("   ");
        remember("");
        assert!(list().is_empty());
    }
}
