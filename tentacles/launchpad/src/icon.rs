//! The icon of an app, as Windows draws it in the Start menu.

use kraken_core::win::WideStr;
use kraken_dock::gpu::premultiply;
use kraken_dock::icons::{Image, icon_pixels, resize};
use windows::Win32::Foundation::{GENERIC_READ, SIZE};
use windows::Win32::Graphics::Gdi::{DeleteObject, HGDIOBJ, HPALETTE};
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_WICPixelFormat32bppPBGRA, IWICImagingFactory,
    WICBitmapDitherTypeNone, WICBitmapInterpolationModeFant, WICBitmapPaletteTypeCustom,
    WICBitmapUsePremultipliedAlpha, WICDecodeMetadataCacheOnDemand,
};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::Win32::UI::Shell::{
    IShellItemImageFactory, SHCreateItemFromParsingName, SIIGBF_BIGGERSIZEOK, SIIGBF_ICONONLY,
};
use windows::Win32::UI::WindowsAndMessaging::{DestroyIcon, HICON, PrivateExtractIconsW};
use windows::core::Result;

/// `size` x `size` premultiplied BGRA pixels of the icon of the app `id`.
pub fn load(id: &str, size: u32) -> Result<Vec<u8>> {
    if let Some(chosen) = crate::custom::icon_of(id)
        && let Some(px) = from_file(&chosen, size)
    {
        return Ok(px);
    }
    unsafe {
        let path = WideStr::new(&crate::custom::parsing_name(id));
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

/// The picture the user chose: premultiplied, like what `load` gives.
fn from_file(path: &std::path::Path, size: u32) -> Option<Vec<u8>> {
    let text = path.to_str()?;
    let lower = text.to_lowercase();
    if lower.ends_with(".ico") || lower.ends_with(".exe") {
        let mut img = sized(&square(&extract(text)?), size as usize);
        premultiply(&mut img);
        return Some(img.px);
    }
    unsafe {
        let f: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok()?;
        let frame = f
            .CreateDecoderFromFilename(
                WideStr::new(text).pcwstr(),
                None,
                GENERIC_READ,
                WICDecodeMetadataCacheOnDemand,
            )
            .ok()?
            .GetFrame(0)
            .ok()?;
        let (mut w, mut h) = (0, 0);
        frame.GetSize(&mut w, &mut h).ok()?;
        let m = w.max(h).max(1);
        // Kept in its shape, in the middle of the square.
        let (to_w, to_h) = ((w * size / m).max(1), (h * size / m).max(1));
        let scaled = f.CreateBitmapScaler().ok()?;
        scaled
            .Initialize(&frame, to_w, to_h, WICBitmapInterpolationModeFant)
            .ok()?;
        let out = f.CreateFormatConverter().ok()?;
        out.Initialize(
            &scaled,
            &GUID_WICPixelFormat32bppPBGRA,
            WICBitmapDitherTypeNone,
            None,
            0.0,
            WICBitmapPaletteTypeCustom,
        )
        .ok()?;
        let mut inner = vec![0u8; (to_w * to_h * 4) as usize];
        out.CopyPixels(std::ptr::null(), to_w * 4, &mut inner)
            .ok()?;
        let mut px = vec![0u8; (size * size * 4) as usize];
        let (left, top) = ((size - to_w) / 2, (size - to_h) / 2);
        let len = (to_w * 4) as usize;
        for y in 0..to_h {
            let at = (((y + top) * size + left) * 4) as usize;
            let from = (y * to_w * 4) as usize;
            px[at..at + len].copy_from_slice(&inner[from..from + len]);
        }
        Some(px)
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

/// Some shortcuts give the Start menu only a 48 px icon, in the middle of an empty picture, while
/// the program holds a much bigger one (Cloudflare: 192 px). Then the icon is taken from the
/// program, if it is the same drawing: a shortcut of a launcher points at the launcher, whose
/// icon is another one. `img` has straight pixels, and so has what comes back.
pub fn sharper(img: Image, id: &str) -> Image {
    let s = img.w;
    let small = opaque_box(&img).filter(|&(_, _, w, h)| w.max(h) * 2 < s);
    let Some((x0, y0, w, h)) = small else {
        return img;
    };
    let Some(big) = crate::menu::source_of(id).and_then(|p| extract(&p)) else {
        return img;
    };
    let Some((bx, by, bw, bh)) = opaque_box(&big) else {
        return img;
    };
    let big = square(&cut(&big, bx, by, bw, bh));
    if bw.max(bh) <= w.max(h) || !alike(&square(&cut(&img, x0, y0, w, h)), &big) {
        return img;
    }
    // Back into a picture of the same size, clear of the edge (which the finishing wipes).
    let side = s - 2 * (s / 40 + 2);
    let inner = sized(&big, side);
    let mut out = Image {
        w: s,
        h: s,
        px: vec![0; s * s * 4],
    };
    let off = (s - side) / 2;
    for y in 0..side {
        let to = ((y + off) * s + off) * 4;
        out.px[to..to + side * 4].copy_from_slice(&inner.px[y * side * 4..(y + 1) * side * 4]);
    }
    out
}

/// The first icon of a program, as big as the file has it (up to 256 px).
fn extract(path: &str) -> Option<Image> {
    let mut name = [0u16; 260];
    let wide: Vec<u16> = path.encode_utf16().collect();
    if wide.len() >= name.len() {
        return None;
    }
    name[..wide.len()].copy_from_slice(&wide);
    let mut icons = [HICON::default()];
    unsafe {
        let n = PrivateExtractIconsW(&name, 0, 256, 256, Some(&mut icons), None, 0);
        if n == 0 || n == u32::MAX || icons[0].is_invalid() {
            return None;
        }
        let img = icon_pixels(icons[0]);
        let _ = DestroyIcon(icons[0]);
        img
    }
}

/// The picture in the middle of a square.
fn square(img: &Image) -> Image {
    let m = img.w.max(img.h);
    let mut out = Image {
        w: m,
        h: m,
        px: vec![0; m * m * 4],
    };
    for y in 0..img.h {
        let to = ((y + (m - img.h) / 2) * m + (m - img.w) / 2) * 4;
        out.px[to..to + img.w * 4].copy_from_slice(&img.px[y * img.w * 4..(y + 1) * img.w * 4]);
    }
    out
}

/// A square picture at another size.
fn sized(img: &Image, side: usize) -> Image {
    if side <= img.w {
        resize(img, side)
    } else {
        enlarge(img, side, side)
    }
}

/// Are two square pictures the same drawing? Compared small, colour times opacity.
fn alike(a: &Image, b: &Image) -> bool {
    let (a, b) = (sized(a, 24), sized(b, 24));
    let shown = |px: &[u8], k: usize| px[k] as u32 * if k == 3 { 255 } else { px[3] as u32 } / 255;
    let total: u32 =
        a.px.as_chunks::<4>()
            .0
            .iter()
            .zip(b.px.as_chunks::<4>().0)
            .map(|(p, q)| {
                (0..4)
                    .map(|k| shown(p, k).abs_diff(shown(q, k)))
                    .sum::<u32>()
            })
            .sum();
    total / (24 * 24 * 4) < 30
}

/// The icon as the Launchpad shows it: always the same rounded square, with the same corners
/// and a plate of a colour that goes with the icon. `img` has straight (not premultiplied) pixels.
///
/// This is not the plate of the taskbar: there the icons are small, here they are big, and what
/// is poor in a small icon (a frame that Windows draws inside the tile, a muddy plate colour)
/// shows.
pub fn finish(img: Image) -> Image {
    let s = img.w;
    if s < 16 {
        return img;
    }
    // The body is smaller than the picture: around it goes the shadow.
    let p = (s as f32 * 0.86).round() as usize;
    framed(&body_of(img, p), s)
}

/// The icon as a rounded square of side `p`.
fn body_of(mut img: Image, p: usize) -> Image {
    let s = img.w;
    // Windows leaves a faint frame at the very edge of some icons (the square outline that
    // showed around the plate): the edge goes.
    // Only the frame: an icon that really reaches the edge (the circle of Chrome) keeps its shape.
    let ring = s / 40 + 1;
    let at_edge = |i: usize| {
        let (x, y) = (i % s, i / s);
        x < ring || y < ring || x >= s - ring || y >= s - ring
    };
    let pixels = img.px.as_chunks_mut::<4>().0;
    if !pixels
        .iter()
        .enumerate()
        .any(|(i, p)| p[3] > SEEN && at_edge(i))
    {
        for (i, p) in pixels.iter_mut().enumerate() {
            if at_edge(i) {
                p[3] = 0;
            }
        }
    }
    if is_tile(&img) {
        return tile(img, p);
    }
    let Some((x0, y0, w, h)) = opaque_box(&img) else {
        return plated(&img, p);
    };
    let content = cut(&img, x0, y0, w, h);
    // Icons of the Store often come as a small square (48 px) in the middle of an empty canvas,
    // or with a wide margin: what is a solid square inside fills the whole tile.
    if is_solid_square(&content) {
        let inner = cut(&content, 1, 1, w - 2, h - 2);
        return tile(enlarge(&inner, p, p), p);
    }
    let m = w.max(h);
    let mut square = Image {
        w: m,
        h: m,
        px: vec![0; m * m * 4],
    };
    for y in 0..h {
        let to = ((y + (m - h) / 2) * m + (m - w) / 2) * 4;
        square.px[to..to + w * 4].copy_from_slice(&content.px[y * w * 4..(y + 1) * w * 4]);
    }
    plated(&square, p)
}

/// More solid than this is the icon; the faint frame of Windows is below 70.
const SEEN: u8 = 100;

/// Where the solid part of the icon is: left, top, width and height.
fn opaque_box(img: &Image) -> Option<(usize, usize, usize, usize)> {
    let s = img.w;
    let (mut x0, mut y0, mut x1, mut y1) = (s, s, 0, 0);
    for y in 0..s {
        for x in 0..s {
            if img.px[(y * s + x) * 4 + 3] > SEEN {
                (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x), y1.max(y));
            }
        }
    }
    (x1 >= x0 && y1 >= y0 && x1 - x0 >= 8 && y1 - y0 >= 8)
        .then(|| (x0, y0, x1 - x0 + 1, y1 - y0 + 1))
}

fn cut(img: &Image, x0: usize, y0: usize, w: usize, h: usize) -> Image {
    let mut px = Vec::with_capacity(w * h * 4);
    for y in y0..y0 + h {
        px.extend_from_slice(&img.px[(y * img.w + x0) * 4..(y * img.w + x0 + w) * 4]);
    }
    Image { w, h, px }
}

/// Nearly square and nearly all solid (the corners may be rounded).
fn is_solid_square(img: &Image) -> bool {
    let (w, h) = (img.w, img.h);
    let side = w.min(h);
    if side < 16 || w.abs_diff(h) * 12 > side {
        return false;
    }
    let solid = img
        .px
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|p| p[3] > 200)
        .count();
    solid * 100 >= w * h * 88
}

/// `img` at `w` x `h` (never smaller than it): smooth, not in big squares. The pixels are straight.
fn enlarge(img: &Image, w: usize, h: usize) -> Image {
    let mut px = vec![0u8; w * h * 4];
    let (sx, sy) = (img.w as f32 / w as f32, img.h as f32 / h as f32);
    for oy in 0..h {
        let fy = ((oy as f32 + 0.5) * sy - 0.5).clamp(0.0, (img.h - 1) as f32);
        let (y0, ty) = (fy.floor() as usize, fy.fract());
        let y1 = (y0 + 1).min(img.h - 1);
        for ox in 0..w {
            let fx = ((ox as f32 + 0.5) * sx - 0.5).clamp(0.0, (img.w - 1) as f32);
            let (x0, tx) = (fx.floor() as usize, fx.fract());
            let x1 = (x0 + 1).min(img.w - 1);
            let mut acc = [0f32; 4];
            for (y, wy) in [(y0, 1.0 - ty), (y1, ty)] {
                for (x, wx) in [(x0, 1.0 - tx), (x1, tx)] {
                    let p = &img.px[(y * img.w + x) * 4..][..4];
                    let a = p[3] as f32 / 255.0 * wx * wy;
                    for k in 0..3 {
                        acc[k] += p[k] as f32 * a;
                    }
                    acc[3] += a;
                }
            }
            if acc[3] > 0.0 {
                let o = &mut px[(oy * w + ox) * 4..][..4];
                for k in 0..3 {
                    o[k] = (acc[k] / acc[3]).round().min(255.0) as u8;
                }
                o[3] = (acc[3] * 255.0).round().min(255.0) as u8;
            }
        }
    }
    Image { w, h, px }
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
fn tile(img: Image, p: usize) -> Image {
    let s = img.w;
    let cut = frame_margin(&img).max(s / 40 + 1);
    let mut out = resize(&crop(&img, cut), p);
    let s = p;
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

/// `c` (blue, green, red) over what is in `d` (straight pixel), `a` sure.
fn over(d: &mut [u8], c: [f32; 3], a: f32) {
    let a = a.clamp(0.0, 1.0);
    let da = d[3] as f32 / 255.0;
    let out = a + da * (1.0 - a);
    if out <= 0.0 {
        return;
    }
    for k in 0..3 {
        d[k] = ((c[k] * a + d[k] as f32 * da * (1.0 - a)) / out)
            .round()
            .min(255.0) as u8;
    }
    d[3] = (out * 255.0).round().min(255.0) as u8;
}

/// Three passes of a box blur, enough to look like a soft shadow.
fn blur(a: &mut [f32], s: usize, r: usize) {
    if r == 0 {
        return;
    }
    let mut tmp = vec![0f32; a.len()];
    for _ in 0..3 {
        for y in 0..s {
            let row = &a[y * s..(y + 1) * s];
            let mut sum: f32 = row[..r.min(s)].iter().sum();
            for x in 0..s {
                if x + r < s {
                    sum += row[x + r];
                }
                if x > r {
                    sum -= row[x - r - 1];
                }
                tmp[y * s + x] = sum / (2 * r + 1) as f32;
            }
        }
        for x in 0..s {
            let mut sum: f32 = (0..r.min(s)).map(|y| tmp[y * s + x]).sum();
            for y in 0..s {
                if y + r < s {
                    sum += tmp[(y + r) * s + x];
                }
                if y > r {
                    sum -= tmp[(y - r - 1) * s + x];
                }
                a[y * s + x] = sum / (2 * r + 1) as f32;
            }
        }
    }
}

/// How much of the plate the icon takes: 10% free on each side (MyDockFinder leaves 9.7%).
const ON_PLATE: f32 = 0.80;

/// The colour of the light that the icon throws on its plate, on a small grid over the plate, and
/// how strong it is. The plate of MyDockFinder is the icon itself, blurred until only its colours
/// are left, over dark grey: the plate of Chrome is red at the top and green at the bottom, and
/// the one of a grey icon stays grey. Measured on 16 of its icons: the strength is 0.53 times the
/// part of the plate that the icon covers, and the blur (sigma) is about a quarter of the plate.
struct Glow {
    colours: Vec<[f32; 3]>,
    strength: f32,
}

impl Glow {
    const N: usize = 16;

    /// `img` is square and is drawn in the middle `ON_PLATE` of the plate.
    fn of(img: &Image) -> Self {
        const N: usize = Glow::N;
        // Colour times opacity, and opacity, in each cell.
        let mut cells = [[0f32; 4]; N * N];
        let margin = (1.0 - ON_PLATE) / 2.0;
        let cell = |v: usize| {
            let at = margin + (v as f32 + 0.5) / img.w as f32 * ON_PLATE;
            ((at * N as f32) as usize).min(N - 1)
        };
        for y in 0..img.h {
            let row = cell(y) * N;
            for x in 0..img.w {
                let px = &img.px[(y * img.w + x) * 4..][..4];
                let a = px[3] as f32 / 255.0;
                let c = &mut cells[row + cell(x)];
                for k in 0..3 {
                    c[k] += px[k] as f32 * a;
                }
                c[3] += a;
            }
        }
        let solid: f32 = cells.iter().map(|c| c[3]).sum();
        let covered = solid / (img.w * img.h) as f32 * ON_PLATE * ON_PLATE;
        let sigma = 0.27 * N as f32;
        let weight: [f32; N] =
            std::array::from_fn(|d| (-((d * d) as f32) / (2.0 * sigma * sigma)).exp());
        let mut colours = vec![[0f32; 3]; N * N];
        for (i, out) in colours.iter_mut().enumerate() {
            let mut sum = [0f32; 4];
            for (j, c) in cells.iter().enumerate() {
                let w = weight[(i / N).abs_diff(j / N)] * weight[(i % N).abs_diff(j % N)];
                for k in 0..4 {
                    sum[k] += c[k] * w;
                }
            }
            if sum[3] > 0.0 {
                *out = [sum[0] / sum[3], sum[1] / sum[3], sum[2] / sum[3]];
            }
        }
        Glow {
            colours,
            strength: (0.53 * covered).min(0.30),
        }
    }

    /// The colour at a point of the plate (0 to 1).
    fn at(&self, x: f32, y: f32) -> [f32; 3] {
        let spot = |v: f32| {
            let v = (v * Self::N as f32 - 0.5).clamp(0.0, Self::N as f32 - 1.001);
            (v as usize, v.fract())
        };
        let ((x, fx), (y, fy)) = (spot(x), spot(y));
        let c = |x: usize, y: usize| self.colours[y * Self::N + x];
        std::array::from_fn(|k| {
            let top = c(x, y)[k] * (1.0 - fx) + c(x + 1, y)[k] * fx;
            let low = c(x, y + 1)[k] * (1.0 - fx) + c(x + 1, y + 1)[k] * fx;
            top * (1.0 - fy) + low * fy
        })
    }
}

/// An icon that does not fill a square goes on a plate: a rounded square of dark grey, lighter at
/// the top, with the colours of the icon on it (see `Glow`) and a thin light edge inside. The icon
/// is on it with a soft shadow of its own. `p` is the side of the plate; `img` is square.
fn plated(img: &Image, p: usize) -> Image {
    let glow = Glow::of(img);
    let mut out = vec![0u8; p * p * 4];
    let edge = (p as f32 / 110.0).max(1.0).round() as usize;
    for y in 0..p {
        let t = y as f32 / p as f32;
        for x in 0..p {
            let m = corner(p, x, y) as f32 / 255.0;
            if m <= 0.0 {
                continue;
            }
            let px = &mut out[(y * p + x) * 4..][..4];
            // The grey of MyDockFinder, from top to bottom.
            over(px, [37.0 - 16.0 * t; 3], m);
            let c = glow.at((x as f32 + 0.5) / p as f32, (y as f32 + 0.5) / p as f32);
            // Only the colour changes where the plate already is.
            let a = px[3];
            over(px, c, glow.strength);
            px[3] = a;
            // The edge inside: where the shape is solid but a little in, it is not.
            let inner = if x >= edge && y >= edge && p > 2 * edge {
                corner(p - 2 * edge, x - edge, y - edge) as f32 / 255.0
            } else {
                0.0
            };
            let rim = (m - inner).max(0.0);
            over(px, [255.0; 3], rim * (0.10 - 0.06 * t));
        }
    }
    // The icon, big, in the middle, with its shadow.
    let side = (p as f32 * ON_PLATE).round() as usize;
    let inner = if side <= img.w {
        resize(img, side)
    } else {
        enlarge(img, side, side)
    };
    let off = (p - side) / 2;
    let mut shade = vec![0f32; p * p];
    let down = (p as f32 * 0.02).round() as usize;
    for y in 0..side {
        for x in 0..side {
            let (px, py) = (x + off, (y + off + down).min(p - 1));
            shade[py * p + px] = inner.px[(y * side + x) * 4 + 3] as f32 / 255.0;
        }
    }
    blur(&mut shade, p, (p as f32 * 0.022).round() as usize);
    for (i, s) in shade.iter().enumerate() {
        if *s > 0.0 {
            over(&mut out[i * 4..i * 4 + 4], [0.0; 3], 0.38 * s);
        }
    }
    for y in 0..side {
        for x in 0..side {
            let src = &inner.px[(y * side + x) * 4..][..4];
            if src[3] == 0 {
                continue;
            }
            let o = ((y + off) * p + x + off) * 4;
            over(
                &mut out[o..o + 4],
                [src[0] as f32, src[1] as f32, src[2] as f32],
                src[3] as f32 / 255.0,
            );
        }
    }
    Image {
        w: p,
        h: p,
        px: out,
    }
}

/// The body (side `p`) in the middle of a picture of side `s`, with the soft shadow around it
/// that lifts it off the screen.
fn framed(body: &Image, s: usize) -> Image {
    let p = body.w;
    let off = (s - p) / 2;
    let down = (s as f32 * 0.02).round() as usize;
    let mut shade = vec![0f32; s * s];
    for y in 0..p {
        for x in 0..p {
            let (px, py) = (x + off, (y + off + down).min(s - 1));
            shade[py * s + px] = body.px[(y * p + x) * 4 + 3] as f32 / 255.0;
        }
    }
    blur(&mut shade, s, (s as f32 * 0.03).round() as usize);
    let mut out = vec![0u8; s * s * 4];
    for (i, sh) in shade.iter().enumerate() {
        if *sh > 0.0 {
            over(&mut out[i * 4..i * 4 + 4], [0.0; 3], 0.45 * sh);
        }
    }
    for y in 0..p {
        for x in 0..p {
            let src = &body.px[(y * p + x) * 4..][..4];
            if src[3] == 0 {
                continue;
            }
            let o = ((y + off) * s + x + off) * 4;
            // Under the body itself the shadow does not show: the plate is glass.
            out[o + 3] = 0;
            over(
                &mut out[o..o + 4],
                [src[0] as f32, src[1] as f32, src[2] as f32],
                src[3] as f32 / 255.0,
            );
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
        // The body is the middle 86% of the picture (6 px of margin at 96); around it, a shadow.
        let out = finish(flat(96, [200, 90, 30, 255]));
        assert_eq!(alpha(&out, 0, 0), 0);
        assert!(alpha(&out, 6, 6) < 120, "the corner is round");
        assert_eq!(alpha(&out, 48, 48), 255);
        assert_eq!(alpha(&out, 48, 8), 255);
        // Along the curve there are steps, not a cut.
        let steps = (6..30)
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
        assert_eq!(alpha(&out, 60, 10), 255);
        assert_eq!(alpha(&out, 10, 60), 255);
        assert_eq!(alpha(&out, 0, 0), 0);
    }

    #[test]
    fn a_small_icon_with_a_faint_frame_fills_the_tile() {
        let s = 148;
        let mut img = Image {
            w: s,
            h: s,
            px: vec![0; s * s * 4],
        };
        // What Windows gives for a 48 px asset: a faint white frame at the edge and the icon small.
        for i in 0..s {
            for (x, y) in [(1, i), (s - 2, i), (i, 1), (i, s - 2)] {
                img.px[(y * s + x) * 4..][..4].copy_from_slice(&[255, 255, 255, 60]);
            }
        }
        for y in 50..98 {
            for x in 50..98 {
                img.px[(y * s + x) * 4..][..4].copy_from_slice(&[60, 60, 220, 255]);
            }
        }
        let out = finish(img);
        assert_eq!(alpha(&out, 74, 12), 255);
        assert_eq!(alpha(&out, 12, 74), 255);
        let p = &out.px[(74 * s + 14) * 4..][..3];
        assert!(p[0] < 120 && p[2] > 150, "{p:?}");
    }

    #[test]
    fn a_plain_tile_has_no_frame() {
        assert_eq!(frame_margin(&flat(120, [30, 30, 160, 255])), 0);
    }

    #[test]
    fn a_circle_that_reaches_the_edge_is_not_cut() {
        let s = 200;
        let r = s as f32 / 2.0;
        let mut img = Image {
            w: s,
            h: s,
            px: vec![0; s * s * 4],
        };
        for y in 0..s {
            for x in 0..s {
                if (x as f32 + 0.5 - r).hypot(y as f32 + 0.5 - r) <= r {
                    img.px[(y * s + x) * 4..][..4].copy_from_slice(&[40, 40, 220, 255]);
                }
            }
        }
        // On the plate the red is as wide as the circle only in the middle rows: cut at the edge,
        // a flat side would be many rows high.
        let p = 200;
        let out = body_of(img, p);
        let left = (p as f32 * (1.0 - ON_PLATE) / 2.0).round() as usize;
        let flat = (0..p)
            .filter(|y| out.px[(y * p + left + 1) * 4 + 2] > 180)
            .count();
        assert!(flat < 32, "{flat}");
    }

    #[test]
    fn the_plate_of_a_grey_icon_is_grey() {
        let s = 100;
        let mut img = Image {
            w: s,
            h: s,
            px: vec![0; s * s * 4],
        };
        // Grey, with a loud blue spot in the middle: the settings of Windows.
        for y in 20..80 {
            for x in 0..s {
                let blue = (40..60).contains(&x) && (40..60).contains(&y);
                let c = if blue {
                    [200, 90, 0, 255]
                } else {
                    [150, 150, 150, 255]
                };
                img.px[(y * s + x) * 4..][..4].copy_from_slice(&c);
            }
        }
        let out = plated(&img, 100);
        let px = &out.px[(50 * 100 + 4) * 4..][..4];
        assert_eq!(px[3], 255);
        assert!(px[0].abs_diff(px[2]) < 14, "{px:?}");
        assert!(px[1] < 80, "{px:?}");
    }

    #[test]
    fn only_the_same_drawing_replaces_a_small_icon() {
        let flat = |side: usize, c: [u8; 4]| Image {
            w: side,
            h: side,
            px: c.repeat(side * side),
        };
        assert!(alike(
            &flat(48, [200, 90, 20, 255]),
            &flat(192, [200, 90, 20, 255])
        ));
        assert!(!alike(
            &flat(48, [200, 90, 20, 255]),
            &flat(192, [20, 90, 200, 255])
        ));
    }

    #[test]
    fn a_loose_shape_goes_on_a_plate_of_its_own_darkness() {
        let s = 96;
        let mut img = Image {
            w: s,
            h: s,
            px: vec![0; s * s * 4],
        };
        // A wide shape, not a square: it goes on a plate.
        for y in 40..56 {
            for x in 24..72 {
                img.px[(y * s + x) * 4..][..4].copy_from_slice(&[240, 240, 255, 255]);
            }
        }
        let out = finish(img);
        assert_eq!(alpha(&out, 0, 0), 0);
        // The plate is not see-through, and it is dark even though the icon is white.
        let a = alpha(&out, 10, 48);
        assert!(a >= 230, "{a}");
        assert!(out.px[(48 * s + 10) * 4] < 130);
    }
}
