//! Live glass: the Windows compositor blurs what is behind a window, on the graphics card and
//! only when it changes (the same way MyDockFinder and the Windows acrylic do it). The effect
//! is ours, so colours and corners are free.

use std::cell::{Cell, RefCell};

use windows::Foundation::{IPropertyValue, PropertyValue};
use windows::Graphics::Effects::{
    IGraphicsEffect, IGraphicsEffect_Impl, IGraphicsEffectSource, IGraphicsEffectSource_Impl,
};
use windows::System::DispatcherQueueController;
use windows::UI::Composition::Desktop::DesktopWindowTarget;
use windows::UI::Composition::{
    CompositionBrush, CompositionEffectSourceParameter, CompositionStretch, Compositor,
    RectangleClip, SpriteVisual,
};
use windows::Win32::Foundation::{E_BOUNDS, E_NOTIMPL, HWND};
use windows::Win32::Graphics::Direct2D::{CLSID_D2D1GaussianBlur, CLSID_D2D1Saturation};
use windows::Win32::Graphics::Dwm::{DWMWA_USE_HOSTBACKDROPBRUSH, DwmSetWindowAttribute};
use windows::Win32::Graphics::Dxgi::IDXGISwapChain1;
use windows::Win32::System::WinRT::Composition::{ICompositorDesktopInterop, ICompositorInterop};
use windows::Win32::System::WinRT::Graphics::Direct2D::{
    GRAPHICS_EFFECT_PROPERTY_MAPPING, IGraphicsEffectD2D1Interop, IGraphicsEffectD2D1Interop_Impl,
};
use windows::Win32::System::WinRT::{
    CreateDispatcherQueueController, DQTAT_COM_NONE, DQTYPE_THREAD_CURRENT, DispatcherQueueOptions,
};
use windows_core::{GUID, HSTRING, Interface, PCWSTR, Result, h, implement};
use windows_numerics::{Vector2, Vector3};

/// How strong the colours behind the glass get: the taskbar is small and can be vivid, a whole
/// window is calmer.
const VIVID: f32 = 1.8;
pub const CALM: f32 = 1.25;
/// How much the second layer blurs what the first one already did.
const DEEPER: f32 = 24.0;

/// The look of a whole window of glass, dark theme: a veil over the window, a sheet over it with
/// the glass blurred once more, and the line around both. The settings and the Central use it.
/// Colour and alpha; without glass the veils cover everything.
pub const WINDOW_DARK: (u32, f32) = (0x0B0B0D, 0.82);
pub const WINDOW_DARK_SOLID: u32 = 0x1B1B1D;
pub const SHEET_DARK: (u32, f32) = (0x000000, 0.32);
pub const LINE_DARK: (u32, f32) = (0xFFFFFF, 0.1);
/// How far inside the window the sheet starts, at 100% scale.
pub const SHEET_EDGE: f32 = 8.0;

/// What the effect reads. The compositor keeps its address without holding it, so it has to
/// live as long as the effect.
struct Source(IGraphicsEffectSource);

// Only the dock's thread touches them.
unsafe impl Send for Source {}
unsafe impl Sync for Source {}

#[derive(Clone, Copy)]
enum Kind {
    Saturation(f32),
    Blur,
}

/// An effect, described the way the compositor asks for it.
#[implement(IGraphicsEffect, IGraphicsEffectSource, IGraphicsEffectD2D1Interop)]
struct Effect {
    kind: Kind,
    source: Source,
}

const SOURCE: &HSTRING = h!("fundo");

impl IGraphicsEffectSource_Impl for Effect_Impl {}

impl IGraphicsEffect_Impl for Effect_Impl {
    fn Name(&self) -> Result<HSTRING> {
        Ok(HSTRING::new())
    }
    fn SetName(&self, _: &HSTRING) -> Result<()> {
        Ok(())
    }
}

impl IGraphicsEffectD2D1Interop_Impl for Effect_Impl {
    fn GetEffectId(&self) -> Result<GUID> {
        Ok(match self.kind {
            Kind::Saturation(_) => CLSID_D2D1Saturation,
            Kind::Blur => CLSID_D2D1GaussianBlur,
        })
    }
    fn GetNamedPropertyMapping(
        &self,
        _: &PCWSTR,
        _: *mut u32,
        _: *mut GRAPHICS_EFFECT_PROPERTY_MAPPING,
    ) -> Result<()> {
        Err(E_NOTIMPL.into())
    }
    fn GetPropertyCount(&self) -> Result<u32> {
        Ok(match self.kind {
            Kind::Saturation(_) => 1,
            Kind::Blur => 3,
        })
    }
    fn GetProperty(&self, i: u32) -> Result<IPropertyValue> {
        match (self.kind, i) {
            (Kind::Saturation(v), 0) => PropertyValue::CreateSingle(v)?.cast(),
            (Kind::Blur, 0) => PropertyValue::CreateSingle(DEEPER)?.cast(),
            // Balanced quality, and nothing dark coming in from outside the edges.
            (Kind::Blur, 1 | 2) => PropertyValue::CreateUInt32(1)?.cast(),
            _ => Err(E_BOUNDS.into()),
        }
    }
    fn GetSource(&self, _: u32) -> Result<IGraphicsEffectSource> {
        Ok(self.source.0.clone())
    }
    fn GetSourceCount(&self) -> Result<u32> {
        Ok(1)
    }
}

/// The Windows compositor for this thread, shared by every window with glass.
#[derive(Clone)]
pub struct Composer {
    compositor: Compositor,
    _queue: DispatcherQueueController,
}

thread_local! {
    static SHARED: RefCell<Option<Composer>> = const { RefCell::new(None) };
}

impl Composer {
    /// The one of this thread: Windows allows a single queue for each.
    pub fn new() -> Result<Self> {
        if let Some(c) = SHARED.with(|s| s.borrow().clone()) {
            return Ok(c);
        }
        let c = Composer::make()?;
        SHARED.with(|s| *s.borrow_mut() = Some(c.clone()));
        Ok(c)
    }

    fn make() -> Result<Self> {
        let queue = unsafe {
            CreateDispatcherQueueController(DispatcherQueueOptions {
                dwSize: std::mem::size_of::<DispatcherQueueOptions>() as u32,
                threadType: DQTYPE_THREAD_CURRENT,
                apartmentType: DQTAT_COM_NONE,
            })?
        };
        Ok(Composer {
            compositor: Compositor::new()?,
            _queue: queue,
        })
    }
    /// What is behind the window, already blurred by Windows, with stronger colours. Fitted to
    /// MyDockFinder over the same screen (2.8% off); the veil over it is in render.rs.
    fn brush(&self, saturation: f32, deeper: bool) -> Result<CompositionBrush> {
        let source = CompositionEffectSourceParameter::Create(SOURCE)?.cast()?;
        let mut effect: IGraphicsEffect = Effect {
            kind: Kind::Saturation(saturation),
            source: Source(source),
        }
        .into();
        if deeper {
            effect = Effect {
                kind: Kind::Blur,
                source: Source(effect.cast()?),
            }
            .into();
        }
        let brush = self
            .compositor
            .CreateEffectFactory(&effect)?
            .CreateBrush()?;
        brush.SetSourceParameter(SOURCE, &self.compositor.CreateHostBackdropBrush()?)?;
        brush.cast()
    }
}

/// The glass of one window, under what the window draws.
pub struct Glass {
    _target: DesktopWindowTarget,
    panel: SpriteVisual,
    clip: RectangleClip,
    /// Where it was last put.
    at: Cell<[f32; 5]>,
}

/// A second piece of glass over the first, blurred once more.
pub struct Inner {
    panel: SpriteVisual,
    clip: RectangleClip,
    /// Where it was last put.
    at: Cell<[f32; 5]>,
}

impl Inner {
    /// In pixels of the window.
    pub fn place(&self, x: f32, y: f32, w: f32, h: f32, r: f32) -> Result<()> {
        let at = [x, y, w, h, r];
        if self.at.replace(at) == at {
            return Ok(());
        }
        place(&self.panel, &self.clip, (x, y, w, h), r)
    }
}

fn place(
    panel: &SpriteVisual,
    clip: &RectangleClip,
    (x, y, w, h): (f32, f32, f32, f32),
    r: f32,
) -> Result<()> {
    panel.SetOffset(Vector3 { x, y, z: 0.0 })?;
    panel.SetSize(Vector2 { x: w, y: h })?;
    clip.SetRight(w)?;
    clip.SetBottom(h)?;
    let r = Vector2 { x: r, y: r };
    clip.SetTopLeftRadius(r)?;
    clip.SetTopRightRadius(r)?;
    clip.SetBottomLeftRadius(r)?;
    clip.SetBottomRightRadius(r)
}

impl Glass {
    pub fn new(c: &Composer, hwnd: HWND) -> Result<Self> {
        Glass::with(c, hwnd, VIVID)
    }

    pub fn with(c: &Composer, hwnd: HWND, saturation: f32) -> Result<Self> {
        unsafe {
            let on = 1i32;
            DwmSetWindowAttribute(
                hwnd,
                DWMWA_USE_HOSTBACKDROPBRUSH,
                &on as *const _ as *const _,
                4,
            )?;
            let interop: ICompositorDesktopInterop = c.compositor.cast()?;
            let target = interop.CreateDesktopWindowTarget(hwnd, false)?;
            let panel = c.compositor.CreateSpriteVisual()?;
            panel.SetBrush(&c.brush(saturation, false)?)?;
            let clip = c.compositor.CreateRectangleClip()?;
            panel.SetClip(&clip)?;
            target.SetRoot(&panel)?;
            Ok(Glass {
                _target: target,
                panel,
                clip,
                at: Cell::default(),
            })
        }
    }
    /// Rounded rectangle of the window covered by glass.
    pub fn place(&self, x: f32, y: f32, w: f32, h: f32, r: f32) -> Result<()> {
        let at = [x, y, w, h, r];
        if self.at.replace(at) == at {
            return Ok(());
        }
        place(&self.panel, &self.clip, (x, y, w, h), r)
    }

    /// Shows `picture` (stretched to all of it) in place of what is behind the window. The live
    /// glass is over: what moves behind costs nothing more.
    pub fn freeze(&self, c: &Composer, hwnd: HWND, picture: &IDXGISwapChain1) -> Result<()> {
        unsafe {
            let interop: ICompositorInterop = c.compositor.cast()?;
            let surface = interop.CreateCompositionSurfaceForSwapChain(picture)?;
            let brush = c.compositor.CreateSurfaceBrushWithSurface(&surface)?;
            brush.SetStretch(CompositionStretch::Fill)?;
            self.panel.SetBrush(&brush)?;
            let off = 0i32;
            DwmSetWindowAttribute(
                hwnd,
                DWMWA_USE_HOSTBACKDROPBRUSH,
                &off as *const _ as *const _,
                4,
            )
        }
    }

    /// Glass over this glass, for a whole window.
    pub fn inner(&self, c: &Composer) -> Result<Inner> {
        let panel = c.compositor.CreateSpriteVisual()?;
        panel.SetBrush(&c.brush(CALM, true)?)?;
        let clip = c.compositor.CreateRectangleClip()?;
        panel.SetClip(&clip)?;
        self.panel.Children()?.InsertAtTop(&panel)?;
        Ok(Inner {
            panel,
            clip,
            at: Cell::default(),
        })
    }

    /// 0 = invisible, 1 = whole.
    pub fn set_opacity(&self, opacity: f32) {
        let _ = self.panel.SetOpacity(opacity);
    }
}
