//! The pictures of a screen, straight from the compositor of Windows: they stay in the memory of
//! the graphics card, from the screen to the encoder.

use std::sync::mpsc::Sender;

use windows::Foundation::TypedEventHandler;
use windows::Graphics::Capture::{
    Direct3D11CaptureFrame, Direct3D11CaptureFramePool, GraphicsCaptureAccess,
    GraphicsCaptureAccessKind, GraphicsCaptureItem, GraphicsCaptureSession,
};
use windows::Graphics::DirectX::Direct3D11::IDirect3DDevice;
use windows::Graphics::DirectX::DirectXPixelFormat;
use windows::Win32::Foundation::{HMODULE, POINT, RECT};
use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_HARDWARE;
use windows::Win32::Graphics::Direct3D11::{
    D3D11_BOX, D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_CREATE_DEVICE_VIDEO_SUPPORT,
    D3D11_SDK_VERSION, D3D11CreateDevice, ID3D11Device, ID3D11DeviceContext, ID3D11Multithread,
    ID3D11Texture2D,
};
use windows::Win32::Graphics::Dxgi::IDXGIDevice;
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, HMONITOR, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint,
};
use windows::Win32::System::WinRT::Direct3D11::{
    CreateDirect3D11DeviceFromDXGIDevice, IDirect3DDxgiInterfaceAccess,
};
use windows::Win32::System::WinRT::Graphics::Capture::IGraphicsCaptureItemInterop;
use windows::core::{Interface, Result, factory};

use crate::Msg;

const BUFFERS: i32 = 3;

pub struct Screen {
    pub device: ID3D11Device,
    context: ID3D11DeviceContext,
    pool: Direct3D11CaptureFramePool,
    session: GraphicsCaptureSession,
    /// The part of the screen that goes to the video, in its own pixels.
    part: D3D11_BOX,
    whole: (i32, i32),
    /// The newest picture, until its turn comes.
    held: Option<Direct3D11CaptureFrame>,
}

/// The video formats only take even sizes.
fn even(v: i32) -> i32 {
    v & !1
}

/// The part of the screen `all` that is inside `area`, from the corner of the screen.
fn inside(area: RECT, all: RECT) -> Option<RECT> {
    let left = area.left.max(all.left) - all.left;
    let top = area.top.max(all.top) - all.top;
    let w = even(area.right.min(all.right) - all.left - left);
    let h = even(area.bottom.min(all.bottom) - all.top - top);
    (w > 0 && h > 0).then_some(RECT {
        left,
        top,
        right: left + w,
        bottom: top + h,
    })
}

fn monitor(area: RECT) -> (HMONITOR, RECT) {
    let middle = POINT {
        x: (area.left + area.right) / 2,
        y: (area.top + area.bottom) / 2,
    };
    let mut mi = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    unsafe {
        let m = MonitorFromPoint(middle, MONITOR_DEFAULTTONEAREST);
        let _ = GetMonitorInfoW(m, &mut mi);
        (m, mi.rcMonitor)
    }
}

impl Screen {
    /// The screen that has the middle of the area.
    pub fn open(area: RECT, tell: Sender<Msg>) -> Result<Self> {
        let (monitor, all) = monitor(area);
        let part = inside(area, all).ok_or(windows::Win32::Foundation::E_INVALIDARG)?;
        let (mut device, mut context) = (None, None);
        unsafe {
            D3D11CreateDevice(
                None,
                D3D_DRIVER_TYPE_HARDWARE,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT | D3D11_CREATE_DEVICE_VIDEO_SUPPORT,
                None,
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                Some(&mut context),
            )?;
        }
        let (device, context) = (device.unwrap(), context.unwrap());
        // The encoder uses the card from threads of its own.
        unsafe {
            let _ = context
                .cast::<ID3D11Multithread>()?
                .SetMultithreadProtected(true);
        }
        let dxgi: IDXGIDevice = device.cast()?;
        let winrt: IDirect3DDevice =
            unsafe { CreateDirect3D11DeviceFromDXGIDevice(&dxgi)? }.cast()?;
        let interop = factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>()?;
        let item: GraphicsCaptureItem = unsafe { interop.CreateForMonitor(monitor)? };
        let size = item.Size()?;
        let format = DirectXPixelFormat::B8G8R8A8UIntNormalized;
        let pool = Direct3D11CaptureFramePool::CreateFreeThreaded(&winrt, format, BUFFERS, size)?;
        let arrived = tell.clone();
        pool.FrameArrived(&TypedEventHandler::new(move |_, _| {
            let _ = arrived.send(Msg::Picture);
            Ok(())
        }))?;
        // The screen was unplugged.
        item.Closed(&TypedEventHandler::new(move |_, _| {
            let _ = tell.send(Msg::Stop);
            Ok(())
        }))?;
        let session = pool.CreateCaptureSession(&item)?;
        // The yellow line around the screen: the Central is what says that it is recording.
        let free = GraphicsCaptureAccess::RequestAccessAsync(GraphicsCaptureAccessKind::Borderless)
            .and_then(|a| a.join());
        if free.is_ok() {
            let _ = session.SetIsBorderRequired(false);
        }
        Ok(Screen {
            device,
            context,
            pool,
            session,
            part: D3D11_BOX {
                left: part.left as u32,
                top: part.top as u32,
                front: 0,
                right: part.right as u32,
                bottom: part.bottom as u32,
                back: 1,
            },
            whole: (size.Width, size.Height),
            held: None,
        })
    }

    pub fn start(&self) -> Result<()> {
        self.session.StartCapture()
    }

    /// The size of the video.
    pub fn size(&self) -> (u32, u32) {
        let p = &self.part;
        (p.right - p.left, p.bottom - p.top)
    }

    /// Keeps the newest picture that Windows has. False when the screen has another size now.
    pub fn take(&mut self) -> bool {
        while let Ok(frame) = self.pool.TryGetNextFrame() {
            if let Some(old) = self.held.replace(frame) {
                let _ = old.Close();
            }
        }
        let size = self.held.as_ref().and_then(|f| f.ContentSize().ok());
        size.is_none_or(|s| (s.Width, s.Height) == self.whole)
    }

    pub fn waiting(&self) -> bool {
        self.held.is_some()
    }

    /// The picture that was kept, and when it was on the screen.
    pub fn next(&mut self) -> Option<(Direct3D11CaptureFrame, i64)> {
        let frame = self.held.take()?;
        let at = frame.SystemRelativeTime().ok()?.duration;
        Some((frame, at))
    }

    /// Copies the part of the picture that is recorded.
    pub fn copy(&self, from: &Direct3D11CaptureFrame, to: &ID3D11Texture2D, i: u32) -> Result<()> {
        let from: IDirect3DDxgiInterfaceAccess = from.Surface()?.cast()?;
        unsafe {
            let from: ID3D11Texture2D = from.GetInterface()?;
            self.context
                .CopySubresourceRegion(to, i, 0, 0, 0, &from, 0, Some(&self.part));
        }
        Ok(())
    }

    pub fn close(&mut self) {
        let _ = self.session.Close();
        let _ = self.pool.Close();
        self.held = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(left: i32, top: i32, right: i32, bottom: i32) -> RECT {
        RECT {
            left,
            top,
            right,
            bottom,
        }
    }

    #[test]
    fn the_part_is_even_and_stays_in_its_screen() {
        let second = r(-1920, 100, 0, 1180);
        assert_eq!(
            inside(r(-1000, 200, -499, 401), second),
            Some(r(920, 100, 1420, 300))
        );
        // What is over the edge belongs to another screen.
        assert_eq!(
            inside(r(-100, 100, 500, 300), second),
            Some(r(1820, 0, 1920, 200))
        );
        assert_eq!(inside(r(10, 100, 500, 300), second), None);
        assert_eq!(inside(second, second), Some(r(0, 0, 1920, 1080)));
    }
}
