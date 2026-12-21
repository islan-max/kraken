//! The icon of an app, as Windows draws it in the Start menu.

use kraken_core::win::WideStr;
use kraken_dock::icons::{Image, resize};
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

/// The icon as the Launchpad shows it: always the same rounded square, with the same corners
/// and a plate of a colour that goes with the icon. `img` has straight (not premultiplied) pixels.
///
/// This is not the plate of the taskbar: there the icons are small, here they are big, and what
/// is poor in a small icon (a frame that Windows draws inside the tile, a muddy plate colour)
/// shows.
pub fn finish(img: Image) -> Image {
    if img.w < 16 {
        return img;
    }
    if is_tile(&img) {
        tile(img)
    } else if let Some(square) = solid_square(&img) {
        tile(square)
    } else {
        plated(&img)
    }
}

/// Icons of the Store come with an empty margin around a square that is solid: the margin goes,
/// and the square is treated as a tile. `None` if what is inside is not a solid square.
fn solid_square(img: &Image) -> Option<Image> {
    let s = img.w;
    let (mut x0, mut y0, mut x1, mut y1) = (s, s, 0, 0);
    for y in 0..s {
        for x in 0..s {
            if img.px[(y * s + x) * 4 + 3] > 200 {
                (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x), y1.max(y));
            }
        }
    }
    if x1 < x0 {
        return None;
    }
    let (w, h) = (x1 - x0 + 1, y1 - y0 + 1);
    let side = w.min(h);
    if side < s * 2 / 5 || w.abs_diff(h) * 12 > side {
        return None;
    }
    let solid = (y0..y0 + side)
        .flat_map(|y| (x0..x0 + side).map(move |x| (x, y)))
        .filter(|&(x, y)| img.px[(y * s + x) * 4 + 3] > 200)
        .count();
    if solid * 100 < side * side * 95 {
        return None;
    }
    let mut px = Vec::with_capacity(side * side * 4);
    for y in y0..y0 + side {
        px.extend_from_slice(&img.px[(y * s + x0) * 4..(y * s + x0 + side) * 4]);
    }
    let cut = Image {
        w: side,
        h: side,
        px,
    };
    Some(resize(&cut, s))
}

/// How solid a pixel of the rounded square of side `s` is (corners of 22.5%, smooth over one
/// pixel).
fn corner(s: usize, x: usize, y: usize) -> u8 {
    let (s, fx, fy) = (s as f32, x as f32 + 0.5, y as f32 + 0.5);
    let radius = s * 0.225;
    let dx = (radius - fx).max(fx - (s - radius)).max(0.0);
    let dy = (radius - fy).max(fy - (s - radius)).max(0.0);
    let d = (dx * dx + dy * dy).sqrt() - radius;
    ((0.5 - d).clamp(0.0, 1.0) * 255.0).round() as u8
}

/// The icon already fills a square: the edges and the corners are solid.
fn is_tile(img: &Image) -> bool {
    let s = img.w as f32;
    let alpha = |fx: f32, fy: f32| {
        let (x, y) = ((fx * s) as usize, (fy * s) as usize);
        img.px[(y.min(img.h - 1) * img.w + x.min(img.w - 1)) * 4 + 3]
    };
    [
        (0.04, 0.5),
        (0.96, 0.5),
        (0.5, 0.04),
        (0.5, 0.96),
        (0.1, 0.1),
        (0.9, 0.1),
        (0.1, 0.9),
        (0.9, 0.9),
    ]
    .iter()
    .all(|&(x, y)| alpha(x, y) > 200)
}

/// A square icon: cut the edge (where Windows leaves a line of another colour, and some apps a
/// frame of their own) and give it the corners.
fn tile(img: Image) -> Image {
    let s = img.w;
    let cut = frame_margin(&img).max(s / 40 + 1);
    let mut out = resize(&crop(&img, cut), s);
    for (i, p) in out.px.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        let mask = corner(s, i % s, i / s);
        // The shape is the rounded square alone: the old edge must not show through.
        p[3] = if p[3] > 200 { mask } else { p[3].min(mask) };
    }
    out
}

fn crop(img: &Image, by: usize) -> Image {
    let side = img.w - 2 * by;
    let mut px = Vec::with_capacity(side * side * 4);
    for y in by..by + side {
        px.extend_from_slice(&img.px[(y * img.w + by) * 4..(y * img.w + by + side) * 4]);
    }
    Image {
        w: side,
        h: side,
        px,
    }
}

/// Some tiles of the Store have a thin line inside, a little away from the edge, drawn by the
/// app. Where it is (pixels from the edge, plus a little), or 0 if there is none: a line is
/// seen on all four sides, in the middle of each, as a colour that is not the one on either side.
fn frame_margin(img: &Image) -> usize {
    let s = img.w;
    let px = |x: usize, y: usize| {
        let p = &img.px[(y * s + x) * 4..];
        [p[0] as i32, p[1] as i32, p[2] as i32]
    };
    let apart =
        |a: [i32; 3], b: [i32; 3]| (a[0] - b[0]).abs() + (a[1] - b[1]).abs() + (a[2] - b[2]).abs();
    let step = (s / 24).max(1);
    for k in (s / 32).max(3)..=s * 9 / 50 {
        let (mut hits, mut all) = (0, 0);
        for t in (s * 3 / 10..=s * 7 / 10).step_by(step) {
            // On each side: the line, the pixel outside it and the one inside.
            let sides = [
                ((k, t), (k - 2, t), (k + 2, t)),
                ((s - 1 - k, t), (s + 1 - k, t), (s - 3 - k, t)),
                ((t, k), (t, k - 2), (t, k + 2)),
                ((t, s - 1 - k), (t, s + 1 - k), (t, s - 3 - k)),
            ];
            for (line, out, inn) in sides {
                let (l, o, i) = (px(line.0, line.1), px(out.0, out.1), px(inn.0, inn.1));
                all += 1;
                let (d1, d2) = (apart(l, o), apart(l, i));
                if d1 > 14 && d2 > 14 && apart(o, i) * 2 < d1.min(d2) {
                    hits += 1;
                }
            }
        }
        if hits * 100 >= all * 85 {
            return k + 3;
        }
    }
    0
}

/// An icon that does not fill a square goes on a rounded plate, smaller, in the middle. The
/// colour of the plate comes from what is colourful in the icon and is brought to the same
/// darkness for every icon, so the grid has one look.
fn plated(img: &Image) -> Image {
    let s = img.w;
    let (mut acc, mut total) = ([0f32; 3], 0f32);
    for p in img.px.as_chunks::<4>().0 {
        let a = p[3] as f32 / 255.0;
        if a < 0.1 {
            continue;
        }
        let c = [p[0] as f32, p[1] as f32, p[2] as f32];
        let (hi, lo) = (c[0].max(c[1]).max(c[2]), c[0].min(c[1]).min(c[2]));
        let sat = (hi - lo) / hi.max(1.0);
        let weight = a * (0.04 + sat * sat);
        for k in 0..3 {
            acc[k] += c[k] * weight;
        }
        total += weight;
    }
    let mut base = if total > 0.0 {
        [acc[0] / total, acc[1] / total, acc[2] / total]
    } else {
        [70.0; 3]
    };
    // Pixels are blue, green, red.
    let luma = 0.114 * base[0] + 0.587 * base[1] + 0.299 * base[2];
    let scale = luma.clamp(48.0, 96.0) / luma.max(1.0);
    for c in &mut base {
        *c = (*c * scale).min(255.0);
    }
    let mut out = vec![0u8; s * s * 4];
    for y in 0..s {
        // A little lighter on top, like the plates of the other systems.
        let shade = 1.12 - 0.24 * y as f32 / s as f32;
        for x in 0..s {
            let o = (y * s + x) * 4;
            for k in 0..3 {
                out[o + k] = (base[k] * shade).min(255.0) as u8;
            }
            out[o + 3] = corner(s, x, y);
        }
    }
    let inner = resize(img, (s as f32 * 0.78).round() as usize);
    let off = (s - inner.w) / 2;
    for y in 0..inner.h {
        for x in 0..inner.w {
            let src = &inner.px[(y * inner.w + x) * 4..][..4];
            let a = src[3] as u32;
            if a == 0 {
                continue;
            }
            let o = ((y + off) * s + x + off) * 4;
            for k in 0..3 {
                out[o + k] = ((src[k] as u32 * a + out[o + k] as u32 * (255 - a)) / 255) as u8;
            }
        }
    }
    Image {
        w: s,
        h: s,
        px: out,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flat(s: usize, color: [u8; 4]) -> Image {
        Image {
            w: s,
            h: s,
            px: color.iter().copied().cycle().take(s * s * 4).collect(),
        }
    }

    fn alpha(img: &Image, x: usize, y: usize) -> u8 {
        img.px[(y * img.w + x) * 4 + 3]
    }

    #[test]
    fn a_square_gets_smooth_corners() {
        let out = finish(flat(96, [200, 90, 30, 255]));
        assert_eq!(alpha(&out, 0, 0), 0);
        assert_eq!(alpha(&out, 95, 95), 0);
        assert_eq!(alpha(&out, 48, 48), 255);
        assert_eq!(alpha(&out, 48, 0), 255);
        // Along the curve there are steps, not a cut.
        let steps = (0..24)
            .filter(|&i| (1..255).contains(&alpha(&out, i, i)))
            .count();
        assert!(steps >= 1);
    }

    #[test]
    fn a_frame_inside_the_tile_is_found_and_cut() {
        let s = 120;
        let mut img = flat(s, [30, 30, 160, 255]);
        let k = 10;
        for i in k..s - k {
            for (x, y) in [(k, i), (s - 1 - k, i), (i, k), (i, s - 1 - k)] {
                img.px[(y * s + x) * 4..][..4].copy_from_slice(&[230, 230, 230, 255]);
            }
        }
        assert!(frame_margin(&img) > k);
        let out = finish(img);
        // Nothing of the frame is left near the middle of the edge.
        for i in 4..12 {
            let p = &out.px[(60 * out.w + i) * 4..][..3];
            assert!(p[0] < 100, "{p:?}");
        }
    }

    #[test]
    fn the_margin_around_a_solid_square_goes_away() {
        let s = 120;
        let mut img = Image {
            w: s,
            h: s,
            px: vec![0; s * s * 4],
        };
        for y in 20..100 {
            for x in 20..100 {
                img.px[(y * s + x) * 4..][..4].copy_from_slice(&[40, 40, 200, 255]);
            }
        }
        let out = finish(img);
        // The square fills the icon now: solid at the middle of the edge, corners rounded.
        assert_eq!(alpha(&out, 60, 1), 255);
        assert_eq!(alpha(&out, 1, 60), 255);
        assert_eq!(alpha(&out, 0, 0), 0);
    }

    #[test]
    fn a_plain_tile_has_no_frame() {
        assert_eq!(frame_margin(&flat(120, [30, 30, 160, 255])), 0);
    }

    #[test]
    fn a_loose_shape_goes_on_a_plate_of_its_own_darkness() {
        let s = 96;
        let mut img = Image {
            w: s,
            h: s,
            px: vec![0; s * s * 4],
        };
        for y in 30..66 {
            for x in 30..66 {
                img.px[(y * s + x) * 4..][..4].copy_from_slice(&[240, 240, 255, 255]);
            }
        }
        let out = finish(img);
        assert_eq!(alpha(&out, 0, 0), 0);
        assert_eq!(alpha(&out, 10, 48), 255);
        // The plate is dark even though the icon is white.
        assert!(out.px[(48 * s + 10) * 4] < 130);
    }
}
