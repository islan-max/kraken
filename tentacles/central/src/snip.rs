//! The person chooses a piece of the screen to be read, in the cutting tool of Windows. It does
//! not say when the person gives up, so what is watched is the window in front: once the tool
//! was there and is not any more, a picture comes right away or does not come at all. Without
//! this, a picture cut later for something else would be turned into text.

use std::cell::Cell;

use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use windows::Win32::UI::WindowsAndMessaging::{
    EVENT_SYSTEM_FOREGROUND, GetWindowThreadProcessId, KillTimer, SetTimer, WINEVENT_OUTOFCONTEXT,
};

use crate::{TIMER_SNIP, clip};

/// How long the person has to choose, and how long the picture takes to come after that.
const CHOOSING: u32 = 120_000;
const COMING: u32 = 3_000;
/// Who shows the screen to be cut: the tool of today and the one of the first Windows 11.
const TOOLS: [&str; 2] = ["snippingtool.exe", "screenclippinghost.exe"];

thread_local! {
    static WATCH: Cell<Option<Watch>> = const { Cell::new(None) };
}

#[derive(Clone, Copy)]
struct Watch {
    hook: HWINEVENTHOOK,
    control: HWND,
    /// The tool is in front.
    there: bool,
}

/// From now on the next picture is to be read.
pub fn start(control: HWND) {
    stop();
    clip::read_next();
    unsafe {
        let hook = SetWinEventHook(
            EVENT_SYSTEM_FOREGROUND,
            EVENT_SYSTEM_FOREGROUND,
            None,
            Some(changed),
            0,
            0,
            WINEVENT_OUTOFCONTEXT,
        );
        SetTimer(Some(control), TIMER_SNIP, CHOOSING, None);
        WATCH.set(Some(Watch {
            hook,
            control,
            there: false,
        }));
    }
}

/// The picture came, or will not come any more.
pub fn stop() {
    clip::read_no_more();
    if let Some(w) = WATCH.take() {
        unsafe {
            let _ = KillTimer(Some(w.control), TIMER_SNIP);
            let _ = UnhookWinEvent(w.hook);
        }
    }
}

unsafe extern "system" fn changed(
    _: HWINEVENTHOOK,
    _: u32,
    front: HWND,
    _: i32,
    _: i32,
    _: u32,
    _: u32,
) {
    let Some(mut w) = WATCH.get() else { return };
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(front, Some(&mut pid)) };
    let tool = kraken_dock::apps::process_path(pid).is_some_and(|p| is_tool(&p));
    if tool == w.there {
        return;
    }
    w.there = tool;
    WATCH.set(Some(w));
    // The same timer with a new time takes the place of the old one.
    let left = if tool { CHOOSING } else { COMING };
    unsafe { SetTimer(Some(w.control), TIMER_SNIP, left, None) };
}

fn is_tool(path: &str) -> bool {
    let name = path.rsplit('\\').next().unwrap_or(path);
    TOOLS.iter().any(|t| name.eq_ignore_ascii_case(t))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tool_is_known_by_its_file() {
        assert!(is_tool(
            r"C:\Program Files\WindowsApps\x\SnippingTool\SnippingTool.exe"
        ));
        assert!(is_tool(r"C:\Windows\SystemApps\x\ScreenClippingHost.exe"));
        assert!(!is_tool(r"C:\Windows\explorer.exe"));
        assert!(!is_tool(""));
    }
}
