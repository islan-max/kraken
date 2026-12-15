//! Drawing of the dock on the graphics card: Direct2D draws into a DXGI swap chain that
//! DirectComposition shows in the dock window. Icons and the glass are uploaded once as GPU
//! bitmaps; each frame only places them, so a frame costs almost nothing on the CPU.

use std::collections::HashMap;
use std::mem::ManuallyDrop;

use windows::Win32::Foundation::{HMODULE, HWND};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D_RECT_F, D2D_SIZE_U, D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_PIXEL_FORMAT,
};
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_HARDWARE;
use windows::Win32::Graphics::Direct3D11::{
    D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_SDK_VERSION, D3D11CreateDevice, ID3D11Device,
};
use windows::Win32::Graphics::DirectComposition::{
    DCompositionCreateDevice, IDCompositionDevice, IDCompositionTarget, IDCompositionVisual,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_ALPHA_MODE_PREMULTIPLIED, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_FORMAT_UNKNOWN,
    DXGI_SAMPLE_DESC,
};
use windows::Win32::Graphics::Dxgi::{
    CreateDXGIFactory2, DXGI_CREATE_FACTORY_FLAGS, DXGI_PRESENT, DXGI_SCALING_STRETCH,
    DXGI_SWAP_CHAIN_DESC1, DXGI_SWAP_CHAIN_FLAG, DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
    DXGI_USAGE_RENDER_TARGET_OUTPUT, IDXGIDevice, IDXGIFactory2, IDXGISurface, IDXGISwapChain1,
};
use windows::core::{Interface, Result};
use windows_numerics::{Matrix3x2, Vector2};

use crate::backdrop::Backdrop;
use crate::icons::{self, Image};
use crate::render::{IconView, Layout, Metrics, Theme};

/// The graphics card, shared by every dock (cloning only copies references).
#[derive(Clone)]
pub struct Gpu {
    d3d: ID3D11Device,
    factory: IDXGIFactory2,
    d2d: ID2D1Device,
    dcomp: IDCompositionDevice,
}

impl Gpu {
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
            let d3d: ID3D11Device = d3d.ok_or_else(windows::core::Error::empty)?;
            let dxgi: IDXGIDevice = d3d.cast()?;
            let factory: IDXGIFactory2 = CreateDXGIFactory2(DXGI_CREATE_FACTORY_FLAGS(0))?;
            let d2f: ID2D1Factory1 = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let d2d = d2f.CreateDevice(&dxgi)?;
            let dcomp: IDCompositionDevice = DCompositionCreateDevice(&dxgi)?;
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
    _visual: IDCompositionVisual,
    dcomp: IDCompositionDevice,
    size: (u32, u32),
}

impl WindowTarget {
    pub fn new(gpu: &Gpu, hwnd: HWND, w: u32, h: u32) -> Result<Self> {
        unsafe {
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
            let swap = gpu
                .factory
                .CreateSwapChainForComposition(&gpu.d3d, &desc, None)?;
            let target = gpu.dcomp.CreateTargetForHwnd(hwnd, true)?;
            let visual = gpu.dcomp.CreateVisual()?;
            visual.SetContent(&swap)?;
            target.SetRoot(&visual)?;
            gpu.dcomp.Commit()?;
            Ok(WindowTarget {
                swap,
                _target: target,
                _visual: visual,
                dcomp: gpu.dcomp.clone(),
                size: (w.max(1), h.max(1)),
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
        unsafe {
            let (w, h) = (w.max(1), h.max(1));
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
            ended?;
            self.swap.Present(1, DXGI_PRESENT(0)).ok()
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
    /// Icon bitmaps by (exe, size, hovered).
    icons: HashMap<(String, usize), ID2D1Bitmap1>,
    /// The glass, and which capture it came from.
    glass: Option<(u64, ID2D1Bitmap1)>,
}

impl Painter {
    fn new(gpu: &Gpu) -> Result<Self> {
        Ok(Painter {
            ctx: unsafe {
                gpu.d2d
                    .CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)?
            },
            icons: HashMap::new(),
            glass: None,
        })
    }
}

impl Surface {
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

    /// Forgets the icon bitmaps (icons changed or were resized).
    pub fn forget_icons(&mut self) {
        self.painter.icons.clear();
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
            Ok(())
        })
    }
}

/// A blurred black rounded rectangle, `spread` pixels inside a w x h picture (premultiplied).
fn shadow_pixels(w: usize, h: usize, spread: usize, radius: f32) -> Vec<u8> {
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
    fn frame(&mut self, target: &ID2D1Bitmap1, scene: &Scene) -> Result<()> {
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

            // Glass: the blurred screen, scaled up and placed where it was captured.
            let t = s.theme;
            match s.backdrop {
                Some((b, wx, wy)) => {
                    let bmp = self.glass_bitmap(b)?;
                    let bp = D2D1_BITMAP_BRUSH_PROPERTIES1 {
                        extendModeX: D2D1_EXTEND_MODE_CLAMP,
                        extendModeY: D2D1_EXTEND_MODE_CLAMP,
                        interpolationMode: D2D1_INTERPOLATION_MODE_LINEAR,
                    };
                    let brush = ctx.CreateBitmapBrush(&bmp, Some(&bp), None)?;
                    let f = b.factor as f32;
                    brush.SetTransform(&Matrix3x2 {
                        m11: f,
                        m12: 0.0,
                        m21: 0.0,
                        m22: f,
                        m31: (b.left - wx) as f32,
                        m32: (b.top - wy) as f32,
                    });
                    ctx.FillRoundedRectangle(&panel, &brush);
                }
                None => ctx.FillRoundedRectangle(&panel, &solid(&ctx, t.solid, 1.0)?),
            }
            ctx.FillRoundedRectangle(&panel, &solid(&ctx, t.veil, t.veil_alpha)?);

            // Thin light line on the edge.
            let line = D2D1_ROUNDED_RECT {
                rect: rect(px + 0.5, top + 0.5, pw - 1.0, ph - 1.0),
                radiusX: panel.radiusX - 0.5,
                radiusY: panel.radiusY - 0.5,
            };
            ctx.DrawRoundedRectangle(&line, &solid(&ctx, t.rim, t.rim_alpha)?, m.rim, None);

            let icon_top = top + m.pad_top as f32;
            let sep = solid(&ctx, t.idle, t.separator_alpha)?;
            for x in s.layout.separators {
                let w = m.rim.floor().max(1.0);
                ctx.FillRectangle(&rect(x.floor(), icon_top, w, m.icon as f32), &sep);
            }
            let (x, size) = s.layout.trash;
            let bottom = icon_top + m.icon as f32 + (m.icon as f32 * 5.0 / 48.0).round();
            self.picture(&s.trash, x, bottom - size, size)?;

            let unit = (m.icon as f32 / 48.0).max(1.0);
            let icon_bottom = top + m.pad_top as f32 + m.icon as f32;
            for (v, &(x, size)) in s.icons.iter().zip(s.layout.slots.iter()) {
                let y = icon_bottom - size - v.lift;
                self.picture(v, x, y, size)?;
                // Dot under the icon; coloured when the app wants something.
                let (col, alpha) = v.alert.map_or((t.idle, t.idle_alpha), |c| (c, 1.0));
                ctx.FillEllipse(
                    &D2D1_ELLIPSE {
                        point: Vector2 {
                            x: x + size / 2.0,
                            y: icon_bottom + m.dot_offset,
                        },
                        radiusX: m.dot / 2.0,
                        radiusY: m.dot / 2.0,
                    },
                    &solid(&ctx, col, alpha)?,
                );
                let bar_w = size * 0.8;
                let bar_x = x + (size - bar_w) / 2.0;
                let bar_y = icon_bottom - v.lift - 6.0 * unit;
                if let Some((p, col)) = v.progress {
                    bar(&ctx, bar_x, bar_y, bar_w, 4.0 * unit, p, col)?;
                }
                if let Some(vol) = v.volume {
                    bar(
                        &ctx,
                        bar_x,
                        bar_y - 6.0 * unit,
                        bar_w,
                        4.0 * unit,
                        vol,
                        [255, 255, 255],
                    )?;
                }
            }
        }
        Ok(())
    }

    /// One icon, with its flash or its pressed look.
    fn picture(&mut self, v: &IconView, x: f32, y: f32, size: f32) -> Result<()> {
        let bmp = self.icon_bitmap(v)?;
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

    fn glass_bitmap(&mut self, b: &Backdrop) -> Result<ID2D1Bitmap1> {
        if let Some((key, bmp)) = &self.glass
            && *key == b.key()
        {
            return Ok(bmp.clone());
        }
        let bmp = upload(&self.ctx, b.w, b.h, &b.px)?;
        self.glass = Some((b.key(), bmp.clone()));
        Ok(bmp)
    }

    fn icon_bitmap(&mut self, v: &IconView) -> Result<ID2D1Bitmap1> {
        let key = (v.exe.to_string(), v.big.w);
        if let Some(b) = self.icons.get(&key) {
            return Ok(b.clone());
        }
        let mut img = if v.plate {
            icons::with_plate(v.big)
        } else {
            v.big.clone()
        };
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
    pub trash: IconView<'a>,
    pub layout: &'a Layout,
    pub theme: &'a Theme,
    /// Blurred screen and the window's top-left corner on the screen.
    pub backdrop: Option<(&'a Backdrop, i32, i32)>,
}

pub(crate) fn bitmap_props(options: D2D1_BITMAP_OPTIONS) -> D2D1_BITMAP_PROPERTIES1 {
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
pub(crate) fn upload(
    ctx: &ID2D1DeviceContext,
    w: usize,
    h: usize,
    px: &[u8],
) -> Result<ID2D1Bitmap1> {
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

pub(crate) fn premultiply(img: &mut Image) {
    for p in img.px.as_chunks_mut::<4>().0 {
        let a = p[3] as u32;
        for c in &mut p[..3] {
            *c = ((*c as u32 * a + 127) / 255) as u8;
        }
    }
}

pub(crate) fn rect(x: f32, y: f32, w: f32, h: f32) -> D2D_RECT_F {
    D2D_RECT_F {
        left: x,
        top: y,
        right: x + w,
        bottom: y + h,
    }
}

/// Our colours are BGR (like the pixels); Direct2D wants RGB.
pub(crate) fn color(c: [u8; 3], a: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: c[2] as f32 / 255.0,
        g: c[1] as f32 / 255.0,
        b: c[0] as f32 / 255.0,
        a,
    }
}

pub(crate) fn solid(ctx: &ID2D1DeviceContext, c: [u8; 3], a: f32) -> Result<ID2D1SolidColorBrush> {
    unsafe { ctx.CreateSolidColorBrush(&color(c, a), None) }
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
