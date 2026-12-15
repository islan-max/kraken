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

/// Blur measured on MyDockFinder's glass: close to a Gaussian of radius 20 px at 100%
/// (three box blurs of radius r look like a Gaussian of about r).
const BLUR: f32 = 20.0;

/// The capture is shrunk this many times before blurring: a blur this strong hides the
/// detail anyway, and the GPU scales it back up smoothly. Makes it ~16x cheaper.
const FACTOR: usize = 4;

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
    let mut px = grab(src, sw, sh)?;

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
    let mut small = vec![0u8; dw * dh * 4];
    for y in 0..dh {
        for x in 0..dw {
            let mut acc = [0u32; 3];
            for yy in 0..FACTOR {
                let row = ((y * FACTOR + yy) * sw + x * FACTOR) * 4;
                for xx in 0..FACTOR {
                    for (c, a) in acc.iter_mut().enumerate() {
                        *a += px[row + xx * 4 + c] as u32;
                    }
                }
            }
            let o = (y * dw + x) * 4;
            for c in 0..3 {
                small[o + c] = (acc[c] / (FACTOR * FACTOR) as u32) as u8;
            }
            small[o + 3] = 255;
        }
    }
    px = small;
    let radius = (radius / FACTOR).max(1);

    // Three box blurs one after the other look like a Gaussian.
    let mut tmp = vec![0u8; px.len()];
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
        out[y * w * 4..][..w * 4].copy_from_slice(&px[from..from + w * 4]);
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
/// bytes between lines. Pixels past the ends repeat the last one.
fn box_blur(
    src: &[u8],
    dst: &mut [u8],
    len: usize,
    lines: usize,
    r: usize,
    step: usize,
    stride: usize,
) {
    let n = (2 * r + 1) as u32;
    let last = len - 1;
    for l in 0..lines {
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
