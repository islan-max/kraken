//! The settings of kraken: a window of its own, open only while it is used.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod accent;
mod app;
mod color;
mod keys;
mod names;
mod sample;
mod shadow;
mod ui;
mod usage;

use std::cell::RefCell;
use std::time::Instant;

use app::{After, App, Page};
use kraken_core::error;
use kraken_core::win::WideStr;
use kraken_dock::glass::{CALM, Composer, Glass, Inner};
use kraken_dock::gpu::{self, Gpu, WindowTarget};
use shadow::Shadow;
use ui::Ui;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{
    DWMNCRP_DISABLED, DWMWA_NCRENDERING_POLICY, DWMWA_USE_IMMERSIVE_DARK_MODE,
    DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DONOTROUND, DwmSetWindowAttribute,
};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, InvalidateRect, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint,
    MonitorFromRect, ScreenToClient, ValidateRect,
};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetDpiForMonitor, MDT_EFFECTIVE_DPI,
    SetProcessDpiAwarenessContext,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    ReleaseCapture, SetCapture, TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent, VK_ESCAPE,
};
use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use windows::Win32::UI::Shell::{FileOpenDialog, FileSaveDialog, IFileDialog, SIGDN_FILESYSPATH};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{Result, w};

/// The version under test does not get in the way of the panel in use.
fn class_name() -> WideStr {
    WideStr::new(if kraken_dock::testing() {
        "KrakenPainelTeste"
    } else {
        "KrakenPainel"
    })
}

const SIZE: (f32, f32) = (860.0, 650.0);
const SMALLEST: (f32, f32) = (780.0, 600.0);
const TIMER: usize = 1;
/// The shadow comes once Windows finished its animation of the window.
const SHADOW_TIMER: usize = 2;
const SHADOW_WAIT: u32 = 220;

struct Window {
    hwnd: HWND,
    scale: f32,
    gpu: Gpu,
    target: WindowTarget,
    /// The window's glass, and the one of the sheet over it.
    glass: Option<(Glass, Inner)>,
    /// Keeps the Windows compositor working for this thread.
    _composer: Option<Composer>,
    ui: Ui,
    app: App,
    shadow: Option<Shadow>,
    /// The shadow is on screen.
    shaded: bool,
    last: Option<Instant>,
    tracking: bool,
}

thread_local! {
    static WINDOW: RefCell<Option<Window>> = const { RefCell::new(None) };
}

fn with<R>(f: impl FnOnce(&mut Window) -> R) -> Option<R> {
    WINDOW.with(|w| w.try_borrow_mut().ok().and_then(|mut w| w.as_mut().map(f)))
}

fn main() {
    let class = class_name();
    // Only one panel: opening it again brings it to the front.
    unsafe {
        if let Ok(open) = FindWindowW(class.pcwstr(), None) {
            kraken_dock::focus(open);
            return;
        }
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    }
    // `kraken-painel [página] [aba]`
    let args: Vec<String> = std::env::args().skip(1).collect();
    let page = args.first().and_then(|a| Page::find(a));
    let tab = args.get(1).and_then(|a| a.parse().ok()).unwrap_or(0);
    if let Err(e) = open(page.unwrap_or(Page::General), tab) {
        error!("painel: não abriu ({e})");
        return;
    }
    let mut msg = MSG::default();
    unsafe {
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    keys::stop();
}

fn open(page: Page, tab: usize) -> Result<()> {
    let class = class_name();
    unsafe {
        let me = GetModuleHandleW(None)?;
        let icon = LoadIconW(
            Some(me.into()),
            windows::core::PCWSTR(std::ptr::without_provenance(1)),
        );
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(wndproc),
            hInstance: me.into(),
            lpszClassName: class.pcwstr(),
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            hIcon: icon.unwrap_or_default(),
            ..Default::default()
        };
        RegisterClassExW(&wc);

        // In the middle of the monitor with the mouse.
        let mut pt = POINT::default();
        let _ = GetCursorPos(&mut pt);
        let monitor = MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST);
        let (mut dpi, mut same) = (96, 96);
        let _ = GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi, &mut same);
        let scale = dpi as f32 / 96.0;
        let mut mi = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let _ = GetMonitorInfoW(monitor, &mut mi);
        let (w, h) = ((SIZE.0 * scale) as i32, (SIZE.1 * scale) as i32);
        let r = mi.rcWork;
        // Without WS_SYSMENU Windows does not draw its own buttons over ours, and with
        // WS_CAPTION it paints a background that would show at the corners.
        let style = WS_POPUP | WS_THICKFRAME | WS_MINIMIZEBOX | WS_MAXIMIZEBOX;
        let hwnd = CreateWindowExW(
            WS_EX_NOREDIRECTIONBITMAP | WS_EX_APPWINDOW,
            class.pcwstr(),
            w!("Configurações do Kraken"),
            style,
            (r.left + r.right - w) / 2,
            (r.top + r.bottom - h) / 2,
            w,
            h,
            None,
            None,
            Some(me.into()),
            None,
        )?;
        // Corners, edge and shadow are ours: the ones of Windows stop at 8 px.
        for (what, value) in [
            (DWMWA_NCRENDERING_POLICY, DWMNCRP_DISABLED.0),
            (DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DONOTROUND.0),
        ] {
            let _ = DwmSetWindowAttribute(hwnd, what, &value as *const _ as *const _, 4);
        }
        keys::set_window(hwnd);

        let gpu = Gpu::new()?;
        let target = WindowTarget::new(&gpu, hwnd, w as u32, h as u32)?;
        let composer = Composer::new()
            .inspect_err(|e| error!("painel: sem vidro ({e})"))
            .ok();
        let glass = composer.as_ref().and_then(|c| {
            let made = Glass::with(c, hwnd, CALM).and_then(|g| Ok((g.inner(c)?, g)));
            made.inspect_err(|e| error!("painel: sem vidro ({e})"))
                .ok()
                .map(|(inner, g)| (g, inner))
        });
        let shadow = Shadow::new(&gpu)
            .inspect_err(|e| error!("painel: sem sombra ({e})"))
            .ok();
        let ui = Ui::new(gpu::context(&gpu)?)?;
        let mut app = App::new(page, tab);
        app.can_glass = glass.is_some();
        app.tick();
        WINDOW.with(|win| {
            *win.borrow_mut() = Some(Window {
                hwnd,
                scale,
                gpu,
                target,
                glass,
                _composer: composer,
                ui,
                app,
                shadow,
                shaded: false,
                last: None,
                tracking: false,
            })
        });
        // Takes the new frame (ours, not the one of Windows) into account.
        let _ = SetWindowPos(
            hwnd,
            None,
            0,
            0,
            0,
            0,
            SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER,
        );
        frame();
        let _ = ShowWindow(hwnd, SW_SHOW);
        kraken_dock::focus(hwnd);
        SetTimer(Some(hwnd), TIMER, 1000, None);
    }
    Ok(())
}

/// Draws one frame, and does what it asked for once it is on screen.
fn frame() {
    let asked = with(|w| {
        let mut r = RECT::default();
        unsafe {
            let _ = GetClientRect(w.hwnd, &mut r);
            let dark = !w.app.light() as i32;
            let _ = DwmSetWindowAttribute(
                w.hwnd,
                DWMWA_USE_IMMERSIVE_DARK_MODE,
                &dark as *const _ as *const _,
                4,
            );
        }
        if r.right <= 0 || r.bottom <= 0 {
            return None;
        }
        let now = Instant::now();
        let dt = w.last.replace(now).map_or(1.0 / 60.0, |l| {
            now.duration_since(l).as_secs_f32().min(0.05)
        });
        let s = w.scale;
        let corner = w.corner();
        if let Some((glass, inner)) = &w.glass {
            let (_, sheet) = w.app.places(r.right as f32 / s, r.bottom as f32 / s);
            glass.set_opacity(w.app.glass() as u8 as f32);
            let _ = glass.place(0.0, 0.0, r.right as f32, r.bottom as f32, corner * s);
            let radius = app::SHEET_RADIUS * s;
            let _ = inner.place(sheet.x * s, sheet.y * s, sheet.w * s, sheet.h * s, radius);
        }
        let Window {
            target,
            ui,
            app,
            gpu,
            ..
        } = w;
        ui.begin(dt);
        let ctx = ui.ctx.clone();
        let drawn = target.frame(&ctx, r.right as u32, r.bottom as u32, || {
            unsafe { ctx.SetDpi(96.0 * s, 96.0 * s) };
            let size = (r.right as f32 / s, r.bottom as f32 / s);
            app.draw(ui, gpu, size, corner, s);
            Ok(())
        });
        ui.end();
        if let Err(e) = drawn {
            error!("painel: placa de vídeo reiniciada ({e})");
            w.revive();
        }
        if w.ui.busy {
            unsafe {
                let _ = InvalidateRect(Some(w.hwnd), None, false);
            }
        } else {
            w.last = None;
        }
        w.app.after.take()
    })
    .flatten();
    if let Some(what) = asked {
        after(what);
    }
}

impl Window {
    /// Radius of the corners: none when it fills the screen.
    fn corner(&self) -> f32 {
        if unsafe { IsZoomed(self.hwnd) }.as_bool() {
            0.0
        } else {
            app::WINDOW_RADIUS
        }
    }

    /// Keeps the shadow behind the window, or takes it away. `now` = without waiting for the
    /// animation of a window that is just appearing.
    fn shade(&mut self, now: bool) {
        let (hwnd, scale) = (self.hwnd, self.scale);
        let Some(shadow) = &mut self.shadow else {
            return;
        };
        let wanted = unsafe {
            IsWindowVisible(hwnd).as_bool()
                && !IsIconic(hwnd).as_bool()
                && !IsZoomed(hwnd).as_bool()
        };
        if !wanted {
            if std::mem::take(&mut self.shaded) {
                shadow.hide();
            }
        } else if self.shaded || now {
            self.shaded = true;
            if let Err(e) = shadow.follow(hwnd, scale, app::WINDOW_RADIUS) {
                error!("painel: sombra perdida ({e})");
            }
        } else {
            unsafe { SetTimer(Some(hwnd), SHADOW_TIMER, SHADOW_WAIT, None) };
        }
    }

    /// Starts over on the graphics card (driver update, reset...).
    fn revive(&mut self) {
        let mut r = RECT::default();
        unsafe {
            let _ = GetClientRect(self.hwnd, &mut r);
        }
        let made = (|| -> Result<(Gpu, WindowTarget, Ui)> {
            let gpu = Gpu::new()?;
            let target = WindowTarget::new(&gpu, self.hwnd, r.right as u32, r.bottom as u32)?;
            let ui = Ui::new(gpu::context(&gpu)?)?;
            Ok((gpu, target, ui))
        })();
        if let Ok((gpu, target, ui)) = made {
            (self.gpu, self.target, self.ui) = (gpu, target, ui);
            self.app.forget_pictures();
            if let Some(old) = self.shadow.take() {
                let hwnd = old.hwnd;
                drop(old);
                self.shadow = Shadow::over(&self.gpu, hwnd).ok();
                self.shade(false);
            }
        }
    }
}

fn after(what: After) {
    let Some(hwnd) = with(|w| w.hwnd) else { return };
    unsafe {
        match what {
            After::Minimize => {
                let _ = ShowWindow(hwnd, SW_MINIMIZE);
            }
            After::Maximize => {
                let how = if IsZoomed(hwnd).as_bool() {
                    SW_RESTORE
                } else {
                    SW_MAXIMIZE
                };
                let _ = ShowWindow(hwnd, how);
            }
            After::Close => {
                let _ = DestroyWindow(hwnd);
            }
            After::Export => {
                if let (Some(path), Some(text)) = (ask_file(hwnd, true), with(|w| w.app.export()))
                    && let Err(e) = std::fs::write(&path, text)
                {
                    error!("painel: não exportou para {path} ({e})");
                }
            }
            After::Import => {
                if let Some(path) = ask_file(hwnd, false) {
                    let text = std::fs::read_to_string(&path).unwrap_or_default();
                    with(|w| w.app.import(&text));
                }
            }
        }
    }
    unsafe {
        let _ = InvalidateRect(Some(hwnd), None, false);
    }
}

/// The Windows dialog to choose where to save, or what to open.
fn ask_file(hwnd: HWND, save: bool) -> Option<String> {
    unsafe {
        let kind = if save {
            &FileSaveDialog
        } else {
            &FileOpenDialog
        };
        let d: IFileDialog = CoCreateInstance(kind, None, CLSCTX_INPROC_SERVER).ok()?;
        let types = [COMDLG_FILTERSPEC {
            pszName: w!("Configurações do Kraken"),
            pszSpec: w!("*.json"),
        }];
        d.SetFileTypes(&types).ok()?;
        d.SetDefaultExtension(w!("json")).ok()?;
        if save {
            d.SetFileName(w!("kraken-configuracoes.json")).ok()?;
        }
        d.Show(Some(hwnd)).ok()?;
        let path = d.GetResult().ok()?.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let text = path.to_string().ok();
        CoTaskMemFree(Some(path.0 as *const _));
        text
    }
}

fn point(lp: LPARAM) -> POINT {
    POINT {
        x: (lp.0 & 0xFFFF) as i16 as i32,
        y: ((lp.0 >> 16) & 0xFFFF) as i16 as i32,
    }
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let redraw = || unsafe {
        let _ = InvalidateRect(Some(hwnd), None, false);
    };
    match msg {
        WM_PAINT => {
            unsafe {
                let _ = ValidateRect(Some(hwnd), None);
            }
            frame();
            LRESULT(0)
        }
        WM_ERASEBKGND => LRESULT(1),
        WM_TIMER if wp.0 == SHADOW_TIMER => {
            unsafe {
                let _ = KillTimer(Some(hwnd), SHADOW_TIMER);
            }
            with(|w| w.shade(true));
            LRESULT(0)
        }
        WM_WINDOWPOSCHANGED => {
            let done = unsafe { DefWindowProcW(hwnd, msg, wp, lp) };
            with(|w| w.shade(false));
            done
        }
        WM_TIMER => {
            let live = with(|w| {
                let live = w.app.is_live();
                w.app.tick();
                live
            });
            if live == Some(true) {
                redraw();
            }
            LRESULT(0)
        }
        // The whole window is ours; maximized, Windows makes it bigger than the screen.
        WM_NCCALCSIZE if wp.0 == 1 => {
            if unsafe { IsZoomed(hwnd) }.as_bool() {
                let r = unsafe { &mut (*(lp.0 as *mut NCCALCSIZE_PARAMS)).rgrc[0] };
                let mut mi = MONITORINFO {
                    cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                    ..Default::default()
                };
                let found = unsafe {
                    GetMonitorInfoW(MonitorFromRect(r, MONITOR_DEFAULTTONEAREST), &mut mi)
                };
                if found.as_bool() {
                    *r = mi.rcWork;
                }
            }
            LRESULT(0)
        }
        // Keeps the blur when another window is in front.
        WM_NCACTIVATE => unsafe { DefWindowProcW(hwnd, msg, WPARAM(1), LPARAM(-1)) },
        WM_NCHITTEST => {
            let mut pt = point(lp);
            let mut r = RECT::default();
            unsafe {
                let _ = ScreenToClient(hwnd, &mut pt);
                let _ = GetClientRect(hwnd, &mut r);
            }
            let found = with(|w| {
                let e = (6.0 * w.scale) as i32;
                let (l, t) = (pt.x < e, pt.y < e);
                let (ri, b) = (pt.x >= r.right - e, pt.y >= r.bottom - e);
                // Round corners leave less to hold: there it reaches further in.
                let c = (14.0 * w.scale) as i32;
                let near_x = pt.x < c || pt.x >= r.right - c;
                let near_y = pt.y < c || pt.y >= r.bottom - c;
                let (l, t, ri, b) = if near_x && near_y {
                    (pt.x < c, pt.y < c, pt.x >= c, pt.y >= c)
                } else {
                    (l, t, ri, b)
                };
                if !unsafe { IsZoomed(hwnd) }.as_bool() {
                    let edge = match (l, t, ri, b) {
                        (true, true, _, _) => HTTOPLEFT,
                        (_, true, true, _) => HTTOPRIGHT,
                        (true, _, _, true) => HTBOTTOMLEFT,
                        (_, _, true, true) => HTBOTTOMRIGHT,
                        (true, ..) => HTLEFT,
                        (_, true, ..) => HTTOP,
                        (_, _, true, _) => HTRIGHT,
                        (_, _, _, true) => HTBOTTOM,
                        _ => 0,
                    };
                    if edge != 0 {
                        return edge;
                    }
                }
                let p = (pt.x as f32 / w.scale, pt.y as f32 / w.scale);
                if w.app.is_empty_at(&w.ui, p) {
                    HTCAPTION
                } else {
                    HTCLIENT
                }
            });
            LRESULT(found.unwrap_or(HTCLIENT) as isize)
        }
        WM_MOUSEMOVE => {
            let p = point(lp);
            with(|w| {
                w.ui.input.mouse = Some((p.x as f32 / w.scale, p.y as f32 / w.scale));
                if !w.tracking {
                    let mut t = TRACKMOUSEEVENT {
                        cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE,
                        hwndTrack: hwnd,
                        dwHoverTime: 0,
                    };
                    w.tracking = unsafe { TrackMouseEvent(&mut t) }.is_ok();
                }
            });
            redraw();
            LRESULT(0)
        }
        WM_MOUSELEAVE if !kraken_dock::testing() => {
            with(|w| {
                w.tracking = false;
                if !w.ui.input.down {
                    w.ui.input.mouse = None;
                }
            });
            redraw();
            LRESULT(0)
        }
        WM_LBUTTONDOWN | WM_LBUTTONUP => {
            let p = point(lp);
            let down = msg == WM_LBUTTONDOWN;
            with(|w| {
                let i = &mut w.ui.input;
                i.mouse = Some((p.x as f32 / w.scale, p.y as f32 / w.scale));
                i.down = down;
                i.pressed |= down;
                i.released |= !down;
            });
            // Each press and release gets a frame of its own: none is lost.
            frame();
            unsafe {
                if down {
                    SetCapture(hwnd);
                } else {
                    let _ = ReleaseCapture();
                }
            }
            redraw();
            LRESULT(0)
        }
        WM_CAPTURECHANGED => {
            with(|w| w.ui.input.down = false);
            redraw();
            LRESULT(0)
        }
        WM_MOUSEWHEEL => {
            let lines = ((wp.0 >> 16) & 0xFFFF) as i16 as f32 / WHEEL_DELTA as f32;
            with(|w| w.ui.input.wheel += lines);
            redraw();
            LRESULT(0)
        }
        WM_CHAR => {
            if let Some(c) = char::from_u32(wp.0 as u32) {
                with(|w| w.ui.input.chars.push(c));
                redraw();
            }
            LRESULT(0)
        }
        WM_KEYDOWN if wp.0 == VK_ESCAPE.0 as usize => {
            with(|w| w.app.back());
            redraw();
            LRESULT(0)
        }
        keys::WM_RECORDED => {
            keys::stop();
            with(|w| match keys::heard() {
                keys::Heard::Key(k) => w.app.recorded(Some(k), false),
                keys::Heard::None => w.app.recorded(None, false),
                keys::Heard::Cancelled => w.app.recorded(None, true),
            });
            redraw();
            LRESULT(0)
        }
        WM_GETMINMAXINFO => {
            let s = with(|w| w.scale).unwrap_or(1.0);
            let m = unsafe { &mut *(lp.0 as *mut MINMAXINFO) };
            m.ptMinTrackSize = POINT {
                x: (SMALLEST.0 * s) as i32,
                y: (SMALLEST.1 * s) as i32,
            };
            LRESULT(0)
        }
        WM_SIZE => {
            frame();
            LRESULT(0)
        }
        WM_DPICHANGED => {
            let r = unsafe { *(lp.0 as *const RECT) };
            with(|w| w.scale = (wp.0 & 0xFFFF) as f32 / 96.0);
            unsafe {
                let _ = SetWindowPos(
                    hwnd,
                    None,
                    r.left,
                    r.top,
                    r.right - r.left,
                    r.bottom - r.top,
                    SWP_NOZORDER | SWP_NOACTIVATE,
                );
            }
            LRESULT(0)
        }
        // Theme or accent colour changed.
        WM_SETTINGCHANGE | WM_DWMCOLORIZATIONCOLORCHANGED => {
            with(|w| w.app.windows_changed());
            redraw();
            unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
        }
        WM_CLOSE => {
            unsafe {
                let _ = DestroyWindow(hwnd);
            }
            LRESULT(0)
        }
        WM_DESTROY => {
            // What is on the graphics card goes before the window does.
            let window = WINDOW.with(|w| w.try_borrow_mut().ok().and_then(|mut w| w.take()));
            if let Some(mut w) = window {
                w.app.finish();
                if let Some(shadow) = w.shadow.take() {
                    let behind = shadow.hwnd;
                    drop(shadow);
                    unsafe {
                        let _ = DestroyWindow(behind);
                    }
                }
            }
            unsafe { PostQuitMessage(0) };
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
}
