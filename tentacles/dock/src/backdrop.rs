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

/// Blurred BGRA pixels of a strip of the screen.
pub struct Backdrop {
    /// Screen position of the strip's top-left pixel.
    pub left: i32,
    pub top: i32,
    pub w: usize,
    pub h: usize,
    pub px: Vec<u8>,
    /// Fingerprint of the captured screen, to repaint only when what is behind changes.
    key: u64,
}

impl Backdrop {
    /// Pixel at screen position (x, y), the nearest one if outside the strip.
    pub fn pixel(&self, x: i32, y: i32) -> [u8; 3] {
        let x = (x - self.left).clamp(0, self.w as i32 - 1) as usize;
        let y = (y - self.top).clamp(0, self.h as i32 - 1) as usize;
        let o = (y * self.w + x) * 4;
        [self.px[o], self.px[o + 1], self.px[o + 2]]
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

    // Three box blurs one after the other look like a Gaussian.
    let mut tmp = vec![0u8; px.len()];
    for _ in 0..3 {
        box_blur(&px, &mut tmp, sw, sh, radius, 4, sw * 4);
        box_blur(&tmp, &mut px, sh, sw, radius, sw * 4, 4);
    }

    let (w, h) = (
        (r.right - r.left).max(1) as usize,
        (r.bottom - r.top).max(1) as usize,
    );
    let mut out = vec![0u8; w * h * 4];
    for y in 0..h {
        let sy = (y as i32 + r.top - src.top).clamp(0, sh as i32 - 1) as usize;
        for x in 0..w {
            let sx = (x as i32 + r.left - src.left).clamp(0, sw as i32 - 1) as usize;
            out[(y * w + x) * 4..][..4].copy_from_slice(&px[(sy * sw + sx) * 4..][..4]);
        }
    }
    Some(Backdrop {
        left: r.left,
        top: r.top,
        w,
        h,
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
