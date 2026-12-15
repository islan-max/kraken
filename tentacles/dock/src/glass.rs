//! Live glass: the Windows compositor blurs what is behind a window, on the graphics card and
//! only when it changes (the same way MyDockFinder and the Windows acrylic do it). The effect
//! is ours, so colours and corners are free.

use windows::Foundation::{IPropertyValue, PropertyValue};
use windows::Graphics::Effects::{
    IGraphicsEffect, IGraphicsEffect_Impl, IGraphicsEffectSource, IGraphicsEffectSource_Impl,
};
use windows::System::DispatcherQueueController;
use windows::UI::Composition::Desktop::DesktopWindowTarget;
use windows::UI::Composition::{
    CompositionBrush, CompositionEffectSourceParameter, Compositor, RectangleClip, SpriteVisual,
};
use windows::Win32::Foundation::{E_BOUNDS, E_NOTIMPL, HWND};
use windows::Win32::Graphics::Direct2D::CLSID_D2D1Saturation;
use windows::Win32::Graphics::Dwm::{DWMWA_USE_HOSTBACKDROPBRUSH, DwmSetWindowAttribute};
use windows::Win32::System::WinRT::Composition::ICompositorDesktopInterop;
use windows::Win32::System::WinRT::Graphics::Direct2D::{
    GRAPHICS_EFFECT_PROPERTY_MAPPING, IGraphicsEffectD2D1Interop, IGraphicsEffectD2D1Interop_Impl,
};
use windows::Win32::System::WinRT::{
    CreateDispatcherQueueController, DQTAT_COM_NONE, DQTYPE_THREAD_CURRENT, DispatcherQueueOptions,
};
use windows_core::{GUID, HSTRING, Interface, PCWSTR, Result, h, implement};
use windows_numerics::{Vector2, Vector3};

const SATURATION: f32 = 1.8;

/// What the effect reads. The compositor keeps its address without holding it, so it has to
/// live as long as the effect.
struct Source(IGraphicsEffectSource);

// Only the dock's thread touches them.
unsafe impl Send for Source {}
unsafe impl Sync for Source {}

/// The saturation effect, described the way the compositor asks for it.
#[implement(IGraphicsEffect, IGraphicsEffectSource, IGraphicsEffectD2D1Interop)]
struct Effect {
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
        Ok(CLSID_D2D1Saturation)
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
        Ok(1)
    }
    fn GetProperty(&self, i: u32) -> Result<IPropertyValue> {
        if i > 0 {
            return Err(E_BOUNDS.into());
        }
        PropertyValue::CreateSingle(SATURATION)?.cast()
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

impl Composer {
    pub fn new() -> Result<Self> {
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
    fn brush(&self) -> Result<CompositionBrush> {
        let source = CompositionEffectSourceParameter::Create(SOURCE)?.cast()?;
        let effect: IGraphicsEffect = Effect {
            source: Source(source),
        }
        .into();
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
}

impl Glass {
    pub fn new(c: &Composer, hwnd: HWND) -> Result<Self> {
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
            panel.SetBrush(&c.brush()?)?;
            let clip = c.compositor.CreateRectangleClip()?;
            panel.SetClip(&clip)?;
            target.SetRoot(&panel)?;
            Ok(Glass {
                _target: target,
                panel,
                clip,
            })
        }
    }
    /// Rounded rectangle of the window covered by glass.
    pub fn place(&self, x: f32, y: f32, w: f32, h: f32, r: f32) -> Result<()> {
        self.panel.SetOffset(Vector3 { x, y, z: 0.0 })?;
        self.panel.SetSize(Vector2 { x: w, y: h })?;
        self.clip.SetRight(w)?;
        self.clip.SetBottom(h)?;
        let r = Vector2 { x: r, y: r };
        self.clip.SetTopLeftRadius(r)?;
        self.clip.SetTopRightRadius(r)?;
        self.clip.SetBottomLeftRadius(r)?;
        self.clip.SetBottomRightRadius(r)
    }

    /// 0 = invisible, 1 = whole.
    pub fn set_opacity(&self, opacity: f32) {
        let _ = self.panel.SetOpacity(opacity);
    }
}
