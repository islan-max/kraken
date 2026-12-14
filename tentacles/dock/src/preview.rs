//! Live window previews above a dock icon: one small window per app window, each showing a
//! DWM thumbnail with Windows 11 rounded corners and a light border. No title, no blur.
//! Click brings that window forward; middle click closes it.

use std::cell::RefCell;

use kraken_core::win::WideStr;
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{
    DWM_THUMBNAIL_PROPERTIES, DWM_TNP_RECTDESTINATION, DWM_TNP_SOURCECLIENTAREAONLY,
    DWM_TNP_VISIBLE, DWMWA_BORDER_COLOR, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND,
    DwmQueryThumbnailSourceSize, DwmRegisterThumbnail, DwmSetWindowAttribute,
    DwmUnregisterThumbnail, DwmUpdateThumbnailProperties,
};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BeginPaint, CreateSolidBrush, DIB_RGB_COLORS, EndPaint,
    FillRect, PAINTSTRUCT, SetDIBitsToDevice,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::actions;
use crate::icons::Image;

const CLASS: &str = "KrakenPreview";

struct Item {
    win: HWND,
    source: HWND,
    thumb: Option<isize>,
    icon: Option<Image>,
    rect: RECT,
}

struct Shown {
    key: (isize, usize),
    items: Vec<Item>,
}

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

/// Shows previews of `windows` centered above `anchor_x`, with their bottom at `bottom`.
#[allow(clippy::too_many_arguments)]
pub fn show(
    key: (isize, usize),
    windows: &[HWND],
    icon: &Image,
    anchor_x: i32,
    bottom: i32,
    monitor: RECT,
    scale: f32,
) {
    hide();
    let class = WideStr::new(CLASS);
    let max_h = (110.0 * scale) as i32;
    let max_w = (190.0 * scale) as i32;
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
            let border = COLORREF(0x00F0_F0F0);
            let _ =
                DwmSetWindowAttribute(win, DWMWA_BORDER_COLOR, &border as *const _ as *const _, 4);
        }
        let minimized = unsafe { IsIconic(source) }.as_bool();
        let (mut thumb, mut src_size) = (None, (16, 10));
        if !minimized && let Ok(t) = unsafe { DwmRegisterThumbnail(win, source) } {
            if let Ok(sz) = unsafe { DwmQueryThumbnailSourceSize(t) }
                && sz.cx > 0
                && sz.cy > 0
            {
                src_size = (sz.cx, sz.cy);
            }
            thumb = Some(t);
        }
        // Fit the source inside max_w × max_h keeping its shape.
        let (sw, sh) = (src_size.0 as f32, src_size.1 as f32);
        let k = (max_w as f32 / sw).min(max_h as f32 / sh);
        let (w, h) = ((sw * k).round() as i32, (sh * k).round() as i32);
        items.push(Item {
            win,
            source,
            thumb,
            icon: thumb.is_none().then(|| icon.clone()),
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
    let mut x = (anchor_x - total / 2).clamp(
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
            if let Some(t) = it.thumb {
                let props = DWM_THUMBNAIL_PROPERTIES {
                    dwFlags: DWM_TNP_RECTDESTINATION
                        | DWM_TNP_VISIBLE
                        | DWM_TNP_SOURCECLIENTAREAONLY,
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
                let _ = DwmUpdateThumbnailProperties(t, &props);
            }
            let _ = ShowWindow(it.win, SW_SHOWNOACTIVATE);
        }
    }
    SHOWN.with(|s| *s.borrow_mut() = Some(Shown { key, items }));
}

pub fn hide() {
    let old = SHOWN.with(|s| s.borrow_mut().take());
    if let Some(old) = old {
        for it in old.items {
            unsafe {
                if let Some(t) = it.thumb {
                    let _ = DwmUnregisterThumbnail(t);
                }
                let _ = DestroyWindow(it.win);
            }
        }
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

/// Minimized windows have no live picture: show the app icon in the middle instead.
fn paint_icon(win: HWND) {
    SHOWN.with(|s| {
        let s = s.borrow();
        let Some(it) = s
            .as_ref()
            .and_then(|x| x.items.iter().find(|i| i.win == win))
        else {
            return;
        };
        let Some(img) = &it.icon else { return };
        // Premultiply over the dark background so the edges stay smooth.
        let bg = [0x1C, 0x1D, 0x20];
        let px: Vec<u8> = img
            .px
            .chunks(4)
            .flat_map(|p| {
                let a = p[3] as u32;
                let c = |i: usize| ((p[i] as u32 * a + bg[i] as u32 * (255 - a)) / 255) as u8;
                [c(0), c(1), c(2), 255]
            })
            .collect();
        let bi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: img.w as i32,
                biHeight: -(img.h as i32),
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let (w, h) = (it.rect.right - it.rect.left, it.rect.bottom - it.rect.top);
        unsafe {
            let mut ps = PAINTSTRUCT::default();
            let dc = BeginPaint(win, &mut ps);
            let brush = CreateSolidBrush(COLORREF(0x0020_1D1C));
            FillRect(
                dc,
                &RECT {
                    left: 0,
                    top: 0,
                    right: w,
                    bottom: h,
                },
                brush,
            );
            let _ = windows::Win32::Graphics::Gdi::DeleteObject(brush.into());
            SetDIBitsToDevice(
                dc,
                (w - img.w as i32) / 2,
                (h - img.h as i32) / 2,
                img.w as u32,
                img.h as u32,
                0,
                0,
                0,
                img.h as u32,
                px.as_ptr() as *const _,
                &bi,
                DIB_RGB_COLORS,
            );
            let _ = EndPaint(win, &ps);
        }
    });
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
        WM_PAINT => {
            paint_icon(hwnd);
            unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
        }
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        _ => unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
}
