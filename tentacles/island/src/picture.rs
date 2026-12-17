//! Pictures of covers and of what was copied: opened by Windows, cut to a square.

use kraken_core::win::WideStr;
use windows::Win32::Foundation::GENERIC_WRITE;
use windows::Win32::Graphics::Gdi::{HBITMAP, HPALETTE};
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_ContainerFormatPng, GUID_WICPixelFormat32bppPBGRA,
    IWICBitmapSource, IWICImagingFactory, WICBitmapAlphaChannelOption, WICBitmapDitherTypeNone,
    WICBitmapEncoderNoCache, WICBitmapIgnoreAlpha, WICBitmapInterpolationModeFant,
    WICBitmapPaletteTypeCustom, WICBitmapUsePremultipliedAlpha, WICDecodeMetadataCacheOnDemand,
    WICRect,
};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::core::{Interface, Result};

fn factory() -> Result<IWICImagingFactory> {
    unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER) }
}

/// A picture file in memory as `size` x `size` premultiplied BGRA pixels, cut at the middle.
pub fn square(file: &[u8], size: u32) -> Result<Vec<u8>> {
    unsafe {
        let f = factory()?;
        let stream = f.CreateStream()?;
        stream.InitializeFromMemory(file)?;
        let decoder =
            f.CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnDemand)?;
        cut(&f, &decoder.GetFrame(0)?.cast()?, size)
    }
}

/// The same for a picture of the clipboard.
pub fn square_of(bitmap: HBITMAP, size: u32) -> Result<Vec<u8>> {
    from_bitmap(bitmap, size, WICBitmapIgnoreAlpha)
}

/// The same for an icon of the shell, that has transparent parts.
pub fn icon_of(bitmap: HBITMAP, size: u32) -> Result<Vec<u8>> {
    from_bitmap(bitmap, size, WICBitmapUsePremultipliedAlpha)
}

fn from_bitmap(bitmap: HBITMAP, size: u32, alpha: WICBitmapAlphaChannelOption) -> Result<Vec<u8>> {
    unsafe {
        let f = factory()?;
        let b = f.CreateBitmapFromHBITMAP(bitmap, HPALETTE::default(), alpha)?;
        cut(&f, &b.cast()?, size)
    }
}

unsafe fn cut(f: &IWICImagingFactory, from: &IWICBitmapSource, size: u32) -> Result<Vec<u8>> {
    unsafe {
        let (mut w, mut h) = (0, 0);
        from.GetSize(&mut w, &mut h)?;
        let side = w.min(h).max(1);
        let middle = WICRect {
            X: ((w - side) / 2) as i32,
            Y: ((h - side) / 2) as i32,
            Width: side as i32,
            Height: side as i32,
        };
        let clip = f.CreateBitmapClipper()?;
        clip.Initialize(from, &middle)?;
        let scaled = f.CreateBitmapScaler()?;
        scaled.Initialize(&clip, size, size, WICBitmapInterpolationModeFant)?;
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

/// Writes a picture of the clipboard as PNG.
pub fn save(bitmap: HBITMAP, path: &std::path::Path) -> Result<()> {
    unsafe {
        let f = factory()?;
        let b = f.CreateBitmapFromHBITMAP(bitmap, HPALETTE::default(), WICBitmapIgnoreAlpha)?;
        let stream = f.CreateStream()?;
        let name = WideStr::new(&path.to_string_lossy());
        stream.InitializeFromFilename(name.pcwstr(), GENERIC_WRITE.0)?;
        let encoder = f.CreateEncoder(&GUID_ContainerFormatPng, std::ptr::null())?;
        encoder.Initialize(&stream, WICBitmapEncoderNoCache)?;
        let mut frame = None;
        encoder.CreateNewFrame(&mut frame, std::ptr::null_mut())?;
        let frame = frame.ok_or_else(windows::core::Error::empty)?;
        frame.Initialize(None)?;
        frame.WriteSource(&b, std::ptr::null())?;
        frame.Commit()?;
        encoder.Commit()
    }
}

/// The colour a picture is remembered by: the vivid pixels count the most. Bright enough to be
/// read over black.
pub fn colour(px: &[u8]) -> [u8; 3] {
    let mut sum = [0.0f32; 3];
    let mut total = 0.0;
    for p in px.as_chunks::<4>().0.iter().step_by(7) {
        let hi = p[0].max(p[1]).max(p[2]) as f32;
        let lo = p[0].min(p[1]).min(p[2]) as f32;
        let vivid = (hi - lo) / 255.0;
        let weight = vivid * vivid * (hi / 255.0) + 0.0005;
        for (s, c) in sum.iter_mut().zip(p) {
            *s += *c as f32 * weight;
        }
        total += weight;
    }
    let c = sum.map(|s| (s / total.max(0.0001)) as u8);
    kraken_dock::duo::readable(c, false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_vivid_part_gives_the_colour() {
        // Nine grey pixels for each orange one, among the ones that are looked at.
        let px: Vec<u8> = (0..700)
            .flat_map(|i| {
                if i / 7 % 10 == 0 {
                    [30, 120, 240, 255]
                } else {
                    [90, 90, 90, 255]
                }
            })
            .collect();
        let [b, _, r] = colour(&px);
        assert!(r > b + 80, "{b} {r}");
    }
}
