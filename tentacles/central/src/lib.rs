//! The Central: one side panel on the right of the screen, opened by Win+A (the way the Windows
//! clock panel opens). Closed it has no window, no timer and no drawing: only the keyboard
//! notice that Windows gives to a hook. Open, it draws once; the slide is the compositor moving
//! that picture, so the program does almost nothing meanwhile.

mod apps;
mod bright;
mod cast;
mod clip;
mod devices;
mod drives;
mod edit;
mod join;
mod looks;
mod mixer;
mod net;
mod notify;
mod pages;
mod paint;
mod pair;
mod picture;
mod point;
mod power;
mod project;
mod rate;
mod reader;
mod record;
mod route;
mod shape;
mod snip;
mod sound;
mod startup;
mod ui;
mod usage;

use std::cell::{Cell, RefCell};
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicIsize, Ordering};
use std::time::{Duration, Instant, SystemTime};

use join::{Joined, Lock};
use kraken_core::config::Config;
use kraken_core::quiet::{self, Shower, Until};
use kraken_core::win::WideStr;
use kraken_core::{Tentacle, info};
use kraken_dock::glass::{Composer, Glass, Inner};
use kraken_dock::gpu::{self, Gpu, WindowTarget};
use kraken_dock::tray::Click;
use shape::Shape;
use ui::{Act, Item, Page, Rect, Step};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Direct2D::ID2D1DeviceContext;
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint, MonitorFromRect,
    MonitorFromWindow,
};
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoTaskMemFree};
use windows::Win32::System::DataExchange::AddClipboardFormatListener;
use windows::Win32::System::Diagnostics::Debug::MessageBeep;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Power::{
    ES_CONTINUOUS, ES_DISPLAY_REQUIRED, ES_SYSTEM_REQUIRED, SetThreadExecutionState,
};
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetDoubleClickTime, ReleaseCapture, SetCapture, TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent,
};
use windows::Win32::UI::Shell::{
    QUNS_PRESENTATION_MODE, QUNS_RUNNING_D3D_FULL_SCREEN, SHQueryUserNotificationState,
};
use windows::Win32::UI::WindowsAndMessaging::*;

pub use point::Place;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

const CLASS: &str = "KrakenCentral";
/// A frame of the slide, at the pace of the screen.
const WM_PACE: u32 = WM_APP + 11;
/// One shot, only while the PC is being kept awake for a time.
const TIMER_AWAKE: usize = 2;
/// One shots too: the PC goes off later (first the warning, then it), and the screen goes dark
/// once the mouse has had time to rest.
const TIMER_OFF: usize = 3;
const TIMER_DARK: usize = 4;
/// One shot, after the window of the whole screen is gone: the card lets go of what is left.
pub(crate) const TIMER_REST: usize = 5;
/// One shot after a click on an app: the time in which it may still be a double click.
const TIMER_TAP: usize = 6;
/// Each second, only while the panel is open and the screen is being recorded: the time of it.
const TIMER_RECORD: usize = 7;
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
/// The apps with sound changed, or the default device is another one.
pub(crate) const WM_MIXER: u32 = WM_APP + 12;
pub(crate) const WM_DEVICE: u32 = WM_APP + 13;
/// Who uses the microphone and the camera is read.
pub(crate) const WM_USES: u32 = WM_APP + 14;
/// The screens took a change (1) or refused it (0).
const WM_SCREENS: u32 = WM_APP + 15;
/// What was copied changed; the number says how ([`clip::CHANGED`] and the others).
pub(crate) const WM_CLIP: u32 = WM_APP + 16;
/// What can be pulled out of the PC, and the apps that open with Windows, are read.
pub(crate) const WM_DRIVES: u32 = WM_APP + 17;
pub(crate) const WM_STARTUP: u32 = WM_APP + 18;
/// Bluetooth devices that are near, and how a pairing goes.
pub(crate) const WM_PAIR: u32 = WM_APP + 19;
/// The top bar asks for one of the controls, by its number.
const WM_POINT: u32 = WM_APP + 20;
/// A click out of the panel: whether it was with the left button, and where.
const WM_OUTSIDE: u32 = WM_APP + 21;
/// The bar answers its own clicks: see [`point_to`] and [`close`].
const TOP_BAR: &str = "KrakenTopBar";
/// TVs without a cable that are near, and how it goes with one of them.
pub(crate) const WM_CAST: u32 = WM_APP + 22;
/// The recording of the screen began or ended.
pub(crate) const WM_RECORD: u32 = WM_APP + 23;

/// Sizes at 100%.
pub(crate) const WIDTH: f32 = 440.0;
pub(crate) const MARGIN: f32 = 12.0;

/// The window of an open panel and everything that lives only while it is open.
struct Open {
    hwnd: HWND,
    win: WindowTarget,
    ctx: ID2D1DeviceContext,
    kit: paint::Kit,
    /// The glass of the panel and the one of each block, made as they are needed.
    glass: Option<(Composer, Glass, Vec<Inner>)>,
    /// Pixels of the window, panel inside it.
    layout: paint::Layout,
    _mouse: MouseHook,
    accent: [u8; 3],
    /// What is on screen now, to answer the mouse.
    items: Vec<Item>,
    hover: Option<usize>,
    /// Where the mouse is, while it is over the panel: the items change under it.
    at: Option<(f32, f32)>,
    /// The bar being dragged.
    drag: Option<Item>,
    /// What is in the hand of the person while the panel is arranged, and where the rest of it is
    /// on its way to its place.
    lift: Option<edit::Lift>,
    glide: edit::Glide,
    /// The app that was clicked last, when, and what the person was using then.
    tapped: Option<(String, Instant, HWND)>,
    tracking: bool,
    /// Windows tells these while the panel is open, and only then.
    sound: sound::Sound,
    _power: Option<power::Watch>,
    bright: bright::Bright,
    notify: notify::Notify,
    mixer: mixer::Mixer,
    /// The name that Windows gives to the screen of the panel.
    device: String,
    /// Which bar of brightness is the one of this screen.
    here: bright::Here,
    /// How far the list of notifications (or the page) scrolls, where it is, and how far the
    /// whole main page scrolls.
    scroll_max: f32,
    notes: Rect,
    slide_max: f32,
    /// What scrolls while the panel is arranged.
    view: Rect,
    /// What the top bar asked for, and its light while it blinks.
    pointed: Option<Place>,
    glow: Option<point::Glow>,
}

/// What a click asks for that has to wait until the state is let go: Windows may deliver
/// messages in the middle of these calls.
enum Do {
    Hide,
    Open(apps::App),
    /// A click on the icon that the app has near the clock.
    Tray(kraken_dock::tray::Icon, Click),
    Place(apps::App),
    Restart(apps::App),
    Close(Vec<apps::App>),
    /// Off the thread that draws: the screens take a while to change.
    Project(usize),
    Rate(String, u32),
    Dark,
    /// The person tapped where the password is written.
    Type,
    /// The folder of a pen drive.
    Folder(std::path::PathBuf),
    /// The person chooses a piece of the screen.
    Choose(snip::For),
    /// Records this part of the screen.
    Record(RECT),
    /// Plays a video, or shows it in its folder.
    Movie(std::path::PathBuf, bool),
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
    /// What the controls show. Only "awake" and "off" live while the panel is closed.
    model: ui::Model,
}

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
    /// The window that had the keyboard before the panel took it to write a password.
    static BEFORE: Cell<Option<HWND>> = const { Cell::new(None) };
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
        clip::start(control);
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
            model: ui::Model {
                shape: Shape::load(),
                ..ui::Model::new()
            },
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
        if st.model.page == Page::Edit {
            st.model.shape.save();
        }
        if st.model.awake.on {
            unsafe { SetThreadExecutionState(ES_CONTINUOUS) };
        }
        unsafe {
            for t in [
                TIMER_AWAKE,
                TIMER_OFF,
                TIMER_DARK,
                TIMER_REST,
                TIMER_TAP,
                TIMER_RECORD,
            ] {
                let _ = KillTimer(Some(st.control), t);
            }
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

/// Opens the panel with the light over `place`, or closes it when that is what it is showing
/// already. Nothing happens while the Central is off.
pub fn point_to(place: Place) {
    tell(WM_POINT, place as usize);
}

/// The top bar was clicked somewhere that has nothing to do with the panel.
pub fn close() {
    if WANTED.get() {
        tell(WM_CLOSE_PANEL, 0);
    }
}

fn tell(msg: u32, what: usize) {
    let control = CONTROL.get();
    if !control.is_invalid() {
        unsafe {
            let _ = PostMessageW(Some(control), msg, WPARAM(what), LPARAM(0));
        }
    }
}

fn point(place: Place) {
    let shown = with_state(|st| {
        let o = st.open.as_ref()?;
        st.going_in.then_some(o.pointed)
    })
    .flatten();
    if shown == Some(Some(place)) {
        return hide();
    }
    if shown.is_none() && game_or_full_screen() {
        return;
    }
    // The bar of the other screen was clicked: the panel goes there.
    let mut at = POINT::default();
    let elsewhere = unsafe {
        let _ = GetCursorPos(&mut at);
        MonitorFromPoint(at, MONITOR_DEFAULTTONEAREST)
            != MonitorFromRect(&AREA.get(), MONITOR_DEFAULTTONEAREST)
    };
    if elsewhere && let Some(o) = with_state(|st| st.open.take()).flatten() {
        end(o);
    }
    show();
    with_state(|st| blink(st, place));
    repaint();
    keyboard();
}

/// The light goes over `place`; what the person hid has nowhere to blink, and its page opens.
fn blink(st: &mut State, place: Place) {
    let State { open, model, .. } = st;
    let Some(o) = open.as_mut() else { return };
    o.pointed = Some(place);
    if !place.seen(&model.shape) {
        o.glow = None;
        let what = Act::Open(place.page());
        let item = Item::new(Rect::default(), Some(what), ui::Look::Handle);
        act(o, model, &item, item.act, (0.0, 0.0), &mut Vec::new());
        return;
    }
    if model.page != Page::Main {
        open_page(model, Page::Main);
    }
    o.glow = Some(point::Glow::new(place));
    // It may have arrived long ago, and then nothing was moving.
    kraken_dock::pace::run(st.control, WM_PACE);
}

/// One step of the light; false when it is over.
fn glow_step() -> bool {
    with_state(|st| {
        let State { open, model, .. } = st;
        let Some(o) = open.as_mut() else { return false };
        let Some(g) = o.glow.as_mut() else {
            return false;
        };
        let u = o.layout.u;
        if let Some(by) = g.begin(&o.items, &o.layout.inside(), u) {
            model.slide = (model.slide + by).min(o.slide_max);
        }
        if g.over() || model.page != Page::Main {
            o.glow = None;
        }
        if draw_open(o, model).is_err() {
            Gpu::forget();
        }
        kraken_dock::pace::apart(st.control, point::APART);
        o.glow.is_some()
    })
    .unwrap_or(false)
}

/// One step of what moves while the panel is arranged; false when nothing does.
fn edit_step() -> bool {
    with_state(|st| {
        let State { open, model, .. } = st;
        let Some(o) = open.as_mut().filter(|_| model.page == Page::Edit) else {
            return false;
        };
        kraken_dock::pace::apart(st.control, Duration::ZERO);
        let mut scrolls = false;
        if let Some(l) = o.lift.as_ref().filter(|l| l.ghost.is_some()) {
            let (inside, u) = (o.layout.inside(), o.layout.u);
            let by = l.edge(&o.view, u) * o.glide.time();
            let slide = (model.slide + by).clamp(0.0, o.slide_max);
            scrolls = slide != model.slide;
            model.slide = slide;
            model.shape = edit::aim(model, inside, u, l);
        }
        if draw_open(o, model).is_err() {
            Gpu::forget();
        }
        o.glide.moving || scrolls
    })
    .unwrap_or(false)
}

/// The panel closes with a click out of it; the top bar decides by itself what its own do.
fn outside(left: bool, at: POINT) {
    let mut class = [0u16; 32];
    let n = unsafe { GetClassNameW(WindowFromPoint(at), &mut class) } as usize;
    if !(left && String::from_utf16_lossy(&class[..n]) == TOP_BAR) {
        hide();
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
    snip::stop();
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
            open_page(&mut st.model, Page::Main);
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
        kraken_dock::pace::apart(st.control, Duration::ZERO);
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
    snip::stop();
    with_state(|st| {
        if let Some(o) = &mut st.open {
            // What was in the hand stays where it would fall.
            (o.lift, st.model.held) = (None, None);
            st.going_in = false;
            st.last = Instant::now();
            kraken_dock::pace::run(st.control, WM_PACE);
            kraken_dock::pace::apart(st.control, Duration::ZERO);
        }
    });
    keyboard();
}

/// The panel never takes the keyboard from what the person is using, except while there is a
/// password to write in it; then it gives it back to whoever had it.
fn keyboard() {
    let Some((panel, typing)) = with_state(|st| {
        let o = st.open.as_ref()?;
        Some((o.hwnd, st.going_in && st.model.typing()))
    })
    .flatten() else {
        return;
    };
    if typing && BEFORE.get().is_none() {
        BEFORE.set(Some(unsafe { GetForegroundWindow() }));
        kraken_dock::actions::focus(panel);
    } else if !typing && let Some(before) = BEFORE.take() {
        // If the person already went somewhere else, that is where they want to be.
        unsafe {
            if GetForegroundWindow() == panel && !before.is_invalid() {
                let _ = SetForegroundWindow(before);
            }
        }
    }
}

/// A key while a password is being written.
fn typed(key: u32) {
    const BACKSPACE: u32 = 8;
    const TAB: u32 = 9;
    const ENTER: u32 = 13;
    const PASTE: u32 = 0x16;
    const CTRL_BACKSPACE: u32 = 0x7f;
    let changed = with_state(|st| {
        if !st.model.typing() {
            return false;
        }
        if st.model.page == Page::Cast {
            let code = &mut st.model.code;
            match key {
                BACKSPACE => code.pop(),
                CTRL_BACKSPACE => code.clear(),
                ENTER if !code.text().is_empty() => cast::code(code.text()),
                _ => code.extend(char::from_u32(key).filter(char::is_ascii_digit)),
            }
            return true;
        }
        let Some(a) = st.model.ask.as_mut().filter(|a| a.step != Step::Joining) else {
            return false;
        };
        match key {
            BACKSPACE => a.field().pop(),
            CTRL_BACKSPACE => a.field().clear(),
            TAB => a.on_user = a.user.is_some() && !a.on_user,
            // After the user comes the password.
            ENTER if a.on_user => a.on_user = false,
            ENTER => return join_now(a),
            // The program that copied may take long to answer: not here.
            PASTE => {
                clip::paste(CONTROL.get());
                return false;
            }
            _ => a.field().extend(char::from_u32(key)),
        }
        a.step = Step::Typing;
        true
    })
    .unwrap_or(false);
    if changed {
        repaint();
    }
}

/// Asks Windows to join the network, with what is written.
fn join_now(a: &mut ui::Ask) -> bool {
    let writes = a.writes();
    if a.step == Step::Joining || writes && !a.fits() {
        return false;
    }
    let key = writes.then(|| a.key.clone());
    let user = a.user.clone().filter(|_| writes);
    net::spawn(CONTROL.get(), net::Job::Join(a.net.clone(), user, key));
    a.step = Step::Joining;
    true
}

/// The recording began or ended. When it ended by itself, or did not even begin, the panel comes
/// to say so: the person thinks that it is still going.
fn recorded() {
    let seen = record::seen();
    let closed = with_state(|st| !st.going_in).unwrap_or(false);
    if seen.step == record::Step::Idle && seen.why.is_some() && closed && !game_or_full_screen() {
        show();
        with_state(|st| open_page(&mut st.model, Page::Record));
        repaint();
    } else {
        told(WM_RECORD);
    }
}

/// Something about what was copied.
fn copied(what: usize) {
    match what {
        clip::PASTED => {
            let Some(text) = clip::pasted() else { return };
            with_state(|st| {
                if st.model.typing()
                    && let Some(a) = st.model.ask.as_mut().filter(|a| a.step != Step::Joining)
                {
                    a.field().extend(text.text().chars());
                    a.step = Step::Typing;
                }
            });
        }
        // The piece of the screen was read: the panel comes back to say so.
        clip::READ | clip::READ_ONLY | clip::NOTHING_TO_READ => {
            show();
            with_state(|st| {
                open_page(&mut st.model, Page::Clip);
                st.model.clips = clip::list();
                st.model.read = Some(match what {
                    clip::READ => "Texto da tela copiado: é só colar",
                    clip::READ_ONLY => "Outro app travou a cópia: toque no texto",
                    _ => "Não achei texto nessa parte da tela",
                });
            });
        }
        _ => {
            let seen = with_state(|st| {
                let seen = st.open.is_some() && st.model.page == Page::Clip;
                if seen {
                    st.model.clips = clip::list();
                }
                seen
            });
            if seen != Some(true) {
                return;
            }
        }
    }
    repaint();
}

/// Something was plugged in or pulled out while the panel is open.
fn plugged(event: usize) {
    if matches!(event as u32, DBT_DEVICEARRIVAL | DBT_DEVICEREMOVECOMPLETE) {
        drives::spawn(CONTROL.get(), None);
    }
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
            if let Some((_, g, _)) = &o.glass {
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
    if with_state(|st| st.going_in) == Some(true) && (glow_step() || edit_step()) {
        return;
    }
    // Arrived: no timer from now on. Gone: no window either.
    let gone = with_state(|st| {
        kraken_dock::pace::rest(st.control);
        if st.going_in {
            return None;
        }
        // What was only for the open panel leaves with it: the pictures, a password half written.
        open_page(&mut st.model, Page::Main);
        st.open.take()
    })
    .flatten();
    if let Some(o) = gone {
        end(o);
    }
}

/// Draws the whole panel again and keeps where each item is.
fn draw_open(o: &mut Open, m: &mut ui::Model) -> windows::core::Result<()> {
    let u = o.layout.u;
    let inside = o.layout.inside();
    m.over = o.at.and_then(|(x, y)| ui::over(&o.items, x, y));
    let areas = compose(o, m, inside, u);
    // Nothing else lights up while a bar is in the hand of the person.
    o.hover = match (o.at, &o.drag, &o.lift) {
        (Some((x, y)), None, None) => ui::hit(&o.items, x, y),
        _ => None,
    };
    if o.glide.moving {
        kraken_dock::pace::run(CONTROL.get(), WM_PACE);
    }
    if let Some((composer, glass, blocks)) = &mut o.glass {
        while blocks.len() < areas.len() {
            blocks.push(glass.inner(composer)?);
        }
        // Inside the panel's glass: they slide along with it. The ones left over have no size.
        let p = &o.layout.panel;
        for (i, b) in blocks.iter().enumerate() {
            let a = areas.get(i).copied().unwrap_or_default();
            let r = paint::AREA_RADIUS * u;
            let _ = b.place(a.x - p.x, a.y - p.y, a.w, a.h, r);
        }
    }
    let view = paint::View {
        items: &o.items,
        hover: o.hover,
        areas: &areas,
        light: o.glow.as_ref().and_then(|g| g.light(&o.items, &areas, u)),
        ghost: o.lift.as_ref().and_then(|l| l.ghost.as_ref()),
    };
    paint::draw(
        &mut o.win,
        &o.ctx,
        (&o.layout, &o.kit),
        o.accent,
        o.glass.is_some(),
        &view,
    )
}

/// Makes the items of the page that is open; gives back its blocks.
fn compose(o: &mut Open, m: &mut ui::Model, inside: Rect, u: f32) -> Vec<Rect> {
    if m.page == Page::Main {
        let main = ui::main_page(m, inside, u);
        m.scroll = m.scroll.clamp(0.0, main.note_max);
        m.slide = m.slide.clamp(0.0, main.max);
        (o.scroll_max, o.slide_max) = (main.note_max, main.max);
        o.notes = main.notes;
        o.items = main.items;
        return main.areas;
    }
    if m.page == Page::Edit {
        let board = edit::board(m, inside, u);
        m.slide = m.slide.clamp(0.0, board.max);
        (o.scroll_max, o.slide_max) = (0.0, board.max);
        (o.notes, o.view) = (Rect::default(), board.view);
        o.glide.step(&board, m.slide.round());
        let (items, areas) = board.show(|g| o.glide.at(g), m.held);
        o.items = items;
        return areas;
    }
    let (items, max) = pages::items(m, inside.inset((ui::PAD * u).round()), u);
    m.scroll = m.scroll.clamp(0.0, max);
    (o.scroll_max, o.slide_max) = (max, 0.0);
    o.notes = inside;
    o.items = items;
    vec![inside]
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
        let _ = KillTimer(Some(CONTROL.get()), TIMER_RECORD);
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
        let kit = paint::Kit::new(&ctx, &layout)?;
        let win = WindowTarget::new(gpu, hwnd, w as u32, h as u32)?;
        let glass = composer.and_then(|c| {
            Glass::with(c, hwnd, kraken_dock::glass::CALM)
                .inspect_err(|e| info!("central: sem vidro ({e})"))
                .ok()
                .map(|g| (c.clone(), g, Vec::new()))
        });
        // Out of the screen until the first step says otherwise.
        win.place_at(1.0, layout.slide, 0.0);
        if let Some((_, g, _)) = &glass {
            let p = &layout.panel;
            let _ = g.place(p.x + layout.slide, p.y, p.w, p.h, p.radius);
        }
        // Ask Windows now: what the controls show comes from the system, not from memory.
        let sound = sound::Sound::open(control);
        model.volume = read(&sound.out);
        model.mic = read(&sound.mic);
        model.power = power::read();
        model.project = project::read();
        model.cast.on = cast::connected();
        model.record = record::seen();
        if record::busy() {
            follow_recording(hwnd, model);
        }
        model.notes.clear();
        (model.quiet, model.shower) = (quiet::get(), quiet::shower());
        model.prefs = apps::Prefs::load();
        model.dark = looks::dark();
        model.night = looks::night();
        model.nets.clear();
        model.bts.clear();
        model.drives.clear();
        drives::spawn(control, None);
        net::spawn(control, net::Job::Radios);
        // The last list is shown at once, and the new one takes its place in a moment.
        apps::spawn(control);
        let device = rate::device_of(monitor);
        model.rate = rate::now(&device);
        let monitors = bright::monitors();
        let here = bright::Here::new(&monitors, monitor.0 as isize);
        // The bars of the last time stay until the monitors answer, which takes a moment.
        here.first(&mut model.screens);
        let mut o = Open {
            hwnd,
            win,
            ctx,
            kit,
            glass,
            layout,
            _mouse: MouseHook::new()?,
            accent,
            items: Vec::new(),
            hover: None,
            at: None,
            drag: None,
            lift: None,
            glide: Default::default(),
            tapped: None,
            tracking: false,
            sound,
            _power: power::Watch::new(control),
            bright: bright::Bright::start(control, monitors),
            notify: notify::Notify::start(control),
            mixer: mixer::Mixer::start(control),
            device,
            here,
            scroll_max: 0.0,
            notes: Rect::default(),
            slide_max: 0.0,
            view: Rect::default(),
            pointed: None,
            glow: None,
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
        WM_POINT => {
            if let Some(p) = Place::of(wp.0) {
                point(p);
            }
        }
        WM_OUTSIDE => {
            let (x, y) = (lo(lp) as i32, hi(lp) as i32);
            outside(wp.0 == 1, POINT { x, y });
        }
        WM_PACE => {
            kraken_dock::pace::taken(hwnd);
            step();
        }
        WM_TIMER if wp.0 == TIMER_AWAKE => awake_ended(),
        WM_TIMER if wp.0 == TIMER_OFF => off_time(),
        WM_TIMER if wp.0 == TIMER_DARK => dark_time(hwnd),
        WM_TIMER if wp.0 == TIMER_TAP => tap_ended(hwnd),
        WM_TIMER if wp.0 == TIMER_RECORD => told(WM_RECORD),
        WM_TIMER if wp.0 == TIMER_REST => {
            unsafe {
                let _ = KillTimer(Some(hwnd), TIMER_REST);
            }
            Gpu::rest();
        }
        WM_VOLUME | WM_MIC | WM_POWER | WM_BRIGHT | WM_NOTES | WM_NET | WM_APPS | WM_MIXER
        | WM_DEVICE | WM_USES | WM_DRIVES | WM_STARTUP | WM_PAIR | WM_CAST => told(msg),
        WM_RECORD => recorded(),
        WM_CLIP => copied(wp.0),
        WM_CHAR => typed(wp.0 as u32),
        WM_DEVICECHANGE if hwnd != CONTROL.get() => plugged(wp.0),
        WM_SCREENS => screens_changed(wp.0 == 1),
        WM_CLIPBOARDUPDATE if hwnd == CONTROL.get() => clip::changed(hwnd),
        WM_MOUSEWHEEL => wheel(((wp.0 >> 16) & 0xffff) as i16, hi(lp)),
        WM_WHEEL => wheel(wp.0 as i16, hi(lp)),
        WM_MOUSEMOVE | WM_LBUTTONDOWN | WM_LBUTTONUP | WM_RBUTTONUP | WM_MOUSELEAVE
        | WM_CAPTURECHANGED => mouse(hwnd, msg, lp),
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
            WM_VOLUME => model.volume = read(&o.sound.out),
            WM_MIC => model.mic = read(&o.sound.mic),
            WM_DEVICE => {
                o.sound = sound::Sound::open(CONTROL.get());
                model.volume = read(&o.sound.out);
                model.mic = read(&o.sound.mic);
                if model.page == Page::Sound {
                    model.outs = devices::list(true);
                    model.ins = devices::list(false);
                }
            }
            WM_USES => {
                if let Some(found) = usage::take() {
                    model.uses = found;
                }
            }
            WM_MIXER => {
                if let Some(mut found) = o.mixer.take() {
                    // The bar in the hand of the person wins over what Windows still says.
                    if let Some(Act::AppVolume(i)) = o.drag.as_ref().and_then(|d| d.act)
                        && let Some(mine) = model.mix.apps.get(i)
                    {
                        if found.apps.get(i).is_some_and(|a| a.key == mine.key) {
                            found.apps[i].level = mine.level;
                        } else {
                            // The list changed under the mouse: the drag would move another app.
                            o.drag = None;
                        }
                    }
                    model.mix = found;
                }
            }
            WM_POWER => model.power = power::read(),
            WM_APPS => {
                if let Some(mut found) = apps::take() {
                    apps::sort(&mut found, &model.prefs);
                    // The menu stays with its app, wherever it went in the new list.
                    let old = model.sel.and_then(|i| model.apps.get(i)).map(|a| &a.exe);
                    model.sel = old.and_then(|e| found.iter().position(|a| a.exe == *e));
                    model.apps = found;
                }
            }
            WM_NET => {
                let found = net::take();
                if let Some((wifi, bt)) = found.radios {
                    model.wifi = wifi;
                    model.bluetooth = bt;
                    if model.page == Page::Bluetooth {
                        follow_bluetooth(model);
                    }
                }
                if let Some(n) = found.nets {
                    model.nets = n;
                }
                if let Some(b) = found.bts {
                    model.bts = b;
                }
                if let Some((net, how)) = found.joined
                    && let Some(a) = model.ask.as_mut()
                    && a.step == Step::Joining
                    && a.net.raw == net.raw
                {
                    match how {
                        Joined::Yes => model.ask = None,
                        Joined::Wrong => {
                            a.key.clear();
                            a.step = Step::Wrong;
                        }
                        Joined::Unknown => a.step = Step::Unknown,
                        Joined::No => a.step = Step::Failed,
                    }
                }
            }
            WM_PAIR => {
                if model.page == Page::Bluetooth {
                    model.near = pair::seen();
                }
            }
            WM_RECORD => {
                model.record = record::seen();
                follow_recording(o.hwnd, model);
            }
            WM_CAST => {
                if model.page == Page::Cast {
                    let seen = cast::seen();
                    if seen.on != model.cast.on {
                        (model.project, model.allowed) = (project::read(), project::allowed());
                    }
                    model.cast = seen;
                    if !model.typing() {
                        model.code.clear();
                    }
                }
            }
            WM_DRIVES => {
                if let Some(found) = drives::take() {
                    model.drives = drives::merge(std::mem::take(&mut model.drives), found);
                }
            }
            WM_STARTUP => {
                if let Some(mut found) = startup::take()
                    && model.page == Page::Startup
                {
                    // Nothing changes place under the mouse of the person.
                    if let Some(old) = &model.starts {
                        startup::keep_order(&mut found.all, old);
                    }
                    model.starts = Some(found.all);
                    model.refused = found.refused;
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
                    (model.quiet, model.shower) = (quiet::get(), quiet::shower());
                }
            }
            _ => {
                if let Some(mut found) = o.bright.found.lock().unwrap().take() {
                    o.here.first(&mut found);
                    model.screens = found;
                }
            }
        }
        *model != before
    })
    .unwrap_or(false);
    if changed {
        repaint();
        keyboard();
    }
}

/// The wheel scrolls the notifications, or the page. On a short screen the whole panel scrolls
/// when the mouse is not over the notifications, or when they are already at their end.
fn wheel(delta: i16, y: f32) {
    let top = AREA.get().top as f32;
    let moved = with_state(|st| {
        let State { open, model, .. } = st;
        let Some(o) = open.as_mut() else { return false };
        let by = -delta as f32 / 120.0 * 60.0 * o.layout.u;
        let over = o.notes.h > 0.0 && y - top >= o.notes.y;
        let before = (model.scroll, model.slide);
        if over {
            model.scroll = (model.scroll + by).clamp(0.0, o.scroll_max);
        }
        if model.scroll == before.0 {
            model.slide = (model.slide + by).clamp(0.0, o.slide_max);
        }
        if o.lift.is_some() {
            // What is in the hand is now over something else.
            kraken_dock::pace::run(st.control, WM_PACE);
        }
        (model.scroll, model.slide) != before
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
    let mut later = Vec::new();
    let mut redraw = false;
    with_state(|st| {
        if !st.going_in || st.progress < 1.0 {
            return;
        }
        let State { open, model, .. } = st;
        let Some(o) = open.as_mut() else { return };
        match msg {
            WM_MOUSEMOVE => {
                o.at = Some((x, y));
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
                if let Some(l) = &mut o.lift {
                    let (inside, u) = (o.layout.inside(), o.layout.u);
                    if l.follow((x, y), u, || edit::board(model, inside, u)) {
                        model.held = Some(l.grip);
                        // Drawn with the next picture of the screen, however fast the mouse is.
                        kraken_dock::pace::run(st.control, WM_PACE);
                    }
                } else if let Some(item) = o.drag.take() {
                    redraw |= act(o, model, &item, item.act, (x, y), &mut later);
                    o.drag = Some(item);
                } else {
                    let h = ui::hit(&o.items, x, y);
                    if h != o.hover {
                        o.hover = h;
                        redraw = true;
                    }
                    redraw |= ui::over(&o.items, x, y) != model.over;
                }
            }
            WM_LBUTTONDOWN => {
                // Found: the light has nothing more to say.
                redraw |= o.glow.take().is_some();
                if let Some(i) = ui::hit(&o.items, x, y) {
                    let item = o.items[i].clone();
                    if let Some(Act::Grab(grip, badge)) = item.act {
                        // What it does is known when the button goes up, or the mouse goes away.
                        o.lift = Some(edit::Lift::new(grip, badge, (x, y), &model.shape));
                        unsafe { SetCapture(hwnd) };
                    }
                    if item.act.is_some_and(Act::drags) {
                        o.drag = Some(item.clone());
                        unsafe { SetCapture(hwnd) };
                    }
                    redraw |= act(o, model, &item, item.act, (x, y), &mut later);
                }
            }
            WM_RBUTTONUP => {
                if let Some(i) = ui::hit(&o.items, x, y)
                    && o.drag.is_none()
                    && o.items[i].alt.is_some()
                {
                    let item = o.items[i].clone();
                    redraw |= act(o, model, &item, item.alt, (x, y), &mut later);
                }
            }
            WM_LBUTTONUP | WM_CAPTURECHANGED => {
                o.drag = None;
                if let Some(l) = o.lift.take() {
                    redraw = true;
                    model.held = None;
                    if l.ghost.is_some() {
                        o.glide.let_go(&l);
                    } else if msg == WM_LBUTTONUP {
                        l.tap(&mut model.shape);
                    }
                }
                // Even with no drag: the list may have changed and called it off half way.
                if msg == WM_LBUTTONUP {
                    unsafe {
                        let _ = ReleaseCapture();
                    }
                }
            }
            _ => {
                o.tracking = false;
                o.at = None;
                redraw |= o.hover.take().is_some() || model.over.is_some();
            }
        }
    });
    if redraw {
        repaint();
    }
    for d in later {
        run(d);
    }
    if msg == WM_LBUTTONDOWN {
        keyboard();
    }
}

/// Does what a click asked for, with the state already let go.
fn run(d: Do) {
    match d {
        Do::Hide => hide(),
        Do::Open(a) => apps::open(&a),
        Do::Tray(icon, click) => {
            kraken_dock::tray::click(&icon, click);
            if click != Click::Menu {
                unsafe {
                    SetTimer(
                        Some(CONTROL.get()),
                        TIMER_TAP,
                        GetDoubleClickTime() + 50,
                        None,
                    );
                }
            }
        }
        Do::Place(a) => apps::place(&a),
        Do::Restart(a) => apps::restart(&a),
        Do::Close(all) => {
            for a in &all {
                apps::close(a);
            }
        }
        Do::Project(mode) => screens(move || project::set(mode)),
        Do::Rate(device, hz) => screens(move || rate::set(&device, hz)),
        Do::Dark => unsafe {
            // The hand is still on the mouse: the smallest move would light the screen again.
            SetTimer(Some(CONTROL.get()), TIMER_DARK, 1200, None);
        },
        Do::Type => {
            if let Some(h) = with_state(|st| st.open.as_ref().map(|o| o.hwnd)).flatten()
                && unsafe { GetForegroundWindow() } != h
            {
                kraken_dock::actions::focus(h);
            }
        }
        Do::Choose(what) => {
            let accent = with_state(|st| kraken_dock::theme_for(&st.config).accent);
            snip::start(accent.unwrap_or_default(), what);
        }
        Do::Record(area) => record::start(CONTROL.get(), area),
        Do::Movie(file, open) => {
            // Explorer opens it with the player of the person, without the rights of kraken.
            let how = if open { "" } else { "/select," };
            kraken_dock::actions::ask_explorer(&format!("{how}\"{}\"", file.display()));
        }
        Do::Folder(path) => kraken_dock::actions::ask_explorer(&path.to_string_lossy()),
    }
}

/// Changes the screens in a thread, which then says if Windows took it.
fn screens(change: impl FnOnce() -> bool + Send + 'static) {
    std::thread::spawn(move || {
        let took = change();
        unsafe {
            let _ = PostMessageW(
                Some(CONTROL.get()),
                WM_SCREENS,
                WPARAM(took as usize),
                LPARAM(0),
            );
        }
    });
}

/// The screens changed: bars and panel are made again, so this one goes away. Refused, it stays
/// and says so.
fn screens_changed(took: bool) {
    if took {
        hide();
        return;
    }
    with_state(|st| {
        st.model.refused = true;
        st.model.project = project::read();
        st.model.allowed = project::allowed();
    });
    repaint();
}

/// Turns off the screen alone; the PC goes on. Any key or move of the mouse brings it back.
fn dark_time(hwnd: HWND) {
    const OFF: LPARAM = LPARAM(2);
    unsafe {
        let _ = KillTimer(Some(hwnd), TIMER_DARK);
        DefWindowProcW(hwnd, WM_SYSCOMMAND, WPARAM(SC_MONITORPOWER as usize), OFF);
    }
}

/// Level and mute of a sound device.
fn read(e: &Option<sound::Endpoint>) -> Option<(f32, bool)> {
    let e = e.as_ref()?;
    Some((e.level()?, e.muted()?))
}

/// The text that Windows made for us, which we have to give back.
pub(crate) fn own(text: windows::core::PWSTR) -> String {
    let words = unsafe { text.to_string() }.unwrap_or_default();
    unsafe { CoTaskMemFree(Some(text.0 as *const _)) };
    words
}

/// Another page, from its top.
fn open_page(m: &mut ui::Model, page: Page) {
    if m.page == Page::Cast {
        cast::stop();
        m.cast = cast::Seen {
            on: m.cast.on.take(),
            ..Default::default()
        };
        m.code.clear();
    }
    if m.page == Page::Edit && page != Page::Edit {
        let shape = m.shape.clone();
        std::thread::spawn(move || {
            if !shape.save() {
                info!("central: não consegui guardar o arranjo do painel");
            }
        });
    }
    m.held = None;
    m.page = page;
    (m.scroll, m.slide) = (0.0, 0.0);
    (m.sel, m.sure, m.refused, m.hush) = (None, None, false, None);
    (m.ask, m.route, m.read, m.starts) = (None, None, None, None);
    m.clips.clear();
    if m.near != Default::default() {
        pair::stop();
        m.near = Default::default();
    }
}

/// While it records, the panel counts the time and stays out of the video.
fn follow_recording(panel: HWND, m: &ui::Model) {
    let on = m.record.step != record::Step::Idle;
    let how = if on { WDA_EXCLUDEFROMCAPTURE } else { WDA_NONE };
    unsafe {
        let _ = SetWindowDisplayAffinity(panel, how);
        if on {
            SetTimer(Some(CONTROL.get()), TIMER_RECORD, 1000, None);
        } else {
            let _ = KillTimer(Some(CONTROL.get()), TIMER_RECORD);
        }
    }
}

/// The page of the Bluetooth is open and the adapter answered: looks for devices when it is on.
fn follow_bluetooth(m: &mut ui::Model) {
    if m.bluetooth == Some(true) {
        if !m.near.looking {
            net::spawn(CONTROL.get(), net::Job::Bts);
            pair::look(CONTROL.get());
            m.near = pair::seen();
        }
    } else {
        pair::stop();
        m.near = Default::default();
    }
}

/// The time for a second click is over. An app that came to the front takes the place of the
/// panel; one that did nothing may be waiting for a double click, so the panel stays.
fn tap_ended(hwnd: HWND) {
    unsafe {
        let _ = KillTimer(Some(hwnd), TIMER_TAP);
    }
    let front = unsafe { GetForegroundWindow() };
    let before = with_state(|st| st.open.as_mut()?.tapped.take()).flatten();
    if before.is_some_and(|(_, _, h)| h != front) {
        hide();
    }
}

/// What a click or a drag on one item does. True when the panel has to be drawn again.
fn act(
    o: &mut Open,
    m: &mut ui::Model,
    item: &Item,
    what: Option<Act>,
    (x, y): (f32, f32),
    later: &mut Vec<Do>,
) -> bool {
    let Some(a) = what else { return false };
    let level = if matches!(item.look, ui::Look::Pillar { .. }) {
        1.0 - (y - item.rect.y) / item.rect.h
    } else {
        (x - item.rect.x) / item.rect.w
    }
    .clamp(0.0, 1.0);
    let chosen = m.sel.and_then(|i| m.apps.get(i)).cloned();
    // Asking twice only counts when the second tap is on the same thing.
    let sure = m.sure.take() == Some(a);
    match a {
        Act::Open(p) => {
            open_page(m, p);
            let control = CONTROL.get();
            match p {
                Page::Wifi => net::spawn(control, net::Job::Nets),
                // With the adapter on, the search starts when it answers.
                Page::Bluetooth => net::spawn(control, net::Job::Radios),
                Page::Mic => usage::spawn(control),
                Page::Clip => m.clips = clip::list(),
                Page::Project => m.allowed = project::allowed(),
                Page::Cast => {
                    m.allowed = project::allowed();
                    cast::look(control);
                    m.cast = cast::seen();
                }
                Page::Rate => m.rates = rate::list(&o.device),
                Page::Startup => startup::spawn(control, None),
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
            if let Some(n) = m.nets.get(i).filter(|n| !n.connected).cloned() {
                let mut a = ui::Ask::new(n);
                if !a.writes() {
                    join_now(&mut a);
                }
                m.ask = Some(a);
                m.scroll = 0.0;
            }
        }
        Act::Key | Act::User => {
            if let Some(a) = &mut m.ask {
                a.on_user = matches!(what, Some(Act::User));
            }
            later.push(Do::Type);
        }
        Act::KeyShow => {
            if let Some(a) = &mut m.ask {
                a.show = !a.show;
            }
            later.push(Do::Type);
        }
        Act::KeyJoin => {
            if let Some(a) = &mut m.ask {
                join_now(a);
            }
        }
        Act::Disconnect => net::spawn(CONTROL.get(), net::Job::Disconnect),
        Act::Device(i) => {
            if let Some(b) = m.bts.get_mut(i) {
                net::spawn(CONTROL.get(), net::Job::Link(b.address, !b.connected));
                b.connected = !b.connected;
            }
        }
        Act::Near(i) => {
            if let Some(n) = m.near.near.get(i) {
                pair::pair(CONTROL.get(), n);
                m.near = pair::seen();
                m.scroll = 0.0;
            }
        }
        Act::LookNear => {
            pair::look(CONTROL.get());
            m.near = pair::seen();
        }
        Act::SameNumber(same) => pair::answer(same),
        Act::Tv(i) => {
            if let Some(tv) = m.cast.tvs.get(i) {
                cast::join(CONTROL.get(), tv);
                m.cast = cast::seen();
            }
        }
        Act::LookTv => {
            cast::look(CONTROL.get());
            m.cast = cast::seen();
        }
        Act::TvLeave => {
            cast::leave(CONTROL.get());
            m.cast = cast::seen();
        }
        Act::TvCode => cast::code(m.code.text()),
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
        Act::Route(i) => {
            m.route = m.mix.apps.get(i).map(|a| a.key.clone());
            m.scroll = 0.0;
        }
        Act::RouteTo(i) => {
            let device = i.checked_sub(1).and_then(|i| m.outs.get(i));
            let device = device.map(|d| d.id.clone());
            let key = m.route.take();
            if let Some(a) = m.mix.apps.iter_mut().find(|a| Some(&a.key) == key.as_ref()) {
                o.mixer.send_to(a, device.clone());
                a.to = device;
            }
            m.scroll = 0.0;
        }
        Act::Drive(i) => {
            if let Some(folder) = m.drives.get(i).and_then(drives::folder) {
                later.extend([Do::Hide, Do::Folder(folder)]);
            }
        }
        Act::DriveOut(i) => {
            if let Some(d) = m.drives.get_mut(i) {
                drives::spawn(CONTROL.get(), Some(d.clone()));
                d.how = drives::How::Leaving;
            }
        }
        Act::Start(i) => {
            if let Some(s) = m.starts.as_mut().and_then(|all| all.get_mut(i)) {
                startup::spawn(CONTROL.get(), Some((s.clone(), !s.on)));
                s.on = !s.on;
            }
        }
        Act::Back => {
            // A step inside a page goes back to the page, and a page to the one that opened it.
            if m.sel.is_some() || m.ask.is_some() || m.route.is_some() {
                (m.sel, m.ask, m.route) = (None, None, None);
                m.scroll = 0.0;
            } else if m.page == Page::Startup && !m.apps.is_empty() {
                open_page(m, Page::Apps);
            } else {
                open_page(m, Page::Main);
            }
        }
        Act::App(i) => {
            if let Some(a) = m.apps.get(i) {
                let Some(icon) = kraken_dock::tray::of(&a.pids) else {
                    later.extend([Do::Open(a.clone()), Do::Hide]);
                    return true;
                };
                let time = Duration::from_millis(unsafe { GetDoubleClickTime() } as u64);
                match &o.tapped {
                    Some((exe, at, _)) if *exe == a.exe && at.elapsed() < time => {
                        later.push(Do::Tray(icon, Click::Double));
                    }
                    _ => {
                        let front = unsafe { GetForegroundWindow() };
                        o.tapped = Some((a.exe.clone(), Instant::now(), front));
                        later.push(Do::Tray(icon, Click::Left));
                    }
                }
            }
        }
        // The same app again closes its menu.
        Act::AppMenu(i) => {
            m.sel = (m.sel != Some(i)).then_some(i);
            let app = m.sel.and_then(|i| m.apps.get(i));
            m.native = app.is_some_and(|a| kraken_dock::tray::of(&a.pids).is_some());
        }
        Act::AppNative => {
            if let Some(icon) = chosen.and_then(|a| kraken_dock::tray::of(&a.pids)) {
                later.extend([Do::Hide, Do::Tray(icon, Click::Menu)]);
            }
        }
        Act::AppOpen | Act::AppPlace => {
            if let Some(app) = chosen {
                later.push(if a == Act::AppOpen {
                    Do::Open(app)
                } else {
                    Do::Place(app)
                });
                later.push(Do::Hide);
            }
        }
        Act::AppQuiet => {
            if let Some(i) = chosen.and_then(|app| m.sound_of(&app)) {
                quiet(o, m, i);
            }
        }
        Act::AppRestart | Act::AppClose if !sure => m.sure = Some(a),
        Act::AppRestart => {
            if let Some(app) = chosen {
                later.extend([Do::Restart(app), Do::Hide]);
            }
        }
        Act::AppClose => {
            if let Some(app) = chosen {
                m.apps.retain(|x| x.exe != app.exe);
                later.push(Do::Close(vec![app]));
            }
            m.sel = None;
        }
        Act::CloseAll if !sure => m.sure = Some(a),
        Act::CloseAll => later.push(Do::Close(std::mem::take(&mut m.apps))),
        Act::AppHide => {
            if let Some(app) = chosen {
                if m.prefs.shown(&app.exe) {
                    m.prefs.hidden.push(app.exe);
                    if m.page == Page::Main {
                        m.sel = None;
                    }
                } else {
                    m.prefs.hidden.retain(|h| *h != app.exe);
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
        Act::Clip(i) => {
            if let Some(c) = m.clips.get(i) {
                clip::put(CONTROL.get(), c.what.clone());
            }
        }
        Act::ClipPin(i) => {
            if let Some(c) = m.clips.get(i) {
                clip::pin(CONTROL.get(), &c.what);
            }
            m.clips = clip::list();
        }
        Act::ClipClear => {
            clip::clear();
            m.clips = clip::list();
        }
        Act::ScreenText => later.extend([Do::Hide, Do::Choose(snip::For::Text)]),
        Act::Volume => {
            if let Some(e) = &o.sound.out {
                e.set_level(level);
                m.volume = Some((level, false));
            }
        }
        Act::Mute => {
            if let (Some(e), Some((level, muted))) = (&o.sound.out, m.volume) {
                e.set_mute(!muted);
                m.volume = Some((level, !muted));
            }
        }
        Act::AppVolume(i) => {
            if let Some(s) = m.mix.apps.get_mut(i) {
                s.level = level;
                o.mixer.level(&s.key, level);
                // Turning it up takes the mute off, like the whole volume does.
                if s.muted && level > 0.0 {
                    s.muted = false;
                    o.mixer.mute(&s.key, false);
                }
            }
        }
        Act::AppMute(i) => quiet(o, m, i),
        Act::Bright(i) => {
            if let Some(s) = m.screens.get_mut(i) {
                s.level = level;
                o.bright.set(s.kind, level);
            }
        }
        Act::Mic => {
            if let (Some(e), Some((level, muted))) = (&o.sound.mic, m.mic) {
                e.set_mute(!muted);
                m.mic = Some((level, !muted));
            }
        }
        Act::MicLevel => {
            if let (Some(e), Some((_, muted))) = (&o.sound.mic, m.mic) {
                e.set_gain(level);
                m.mic = Some((level, muted));
            }
        }
        Act::Power(i) => {
            if power::set(i) {
                m.power = power::read().or(Some(i));
            }
        }
        Act::Project(i) => {
            m.refused = false;
            if m.project != Some(i) {
                later.push(Do::Project(i));
            }
        }
        Act::Rate(i) => {
            m.refused = false;
            if let Some(hz) = m.rates.get(i)
                && m.rate != Some(*hz)
            {
                later.push(Do::Rate(o.device.clone(), *hz));
            }
        }
        Act::Record(piece) => {
            let what = if piece {
                Do::Choose(snip::For::Movie)
            } else {
                Do::Record(screen_of(o.hwnd))
            };
            later.extend([Do::Hide, what]);
        }
        Act::RecordStop => {
            record::stop();
            m.record = record::seen();
        }
        Act::RecordSound => {
            record::sound(!m.record.sound);
            m.record = record::seen();
        }
        Act::RecordMic => {
            record::mic(!m.record.mic);
            m.record = record::seen();
        }
        Act::RecordOpen | Act::RecordFolder => {
            if let Some(f) = &m.record.last {
                let open = matches!(a, Act::RecordOpen);
                later.extend([Do::Hide, Do::Movie(f.clone(), open)]);
            }
        }
        Act::ScreenOff => later.extend([Do::Hide, Do::Dark]),
        Act::Off(sleep, i) => {
            let minutes = OFF_MINUTES[i.min(2)];
            unsafe { SetTimer(Some(CONTROL.get()), TIMER_OFF, (minutes - 1) * 60_000, None) };
            m.off = Some(ui::Off {
                sleep,
                at: clock_in(minutes),
                time: SystemTime::now() + Duration::from_secs(minutes as u64 * 60),
                soon: false,
            });
        }
        Act::OffCancel => {
            unsafe {
                let _ = KillTimer(Some(CONTROL.get()), TIMER_OFF);
            }
            m.off = None;
        }
        Act::Awake => set_awake(m, !m.awake.on, m.awake.choice),
        Act::AwakeFor(i) => set_awake(m, m.awake.on, i),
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
        Act::Hush(g) => {
            let id = m.notes.get(g).map(|g| g.aumid.clone());
            m.hush = id.filter(|id| m.hush.as_ref() != Some(id));
        }
        // "Sempre" and "Desfazer" are at the same place: the second half of a double click would
        // take back what the first one did.
        Act::HushFor(..) | Act::Unhush(_) if twice(&mut m.hushed) => {}
        Act::HushFor(g, i) => {
            if let Some(g) = m.notes.get(g) {
                let until = Until::after(ui::HUSH[i.min(2)].1);
                quiet::set_app(&g.aumid, &g.app, Some(until));
            }
            m.quiet = quiet::get();
        }
        Act::Unhush(g) => {
            if let Some(g) = m.notes.get(g) {
                quiet::set_app(&g.aumid, &g.app, None);
            }
            m.quiet = quiet::get();
        }
        Act::Heard(i) => {
            if let Some(a) = m.quiet.apps.get(i) {
                quiet::set_app(&a.id, &a.name, None);
            }
            m.quiet = quiet::get();
        }
        Act::Quiet if m.still() => {
            quiet::wake();
            m.quiet = quiet::get();
            m.shower = Shower::Kraken;
        }
        Act::Quiet => {
            quiet::set_all(Some(Until::after(ui::QUIET[0].1)));
            m.quiet = quiet::get();
        }
        Act::QuietFor(i) => {
            quiet::set_all(Some(Until::after(ui::QUIET[i.min(2)].1)));
            m.quiet = quiet::get();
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
        // The mouse deals with it: what it does depends on where it goes.
        Act::Grab(..) => {}
        Act::Resize(b) => m.shape.resize(b),
        Act::HideBlock(b) => m.shape.hide_block(b),
        Act::ShowBlock(b) => m.shape.show_block(b),
        Act::EditReset if sure => m.shape = Shape::default(),
        Act::EditReset => m.sure = Some(a),
        Act::OpenNote(g, n) => {
            if let Some(group) = m.notes.get(g)
                && let Some(note) = group.notes.get(n)
            {
                // The app opens, and what was read is taken away, like a tap on a phone.
                o.notify.open(&group.aumid);
                o.notify.remove(vec![note.id]);
                later.push(Do::Hide);
            }
        }
    }
    true
}

/// The whole screen where this window is.
fn screen_of(hwnd: HWND) -> RECT {
    let mut mi = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    unsafe {
        let _ = GetMonitorInfoW(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST), &mut mi);
    }
    mi.rcMonitor
}

/// Mutes one app, or takes the mute off.
fn quiet(o: &Open, m: &mut ui::Model, i: usize) {
    if let Some(s) = m.mix.apps.get_mut(i) {
        s.muted = !s.muted;
        o.mixer.mute(&s.key, s.muted);
    }
}

/// Minutes for each choice of [`ui::AWAKE`]; 0 is until it is turned off.
const AWAKE_MINUTES: [u32; 4] = [0, 30, 60, 180];
/// The same for [`ui::OFF`].
const OFF_MINUTES: [u32; 3] = [30, 60, 120];
/// Past this the time to go off is gone: the PC was asleep when it came.
const OFF_LATE: Duration = Duration::from_secs(180);

/// "14:30", so many minutes from now.
fn clock_in(minutes: u32) -> String {
    let now = unsafe { GetLocalTime() };
    let total = now.wHour as u32 * 60 + now.wMinute as u32 + minutes;
    format!("{:02}:{:02}", total / 60 % 24, total % 60)
}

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
        m.awake.until = Some(clock_in(minutes));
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

/// One minute before, the panel opens to say it; at the time, the PC goes off.
fn off_time() {
    let control = CONTROL.get();
    unsafe {
        let _ = KillTimer(Some(control), TIMER_OFF);
    }
    let now = with_state(|st| {
        let time = st.model.off.as_ref()?.time;
        let past = SystemTime::now().duration_since(time);
        if past.is_ok_and(|d| d > OFF_LATE) {
            // The PC slept meanwhile: going off at a time that is long gone helps nobody.
            info!("central: desligar daqui a pouco cancelado, o PC dormiu e a hora passou");
            st.model.off = None;
            return None;
        }
        let off = st.model.off.as_mut()?;
        if off.soon {
            return st.model.off.take();
        }
        off.soon = true;
        open_page(&mut st.model, Page::Main);
        None
    })
    .flatten();
    if let Some(off) = now {
        info!(
            "central: hora de {}",
            if off.sleep { "suspender" } else { "desligar" }
        );
        hide();
        if off.sleep {
            kraken_dock::power::run(kraken_dock::power::Choice::Sleep);
        } else {
            kraken_dock::power::shut_down();
        }
        return;
    }
    if with_state(|st| st.model.off.is_some()).unwrap_or(false) {
        unsafe {
            SetTimer(Some(control), TIMER_OFF, 60_000, None);
            // A game that has the screen for itself covers the panel: the sound still gets there.
            let _ = MessageBeep(MB_ICONWARNING);
        }
        show();
    }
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
        if !inside && WANTED.get() && !snip::choosing() {
            unsafe {
                let _ = PostMessageW(
                    Some(CONTROL.get()),
                    WM_OUTSIDE,
                    WPARAM((wp.0 as u32 == WM_LBUTTONDOWN) as usize),
                    LPARAM(((m.pt.y as u16 as isize) << 16) | m.pt.x as u16 as isize),
                );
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
                    LPARAM(((m.pt.y as u16 as isize) << 16) | m.pt.x as u16 as isize),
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

/// Draws the panel in memory and saves it as a BMP, with made up apps and notifications
/// (`painel --foto <arquivo> [pagina] [altura] [escala]`): to check the look without opening
/// anything on the screen.
pub fn photo(file: &str, page: &str, height: i32, u: f32) -> windows::core::Result<()> {
    let mut m = sample();
    // What is dragged, and over what.
    let mut held = None;
    match page {
        "menu" => (m.sel, m.native) = (Some(1), true),
        "bluetooth" | "bluetooth-numero" | "bluetooth-falha" => {
            m.page = Page::Bluetooth;
            m.near.near = ["Fone WH-CH520", "Teclado K380"]
                .map(|n| pair::Near {
                    id: n.into(),
                    name: n.into(),
                })
                .into();
            m.near.looking = page == "bluetooth";
            let step = match page {
                "bluetooth-numero" => Some(pair::Step::Same("482 913".into())),
                "bluetooth-falha" => Some(pair::Step::Failed("O aparelho cansou de esperar")),
                _ => None,
            };
            m.near.pairing = step.map(|step| pair::Pairing {
                name: "Celular".into(),
                step,
            });
        }
        "aviso" => {
            m.off = Some(ui::Off {
                sleep: false,
                at: "14:30".into(),
                time: SystemTime::now(),
                soon: true,
            })
        }
        "fim" => m.slide = 9000.0,
        "vazio" => {
            (m.apps, m.notes) = (Vec::new(), Vec::new());
            m.mix.apps.clear();
        }
        "setinha" => m.over = Some(0),
        "silenciar" => (m.over, m.hush) = (Some(0), Some("WhatsApp Beta".into())),
        "silenciado" => {
            (m.over, m.hush) = (Some(0), Some("WhatsApp Beta".into()));
            m.quiet = quiet::Quiet {
                all: None,
                apps: ["WhatsApp Beta", "Steam"]
                    .map(|n| quiet::App {
                        id: n.into(),
                        name: n.into(),
                        until: Until::after(ui::HUSH[if n == "Steam" { 2 } else { 0 }].1),
                    })
                    .into(),
            };
        }
        "perturbe" | "perturbe-hora" => {
            let i = if page == "perturbe" { 2 } else { 1 };
            m.page = Page::Quiet;
            m.quiet.all = Some(Until::after(ui::QUIET[i].1));
            m.quiet.apps = vec![quiet::App {
                id: "1".into(),
                name: "WhatsApp Beta".into(),
                until: Until::after(ui::HUSH[0].1),
            }];
        }
        "principal-perturbe" => m.quiet.all = Some(Until::after(ui::QUIET[1].1)),
        "som" => m.page = Page::Sound,
        "mic" => m.page = Page::Mic,
        "apps" => m.page = Page::Apps,
        "desligar" => m.page = Page::Off,
        "tv" | "tv-numero" | "tv-falha" | "tv-ligada" => {
            m.page = Page::Cast;
            m.allowed = [true; 4];
            m.project = Some(2);
            m.cast.looking = page == "tv";
            m.cast.tvs = vec![cast::Tv {
                id: "1".into(),
                name: "TV da sala".into(),
            }];
            m.code.extend("4821".chars());
            let step = match page {
                "tv-numero" => Some(cast::Step::Code),
                "tv-falha" => Some(cast::Step::Failed("A TV cansou de esperar")),
                _ => None,
            };
            m.cast.trying = step.map(|s| ("TV da sala".into(), s));
            m.cast.on = (page == "tv-ligada").then(|| "TV da sala".into());
        }
        "gravar" | "gravando" | "gravar-falha" => {
            m.page = Page::Record;
            m.record.last = Some("Gravação 2026-12-29 231805.mp4".into());
            if page == "gravando" {
                m.record.step = record::Step::On(72);
            }
            m.record.why = (page == "gravar-falha").then(|| "o gravador fechou sozinho".into());
        }
        "principal-gravando" => m.record.step = record::Step::On(72),
        "projetar" => {
            m.page = Page::Project;
            m.allowed = [true, false, false, false];
        }
        "taxa" => m.page = Page::Rate,
        "wifi" => m.page = Page::Wifi,
        "senha" | "senha-errada" => {
            m.page = Page::Wifi;
            let mut a = ui::Ask::new(m.nets[2].clone());
            a.key.extend("inventada-123".chars());
            a.show = page == "senha-errada";
            if a.show {
                a.step = Step::Wrong;
            }
            m.ask = Some(a);
        }
        "empresa" | "empresa-certificado" => {
            m.page = Page::Wifi;
            let mut a = ui::Ask::new(m.nets[3].clone());
            a.field().extend("EMPRESA\\joão".chars());
            if page == "empresa-certificado" {
                a.on_user = false;
                a.field().extend("inventada".chars());
                a.step = Step::Unknown;
            }
            m.ask = Some(a);
        }
        "saida" => {
            m.page = Page::Sound;
            m.route = Some(m.mix.apps[0].key.clone());
        }
        "inicio" => m.page = Page::Startup,
        "copiados" => (m.page, m.read) = (Page::Clip, Some("Texto da tela copiado: é só colar")),
        "pendrive" => {
            let drive = |disk, letter, name: &str, how| drives::Drive {
                disk,
                letters: vec![letter],
                name: name.into(),
                free: (disk as u64 * 11) << 30,
                how,
            };
            m.drives = vec![
                drive(1, 'E', "FOTOS", drives::How::Here),
                drive(2, 'F', "Kingston", drives::How::Safe),
            ];
        }
        "editar" => m.page = Page::Edit,
        "editar-botao" | "editar-bloco" => {
            m.page = Page::Edit;
            use shape::{Block, Key};
            held = Some(if page == "editar-botao" {
                (ui::Grip::Key(Key::Wifi), ui::Grip::Key(Key::Awake))
            } else {
                (ui::Grip::Block(Block::Apps), ui::Grip::Block(Block::Sound))
            });
        }
        "editar-escondidos" | "arranjado" => {
            use shape::{Block, Key};
            for k in [Key::Wifi, Key::Bluetooth, Key::Power, Key::Awake] {
                m.shape.widen(k);
            }
            for k in [Key::Rate, Key::ScreenOff, Key::Cast] {
                m.shape.hide(k);
            }
            m.shape.resize(Block::Screen);
            m.shape.put(Key::Mic, Block::Screen, Some(Key::Dark));
            m.shape.put_block(Block::Apps, Some(Block::Links));
            m.shape.hide_block(Block::Sound);
            if page != "arranjado" {
                m.page = Page::Edit;
            }
        }
        _ => {}
    }
    let l = paint::Layout::new(u, (0, height));
    let inside = l.inside();
    let lift = held.map(|(grip, to)| {
        let from = edit::board(&m, inside, u).spot(grip);
        let middle = |r: Rect| (r.x + r.w / 2.0, r.y + r.h / 2.0);
        let mut l = edit::Lift::new(grip, false, middle(from), &m.shape);
        let (x, y) = middle(edit::board(&m, inside, u).spot(to));
        l.follow((x + 14.0 * u, y - 9.0 * u), u, || {
            edit::board(&m, inside, u)
        });
        m.shape = edit::aim(&m, inside, u, &l);
        m.held = Some(grip);
        l
    });
    let (items, areas) = if m.page == Page::Main {
        let main = ui::main_page(&m, inside, u);
        (main.items, main.areas)
    } else if m.page == Page::Edit {
        edit::board(&m, inside, u).show(|_| None, m.held)
    } else {
        let at = inside.inset((ui::PAD * u).round());
        (pages::items(&m, at, u).0, vec![inside])
    };
    // "pisca-0" to "pisca-4": the light at its strongest over each place.
    let light = page
        .strip_prefix("pisca-")
        .and_then(|n| Place::of(n.parse().ok()?))
        .and_then(|p| point::spotlight(&items, &areas, p, u, 1.0));
    let view = paint::View {
        items: &items,
        hover: None,
        areas: &areas,
        light,
        ghost: lift.as_ref().and_then(|l| l.ghost.as_ref()),
    };
    let accent = kraken_dock::theme_for(&Config::load()).accent;
    let (w, h, px) = paint::photo(&Gpu::shared()?, &l, accent, &view)?;
    let mut out = Vec::with_capacity(px.len() + 54);
    out.extend_from_slice(b"BM");
    for v in [
        px.len() as u32 + 54,
        0,
        54,
        40,
        w,
        (h as i32).wrapping_neg() as u32,
    ] {
        out.extend_from_slice(&v.to_le_bytes());
    }
    out.extend_from_slice(&[1, 0, 32, 0]);
    out.resize(54, 0);
    out.extend_from_slice(&px);
    std::fs::write(file, out)
        .map_err(|_| windows::core::Error::from_hresult(windows::core::HRESULT(-1)))
}

/// A panel full of made up things.
fn sample() -> ui::Model {
    // For the icons and the pictures, whoever calls it.
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }
    let mut m = ui::Model::new();
    let windir = std::env::var("WINDIR").unwrap_or_else(|_| r"C:\Windows".into());
    let programs = [
        (r"System32\mspaint.exe", "Discord", 240),
        (r"explorer.exe", "Steam", 1280),
        (r"System32\notepad.exe", "WhatsApp Beta", 180),
        (r"System32\cmd.exe", "WARP", 45),
        (r"regedit.exe", "OneDrive", 96),
        (r"System32\mmc.exe", "Epic Games Launcher", 410),
        (r"System32\perfmon.exe", "Spotify", 160),
    ];
    for (file, name, mb) in programs {
        let path = format!(r"{windir}\{file}");
        m.apps.push(apps::App {
            exe: file.into(),
            icon: apps::icon(&path),
            path,
            name: name.into(),
            pids: vec![1],
            weight: mb * 1024 * 1024,
        });
    }
    for (i, level, muted) in [(6, 0.7, false), (0, 1.0, false), (1, 0.35, true)] {
        let a = &m.apps[i];
        m.mix.apps.push(mixer::AppSound {
            key: a.path.to_lowercase(),
            name: a.name.clone(),
            icon: a.icon.clone(),
            level,
            muted,
            playing: true,
            pids: vec![1],
            to: (i == 0).then(|| "2".into()),
        });
    }
    m.mix.routes = true;
    m.shower = Shower::Kraken;
    for (name, signal, lock, connected, saved) in [
        ("Casa", 90, Lock::Wpa2, true, true),
        ("Casa 5G", 80, Lock::Wpa3, false, true),
        ("Vizinho", 50, Lock::Wpa2, false, false),
        ("Empresa", 40, Lock::Company(false), false, false),
        ("Praça", 30, Lock::Open, false, false),
    ] {
        m.nets.push(net::Net {
            ssid: name.into(),
            raw: name.as_bytes().to_vec(),
            signal,
            lock,
            connected,
            profile: saved.then(|| name.into()),
        });
    }
    m.starts = Some(
        m.apps
            .iter()
            .enumerate()
            .map(|(i, a)| startup::Start::sample(&a.name, a.icon.clone(), i < 3, i % 3 == 2))
            .collect(),
    );
    let wide = picture::Shot::made_up(640, 360);
    let tall = picture::Shot::made_up(200, 420);
    for (i, what) in [
        Some(clip::What::Text("Rua Exemplo, 123, apto 45".into())),
        wide.map(clip::What::Picture),
        Some(clip::What::Text(
            "Um texto mais comprido, que não cabe na linha e por isso acaba em três pontos".into(),
        )),
        tall.map(clip::What::Picture),
    ]
    .into_iter()
    .enumerate()
    {
        m.clips.extend(what.map(|what| clip::Clip {
            what,
            pinned: i == 0,
        }));
    }
    m.mix.out = "Fones de ouvido (WH-1000XM4)".into();
    m.volume = Some((0.4, false));
    m.mic = Some((0.8, false));
    m.uses.mic = vec!["Discord".into()];
    m.power = Some(1);
    m.project = Some(0);
    (m.rate, m.rates) = (Some(144), vec![144, 120, 60]);
    m.screens = vec![bright::Screen {
        kind: bright::Kind::Internal,
        name: "Tela do notebook".into(),
        level: 0.85,
    }];
    (m.wifi, m.bluetooth) = (Some(true), Some(true));
    for (name, connected, audio) in [("Caixa JBL Go 4", true, true), ("Mouse M720", false, false)] {
        m.bts.push(net::Bt {
            address: 0,
            name: name.into(),
            connected,
            audio,
        });
    }
    (m.dark, m.night) = (Some(true), Some(false));
    for (id, name, default) in [
        ("1", "Fones de ouvido (WH-1000XM4)", true),
        ("2", "Alto-falantes", false),
    ] {
        m.outs.push(devices::Device {
            id: id.into(),
            name: name.into(),
            default,
        });
    }
    m.ins = m.outs.clone();
    for (i, colour, texts) in [
        (
            2,
            [90, 143, 31],
            &["chega que horas hoje?", "trouxe o cabo que eu pedi?"][..],
        ),
        (1, [110, 82, 51], &["Download concluído"][..]),
    ] {
        let a = &m.apps[i];
        m.notes.push(notify::Group {
            aumid: a.name.clone(),
            app: a.name.clone(),
            colour,
            icon: a.icon.clone(),
            notes: texts
                .iter()
                .enumerate()
                .map(|(n, t)| notify::Note {
                    id: n as u32,
                    title: "Título de exemplo".into(),
                    text: (*t).into(),
                    time: "14:05".into(),
                    when: 0,
                })
                .collect(),
        });
    }
    m
}

/// What each control reads now, in words (`painel --sondar`, to see what answers on this PC).
pub fn probe() -> String {
    use std::fmt::Write;
    let mut out = String::new();
    let monitors = bright::monitors();
    let _ = writeln!(out, "telas: {monitors:?}");
    let b = bright::Bright::start(HWND::default(), monitors);
    for _ in 0..100 {
        std::thread::sleep(Duration::from_millis(100));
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
    // These are read by the thread that draws, so how long they take matters.
    let at = Instant::now();
    let allowed = project::allowed();
    let _ = writeln!(
        out,
        "projetar, o que o Windows aceita: {allowed:?} ({:?})",
        at.elapsed()
    );
    for m in kraken_dock::monitors::list() {
        let d = rate::device_of(m.handle);
        let at = Instant::now();
        let (now, all) = (rate::now(&d), rate::list(&d));
        let _ = writeln!(
            out,
            "taxa de {}: {now:?} de {all:?} ({:?})",
            m.name,
            at.elapsed()
        );
    }
    let _ = writeln!(out, "usando agora: {:?}", usage::read());
    let mixer = mixer::Mixer::start(HWND::default());
    for _ in 0..50 {
        std::thread::sleep(Duration::from_millis(100));
        if let Some(mix) = mixer.take() {
            let _ = writeln!(out, "som sai por: {}", mix.out);
            for a in mix.apps {
                let _ = writeln!(
                    out,
                    "  {}: {} mudo={} tocando={}",
                    a.name,
                    ui::percent(a.level),
                    a.muted,
                    a.playing
                );
            }
            break;
        }
    }
    for a in apps::running() {
        let n = a.pids.len();
        let _ = writeln!(out, "ao fundo: {} {} ({n})", a.name, apps::weight(a.weight));
    }
    let _ = writeln!(
        out,
        "escuro: {:?}  luz noturna: {:?}",
        looks::dark(),
        looks::night()
    );
    let _ = writeln!(out, "radios: {:?}", net::radios());
    let _ = writeln!(out, "wifi: {:?}", net::nets(false));
    let _ = writeln!(out, "bluetooth: {:?}", net::paired());
    let at = Instant::now();
    let _ = writeln!(out, "para tirar: {:?} ({:?})", drives::list(), at.elapsed());
    let at = Instant::now();
    let starts = startup::list();
    let _ = writeln!(out, "abrem com o Windows ({:?}):", at.elapsed());
    for s in starts {
        let _ = writeln!(
            out,
            "  {} {}  ·  {}",
            if s.on { "✓" } else { "–" },
            s.name,
            s.whose()
        );
    }
    let at = Instant::now();
    let outs = devices::list(true);
    let _ = writeln!(out, "saidas: {outs:?} ({:?})", at.elapsed());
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

/// Reads the text of a picture file (`painel --ler <arquivo>`), to try the reader without the
/// screen or the clipboard.
pub fn read_picture(file: &str) -> windows::core::Result<Option<String>> {
    let (w, h, px) = picture::open(file)?.pixels(reader::most())?;
    Ok(reader::read(w, h, &px))
}

/// Whether this click came right after the last one, as in a double click.
fn twice(last: &mut Option<Instant>) -> bool {
    let apart = Duration::from_millis(unsafe { GetDoubleClickTime() } as u64);
    let again = last.is_some_and(|t| t.elapsed() < apart);
    if !again {
        *last = Some(Instant::now());
    }
    again
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_double_click_silences_only_once() {
        let mut last = None;
        assert!(!twice(&mut last));
        assert!(twice(&mut last));
        last = Instant::now().checked_sub(Duration::from_secs(6));
        assert!(!twice(&mut last));
    }

    /// A panel that is made but never shown, and the hand of a person on it.
    struct Hand {
        panel: HWND,
        control: HWND,
        frames: Vec<Duration>,
    }

    impl Hand {
        fn new() -> Self {
            register_class().unwrap();
            let name = WideStr::new(CLASS);
            let control = unsafe {
                CreateWindowExW(
                    WINDOW_EX_STYLE(0),
                    name.pcwstr(),
                    None,
                    WINDOW_STYLE(0),
                    0,
                    0,
                    0,
                    0,
                    Some(HWND_MESSAGE),
                    None,
                    None,
                    None,
                )
            }
            .unwrap();
            CONTROL.set(control);
            let mut model = ui::Model::new();
            let composer = Composer::new().ok();
            let open = open_window(
                &Gpu::shared().unwrap(),
                composer.as_ref(),
                [0xd6, 0xbb, 0xa3],
                control,
                &mut model,
            )
            .unwrap();
            let panel = open.hwnd;
            STATE.with(|s| {
                *s.borrow_mut() = Some(State {
                    control,
                    composer,
                    config: Config::load(),
                    open: Some(open),
                    progress: 1.0,
                    going_in: true,
                    last: Instant::now(),
                    keyboard_hook: None,
                    // Made up things, and not those of this PC.
                    model: sample(),
                })
            });
            repaint();
            Hand {
                panel,
                control,
                frames: Vec::new(),
            }
        }

        fn see<R>(&self, f: impl FnOnce(&Open, &ui::Model) -> R) -> R {
            with_state(|st| f(st.open.as_ref().unwrap(), &st.model)).unwrap()
        }

        fn find(&self, act: Act) -> (f32, f32) {
            self.see(|o, _| {
                let i = o.items.iter().find(|i| i.act == Some(act));
                let r = i.unwrap_or_else(|| panic!("não achei {act:?}")).rect;
                (r.x + r.w / 2.0, r.y + r.h / 2.0)
            })
        }

        fn tell(&self, msg: u32, (x, y): (f32, f32)) {
            mouse(
                self.panel,
                msg,
                LPARAM(((y as isize) << 16) | x as isize & 0xffff),
            );
        }

        /// Draws while the panel asks for it.
        fn wait(&mut self) {
            let mut quiet = Instant::now();
            let begin = quiet;
            while quiet.elapsed() < Duration::from_millis(80) {
                assert!(begin.elapsed() < Duration::from_secs(5), "não sossega");
                let mut msg = MSG::default();
                let c = Some(self.control);
                if unsafe { PeekMessageW(&mut msg, c, WM_PACE, WM_PACE, PM_REMOVE) }.as_bool() {
                    quiet = Instant::now();
                    unsafe { DispatchMessageW(&msg) };
                    self.frames.push(quiet.elapsed());
                } else {
                    std::thread::sleep(Duration::from_millis(1));
                }
            }
        }

        fn click(&mut self, act: Act) {
            let at = self.find(act);
            self.tell(WM_MOUSEMOVE, at);
            self.tell(WM_LBUTTONDOWN, at);
            self.tell(WM_LBUTTONUP, at);
            self.wait();
        }

        fn drag(&mut self, what: ui::Grip, to: (f32, f32)) {
            let from = self.find(Act::Grab(what, false));
            self.tell(WM_LBUTTONDOWN, from);
            for i in 1..=30 {
                let t = i as f32 / 30.0;
                let at = (from.0 + (to.0 - from.0) * t, from.1 + (to.1 - from.1) * t);
                self.tell(WM_MOUSEMOVE, at);
                if i % 3 == 0 {
                    self.wait();
                }
            }
            assert_eq!(self.see(|_, m| m.held), Some(what));
            self.tell(WM_LBUTTONUP, to);
            assert_eq!(self.see(|_, m| m.held), None);
            self.wait();
        }
    }

    #[test]
    #[ignore = "abre um painel de verdade, sem mostrar: precisa da placa de vídeo e de rodar só"]
    fn the_mouse_arranges_the_panel() {
        use shape::{Block, Key};
        use ui::Grip;
        let dir = std::env::temp_dir().join(format!("kraken-arranjo-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("kraken")).unwrap();
        unsafe { std::env::set_var("LOCALAPPDATA", &dir) };
        let mut h = Hand::new();
        h.click(Act::Open(Page::Edit));
        assert_eq!(h.see(|_, m| m.page), Page::Edit);

        let wifi = Act::Grab(Grip::Key(Key::Wifi), false);
        let wide = |h: &Hand| h.see(|_, m| m.shape.piece(Block::Links).unwrap().keys[0].wide);
        h.click(wifi);
        assert!(wide(&h), "um toque alarga");
        let to = h.find(Act::Grab(Grip::Key(Key::Awake), false));
        h.drag(Grip::Key(Key::Wifi), to);
        let place = |h: &Hand, k| h.see(|_, m| m.shape.place_of(k));
        assert_eq!(place(&h, Key::Wifi), Some(Block::Pc));
        let drawing = std::mem::take(&mut h.frames);

        h.click(Act::Grab(Grip::Key(Key::Rate), true));
        assert_eq!(place(&h, Key::Rate), None);
        h.click(Act::Grab(Grip::Key(Key::Rate), false));
        assert_eq!(place(&h, Key::Rate), Some(Block::Screen));
        h.click(Act::Resize(Block::Screen));
        // On a short screen it is out of sight: the wheel goes to it, and with it in the hand the
        // page goes back up by itself.
        wheel(-1200, 0.0);
        h.wait();
        let top = h.see(|o, _| (o.view.x + o.view.w / 2.0, o.view.y + 4.0));
        h.drag(Grip::Block(Block::Apps), top);
        assert_eq!(h.see(|_, m| m.slide), 0.0);
        assert_eq!(h.see(|_, m| m.shape.pieces[0].block), Block::Apps);
        h.click(Act::HideBlock(Block::Sound));
        h.click(Act::ShowBlock(Block::Sound));
        h.click(Act::HideBlock(Block::Bars));
        let mine = h.see(|_, m| m.shape.clone());
        h.click(Act::Back);
        assert_eq!(h.see(|_, m| m.page), Page::Main);
        assert!(h.see(|o, _| !o.items.iter().any(|i| i.act == Some(Act::Volume))));
        // The bars are hidden: the top bar opens the page of the sound, and the rest still blinks.
        with_state(|st| blink(st, Place::Volume));
        assert_eq!(h.see(|_, m| m.page), Page::Sound);
        with_state(|st| blink(st, Place::Battery));
        h.wait();
        assert_eq!(h.see(|o, m| (m.page, o.glow.is_none())), (Page::Main, true));
        // It was written by another thread.
        let mut kept = Shape::default();
        for _ in 0..100 {
            std::thread::sleep(Duration::from_millis(20));
            kept = Shape::load();
            if kept == mine {
                break;
            }
        }
        assert_eq!(kept, mine);

        h.click(Act::Open(Page::Edit));
        h.click(Act::EditReset);
        assert_eq!(
            h.see(|_, m| m.shape.clone()),
            mine,
            "a primeira vez só pergunta"
        );
        h.click(Act::EditReset);
        assert_eq!(h.see(|_, m| m.shape.clone()), Shape::default());

        // Closed with something in the hand, as with Esc: nothing stays in the air.
        let from = h.find(Act::Grab(Grip::Key(Key::Mic), false));
        h.tell(WM_LBUTTONDOWN, from);
        h.tell(WM_MOUSEMOVE, (from.0 - 200.0, from.1));
        assert!(h.see(|o, m| o.lift.is_some() && m.held.is_some()));
        hide();
        let open = with_state(|st| {
            let o = st.open.as_ref()?;
            Some(o.lift.is_some() || st.model.held.is_some())
        });
        assert_eq!(open.flatten(), Some(false));

        let mut times = drawing;
        times.sort();
        let all: Duration = times.iter().sum();
        println!(
            "{} quadros: {:?} em média, {:?} o pior",
            times.len(),
            all / times.len() as u32,
            times.last().unwrap()
        );
        let open = with_state(|st| st.open.take()).flatten();
        end(open.unwrap());
        STATE.with(|s| s.borrow_mut().take());
        Gpu::forget();
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Memory that only this program uses, in KB.
    fn memory() -> usize {
        use windows::Win32::System::ProcessStatus::{
            K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS_EX2,
        };
        use windows::Win32::System::Threading::GetCurrentProcess;
        let mut m = PROCESS_MEMORY_COUNTERS_EX2::default();
        m.cb = size_of_val(&m) as u32;
        unsafe {
            let _ = K32GetProcessMemoryInfo(GetCurrentProcess(), (&raw mut m).cast(), m.cb);
        }
        m.PrivateWorkingSetSize / 1024
    }

    #[test]
    #[ignore = "mede a memória: abre 100 painéis, sem mostrar, e tem de rodar só"]
    fn opening_many_times_keeps_the_memory() {
        for i in 1..=100 {
            let at = Instant::now();
            let h = Hand::new();
            let took = at.elapsed();
            h.see(|o, _| assert!(!o.items.is_empty()));
            let open = with_state(|st| st.open.take()).flatten();
            end(open.unwrap());
            let st = STATE.with(|s| s.borrow_mut().take());
            unsafe {
                let _ = DestroyWindow(st.unwrap().control);
            }
            // What counts is what stays after the card had time to let go.
            if matches!(i, 20 | 60 | 100) {
                let soon = memory();
                std::thread::sleep(Duration::from_secs(6));
                Gpu::rest();
                println!("{i}: {soon} KB, depois {} KB, abriu em {took:?}", memory());
            }
        }
    }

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
    fn the_blocks_have_glass_around_them() {
        for (u, h) in [(1.0, 1040), (1.25, 1393), (1.5, 600)] {
            let l = paint::Layout::new(u, (2000, h));
            let r = l.inside();
            assert!(r.x > l.panel.x && r.x + r.w < l.panel.x + l.panel.w);
            assert!(r.y > l.panel.y && r.y + r.h < l.panel.y + l.panel.h);
            assert_eq!(l.panel.w, (WIDTH * u).round());
        }
    }
}
