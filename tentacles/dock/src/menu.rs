//! The right-click menu, drawn like MyDockFinder's: a dark glass panel above the icon with a
//! small arrow pointing at it, the window title on top, a grey group label, task icons and
//! thin separators. Measured on MyDockFinder at 125% (2026-12-14): rows of 27 px, 17 px side
//! padding, 6 px above and below, separators 14 px tall, corners of 5 px, a 1 px border of
//! white at 50/255 (stroke_menu=50), an arrow 20 px wide and 10 px tall, 20 px over the dock.
//!
//! [`show`] works like TrackPopupMenu: it opens the menu, waits for a choice and returns it.

use std::cell::RefCell;

use kraken_core::win::WideStr;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D_SIZE_F, D2D1_FIGURE_BEGIN_FILLED, D2D1_FIGURE_END_CLOSED,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1_ARC_SEGMENT, D2D1_ARC_SIZE_SMALL, D2D1_BITMAP_BRUSH_PROPERTIES1,
    D2D1_DRAW_TEXT_OPTIONS_NONE, D2D1_EXTEND_MODE_CLAMP,
    D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC, D2D1_INTERPOLATION_MODE_LINEAR, D2D1_ROUNDED_RECT,
    D2D1_SWEEP_DIRECTION_CLOCKWISE, ID2D1DeviceContext, ID2D1PathGeometry,
};
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL,
    DWRITE_FONT_WEIGHT_NORMAL, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, DWRITE_TEXT_METRICS,
    DWRITE_WORD_WRAPPING_NO_WRAP, DWriteCreateFactory, IDWriteFactory, IDWriteTextFormat,
    IDWriteTextLayout,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent, VK_DOWN, VK_ESCAPE, VK_RETURN, VK_UP,
};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::Result;
use windows_numerics::{Matrix3x2, Vector2};

use crate::backdrop::{self, Backdrop};
use crate::gpu::{self, Gpu, WindowTarget, color, rect, solid, upload};
use crate::icons::{self, Image};

const CLASS: &str = "KrakenMenu";

/// One line of the menu.
pub enum Entry {
    /// Window title on top.
    Title(String),
    /// Grey label of a group ("Tarefas").
    Label(String),
    Item {
        id: usize,
        text: String,
        icon: Option<Image>,
        enabled: bool,
    },
    Separator,
}

/// Colours (BGR) of the menu for the Windows theme.
struct Look {
    veil: [u8; 3],
    veil_alpha: f32,
    text: [u8; 3],
    grey: [u8; 3],
    line: [u8; 3],
    line_alpha: f32,
    hover_alpha: f32,
}

impl Look {
    fn new(light: bool) -> Self {
        if light {
            Look {
                veil: [243, 243, 243],
                veil_alpha: 0.88,
                text: [0, 0, 0],
                grey: [140, 140, 140],
                line: [0, 0, 0],
                line_alpha: 0.12,
                hover_alpha: 0.06,
            }
        } else {
            // Measured: panel 33-38 grey, label 110, separator 94, border 67.
            Look {
                veil: [34, 34, 34],
                veil_alpha: 0.9,
                text: [253, 253, 253],
                grey: [110, 110, 110],
                line: [255, 255, 255],
                line_alpha: 0.27,
                hover_alpha: 0.08,
            }
        }
    }
}

/// Sizes in physical pixels.
struct Sizes {
    row: f32,
    sep: f32,
    pad_x: f32,
    pad_y: f32,
    radius: f32,
    arrow_w: f32,
    arrow_h: f32,
    gap: f32,
    icon: f32,
    icon_gap: f32,
    font: f32,
}

impl Sizes {
    fn new(s: f32) -> Self {
        // Measured on a 125% monitor, so the values at 100% are those / 1.25.
        let s = s / 1.25;
        Sizes {
            row: 27.0 * s,
            sep: 14.0 * s,
            pad_x: 17.0 * s,
            pad_y: 6.0 * s,
            radius: 5.0 * s,
            arrow_w: 20.0 * s,
            arrow_h: 10.0 * s,
            gap: 20.0 * s,
            icon: 20.0 * s,
            icon_gap: 6.0 * s,
            font: 15.0 * s,
        }
    }
}

struct Open {
    entries: Vec<Entry>,
    /// Top of each line and its height.
    rows: Vec<(f32, f32)>,
    layouts: Vec<Option<IDWriteTextLayout>>,
    icons: Vec<Option<windows::Win32::Graphics::Direct2D::ID2D1Bitmap1>>,
    hover: Option<usize>,
    chosen: Option<usize>,
    done: bool,
    tracking: bool,
    w: f32,
    panel_h: f32,
    s: Sizes,
    look: Look,
    ctx: ID2D1DeviceContext,
    win: WindowTarget,
    glass: Option<(Backdrop, i32, i32)>,
    glass_bmp: Option<windows::Win32::Graphics::Direct2D::ID2D1Bitmap1>,
    geometry: ID2D1PathGeometry,
}

thread_local! {
    static OPEN: RefCell<Option<Open>> = const { RefCell::new(None) };
}

/// Opens the menu with its arrow pointing at `anchor` (screen x of the icon's centre, screen y
/// of the top of the dock) inside the monitor `mon`, and waits. Returns the chosen item's id.
pub fn show(
    gpu: &Gpu,
    light: bool,
    scale: f32,
    anchor: (i32, i32),
    mon: RECT,
    entries: Vec<Entry>,
) -> Option<usize> {
    let s = Sizes::new(scale);
    let look = Look::new(light);
    let built = (|| -> Result<_> {
        let dw: IDWriteFactory = unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)? };
        let format: IDWriteTextFormat = unsafe {
            let f = dw.CreateTextFormat(
                WideStr::new("Segoe UI").pcwstr(),
                None,
                DWRITE_FONT_WEIGHT_NORMAL,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                s.font,
                WideStr::new("pt-BR").pcwstr(),
            )?;
            f.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
            f.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
            f
        };
        let mut layouts = Vec::new();
        let mut widest = 0f32;
        for e in &entries {
            let text = match e {
                Entry::Title(t) | Entry::Label(t) => Some(t),
                Entry::Item { text, .. } => Some(text),
                Entry::Separator => None,
            };
            let layout = match text {
                Some(t) => {
                    let wide: Vec<u16> = t.encode_utf16().collect();
                    let l = unsafe { dw.CreateTextLayout(&wide, &format, 4000.0, s.row)? };
                    let mut m = DWRITE_TEXT_METRICS::default();
                    unsafe { l.GetMetrics(&mut m)? };
                    let indent = match e {
                        Entry::Item { icon: Some(_), .. } => s.icon + s.icon_gap,
                        _ => 0.0,
                    };
                    widest = widest.max(m.widthIncludingTrailingWhitespace + indent);
                    Some(l)
                }
                None => None,
            };
            layouts.push(layout);
        }
        let w = (widest + 2.0 * s.pad_x + 40.0 * scale)
            .max(176.0 * scale)
            .ceil();
        let mut rows = Vec::new();
        let mut y = s.pad_y;
        for e in &entries {
            let h = if matches!(e, Entry::Separator) {
                s.sep
            } else {
                s.row
            };
            rows.push((y, h));
            y += h;
        }
        let panel_h = (y + s.pad_y).ceil();
        Ok((layouts, rows, w, panel_h))
    })();
    let Ok((layouts, rows, w, panel_h)) = built else {
        return None;
    };

    // Place it above the icon, kept inside the monitor; the arrow follows the icon.
    let total_h = panel_h + s.arrow_h;
    let margin = (8.0 * scale) as i32;
    let x = (anchor.0 - (w / 2.0) as i32).clamp(mon.left + margin, mon.right - margin - w as i32);
    let y = anchor.1 - s.gap as i32 - total_h.ceil() as i32;
    let arrow_x = (anchor.0 - x) as f32;
    let r = RECT {
        left: x,
        top: y,
        right: x + w as i32,
        bottom: y + total_h.ceil() as i32,
    };
    // The glass is taken before the menu is on screen.
    let glass = backdrop::capture(r, mon, scale, None).map(|b| (b, x, y));

    register_class();
    let hwnd = unsafe {
        CreateWindowExW(
            WS_EX_NOREDIRECTIONBITMAP | WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
            WideStr::new(CLASS).pcwstr(),
            WideStr::new("kraken menu").pcwstr(),
            WS_POPUP,
            r.left,
            r.top,
            r.right - r.left,
            r.bottom - r.top,
            None,
            None,
            GetModuleHandleW(None).ok().map(|h| h.into()),
            None,
        )
    };
    let Ok(hwnd) = hwnd else { return None };
    let opened = (|| -> Result<Open> {
        let ctx = gpu::context(gpu)?;
        let win = WindowTarget::new(gpu, hwnd, w as u32, total_h.ceil() as u32)?;
        let mut icon_bmps = Vec::new();
        for e in &entries {
            icon_bmps.push(match e {
                Entry::Item {
                    icon: Some(img), ..
                } => {
                    let mut img = icons::resize(img, s.icon.round() as usize);
                    gpu::premultiply(&mut img);
                    Some(upload(&ctx, img.w, img.h, &img.px)?)
                }
                _ => None,
            });
        }
        let geometry = outline(&ctx, w, panel_h, arrow_x, &s)?;
        Ok(Open {
            entries,
            rows,
            layouts,
            icons: icon_bmps,
            hover: None,
            chosen: None,
            done: false,
            tracking: false,
            w,
            panel_h,
            s,
            look,
            ctx,
            win,
            glass,
            glass_bmp: None,
            geometry,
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
    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = SetForegroundWindow(hwnd);
    }

    // Wait for a choice, like TrackPopupMenu does.
    let mut msg = MSG::default();
    loop {
        let done = OPEN.with(|o| o.borrow().as_ref().is_none_or(|m| m.done));
        if done {
            break;
        }
        let got = unsafe { GetMessageW(&mut msg, None, 0, 0) };
        if got.0 <= 0 {
            unsafe { PostQuitMessage(msg.wParam.0 as i32) };
            break;
        }
        unsafe {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    let chosen = OPEN.with(|o| o.borrow_mut().take().and_then(|m| m.chosen));
    unsafe {
        let _ = DestroyWindow(hwnd);
    }
    chosen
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

/// The panel with the arrow under it, as one shape (so the border goes around the arrow).
fn outline(
    ctx: &ID2D1DeviceContext,
    w: f32,
    h: f32,
    ax: f32,
    s: &Sizes,
) -> Result<ID2D1PathGeometry> {
    unsafe {
        let factory = ctx.GetFactory()?;
        let path = factory.CreatePathGeometry()?;
        let sink = path.Open()?;
        let (l, t, r, b) = (0.5, 0.5, w - 0.5, h - 0.5);
        let rad = s.radius;
        let ax = ax.clamp(rad + s.arrow_w / 2.0 + 1.0, w - rad - s.arrow_w / 2.0 - 1.0);
        let p = |x: f32, y: f32| Vector2 { x, y };
        let arc = |x: f32, y: f32| D2D1_ARC_SEGMENT {
            point: p(x, y),
            size: D2D_SIZE_F {
                width: rad,
                height: rad,
            },
            rotationAngle: 0.0,
            sweepDirection: D2D1_SWEEP_DIRECTION_CLOCKWISE,
            arcSize: D2D1_ARC_SIZE_SMALL,
        };
        sink.BeginFigure(p(l + rad, t), D2D1_FIGURE_BEGIN_FILLED);
        sink.AddLine(p(r - rad, t));
        sink.AddArc(&arc(r, t + rad));
        sink.AddLine(p(r, b - rad));
        sink.AddArc(&arc(r - rad, b));
        sink.AddLine(p(ax + s.arrow_w / 2.0, b));
        sink.AddLine(p(ax, b + s.arrow_h));
        sink.AddLine(p(ax - s.arrow_w / 2.0, b));
        sink.AddLine(p(l + rad, b));
        sink.AddArc(&arc(l, b - rad));
        sink.AddLine(p(l, t + rad));
        sink.AddArc(&arc(l + rad, t));
        sink.EndFigure(D2D1_FIGURE_END_CLOSED);
        sink.Close()?;
        Ok(path)
    }
}

fn redraw() {
    OPEN.with(|o| {
        let mut o = o.borrow_mut();
        let Some(m) = o.as_mut() else { return };
        let ctx = m.ctx.clone();
        let (w, h) = (m.w as u32, (m.panel_h + m.s.arrow_h).ceil() as u32);
        let Open {
            win,
            glass,
            glass_bmp,
            geometry,
            entries,
            rows,
            layouts,
            icons,
            hover,
            look,
            s,
            w: mw,
            ..
        } = m;
        let _ = win.frame(&ctx, w, h, || unsafe {
            ctx.Clear(Some(&color([0, 0, 0], 0.0)));
            // Dark outer line, then the glass and the veil, then the light border.
            ctx.DrawGeometry(&*geometry, &solid(&ctx, [0, 0, 0], 0.45)?, 2.0, None);
            if let Some((b, wx, wy)) = glass.as_ref() {
                if glass_bmp.is_none() {
                    *glass_bmp = Some(upload(&ctx, b.w, b.h, &b.px)?);
                }
                if let Some(bmp) = glass_bmp.as_ref() {
                    let bp = D2D1_BITMAP_BRUSH_PROPERTIES1 {
                        extendModeX: D2D1_EXTEND_MODE_CLAMP,
                        extendModeY: D2D1_EXTEND_MODE_CLAMP,
                        interpolationMode: D2D1_INTERPOLATION_MODE_LINEAR,
                    };
                    let brush = ctx.CreateBitmapBrush(bmp, Some(&bp), None)?;
                    let f = b.factor as f32;
                    brush.SetTransform(&Matrix3x2 {
                        m11: f,
                        m12: 0.0,
                        m21: 0.0,
                        m22: f,
                        m31: (b.left - wx) as f32,
                        m32: (b.top - wy) as f32,
                    });
                    ctx.FillGeometry(&*geometry, &brush, None);
                }
            }
            ctx.FillGeometry(&*geometry, &solid(&ctx, look.veil, look.veil_alpha)?, None);
            ctx.DrawGeometry(
                &*geometry,
                &solid(&ctx, [255, 255, 255], 50.0 / 255.0)?,
                1.0,
                None,
            );

            for (i, e) in entries.iter().enumerate() {
                let (top, rh) = rows[i];
                match e {
                    Entry::Separator => {
                        let y = (top + rh / 2.0).floor() + 0.5;
                        ctx.DrawLine(
                            Vector2 { x: s.pad_x, y },
                            Vector2 {
                                x: *mw - s.pad_x,
                                y,
                            },
                            &solid(&ctx, look.line, look.line_alpha)?,
                            1.0,
                            None,
                        );
                    }
                    _ => {
                        let enabled = match e {
                            Entry::Item { enabled, .. } => *enabled,
                            _ => false,
                        };
                        if *hover == Some(i) && enabled {
                            let hl = D2D1_ROUNDED_RECT {
                                rect: rect(5.0, top, *mw - 10.0, rh),
                                radiusX: 4.0,
                                radiusY: 4.0,
                            };
                            ctx.FillRoundedRectangle(
                                &hl,
                                &solid(&ctx, look.text, look.hover_alpha)?,
                            );
                        }
                        let mut x = s.pad_x;
                        if let Some(bmp) = icons[i].as_ref() {
                            let iy = top + (rh - s.icon) / 2.0;
                            ctx.DrawBitmap(
                                bmp,
                                Some(&rect(x, iy, s.icon, s.icon)),
                                1.0,
                                D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC,
                                None,
                                None,
                            );
                            x += s.icon + s.icon_gap;
                        }
                        let col = match e {
                            Entry::Title(_) => look.text,
                            Entry::Label(_) => look.grey,
                            _ if enabled => look.text,
                            _ => look.grey,
                        };
                        if let Some(l) = layouts[i].as_ref() {
                            ctx.DrawTextLayout(
                                Vector2 { x, y: top },
                                l,
                                &solid(&ctx, col, 1.0)?,
                                D2D1_DRAW_TEXT_OPTIONS_NONE,
                            );
                        }
                    }
                }
            }
            Ok(())
        });
    });
}

/// Line under the point (window coordinates), if it can be chosen.
fn item_at(m: &Open, y: f32) -> Option<usize> {
    m.rows
        .iter()
        .position(|&(top, h)| y >= top && y < top + h)
        .filter(|&i| matches!(m.entries[i], Entry::Item { enabled: true, .. }))
}

fn choose(i: Option<usize>) {
    OPEN.with(|o| {
        if let Some(m) = o.borrow_mut().as_mut() {
            m.chosen = i.and_then(|i| match m.entries[i] {
                Entry::Item {
                    id, enabled: true, ..
                } => Some(id),
                _ => None,
            });
            m.done = true;
        }
    });
}

/// Moves the keyboard highlight up or down to the next item that can be chosen.
fn step(dir: i32) {
    OPEN.with(|o| {
        if let Some(m) = o.borrow_mut().as_mut() {
            let n = m.entries.len() as i32;
            let mut i = m.hover.map_or(if dir > 0 { -1 } else { n }, |h| h as i32);
            for _ in 0..n {
                i = (i + dir).rem_euclid(n);
                if matches!(m.entries[i as usize], Entry::Item { enabled: true, .. }) {
                    m.hover = Some(i as usize);
                    break;
                }
            }
        }
    });
    redraw();
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let y = ((lp.0 >> 16) & 0xFFFF) as i16 as f32;
    match msg {
        WM_MOUSEACTIVATE => LRESULT(MA_ACTIVATE as isize),
        WM_MOUSEMOVE => {
            let changed = OPEN.with(|o| {
                let mut o = o.borrow_mut();
                let m = o.as_mut()?;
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
                let h = if y < m.panel_h { item_at(m, y) } else { None };
                let changed = h != m.hover;
                m.hover = h;
                Some(changed)
            });
            if changed == Some(true) {
                redraw();
            }
            LRESULT(0)
        }
        WM_MOUSELEAVE => {
            OPEN.with(|o| {
                if let Some(m) = o.borrow_mut().as_mut() {
                    m.tracking = false;
                    m.hover = None;
                }
            });
            redraw();
            LRESULT(0)
        }
        WM_LBUTTONUP | WM_RBUTTONUP => {
            let i = OPEN.with(|o| o.borrow().as_ref().and_then(|m| item_at(m, y)));
            // A click on a title, label or line keeps the menu open.
            if i.is_some() {
                choose(i);
            }
            LRESULT(0)
        }
        WM_KEYDOWN => {
            match wp.0 as u16 {
                k if k == VK_ESCAPE.0 => choose(None),
                k if k == VK_UP.0 => step(-1),
                k if k == VK_DOWN.0 => step(1),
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
