//! The words that appear under a piece of the bar when the mouse rests on it, and what they say.

use std::cell::Cell;

use windows::Devices::Power::Battery as Cells;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
use windows::Win32::UI::Controls::{
    ICC_WIN95_CLASSES, INITCOMMONCONTROLSEX, InitCommonControlsEx, TOOLTIPS_CLASSW, TTF_ABSOLUTE,
    TTF_TRACK, TTM_ADDTOOLW, TTM_TRACKACTIVATE, TTM_TRACKPOSITION, TTM_UPDATETIPTEXTW,
    TTS_ALWAYSTIP, TTS_NOPREFIX, TTTOOLINFOW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, SendMessageW, WINDOW_STYLE, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
    WS_EX_TOPMOST, WS_POPUP,
};
use windows::core::{PCWSTR, PWSTR};

use crate::status;

/// How long the mouse rests before the words show.
pub const REST_MS: u32 = 450;

/// "45 min", "1 h", "3 h 10 min".
pub fn span(minutes: u32) -> String {
    match (minutes / 60, minutes % 60) {
        (0, 0) => "menos de 1 min".into(),
        (0, m) => format!("{m} min"),
        (h, 0) => format!("{h} h"),
        (h, m) => format!("{h} h {m} min"),
    }
}

/// How long until the battery is full, from how fast it is charging now.
fn to_full() -> Option<u32> {
    let r = Cells::AggregateBattery().ok()?.GetReport().ok()?;
    let rate = r.ChargeRateInMilliwatts().ok()?.Value().ok()?;
    let now = r.RemainingCapacityInMilliwattHours().ok()?.Value().ok()?;
    let full = r.FullChargeCapacityInMilliwattHours().ok()?.Value().ok()?;
    (rate > 0 && full > now).then(|| ((full - now) as i64 * 60 / rate as i64) as u32)
}

/// The charge, and how long it lasts or takes to fill.
pub fn battery() -> Option<String> {
    let b = status::battery()?;
    let mut s = SYSTEM_POWER_STATUS::default();
    let _ = unsafe { GetSystemPowerStatus(&mut s) };
    let tail = if b.plugged && b.percent >= 100 {
        "carregada".to_string()
    } else if b.plugged {
        to_full().map_or("carregando".into(), |m| {
            format!("{} para carregar", span(m))
        })
    } else if s.BatteryLifeTime != u32::MAX {
        format!("resta {}", span(s.BatteryLifeTime / 60))
    } else {
        "na bateria".into()
    };
    Some(format!("{}%  ·  {tail}", b.percent))
}

/// What the sound output says when the mouse rests on it: the device, the level and its charge.
pub fn sound(volume: Option<status::Volume>, charge: Option<u8>) -> Option<String> {
    let name = status::output_name();
    let mut lines = Vec::new();
    lines.extend(name);
    if let Some(v) = volume {
        lines.push(if v.muted {
            "Volume: mudo".to_string()
        } else {
            format!("Volume: {}%", (v.level * 100.0).round() as u32)
        });
    }
    if let Some(c) = charge {
        lines.push(format!("Bateria do fone: {c}%"));
    }
    (!lines.is_empty()).then(|| lines.join("\n"))
}

thread_local! {
    /// The tip window, and the bar it was made for.
    static TIP: Cell<Option<(HWND, HWND)>> = const { Cell::new(None) };
}

fn info(owner: HWND, text: &mut [u16]) -> TTTOOLINFOW {
    TTTOOLINFOW {
        cbSize: size_of::<TTTOOLINFOW>() as u32,
        uFlags: TTF_TRACK | TTF_ABSOLUTE,
        hwnd: owner,
        uId: 1,
        lpszText: PWSTR(text.as_mut_ptr()),
        ..Default::default()
    }
}

/// Shows the words with their top at this point of the screen.
pub fn show(owner: HWND, text: &str, x: i32, y: i32) {
    let mut wide: Vec<u16> = text.encode_utf16().chain(Some(0)).collect();
    unsafe {
        // Without this the class of the tips does not exist and the window never comes.
        let _ = InitCommonControlsEx(&INITCOMMONCONTROLSEX {
            dwSize: size_of::<INITCOMMONCONTROLSEX>() as u32,
            dwICC: ICC_WIN95_CLASSES,
        });
        let tip = match TIP.get() {
            Some((tip, for_bar)) if for_bar == owner => tip,
            old => {
                if let Some((tip, _)) = old {
                    let _ = DestroyWindow(tip);
                }
                let style = WINDOW_STYLE(WS_POPUP.0 | TTS_NOPREFIX | TTS_ALWAYSTIP);
                let Ok(tip) = CreateWindowExW(
                    WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                    TOOLTIPS_CLASSW,
                    PCWSTR::null(),
                    style,
                    0,
                    0,
                    0,
                    0,
                    Some(owner),
                    None,
                    None,
                    None,
                ) else {
                    return;
                };
                let ti = info(owner, &mut wide);
                SendMessageW(
                    tip,
                    TTM_ADDTOOLW,
                    Some(WPARAM(0)),
                    Some(LPARAM(&ti as *const _ as isize)),
                );
                TIP.set(Some((tip, owner)));
                tip
            }
        };
        let ti = info(owner, &mut wide);
        let at = LPARAM(((y as u32 as isize) << 16) | (x as u32 & 0xFFFF) as isize);
        let ti_ptr = Some(LPARAM(&ti as *const _ as isize));
        SendMessageW(tip, TTM_UPDATETIPTEXTW, Some(WPARAM(0)), ti_ptr);
        SendMessageW(tip, TTM_TRACKPOSITION, Some(WPARAM(0)), Some(at));
        SendMessageW(tip, TTM_TRACKACTIVATE, Some(WPARAM(1)), ti_ptr);
    }
}

pub fn hide() {
    if let Some((tip, owner)) = TIP.get() {
        let mut none = [0u16];
        let ti = info(owner, &mut none);
        unsafe {
            SendMessageW(
                tip,
                TTM_TRACKACTIVATE,
                Some(WPARAM(0)),
                Some(LPARAM(&ti as *const _ as isize)),
            );
        }
    }
}

/// With the bar that owned it.
pub fn forget() {
    if let Some((tip, _)) = TIP.take() {
        unsafe {
            let _ = DestroyWindow(tip);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spans_are_short() {
        assert_eq!(span(0), "menos de 1 min");
        assert_eq!(span(45), "45 min");
        assert_eq!(span(60), "1 h");
        assert_eq!(span(190), "3 h 10 min");
    }

    /// Not a check: shows what this PC says now (`-- --nocapture`).
    #[test]
    fn the_battery_now() {
        println!("bateria: {:?}", battery());
    }
}
