//! The Launchpad: a screen of blurred glass that covers the monitor and shows every app of the
//! Start menu. The Windows key opens it (and closes it); typing filters the apps at once, the
//! first result is in focus and Enter opens it. Closed it keeps nothing: no list, no icons, no
//! swap chain, and it costs no processor, because it only wakes with the Windows key.

mod apps;
mod ears;
mod icon;
mod view;

use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};

use apps::App;
use kraken_core::win::WideStr;
use kraken_core::{Tentacle, info};
use kraken_dock::actions;
use kraken_dock::glass::{Composer, Glass};
use kraken_dock::gpu::Gpu;
use view::{Canvas, Layout, View};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, SendInput, SetFocus, VIRTUAL_KEY,
    VK_BACK, VK_DOWN, VK_ESCAPE, VK_LEFT, VK_LWIN, VK_NEXT, VK_PRIOR, VK_RETURN, VK_RIGHT, VK_RWIN,
    VK_UP,
};
use windows::Win32::UI::Shell::{QUNS_RUNNING_D3D_FULL_SCREEN, SHQueryUserNotificationState};
use windows::Win32::UI::WindowsAndMessaging::*;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
const CLASS: &str = "KrakenLaunchpad";
/// The hook tells the window that the Windows key was pressed alone.
const WM_TOGGLE: u32 = WM_APP + 1;
/// A key that no program uses: pressed between the Windows key going down and up, it keeps
/// the Start menu from opening.
const MASK: u16 = 0xE8;
/// Stamped on the key we send, so that the hook knows it.
const MARK: usize = 0x4b52_414b;

static WINDOW: AtomicIsize = AtomicIsize::new(0);
static WIN_DOWN: AtomicBool = AtomicBool::new(false);
static WIN_WITH_KEY: AtomicBool = AtomicBool::new(false);

pub struct Launchpad {
    /// The thread that hears the Windows key, and its id (to tell it to stop).
    key: Option<(std::thread::JoinHandle<()>, u32)>,
    ears: Option<ears::Ears>,
}

impl Launchpad {
    pub fn new() -> Self {
        Launchpad {
            key: None,
            ears: None,
        }
    }
}

impl Default for Launchpad {
    fn default() -> Self {
        Self::new()
    }
}

/// What exists only while the Launchpad is open.
struct Open {
    apps: Vec<App>,
    query: String,
    focus: usize,
    size: (u32, u32),
    scale: f32,
    canvas: Canvas,
    glass: Option<Glass>,
}

thread_local! {
    static OPEN: RefCell<Option<Open>> = const { RefCell::new(None) };
}

impl Tentacle for Launchpad {
    fn name(&self) -> &'static str {
        "launchpad"
    }

    fn enable(&mut self) -> windows::core::Result<()> {
        let hwnd = make_window()?;
        self.ears = ears::Ears::new()
            .inspect_err(|e| info!("launchpad: sem aviso de apps novos ({e})"))
            .ok();
        WINDOW.store(hwnd.0 as isize, Ordering::SeqCst);
        // Without the hook the Windows key keeps opening the Start menu: nothing is lost.
        self.key = hear_key();
        Ok(())
    }

    fn disable(&mut self) {
        // The key goes back to Windows first: whatever happens next, it opens the Start menu.
        if let Some((thread, id)) = self.key.take() {
            unsafe {
                let _ = PostThreadMessageW(id, WM_QUIT, WPARAM(0), LPARAM(0));
            }
            let _ = thread.join();
        }
        close();
        self.ears = None;
        let hwnd = WINDOW.swap(0, Ordering::SeqCst);
        if hwnd != 0 {
            unsafe {
                let _ = DestroyWindow(HWND(hwnd as *mut _));
            }
        }
    }
}

fn make_window() -> windows::core::Result<HWND> {
    let class = WideStr::new(CLASS);
    unsafe {
        let instance = GetModuleHandleW(None)?;
        RegisterClassW(&WNDCLASSW {
            lpfnWndProc: Some(wndproc),
            hInstance: instance.into(),
            lpszClassName: class.pcwstr(),
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            ..Default::default()
        });
        CreateWindowExW(
            WS_EX_NOREDIRECTIONBITMAP | WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
            class.pcwstr(),
            WideStr::new("kraken launchpad").pcwstr(),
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
    }
}

/// The hook lives in a thread of its own, that does nothing else: Windows takes away a hook
/// that is slow to answer, and the thread of the screen is busy while the list is read.
fn hear_key() -> Option<(std::thread::JoinHandle<()>, u32)> {
    let (sent, got) = std::sync::mpsc::channel();
    let thread = std::thread::Builder::new()
        .name("launchpad-tecla".into())
        .stack_size(64 * 1024)
        .spawn(move || unsafe {
            let hook = SetWindowsHookExW(
                WH_KEYBOARD_LL,
                Some(hook),
                GetModuleHandleW(None).ok().map(|h| h.into()),
                0,
            )
            .inspect_err(|e| info!("launchpad: sem a tecla Windows ({e})"));
            let _ = sent.send((hook.is_ok(), GetCurrentThreadId()));
            let mut msg = MSG::default();
            while hook.is_ok() && GetMessageW(&mut msg, None, 0, 0).as_bool() {}
            if let Ok(h) = hook {
                let _ = UnhookWindowsHookEx(h);
            }
        })
        .ok()?;
    match got.recv() {
        Ok((true, id)) => Some((thread, id)),
        _ => {
            let _ = thread.join();
            None
        }
    }
}

/// Sees the Windows key from any program. It only decides if the key was pressed alone (no
/// other key while it was down) and tells the window; the work happens there.
unsafe extern "system" fn hook(code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        let key = unsafe { &*(lp.0 as *const KBDLLHOOKSTRUCT) };
        // The key we send ourselves to mask the Windows key does not count.
        if key.dwExtraInfo != MARK {
            let down = matches!(wp.0 as u32, WM_KEYDOWN | WM_SYSKEYDOWN);
            let is_win = key.vkCode == VK_LWIN.0 as u32 || key.vkCode == VK_RWIN.0 as u32;
            if is_win && down {
                if !WIN_DOWN.swap(true, Ordering::SeqCst) {
                    WIN_WITH_KEY.store(false, Ordering::SeqCst);
                }
            } else if is_win {
                WIN_DOWN.store(false, Ordering::SeqCst);
                if !WIN_WITH_KEY.load(Ordering::SeqCst) {
                    release_masked(key.vkCode as u16);
                    let hwnd = WINDOW.load(Ordering::SeqCst);
                    if hwnd != 0 {
                        unsafe {
                            let _ = PostMessageW(
                                Some(HWND(hwnd as *mut _)),
                                WM_TOGGLE,
                                WPARAM(0),
                                LPARAM(0),
                            );
                        }
                    }
                    // The real release does not go on: the one we sent takes its place.
                    return LRESULT(1);
                }
            } else if down && WIN_DOWN.load(Ordering::SeqCst) {
                WIN_WITH_KEY.store(true, Ordering::SeqCst);
            }
        }
    }
    unsafe { CallNextHookEx(None, code, wp, lp) }
}

/// Windows would open the Start menu when the Windows key goes up with nothing pressed in
/// between. What the hook sends only arrives after the hook returns, so the real release is
/// held back and this sends, in order: a key nobody uses, down and up, and then the release.
fn release_masked(win: u16) {
    let key = |vk: u16, flags| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: VIRTUAL_KEY(vk),
                dwFlags: flags,
                dwExtraInfo: MARK,
                ..Default::default()
            },
        },
    };
    let keys = [
        key(MASK, Default::default()),
        key(MASK, KEYEVENTF_KEYUP),
        key(win, KEYEVENTF_KEYUP),
    ];
    unsafe { SendInput(&keys, size_of::<INPUT>() as i32) };
}

fn toggle(hwnd: HWND) {
    if OPEN.with(|o| o.borrow().is_some()) {
        close();
    } else {
        // A game in full screen keeps its keys.
        let busy = unsafe { SHQueryUserNotificationState() }
            .is_ok_and(|s| s == QUNS_RUNNING_D3D_FULL_SCREEN);
        if !busy && let Err(e) = open(hwnd) {
            info!("launchpad: não abriu ({e})");
            close();
        }
    }
}

fn open(hwnd: HWND) -> windows::core::Result<()> {
    let mut at = POINT::default();
    let _ = unsafe { GetCursorPos(&mut at) };
    let monitor = unsafe { MonitorFromPoint(at, MONITOR_DEFAULTTONEAREST) };
    let mut mi = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    let _ = unsafe { GetMonitorInfoW(monitor, &mut mi) };
    let RECT {
        left,
        top,
        right,
        bottom,
    } = mi.rcMonitor;
    let (w, h) = ((right - left).max(1) as u32, (bottom - top).max(1) as u32);
    let (mut dpi, mut _y) = (96, 96);
    let _ = unsafe { GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi, &mut _y) };
    let scale = dpi as f32 / 96.0;

    unsafe {
        SetWindowPos(
            hwnd,
            Some(HWND_TOPMOST),
            left,
            top,
            w as i32,
            h as i32,
            SWP_NOACTIVATE,
        )?;
    }
    let gpu = Gpu::shared()?;
    let canvas = Canvas::new(&gpu, hwnd, w, h, scale)?;
    let glass = Composer::new()
        .and_then(|c| Glass::new(&c, hwnd))
        .inspect_err(|e| info!("launchpad: sem vidro ({e})"))
        .ok();
    if let Some(g) = &glass {
        let _ = g.place(0.0, 0.0, w as f32, h as f32, 0.0);
    }
    let apps = apps::installed();
    let mut state = Open {
        apps,
        query: String::new(),
        focus: 0,
        size: (w, h),
        scale,
        canvas,
        glass,
    };
    state.draw()?;
    OPEN.with(|o| *o.borrow_mut() = Some(state));
    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = SetForegroundWindow(hwnd);
        let _ = SetFocus(Some(hwnd));
    }
    Ok(())
}

/// Hides the window and lets go of everything: the list, the icons and the picture.
fn close() {
    let hwnd = WINDOW.load(Ordering::SeqCst);
    // Out of the cell first: hiding the window sends messages that look at it.
    let was = OPEN.with(|o| o.borrow_mut().take());
    if hwnd != 0 {
        unsafe {
            let _ = ShowWindow(HWND(hwnd as *mut _), SW_HIDE);
        }
    }
    drop(was);
}

impl Open {
    fn layout(&self) -> Layout {
        Layout::new(self.size.0 as f32, self.size.1 as f32, self.scale)
    }

    fn found(&self) -> Vec<&App> {
        apps::filter(&self.apps, &self.query)
    }

    fn draw(&mut self) -> windows::core::Result<()> {
        let found = apps::filter(&self.apps, &self.query);
        let focus = self.focus.min(found.len().saturating_sub(1));
        let (w, h) = self.size;
        let v = View {
            items: &found,
            query: &self.query,
            focus,
            glass: self.glass.is_some(),
        };
        self.canvas.draw(w, h, &v)
    }

    /// Opens the app in focus and leaves.
    fn launch(&self) -> bool {
        let found = self.found();
        let Some(app) = found.get(self.focus.min(found.len().saturating_sub(1))) else {
            return false;
        };
        actions::ask_explorer(&format!(r"shell:AppsFolder\{}", app.id));
        true
    }

    fn go_to(&mut self, focus: usize) {
        let last = self.found().len().saturating_sub(1);
        self.focus = focus.min(last);
    }
}

/// Runs `f` on the open Launchpad, draws, and closes it if `f` says it is over.
fn act(f: impl FnOnce(&mut Open) -> bool) {
    let done = OPEN.with(|o| {
        let mut o = o.borrow_mut();
        let Some(state) = o.as_mut() else {
            return false;
        };
        let done = f(state);
        if !done && let Err(e) = state.draw() {
            info!("launchpad: não desenhou ({e})");
        }
        done
    });
    if done {
        close();
    }
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_TOGGLE => {
            toggle(hwnd);
            return LRESULT(0);
        }
        WM_ACTIVATE if wp.0 & 0xFFFF == WA_INACTIVE as usize => {
            close();
            return LRESULT(0);
        }
        WM_DISPLAYCHANGE => {
            close();
            return LRESULT(0);
        }
        WM_KEYDOWN => {
            let key = VIRTUAL_KEY(wp.0 as u16);
            act(|s| {
                let cols = s.layout().cols;
                let per = s.layout().per_page();
                match key {
                    VK_ESCAPE => {
                        if s.query.is_empty() {
                            return true;
                        }
                        s.query.clear();
                        s.focus = 0;
                    }
                    VK_RETURN => return s.launch(),
                    VK_BACK => {
                        s.query.pop();
                        s.focus = 0;
                    }
                    VK_LEFT => s.go_to(s.focus.saturating_sub(1)),
                    VK_RIGHT => s.go_to(s.focus + 1),
                    VK_UP => s.go_to(s.focus.saturating_sub(cols)),
                    VK_DOWN => s.go_to(s.focus + cols),
                    VK_PRIOR => s.go_to(s.focus.saturating_sub(per)),
                    VK_NEXT => s.go_to(s.focus + per),
                    _ => {}
                }
                false
            });
            return LRESULT(0);
        }
        WM_CHAR => {
            if let Some(c) = char::from_u32(wp.0 as u32).filter(|c| !c.is_control()) {
                act(|s| {
                    s.query.push(c);
                    s.focus = 0;
                    false
                });
            }
            return LRESULT(0);
        }
        WM_MOUSEWHEEL => {
            let delta = ((wp.0 >> 16) as u16 as i16) / 120;
            act(|s| {
                let per = s.layout().per_page();
                let page = s.focus / per;
                let to = if delta < 0 {
                    page + 1
                } else {
                    page.saturating_sub(1)
                };
                s.go_to(to * per);
                false
            });
            return LRESULT(0);
        }
        WM_LBUTTONDOWN => {
            let (x, y) = (
                (lp.0 & 0xFFFF) as i16 as f32,
                ((lp.0 >> 16) & 0xFFFF) as i16 as f32,
            );
            act(|s| {
                let l = s.layout();
                let per = l.per_page();
                let items = s.found().len();
                let first = s.focus.min(items.saturating_sub(1)) / per * per;
                if let Some(n) = l.tile_at(x, y).filter(|n| first + n < items) {
                    s.focus = first + n;
                    return s.launch();
                }
                if let Some(p) = l.dot_at(x, y, s.size.0 as f32, items.div_ceil(per)) {
                    s.go_to(p * per);
                    return false;
                }
                // The empty part of the screen closes it, like in the other Launchpad.
                let field = l.search;
                !(x >= field.left && x <= field.right && y >= field.top && y <= field.bottom)
            });
            return LRESULT(0);
        }
        WM_ERASEBKGND => return LRESULT(1),
        _ => {}
    }
    unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
}
