//! Drawing of the dock on the graphics card: Direct2D draws into a DXGI swap chain that
//! DirectComposition shows in the dock window. Icons and the glass are uploaded once as GPU
//! bitmaps; each frame only places them, so a frame costs almost nothing on the CPU.

use std::cell::RefCell;
use std::collections::HashMap;
use std::mem::ManuallyDrop;
use std::time::Instant;

use windows::Win32::Foundation::{HMODULE, HWND, RECT};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D_RECT_F, D2D_SIZE_U, D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_PIXEL_FORMAT,
};
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_HARDWARE;
use windows::Win32::Graphics::Direct3D11::{
    D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_SDK_VERSION, D3D11CreateDevice, ID3D11Device,
};
use windows::Win32::Graphics::DirectComposition::{
    DCOMPOSITION_BORDER_MODE_SOFT, DCompositionCreateDevice3, IDCompositionAnimation,
    IDCompositionDevice, IDCompositionRectangleClip, IDCompositionTarget, IDCompositionVisual,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_ALPHA_MODE_PREMULTIPLIED, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_FORMAT_UNKNOWN,
    DXGI_SAMPLE_DESC,
};
use windows::Win32::Graphics::Dxgi::{
    CreateDXGIFactory2, DXGI_CREATE_FACTORY_FLAGS, DXGI_PRESENT, DXGI_PRESENT_PARAMETERS,
    DXGI_SCALING_STRETCH, DXGI_SWAP_CHAIN_DESC1, DXGI_SWAP_CHAIN_FLAG,
    DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL, DXGI_USAGE_RENDER_TARGET_OUTPUT, IDXGIDevice, IDXGIDevice3,
    IDXGIFactory2, IDXGISurface, IDXGISwapChain1,
};
use windows::core::{Interface, Result};

use crate::icons::{self, Image};
use crate::marks::Mark;
use crate::render::{IconView, Layout, Metrics, Theme};

/// The graphics card, shared by every dock (cloning only copies references).
#[derive(Clone)]
pub struct Gpu {
    d3d: ID3D11Device,
    factory: IDXGIFactory2,
    d2d: ID2D1Device,
    dcomp: IDCompositionDevice,
}

thread_local! {
    static SHARED: RefCell<Option<Gpu>> = const { RefCell::new(None) };
}

impl Gpu {
    /// The card every tentacle of this thread draws with. Ask for it each time something is made
    /// and never keep a copy: after a reset (new driver, a game that froze the card) the old one
    /// never draws again, and here it is changed for a new one.
    pub fn shared() -> Result<Self> {
        if let Some(g) = SHARED.with(|s| s.borrow().clone())
            && g.alive()
        {
            return Ok(g);
        }
        let g = Gpu::new()?;
        SHARED.with(|s| *s.borrow_mut() = Some(g.clone()));
        Ok(g)
    }

    /// Something big (a whole screen) was just let go. The card only gives the memory back when it
    /// is told that nothing more comes: until then what was released waits for the next drawing.
    pub fn rest() {
        let Some(g) = SHARED.with(|s| s.borrow().clone()) else {
            return;
        };
        unsafe {
            // The compositor of Windows lets go of the pictures of the windows that are gone.
            let _ = g.dcomp.Commit();
            g.d2d.ClearResources(0);
            if let Ok(c) = g.d3d.GetImmediateContext() {
                c.Flush();
            }
            if let Ok(d) = g.d3d.cast::<IDXGIDevice3>() {
                d.Trim();
            }
        }
    }

    /// False after the card was reset.
    fn alive(&self) -> bool {
        unsafe { self.d3d.GetDeviceRemovedReason() }.is_ok()
    }

    /// The card was reset: whoever asks next gets a new one.
    pub fn forget() {
        SHARED.with(|s| *s.borrow_mut() = None);
    }

    pub fn new() -> Result<Self> {
        unsafe {
            let mut d3d = None;
            D3D11CreateDevice(
                None,
                D3D_DRIVER_TYPE_HARDWARE,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                None,
                D3D11_SDK_VERSION,
                Some(&mut d3d),
                None,
                None,
            )?;
            Self::on(d3d.ok_or_else(windows::core::Error::empty)?)
        }
    }

    /// What we draw with, over a Direct3D device.
    fn on(d3d: ID3D11Device) -> Result<Self> {
        unsafe {
            let dxgi: IDXGIDevice = d3d.cast()?;
            let factory: IDXGIFactory2 = CreateDXGIFactory2(DXGI_CREATE_FACTORY_FLAGS(0))?;
            let d2f: ID2D1Factory1 = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let d2d = d2f.CreateDevice(&dxgi)?;
            let dcomp: IDCompositionDevice = DCompositionCreateDevice3(&dxgi)?;
            Ok(Gpu {
                d3d,
                factory,
                d2d,
                dcomp,
            })
        }
    }
}

/// What one dock window shows: its swap chain, drawn by a [`Painter`].
pub struct Surface {
    win: WindowTarget,
    painter: Painter,
}

/// A window drawn by DirectComposition: a swap chain shown as the window's content.
pub struct WindowTarget {
    swap: IDXGISwapChain1,
    _target: IDCompositionTarget,
    pub(crate) visual: IDCompositionVisual,
    pub(crate) dcomp: IDCompositionDevice,
    size: (u32, u32),
    /// What the last frame changed; `None` when it was everything.
    changed: Option<RECT>,
}

/// Two pictures that take turns, for DirectComposition to show.
fn chain(gpu: &Gpu, w: u32, h: u32) -> Result<IDXGISwapChain1> {
    let desc = DXGI_SWAP_CHAIN_DESC1 {
        Width: w.max(1),
        Height: h.max(1),
        Format: DXGI_FORMAT_B8G8R8A8_UNORM,
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
        BufferCount: 2,
        Scaling: DXGI_SCALING_STRETCH,
        SwapEffect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
        AlphaMode: DXGI_ALPHA_MODE_PREMULTIPLIED,
        ..Default::default()
    };
    unsafe {
        gpu.factory
            .CreateSwapChainForComposition(&gpu.d3d, &desc, None)
    }
}

impl WindowTarget {
    pub fn new(gpu: &Gpu, hwnd: HWND, w: u32, h: u32) -> Result<Self> {
        unsafe {
            let swap = chain(gpu, w, h)?;
            let target = gpu.dcomp.CreateTargetForHwnd(hwnd, true)?;
            let visual = gpu.dcomp.CreateVisual()?;
            visual.SetContent(&swap)?;
            target.SetRoot(&visual)?;
            gpu.dcomp.Commit()?;
            Ok(WindowTarget {
                swap,
                _target: target,
                visual,
                dcomp: gpu.dcomp.clone(),
                size: (w.max(1), h.max(1)),
                changed: None,
            })
        }
    }

    /// Points `ctx` at the next frame (resizing it to w x h), runs `draw` and shows the result.
    pub fn frame(
        &mut self,
        ctx: &ID2D1DeviceContext,
        w: u32,
        h: u32,
        draw: impl FnOnce() -> Result<()>,
    ) -> Result<()> {
        self.changed = None;
        self.next(ctx, (w.max(1), h.max(1)), draw)?;
        unsafe { self.swap.Present(1, DXGI_PRESENT(0)).ok() }
    }

    /// Like `frame`, when only what is inside `part` is different from the last one. `draw` gets
    /// the part of the picture it has to draw (whole pixels, everything outside it stays) or
    /// `None` when it has to draw it all.
    pub fn frame_part(
        &mut self,
        ctx: &ID2D1DeviceContext,
        part: D2D_RECT_F,
        draw: impl FnOnce(Option<D2D_RECT_F>) -> Result<()>,
    ) -> Result<()> {
        let (w, h) = (self.size.0 as i32, self.size.1 as i32);
        let part = RECT {
            left: (part.left.floor() as i32).clamp(0, w),
            top: (part.top.floor() as i32).clamp(0, h),
            right: (part.right.ceil() as i32).clamp(0, w),
            bottom: (part.bottom.ceil() as i32).clamp(0, h),
        };
        if part.left >= part.right || part.top >= part.bottom {
            return Ok(());
        }
        // There are two pictures that take turns: the one drawn now is the one before the last, so
        // it also lacks what the last frame changed.
        let todo = self.changed.take().map(|last| D2D_RECT_F {
            left: part.left.min(last.left) as f32,
            top: part.top.min(last.top) as f32,
            right: part.right.max(last.right) as f32,
            bottom: part.bottom.max(last.bottom) as f32,
        });
        // If anything fails `changed` stays `None`, and the next frame draws everything.
        self.next(ctx, self.size, || unsafe {
            if let Some(r) = todo {
                ctx.PushAxisAlignedClip(&r, D2D1_ANTIALIAS_MODE_ALIASED);
            }
            let drawn = draw(todo);
            if todo.is_some() {
                ctx.PopAxisAlignedClip();
            }
            drawn
        })?;
        let mut dirty = [part];
        let shown = DXGI_PRESENT_PARAMETERS {
            DirtyRectsCount: 1,
            pDirtyRects: dirty.as_mut_ptr(),
            ..Default::default()
        };
        unsafe { self.swap.Present1(1, DXGI_PRESENT(0), &shown).ok()? };
        self.changed = Some(part);
        Ok(())
    }

    /// Draws the next picture, without showing it yet.
    fn next(
        &mut self,
        ctx: &ID2D1DeviceContext,
        (w, h): (u32, u32),
        draw: impl FnOnce() -> Result<()>,
    ) -> Result<()> {
        unsafe {
            if (w, h) != self.size {
                ctx.SetTarget(None);
                self.swap
                    .ResizeBuffers(0, w, h, DXGI_FORMAT_UNKNOWN, DXGI_SWAP_CHAIN_FLAG(0))?;
                self.size = (w, h);
            }
            let buffer: IDXGISurface = self.swap.GetBuffer(0)?;
            let props = bitmap_props(D2D1_BITMAP_OPTIONS_TARGET | D2D1_BITMAP_OPTIONS_CANNOT_DRAW);
            let target = ctx.CreateBitmapFromDxgiSurface(&buffer, Some(&props))?;
            ctx.SetTarget(&target);
            ctx.BeginDraw();
            let drawn = draw();
            let ended = ctx.EndDraw(None, None);
            ctx.SetTarget(None);
            drawn?;
            ended
        }
    }

    /// Fades the whole picture and moves it `down` pixels, without drawing it again.
    pub fn place(&self, opacity: f32, down: f32) {
        unsafe {
            if let Ok(e) = self.dcomp.CreateEffectGroup() {
                let _ = e.SetOpacity2(opacity);
                let _ = self.visual.SetEffect(&e);
            }
            let _ = self.visual.SetOffsetY2(down);
            let _ = self.dcomp.Commit();
        }
    }

    /// Zooms the whole picture around `centre` (1 = as drawn) and fades it (the blur is not used: it blurred the picture for good), without
    /// drawing it again: the graphics card does it. For the Launchpad coming in and going out.
    pub fn zoom(&self, opacity: f32, scale: f32, _blur: f32, centre: (f32, f32)) {
        unsafe {
            let root = &self.visual;
            let m = windows_numerics::Matrix3x2 {
                m11: scale,
                m12: 0.0,
                m21: 0.0,
                m22: scale,
                m31: centre.0 * (1.0 - scale),
                m32: centre.1 * (1.0 - scale),
            };
            let _ = self.visual.SetTransform2(&m);
            if let Ok(e) = self.dcomp.CreateEffectGroup() {
                let _ = e.SetOpacity2(opacity);
                let _ = root.SetEffect(&e);
            }
            let _ = self.dcomp.Commit();
        }
    }

    /// Tells the compositor to show the window again (after its shape changed).
    pub fn commit(&self) {
        unsafe {
            let _ = self.dcomp.Commit();
        }
    }
}

/// A new Direct2D context on the card.
pub fn context(gpu: &Gpu) -> Result<ID2D1DeviceContext> {
    unsafe {
        gpu.d2d
            .CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)
    }
}

/// A Direct2D context and the bitmaps already on the card.
pub struct Painter {
    ctx: ID2D1DeviceContext,
    /// Icon bitmaps by (exe, size, light theme).
    icons: HashMap<(String, usize, bool), ID2D1Bitmap1>,
}

impl Painter {
    pub fn new(gpu: &Gpu) -> Result<Self> {
        Ok(Painter {
            ctx: unsafe {
                gpu.d2d
                    .CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)?
            },
            icons: HashMap::new(),
        })
    }
}

impl Surface {
    /// 0 = invisible, 1 = whole.
    pub fn fade(&self, opacity: f32) {
        self.win.place(opacity, 0.0);
    }

    pub fn new(gpu: &Gpu, hwnd: HWND, w: u32, h: u32) -> Result<Self> {
        Ok(Surface {
            win: WindowTarget::new(gpu, hwnd, w, h)?,
            painter: Painter::new(gpu)?,
        })
    }

    /// Draws one frame and shows it.
    pub fn draw(&mut self, w: u32, h: u32, scene: &Scene) -> Result<()> {
        let ctx = self.painter.ctx.clone();
        let painter = &mut self.painter;
        self.win.frame(&ctx, w, h, || painter.paint(scene))
    }

    /// Tells the compositor to show the window again (after its shape changed).
    pub fn commit(&self) {
        self.win.commit();
    }
}

/// The soft shadow around the panel, in a window of its own behind the dock that never takes
/// clicks (the dock's window is cut to the panel so that clicks around it reach the desktop).
pub struct Shadow {
    win: WindowTarget,
    ctx: ID2D1DeviceContext,
    /// Panel height it was made for, its corner width and the picture.
    made: Option<(usize, usize, ID2D1Bitmap1)>,
    /// What is on screen: panel height, left, width and window size.
    shown: Option<(usize, f32, f32, u32, u32)>,
}

/// Measured on MyDockFinder: 20% black right at the edge, gone after about 32 px.
const SHADOW_ALPHA: f32 = 0.4;
const SHADOW_SIGMA: f32 = 16.0;

impl Shadow {
    pub fn new(gpu: &Gpu, hwnd: HWND, w: u32, h: u32) -> Result<Self> {
        Ok(Shadow {
            win: WindowTarget::new(gpu, hwnd, w, h)?,
            ctx: context(gpu)?,
            made: None,
            shown: None,
        })
    }

    /// Draws the shadow of the panel `(left, width)` in a window the size of the dock's.
    pub fn draw(&mut self, w: u32, h: u32, m: &Metrics, panel: (f32, f32)) -> Result<()> {
        let ph = m.panel_height();
        let want = Some((ph, panel.0, panel.1, w, h));
        if self.shown == want {
            return Ok(());
        }
        self.shown = want;
        let spread = m.shadow();
        if self.made.as_ref().is_none_or(|(p, _, _)| *p != ph) {
            let corner = spread + m.radius.ceil() as usize + spread;
            let (sw, sh) = (corner * 2 + 1, ph + 2 * spread);
            let px = shadow_pixels(sw, sh, spread, m.radius);
            self.made = Some((ph, corner, upload(&self.ctx, sw, sh, &px)?));
        }
        let Some((_, corner, bmp)) = self.made.as_ref() else {
            return Ok(());
        };
        let ctx = self.ctx.clone();
        self.win.frame(&ctx, w, h, || unsafe {
            ctx.Clear(Some(&color([0, 0, 0], 0.0)));
            let (spread, ph) = (spread as f32, ph as f32);
            let y = h as f32 - m.bottom as f32 - ph - spread;
            let sh = ph + 2.0 * spread;
            let (l, r) = (panel.0 - spread, panel.0 + panel.1 + spread);
            let c = (*corner as f32).min((r - l) / 2.0);
            let sw = (*corner * 2 + 1) as f32;
            // Both ends as they are, the middle column stretched.
            for (x, w, from, fw) in [
                (l, c, 0.0, c),
                (l + c, r - l - 2.0 * c, *corner as f32, 1.0),
                (r - c, c, sw - c, c),
            ] {
                ctx.DrawBitmap(
                    bmp,
                    Some(&rect(x, y, w, sh)),
                    1.0,
                    D2D1_INTERPOLATION_MODE_LINEAR,
                    Some(&rect(from, 0.0, fw, sh)),
                    None,
                );
            }
            // Nothing under the panel: the glass shows what is behind it, and a shadow there
            // would make it darker.
            let hole = rect(panel.0, y + spread, panel.1, ph);
            erase(&ctx, hole, m.radius)
        })
    }

    /// 0 = invisible, 1 = whole.
    pub fn fade(&self, opacity: f32) {
        self.win.place(opacity, 0.0);
    }
}

/// Makes a rounded rectangle see-through again.
pub fn erase(ctx: &ID2D1DeviceContext, r: D2D_RECT_F, radius: f32) -> Result<()> {
    let shape = D2D1_ROUNDED_RECT {
        rect: r,
        radiusX: radius,
        radiusY: radius,
    };
    unsafe {
        ctx.SetPrimitiveBlend(D2D1_PRIMITIVE_BLEND_COPY);
        ctx.FillRoundedRectangle(&shape, &solid(ctx, [0, 0, 0], 0.0)?);
        ctx.SetPrimitiveBlend(D2D1_PRIMITIVE_BLEND_SOURCE_OVER);
    }
    Ok(())
}

/// A blurred black rounded rectangle, `spread` pixels inside a w x h picture (premultiplied).
pub fn shadow_pixels(w: usize, h: usize, spread: usize, radius: f32) -> Vec<u8> {
    let sigma = SHADOW_SIGMA * spread as f32 / crate::render::SHADOW;
    let reach = (sigma * 3.0).ceil() as isize;
    let kernel: Vec<f32> = (-reach..=reach)
        .map(|i| (-(i * i) as f32 / (2.0 * sigma * sigma)).exp())
        .collect();
    let total: f32 = kernel.iter().sum();
    let (hw, hh) = (w as f32 / 2.0, h as f32 / 2.0);
    let (iw, ih) = (hw - spread as f32, hh - spread as f32);
    let shape: Vec<f32> = (0..w * h)
        .map(|i| {
            let dx = ((i % w) as f32 + 0.5 - hw).abs() - (iw - radius);
            let dy = ((i / w) as f32 + 0.5 - hh).abs() - (ih - radius);
            let d = dx.max(0.0).hypot(dy.max(0.0)) + dx.max(dy).min(0.0) - radius;
            (0.5 - d).clamp(0.0, 1.0)
        })
        .collect();
    let blur = |src: &[f32], horizontal: bool| -> Vec<f32> {
        (0..w * h)
            .map(|i| {
                let (x, y) = ((i % w) as isize, (i / w) as isize);
                let mut sum = 0.0;
                for (k, o) in kernel.iter().zip(-reach..=reach) {
                    let (sx, sy) = if horizontal { (x + o, y) } else { (x, y + o) };
                    if sx >= 0 && sy >= 0 && (sx as usize) < w && (sy as usize) < h {
                        sum += k * src[sy as usize * w + sx as usize];
                    }
                }
                sum / total
            })
            .collect()
    };
    blur(&blur(&shape, true), false)
        .iter()
        .flat_map(|a| [0, 0, 0, (a * SHADOW_ALPHA * 255.0).round() as u8])
        .collect()
}

/// Draws one scene off screen and returns its premultiplied BGRA pixels (for `--desenhar`).
pub fn draw_offscreen(gpu: &Gpu, w: u32, h: u32, scene: &Scene) -> Result<Vec<u8>> {
    unsafe {
        let mut p = Painter::new(gpu)?;
        let size = D2D_SIZE_U {
            width: w,
            height: h,
        };
        let target =
            p.ctx
                .CreateBitmap(size, None, 0, &bitmap_props(D2D1_BITMAP_OPTIONS_TARGET))?;
        p.frame(&target, scene)?;
        let read = p.ctx.CreateBitmap(
            size,
            None,
            0,
            &bitmap_props(D2D1_BITMAP_OPTIONS_CPU_READ | D2D1_BITMAP_OPTIONS_CANNOT_DRAW),
        )?;
        read.CopyFromBitmap(None, &target, None)?;
        let map = read.Map(D2D1_MAP_OPTIONS_READ)?;
        let mut px = vec![0u8; (w * h * 4) as usize];
        for y in 0..h as usize {
            let row =
                std::slice::from_raw_parts(map.bits.add(y * map.pitch as usize), w as usize * 4);
            px[y * w as usize * 4..][..w as usize * 4].copy_from_slice(row);
        }
        read.Unmap()?;
        Ok(px)
    }
}

impl Painter {
    /// Draws one scene into a bitmap.
    pub fn frame(&mut self, target: &ID2D1Bitmap1, scene: &Scene) -> Result<()> {
        unsafe {
            self.ctx.SetTarget(target);
            self.ctx.BeginDraw();
            let drawn = self.paint(scene);
            let ended = self.ctx.EndDraw(None, None);
            self.ctx.SetTarget(None);
            drawn?;
            ended
        }
    }

    fn paint(&mut self, s: &Scene) -> Result<()> {
        let ctx = self.ctx.clone();
        let m = s.m;
        unsafe {
            ctx.Clear(Some(&color([0, 0, 0], 0.0)));
            let h = m.window_height() as f32;
            let top = h - m.bottom as f32 - m.panel_height() as f32;
            let (px, pw) = s.layout.panel;
            let ph = m.panel_height() as f32;
            let panel = D2D1_ROUNDED_RECT {
                rect: rect(px, top, pw, ph),
                radiusX: m.radius.min(ph / 2.0),
                radiusY: m.radius.min(ph / 2.0),
            };

            let t = s.theme;
            // The glass itself is under this window (see glass.rs): only its veil is drawn here.
            let (fill, alpha) = if s.glass {
                (t.veil, t.veil_alpha)
            } else {
                (t.solid, 1.0)
            };
            ctx.FillRoundedRectangle(&panel, &solid(&ctx, fill, alpha)?);

            // Thin light line on the edge.
            let line = D2D1_ROUNDED_RECT {
                rect: rect(px + 0.5, top + 0.5, pw - 1.0, ph - 1.0),
                radiusX: panel.radiusX - 0.5,
                radiusY: panel.radiusY - 0.5,
            };
            ctx.DrawRoundedRectangle(&line, &solid(&ctx, t.rim, t.rim_alpha)?, m.rim, None);

            let unit = (m.icon as f32 / 48.0).max(1.0);
            let icon_bottom = top + m.pad_top as f32 + m.icon as f32;
            for (v, &(x, size)) in s.icons.iter().zip(s.layout.slots.iter()) {
                let y = icon_bottom - size - v.lift;
                self.picture(v, t.light, x, y, size)?;
                mark(
                    &ctx,
                    &v.mark,
                    (x + size / 2.0, icon_bottom + m.dot_offset),
                    m,
                    t,
                )?;
                let bar_w = size * 0.8;
                let bar_x = x + (size - bar_w) / 2.0;
                let bar_y = icon_bottom - v.lift - 6.0 * unit;
                if let Some(vol) = v.volume {
                    bar(&ctx, bar_x, bar_y, bar_w, 4.0 * unit, vol, [255, 255, 255])?;
                }
            }
        }
        Ok(())
    }

    /// One icon, with its flash or its pressed look.
    fn picture(&mut self, v: &IconView, light: bool, x: f32, y: f32, size: f32) -> Result<()> {
        let bmp = self.icon_bitmap(v, light)?;
        let ctx = &self.ctx;
        let to = rect(x, y, size, size);
        let draw = |opacity: f32| unsafe {
            ctx.DrawBitmap(
                &bmp,
                Some(&to),
                opacity,
                D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC,
                None,
                None,
            );
        };
        draw(1.0);
        unsafe {
            if v.glow > 0.004 {
                // Adding the icon to itself makes every colour up to 27% stronger.
                ctx.SetPrimitiveBlend(D2D1_PRIMITIVE_BLEND_ADD);
                draw(0.27 * v.glow);
                ctx.SetPrimitiveBlend(D2D1_PRIMITIVE_BLEND_SOURCE_OVER);
            }
            if v.pressed {
                // Opacity masks only work without antialiasing.
                let black = solid(ctx, [0, 0, 0], 0.5)?;
                ctx.SetAntialiasMode(D2D1_ANTIALIAS_MODE_ALIASED);
                ctx.FillOpacityMask(&bmp, &black, Some(&to), None);
                ctx.SetAntialiasMode(D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
            }
        }
        Ok(())
    }

    fn icon_bitmap(&mut self, v: &IconView, light: bool) -> Result<ID2D1Bitmap1> {
        let key = (v.exe.to_string(), v.big.w, light);
        if let Some(b) = self.icons.get(&key) {
            return Ok(b.clone());
        }
        let mut img = icons::with_plate(v.big, light);
        premultiply(&mut img);
        let bmp = upload(&self.ctx, img.w, img.h, &img.px)?;
        self.icons.insert(key, bmp.clone());
        Ok(bmp)
    }
}

/// Everything one frame needs.
pub struct Scene<'a> {
    pub m: &'a Metrics,
    pub icons: &'a [IconView<'a>],
    pub layout: &'a Layout,
    pub theme: &'a Theme,
    /// There is live glass under the window; otherwise the panel is a plain colour.
    pub glass: bool,
}

pub fn bitmap_props(options: D2D1_BITMAP_OPTIONS) -> D2D1_BITMAP_PROPERTIES1 {
    D2D1_BITMAP_PROPERTIES1 {
        pixelFormat: D2D1_PIXEL_FORMAT {
            format: DXGI_FORMAT_B8G8R8A8_UNORM,
            alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
        },
        dpiX: 96.0,
        dpiY: 96.0,
        bitmapOptions: options,
        colorContext: ManuallyDrop::new(None),
    }
}

/// Premultiplied BGRA pixels to a GPU bitmap.
/// Small upright bars over a window. Windows itself stretches them, so moving them does not
/// draw the window again.
pub struct Sticks {
    parent: IDCompositionVisual,
    dcomp: IDCompositionDevice,
    ink: IDXGISwapChain1,
    each: Vec<(IDCompositionVisual, IDCompositionRectangleClip)>,
    size: (f32, f32),
    colour: Option<[u8; 3]>,
    shown: bool,
}

impl Sticks {
    /// `wide` and `tall` in pixels: the width of all of them and how far they can stretch.
    pub fn new(gpu: &Gpu, win: &WindowTarget, count: usize, wide: f32, tall: f32) -> Result<Self> {
        unsafe {
            let ink = chain(gpu, wide.ceil() as u32, tall.ceil() as u32)?;
            let mut each = Vec::new();
            for _ in 0..count {
                let clip = gpu.dcomp.CreateRectangleClip()?;
                let round = wide / 2.0;
                clip.SetLeft2(0.0)?;
                clip.SetRight2(wide)?;
                clip.SetTopLeftRadiusX2(round)?;
                clip.SetTopLeftRadiusY2(round)?;
                clip.SetTopRightRadiusX2(round)?;
                clip.SetTopRightRadiusY2(round)?;
                clip.SetBottomLeftRadiusX2(round)?;
                clip.SetBottomLeftRadiusY2(round)?;
                clip.SetBottomRightRadiusX2(round)?;
                clip.SetBottomRightRadiusY2(round)?;
                let v = gpu.dcomp.CreateVisual()?;
                v.SetContent(&ink)?;
                v.SetClip(&clip)?;
                v.SetBorderMode(DCOMPOSITION_BORDER_MODE_SOFT)?;
                each.push((v, clip));
            }
            Ok(Sticks {
                parent: win.visual.clone(),
                dcomp: gpu.dcomp.clone(),
                ink,
                each,
                size: (wide, tall),
                colour: None,
                shown: false,
            })
        }
    }

    /// The first one starts at `x`, the others `step` after it; all have their middle at `y`.
    pub fn show(
        &mut self,
        ctx: &ID2D1DeviceContext,
        (x, y, step): (f32, f32, f32),
        heights: &[f32],
        colour: [u8; 3],
    ) -> Result<()> {
        unsafe {
            if self.colour != Some(colour) {
                let buffer: IDXGISurface = self.ink.GetBuffer(0)?;
                let options = D2D1_BITMAP_OPTIONS_TARGET | D2D1_BITMAP_OPTIONS_CANNOT_DRAW;
                let target =
                    ctx.CreateBitmapFromDxgiSurface(&buffer, Some(&bitmap_props(options)))?;
                ctx.SetTarget(&target);
                ctx.BeginDraw();
                ctx.Clear(Some(&color(colour, 1.0)));
                let ended = ctx.EndDraw(None, None);
                ctx.SetTarget(None);
                ended?;
                self.ink.Present(0, DXGI_PRESENT(0)).ok()?;
                self.colour = Some(colour);
            }
            let middle = self.size.1 / 2.0;
            for (i, ((v, clip), h)) in self.each.iter().zip(heights).enumerate() {
                let half = h.clamp(self.size.0, self.size.1) / 2.0;
                clip.SetTop2(middle - half)?;
                clip.SetBottom2(middle + half)?;
                if !self.shown {
                    v.SetOffsetX2(x + i as f32 * step)?;
                    v.SetOffsetY2(y - middle)?;
                    self.parent.AddVisual(v, true, None)?;
                }
            }
            self.shown = true;
            self.dcomp.Commit()
        }
    }

    pub fn hide(&mut self) {
        if !std::mem::take(&mut self.shown) {
            return;
        }
        unsafe {
            for (v, _) in &self.each {
                let _ = self.parent.RemoveVisual(v);
            }
            let _ = self.dcomp.Commit();
        }
    }
}

/// A picture that does not change, for the compositor to show ([`crate::glass::Glass::freeze`]).
pub fn still(gpu: &Gpu, img: &Image) -> Result<IDXGISwapChain1> {
    let (w, h) = (img.w as u32, img.h as u32);
    let ink = chain(gpu, w, h)?;
    let ctx = context(gpu)?;
    unsafe {
        let buffer: IDXGISurface = ink.GetBuffer(0)?;
        let options = D2D1_BITMAP_OPTIONS_TARGET | D2D1_BITMAP_OPTIONS_CANNOT_DRAW;
        let target = ctx.CreateBitmapFromDxgiSurface(&buffer, Some(&bitmap_props(options)))?;
        // Drawn, not copied straight into the target: after such a copy the driver of the card
        // keeps 4 MB for the next one.
        let bmp = upload(&ctx, img.w, img.h, &img.px)?;
        ctx.SetTarget(&target);
        ctx.BeginDraw();
        ctx.DrawBitmap(
            &bmp,
            None,
            1.0,
            D2D1_INTERPOLATION_MODE_NEAREST_NEIGHBOR,
            None,
            None,
        );
        let ended = ctx.EndDraw(None, None);
        ctx.SetTarget(None);
        ended?;
        ink.Present(0, DXGI_PRESENT(0)).ok()?;
    }
    Ok(ink)
}

/// A way from one place to another that starts fast and stops softly.
#[derive(Clone, Copy)]
struct Way {
    from: (f32, f32),
    to: (f32, f32),
    began: Instant,
    secs: f32,
}

impl Way {
    fn at(&self, now: Instant) -> (f32, f32) {
        let t = now.duration_since(self.began).as_secs_f32();
        if t >= self.secs {
            return self.to;
        }
        let k = 1.0 - (1.0 - t / self.secs).powi(3);
        let mix = |a: f32, b: f32| a + (b - a) * k;
        (mix(self.from.0, self.to.0), mix(self.from.1, self.to.1))
    }

    /// The same way as [`Way::at`], on one axis, as the numbers DirectComposition wants: how much
    /// the time, its square and its cube count.
    fn cubic(&self, from: f32, to: f32) -> [f32; 3] {
        let (d, s) = (to - from, self.secs);
        [3.0 * d / s, -3.0 * d / (s * s), d / (s * s * s)]
    }
}

/// A small picture over a window, drawn once. Windows itself slides it from one place to the
/// other, at the pace of the screen: the program says where to and draws nothing on the way.
pub struct Slider {
    parent: IDCompositionVisual,
    dcomp: IDCompositionDevice,
    visual: IDCompositionVisual,
    /// Where it is or is going; `None` while it does not show.
    way: Option<Way>,
}

impl Slider {
    /// `draw` draws the picture, `w` by `h` pixels.
    pub fn new(
        gpu: &Gpu,
        win: &WindowTarget,
        ctx: &ID2D1DeviceContext,
        (w, h): (u32, u32),
        draw: impl FnOnce() -> Result<()>,
    ) -> Result<Self> {
        unsafe {
            let ink = chain(gpu, w, h)?;
            let buffer: IDXGISurface = ink.GetBuffer(0)?;
            let options = D2D1_BITMAP_OPTIONS_TARGET | D2D1_BITMAP_OPTIONS_CANNOT_DRAW;
            let target = ctx.CreateBitmapFromDxgiSurface(&buffer, Some(&bitmap_props(options)))?;
            ctx.SetTarget(&target);
            ctx.BeginDraw();
            ctx.Clear(Some(&color([0, 0, 0], 0.0)));
            let drawn = draw();
            let ended = ctx.EndDraw(None, None);
            ctx.SetTarget(None);
            drawn?;
            ended?;
            ink.Present(0, DXGI_PRESENT(0)).ok()?;
            let visual = gpu.dcomp.CreateVisual()?;
            visual.SetContent(&ink)?;
            Ok(Slider {
                parent: win.visual.clone(),
                dcomp: gpu.dcomp.clone(),
                visual,
                way: None,
            })
        }
    }

    /// Slides to `to` (its top left corner) in `secs`, from wherever it is now. If it did not
    /// show, or with no time to take, it is just there.
    pub fn go(&mut self, to: (f32, f32), secs: f32) -> Result<()> {
        if self.way.is_some_and(|w| w.to == to) {
            return Ok(());
        }
        let began = Instant::now();
        let from = self.way.map_or(to, |w| w.at(began));
        let way = Way {
            from,
            to,
            began,
            secs,
        };
        unsafe {
            if secs > 0.0 && from.0 != to.0 {
                self.visual.SetOffsetX(&self.slide(&way, from.0, to.0)?)?;
            } else {
                self.visual.SetOffsetX2(to.0)?;
            }
            if secs > 0.0 && from.1 != to.1 {
                self.visual.SetOffsetY(&self.slide(&way, from.1, to.1)?)?;
            } else {
                self.visual.SetOffsetY2(to.1)?;
            }
            if self.way.is_none() {
                self.parent.AddVisual(&self.visual, true, None)?;
            }
            self.way = Some(way);
            self.dcomp.Commit()
        }
    }

    fn slide(&self, way: &Way, from: f32, to: f32) -> Result<IDCompositionAnimation> {
        let [a, b, c] = way.cubic(from, to);
        unsafe {
            let anim = self.dcomp.CreateAnimation()?;
            anim.AddCubic(0.0, from, a, b, c)?;
            anim.End(way.secs as f64, to)?;
            Ok(anim)
        }
    }

    pub fn hide(&mut self) {
        if self.way.take().is_some() {
            unsafe {
                let _ = self.parent.RemoveVisual(&self.visual);
                let _ = self.dcomp.Commit();
            }
        }
    }
}

pub fn upload(ctx: &ID2D1DeviceContext, w: usize, h: usize, px: &[u8]) -> Result<ID2D1Bitmap1> {
    unsafe {
        ctx.CreateBitmap(
            D2D_SIZE_U {
                width: w as u32,
                height: h as u32,
            },
            Some(px.as_ptr() as *const _),
            (w * 4) as u32,
            &bitmap_props(D2D1_BITMAP_OPTIONS_NONE),
        )
    }
}

pub fn premultiply(img: &mut Image) {
    for p in img.px.as_chunks_mut::<4>().0 {
        let a = p[3] as u32;
        for c in &mut p[..3] {
            *c = ((*c as u32 * a + 127) / 255) as u8;
        }
    }
}

pub fn rect(x: f32, y: f32, w: f32, h: f32) -> D2D_RECT_F {
    D2D_RECT_F {
        left: x,
        top: y,
        right: x + w,
        bottom: y + h,
    }
}

/// Our colours are BGR (like the pixels); Direct2D wants RGB.
pub fn color(c: [u8; 3], a: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: c[2] as f32 / 255.0,
        g: c[1] as f32 / 255.0,
        b: c[0] as f32 / 255.0,
        a,
    }
}

pub fn solid(ctx: &ID2D1DeviceContext, c: [u8; 3], a: f32) -> Result<ID2D1SolidColorBrush> {
    unsafe { ctx.CreateSolidColorBrush(&color(c, a), None) }
}

/// The dot, dash or bar under an icon (see marks.rs), centred at `at`.
fn mark(ctx: &ID2D1DeviceContext, k: &Mark, at: (f32, f32), m: &Metrics, t: &Theme) -> Result<()> {
    if k.width < 0.3 {
        return Ok(());
    }
    let u = m.u;
    let (w, h) = (k.width * u, k.height * u);
    let left = at.0 - w / 2.0;
    let pill = |x: f32, w: f32, grow: f32, c: [u8; 3], a: f32| -> Result<()> {
        let h = h + 2.0 * grow;
        let shape = D2D1_ROUNDED_RECT {
            rect: rect(x - grow, at.1 - h / 2.0, w + 2.0 * grow, h),
            radiusX: h / 2.0,
            radiusY: h / 2.0,
        };
        unsafe { ctx.FillRoundedRectangle(&shape, &solid(ctx, c, a)?) };
        Ok(())
    };
    if k.halo > 0.01 {
        for grow in [1.5, 3.0, 4.5] {
            pill(left, w, grow * u, k.color, 0.14 * k.halo)?;
        }
    }
    let Some(fill) = k.fill else {
        return pill(left, w, 0.0, k.color, k.alpha);
    };
    pill(left, w, 0.0, t.idle, 0.22)?;
    if k.busy {
        let piece = w * 0.35;
        let x = left + (w - piece) * k.glide.unwrap_or(0.0);
        return pill(x, piece, 0.0, k.color, k.alpha);
    }
    let filled = (w * fill.clamp(0.0, 1.0)).max(h);
    pill(left, filled, 0.0, k.color, k.alpha)?;
    if let Some(g) = k.glide {
        // A light runs along the filled part, fading at both ends.
        let piece = (9.0 * u).min(filled);
        let light = 0.55 * (std::f32::consts::PI * g).sin();
        pill(
            left + (filled - piece) * g,
            piece,
            0.0,
            [255, 255, 255],
            light,
        )?;
    }
    Ok(())
}

/// Rounded bar: dark track with a filled part.
fn bar(
    ctx: &ID2D1DeviceContext,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    value: f32,
    col: [u8; 3],
) -> Result<()> {
    let r = h / 2.0;
    unsafe {
        let track = D2D1_ROUNDED_RECT {
            rect: rect(x, y, w, h),
            radiusX: r,
            radiusY: r,
        };
        ctx.FillRoundedRectangle(&track, &solid(ctx, [20, 20, 20], 0.75)?);
        let filled = (w * value.clamp(0.0, 1.0)).max(h);
        let fill = D2D1_ROUNDED_RECT {
            rect: rect(x, y, filled, h),
            radiusX: r,
            radiusY: r,
        };
        ctx.FillRoundedRectangle(&fill, &solid(ctx, col, 1.0)?);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;
    use windows::Win32::Graphics::Direct3D::D3D_FEATURE_LEVEL_11_0;
    use windows::Win32::Graphics::Direct3D11on12::D3D11On12CreateDevice;
    use windows::Win32::Graphics::Direct3D12::{D3D12CreateDevice, ID3D12Device5};
    use windows::Win32::Graphics::Dxgi::{IDXGIAdapter, IDXGIFactory4};
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DestroyWindow, WS_EX_NOREDIRECTIONBITMAP, WS_POPUP,
    };
    use windows::core::w;

    /// A card as Windows leaves it after a reset. It is the one made by software (WARP), so that
    /// the real card, and whoever is using it, feels nothing.
    fn dead() -> Gpu {
        unsafe {
            let factory: IDXGIFactory4 = CreateDXGIFactory2(DXGI_CREATE_FACTORY_FLAGS(0)).unwrap();
            let software: IDXGIAdapter = factory.EnumWarpAdapter().unwrap();
            let mut d12: Option<ID3D12Device5> = None;
            D3D12CreateDevice(&software, D3D_FEATURE_LEVEL_11_0, &mut d12).unwrap();
            let d12 = d12.unwrap();
            let mut d3d = None;
            D3D11On12CreateDevice(
                &d12,
                D3D11_CREATE_DEVICE_BGRA_SUPPORT.0,
                None,
                None,
                0,
                Some(&mut d3d),
                None,
                None,
            )
            .unwrap();
            let gpu = Gpu::on(d3d.unwrap()).unwrap();
            assert!(gpu.alive());
            d12.RemoveDevice();
            gpu
        }
    }

    /// The card was reset while nothing was being drawn, and a window is made after that: it has
    /// to get a new card, not the dead one (the dock was gone until Kraken started again).
    #[test]
    fn a_window_made_after_a_reset_gets_a_new_card() {
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_NOREDIRECTIONBITMAP,
                w!("STATIC"),
                None,
                WS_POPUP,
                0,
                0,
                64,
                64,
                None,
                None,
                None,
                None,
            )
        }
        .unwrap();
        let dead = dead();
        assert!(Surface::new(&dead, hwnd, 64, 64).is_err());

        SHARED.with(|s| *s.borrow_mut() = Some(dead));
        let gpu = Gpu::shared().unwrap();
        let made = Surface::new(&gpu, hwnd, 64, 64).map(|_| ());
        // The healthy one is kept: asking again does not make another.
        let again = Gpu::shared().unwrap();
        assert_eq!(gpu.d3d, again.d3d);

        unsafe { DestroyWindow(hwnd) }.unwrap();
        made.unwrap();
    }

    /// Changing the way in the middle starts from where the picture is seen: what we work out has
    /// to be what Windows shows.
    #[test]
    fn the_way_we_work_out_is_the_one_windows_shows() {
        let began = Instant::now();
        let way = Way {
            from: (100.0, 40.0),
            to: (400.0, -20.0),
            began,
            secs: 0.09,
        };
        let [a, b, c] = way.cubic(100.0, 400.0);
        for ms in [0, 10, 45, 80] {
            let t = ms as f32 / 1000.0;
            let shown = 100.0 + a * t + b * t * t + c * t * t * t;
            let ours = way.at(began + Duration::from_millis(ms)).0;
            assert!((shown - ours).abs() < 0.05, "{ms} ms: {shown} e {ours}");
        }
        assert_eq!(way.at(began + Duration::from_millis(90)), (400.0, -20.0));
    }
}
