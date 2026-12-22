//! A blurred picture of the screen, for the background of the Launchpad. The glass of Windows is
//! always live: anything that moves behind it makes the whole screen be blurred again, at each
//! frame. The picture is taken once, when the Launchpad opens, in a thread of its own (reading the
//! screen takes some 30 ms); until it is ready the live glass shows.

use std::sync::atomic::{AtomicUsize, Ordering};

use kraken_dock::icons::Image;
use windows::Win32::Foundation::{HWND, LPARAM, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BITMAPINFO, BITMAPINFOHEADER, COLORONCOLOR, CreateCompatibleDC, CreateDIBSection,
    DIB_RGB_COLORS, DeleteDC, DeleteObject, GdiFlush, GetDC, HBITMAP, HDC, ReleaseDC, SRCCOPY,
    SelectObject, SetStretchBltMode, StretchBlt,
};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

/// One pixel in four, on each side, is read from the screen: what is lost does not show under this
/// blur.
const SKIP: usize = 4;
/// Each pixel of the picture is this many of the screen, on each side: under this blur, more
/// detail looks the same.
const SHRINK: usize = 2 * SKIP;
/// Passes of this many pixels to each side are the blur of the glass of Windows, that is of 30
/// pixels of the screen (measured: some 1 of 255 between the two, on average).
const REACH: [usize; 3] = [3, 4, 3];
/// The same colours of the live glass (`glass::VIVID`).
const VIVID: f32 = 1.8;

/// Which opening the picture is for: one that comes late is of no use to the next.
static TURN: AtomicUsize = AtomicUsize::new(0);

/// Takes the picture of this part of the screen and sends it to the window, in a message with the
/// picture (a `Box<Image>`) and the number of this opening.
pub fn take(hwnd: HWND, at: RECT) {
    let turn = TURN.fetch_add(1, Ordering::SeqCst) + 1;
    let hwnd = hwnd.0 as isize;
    let _ = std::thread::Builder::new()
        .name("kraken-fundo".into())
        .spawn(move || {
            let Some(mut img) = screen(at) else {
                return;
            };
            soften(&mut img);
            let ptr = Box::into_raw(Box::new(img));
            let sent = unsafe {
                PostMessageW(
                    Some(HWND(hwnd as *mut _)),
                    crate::WM_PHOTO,
                    WPARAM(turn),
                    LPARAM(ptr as isize),
                )
            };
            if sent.is_err() {
                drop(unsafe { Box::from_raw(ptr) });
            }
        });
}

/// The picture with this number is of the opening that is on the screen.
pub fn is_current(turn: usize) -> bool {
    TURN.load(Ordering::SeqCst) == turn
}

fn screen(at: RECT) -> Option<Image> {
    let (sw, sh) = (at.right - at.left, at.bottom - at.top);
    let (w, h) = (sw as usize / SHRINK * 2, sh as usize / SHRINK * 2);
    if w == 0 || h == 0 {
        return None;
    }
    unsafe {
        let from = GetDC(None);
        let mem = CreateCompatibleDC(Some(from));
        let px = copy(from, mem, at, (w, h));
        let _ = DeleteDC(mem);
        ReleaseDC(None, from);
        // All black: Windows did not let the screen be read. The live glass stays.
        let px = px.filter(|px| px.as_chunks::<4>().0.iter().any(|p| p[..3] != [0, 0, 0]))?;
        Some(halve(&Image { w, h, px }))
    }
}

/// `at` of the screen, `w` by `h` pixels.
unsafe fn copy(from: HDC, mem: HDC, at: RECT, (w, h): (usize, usize)) -> Option<Vec<u8>> {
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w as i32,
            biHeight: -(h as i32),
            biPlanes: 1,
            biBitCount: 32,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut bits = std::ptr::null_mut();
    unsafe {
        let bmp: HBITMAP =
            CreateDIBSection(Some(mem), &info, DIB_RGB_COLORS, &mut bits, None, 0).ok()?;
        let old = SelectObject(mem, bmp.into());
        SetStretchBltMode(mem, COLORONCOLOR);
        let done = StretchBlt(
            mem,
            0,
            0,
            w as i32,
            h as i32,
            Some(from),
            at.left,
            at.top,
            at.right - at.left,
            at.bottom - at.top,
            SRCCOPY,
        );
        let _ = GdiFlush();
        let px = done
            .as_bool()
            .then(|| std::slice::from_raw_parts(bits as *const u8, w * h * 4).to_vec());
        SelectObject(mem, old);
        let _ = DeleteObject(bmp.into());
        px
    }
}

/// Half the size: each pixel is the average of four.
fn halve(img: &Image) -> Image {
    let (w, h) = (img.w / 2, img.h / 2);
    let mut px = Vec::with_capacity(w * h * 4);
    for y in 0..h {
        for x in 0..w {
            let at = (2 * y * img.w + 2 * x) * 4;
            for c in 0..4 {
                let sum: u32 = [0, 4, img.w * 4, img.w * 4 + 4]
                    .iter()
                    .map(|o| img.px[at + o + c] as u32)
                    .sum();
                px.push(((sum + 2) / 4) as u8);
            }
        }
    }
    Image { w, h, px }
}

/// The blur and the stronger colours of the glass, without transparency.
fn soften(img: &mut Image) {
    let (w, h) = (img.w, img.h);
    let mut line = vec![0u8; w.max(h)];
    for reach in REACH {
        blur(&mut img.px, &mut line, reach, (w, 4), (h, w * 4));
        blur(&mut img.px, &mut line, reach, (h, w * 4), (w, 4));
    }
    for p in img.px.as_chunks_mut::<4>().0 {
        let [b, g, r] = [p[0] as f32, p[1] as f32, p[2] as f32];
        let grey = 0.072 * b + 0.715 * g + 0.213 * r;
        for (to, v) in p.iter_mut().zip([b, g, r]) {
            *to = (grey + (v - grey) * VIVID).round().clamp(0.0, 255.0) as u8;
        }
        p[3] = 255;
    }
}

/// The average of the neighbours along each line. A line has `len` pixels, `step` bytes apart,
/// and there are `lines` of them, `stride` bytes apart. Past the ends the line comes back, as in
/// a mirror, like in the glass of Windows.
/// `old` keeps the line being changed.
fn blur(
    px: &mut [u8],
    old: &mut [u8],
    reach: usize,
    (len, step): (usize, usize),
    (lines, stride): (usize, usize),
) {
    let n = 2 * reach as u32 + 1;
    let reach = reach as isize;
    let mirror = |i: isize| {
        let i = if i < 0 { -1 - i } else { i } as usize;
        let i = if i < len {
            i
        } else {
            (2 * len - 1).saturating_sub(i)
        };
        i.min(len - 1)
    };
    for l in 0..lines {
        for c in 0..3 {
            let base = l * stride + c;
            for (i, v) in old[..len].iter_mut().enumerate() {
                *v = px[base + i * step];
            }
            let at = |i: isize| old[mirror(i)] as u32;
            let mut sum: u32 = (-reach..=reach).map(at).sum();
            for i in 0..len as isize {
                px[base + i as usize * step] = ((sum + n / 2) / n) as u8;
                sum = sum + at(i + reach + 1) - at(i - reach);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn image(w: usize, h: usize, f: impl Fn(usize, usize) -> [u8; 3]) -> Image {
        let px = (0..w * h).flat_map(|i| {
            let [b, g, r] = f(i % w, i / w);
            [b, g, r, 0]
        });
        Image {
            w,
            h,
            px: px.collect(),
        }
    }

    #[test]
    fn a_plain_grey_stays_as_it_is_and_has_no_holes() {
        let mut img = image(40, 23, |_, _| [90, 90, 90]);
        soften(&mut img);
        assert!(
            img.px
                .as_chunks::<4>()
                .0
                .iter()
                .all(|p| *p == [90, 90, 90, 255])
        );
    }

    /// The blur is the one of the glass: 30 pixels of the screen, the same on both sides.
    #[test]
    fn the_blur_is_as_wide_as_the_one_of_windows() {
        let mut img = image(161, 90, |x, _| if x == 80 { [255; 3] } else { [0; 3] });
        // Spread by three passes along the line only, to look at one direction.
        for reach in REACH {
            blur(&mut img.px, &mut [0; 161], reach, (161, 4), (90, 161 * 4));
        }
        let line: Vec<f32> = (0..161)
            .map(|x| img.px[(45 * 161 + x) * 4] as f32)
            .collect();
        let sum: f32 = line.iter().sum();
        let spread: f32 = line
            .iter()
            .enumerate()
            .map(|(x, v)| v * (x as f32 - 80.0).powi(2))
            .sum();
        let sigma = (spread / sum).sqrt() * SHRINK as f32;
        assert!((sigma - 30.0).abs() < 2.0, "{sigma}");
        assert_eq!(line[70], line[90]);
    }

    #[test]
    fn half_the_size_is_the_average() {
        let img = image(6, 4, |x, _| if x % 2 == 0 { [100; 3] } else { [200; 3] });
        let half = halve(&img);
        assert_eq!((half.w, half.h, half.px.len()), (3, 2, 24));
        assert!(
            half.px
                .as_chunks::<4>()
                .0
                .iter()
                .all(|p| p[..3] == [150; 3])
        );
    }

    #[test]
    fn a_late_picture_is_not_for_the_next_opening() {
        let first = TURN.fetch_add(1, Ordering::SeqCst) + 1;
        assert!(is_current(first));
        TURN.fetch_add(1, Ordering::SeqCst);
        assert!(!is_current(first));
    }
}
