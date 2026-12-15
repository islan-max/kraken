//! Live window previews above a dock icon: one small window per app window, each showing a
//! DWM thumbnail with the Windows 11 rounded corners and shadow. Size and distance measured on
//! MyDockFinder, then 20% bigger; its blurred bottom with the window's name is left out on
//! purpose. A thin line almost as clear as glass goes around, like the dock's.
//! Click brings that window forward; middle click closes it.

use std::cell::RefCell;

use kraken_core::win::WideStr;
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Direct2D::D2D1_ROUNDED_RECT;
use windows::Win32::Graphics::Dwm::{
    DWM_THUMBNAIL_PROPERTIES, DWM_TNP_RECTDESTINATION, DWM_TNP_SOURCECLIENTAREAONLY,
    DWM_TNP_VISIBLE, DWMWA_BORDER_COLOR, DWMWA_COLOR_NONE, DWMWA_WINDOW_CORNER_PREFERENCE,
    DWMWCP_ROUND, DwmQueryThumbnailSourceSize, DwmRegisterThumbnail, DwmSetWindowAttribute,
    DwmUnregisterThumbnail, DwmUpdateThumbnailProperties,
};
use windows::Win32::Graphics::Gdi::CreateSolidBrush;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::actions;
use crate::gpu::{self, Gpu, WindowTarget, color, rect, solid};

const CLASS: &str = "KrakenPreview";

struct Item {
    win: HWND,
    source: HWND,
    thumb: isize,
    rect: RECT,
}

struct Shown {
    key: (isize, usize),
    items: Vec<Item>,
    /// Window over all of them with the thin line (a thumbnail covers its own window).
    line: Option<(HWND, WindowTarget)>,
}

/// MyDockFinder shows them 186 px high, 24 px over the dock, both at 125%.
const HEIGHT: f32 = 186.0 * 1.2 / 1.25;
const ABOVE: f32 = 24.0 / 1.25;
/// Very wide windows get lower instead of taking the whole screen.
const MAX_RATIO: f32 = 2.2;
const LINE_ALPHA: f32 = 0.08;

thread_local! {
    static SHOWN: RefCell<Option<Shown>> = const { RefCell::new(None) };
}

pub fn register_class() {
    let name = WideStr::new(CLASS);
    unsafe {
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(wndproc),
            hInstance: GetModuleHandleW(None).unwrap_or_default().into(),
            lpszClassName: name.pcwstr(),
            hCursor: LoadCursorW(None, IDC_HAND).unwrap_or_default(),
            hbrBackground: CreateSolidBrush(COLORREF(0x0020_1D1C)),
            ..Default::default()
        };
        RegisterClassExW(&wc);
    }
}

/// Which previews are on screen: (dock window, icon index).
pub fn shown_key() -> Option<(isize, usize)> {
    SHOWN.with(|s| s.borrow().as_ref().map(|x| x.key))
}

/// True when the point is over one of the previews.
pub fn contains(pt: POINT) -> bool {
    SHOWN.with(|s| {
        s.borrow().as_ref().is_some_and(|x| {
            x.items.iter().any(|i| {
                pt.x >= i.rect.left
                    && pt.x < i.rect.right
                    && pt.y >= i.rect.top
                    && pt.y < i.rect.bottom
            })
        })
    })
}

/// Bounding box of all previews (empty when none).
pub fn bounds() -> Option<RECT> {
    SHOWN.with(|s| {
        let s = s.borrow();
        let items = &s.as_ref()?.items;
        let first = items.first()?.rect;
        Some(items.iter().fold(first, |a, i| RECT {
            left: a.left.min(i.rect.left),
            top: a.top.min(i.rect.top),
            right: a.right.max(i.rect.right),
            bottom: a.bottom.max(i.rect.bottom),
        }))
    })
}

/// Shows previews of `windows` over `anchor` (centre of the icon, top of the dock).
pub fn show(
    gpu: &Gpu,
    key: (isize, usize),
    windows: &[HWND],
    anchor: (i32, i32),
    monitor: RECT,
    scale: f32,
) {
    hide();
    let class = WideStr::new(CLASS);
    let max_h = (HEIGHT * scale) as i32;
    let max_w = (HEIGHT * MAX_RATIO * scale) as i32;
    let bottom = anchor.1 - (ABOVE * scale).round() as i32;
    let gap = (10.0 * scale) as i32;

    let mut items: Vec<Item> = Vec::new();
    for &source in windows {
        let win = unsafe {
            CreateWindowExW(
                WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE,
                class.pcwstr(),
                None,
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
        let Ok(win) = win else { continue };
        unsafe {
            let round = DWMWCP_ROUND;
            let _ = DwmSetWindowAttribute(
                win,
                DWMWA_WINDOW_CORNER_PREFERENCE,
                &round as *const _ as *const _,
                4,
            );
            let border = COLORREF(DWMWA_COLOR_NONE);
            let _ =
                DwmSetWindowAttribute(win, DWMWA_BORDER_COLOR, &border as *const _ as *const _, 4);
        }
        // Works for minimized windows too: Windows keeps their last picture.
        let Ok(thumb) = (unsafe { DwmRegisterThumbnail(win, source) }) else {
            unsafe {
                let _ = DestroyWindow(win);
            }
            continue;
        };
        let src_size = unsafe { DwmQueryThumbnailSourceSize(thumb) }
            .ok()
            .filter(|s| s.cx > 0 && s.cy > 0)
            .map_or((16, 10), |s| (s.cx, s.cy));
        // Fit the source inside max_w × max_h keeping its shape.
        let (sw, sh) = (src_size.0 as f32, src_size.1 as f32);
        let k = (max_w as f32 / sw).min(max_h as f32 / sh);
        let (w, h) = ((sw * k).round() as i32, (sh * k).round() as i32);
        items.push(Item {
            win,
            source,
            thumb,
            rect: RECT {
                left: 0,
                top: 0,
                right: w,
                bottom: h,
            },
        });
    }
    if items.is_empty() {
        return;
    }

    // Side by side, centered on the icon, kept inside the monitor.
    let total: i32 =
        items.iter().map(|i| i.rect.right).sum::<i32>() + gap * (items.len() as i32 - 1);
    let mut x = (anchor.0 - total / 2).clamp(
        monitor.left + gap,
        (monitor.right - gap - total).max(monitor.left + gap),
    );
    for it in &mut items {
        let (w, h) = (it.rect.right, it.rect.bottom);
        it.rect = RECT {
            left: x,
            top: bottom - h,
            right: x + w,
            bottom,
        };
        x += w + gap;
        unsafe {
            let _ = SetWindowPos(
                it.win,
                Some(HWND_TOPMOST),
                it.rect.left,
                it.rect.top,
                w,
                h,
                SWP_NOACTIVATE,
            );
            let props = DWM_THUMBNAIL_PROPERTIES {
                dwFlags: DWM_TNP_RECTDESTINATION | DWM_TNP_VISIBLE | DWM_TNP_SOURCECLIENTAREAONLY,
                rcDestination: RECT {
                    left: 0,
                    top: 0,
                    right: w,
                    bottom: h,
                },
                fVisible: true.into(),
                fSourceClientAreaOnly: false.into(),
                ..Default::default()
            };
            let _ = DwmUpdateThumbnailProperties(it.thumb, &props);
            let _ = ShowWindow(it.win, SW_SHOWNOACTIVATE);
        }
    }
    let line = draw_line(gpu, &items, scale).ok();
    SHOWN.with(|s| *s.borrow_mut() = Some(Shown { key, items, line }));
}

/// Draws the thin line around every preview, in one window over them that takes no clicks.
fn draw_line(gpu: &Gpu, items: &[Item], scale: f32) -> windows::core::Result<(HWND, WindowTarget)> {
    let all = items.iter().skip(1).fold(items[0].rect, |a, i| RECT {
        left: a.left,
        top: a.top.min(i.rect.top),
        right: i.rect.right,
        bottom: a.bottom,
    });
    let (w, h) = (all.right - all.left, all.bottom - all.top);
    unsafe {
        let hwnd = CreateWindowExW(
            WS_EX_NOREDIRECTIONBITMAP
                | WS_EX_LAYERED
                | WS_EX_TRANSPARENT
                | WS_EX_TOOLWINDOW
                | WS_EX_TOPMOST
                | WS_EX_NOACTIVATE,
            windows::core::w!("Static"),
            None,
            WS_POPUP,
            all.left,
            all.top,
            w,
            h,
            None,
            None,
            GetModuleHandleW(None).ok().map(|h| h.into()),
            None,
        )?;
        let drawn = (|| {
            let ctx = gpu::context(gpu)?;
            let mut win = WindowTarget::new(gpu, hwnd, w as u32, h as u32)?;
            win.frame(&ctx, w as u32, h as u32, || {
                ctx.Clear(Some(&color([0, 0, 0], 0.0)));
                let brush = solid(&ctx, [255, 255, 255], LINE_ALPHA)?;
                // Windows rounds the corners by 8 px at 100%.
                let thick = (1.2 * scale).max(1.0);
                let o = thick / 2.0;
                for it in items {
                    let line = D2D1_ROUNDED_RECT {
                        rect: rect(
                            (it.rect.left - all.left) as f32 + o,
                            (it.rect.top - all.top) as f32 + o,
                            (it.rect.right - it.rect.left) as f32 - thick,
                            (it.rect.bottom - it.rect.top) as f32 - thick,
                        ),
                        radiusX: 8.0 * scale - o,
                        radiusY: 8.0 * scale - o,
                    };
                    ctx.DrawRoundedRectangle(&line, &brush, thick, None);
                }
                Ok(())
            })?;
            Ok(win)
        })();
        match drawn {
            Ok(win) => {
                let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
                Ok((hwnd, win))
            }
            Err(e) => {
                let _ = DestroyWindow(hwnd);
                Err(e)
            }
        }
    }
}

pub fn hide() {
    let old = SHOWN.with(|s| s.borrow_mut().take());
    if let Some(old) = old {
        for it in old.items {
            unsafe {
                let _ = DwmUnregisterThumbnail(it.thumb);
                let _ = DestroyWindow(it.win);
            }
        }
        if let Some((hwnd, win)) = old.line {
            drop(win);
            unsafe {
                let _ = DestroyWindow(hwnd);
            }
        }
    }
}

/// Closes the previews when one of their windows is gone.
pub fn hide_if_closed() {
    let closed = SHOWN.with(|s| {
        s.borrow().as_ref().is_some_and(|x| {
            x.items
                .iter()
                .any(|i| !unsafe { IsWindow(Some(i.source)) }.as_bool())
        })
    });
    if closed {
        hide();
    }
}

fn item_source(win: HWND) -> Option<HWND> {
    SHOWN.with(|s| {
        s.borrow()
            .as_ref()?
            .items
            .iter()
            .find(|i| i.win == win)
            .map(|i| i.source)
    })
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_LBUTTONUP => {
            if let Some(src) = item_source(hwnd) {
                hide();
                actions::focus(src);
            }
            LRESULT(0)
        }
        WM_MBUTTONUP => {
            if let Some(src) = item_source(hwnd) {
                hide();
                unsafe {
                    let _ = PostMessageW(Some(src), WM_CLOSE, WPARAM(0), LPARAM(0));
                }
            }
            LRESULT(0)
        }
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        _ => unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
}
