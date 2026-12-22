//! The bar takes the look of the windows that touch it: Windows itself draws the first lines of
//! each one, live, stretched over the bar. Colours and gradients change in the same frame as the
//! window, and nothing here has to look at pixels to follow them. Only the colour of the text
//! needs that, and it is measured on another thread.

use std::sync::Mutex;
use std::sync::mpsc::{RecvTimeoutError, Sender, channel};
use std::time::Duration;

use kraken_core::win::WideStr;
use kraken_dock::apps;
use windows::Win32::Foundation::{HWND, LPARAM, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{
    DWM_THUMBNAIL_PROPERTIES, DWM_TNP_OPACITY, DWM_TNP_RECTDESTINATION, DWM_TNP_RECTSOURCE,
    DWM_TNP_VISIBLE, DWMWA_CAPTION_BUTTON_BOUNDS, DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS,
    DwmGetWindowAttribute, DwmRegisterThumbnail, DwmUnregisterThumbnail,
    DwmUpdateThumbnailProperties,
};
use windows::Win32::Graphics::Gdi::{
    BITMAPINFO, BITMAPINFOHEADER, BitBlt, CreateCompatibleBitmap, CreateCompatibleDC,
    DIB_RGB_COLORS, DeleteDC, DeleteObject, GetDC, GetDIBits, ReleaseDC, SRCCOPY, SelectObject,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::BOOL;

use crate::status::WM_INK;

/// How far from the bar a window still counts as touching it.
const TOUCH: i32 = 2;
/// Smaller ones are not a place to take the colour from.
const MIN_WIDTH: i32 = 200;
const MIN_HEIGHT: i32 = 80;
/// Between two windows side by side there can be a thin gap: the bar does not show it.
const GAP: i32 = 24;
/// Which lines of the window are stretched: under its border, over its buttons.
const FROM: i32 = 2;
const LINES: i32 = 2;
/// The same for a window that is not maximized: below the curve of its corners, which would show
/// as a wedge on the bar.
const FROM_ROUND: i32 = 6;
/// What is left of that curve at those lines.
const EDGE: i32 = 3;

/// The desktop, and what Windows puts over everything for a moment (Alt+Tab, all the windows):
/// see-through, and as big as the free part of the screen. They are not the app in use.
const PASSING: [&str; 5] = [
    "Progman",
    "WorkerW",
    "XamlExplorerHostIslandWindow",
    "MultitaskingViewFrame",
    "ForegroundStaging",
];

/// The three buttons at the end of a window, with a little to spare, at 100%. They light up to the
/// very top under the mouse, and the bar must not light up with them.
const BUTTONS: f32 = 3.0 * 46.0 + 2.0;

/// A window and the piece of the bar over it, in pixels of the monitor.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Cover {
    pub hwnd: isize,
    pub from: i32,
    pub to: i32,
    /// Where the window itself starts, in pixels of the monitor.
    left: i32,
    /// Down to the window: the thin gap that some leave under the bar is filled too.
    bottom: i32,
    frame: RECT,
}

fn frame_of(hwnd: HWND) -> RECT {
    let mut r = RECT::default();
    unsafe {
        let got = DwmGetWindowAttribute(
            hwnd,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            &mut r as *mut _ as *mut _,
            size_of::<RECT>() as u32,
        );
        if got.is_err() {
            let _ = GetWindowRect(hwnd, &mut r);
        }
    }
    r
}

fn cloaked(hwnd: HWND) -> bool {
    let mut on = 0u32;
    let _ = unsafe { DwmGetWindowAttribute(hwnd, DWMWA_CLOAKED, &mut on as *mut _ as *mut _, 4) };
    on != 0
}

/// The windows whose top is right under the bar of `monitor`, the ones in front first.
pub fn touching(monitor: &RECT, height: i32) -> Vec<Cover> {
    struct Look {
        monitor: RECT,
        top: i32,
        found: Vec<Cover>,
    }
    unsafe extern "system" fn each(hwnd: HWND, l: LPARAM) -> BOOL {
        let look = unsafe { &mut *(l.0 as *mut Look) };
        if !unsafe { IsWindowVisible(hwnd) }.as_bool() || unsafe { IsIconic(hwnd) }.as_bool() {
            return BOOL(1);
        }
        let mut pid = 0;
        unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
        let f = frame_of(hwnd);
        let m = &look.monitor;
        let (from, to) = (f.left.max(m.left) - m.left, f.right.min(m.right) - m.left);
        if pid != std::process::id()
            && (f.top - look.top).abs() <= TOUCH
            && f.bottom - f.top >= MIN_HEIGHT
            && to - from >= MIN_WIDTH
            && !cloaked(hwnd)
            && !PASSING.contains(&apps::class_name(hwnd).as_str())
        {
            look.found.push(Cover {
                hwnd: hwnd.0 as isize,
                from,
                to,
                left: f.left - m.left,
                bottom: f.top.max(look.top) - m.top,
                frame: f,
            });
        }
        BOOL(1)
    }
    let mut look = Look {
        monitor: *monitor,
        top: monitor.top + height,
        found: Vec::new(),
    };
    unsafe {
        let _ = EnumWindows(Some(each), LPARAM(&mut look as *mut _ as isize));
    }
    share(look.found, monitor.right - monitor.left)
}

/// Leaves to each window only what the ones in front of it do not cover, from left to right and
/// without thin gaps.
fn share(found: Vec<Cover>, width: i32) -> Vec<Cover> {
    let mut out: Vec<Cover> = Vec::new();
    for c in found {
        let mut free = vec![(c.from, c.to)];
        for o in &out {
            free = free
                .into_iter()
                .flat_map(|(a, b)| [(a, b.min(o.from)), (a.max(o.to), b)])
                .filter(|(a, b)| b - a > GAP)
                .collect();
        }
        out.extend(free.into_iter().map(|(from, to)| Cover { from, to, ..c }));
    }
    out.sort_by_key(|c| c.from);
    let mut end = 0;
    for c in &mut out {
        if c.from - end <= GAP {
            c.from = end;
        }
        end = c.to;
    }
    if let Some(last) = out.last_mut()
        && width - last.to <= GAP
    {
        last.to = width;
    }
    out
}

/// The window right behind the bar that shows those lines.
pub struct Strip {
    pub hwnd: HWND,
    covers: Vec<Cover>,
    thumbs: Vec<isize>,
}

impl Strip {
    pub fn new(r: &RECT, height: i32) -> windows::core::Result<Self> {
        let class = WideStr::new("KrakenStrip");
        unsafe extern "system" fn proc(
            h: HWND,
            m: u32,
            w: WPARAM,
            l: LPARAM,
        ) -> windows::Win32::Foundation::LRESULT {
            unsafe { DefWindowProcW(h, m, w, l) }
        }
        let hwnd = unsafe {
            let instance = GetModuleHandleW(None)?;
            RegisterClassW(&WNDCLASSW {
                lpfnWndProc: Some(proc),
                hInstance: instance.into(),
                lpszClassName: class.pcwstr(),
                ..Default::default()
            });
            CreateWindowExW(
                WS_EX_NOREDIRECTIONBITMAP
                    | WS_EX_LAYERED
                    | WS_EX_TRANSPARENT
                    | WS_EX_TOOLWINDOW
                    | WS_EX_TOPMOST
                    | WS_EX_NOACTIVATE,
                class.pcwstr(),
                WideStr::new("kraken faixa").pcwstr(),
                WS_POPUP,
                r.left,
                r.top,
                r.right - r.left,
                height + TOUCH,
                None,
                None,
                Some(instance.into()),
                None,
            )?
        };
        Ok(Strip {
            hwnd,
            covers: Vec::new(),
            thumbs: Vec::new(),
        })
    }

    pub fn covers(&self) -> &[Cover] {
        &self.covers
    }

    /// Follows these windows. True if something is different from before.
    pub fn follow(&mut self, covers: Vec<Cover>) -> bool {
        if covers == self.covers {
            return false;
        }
        let old = std::mem::take(&mut self.thumbs);
        for c in &covers {
            match show(self.hwnd, c) {
                Ok(t) => self.thumbs.extend(t),
                Err(e) => kraken_core::info!("barra de cima: sem a cor de uma janela ({e})"),
            }
        }
        // Only now, so that there is never a frame without any.
        forget(&old);
        self.covers = covers;
        true
    }
}

fn forget(thumbs: &[isize]) {
    for &t in thumbs {
        unsafe {
            let _ = DwmUnregisterThumbnail(t);
        }
    }
}

impl Drop for Strip {
    fn drop(&mut self) {
        forget(&self.thumbs);
        unsafe {
            let _ = DestroyWindow(self.hwnd);
        }
    }
}

/// How much of the end of the window its buttons take, in pixels.
fn buttons(hwnd: HWND, frame: &RECT) -> i32 {
    let usual = BUTTONS * unsafe { GetDpiForWindow(hwnd) } as f32 / 96.0;
    // Programs that draw their own buttons say nothing here.
    let mut r = RECT::default();
    let _ = unsafe {
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_CAPTION_BUTTON_BOUNDS,
            &mut r as *mut _ as *mut _,
            size_of::<RECT>() as u32,
        )
    };
    (r.right - r.left)
        .max(usual.round() as i32)
        .min((frame.right - frame.left) / 2)
}

/// Puts the lines of one window over its piece of the bar. What is over the window keeps its
/// place, so that lines of the window go on into the bar; the rest of the piece, beside it,
/// repeats the last column.
fn show(win: HWND, c: &Cover) -> windows::core::Result<Vec<isize>> {
    let source = HWND(c.hwnd as *mut _);
    // The picture says it is as big as what is seen of the window, but its lines are counted
    // from the invisible border around it.
    let mut whole = c.frame;
    let _ = unsafe { GetWindowRect(source, &mut whole) };
    let (dx, dy) = (c.frame.left - whole.left, c.frame.top - whole.top);
    let (from, edge) = if unsafe { IsZoomed(source) }.as_bool() {
        (FROM, 0)
    } else {
        (FROM_ROUND, EDGE)
    };
    let right = c.left + c.frame.right - c.frame.left;
    let plain = right - edge.max(buttons(source, &c.frame));
    let mut thumbs = Vec::new();
    for (to, take) in pieces(c, c.left + edge, plain) {
        let props = DWM_THUMBNAIL_PROPERTIES {
            dwFlags: DWM_TNP_RECTDESTINATION
                | DWM_TNP_RECTSOURCE
                | DWM_TNP_VISIBLE
                | DWM_TNP_OPACITY,
            rcDestination: RECT {
                left: to.0,
                top: 0,
                right: to.1,
                // A window that is not maximized has a thin line around it, which would cut
                // the colour in two.
                bottom: c.bottom + (edge > 0) as i32,
            },
            rcSource: RECT {
                left: dx + take.0 - c.left,
                top: dy + from,
                right: dx + take.1 - c.left,
                bottom: dy + from + LINES,
            },
            opacity: 255,
            fVisible: true.into(),
            ..Default::default()
        };
        let shown = unsafe {
            DwmRegisterThumbnail(win, source).and_then(|t| {
                thumbs.push(t);
                DwmUpdateThumbnailProperties(t, &props)
            })
        };
        if let Err(e) = shown {
            forget(&thumbs);
            return Err(e);
        }
    }
    Ok(thumbs)
}

/// From where to where on the bar, and which columns go there; all in pixels of the monitor.
/// `left` and `right` are the columns of the window that can be used.
fn pieces(c: &Cover, left: i32, right: i32) -> Vec<((i32, i32), (i32, i32))> {
    let (a, b) = (c.from.max(left), c.to.min(right));
    if a >= b {
        // Only columns that cannot be used are in sight: the nearest good one fills it all.
        let x = if c.from >= right { right - 1 } else { left };
        return vec![((c.from, c.to), (x, x + 1))];
    }
    let mut out = vec![((a, b), (a, b))];
    if c.from < a {
        out.push(((c.from, a), (a, a + 1)));
    }
    if c.to > b {
        out.push(((b, c.to), (b - 1, b)));
    }
    out
}

static WAKE: Mutex<Option<Sender<Vec<Spot>>>> = Mutex::new(None);

/// One bar to measure: who wants to know and its first line of pixels.
#[derive(Clone, Copy, PartialEq)]
pub struct Spot {
    pub hwnd: isize,
    pub x: i32,
    pub y: i32,
    pub w: i32,
    /// A window is against the bar, and what it shows can change by itself.
    pub alive: bool,
}

/// The measures after a change: the window may still be moving, or the page of the new tab still
/// taking its colours.
const AFTER: [u64; 4] = [15, 80, 250, 700];
/// Windows does not tell when a window paints itself in another colour, so once in a while the
/// one against the bar is looked at even if nothing was told.
const EVERY: Duration = Duration::from_secs(5);

/// Measures how light each bar is and posts `WM_INK` to it: wParam is the left side, lParam the
/// right one, 0–255.
pub fn measure(spots: Vec<Spot>) {
    let mut wake = WAKE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(w) = wake.as_ref()
        && w.send(spots.clone()).is_ok()
    {
        return;
    }
    let (send, hear) = channel::<Vec<Spot>>();
    let _ = send.send(spots);
    *wake = Some(send);
    std::thread::spawn(move || {
        let mut spots = Vec::new();
        loop {
            let alive = spots.iter().any(|s: &Spot| s.alive);
            let next = if alive {
                hear.recv_timeout(EVERY)
            } else {
                hear.recv().map_err(|_| RecvTimeoutError::Disconnected)
            };
            match next {
                Ok(s) => {
                    spots = hear.try_iter().last().unwrap_or(s);
                    for ms in AFTER {
                        std::thread::sleep(Duration::from_millis(ms));
                        // Something else changed meanwhile: it is that one that counts now.
                        if let Some(s) = hear.try_iter().last() {
                            spots = s;
                        }
                        spots.iter().for_each(tell);
                    }
                }
                Err(RecvTimeoutError::Timeout) => spots.iter().for_each(tell),
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
    });
}

/// Stops the thread.
pub fn stop() {
    *WAKE.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

fn tell(s: &Spot) {
    let Some((l, r)) = light(s) else { return };
    unsafe {
        let _ = PostMessageW(
            Some(HWND(s.hwnd as *mut _)),
            WM_INK,
            WPARAM(l as usize),
            LPARAM(r as isize),
        );
    }
}

/// How light the first and the last third of that line of the screen are.
fn light(s: &Spot) -> Option<(u8, u8)> {
    let mut px = vec![0u8; s.w as usize * 4];
    let read = unsafe {
        let screen = GetDC(None);
        let mem = CreateCompatibleDC(Some(screen));
        let bmp = CreateCompatibleBitmap(screen, s.w, 1);
        let old = SelectObject(mem, bmp.into());
        let copied = BitBlt(mem, 0, 0, s.w, 1, Some(screen), s.x, s.y, SRCCOPY);
        SelectObject(mem, old);
        let mut info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: s.w,
                biHeight: -1,
                biPlanes: 1,
                biBitCount: 32,
                ..Default::default()
            },
            ..Default::default()
        };
        let lines = GetDIBits(
            mem,
            bmp,
            0,
            1,
            Some(px.as_mut_ptr() as *mut _),
            &mut info,
            DIB_RGB_COLORS,
        );
        let _ = DeleteObject(bmp.into());
        let _ = DeleteDC(mem);
        ReleaseDC(None, screen);
        copied.is_ok() && lines == 1
    };
    let third = s.w as usize / 3;
    read.then(|| {
        (
            mean(&px[..third * 4]),
            mean(&px[(s.w as usize - third) * 4..]),
        )
    })
}

/// Average lightness to the eye of BGRA pixels.
fn mean(px: &[u8]) -> u8 {
    let sum: u64 = px
        .as_chunks::<4>()
        .0
        .iter()
        .map(|p| (p[0] as u64 * 114 + p[1] as u64 * 587 + p[2] as u64 * 299) / 1000)
        .sum();
    (sum / (px.len() as u64 / 4).max(1)) as u8
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(hwnd: isize, from: i32, to: i32) -> Cover {
        Cover {
            hwnd,
            from,
            to,
            left: 0,
            bottom: 40,
            frame: RECT::default(),
        }
    }
    fn parts(v: Vec<Cover>) -> Vec<(isize, i32, i32)> {
        v.iter().map(|c| (c.hwnd, c.from, c.to)).collect()
    }

    /// What it costs to read the line of the screen under the bar.
    #[test]
    #[ignore = "mede o tempo de verdade"]
    fn what_a_look_costs() {
        let (hwnd, x, y, alive) = (0, 0, 0, true);
        let w = unsafe { GetSystemMetrics(SM_CXSCREEN) };
        let spot = Spot {
            hwnd,
            x,
            y,
            w,
            alive,
        };
        let t = std::time::Instant::now();
        for _ in 0..100 {
            light(&spot);
        }
        println!("{w} pixels: {:?} cada", t.elapsed() / 100);
    }

    #[test]
    fn the_window_in_front_wins() {
        let all = share(vec![at(1, 0, 1920), at(2, 0, 1920)], 1920);
        assert_eq!(parts(all), [(1, 0, 1920)]);
        let side = share(vec![at(1, 0, 959), at(2, 0, 1920)], 1920);
        assert_eq!(parts(side), [(1, 0, 959), (2, 959, 1920)]);
        let middle = share(vec![at(1, 500, 900), at(2, 0, 1920)], 1920);
        assert_eq!(parts(middle), [(2, 0, 500), (1, 500, 900), (2, 900, 1920)]);
    }

    #[test]
    fn lines_of_the_window_keep_their_place() {
        let c = Cover {
            left: 9,
            ..at(1, 0, 1920)
        };
        assert_eq!(
            pieces(&c, 12, 1908),
            [
                ((12, 1908), (12, 1908)),
                ((0, 12), (12, 13)),
                ((1908, 1920), (1907, 1908))
            ]
        );
        assert_eq!(pieces(&at(1, 0, 1920), 0, 1920).len(), 1);
    }

    #[test]
    fn the_buttons_of_the_window_are_not_copied() {
        assert_eq!(
            pieces(&at(1, 0, 1920), 0, 1745),
            [((0, 1745), (0, 1745)), ((1745, 1920), (1744, 1745))]
        );
        // Another window covers all but the buttons.
        assert_eq!(
            pieces(&at(1, 1800, 1920), 0, 1745),
            [((1800, 1920), (1744, 1745))]
        );
    }

    #[test]
    fn thin_gaps_close_and_wide_ones_stay() {
        let halves = share(vec![at(1, 7, 953), at(2, 967, 1913)], 1920);
        assert_eq!(parts(halves), [(1, 0, 953), (2, 953, 1920)]);
        assert_eq!(parts(share(vec![at(1, 0, 900)], 1920)), [(1, 0, 900)]);
    }
}
