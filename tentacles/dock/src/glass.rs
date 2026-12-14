//! Acrylic glass behind the dock panel.
//!
//! The dock itself is a per-pixel-alpha window, which DWM cannot blur. So the blur lives in a
//! second window that sits right below the dock, sized to the panel.
//!
//! The documented backdrop (DWMWA_SYSTEMBACKDROP_TYPE) turns solid grey on windows that are not
//! active, and the dock never is. The composition accent (the same one the Windows 10 taskbar
//! used) keeps blurring without focus, so that is what this uses (tested on 2026-12-14).

use kraken_core::win::WideStr;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{
    DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND, DwmSetWindowAttribute,
};
use windows::Win32::Graphics::Gdi::{BLACK_BRUSH, GetStockObject, HBRUSH};
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{BOOL, s};

const CLASS: &str = "KrakenGlass";
/// ACCENT_ENABLE_ACRYLICBLURBEHIND.
const ACCENT_ACRYLIC: u32 = 4;
/// WCA_ACCENT_POLICY.
const WCA_ACCENT_POLICY: u32 = 19;

#[repr(C)]
struct AccentPolicy {
    state: u32,
    flags: u32,
    /// Tint as 0xAABBGGRR.
    color: u32,
    animation: u32,
}

#[repr(C)]
struct CompositionData {
    attribute: u32,
    data: *mut core::ffi::c_void,
    size: usize,
}

type SetCompositionFn = unsafe extern "system" fn(HWND, *mut CompositionData) -> BOOL;

pub struct Glass {
    hwnd: HWND,
    rect: RECT,
    shown: bool,
    tint: u32,
}

impl Glass {
    pub fn new() -> Option<Glass> {
        let class = WideStr::new(CLASS);
        let instance = unsafe { GetModuleHandleW(None) }.ok()?;
        unsafe {
            let wc = WNDCLASSW {
                lpfnWndProc: Some(wndproc),
                hInstance: instance.into(),
                lpszClassName: class.pcwstr(),
                // The accent blends over what the window paints: black lets the blur through.
                hbrBackground: HBRUSH(GetStockObject(BLACK_BRUSH).0),
                ..Default::default()
            };
            RegisterClassW(&wc); // fails harmlessly when already registered
            // Created plain and given the tool/no-activate styles afterwards: created with them
            // from the start, DWM showed the accent as a flat colour (seen 2026-12-14).
            let hwnd = CreateWindowExW(
                WINDOW_EX_STYLE(0),
                class.pcwstr(),
                None,
                WS_POPUP,
                0,
                0,
                1,
                1,
                None,
                None,
                Some(instance.into()),
                None,
            )
            .ok()?;
            // A window region does not clip the accent; the rounded corners come from DWM
            // (fixed radius, which the panel drawing matches).
            let round = DWMWCP_ROUND;
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_WINDOW_CORNER_PREFERENCE,
                &round as *const _ as *const _,
                4,
            );
            let ex = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
            SetWindowLongW(
                hwnd,
                GWL_EXSTYLE,
                (ex | WS_EX_TOOLWINDOW.0 | WS_EX_NOACTIVATE.0) as i32,
            );
            Some(Glass {
                hwnd,
                rect: RECT::default(),
                shown: false,
                tint: 0,
            })
        }
    }

    /// Colour laid over the blur, as 0xAABBGGRR.
    pub fn set_tint(&mut self, tint: u32) {
        if tint == self.tint {
            return;
        }
        self.tint = tint;
        self.apply();
    }

    fn apply(&self) {
        let tint = self.tint;
        unsafe {
            let Ok(user32) = GetModuleHandleW(windows::core::w!("user32.dll")) else {
                return;
            };
            let Some(f) = GetProcAddress(user32, s!("SetWindowCompositionAttribute")) else {
                return;
            };
            let f: SetCompositionFn = std::mem::transmute(f);
            let mut accent = AccentPolicy {
                state: ACCENT_ACRYLIC,
                flags: 2,
                color: tint,
                animation: 0,
            };
            let mut data = CompositionData {
                attribute: WCA_ACCENT_POLICY,
                data: &mut accent as *mut _ as *mut _,
                size: std::mem::size_of::<AccentPolicy>(),
            };
            let ok = f(self.hwnd, &mut data);
            if cfg!(debug_assertions) {
                kraken_core::info!("vidro: acento {tint:#x} -> {}", ok.as_bool());
            }
        }
    }

    /// Puts the glass at `r` (screen) right below `dock`.
    pub fn place(&mut self, r: RECT, dock: HWND, visible: bool) {
        let (w, h) = (r.right - r.left, r.bottom - r.top);
        unsafe {
            let show = if visible && !self.shown {
                SWP_SHOWWINDOW
            } else if !visible && self.shown {
                SWP_HIDEWINDOW
            } else {
                SET_WINDOW_POS_FLAGS(0)
            };
            let _ = SetWindowPos(
                self.hwnd,
                Some(dock),
                r.left,
                r.top,
                w,
                h,
                SWP_NOACTIVATE | show,
            );
        }
        self.rect = r;
        if visible && !self.shown {
            // The accent only takes on a window that is on screen.
            self.apply();
        }
        self.shown = visible;
    }
}

impl Drop for Glass {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyWindow(self.hwnd);
        }
    }
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        WM_NCHITTEST => LRESULT(HTTRANSPARENT as isize),
        _ => unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
}
