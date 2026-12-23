//! The Central: one side panel on the right of the screen, opened by Win+A (the way the Windows
//! clock panel opens). Closed it has no window, no timer and no drawing: only the keyboard
//! notice that Windows gives to a hook. Open, it draws once; the slide is the compositor moving
//! that picture, so the program does almost nothing meanwhile.

mod apps;
mod bright;
mod calendar;
mod clip;
mod devices;
mod looks;
mod net;
mod notify;
mod paint;
mod power;
mod project;
mod sound;
mod ui;

use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicIsize, Ordering};
use std::time::Instant;

use kraken_core::config::Config;
use kraken_core::win::WideStr;
use kraken_core::{Tentacle, info};
use kraken_dock::glass::{Composer, Glass, Inner};
use kraken_dock::gpu::{self, Gpu, WindowTarget};
use ui::{Act, Item, Page};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Direct2D::ID2D1DeviceContext;
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint,
};
use windows::Win32::System::DataExchange::AddClipboardFormatListener;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Power::{
    ES_CONTINUOUS, ES_DISPLAY_REQUIRED, ES_SYSTEM_REQUIRED, SetThreadExecutionState,
};
use windows::Win32::System::Shutdown::LockWorkStation;
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    ReleaseCapture, SetCapture, TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent,
};
use windows::Win32::UI::Shell::{
    QUNS_PRESENTATION_MODE, QUNS_RUNNING_D3D_FULL_SCREEN, SHQueryUserNotificationState,
    ShellExecuteW,
};
use windows::Win32::UI::WindowsAndMessaging::*;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

const CLASS: &str = "KrakenCentral";
/// A frame of the slide, at the pace of the screen.
const WM_PACE: u32 = WM_APP + 11;
/// One shot, only while the PC is being kept awake for a time.
const TIMER_AWAKE: usize = 2;
/// The slide is drawn by the compositor; this only says where it is.
/// Seconds to come in and to go away (the same curve, like the plan).
const SLIDE_SECS: f32 = 0.3;

/// The hook says to the control window what happened.
const WM_TOGGLE: u32 = WM_APP + 1;
const WM_CLOSE_PANEL: u32 = WM_APP + 2;
/// Windows says that the volume, the microphone, the power mode or the brightness changed.
pub(crate) const WM_VOLUME: u32 = WM_APP + 3;
pub(crate) const WM_MIC: u32 = WM_APP + 4;
pub(crate) const WM_POWER: u32 = WM_APP + 5;
pub(crate) const WM_BRIGHT: u32 = WM_APP + 6;
pub(crate) const WM_NOTES: u32 = WM_APP + 7;
/// The mouse hook says that the wheel turned over the panel (Windows may send it to the focus).
const WM_WHEEL: u32 = WM_APP + 8;
/// A Wi-Fi or Bluetooth question has its answer.
pub(crate) const WM_NET: u32 = WM_APP + 9;
/// The list of background apps is read.
pub(crate) const WM_APPS: u32 = WM_APP + 10;

/// Sizes at 100%.
pub(crate) const WIDTH: f32 = 440.0;
pub(crate) const MARGIN: f32 = 12.0;

/// The window of an open panel and everything that lives only while it is open.
struct Open {
    hwnd: HWND,
    win: WindowTarget,
    ctx: ID2D1DeviceContext,
    /// The glass of the panel and the one of each section.
    glass: Option<(Glass, [Inner; 3])>,
    /// Pixels of the window, panel inside it.
    layout: paint::Layout,
    _mouse: MouseHook,
    accent: [u8; 3],
    /// What is on screen now, to answer the mouse.
    items: Vec<Item>,
    hover: Option<usize>,
    /// The bar being dragged.
    drag: Option<usize>,
    tracking: bool,
    /// Windows tells these while the panel is open, and only then.
    sound: sound::Sound,
    _power: Option<power::Watch>,
    bright: bright::Bright,
    notify: notify::Notify,
    /// How far the list of notifications can be scrolled.
    scroll_max: f32,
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
    keyboard_hook: Option<kraken_dock::keys::Hook>,
    /// What the controls show. Only "awake" lives while the panel is closed.
    model: ui::Model,
}

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

/// What the hooks read from their own threads.
/// The panel is open or opening (the hook reads it to know if Esc is for us).
static WANTED_RAW: AtomicBool = AtomicBool::new(false);
static WANTED: Flag<'static> = Flag(&WANTED_RAW);

struct Flag<'a>(&'a AtomicBool);
impl Flag<'_> {
    fn get(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }
    fn set(&self, v: bool) {
        self.0.store(v, Ordering::Relaxed);
    }
}

static CONTROL_RAW: AtomicIsize = AtomicIsize::new(0);
struct Control;
impl Control {
    fn get(&self) -> HWND {
        HWND(CONTROL_RAW.load(Ordering::Relaxed) as *mut _)
    }
    fn set(&self, h: HWND) {
        CONTROL_RAW.store(h.0 as isize, Ordering::Relaxed);
    }
}
static CONTROL: Control = Control;

/// The window of the panel on the screen, for the click outside: left, top, right, bottom.
static AREA_RAW: [AtomicI32; 4] = [const { AtomicI32::new(0) }; 4];
struct Area;
impl Area {
    fn get(&self) -> RECT {
        let v = |i: usize| AREA_RAW[i].load(Ordering::Relaxed);
        RECT {
            left: v(0),
            top: v(1),
            right: v(2),
            bottom: v(3),
        }
    }
    fn set(&self, r: RECT) {
        for (i, v) in [r.left, r.top, r.right, r.bottom].into_iter().enumerate() {
            AREA_RAW[i].store(v, Ordering::Relaxed);
        }
    }
}
static AREA: Area = Area;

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
        // Windows says by a message when something is copied; nothing runs until then.
        unsafe {
            let _ = AddClipboardFormatListener(control);
        }
        // Win+A and Esc come from the one keyboard hook of the dock, which has its own thread.
        let keyboard_hook = kraken_dock::keys::Hook::new();
        if keyboard_hook.is_none() {
            info!("central: sem o atalho Win+A");
        }
        kraken_dock::keys::extra(Some(kraken_dock::keys::Extra {
            target: control,
            toggle: WM_TOGGLE,
            close: WM_CLOSE_PANEL,
            open: &WANTED_RAW,
        }));
        let state = State {
            control,
            composer: None,
            config: Config::load(),
            open: None,
            progress: 0.0,
            going_in: false,
            last: Instant::now(),
            keyboard_hook,
            model: ui::Model::new(),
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
        kraken_dock::keys::extra(None);
        drop(st.keyboard_hook.take());
        if let Some(o) = st.open.take() {
            end(o);
        }
        if st.model.awake.on {
            unsafe { SetThreadExecutionState(ES_CONTINUOUS) };
        }
        unsafe {
            let _ = KillTimer(Some(st.control), TIMER_AWAKE);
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
            st.model.page = Page::Main;
            match open_window(
                &gpu,
                st.composer.as_ref(),
                theme.accent,
                st.control,
                &mut st.model,
            ) {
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
                kraken_dock::pace::run(st.control, WM_PACE);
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
            kraken_dock::pace::run(st.control, WM_PACE);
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
            if let Some((g, _)) = &o.glass {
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
        kraken_dock::pace::rest(st.control);
        if st.going_in { None } else { st.open.take() }
    })
    .flatten();
    if let Some(o) = gone {
        end(o);
    }
}

/// Draws the whole panel again and keeps where each item is.
fn draw_open(o: &mut Open, m: &mut ui::Model) -> windows::core::Result<()> {
    let u = o.layout.u;
    let alone = m.page != Page::Main;
    let calendar = !alone && ui::calendar_shown(m);
    let areas = o
        .layout
        .areas(ui::main_height(m, u).ceil(), alone, calendar);
    if let Some((_, sections)) = &o.glass {
        // Inside the panel's glass: they slide along with it.
        let p = &o.layout.panel;
        for (s, a) in sections.iter().zip(&areas) {
            let _ = s.place(a.x - p.x, a.y - p.y, a.w, a.h, paint::AREA_RADIUS * u);
        }
    }
    let pad = (paint::SECTION_PAD * u).round();
    let inside = ui::Rect {
        x: areas[0].x + pad,
        y: areas[0].y + pad,
        w: areas[0].w - 2.0 * pad,
        h: areas[0].h - 2.0 * pad,
    };
    o.items = ui::items(m, inside, u);
    if !alone {
        let (more, max) = ui::note_items(m, areas[1], u);
        o.scroll_max = max;
        m.scroll = m.scroll.clamp(0.0, max);
        o.items.extend(more);
        if calendar {
            o.items.extend(ui::calendar_items(m, areas[2], u));
        }
    }
    let view = paint::View {
        items: &o.items,
        hover: o.hover,
        alone,
        areas,
    };
    paint::draw(
        &mut o.win,
        &o.ctx,
        &o.layout,
        o.accent,
        o.glass.is_some(),
        &view,
    )
}

/// Draws again after something changed (a new value, the mouse over something else).
fn repaint() {
    with_state(|st| {
        let State { open, model, .. } = st;
        if let Some(o) = open.as_mut()
            && draw_open(o, model).is_err()
        {
            Gpu::forget();
        }
    });
}

fn end(o: Open) {
    unsafe {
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
    control: HWND,
    model: &mut ui::Model,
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
        let win = WindowTarget::new(gpu, hwnd, w as u32, h as u32)?;
        let glass = composer.and_then(|c| {
            Glass::with(c, hwnd, kraken_dock::glass::CALM)
                .and_then(|g| Ok(([g.inner(c)?, g.inner(c)?, g.inner(c)?], g)))
                .inspect_err(|e| info!("central: sem vidro ({e})"))
                .ok()
                .map(|(sections, g)| (g, sections))
        });
        // Out of the screen until the first step says otherwise.
        win.place_at(1.0, layout.slide, 0.0);
        if let Some((g, _)) = &glass {
            let p = &layout.panel;
            let _ = g.place(p.x + layout.slide, p.y, p.w, p.h, p.radius);
        }
        // Ask Windows now: what the controls show comes from the system, not from memory.
        let sound = sound::Sound::open(control);
        model.volume = sound
            .out
            .as_ref()
            .and_then(|e| Some((e.level()?, e.muted()?)));
        model.mic = sound.mic.as_ref().and_then(|e| e.muted());
        model.power = power::read();
        model.project = project::read();
        model.screens.clear();
        model.notes.clear();
        model.prefs = apps::Prefs::load();
        model.dark = looks::dark();
        model.night = looks::night();
        model.nets.clear();
        model.bts.clear();
        net::spawn(control, net::Job::Radios);
        let now = unsafe { GetLocalTime() };
        model.today = (now.wYear as i32, now.wMonth as u32, now.wDay as u32);
        model.month = (model.today.0, model.today.1);
        model.scroll = 0.0;
        let monitors = kraken_dock::monitors::list()
            .into_iter()
            .map(|m| (m.handle.0 as isize, m.name))
            .collect();
        let mut o = Open {
            hwnd,
            win,
            ctx,
            glass,
            layout,
            _mouse: MouseHook::new()?,
            accent,
            items: Vec::new(),
            hover: None,
            drag: None,
            tracking: false,
            sound,
            _power: power::Watch::new(control),
            bright: bright::Bright::start(control, monitors),
            notify: notify::Notify::start(control),
            scroll_max: 0.0,
        };
        draw_open(&mut o, model)?;
        Ok(o)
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
        WM_PACE => {
            kraken_dock::pace::taken(hwnd);
            step();
        }
        WM_TIMER if wp.0 == TIMER_AWAKE => awake_ended(),
        WM_VOLUME | WM_MIC | WM_POWER | WM_BRIGHT | WM_NOTES | WM_NET | WM_APPS => told(msg),
        WM_CLIPBOARDUPDATE if hwnd == CONTROL.get() => clip::changed(hwnd),
        WM_MOUSEWHEEL => wheel(((wp.0 >> 16) & 0xffff) as i16),
        WM_WHEEL => wheel(wp.0 as i16),
        WM_MOUSEMOVE | WM_LBUTTONDOWN | WM_LBUTTONUP | WM_MOUSELEAVE | WM_CAPTURECHANGED => {
            mouse(hwnd, msg, lp)
        }
        // Never takes the focus from what the person is using.
        WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
        WM_CLOSE if hwnd == CONTROL.get() => unsafe { PostQuitMessage(0) },
        _ => return unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
    LRESULT(0)
}

/// Windows says that something it keeps changed: read it again and draw if it is different.
fn told(msg: u32) {
    let changed = with_state(|st| {
        let State { open, model, .. } = st;
        let Some(o) = open.as_mut() else { return false };
        let before = model.clone();
        match msg {
            WM_VOLUME => {
                model.volume = o
                    .sound
                    .out
                    .as_ref()
                    .and_then(|e| Some((e.level()?, e.muted()?)));
            }
            WM_MIC => model.mic = o.sound.mic.as_ref().and_then(|e| e.muted()),
            WM_POWER => model.power = power::read(),
            WM_APPS => {
                if let Some(mut found) = apps::take() {
                    apps::sort(&mut found, &model.prefs);
                    model.apps = found;
                }
            }
            WM_NET => {
                let found = net::take();
                if let Some((wifi, bt)) = found.radios {
                    model.wifi = wifi;
                    model.bluetooth = bt;
                }
                if let Some(n) = found.nets {
                    model.nets = n;
                }
                if let Some(b) = found.bts {
                    model.bts = b;
                }
            }
            WM_NOTES => {
                if let Some(found) = o.notify.found.lock().unwrap().take() {
                    model.notes = if NO_NOTES.load(std::sync::atomic::Ordering::Relaxed) {
                        Vec::new()
                    } else {
                        found
                    };
                    model.hide = notify::screen_shared();
                }
            }
            _ => {
                if let Some(found) = o.bright.found.lock().unwrap().take() {
                    model.screens = found;
                }
            }
        }
        *model != before
    })
    .unwrap_or(false);
    if changed {
        repaint();
    }
}

/// The wheel scrolls the notifications.
fn wheel(delta: i16) {
    let moved = with_state(|st| {
        let State { open, model, .. } = st;
        let Some(o) = open.as_mut() else { return false };
        if model.page != Page::Main || o.scroll_max <= 0.0 {
            return false;
        }
        let to = (model.scroll - delta as f32 / 120.0 * 60.0 * o.layout.u).clamp(0.0, o.scroll_max);
        let changed = to != model.scroll;
        model.scroll = to;
        changed
    })
    .unwrap_or(false);
    if moved {
        repaint();
    }
}

fn lo(l: LPARAM) -> f32 {
    (l.0 & 0xffff) as i16 as f32
}

fn hi(l: LPARAM) -> f32 {
    ((l.0 >> 16) & 0xffff) as i16 as f32
}

/// The mouse over the panel. It answers only when the panel is in place: while it slides, what
/// is under the mouse is not where it will be.
fn mouse(hwnd: HWND, msg: u32, lp: LPARAM) {
    let (x, y) = (lo(lp), hi(lp));
    let mut hide_now = false;
    let mut redraw = false;
    with_state(|st| {
        if !st.going_in || st.progress < 1.0 {
            return;
        }
        let State { open, model, .. } = st;
        let Some(o) = open.as_mut() else { return };
        match msg {
            WM_MOUSEMOVE => {
                if !o.tracking {
                    o.tracking = true;
                    let mut t = TRACKMOUSEEVENT {
                        cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE,
                        hwndTrack: hwnd,
                        dwHoverTime: 0,
                    };
                    unsafe {
                        let _ = TrackMouseEvent(&mut t);
                    }
                }
                if let Some(i) = o.drag {
                    let item = o.items[i].clone();
                    redraw |= act(o, model, &item, x, &mut hide_now);
                } else {
                    let h = ui::hit(&o.items, x, y);
                    if h != o.hover {
                        o.hover = h;
                        redraw = true;
                    }
                }
            }
            WM_LBUTTONDOWN => {
                if let Some(i) = ui::hit(&o.items, x, y) {
                    let item = o.items[i].clone();
                    if matches!(item.act, Some(Act::Volume | Act::Bright(_))) {
                        o.drag = Some(i);
                        unsafe { SetCapture(hwnd) };
                    }
                    redraw |= act(o, model, &item, x, &mut hide_now);
                }
            }
            WM_LBUTTONUP | WM_CAPTURECHANGED => {
                if o.drag.take().is_some() && msg == WM_LBUTTONUP {
                    unsafe {
                        let _ = ReleaseCapture();
                    }
                }
            }
            _ => {
                o.tracking = false;
                if o.hover.take().is_some() {
                    redraw = true;
                }
            }
        }
    });
    if redraw {
        repaint();
    }
    if hide_now {
        hide();
    }
}

/// What a click or a drag on one item does. True when the panel has to be drawn again.
fn act(o: &mut Open, m: &mut ui::Model, item: &Item, x: f32, hide_now: &mut bool) -> bool {
    let Some(a) = item.act else { return false };
    let level = ((x - item.rect.x) / item.rect.w).clamp(0.0, 1.0);
    match a {
        Act::Open(p) => {
            m.page = p;
            m.scroll = 0.0;
            let control = CONTROL.get();
            match p {
                Page::Wifi => net::spawn(control, net::Job::Nets),
                Page::Bluetooth => net::spawn(control, net::Job::Bts),
                Page::Apps => {
                    m.sel = None;
                    m.sure = false;
                    apps::spawn(control);
                }
                Page::Clip => m.clips = clip::list(),
                Page::Sound => {
                    m.outs = devices::list(true);
                    m.ins = devices::list(false);
                    net::spawn(control, net::Job::Bts);
                }
                _ => {}
            }
        }
        Act::Wifi => {
            if let Some(on) = m.wifi {
                net::spawn(CONTROL.get(), net::Job::SetRadio(net::Which::Wifi, !on));
                m.wifi = Some(!on);
            }
        }
        Act::Bluetooth => {
            if let Some(on) = m.bluetooth {
                net::spawn(
                    CONTROL.get(),
                    net::Job::SetRadio(net::Which::Bluetooth, !on),
                );
                m.bluetooth = Some(!on);
            }
        }
        Act::Dark => {
            if let Some(dark) = m.dark
                && looks::set_dark(!dark)
            {
                m.dark = looks::dark();
            }
        }
        Act::Night => {
            if let Some(on) = m.night
                && looks::set_night(!on)
            {
                m.night = Some(!on);
            }
        }
        Act::Network(i) => {
            if let Some(n) = m.nets.get(i).cloned() {
                match n.profile {
                    Some(p) if !n.connected => net::spawn(CONTROL.get(), net::Job::Connect(p)),
                    Some(_) => {}
                    None => {
                        // A network that Windows does not know asks for a password: its own
                        // screen does that.
                        open_url("ms-settings:network-wifi");
                        *hide_now = true;
                    }
                }
            }
        }
        Act::Disconnect => net::spawn(CONTROL.get(), net::Job::Disconnect),
        Act::Device(i) => {
            if let Some(b) = m.bts.get_mut(i) {
                net::spawn(CONTROL.get(), net::Job::Link(b.address, !b.connected));
                b.connected = !b.connected;
            }
        }
        Act::Output(i) => {
            if let Some(d) = m.outs.get(i)
                && devices::set_default(&d.id)
            {
                m.outs = devices::list(true);
            }
        }
        Act::Input(i) => {
            if let Some(d) = m.ins.get(i)
                && devices::set_default(&d.id)
            {
                m.ins = devices::list(false);
            }
        }
        Act::Back => {
            if m.sel.take().is_some() {
                m.sure = false;
            } else if matches!(m.page, Page::Apps | Page::Clip) {
                m.page = Page::More;
            } else {
                m.page = Page::Main;
            }
        }
        Act::App(i) => {
            m.sel = Some(i);
            m.sure = false;
        }
        Act::AppOpen => {
            if let Some(a) = m.sel.and_then(|i| m.apps.get(i)) {
                apps::open(a);
                *hide_now = true;
            }
        }
        Act::AppHide => {
            if let Some(a) = m.sel.and_then(|i| m.apps.get(i)) {
                let e = a.exe.clone();
                if m.prefs.shown(&e) {
                    m.prefs.hidden.push(e);
                } else {
                    m.prefs.hidden.retain(|h| *h != e);
                }
                m.prefs.save();
            }
        }
        Act::AppUp | Act::AppDown => {
            if let Some(i) = m.sel {
                let j = if a == Act::AppUp {
                    i.wrapping_sub(1)
                } else {
                    i + 1
                };
                if j < m.apps.len() {
                    m.apps.swap(i, j);
                    m.sel = Some(j);
                    m.prefs.order = m.apps.iter().map(|a| a.exe.clone()).collect();
                    m.prefs.save();
                }
            }
        }
        Act::AppClose => {
            if !m.sure {
                m.sure = true;
            } else {
                if let Some(a) = m.sel.and_then(|i| m.apps.get(i)).cloned() {
                    apps::close(&a);
                    m.apps.retain(|x| x.exe != a.exe);
                }
                m.sel = None;
                m.sure = false;
            }
        }
        Act::Clip(i) => {
            if let Some(t) = m.clips.get(i).cloned() {
                clip::put(CONTROL.get(), &t);
                m.clips = clip::list();
            }
        }
        Act::ClipClear => {
            clip::clear();
            m.clips.clear();
        }
        Act::Volume => {
            if let Some(e) = &o.sound.out {
                e.set_level(level);
                m.volume = Some((level, false));
            }
        }
        Act::Bright(i) => {
            if let Some(s) = m.screens.get_mut(i) {
                s.level = level;
                o.bright.set(s.kind, level);
            }
        }
        Act::Mic => {
            if let (Some(e), Some(now)) = (&o.sound.mic, m.mic) {
                e.set_mute(!now);
                m.mic = Some(!now);
            }
        }
        Act::Power(i) => {
            if power::set(i) {
                m.power = power::read().or(Some(i));
            }
        }
        Act::Project(i) => {
            // The screens change: bars and panel are made again, so this one goes away.
            if project::set(i) {
                m.project = Some(i);
                *hide_now = true;
            }
        }
        Act::Awake => set_awake(m, !m.awake.on, m.awake.choice),
        Act::AwakeFor(i) => set_awake(m, m.awake.on, i),
        Act::Month(by) => {
            m.month = calendar::shift(m.month.0, m.month.1, by);
        }
        Act::ClearAll => {
            let ids = m
                .notes
                .iter()
                .flat_map(|g| g.notes.iter().map(|n| n.id))
                .collect();
            o.notify.remove(ids);
            m.notes.clear();
        }
        Act::ClearGroup(g) => {
            if g < m.notes.len() {
                let group = m.notes.remove(g);
                o.notify.remove(group.notes.iter().map(|n| n.id).collect());
            }
        }
        Act::Remove(g, n) => {
            if let Some(group) = m.notes.get_mut(g)
                && n < group.notes.len()
            {
                let note = group.notes.remove(n);
                o.notify.remove(vec![note.id]);
                if group.notes.is_empty() {
                    m.notes.remove(g);
                }
            }
        }
        Act::OpenNote(g, n) => {
            if let Some(group) = m.notes.get(g)
                && let Some(note) = group.notes.get(n)
            {
                // The app opens, and what was read is taken away, like a tap on a phone.
                o.notify.open(&group.aumid);
                o.notify.remove(vec![note.id]);
                *hide_now = true;
            }
        }
        Act::Capture => {
            // The tool of Windows draws over the screen; the panel gets out of its way.
            open_url("ms-screenclip:");
            *hide_now = true;
        }
        Act::Lock => {
            unsafe {
                let _ = LockWorkStation();
            }
            *hide_now = true;
        }
    }
    true
}

fn open_url(url: &str) {
    unsafe {
        ShellExecuteW(
            None,
            WideStr::new("open").pcwstr(),
            WideStr::new(url).pcwstr(),
            None,
            None,
            SW_SHOWNORMAL,
        );
    }
}

/// Minutes for each choice of [`ui::AWAKE`]; 0 is until it is turned off.
const AWAKE_MINUTES: [u32; 4] = [0, 30, 60, 180];

/// Keeps the screen and the PC awake, or lets them sleep. Windows keeps it for the thread that
/// asked, which is this one for as long as kraken runs.
fn set_awake(m: &mut ui::Model, on: bool, choice: usize) {
    let control = CONTROL.get();
    unsafe {
        let _ = KillTimer(Some(control), TIMER_AWAKE);
        SetThreadExecutionState(if on {
            ES_CONTINUOUS | ES_SYSTEM_REQUIRED | ES_DISPLAY_REQUIRED
        } else {
            ES_CONTINUOUS
        });
    }
    let minutes = AWAKE_MINUTES[choice.min(3)];
    m.awake.on = on;
    m.awake.choice = choice;
    m.awake.until = None;
    if on && minutes > 0 {
        // A single alarm for the end, not a clock that keeps asking.
        unsafe { SetTimer(Some(control), TIMER_AWAKE, minutes * 60_000, None) };
        let now = unsafe { GetLocalTime() };
        let total = now.wHour as u32 * 60 + now.wMinute as u32 + minutes;
        m.awake.until = Some(format!("{:02}:{:02}", total / 60 % 24, total % 60));
    }
}

/// The time ran out: the PC may sleep again.
fn awake_ended() {
    with_state(|st| {
        let choice = st.model.awake.choice;
        set_awake(&mut st.model, false, choice);
    });
    repaint();
}

/// The mouse hook, on a thread of its own and only while the panel is open: Windows waits for its
/// answer at every move of the mouse, so a busy drawing thread must never be the one answering.
struct MouseHook {
    thread: Option<std::thread::JoinHandle<()>>,
    id: u32,
}

impl MouseHook {
    fn new() -> windows::core::Result<Self> {
        let (send, hear) = std::sync::mpsc::channel();
        let thread = std::thread::Builder::new()
            .name("central-mouse".into())
            .stack_size(64 * 1024)
            .spawn(move || unsafe {
                let hook = SetWindowsHookExW(WH_MOUSE_LL, Some(mouse_hook), None, 0);
                let mut msg = MSG::default();
                let _ = PeekMessageW(&mut msg, None, 0, 0, PM_NOREMOVE);
                let _ = send.send(hook.is_ok().then(|| GetCurrentThreadId()));
                let Ok(hook) = hook else { return };
                while GetMessageW(&mut msg, None, 0, 0).as_bool() {}
                let _ = UnhookWindowsHookEx(hook);
            })
            .map_err(|_| windows::core::Error::from_hresult(windows::core::HRESULT(-1)))?;
        let id = hear
            .recv()
            .ok()
            .flatten()
            .ok_or_else(windows::core::Error::from_thread)?;
        Ok(MouseHook {
            thread: Some(thread),
            id,
        })
    }
}

impl Drop for MouseHook {
    fn drop(&mut self) {
        unsafe {
            let _ = PostThreadMessageW(self.id, WM_QUIT, WPARAM(0), LPARAM(0));
        }
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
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
    if code == HC_ACTION as i32 && wp.0 as u32 == WM_MOUSEWHEEL && WANTED.get() {
        let m = unsafe { &*(lp.0 as *const MSLLHOOKSTRUCT) };
        let a = AREA.get();
        if m.pt.x >= a.left && m.pt.x < a.right && m.pt.y >= a.top && m.pt.y < a.bottom {
            let delta = (m.mouseData >> 16) as u16;
            unsafe {
                let _ = PostMessageW(
                    Some(CONTROL.get()),
                    WM_WHEEL,
                    WPARAM(delta as usize),
                    LPARAM(0),
                );
            }
            // It is for the list, not for what is under the panel.
            return LRESULT(1);
        }
    }
    unsafe { CallNextHookEx(None, code, wp, lp) }
}

/// Only for the example `painel --sem-notificacoes`: the panel shows no notification, to see
/// what it looks like with few of them, without touching those of the person.
pub fn pretend_no_notifications() {
    NO_NOTES.store(true, std::sync::atomic::Ordering::Relaxed);
}

static NO_NOTES: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// What each control reads now, in words (`painel --sondar`, to see what answers on this PC).
pub fn probe() -> String {
    use std::fmt::Write;
    let mut out = String::new();
    let monitors: Vec<(isize, String)> = kraken_dock::monitors::list()
        .into_iter()
        .map(|m| (m.handle.0 as isize, m.name))
        .collect();
    let _ = writeln!(out, "telas: {monitors:?}");
    let b = bright::Bright::start(HWND::default(), monitors);
    for _ in 0..100 {
        std::thread::sleep(std::time::Duration::from_millis(100));
        if let Some(found) = b.found.lock().unwrap().as_ref() {
            let _ = writeln!(out, "brilho: {found:?}");
            break;
        }
    }
    let _ = writeln!(out, "energia: {:?} ({:?})", power::read(), power::MODES);
    let _ = writeln!(
        out,
        "projetar: {:?} ({:?})",
        project::read(),
        project::MODES
    );
    let _ = writeln!(
        out,
        "escuro: {:?}  luz noturna: {:?}",
        looks::dark(),
        looks::night()
    );
    let _ = writeln!(out, "radios: {:?}", net::radios());
    let _ = writeln!(out, "wifi: {:?}", net::nets(false));
    let _ = writeln!(out, "bluetooth: {:?}", net::paired());
    let _ = writeln!(out, "saidas: {:?}", devices::list(true));
    let _ = writeln!(out, "entradas: {:?}", devices::list(false));
    let s = sound::Sound::open(HWND::default());
    let level = |e: &Option<sound::Endpoint>| e.as_ref().map(|e| (e.level(), e.muted()));
    let _ = writeln!(
        out,
        "volume: {:?}  microfone: {:?}",
        level(&s.out),
        level(&s.mic)
    );
    out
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
            let areas = l.areas((270.0 * u).ceil(), false, true);
            let last = areas[2];
            assert!(last.y + last.h <= l.panel.y + l.panel.h, "u={u} h={h}");
            assert!(areas[1].h > 0.0, "u={u} h={h}");
            assert_eq!(l.panel.w, (WIDTH * u).round());
        }
    }
}
