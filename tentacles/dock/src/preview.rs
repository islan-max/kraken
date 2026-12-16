//! Live window previews above a dock icon: only the pictures of the windows, floating side by
//! side with round corners, a soft shadow and a thin line almost as clear as glass. Size and
//! distance come from MyDockFinder, made bigger on request; its blurred bottom with the window's
//! name is left out on purpose. Click brings that window forward; middle click closes it.

use std::cell::RefCell;

use kraken_core::config::Size;
use kraken_core::info;
use kraken_core::win::WideStr;
use windows::Win32::Foundation::{HMODULE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Direct2D::{D2D1_INTERPOLATION_MODE_LINEAR, D2D1_ROUNDED_RECT};
use windows::Win32::Graphics::DirectComposition::{
    DCOMPOSITION_BORDER_MODE_SOFT, IDCompositionVisual,
};
use windows::Win32::Graphics::Dwm::{
    DWM_THUMBNAIL_PROPERTIES, DWM_TNP_RECTDESTINATION, DWM_TNP_SOURCECLIENTAREAONLY,
    DWM_TNP_VISIBLE, DwmQueryThumbnailSourceSize, DwmRegisterThumbnail, DwmUnregisterThumbnail,
    DwmUpdateThumbnailProperties,
};
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress, LoadLibraryW};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{HRESULT, Interface, PCSTR, Result};
use windows_numerics::Matrix3x2;

use crate::actions;
use crate::gpu::{self, Gpu, WindowTarget, color, rect, solid, upload};

const CLASS: &str = "KrakenPreview";

struct Item {
    source: HWND,
    /// Where it is on screen.
    rect: RECT,
    thumb: isize,
    /// Shows the thumbnail with our corners.
    _visual: Option<IDCompositionVisual>,
}

struct Shown {
    key: (isize, usize),
    hwnd: HWND,
    win: WindowTarget,
    items: Vec<Item>,
    /// Its place on screen, and the point it grows from (inside the window).
    at: (i32, i32),
    pivot: (f32, f32),
    scale: f32,
    /// 0 = invisible, 1 = whole.
    shown: f32,
    /// How far to the side it starts (or ends): the next preview slides in from the last one.
    aside: f32,
}

impl Shown {
    /// Puts it where it should be at this point of the animation.
    fn pose(&self) {
        let e = 1.0 - (1.0 - self.shown).powi(3);
        let left = 1.0 - e;
        // Coming from another icon it only slides; otherwise it grows out of the dock.
        let (dx, dy, size) = if self.aside != 0.0 {
            (self.aside * left, 0.0, 1.0)
        } else {
            (0.0, RISE * self.scale * left, 1.0 - SHRINK * left)
        };
        unsafe {
            let _ = SetWindowPos(
                self.hwnd,
                None,
                self.at.0 + dx.round() as i32,
                self.at.1 + dy.round() as i32,
                0,
                0,
                SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOZORDER | SWP_NOREDRAW,
            );
            let _ = self.win.visual.SetTransform2(&Matrix3x2 {
                m11: size,
                m12: 0.0,
                m21: 0.0,
                m22: size,
                m31: self.pivot.0 * (1.0 - size),
                m32: self.pivot.1 * (1.0 - size),
            });
        }
        self.win.place(e, 0.0);
    }
}

// Sizes at 100%. MyDockFinder at 125%: 186 px high, 24 px over the dock. The user asked for 20%
// more, then 5% more.
const HEIGHT: f32 = 186.0 * 1.2 * 1.05 / 1.25;

fn height() -> f32 {
    HEIGHT
        * match crate::settings::get().dock.preview_size {
            Size::Small => 0.75,
            Size::Medium => 1.0,
            Size::Large => 1.3,
        }
}

const ABOVE: f32 = 24.0 / 1.25;
/// Very wide windows get lower instead of taking the whole screen.
const MAX_RATIO: f32 = 2.2;
/// What Windows does (8) and 7.5% more, as the user asked.
const RADIUS: f32 = 8.0 * 1.075;
const GAP: f32 = 10.0;
const LINE: f32 = 1.0;
const LINE_ALPHA: f32 = 0.1;
/// Room around the pictures for the shadow.
const SHADOW: f32 = 18.0;
/// The shadow is blurred anyway: it is made this many times smaller.
const SHADOW_SHRINK: f32 = 4.0;
/// Seconds to come in and to go away.
const IN_SECS: f32 = 0.2;
const OUT_SECS: f32 = 0.14;
/// It comes up this many pixels, and this much smaller, out of the dock.
const RISE: f32 = 12.0;
const SHRINK: f32 = 0.07;
/// The most it slides sideways when going from one icon to the next.
const SLIDE: f32 = 56.0;

thread_local! {
    static SHOWN: RefCell<Option<Shown>> = const { RefCell::new(None) };
    /// On their way out; they take no clicks.
    static LEAVING: RefCell<Vec<Shown>> = const { RefCell::new(Vec::new()) };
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
            ..Default::default()
        };
        RegisterClassExW(&wc);
    }
}

/// Which previews are on screen: (dock window, icon index).
pub fn shown_key() -> Option<(isize, usize)> {
    SHOWN.with(|s| s.borrow().as_ref().map(|x| x.key))
}

fn inside(r: &RECT, pt: POINT) -> bool {
    pt.x >= r.left && pt.x < r.right && pt.y >= r.top && pt.y < r.bottom
}

/// True when the point is over one of the previews.
pub fn contains(pt: POINT) -> bool {
    source_at(pt).is_some()
}

fn source_at(pt: POINT) -> Option<HWND> {
    SHOWN.with(|s| {
        let s = s.borrow();
        let item = s.as_ref()?.items.iter().find(|i| inside(&i.rect, pt))?;
        Some(item.source)
    })
}

fn around(items: &[Item]) -> Option<RECT> {
    let first = items.first()?.rect;
    Some(items.iter().fold(first, |a, i| RECT {
        left: a.left.min(i.rect.left),
        top: a.top.min(i.rect.top),
        right: a.right.max(i.rect.right),
        bottom: a.bottom.max(i.rect.bottom),
    }))
}

/// Bounding box of all previews (None when there are none).
pub fn bounds() -> Option<RECT> {
    SHOWN.with(|s| around(&s.borrow().as_ref()?.items))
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
    let old = SHOWN.with(|s| s.borrow_mut().take());
    match build(gpu, windows, anchor, monitor, scale) {
        Ok(Some((hwnd, win, items))) => {
            let all = around(&items).unwrap_or_default();
            let margin = (SHADOW * scale).ceil() as i32;
            let centre = |r: &RECT| (r.left + r.right) as f32 / 2.0;
            let aside = old
                .as_ref()
                .and_then(|o| around(&o.items))
                .map_or(0.0, |r| centre(&r) - centre(&all))
                .clamp(-SLIDE * scale, SLIDE * scale);
            if let Some(mut o) = old {
                o.aside = -aside;
                LEAVING.with(|l| l.borrow_mut().push(o));
            }
            let new = Shown {
                key,
                hwnd,
                win,
                items,
                at: (all.left - margin, all.top - margin),
                pivot: (
                    (anchor.0 - all.left + margin) as f32,
                    (all.bottom - all.top + margin) as f32,
                ),
                scale,
                shown: 0.0,
                aside,
            };
            new.pose();
            unsafe {
                let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            }
            SHOWN.with(|s| *s.borrow_mut() = Some(new));
        }
        Ok(None) => leave(old),
        Err(e) => {
            leave(old);
            info!("barra de tarefas: sem miniatura ({e})");
        }
    }
}

type Built = (HWND, WindowTarget, Vec<Item>);

fn build(
    gpu: &Gpu,
    windows: &[HWND],
    anchor: (i32, i32),
    monitor: RECT,
    scale: f32,
) -> Result<Option<Built>> {
    let hwnd = unsafe {
        CreateWindowExW(
            WS_EX_NOREDIRECTIONBITMAP | WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE,
            WideStr::new(CLASS).pcwstr(),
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
        )?
    };
    let mut items = measure(hwnd, windows, scale);
    line_up(&mut items, anchor, monitor, scale);
    let Some(all) = around(&items) else {
        unsafe { DestroyWindow(hwnd)? };
        return Ok(None);
    };
    let margin = (SHADOW * scale).ceil() as i32;
    let (left, top) = (all.left - margin, all.top - margin);
    let (w, h) = (all.right + margin - left, all.bottom + margin - top);
    let win = (|| {
        unsafe {
            SetWindowPos(
                hwnd,
                Some(HWND_TOPMOST),
                left,
                top,
                w,
                h,
                SWP_NOACTIVATE | SWP_NOREDRAW,
            )?;
        }
        let mut win = WindowTarget::new(gpu, hwnd, w as u32, h as u32)?;
        draw_around(gpu, &mut win, &items, (left, top), (w, h), scale)?;
        for it in &mut items {
            attach(hwnd, &win, it, (left, top), scale)?;
        }
        Ok(win)
    })();
    match win {
        Ok(win) => Ok(Some((hwnd, win, items))),
        Err(e) => {
            discard(hwnd, &items);
            Err(e)
        }
    }
}

/// Size of each preview, keeping the shape of its window. Minimized windows work too: Windows
/// keeps their last picture.
fn measure(hwnd: HWND, windows: &[HWND], scale: f32) -> Vec<Item> {
    let (max_w, max_h) = (height() * MAX_RATIO * scale, height() * scale);
    windows
        .iter()
        .filter_map(|&source| {
            let thumb = unsafe { DwmRegisterThumbnail(hwnd, source) }.ok()?;
            let (sw, sh) = unsafe { DwmQueryThumbnailSourceSize(thumb) }
                .ok()
                .filter(|s| s.cx > 0 && s.cy > 0)
                .map_or((16.0, 10.0), |s| (s.cx as f32, s.cy as f32));
            let k = (max_w / sw).min(max_h / sh);
            Some(Item {
                source,
                rect: RECT {
                    right: (sw * k).round() as i32,
                    bottom: (sh * k).round() as i32,
                    ..Default::default()
                },
                thumb,
                _visual: None,
            })
        })
        .collect()
}

/// Side by side, centred on the icon, kept inside the monitor.
fn line_up(items: &mut [Item], anchor: (i32, i32), monitor: RECT, scale: f32) {
    let gap = (GAP * scale) as i32;
    let bottom = anchor.1 - (ABOVE * scale).round() as i32;
    let total: i32 =
        items.iter().map(|i| i.rect.right).sum::<i32>() + gap * (items.len() as i32 - 1);
    let first = monitor.left + gap;
    let mut x = (anchor.0 - total / 2).clamp(first, (monitor.right - gap - total).max(first));
    for it in items {
        let (w, h) = (it.rect.right, it.rect.bottom);
        it.rect = RECT {
            left: x,
            top: bottom - h,
            right: x + w,
            bottom,
        };
        x += w + gap;
    }
}

/// Draws what is around the pictures: the shadow and the thin line.
fn draw_around(
    gpu: &Gpu,
    win: &mut WindowTarget,
    items: &[Item],
    origin: (i32, i32),
    size: (i32, i32),
    scale: f32,
) -> Result<()> {
    let ctx = gpu::context(gpu)?;
    let (radius, spread) = (RADIUS * scale, (SHADOW * scale).ceil());
    let small = |v: f32| (v / SHADOW_SHRINK).round().max(1.0) as usize;
    win.frame(&ctx, size.0 as u32, size.1 as u32, || unsafe {
        ctx.Clear(Some(&color([0, 0, 0], 0.0)));
        let line = solid(&ctx, [255, 255, 255], LINE_ALPHA)?;
        for it in items {
            let (x, y) = (
                (it.rect.left - origin.0) as f32,
                (it.rect.top - origin.1) as f32,
            );
            let (w, h) = (
                (it.rect.right - it.rect.left) as f32,
                (it.rect.bottom - it.rect.top) as f32,
            );
            let (pw, ph) = (w + 2.0 * spread, h + 2.0 * spread);
            let (sw, sh) = (small(pw), small(ph));
            let px = gpu::shadow_pixels(sw, sh, small(spread), radius / SHADOW_SHRINK);
            ctx.DrawBitmap(
                &upload(&ctx, sw, sh, &px)?,
                Some(&rect(x - spread, y - spread, pw, ph)),
                1.0,
                D2D1_INTERPOLATION_MODE_LINEAR,
                None,
                None,
            );
            // Right outside the picture, so it never covers the window.
            let t = (LINE * scale).max(1.0);
            let edge = D2D1_ROUNDED_RECT {
                rect: rect(x - t / 2.0, y - t / 2.0, w + t, h + t),
                radiusX: radius + t / 2.0,
                radiusY: radius + t / 2.0,
            };
            ctx.DrawRoundedRectangle(&edge, &line, t, None);
        }
        Ok(())
    })
}

fn thumbnail_props(r: RECT) -> DWM_THUMBNAIL_PROPERTIES {
    DWM_THUMBNAIL_PROPERTIES {
        dwFlags: DWM_TNP_RECTDESTINATION | DWM_TNP_VISIBLE | DWM_TNP_SOURCECLIENTAREAONLY,
        rcDestination: r,
        fVisible: true.into(),
        fSourceClientAreaOnly: false.into(),
        ..Default::default()
    }
}

/// `DwmpCreateSharedThumbnailVisual`: the thumbnail as a visual of ours, which can be cut with
/// any corner. Not documented; Windows' own Alt+Tab uses it.
type SharedThumbnail = unsafe extern "system" fn(
    HWND,
    HWND,
    u32,
    *const DWM_THUMBNAIL_PROPERTIES,
    *mut core::ffi::c_void,
    *mut *mut core::ffi::c_void,
    *mut isize,
) -> HRESULT;

fn shared_thumbnail() -> Option<SharedThumbnail> {
    unsafe {
        let dwm: HMODULE = LoadLibraryW(windows::core::w!("dwmapi.dll")).ok()?;
        let f = GetProcAddress(dwm, PCSTR(147 as *const u8))?;
        Some(std::mem::transmute::<
            unsafe extern "system" fn() -> isize,
            SharedThumbnail,
        >(f))
    }
}

/// Puts the live picture of a window in its place.
fn attach(
    hwnd: HWND,
    win: &WindowTarget,
    it: &mut Item,
    origin: (i32, i32),
    scale: f32,
) -> Result<()> {
    let (x, y) = (it.rect.left - origin.0, it.rect.top - origin.1);
    let (w, h) = (it.rect.right - it.rect.left, it.rect.bottom - it.rect.top);
    let round = || -> Option<(IDCompositionVisual, isize)> {
        let create = shared_thumbnail()?;
        let props = thumbnail_props(RECT {
            right: w,
            bottom: h,
            ..Default::default()
        });
        let (mut raw, mut thumb) = (std::ptr::null_mut(), 0);
        unsafe {
            let made = create(
                hwnd,
                it.source,
                2,
                &props,
                win.dcomp.as_raw(),
                &mut raw,
                &mut thumb,
            );
            if made.is_err() || raw.is_null() {
                return None;
            }
            let picture = IDCompositionVisual::from_raw(raw);
            let placed = (|| -> Result<IDCompositionVisual> {
                let clip = win.dcomp.CreateRectangleClip()?;
                clip.SetLeft2(0.0)?;
                clip.SetTop2(0.0)?;
                clip.SetRight2(w as f32)?;
                clip.SetBottom2(h as f32)?;
                let r = RADIUS * scale;
                clip.SetTopLeftRadiusX2(r)?;
                clip.SetTopLeftRadiusY2(r)?;
                clip.SetTopRightRadiusX2(r)?;
                clip.SetTopRightRadiusY2(r)?;
                clip.SetBottomLeftRadiusX2(r)?;
                clip.SetBottomLeftRadiusY2(r)?;
                clip.SetBottomRightRadiusX2(r)?;
                clip.SetBottomRightRadiusY2(r)?;
                let frame = win.dcomp.CreateVisual()?;
                frame.SetOffsetX2(x as f32)?;
                frame.SetOffsetY2(y as f32)?;
                frame.SetClip(&clip)?;
                // Smooth corners instead of steps.
                frame.SetBorderMode(DCOMPOSITION_BORDER_MODE_SOFT)?;
                frame.AddVisual(&picture, false, None)?;
                win.visual.AddVisual(&frame, true, None)?;
                Ok(frame)
            })();
            match placed {
                Ok(v) => Some((v, thumb)),
                Err(_) => {
                    let _ = DwmUnregisterThumbnail(thumb);
                    None
                }
            }
        }
    };
    if let Some((visual, thumb)) = round() {
        unsafe {
            let _ = DwmUnregisterThumbnail(it.thumb);
        }
        it.thumb = thumb;
        it._visual = Some(visual);
        return Ok(());
    }
    // Without it, the normal thumbnail, with square corners.
    let props = thumbnail_props(RECT {
        left: x,
        top: y,
        right: x + w,
        bottom: y + h,
    });
    unsafe { DwmUpdateThumbnailProperties(it.thumb, &props) }
}

/// Moves what is coming in and going out; true while something moves.
pub fn step(dt: f32) -> bool {
    let coming = SHOWN.with(|s| {
        let mut s = s.borrow_mut();
        let Some(x) = s.as_mut().filter(|x| x.shown < 1.0) else {
            return false;
        };
        x.shown = (x.shown + dt / IN_SECS).min(1.0);
        x.pose();
        true
    });
    let gone: Vec<Shown> = LEAVING.with(|l| {
        let mut l = l.borrow_mut();
        for x in l.iter_mut() {
            x.shown = (x.shown - dt / OUT_SECS).max(0.0);
            x.pose();
        }
        l.extract_if(.., |x| x.shown == 0.0).collect()
    });
    for x in gone {
        discard(x.hwnd, &x.items);
    }
    coming || LEAVING.with(|l| !l.borrow().is_empty())
}

fn leave(x: Option<Shown>) {
    if let Some(mut x) = x {
        x.aside = 0.0;
        LEAVING.with(|l| l.borrow_mut().push(x));
        crate::start_anim();
    }
}

fn discard(hwnd: HWND, items: &[Item]) {
    unsafe {
        for it in items {
            let _ = DwmUnregisterThumbnail(it.thumb);
        }
        let _ = DestroyWindow(hwnd);
    }
}

/// Lets the previews go away softly.
pub fn hide() {
    leave(SHOWN.with(|s| s.borrow_mut().take()));
}

/// Takes everything off the screen at once.
pub fn close() {
    let shown = SHOWN.with(|s| s.borrow_mut().take());
    let leaving = LEAVING.with(|l| std::mem::take(&mut *l.borrow_mut()));
    for x in shown.into_iter().chain(leaving) {
        discard(x.hwnd, &x.items);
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
        close();
    }
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_LBUTTONUP | WM_MBUTTONUP => {
            let mut r = RECT::default();
            unsafe {
                let _ = GetWindowRect(hwnd, &mut r);
            }
            let source = source_at(POINT {
                x: r.left + (lp.0 & 0xFFFF) as i16 as i32,
                y: r.top + ((lp.0 >> 16) & 0xFFFF) as i16 as i32,
            });
            hide();
            if let Some(source) = source {
                if msg == WM_LBUTTONUP {
                    actions::focus(source);
                } else {
                    unsafe {
                        let _ = PostMessageW(Some(source), WM_CLOSE, WPARAM(0), LPARAM(0));
                    }
                }
            }
            LRESULT(0)
        }
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        _ => unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
}
