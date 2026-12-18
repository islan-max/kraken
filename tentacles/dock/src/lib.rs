//! Dock tentacle: replaces the Windows taskbar with one at the bottom of every monitor.

pub mod actions;
pub mod apps;
mod audio;
pub mod duo;
pub mod ears;
pub mod glass;
pub mod gpu;
pub mod icons;
mod jumplist;
pub mod marks;
pub mod menu;
mod minimize;
pub mod monitors;
mod order;
pub mod pins;
pub mod power;
mod preview;
pub mod progress;
pub mod render;
pub mod set;
pub mod settings;
mod taskbar;

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::time::{Duration, Instant};

use kraken_core::config::{self, Hide, Motion, Shortcut};
use kraken_core::win::WideStr;
use kraken_core::{Tentacle, info};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute};
use windows::Win32::Graphics::Gdi::{
    CombineRgn, CreateRectRgn, DeleteObject, GetMonitorInfoW, HMONITOR, MONITOR_DEFAULTTONEAREST,
    MONITORINFO, MonitorFromPoint, MonitorFromWindow, RGN_OR, ScreenToClient, SetWindowRgn,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBD_EVENT_FLAGS, KEYBDINPUT,
    KEYEVENTF_KEYUP, ReleaseCapture, SendInput, SetCapture, TME_LEAVE, TRACKMOUSEEVENT,
    TrackMouseEvent, VIRTUAL_KEY, VK_CONTROL, VK_LWIN, VK_MENU, VK_RWIN, VK_SHIFT,
};
use windows::Win32::UI::WindowsAndMessaging::*;

use apps::AppGroup;
use icons::IconCache;
use render::{IconView, Metrics, Theme};
use taskbar::NativeTaskbar;

pub use actions::focus;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

const CLASS: &str = "KrakenDock";
const TIMER_SOON: usize = 3;
/// Looks again after a window opened: some get their title late, and only then they count.
const SOON_MS: [u32; 3] = [150, 1000, 3000];
const TIMER_SCREENS: usize = 90;
const SCREENS_MS: u32 = 300;
// Timings measured on MyDockFinder (2026-12-14): it shows ~250 ms after the mouse reaches the
// edge and slides in over ~150 ms, slowing down at the end; it hides ~200 ms after the mouse
// leaves, almost at once. The hover zoom is nearly instant.
/// Stiffness of the spring that brings the dock up, and of the softer one that takes it away
/// (it is there after about 4.7 / stiffness seconds).
const SPRING_IN: f32 = 32.0;
const SPRING_OUT: f32 = 7.5;
/// From here down nothing of the dock is seen any more: the slide is over.
const GONE: f32 = 0.93;
const ZOOM_SECS: f32 = 0.13;
const PREVIEW_DELAY: Duration = Duration::from_millis(350);
const VOLUME_HINT: Duration = Duration::from_millis(1200);
/// An icon hops while its app opens, and once when the app wants attention.
const HOP_SECS: f32 = 0.78;
/// Hops after the window of a new app shows up, and the most it waits for one.
const HOPS_OPENED: u32 = 2;
const HOPS_WAITING: u32 = 10;
/// The hidden dock comes up this long to show the app that just opened.
const PEEK: Duration = Duration::from_millis(2300);
/// The icon under the mouse lights up for a moment and fades (measured on MyDockFinder).
const GLOW_HOLD: Duration = Duration::from_millis(380);
const GLOW_SECS: f32 = 0.045;
/// Posted by the keyboard hook: wParam = position (1–9), lParam = 1 when Shift is held.
const WM_APP_HOTKEY: u32 = WM_APP + 1;
/// Posted by the pacer thread once per screen refresh while something moves.
const WM_APP_FRAME: u32 = WM_APP + 2;
/// Positions of the keyboard hook that are not an app.
const KEY_PANEL: usize = 100;
const KEY_SHOW: usize = 101;
const KEY_POWER: usize = 102;

static ANIMATING: AtomicBool = AtomicBool::new(false);
static CALM: AtomicBool = AtomicBool::new(false);
static FRAME_PENDING: AtomicBool = AtomicBool::new(false);
static FRAME_HWND: AtomicIsize = AtomicIsize::new(0);
static PACER: OnceLock<std::thread::Thread> = OnceLock::new();

// Menu command ids.
const CMD_CLOSE: usize = 10;
const CMD_KILL: usize = 11;
const CMD_ADMIN: usize = 12;
const CMD_LOCATION: usize = 13;
const CMD_PIN: usize = 14;
const CMD_TASKMGR: usize = 20;
const CMD_SETTINGS: usize = 21;
const CMD_QUIT: usize = 22;
const CMD_OPEN: usize = 23;
const CMD_RESTART: usize = 24;
/// App tasks use ids from here on.
const CMD_TASK: usize = 100;

/// One dock window, bound to one monitor.
struct DockWin {
    hwnd: HWND,
    monitor: HMONITOR,
    /// Permanent id of the screen.
    screen: String,
    mon_rect: RECT,
    scale: f32,
    metrics: Metrics,
    groups: Vec<AppGroup>,
    /// Order of the apps as shown (exe paths), kept stable while apps come and go.
    order: Vec<String>,
    hover: Option<usize>,
    hover_since: Instant,
    tracking: bool,
    /// Window currently on screen.
    shown: bool,
    /// Size of the last drawing and where the dock sits when fully visible.
    size: (i32, i32),
    pos: (i32, i32),
    /// 0.0 = fully visible, 1.0 = fully hidden below the screen edge.
    slide: f32,
    hidden_target: bool,
    /// The mouse touched the bottom edge: stay visible while it is over the dock.
    revealed: bool,
    /// Since when the mouse is at the bottom edge, and since when it left the revealed dock.
    edge_since: Option<Instant>,
    leave_since: Option<Instant>,
    press: Option<(usize, i32)>,
    dragging: bool,
    /// Mouse x in the window for the hover wave, and how open the wave is (0–1).
    mouse_x: Option<f32>,
    zoom: f32,
    /// Icon positions (left x, size) and panel (left x, width) of the last drawing.
    slots: Vec<(f32, f32)>,
    panel: (f32, f32),
    /// Live blur of what is behind the panel.
    glass: Option<glass::Glass>,
    /// What the window shows on the GPU.
    surface: Option<gpu::Surface>,
    /// Window behind the dock with its shadow.
    shadow_hwnd: HWND,
    shadow: Option<gpu::Shadow>,
    /// Flash of each icon the mouse entered, fading by itself.
    glow: HashMap<String, f32>,
    /// Icon whose menu is open.
    menu_on: Option<String>,
    /// Size of the window on screen, and the area that takes clicks.
    win_size: (i32, i32),
    region: Vec<i32>,
    /// Needs a new frame at the next screen refresh.
    dirty: bool,
    volume_hint: Option<(String, f32, Instant)>,
    /// Shape of the mark under each icon.
    marks: HashMap<String, marks::Live>,
    /// A mark on it moves all the time.
    beating: bool,
    /// Speed of the slide.
    slide_v: f32,
    /// The icons changed places during this press.
    moved: bool,
    /// Clicked: no previews until the mouse goes to another icon.
    quiet: bool,
    /// Stays up until then to show an app that just opened.
    peek: Option<Instant>,
    /// The apps were read at least once (what was already open is not news).
    ready: bool,
    /// It changed while nobody could see it.
    stale: bool,
    /// Where the shadow's window was last put.
    shadow_at: Option<(i32, i32, (i32, i32))>,
}

impl DockWin {
    /// Hidden, and not about to come back.
    fn resting(&self) -> bool {
        self.hidden_target && self.slide == 1.0
    }

    /// Something here ends by itself after a time, even if the mouse rests.
    fn waiting(&self) -> bool {
        self.peek.is_some()
            || self.volume_hint.is_some()
            || self.leave_since.is_some()
            || (self.edge_since.is_some() && !self.revealed)
            || (self.shown && self.beating)
            || (self.hover.is_some() && self.hover_since.elapsed() < PREVIEW_DELAY * 2)
            || (self.slide - self.hidden_target as u8 as f32).abs() > f32::EPSILON
    }
}

/// An icon hopping since `start`, for `hops` jumps.
struct Hop {
    start: Instant,
    hops: u32,
}

impl Hop {
    fn new(hops: u32) -> Self {
        Hop {
            start: Instant::now(),
            hops,
        }
    }

    /// Height now, 0–1, or None when it is over.
    fn height(&self) -> Option<f32> {
        let t = self.start.elapsed().as_secs_f32() / HOP_SECS;
        (t < self.hops as f32).then(|| {
            let x = t.fract();
            4.0 * x * (1.0 - x)
        })
    }
}

struct State {
    docks: Vec<DockWin>,
    icons: IconCache,
    taskbar: NativeTaskbar,
    taskbar_created: u32,
    shell_hook: u32,
    config_changed: u32,
    /// Windows asking for attention, and since when.
    attention: HashMap<isize, Instant>,
    /// Icons hopping, by executable.
    hops: HashMap<String, Hop>,
    /// Window in front (the one that owns it, when it is a dialog).
    focused: isize,
    /// The beats of the marks count from here.
    born: Instant,
    menu_open: bool,
    kb_hook: Option<HHOOK>,
    /// Tells the dock when a window starts to minimize.
    min_hook: Option<windows::Win32::UI::Accessibility::HWINEVENTHOOK>,
    theme: render::Theme,
    /// The graphics card (None until the first drawing, or after it was lost).
    gpu: Option<gpu::Gpu>,
    /// None when Windows could not give us one: the panels get a plain colour.
    composer: Option<glass::Composer>,
}

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
    static LAST_FRAME: Cell<Option<Instant>> = const { Cell::new(None) };
    /// How many times the windows were looked at again since the last one opened.
    static SOON: Cell<usize> = const { Cell::new(0) };
    static SCREENS: RefCell<monitors::Changes> = const { RefCell::new(monitors::Changes::new()) };
}

pub struct Dock;

impl Dock {
    pub fn new() -> Self {
        Dock
    }
}

impl Default for Dock {
    fn default() -> Self {
        Self::new()
    }
}

impl Tentacle for Dock {
    fn name(&self) -> &'static str {
        "dock"
    }

    fn enable(&mut self) -> windows::core::Result<()> {
        settings::reload();
        register_class()?;
        preview::register_class();
        let taskbar_created =
            unsafe { RegisterWindowMessageW(WideStr::new("TaskbarCreated").pcwstr()) };
        let shell_hook = unsafe { RegisterWindowMessageW(WideStr::new("SHELLHOOK").pcwstr()) };
        let config_changed =
            unsafe { RegisterWindowMessageW(WideStr::new(config::CHANGED).pcwstr()) };
        let kb_hook =
            unsafe { SetWindowsHookExW(WH_KEYBOARD_LL, Some(keyboard_hook), None, 0) }.ok();
        STATE.with(|s| {
            *s.borrow_mut() = Some(State {
                docks: Vec::new(),
                icons: IconCache::default(),
                taskbar: NativeTaskbar::new(),
                taskbar_created,
                shell_hook,
                config_changed,
                attention: HashMap::new(),
                hops: HashMap::new(),
                focused: root_of(unsafe { GetForegroundWindow() }),
                born: Instant::now(),
                menu_open: false,
                kb_hook,
                min_hook: unsafe {
                    let h = windows::Win32::UI::Accessibility::SetWinEventHook(
                        EVENT_SYSTEM_MINIMIZESTART,
                        EVENT_SYSTEM_MINIMIZESTART,
                        None,
                        Some(on_minimize),
                        0,
                        0,
                        WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
                    );
                    (!h.is_invalid()).then_some(h)
                },
                theme: read_theme(),
                gpu: None,
                composer: glass::Composer::new()
                    .inspect_err(|e| info!("barra de tarefas: sem vidro ({e})"))
                    .ok(),
            })
        });
        pins::load();
        order::load();
        rebuild_docks();
        with_state(|st| st.taskbar.hide());
        minimize::take_over();
        progress::start(marks_changed);
        ears::listen(on_beat);
        info!("barra de tarefas ligada");
        Ok(())
    }

    fn disable(&mut self) {
        ears::forget(on_beat);
        preview::close();
        progress::stop();
        let docks: Vec<HWND> = with_state(|st| {
            st.taskbar.restore();
            if let Some(h) = st.kb_hook.take() {
                unsafe {
                    let _ = UnhookWindowsHookEx(h);
                }
            }
            if let Some(h) = st.min_hook.take() {
                unsafe {
                    let _ = windows::Win32::UI::Accessibility::UnhookWinEvent(h);
                }
            }
            st.docks
                .drain(..)
                .flat_map(|d| [d.hwnd, d.shadow_hwnd])
                .collect()
        })
        .unwrap_or_default();
        for h in docks {
            unsafe {
                let _ = DeregisterShellHookWindow(h);
                let _ = DestroyWindow(h);
            }
        }
        minimize::give_back();
        STATE.with(|s| *s.borrow_mut() = None);
        info!("barra de tarefas desligada, a do Windows de volta");
    }
}

/// Emergency path for the head's panic hook: brings the native taskbar back.
pub fn restore_native_taskbar() {
    minimize::give_back();
    NativeTaskbar::new().restore();
}

/// Used by `kraken --sair`: tells the running kraken to close cleanly.
pub fn ask_running_to_quit() {
    unsafe {
        if let Ok(h) = FindWindowW(WideStr::new(CLASS).pcwstr(), None) {
            let _ = PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0));
        }
    }
}

/// `kraken --listar`: prints the apps each dock would show and their tasks (for testing).
pub fn print_apps() {
    for (i, m) in monitors::list().into_iter().enumerate() {
        println!(
            "monitor {i}: {} {}x{} (escala {:.2})",
            m.name,
            m.size.0,
            m.size.1,
            scale_of(m.handle)
        );
        for g in apps::groups_on(m.handle) {
            println!(
                "  {} — {} janela(s), volume {:?}",
                g.exe,
                g.windows.len(),
                audio::level(&g)
            );
            for t in jumplist::tasks(&g) {
                if t.separator {
                    println!("      ----");
                } else {
                    println!("      tarefa: {}", t.title);
                }
            }
        }
    }
}

/// `kraken --desenhar <arquivo.bmp> [mouse 0–1] [claro]` (só na versão de teste): desenha a dock do
/// monitor principal num arquivo, com a onda aberta no ponto pedido.
pub fn render_sample(path: &str, mouse: Option<f32>, light: bool) {
    let monitor = unsafe { MonitorFromPoint(POINT::default(), MONITOR_DEFAULTTONEAREST) };
    let scale = scale_of(monitor);
    settings::reload();
    let c = settings::get();
    let style = marks::Style::new(&c);
    let m = Metrics::new(scale, &c.dock);
    let groups = apps::groups_on(monitor);
    let mut cache = IconCache::default();
    let imgs: Vec<_> = groups
        .iter()
        .map(|g| cache.get(&g.exe, m.hover_icon).clone())
        .collect();
    let views: Vec<IconView> = imgs
        .iter()
        .enumerate()
        .map(|(i, big)| IconView {
            exe: &groups[i].exe,
            big,
            mark: {
                let state = match i {
                    0 => marks::State::Focused,
                    1 => marks::State::Progress(progress::NORMAL, 0.6),
                    2 => marks::State::Alert(marks::Alert::Action),
                    _ => marks::State::Open,
                };
                let mut live = marks::Live::at(&state, &style);
                live.step(&state, &style, 10.0);
                state.mark(live, 0.5, &style, ([255, 255, 255], 0.75), [255, 160, 60])
            },
            glow: 0.0,
            pressed: false,
            lift: 0.0,
            volume: None,
        })
        .collect();
    let row = m.layout(views.len(), None, 0.0);
    let (a, b) = (row.panel.0, row.panel.0 + row.panel.1);
    let layout = m.layout(views.len(), mouse.map(|f| a + (b - a) * f), 1.0);
    let theme = Theme::new(light, read_theme().accent, c.dock.clear);
    let (ww, wh) = (layout.w as i32, m.window_height() as i32);
    let Ok(gpu) = gpu::Gpu::new() else {
        eprintln!("sem placa de vídeo");
        return;
    };
    let scene = gpu::Scene {
        m: &m,
        icons: &views,
        layout: &layout,
        theme: &theme,
        glass: false,
    };
    let (cw, ch) = (ww as usize, wh as usize);
    let cpx = match gpu::draw_offscreen(&gpu, cw as u32, ch as u32, &scene) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("falhou: {e}");
            return;
        }
    };
    // BMP with a checker background so transparency shows.
    let mut px = Vec::with_capacity(cw * ch * 4);
    for y in (0..ch).rev() {
        for x in 0..cw {
            let bg = if (x / 12 + y / 12) % 2 == 0 {
                200u32
            } else {
                90
            };
            let o = (y * cw + x) * 4;
            let a = cpx[o + 3] as u32;
            for k in 0..3 {
                px.push((cpx[o + k] as u32 + bg * (255 - a) / 255) as u8);
            }
            px.push(255);
        }
    }
    let mut f = Vec::new();
    let size = 54 + px.len() as u32;
    f.extend_from_slice(b"BM");
    f.extend_from_slice(&size.to_le_bytes());
    f.extend_from_slice(&[0, 0, 0, 0, 54, 0, 0, 0, 40, 0, 0, 0]);
    f.extend_from_slice(&(cw as i32).to_le_bytes());
    f.extend_from_slice(&(ch as i32).to_le_bytes());
    f.extend_from_slice(&[1, 0, 32, 0, 0, 0, 0, 0]);
    f.extend_from_slice(&(px.len() as u32).to_le_bytes());
    f.extend_from_slice(&[0u8; 16]);
    f.extend_from_slice(&px);
    let _ = std::fs::write(path, f);
}

fn with_state<R>(f: impl FnOnce(&mut State) -> R) -> Option<R> {
    STATE.with(|s| s.try_borrow_mut().ok().and_then(|mut b| b.as_mut().map(f)))
}

fn register_class() -> windows::core::Result<()> {
    let name = WideStr::new(CLASS);
    let wc = WNDCLASSEXW {
        cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
        lpfnWndProc: Some(wndproc),
        hInstance: unsafe { GetModuleHandleW(None)? }.into(),
        lpszClassName: name.pcwstr(),
        hCursor: unsafe { LoadCursorW(None, IDC_ARROW)? },
        ..Default::default()
    };
    unsafe { RegisterClassExW(&wc) };
    Ok(())
}

fn monitor_rect(monitor: HMONITOR) -> RECT {
    let mut mi = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    unsafe {
        let _ = GetMonitorInfoW(monitor, &mut mi);
    }
    mi.rcMonitor
}

/// Creates one dock per monitor, destroying the old ones.
fn rebuild_docks() {
    rebuild(false);
}

/// With `quiet` each dock stays up or hidden as it was, and the one of a new screen starts
/// hidden: the screens may change many times in a row, and each time it would come up and leave.
fn rebuild(quiet: bool) {
    let was: Vec<(HMONITOR, bool)> = with_state(|st| {
        let all = st.docks.iter();
        all.map(|d| (d.monitor, d.hidden_target)).collect()
    })
    .unwrap_or_default();
    SCREENS.with(|s| s.borrow_mut().built());
    preview::hide();
    let old: Vec<HWND> = with_state(|st| {
        st.docks
            .drain(..)
            .flat_map(|d| [d.hwnd, d.shadow_hwnd])
            .collect()
    })
    .unwrap_or_default();
    for h in old {
        unsafe {
            let _ = DeregisterShellHookWindow(h);
            let _ = DestroyWindow(h);
        }
    }
    let c = settings::get();
    let class = WideStr::new(CLASS);
    let mut first: Option<HWND> = None;
    for screen in monitors::with_dock(&c.dock) {
        let monitor = screen.handle;
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_NOREDIRECTIONBITMAP | WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE,
                class.pcwstr(),
                WideStr::new("kraken dock").pcwstr(),
                WS_POPUP,
                0,
                0,
                1,
                1,
                None,
                None,
                GetModuleHandleW(None).ok().map(|h| h.into()),
                None,
            )
        };
        let Ok(hwnd) = hwnd else { continue };
        // kraken runs as admin: let `kraken --sair` from a normal terminal close it.
        unsafe {
            let _ = ChangeWindowMessageFilterEx(hwnd, WM_CLOSE, MSGFLT_ALLOW, None);
            // And the settings panel, which runs as the user, tell it to read the choices again.
            let changed = with_state(|st| st.config_changed).unwrap_or_default();
            let _ = ChangeWindowMessageFilterEx(hwnd, changed, MSGFLT_ALLOW, None);
        }
        let shadow_hwnd = unsafe {
            CreateWindowExW(
                WS_EX_NOREDIRECTIONBITMAP
                    | WS_EX_LAYERED
                    | WS_EX_TRANSPARENT
                    | WS_EX_TOOLWINDOW
                    | WS_EX_TOPMOST
                    | WS_EX_NOACTIVATE,
                windows::core::w!("Static"),
                WideStr::new("kraken sombra").pcwstr(),
                WS_POPUP,
                0,
                0,
                1,
                1,
                None,
                None,
                GetModuleHandleW(None).ok().map(|h| h.into()),
                None,
            )
        }
        .unwrap_or_default();
        first.get_or_insert(hwnd);
        let scale = scale_of(monitor);
        let before = was.iter().find(|(m, _)| *m == monitor);
        let hidden = quiet && before.is_none_or(|(_, hidden)| *hidden);
        with_state(|st| {
            st.docks.push(DockWin {
                hwnd,
                monitor,
                mon_rect: monitor_rect(monitor),
                scale,
                metrics: Metrics::new(scale, &c.dock),
                groups: Vec::new(),
                order: order::of(&screen.id),
                screen: screen.id.clone(),
                hover: None,
                hover_since: Instant::now(),
                tracking: false,
                shown: false,
                size: (0, 0),
                pos: (0, 0),
                slide: hidden as u8 as f32,
                hidden_target: hidden,
                revealed: false,
                edge_since: None,
                leave_since: None,
                press: None,
                dragging: false,
                mouse_x: None,
                zoom: 0.0,
                slots: Vec::new(),
                panel: (0.0, 0.0),
                glass: None,
                surface: None,
                shadow_hwnd,
                shadow: None,
                glow: HashMap::new(),
                menu_on: None,
                win_size: (0, 0),
                stale: false,
                shadow_at: None,
                region: Vec::new(),
                dirty: false,
                volume_hint: None,
                marks: HashMap::new(),
                beating: false,
                slide_v: 0.0,
                moved: false,
                quiet: false,
                peek: None,
                ready: false,
            })
        });
    }
    if let Some(h) = first {
        unsafe {
            let _ = RegisterShellHookWindow(h);
        }
    }
    // A frame on its way to a window that is gone never arrives, and nothing would move again.
    FRAME_PENDING.store(false, Ordering::Release);
    refresh_all(true);
    start_anim();
}

/// Makes the docks again when the screens changed and already settled.
fn check_screens(hwnd: HWND) {
    if SCREENS.with(|s| s.borrow_mut().settled()) {
        unsafe {
            let _ = KillTimer(Some(hwnd), TIMER_SCREENS);
        }
        let screens = monitors::list();
        let sizes: Vec<String> = screens
            .iter()
            .map(|m| format!("{}x{}", m.size.0, m.size.1))
            .collect();
        info!(
            "barra de tarefas: refeita, as telas mudaram ({})",
            sizes.join(", ")
        );
        rebuild(true);
    }
}

fn first_dock() -> Option<HWND> {
    with_state(|st| st.docks.first().map(|d| d.hwnd)).flatten()
}

fn scale_of(monitor: HMONITOR) -> f32 {
    let (mut x, mut y) = (96u32, 96u32);
    unsafe {
        let _ = GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut x, &mut y);
    }
    x as f32 / 96.0
}

/// Re-reads the open apps and redraws the docks that changed.
fn refresh_all(force: bool) {
    let c = settings::get();
    let n = with_state(|st| st.docks.len()).unwrap_or(0);
    let is_open = |g: &&AppGroup| !g.windows.is_empty();
    let before: Vec<String> = with_state(|st| {
        let all = st.docks.iter().flat_map(|d| d.groups.iter());
        all.filter(is_open).map(|g| g.exe.clone()).collect()
    })
    .unwrap_or_default();
    for i in 0..n {
        let changed = with_state(|st| {
            let d = &mut st.docks[i];
            if d.dragging {
                return false;
            }
            let mut groups = apps::groups_on(d.monitor);
            pins::add_closed(&mut groups);
            groups.retain(|g| !c.dock.hidden.iter().any(|h| pins::same(h, &g.exe)));
            // Keep the user's order: known apps stay in place, new ones go to the end.
            d.order
                .retain(|e| groups.iter().any(|g| g.exe.eq_ignore_ascii_case(e)));
            let open = groups.iter().map(|g| g.exe.clone());
            for exe in pins::list().into_iter().chain(open) {
                if !d.order.iter().any(|e| e.eq_ignore_ascii_case(&exe)) {
                    d.order.push(exe);
                }
            }
            groups.sort_by_key(|g| d.order.iter().position(|e| e.eq_ignore_ascii_case(&g.exe)));
            order::keep(&d.screen, &d.order);
            let changed = groups != d.groups;
            d.groups = groups;
            if std::mem::replace(&mut d.ready, true) {
                let news = d.groups.iter().filter(is_open);
                for g in news.filter(|g| !before.contains(&g.exe)) {
                    // Already hopping since the click: a few more. Otherwise it starts now.
                    if c.dock.hop_on_open && settings::hop() > 0.0 {
                        let hop = st.hops.entry(g.exe.clone()).or_insert_with(|| Hop::new(0));
                        let done = hop.start.elapsed().as_secs_f32() / HOP_SECS;
                        hop.hops = done as u32 + HOPS_OPENED;
                    }
                    if c.dock.peek {
                        d.peek = Some(Instant::now() + PEEK);
                    }
                }
            }
            changed
        })
        .unwrap_or(false);
        if changed || force {
            paint(i);
            start_anim();
        }
    }
    preview::hide_if_closed();
    // Forget attention requests of windows that are gone.
    with_state(|st| {
        st.attention
            .retain(|&h, _| unsafe { IsWindow(Some(HWND(h as *mut _))) }.as_bool());
        st.taskbar.hide();
    });
    progress::prune();
    progress::keep_in_front();
}

/// A pinned app that is closed hops from the click until its window shows up.
fn hop_while_opening(g: &AppGroup) {
    if settings::get().dock.hop_on_open
        && settings::hop() > 0.0
        && g.windows.is_empty()
        && apps::windows_of(&g.exe).is_empty()
    {
        with_state(|st| st.hops.insert(g.exe.clone(), Hop::new(HOPS_WAITING)));
        start_anim();
    }
}

/// What the mark under an app says now.
fn state_of(attention: &HashMap<isize, Instant>, focused: isize, g: &AppGroup) -> marks::State {
    use marks::State;
    if g.windows.is_empty() {
        return State::Closed;
    }
    if let Some(p) = g.windows.iter().find_map(|&w| progress::of(w)) {
        return State::Progress(p.state, p.value);
    }
    let any = |test: &dyn Fn(isize) -> bool| g.windows.iter().any(|w| test(w.0 as isize));
    if any(&|w| attention.contains_key(&w)) {
        State::Alert(marks::alert_of(&g.exe))
    } else if any(&|w| w == focused) {
        State::Focused
    } else {
        State::Open
    }
}

/// The window itself, or the one that owns it when it is a dialog.
fn root_of(hwnd: HWND) -> isize {
    unsafe { GetAncestor(hwnd, GA_ROOTOWNER) }.0 as isize
}

/// Something a mark shows has changed: it moves to its new shape.
fn marks_changed() {
    repaint_all();
    start_anim();
}

/// The wave opens and closes softly instead of at a constant speed.
fn smooth(t: f32) -> f32 {
    1.0 - (1.0 - t.clamp(0.0, 1.0)).powi(3)
}

/// Draws dock `i` and places it at the bottom center of its monitor (moved down while hiding).
fn paint(i: usize) {
    with_state(|st| {
        let State {
            docks,
            icons,
            attention,
            theme,
            gpu,
            composer,
            hops,
            focused,
            born,
            ..
        } = st;
        let d = &mut docks[i];
        // Nobody sees it: it is drawn when it comes back, not before.
        if d.resting() && d.surface.is_some() {
            d.stale = true;
            return;
        }
        if d.groups.is_empty() {
            if d.shown {
                unsafe {
                    let _ = ShowWindow(d.hwnd, SW_HIDE);
                }
                unsafe {
                    let _ = ShowWindow(d.shadow_hwnd, SW_HIDE);
                }
                d.shown = false;
            }
            return;
        }
        let now = Instant::now();
        let imgs: Vec<Rc<icons::Image>> = d
            .groups
            .iter()
            .map(|g| icons.get(&g.exe, d.metrics.hover_icon).clone())
            .collect();
        d.beating = false;
        let style = marks::Style::new(&settings::get());
        let hop_height = settings::hop() * d.metrics.u;
        let views: Vec<IconView> = d
            .groups
            .iter()
            .zip(imgs.iter())
            .enumerate()
            .map(|(gi, (g, big))| {
                let state = state_of(attention, *focused, g);
                let live = d.marks.get(&g.exe).copied();
                let live = live.unwrap_or_else(|| marks::Live::at(&state, &style));
                d.beating |= state.beats();
                let idle = (theme.idle, theme.idle_alpha);
                let mark = state.mark(
                    live,
                    born.elapsed().as_secs_f32(),
                    &style,
                    idle,
                    theme.accent,
                );
                let hop = hops.get(&g.exe).and_then(Hop::height).unwrap_or(0.0);
                let lift = hop * hop_height;
                let volume = d
                    .volume_hint
                    .as_ref()
                    .filter(|(exe, _, t)| {
                        exe.eq_ignore_ascii_case(&g.exe) && now.duration_since(*t) < VOLUME_HINT
                    })
                    .map(|(_, v, _)| *v);
                IconView {
                    exe: &g.exe,
                    big,
                    mark,
                    glow: d.glow.get(&g.exe).copied().unwrap_or(0.0),
                    pressed: (!d.dragging && d.press.is_some_and(|p| p.0 == gi))
                        || d.menu_on.as_ref() == Some(&g.exe),
                    lift,
                    volume,
                }
            })
            .collect();
        let layout = d.metrics.layout(views.len(), d.mouse_x, smooth(d.zoom));
        let r = d.mon_rect;
        let (w, h) = (layout.w as i32, d.metrics.window_height() as i32);
        let x = r.left + ((r.right - r.left) - w) / 2;
        let y = r.bottom - h;
        d.size = (w, h);
        d.pos = (x, y);
        let (down, seen) = sunk(d.slide, h);
        if d.win_size != (w, h) {
            unsafe {
                let _ = SetWindowPos(
                    d.hwnd,
                    Some(HWND_TOPMOST),
                    x,
                    y + down,
                    w,
                    seen,
                    SWP_NOACTIVATE,
                );
            }
            d.win_size = (w, h);
            d.shadow_at = None;
        }
        let reshaped = set_region(d.hwnd, &d.metrics, &mut d.region, &layout, &views);

        if gpu.is_none() {
            match gpu::Gpu::shared() {
                Ok(g) => *gpu = Some(g),
                Err(e) => {
                    info!("barra de tarefas: sem placa de vídeo para desenhar ({e})");
                    return;
                }
            }
        }
        let Some(g) = gpu.as_ref() else { return };
        if d.surface.is_none() {
            match gpu::Surface::new(g, d.hwnd, w as u32, h as u32) {
                Ok(sf) => d.surface = Some(sf),
                Err(e) => {
                    info!("barra de tarefas: não deu para criar a superfície ({e})");
                    return;
                }
            }
        }
        if d.glass.is_none()
            && settings::blur()
            && let Some(c) = composer
        {
            d.glass = glass::Glass::new(c, d.hwnd)
                .inspect_err(|e| info!("barra de tarefas: sem vidro ({e})"))
                .ok();
            if d.glass.is_none() {
                *composer = None;
            }
        }
        if let Some(g) = &d.glass {
            let m = &d.metrics;
            let top = (m.window_height() - m.bottom - m.panel_height()) as f32;
            let _ = g.place(
                layout.panel.0,
                top,
                layout.panel.1,
                m.panel_height() as f32,
                m.radius,
            );
        }
        let scene = gpu::Scene {
            m: &d.metrics,
            icons: &views,
            layout: &layout,
            theme,
            glass: d.glass.is_some(),
        };
        let drawn = d
            .surface
            .as_mut()
            .map(|sf| sf.draw(w as u32, h as u32, &scene));
        if reshaped && let Some(sf) = d.surface.as_ref() {
            sf.commit();
        }
        if let Some(Err(e)) = drawn {
            // Device lost (driver update, GPU reset...): start over at the next frame.
            info!("barra de tarefas: placa de vídeo reiniciada ({e})");
            d.surface = None;
            d.shadow = None;
            *gpu = None;
            gpu::Gpu::forget();
        }
        if d.shadow.is_none() && !d.shadow_hwnd.is_invalid() {
            d.shadow = gpu
                .as_ref()
                .and_then(|g| gpu::Shadow::new(g, d.shadow_hwnd, w as u32, h as u32).ok());
        }
        if let Some(sh) = d.shadow.as_mut()
            && sh
                .draw(w as u32, h as u32, &d.metrics, layout.panel)
                .is_err()
        {
            d.shadow = None;
        }
        place_shadow(d);
        d.slots = layout.slots;
        d.panel = layout.panel;
        set_visible(d);
    });
}

/// Only the panel and the icons take clicks; the clear space around them lets clicks through
/// to the windows behind. True if the shape changed: the compositor must then be told again
/// (without that, a window drawn by DirectComposition disappears).
fn set_region(
    hwnd: HWND,
    m: &Metrics,
    region: &mut Vec<i32>,
    layout: &render::Layout,
    views: &[IconView],
) -> bool {
    let h = m.window_height() as f32;
    let top = h - m.bottom as f32 - m.panel_height() as f32;
    let icon_bottom = top + m.pad_top as f32 + m.icon as f32;
    let mut rects = vec![
        layout.panel.0.floor() as i32,
        top.floor() as i32,
        (layout.panel.0 + layout.panel.1).ceil() as i32,
        (top + m.panel_height() as f32).ceil() as i32,
    ];
    for (v, &(x, size)) in views.iter().zip(layout.slots.iter()) {
        rects.extend([
            x.floor() as i32,
            (icon_bottom - size - v.lift).floor() as i32,
            (x + size).ceil() as i32,
            icon_bottom.ceil() as i32,
        ]);
    }
    if rects == *region {
        return false;
    }
    unsafe {
        let rgn = CreateRectRgn(rects[0], rects[1], rects[2], rects[3]);
        for r in rects[4..].as_chunks::<4>().0 {
            let part = CreateRectRgn(r[0], r[1], r[2], r[3]);
            CombineRgn(Some(rgn), Some(rgn), Some(part), RGN_OR);
            let _ = DeleteObject(part.into());
        }
        // The window owns the region from here on.
        SetWindowRgn(hwnd, Some(rgn), true);
    }
    *region = rects;
    true
}

fn set_visible(d: &mut DockWin) {
    let want = d.slide < 1.0 && !d.groups.is_empty();
    if want != d.shown {
        unsafe {
            let how = if want { SW_SHOWNOACTIVATE } else { SW_HIDE };
            let _ = ShowWindow(d.hwnd, how);
            let _ = ShowWindow(d.shadow_hwnd, how);
        }
        d.shown = want;
    }
}

/// How far down a dock of height `h` is, and how much of it is still seen. Its window ends at the
/// edge of the screen instead of going past it: there may be another screen right below.
fn sunk(slide: f32, h: i32) -> (i32, i32) {
    let down = ((slide * (h + 2) as f32).round() as i32).clamp(0, (h - 1).max(0));
    (down, h - down)
}

/// Moves dock `i` according to its slide value without redrawing it.
fn place(d: &mut DockWin) {
    d.shadow_at = None;
    let (down, seen) = sunk(d.slide, d.size.1);
    unsafe {
        let _ = SetWindowPos(
            d.hwnd,
            Some(HWND_TOPMOST),
            d.pos.0,
            d.pos.1 + down,
            d.size.0,
            seen,
            SWP_NOACTIVATE,
        );
    }
    place_shadow(d);
    // It also fades on the way, so it does not end in a hard cut at the edge of the screen.
    let clear = 1.0 - d.slide * d.slide;
    if let Some(sf) = &d.surface {
        sf.fade(clear);
    }
    if let Some(sh) = &d.shadow {
        sh.fade(clear);
    }
    if let Some(g) = &d.glass {
        g.set_opacity(clear);
    }
    set_visible(d);
}

/// Keeps the shadow's window right behind the dock's, with the same place and size.
fn place_shadow(d: &mut DockWin) {
    let (down, seen) = sunk(d.slide, d.size.1);
    let at = (d.pos.0, d.pos.1 + down, (d.size.0, seen));
    if d.shadow_at.replace(at) == Some(at) {
        return;
    }
    unsafe {
        let _ = SetWindowPos(
            d.shadow_hwnd,
            Some(d.hwnd),
            d.pos.0,
            d.pos.1 + down,
            d.size.0,
            seen,
            SWP_NOACTIVATE,
        );
    }
}

fn contains(r: &RECT, p: POINT) -> bool {
    p.x >= r.left && p.x < r.right && p.y >= r.top && p.y < r.bottom
}

fn intersects(a: &RECT, b: &RECT) -> bool {
    a.left < b.right && b.left < a.right && a.top < b.bottom && b.top < a.bottom
}

/// Screen rect of the dock panel when fully visible.
fn panel_rect(d: &DockWin) -> RECT {
    let m = &d.metrics;
    let bottom = d.pos.1 + d.size.1 - m.bottom as i32;
    RECT {
        left: d.pos.0 + d.panel.0 as i32,
        top: bottom - m.panel_height() as i32,
        right: d.pos.0 + (d.panel.0 + d.panel.1) as i32,
        bottom,
    }
}

fn window_bounds(hwnd: HWND) -> RECT {
    let mut r = RECT::default();
    unsafe {
        if DwmGetWindowAttribute(
            hwnd,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            &mut r as *mut _ as *mut _,
            16,
        )
        .is_err()
        {
            let _ = GetWindowRect(hwnd, &mut r);
        }
    }
    r
}

/// A game or video covering the whole monitor.
fn fullscreen_on(d: &DockWin) -> bool {
    fullscreen(d.monitor, &d.mon_rect)
}

/// A game or video in front covering the whole of this monitor.
pub fn fullscreen(monitor: HMONITOR, m: &RECT) -> bool {
    unsafe {
        let fg = GetForegroundWindow();
        if fg.is_invalid() || MonitorFromWindow(fg, MONITOR_DEFAULTTONEAREST) != monitor {
            return false;
        }
        let class = apps::class_name(fg);
        if matches!(
            class.as_str(),
            "Progman" | "WorkerW" | "Shell_TrayWnd" | "KrakenDock" | "KrakenPreview"
        ) {
            return false;
        }
        // Without the Windows taskbar a maximized window also covers the whole monitor;
        // that one is not full screen.
        if IsZoomed(fg).as_bool() {
            return false;
        }
        let mut r = RECT::default();
        let _ = GetWindowRect(fg, &mut r);
        r.left <= m.left && r.top <= m.top && r.right >= m.right && r.bottom >= m.bottom
    }
}

/// KRAKEN_SEMPRE_VISIVEL=1 (só na versão de teste): a dock não se esconde e o mouse "não sai"
/// dela, para testar com mensagens, sem mexer no mouse de verdade.
pub fn testing() -> bool {
    cfg!(debug_assertions) && std::env::var_os("KRAKEN_SEMPRE_VISIVEL").is_some()
}

/// Looks at the open windows again in a while, for the `n`th time.
fn look_soon(hwnd: HWND, n: usize) {
    SOON.set(n);
    unsafe {
        match SOON_MS.get(n) {
            Some(&ms) => {
                SetTimer(Some(hwnd), TIMER_SOON, ms, None);
            }
            None => {
                let _ = KillTimer(Some(hwnd), TIMER_SOON);
            }
        }
    }
}

/// Something moved, or the dock itself asked for more time.
fn on_beat(beat: ears::Beat) -> bool {
    if beat.windows {
        refresh_all(false);
    }
    if beat.pulse
        && let Some(h) = first_dock()
    {
        check_screens(h);
        with_state(|st| st.taskbar.check());
    }
    tick(beat.slow);
    with_state(|st| st.docks.iter().any(DockWin::waiting)).unwrap_or(false)
}

/// Smart auto-hide, preview delay and closing, attention bounce. With the mouse away from the
/// docks, only the slow beats do anything.
fn tick(slow: bool) {
    let mut pt = POINT::default();
    unsafe {
        let _ = GetCursorPos(&mut pt);
    }
    let (menu_open, near) = with_state(|st| {
        let near = st.docks.iter().any(|d| {
            let m = &d.mon_rect;
            pt.x >= m.left && pt.x < m.right && pt.y < m.bottom && pt.y > m.bottom - 400
        });
        let alive = st
            .docks
            .iter()
            .any(|d| d.peek.is_some() || (d.shown && d.beating));
        (st.menu_open, near || alive)
    })
    .unwrap_or_default();
    if !near && preview::shown_key().is_none() && !slow {
        return;
    }
    let c = settings::get();
    let show_delay = Duration::from_millis(c.dock.show_delay as u64);
    let hide_delay = Duration::from_millis(c.dock.hide_delay as u64);
    let n = with_state(|st| st.docks.len()).unwrap_or(0);
    let mut animate = false;
    for i in 0..n {
        let (need_paint, preview_wanted) = with_state(|st| {
            let d = &mut st.docks[i];
            let panel = panel_rect(d);
            let win_rect = RECT {
                top: panel.top - (d.metrics.hover_icon - d.metrics.icon) as i32,
                bottom: d.pos.1 + d.size.1,
                ..panel
            };
            let m = d.mon_rect;
            let at_edge =
                pt.x >= m.left && pt.x < m.right && pt.y >= m.bottom - 2 && pt.y < m.bottom;
            let over_dock = d.slide < 0.5 && contains(&win_rect, pt);
            let over_preview = preview::shown_key().is_some_and(|k| k.0 == d.hwnd.0 as isize)
                && (preview::contains(pt)
                    || preview::bounds().is_some_and(|b| {
                        // The gap between the previews and the dock also counts.
                        let band = RECT {
                            left: b.left.min(win_rect.left),
                            top: b.top,
                            right: b.right.max(win_rect.right),
                            bottom: win_rect.bottom,
                        };
                        contains(&band, pt)
                    }));
            let keep = over_dock || over_preview || d.dragging || menu_open;
            let full = fullscreen_on(d);
            let now = Instant::now();
            if at_edge && !full {
                let since = *d.edge_since.get_or_insert(now);
                if now.duration_since(since) >= show_delay || !d.hidden_target {
                    d.revealed = true;
                }
            } else {
                d.edge_since = None;
            }
            if d.revealed && !keep && !at_edge {
                let since = *d.leave_since.get_or_insert(now);
                if now.duration_since(since) >= hide_delay {
                    d.revealed = false;
                    d.leave_since = None;
                }
            } else {
                d.leave_since = None;
            }
            let touched = |w: HWND| unsafe {
                !IsIconic(w).as_bool()
                    && IsWindowVisible(w).as_bool()
                    && intersects(&window_bounds(w), &panel)
            };
            let overlap = match c.dock.hide {
                Hide::Smart => d
                    .groups
                    .iter()
                    .flat_map(|g| &g.windows)
                    .any(|&w| touched(w)),
                Hide::Always => true,
                Hide::Never => false,
            };
            let peek = d.peek.is_some_and(|until| now < until);
            if !peek {
                d.peek = None;
            }
            let hidden = !testing() && (full || (overlap && !d.revealed && !keep && !peek));
            if hidden != d.hidden_target {
                d.hidden_target = hidden;
                d.dirty |= !hidden && std::mem::take(&mut d.stale);
            }
            if (d.slide - if d.hidden_target { 1.0 } else { 0.0 }).abs() > f32::EPSILON {
                animate = true;
            }

            // The marks beat at the pace of this timer: slow enough, and cheap.
            let mut need_paint = d.shown && d.beating;
            if let Some((_, _, t)) = &d.volume_hint
                && now.duration_since(*t) >= VOLUME_HINT
            {
                d.volume_hint = None;
                need_paint = true;
            }

            // Previews: open after a short hover, close when the mouse is away from dock and previews.
            let mut wanted = None;
            let showing_here = preview::shown_key().is_some_and(|k| k.0 == d.hwnd.0 as isize);
            if showing_here && !(over_dock || over_preview || testing()) {
                wanted = Some(None);
            } else if c.dock.previews
                && let Some(h) = d.hover
                && d.groups.get(h).is_some_and(|g| !g.windows.is_empty())
                && !d.dragging
                && !menu_open
                && d.slide < 0.05
                && !d.quiet
                && preview::shown_key() != Some((d.hwnd.0 as isize, h))
                && (showing_here || now.duration_since(d.hover_since) >= PREVIEW_DELAY)
            {
                wanted = Some(Some(h));
            }
            (need_paint, wanted)
        })
        .unwrap_or((false, None));
        if need_paint {
            paint(i);
        }
        match preview_wanted {
            Some(Some(g)) => {
                show_preview(i, g);
                start_anim();
            }
            Some(None) => preview::hide(),
            None => {}
        }
    }
    if animate {
        start_anim();
    }
}

/// A window started to minimize: it shrinks into its icon on the dock.
unsafe extern "system" fn on_minimize(
    _hook: windows::Win32::UI::Accessibility::HWINEVENTHOOK,
    _event: u32,
    hwnd: HWND,
    object: i32,
    _child: i32,
    _thread: u32,
    _time: u32,
) {
    if object != OBJID_WINDOW.0 {
        return;
    }
    let Some(from) = minimize::window_rect(hwnd) else {
        return;
    };
    let to = with_state(|st| {
        // The dock of the window's app, else the dock on the window's monitor.
        let found = st.docks.iter().find_map(|d| {
            let g = d.groups.iter().position(|g| g.windows.contains(&hwnd))?;
            Some((d, d.slots.get(g).copied()))
        });
        let cx = (from.left + from.right) / 2;
        let (d, slot) = found.or_else(|| {
            st.docks
                .iter()
                .find(|d| cx >= d.mon_rect.left && cx < d.mon_rect.right)
                .map(|d| (d, None))
        })?;
        let m = &d.metrics;
        let size = m.icon as i32;
        let x = slot.map_or(
            (d.mon_rect.left + d.mon_rect.right) / 2 - size / 2,
            |(x, s)| d.pos.0 + (x + (s - size as f32) / 2.0).round() as i32,
        );
        let mut top =
            d.pos.1 + (m.window_height() - m.bottom - m.panel_height() + m.pad_top) as i32;
        // A hidden dock: into the bottom edge of the screen.
        if d.slide > 0.0 {
            top = d.mon_rect.bottom - size / 4;
        }
        Some(RECT {
            left: x,
            top,
            right: x + size,
            bottom: top + size,
        })
    })
    .flatten();
    if settings::motion() != Motion::Off
        && let Some(to) = to
        && minimize::launch(hwnd, from, to)
    {
        start_anim();
    }
}

/// Asks for frames at the pace of the screen until nothing moves any more.
fn start_anim() {
    ears::wake();
    let Some(h) = first_dock() else { return };
    FRAME_HWND.store(h.0 as isize, Ordering::Relaxed);
    ANIMATING.store(true, Ordering::Release);
    PACER
        .get_or_init(|| {
            std::thread::Builder::new()
                .name("kraken-quadros".into())
                .spawn(pacer)
                .map(|j| j.thread().clone())
                .unwrap_or_else(|_| std::thread::current())
        })
        .unpark();
}

/// Waits for each screen refresh (DwmFlush) and tells the dock to draw the next frame.
/// Sleeps while nothing is moving.
fn pacer() {
    let mut sent = Instant::now();
    loop {
        if !ANIMATING.load(Ordering::Acquire) {
            std::thread::park();
            continue;
        }
        if unsafe { windows::Win32::Graphics::Dwm::DwmFlush() }.is_err() {
            std::thread::sleep(Duration::from_millis(16));
        }
        // Hops and marks are small and slow: on fast screens they get one frame in two.
        if CALM.load(Ordering::Relaxed) && sent.elapsed() < Duration::from_millis(11) {
            continue;
        }
        sent = Instant::now();
        if !FRAME_PENDING.swap(true, Ordering::AcqRel) {
            let h = HWND(FRAME_HWND.load(Ordering::Relaxed) as *mut _);
            unsafe {
                if PostMessageW(Some(h), WM_APP_FRAME, WPARAM(0), LPARAM(0)).is_err() {
                    FRAME_PENDING.store(false, Ordering::Release);
                }
            }
        }
    }
}

/// Marks dock `i` to be drawn again at the next screen refresh.
fn request_paint(i: usize) {
    with_state(|st| {
        if let Some(d) = st.docks.get_mut(i) {
            d.dirty = true;
        }
    });
    start_anim();
}

/// Light or dark like the Windows taskbar, with the Windows accent colour.
pub fn read_theme() -> Theme {
    theme_for(&settings::get())
}

pub fn theme_for(c: &config::Config) -> Theme {
    use windows::Win32::System::Registry::{
        HKEY_CURRENT_USER, RRF_RT_REG_BINARY, RRF_RT_REG_DWORD, RegGetValueW,
    };
    let mut light = 0u32;
    let mut size = 4u32;
    let key = WideStr::new(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize");
    let name = WideStr::new("SystemUsesLightTheme");
    unsafe {
        let _ = RegGetValueW(
            HKEY_CURRENT_USER,
            key.pcwstr(),
            name.pcwstr(),
            RRF_RT_REG_DWORD,
            None,
            Some(&mut light as *mut _ as *mut _),
            Some(&mut size),
        );
    }
    // Accent palette of Windows: 8 RGBA colours from lightest to darkest. Like the taskbar, a
    // light shade on the dark theme and a dark shade on the light one.
    let mut palette = [0u8; 32];
    let mut psize = 32u32;
    let pkey = WideStr::new(r"Software\Microsoft\Windows\CurrentVersion\Explorer\Accent");
    let pname = WideStr::new("AccentPalette");
    let ok = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            pkey.pcwstr(),
            pname.pcwstr(),
            RRF_RT_REG_BINARY,
            None,
            Some(palette.as_mut_ptr() as *mut _),
            Some(&mut psize),
        )
    }
    .is_ok()
        && psize >= 32;
    let accent = if ok {
        let i = if light == 1 { 4 } else { 1 } * 4;
        [palette[i + 2], palette[i + 1], palette[i]]
    } else {
        [215, 120, 0]
    };
    let light = match c.look.theme {
        config::Theme::Windows => light == 1,
        config::Theme::Light => true,
        config::Theme::Dark => false,
    };
    Theme::new(light, accent, c.dock.clear)
}

/// One animation frame of the slide in/out.
/// One frame: moves the zoom and the slide by the time that really passed, and draws what
/// changed.
fn animate() {
    FRAME_PENDING.store(false, Ordering::Release);
    let now = Instant::now();
    let dt = LAST_FRAME
        .replace(Some(now))
        .map_or(1.0 / 60.0, |t| now.duration_since(t).as_secs_f32())
        .min(0.05)
        * settings::speed();
    let style = marks::Style::new(&settings::get());
    let mut busy = false;
    // Something follows the mouse or slides: those get every frame the screen can show.
    let mut quick = false;
    let zstep = dt / ZOOM_SECS;
    let mut repaint = Vec::new();
    with_state(|st| {
        st.hops.retain(|_, h| h.height().is_some());
        for (i, d) in st.docks.iter_mut().enumerate() {
            if d.resting() {
                d.zoom = 0.0;
                d.glow.clear();
                d.stale |= std::mem::take(&mut d.dirty);
                continue;
            }
            quick |= d.dirty;
            let mut moving = !st.hops.is_empty();
            let groups = &d.groups;
            d.marks
                .retain(|exe, _| groups.iter().any(|g| g.exe == *exe));
            for g in groups {
                let state = state_of(&st.attention, st.focused, g);
                let live = d
                    .marks
                    .entry(g.exe.clone())
                    .or_insert_with(|| marks::Live::at(&state, &style));
                moving |= live.step(&state, &style, dt);
            }
            busy |= moving;
            if std::mem::take(&mut d.dirty) || moving {
                repaint.push(i);
            }
            let hovered = d
                .hover
                .and_then(|h| d.groups.get(h))
                .map(|g| g.exe.as_str());
            if let Some(h) = hovered
                && !d.glow.contains_key(h)
                && now.duration_since(d.hover_since) < GLOW_HOLD
            {
                d.glow.insert(h.to_string(), 0.0);
            }
            if !d.glow.is_empty() {
                let lit = hovered
                    .filter(|_| now.duration_since(d.hover_since) < GLOW_HOLD)
                    .map(str::to_string);
                let follow = 1.0 - (-dt / GLOW_SECS).exp();
                d.glow.retain(|exe, v| {
                    let goal = if lit.as_ref() == Some(exe) { 1.0 } else { 0.0 };
                    *v += (goal - *v) * follow;
                    goal > 0.0 || *v > 0.01
                });
                if !repaint.contains(&i) {
                    repaint.push(i);
                }
                (busy, quick) = (true, true);
            }
            let wave = (d.tracking || d.menu_on.is_some()) && !d.dragging && d.slide < 0.05;
            let zt = if wave { 1.0 } else { 0.0 };
            if d.zoom != zt {
                d.zoom = if zt > d.zoom {
                    (d.zoom + zstep).min(1.0)
                } else {
                    (d.zoom - zstep).max(0.0)
                };
                if !repaint.contains(&i) {
                    repaint.push(i);
                }
                (busy, quick) = (true, true);
            }
        }
    });
    for i in repaint {
        paint(i);
    }
    with_state(|st| {
        for d in st.docks.iter_mut() {
            let target = if d.hidden_target { 1.0 } else { 0.0 };
            if d.slide == target {
                continue;
            }
            // A spring without bounce: starts and lands softly, and turns around midway
            // without a jump.
            let k = if target > 0.0 { SPRING_OUT } else { SPRING_IN };
            let (off, fade) = (d.slide - target, (-k * dt).exp());
            let pull = (d.slide_v + k * off) * dt;
            d.slide = (target + (off + pull) * fade).clamp(0.0, 1.0);
            d.slide_v = (d.slide_v - k * pull) * fade;
            let there = if target > 0.0 {
                d.slide > GONE
            } else {
                d.slide < 0.004
            };
            if there {
                (d.slide, d.slide_v) = (target, 0.0);
            }
            if d.slide > 0.0 && d.hidden_target {
                d.hover = None;
            }
            place(d);
            (busy, quick) = (true, true);
        }
    });
    if busy && with_state(|st| st.docks.iter().any(|d| d.slide > 0.0)).unwrap_or(false) {
        preview::hide();
    }
    let others = minimize::step() | preview::step(dt);
    busy |= others;
    CALM.store(!(quick || others), Ordering::Relaxed);
    let dirty = with_state(|st| st.docks.iter().any(|d| d.dirty)).unwrap_or(false);
    if !busy && !dirty {
        ANIMATING.store(false, Ordering::Release);
        LAST_FRAME.set(None);
    }
}

fn show_preview(i: usize, g: usize) {
    let args = with_state(|st| {
        let gpu = st.gpu.clone()?;
        let d = &st.docks[i];
        let windows = d.groups.get(g)?.windows.clone();
        let (x, size) = d.slots.get(g).copied().unwrap_or_default();
        let anchor = (d.pos.0 + (x + size / 2.0) as i32, panel_rect(d).top);
        let key = (d.hwnd.0 as isize, g);
        Some((gpu, key, windows, anchor, d.mon_rect, d.scale))
    })
    .flatten();
    if let Some((gpu, key, windows, anchor, mon, scale)) = args {
        preview::show(&gpu, key, &windows, anchor, mon, scale);
    }
}

fn dock_index(hwnd: HWND) -> Option<usize> {
    with_state(|st| st.docks.iter().position(|d| d.hwnd == hwnd)).flatten()
}

/// Icon under a point in window coordinates.
fn hit(d: &DockWin, x: i32) -> Option<usize> {
    let half = d.metrics.gap as f32 / 2.0;
    let x = x as f32;
    d.slots
        .iter()
        .take(d.groups.len())
        .position(|&(left, size)| x >= left - half && x < left + size + half)
}

/// Slot a dragged icon falls into (clamped to the ends).
fn slot(d: &DockWin, x: i32) -> usize {
    let x = x as f32;
    d.slots
        .iter()
        .take(d.groups.len())
        .enumerate()
        .min_by(|a, b| {
            let da = (a.1.0 + a.1.1 / 2.0 - x).abs();
            let db = (b.1.0 + b.1.1 / 2.0 - x).abs();
            da.total_cmp(&db)
        })
        .map_or(0, |(i, _)| i)
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let x = (lp.0 & 0xFFFF) as i16 as i32;
    match msg {
        WM_TIMER => {
            match wp.0 {
                TIMER_SCREENS => check_screens(hwnd),
                TIMER_SOON => {
                    let next = SOON.get() + 1;
                    look_soon(hwnd, next);
                    refresh_all(false);
                }
                _ => {}
            }
            LRESULT(0)
        }
        WM_APP_FRAME => {
            animate();
            LRESULT(0)
        }
        WM_DISPLAYCHANGE => {
            SCREENS.with(|s| s.borrow_mut().tell());
            unsafe { SetTimer(Some(hwnd), TIMER_SCREENS, SCREENS_MS, None) };
            LRESULT(0)
        }
        // Each dock already has the size of its screen. This also comes when it is moved there.
        WM_DPICHANGED => LRESULT(0),
        WM_MOUSEMOVE => {
            on_mouse_move(hwnd, x);
            LRESULT(0)
        }
        WM_MOUSELEAVE => {
            if let Some(i) = dock_index(hwnd) {
                if testing() {
                    return LRESULT(0);
                }
                let repaint = with_state(|st| {
                    let d = &mut st.docks[i];
                    d.tracking = false;
                    let had = d.hover.take().is_some();
                    had && !d.dragging
                });
                start_anim();
                if repaint == Some(true) {
                    request_paint(i);
                }
            }
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            if let Some(i) = dock_index(hwnd) {
                with_state(|st| {
                    let d = &mut st.docks[i];
                    d.press = hit(d, x).map(|g| (g, x));
                    d.moved = false;
                    d.quiet = true;
                    d.dirty = true;
                });
                preview::hide();
                unsafe { SetCapture(hwnd) };
                start_anim();
            }
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let Some(i) = dock_index(hwnd) else {
                return LRESULT(0);
            };
            with_state(|st| st.docks[i].dirty = true);
            start_anim();
            let click = with_state(|st| {
                let d = &mut st.docks[i];
                d.dragging = false;
                let press = d.press.take();
                if std::mem::take(&mut d.moved) {
                    pins::reorder(&d.order);
                    order::keep(&d.screen, &d.order);
                    return None;
                }
                // Released outside the dock: changed their mind.
                let y = ((lp.0 >> 16) & 0xFFFF) as i16 as i32;
                let inside = hit(d, x).is_some() && y >= 0 && y < d.size.1;
                d.groups.get(press?.0).filter(|_| inside).cloned()
            })
            .flatten();
            // Only now: letting the mouse go calls WM_CAPTURECHANGED, which forgets the press.
            unsafe {
                let _ = ReleaseCapture();
            }
            match click {
                Some(group) => {
                    preview::hide();
                    hop_while_opening(&group);
                    actions::activate(&group, settings::get().dock.minimize_on_click);
                }
                None => paint(i),
            }
            LRESULT(0)
        }
        WM_MBUTTONUP => {
            if let Some(group) = group_at(hwnd, x) {
                actions::open(&group);
            }
            LRESULT(0)
        }
        WM_RBUTTONUP => {
            preview::hide();
            let i = dock_index(hwnd);
            // The strip under the icons, where the dots are, is the dock itself.
            let y = ((lp.0 >> 16) & 0xFFFF) as i16 as i32;
            let on_icon = with_state(|st| {
                let m = &st.docks[i?].metrics;
                let icon_bottom = m.window_height() - m.bottom - m.pad_bottom;
                Some(y < icon_bottom as i32)
            })
            .flatten();
            let group = group_at(hwnd, x).filter(|_| on_icon == Some(true));
            with_state(|st| {
                st.menu_open = true;
                let d = &mut st.docks[i?];
                d.menu_on = group.as_ref().map(|g| g.exe.clone());
                d.dirty = true;
                Some(())
            });
            start_anim();
            show_menu(hwnd, group);
            with_state(|st| {
                st.menu_open = false;
                for d in &mut st.docks {
                    d.menu_on = None;
                    d.dirty = true;
                }
            });
            start_anim();
            LRESULT(0)
        }
        WM_MOUSEWHEEL => {
            on_wheel(hwnd, wp, lp);
            LRESULT(0)
        }
        WM_CAPTURECHANGED => {
            if let Some(i) = dock_index(hwnd) {
                let was = with_state(|st| {
                    let d = &mut st.docks[i];
                    d.press = None;
                    std::mem::take(&mut d.dragging)
                })
                .unwrap_or_default();
                if was {
                    paint(i);
                }
            }
            LRESULT(0)
        }
        WM_APP_HOTKEY => {
            on_hotkey(wp.0, lp.0 == 1);
            LRESULT(0)
        }
        WM_CLOSE => {
            unsafe { PostQuitMessage(0) };
            LRESULT(0)
        }
        WM_POWERBROADCAST => {
            if settings::check_power() {
                rebuild_docks();
            }
            LRESULT(1)
        }
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        WM_SETTINGCHANGE | WM_DWMCOLORIZATIONCOLORCHANGED => {
            let theme = read_theme();
            with_state(|st| st.theme = theme);
            repaint_all();
            unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
        }
        _ => {
            let (created, shell) =
                with_state(|st| (st.taskbar_created, st.shell_hook)).unwrap_or((0, 0));
            if created != 0 && msg == created {
                with_state(|st| st.taskbar.hide());
                return LRESULT(0);
            }
            if msg == with_state(|st| st.config_changed).unwrap_or_default() && msg != 0 {
                apply_settings();
                return LRESULT(0);
            }
            if shell != 0 && msg == shell {
                on_shell_event(wp.0 as u32, HWND(lp.0 as *mut _));
                return LRESULT(0);
            }
            unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
        }
    }
}

fn on_mouse_move(hwnd: HWND, x: i32) {
    let Some(i) = dock_index(hwnd) else { return };
    let repaint = with_state(|st| {
        let d = &mut st.docks[i];
        if !d.tracking {
            let mut tme = TRACKMOUSEEVENT {
                cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: hwnd,
                dwHoverTime: 0,
            };
            unsafe {
                let _ = TrackMouseEvent(&mut tme);
            }
            d.tracking = true;
        }
        // Drag to reorder: the icon follows the mouse slot by slot.
        if let Some((from, start_x)) = d.press {
            // Clicks come with the mouse still moving: less than half an icon is not a drag.
            let threshold = d.metrics.icon as i32 / 2;
            if !d.dragging && (x - start_x).abs() > threshold {
                d.dragging = true;
            }
            if d.dragging {
                let to = slot(d, x);
                if to != from && from < d.groups.len() {
                    let g = d.groups.remove(from);
                    d.groups.insert(to, g);
                    d.order = d.groups.iter().map(|g| g.exe.clone()).collect();
                    d.press = Some((to, start_x));
                    d.moved = true;
                    return true;
                }
                return false;
            }
        }
        let moved = d.mouse_x != Some(x as f32);
        d.mouse_x = Some(x as f32);
        let h = hit(d, x);
        if h != d.hover {
            d.hover = h;
            d.hover_since = Instant::now();
            d.quiet = false;
            return true;
        }
        moved && d.zoom > 0.0
    });
    start_anim();
    if with_state(|st| st.docks[i].dragging).unwrap_or(false) {
        preview::hide();
    }
    if repaint == Some(true) {
        request_paint(i);
    }
}

/// Scroll over an icon: volume of that app, 5% per notch.
fn on_wheel(hwnd: HWND, wp: WPARAM, lp: LPARAM) {
    if !settings::get().dock.wheel_volume {
        return;
    }
    let mut pt = POINT {
        x: (lp.0 & 0xFFFF) as i16 as i32,
        y: ((lp.0 >> 16) & 0xFFFF) as i16 as i32,
    };
    unsafe {
        let _ = ScreenToClient(hwnd, &mut pt);
    }
    let Some(i) = dock_index(hwnd) else { return };
    let Some(group) = group_at(hwnd, pt.x) else {
        return;
    };
    let notches = ((wp.0 >> 16) & 0xFFFF) as i16 as f32 / WHEEL_DELTA as f32;
    let level = audio::nudge(&group, notches * 0.05).or_else(|| audio::level(&group));
    if let Some(v) = level {
        with_state(|st| st.docks[i].volume_hint = Some((group.exe.clone(), v, Instant::now())));
        paint(i);
    }
}

/// The power screen, over the monitor where the mouse is.
fn open_power_screen() {
    let mut pt = POINT::default();
    unsafe {
        let _ = GetCursorPos(&mut pt);
    }
    let mon = unsafe { MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST) };
    let place = with_state(|st| {
        let d = st
            .docks
            .iter()
            .find(|d| d.monitor == mon)
            .or(st.docks.first())?;
        Some((
            d.mon_rect,
            (d.scale / 1.25).max(1.0),
            st.theme.light,
            st.gpu.clone()?,
            st.composer.clone().filter(|_| settings::blur()),
        ))
    })
    .flatten();
    let Some((rect, u, light, gpu, composer)) = place else {
        return;
    };
    if let Some(choice) = power::show(&gpu, composer.as_ref(), light, u, rect) {
        power::run(choice);
    }
}

/// Win + 1…9 (from the keyboard hook): the app in that position on the dock under the mouse.
fn on_hotkey(n: usize, new_instance: bool) {
    if n == KEY_PANEL {
        actions::open_settings();
        return;
    }
    let mut pt = POINT::default();
    unsafe {
        let _ = GetCursorPos(&mut pt);
    }
    let mon = unsafe { MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST) };
    if n == KEY_POWER {
        open_power_screen();
        return;
    }
    if n == KEY_SHOW {
        with_state(|st| {
            let at = st.docks.iter().position(|d| d.monitor == mon);
            if let Some(d) = st.docks.get_mut(at.unwrap_or(0)) {
                d.peek = Some(Instant::now() + PEEK);
            }
        });
        ears::wake();
        return;
    }
    let group = with_state(|st| {
        let d = st
            .docks
            .iter()
            .find(|d| d.monitor == mon)
            .or(st.docks.first())?;
        d.groups.get(n.checked_sub(1)?).cloned()
    })
    .flatten();
    if let Some(g) = group {
        if new_instance {
            actions::open(&g);
        } else {
            actions::activate(&g, settings::get().dock.minimize_on_click);
        }
    }
}

const HSHELL_WINDOWCREATED: u32 = 1;
const HSHELL_WINDOWDESTROYED: u32 = 2;
const HSHELL_WINDOWACTIVATED: u32 = 4;
const HSHELL_RUDEAPPACTIVATED: u32 = 0x8004;
const HSHELL_FLASH: u32 = 0x8006;

fn on_shell_event(code: u32, hwnd: HWND) {
    match code {
        HSHELL_FLASH => {
            let fg = unsafe { GetForegroundWindow() };
            let c = settings::get();
            let muted = with_state(|st| {
                let mut groups = st.docks.iter().flat_map(|d| d.groups.iter());
                let app = groups.find(|g| g.windows.contains(&hwnd))?;
                Some(c.alerts.muted.iter().any(|m| pins::same(m, &app.exe)))
            })
            .flatten();
            if hwnd != fg && muted != Some(true) {
                with_state(|st| {
                    if st
                        .attention
                        .insert(hwnd.0 as isize, Instant::now())
                        .is_none()
                    {
                        let mut groups = st.docks.iter().flat_map(|d| d.groups.iter());
                        let app = groups.find(|g| g.windows.contains(&hwnd));
                        if let Some(g) = app.filter(|_| c.alerts.hop && settings::hop() > 0.0) {
                            st.hops.insert(g.exe.clone(), Hop::new(1));
                        }
                    }
                });
                marks_changed();
            }
        }
        HSHELL_WINDOWACTIVATED | HSHELL_RUDEAPPACTIVATED => {
            with_state(|st| {
                st.attention.remove(&(hwnd.0 as isize));
                st.focused = root_of(hwnd);
            });
            marks_changed();
        }
        HSHELL_WINDOWCREATED | HSHELL_WINDOWDESTROYED => {
            refresh_all(false);
            if let Some(h) = first_dock() {
                look_soon(h, 0);
            }
        }
        _ => {}
    }
}

fn repaint_all() {
    let n = with_state(|st| st.docks.len()).unwrap_or(0);
    for i in 0..n {
        paint(i);
    }
}

/// The settings panel saved new choices.
fn apply_settings() {
    let started = settings::get().start_with_windows;
    settings::reload();
    pins::load();
    order::forget();
    let theme = read_theme();
    with_state(|st| {
        st.theme = theme;
        let c = settings::get();
        let groups: Vec<&AppGroup> = st.docks.iter().flat_map(|d| d.groups.iter()).collect();
        st.attention.retain(|&h, _| {
            let app = groups
                .iter()
                .find(|g| g.windows.iter().any(|w| w.0 as isize == h));
            !app.is_some_and(|g| c.alerts.muted.iter().any(|m| pins::same(m, &g.exe)))
        });
    });
    rebuild_docks();
    let start = settings::get().start_with_windows;
    if start != started {
        actions::start_with_windows(start);
    }
    info!("barra de tarefas: configurações novas aplicadas");
}

/// Low-level keyboard hook: catches our shortcuts before Windows does.
unsafe extern "system" fn keyboard_hook(code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    thread_local! {
        static SWALLOWED: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
    }
    if code == HC_ACTION as i32 {
        let k = unsafe { &*(lp.0 as *const KBDLLHOOKSTRUCT) };
        let down = wp.0 as u32 == WM_KEYDOWN || wp.0 as u32 == WM_SYSKEYDOWN;
        let is_digit = (0x31..=0x39).contains(&k.vkCode);
        let pressed =
            |vk: VIRTUAL_KEY| unsafe { GetAsyncKeyState(vk.0 as i32) } as u16 & 0x8000 != 0;
        if down && SWALLOWED.with(|s| s.get()) == k.vkCode {
            // Still held from the last time.
            return LRESULT(1);
        }
        let held = Shortcut {
            win: pressed(VK_LWIN) || pressed(VK_RWIN),
            ctrl: pressed(VK_CONTROL),
            alt: pressed(VK_MENU),
            shift: pressed(VK_SHIFT),
            key: k.vkCode,
        };
        let keys = &settings::get().keys;
        let command = if keys.panel == Some(held) {
            Some(KEY_PANEL)
        } else if keys.show_dock == Some(held) {
            Some(KEY_SHOW)
        } else if keys.power == Some(held) {
            Some(KEY_POWER)
        } else if is_digit && keys.numbers && held.win && !held.ctrl && !held.alt {
            Some((k.vkCode - 0x30) as usize)
        } else {
            None
        };
        if let Some(command) = command.filter(|_| down) {
            if let Some(h) = first_dock() {
                unsafe {
                    let _ = PostMessageW(
                        Some(h),
                        WM_APP_HOTKEY,
                        WPARAM(command),
                        LPARAM(held.shift as isize),
                    );
                }
            }
            // A dummy key so releasing Win alone does not open the Start menu.
            send_dummy_key();
            SWALLOWED.with(|s| s.set(k.vkCode));
            return LRESULT(1);
        }
        if !down && SWALLOWED.with(|s| s.get()) == k.vkCode {
            SWALLOWED.with(|s| s.set(0));
            return LRESULT(1);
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

fn group_at(hwnd: HWND, x: i32) -> Option<AppGroup> {
    let i = dock_index(hwnd)?;
    with_state(|st| {
        let d = &st.docks[i];
        hit(d, x).map(|g| d.groups[g].clone())
    })
    .flatten()
}

/// Opens a menu over the icon it belongs to and waits; returns the chosen command (0 = none).
fn popup(hwnd: HWND, app: Option<icons::Image>, entries: Vec<menu::Entry>) -> usize {
    unsafe {
        let mut pt = POINT::default();
        let _ = GetCursorPos(&mut pt);
        // Centred on the icon under the mouse, over the top of the dock.
        let place = with_state(|st| {
            let d = st.docks.iter().find(|d| d.hwnd == hwnd)?;
            let m = &d.metrics;
            let top = d.pos.1 + (m.window_height() - m.bottom - m.panel_height()) as i32;
            let at = |exe: &String| d.groups.iter().position(|g| g.exe == *exe);
            let on = d.menu_on.as_ref().and_then(at).and_then(|h| d.slots.get(h));
            let x = on.map_or(pt.x, |&(x, size)| d.pos.0 + (x + size / 2.0).round() as i32);
            Some((
                (x, top),
                d.mon_rect,
                (d.scale / 1.25).max(1.0),
                (st.theme.light, st.theme.accent),
                st.gpu.clone(),
                st.composer.clone().filter(|_| settings::blur()),
            ))
        })
        .flatten();
        let Some((anchor, mon, u, colours, Some(gpu), composer)) = place else {
            return 0;
        };
        preview::hide();
        menu::show(
            &gpu,
            composer.as_ref(),
            colours,
            u,
            anchor,
            menu::Side::Above,
            mon,
            app,
            entries,
        )
        .unwrap_or(0)
    }
}

fn show_menu(hwnd: HWND, group: Option<AppGroup>) {
    use menu::{Action, Entry, Icon, glyph};
    let action = |id: usize, glyph: char, text: &str| Action {
        id,
        icon: Icon::Glyph(glyph),
        text: text.to_string(),
        danger: false,
    };
    let item = |id: usize, glyph: char, text: &str| Entry::Item(action(id, glyph, text));
    let mut entries = Vec::new();
    let tasks = group.as_ref().map(jumplist::tasks).unwrap_or_default();
    match &group {
        Some(g) => {
            let pin = if pins::is_pinned(&g.exe) {
                action(CMD_PIN, glyph::UNPIN, "Desafixar")
            } else {
                action(CMD_PIN, glyph::PIN, "Fixar")
            };
            entries.push(Entry::Tiles(vec![
                pin,
                action(CMD_LOCATION, glyph::FOLDER, "Local"),
                action(CMD_ADMIN, glyph::SHIELD, "Admin"),
            ]));
            for (i, t) in tasks.iter().enumerate() {
                if t.separator {
                    entries.push(Entry::Separator);
                    continue;
                }
                entries.push(Entry::Item(Action {
                    id: CMD_TASK + i,
                    icon: Icon::App,
                    text: t.title.clone(),
                    danger: false,
                }));
            }
            if g.windows.is_empty() {
                entries.push(item(CMD_OPEN, glyph::OPEN, "Abrir"));
            } else {
                if !tasks.is_empty() {
                    entries.push(Entry::Separator);
                }
                let close = if g.windows.len() > 1 {
                    "Fechar todas as janelas"
                } else {
                    "Fechar a janela"
                };
                entries.push(item(CMD_RESTART, glyph::RESTART, "Reiniciar"));
                entries.push(item(CMD_CLOSE, glyph::CLOSE, close));
                entries.push(Entry::Item(Action {
                    danger: true,
                    ..action(CMD_KILL, glyph::END, "Finalizar tarefa")
                }));
            }
        }
        None => {
            entries.push(item(CMD_TASKMGR, glyph::MONITOR, "Gerenciador de Tarefas"));
            entries.push(item(
                CMD_SETTINGS,
                glyph::SETTINGS,
                "Configurações do kraken",
            ));
            if cfg!(debug_assertions) {
                entries.push(item(CMD_QUIT, glyph::CLOSE, "Sair do kraken (teste)"));
            }
        }
    }
    let app = group
        .as_ref()
        .and_then(|g| with_state(|st| icons::Image::clone(st.icons.get(&g.exe, 48))));
    match (popup(hwnd, app, entries), &group) {
        (CMD_PIN, Some(g)) => {
            if pins::is_pinned(&g.exe) {
                pins::unpin(&g.exe);
            } else {
                pins::pin(&g.exe, jumplist::store_id(g));
            }
            refresh_all(false);
        }
        (CMD_OPEN, Some(g)) => {
            hop_while_opening(g);
            actions::activate(g, false);
        }
        (CMD_RESTART, Some(g)) => actions::restart(g),
        (CMD_CLOSE, Some(g)) => actions::close_all(g),
        (CMD_KILL, Some(g)) => actions::kill_tree(g),
        (CMD_ADMIN, Some(g)) => actions::run_as_admin(g),
        (CMD_LOCATION, Some(g)) => actions::open_file_location(g),
        (CMD_TASKMGR, _) => actions::open_task_manager(),
        (CMD_SETTINGS, _) => actions::open_settings(),
        (CMD_QUIT, _) => unsafe { PostQuitMessage(0) },
        (c, _) if c >= CMD_TASK && c - CMD_TASK < tasks.len() => {
            jumplist::run(&tasks[c - CMD_TASK])
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn never_goes_past_the_edge_of_the_screen() {
        let h = 120;
        assert_eq!(sunk(0.0, h), (0, h));
        for n in 0..=100 {
            let (down, seen) = sunk(n as f32 / 100.0, h);
            assert_eq!(down + seen, h);
            assert!(seen >= 1);
        }
        // Before the first drawing.
        assert_eq!(sunk(1.0, 0).0, 0);
    }
}
