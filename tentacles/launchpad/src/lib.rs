//! The Launchpad: a screen of blurred glass that covers the monitor and shows every app of the
//! Start menu. The Windows key opens it (and closes it); typing filters the apps at once, the
//! first result is in focus and Enter opens it. Closed it keeps nothing: no list, no icons, no
//! swap chain, and it costs no processor, because it only wakes with the Windows key.

mod apps;
mod arrange;
mod ears;
mod icon;
mod menu;
mod view;

use std::cell::{Cell, RefCell};
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};

use apps::App;
use arrange::Slot;
use kraken_core::config::{Config, Hold, Launchpad as Prefs};
use kraken_core::win::WideStr;
use kraken_core::{Tentacle, info};
use kraken_dock::actions;
use kraken_dock::glass::{Composer, Glass};
use kraken_dock::gpu::Gpu;
use view::{
    Canvas, Drag, Drop, FolderLayout, FolderView, Glow, Layout, MenuView, Slide, Tile, View,
};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::{
    AttachThreadInput, GetCurrentThread, GetCurrentThreadId, SetThreadPriority,
    THREAD_PRIORITY_HIGHEST,
};
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, ReleaseCapture,
    SendInput, SetCapture, SetFocus, VIRTUAL_KEY, VK_BACK, VK_DOWN, VK_ESCAPE, VK_LEFT, VK_LWIN,
    VK_NEXT, VK_PRIOR, VK_RETURN, VK_RIGHT, VK_RWIN, VK_UP,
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
    slots: Vec<Slot>,
    query: String,
    /// The tile in focus (among the ones shown).
    focus: usize,
    /// The slot of the folder that is open, and the app in focus inside it.
    folder: Option<usize>,
    inside: usize,
    press: Option<Press>,
    /// When the picture started to come in.
    shown: std::time::Instant,
    /// The highlight: the tile it leaves, the one it goes to, and since when.
    glow: Cell<(Option<usize>, usize, std::time::Instant)>,
    caret: Cell<bool>,
    /// The page the screen left, the one it shows, and since when.
    turn: Cell<(usize, usize, std::time::Instant)>,
    arrow: Option<i8>,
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

/// The options of the app in slot `slot`, open.
struct Menu {
    slot: usize,
    id: String,
    items: Vec<menu::Item>,
    hover: Option<usize>,
}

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
const HOLD_MS: u32 = 550;
/// The picture comes in over this long, drawn by the card; the timer only runs meanwhile.
const TIMER_FADE: usize = 2;
const FADE_MS: f32 = 180.0;
/// The highlight of the tile in focus slides to the next one in this time.
const TIMER_GLOW: usize = 3;
/// The caret of the search field blinks while the Launchpad is on the screen.
const TIMER_CARET: usize = 4;
const CARET_MS: u32 = 530;
const GLOW_MS: f32 = 150.0;
const PAGE_MS: f32 = 280.0;
const FADE_STEP_MS: u32 = 16;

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
        key(win, KEYEVENTF_KEYUP),
    ];
    let sent = unsafe { SendInput(&keys, size_of::<INPUT>() as i32) };
    sent == keys.len() as u32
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
        shown: std::time::Instant::now(),
        glow: Cell::new((None, 0, std::time::Instant::now())),
        caret: Cell::new(true),
        turn: Cell::new((0, 0, std::time::Instant::now())),
        arrow: None,
        menu: None,
        cfg,
        focus: 0,
        size: (w, h),
        scale,
        canvas: RefCell::new(canvas),
        glass,
    };
    state.draw()?;
    state.fade(if state.cfg.animation { 0.0 } else { 1.0 });
    // Counted from here: drawing the first page took its time.
    state.shown = std::time::Instant::now();
    OPEN.with(|o| *o.borrow_mut() = Some(state));
    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOW);
        if OPEN.with(|o| o.borrow().as_ref().is_some_and(|s| s.cfg.animation)) {
            SetTimer(Some(hwnd), TIMER_FADE, FADE_STEP_MS, None);
        }
        SetTimer(Some(hwnd), TIMER_CARET, CARET_MS, None);
        take_front(hwnd);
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
        Layout::new(
            self.size.0 as f32,
            self.size.1 as f32,
            self.scale,
            &self.cfg,
        )
    }

    /// How far the picture has come in (0 to 1) and shown so.
    fn fade(&self, t: f32) {
        let ease = 1.0 - (1.0 - t).powi(3);
        self.canvas
            .borrow()
            .fade(ease, (1.0 - ease) * 18.0 * self.scale);
        if let Some(g) = &self.glass {
            g.set_opacity(ease);
        }
    }

    /// The highlight is still sliding from one tile to the other.
    fn glowing(&self) -> bool {
        self.cfg.animation
            && (self.glow.get().2.elapsed().as_secs_f32() * 1000.0 < GLOW_MS
                || self.turn.get().2.elapsed().as_secs_f32() * 1000.0 < PAGE_MS)
    }

    /// The mouse over a tile puts it in focus. True if the focus changed.
    fn hover(&mut self, x: f32, y: f32) -> bool {
        if self.menu.is_some() {
            let over = self.menu_item_at(x, y);
            let changed = self.menu.as_ref().is_some_and(|m| m.hover != over);
            if let Some(m) = self.menu.as_mut() {
                m.hover = over;
            }
            return changed;
        }
        if self.folder.is_some() {
            return false;
        }
        let l = self.layout();
        let over = l.arrow_at(x, y, self.size.0 as f32);
        if over != self.arrow {
            self.arrow = over;
            return true;
        }
        let per = l.per_page();
        let items = self.count();
        let first = self.focus.min(items.saturating_sub(1)) / per * per;
        match l.tile_at(x, y).filter(|n| first + n < items) {
            Some(n) if first + n != self.focus => {
                self.focus = first + n;
                true
            }
            _ => false,
        }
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

    fn draw(&self) -> windows::core::Result<()> {
        let (w, h) = self.size;
        let focus = self.focus.min(self.count().saturating_sub(1));
        let (mut from, mut to, mut since) = self.glow.get();
        if to != focus {
            (from, to, since) = (Some(to), focus, std::time::Instant::now());
            self.glow.set((from, to, since));
        }
        let per = self.layout().per_page();
        let at = focus / per;
        let (mut left, mut now, mut began) = self.turn.get();
        if now != at {
            (left, now, began) = (now, at, std::time::Instant::now());
            self.turn.set((left, now, began));
        }
        let slid = (began.elapsed().as_secs_f32() * 1000.0 / PAGE_MS).min(1.0);
        let slide = (self.cfg.animation && slid < 1.0).then(|| Slide {
            from: left,
            t: 1.0 - (1.0 - slid).powi(3),
        });
        let t = if self.cfg.animation {
            (since.elapsed().as_secs_f32() * 1000.0 / GLOW_MS).min(1.0)
        } else {
            1.0
        };
        let glow = Glow {
            from: from.filter(|_| t < 1.0),
            t: 1.0 - (1.0 - t).powi(3),
        };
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
            focus,
            glow,
            slide,
            arrow: self.arrow,
            menu: self.menu_view(),
            caret: self.caret.get(),
            cfg: &self.cfg,
            glass: self.glass.is_some(),
            drag,
            folder,
        };
        self.canvas.borrow_mut().draw(w, h, &v)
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
        self.menu = Some(Menu {
            slot,
            items: menu::items_for(&id),
            id,
            hover: None,
        });
        self.press = None;
    }

    /// Where the menu is: right of the tile if it fits, else left; inside the screen.
    fn menu_geometry(
        &self,
        m: &Menu,
    ) -> (windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F, f32) {
        let l = self.layout();
        let s = self.scale;
        let tile = l.tile_rect(m.slot % l.per_page());
        let item_h = 38.0 * s;
        let (w, h) = (270.0 * s, m.items.len() as f32 * item_h + 12.0 * s);
        let (sw, sh) = (self.size.0 as f32, self.size.1 as f32);
        let left = if tile.right + w + 8.0 * s < sw {
            tile.right
        } else {
            (tile.left - w - 8.0 * s).max(8.0 * s)
        };
        let top = (tile.top + 14.0 * s).min(sh - h - 8.0 * s).max(8.0 * s);
        (kraken_dock::gpu::rect(left, top, w, h), item_h)
    }

    fn menu_view(&self) -> Option<MenuView> {
        let m = self.menu.as_ref()?;
        let l = self.layout();
        let t = l.tile_rect(m.slot % l.per_page());
        let pad = 6.0 * self.scale;
        let (rect, item_h) = self.menu_geometry(m);
        Some(MenuView {
            tile: kraken_dock::gpu::rect(
                t.left + pad,
                t.top + pad / 2.0,
                l.tile.0 - 2.0 * pad,
                (l.icon + 70.0 * self.scale).min(l.tile.1 - pad),
            ),
            rect,
            item_h,
            labels: m.items.iter().map(|i| i.label()).collect(),
            hover: m.hover,
        })
    }

    /// The item under the point, if the menu is there.
    fn menu_item_at(&self, x: f32, y: f32) -> Option<usize> {
        let m = self.menu.as_ref()?;
        let (r, item_h) = self.menu_geometry(m);
        if x < r.left || x > r.right || y < r.top + 6.0 * self.scale {
            return None;
        }
        let i = ((y - r.top - 6.0 * self.scale) / item_h) as usize;
        (i < m.items.len()).then_some(i)
    }

    /// A click while the options are open: on an item it runs, anywhere else it closes them.
    /// True if the Launchpad should close.
    fn menu_click(&mut self, x: f32, y: f32) -> bool {
        let item = self.menu_item_at(x, y);
        let Some(m) = self.menu.take() else {
            return false;
        };
        match item {
            Some(i) => menu::run(m.items[i], &m.id),
            None => false,
        }
    }

    fn open_app(&self, app: usize) {
        actions::ask_explorer(&format!(r"shell:AppsFolder\{}", self.apps[app].id));
    }

    /// Enter or a click on the tile in focus. True if an app was opened.
    fn activate(&mut self) -> bool {
        let focus = self.focus.min(self.count().saturating_sub(1));
        if self.searching() {
            let found = apps::filter(&self.apps, &self.query);
            let Some(app) = found.get(focus) else {
                return false;
            };
            actions::ask_explorer(&format!(r"shell:AppsFolder\{}", app.id));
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
            let last = m.items.len() - 1;
            match key {
                VK_ESCAPE => self.menu = None,
                VK_UP => m.hover = Some(m.hover.map_or(last, |h| h.saturating_sub(1))),
                VK_DOWN => m.hover = Some(m.hover.map_or(0, |h| (h + 1).min(last))),
                VK_RETURN => {
                    if let Some(i) = m.hover {
                        let (item, id) = (m.items[i], m.id.clone());
                        self.menu = None;
                        return menu::run(item, &id);
                    }
                }
                _ => {}
            }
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
        if self.cfg.arrows
            && let Some(side) = l.arrow_at(x, y, self.size.0 as f32)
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
    let done = OPEN.with(|o| {
        let mut o = o.borrow_mut();
        let Some(state) = o.as_mut() else {
            return false;
        };
        let done = f(state);
        if !done {
            if let Err(e) = state.draw() {
                info!("launchpad: não desenhou ({e})");
            }
            // The timer only runs while the highlight is moving.
            let hwnd = WINDOW.load(Ordering::SeqCst);
            if state.glowing() && hwnd != 0 {
                unsafe { SetTimer(Some(HWND(hwnd as *mut _)), TIMER_GLOW, FADE_STEP_MS, None) };
            }
        }
        done
    });
    if done {
        close();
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

fn pressing() -> bool {
    OPEN.with(|o| o.borrow().as_ref().is_some_and(|s| s.press.is_some()))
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
                    s.cfg.hold == Hold::Menu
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
                let changed = OPEN.with(|o| o.borrow_mut().as_mut().is_some_and(|s| s.hover(x, y)));
                if changed {
                    act(|_| false);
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
                    if let Some(n) = l.tile_at(x, y).filter(|n| first + n < s.count()) {
                        s.open_menu(first + n);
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
                    s.open_menu(i);
                }
                false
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
        WM_TIMER if wp.0 == TIMER_FADE => {
            let over = OPEN.with(|o| {
                let o = o.borrow();
                let Some(s) = o.as_ref() else {
                    return true;
                };
                let t = (s.shown.elapsed().as_secs_f32() * 1000.0 / FADE_MS).min(1.0);
                s.fade(t);
                t >= 1.0
            });
            if over {
                unsafe {
                    let _ = KillTimer(Some(hwnd), TIMER_FADE);
                }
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
                let _ = s.draw();
                true
            });
            if !open {
                unsafe {
                    let _ = KillTimer(Some(hwnd), TIMER_CARET);
                }
            }
            return LRESULT(0);
        }
        WM_TIMER if wp.0 == TIMER_GLOW => {
            let moving = OPEN.with(|o| {
                let o = o.borrow();
                let Some(s) = o.as_ref() else {
                    return false;
                };
                let _ = s.draw();
                s.glowing()
            });
            if !moving {
                unsafe {
                    let _ = KillTimer(Some(hwnd), TIMER_GLOW);
                }
            }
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
