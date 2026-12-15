//! The blurred picture of the screen behind the dock, made by us like MyDockFinder does.
//! Windows acrylic can't have corners rounder than 8 px, so instead the strip of screen under
//! the dock is captured and blurred here, and the panel is drawn with that picture inside.
//! The capture is taken while the dock is hidden (just before it comes up), so the dock never
//! ends up in its own glass and Print Screen still sees it normally.

use std::hash::{Hash, Hasher};

use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BitBlt, CAPTUREBLT, CreateCompatibleBitmap,
    CreateCompatibleDC, DIB_RGB_COLORS, DeleteDC, DeleteObject, GetDC, GetDIBits, HGDIOBJ,
    ReleaseDC, SRCCOPY, SelectObject,
};

/// Fitted to MyDockFinder's glass, comparing the same screen with and without its dock: a
/// Gaussian of about 19 px done in linear light (so bright colours spread more than in a
/// plain blur), then the colours made stronger. The dark veil is in render.rs.
const BLUR: f32 = 19.0;
const SATURATION: f32 = 1.6;
const GAMMA: f32 = 2.2;

/// The capture is shrunk this many times before blurring: a blur this strong hides the
/// detail anyway, and the GPU scales it back up smoothly. Makes it ~9x cheaper.
const FACTOR: usize = 3;

/// Blurred BGRA pixels of a strip of the screen, `factor` times smaller than the screen.
pub struct Backdrop {
    /// Screen position of the strip's top-left pixel.
    pub left: i32,
    pub top: i32,
    pub w: usize,
    pub h: usize,
    pub factor: usize,
    pub px: Vec<u8>,
    /// Fingerprint of the captured screen, to repaint only when what is behind changes.
    key: u64,
}

impl Backdrop {
    pub fn key(&self) -> u64 {
        self.key
    }
}

/// Captures `r` (screen pixels) and blurs it. The capture takes a margin around `r` inside
/// `limit` (the monitor) so the edges blur with what is really next to them.
/// Returns None if nothing changed since `old`.
pub fn capture(r: RECT, limit: RECT, scale: f32, old: Option<&Backdrop>) -> Option<Backdrop> {
    let radius = (BLUR * scale).round().max(1.0) as usize;
    let margin = (radius * 3) as i32;
    let src = RECT {
        left: (r.left - margin).max(limit.left),
        top: (r.top - margin).max(limit.top),
        right: (r.right + margin).min(limit.right),
        bottom: (r.bottom + margin).min(limit.bottom),
    };
    let (sw, sh) = (
        (src.right - src.left).max(1) as usize,
        (src.bottom - src.top).max(1) as usize,
    );
    let px = grab(src, sw, sh)?;

    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    (r.left, r.top, r.right, r.bottom).hash(&mut hasher);
    px.hash(&mut hasher);
    let key = hasher.finish();
    if old.is_some_and(|o| o.key == key) {
        return None;
    }

    // Shrink first: each small pixel is the average of FACTOR x FACTOR screen pixels.
    let (dw, dh) = (sw / FACTOR, sh / FACTOR);
    if dw == 0 || dh == 0 {
        return None;
    }
    let light: Vec<u32> = (0..256)
        .map(|v| ((v as f32 / 255.0).powf(GAMMA) * 65535.0).round() as u32)
        .collect();
    let mut small = vec![0u16; dw * dh * 4];
    for y in 0..dh {
        for x in 0..dw {
            let mut acc = [0u32; 3];
            for yy in 0..FACTOR {
                let row = ((y * FACTOR + yy) * sw + x * FACTOR) * 4;
                for xx in 0..FACTOR {
                    for (c, a) in acc.iter_mut().enumerate() {
                        *a += light[px[row + xx * 4 + c] as usize];
                    }
                }
            }
            let o = (y * dw + x) * 4;
            for c in 0..3 {
                small[o + c] = (acc[c] / (FACTOR * FACTOR) as u32) as u16;
            }
        }
    }
    let mut px = small;
    // Three boxes of radius r spread like a Gaussian of r + 0.5.
    let radius = (radius as f32 / FACTOR as f32 - 0.5).round().max(1.0) as usize;

    // Three box blurs one after the other look like a Gaussian.
    let mut tmp = vec![0u16; px.len()];
    for _ in 0..3 {
        box_blur(&px, &mut tmp, dw, dh, radius, 4, dw * 4);
        box_blur(&tmp, &mut px, dh, dw, radius, dw * 4, 4);
    }

    // Keep only the part over `r` (plus a pixel), aligned to the small grid.
    let x0 = (r.left - src.left).max(0) as usize / FACTOR;
    let y0 = (r.top - src.top).max(0) as usize / FACTOR;
    let x1 = ((r.right - src.left) as usize).div_ceil(FACTOR).min(dw);
    let y1 = ((r.bottom - src.top) as usize).div_ceil(FACTOR).min(dh);
    let (w, h) = ((x1 - x0).max(1), (y1 - y0).max(1));
    let mut out = vec![0u8; w * h * 4];
    for y in 0..h {
        let from = ((y0 + y) * dw + x0) * 4;
        for (o, p) in out[y * w * 4..][..w * 4]
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .zip(px[from..].as_chunks::<4>().0)
        {
            let c: [f32; 3] =
                std::array::from_fn(|i| (p[i] as f32 / 65535.0).powf(1.0 / GAMMA) * 255.0);
            let lum = 0.114 * c[0] + 0.587 * c[1] + 0.299 * c[2];
            for i in 0..3 {
                o[i] = (lum + (c[i] - lum) * SATURATION).round() as u8;
            }
            o[3] = 255;
        }
    }
    Some(Backdrop {
        left: src.left + (x0 * FACTOR) as i32,
        top: src.top + (y0 * FACTOR) as i32,
        w,
        h,
        factor: FACTOR,
        px: out,
        key,
    })
}

/// Screen pixels of `src` as BGRA.
fn grab(src: RECT, w: usize, h: usize) -> Option<Vec<u8>> {
    unsafe {
        let screen = GetDC(None);
        let mem = CreateCompatibleDC(Some(screen));
        let bmp = CreateCompatibleBitmap(screen, w as i32, h as i32);
        let old = SelectObject(mem, HGDIOBJ(bmp.0));
        let ok = BitBlt(
            mem,
            0,
            0,
            w as i32,
            h as i32,
            Some(screen),
            src.left,
            src.top,
            SRCCOPY | CAPTUREBLT,
        )
        .is_ok();
        SelectObject(mem, old);
        let mut px = vec![0u8; w * h * 4];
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
        let lines = GetDIBits(
            mem,
            bmp,
            0,
            h as u32,
            Some(px.as_mut_ptr() as *mut _),
            &mut bi,
            DIB_RGB_COLORS,
        );
        let _ = DeleteObject(HGDIOBJ(bmp.0));
        let _ = DeleteDC(mem);
        ReleaseDC(None, screen);
        (ok && lines == h as i32).then_some(px)
    }
}

/// One box blur along lines of `len` pixels: `step` bytes between pixels of a line, `stride`
/// bytes between lines. Past the ends the picture is mirrored, like MyDockFinder does at the
/// bottom of the screen.
fn box_blur(
    src: &[u16],
    dst: &mut [u16],
    len: usize,
    lines: usize,
    r: usize,
    step: usize,
    stride: usize,
) {
    let n = (2 * r + 1) as u32;
    let mirror = |i: isize| -> usize {
        let period = 2 * len as isize;
        let i = i.rem_euclid(period);
        if i < len as isize {
            i as usize
        } else {
            (period - 1 - i) as usize
        }
    };
    let r = r as isize;
    for l in 0..lines {
        let base = l * stride;
        let at = |i: isize, c: usize| src[base + mirror(i) * step + c] as u32;
        let mut acc = [0u32; 3];
        for (c, a) in acc.iter_mut().enumerate() {
            *a = (-r..=r).map(|i| at(i, c)).sum::<u32>();
        }
        for i in 0..len {
            let o = base + i * step;
            for c in 0..3 {
                dst[o + c] = (acc[c] / n) as u16;
                acc[c] += at(i as isize + r + 1, c);
                acc[c] -= at(i as isize - r, c);
            }
        }
    }
}
