//! The Central: one side panel on the right of the screen, opened by Win+A (the way the Windows
//! clock panel opens). Closed it has no window, no timer and no drawing: only the keyboard
//! notice that Windows gives to a hook. Open, it draws once; the slide is the compositor moving
//! that picture, so the program does almost nothing meanwhile.

mod paint;

use std::cell::{Cell, RefCell};
use std::time::Instant;

use kraken_core::config::Config;
use kraken_core::win::WideStr;
use kraken_core::{Tentacle, info};
use kraken_dock::glass::{Composer, Glass};
use kraken_dock::gpu::{self, Gpu, WindowTarget};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Direct2D::ID2D1DeviceContext;
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBD_EVENT_FLAGS, KEYBDINPUT,
    KEYEVENTF_KEYUP, SendInput, VIRTUAL_KEY, VK_CONTROL, VK_ESCAPE, VK_LWIN, VK_MENU, VK_RWIN,
    VK_SHIFT,
};
use windows::Win32::UI::Shell::{
    QUNS_PRESENTATION_MODE, QUNS_RUNNING_D3D_FULL_SCREEN, SHQueryUserNotificationState,
};
use windows::Win32::UI::WindowsAndMessaging::*;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

const CLASS: &str = "KrakenCentral";
const TIMER_SLIDE: usize = 1;
/// The slide is drawn by the compositor; this only says where it is.
const SLIDE_MS: u32 = 8;
/// Seconds to come in and to go away (the same curve, like the plan).
const SLIDE_SECS: f32 = 0.3;

/// The hook says to the control window what happened.
const WM_TOGGLE: u32 = WM_APP + 1;
const WM_CLOSE_PANEL: u32 = WM_APP + 2;

/// Sizes at 100%.
pub(crate) const WIDTH: f32 = 440.0;
pub(crate) const MARGIN: f32 = 12.0;

/// The window of an open panel and everything that lives only while it is open.
struct Open {
    hwnd: HWND,
    win: WindowTarget,
    _ctx: ID2D1DeviceContext,
    glass: Option<Glass>,
    /// Pixels of the window, panel inside it.
    layout: paint::Layout,
    mouse_hook: HHOOK,
}

struct State {
    control: HWND,
    composer: Option<Composer>,
    config: Config,
    open: Option<Open>,
    /// How far the slide is, 0 (out) to 1 (in), and where it is going.
    progress: f32,
    going_in: bool,
    last: Instant,
    keyboard_hook: Option<HHOOK>,
}

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
    /// The panel is open or opening (the hook reads it to know if Esc is for us).
    static WANTED: Cell<bool> = const { Cell::new(false) };
    static CONTROL: Cell<HWND> = const { Cell::new(HWND(std::ptr::null_mut())) };
    /// The window of the panel on the screen, for the click outside.
    static AREA: Cell<RECT> = const { Cell::new(RECT { left: 0, top: 0, right: 0, bottom: 0 }) };
    static SWALLOWED: Cell<u32> = const { Cell::new(0) };
}

fn with_state<R>(f: impl FnOnce(&mut State) -> R) -> Option<R> {
    STATE.with(|s| s.try_borrow_mut().ok()?.as_mut().map(f))
}

pub struct Central;

impl Tentacle for Central {
    fn name(&self) -> &'static str {
        "central"
    }

    fn enable(&mut self) -> windows::core::Result<()> {
        register_class()?;
        let control = unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE(0),
                WideStr::new(CLASS).pcwstr(),
                WideStr::new("kraken central").pcwstr(),
                WINDOW_STYLE(0),
                0,
                0,
                0,
                0,
                Some(HWND_MESSAGE),
                None,
                GetModuleHandleW(None).ok().map(|h| h.into()),
                None,
            )?
        };
        CONTROL.set(control);
        let keyboard_hook =
            unsafe { SetWindowsHookExW(WH_KEYBOARD_LL, Some(keyboard_hook), None, 0) }
                .inspect_err(|e| info!("central: sem o atalho Win+A ({e})"))
                .ok();
        let state = State {
            control,
            composer: None,
            config: Config::load(),
            open: None,
            progress: 0.0,
            going_in: false,
            last: Instant::now(),
            keyboard_hook,
        };
        STATE.with(|s| *s.borrow_mut() = Some(state));
        info!("central ligada");
        Ok(())
    }

    fn disable(&mut self) {
        let Some(mut st) = STATE.with(|s| s.borrow_mut().take()) else {
            return;
        };
        WANTED.set(false);
        if let Some(h) = st.keyboard_hook.take() {
            unsafe {
                let _ = UnhookWindowsHookEx(h);
            }
        }
        if let Some(o) = st.open.take() {
            end(o);
        }
        unsafe {
            let _ = KillTimer(Some(st.control), TIMER_SLIDE);
            let _ = DestroyWindow(st.control);
        }
        CONTROL.set(HWND::default());
        info!("central desligada");
    }
}

/// Tells the running central to close (used by the example).
pub fn ask_running_to_quit() {
    unsafe {
        if let Ok(h) = FindWindowExW(Some(HWND_MESSAGE), None, WideStr::new(CLASS).pcwstr(), None) {
            let _ = PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0));
        }
    }
}

fn register_class() -> windows::core::Result<()> {
    let class = WideStr::new(CLASS);
    unsafe {
        let wc = WNDCLASSW {
            lpfnWndProc: Some(wndproc),
            hInstance: GetModuleHandleW(None)?.into(),
            lpszClassName: class.pcwstr(),
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            ..Default::default()
        };
        // Fails harmlessly when it is already registered.
        RegisterClassW(&wc);
    }
    Ok(())
}

/// The slow ending of the curve that the plan uses: cubic-bezier(.2, .8, .2, 1).
fn ease(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    let bezier = |a: f32, b: f32, s: f32| {
        3.0 * a * s * (1.0 - s) * (1.0 - s) + 3.0 * b * s * s * (1.0 - s) + s * s * s
    };
    let (x1, y1, x2, y2) = (0.2, 0.8, 0.2, 1.0);
    let mut s = t;
    for _ in 0..8 {
        let off = bezier(x1, x2, s) - t;
        let slope = 3.0 * x1 * (1.0 - s) * (1.0 - s)
            + 6.0 * (x2 - x1) * (1.0 - s) * s
            + 3.0 * (1.0 - x2) * s * s;
        if slope.abs() < 1e-6 {
            break;
        }
        s -= off / slope;
    }
    bezier(y1, y2, s.clamp(0.0, 1.0))
}

fn toggle() {
    let Some(opening) = with_state(|st| !st.going_in) else {
        return;
    };
    if !opening {
        hide();
    } else if !game_or_full_screen() {
        show();
    }
}

/// A full screen game or a presentation is in front: the panel stays out of the way. QUNS_BUSY is
/// left out on purpose: here Windows answers it with the ordinary maximised Claude window.
/// Asked only when Win+A is pressed, so it costs nothing the rest of the time.
fn game_or_full_screen() -> bool {
    let state = unsafe { SHQueryUserNotificationState() };
    matches!(
        state,
        Ok(QUNS_RUNNING_D3D_FULL_SCREEN | QUNS_PRESENTATION_MODE)
    )
}

/// Starts to come in (making the window if it is not there).
fn show() {
    let made = with_state(|st| {
        if st.open.is_none() {
            let (gpu, composer) = match Gpu::shared() {
                Ok(g) => (g, st.composer.clone()),
                Err(e) => {
                    info!("central: sem placa de vídeo ({e})");
                    return false;
                }
            };
            if composer.is_none() && st.config.power.blur {
                st.composer = Composer::new()
                    .inspect_err(|e| info!("central: sem vidro ({e})"))
                    .ok();
            }
            let theme = kraken_dock::theme_for(&st.config);
            match open_window(&gpu, st.composer.as_ref(), theme.accent, theme.light) {
                Ok(o) => st.open = Some(o),
                Err(e) => {
                    info!("central: não consegui abrir ({e})");
                    Gpu::forget();
                    return false;
                }
            }
            st.progress = 0.0;
        }
        st.going_in = true;
        st.last = Instant::now();
        true
    })
    .unwrap_or(false);
    if !made {
        return;
    }
    WANTED.set(true);
    step();
    // The window shows itself at the first step, already in place.
    with_state(|st| {
        if let Some(o) = &st.open {
            unsafe {
                let _ = SetWindowPos(
                    o.hwnd,
                    Some(HWND_TOPMOST),
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW,
                );
                SetTimer(Some(st.control), TIMER_SLIDE, SLIDE_MS, None);
            }
        }
    });
}

fn hide() {
    WANTED.set(false);
    with_state(|st| {
        if st.open.is_some() {
            st.going_in = false;
            st.last = Instant::now();
            unsafe { SetTimer(Some(st.control), TIMER_SLIDE, SLIDE_MS, None) };
        }
    });
}

/// One tick of the slide: moves it by the time that really passed.
fn step() {
    let done = with_state(|st| {
        let now = Instant::now();
        let dt = now.duration_since(st.last).as_secs_f32().min(0.05);
        st.last = now;
        st.progress = if st.going_in {
            (st.progress + dt / SLIDE_SECS).min(1.0)
        } else {
            (st.progress - dt / SLIDE_SECS).max(0.0)
        };
        let eased = ease(st.progress);
        if let Some(o) = &st.open {
            let away = (1.0 - eased) * o.layout.slide;
            o.win.place_at(1.0, away.round(), 0.0);
            if let Some(g) = &o.glass {
                let p = &o.layout.panel;
                let _ = g.place(p.x + away.round(), p.y, p.w, p.h, p.radius);
            }
        }
        if st.going_in {
            st.progress >= 1.0
        } else {
            st.progress <= 0.0
        }
    })
    .unwrap_or(true);
    if !done {
        return;
    }
    // Arrived: no timer from now on. Gone: no window either.
    let gone = with_state(|st| {
        unsafe {
            let _ = KillTimer(Some(st.control), TIMER_SLIDE);
        }
        if st.going_in { None } else { st.open.take() }
    })
    .flatten();
    if let Some(o) = gone {
        end(o);
    }
}

fn end(o: Open) {
    unsafe {
        let _ = UnhookWindowsHookEx(o.mouse_hook);
        let _ = DestroyWindow(o.hwnd);
    }
    // The compositor lets go of the picture only after the next commit.
    o.win.commit();
    drop(o);
    if let Ok(gpu) = Gpu::shared() {
        gpu.trim();
    }
    AREA.set(RECT::default());
}

/// The screen with the mouse, and the window over its right side.
fn open_window(
    gpu: &Gpu,
    composer: Option<&Composer>,
    accent: [u8; 3],
    light: bool,
) -> windows::core::Result<Open> {
    let mut at = POINT::default();
    unsafe { GetCursorPos(&mut at)? };
    let monitor = unsafe { MonitorFromPoint(at, MONITOR_DEFAULTTONEAREST) };
    let mut mi = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    unsafe {
        let _ = GetMonitorInfoW(monitor, &mut mi);
    }
    let (mut dx, mut dy) = (96, 96);
    unsafe {
        let _ = GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dx, &mut dy);
    }
    let u = dx.max(96) as f32 / 96.0;
    // Under the top bar and over the taskbar: the work area is what is left of them.
    let work = mi.rcWork;
    let layout = paint::Layout::new(u, (work.right - work.left, work.bottom - work.top));
    let (w, h) = (layout.w as i32, layout.h as i32);
    let screen = RECT {
        left: work.right - w,
        top: work.top,
        right: work.right,
        bottom: work.top + h,
    };
    let hwnd = unsafe {
        CreateWindowExW(
            WS_EX_NOREDIRECTIONBITMAP | WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE,
            WideStr::new(CLASS).pcwstr(),
            WideStr::new("kraken central painel").pcwstr(),
            WS_POPUP,
            screen.left,
            screen.top,
            w,
            h,
            None,
            None,
            GetModuleHandleW(None).ok().map(|h| h.into()),
            None,
        )?
    };
    let built = (|| -> windows::core::Result<Open> {
        let ctx = gpu::context(gpu)?;
        let mut win = WindowTarget::new(gpu, hwnd, w as u32, h as u32)?;
        let glass = composer.and_then(|c| {
            Glass::with(c, hwnd, kraken_dock::glass::CALM)
                .inspect_err(|e| info!("central: sem vidro ({e})"))
                .ok()
        });
        // Out of the screen until the first step says otherwise.
        win.place_at(1.0, layout.slide, 0.0);
        if let Some(g) = &glass {
            let p = &layout.panel;
            let _ = g.place(p.x + layout.slide, p.y, p.w, p.h, p.radius);
        }
        paint::draw(&mut win, &ctx, &layout, accent, glass.is_some(), light)?;
        Ok(Open {
            hwnd,
            win,
            _ctx: ctx,
            glass,
            layout,
            mouse_hook: unsafe { SetWindowsHookExW(WH_MOUSE_LL, Some(mouse_hook), None, 0)? },
        })
    })();
    match built {
        Ok(o) => {
            AREA.set(screen);
            Ok(o)
        }
        Err(e) => {
            unsafe {
                let _ = DestroyWindow(hwnd);
            }
            Err(e)
        }
    }
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_TOGGLE => toggle(),
        WM_CLOSE_PANEL => hide(),
        WM_TIMER if wp.0 == TIMER_SLIDE => step(),
        // Never takes the focus from what the person is using.
        WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
        WM_CLOSE if hwnd == CONTROL.get() => unsafe { PostQuitMessage(0) },
        _ => return unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
    LRESULT(0)
}

fn pressed(vk: VIRTUAL_KEY) -> bool {
    unsafe { GetAsyncKeyState(vk.0 as i32) as u16 & 0x8000 != 0 }
}

/// Low-level keyboard hook: Win+A is ours, and Esc closes the panel while it is open.
/// Ctrl+Alt+Shift+Esc (the way out of kraken) is never touched.
unsafe extern "system" fn keyboard_hook(code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        let k = unsafe { &*(lp.0 as *const KBDLLHOOKSTRUCT) };
        let down = wp.0 as u32 == WM_KEYDOWN || wp.0 as u32 == WM_SYSKEYDOWN;
        if SWALLOWED.get() == k.vkCode {
            // Held from the press that was ours: no repeats, and the release is ours too.
            if !down {
                SWALLOWED.set(0);
            }
            return LRESULT(1);
        }
        if down {
            let win = pressed(VK_LWIN) || pressed(VK_RWIN);
            let plain = !pressed(VK_CONTROL) && !pressed(VK_MENU) && !pressed(VK_SHIFT);
            let ours = if k.vkCode == 0x41 && win && plain {
                Some(WM_TOGGLE)
            } else if k.vkCode == VK_ESCAPE.0 as u32 && !win && plain && WANTED.get() {
                Some(WM_CLOSE_PANEL)
            } else {
                None
            };
            if let Some(message) = ours {
                unsafe {
                    let _ = PostMessageW(Some(CONTROL.get()), message, WPARAM(0), LPARAM(0));
                }
                if win {
                    // A dummy key, so that letting go of Win does not open the Start menu.
                    send_dummy_key();
                }
                SWALLOWED.set(k.vkCode);
                return LRESULT(1);
            }
        }
    }
    unsafe { CallNextHookEx(None, code, wp, lp) }
}

/// Only while the panel is open: a click outside it closes it (and goes on to what was clicked).
unsafe extern "system" fn mouse_hook(code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32
        && matches!(
            wp.0 as u32,
            WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN | WM_XBUTTONDOWN
        )
    {
        let m = unsafe { &*(lp.0 as *const MSLLHOOKSTRUCT) };
        let a = AREA.get();
        let inside = m.pt.x >= a.left && m.pt.x < a.right && m.pt.y >= a.top && m.pt.y < a.bottom;
        if !inside && WANTED.get() {
            unsafe {
                let _ = PostMessageW(Some(CONTROL.get()), WM_CLOSE_PANEL, WPARAM(0), LPARAM(0));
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
        SendInput(&inputs, size_of::<INPUT>() as i32);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_slide_goes_from_nothing_to_all_without_going_back() {
        assert_eq!(ease(0.0), 0.0);
        assert!((ease(1.0) - 1.0).abs() < 1e-4);
        let mut last = 0.0;
        for i in 1..=100 {
            let v = ease(i as f32 / 100.0);
            assert!(v >= last, "voltou em {i}");
            last = v;
        }
    }

    #[test]
    fn the_areas_fit_inside_the_panel() {
        for (u, h) in [(1.0, 1040), (1.25, 1393), (1.5, 600)] {
            let l = paint::Layout::new(u, (2000, h));
            let bottom = l.areas[2].1 + l.areas[2].3;
            assert!(bottom <= l.panel.y + l.panel.h, "u={u} h={h}");
            assert_eq!(l.panel.w, (WIDTH * u).round());
        }
    }
}
