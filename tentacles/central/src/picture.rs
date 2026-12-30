//! The pictures that were copied: kept as PNG, which is many times smaller than what the
//! clipboard gives, with a small one to show. Windows opens and writes them (WIC). It takes tens
//! of milliseconds, so only the threads of the clipboard call it.

use windows::Win32::Foundation::GENERIC_READ;
use windows::Win32::Graphics::Gdi::{BI_BITFIELDS, BITMAPINFOHEADER};
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_ContainerFormatPng, GUID_WICPixelFormat24bppBGR,
    GUID_WICPixelFormat32bppBGRA, GUID_WICPixelFormat32bppPBGRA, IWICBitmapSource,
    IWICImagingFactory, WICBitmapDitherTypeNone, WICBitmapEncoderNoCache,
    WICBitmapInterpolationModeFant, WICBitmapPaletteTypeCustom, WICDecodeMetadataCacheOnDemand,
};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, CoCreateInstance, STATFLAG_NONAME, STATSTG, STREAM_SEEK_SET,
};
use windows::Win32::UI::Shell::SHCreateMemStream;
use windows::core::{GUID, Interface, Result};

/// The small one fits in here, in pixels.
const SMALL: (u32, u32) = (220, 124);

/// One picture that was copied.
pub struct Shot {
    pub png: Vec<u8>,
    pub w: u32,
    pub h: u32,
    /// The small one: BGRA, premultiplied, and its size.
    pub small: Vec<u8>,
    pub sw: u32,
    pub sh: u32,
    id: u64,
}

impl PartialEq for Shot {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
    }
}

impl std::fmt::Debug for Shot {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Shot({}x{})", self.w, self.h)
    }
}

impl Shot {
    /// From a PNG file in memory.
    pub fn of_png(png: Vec<u8>) -> Result<Self> {
        let f = factory()?;
        let (w, h, small, sw, sh) = {
            let whole = decode(&f, &png)?;
            let (w, h) = size(&whole)?;
            let (sw, sh) = fit((w, h), SMALL);
            let small = scaled(&f, &whole, sw, sh, &GUID_WICPixelFormat32bppPBGRA)?;
            (w, h, small, sw, sh)
        };
        let id = png.iter().fold(0xcbf2_9ce4_8422_2325u64, |h, b| {
            (h ^ *b as u64).wrapping_mul(0x100_0000_01b3)
        });
        Ok(Shot {
            png,
            w,
            h,
            small,
            sw,
            sh,
            id,
        })
    }

    /// A made up one, for the pictures of the panel.
    pub fn made_up(w: u32, h: u32) -> Option<std::sync::Arc<Self>> {
        let mut dib = Vec::new();
        for v in [40, w, h, 1 | 32 << 16, 0, w * h * 4, 0, 0, 0, 0] {
            dib.extend_from_slice(&v.to_le_bytes());
        }
        for i in 0..w * h {
            let (x, y) = (i % w, i / w);
            dib.extend_from_slice(&[(x * 255 / w) as u8, (y * 255 / h) as u8, 140, 255]);
        }
        Self::of_dib(&dib).ok().map(std::sync::Arc::new)
    }

    /// From what the clipboard gives (`CF_DIB`).
    pub fn of_dib(dib: &[u8]) -> Result<Self> {
        let f = factory()?;
        let file = bmp(dib).ok_or_else(windows::core::Error::empty)?;
        Self::of_png(encode(&f, &decode(&f, &file)?)?)
    }

    /// The whole picture as BGRA, no larger than `most` on any side.
    pub fn pixels(&self, most: u32) -> Result<(u32, u32, Vec<u8>)> {
        let f = factory()?;
        let whole = decode(&f, &self.png)?;
        let (w, h) = if self.w.max(self.h) > most {
            fit((self.w, self.h), (most, most))
        } else {
            (self.w, self.h)
        };
        let px = scaled(&f, &whole, w, h, &GUID_WICPixelFormat32bppBGRA)?;
        Ok((w, h, px))
    }

    /// As the clipboard wants it (`CF_DIB`): 24 bits, from the bottom up, which every program
    /// understands.
    pub fn dib(&self) -> Result<Vec<u8>> {
        let f = factory()?;
        let whole = decode(&f, &self.png)?;
        let line = (self.w as usize * 3).next_multiple_of(4);
        let mut top = vec![0u8; line * self.h as usize];
        let flat = converted(&f, &whole, &GUID_WICPixelFormat24bppBGR)?;
        unsafe { flat.CopyPixels(std::ptr::null(), line as u32, &mut top)? };
        let header = BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: self.w as i32,
            biHeight: self.h as i32,
            biPlanes: 1,
            biBitCount: 24,
            biSizeImage: top.len() as u32,
            ..Default::default()
        };
        let mut out = Vec::with_capacity(size_of_val(&header) + top.len());
        out.extend_from_slice(unsafe {
            std::slice::from_raw_parts((&raw const header).cast::<u8>(), size_of_val(&header))
        });
        for l in top.chunks(line).rev() {
            out.extend_from_slice(l);
        }
        Ok(out)
    }
}

/// The largest size with the same shape that fits, and never larger than it is.
fn fit((w, h): (u32, u32), (mw, mh): (u32, u32)) -> (u32, u32) {
    let by = (mw as f64 / w.max(1) as f64)
        .min(mh as f64 / h.max(1) as f64)
        .min(1.0);
    let side = |v: u32| ((v as f64 * by).round() as u32).max(1);
    (side(w), side(h))
}

/// A BMP file: the same as the clipboard gives, with the 14 bytes that come before it in a file.
fn bmp(dib: &[u8]) -> Option<Vec<u8>> {
    let word = |at: usize| {
        dib.get(at..at + 4)
            .map(|b| u32::from_le_bytes(b.try_into().unwrap()))
    };
    let header = word(0)?;
    let bits = word(12)? >> 16;
    let (kind, used) = (word(16)?, word(32)?);
    let colours = match bits {
        1..=8 if used == 0 => 1 << bits,
        1..=8 => used.min(256),
        _ => 0,
    };
    // Only the oldest header has the masks after it; the newer ones have them inside.
    let masks = if header == 40 && kind == BI_BITFIELDS.0 {
        12
    } else {
        0
    };
    let start = 14u32
        .checked_add(header)?
        .checked_add(masks + colours * 4)?;
    let mut out = Vec::with_capacity(dib.len() + 14);
    out.extend_from_slice(b"BM");
    out.extend_from_slice(&(dib.len() as u32 + 14).to_le_bytes());
    out.extend_from_slice(&[0; 4]);
    out.extend_from_slice(&start.to_le_bytes());
    out.extend_from_slice(dib);
    Some(out)
}

fn factory() -> Result<IWICImagingFactory> {
    unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER) }
}

/// The picture reads from `file` for as long as it lives: the caller keeps it.
fn decode(f: &IWICImagingFactory, file: &[u8]) -> Result<IWICBitmapSource> {
    unsafe {
        let stream = f.CreateStream()?;
        stream.InitializeFromMemory(file)?;
        f.CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnDemand)?
            .GetFrame(0)?
            .cast()
    }
}

fn size(from: &IWICBitmapSource) -> Result<(u32, u32)> {
    let (mut w, mut h) = (0, 0);
    unsafe { from.GetSize(&mut w, &mut h)? };
    Ok((w, h))
}

fn converted(
    f: &IWICImagingFactory,
    from: &IWICBitmapSource,
    format: &GUID,
) -> Result<IWICBitmapSource> {
    unsafe {
        let out = f.CreateFormatConverter()?;
        out.Initialize(
            from,
            format,
            WICBitmapDitherTypeNone,
            None,
            0.0,
            WICBitmapPaletteTypeCustom,
        )?;
        out.cast()
    }
}

fn scaled(
    f: &IWICImagingFactory,
    from: &IWICBitmapSource,
    w: u32,
    h: u32,
    format: &GUID,
) -> Result<Vec<u8>> {
    unsafe {
        let s = f.CreateBitmapScaler()?;
        s.Initialize(from, w, h, WICBitmapInterpolationModeFant)?;
        let mut px = vec![0u8; w as usize * h as usize * 4];
        converted(f, &s.cast()?, format)?.CopyPixels(std::ptr::null(), w * 4, &mut px)?;
        Ok(px)
    }
}

fn encode(f: &IWICImagingFactory, from: &IWICBitmapSource) -> Result<Vec<u8>> {
    unsafe {
        let stream = SHCreateMemStream(None).ok_or_else(windows::core::Error::empty)?;
        let encoder = f.CreateEncoder(&GUID_ContainerFormatPng, std::ptr::null())?;
        encoder.Initialize(&stream, WICBitmapEncoderNoCache)?;
        let mut frame = None;
        encoder.CreateNewFrame(&mut frame, std::ptr::null_mut())?;
        let frame = frame.ok_or_else(windows::core::Error::empty)?;
        frame.Initialize(None)?;
        frame.WriteSource(from, std::ptr::null())?;
        frame.Commit()?;
        encoder.Commit()?;
        let mut about = STATSTG::default();
        stream.Stat(&mut about, STATFLAG_NONAME)?;
        stream.Seek(0, STREAM_SEEK_SET, None)?;
        let mut out = vec![0u8; about.cbSize as usize];
        let mut got = 0;
        stream
            .Read(out.as_mut_ptr().cast(), out.len() as u32, Some(&mut got))
            .ok()?;
        out.truncate(got as usize);
        Ok(out)
    }
}

/// Opens a picture file, for the test of the reading (`painel --ler`).
pub fn open(file: &str) -> Result<Shot> {
    let f = factory()?;
    let png = unsafe {
        let d = f.CreateDecoderFromFilename(
            kraken_core::win::WideStr::new(file).pcwstr(),
            None,
            GENERIC_READ,
            WICDecodeMetadataCacheOnDemand,
        )?;
        encode(&f, &d.GetFrame(0)?.cast()?)?
    };
    Shot::of_png(png)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};

    /// What the clipboard would give for a picture of 3 x 2, 32 bits, from the bottom up.
    pub fn dib(colour: [u8; 4]) -> Vec<u8> {
        let mut d = Vec::new();
        for v in [40u32, 3, 2, 1 | 32 << 16, 0, 24, 0, 0, 0, 0] {
            d.extend_from_slice(&v.to_le_bytes());
        }
        for i in 0..6 {
            // The line of the top is written last.
            d.extend_from_slice(if i >= 3 { &colour } else { &[0, 0, 0, 255] });
        }
        d
    }

    #[test]
    fn a_copied_picture_comes_back_the_same() {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        }
        let s = Shot::of_dib(&dib([10, 20, 200, 255])).unwrap();
        assert_eq!((s.w, s.h, s.sw, s.sh), (3, 2, 3, 2));
        let (_, _, px) = s.pixels(1000).unwrap();
        assert_eq!(px[..3], [10, 20, 200]);
        assert_eq!(px[12..15], [0, 0, 0]);
        // Out and in again: the same picture.
        let again = Shot::of_dib(&s.dib().unwrap()).unwrap();
        assert_eq!(again.pixels(1000).unwrap().2, px);
        assert!(s == Shot::of_dib(&dib([10, 20, 200, 255])).unwrap());
        assert!(s != Shot::of_dib(&dib([10, 20, 201, 255])).unwrap());
    }

    #[test]
    fn broken_pictures_are_refused() {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        }
        assert!(Shot::of_dib(&[]).is_err());
        assert!(Shot::of_dib(&[0xff; 60]).is_err());
        assert!(Shot::of_png(vec![1, 2, 3]).is_err());
    }

    #[test]
    fn the_small_one_keeps_the_shape_and_never_grows() {
        assert_eq!(fit((2560, 1440), (220, 124)), (220, 124));
        assert_eq!(fit((100, 2000), (220, 124)), (6, 124));
        assert_eq!(fit((30, 20), (220, 124)), (30, 20));
        assert_eq!(fit((5000, 1), (220, 124)), (220, 1));
    }
}
