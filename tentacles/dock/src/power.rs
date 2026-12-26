//! The power screen: the whole screen goes blurred and a card in the middle offers what can be
//! done to the PC (sleep, hibernate, restart, shut down), one round button for each. It opens
//! from the Kraken menu and from a shortcut, and waits for a choice like a menu does.

use std::cell::RefCell;
use std::time::Instant;

use kraken_core::win::WideStr;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Direct2D::{
    D2D1_DRAW_TEXT_OPTIONS_NONE, D2D1_ELLIPSE, D2D1_ROUNDED_RECT, ID2D1DeviceContext,
};
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL,
    DWRITE_FONT_WEIGHT_NORMAL, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_CENTER,
    DWRITE_WORD_WRAPPING_NO_WRAP, DWriteCreateFactory, IDWriteFactory, IDWriteTextFormat,
};
use windows::Win32::Graphics::Dwm::DwmFlush;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Power::{
    GetPwrCapabilities, SYSTEM_POWER_CAPABILITIES, SetSuspendState,
};
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent, VK_ESCAPE, VK_LEFT, VK_RETURN, VK_RIGHT,
};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::Result;
use windows_numerics::Matrix3x2;

use crate::duo::{Glyphs, readable};
use crate::glass::{CALM, Composer, Glass};
use crate::gpu::{self, Gpu, WindowTarget, color, rect, solid};
use crate::set;

const CLASS: &str = "KrakenPower";

/// What the person picked.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Choice {
    Sleep,
    Hibernate,
    Restart,
    Shutdown,
}

impl Choice {
    fn glyph(self) -> char {
        match self {
            Choice::Sleep => set::MOON,
            Choice::Hibernate => set::STANDBY,
            Choice::Restart => set::RESTART,
            Choice::Shutdown => set::POWER,
        }
    }

    fn words(self) -> &'static str {
        match self {
            Choice::Sleep => "Suspender",
            Choice::Hibernate => "Hibernar",
            Choice::Restart => "Reiniciar",
            Choice::Shutdown => "Desligar",
        }
    }

    /// What can lose work wears red when the mouse is over it.
    fn danger(self) -> bool {
        matches!(self, Choice::Restart | Choice::Shutdown)
    }
}

/// Sizes at 100%.
const COLUMN: f32 = 112.0;
const GAP: f32 = 8.0;
const PAD: f32 = 30.0;
const CIRCLE: f32 = 76.0;
const ICON: f32 = 32.0;
const TEXT: f32 = 14.0;
const LABEL_GAP: f32 = 14.0;
const LABEL_H: f32 = 22.0;
const RADIUS: f32 = 26.0;
const FADE_SECS: f32 = 0.2;
const HOVER_SECS: f32 = 0.08;

/// Whether this PC can hibernate (it needs the hibernation file).
pub fn can_hibernate() -> bool {
    let mut caps = SYSTEM_POWER_CAPABILITIES::default();
    let read = unsafe { GetPwrCapabilities(&mut caps) };
    read != 0 && caps.HiberFilePresent != 0
}

struct Look {
    veil: [u8; 3],
    veil_alpha: f32,
    card: [u8; 3],
    card_alpha: f32,
    rim_alpha: f32,
    text: [u8; 3],
    danger: [u8; 3],
    circle_alpha: f32,
}

impl Look {
    fn new(light: bool) -> Self {
        // BGR.
        let danger = readable([112, 112, 255], light);
        if light {
            Look {
                veil: [238, 238, 238],
                veil_alpha: 0.35,
                card: [250, 250, 250],
                card_alpha: 0.7,
                rim_alpha: 0.4,
                text: [20, 20, 20],
                danger,
                circle_alpha: 0.07,
            }
        } else {
            Look {
                veil: [0, 0, 0],
                veil_alpha: 0.38,
                card: [24, 24, 24],
                card_alpha: 0.62,
                rim_alpha: 0.12,
                text: [255, 255, 255],
                danger,
                circle_alpha: 0.09,
            }
        }
    }
}

struct Open {
    ctx: ID2D1DeviceContext,
    win: WindowTarget,
    glass: Option<Glass>,
    dw: IDWriteFactory,
    format: IDWriteTextFormat,
    glyphs: Glyphs,
    look: Look,
    items: Vec<Choice>,
    hover: Option<usize>,
    chosen: Option<Choice>,
    done: bool,
    shown: f32,
    tracking: bool,
    /// The window, and the card inside it, in pixels.
    size: (f32, f32),
    card: (f32, f32, f32, f32),
    /// The lit amount of each button.
    lit: Vec<f32>,
    u: f32,
}

thread_local! {
    static OPEN: RefCell<Option<Open>> = const { RefCell::new(None) };
}

/// Opens the screen over the monitor `mon` and waits; the choice, or nothing if it was closed.
pub fn show(
    gpu: &Gpu,
    composer: Option<&Composer>,
    light: bool,
    u: f32,
    mon: RECT,
) -> Option<Choice> {
    if OPEN.with(|o| o.borrow().is_some()) {
        return None;
    }
    let ctx = gpu::context(gpu).ok()?;
    let mut items = vec![Choice::Sleep];
    if can_hibernate() {
        items.push(Choice::Hibernate);
    }
    items.extend([Choice::Restart, Choice::Shutdown]);
    let (ww, wh) = ((mon.right - mon.left), (mon.bottom - mon.top));
    let n = items.len() as f32;
    let (cw, ch) = (
        (n * COLUMN + (n - 1.0) * GAP + 2.0 * PAD) * u,
        (CIRCLE + LABEL_GAP + LABEL_H + 2.0 * PAD) * u,
    );
    let card = (
        ((ww as f32 - cw) / 2.0).round(),
        ((wh as f32 - ch) / 2.0).round(),
        cw.round(),
        ch.round(),
    );
    register_class();
    let hwnd = unsafe {
        CreateWindowExW(
            WS_EX_NOREDIRECTIONBITMAP | WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
            WideStr::new(CLASS).pcwstr(),
            WideStr::new("kraken power").pcwstr(),
            WS_POPUP,
            mon.left,
            mon.top,
            ww,
            wh,
            None,
            None,
            GetModuleHandleW(None).ok().map(|h| h.into()),
            None,
        )
    }
    .ok()?;
    let opened = (|| -> Result<Open> {
        let dw: IDWriteFactory = unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)? };
        let format = unsafe {
            let f = dw.CreateTextFormat(
                WideStr::new("Segoe UI Variable Text").pcwstr(),
                None,
                DWRITE_FONT_WEIGHT_NORMAL,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                TEXT * u,
                WideStr::new("pt-BR").pcwstr(),
            )?;
            f.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
            f.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
            f.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
            f
        };
        Ok(Open {
            win: WindowTarget::new(gpu, hwnd, ww as u32, wh as u32)?,
            glass: composer.and_then(|c| Glass::with(c, hwnd, CALM).ok()),
            glyphs: Glyphs::new(&ctx)?,
            lit: vec![0.0; items.len()],
            look: Look::new(light),
            hover: None,
            chosen: None,
            done: false,
            shown: 0.0,
            tracking: false,
            size: (ww as f32, wh as f32),
            card,
            items,
            dw,
            format,
            u,
            ctx,
        })
    })();
    let Ok(open) = opened else {
        unsafe {
            let _ = DestroyWindow(hwnd);
        }
        return None;
    };
    OPEN.with(|o| *o.borrow_mut() = Some(open));
    redraw();
    step(0.0);
    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = SetForegroundWindow(hwnd);
    }

    let mut msg = MSG::default();
    let mut last = Instant::now();
    'open: loop {
        while unsafe { PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE) }.as_bool() {
            if msg.message == WM_QUIT {
                unsafe { PostQuitMessage(msg.wParam.0 as i32) };
                break 'open;
            }
            unsafe {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        let dt = last.elapsed().as_secs_f32().min(0.05);
        last = Instant::now();
        match step(dt) {
            Frame::Moving => {
                let _ = unsafe { DwmFlush() };
            }
            Frame::Still => unsafe {
                let _ = WaitMessage();
                last = Instant::now();
            },
            Frame::Gone => break,
        }
    }
    let chosen = OPEN.with(|o| o.borrow_mut().take().and_then(|m| m.chosen));
    unsafe {
        let _ = DestroyWindow(hwnd);
    }
    chosen
}

enum Frame {
    Moving,
    Still,
    Gone,
}

fn ease(t: f32) -> f32 {
    1.0 - (1.0 - t.clamp(0.0, 1.0)).powi(3)
}

/// Moves the fade and the highlights by `dt` seconds.
fn step(dt: f32) -> Frame {
    let (frame, lit) = OPEN.with(|o| {
        let mut o = o.borrow_mut();
        let Some(m) = o.as_mut() else {
            return (Frame::Gone, false);
        };
        let before = m.shown;
        m.shown = if m.done {
            (m.shown - dt / FADE_SECS).max(0.0)
        } else {
            (m.shown + dt / FADE_SECS).min(1.0)
        };
        if m.shown != before || dt == 0.0 {
            let eased = ease(m.shown);
            m.win.place(eased, 0.0);
            if let Some(g) = &m.glass {
                g.set_opacity(eased);
                let _ = g.place(0.0, 0.0, m.size.0, m.size.1, 0.0);
            }
        }
        let follow = 1.0 - (-dt / HOVER_SECS).exp();
        let mut lit = m.shown != before;
        for (i, l) in m.lit.iter_mut().enumerate() {
            let goal = if m.hover == Some(i) { 1.0 } else { 0.0 };
            if *l != goal {
                *l += (goal - *l) * follow;
                if (*l - goal).abs() < 0.02 {
                    *l = goal;
                }
                lit = true;
            }
        }
        let frame = if m.done && m.shown == 0.0 {
            Frame::Gone
        } else if lit || m.done || m.shown < 1.0 {
            Frame::Moving
        } else {
            Frame::Still
        };
        (frame, lit)
    });
    if lit {
        redraw();
    }
    frame
}

fn rounded(x: f32, y: f32, w: f32, h: f32, r: f32) -> D2D1_ROUNDED_RECT {
    D2D1_ROUNDED_RECT {
        rect: rect(x, y, w, h),
        radiusX: r,
        radiusY: r,
    }
}

/// The left edge of each column.
fn column_x(m: &Open, i: usize) -> f32 {
    m.card.0 + (PAD + i as f32 * (COLUMN + GAP)) * m.u
}

fn button_at(m: &Open, x: f32, y: f32) -> Option<usize> {
    let (top, bottom) = (
        m.card.1 + PAD * m.u,
        m.card.1 + (PAD + CIRCLE + LABEL_GAP + LABEL_H) * m.u,
    );
    if y < top || y > bottom {
        return None;
    }
    (0..m.items.len()).find(|&i| {
        let left = column_x(m, i);
        x >= left && x < left + COLUMN * m.u
    })
}

fn in_card(m: &Open, x: f32, y: f32) -> bool {
    let (cx, cy, cw, ch) = m.card;
    x >= cx && x < cx + cw && y >= cy && y < cy + ch
}

fn redraw() {
    OPEN.with(|o| {
        let mut o = o.borrow_mut();
        let Some(m) = o.as_mut() else { return };
        let ctx = m.ctx.clone();
        let (ww, wh) = m.size;
        let (cx, cy, cw, ch) = m.card;
        let u = m.u;
        let Open {
            win,
            glass,
            dw,
            format,
            glyphs,
            look,
            items,
            lit,
            ..
        } = m;
        let _ = win.frame(&ctx, ww as u32, wh as u32, || unsafe {
            ctx.Clear(Some(&color([0, 0, 0], 0.0)));
            // Without glass the screen is only dimmed, a little more.
            let veil = if glass.is_some() {
                look.veil_alpha
            } else {
                0.8
            };
            ctx.FillRectangle(&rect(0.0, 0.0, ww, wh), &solid(&ctx, look.veil, veil)?);
            let card = rounded(cx, cy, cw, ch, RADIUS * u);
            ctx.FillRoundedRectangle(&card, &solid(&ctx, look.card, look.card_alpha)?);
            let line = rounded(cx + 0.5, cy + 0.5, cw - 1.0, ch - 1.0, RADIUS * u - 0.5);
            ctx.DrawRoundedRectangle(
                &line,
                &solid(&ctx, [255, 255, 255], look.rim_alpha)?,
                1.5 * u.floor(),
                None,
            );
            for (i, item) in items.iter().enumerate() {
                let left = cx + (PAD + i as f32 * (COLUMN + GAP)) * u;
                let middle = (left + COLUMN * u / 2.0).round();
                let top = cy + PAD * u;
                let centre = windows_numerics::Vector2 {
                    x: middle,
                    y: (top + CIRCLE * u / 2.0).round(),
                };
                let tint = if item.danger() {
                    look.danger
                } else {
                    look.text
                };
                let ellipse = D2D1_ELLIPSE {
                    point: centre,
                    radiusX: CIRCLE * u / 2.0,
                    radiusY: CIRCLE * u / 2.0,
                };
                let base = look.circle_alpha + lit[i] * 0.1;
                ctx.FillEllipse(&ellipse, &solid(&ctx, look.text, base)?);
                if item.danger() && lit[i] > 0.0 {
                    ctx.FillEllipse(&ellipse, &solid(&ctx, tint, 0.28 * lit[i])?);
                }
                let ink = solid(
                    &ctx,
                    if item.danger() && lit[i] > 0.0 {
                        tint
                    } else {
                        look.text
                    },
                    0.95,
                )?;
                if let Ok(glyph) = glyphs.cut(item.glyph(), ICON * u) {
                    ctx.SetTransform(&Matrix3x2::translation(centre.x, centre.y));
                    glyph.draw(&ctx, &ink, &ink, 0.0);
                    ctx.SetTransform(&Matrix3x2::identity());
                }
                let words: Vec<u16> = item.words().encode_utf16().collect();
                if let Ok(layout) = dw.CreateTextLayout(&words, &*format, COLUMN * u, LABEL_H * u) {
                    let at = windows_numerics::Vector2 {
                        x: left,
                        y: top + (CIRCLE + LABEL_GAP) * u,
                    };
                    ctx.DrawTextLayout(at, &layout, &ink, D2D1_DRAW_TEXT_OPTIONS_NONE);
                }
            }
            Ok(())
        });
    });
}

fn choose(pick: Option<usize>) {
    OPEN.with(|o| {
        if let Some(m) = o.borrow_mut().as_mut()
            && !m.done
        {
            m.chosen = pick.and_then(|i| m.items.get(i).copied());
            m.done = true;
        }
    });
}

fn move_hover(by: i32) {
    OPEN.with(|o| {
        if let Some(m) = o.borrow_mut().as_mut() {
            let n = m.items.len() as i32;
            let now = m.hover.map_or(if by > 0 { -1 } else { n }, |i| i as i32);
            m.hover = Some((now + by).rem_euclid(n) as usize);
        }
    });
}

fn register_class() {
    let class = WideStr::new(CLASS);
    let wc = WNDCLASSEXW {
        cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
        lpfnWndProc: Some(wndproc),
        hInstance: unsafe { GetModuleHandleW(None) }
            .map(|h| h.into())
            .unwrap_or_default(),
        lpszClassName: class.pcwstr(),
        hCursor: unsafe { LoadCursorW(None, IDC_ARROW) }.unwrap_or_default(),
        ..Default::default()
    };
    // Fails harmlessly when it is already registered.
    unsafe { RegisterClassExW(&wc) };
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let x = (lp.0 & 0xFFFF) as i16 as f32;
    let y = ((lp.0 >> 16) & 0xFFFF) as i16 as f32;
    match msg {
        WM_MOUSEACTIVATE => LRESULT(MA_ACTIVATE as isize),
        WM_MOUSEMOVE => {
            OPEN.with(|o| {
                let mut o = o.borrow_mut();
                let Some(m) = o.as_mut() else { return };
                if !m.tracking {
                    let mut tme = TRACKMOUSEEVENT {
                        cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE,
                        hwndTrack: hwnd,
                        dwHoverTime: 0,
                    };
                    unsafe {
                        let _ = TrackMouseEvent(&mut tme);
                    }
                    m.tracking = true;
                }
                m.hover = button_at(m, x, y);
            });
            LRESULT(0)
        }
        WM_MOUSELEAVE => {
            OPEN.with(|o| {
                if let Some(m) = o.borrow_mut().as_mut() {
                    m.tracking = false;
                    m.hover = None;
                }
            });
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let (button, inside) = OPEN
                .with(|o| {
                    let o = o.borrow();
                    let m = o.as_ref()?;
                    Some((button_at(m, x, y), in_card(m, x, y)))
                })
                .unwrap_or_default();
            // On the card but between the buttons nothing happens; anywhere else closes it.
            if button.is_some() || !inside {
                choose(button);
            }
            LRESULT(0)
        }
        WM_RBUTTONUP => {
            choose(None);
            LRESULT(0)
        }
        WM_KEYDOWN => {
            match wp.0 as u16 {
                k if k == VK_ESCAPE.0 => choose(None),
                k if k == VK_LEFT.0 => move_hover(-1),
                k if k == VK_RIGHT.0 => move_hover(1),
                k if k == VK_RETURN.0 => {
                    let h = OPEN.with(|o| o.borrow().as_ref().and_then(|m| m.hover));
                    if h.is_some() {
                        choose(h);
                    }
                }
                _ => {}
            }
            LRESULT(0)
        }
        WM_ACTIVATE if (wp.0 & 0xFFFF) as u32 == WA_INACTIVE => {
            choose(None);
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
}

/// Does it. Restart and shut down ask first, since an app may hold unsaved work.
pub fn run(choice: Choice) {
    match choice {
        // Off this thread: it only comes back when the PC wakes up.
        Choice::Sleep => {
            std::thread::spawn(|| unsafe { SetSuspendState(0, 0, 0) });
        }
        Choice::Hibernate => shutdown("/h"),
        Choice::Restart if sure("Reiniciar o PC agora?") => shutdown("/r"),
        Choice::Shutdown if sure("Desligar o PC agora?") => shut_down(),
        _ => {}
    }
}

/// Shuts down without the question: for who already asked and warned (the clock of the Central).
pub fn shut_down() {
    shutdown("/s");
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
fn shutdown(how: &str) {
    use std::os::windows::process::CommandExt;
    const NO_WINDOW: u32 = 0x0800_0000;
    let mut command = std::process::Command::new("shutdown.exe");
    command.arg(how);
    if how != "/h" {
        command.args(["/t", "0"]);
    }
    let _ = command.creation_flags(NO_WINDOW).spawn();
}
