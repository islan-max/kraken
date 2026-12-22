//! The Launchpad: a screen of blurred glass that covers the monitor and shows every app of the
//! Start menu. The Windows key opens it (and closes it); typing filters the apps at once, the
//! first result is in focus and Enter opens it. Closed it keeps nothing: no list, no icons, no
//! swap chain, and it costs no processor, because it only wakes with the Windows key.

mod apps;
mod arrange;
mod custom;
mod ears;
mod icon;
mod loader;
mod menu;
mod photo;
mod view;

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};

use apps::App;
use arrange::Slot;
use kraken_core::config::{Config, Hold, Launchpad as Prefs, Names};
use kraken_core::win::WideStr;
use kraken_core::{Tentacle, info};
use kraken_dock::glass::{Composer, Glass};
use kraken_dock::gpu::{self, Gpu};
use kraken_dock::icons::Image;
use kraken_dock::{actions, pace};
use view::{
    Canvas, Drag, Drop, FolderLayout, FolderView, Layout, MenuEntry, MenuView, Slide, Tile, View,
};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::{
    AttachThreadInput, GetCurrentThread, GetCurrentThreadId, SetThreadPriority,
    THREAD_PRIORITY_HIGHEST,
};
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, GetDpiForSystem, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBD_EVENT_FLAGS, KEYBDINPUT,
    KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP, ReleaseCapture, SendInput, SetCapture, SetFocus,
    VIRTUAL_KEY, VK_BACK, VK_DOWN, VK_ESCAPE, VK_LEFT, VK_LWIN, VK_NEXT, VK_PRIOR, VK_RETURN,
    VK_RIGHT, VK_RWIN, VK_UP,
};
use windows::Win32::UI::Shell::{QUNS_RUNNING_D3D_FULL_SCREEN, SHQueryUserNotificationState};
use windows::Win32::UI::WindowsAndMessaging::*;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
const CLASS: &str = "KrakenLaunchpad";
/// The hook tells the window that the Windows key was pressed alone.
const WM_TOGGLE: u32 = WM_APP + 1;
/// An icon made by the thread of the icons (the message carries a `loader::Ready`).
const WM_ICON: u32 = WM_APP + 2;
/// The screen is about to refresh and something moves: time for the next picture.
const WM_FRAME: u32 = WM_APP + 3;
/// The blurred picture of the screen is ready (see `photo`).
const WM_PHOTO: u32 = WM_APP + 4;
/// A key that no program uses: pressed between the Windows key going down and up, it keeps
/// the Start menu from opening.
const MASK: u16 = 0xE8;
/// Stamped on the key we send, so that the hook knows it.
const MARK: usize = 0x4b52_414b;

static WINDOW: AtomicIsize = AtomicIsize::new(0);
static WIN_DOWN: AtomicBool = AtomicBool::new(false);
static WIN_WITH_KEY: AtomicBool = AtomicBool::new(false);
/// The Launchpad is on the screen (the hook runs in another thread and needs to know).
static IS_OPEN: AtomicBool = AtomicBool::new(false);
/// The press of the Windows key that is going on was kept from Windows by the hook, so Windows
/// has to be told if it turns out to be a shortcut (Windows key and another).
static WIN_KEPT: AtomicBool = AtomicBool::new(false);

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
    slots: Vec<Slot>,
    query: String,
    /// The tile in focus (among the ones shown).
    focus: usize,
    /// The slot of the folder that is open, and the app in focus inside it.
    folder: Option<usize>,
    inside: usize,
    press: Option<Press>,
    /// When the first step of the picture coming in was shown.
    shown: Cell<Option<std::time::Instant>>,
    /// Icons came: they are drawn together in the next step, not one picture for each.
    fresh: Cell<bool>,
    caret: Cell<bool>,
    /// The tile of the page with the line around it, if any.
    halo: Cell<Option<usize>>,
    /// The first step came: the window is on the screen.
    on_screen: Cell<bool>,
    /// Where the app in focus was in the last picture. `None` when that picture had something moving
    /// or on top of the grid: the next one is drawn whole.
    lit: Cell<Option<D2D_RECT_F>>,
    /// The page the screen left, the one it shows, and since when.
    turn: Cell<(usize, usize, std::time::Instant)>,
    arrow: Option<i8>,
    /// The side of the screen the mouse is near (the arrow of that side shows).
    edge: Option<i8>,
    /// Since when the apps shake (the edit mode), if they do.
    edit: Option<std::time::Instant>,
    /// The page the icons around were loaded for.
    loaded_for: Cell<usize>,
    /// Since when the Launchpad is going out (the picture grows and fades), if it is.
    closing: Cell<Option<std::time::Instant>>,
    /// The picture is still coming in.
    entering: Cell<bool>,
    /// The highlight or the page moves, or stopped and its last picture was not drawn yet.
    sliding: Cell<bool>,
    /// What the empty search field says instead of "Pesquisar", until something is typed.
    notice: Option<&'static str>,
    menu: Option<Menu>,
    cfg: Prefs,
    size: (u32, u32),
    scale: f32,
    /// Drawn through a shared reference: what it shows borrows the rest of the state.
    canvas: RefCell<Canvas>,
    glass: Option<Glass>,
}

/// The button is down on an app: a click if it comes up in place, a drag if it moves.
struct Press {
    source: Source,
    down: (f32, f32),
    at: (f32, f32),
    dragging: bool,
}

/// The options, open: of the app in a slot, or of the empty part of the screen.
struct Menu {
    slot: Option<usize>,
    /// Where the click was (for the menu of the empty part).
    at: (f32, f32),
    id: String,
    items: Vec<menu::Item>,
    hover: Option<usize>,
    /// The new name being typed.
    naming: Option<String>,
    /// How wide each square is: enough for the longest name.
    cell: f32,
}

/// What comes after a step of the animations.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Frame {
    More,
    /// Only the apps shake (the edit mode): small and slow, 30 steps a second are enough.
    Shake,
    Still,
    /// The Launchpad finished going out.
    Gone,
}

/// What a new picture is for.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Change {
    All,
    /// The caret of the search field blinked.
    Caret,
    /// Another app has the focus, or something is still moving.
    Glow,
}

/// The menu has this many squares in a row.
const COLUMNS: usize = 3;

#[derive(Clone, Copy)]
enum Source {
    /// A tile of the grid (a slot, or a result of the search).
    Tile(usize),
    /// An app inside the open folder.
    Member(usize),
    /// The empty background: a click closes, a drag to the side turns the page.
    Page,
}

/// Moves of the mouse smaller than this (in units of 1.0 scale) are still a click.
const DRAG: f32 = 8.0;
/// The drag waits this long at the edge of the screen before it turns the page.
const FLIP_MS: u32 = 650;
const TIMER_FLIP: usize = 1;
const TIMER_HOLD: usize = 5;
/// Runs once, a while after something big was let go (the whole screen, the blur of the menu):
/// the card is still using it at that moment, and only gives the memory back if it is told again
/// after it is done. Measured: 4.5 MB more come back, and it takes 1 ms.
const TIMER_REST: usize = 6;
const REST_MS: u32 = 1500;
const HOLD_MS: u32 = 550;
/// The picture comes in over this long, drawn by the card.
const FADE_MS: f32 = 190.0;
/// Going out is quicker than coming in.
const CLOSE_MS: f32 = 190.0;
/// How much bigger the picture is when it is not there (it shrinks to its size coming in and
/// grows going out), and how blurred, in pixels at 100%.
const ZOOM: f32 = 0.12;
const BLUR: f32 = 14.0;
/// The highlight of the tile in focus slides to the next one in this time.
/// The caret of the search field blinks while the Launchpad is on the screen.
const TIMER_CARET: usize = 4;
const CARET_MS: u32 = 530;
const GLOW_SECS: f32 = 0.09;
/// The steps of the apps that shake: 30 a second. A little less than 1/30 s, because the wait ends
/// at a refresh of the screen and the next one may come just before it.
const SHAKE_APART: std::time::Duration = std::time::Duration::from_millis(30);
const PAGE_MS: f32 = 280.0;

thread_local! {
    static OPEN: RefCell<Option<Open>> = const { RefCell::new(None) };
    /// What waits until nobody is using `OPEN`, in order.
    static LATER: RefCell<VecDeque<Box<dyn FnOnce()>>> = const { RefCell::new(VecDeque::new()) };
}

/// Leaves something for when the state is free (see `settle`): opening a program, or a message
/// that came in the middle of the work.
fn later(f: impl FnOnce() + 'static) {
    LATER.with(|l| l.borrow_mut().push_back(Box::new(f)));
}

/// Somebody up the stack is using the state.
fn in_use() -> bool {
    OPEN.with(|o| o.try_borrow_mut().is_err())
}

/// Does what was left for later, if the state is free.
fn settle() {
    while !in_use() {
        let Some(f) = LATER.with(|l| l.borrow_mut().pop_front()) else {
            return;
        };
        f();
    }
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
        // The icons are made a little after Kraken starts, so the first opening finds them.
        let prefs = Config::load().launchpad;
        let (sw, sh) = unsafe { (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN)) };
        let dpi = unsafe { GetDpiForSystem() } as f32 / 96.0;
        loader::warm(
            view::Layout::new(sw as f32, sh as f32, dpi, &prefs)
                .icon
                .round() as usize,
        );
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
            // Windows gives a hook very little time to answer; a busy computer must not make it late.
            let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST);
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
            if IS_OPEN.load(Ordering::SeqCst) {
                // With the Launchpad open the Windows key never reaches Windows while it is
                // alone: pressed and released with nothing between, it closes the Launchpad
                // and the Start menu has no reason to open. (Letting the press through and
                // masking the release was not enough the second time.)
                if is_win && down {
                    if !WIN_DOWN.swap(true, Ordering::SeqCst) {
                        WIN_WITH_KEY.store(false, Ordering::SeqCst);
                        WIN_KEPT.store(true, Ordering::SeqCst);
                    }
                    if WIN_KEPT.load(Ordering::SeqCst) {
                        return LRESULT(1);
                    }
                } else if is_win {
                    WIN_DOWN.store(false, Ordering::SeqCst);
                    if WIN_KEPT.swap(false, Ordering::SeqCst) {
                        if !WIN_WITH_KEY.load(Ordering::SeqCst) {
                            tell_window();
                        }
                        return LRESULT(1);
                    }
                } else if down && WIN_KEPT.load(Ordering::SeqCst) {
                    // Windows key and another key: a shortcut. Windows gets the key it did not
                    // see, then this one.
                    WIN_WITH_KEY.store(true, Ordering::SeqCst);
                    if hand_over(key.vkCode as u16, key.scanCode as u16, key.flags.0 & 1 != 0) {
                        return LRESULT(1);
                    }
                }
                return unsafe { CallNextHookEx(None, code, wp, lp) };
            }
            if is_win && down {
                if !WIN_DOWN.swap(true, Ordering::SeqCst) {
                    WIN_WITH_KEY.store(false, Ordering::SeqCst);
                }
            } else if is_win {
                WIN_DOWN.store(false, Ordering::SeqCst);
                // If the mask cannot be sent (a program running as administrator in front blocks
                // it), the real release goes on: swallowing it would leave Windows thinking the
                // key is still down.
                if !WIN_WITH_KEY.load(Ordering::SeqCst) && release_masked(key.vkCode as u16) {
                    let hwnd = WINDOW.load(Ordering::SeqCst);
                    // Counted as open from now: opening takes a moment, and a second press of the
                    // key in that moment must not reach Windows.
                    IS_OPEN.store(true, Ordering::SeqCst);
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
                // A release can be lost (the lock screen, another hook): the real state of the
                // keys says if the Windows key is still down.
                let held = |vk: VIRTUAL_KEY| unsafe { GetAsyncKeyState(vk.0 as i32) } < 0;
                if held(VK_LWIN) || held(VK_RWIN) {
                    WIN_WITH_KEY.store(true, Ordering::SeqCst);
                } else {
                    WIN_DOWN.store(false, Ordering::SeqCst);
                }
            }
        }
    }
    unsafe { CallNextHookEx(None, code, wp, lp) }
}

/// Windows would open the Start menu when the Windows key goes up with nothing pressed in
/// between. What the hook sends only arrives after the hook returns, so the real release is
/// held back and this sends, in order: a key nobody uses, down and up, and then the release.
fn release_masked(win: u16) -> bool {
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
        // The Windows keys are "extended" keys: FluidWin sends the release with the flag too.
        key(win, KEYEVENTF_KEYUP | KEYEVENTF_EXTENDEDKEY),
    ];
    let sent = unsafe { SendInput(&keys, size_of::<INPUT>() as i32) };
    sent == keys.len() as u32
}

/// Tells the window that the Windows key was pressed alone.
fn tell_window() {
    let hwnd = WINDOW.load(Ordering::SeqCst);
    if hwnd != 0 {
        unsafe {
            let _ = PostMessageW(Some(HWND(hwnd as *mut _)), WM_TOGGLE, WPARAM(0), LPARAM(0));
        }
    }
}

/// The Windows key was kept from Windows and another key came: sends both, in order, so that
/// the shortcut works. False if they could not be sent (the key then goes on as it is).
fn hand_over(vk: u16, scan: u16, extended: bool) -> bool {
    let key = |vk: u16, scan: u16, flags: KEYBD_EVENT_FLAGS| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: VIRTUAL_KEY(vk),
                wScan: scan,
                dwFlags: flags,
                dwExtraInfo: MARK,
                ..Default::default()
            },
        },
    };
    let flags = if extended {
        KEYEVENTF_EXTENDEDKEY
    } else {
        KEYBD_EVENT_FLAGS(0)
    };
    let keys = [
        key(VK_LWIN.0, 0, KEYEVENTF_EXTENDEDKEY),
        key(vk, scan, flags),
    ];
    let sent = unsafe { SendInput(&keys, size_of::<INPUT>() as i32) };
    if sent == keys.len() as u32 {
        // Windows knows about the key now: its release goes through.
        WIN_KEPT.store(false, Ordering::SeqCst);
        true
    } else {
        false
    }
}

fn toggle(hwnd: HWND) {
    if OPEN.with(|o| o.borrow().is_some()) {
        // Going out already: a second press ends it now.
        if OPEN.with(|o| {
            o.borrow()
                .as_ref()
                .is_some_and(|s| s.closing.get().is_some())
        }) {
            close();
        } else {
            leave();
        }
    } else {
        // A game in full screen keeps its keys.
        let busy = unsafe { SHQueryUserNotificationState() }
            .is_ok_and(|s| s == QUNS_RUNNING_D3D_FULL_SCREEN);
        if busy {
            IS_OPEN.store(false, Ordering::SeqCst);
        } else if let Err(e) = open(hwnd) {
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
    photo::take(hwnd, mi.rcMonitor);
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
    let cfg = Config::load().launchpad;
    let apps = apps::installed();
    let mut slots = arrange::load(&apps);
    if !cfg.folders {
        slots = arrange::flatten(slots);
    }
    let mut state = Open {
        apps,
        slots,
        query: String::new(),
        folder: None,
        inside: 0,
        press: None,
        shown: Cell::new(None),
        fresh: Cell::new(false),
        caret: Cell::new(true),
        halo: Cell::new(None),
        on_screen: Cell::new(false),
        lit: Cell::new(None),
        turn: Cell::new((0, 0, std::time::Instant::now())),
        arrow: None,
        edge: None,
        edit: None,
        loaded_for: Cell::new(0),
        closing: Cell::new(None),
        entering: Cell::new(cfg.animation),
        sliding: Cell::new(false),
        notice: None,
        menu: None,
        cfg,
        focus: 0,
        size: (w, h),
        scale,
        canvas: RefCell::new(canvas),
        glass,
    };
    if let Some(id) = custom::take_show() {
        state.show(&id);
    }
    state.draw(Change::All)?;
    state.fade(if state.cfg.animation { 0.0 } else { 1.0 });
    OPEN.with(|o| *o.borrow_mut() = Some(state));
    IS_OPEN.store(true, Ordering::SeqCst);
    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOW);
        pace::run(hwnd, WM_FRAME);
        SetTimer(Some(hwnd), TIMER_CARET, CARET_MS, None);
        take_front(hwnd);
        let _ = SetFocus(Some(hwnd));
    }
    OPEN.with(|o| {
        if let Some(s) = o.borrow().as_ref() {
            s.ask_neighbours();
        }
    });
    Ok(())
}

/// Hides the window and lets go of everything: the list, the icons and the picture.
fn close() {
    let hwnd = WINDOW.load(Ordering::SeqCst);
    IS_OPEN.store(false, Ordering::SeqCst);
    loader::forget();
    // Out of the cell first: hiding the window sends messages that look at it.
    let was = OPEN.with(|o| o.borrow_mut().take());
    if hwnd != 0 {
        pace::rest(HWND(hwnd as *mut _));
        unsafe {
            let _ = ShowWindow(HWND(hwnd as *mut _), SW_HIDE);
        }
    }
    if was.is_some() {
        drop(was);
        Gpu::rest();
        rest_soon();
    }
}

/// Gives back to the card, once, what it cannot let go of right now.
fn rest_soon() {
    let hwnd = WINDOW.load(Ordering::SeqCst);
    if hwnd != 0 {
        unsafe { SetTimer(Some(HWND(hwnd as *mut _)), TIMER_REST, REST_MS, None) };
    }
}

impl Open {
    fn layout(&self) -> Layout {
        Layout::new(
            self.size.0 as f32,
            self.size.1 as f32,
            self.scale,
            &self.cfg,
        )
    }

    /// How far the picture has come in (0 to 1) and shown so.
    fn fade(&self, t: f32) {
        let ease = 1.0 - (1.0 - t).powi(2);
        self.zoom(ease);
    }

    /// Going out: the same as coming in, the other way round.
    fn fade_out(&self, t: f32) {
        let ease = 1.0 - (1.0 - t).powi(2);
        self.zoom(1.0 - ease);
    }

    /// `here` is 0 when the picture is not there (big, blurred and clear) and 1 when it is.
    fn zoom(&self, here: f32) {
        let (w, h) = self.size;
        let away = 1.0 - here;
        self.canvas.borrow().zoom(
            here,
            1.0 + ZOOM * away,
            BLUR * away * self.scale,
            (w as f32 / 2.0, h as f32 / 2.0),
        );
        if let Some(g) = &self.glass {
            g.set_opacity(here);
        }
    }

    /// The picture of the screen takes the place of the live glass.
    fn freeze(&self, hwnd: HWND, img: &Image) {
        let Some(glass) = &self.glass else {
            return;
        };
        let done = Gpu::shared()
            .and_then(|gpu| gpu::still(&gpu, img))
            .and_then(|picture| glass.freeze(&Composer::new()?, hwnd, &picture));
        if let Err(e) = done {
            info!("launchpad: o fundo ficou ao vivo ({e})");
        }
    }

    /// Everything that moves takes one step, at the pace of the screen. How long each thing takes
    /// is measured by the clock: a faster screen shows more steps, not a faster movement.
    fn next_frame(&self) -> Frame {
        if let Some(since) = self.closing.get() {
            let t = (since.elapsed().as_secs_f32() * 1000.0 / CLOSE_MS).min(1.0);
            self.fade_out(t);
            return if t >= 1.0 { Frame::Gone } else { Frame::More };
        }
        if !self.on_screen.replace(true) {
            self.light();
        }
        let mut more = false;
        if self.entering.get() {
            // Counted from the first step: showing the window takes its time.
            let since = self.shown.get().unwrap_or_else(std::time::Instant::now);
            self.shown.set(Some(since));
            let t = (since.elapsed().as_secs_f32() * 1000.0 / FADE_MS).min(1.0);
            self.fade(t);
            self.entering.set(t < 1.0);
            more |= t < 1.0;
        }
        let fresh = self.fresh.replace(false);
        if fresh || self.sliding.get() || self.edit.is_some() {
            // Asked before drawing: the picture that finds it stopped is the last one, whole.
            let moving = self.turning();
            self.sliding.set(moving);
            let _ = self.draw(if fresh { Change::All } else { Change::Glow });
            more |= moving || self.edit.is_some();
        }
        match (more, self.edit) {
            (true, Some(_)) if !self.entering.get() && !self.sliding.get() => Frame::Shake,
            (true, _) => Frame::More,
            (false, _) => Frame::Still,
        }
    }

    /// A page is still being turned.
    fn turning(&self) -> bool {
        let (left, now, began) = self.turn.get();
        self.cfg.animation && left != now && began.elapsed().as_secs_f32() * 1000.0 < PAGE_MS
    }

    /// The mouse over a tile puts it in focus. Says what has to be drawn again, if anything.
    fn hover(&mut self, x: f32, y: f32) -> Option<Change> {
        if self.menu.is_some() {
            let over = self.menu_item_at(x, y);
            let changed = self.menu.as_ref().is_some_and(|m| m.hover != over);
            if let Some(m) = self.menu.as_mut() {
                m.hover = over;
            }
            return changed.then_some(Change::All);
        }
        if self.folder.is_some() {
            return None;
        }
        let l = self.layout();
        let w = self.size.0 as f32;
        let zone = 150.0 * self.scale;
        let edge = if x < zone {
            Some(-1)
        } else if x > w - zone {
            Some(1)
        } else {
            None
        };
        let over = l.arrow_at(x, y, w);
        let arrows = (edge != self.edge || over != self.arrow).then_some(Change::All);
        (self.edge, self.arrow) = (edge, over);
        // While the apps shake the one under the mouse is not "in focus": nothing is lit.
        if self.edit.is_some() {
            return arrows;
        }
        let per = l.per_page();
        let items = self.count();
        let first = self.focus.min(items.saturating_sub(1)) / per * per;
        if let Some(n) = l.tile_at(x, y).filter(|n| first + n < items)
            && first + n != self.focus
            && over.is_none()
        {
            self.focus = first + n;
            return arrows.or(Some(Change::Glow));
        }
        arrows
    }

    fn searching(&self) -> bool {
        !self.query.is_empty()
    }

    /// How many tiles the grid shows now.
    fn count(&self) -> usize {
        if self.searching() {
            apps::filter(&self.apps, &self.query).len()
        } else {
            self.slots.len()
        }
    }

    fn members(&self) -> &[usize] {
        match self.folder.and_then(|f| self.slots.get(f)) {
            Some(Slot::Folder(f)) => &f.apps,
            _ => &[],
        }
    }

    fn folder_layout(&self) -> FolderLayout {
        let (w, h) = self.size;
        FolderLayout::new(w as f32, h as f32, self.scale, self.members().len())
    }

    fn save(&self) {
        arrange::save(&self.apps, &self.slots);
    }

    /// The line around the app in focus goes to where the last picture says.
    fn light(&self) {
        let secs = if self.cfg.animation { GLOW_SECS } else { 0.0 };
        self.canvas
            .borrow_mut()
            .light(&self.layout(), self.halo.get(), secs);
    }

    /// Draws again only the part that `change` touches, if the rest of the picture is still.
    fn draw(&self, change: Change) -> windows::core::Result<()> {
        let (w, h) = self.size;
        let focus = self.focus.min(self.count().saturating_sub(1));
        let per = self.layout().per_page();
        let at = focus / per;
        let (mut left, mut now, mut began) = self.turn.get();
        if now != at {
            (left, now, began) = (now, at, std::time::Instant::now());
            self.turn.set((left, now, began));
        }
        let slid = (began.elapsed().as_secs_f32() * 1000.0 / PAGE_MS).min(1.0);
        let slide = (self.cfg.animation && left != now && slid < 1.0).then(|| Slide {
            from: left,
            t: 1.0 - (1.0 - slid).powi(3),
        });
        let found;
        let tiles: Vec<Tile> = if self.searching() {
            found = apps::filter(&self.apps, &self.query);
            found.iter().map(|a| Tile::App(a)).collect()
        } else {
            self.slots.iter().map(|s| tile_of(&self.apps, s)).collect()
        };
        let folder = self.folder.and_then(|i| match self.slots.get(i)? {
            Slot::Folder(f) => Some(FolderView {
                name: &f.name,
                apps: f.apps.iter().map(|&a| &self.apps[a]).collect(),
                focus: self.inside,
                hole: self.press.as_ref().and_then(|p| match p.source {
                    Source::Member(m) => Some(m),
                    Source::Tile(_) | Source::Page => None,
                }),
            }),
            Slot::App(_) => None,
        });
        let drag = self.press.as_ref().filter(|p| p.dragging).and_then(|p| {
            let ghost = match p.source {
                Source::Tile(i) => tiles.get(i).map(|t| clone_tile(t))?,
                Source::Member(m) => Tile::App(&self.apps[*self.members().get(m)?]),
                Source::Page => return None,
            };
            let from = match p.source {
                Source::Tile(i) => Some(i),
                Source::Member(_) | Source::Page => None,
            };
            Some(Drag {
                ghost,
                at: p.at,
                hole: from,
                target: from
                    .and_then(|f| self.target_at(p.at.0, p.at.1, f))
                    .map(|(i, d)| {
                        let per = self.layout().per_page();
                        (i - i / per * per, d)
                    }),
            })
        });
        let v = View {
            tiles: &tiles,
            query: &self.query,
            notice: self.notice,
            focus,
            slide,
            arrow: self.arrow,
            edge: self.edge,
            jiggle: self.edit.map(|t| t.elapsed().as_secs_f32()),
            menu: self.menu_view(),
            caret: self.caret.get(),
            cfg: &self.cfg,
            glass: self.glass.is_some(),
            drag,
            folder,
        };
        let still = v.slide.is_none()
            && v.jiggle.is_none()
            && v.menu.is_none()
            && v.drag.is_none()
            && v.folder.is_none();
        let l = self.layout();
        let lit = still.then(|| l.lit(focus % per));
        self.halo
            .set((still && !tiles.is_empty()).then_some(focus % per));
        // What changes is the name of the app that had the focus and of the one that has it.
        let part = match (change, self.lit.get(), lit) {
            (Change::Caret, Some(_), Some(_)) => Some(l.search),
            (Change::Glow, Some(before), Some(now)) => Some(view::both(before, now)),
            _ => None,
        };
        if change != Change::Caret || part.is_none() {
            self.lit.set(lit);
        }
        let mut canvas = self.canvas.borrow_mut();
        // The line around the app is not part of this picture: if the names do not follow the
        // focus, there is nothing to draw again.
        let same = change == Change::Glow && part.is_some() && self.cfg.names != Names::Focus;
        let drawn = if same {
            Ok(())
        } else {
            canvas.draw(w, h, &v, part)
        };
        if drawn.is_err() {
            self.lit.set(None);
        }
        drop(canvas);
        if self.on_screen.get() {
            self.light();
        }
        // What was missing is asked of the thread of the icons, the page on the screen first.
        let wish = self.canvas.borrow_mut().take_wish();
        loader::want(WINDOW.load(Ordering::SeqCst), wish, true);
        drawn
    }

    /// Where a drop at (x, y) would land: the slot under it and what would happen.
    fn target_at(&self, x: f32, y: f32, from: usize) -> Option<(usize, Drop)> {
        let l = self.layout();
        let per = l.per_page();
        let page = self.focus.min(self.count().saturating_sub(1)) / per;
        let n = l.tile_at(x, y)?;
        let slot = page * per + n;
        if slot >= self.slots.len() {
            // The empty part of the grid after the last one: it goes last.
            return Some((self.slots.len(), Drop::Before));
        }
        let fx = (x - (l.origin.0 + (n % l.cols) as f32 * l.tile.0)) / l.tile.0;
        let moving_folder = matches!(self.slots.get(from), Some(Slot::Folder(_)));
        let mark = if moving_folder || !self.cfg.folders {
            if fx < 0.5 { Drop::Before } else { Drop::After }
        } else if slot == from {
            return None;
        } else if fx < 0.25 {
            Drop::Before
        } else if fx > 0.75 {
            Drop::After
        } else {
            Drop::Merge
        };
        (slot != from).then_some((slot, mark))
    }

    /// Opens the options of the app in the slot, next to its tile.
    fn open_menu(&mut self, slot: usize) {
        let Some(&Slot::App(a)) = self.slots.get(slot) else {
            return;
        };
        let id = self.apps[a].id.clone();
        self.focus = slot;
        let items = menu::items_for(&id);
        self.menu = Some(Menu {
            slot: Some(slot),
            at: (0.0, 0.0),
            cell: self.menu_cell(&items),
            items,
            id,
            hover: None,
            naming: None,
        });
        self.press = None;
        rest_soon();
    }

    fn menu_cell(&self, items: &[menu::Item]) -> f32 {
        let names: Vec<&str> = items.iter().map(|i| i.label()).collect();
        self.canvas.borrow().menu_cell(&names, COLUMNS)
    }

    /// The options of the empty part of the screen, where the click was.
    fn open_empty_menu(&mut self, at: (f32, f32)) {
        self.menu = Some(Menu {
            slot: None,
            at,
            id: String::new(),
            cell: self.menu_cell(&menu::EMPTY),
            items: menu::EMPTY.to_vec(),
            hover: None,
            naming: None,
        });
        self.press = None;
    }

    /// Where the menu and each of its squares are: three in a row. Next to the app if it fits,
    /// else to its left, and always inside the screen. While a name is typed there are no
    /// squares, only the field.
    fn menu_places(&self, m: &Menu) -> (D2D_RECT_F, Vec<D2D_RECT_F>) {
        let rect = kraken_dock::gpu::rect;
        use kraken_dock::menu::{PAD, TILE, TILE_GAP};
        let s = self.scale;
        // The sizes of the menu of the taskbar, in a bigger unit.
        let u = view::menu_unit(s);
        let (pad, gap, cell_w, cell_h) = (PAD * u, TILE_GAP * u, m.cell, TILE * u);
        let n = if m.naming.is_some() { 0 } else { m.items.len() };
        let rows = n.div_ceil(COLUMNS).max(1) as f32;
        let w = 2.0 * pad + COLUMNS as f32 * cell_w + (COLUMNS - 1) as f32 * gap;
        let h = 2.0 * pad + rows * cell_h + (rows - 1.0) * gap;
        let (sw, sh) = (self.size.0 as f32, self.size.1 as f32);
        let (left, top) = match m.slot {
            Some(slot) => {
                let l = self.layout();
                let tile = l.tile_rect(slot % l.per_page());
                let left = if tile.right + w + 8.0 * s < sw {
                    tile.right
                } else {
                    tile.left - w - 8.0 * s
                };
                (left, tile.top + 14.0 * s)
            }
            None => m.at,
        };
        let left = left.min(sw - w - 8.0 * s).max(8.0 * s);
        let top = top.min(sh - h - 8.0 * s).max(8.0 * s);
        let places = (0..n)
            .map(|i| {
                let (col, row) = ((i % COLUMNS) as f32, (i / COLUMNS) as f32);
                rect(
                    left + pad + col * (cell_w + gap),
                    top + pad + row * (cell_h + gap),
                    cell_w,
                    cell_h,
                )
            })
            .collect();
        (rect(left, top, w, h), places)
    }

    fn menu_view(&self) -> Option<MenuView> {
        let m = self.menu.as_ref()?;
        let (panel, places) = self.menu_places(m);
        Some(MenuView {
            panel,
            entries: m
                .items
                .iter()
                .zip(places)
                .map(|(i, at)| MenuEntry {
                    glyph: i.glyph(),
                    label: i.label(),
                    danger: i.danger(),
                    at,
                })
                .collect(),
            hover: m.hover,
            naming: m.naming.clone(),
            over_tile: m.slot.is_some(),
        })
    }

    /// The square under the point, if the menu is there.
    fn menu_item_at(&self, x: f32, y: f32) -> Option<usize> {
        let m = self.menu.as_ref()?;
        let (_, places) = self.menu_places(m);
        places
            .iter()
            .position(|r| x >= r.left && x <= r.right && y >= r.top && y <= r.bottom)
    }

    /// A click while the options are open: on a square it runs, anywhere else it closes them.
    /// True if the Launchpad should close.
    fn menu_click(&mut self, x: f32, y: f32) -> bool {
        let item = self.menu_item_at(x, y);
        if let Some(m) = self.menu.as_ref() {
            // While a name is typed a click inside the panel does nothing.
            let p = self.menu_places(m).0;
            if m.naming.is_some() && x >= p.left && x <= p.right && y >= p.top && y <= p.bottom {
                return false;
            }
        }
        match item {
            Some(i) => self.choose(i),
            None => {
                self.menu = None;
                false
            }
        }
    }

    /// The square `i` was chosen. True if the Launchpad should close.
    fn choose(&mut self, i: usize) -> bool {
        let Some(mut m) = self.menu.take() else {
            return false;
        };
        let Some(&item) = m.items.get(i) else {
            return false;
        };
        match item {
            // More squares in the same place.
            menu::Item::Edit => {
                m.items = menu::EDIT.to_vec();
                m.cell = self.menu_cell(&m.items);
                m.hover = None;
                self.menu = Some(m);
                false
            }
            menu::Item::Rename => {
                m.naming = self
                    .apps
                    .iter()
                    .find(|a| a.id == m.id)
                    .map(|a| a.name.clone());
                self.menu = Some(m);
                false
            }
            _ => self.run_item(item, &m.id),
        }
    }

    /// Does what a square of the menu says. True if the Launchpad should close.
    fn run_item(&mut self, item: menu::Item, id: &str) -> bool {
        match item {
            menu::Item::Hide => {
                if let Some(a) = self.apps.iter().position(|a| a.id == id) {
                    self.hide_app(a);
                }
                false
            }
            menu::Item::Arrange => {
                self.enter_edit();
                false
            }
            menu::Item::ChangeIcon => {
                pick_file(custom::Pick::Icon(id.to_string()));
                true
            }
            menu::Item::AddShortcut => {
                pick_file(custom::Pick::Shortcut);
                true
            }
            menu::Item::Original => {
                custom::reset_icon(id);
                custom::set_name(id, "");
                loader::discard(id);
                self.canvas.borrow_mut().forget_icon(id);
                self.reload(Some(id));
                false
            }
            menu::Item::SortByName => {
                self.sort_by_name();
                false
            }
            menu::Item::FindNew => {
                self.find_new();
                false
            }
            _ => {
                let id = id.to_string();
                later(move || menu::run(item, &id));
                menu::closes(item)
            }
        }
    }

    /// Reads the list again and keeps the arrangement; `show` gets the focus.
    fn reload(&mut self, show: Option<&str>) {
        self.apps = apps::installed();
        let mut slots = arrange::load(&self.apps);
        if !self.cfg.folders {
            slots = arrange::flatten(slots);
        }
        self.slots = slots;
        self.folder = None;
        self.press = None;
        self.focus = self.focus.min(self.count().saturating_sub(1));
        if let Some(id) = show {
            self.show(id);
        }
    }

    /// Puts in focus the tile of the app `id` (or the folder it is in).
    fn show(&mut self, id: &str) {
        let apps = &self.apps;
        let is = |a: &usize| apps[*a].id == id;
        let at = self.slots.iter().position(|s| match s {
            Slot::App(a) => is(a),
            Slot::Folder(f) => f.apps.iter().any(is),
        });
        if let Some(at) = at {
            self.focus = at;
        }
    }

    fn sort_by_name(&mut self) {
        let apps = &self.apps;
        self.slots.sort_by_cached_key(|s| match s {
            Slot::App(a) => apps[*a].name.to_lowercase(),
            Slot::Folder(f) => f.name.to_lowercase(),
        });
        self.save();
    }

    /// Asks Windows for the list again, in case its notice of a new program was missed, and
    /// shows the first one that was not here. The hidden ones stay hidden.
    fn find_new(&mut self) {
        let before: std::collections::HashSet<String> =
            self.apps.iter().map(|a| a.id.clone()).collect();
        let _ = std::fs::remove_file(apps::cache_path());
        self.reload(None);
        let new = self
            .apps
            .iter()
            .find(|a| !before.contains(&a.id))
            .map(|a| a.id.clone());
        match new {
            Some(id) => self.show(&id),
            None => self.notice = Some("Nenhum app novo"),
        }
    }

    /// The app goes from the list now (and stays out: the choice is kept in a file).
    fn hide_app(&mut self, a: usize) {
        let id = &self.apps[a].id;
        if custom::is_shortcut(id) {
            custom::remove_shortcut(id);
        } else {
            menu::hide(id);
        }
        self.apps.remove(a);
        let slots = std::mem::take(&mut self.slots);
        let shift = |i: usize| if i > a { i - 1 } else { i };
        self.slots = slots
            .into_iter()
            .filter_map(|s| match s {
                Slot::App(i) if i == a => None,
                Slot::App(i) => Some(Slot::App(shift(i))),
                Slot::Folder(mut f) => {
                    f.apps.retain(|&i| i != a);
                    f.apps.iter_mut().for_each(|i| *i = shift(*i));
                    match f.apps.len() {
                        0 => None,
                        1 => Some(Slot::App(f.apps[0])),
                        _ => Some(Slot::Folder(f)),
                    }
                }
            })
            .collect();
        self.folder = None;
        self.press = None;
        self.focus = self.focus.min(self.count().saturating_sub(1));
        self.save();
    }

    /// The apps start to shake: they can be moved, and the button on each hides it.
    fn enter_edit(&mut self) {
        if self.edit.is_some() {
            return;
        }
        self.edit = Some(std::time::Instant::now());
        self.menu = None;
        let hwnd = WINDOW.load(Ordering::SeqCst);
        if hwnd != 0 {
            pace::run(HWND(hwnd as *mut _), WM_FRAME);
        }
    }

    /// Asks for the icons of the pages next to this one, after the ones that are needed now.
    fn ask_neighbours(&self) {
        let l = self.layout();
        let per = l.per_page();
        let page = self.focus.min(self.slots.len().saturating_sub(1)) / per;
        let (from, to) = (
            (page.saturating_sub(1)) * per,
            ((page + 2) * per).min(self.slots.len()),
        );
        let mut ids: Vec<&str> = Vec::new();
        for slot in self.slots.get(from..to).unwrap_or_default() {
            match slot {
                Slot::App(a) => ids.push(&self.apps[*a].id),
                Slot::Folder(f) => {
                    ids.extend(f.apps.iter().take(4).map(|&a| self.apps[a].id.as_str()))
                }
            }
        }
        // The size of the icons of the grid; the ones of a folder are drawn smaller and load on
        // their own.
        let size = l.icon.round() as usize;
        let more = self.canvas.borrow_mut().ask_more(&ids, size);
        loader::want(WINDOW.load(Ordering::SeqCst), more, false);
    }

    fn open_app(&self, app: usize) {
        let name = custom::parsing_name(&self.apps[app].id);
        later(move || actions::ask_explorer(&name));
    }

    /// Enter or a click on the tile in focus. True if an app was opened.
    fn activate(&mut self) -> bool {
        let focus = self.focus.min(self.count().saturating_sub(1));
        if self.searching() {
            let found = apps::filter(&self.apps, &self.query);
            let Some(app) = found.get(focus) else {
                return false;
            };
            let name = custom::parsing_name(&app.id);
            later(move || actions::ask_explorer(&name));
            return self.cfg.close_on_open;
        }
        match self.slots.get(focus) {
            Some(&Slot::App(a)) => {
                self.open_app(a);
                self.cfg.close_on_open
            }
            Some(Slot::Folder(_)) => {
                self.folder = Some(focus);
                self.inside = 0;
                false
            }
            None => false,
        }
    }

    fn open_member(&self) -> bool {
        let Some(&a) = self.members().get(self.inside) else {
            return false;
        };
        self.open_app(a);
        self.cfg.close_on_open
    }

    fn go_to(&mut self, focus: usize) {
        self.focus = focus.min(self.count().saturating_sub(1));
    }

    fn key(&mut self, key: VIRTUAL_KEY) -> bool {
        self.caret.set(true);
        if let Some(m) = self.menu.as_mut() {
            if m.naming.is_some() {
                match key {
                    VK_ESCAPE => self.menu = None,
                    VK_BACK => {
                        if let Some(n) = m.naming.as_mut() {
                            n.pop();
                        }
                    }
                    VK_RETURN => {
                        if let Some(m) = self.menu.take() {
                            custom::set_name(&m.id, m.naming.as_deref().unwrap_or(""));
                            self.reload(Some(&m.id));
                        }
                    }
                    _ => {}
                }
                return false;
            }
            let last = m.items.len() - 1;
            let step = |h: Option<usize>, by: isize| {
                Some(h.map_or(0, |h| (h as isize + by).clamp(0, last as isize) as usize))
            };
            match key {
                VK_ESCAPE => self.menu = None,
                VK_LEFT => m.hover = step(m.hover, -1),
                VK_RIGHT => m.hover = step(m.hover, 1),
                VK_UP => m.hover = step(m.hover, -(COLUMNS as isize)),
                VK_DOWN => m.hover = step(m.hover, COLUMNS as isize),
                VK_RETURN => {
                    if let Some(i) = m.hover {
                        return self.choose(i);
                    }
                }
                _ => {}
            }
            return false;
        }
        if self.edit.is_some() && key == VK_ESCAPE {
            self.edit = None;
            return false;
        }
        if self.folder.is_some() {
            let cols = self.folder_layout().cols();
            let per = self.folder_layout().per_page();
            let last = self.members().len().saturating_sub(1);
            match key {
                VK_ESCAPE => self.folder = None,
                VK_RETURN => return self.open_member(),
                VK_BACK => self.rename(None),
                VK_LEFT => self.inside = self.inside.saturating_sub(1),
                VK_RIGHT => self.inside = (self.inside + 1).min(last),
                VK_UP => self.inside = self.inside.saturating_sub(cols),
                VK_DOWN => self.inside = (self.inside + cols).min(last),
                VK_PRIOR => self.inside = self.inside.saturating_sub(per),
                VK_NEXT => self.inside = (self.inside + per).min(last),
                _ => {}
            }
            return false;
        }
        let cols = self.layout().cols;
        let per = self.layout().per_page();
        match key {
            VK_ESCAPE => {
                if self.query.is_empty() {
                    return true;
                }
                self.query.clear();
                self.focus = 0;
            }
            VK_RETURN => return self.activate(),
            VK_BACK => {
                self.query.pop();
                self.focus = 0;
            }
            VK_LEFT => self.go_to(self.focus.saturating_sub(1)),
            VK_RIGHT => self.go_to(self.focus + 1),
            VK_UP => self.go_to(self.focus.saturating_sub(cols)),
            VK_DOWN => self.go_to(self.focus + cols),
            VK_PRIOR => self.go_to(self.focus.saturating_sub(per)),
            VK_NEXT => self.go_to(self.focus + per),
            _ => {}
        }
        false
    }

    /// A letter: goes to the search, or to the name of the folder that is open.
    fn typed(&mut self, c: char) {
        self.caret.set(true);
        self.notice = None;
        if let Some(m) = self.menu.as_mut() {
            // Only the new name takes letters while the options are open.
            if let Some(n) = m.naming.as_mut().filter(|n| n.chars().count() < 40) {
                n.push(c);
            }
            return;
        }
        if self.folder.is_some() {
            self.rename(Some(c));
        } else {
            self.query.push(c);
            self.focus = 0;
        }
    }

    fn rename(&mut self, add: Option<char>) {
        if let Some(Slot::Folder(f)) = self.folder.and_then(|i| self.slots.get_mut(i)) {
            match add {
                Some(c) if f.name.chars().count() < 40 => f.name.push(c),
                Some(_) => {}
                None => {
                    f.name.pop();
                }
            }
            self.save();
        }
    }

    fn page(&mut self, by: isize) {
        let per = self.layout().per_page();
        let page = (self.focus / per) as isize + by;
        self.go_to(page.max(0) as usize * per);
    }

    fn press_at(&mut self, x: f32, y: f32) -> bool {
        if self.menu.is_some() {
            return self.menu_click(x, y);
        }
        let down = Some(Press {
            source: Source::Tile(0),
            down: (x, y),
            at: (x, y),
            dragging: false,
        });
        if self.folder.is_some() {
            let fl = self.folder_layout();
            let n = self.members().len();
            if let Some(i) = fl.tile_at(x, y, n, self.inside / fl.per_page()) {
                self.inside = i;
                self.press = down.map(|p| Press {
                    source: Source::Member(i),
                    ..p
                });
            } else if !fl.contains(x, y) {
                self.folder = None;
            }
            return false;
        }
        let l = self.layout();
        let per = l.per_page();
        let items = self.count();
        let first = self.focus.min(items.saturating_sub(1)) / per * per;
        // Shaking: the button on the corner of an app hides it.
        if self.edit.is_some() && !self.searching() {
            for n in 0..per.min(items.saturating_sub(first)) {
                if matches!(self.slots.get(first + n), Some(Slot::App(_))) && l.badge_at(x, y, n) {
                    if let Some(&Slot::App(a)) = self.slots.get(first + n) {
                        self.hide_app(a);
                    }
                    return false;
                }
            }
        }
        if self.cfg.arrows
            && let Some(side) = l.arrow_at(x, y, self.size.0 as f32)
            && (self.edge == Some(side))
        {
            let there = if side < 0 {
                first > 0
            } else {
                first + per < items
            };
            if there {
                self.page(side as isize);
                return false;
            }
        }
        if let Some(n) = l.tile_at(x, y).filter(|n| first + n < items) {
            self.focus = first + n;
            self.press = down.map(|p| Press {
                source: Source::Tile(first + n),
                ..p
            });
            return false;
        }
        if let Some(p) = l.dot_at(x, y, self.size.0 as f32, items.div_ceil(per)) {
            self.go_to(p * per);
            return false;
        }
        // The empty part of the screen: a click closes it, like in the other Launchpad, and a
        // drag to the side turns the page.
        self.press = down.map(|p| Press {
            source: Source::Page,
            ..p
        });
        false
    }

    /// A click that began and ended on the empty background closes, but not on the search field.
    fn empty_click(&self, x: f32, y: f32) -> bool {
        let field = self.layout().search;
        !(x >= field.left && x <= field.right && y >= field.top && y <= field.bottom)
    }

    fn moved(&mut self, x: f32, y: f32) {
        let scale = self.scale;
        let searching = self.searching();
        let Some(p) = &mut self.press else {
            return;
        };
        p.at = (x, y);
        let background = matches!(p.source, Source::Page);
        if !p.dragging
            && (!searching || background)
            && (x - p.down.0).hypot(y - p.down.1) > DRAG * scale
        {
            p.dragging = true;
        }
    }

    fn released(&mut self, x: f32, y: f32) -> bool {
        let Some(p) = self.press.take() else {
            return false;
        };
        if !p.dragging {
            // Shaking: a tap on an app does not open it, and one on the background ends it.
            if self.edit.is_some() {
                match p.source {
                    Source::Tile(i) => self.focus = i,
                    Source::Page => self.edit = None,
                    Source::Member(_) => {}
                }
                return false;
            }
            return match p.source {
                Source::Tile(i) => {
                    self.focus = i;
                    self.activate()
                }
                Source::Member(i) => {
                    self.inside = i;
                    self.open_member()
                }
                // A click on the empty background closes, except on the search field.
                Source::Page => self.empty_click(x, y),
            };
        }
        match p.source {
            Source::Tile(from) => {
                let per = self.layout().per_page();
                if let Some((to, mark)) = self.target_at(x, y, from) {
                    let at = match mark {
                        Drop::Merge => arrange::merge(&mut self.slots, from, to),
                        Drop::Before => Some(arrange::reorder(&mut self.slots, from, to)),
                        Drop::After => Some(arrange::reorder(&mut self.slots, from, to + 1)),
                    };
                    if let Some(at) = at {
                        self.focus = at;
                        self.save();
                    }
                } else {
                    self.focus = self.focus.min(per * (self.count().div_ceil(per)));
                }
            }
            Source::Page => {
                let dx = x - p.down.0;
                if dx.abs() > 60.0 * self.scale {
                    self.page(if dx < 0.0 { 1 } else { -1 });
                }
            }
            Source::Member(pos) => {
                if !self.folder_layout().contains(x, y)
                    && let Some(f) = self.folder
                    && let Some(at) = arrange::take_out(&mut self.slots, f, pos)
                {
                    self.folder = None;
                    self.focus = at;
                    self.save();
                }
            }
        }
        false
    }

    /// While an app is held at the edge of the screen the page turns.
    fn flip(&mut self) {
        let Some(p) = self.press.as_ref().filter(|p| p.dragging) else {
            return;
        };
        let edge = 60.0 * self.scale;
        let x = p.at.0;
        if self.folder.is_some() {
            return;
        }
        if x < edge {
            self.page(-1);
        } else if x > self.size.0 as f32 - edge {
            self.page(1);
        }
    }
}

fn tile_of<'a>(apps: &'a [App], slot: &'a Slot) -> Tile<'a> {
    match slot {
        Slot::App(a) => Tile::App(&apps[*a]),
        Slot::Folder(f) => Tile::Folder {
            name: &f.name,
            apps: f.apps.iter().map(|&a| &apps[a]).collect(),
        },
    }
}

fn clone_tile<'a>(t: &Tile<'a>) -> Tile<'a> {
    match t {
        Tile::App(a) => Tile::App(a),
        Tile::Folder { name, apps } => Tile::Folder {
            name,
            apps: apps.clone(),
        },
    }
}

/// Runs `f` on the open Launchpad, draws, and closes it if `f` says it is over.
fn act(f: impl FnOnce(&mut Open) -> bool) {
    act_on(Change::All, f);
}

/// The same, when `f` only changes one thing in the picture.
fn act_on(change: Change, f: impl FnOnce(&mut Open) -> bool) {
    let done = OPEN.with(|o| {
        let mut o = o.borrow_mut();
        let Some(state) = o.as_mut() else {
            return false;
        };
        let done = f(state);
        if !done {
            if let Err(e) = state.draw(change) {
                info!("launchpad: não desenhou ({e})");
            }
            // Frames only come while a page is being turned.
            let hwnd = WINDOW.load(Ordering::SeqCst);
            if state.turning() && hwnd != 0 {
                state.sliding.set(true);
                pace::run(HWND(hwnd as *mut _), WM_FRAME);
            }
            // A new page: its neighbours load while it is looked at.
            if !state.searching() && hwnd != 0 {
                let per = state.layout().per_page();
                let page = state.focus.min(state.slots.len().saturating_sub(1)) / per;
                if page != state.loaded_for.get() {
                    state.loaded_for.set(page);
                    state.ask_neighbours();
                }
            }
        }
        done
    });
    if done {
        leave();
    }
}

fn point(lp: LPARAM) -> (f32, f32) {
    (
        (lp.0 & 0xFFFF) as i16 as f32,
        ((lp.0 >> 16) & 0xFFFF) as i16 as f32,
    )
}

/// Brings the window to the front even when another program, like the Start menu, has it:
/// Windows only allows that to the thread that owns the front window, so this joins its input
/// for the moment it takes.
fn take_front(hwnd: HWND) {
    unsafe {
        if SetForegroundWindow(hwnd).as_bool() {
            return;
        }
        let front = GetForegroundWindow();
        let theirs = GetWindowThreadProcessId(front, None);
        let ours = GetCurrentThreadId();
        if theirs != 0 && theirs != ours {
            let _ = AttachThreadInput(ours, theirs, true);
            let _ = SetForegroundWindow(hwnd);
            let _ = AttachThreadInput(ours, theirs, false);
        }
        if GetForegroundWindow() != hwnd {
            info!("launchpad: não conseguiu ficar na frente");
        }
    }
}

/// The file window takes the front, so the Launchpad goes; when it is done it comes back.
fn pick_file(what: custom::Pick) {
    custom::pick(what, || {
        let hwnd = WINDOW.load(Ordering::SeqCst);
        if hwnd != 0 && !IS_OPEN.load(Ordering::SeqCst) {
            unsafe {
                let _ = PostMessageW(Some(HWND(hwnd as *mut _)), WM_TOGGLE, WPARAM(0), LPARAM(0));
            }
        }
    });
}

fn pressing() -> bool {
    OPEN.with(|o| o.borrow().as_ref().is_some_and(|s| s.press.is_some()))
}

/// Windows can call this again while it is still at work: some calls (opening an app as
/// administrator is one) run a message loop of their own inside, and the mouse goes on moving. The
/// state is then in use, and touching it brought the whole of Kraken down.
unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if in_use() {
        return postpone(hwnd, msg, wp, lp);
    }
    let answer = handle(hwnd, msg, wp, lp);
    settle();
    answer
}

/// A message in the middle of the work. The ones that say something wait for their turn; a move of
/// the mouse or a timer comes again by itself.
fn postpone(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_MOUSEMOVE | WM_TIMER => LRESULT(0),
        // The next one only comes if this one was taken.
        WM_FRAME => {
            pace::taken(hwnd);
            LRESULT(0)
        }
        WM_ACTIVATE if wp.0 & 0xFFFF != WA_INACTIVE as usize => unsafe {
            DefWindowProcW(hwnd, msg, wp, lp)
        },
        WM_TOGGLE | WM_ICON | WM_PHOTO | WM_ACTIVATE | WM_DISPLAYCHANGE | WM_KEYDOWN | WM_CHAR
        | WM_LBUTTONDOWN | WM_LBUTTONUP | WM_RBUTTONUP | WM_MOUSEWHEEL => {
            later(move || {
                handle(hwnd, msg, wp, lp);
            });
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
}

fn handle(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_TOGGLE => {
            toggle(hwnd);
            return LRESULT(0);
        }
        WM_ACTIVATE if wp.0 & 0xFFFF == WA_INACTIVE as usize => {
            leave();
            return LRESULT(0);
        }
        WM_DISPLAYCHANGE => {
            close();
            return LRESULT(0);
        }
        WM_KEYDOWN => {
            let key = VIRTUAL_KEY(wp.0 as u16);
            act(|s| s.key(key));
            return LRESULT(0);
        }
        WM_CHAR => {
            if let Some(c) = char::from_u32(wp.0 as u32).filter(|c| !c.is_control()) {
                act(|s| {
                    s.typed(c);
                    false
                });
            }
            return LRESULT(0);
        }
        WM_MOUSEWHEEL => {
            let delta = ((wp.0 >> 16) as u16 as i16) / 120;
            act(|s| {
                if s.folder.is_some() {
                    let per = s.folder_layout().per_page();
                    let last = s.members().len().saturating_sub(1);
                    s.inside = if delta < 0 {
                        (s.inside + per).min(last)
                    } else {
                        s.inside.saturating_sub(per)
                    };
                } else {
                    s.page(if delta < 0 { 1 } else { -1 });
                }
                false
            });
            return LRESULT(0);
        }
        WM_LBUTTONDOWN => {
            let (x, y) = point(lp);
            unsafe { SetCapture(hwnd) };
            act(|s| s.press_at(x, y));
            let hold = OPEN.with(|o| {
                o.borrow().as_ref().is_some_and(|s| {
                    s.cfg.hold != Hold::Nothing
                        && s.edit.is_none()
                        && s.press
                            .as_ref()
                            .is_some_and(|p| matches!(p.source, Source::Tile(_)))
                })
            });
            if hold {
                unsafe { SetTimer(Some(hwnd), TIMER_HOLD, HOLD_MS, None) };
            }
            return LRESULT(0);
        }
        WM_MOUSEMOVE => {
            if pressing() {
                let (x, y) = point(lp);
                let started = OPEN.with(|o| {
                    o.borrow()
                        .as_ref()
                        .is_some_and(|s| s.press.as_ref().is_some_and(|p| p.dragging))
                });
                act(|s| {
                    s.moved(x, y);
                    false
                });
                if !started {
                    let now = OPEN.with(|o| {
                        o.borrow()
                            .as_ref()
                            .is_some_and(|s| s.press.as_ref().is_some_and(|p| p.dragging))
                    });
                    if now {
                        unsafe { SetTimer(Some(hwnd), TIMER_FLIP, FLIP_MS, None) };
                    }
                }
            } else {
                // Without a button down, the tile under the mouse takes the highlight; the
                // picture is only drawn again when that changes.
                let (x, y) = point(lp);
                let changed = OPEN.with(|o| o.borrow_mut().as_mut().and_then(|s| s.hover(x, y)));
                if let Some(change) = changed {
                    act_on(change, |_| false);
                }
            }
            return LRESULT(0);
        }
        WM_RBUTTONUP => {
            let (x, y) = point(lp);
            act(|s| {
                if s.menu.is_some() {
                    s.menu = None;
                } else if s.folder.is_none() && !s.searching() {
                    let l = s.layout();
                    let per = l.per_page();
                    let first = s.focus.min(s.count().saturating_sub(1)) / per * per;
                    match l.tile_at(x, y).filter(|n| first + n < s.count()) {
                        Some(n) => s.open_menu(first + n),
                        None => s.open_empty_menu((x, y)),
                    }
                }
                false
            });
            return LRESULT(0);
        }
        WM_TIMER if wp.0 == TIMER_HOLD => {
            unsafe {
                let _ = KillTimer(Some(hwnd), TIMER_HOLD);
            }
            act(|s| {
                let held = s.press.as_ref().and_then(|p| match p.source {
                    Source::Tile(i) if !p.dragging => Some(i),
                    _ => None,
                });
                if let Some(i) = held
                    && !s.searching()
                    && s.folder.is_none()
                {
                    match s.cfg.hold {
                        Hold::Menu => s.open_menu(i),
                        Hold::Edit => s.enter_edit(),
                        Hold::Nothing => {}
                    }
                }
                false
            });
            return LRESULT(0);
        }
        WM_PHOTO => {
            // The box always comes back to us, open or not.
            let img = unsafe { Box::from_raw(lp.0 as *mut Image) };
            if photo::is_current(wp.0) {
                OPEN.with(|o| {
                    if let Some(s) = o.borrow().as_ref() {
                        s.freeze(hwnd, &img);
                    }
                });
            }
            return LRESULT(0);
        }
        WM_ICON => {
            // The box always comes back to us, open or not.
            let ready = unsafe { Box::from_raw(lp.0 as *mut loader::Ready) };
            OPEN.with(|o| {
                if let Some(s) = o.borrow().as_ref()
                    && s.canvas.borrow_mut().receive(*ready)
                {
                    s.fresh.set(true);
                    pace::run(hwnd, WM_FRAME);
                }
            });
            return LRESULT(0);
        }
        WM_LBUTTONUP => {
            let (x, y) = point(lp);
            unsafe {
                let _ = ReleaseCapture();
                let _ = KillTimer(Some(hwnd), TIMER_FLIP);
                let _ = KillTimer(Some(hwnd), TIMER_HOLD);
            }
            act(|s| s.released(x, y));
            return LRESULT(0);
        }
        WM_FRAME => {
            pace::taken(hwnd);
            match OPEN.with(|o| o.borrow().as_ref().map(Open::next_frame)) {
                Some(Frame::More) => pace::calm(hwnd, false),
                Some(Frame::Shake) => pace::apart(hwnd, SHAKE_APART),
                Some(Frame::Still) | None => pace::rest(hwnd),
                Some(Frame::Gone) => close(),
            }
            return LRESULT(0);
        }
        WM_TIMER if wp.0 == TIMER_CARET => {
            let open = OPEN.with(|o| {
                let o = o.borrow();
                let Some(s) = o.as_ref() else {
                    return false;
                };
                s.caret.set(!s.caret.get());
                let _ = s.draw(Change::Caret);
                true
            });
            if !open {
                unsafe {
                    let _ = KillTimer(Some(hwnd), TIMER_CARET);
                }
            }
            return LRESULT(0);
        }
        WM_TIMER if wp.0 == TIMER_REST => {
            unsafe {
                let _ = KillTimer(Some(hwnd), TIMER_REST);
            }
            Gpu::rest();
            return LRESULT(0);
        }
        WM_TIMER if wp.0 == TIMER_FLIP => {
            act(|s| {
                s.flip();
                false
            });
            return LRESULT(0);
        }
        WM_ERASEBKGND => return LRESULT(1),
        _ => {}
    }
    unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
}

/// Goes out: the picture grows and fades (it just goes if animations are off). The next press
/// of the key, or any click out, then finds it gone.
fn leave() {
    let hwnd = WINDOW.load(Ordering::SeqCst);
    let animate = OPEN.with(|o| {
        o.borrow().as_ref().is_some_and(|s| {
            if s.cfg.animation && s.closing.get().is_none() {
                s.closing.set(Some(std::time::Instant::now()));
                true
            } else {
                false
            }
        })
    });
    if animate && hwnd != 0 {
        pace::run(HWND(hwnd as *mut _), WM_FRAME);
    } else if OPEN.with(|o| {
        o.borrow()
            .as_ref()
            .is_none_or(|s| s.closing.get().is_none())
    }) {
        close();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::rc::Rc;
    use windows::Win32::UI::WindowsAndMessaging::SendMessageW;

    /// Kraken fell twice with "RefCell already mutably borrowed": the mouse moved while an app was
    /// being opened as administrator, inside `act`.
    #[test]
    fn a_message_in_the_middle_of_the_work_waits_for_its_turn() {
        let hwnd = make_window().unwrap();
        let send = |msg, wp| unsafe { SendMessageW(hwnd, msg, Some(WPARAM(wp)), None) };
        let waiting = || LATER.with(|l| l.borrow().len());
        OPEN.with(|o| {
            let _work = o.borrow_mut();
            for _ in 0..50 {
                send(WM_MOUSEMOVE, 0);
            }
            for timer in [TIMER_CARET, TIMER_HOLD, TIMER_FLIP] {
                send(WM_TIMER, timer);
            }
            send(WM_FRAME, 0);
            assert_eq!(waiting(), 0, "what comes again by itself does not pile up");
            for msg in [
                WM_KEYDOWN,
                WM_CHAR,
                WM_LBUTTONUP,
                WM_RBUTTONUP,
                WM_DISPLAYCHANGE,
            ] {
                send(msg, 0);
            }
            send(WM_ACTIVATE, WA_INACTIVE as usize);
            assert_eq!(waiting(), 6);
            settle();
            assert_eq!(waiting(), 6, "nothing runs while the state is in use");
        });
        // Free again: the next message finds them, and they run (the Launchpad is closed here).
        send(WM_MOUSEMOVE, 0);
        assert_eq!(waiting(), 0);
        unsafe {
            let _ = DestroyWindow(hwnd);
        }
    }

    #[test]
    fn programs_are_opened_with_the_state_free() {
        let free = Rc::new(Cell::new(None));
        let seen = free.clone();
        OPEN.with(|o| {
            let _work = o.borrow_mut();
            later(move || seen.set(Some(!in_use())));
            settle();
            assert_eq!(free.get(), None);
        });
        settle();
        assert_eq!(free.get(), Some(true));
    }
}
