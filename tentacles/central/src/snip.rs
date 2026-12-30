//! The person chooses a piece of the screen, to have its text copied or to record it: the screen
//! goes darker, the piece dragged with the mouse stays clear, and letting go takes it. The cutting tool of
//! Windows does not serve: with its pencil on it waits for one more touch, and it leaves a
//! picture among what was copied. This window never takes the keyboard, so what is open stays
//! as it is, and Esc comes from the hook, as in the panel. It only exists while choosing.

use std::cell::RefCell;

use kraken_core::info;
use kraken_core::win::WideStr;
use kraken_dock::gpu::{self, Gpu, WindowTarget};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Direct2D::ID2D1DeviceContext;
use windows::Win32::Graphics::Dwm::DwmFlush;
use windows::Win32::Graphics::Gdi::{
    BITMAPINFO, BITMAPINFOHEADER, BitBlt, CreateCompatibleBitmap, CreateCompatibleDC,
    DIB_RGB_COLORS, DeleteDC, DeleteObject, GetDC, GetDIBits, GetMonitorInfoW,
    MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint, ReleaseDC, SRCCOPY, SelectObject,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::Input::KeyboardAndMouse::SetCapture;
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::ui::Rect;
use crate::{CONTROL, TIMER_REST, WANTED, clip, hi, lo, paint, record};

const CLASS: &str = "KrakenCentralRecorte";
/// What the piece is for.
#[derive(Clone, Copy, PartialEq)]
pub enum For {
    Text,
    Movie,
}

impl For {
    fn words(self) -> &'static str {
        match self {
            For::Text => "Arraste em volta do texto  ·  Esc cancela",
            For::Movie => "Arraste no que vai gravar  ·  Esc cancela",
        }
    }

    /// Smaller than this on a side is a click, not a piece, in pixels. A video has a smallest
    /// size.
    fn smallest(self) -> f32 {
        match self {
            For::Text => 8.0,
            For::Movie => 64.0,
        }
    }
}

/// The window over all the screens while a piece is being chosen.
struct Choice {
    hwnd: HWND,
    win: WindowTarget,
    what: For,
    ctx: ID2D1DeviceContext,
    accent: [u8; 3],
    /// The scale of the screen with the mouse.
    u: f32,
    size: (i32, i32),
    /// Where the words that explain are, until the first piece.
    hint: Option<Rect>,
    /// Where the button went down, and where the mouse is.
    from: Option<(i32, i32)>,
    to: (i32, i32),
}

thread_local! {
    static CHOICE: RefCell<Option<Choice>> = const { RefCell::new(None) };
}

fn with_choice<R>(f: impl FnOnce(&mut Choice) -> R) -> Option<R> {
    CHOICE.with(|c| c.try_borrow_mut().ok()?.as_mut().map(f))
}

/// The rectangle between two corners, whichever comes first.
fn between(a: (i32, i32), b: (i32, i32)) -> Rect {
    Rect::new(
        a.0.min(b.0) as f32,
        a.1.min(b.1) as f32,
        (a.0 - b.0).abs() as f32,
        (a.1 - b.1).abs() as f32,
    )
}

/// The smallest that has the two inside.
fn around(a: &Rect, b: &Rect) -> Rect {
    let (x, y) = (a.x.min(b.x), a.y.min(b.y));
    let (right, bottom) = ((a.x + a.w).max(b.x + b.w), (a.y + a.h).max(b.y + b.h));
    Rect::new(x, y, right - x, bottom - y)
}

impl Choice {
    fn piece(&self) -> Option<Rect> {
        self.from.map(|f| between(f, self.to))
    }

    /// Draws all of it, or only what is inside `part`.
    fn draw(&mut self, part: Option<Rect>) {
        let (piece, hint) = (self.piece(), self.hint);
        let (u, accent, words) = (self.u, self.accent, self.what.words());
        let ctx = &self.ctx;
        let look = || paint::choosing(ctx, u, accent, piece.as_ref(), hint.as_ref(), words);
        let drawn = match part {
            Some(r) => {
                // With the line around the piece.
                let r = r.inset(-(paint::EDGE * u).ceil() - 1.0);
                let part = gpu::rect(r.x, r.y, r.w, r.h);
                self.win.frame_part(ctx, part, |_| look())
            }
            None => {
                let (w, h) = self.size;
                self.win.frame(ctx, w as u32, h as u32, look)
            }
        };
        if let Err(e) = drawn {
            info!("central: recorte sem desenho ({e})");
        }
    }

    fn change(&mut self, from: Option<(i32, i32)>, to: (i32, i32)) {
        let old = self.piece();
        (self.from, self.to) = (from, to);
        let part = match (old, self.piece()) {
            (Some(a), Some(b)) => Some(around(&a, &b)),
            (a, b) => a.or(b),
        };
        match (self.hint.take(), part) {
            (Some(_), _) => self.draw(None),
            (None, Some(r)) => self.draw(Some(r)),
            (None, None) => {}
        }
    }
}

/// Someone is choosing now.
pub fn choosing() -> bool {
    CHOICE.with(|c| c.try_borrow().map_or(true, |c| c.is_some()))
}

/// Puts the window over the screens. Esc, the right button or a change of the screens give up.
pub fn start(accent: [u8; 3], what: For) {
    stop();
    match open(accent, what) {
        Ok(c) => {
            let hwnd = c.hwnd;
            CHOICE.set(Some(c));
            // The hook sends Esc here while this is on.
            WANTED.set(true);
            unsafe {
                let how = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW;
                let _ = SetWindowPos(hwnd, Some(HWND_TOPMOST), 0, 0, 0, 0, how);
            }
        }
        Err(e) => {
            info!("central: não consegui abrir o recorte ({e})");
            Gpu::forget();
        }
    }
}

/// Gives up, if someone was choosing.
pub fn stop() {
    if let Some(c) = CHOICE.take() {
        WANTED.set(false);
        close(c);
    }
}

fn close(c: Choice) {
    unsafe {
        let _ = DestroyWindow(c.hwnd);
    }
    c.win.commit();
    drop(c);
    // The card only lets go of a whole screen when told, now and again a little later.
    Gpu::rest();
    unsafe {
        SetTimer(Some(CONTROL.get()), TIMER_REST, 1500, None);
    }
}

fn open(accent: [u8; 3], what: For) -> windows::core::Result<Choice> {
    let gpu = Gpu::shared()?;
    let class = WideStr::new(CLASS);
    let (x, y, w, h, hwnd) = unsafe {
        let module = GetModuleHandleW(None)?;
        let wc = WNDCLASSW {
            lpfnWndProc: Some(wndproc),
            hInstance: module.into(),
            lpszClassName: class.pcwstr(),
            hCursor: LoadCursorW(None, IDC_CROSS)?,
            ..Default::default()
        };
        // Fails harmlessly when it is already registered.
        RegisterClassW(&wc);
        let (x, y) = (
            GetSystemMetrics(SM_XVIRTUALSCREEN),
            GetSystemMetrics(SM_YVIRTUALSCREEN),
        );
        let (w, h) = (
            GetSystemMetrics(SM_CXVIRTUALSCREEN),
            GetSystemMetrics(SM_CYVIRTUALSCREEN),
        );
        let hwnd = CreateWindowExW(
            WS_EX_NOREDIRECTIONBITMAP | WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE,
            class.pcwstr(),
            WideStr::new("kraken central recorte").pcwstr(),
            WS_POPUP,
            x,
            y,
            w,
            h,
            None,
            None,
            Some(module.into()),
            None,
        )?;
        (x, y, w, h, hwnd)
    };
    let made = (|| {
        let (work, u) = screen()?;
        // Under what is on top of the screen, in the middle of it.
        let (hw, hh) = (paint::HINT.0 * u, paint::HINT.1 * u);
        let hint = Rect::new(
            ((work.left + work.right) as f32 / 2.0 - hw / 2.0).round() - x as f32,
            (work.top as f32 + 24.0 * u).round() - y as f32,
            hw,
            hh,
        );
        let mut c = Choice {
            hwnd,
            win: WindowTarget::new(&gpu, hwnd, w as u32, h as u32)?,
            what,
            ctx: gpu::context(&gpu)?,
            accent,
            u,
            size: (w, h),
            hint: Some(hint),
            from: None,
            to: (0, 0),
        };
        c.draw(None);
        Ok(c)
    })();
    if made.is_err() {
        unsafe {
            let _ = DestroyWindow(hwnd);
        }
    }
    made
}

/// The free part of the screen with the mouse, and its scale.
fn screen() -> windows::core::Result<(RECT, f32)> {
    let mut at = POINT::default();
    let mut mi = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    let (mut dx, mut dy) = (96, 96);
    unsafe {
        GetCursorPos(&mut at)?;
        let monitor = MonitorFromPoint(at, MONITOR_DEFAULTTONEAREST);
        GetMonitorInfoW(monitor, &mut mi).ok()?;
        GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dx, &mut dy)?;
    }
    Ok((mi.rcWork, dx.max(96) as f32 / 96.0))
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let at = (lo(lp) as i32, hi(lp) as i32);
    match msg {
        WM_LBUTTONDOWN => {
            with_choice(|c| c.change(Some(at), at));
            unsafe { SetCapture(hwnd) };
        }
        WM_MOUSEMOVE => {
            with_choice(|c| {
                if c.from.is_some() && c.to != at {
                    c.change(c.from, at);
                }
            });
        }
        WM_LBUTTONUP => let_go(hwnd),
        // The mouse was taken away in the middle: that piece is forgotten.
        WM_CAPTURECHANGED => {
            with_choice(|c| c.change(None, c.to));
        }
        // Only when it comes up, or the window below would open its menu.
        WM_RBUTTONUP | WM_DISPLAYCHANGE => stop(),
        _ => return unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
    LRESULT(0)
}

fn let_go(hwnd: HWND) {
    let Some((piece, what)) = with_choice(|c| Some((c.piece()?, c.what))).flatten() else {
        return;
    };
    if piece.w.min(piece.h) < what.smallest() {
        with_choice(|c| c.change(None, c.to));
        unsafe {
            let _ = windows::Win32::UI::Input::KeyboardAndMouse::ReleaseCapture();
        }
        return;
    }
    let mut at = RECT::default();
    unsafe {
        let _ = GetWindowRect(hwnd, &mut at);
    }
    stop();
    let left = at.left + piece.x as i32;
    let top = at.top + piece.y as i32;
    let part = RECT {
        left,
        top,
        right: left + piece.w as i32,
        bottom: top + piece.h as i32,
    };
    match what {
        For::Text => clip::read_screen(CONTROL.get(), part),
        For::Movie => record::start(CONTROL.get(), part),
    }
}

/// What is on this part of the screen, as BGRA. For a thread: it waits for the window of the
/// choice to be out of the picture.
pub fn grab(part: RECT) -> Option<(u32, u32, Vec<u8>)> {
    let (w, h) = (part.right - part.left, part.bottom - part.top);
    if w <= 0 || h <= 0 {
        return None;
    }
    let mut px = vec![0u8; w as usize * h as usize * 4];
    let lines = unsafe {
        for _ in 0..2 {
            let _ = DwmFlush();
        }
        let screen = GetDC(None);
        let mem = CreateCompatibleDC(Some(screen));
        let bmp = CreateCompatibleBitmap(screen, w, h);
        let old = SelectObject(mem, bmp.into());
        let copied = BitBlt(mem, 0, 0, w, h, Some(screen), part.left, part.top, SRCCOPY);
        SelectObject(mem, old);
        let mut info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h,
                biPlanes: 1,
                biBitCount: 32,
                ..Default::default()
            },
            ..Default::default()
        };
        let lines = GetDIBits(
            mem,
            bmp,
            0,
            h as u32,
            Some(px.as_mut_ptr() as *mut _),
            &mut info,
            DIB_RGB_COLORS,
        );
        let _ = DeleteObject(bmp.into());
        let _ = DeleteDC(mem);
        ReleaseDC(None, screen);
        if copied.is_ok() { lines } else { 0 }
    };
    (lines == h).then_some((w as u32, h as u32, px))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_piece_is_the_same_whichever_way_the_mouse_goes() {
        let r = between((30, 50), (10, 20));
        assert_eq!((r.x, r.y, r.w, r.h), (10.0, 20.0, 20.0, 30.0));
        assert_eq!(between((10, 20), (30, 50)), r);
    }

    #[test]
    fn what_is_drawn_again_has_the_old_and_the_new_piece() {
        let r = around(
            &Rect::new(10.0, 10.0, 20.0, 20.0),
            &Rect::new(25.0, 5.0, 30.0, 10.0),
        );
        assert_eq!((r.x, r.y, r.w, r.h), (10.0, 5.0, 45.0, 25.0));
    }
}
