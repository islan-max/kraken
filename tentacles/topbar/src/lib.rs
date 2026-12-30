//! The bar at the top of every screen: the Windows symbol and the app in front on the left;
//! Bluetooth, network, sound, screen, battery and clock on the right. It takes its own strip of the screen, so maximized
//! windows start below it, and it only draws when something it shows changes.

pub mod alerts;
mod draw;
mod hint;
pub mod status;
mod strip;
mod watch;

use std::cell::{Cell, RefCell};

use draw::{Canvas, Ground, HEIGHT, Part, Spot, View};
use kraken_central::Place;
use kraken_core::config::{self, Config};
use kraken_core::win::{WideStr, from_wide};
use kraken_core::{Tentacle, info, names};
use kraken_dock::ears::{self, Beat};
use kraken_dock::glass::Composer;
use kraken_dock::gpu::Gpu;
use kraken_dock::menu::{self, Action, Entry, Icon, glyph};
use kraken_dock::render::Theme;
use kraken_dock::{actions, apps, monitors, progress};
use status::{Audio, Battery, Bluetooth, Ear, Network, NetworkWatch, Volume};
use strip::Strip;
use watch::Watch;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, HMONITOR, MONITORINFO};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Power::SetSuspendState;
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::Input::KeyboardAndMouse::{TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent};
use windows::Win32::UI::Shell::{
    ABE_TOP, ABM_NEW, ABM_REMOVE, ABM_SETPOS, ABN_POSCHANGED, APPBARDATA, SHAppBarMessage,
};
use windows::Win32::UI::WindowsAndMessaging::*;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

const CLASS: &str = "KrakenTopBar";
/// Waits for the screens to settle.
const TIMER_SCREENS: usize = 1;
const TIMER_STRIPS: usize = 7;
const STRIPS_MS: u32 = 400;
const SCREENS_MS: u32 = 300;
const TIMER_MINUTE: usize = 2;
/// See [`look_soon`].
const TIMER_LOOK: usize = 3;
const LOOK_MS: u32 = 400;
const TIMER_HOVER: usize = 4;
const HOVER_MS: u32 = 15;
/// How much of the highlight each step brings.
const HOVER_STEP: f32 = 0.2;
const WHEEL_STEP: f32 = 0.02;
const TIMER_INK: usize = 5;
const INK_STEP: f32 = 0.2;
const TIMER_CLOCK: usize = 6;
/// The mouse rested on something with words to show.
const TIMER_TIP: usize = 8;
const CLOCK_STEP: f32 = 0.09;
/// Lighter than this behind it and the text turns dark; darker than that and it turns white.
const INK_DARK: u8 = 150;
const INK_WHITE: u8 = 120;

/// Explorer speaks about the strip.
const WM_STRIP: u32 = WM_APP + 10;

const CMD_SETTINGS: usize = 1;
const CMD_SLEEP: usize = 2;
const CMD_RESTART: usize = 3;
const CMD_SHUTDOWN: usize = 4;
const CMD_TASKMGR: usize = 5;
const CMD_POWER_SCREEN: usize = 6;

struct Bar {
    hwnd: HWND,
    monitor: HMONITOR,
    rect: RECT,
    scale: f32,
    canvas: Option<Canvas>,
    /// The colours of the windows under the bar.
    strip: Option<Strip>,
    /// Colour of the text on each side, 0 (white) to 1 (dark): now, and where it is going.
    ink: [f32; 2],
    ink_goal: [f32; 2],
    spots: Vec<Spot>,
    /// How much of the clock is in the corner, 0–1; see [`clock_elsewhere`].
    clock: f32,
    hover: Option<Part>,
    /// The mouse is on the half with the icons: they stay where they are until it leaves.
    held: bool,
    shown: bool,
}

impl Bar {
    fn size(&self) -> (i32, i32) {
        (self.rect.right - self.rect.left, height(self.scale))
    }
}

struct State {
    bars: Vec<Bar>,
    config: Config,
    theme: Theme,
    composer: Option<Composer>,
    app: String,
    bluetooth: Bluetooth,
    network: Network,
    volume: Option<Volume>,
    /// The charge of the headset that sounds now, when it says.
    headset: Option<u8>,
    /// The microphone is muted.
    mic: bool,
    /// The island says rain is coming.
    rain: bool,
    /// What the last look at the system found; the microphone comes apart.
    polled: alerts::Set,
    battery: Option<Battery>,
    day: String,
    time: String,
    audio: Option<Audio>,
    _network_watch: Option<NetworkWatch>,
    watch: Option<Watch>,
    /// The window in front the last time, and whether it has a name to show.
    front: HWND,
    named: bool,
    focus_hook: HWINEVENTHOOK,
    /// Windows going away without another one coming to the front.
    minimize_hook: HWINEVENTHOOK,
    /// The window in front moving or growing.
    move_hook: HWINEVENTHOOK,
    /// The screen whose clock is in the island.
    clock_gone: Option<HMONITOR>,
    config_changed: u32,
    /// Explorer started again and forgot who had a strip.
    explorer_back: u32,
}

/// For photos and tests: the notices to show whatever the PC says (`-1`: the real ones).
static PRETEND: std::sync::atomic::AtomicIsize = std::sync::atomic::AtomicIsize::new(-1);

/// Shows these notices, as bits of [`alerts::Set`], instead of the real ones.
pub fn pretend_alerts(bits: usize) {
    PRETEND.store(bits as isize, std::sync::atomic::Ordering::Relaxed);
}

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
    static MENU_OPEN: Cell<bool> = const { Cell::new(false) };
    static SCREENS: RefCell<monitors::Changes> = const { RefCell::new(monitors::Changes::new()) };
    /// What is about to be read again: the notices, the Bluetooth.
    static LOOK: Cell<(bool, bool)> = const { Cell::new((false, false)) };
    /// How many times the bars were made.
    static TIMES: Cell<u32> = const { Cell::new(0) };
}

/// None while the bar is off, or busy further up in this same thread.
fn with_state<R>(f: impl FnOnce(&mut State) -> R) -> Option<R> {
    STATE.with(|s| s.try_borrow_mut().ok()?.as_mut().map(f))
}

fn height(scale: f32) -> i32 {
    (HEIGHT * scale).round() as i32
}

pub struct TopBar;

impl Tentacle for TopBar {
    fn name(&self) -> &'static str {
        "barra de cima"
    }

    fn enable(&mut self) -> windows::core::Result<()> {
        register_class()?;
        let config = Config::load();
        let (day, time, _) = status::clock();
        let state = State {
            bars: Vec::new(),
            theme: kraken_dock::theme_for(&config),
            config,
            composer: Composer::new()
                .inspect_err(|e| info!("barra de cima: sem vidro ({e})"))
                .ok(),
            app: front_app(unsafe { GetForegroundWindow() }).unwrap_or_default(),
            bluetooth: Bluetooth::Missing,
            network: Network::Off,
            volume: None,
            headset: None,
            mic: false,
            rain: false,
            polled: alerts::Set::default(),
            battery: status::battery(),
            day,
            time,
            audio: Audio::new()
                .inspect_err(|e| info!("barra de cima: sem som ({e})"))
                .ok(),
            _network_watch: NetworkWatch::new(),
            watch: None,
            front: HWND::default(),
            named: false,
            focus_hook: unsafe {
                SetWinEventHook(
                    EVENT_SYSTEM_FOREGROUND,
                    EVENT_SYSTEM_FOREGROUND,
                    None,
                    Some(on_focus),
                    0,
                    0,
                    WINEVENT_OUTOFCONTEXT,
                )
            },
            minimize_hook: unsafe {
                SetWinEventHook(
                    EVENT_SYSTEM_MINIMIZESTART,
                    EVENT_SYSTEM_MINIMIZEEND,
                    None,
                    Some(on_move),
                    0,
                    0,
                    WINEVENT_OUTOFCONTEXT,
                )
            },
            move_hook: watch_moves(unsafe { GetForegroundWindow() }),
            clock_gone: None,
            config_changed: unsafe {
                RegisterWindowMessageW(WideStr::new(config::CHANGED).pcwstr())
            },
            explorer_back: unsafe {
                RegisterWindowMessageW(WideStr::new("TaskbarCreated").pcwstr())
            },
        };
        STATE.with(|s| *s.borrow_mut() = Some(state));
        with_state(|st| {
            st.volume = st.audio.as_ref().and_then(Audio::read);
            st.mic = st.audio.as_ref().is_some_and(Audio::mic_muted);
        });
        rebuild();
        status::read_network();
        // After the bars, which are who it tells.
        let watch = Watch::new();
        with_state(|st| st.watch = watch);
        ears::listen(on_beat);
        info!("barra de cima ligada");
        Ok(())
    }

    fn disable(&mut self) {
        ears::forget(on_beat);
        status::listen(Ear::Bar, HWND::default());
        strip::stop();
        let Some(st) = STATE.with(|s| s.borrow_mut().take()) else {
            return;
        };
        unsafe {
            for h in [st.focus_hook, st.minimize_hook, st.move_hook] {
                let _ = UnhookWinEvent(h);
            }
        }
        hint::forget();
        st.bars.iter().for_each(release);
        if !explorer_runs() {
            restore_work_area();
        }
        info!("barra de cima desligada");
    }
}

/// Gives the strip of every screen back to the windows. Also for after a crash.
pub fn restore_work_area() {
    for m in monitors::list() {
        set_work_top(m.handle, 0);
    }
}

/// The island shows the clock on this screen: it slides out of the corner of that bar, and back
/// when it is not there any more.
pub fn clock_elsewhere(on: Option<HMONITOR>) {
    let first = with_state(|st| {
        let news = std::mem::replace(&mut st.clock_gone, on) != on;
        st.bars.first().filter(|_| news).map(|b| b.hwnd)
    });
    if let Some(Some(h)) = first {
        unsafe { SetTimer(Some(h), TIMER_CLOCK, HOVER_MS, None) };
    }
}

/// Says whether the mouse is on the icons of this bar. The clock never pushes them away from
/// under it, or turning the volume would lose the volume.
fn hold(hwnd: HWND, on: bool) {
    let first = with_state(|st| {
        let b = st.bars.iter_mut().find(|b| b.hwnd == hwnd)?;
        let let_go = std::mem::replace(&mut b.held, on) && !on;
        st.bars.first().filter(|_| let_go).map(|b| b.hwnd)
    });
    if let Some(Some(h)) = first {
        unsafe { SetTimer(Some(h), TIMER_CLOCK, HOVER_MS, None) };
    }
}

fn clock_step(hwnd: HWND) {
    let moving = with_state(|st| {
        let mut moving = false;
        for i in 0..st.bars.len() {
            let b = &mut st.bars[i];
            let goal = if st.clock_gone == Some(b.monitor) {
                0.0
            } else {
                1.0
            };
            if b.clock != goal && !b.held {
                b.clock += (goal - b.clock).clamp(-CLOCK_STEP, CLOCK_STEP);
                moving = true;
                paint(st, i);
            }
        }
        moving
    });
    if moving != Some(true) {
        unsafe {
            let _ = KillTimer(Some(hwnd), TIMER_CLOCK);
        }
    }
}

/// Tells the running bar to close.
pub fn ask_running_to_quit() {
    unsafe {
        if let Ok(h) = FindWindowW(WideStr::new(CLASS).pcwstr(), None) {
            let _ = PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0));
        }
    }
}

fn monitor_info(m: HMONITOR) -> MONITORINFO {
    let mut mi = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    unsafe {
        let _ = GetMonitorInfoW(m, &mut mi);
    }
    mi
}

/// Asks for the strip at the top of the screen, so that maximized windows start below it. While
/// explorer runs it is the one that shares the screen out. But it says yes and gives nothing when
/// another screen is right above this one; then, and without explorer, Windows is told directly.
/// Explorer may take that back at any time: see [`strips_again`].
fn reserve(b: &Bar) {
    let (_, h) = b.size();
    let mut abd = APPBARDATA {
        cbSize: std::mem::size_of::<APPBARDATA>() as u32,
        hWnd: b.hwnd,
        uCallbackMessage: WM_STRIP,
        uEdge: ABE_TOP,
        rc: RECT {
            bottom: b.rect.top + h,
            ..b.rect
        },
        ..Default::default()
    };
    progress::step_aside(|| unsafe {
        // Says no when it is already registered, and that is fine.
        SHAppBarMessage(ABM_NEW, &mut abd);
        SHAppBarMessage(ABM_SETPOS, &mut abd);
    });
    if monitor_info(b.monitor).rcWork.top < b.rect.top + h {
        set_work_top(b.monitor, h);
    }
}

fn release(b: &Bar) {
    let mut abd = APPBARDATA {
        cbSize: std::mem::size_of::<APPBARDATA>() as u32,
        hWnd: b.hwnd,
        ..Default::default()
    };
    progress::step_aside(|| unsafe { SHAppBarMessage(ABM_REMOVE, &mut abd) });
    // What explorer did not give, it does not take back either.
    if monitor_info(b.monitor).rcWork.top == b.rect.top + b.size().1 {
        set_work_top(b.monitor, 0);
    }
    unsafe {
        let _ = DestroyWindow(b.hwnd);
    }
}

/// The shell window only exists while explorer is the shell.
fn explorer_runs() -> bool {
    !unsafe { GetShellWindow() }.is_invalid()
}

fn set_work_top(m: HMONITOR, h: i32) {
    let mi = monitor_info(m);
    if mi.rcMonitor.right <= mi.rcMonitor.left {
        return; // Unplugged.
    }
    let mut area = mi.rcWork;
    area.top = mi.rcMonitor.top + h;
    if area.top == mi.rcWork.top {
        return;
    }
    let set = unsafe {
        SystemParametersInfoW(
            SPI_SETWORKAREA,
            0,
            Some(&mut area as *mut _ as *mut _),
            SPIF_SENDCHANGE,
        )
    };
    if let Err(e) = set {
        info!("barra de cima: não deu para reservar o espaço ({e})");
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

/// Changes every time the bars are made again: they come out over whatever was over them.
pub fn times_built() -> u32 {
    TIMES.get()
}

/// One bar for each screen there is now.
fn rebuild() {
    SCREENS.with(|s| s.borrow_mut().built());
    TIMES.set(TIMES.get() + 1);
    let old = with_state(|st| std::mem::take(&mut st.bars)).unwrap_or_default();
    old.iter().for_each(release);
    drop(old);
    let (changed, explorer_back) =
        with_state(|st| (st.config_changed, st.explorer_back)).unwrap_or_default();
    let mut bars = Vec::new();
    for m in monitors::list() {
        let rect = monitor_info(m.handle).rcMonitor;
        let scale = monitors::top_scale(m.handle);
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_NOREDIRECTIONBITMAP | WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE,
                WideStr::new(CLASS).pcwstr(),
                WideStr::new("kraken barra de cima").pcwstr(),
                WS_POPUP,
                rect.left,
                rect.top,
                rect.right - rect.left,
                height(scale),
                None,
                None,
                GetModuleHandleW(None).ok().map(|h| h.into()),
                None,
            )
        };
        let Ok(hwnd) = hwnd else { continue };
        unsafe {
            // kraken runs as admin; the panel and `--sair` do not.
            let _ = ChangeWindowMessageFilterEx(hwnd, changed, MSGFLT_ALLOW, None);
            let _ = ChangeWindowMessageFilterEx(hwnd, explorer_back, MSGFLT_ALLOW, None);
            let _ = ChangeWindowMessageFilterEx(hwnd, WM_STRIP, MSGFLT_ALLOW, None);
            let _ = ChangeWindowMessageFilterEx(hwnd, WM_CLOSE, MSGFLT_ALLOW, None);
        }
        bars.push(Bar {
            hwnd,
            monitor: m.handle,
            rect,
            scale,
            canvas: None,
            strip: Strip::new(&rect, height(scale))
                .inspect_err(|e| info!("barra de cima: sem a cor das janelas ({e})"))
                .ok(),
            ink: [0.0; 2],
            ink_goal: [0.0; 2],
            spots: Vec::new(),
            clock: 1.0,
            hover: None,
            held: false,
            shown: false,
        });
    }
    let Some(first) = bars.first().map(|b| b.hwnd) else {
        return;
    };
    // Outside the state: explorer answers by calling the windows back.
    bars.iter().for_each(reserve);
    with_state(|st| st.bars = bars);
    status::listen(Ear::Bar, first);
    // What was about to be read when the bars were made again.
    LOOK.set((false, false));
    look_soon(first, true, true);
    unsafe {
        SetTimer(Some(first), TIMER_MINUTE, status::clock().2, None);
        SetTimer(Some(first), TIMER_CLOCK, HOVER_MS, None);
    }
    paint_all();
    watch();
    // The island looks for the new bar.
    ears::wake();
}

fn paint_all() {
    with_state(|st| {
        for i in 0..st.bars.len() {
            paint(st, i);
        }
    });
}

fn paint(st: &mut State, i: usize) {
    let b = &mut st.bars[i];
    let (w, h) = b.size();
    if b.canvas.is_none() {
        let made =
            Gpu::shared().and_then(|g| Canvas::new(&g, b.hwnd, (w as u32, h as u32), b.scale));
        match made {
            Ok(c) => b.canvas = Some(c),
            Err(e) => {
                info!("barra de cima: não deu para desenhar ({e})");
                Gpu::forget();
                return;
            }
        }
    }
    let view = View {
        app: &st.app,
        bluetooth: st.bluetooth,
        network: st.network,
        volume: st.volume,
        alerts: match PRETEND.load(std::sync::atomic::Ordering::Relaxed) {
            -1 => st
                .polled
                .with(alerts::Kind::Mic, st.mic)
                .with(alerts::Kind::Rain, st.rain),
            bits => alerts::Set::from_bits(bits as usize),
        },
        battery: st.battery,
        day: &st.day,
        time: &st.time,
        // Slow at both ends.
        clock: b.clock * b.clock * (3.0 - 2.0 * b.clock),
    };
    let Some(c) = b.canvas.as_mut() else { return };
    match c.draw(
        (w as f32, h as f32),
        &view,
        Ground {
            ink: b.ink,
            wallpaper: b.strip.as_ref().is_none_or(|s| s.covers().is_empty()),
        },
        st.theme.accent,
        &b.spots,
    ) {
        Ok(spots) => b.spots = spots,
        Err(e) => {
            // The card was reset (new driver, for example): start over at the next change.
            info!("barra de cima: placa de vídeo reiniciada ({e})");
            b.canvas = None;
            Gpu::forget();
        }
    }
}

/// Makes the bars again when the screens changed and already settled.
fn check_screens(hwnd: HWND) {
    if SCREENS.with(|s| s.borrow_mut().settled()) {
        let _ = unsafe { KillTimer(Some(hwnd), TIMER_SCREENS) };
        rebuild();
    }
}

fn on_beat(beat: Beat) -> bool {
    if beat.pulse {
        match with_state(|st| st.bars.first().map(|b| b.hwnd)) {
            Some(Some(h)) => {
                check_screens(h);
                strips_again();
            }
            // The last time there was no screen to put a bar on.
            Some(None) => rebuild(),
            None => {}
        }
    }
    if beat.slow {
        name_front(unsafe { GetForegroundWindow() });
        watch();
    }
    false
}

/// Hides under games and videos in full screen.
fn watch() {
    let bars: Vec<(HWND, HMONITOR, RECT, bool)> = with_state(|st| {
        let all = st.bars.iter();
        all.map(|b| (b.hwnd, b.monitor, b.rect, b.shown)).collect()
    })
    .unwrap_or_default();
    for (hwnd, monitor, rect, shown) in bars {
        let show = !kraken_dock::fullscreen(monitor, &rect);
        if show == shown {
            continue;
        }
        with_state(|st| {
            if let Some(b) = st.bars.iter_mut().find(|b| b.hwnd == hwnd) {
                b.shown = show;
            }
        });
        let strip = with_state(|st| {
            let b = st.bars.iter().find(|b| b.hwnd == hwnd)?;
            b.strip.as_ref().map(|s| s.hwnd)
        });
        unsafe {
            let how = if show { SW_SHOWNOACTIVATE } else { SW_HIDE };
            let _ = ShowWindow(hwnd, how);
            if let Some(Some(s)) = strip {
                let _ = ShowWindow(s, how);
                let _ = SetWindowPos(
                    s,
                    Some(hwnd),
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                );
            }
        }
        measure();
    }
    follow();
}

/// Takes the colours of the windows that touch each bar now.
fn follow() {
    let changed = with_state(|st| {
        let mut any = false;
        for i in 0..st.bars.len() {
            let b = &mut st.bars[i];
            let h = height(b.scale);
            let Some(s) = b.strip.as_mut().filter(|_| b.shown) else {
                continue;
            };
            let was = s.covers().is_empty();
            if s.follow(strip::touching(&b.rect, h)) {
                any = true;
                if was != s.covers().is_empty() {
                    paint(st, i);
                }
            }
        }
        any
    });
    if changed == Some(true) {
        measure();
    }
}

/// Asks how light the bars on screen are.
fn measure() {
    let spots = with_state(|st| {
        let on = st.bars.iter().filter(|b| b.shown);
        on.map(|b| strip::Spot {
            hwnd: b.hwnd.0 as isize,
            x: b.rect.left,
            y: b.rect.top,
            w: b.size().0,
            alive: b.strip.as_ref().is_some_and(|s| !s.covers().is_empty()),
        })
        .collect::<Vec<_>>()
    });
    strip::measure(spots.unwrap_or_default());
}

/// The text turns dark over light colours, and back, each side on its own.
fn ink(hwnd: HWND, light: [u8; 2]) {
    let turning = with_state(|st| {
        let b = st.bars.iter_mut().find(|b| b.hwnd == hwnd)?;
        for (goal, light) in b.ink_goal.iter_mut().zip(light) {
            if light >= INK_DARK {
                *goal = 1.0;
            } else if light <= INK_WHITE {
                *goal = 0.0;
            }
        }
        Some(b.ink != b.ink_goal)
    });
    if turning.flatten() == Some(true) {
        unsafe { SetTimer(Some(hwnd), TIMER_INK, HOVER_MS, None) };
    }
}

fn ink_step(hwnd: HWND) {
    let turning = with_state(|st| {
        let i = st.bars.iter().position(|b| b.hwnd == hwnd)?;
        let b = &mut st.bars[i];
        for (now, goal) in b.ink.iter_mut().zip(b.ink_goal) {
            *now += (goal - *now).clamp(-INK_STEP, INK_STEP);
            if (*now - goal).abs() < 0.01 {
                *now = goal;
            }
        }
        let turning = b.ink != b.ink_goal;
        paint(st, i);
        Some(turning)
    });
    if turning.flatten() != Some(true) {
        unsafe {
            let _ = KillTimer(Some(hwnd), TIMER_INK);
        }
    }
}

/// Hears the window in front move, and change its title, as when another tab of the browser comes
/// up with other colours. Only its thread: the mouse also counts as something moving,
/// and hearing every thread would wake the bar at each step of it.
fn watch_moves(hwnd: HWND) -> HWINEVENTHOOK {
    let mut pid = 0;
    unsafe {
        let thread = GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if thread == 0 {
            return HWINEVENTHOOK::default();
        }
        SetWinEventHook(
            EVENT_OBJECT_LOCATIONCHANGE,
            EVENT_OBJECT_NAMECHANGE,
            None,
            Some(on_move),
            pid,
            thread,
            WINEVENT_OUTOFCONTEXT,
        )
    }
}

unsafe extern "system" fn on_move(
    _: HWINEVENTHOOK,
    event: u32,
    hwnd: HWND,
    object: i32,
    child: i32,
    _: u32,
    _: u32,
) {
    let whole = object == OBJID_WINDOW.0 && child == 0;
    if whole && unsafe { GetAncestor(hwnd, GA_ROOT) } == hwnd {
        if event == EVENT_OBJECT_NAMECHANGE {
            measure();
        } else {
            follow();
        }
    }
}

/// The name of the program in front. None for windows that are not an app (kraken's own, the
/// Windows ones that come and go): the bar keeps the last one.
const PANELS: [&str; 4] = [
    "shellhost.exe",
    "shellexperiencehost.exe",
    "searchhost.exe",
    "startmenuexperiencehost.exe",
];

fn front_app(hwnd: HWND) -> Option<String> {
    if hwnd.is_invalid() {
        return None;
    }
    let class = apps::class_name(hwnd);
    if matches!(class.as_str(), "Progman" | "WorkerW") {
        return Some("Área de trabalho".into());
    }
    if class.starts_with("Kraken")
        || matches!(
            class.as_str(),
            "Shell_TrayWnd"
                | "Shell_SecondaryTrayWnd"
                | "ForegroundStaging"
                | "XamlExplorerHostIslandWindow"
        )
    {
        return None;
    }
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
    let exe = apps::process_path(pid)?;
    // Panels of Windows (networks, search, Start) come and go over the app in use.
    let file = exe.rsplit('\\').next().unwrap_or(&exe).to_lowercase();
    if PANELS.contains(&file.as_str()) {
        return None;
    }
    // Store apps live in a window of Windows itself: the title is what people know.
    if exe.to_lowercase().ends_with(r"\applicationframehost.exe") {
        let mut title = [0u16; 128];
        unsafe { GetWindowTextW(hwnd, &mut title) };
        return Some(from_wide(&title)).filter(|t| !t.is_empty());
    }
    Some(names::of(&exe))
}

/// Shows the name of the app in front. Not only when Windows says that it changed: that may come
/// while the bar is busy, or before the window has a title, and the old name would stay for ever.
fn name_front(hwnd: HWND) {
    if with_state(|st| std::mem::replace(&mut st.front, hwnd) == hwnd && st.named) == Some(true) {
        return;
    }
    let app = front_app(hwnd);
    with_state(|st| st.named = app.is_some());
    if let Some(app) = app {
        update(|st| std::mem::replace(&mut st.app, app.clone()) != app);
    }
}

unsafe extern "system" fn on_focus(
    _: HWINEVENTHOOK,
    _: u32,
    hwnd: HWND,
    _: i32,
    _: i32,
    _: u32,
    _: u32,
) {
    name_front(hwnd);
    let old = with_state(|st| std::mem::replace(&mut st.move_hook, watch_moves(hwnd)));
    if let Some(old) = old {
        unsafe {
            let _ = UnhookWinEvent(old);
        }
    }
    watch();
}

/// Draws again only if `change` says that something is different.
fn update(change: impl FnOnce(&mut State) -> bool) {
    if with_state(change) == Some(true) {
        paint_all();
    }
}

fn part_at(hwnd: HWND, x: i32) -> Option<Part> {
    with_state(|st| {
        let b = st.bars.iter().find(|b| b.hwnd == hwnd)?;
        let x = x as f32;
        let mut on = b.spots.iter().filter(|s| x >= s.x && x < s.x + s.w);
        // The corners of the screen belong to the pieces next to them.
        let at = on.next().map(|s| s.part);
        at.or_else(|| (x < b.size().0 as f32 / 2.0 && x < 40.0).then_some(Part::Symbol))
    })
    .flatten()
}

fn set_hover(hwnd: HWND, part: Option<Part>) {
    let moved = with_state(|st| {
        let b = st.bars.iter_mut().find(|b| b.hwnd == hwnd)?;
        let part = part.filter(|p| p.clickable());
        Some(std::mem::replace(&mut b.hover, part) != part)
    });
    if moved.flatten() == Some(true) {
        unsafe { SetTimer(Some(hwnd), TIMER_HOVER, HOVER_MS, None) };
        hint::hide();
        unsafe {
            if matches!(part, Some(Part::Battery | Part::Volume)) {
                SetTimer(Some(hwnd), TIMER_TIP, hint::REST_MS, None);
            } else {
                let _ = KillTimer(Some(hwnd), TIMER_TIP);
            }
        }
    }
}

/// The mouse rested: say what the piece under it knows.
fn tip_step(hwnd: HWND) {
    unsafe {
        let _ = KillTimer(Some(hwnd), TIMER_TIP);
    }
    let at = with_state(|st| {
        let b = st.bars.iter().find(|b| b.hwnd == hwnd)?;
        let s = b.spots.iter().find(|s| Some(s.part) == b.hover)?;
        let x = b.rect.left + (s.x + s.w / 2.0) as i32;
        Some((s.part, x, b.rect.top + height(b.scale)))
    })
    .flatten();
    let text = match at {
        Some((Part::Battery, ..)) => hint::battery(),
        Some((Part::Volume, ..)) => {
            let (volume, charge) = with_state(|st| (st.volume, st.headset)).unwrap_or_default();
            hint::sound(volume, charge)
        }
        _ => None,
    };
    if let (Some((_, x, y)), Some(text)) = (at, text) {
        hint::show(hwnd, &text, x, y + 4);
    }
}

/// One step of the highlight; stops the timer when it arrives.
fn hover_step(hwnd: HWND) {
    let moving = with_state(|st| {
        let i = st.bars.iter().position(|b| b.hwnd == hwnd)?;
        let b = &mut st.bars[i];
        let mut moving = false;
        for s in &mut b.spots {
            let goal = if b.hover == Some(s.part) { 1.0 } else { 0.0 };
            if s.lit != goal {
                let step = (goal - s.lit).clamp(-HOVER_STEP, HOVER_STEP);
                s.lit = (s.lit + step).clamp(0.0, 1.0);
                moving = true;
            }
        }
        if moving {
            paint(st, i);
        }
        Some(moving)
    });
    if moving.flatten() != Some(true) {
        unsafe {
            let _ = KillTimer(Some(hwnd), TIMER_HOVER);
        }
    }
}

/// A click on the bar; `None` is where there is no piece.
fn click(hwnd: HWND, part: Option<Part>) {
    // The tip would stay over the panel.
    unsafe {
        let _ = KillTimer(Some(hwnd), TIMER_TIP);
    }
    hint::hide();
    let place = match part {
        Some(Part::Network) => Place::Network,
        Some(Part::Volume) => Place::Volume,
        Some(Part::Bluetooth) => Place::Bluetooth,
        Some(Part::Screen) => Place::Screen,
        Some(Part::Battery) => Place::Battery,
        Some(Part::Symbol | Part::App | Part::Clock | Part::Alert) | None => {
            kraken_central::close();
            if part == Some(Part::Symbol) {
                kraken_menu(hwnd);
            }
            return;
        }
    };
    // The bar only shows: who turns things on and off is the Central.
    kraken_central::point_to(place);
}

fn kraken_menu(hwnd: HWND) {
    if MENU_OPEN.replace(true) {
        return;
    }
    let item = |id, glyph, text: &str, danger| {
        Entry::Item(Action {
            id,
            icon: Icon::Glyph(glyph),
            text: text.into(),
            danger,
        })
    };
    let place = with_state(|st| {
        let b = st.bars.iter().find(|b| b.hwnd == hwnd)?;
        let s = b.spots.iter().find(|s| s.part == Part::Symbol)?;
        Some((
            (
                b.rect.left + (s.x + s.w / 2.0) as i32,
                b.rect.top + height(b.scale),
            ),
            b.rect,
            (b.scale / 1.25).max(1.0),
            (st.theme.light, st.theme.accent),
            st.composer.clone().filter(|_| st.config.power.blur),
        ))
    });
    if let (Some(Some((anchor, mon, u, colours, composer))), Ok(gpu)) = (place, Gpu::shared()) {
        let chosen = menu::show(
            &gpu,
            composer.as_ref(),
            colours,
            u,
            anchor,
            menu::Side::Below,
            mon,
            None,
            vec![
                item(
                    CMD_SETTINGS,
                    glyph::SETTINGS,
                    "Configurações do Kraken",
                    false,
                ),
                item(CMD_TASKMGR, glyph::MONITOR, "Gerenciador de Tarefas", false),
                Entry::Separator,
                item(CMD_POWER_SCREEN, glyph::SHUTDOWN, "Tela de energia", false),
                item(CMD_SLEEP, glyph::SLEEP, "Suspender", false),
                item(CMD_RESTART, glyph::REBOOT, "Reiniciar", false),
                item(CMD_SHUTDOWN, glyph::SHUTDOWN, "Desligar", true),
            ],
        );
        match chosen {
            Some(CMD_SETTINGS) => actions::open_settings(),
            Some(CMD_TASKMGR) => actions::open_task_manager(),
            Some(CMD_POWER_SCREEN) => {
                if let Some(choice) =
                    kraken_dock::power::show(&gpu, composer.as_ref(), colours.0, u, mon)
                {
                    kraken_dock::power::run(choice);
                }
            }
            Some(CMD_SLEEP) => {
                // Off this thread: it only comes back when the PC wakes up.
                std::thread::spawn(|| unsafe { SetSuspendState(0, 0, 0) });
            }
            Some(CMD_RESTART) if sure("Reiniciar o PC agora?") => power("/r"),
            Some(CMD_SHUTDOWN) if sure("Desligar o PC agora?") => power("/s"),
            _ => {}
        }
    }
    MENU_OPEN.set(false);
}

fn sure(question: &str) -> bool {
    unsafe {
        MessageBoxW(
            None,
            WideStr::new(question).pcwstr(),
            WideStr::new("Kraken").pcwstr(),
            MB_YESNO | MB_ICONQUESTION | MB_DEFBUTTON2 | MB_TOPMOST | MB_SETFOREGROUND,
        ) == IDYES
    }
}

/// Without forcing: an app with unsaved work can still hold it.
fn power(how: &str) {
    use std::os::windows::process::CommandExt;
    const NO_WINDOW: u32 = 0x0800_0000;
    let started = std::process::Command::new("shutdown.exe")
        .args([how, "/t", "0"])
        .creation_flags(NO_WINDOW)
        .spawn();
    if let Err(e) = started {
        info!("barra de cima: shutdown falhou ({e})");
    }
}

fn low(l: LPARAM) -> i32 {
    (l.0 & 0xFFFF) as i16 as i32
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
        WM_MOUSEMOVE => {
            let mut t = TRACKMOUSEEVENT {
                cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: hwnd,
                dwHoverTime: 0,
            };
            unsafe {
                let _ = TrackMouseEvent(&mut t);
            }
            let half = with_state(|st| {
                let b = st.bars.iter().find(|b| b.hwnd == hwnd)?;
                Some(b.size().0 / 2)
            });
            hold(hwnd, half.flatten().is_some_and(|h| low(lp) > h));
            set_hover(hwnd, part_at(hwnd, low(lp)));
            return LRESULT(0);
        }
        WM_MOUSELEAVE => {
            hold(hwnd, false);
            set_hover(hwnd, None);
            return LRESULT(0);
        }
        WM_LBUTTONUP => {
            click(hwnd, part_at(hwnd, low(lp)));
            return LRESULT(0);
        }
        WM_MBUTTONUP => {
            if part_at(hwnd, low(lp)) == Some(Part::Volume) {
                with_state(|st| st.audio.as_ref().map(Audio::toggle_mute));
            }
            return LRESULT(0);
        }
        WM_MOUSEWHEEL => {
            // The wheel comes in screen coordinates.
            let mut r = RECT::default();
            let _ = unsafe { GetWindowRect(hwnd, &mut r) };
            let p = POINT {
                x: low(lp) - r.left,
                y: 0,
            };
            if part_at(hwnd, p.x) == Some(Part::Volume) {
                let turns = ((wp.0 >> 16) & 0xFFFF) as i16 as f32 / WHEEL_DELTA as f32;
                with_state(|st| st.audio.as_ref().map(|a| a.nudge(turns * WHEEL_STEP)));
            }
            return LRESULT(0);
        }
        WM_TIMER => {
            match wp.0 {
                TIMER_SCREENS => check_screens(hwnd),
                TIMER_STRIPS => {
                    let _ = unsafe { KillTimer(Some(hwnd), TIMER_STRIPS) };
                    strips_again();
                }
                TIMER_LOOK => look(hwnd),
                TIMER_INK => ink_step(hwnd),
                TIMER_CLOCK => clock_step(hwnd),
                TIMER_HOVER => hover_step(hwnd),
                TIMER_TIP => tip_step(hwnd),
                TIMER_MINUTE => minute(hwnd),
                _ => {}
            }
            return LRESULT(0);
        }
        WM_TIMECHANGE => minute(hwnd),
        WM_POWERBROADCAST => {
            let now = status::battery();
            update(|st| std::mem::replace(&mut st.battery, now) != now);
            // Waking up: the time and the network are old.
            minute(hwnd);
            status::read_network();
            return LRESULT(1);
        }
        status::WM_DEVICE | status::WM_VOLUME => {
            update(|st| {
                if msg == status::WM_DEVICE {
                    if let Some(a) = &mut st.audio {
                        a.reconnect();
                    }
                    // Another output, another headset to hear the charge of.
                    if let Some(w) = &st.watch {
                        w.output_changed();
                    }
                }
                let now = st.audio.as_ref().and_then(Audio::read);
                let mic = st.audio.as_ref().is_some_and(Audio::mic_muted);
                let moved = std::mem::replace(&mut st.volume, now) != now;
                std::mem::replace(&mut st.mic, mic) != mic || moved
            });
            return LRESULT(0);
        }
        status::WM_NETWORK => {
            // A VPN comes with the network; with only the signal (1) it does not.
            if wp.0 == 0 {
                look_soon(hwnd, true, false);
            }
            status::read_network();
            return LRESULT(0);
        }
        status::WM_NOTICE_NEWS => {
            look_soon(hwnd, true, false);
            return LRESULT(0);
        }
        status::WM_BLUETOOTH_NEWS => {
            look_soon(hwnd, false, true);
            return LRESULT(0);
        }
        status::WM_NETWORK_READ => {
            let now = Network::unpack(wp.0);
            update(|st| std::mem::replace(&mut st.network, now) != now);
            return LRESULT(0);
        }
        status::WM_RAIN => {
            let now = wp.0 == 1;
            update(|st| std::mem::replace(&mut st.rain, now) != now);
            return LRESULT(0);
        }
        status::WM_HEADSET_READ => {
            let now = (wp.0 != status::NO_CHARGE).then_some(wp.0 as u8);
            update(|st| std::mem::replace(&mut st.headset, now) != now);
            return LRESULT(0);
        }
        status::WM_ALERTS_READ => {
            let now = alerts::Set::from_bits(wp.0);
            update(|st| std::mem::replace(&mut st.polled, now) != now);
            return LRESULT(0);
        }
        status::WM_BLUETOOTH_READ => {
            let now = Bluetooth::unpack(wp.0);
            update(|st| std::mem::replace(&mut st.bluetooth, now) != now);
            return LRESULT(0);
        }
        status::WM_INK => {
            ink(hwnd, [wp.0 as u8, lp.0 as u8]);
            return LRESULT(0);
        }
        // Something was plugged or connected; every bar hears it, one asks.
        WM_DEVICECHANGE => {
            if with_state(|st| st.bars.first().map(|b| b.hwnd)).flatten() == Some(hwnd) {
                // A pen drive, for one.
                look_soon(hwnd, true, true);
            }
        }
        WM_DISPLAYCHANGE => {
            // The way the screens are used may be one of the notices.
            look_soon(hwnd, true, false);
            SCREENS.with(|s| s.borrow_mut().tell());
            unsafe { SetTimer(Some(hwnd), TIMER_SCREENS, SCREENS_MS, None) };
            return LRESULT(0);
        }
        WM_DPICHANGED => return LRESULT(0),
        WM_SETTINGCHANGE if wp.0 == SPI_SETWORKAREA.0 as usize => {
            // Only when it is quiet again, or we and explorer could answer each other for ever.
            unsafe { SetTimer(Some(hwnd), TIMER_STRIPS, STRIPS_MS, None) };
        }
        WM_SETTINGCHANGE | WM_DWMCOLORIZATIONCOLORCHANGED => {
            with_state(|st| st.theme = kraken_dock::theme_for(&st.config));
            paint_all();
        }
        // Another bar came or left: ask for the same strip again.
        WM_STRIP => {
            if wp.0 == ABN_POSCHANGED as usize {
                strip_again(hwnd);
            }
            return LRESULT(0);
        }
        WM_CLOSE => {
            unsafe { PostQuitMessage(0) };
            return LRESULT(0);
        }
        _ if msg != 0 && with_state(|st| st.config_changed) == Some(msg) => {
            with_state(|st| {
                st.config = Config::load();
                st.theme = kraken_dock::theme_for(&st.config);
            });
            paint_all();
            return LRESULT(0);
        }
        _ if msg != 0 && with_state(|st| st.explorer_back) == Some(msg) => strip_again(hwnd),
        _ => {}
    }
    unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
}

/// Asks again for the strips that were lost, on every screen.
fn strips_again() {
    let bars: Vec<HWND> =
        with_state(|st| st.bars.iter().map(|b| b.hwnd).collect()).unwrap_or_default();
    bars.into_iter().for_each(strip_again);
}

/// Only when the strip was really lost, or two bars would answer each other for ever.
fn strip_again(hwnd: HWND) {
    let bar = with_state(|st| {
        let b = st.bars.iter().find(|b| b.hwnd == hwnd)?;
        let lost = monitor_info(b.monitor).rcWork.top < b.rect.top + height(b.scale);
        lost.then(|| Bar {
            canvas: None,
            strip: None,
            spots: Vec::new(),
            ..*b
        })
    });
    if let Some(Some(b)) = bar {
        reserve(&b);
    }
}

/// Reads the notices or the Bluetooth in a moment. Windows tells many things at once (a cable, a
/// VPN, a device coming), and one look answers them all.
fn look_soon(hwnd: HWND, notices: bool, bluetooth: bool) {
    let (n, b) = LOOK.get();
    LOOK.set((n || notices, b || bluetooth));
    if !n && !b {
        unsafe { SetTimer(Some(hwnd), TIMER_LOOK, LOOK_MS, None) };
    }
}

fn look(hwnd: HWND) {
    let _ = unsafe { KillTimer(Some(hwnd), TIMER_LOOK) };
    let (notices, bluetooth) = LOOK.take();
    if notices {
        status::read_alerts();
    }
    if bluetooth {
        status::read_bluetooth();
    }
}

/// Shows the new minute and waits for the next one.
fn minute(hwnd: HWND) {
    let (day, time, next) = status::clock();
    // Only the first bar keeps the clock.
    if with_state(|st| st.bars.first().map(|b| b.hwnd)).flatten() != Some(hwnd) {
        return;
    }
    unsafe { SetTimer(Some(hwnd), TIMER_MINUTE, next, None) };
    status::look_at_disks();
    // Windows was once seen losing the warning that a use was over (see senses.rs, in the
    // island): while the location is in use, look again along with the clock.
    if with_state(|st| st.polled.has(alerts::Kind::Location)) == Some(true) {
        look_soon(hwnd, true, false);
    }
    update(|st| {
        let changed = (&st.day, &st.time) != (&day, &time);
        (st.day, st.time) = (day, time);
        changed
    });
}
