//! The icon of an app, as Windows draws it in the Start menu.

use kraken_core::win::WideStr;
use windows::Win32::Foundation::SIZE;
use windows::Win32::Graphics::Gdi::{DeleteObject, HGDIOBJ, HPALETTE};
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_WICPixelFormat32bppPBGRA, IWICImagingFactory,
    WICBitmapDitherTypeNone, WICBitmapInterpolationModeFant, WICBitmapPaletteTypeCustom,
    WICBitmapUsePremultipliedAlpha,
};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::Win32::UI::Shell::{
    IShellItemImageFactory, SHCreateItemFromParsingName, SIIGBF_BIGGERSIZEOK, SIIGBF_ICONONLY,
};
use windows::core::Result;

/// `size` x `size` premultiplied BGRA pixels of the icon of the app `id`.
pub fn load(id: &str, size: u32) -> Result<Vec<u8>> {
    unsafe {
        let path = WideStr::new(&format!(r"shell:AppsFolder\{id}"));
        let item: IShellItemImageFactory = SHCreateItemFromParsingName(path.pcwstr(), None)?;
        let side = SIZE {
            cx: size as i32,
            cy: size as i32,
        };
        let bitmap = item.GetImage(side, SIIGBF_ICONONLY | SIIGBF_BIGGERSIZEOK)?;
        let px = pixels(bitmap, size);
        let _ = DeleteObject(HGDIOBJ(bitmap.0));
        px
    }
}

fn pixels(bitmap: windows::Win32::Graphics::Gdi::HBITMAP, size: u32) -> Result<Vec<u8>> {
    unsafe {
        let f: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let from =
            f.CreateBitmapFromHBITMAP(bitmap, HPALETTE::default(), WICBitmapUsePremultipliedAlpha)?;
        let scaled = f.CreateBitmapScaler()?;
        scaled.Initialize(&from, size, size, WICBitmapInterpolationModeFant)?;
        let out = f.CreateFormatConverter()?;
        out.Initialize(
            &scaled,
            &GUID_WICPixelFormat32bppPBGRA,
            WICBitmapDitherTypeNone,
            None,
            0.0,
            WICBitmapPaletteTypeCustom,
        )?;
        let mut px = vec![0u8; (size * size * 4) as usize];
        out.CopyPixels(std::ptr::null(), size * 4, &mut px)?;
        Ok(px)
    }
}
