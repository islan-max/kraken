//! The right-click menu: the same glass, thin line and shadow of the dock, quick actions as a
//! row of icons on top and the rest as a list, one icon per line. The icons are glyphs of the
//! font that Windows 11 uses for its own ("Segoe Fluent Icons"), all of the same size and
//! made as thick as the text: one soft blue for the actions, grey for the rest and red for what
//! can lose work; the app's own tasks get the app's icon. It rises in line by line, and the
//! highlight glides from one line to the next.

use std::cell::RefCell;
use std::time::Instant;

use kraken_core::win::WideStr;
use windows::Win32::Foundation::{E_FAIL, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::D2D1_GRADIENT_STOP;
use windows::Win32::Graphics::Direct2D::{
    D2D1_DRAW_TEXT_OPTIONS_NONE, D2D1_EXTEND_MODE_CLAMP, D2D1_GAMMA_2_2,
    D2D1_INTERPOLATION_MODE_LINEAR, D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES, D2D1_ROUNDED_RECT,
    ID2D1Bitmap1, ID2D1DeviceContext, ID2D1Factory, ID2D1PathGeometry, ID2D1RenderTarget,
};
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_AXIS_TAG_WEIGHT, DWRITE_FONT_AXIS_VALUE,
    DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT_NORMAL,
    DWRITE_GLYPH_OFFSET, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT,
    DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_TEXT_METRICS,
    DWRITE_WORD_WRAPPING_NO_WRAP, DWriteCreateFactory, IDWriteFactory, IDWriteFontFace,
    IDWriteTextFormat, IDWriteTextFormat3, IDWriteTextLayout,
};
use windows::Win32::Graphics::Dwm::DwmFlush;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent, VK_DOWN, VK_ESCAPE, VK_LEFT, VK_RETURN, VK_RIGHT,
    VK_UP,
};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{Interface, Result, w};
use windows_numerics::{Matrix3x2, Vector2};

use crate::glass::{Composer, Glass};
use crate::gpu::{self, Gpu, WindowTarget, color, premultiply, rect, solid, upload};
use crate::icons::{self, Image};

const CLASS: &str = "KrakenMenu";

/// Glyphs of Segoe Fluent Icons.
pub mod glyph {
    pub const PIN: char = '\u{E718}';
    pub const UNPIN: char = '\u{E77A}';
    pub const FOLDER: char = '\u{E838}';
    pub const SHIELD: char = '\u{EA18}';
    pub const OPEN: char = '\u{E8A7}';
    pub const CLOSE: char = '\u{E711}';
    pub const END: char = '\u{E7E8}';
    pub const MONITOR: char = '\u{E9D9}';
    pub const SETTINGS: char = '\u{E713}';
}

/// Colours (BGR) of the icons, for the dark theme; the light one gets them darker.
pub mod tint {
    pub const BLUE: [u8; 3] = [255, 200, 142];
    pub const GREY: [u8; 3] = [226, 222, 218];
    pub const RED: [u8; 3] = [112, 112, 255];
}

pub enum Icon {
    Glyph(char, [u8; 3]),
    /// The icon of the app the menu is about.
    App,
}

/// Something that can be chosen.
pub struct Action {
    pub id: usize,
    pub icon: Icon,
    pub text: String,
    /// Red text too: it can lose the user's work.
    pub danger: bool,
}

pub enum Entry {
    /// Quick actions side by side: icon on top, short name under it.
    Tiles(Vec<Action>),
    Item(Action),
    Separator,
}

/// Colours (BGR) for the Windows theme. The veil is the dock's, only stronger so that the text
/// stays readable over anything.
struct Look {
    veil: [u8; 3],
    veil_alpha: f32,
    rim_alpha: f32,
    text: [u8; 3],
    /// How much of an icon's colour is left (the light theme needs darker ones).
    tint: f32,
    line_alpha: f32,
    tile_alpha: f32,
    hover_alpha: f32,
}

impl Look {
    fn new(light: bool) -> Self {
        if light {
            Look {
                veil: [238, 238, 238],
                veil_alpha: 0.72,
                rim_alpha: 0.35,
                text: [20, 20, 20],
                tint: 0.62,
                line_alpha: 0.1,
                tile_alpha: 0.05,
                hover_alpha: 0.13,
            }
        } else {
            Look {
                veil: [16, 16, 16],
                veil_alpha: 0.6,
                rim_alpha: 0.115,
                text: [255, 255, 255],
                tint: 1.0,
                line_alpha: 0.1,
                tile_alpha: 0.06,
                hover_alpha: 0.18,
            }
        }
    }

    fn ink(&self, c: [u8; 3]) -> [u8; 3] {
        c.map(|v| (v as f32 * self.tint) as u8)
    }
}

// Sizes in pixels, all times `u` (1 at 100% and 125%, like the dock).
const ROW: f32 = 34.0;
const TILE: f32 = 60.0;
const TILE_GAP: f32 = 5.0;
const SEP: f32 = 13.0;
/// Space between the quick actions and the list.
const AFTER_TILES: f32 = 4.0;
const PAD: f32 = 7.0;
/// Space from the edge of a line to its icon, and from the icon to the text.
const INSET: f32 = 11.0;
const ICON: f32 = 17.0;
const APP: f32 = 20.0;
const ICON_GAP: f32 = 12.0;
const RADIUS: f32 = 18.0;
const FONT: f32 = 14.0;
/// Text 10% thicker than normal, and what is added to the lines of the icons to match it.
const WEIGHT: f32 = 440.0;
const THICKEN: f32 = 0.45;
const MIN_WIDTH: f32 = 232.0;
/// Space between the menu and the dock.
const ABOVE: f32 = 12.0;
const SHADOW: f32 = 30.0;
/// The shadow is blurred anyway: it is made this many times smaller.
const SHADOW_SHRINK: f32 = 4.0;
/// Seconds to appear, to go away, and for the highlight to follow the mouse.
const OPEN_SECS: f32 = 0.26;
const CLOSE_SECS: f32 = 0.11;
const HOVER_SECS: f32 = 0.05;
/// Each line starts this part of the opening after the one above, and takes this part of it.
const LINE_AFTER: f32 = 0.06;
const LINE_TAKES: f32 = 0.5;
/// How much an icon grows under the mouse.
const GROW: f32 = 0.14;
/// It comes up this many pixels while appearing.
const RISE: f32 = 14.0;

/// One thing that can be chosen and where it is, inside the panel.
struct Spot {
    id: usize,
    tile: bool,
    danger: bool,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    icon: Picture,
    text: IDWriteTextLayout,
    /// Highlight, 0–1.
    lit: f32,
}

enum Picture {
    Glyph(ID2D1PathGeometry, [u8; 3]),
    App,
}

struct Open {
    spots: Vec<Spot>,
    /// The highlight: where it is (x, y, w, h) and how visible.
    pill: [f32; 4],
    pill_on: f32,
    /// Middle of each separator.
    lines: Vec<f32>,
    hover: Option<usize>,
    chosen: Option<usize>,
    done: bool,
    tracking: bool,
    /// Panel size, and the space around it for the shadow.
    w: f32,
    h: f32,
    margin: f32,
    u: f32,
    look: Look,
    ctx: ID2D1DeviceContext,
    win: WindowTarget,
    glass: Option<Glass>,
    app: Option<ID2D1Bitmap1>,
    /// 0 = invisible, 1 = whole.
    shown: f32,
    shadow: ID2D1Bitmap1,
}

thread_local! {
    static OPEN: RefCell<Option<Open>> = const { RefCell::new(None) };
}

struct Fonts {
    dw: IDWriteFactory,
    text: IDWriteTextFormat,
    tile: IDWriteTextFormat,
    /// Outlines of the icon font, and what makes shapes out of them.
    face: IDWriteFontFace,
    factory: ID2D1Factory,
}

impl Fonts {
    fn new(ctx: &ID2D1DeviceContext, u: f32) -> Result<Self> {
        unsafe {
            let dw: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let make = |font: &str, size: f32, align: DWRITE_TEXT_ALIGNMENT| -> Result<_> {
                let f = dw.CreateTextFormat(
                    WideStr::new(font).pcwstr(),
                    None,
                    DWRITE_FONT_WEIGHT_NORMAL,
                    DWRITE_FONT_STYLE_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    size * u,
                    WideStr::new("pt-BR").pcwstr(),
                )?;
                f.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
                f.SetTextAlignment(align)?;
                f.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
                // Any weight, not only the named ones.
                if let Ok(f3) = f.cast::<IDWriteTextFormat3>() {
                    let _ = f3.SetFontAxisValues(&[DWRITE_FONT_AXIS_VALUE {
                        axisTag: DWRITE_FONT_AXIS_TAG_WEIGHT,
                        value: WEIGHT,
                    }]);
                }
                Ok(f)
            };
            let words = "Segoe UI Variable Text";
            let mut fonts = None;
            dw.GetSystemFontCollection(&mut fonts, false)?;
            let fonts = fonts.ok_or(E_FAIL)?;
            let (mut at, mut found) = (0, false.into());
            fonts.FindFamilyName(w!("Segoe Fluent Icons"), &mut at, &mut found)?;
            let face = fonts
                .GetFontFamily(at)?
                .GetFirstMatchingFont(
                    DWRITE_FONT_WEIGHT_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    DWRITE_FONT_STYLE_NORMAL,
                )?
                .CreateFontFace()?;
            Ok(Fonts {
                text: make(words, FONT, DWRITE_TEXT_ALIGNMENT_LEADING)?,
                tile: make(words, FONT, DWRITE_TEXT_ALIGNMENT_CENTER)?,
                face,
                factory: ctx.GetFactory()?,
                dw,
            })
        }
    }

    fn layout(
        &self,
        text: &str,
        format: &IDWriteTextFormat,
        w: f32,
        h: f32,
    ) -> Result<IDWriteTextLayout> {
        let wide: Vec<u16> = text.encode_utf16().collect();
        unsafe { self.dw.CreateTextLayout(&wide, format, w, h) }
    }

    /// The icon as a shape centred on (0, 0), so that its lines can be made thicker.
    fn picture(&self, icon: Icon, u: f32) -> Result<Picture> {
        let Icon::Glyph(c, tint) = icon else {
            return Ok(Picture::App);
        };
        unsafe {
            let (code, mut index) = (c as u32, 0u16);
            self.face.GetGlyphIndices(&code, 1, &mut index)?;
            let outline = self.factory.CreatePathGeometry()?;
            let sink = outline.Open()?;
            let size = ICON * u;
            // The icons fill their em square, standing on the base line.
            let centre = DWRITE_GLYPH_OFFSET {
                advanceOffset: -size / 2.0,
                ascenderOffset: -size / 2.0,
            };
            self.face.GetGlyphRunOutline(
                size,
                &index,
                None,
                Some(&centre),
                1,
                false,
                false,
                &sink,
            )?;
            sink.Close()?;
            Ok(Picture::Glyph(outline, tint))
        }
    }

    fn width(&self, text: &str, format: &IDWriteTextFormat) -> Result<f32> {
        let mut m = DWRITE_TEXT_METRICS::default();
        unsafe {
            self.layout(text, format, 4000.0, 40.0)?
                .GetMetrics(&mut m)?
        };
        Ok(m.widthIncludingTrailingWhitespace)
    }
}

/// Places every entry. Returns the spots, the separators and the panel's size.
fn arrange(
    ctx: &ID2D1DeviceContext,
    entries: Vec<Entry>,
    u: f32,
) -> Result<(Vec<Spot>, Vec<f32>, f32, f32)> {
    let fonts = Fonts::new(ctx, u)?;
    let mut w = MIN_WIDTH * u;
    for e in &entries {
        let need = match e {
            Entry::Item(a) => {
                fonts.width(&a.text, &fonts.text)?
                    + (2.0 * PAD + 2.0 * INSET + ICON + ICON_GAP + 14.0) * u
            }
            Entry::Tiles(t) => {
                let mut widest = 0f32;
                for a in t {
                    widest = widest.max(fonts.width(&a.text, &fonts.tile)?);
                }
                let n = t.len() as f32;
                (widest + 14.0 * u) * n + ((n - 1.0) * TILE_GAP + 2.0 * PAD) * u
            }
            Entry::Separator => 0.0,
        };
        w = w.max(need);
    }
    let w = w.ceil();
    let inner = w - 2.0 * PAD * u;
    let (mut spots, mut lines) = (Vec::new(), Vec::new());
    let mut y = PAD * u;
    for e in entries {
        match e {
            Entry::Separator => {
                lines.push(y + SEP * u / 2.0);
                y += SEP * u;
            }
            Entry::Item(a) => {
                let h = ROW * u;
                spots.push(Spot {
                    id: a.id,
                    tile: false,
                    danger: a.danger,
                    x: PAD * u,
                    y,
                    w: inner,
                    h,
                    icon: fonts.picture(a.icon, u)?,
                    text: fonts.layout(&a.text, &fonts.text, 4000.0, h)?,
                    lit: 0.0,
                });
                y += h;
            }
            Entry::Tiles(tiles) => {
                let n = tiles.len() as f32;
                let tw = (inner - (n - 1.0) * TILE_GAP * u) / n;
                let h = TILE * u;
                for (i, a) in tiles.into_iter().enumerate() {
                    spots.push(Spot {
                        id: a.id,
                        tile: true,
                        danger: a.danger,
                        x: PAD * u + i as f32 * (tw + TILE_GAP * u),
                        y,
                        w: tw,
                        h,
                        icon: fonts.picture(a.icon, u)?,
                        text: fonts.layout(&a.text, &fonts.tile, tw, h * 0.34)?,
                        lit: 0.0,
                    });
                }
                y += h + AFTER_TILES * u;
            }
        }
    }
    Ok((spots, lines, w, (y + PAD * u).ceil()))
}

#[allow(clippy::too_many_arguments)]
/// Opens the menu centred over `anchor` (screen x of the icon's centre, screen y of the top of
/// the dock) inside the monitor `mon`, and waits. Returns the chosen action's id.
pub fn show(
    gpu: &Gpu,
    composer: Option<&Composer>,
    light: bool,
    u: f32,
    anchor: (i32, i32),
    mon: RECT,
    app: Option<Image>,
    entries: Vec<Entry>,
) -> Option<usize> {
    let ctx = gpu::context(gpu).ok()?;
    let (spots, lines, w, h) = arrange(&ctx, entries, u).ok()?;
    let margin = (SHADOW * u).ceil();
    let side = (8.0 * u) as i32;
    let x = (anchor.0 - (w / 2.0) as i32)
        .min(mon.right - side - w as i32)
        .max(mon.left + side);
    let y = (anchor.1 - (ABOVE * u) as i32 - h as i32).max(mon.top + side);
    register_class();
    let (ww, wh) = ((w + 2.0 * margin) as i32, (h + 2.0 * margin) as i32);
    let hwnd = unsafe {
        CreateWindowExW(
            WS_EX_NOREDIRECTIONBITMAP | WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
            WideStr::new(CLASS).pcwstr(),
            WideStr::new("kraken menu").pcwstr(),
            WS_POPUP,
            x - margin as i32,
            y - margin as i32,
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
        let win = WindowTarget::new(gpu, hwnd, ww as u32, wh as u32)?;
        let small = |v: f32| (v / SHADOW_SHRINK).round().max(1.0) as usize;
        let (sw, sh) = (small(ww as f32), small(wh as f32));
        let px = gpu::shadow_pixels(sw, sh, small(margin), RADIUS * u / SHADOW_SHRINK);
        Ok(Open {
            shadow: upload(&ctx, sw, sh, &px)?,
            glass: composer.and_then(|c| Glass::new(c, hwnd).ok()),
            app: match app {
                Some(img) => {
                    let mut img = icons::resize(&img, (APP * u).round() as usize);
                    premultiply(&mut img);
                    Some(upload(&ctx, img.w, img.h, &img.px)?)
                }
                None => None,
            },
            shown: 0.0,
            spots,
            pill: [0.0; 4],
            pill_on: 0.0,
            lines,
            hover: None,
            chosen: None,
            done: false,
            tracking: false,
            w,
            h,
            margin,
            u,
            look: Look::new(light),
            ctx,
            win,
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
    step_frame(0.0);
    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = SetForegroundWindow(hwnd);
    }

    // Wait for a choice, like TrackPopupMenu does, drawing frames only while something moves.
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
        match step_frame(dt) {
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
    /// Faded out after a choice.
    Gone,
}

/// Moves the fade and the highlights by `dt` seconds.
fn step_frame(dt: f32) -> Frame {
    let (frame, lit) = OPEN.with(|o| {
        let mut o = o.borrow_mut();
        let Some(m) = o.as_mut() else {
            return (Frame::Gone, false);
        };
        let before = m.shown;
        m.shown = if m.done {
            (m.shown - dt / CLOSE_SECS).max(0.0)
        } else {
            (m.shown + dt / OPEN_SECS).min(1.0)
        };
        if m.shown != before || dt == 0.0 {
            let eased = ease(m.shown);
            let down = ((1.0 - eased) * RISE * m.u).round();
            m.win.place(eased, down);
            if let Some(g) = &m.glass {
                g.set_opacity(eased);
                let _ = g.place(m.margin, m.margin + down, m.w, m.h, RADIUS * m.u);
            }
        }
        let follow = 1.0 - (-dt / HOVER_SECS).exp();
        // The lines come in one after the other.
        let mut lit = m.shown != before && !m.done;
        let on = if m.hover.is_some() { 1.0 } else { 0.0 };
        if let Some(s) = m.hover.and_then(|i| m.spots.get(i)) {
            let goal = [s.x, s.y, s.w, s.h];
            if m.pill_on == 0.0 {
                m.pill = goal;
            }
            for (v, g) in m.pill.iter_mut().zip(goal) {
                if *v != g {
                    *v += (g - *v) * follow;
                    if (*v - g).abs() < 0.3 {
                        *v = g;
                    }
                    lit = true;
                }
            }
        }
        if m.pill_on != on {
            m.pill_on += (on - m.pill_on) * follow;
            if (m.pill_on - on).abs() < 0.02 {
                m.pill_on = on;
            }
            lit = true;
        }
        for (i, s) in m.spots.iter_mut().enumerate() {
            let goal = if m.hover == Some(i) { 1.0 } else { 0.0 };
            if s.lit != goal {
                s.lit += (goal - s.lit) * follow;
                if (s.lit - goal).abs() < 0.02 {
                    s.lit = goal;
                }
                lit = true;
            }
        }
        let frame = if m.done && m.shown == 0.0 {
            Frame::Gone
        } else if lit || m.shown != before || m.done || m.shown < 1.0 {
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

/// Fast at first, soft at the end.
fn ease(t: f32) -> f32 {
    1.0 - (1.0 - t.clamp(0.0, 1.0)).powi(3)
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

fn rounded(x: f32, y: f32, w: f32, h: f32, r: f32) -> D2D1_ROUNDED_RECT {
    D2D1_ROUNDED_RECT {
        rect: rect(x, y, w, h),
        radiusX: r,
        radiusY: r,
    }
}

fn redraw() {
    OPEN.with(|o| {
        let mut o = o.borrow_mut();
        let Some(m) = o.as_mut() else { return };
        let ctx = m.ctx.clone();
        let (ww, wh) = (m.w + 2.0 * m.margin, m.h + 2.0 * m.margin);
        let Open {
            win,
            glass,
            app,
            shadow,
            spots,
            pill,
            pill_on,
            hover,
            shown,
            done,
            lines,
            look,
            margin,
            u,
            w,
            h,
            ..
        } = m;
        let (o, u, w, h) = (*margin, *u, *w, *h);
        let _ = win.frame(&ctx, ww as u32, wh as u32, || unsafe {
            ctx.Clear(Some(&color([0, 0, 0], 0.0)));
            ctx.DrawBitmap(
                &*shadow,
                Some(&rect(0.0, 0.0, ww, wh)),
                1.0,
                D2D1_INTERPOLATION_MODE_LINEAR,
                None,
                None,
            );
            let panel = rounded(o, o, w, h, RADIUS * u);
            gpu::erase(&ctx, panel.rect, RADIUS * u)?;
            let veil = if glass.is_some() {
                look.veil_alpha
            } else {
                1.0
            };
            ctx.FillRoundedRectangle(&panel, &solid(&ctx, look.veil, veil)?);
            let line = rounded(o + 0.5, o + 0.5, w - 1.0, h - 1.0, RADIUS * u - 0.5);
            let rim = solid(&ctx, [255, 255, 255], look.rim_alpha)?;
            ctx.DrawRoundedRectangle(&line, &rim, 1.7 * u.floor(), None);

            // The line between groups fades out at both ends.
            let (from, to) = (o + PAD * u, o + w - PAD * u);
            let strong = color(look.text, look.line_alpha * 1.3);
            let stops = [
                (0.0, color(look.text, 0.0)),
                (0.3, strong),
                (0.7, strong),
                (1.0, color(look.text, 0.0)),
            ]
            .map(|(position, color)| D2D1_GRADIENT_STOP { position, color });
            let stops = ctx
                .cast::<ID2D1RenderTarget>()?
                .CreateGradientStopCollection(&stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP)?;
            let across = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                startPoint: Vector2 { x: from, y: 0.0 },
                endPoint: Vector2 { x: to, y: 0.0 },
            };
            let thin = ctx.CreateLinearGradientBrush(&across, None, &stops)?;
            for y in lines.iter() {
                let line = rect(from, (o + y).floor(), to - from, u.floor());
                ctx.FillRectangle(&line, &thin);
            }
            let draw = |x: f32, y: f32, l: &IDWriteTextLayout, c: [u8; 3], a: f32| -> Result<()> {
                let brush = solid(&ctx, c, a)?;
                ctx.DrawTextLayout(Vector2 { x, y }, l, &brush, D2D1_DRAW_TEXT_OPTIONS_NONE);
                Ok(())
            };
            let corner = (RADIUS - PAD) * u;
            for s in spots.iter().filter(|s| s.tile) {
                let shape = rounded(o + s.x, o + s.y, s.w, s.h, corner);
                let a = look.tile_alpha * ease(*shown / LINE_TAKES);
                ctx.FillRoundedRectangle(&shape, &solid(&ctx, look.text, a)?);
            }
            if *pill_on > 0.0 {
                let danger = hover.and_then(|i| spots.get(i)).is_some_and(|s| s.danger);
                let c = if danger {
                    look.ink(tint::RED)
                } else {
                    look.text
                };
                let shape = rounded(o + pill[0], o + pill[1], pill[2], pill[3], corner);
                let a = look.hover_alpha * *pill_on;
                ctx.FillRoundedRectangle(&shape, &solid(&ctx, c, a)?);
            }
            let (mut row, mut last) = (0.0, f32::MIN);
            for s in spots.iter() {
                if s.y != last && last != f32::MIN {
                    row += 1.0;
                }
                last = s.y;
                // Going away, everything fades together with the window.
                let here = if *done {
                    1.0
                } else {
                    ease((*shown - row * LINE_AFTER) / LINE_TAKES)
                };
                let (x, y) = (o + s.x, o + s.y + (1.0 - here) * 8.0 * u);
                // Centre of the icon.
                let (cx, cy) = if s.tile {
                    (x + s.w / 2.0, y + s.h * 0.35)
                } else {
                    (x + (INSET + ICON / 2.0) * u, y + s.h / 2.0)
                };
                let grow = 1.0 + GROW * s.lit;
                match &s.icon {
                    Picture::Glyph(shape, c) => {
                        let brush = solid(&ctx, look.ink(*c), here)?;
                        ctx.SetTransform(&Matrix3x2 {
                            m11: grow,
                            m12: 0.0,
                            m21: 0.0,
                            m22: grow,
                            m31: cx,
                            m32: cy,
                        });
                        ctx.FillGeometry(shape, &brush, None);
                        ctx.DrawGeometry(shape, &brush, THICKEN * u, None);
                        ctx.SetTransform(&Matrix3x2::identity());
                    }
                    Picture::App => {
                        if let Some(bmp) = app.as_ref() {
                            let size = APP * u * grow;
                            let to = rect(cx - size / 2.0, cy - size / 2.0, size, size);
                            ctx.DrawBitmap(
                                bmp,
                                Some(&to),
                                here,
                                D2D1_INTERPOLATION_MODE_LINEAR,
                                None,
                                None,
                            );
                        }
                    }
                }
                let words = if s.danger {
                    look.ink(tint::RED)
                } else {
                    look.text
                };
                if s.tile {
                    draw(x, y + s.h * 0.58, &s.text, words, here)?;
                } else {
                    draw(x + (INSET + ICON + ICON_GAP) * u, y, &s.text, words, here)?;
                }
            }
            Ok(())
        });
    });
}

/// What is under a point of the window.
fn spot_at(m: &Open, x: f32, y: f32) -> Option<usize> {
    let (x, y) = (x - m.margin, y - m.margin);
    m.spots
        .iter()
        .position(|s| x >= s.x && x < s.x + s.w && y >= s.y && y < s.y + s.h)
}

fn in_panel(m: &Open, x: f32, y: f32) -> bool {
    let (x, y) = (x - m.margin, y - m.margin);
    x >= 0.0 && y >= 0.0 && x < m.w && y < m.h
}

fn choose(i: Option<usize>) {
    OPEN.with(|o| {
        if let Some(m) = o.borrow_mut().as_mut()
            && !m.done
        {
            m.chosen = i.and_then(|i| m.spots.get(i)).map(|s| s.id);
            m.done = true;
        }
    });
}

/// Moves the keyboard highlight. Up and down skip the rest of a row of quick actions;
/// left and right (`across`) stay in it.
fn step(dir: i32, across: bool) {
    OPEN.with(|o| {
        if let Some(m) = o.borrow_mut().as_mut() {
            let n = m.spots.len() as i32;
            if n == 0 {
                return;
            }
            let Some(h) = m.hover else {
                m.hover = Some(if dir > 0 { 0 } else { n as usize - 1 });
                return;
            };
            let mut i = h as i32;
            for _ in 0..n {
                i = (i + dir).rem_euclid(n);
                if (m.spots[i as usize].y == m.spots[h].y) == across {
                    m.hover = Some(i as usize);
                    break;
                }
            }
        }
    });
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
                m.hover = spot_at(m, x, y);
            });
            LRESULT(0)
        }
        WM_MOUSELEAVE if !crate::testing() => {
            OPEN.with(|o| {
                if let Some(m) = o.borrow_mut().as_mut() {
                    m.tracking = false;
                    m.hover = None;
                }
            });
            LRESULT(0)
        }
        WM_LBUTTONUP | WM_RBUTTONUP => {
            let (spot, inside) = OPEN
                .with(|o| {
                    let o = o.borrow();
                    let m = o.as_ref()?;
                    Some((spot_at(m, x, y), in_panel(m, x, y)))
                })
                .unwrap_or_default();
            // A click between the actions keeps the menu open; on the shadow it closes it.
            if spot.is_some() || !inside {
                choose(spot);
            }
            LRESULT(0)
        }
        WM_KEYDOWN => {
            match wp.0 as u16 {
                k if k == VK_ESCAPE.0 => choose(None),
                k if k == VK_UP.0 => step(-1, false),
                k if k == VK_DOWN.0 => step(1, false),
                k if k == VK_LEFT.0 => step(-1, true),
                k if k == VK_RIGHT.0 => step(1, true),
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
        // Clicking anywhere else closes it, like any menu.
        WM_ACTIVATE if (wp.0 & 0xFFFF) as u32 == WA_INACTIVE => {
            choose(None);
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
}
