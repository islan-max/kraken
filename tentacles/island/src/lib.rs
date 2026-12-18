//! The island: a black pill in the middle of the top bar that shows what matters now. At rest it
//! is the clock and the weather; music, calls and notices take its place, and under the mouse it
//! opens into pages. It follows the mouse from screen to screen, and draws only when something
//! moves.

mod draw;
mod hardware;
mod media;
mod notes;
mod picture;
mod senses;
mod timer;
mod wave;
mod weather;
mod web;

use std::cell::RefCell;
use std::collections::HashMap;
use std::time::{Duration, Instant};

use draw::{Act, Canvas, Frame, HEIGHT, Hit, Shape, TOP, View, WIDTH};
use hardware::{Load, Meter};
use kraken_core::win::WideStr;
use kraken_core::{Tentacle, info, names};
use kraken_dock::ears::{self, Beat};
use kraken_dock::gpu::Gpu;
use kraken_dock::{actions, apps, monitors, settings};
use kraken_topbar::status::{self, Audio, Battery, Ear, Volume};
use media::{Media, Order, Player};
use notes::{Note, Notes};
use senses::{Copied, Devices, Privacy, Uses, Voices};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    CreateRectRgn, GetMonitorInfoW, HMONITOR, MONITOR_DEFAULTTONEAREST, MONITORINFO,
    MonitorFromPoint, SetWindowRgn,
};
use windows::Win32::System::DataExchange::{
    AddClipboardFormatListener, RemoveClipboardFormatListener,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Power::{
    HPOWERNOTIFY, POWERBROADCAST_SETTING, RegisterPowerSettingNotification,
    UnregisterPowerSettingNotification,
};
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, GetKeyState, HOT_KEY_MODIFIERS, RegisterHotKey, TME_LEAVE, TRACKMOUSEEVENT,
    TrackMouseEvent, UnregisterHotKey, VK_CAPITAL, VK_LBUTTON, VK_VOLUME_DOWN, VK_VOLUME_MUTE,
    VK_VOLUME_UP,
};
use windows::Win32::UI::Input::{
    GetRawInputData, HRAWINPUT, RAWINPUT, RAWINPUTDEVICE, RAWINPUTHEADER, RID_INPUT,
    RIDEV_INPUTSINK, RIDEV_REMOVE, RIM_TYPEKEYBOARD, RegisterRawInputDevices,
};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::GUID;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
const CLASS: &str = "KrakenIsland";

/// The name Windows gives to "the brightness of the screen changed".
const SCREEN_BRIGHTNESS: GUID = GUID::from_u128(0xaded5e82_b909_4619_9949_f5d71dac0bcb);

// The top bar's `status` uses the first ones.
const WM_MEDIA: u32 = WM_APP + 20;
const WM_WEATHER: u32 = WM_APP + 21;
const WM_ALERT: u32 = WM_APP + 22;
const WM_USES: u32 = WM_APP + 23;

const TIMER_FRAME: usize = 1;
const TIMER_MINUTE: usize = 3;
const TIMER_WEATHER: usize = 4;
const TIMER_HOVER: usize = 5;
const TIMER_LEAVE: usize = 6;
const TIMER_ALERT: usize = 7;
const TIMER_COPIED: usize = 8;
const TIMER_LOAD: usize = 9;
const TIMER_PAUSED: usize = 10;

/// While something grows or fades, and while only the bars of the sound move.
const FRAME_MS: u32 = 10;
const LIVE_MS: u32 = 50;
/// The mouse has to stay this long: passing by does not open it.
const HOVER_MS: u32 = 160;
/// The same notice is not announced again before this long (ten minutes).
const NOTICE_AGAIN_MS: u64 = 600_000;
const LEAVE_MS: u32 = 240;
/// Programs copy in several steps.
const COPIED_MS: u32 = 70;
const WEATHER_MS: u32 = 30 * 60_000;
const WEATHER_AGAIN_MS: u32 = 5 * 60_000;
/// A paused music stays a little, in case it goes on.
const PAUSED_MS: u32 = 8_000;
const WHEEL_STEP: f32 = 0.02;

/// The spring that moves the shape: how hard it pulls and how fast it calms down.
const PULL: f32 = 300.0;
const CALM: f32 = 28.0;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Page {
    Music,
    Calendar,
    Weather,
    Hardware,
}

impl Page {
    pub const ALL: [Page; 4] = [Page::Music, Page::Calendar, Page::Weather, Page::Hardware];

    fn step(self, by: isize) -> Page {
        let at = Page::ALL.iter().position(|p| *p == self).unwrap_or(0) as isize;
        Page::ALL[(at + by).clamp(0, Page::ALL.len() as isize - 1) as usize]
    }
}

/// Something that just happened; shown for a moment.
#[derive(Clone, PartialEq, Debug)]
pub enum Alert {
    Volume {
        level: f32,
        muted: bool,
    },
    Brightness(f32),
    Copied(Copied),
    /// The file name of a picture that was saved.
    Saved(String),
    Caps(bool),
    /// The microphone, turned on or off here.
    Mic(bool),
    Device {
        name: String,
        on: bool,
        battery: Option<u8>,
    },
    Power {
        plugged: bool,
        percent: u8,
    },
    Low(u8),
    /// One of the small notices of the bar lit up (or went out).
    Notice {
        kind: kraken_topbar::alerts::Kind,
        on: bool,
    },
    /// A notification of some app.
    Message(Note),
}

impl Alert {
    fn lasts(&self) -> u32 {
        match self {
            Alert::Volume { .. } | Alert::Brightness(_) => 1500,
            Alert::Caps(_) | Alert::Mic(_) => 1400,
            Alert::Notice { .. } => 3500,
            Alert::Copied(Copied::Link(_) | Copied::Picture(_)) => 3200,
            Alert::Copied(_) => 1900,
            Alert::Device { .. } | Alert::Saved(_) => 4000,
            Alert::Power { plugged: true, .. } => 3500,
            Alert::Power { .. } => 2500,
            Alert::Message(_) => 5000,
            Alert::Low(_) => 8000,
        }
    }

    /// Also shown over games and videos in full screen.
    fn urgent(&self) -> bool {
        matches!(self, Alert::Low(_))
    }
}

#[derive(Clone, PartialEq, Debug)]
pub enum Scene {
    Idle,
    Music,
    Call,
    /// The stopwatch or the countdown; `true` when it is the big card.
    Timer(bool),
    Alert(Alert),
    Open(Page),
}

/// The small circle beside the island: what goes on while it shows something else.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Bubble {
    Cover,
    Recording,
    Camera,
}

/// What matters the most now, and what goes to the bubble.
fn choose(
    open: Option<Page>,
    alert: Option<&Alert>,
    uses: &Uses,
    music: bool,
    inside: bool,
    timer: Option<bool>,
) -> (Scene, Option<Bubble>) {
    let scene = match (open, alert) {
        // Under the mouse the page stays; only pinned, it lets the notice through and comes back.
        (Some(p), None) => Scene::Open(p),
        (Some(p), _) if inside => Scene::Open(p),
        (_, Some(a)) => Scene::Alert(a.clone()),
        _ if uses.mic.is_some() => Scene::Call,
        _ if timer.is_some() => Scene::Timer(timer == Some(true)),
        _ if music => Scene::Music,
        _ => Scene::Idle,
    };
    let busy = matches!(scene, Scene::Alert(_) | Scene::Call | Scene::Timer(_));
    let bubble = if uses.screen.is_some() {
        Some(Bubble::Recording)
    } else if uses.camera.is_some() {
        Some(Bubble::Camera)
    } else {
        (music && busy).then_some(Bubble::Cover)
    };
    (scene, bubble)
}

struct State {
    hwnd: HWND,
    monitor: HMONITOR,
    /// Where that screen is and its scale, and the bar that was there: if any of them changes,
    /// the island takes its place again.
    place: (RECT, u32, u32),
    /// Top left corner of the window on the screen.
    at: (i32, i32),
    scale: f32,
    canvas: Option<Canvas>,
    visible: bool,
    /// It has to come back over the bar.
    raise: bool,

    // How it looks now and where it is going.
    shape: Shape,
    speed: Shape,
    scene: Scene,
    old: Scene,
    fade: f32,
    bubble: Option<Bubble>,
    bubble_shown: f32,
    lifted: f32,
    region: Option<Shape>,
    frame: Instant,
    ticking: Option<u32>,
    /// The name of the sound device, and when it was read.
    device: String,
    device_at: Option<Instant>,
    /// The stopwatch or countdown, as it was when the island decided what to show.
    timer: Option<timer::Timer>,
    /// Since when the call goes on.
    call_since: Option<Instant>,
    started: Instant,

    // What is going on.
    time: String,
    media: Option<Media>,
    app: String,
    music: bool,
    weather: Option<weather::Weather>,
    alert: Option<Alert>,
    /// The picture that was just saved.
    saved: Option<std::path::PathBuf>,
    uses: Uses,
    voices: Option<Voices>,
    /// The microphone was turned off here, and goes back on when the call ends.
    hushed: bool,
    load: Load,
    meter: Option<Meter>,
    volume: Option<Volume>,
    battery: Option<Battery>,
    brightness: Option<u32>,
    plugged_at: Instant,
    caps: bool,
    /// The small notices at the last look, and when each one was last announced: the same one
    /// coming and going is told once in a while, not every time.
    notices: Option<kraken_topbar::alerts::Set>,
    /// The forecast said rain at the last look.
    rain: bool,
    announced: [u64; kraken_topbar::alerts::ALL.len()],
    accent: [u8; 3],

    // The mouse.
    open: Option<Page>,
    last_page: Page,
    pinned: bool,
    inside: bool,
    hover: Option<Act>,
    lit: HashMap<Act, f32>,
    hits: Vec<Hit>,

    player: Player,
    audio: Option<Audio>,
    brightness_hook: Option<HPOWERNOTIFY>,
    /// Notifications of other apps, waiting for their turn.
    waiting: Vec<Note>,
    _notes: Notes,
    _devices: Devices,
    _privacy: Option<Privacy>,
}

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

fn with_state<R>(f: impl FnOnce(&mut State) -> R) -> Option<R> {
    STATE.with(|s| s.try_borrow_mut().ok()?.as_mut().map(f))
}

/// From any thread.
fn post(hwnd: isize, msg: u32, w: usize) {
    unsafe {
        let _ = PostMessageW(Some(HWND(hwnd as *mut _)), msg, WPARAM(w), LPARAM(0));
    }
}

pub struct Island;

const KEYS: [(i32, u16); 3] = [
    (1, VK_VOLUME_UP.0),
    (2, VK_VOLUME_DOWN.0),
    (3, VK_VOLUME_MUTE.0),
];

impl Tentacle for Island {
    fn name(&self) -> &'static str {
        "ilha"
    }

    fn enable(&mut self) -> windows::core::Result<()> {
        let hwnd = make_window()?;
        unsafe {
            // Taking the volume keys is what keeps the Windows indicator away.
            for (id, key) in KEYS {
                if let Err(e) = RegisterHotKey(Some(hwnd), id, HOT_KEY_MODIFIERS(0), key as u32) {
                    info!("ilha: a tecla de volume {id} é de outro programa ({e})");
                }
            }
            if let Err(e) = AddClipboardFormatListener(hwnd) {
                info!("ilha: sem aviso de copiado ({e})");
            }
            let _ = keyboard(hwnd, true);
        }
        status::listen(Ear::Island, hwnd);
        let audio = Audio::new().ok();
        let now = Instant::now();
        let rest = draw::shape(&Scene::Idle);
        let state = State {
            hwnd,
            monitor: HMONITOR::default(),
            place: Default::default(),
            at: (0, 0),
            scale: 1.0,
            canvas: None,
            visible: false,
            raise: true,
            shape: rest,
            speed: Shape {
                w: 0.0,
                h: 0.0,
                r: 0.0,
            },
            scene: Scene::Idle,
            old: Scene::Idle,
            fade: 1.0,
            bubble: None,
            bubble_shown: 0.0,
            lifted: 0.0,
            region: None,
            frame: now,
            ticking: None,
            device: String::new(),
            device_at: None,
            timer: None,
            call_since: None,
            started: now,
            time: status::clock().1,
            media: None,
            app: String::new(),
            music: false,
            weather: None,
            alert: None,
            saved: None,
            uses: senses::uses(),
            voices: None,
            hushed: false,
            load: Load::default(),
            meter: None,
            volume: audio.as_ref().and_then(Audio::read),
            battery: status::battery(),
            brightness: None,
            plugged_at: now,
            caps: caps_on(),
            notices: None,
            rain: false,
            announced: [0; kraken_topbar::alerts::ALL.len()],
            accent: accent(),
            open: None,
            last_page: Page::Calendar,
            pinned: false,
            inside: false,
            hover: None,
            lit: HashMap::new(),
            hits: Vec::new(),
            player: Player::new(hwnd),
            audio,
            brightness_hook: unsafe {
                RegisterPowerSettingNotification(
                    hwnd.into(),
                    &SCREEN_BRIGHTNESS,
                    DEVICE_NOTIFY_WINDOW_HANDLE,
                )
            }
            .ok(),
            waiting: Vec::new(),
            _notes: Notes::new(hwnd),
            _devices: Devices::new(hwnd),
            _privacy: Privacy::new(hwnd),
        };
        STATE.with(|s| *s.borrow_mut() = Some(state));
        unsafe {
            SetTimer(Some(hwnd), TIMER_MINUTE, status::clock().2, None);
            SetTimer(Some(hwnd), TIMER_WEATHER, WEATHER_MS, None);
        }
        weather::ask(hwnd);
        watch();
        ears::listen(on_beat);
        info!("ilha ligada");
        Ok(())
    }

    fn disable(&mut self) {
        ears::forget(on_beat);
        wave::listen(false);
        status::listen(Ear::Island, HWND::default());
        kraken_topbar::clock_elsewhere(None);
        let Some(mut st) = STATE.with(|s| s.borrow_mut().take()) else {
            return;
        };
        give_mic_back(&mut st);
        let hwnd = st.hwnd;
        unsafe {
            for (id, _) in KEYS {
                let _ = UnregisterHotKey(Some(hwnd), id);
            }
            let _ = RemoveClipboardFormatListener(hwnd);
            let _ = keyboard(hwnd, false);
            if let Some(h) = st.brightness_hook {
                let _ = UnregisterPowerSettingNotification(h);
            }
            drop(st);
            let _ = DestroyWindow(hwnd);
        }
        info!("ilha desligada");
    }
}

/// Gives the balloons of Windows back (after a crash or a kill).
pub fn restore_notifications() {
    notes::restore();
}

/// Tells a running island alone (see the example) to close.
pub fn ask_running_to_quit() {
    unsafe {
        if let Ok(h) = FindWindowW(WideStr::new(CLASS).pcwstr(), None) {
            let _ = PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0));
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
        let hwnd = CreateWindowExW(
            WS_EX_NOREDIRECTIONBITMAP | WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE,
            class.pcwstr(),
            WideStr::new("kraken ilha").pcwstr(),
            WS_POPUP,
            0,
            0,
            1,
            1,
            None,
            None,
            Some(instance.into()),
            None,
        )?;
        let _ = ChangeWindowMessageFilterEx(hwnd, WM_CLOSE, MSGFLT_ALLOW, None);
        Ok(hwnd)
    }
}

/// Hears the keyboard from the background, only to know when Caps Lock is pressed.
unsafe fn keyboard(hwnd: HWND, on: bool) -> windows::core::Result<()> {
    let device = RAWINPUTDEVICE {
        usUsagePage: 1,
        usUsage: 6,
        dwFlags: if on { RIDEV_INPUTSINK } else { RIDEV_REMOVE },
        hwndTarget: if on { hwnd } else { HWND::default() },
    };
    unsafe { RegisterRawInputDevices(&[device], size_of::<RAWINPUTDEVICE>() as u32) }
}

fn caps_on() -> bool {
    unsafe { GetKeyState(VK_CAPITAL.0 as i32) & 1 != 0 }
}

fn accent() -> [u8; 3] {
    let config = kraken_core::config::Config::load();
    let theme = kraken_dock::theme_for(&config);
    kraken_dock::duo::readable(theme.accent, false)
}

fn monitor_info(m: HMONITOR) -> RECT {
    let mut mi = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    let _ = unsafe { GetMonitorInfoW(m, &mut mi) };
    mi.rcMonitor
}

fn cursor() -> POINT {
    let mut p = POINT::default();
    let _ = unsafe { GetCursorPos(&mut p) };
    p
}

fn on_beat(beat: Beat) -> bool {
    if beat.slow {
        watch();
    }
    false
}

/// Goes to the screen where the mouse is, and hides under games.
fn watch() {
    let Some((hwnd, old, place, visible, urgent, raise, open)) = with_state(|st| {
        let urgent = st.alert.as_ref().is_some_and(Alert::urgent);
        (
            st.hwnd,
            st.monitor,
            st.place,
            st.visible,
            urgent,
            std::mem::take(&mut st.raise),
            st.open.is_some(),
        )
    }) else {
        return;
    };
    let here = unsafe { MonitorFromPoint(cursor(), MONITOR_DEFAULTTONEAREST) };
    let rect = monitor_info(here);
    let (mut x, mut y) = (96, 96);
    let _ = unsafe { GetDpiForMonitor(here, MDT_EFFECTIVE_DPI, &mut x, &mut y) };
    let now = (rect, x, kraken_topbar::times_built());
    let moved = here != old || now != place;
    // Between one screen and the other there may be none.
    if moved && rect.right > rect.left {
        let scale = kraken_dock::monitors::top_scale(here);
        let (w, h) = ((WIDTH * scale).round(), (HEIGHT * scale).round());
        let at = (
            rect.left + ((rect.right - rect.left) as f32 / 2.0 - w / 2.0).round() as i32,
            rect.top,
        );
        with_state(|st| {
            (st.monitor, st.at, st.scale) = (here, at, scale);
            st.place = now;
            st.canvas = None;
            st.region = None;
            st.open = None;
            (st.inside, st.pinned) = (false, false);
        });
        unsafe {
            let flags = SWP_NOACTIVATE;
            let _ = SetWindowPos(
                hwnd,
                Some(HWND_TOPMOST),
                at.0,
                at.1,
                w as i32,
                h as i32,
                flags,
            );
        }
    } else if raise {
        unsafe {
            let flags = SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE;
            let _ = SetWindowPos(hwnd, Some(HWND_TOPMOST), 0, 0, 0, 0, flags);
        }
    }
    let show = urgent || !kraken_dock::fullscreen(here, &rect);
    if show != visible {
        with_state(|st| st.visible = show);
        unsafe {
            let _ = ShowWindow(hwnd, if show { SW_SHOWNOACTIVATE } else { SW_HIDE });
        }
    }
    if show != visible || moved {
        refresh();
        with_state(paint);
    }
    // A click anywhere else lets go of an island that was pinned open.
    if open {
        let outside = with_state(|st| st.pinned && !st.inside) == Some(true);
        let pressed = unsafe { GetAsyncKeyState(VK_LBUTTON.0 as i32) } as u16 & 0x8001 != 0;
        if outside && pressed {
            close();
        }
    }
}

/// Decides again what to show, and starts moving if it is something else.
fn refresh() {
    ears::wake();
    let told = with_state(|st| {
        st.timer = timer::now();
        let (scene, bubble) = choose(
            st.open,
            st.alert.as_ref(),
            &st.uses,
            st.music,
            st.inside,
            st.timer.as_ref().map(|t| t.expanded),
        );
        if scene != st.scene {
            let same_kind = match (&scene, &st.scene) {
                (Scene::Alert(a), Scene::Alert(b)) => {
                    std::mem::discriminant(a) == std::mem::discriminant(b)
                }
                _ => false,
            };
            let old = std::mem::replace(&mut st.scene, scene);
            // The same notice with another number only changes the number.
            if !same_kind {
                st.old = old;
                st.fade = 0.0;
                st.hover = None;
                st.lit.clear();
            }
        }
        let call = st.scene == Scene::Call;
        if call != st.call_since.is_some() {
            st.call_since = call.then(Instant::now);
        }
        if bubble.is_some() {
            st.bubble = bubble;
        }
        let shown = match st.scene {
            Scene::Open(p) => Some(p),
            _ => None,
        };
        // Only read while somebody is looking.
        if shown == Some(Page::Hardware) {
            if st.meter.is_none() {
                st.meter = Some(Meter::new());
                unsafe { SetTimer(Some(st.hwnd), TIMER_LOAD, 250, None) };
            }
        } else if st.meter.take().is_some() {
            let _ = unsafe { KillTimer(Some(st.hwnd), TIMER_LOAD) };
        }
        let call = st.scene == Scene::Call;
        if call && st.voices.is_none() {
            st.voices = Voices::new().ok();
        } else if !call && st.uses.mic.is_none() {
            st.voices = None;
        }
        if shown == Some(Page::Music) && st.device_at.is_none_or(|t| t.elapsed().as_secs() > 5) {
            st.device = status::output_name().unwrap_or_default();
            st.device_at = Some(Instant::now());
        }
        let dancing = st.scene == Scene::Music || shown == Some(Page::Music);
        let playing = st.media.as_ref().is_some_and(|m| m.playing);
        wave::listen(dancing && playing && st.visible);
        wake(st);
        // The bar gives the corner back to the clock when the island is busy.
        (st.visible && st.scene == Scene::Idle).then_some(st.monitor)
    });
    if let Some(idle_on) = told {
        kraken_topbar::clock_elsewhere(idle_on);
    }
}

/// Starts the frames.
fn wake(st: &mut State) {
    if st.ticking != Some(FRAME_MS) {
        if st.ticking.is_none() {
            st.frame = Instant::now();
        }
        st.ticking = Some(FRAME_MS);
        unsafe { SetTimer(Some(st.hwnd), TIMER_FRAME, FRAME_MS, None) };
    }
}

/// One step of everything that moves; slows down or stops when there is nothing left.
fn tick(st: &mut State) {
    let dt = st.frame.elapsed().as_secs_f32().min(0.05) * settings::speed().min(20.0);
    st.frame = Instant::now();
    let goal = draw::shape(&st.scene);
    let mut moving = false;
    // In small steps, or a slow frame would make the spring jump.
    let steps = (dt / 0.004).ceil().max(1.0);
    let step = dt / steps;
    for (now, speed, goal) in [
        (&mut st.shape.w, &mut st.speed.w, goal.w),
        (&mut st.shape.h, &mut st.speed.h, goal.h),
        (&mut st.shape.r, &mut st.speed.r, goal.r),
    ] {
        for _ in 0..steps as u32 {
            *speed += ((goal - *now) * PULL - *speed * CALM) * step;
            *now += *speed * step;
        }
        if (goal - *now).abs() < 0.15 && speed.abs() < 2.0 {
            (*now, *speed) = (goal, 0.0);
        } else {
            moving = true;
        }
    }
    let mut walk = |now: &mut f32, goal: f32, secs: f32| {
        if *now != goal {
            *now += (goal - *now).clamp(-dt / secs, dt / secs);
            moving = true;
        }
    };
    walk(&mut st.fade, 1.0, 0.22);
    let (_, bubble) = choose(
        st.open,
        st.alert.as_ref(),
        &st.uses,
        st.music,
        st.inside,
        st.timer.as_ref().map(|t| t.expanded),
    );
    walk(&mut st.bubble_shown, bubble.is_some() as u8 as f32, 0.2);
    let out = matches!(
        st.scene,
        Scene::Open(_) | Scene::Alert(_) | Scene::Timer(true)
    );
    walk(&mut st.lifted, out as u8 as f32, 0.2);
    for h in &st.hits {
        let now = st.lit.entry(h.act).or_insert(0.0);
        walk(now, (st.hover == Some(h.act)) as u8 as f32, 0.12);
    }

    let playing = st.media.as_ref().is_some_and(|m| m.playing);
    let live = st.visible
        && match st.scene {
            Scene::Music | Scene::Open(Page::Music) => playing,
            Scene::Call => true,
            Scene::Alert(Alert::Power { plugged: true, .. }) => true,
            Scene::Timer(_) => st.timer.as_ref().is_some_and(|t| t.running()),
            _ => st.bubble_shown > 0.0 && st.bubble == Some(Bubble::Recording),
        };
    paint(st);
    let next = if moving {
        Some(FRAME_MS)
    } else {
        live.then_some(LIVE_MS)
    };
    if next != st.ticking {
        st.ticking = next;
        unsafe {
            match next {
                Some(ms) => {
                    SetTimer(Some(st.hwnd), TIMER_FRAME, ms, None);
                }
                None => {
                    let _ = KillTimer(Some(st.hwnd), TIMER_FRAME);
                }
            }
        }
    }
    if !moving {
        fit(st, goal);
    }
}

/// Only the island itself takes the mouse: the rest of the window lets the clicks through.
fn fit(st: &mut State, s: Shape) {
    if st.region == Some(s) && st.bubble_shown == 0.0 {
        return;
    }
    // Half of what is being shown now may be wider than where it is going.
    let w = s.w.max(st.shape.w);
    let h = s.h.max(st.shape.h);
    let room: f32 = if st.lifted > 0.0 { 14.0 } else { 0.0 };
    let beside = if st.bubble_shown > 0.0 || st.bubble.is_some() {
        draw::BESIDE + draw::REST + 1.0
    } else {
        0.0
    };
    let side = room.max(beside);
    let px = |v: f32| (v * st.scale).round() as i32;
    unsafe {
        let rgn = CreateRectRgn(
            px((WIDTH - w) / 2.0 - side - 1.0),
            0,
            px((WIDTH + w) / 2.0 + side + 1.0),
            px(TOP + h + room + 3.0),
        );
        SetWindowRgn(st.hwnd, Some(rgn), false);
    }
    st.region = Some(s);
    if st.bubble_shown == 0.0 {
        st.bubble = None;
    }
}

fn paint(st: &mut State) {
    show(st);
}

/// Draws the island.
fn show(st: &mut State) {
    if !st.visible {
        return;
    }
    let goal = draw::shape(&st.scene);
    if st.region.is_none_or(|r| r.w < goal.w || r.h < goal.h) || st.bubble_shown > 0.0 {
        fit(st, goal);
    }
    if st.canvas.is_none() {
        match Gpu::shared().and_then(|g| Canvas::new(&g, Some(st.hwnd), st.scale)) {
            Ok(c) => st.canvas = Some(c),
            Err(e) => {
                info!("ilha: não deu para desenhar ({e})");
                Gpu::forget();
                return;
            }
        }
    }
    let t = unsafe { GetLocalTime() };
    let voices = st.voices.as_ref().filter(|_| st.scene == Scene::Call);
    let secs = st.started.elapsed().as_secs_f32();
    let view = View {
        time: &st.time,
        date: (
            t.wDayOfWeek as u32,
            t.wDay as u32,
            t.wMonth as u32,
            t.wYear as i32,
        ),
        weather: st.weather.as_ref(),
        media: st.media.as_ref(),
        app: &st.app,
        bars: wave::levels(),
        load: st.load,
        voices: voices.map_or((0.0, 0.0), Voices::levels),
        muted: voices.is_some_and(Voices::muted),
        accent: st.accent,
        pulse: 0.5 + 0.5 * (secs * 3.2).sin(),
        device: &st.device,
        call: st
            .call_since
            .map(|t| (st.uses.mic.as_deref().unwrap_or(""), t.elapsed().as_secs())),
        timer: st.timer.as_ref(),
        secs,
        lit: &st.lit,
    };
    // The one that leaves goes away first, so that the two are never read together.
    let leaving = (1.0 - st.fade * 2.2).max(0.0);
    let coming = ((st.fade - 0.3) / 0.7).clamp(0.0, 1.0);
    let frame = Frame {
        shape: st.shape,
        scenes: [(&st.old, leaving), (&st.scene, coming)],
        bubble: st
            .bubble
            .filter(|_| st.bubble_shown > 0.0)
            .map(|b| (b, 1.0 - (1.0 - st.bubble_shown).powi(3))),
        lifted: st.lifted,
        opacity: 1.0,
    };
    let Some(c) = st.canvas.as_mut() else { return };
    let drawn = c.draw(&frame, &view).map(Some);
    match drawn {
        Ok(hits) => st.hits = hits.unwrap_or(std::mem::take(&mut st.hits)),
        Err(e) => {
            info!("ilha: placa de vídeo reiniciada ({e})");
            st.canvas = None;
            Gpu::forget();
        }
    }
}

fn show_alert(a: Alert) {
    let ms = a.lasts();
    let hwnd = with_state(|st| {
        st.alert = Some(a);
        st.raise = true;
        st.hwnd
    });
    if let Some(h) = hwnd {
        unsafe { SetTimer(Some(h), TIMER_ALERT, ms, None) };
    }
    watch();
    refresh();
}

/// The ones of the same app become one; those of other apps wait for their turn.
fn show_note(mut n: Note) {
    let now = with_state(|st| {
        if st.uses.screen.is_some() {
            n.conceal();
        }
        match &mut st.alert {
            Some(Alert::Message(old)) if old.id == n.id => {
                old.join(n);
                Some(old.clone())
            }
            Some(Alert::Message(_)) => {
                match st.waiting.iter_mut().find(|w| w.id == n.id) {
                    Some(w) => w.join(n),
                    None => st.waiting.push(n),
                }
                None
            }
            _ => Some(n),
        }
    });
    if let Some(Some(n)) = now {
        show_alert(Alert::Message(n));
    }
}

/// The notice leaves; the next one that waits takes its place.
fn end_alert() {
    let next = with_state(|st| {
        st.alert = None;
        (!st.waiting.is_empty()).then(|| st.waiting.remove(0))
    });
    match next {
        Some(Some(n)) => show_alert(Alert::Message(n)),
        _ => refresh(),
    }
}

fn close() {
    with_state(|st| {
        st.open = None;
        st.pinned = false;
    });
    refresh();
}

fn open(page: Page) {
    with_state(|st| {
        st.open = Some(page);
        st.last_page = page;
        st.raise = true;
    });
    refresh();
}

/// The page that makes sense to open now.
fn first_page() -> Page {
    with_state(|st| match st.media {
        Some(_) if st.music => Page::Music,
        _ if st.last_page == Page::Music => Page::Calendar,
        _ => st.last_page,
    })
    .unwrap_or(Page::Calendar)
}

fn act_at(st: &State, lp: LPARAM) -> Option<Act> {
    let (x, y) = (
        low(lp.0) as f32 / st.scale,
        low(lp.0 >> 16) as f32 / st.scale,
    );
    let on = |h: &&Hit| x >= h.at.left && x < h.at.right && y >= h.at.top && y < h.at.bottom;
    st.hits.iter().find(on).map(|h| h.act)
}

fn low(v: isize) -> i32 {
    (v & 0xFFFF) as i16 as i32
}

fn click(lp: LPARAM) {
    let Some((act, scene)) = with_state(|st| (act_at(st, lp), st.scene.clone())) else {
        return;
    };
    match act {
        Some(Act::Toggle) => order(Order::Toggle),
        Some(Act::Next) => order(Order::Next),
        Some(Act::Previous) => order(Order::Previous),
        Some(Act::Shuffle) => order(Order::Shuffle),
        Some(Act::Repeat) => order(Order::Repeat),
        Some(Act::TimerToggle) => timer_do(timer::toggle),
        Some(Act::TimerLap) => timer_do(timer::lap),
        Some(Act::TimerEnd) => timer_do(timer::end),
        Some(Act::Output) => {
            actions::ask_explorer("ms-settings:sound");
            close();
        }
        Some(Act::Seek) => {
            let to = with_state(|st| {
                let bar = st.hits.iter().find(|h| h.act == Act::Seek)?.at;
                let x = low(lp.0) as f32 / st.scale;
                let part = ((x - bar.left) / (bar.right - bar.left)).clamp(0.0, 1.0);
                Some(part as f64 * st.media.as_ref()?.length)
            });
            if let Some(Some(s)) = to {
                order(Order::Seek(s));
            }
        }
        Some(Act::OpenApp) => open_player(),
        Some(Act::Page(i)) => {
            with_state(|st| st.pinned = true);
            open(Page::ALL[i.min(Page::ALL.len() - 1)]);
        }
        Some(Act::Mute) => {
            let muted = with_state(|st| st.voices.as_ref().map(Voices::toggle_mute));
            if let Some(Some(m)) = muted {
                with_state(|st| st.hushed = m);
                show_alert(Alert::Mic(!m));
            }
        }
        Some(Act::Alert) => alert_button(),
        None => match scene {
            Scene::Alert(_) => end_alert(),
            Scene::Timer(big) => timer_do(|| timer::expand(!big)),
            // The first click holds it open, the next one lets go.
            Scene::Open(_) => {
                if with_state(|st| std::mem::replace(&mut st.pinned, true)) == Some(true) {
                    close();
                }
            }
            _ => {
                with_state(|st| st.pinned = true);
                open(first_page());
            }
        },
    }
}

/// Nobody would guess later why the microphone is off everywhere.
fn give_mic_back(st: &mut State) {
    if std::mem::take(&mut st.hushed)
        && let Some(v) = st.voices.take().or_else(|| Voices::new().ok())
        && v.muted()
    {
        v.toggle_mute();
    }
}

/// Changes the stopwatch and shows it.
fn timer_do(f: impl FnOnce()) {
    f();
    refresh();
}

fn order(o: Order) {
    with_state(|st| st.player.order(o));
}

fn alert_button() {
    let alert = with_state(|st| (st.alert.clone(), st.hwnd, st.saved.clone()));
    let Some((Some(alert), hwnd, saved)) = alert else {
        return;
    };
    match alert {
        // Through explorer, so that the browser never inherits the powers of kraken.
        Alert::Copied(Copied::Link(l)) if !l.contains('"') => {
            actions::ask_explorer(&format!("\"{l}\""));
        }
        Alert::Copied(Copied::Picture(_)) => {
            if let Some(path) = senses::save_picture(hwnd) {
                let name = path.file_name().map(|n| n.to_string_lossy().into_owned());
                with_state(|st| st.saved = Some(path));
                show_alert(Alert::Saved(name.unwrap_or_default()));
                return;
            }
            info!("ilha: não deu para salvar a imagem copiada");
        }
        Alert::Saved(_) => {
            if let Some(p) = saved {
                actions::ask_explorer(&format!("/select,\"{}\"", p.display()));
            }
        }
        Alert::Message(n) => open_app(&n.id),
        _ => {}
    }
    end_alert();
}

/// The open program that the media controls call `id`: "Spotify.exe", "Chrome" or the long name
/// of a Store app.
fn player_window(id: &str) -> Option<apps::AppGroup> {
    let id = id.to_lowercase();
    let all = monitors::list()
        .into_iter()
        .flat_map(|m| apps::groups_on(m.handle));
    let stem = |exe: &str| {
        let file = exe.rsplit('\\').next().unwrap_or(exe).to_lowercase();
        file.trim_end_matches(".exe").to_string()
    };
    all.into_iter().find(|g| {
        let s = stem(&g.exe);
        !s.is_empty() && id.contains(&s)
    })
}

fn open_player() {
    let Some(Some(id)) = with_state(|st| st.media.as_ref().map(|m| m.app.clone())) else {
        return;
    };
    open_app(&id);
    close();
}

/// By the id that Windows knows the app by.
fn open_app(id: &str) {
    match player_window(id).and_then(|g| g.windows.first().copied()) {
        Some(w) => actions::focus(w),
        // Hidden next to the clock, like Spotify: opening it again shows it.
        None if !id.contains('"') => actions::ask_explorer(&format!(r"shell:AppsFolder\{id}")),
        None => {}
    }
}

fn new_media() {
    let now = media::now();
    let (hwnd, known) = match with_state(|st| {
        let known = st.media.as_ref().map(|m| m.app.clone());
        (st.hwnd, known)
    }) {
        Some(v) => v,
        None => return,
    };
    let app = now.as_ref().map(|m| m.app.clone());
    let name = (app != known).then(|| {
        let id = app.unwrap_or_default();
        player_window(&id).map_or_else(
            || {
                let short = id.rsplit(['!', '\\']).next().unwrap_or(&id);
                short.trim_end_matches(".exe").to_string()
            },
            |g| names::of(&g.exe),
        )
    });
    let playing = now.as_ref().is_some_and(|m| m.playing);
    let there = now.is_some();
    with_state(|st| {
        st.media = now;
        if let Some(n) = name {
            st.app = n;
        }
        if playing {
            st.music = true;
        } else if !there {
            st.music = false;
        }
    });
    unsafe {
        if playing {
            let _ = KillTimer(Some(hwnd), TIMER_PAUSED);
        } else {
            SetTimer(Some(hwnd), TIMER_PAUSED, PAUSED_MS, None);
        }
    }
    refresh();
}

fn power_changed() {
    let now = status::battery();
    let old = with_state(|st| {
        let old = std::mem::replace(&mut st.battery, now);
        if old.map(|b| b.plugged) != now.map(|b| b.plugged) {
            st.plugged_at = Instant::now();
        }
        old
    });
    let (Some(Some(old)), Some(now)) = (old, now) else {
        return;
    };
    if let Some(a) = power_alert(old, now) {
        show_alert(a);
    }
}

fn power_alert(old: Battery, now: Battery) -> Option<Alert> {
    if old.plugged != now.plugged {
        return Some(Alert::Power {
            plugged: now.plugged,
            percent: now.percent,
        });
    }
    let crossed = |at: u8| old.percent > at && now.percent <= at;
    (!now.plugged && (crossed(20) || crossed(10))).then_some(Alert::Low(now.percent))
}

fn brightness_changed(now: u32) {
    let news = with_state(|st| {
        let old = st.brightness.replace(now);
        // The first one is only how it is; and Windows dims by itself when the charger leaves.
        old.is_some_and(|o| o != now) && st.plugged_at.elapsed() > Duration::from_secs(3)
    });
    if news == Some(true) {
        show_alert(Alert::Brightness(now.min(100) as f32 / 100.0));
    }
}

unsafe fn raw_key(lp: LPARAM) -> Option<u16> {
    let mut raw = RAWINPUT::default();
    let mut size = size_of::<RAWINPUT>() as u32;
    unsafe {
        let got = GetRawInputData(
            HRAWINPUT(lp.0 as *mut _),
            RID_INPUT,
            Some(&mut raw as *mut _ as *mut _),
            &mut size,
            size_of::<RAWINPUTHEADER>() as u32,
        );
        let key = raw.data.keyboard;
        // Bit 0: the key came up.
        (got != u32::MAX && raw.header.dwType == RIM_TYPEKEYBOARD.0 && key.Flags & 1 != 0)
            .then_some(key.VKey)
    }
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
        WM_MOUSEMOVE => {
            let mut t = TRACKMOUSEEVENT {
                cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: hwnd,
                dwHoverTime: 0,
            };
            let _ = unsafe { TrackMouseEvent(&mut t) };
            let came = with_state(|st| {
                let act = act_at(st, lp);
                if act != st.hover {
                    st.hover = act;
                    wake(st);
                }
                !std::mem::replace(&mut st.inside, true)
            });
            unsafe {
                let _ = KillTimer(Some(hwnd), TIMER_LEAVE);
                if came == Some(true) {
                    SetTimer(Some(hwnd), TIMER_HOVER, HOVER_MS, None);
                }
            }
            return LRESULT(0);
        }
        WM_MOUSELEAVE => {
            with_state(|st| {
                st.inside = false;
                st.hover = None;
                wake(st);
            });
            unsafe {
                let _ = KillTimer(Some(hwnd), TIMER_HOVER);
                SetTimer(Some(hwnd), TIMER_LEAVE, LEAVE_MS, None);
            }
            return LRESULT(0);
        }
        WM_LBUTTONUP => {
            click(lp);
            return LRESULT(0);
        }
        WM_MOUSEWHEEL => {
            let turns = ((wp.0 >> 16) & 0xFFFF) as i16 as isize;
            let page = with_state(|st| st.open).flatten();
            if let Some(p) = page {
                let next = p.step(-turns.signum());
                if next != p {
                    open(next);
                }
            }
            return LRESULT(0);
        }
        WM_TIMER => {
            timer(hwnd, wp.0);
            return LRESULT(0);
        }
        WM_HOTKEY => {
            with_state(|st| {
                let a = st.audio.as_ref()?;
                match wp.0 {
                    1 => a.nudge(WHEEL_STEP),
                    2 => a.nudge(-WHEEL_STEP),
                    _ => a.toggle_mute(),
                }
                Some(())
            });
            return LRESULT(0);
        }
        status::WM_VOLUME => {
            let news = with_state(|st| {
                let now = st.audio.as_ref().and_then(Audio::read);
                let old = std::mem::replace(&mut st.volume, now);
                now.filter(|_| old != now)
            });
            if let Some(Some(v)) = news {
                show_alert(Alert::Volume {
                    level: v.level,
                    muted: v.muted,
                });
            }
            return LRESULT(0);
        }
        status::WM_DEVICE => {
            // Another device has another level: that is not somebody turning it up.
            with_state(|st| {
                if let Some(a) = &mut st.audio {
                    a.reconnect();
                }
                st.volume = st.audio.as_ref().and_then(Audio::read);
                st.voices = None;
            });
            refresh();
            return LRESULT(0);
        }
        WM_CLIPBOARDUPDATE => {
            unsafe { SetTimer(Some(hwnd), TIMER_COPIED, COPIED_MS, None) };
            return LRESULT(0);
        }
        WM_INPUT if unsafe { raw_key(lp) } == Some(VK_CAPITAL.0) => {
            let now = caps_on();
            let old = with_state(|st| std::mem::replace(&mut st.caps, now));
            if old == Some(!now) {
                show_alert(Alert::Caps(now));
            }
        }
        WM_POWERBROADCAST => {
            const SETTING: usize = PBT_POWERSETTINGCHANGE as usize;
            const STATUS: usize = PBT_APMPOWERSTATUSCHANGE as usize;
            const AWAKE: usize = PBT_APMRESUMEAUTOMATIC as usize;
            match wp.0 {
                SETTING if lp.0 != 0 => {
                    let s = unsafe { &*(lp.0 as *const POWERBROADCAST_SETTING) };
                    if s.PowerSetting == SCREEN_BRIGHTNESS {
                        let at = s.Data.as_ptr() as *const u32;
                        brightness_changed(unsafe { at.read_unaligned() });
                    }
                }
                STATUS => power_changed(),
                AWAKE => {
                    timer(hwnd, TIMER_MINUTE);
                    weather::ask(hwnd);
                }
                _ => {}
            }
            return LRESULT(1);
        }
        WM_MEDIA => {
            new_media();
            return LRESULT(0);
        }
        WM_WEATHER => {
            let worked = wp.0 == 1;
            let tick = unsafe { windows::Win32::System::SystemInformation::GetTickCount64() };
            let rain = with_state(|st| {
                st.weather = weather::now();
                wake(st);
                // Only a look that worked says anything about the rain.
                let now = match (&st.weather, worked) {
                    (Some(w), true) => w.rain_soon,
                    _ => st.rain,
                };
                let was = std::mem::replace(&mut st.rain, now);
                let slot = kraken_topbar::alerts::Kind::Rain.number();
                let first =
                    was != now && now && tick.saturating_sub(st.announced[slot]) > NOTICE_AGAIN_MS;
                if first {
                    st.announced[slot] = tick;
                }
                (now, first)
            });
            if let Some((now, first)) = rain {
                status::tell_rain(now);
                if first {
                    show_alert(Alert::Notice {
                        kind: kraken_topbar::alerts::Kind::Rain,
                        on: true,
                    });
                }
            }
            let next = if worked { WEATHER_MS } else { WEATHER_AGAIN_MS };
            unsafe { SetTimer(Some(hwnd), TIMER_WEATHER, next, None) };
            return LRESULT(0);
        }
        WM_ALERT => {
            for a in senses::take_alerts() {
                match a {
                    Alert::Message(n) => show_note(n),
                    a => show_alert(a),
                }
            }
            return LRESULT(0);
        }
        status::WM_ALERTS_READ => {
            let now = kraken_topbar::alerts::Set::from_bits(wp.0);
            let tick = unsafe { windows::Win32::System::SystemInformation::GetTickCount64() };
            let news = with_state(|st| {
                // The first look only learns what is already there.
                let Some(old) = st.notices.replace(now) else {
                    return Vec::new();
                };
                let mut out = Vec::new();
                for k in kraken_topbar::alerts::ALL {
                    // The microphone has its own notice, and the rain comes from here.
                    let (was, is) = (old.has(k), now.has(k));
                    if was == is || k == kraken_topbar::alerts::Kind::Mic {
                        continue;
                    }
                    if is && tick.saturating_sub(st.announced[k.number()]) > NOTICE_AGAIN_MS
                        || !is && k.tells_when_gone()
                    {
                        if is {
                            st.announced[k.number()] = tick;
                        }
                        out.push(Alert::Notice { kind: k, on: is });
                    }
                }
                out
            });
            for a in news.unwrap_or_default().into_iter().take(1) {
                show_alert(a);
            }
            return LRESULT(0);
        }
        WM_USES => {
            with_state(|st| {
                st.uses = senses::uses();
                if st.uses.screen.is_some() {
                    if let Some(Alert::Message(n)) = &mut st.alert {
                        n.conceal();
                    }
                    st.waiting.iter_mut().for_each(Note::conceal);
                }
                if st.uses.mic.is_none() {
                    give_mic_back(st);
                }
            });
            refresh();
            return LRESULT(0);
        }
        WM_TIMECHANGE => timer(hwnd, TIMER_MINUTE),
        // It looks for the screens by itself, and already goes to each one with the right size.
        WM_DISPLAYCHANGE | WM_DPICHANGED => return LRESULT(0),
        WM_SETTINGCHANGE | WM_DWMCOLORIZATIONCOLORCHANGED => {
            with_state(|st| {
                st.accent = accent();
                wake(st);
            });
        }
        WM_CLOSE => {
            unsafe { PostQuitMessage(0) };
            return LRESULT(0);
        }
        _ => {}
    }
    unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
}

fn timer(hwnd: HWND, id: usize) {
    let once = |id: usize| {
        let _ = unsafe { KillTimer(Some(hwnd), id) };
    };
    match id {
        TIMER_FRAME => {
            with_state(tick);
        }
        TIMER_MINUTE => {
            let (_, time, next) = status::clock();
            unsafe { SetTimer(Some(hwnd), TIMER_MINUTE, next, None) };
            with_state(|st| {
                st.time = time;
                wake(st);
            });
        }
        TIMER_WEATHER => weather::ask(hwnd),
        TIMER_HOVER => {
            once(id);
            let dragging = unsafe { GetAsyncKeyState(VK_LBUTTON.0 as i32) } < 0;
            let ready = with_state(|st| {
                st.inside
                    && st.open.is_none()
                    && st.alert.is_none()
                    && !matches!(st.scene, Scene::Call | Scene::Timer(_))
            });
            if ready == Some(true) && !dragging {
                open(first_page());
            }
        }
        TIMER_LEAVE => {
            once(id);
            if with_state(|st| st.open.is_some() && !st.pinned && !st.inside) == Some(true) {
                close();
            }
        }
        TIMER_ALERT => {
            // It waits while the mouse is on it.
            if with_state(|st| st.inside && st.open.is_none()) == Some(true) {
                unsafe { SetTimer(Some(hwnd), TIMER_ALERT, 700, None) };
                return;
            }
            once(id);
            end_alert();
        }
        TIMER_COPIED => {
            once(id);
            if let Some(c) = senses::copied(hwnd) {
                show_alert(Alert::Copied(c));
            }
        }
        TIMER_LOAD => {
            with_state(|st| {
                if let Some(m) = &mut st.meter {
                    st.load = m.read();
                    wake(st);
                }
            });
            unsafe { SetTimer(Some(hwnd), TIMER_LOAD, 1000, None) };
        }
        TIMER_PAUSED => {
            once(id);
            with_state(|st| st.music = st.media.as_ref().is_some_and(|m| m.playing));
            refresh();
        }
        _ => {}
    }
}

/// The size of a picture and its premultiplied BGRA pixels.
pub type Sample = (u32, u32, Vec<u8>);

/// Starts the stopwatch on the island. Only from the thread that runs the island.
pub fn start_stopwatch() {
    timer_do(|| timer::start(timer::Kind::Stopwatch));
}

/// Starts a countdown of `secs` seconds on the island.
pub fn start_countdown(secs: u64) {
    let d = Duration::from_secs(secs);
    timer_do(|| timer::start(timer::Kind::Countdown(d)));
}

/// Every scene drawn to memory, to look at them without waiting for each thing to happen.
pub fn samples(scale: f32) -> windows::core::Result<Vec<Sample>> {
    let mut canvas = Canvas::new(&Gpu::shared()?, None, scale)?;
    let media = media::sample();
    let weather = weather::Weather {
        degrees: 25,
        feels: 27,
        humidity: 79,
        wind: 13,
        code: 63,
        day: true,
        rain_soon: true,
    };
    let lit = HashMap::new();
    let device = |on, battery| Alert::Device {
        name: "WH-CH720N".into(),
        on,
        battery,
    };
    let note = |title: &str, count| {
        Alert::Message(Note {
            id: String::new(),
            app: "WhatsApp".into(),
            title: title.into(),
            text: "oi, a gente se encontra às oito na frente do cinema mesmo?".into(),
            count,
            icon: (count > 1).then(|| media.cover.clone()).flatten(),
        })
    };
    let scenes = [
        (Scene::Idle, None),
        (Scene::Music, None),
        (Scene::Music, Some(Bubble::Recording)),
        (Scene::Idle, Some(Bubble::Camera)),
        (Scene::Call, Some(Bubble::Cover)),
        (Scene::Alert(device(true, Some(50))), Some(Bubble::Cover)),
        (Scene::Alert(device(false, None)), None),
        (
            Scene::Alert(Alert::Volume {
                level: 0.46,
                muted: false,
            }),
            None,
        ),
        (Scene::Alert(Alert::Brightness(0.8)), None),
        (
            Scene::Alert(Alert::Copied(Copied::Text(
                "um texto bem comprido que não cabe inteiro na ilha".into(),
            ))),
            None,
        ),
        (
            Scene::Alert(Alert::Copied(Copied::Link(
                "https://github.com/islan-max/kraken".into(),
            ))),
            None,
        ),
        (
            Scene::Alert(Alert::Copied(Copied::Picture(media.cover.clone()))),
            None,
        ),
        (Scene::Alert(Alert::Copied(Copied::Hidden)), None),
        (Scene::Alert(Alert::Caps(true)), None),
        (
            Scene::Alert(Alert::Notice {
                kind: kraken_topbar::alerts::Kind::Disk,
                on: true,
            }),
            None,
        ),
        (Scene::Alert(Alert::Mic(false)), None),
        (
            Scene::Alert(Alert::Power {
                plugged: true,
                percent: 64,
            }),
            None,
        ),
        (Scene::Alert(Alert::Low(18)), None),
        (Scene::Alert(note("Ana", 1)), None),
        (
            Scene::Alert(note("Grupo da família com nome comprido", 3)),
            None,
        ),
        (Scene::Open(Page::Music), None),
        (Scene::Open(Page::Calendar), None),
        (Scene::Open(Page::Weather), None),
        (Scene::Open(Page::Hardware), None),
    ];
    let view = View {
        time: "10:40",
        date: (3, 16, 12, 2026),
        weather: Some(&weather),
        media: Some(&media),
        app: "Spotify",
        bars: [0.9, 0.5, 1.0, 0.65, 0.35],
        load: Load {
            cpu: 0.06,
            ram: 0.78,
            ram_used: 7.7,
            ram_total: 9.8,
            gpu: 0.14,
            disk: 0.64,
            up: 0.3,
            down: 12.4,
        },
        voices: (0.8, 0.2),
        muted: false,
        accent: accent(),
        pulse: 0.9,
        device: "WH-CH720N",
        call: Some(("Chrome", 73)),
        timer: None,
        secs: 1.0,
        lit: &lit,
    };
    let mut out = Vec::new();
    for (scene, bubble) in &scenes {
        let frame = Frame {
            shape: draw::shape(scene),
            scenes: [(&Scene::Idle, 0.0), (scene, 1.0)],
            bubble: bubble.map(|b| (b, 1.0)),
            lifted: matches!(scene, Scene::Open(_) | Scene::Alert(_)) as u8 as f32,
            opacity: 1.0,
        };
        out.push(canvas.picture(&frame, &view)?);
    }
    // The calls of each app, and the stopwatch small and big.
    let mut stopwatch = timer::Timer::new(timer::Kind::Stopwatch);
    stopwatch.laps = vec![Duration::from_millis(12_340)];
    let mut big = stopwatch.clone();
    big.expanded = true;
    let more = [
        (Scene::Call, Some("WhatsApp.exe"), None),
        (Scene::Call, Some("Instagram"), None),
        (Scene::Timer(false), None, Some(&stopwatch)),
        (Scene::Timer(true), None, Some(&big)),
    ];
    for (scene, call, timer) in more {
        let view = View {
            call: call.map(|c| (c, 75)),
            timer,
            ..view
        };
        let frame = Frame {
            shape: draw::shape(&scene),
            scenes: [(&Scene::Idle, 0.0), (&scene, 1.0)],
            bubble: None,
            lifted: matches!(scene, Scene::Timer(true)) as u8 as f32,
            opacity: 1.0,
        };
        out.push(canvas.picture(&frame, &view)?);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Processor time of this program, in milliseconds.
    fn spent() -> f64 {
        use windows::Win32::Foundation::FILETIME;
        use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};
        let [mut made, mut ended, mut kernel, mut user] = [FILETIME::default(); 4];
        let me = unsafe { GetCurrentProcess() };
        unsafe { GetProcessTimes(me, &mut made, &mut ended, &mut kernel, &mut user) }.unwrap();
        let ms = |t: FILETIME| (((t.dwHighDateTime as u64) << 32) | t.dwLowDateTime as u64) as f64;
        (ms(kernel) + ms(user)) / 1e4
    }

    /// What a second of music costs: hearing it and drawing it, in a window nobody sees.
    /// Run with `cargo test -p kraken-island what_music_costs -- --ignored --nocapture`.
    #[test]
    #[ignore = "mede o tempo de verdade"]
    fn what_music_costs() {
        let before = spent();
        wave::listen(true);
        std::thread::sleep(Duration::from_secs(5));
        wave::listen(false);
        println!("ouvir: {:.1} ms por segundo", (spent() - before) / 5.0);
        std::thread::sleep(Duration::from_millis(200));
        let name = WideStr::new("STATIC");
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_NOREDIRECTIONBITMAP,
                name.pcwstr(),
                name.pcwstr(),
                WS_POPUP,
                0,
                0,
                525,
                250,
                None,
                None,
                None,
                None,
            )
        }
        .unwrap();
        let mut canvas = Canvas::new(&Gpu::shared().unwrap(), Some(hwnd), 1.25).unwrap();
        let media = media::sample();
        for scene in [Scene::Music, Scene::Open(Page::Music)] {
            let mut view = draw::View {
                time: "12:00",
                date: (3, 16, 12, 2026),
                weather: None,
                media: Some(&media),
                app: "Spotify",
                bars: [0.5; wave::BARS],
                load: Load::default(),
                voices: (0.0, 0.0),
                muted: false,
                accent: [165, 203, 214],
                pulse: 0.5,
                device: "",
                call: None,
                timer: None,
                secs: 0.0,
                lit: &HashMap::new(),
            };
            let frame = Frame {
                shape: draw::shape(&scene),
                scenes: [(&Scene::Idle, 0.0), (&scene, 1.0)],
                bubble: None,
                lifted: 0.0,
                opacity: 1.0,
            };
            canvas.draw(&frame, &view).unwrap();
            let before = spent();
            for i in 0..150 {
                view.bars = std::array::from_fn(|b| ((i * (b + 3)) % 10) as f32 / 10.0);
                view.secs = i as f32 * LIVE_MS as f32 / 1000.0;
                canvas.draw(&frame, &view).unwrap();
                std::thread::sleep(Duration::from_millis(LIVE_MS as u64));
            }
            let each = (spent() - before) / 150.0;
            let second = each * 1000.0 / LIVE_MS as f64;
            println!("{scene:?}: {each:.2} ms por quadro, {second:.1} ms por segundo");
        }
    }

    fn mic() -> Uses {
        Uses {
            mic: Some("Chrome".into()),
            ..Default::default()
        }
    }

    #[test]
    fn what_matters_the_most_wins() {
        let quiet = Uses::default();
        let caps = Alert::Caps(true);
        let choose = |open, alert, uses: &Uses, music| choose(open, alert, uses, music, true, None);
        assert_eq!(choose(None, None, &quiet, false), (Scene::Idle, None));
        assert_eq!(choose(None, None, &quiet, true), (Scene::Music, None));
        // The music becomes the bubble while something else is shown, and then comes back.
        let cover = Some(Bubble::Cover);
        assert_eq!(choose(None, None, &mic(), true), (Scene::Call, cover));
        let camera = Uses {
            camera: Some("Chrome".into()),
            ..Default::default()
        };
        let (scene, bubble) = choose(None, None, &camera, false);
        assert_eq!((scene, bubble), (Scene::Idle, Some(Bubble::Camera)));
        let over = choose(None, Some(&caps), &mic(), true);
        assert_eq!(over, (Scene::Alert(caps.clone()), cover));
        let opened = choose(Some(Page::Weather), Some(&caps), &quiet, true);
        assert_eq!(opened, (Scene::Open(Page::Weather), None));
        let away = super::choose(Some(Page::Weather), Some(&caps), &quiet, false, false, None);
        assert_eq!(away, (Scene::Alert(caps), None));
    }

    #[test]
    fn recording_is_always_seen() {
        let uses = Uses {
            screen: Some("OBS".into()),
            ..mic()
        };
        for music in [false, true] {
            for open in [None, Some(Page::Music)] {
                let (_, b) = choose(open, None, &uses, music, true, None);
                assert_eq!(b, Some(Bubble::Recording));
            }
        }
    }

    #[test]
    fn the_battery_only_speaks_when_it_matters() {
        let b = |percent, plugged| Battery { percent, plugged };
        assert_eq!(power_alert(b(50, false), b(49, false)), None);
        assert_eq!(
            power_alert(b(21, false), b(20, false)),
            Some(Alert::Low(20))
        );
        assert_eq!(power_alert(b(20, false), b(19, false)), None);
        assert_eq!(power_alert(b(21, true), b(20, true)), None);
        assert!(matches!(
            power_alert(b(15, false), b(15, true)),
            Some(Alert::Power { plugged: true, .. })
        ));
    }

    #[test]
    fn the_wheel_stops_at_the_ends() {
        assert_eq!(Page::Music.step(-1), Page::Music);
        assert_eq!(Page::Music.step(1), Page::Calendar);
        assert_eq!(Page::Hardware.step(1), Page::Hardware);
    }
}
