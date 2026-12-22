//! The icons are made away from the screen. Asking Windows for one takes about 50 ms (measured:
//! 107 apps took 5 s), so the screen never waits for it: it shows an empty plate, a thread of
//! its own makes the icon and tells the window when it is ready.
//!
//! What was made is kept in a file (`%LOCALAPPDATA%\kraken\icones`), already finished, so the
//! next opening only reads files. The thread sleeps until there is something to make.

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::{Condvar, Mutex, OnceLock};
use std::time::{Duration, SystemTime};

use kraken_dock::gpu::premultiply;
use kraken_dock::icons::Image;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
use windows::Win32::System::Threading::{
    GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL,
};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

use crate::icon;

/// An icon that is ready (or that Windows could not give: `img` is `None`).
pub struct Ready {
    pub id: String,
    pub size: usize,
    /// Finished and premultiplied, `size` x `size`.
    pub img: Option<Image>,
}

/// How long a file of the icons is believed: an app that changes its icon shows it again after.
const STALE: Duration = Duration::from_secs(30 * 24 * 3600);

struct Work {
    queue: Mutex<VecDeque<(String, usize)>>,
    wake: Condvar,
}

fn work() -> &'static Work {
    static WORK: OnceLock<Work> = OnceLock::new();
    WORK.get_or_init(|| Work {
        queue: Mutex::new(VecDeque::new()),
        wake: Condvar::new(),
    })
}

const STYLE: &str = "v4";

fn folder() -> PathBuf {
    // The files carry `STYLE` in the name: when the way icons are finished changes the number goes
    // up, and the files of the old way are not used (and are deleted).
    kraken_core::log::data_dir().join("icones")
}

fn file(id: &str, size: usize) -> PathBuf {
    // FNV-1a: the name of the file cannot hold what is in an id.
    let mut h: u64 = 0xcbf29ce484222325;
    for b in id.bytes() {
        h = (h ^ b as u64).wrapping_mul(0x100000001b3);
    }
    folder().join(format!("{STYLE}-{size}-{h:016x}.bin"))
}

/// Throws away what is kept of the icon of `id`, in every size: it changed.
pub fn discard(id: &str) {
    let name = file(id, 0);
    let Some(tail) = name
        .file_name()
        .and_then(|n| n.to_str())
        .and_then(|n| n.rsplit_once('-'))
        .map(|(_, tail)| tail.to_string())
    else {
        return;
    };
    if let Ok(dir) = std::fs::read_dir(folder()) {
        for f in dir.flatten() {
            if f.file_name().to_string_lossy().ends_with(&tail) {
                let _ = std::fs::remove_file(f.path());
            }
        }
    }
}

/// The icon as it is kept: from the file if there is one, else made (and kept).
fn make(id: &str, size: usize) -> Option<Image> {
    let path = file(id, size);
    let fresh = std::fs::metadata(&path)
        .and_then(|m| m.modified())
        .is_ok_and(|t| SystemTime::now().duration_since(t).unwrap_or_default() < STALE);
    if fresh
        && let Ok(px) = std::fs::read(&path)
        && px.len() == size * size * 4
    {
        return Some(Image {
            w: size,
            h: size,
            px,
        });
    }
    let mut img = Image {
        w: size,
        h: size,
        px: icon::load(id, size as u32).ok()?,
    };
    // Windows gives premultiplied pixels; the finishing wants them straight.
    for p in img.px.as_chunks_mut::<4>().0 {
        let a = p[3] as u32;
        if a > 0 && a < 255 {
            for c in &mut p[..3] {
                *c = ((*c as u32 * 255 + a / 2) / a).min(255) as u8;
            }
        }
    }
    // A picture the user chose is taken as it is.
    let chosen = crate::custom::icon_of(id).is_some();
    let mut img = icon::finish(if chosen { img } else { icon::sharper(img, id) });
    premultiply(&mut img);
    if std::fs::create_dir_all(folder()).is_ok() {
        let tmp = path.with_extension("tmp");
        if std::fs::write(&tmp, &img.px).is_ok() {
            let _ = std::fs::rename(&tmp, &path);
        }
    }
    Some(img)
}

fn thread_start() {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        // The screen comes first.
        let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL);
    }
}

fn spawn(window: isize) {
    static STARTED: OnceLock<()> = OnceLock::new();
    STARTED.get_or_init(|| {
        let _ = std::thread::Builder::new()
            .name("launchpad-icones".into())
            .stack_size(512 * 1024)
            .spawn(move || {
                thread_start();
                let w = work();
                loop {
                    let next = {
                        let mut q = w.queue.lock().unwrap();
                        while q.is_empty() {
                            q = w.wake.wait(q).unwrap();
                        }
                        q.pop_front()
                    };
                    let Some((id, size)) = next else { continue };
                    let img = make(&id, size);
                    let ready = Box::new(Ready { id, size, img });
                    let hwnd = HWND(window as *mut _);
                    let ptr = Box::into_raw(ready);
                    // If the window is gone the message is not delivered: the box is not lost.
                    if unsafe {
                        PostMessageW(Some(hwnd), crate::WM_ICON, WPARAM(0), LPARAM(ptr as isize))
                    }
                    .is_err()
                    {
                        drop(unsafe { Box::from_raw(ptr) });
                    }
                }
            });
    });
}

/// Icons to make, the ones for the screen first (`urgent`) or after the others.
pub fn want(window: isize, wanted: Vec<(String, usize)>, urgent: bool) {
    if wanted.is_empty() {
        return;
    }
    spawn(window);
    let w = work();
    {
        let mut q = w.queue.lock().unwrap();
        if urgent {
            for item in wanted.into_iter().rev() {
                q.push_front(item);
            }
        } else {
            q.extend(wanted);
        }
    }
    w.wake.notify_one();
}

/// The Launchpad closed: what was not made yet is not needed.
pub fn forget() {
    work().queue.lock().unwrap().clear();
}

/// Makes the icons of every app a little after Kraken starts, one at a time and without hurry,
/// so the first opening already finds them in the files. It runs once and ends.
pub fn warm(size: usize) {
    let _ = std::thread::Builder::new()
        .name("launchpad-aquecer".into())
        .stack_size(512 * 1024)
        .spawn(move || {
            // Kraken is starting: the desktop comes first.
            std::thread::sleep(Duration::from_secs(25));
            thread_start();
            // A folder of an older version of this change is not used any more.
            let _ = std::fs::remove_dir_all(kraken_core::log::data_dir().join("icones-2"));
            // Files that are no longer believed go away.
            if let Ok(dir) = std::fs::read_dir(folder()) {
                for f in dir.flatten() {
                    let other_style = !f.file_name().to_string_lossy().starts_with(STYLE);
                    let old = f.metadata().and_then(|m| m.modified()).is_ok_and(|t| {
                        SystemTime::now().duration_since(t).unwrap_or_default() > STALE
                    });
                    if old || other_style {
                        let _ = std::fs::remove_file(f.path());
                    }
                }
            }
            for app in crate::apps::installed() {
                if !file(&app.id, size).exists() {
                    let _ = make(&app.id, size);
                    std::thread::sleep(Duration::from_millis(40));
                }
            }
        });
}
