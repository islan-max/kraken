//! The shadow of the window. The one Windows makes follows its own corners of 8 px, so with
//! rounder ones the panel brings its own, in a window right behind that never takes clicks.

use kraken_dock::gpu::{self, Gpu, WindowTarget};
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Direct2D::Common::{D2D_RECT_F, D2D1_COLOR_F};
use windows::Win32::Graphics::Direct2D::{
    D2D1_INTERPOLATION_MODE_LINEAR, ID2D1Bitmap1, ID2D1DeviceContext,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{Result, w};

/// How far it spreads around the window.
const SPREAD: f32 = 34.0;

pub struct Shadow {
    pub hwnd: HWND,
    win: WindowTarget,
    ctx: ID2D1DeviceContext,
    /// Spread and radius it was made for, its corner and the picture.
    made: Option<(usize, f32, usize, ID2D1Bitmap1)>,
    /// Window size on screen.
    shown: (i32, i32),
}

impl Shadow {
    pub fn new(gpu: &Gpu) -> Result<Self> {
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_NOREDIRECTIONBITMAP
                    | WS_EX_LAYERED
                    | WS_EX_TRANSPARENT
                    | WS_EX_TOOLWINDOW
                    | WS_EX_NOACTIVATE,
                w!("Static"),
                w!("kraken sombra"),
                WS_POPUP,
                0,
                0,
                1,
                1,
                None,
                None,
                Some(GetModuleHandleW(None)?.into()),
                None,
            )?
        };
        Shadow::over(gpu, hwnd)
    }

    /// The same window again, after the graphics card started over.
    pub fn over(gpu: &Gpu, hwnd: HWND) -> Result<Self> {
        Ok(Shadow {
            hwnd,
            win: WindowTarget::new(gpu, hwnd, 1, 1)?,
            ctx: gpu::context(gpu)?,
            made: None,
            shown: (0, 0),
        })
    }

    /// Right behind `front`, around it.
    pub fn follow(&mut self, front: HWND, scale: f32, radius: f32) -> Result<()> {
        let mut r = RECT::default();
        unsafe { GetWindowRect(front, &mut r)? };
        let spread = (SPREAD * scale).round() as usize;
        let s = spread as i32;
        let (w, h) = (r.right - r.left + 2 * s, r.bottom - r.top + 2 * s);
        self.draw(w, h, spread, radius * scale)?;
        unsafe {
            SetWindowPos(
                self.hwnd,
                Some(front),
                r.left - s,
                r.top - s,
                w,
                h,
                SWP_NOACTIVATE | SWP_SHOWWINDOW,
            )
        }
    }

    pub fn hide(&self) {
        unsafe {
            let _ = ShowWindow(self.hwnd, SW_HIDE);
        }
    }

    fn draw(&mut self, w: i32, h: i32, spread: usize, radius: f32) -> Result<()> {
        let same = self
            .made
            .as_ref()
            .is_some_and(|m| (m.0, m.1) == (spread, radius));
        if same && self.shown == (w, h) {
            return Ok(());
        }
        if !same {
            let corner = 2 * spread + radius.ceil() as usize;
            let side = 2 * corner + 1;
            let px = gpu::shadow_pixels(side, side, spread, radius);
            let bmp = gpu::upload(&self.ctx, side, side, &px)?;
            self.made = Some((spread, radius, corner, bmp));
        }
        let Some((_, _, corner, bmp)) = &self.made else {
            return Ok(());
        };
        let ctx = self.ctx.clone();
        let c = *corner as f32;
        // The corners as they are, what is between them stretched: (from, to) on the screen and
        // (from, to) in the picture.
        let parts = |size: f32| {
            let c2 = c.min(size / 2.0);
            let side = 2.0 * c + 1.0;
            [
                (0.0, c2, 0.0, c2),
                (c2, size - c2, c, c + 1.0),
                (size - c2, size, side - c2, side),
            ]
        };
        let (fw, fh, s) = (w as f32, h as f32, spread as f32);
        self.win.frame(&ctx, w as u32, h as u32, || unsafe {
            ctx.Clear(Some(&D2D1_COLOR_F::default()));
            for (x0, x1, u0, u1) in parts(fw) {
                for (y0, y1, v0, v1) in parts(fh) {
                    ctx.DrawBitmap(
                        bmp,
                        Some(&rect(x0, y0, x1, y1)),
                        1.0,
                        D2D1_INTERPOLATION_MODE_LINEAR,
                        Some(&rect(u0, v0, u1, v1)),
                        None,
                    );
                }
            }
            // Nothing under the window: its glass would get darker.
            gpu::erase(&ctx, rect(s, s, fw - s, fh - s), radius)
        })?;
        self.shown = (w, h);
        Ok(())
    }
}

fn rect(left: f32, top: f32, right: f32, bottom: f32) -> D2D_RECT_F {
    D2D_RECT_F {
        left,
        top,
        right,
        bottom,
    }
}
