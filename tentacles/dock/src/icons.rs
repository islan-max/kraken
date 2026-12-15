//! Loads the original app icon of an executable as a BGRA bitmap, cached per path and size.

use std::collections::HashMap;

use kraken_core::win::WideStr;
use windows::Win32::Foundation::GENERIC_READ;
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAP, BITMAPINFO, BITMAPINFOHEADER, DIB_RGB_COLORS, DeleteObject, GetDC, GetDIBits,
    GetObjectW, HGDIOBJ, ReleaseDC,
};
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_WICPixelFormat32bppBGRA, IWICImagingFactory,
    WICBitmapDitherTypeNone, WICBitmapPaletteTypeCustom, WICDecodeMetadataCacheOnDemand,
};
use windows::Win32::Storage::FileSystem::FILE_FLAGS_AND_ATTRIBUTES;
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::Win32::UI::Controls::{IImageList, ILD_TRANSPARENT};
use windows::Win32::UI::Shell::{
    SHFILEINFOW, SHGFI_SYSICONINDEX, SHGSI_SYSICONINDEX, SHGetFileInfoW, SHGetImageList,
    SHGetStockIconInfo, SHSTOCKICONINFO, SIID_RECYCLER, SIID_RECYCLERFULL,
};
use windows::Win32::UI::WindowsAndMessaging::{DestroyIcon, GetIconInfo, HICON, ICONINFO};

const SHIL_EXTRALARGE: i32 = 2; // 48 px
const SHIL_JUMBO: i32 = 4; // 256 px

/// Straight-alpha BGRA image.
#[derive(Clone)]
pub struct Image {
    pub w: usize,
    pub h: usize,
    pub px: Vec<u8>,
}

#[derive(Default)]
pub struct IconCache {
    map: HashMap<(String, usize), Image>,
}

impl IconCache {
    /// Icon of `exe` resized to `size` pixels.
    pub fn get(&mut self, exe: &str, size: usize) -> &Image {
        let key = (exe.to_ascii_lowercase(), size);
        self.map
            .entry(key)
            .or_insert_with(|| load(exe, size).unwrap_or_else(|| placeholder(size)))
    }
}

fn load(exe: &str, size: usize) -> Option<Image> {
    let index = sys_icon_index(exe)?;
    // Big list first; many old apps only ship small icons, which the jumbo list pads with
    // transparent space, so fall back to the 48 px list when the content is small.
    if size > 48
        && let Some(img) = from_list(SHIL_JUMBO, index)
    {
        let img = crop_to_content(img);
        if img.w >= size / 2 {
            return Some(resize(&img, size));
        }
    }
    let img = from_list(SHIL_EXTRALARGE, index)?;
    Some(resize(&img, size))
}

fn sys_icon_index(exe: &str) -> Option<i32> {
    let path = WideStr::new(exe);
    let mut info = SHFILEINFOW::default();
    let ok = unsafe {
        SHGetFileInfoW(
            path.pcwstr(),
            FILE_FLAGS_AND_ATTRIBUTES(0),
            Some(&mut info),
            std::mem::size_of::<SHFILEINFOW>() as u32,
            SHGFI_SYSICONINDEX,
        )
    };
    (ok != 0).then_some(info.iIcon)
}

fn from_list(list: i32, index: i32) -> Option<Image> {
    unsafe {
        let images: IImageList = SHGetImageList(list).ok()?;
        let icon: HICON = images.GetIcon(index, ILD_TRANSPARENT.0).ok()?;
        let img = icon_pixels(icon);
        let _ = DestroyIcon(icon);
        img
    }
}

/// Reads the colour bitmap of an icon. Icons without an alpha channel get it from the mask.
fn icon_pixels(icon: HICON) -> Option<Image> {
    unsafe {
        let mut ii = ICONINFO::default();
        GetIconInfo(icon, &mut ii).ok()?;
        let color = bitmap_bgra(ii.hbmColor);
        let mask = bitmap_bgra(ii.hbmMask);
        let _ = DeleteObject(HGDIOBJ(ii.hbmColor.0));
        let _ = DeleteObject(HGDIOBJ(ii.hbmMask.0));
        let mut img = color?;
        if img.px.chunks(4).all(|p| p[3] == 0)
            && let Some(m) = mask
        {
            for (i, p) in img.px.chunks_mut(4).enumerate() {
                let mi = i * 4;
                p[3] = if mi < m.px.len() && m.px[mi] == 0 {
                    255
                } else {
                    0
                };
            }
        }
        Some(img)
    }
}

unsafe fn bitmap_bgra(hbm: windows::Win32::Graphics::Gdi::HBITMAP) -> Option<Image> {
    if hbm.is_invalid() {
        return None;
    }
    unsafe {
        let mut bm = BITMAP::default();
        if GetObjectW(
            HGDIOBJ(hbm.0),
            std::mem::size_of::<BITMAP>() as i32,
            Some(&mut bm as *mut _ as *mut _),
        ) == 0
        {
            return None;
        }
        let (w, h) = (bm.bmWidth as usize, bm.bmHeight.unsigned_abs() as usize);
        let mut bi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w as i32,
                biHeight: -(h as i32),
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut px = vec![0u8; w * h * 4];
        let dc = GetDC(None);
        let lines = GetDIBits(
            dc,
            hbm,
            0,
            h as u32,
            Some(px.as_mut_ptr() as *mut _),
            &mut bi,
            DIB_RGB_COLORS,
        );
        ReleaseDC(None, dc);
        (lines > 0).then_some(Image { w, h, px })
    }
}

/// Trims fully transparent borders, keeping the image square.
fn crop_to_content(img: Image) -> Image {
    let (mut x0, mut y0, mut x1, mut y1) = (img.w, img.h, 0, 0);
    for y in 0..img.h {
        for x in 0..img.w {
            if img.px[(y * img.w + x) * 4 + 3] > 8 {
                x0 = x0.min(x);
                y0 = y0.min(y);
                x1 = x1.max(x);
                y1 = y1.max(y);
            }
        }
    }
    if x1 < x0 {
        return img;
    }
    let side = (x1 - x0 + 1).max(y1 - y0 + 1);
    let cx = (x0 + x1) / 2;
    let cy = (y0 + y1) / 2;
    let sx = cx.saturating_sub(side / 2).min(img.w - side.min(img.w));
    let sy = cy.saturating_sub(side / 2).min(img.h - side.min(img.h));
    let side = side.min(img.w).min(img.h);
    let mut px = vec![0u8; side * side * 4];
    for y in 0..side {
        let src = ((sy + y) * img.w + sx) * 4;
        px[y * side * 4..(y + 1) * side * 4].copy_from_slice(&img.px[src..src + side * 4]);
    }
    Image {
        w: side,
        h: side,
        px,
    }
}

/// Area-average resize (premultiplied while averaging, so edges stay clean).
pub fn resize(img: &Image, size: usize) -> Image {
    let mut out = vec![0u8; size * size * 4];
    let sx = img.w as f32 / size as f32;
    let sy = img.h as f32 / size as f32;
    for oy in 0..size {
        for ox in 0..size {
            let (fx0, fy0) = (ox as f32 * sx, oy as f32 * sy);
            let (fx1, fy1) = (fx0 + sx, fy0 + sy);
            let mut acc = [0f32; 4];
            let mut wsum = 0f32;
            let mut y = fy0.floor() as usize;
            while (y as f32) < fy1 && y < img.h {
                let wy = (fy1.min(y as f32 + 1.0) - fy0.max(y as f32)).max(0.0);
                let mut x = fx0.floor() as usize;
                while (x as f32) < fx1 && x < img.w {
                    let wx = (fx1.min(x as f32 + 1.0) - fx0.max(x as f32)).max(0.0);
                    let w = wx * wy;
                    let p = &img.px[(y * img.w + x) * 4..][..4];
                    let a = p[3] as f32 / 255.0;
                    acc[0] += p[0] as f32 * a * w;
                    acc[1] += p[1] as f32 * a * w;
                    acc[2] += p[2] as f32 * a * w;
                    acc[3] += a * w;
                    wsum += w;
                    x += 1;
                }
                y += 1;
            }
            let o = &mut out[(oy * size + ox) * 4..][..4];
            if acc[3] > 0.0 {
                o[0] = (acc[0] / acc[3]).round().min(255.0) as u8;
                o[1] = (acc[1] / acc[3]).round().min(255.0) as u8;
                o[2] = (acc[2] / acc[3]).round().min(255.0) as u8;
                o[3] = (acc[3] / wsum * 255.0).round().min(255.0) as u8;
            }
        }
    }
    Image {
        w: size,
        h: size,
        px: out,
    }
}

/// Grey rounded square for apps whose icon could not be read.
fn placeholder(size: usize) -> Image {
    let mut px = vec![0u8; size * size * 4];
    for p in px.chunks_mut(4) {
        p.copy_from_slice(&[128, 128, 128, 255]);
    }
    Image {
        w: size,
        h: size,
        px,
    }
}

/// MyDockFinder's "icon mask": an icon that does not fill a square on its own (a circle, a
/// loose shape) is put on a rounded square plate made from its own colours, blurred and
/// darkened, so every icon in the dock has the same size and shape. Icons that are already
/// tiles are left as they are.
pub fn with_plate(img: &Image) -> Image {
    if is_tile(img) {
        return img.clone();
    }
    let s = img.w;
    // Plate: the icon over its own average colour, blurred hard, then darkened.
    let mut acc = [0u64; 4];
    for p in img.px.as_chunks::<4>().0 {
        let a = p[3] as u64;
        for c in 0..3 {
            acc[c] += p[c] as u64 * a;
        }
        acc[3] += a;
    }
    let avg: [u8; 3] = std::array::from_fn(|c| (acc[c] / acc[3].max(1)) as u8);
    let mut plate: Vec<u8> = img
        .px
        .as_chunks::<4>()
        .0
        .iter()
        .flat_map(|p| {
            let a = p[3] as u32;
            let mut o = [0u8; 4];
            for c in 0..3 {
                o[c] = ((p[c] as u32 * a + avg[c] as u32 * (255 - a)) / 255) as u8;
            }
            o[3] = 255;
            o
        })
        .collect();
    let r = (s / 3).max(1);
    let mut tmp = plate.clone();
    for _ in 0..2 {
        blur_line(&plate, &mut tmp, s, r, 4, s * 4);
        blur_line(&tmp, &mut plate, s, r, s * 4, 4);
    }
    // Rounded square mask, corners of 22.5% like the macOS icon shape.
    let radius = s as f32 * 0.225;
    for y in 0..s {
        for x in 0..s {
            let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
            let dx = (radius - fx).max(fx - (s as f32 - radius)).max(0.0);
            let dy = (radius - fy).max(fy - (s as f32 - radius)).max(0.0);
            let d = (dx * dx + dy * dy).sqrt() - radius;
            let cover = (0.5 - d).clamp(0.0, 1.0);
            let o = (y * s + x) * 4;
            for c in 0..3 {
                plate[o + c] = (plate[o + c] as f32 * 0.5) as u8;
            }
            plate[o + 3] = (cover * 255.0) as u8;
        }
    }
    // The icon itself, smaller, in the middle.
    let inner = resize(img, (s as f32 * 0.82).round() as usize);
    let off = (s - inner.w) / 2;
    for y in 0..inner.h {
        for x in 0..inner.w {
            let src = &inner.px[(y * inner.w + x) * 4..][..4];
            let a = src[3] as u32;
            if a == 0 {
                continue;
            }
            let o = ((y + off) * s + x + off) * 4;
            for c in 0..3 {
                plate[o + c] = ((src[c] as u32 * a + plate[o + c] as u32 * (255 - a)) / 255) as u8;
            }
            plate[o + 3] = (a + plate[o + 3] as u32 * (255 - a) / 255) as u8;
        }
    }
    Image {
        w: s,
        h: s,
        px: plate,
    }
}

/// The icon already fills a square: its edges and corners are solid.
fn is_tile(img: &Image) -> bool {
    let s = img.w as f32;
    let alpha = |fx: f32, fy: f32| {
        let (x, y) = ((fx * s) as usize, (fy * s) as usize);
        img.px[(y.min(img.h - 1) * img.w + x.min(img.w - 1)) * 4 + 3]
    };
    let points = [
        (0.04, 0.5),
        (0.96, 0.5),
        (0.5, 0.04),
        (0.5, 0.96),
        (0.1, 0.1),
        (0.9, 0.1),
        (0.1, 0.9),
        (0.9, 0.9),
    ];
    points.iter().all(|&(x, y)| alpha(x, y) > 200)
}

/// Box blur along lines (see backdrop.rs), colour only.
fn blur_line(src: &[u8], dst: &mut [u8], len: usize, r: usize, step: usize, stride: usize) {
    let n = (2 * r + 1) as u32;
    let last = len - 1;
    for l in 0..len {
        let base = l * stride;
        let at = |i: usize, c: usize| src[base + i.min(last) * step + c] as u32;
        let mut acc = [0u32; 3];
        for (c, a) in acc.iter_mut().enumerate() {
            *a = at(0, c) * (r as u32 + 1) + (1..=r).map(|i| at(i, c)).sum::<u32>();
        }
        for i in 0..len {
            let o = base + i * step;
            for c in 0..3 {
                dst[o + c] = (acc[c] / n) as u8;
                acc[c] += at(i + r + 1, c);
                acc[c] -= at(i.saturating_sub(r), c);
            }
            dst[o + 3] = 255;
        }
    }
}

/// The trash as MyDockFinder draws it. Its pictures are copied from the user's own install the
/// first time, so they stay here without it; with neither, the Windows icon is used.
pub fn trash(full: bool, size: usize) -> Image {
    let name = if full {
        "Trash_Full_dark.png"
    } else {
        "Trash_Empty_dark.png"
    };
    let ours = kraken_core::log::data_dir().join(name);
    if !ours.exists() {
        let theirs = std::path::Path::new(MDF_ICONS).join(name);
        let _ = std::fs::copy(theirs, &ours);
    }
    png(&ours)
        .map(|img| resize(&img, size))
        .or_else(|| {
            let mut info = SHSTOCKICONINFO {
                cbSize: std::mem::size_of::<SHSTOCKICONINFO>() as u32,
                ..Default::default()
            };
            let id = if full {
                SIID_RECYCLERFULL
            } else {
                SIID_RECYCLER
            };
            unsafe { SHGetStockIconInfo(id, SHGSI_SYSICONINDEX, &mut info) }.ok()?;
            Some(resize(&from_list(SHIL_JUMBO, info.iSysImageIndex)?, size))
        })
        .unwrap_or_else(|| placeholder(size))
}

const MDF_ICONS: &str =
    r"C:\Program Files (x86)\Steam\steamapps\common\MyDockFinder\themes\default\icons";

/// Reads a PNG file as BGRA.
fn png(path: &std::path::Path) -> Option<Image> {
    let path = WideStr::new(&path.to_string_lossy());
    unsafe {
        let wic: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok()?;
        let file = wic
            .CreateDecoderFromFilename(
                path.pcwstr(),
                None,
                GENERIC_READ,
                WICDecodeMetadataCacheOnDemand,
            )
            .ok()?;
        let frame = file.GetFrame(0).ok()?;
        let conv = wic.CreateFormatConverter().ok()?;
        conv.Initialize(
            &frame,
            &GUID_WICPixelFormat32bppBGRA,
            WICBitmapDitherTypeNone,
            None,
            0.0,
            WICBitmapPaletteTypeCustom,
        )
        .ok()?;
        let (mut w, mut h) = (0, 0);
        conv.GetSize(&mut w, &mut h).ok()?;
        let mut px = vec![0u8; (w * h * 4) as usize];
        conv.CopyPixels(std::ptr::null(), w * 4, &mut px).ok()?;
        Some(Image {
            w: w as usize,
            h: h as usize,
            px,
        })
    }
}
