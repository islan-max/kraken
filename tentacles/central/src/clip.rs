//! What was copied: the last texts and pictures, kept in memory only and lost when Kraken
//! closes. Only the ones that the person pins are written, locked by Windows with the account of
//! the person. Windows says by a message when the clipboard changes, so nothing runs while
//! nothing is copied. Whatever a program marks as not to be kept (the password managers do) is
//! not kept either. A thread does the work: the program that copied may take long to answer.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use kraken_core::info;
use kraken_core::win::WideStr;
use windows::Win32::Foundation::{HANDLE, HGLOBAL, HLOCAL, HWND, LPARAM, LocalFree, WPARAM};
use windows::Win32::Security::Cryptography::{
    CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
};
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, GetClipboardSequenceNumber,
    IsClipboardFormatAvailable, OpenClipboard, RegisterClipboardFormatW, SetClipboardData,
};
use windows::Win32::System::Memory::{
    GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock,
};
use windows::Win32::System::Ole::{CF_DIB, CF_UNICODETEXT};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;
use windows::core::PCWSTR;

use crate::join::Secret;
use crate::picture::Shot;
use crate::{WM_CLIP, reader};

/// How many are kept besides the pinned ones, and how long a text may be, in letters.
const KEEP: usize = 10;
const LONG: usize = 50_000;
/// How much all the pictures may take, as PNG. The oldest leave first; one that is larger than
/// this alone is not kept.
const PICTURES: usize = 6 * 1024 * 1024;
/// A picture larger than this in the clipboard (more than an 8K screen) is not even opened.
const HUGE: usize = 140 * 1024 * 1024;

#[derive(Clone, PartialEq, Debug)]
pub enum What {
    Text(Arc<str>),
    Picture(Arc<Shot>),
}

#[derive(Clone, PartialEq, Debug)]
pub struct Clip {
    pub what: What,
    pub pinned: bool,
}

impl Clip {
    fn weight(&self) -> usize {
        match &self.what {
            What::Text(_) => 0,
            What::Picture(s) => s.png.len(),
        }
    }
}

/// The pinned ones first, then the others from the newest.
static LIST: Mutex<Vec<Clip>> = Mutex::new(Vec::new());
/// One at a time with the clipboard, and the number of the last change already seen: what is put
/// back from here also makes Windows tell that something was copied.
static SEEN: Mutex<u32> = Mutex::new(0);
/// The next picture is only to be read.
static TO_READ: AtomicBool = AtomicBool::new(false);
/// One at a time with the file of the pinned ones: the last to write is the last to have looked.
static FILE: Mutex<()> = Mutex::new(());

fn hold<T>(m: &'static Mutex<T>) -> MutexGuard<'static, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// What `WM_CLIP` says: the list changed, or how the reading of the screen went.
pub const CHANGED: usize = 0;
pub const READ: usize = 1;
pub const NOTHING_TO_READ: usize = 2;
/// A text to put in the field of the password is waiting in [`pasted`].
pub const PASTED: usize = 3;

pub fn list() -> Vec<Clip> {
    hold(&LIST).clone()
}

/// The pinned ones stay: they were kept on purpose.
pub fn clear() {
    hold(&LIST).retain(|c| c.pinned);
}

fn thread(notify: HWND, work: impl FnOnce(HWND) -> Option<usize> + Send + 'static) {
    let tell = notify.0 as isize;
    let _ = std::thread::Builder::new()
        .name("central-copiados".into())
        .spawn(move || unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            let notify = HWND(tell as *mut _);
            if let Some(what) = work(notify) {
                let _ = PostMessageW(Some(notify), WM_CLIP, WPARAM(what), LPARAM(0));
            }
            CoUninitialize();
        });
}

/// Brings back the pinned ones of the last time.
pub fn start(notify: HWND) {
    thread(notify, |_| {
        let _one = hold(&FILE);
        let mut old = load(&file());
        let mut l = hold(&LIST);
        // Something may have been copied meanwhile: it goes after them.
        old.retain(|c| !l.iter().any(|o| o.what == c.what));
        l.splice(0..0, old);
        Some(CHANGED)
    });
}

/// The clipboard changed.
pub fn changed(notify: HWND) {
    thread(notify, |notify| {
        let mut seen = hold(&SEEN);
        let now = unsafe { GetClipboardSequenceNumber() };
        if *seen == now {
            return None;
        }
        *seen = now;
        let what = match look()? {
            Raw::Text(t) => What::Text(kept_text(&t)?),
            Raw::Png(p) => What::Picture(Arc::new(Shot::of_png(p).ok()?)),
            Raw::Dib(d) => What::Picture(Arc::new(Shot::of_dib(&d).ok()?)),
        };
        if let What::Picture(shot) = &what
            && TO_READ.swap(false, Ordering::Relaxed)
        {
            let Some(text) = reader::read(shot) else {
                return Some(NOTHING_TO_READ);
            };
            let what = What::Text(text.as_str().into());
            let copied = put_now(notify, &what);
            *seen = unsafe { GetClipboardSequenceNumber() };
            remember(what);
            return Some(if copied { READ } else { CHANGED });
        }
        remember(what);
        Some(CHANGED)
    });
}

/// The next picture is a piece of the screen to be read, not to be kept.
pub fn read_next() {
    TO_READ.store(true, Ordering::Relaxed);
}

pub fn read_no_more() {
    TO_READ.store(false, Ordering::Relaxed);
}

static TO_WRITE: Mutex<Option<Secret>> = Mutex::new(None);

/// The text to put in the field of the password. The marks of the password managers do not
/// matter here: this is the person using it, not a history, and it is not kept.
pub fn paste(notify: HWND) {
    thread(notify, |_| {
        let _one = hold(&SEEN);
        let raw = {
            let _open = Clipboard::open(None)?;
            bytes(CF_UNICODETEXT.0 as u32)?
        };
        let mut s = Secret::new();
        s.extend(letters(&raw).take_while(|c| !matches!(c, '\r' | '\n')));
        *hold(&TO_WRITE) = Some(s);
        Some(PASTED)
    });
}

pub fn pasted() -> Option<Secret> {
    hold(&TO_WRITE).take()
}

/// Puts one back on the clipboard, to paste it.
pub fn put(notify: HWND, what: What) {
    thread(notify, move |notify| {
        let mut seen = hold(&SEEN);
        if !put_now(notify, &what) {
            info!("central: outro programa está usando a área de transferência");
            return None;
        }
        *seen = unsafe { GetClipboardSequenceNumber() };
        remember(what);
        Some(CHANGED)
    });
}

/// Keeps one for good, or lets it go back among the others.
pub fn pin(notify: HWND, what: &What) {
    let known = {
        let mut l = hold(&LIST);
        let at = l.iter().position(|c| c.what == *what);
        if let Some(i) = at {
            let mut c = l.remove(i);
            c.pinned = !c.pinned;
            // To the end of the pinned ones, which is also the start of the others.
            let at = l.iter().filter(|c| c.pinned).count();
            l.insert(at, c);
            tidy(&mut l);
        }
        at.is_some()
    };
    if known {
        thread(notify, |_| {
            let _one = hold(&FILE);
            let pinned: Vec<Clip> = list().into_iter().filter(|c| c.pinned).collect();
            if !save(&file(), &pinned) {
                info!("central: não consegui guardar os copiados fixados");
            }
            None
        });
    }
}

/// To the front of the ones that are not pinned; a copy of the same only moves it.
fn remember(what: What) {
    let mut l = hold(&LIST);
    if l.iter().any(|c| c.pinned && c.what == what) {
        return;
    }
    l.retain(|c| c.what != what);
    let at = l.iter().filter(|c| c.pinned).count();
    l.insert(
        at,
        Clip {
            what,
            pinned: false,
        },
    );
    tidy(&mut l);
}

/// Past the limits, the oldest that are not pinned leave.
fn tidy(l: &mut Vec<Clip>) {
    let pinned = l.iter().filter(|c| c.pinned).count();
    l.truncate(pinned + KEEP);
    let mut weight: usize = l.iter().map(Clip::weight).sum();
    while weight > PICTURES {
        let Some(i) = l.iter().rposition(|c| !c.pinned && c.weight() > 0) else {
            break;
        };
        weight -= l.remove(i).weight();
    }
}

/// Whole or not at all: a text put back with its end missing would be worse than none.
fn kept_text(text: &str) -> Option<Arc<str>> {
    (!text.trim().is_empty() && text.chars().count() <= LONG).then(|| text.into())
}

// ---------------------------------------------------------------- the clipboard

enum Raw {
    Text(String),
    Png(Vec<u8>),
    Dib(Vec<u8>),
}

struct Clipboard;

impl Clipboard {
    /// Another program may have it open for a moment.
    fn open(owner: Option<HWND>) -> Option<Self> {
        for i in 0..6 {
            if i > 0 {
                std::thread::sleep(Duration::from_millis(30));
            }
            if unsafe { OpenClipboard(owner) }.is_ok() {
                return Some(Clipboard);
            }
        }
        None
    }
}

impl Drop for Clipboard {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseClipboard();
        }
    }
}

fn format(name: &str) -> u32 {
    unsafe { RegisterClipboardFormatW(WideStr::new(name).pcwstr()) }
}

fn has(format: u32) -> bool {
    format != 0 && unsafe { IsClipboardFormatAvailable(format) }.is_ok()
}

fn bytes(format: u32) -> Option<Vec<u8>> {
    unsafe {
        let g = HGLOBAL(GetClipboardData(format).ok()?.0);
        let size = GlobalSize(g);
        if size > HUGE {
            return None;
        }
        let p = GlobalLock(g) as *const u8;
        if p.is_null() {
            return None;
        }
        let out = std::slice::from_raw_parts(p, size).to_vec();
        let _ = GlobalUnlock(g);
        Some(out)
    }
}

/// The text of `CF_UNICODETEXT`, up to the zero at its end.
fn letters(raw: &[u8]) -> impl Iterator<Item = char> {
    let wide = raw
        .as_chunks::<2>()
        .0
        .iter()
        .map(|b| u16::from_le_bytes(*b));
    char::decode_utf16(wide.take_while(|c| *c != 0)).map(|c| c.unwrap_or('\u{fffd}'))
}

/// What is there, unless whoever copied it asked for it not to be kept: the password managers
/// do, with one of these two marks that Windows itself respects.
fn look() -> Option<Raw> {
    let _open = Clipboard::open(None)?;
    if has(format("ExcludeClipboardContentFromMonitorProcessing")) {
        return None;
    }
    let history = format("CanIncludeInClipboardHistory");
    if has(history) && bytes(history).is_some_and(|b| b.iter().take(4).all(|b| *b == 0)) {
        return None;
    }
    // A sheet copies its cells as a text and also as a picture: the text is what matters.
    if has(CF_UNICODETEXT.0 as u32) {
        let raw = bytes(CF_UNICODETEXT.0 as u32)?;
        return Some(Raw::Text(letters(&raw).collect()));
    }
    let png = format("PNG");
    if has(png)
        && let Some(b) = bytes(png)
    {
        return Some(Raw::Png(b));
    }
    if has(CF_DIB.0 as u32) {
        return bytes(CF_DIB.0 as u32).map(Raw::Dib);
    }
    None
}

fn put_now(owner: HWND, what: &What) -> bool {
    // Made before the clipboard is opened: the other programs wait while it is.
    let all: Vec<(u32, Vec<u8>)> = match what {
        What::Text(t) => {
            let wide = t.encode_utf16().chain(Some(0));
            vec![(
                CF_UNICODETEXT.0 as u32,
                wide.flat_map(u16::to_le_bytes).collect(),
            )]
        }
        What::Picture(s) => {
            let Ok(dib) = s.dib() else { return false };
            vec![(format("PNG"), s.png.clone()), (CF_DIB.0 as u32, dib)]
        }
    };
    let Some(_open) = Clipboard::open(Some(owner)) else {
        return false;
    };
    unsafe {
        if EmptyClipboard().is_err() {
            return false;
        }
        all.iter().all(|(format, data)| {
            let Ok(g) = GlobalAlloc(GMEM_MOVEABLE, data.len()) else {
                return false;
            };
            let p = GlobalLock(g) as *mut u8;
            if p.is_null() {
                return false;
            }
            std::ptr::copy_nonoverlapping(data.as_ptr(), p, data.len());
            let _ = GlobalUnlock(g);
            SetClipboardData(*format, Some(HANDLE(g.0))).is_ok()
        })
    }
}

// ---------------------------------------------------------------- the pinned ones in a file

fn file() -> PathBuf {
    kraken_core::log::data_dir().join("central-fixados.dat")
}

/// One after the other: T or P, how many bytes, and them.
fn save(file: &Path, pinned: &[Clip]) -> bool {
    if pinned.is_empty() {
        return std::fs::remove_file(file).is_ok() || !file.exists();
    }
    let mut plain = Vec::new();
    for c in pinned {
        let (kind, data) = match &c.what {
            What::Text(t) => (b'T', t.as_bytes()),
            What::Picture(s) => (b'P', s.png.as_slice()),
        };
        plain.push(kind);
        plain.extend_from_slice(&(data.len() as u32).to_le_bytes());
        plain.extend_from_slice(data);
    }
    // First beside it: a PC that turns off half way does not lose the ones of before.
    let new = file.with_extension("novo");
    lock(&plain, true).is_some_and(|locked| {
        std::fs::write(&new, locked).is_ok() && std::fs::rename(&new, file).is_ok()
    })
}

fn load(file: &Path) -> Vec<Clip> {
    let mut out = Vec::new();
    let Some(plain) = std::fs::read(file).ok().and_then(|f| lock(&f, false)) else {
        return out;
    };
    let mut rest = plain.as_slice();
    while let Some((head, more)) = rest.split_at_checked(5) {
        let len = u32::from_le_bytes([head[1], head[2], head[3], head[4]]) as usize;
        let Some((data, next)) = more.split_at_checked(len) else {
            break;
        };
        rest = next;
        let what = match head[0] {
            b'T' => std::str::from_utf8(data).ok().map(|t| What::Text(t.into())),
            _ => Shot::of_png(data.to_vec())
                .ok()
                .map(|s| What::Picture(Arc::new(s))),
        };
        out.extend(what.map(|what| Clip { what, pinned: true }));
    }
    out
}

/// Locks (or opens) with the account of the person in Windows: another account, or the file
/// taken to another PC, gets nothing.
fn lock(data: &[u8], close: bool) -> Option<Vec<u8>> {
    let from = CRYPT_INTEGER_BLOB {
        cbData: data.len() as u32,
        pbData: data.as_ptr() as *mut u8,
    };
    let mut to = CRYPT_INTEGER_BLOB::default();
    unsafe {
        let quiet = CRYPTPROTECT_UI_FORBIDDEN;
        if close {
            CryptProtectData(&from, PCWSTR::null(), None, None, None, quiet, &mut to)
        } else {
            CryptUnprotectData(&from, None, None, None, None, quiet, &mut to)
        }
        .ok()?;
        let out = std::slice::from_raw_parts(to.pbData, to.cbData as usize).to_vec();
        LocalFree(Some(HLOCAL(to.pbData.cast())));
        Some(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The list is one for the whole program, and the tests run at the same time.
    static ONE: Mutex<()> = Mutex::new(());

    fn text(t: &str) -> What {
        What::Text(t.into())
    }

    fn picture(blue: u8) -> What {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        }
        let dib = crate::picture::tests::dib([blue, 0, 0, 255]);
        What::Picture(Arc::new(Shot::of_dib(&dib).unwrap()))
    }

    fn empty() -> MutexGuard<'static, ()> {
        let g = hold(&ONE);
        hold(&LIST).clear();
        g
    }

    #[test]
    fn the_last_ones_are_kept_the_newest_first_without_repeats() {
        let _one = empty();
        for i in 0..12 {
            remember(text(&format!("texto {i}")));
        }
        remember(text("texto 5"));
        let l = list();
        assert_eq!(l.len(), KEEP);
        assert_eq!(l[0].what, text("texto 5"));
        assert_eq!(l.iter().filter(|c| c.what == text("texto 5")).count(), 1);
        assert!(!l.iter().any(|c| c.what == text("texto 0")));
    }

    #[test]
    fn a_text_is_kept_whole_or_not_at_all() {
        assert!(kept_text("   ").is_none());
        assert!(kept_text("").is_none());
        let long = "ç".repeat(LONG);
        assert_eq!(kept_text(&long).as_deref(), Some(long.as_str()));
        assert!(kept_text(&format!("{long}ç")).is_none());
    }

    #[test]
    fn the_pinned_ones_stay_on_top_and_survive_the_clearing() {
        let _one = empty();
        for i in 0..4 {
            remember(text(&format!("texto {i}")));
        }
        hold(&LIST)[3].pinned = true;
        let c = hold(&LIST).remove(3);
        hold(&LIST).insert(0, c);
        for i in 10..30 {
            remember(text(&format!("texto {i}")));
        }
        // Copied again, it does not turn into a second one.
        remember(text("texto 0"));
        let l = list();
        assert_eq!(l.len(), KEEP + 1);
        assert!(l[0].pinned && l[0].what == text("texto 0"));
        assert_eq!(l[1].what, text("texto 29"));
        clear();
        assert_eq!(list().len(), 1);
    }

    #[test]
    fn the_pictures_have_a_limit_of_their_own() {
        let weight = |n: usize| {
            let What::Picture(s) = picture(n as u8) else {
                unreachable!()
            };
            let mut shot = Arc::into_inner(s).unwrap();
            shot.png = vec![0; PICTURES / 3 + n];
            Clip {
                what: What::Picture(Arc::new(shot)),
                pinned: false,
            }
        };
        let mut l = vec![weight(1), weight(2), weight(3), weight(4)];
        l[3].pinned = true;
        l.rotate_right(1);
        l.push(Clip {
            what: text("fica"),
            pinned: false,
        });
        tidy(&mut l);
        // The oldest ones leave, never a pinned one nor a text.
        assert_eq!(l.len(), 3);
        assert!(l[0].pinned);
        assert_eq!(l[2].what, text("fica"));
    }

    #[test]
    fn the_pinned_ones_come_back_from_a_file_that_cannot_be_read() {
        let at = std::env::temp_dir().join("kraken-central-fixados-teste.dat");
        let pinned: Vec<Clip> = [text("um texto fixado"), picture(9)]
            .into_iter()
            .map(|what| Clip { what, pinned: true })
            .collect();
        assert!(save(&at, &pinned));
        let raw = std::fs::read(&at).unwrap();
        assert!(!raw.windows(5).any(|w| w == b"texto"));
        assert_eq!(load(&at), pinned);
        // Nothing pinned, no file; and a broken one is only an empty list.
        assert!(save(&at, &[]) && !at.exists());
        assert!(load(&at).is_empty());
        std::fs::write(&at, b"lixo").unwrap();
        assert!(load(&at).is_empty());
        let _ = std::fs::remove_file(&at);
    }

    /// Copies a made up picture and text for real, in a place of Windows made only for this: it
    /// has a clipboard of its own, so what the person copied is never touched.
    #[test]
    #[ignore = "tira o programa do teste da tela de vez: roda sozinho"]
    fn what_is_put_on_the_clipboard_comes_back_from_it() {
        use windows::Win32::System::StationsAndDesktops::{
            CreateDesktopW, CreateWindowStationW, DESKTOP_CONTROL_FLAGS, GetProcessWindowStation,
            GetUserObjectInformationW, SetProcessWindowStation, SetThreadDesktop, UOI_NAME,
        };
        use windows::Win32::UI::WindowsAndMessaging::{
            CreateWindowExW, HWND_MESSAGE, MSG, PM_REMOVE, PeekMessageW,
        };
        const ALL: u32 = 0x1000_0000;
        let _one = empty();
        let place = move || unsafe {
            let desktop = CreateDesktopW(
                WideStr::new("teste").pcwstr(),
                PCWSTR::null(),
                None,
                DESKTOP_CONTROL_FLAGS(0),
                ALL,
                None,
            )
            .unwrap();
            SetThreadDesktop(desktop).unwrap();
        };
        // In a new thread: one that already has a window cannot change places.
        std::thread::spawn(move || {
            unsafe {
                let station = CreateWindowStationW(PCWSTR::null(), 0, ALL, None).unwrap();
                SetProcessWindowStation(station).unwrap();
            }
            place();
            // It has to be another place, never the one of the screen.
            let mut name = [0u16; 64];
            unsafe {
                let here = HANDLE(GetProcessWindowStation().unwrap().0);
                let (at, size) = (name.as_mut_ptr().cast(), size_of_val(&name) as u32);
                GetUserObjectInformationW(here, UOI_NAME, Some(at), size, None).unwrap();
            }
            let name = kraken_core::win::from_wide(&name);
            assert!(name.starts_with("Service-"), "{name}");
            let owner = unsafe {
                CreateWindowExW(
                    Default::default(),
                    WideStr::new("STATIC").pcwstr(),
                    PCWSTR::null(),
                    Default::default(),
                    0,
                    0,
                    0,
                    0,
                    Some(HWND_MESSAGE),
                    None,
                    None,
                    None,
                )
            }
            .unwrap();
            let p = picture(77);
            // It lives on after the test: what the last one left leaves first.
            {
                let _open = Clipboard::open(Some(owner)).unwrap();
                unsafe { EmptyClipboard().unwrap() };
            }
            assert!(look().is_none());
            assert!(put_now(owner, &p));
            let Some(Raw::Png(png)) = look() else {
                panic!("sem a imagem")
            };
            assert_eq!(What::Picture(Arc::new(Shot::of_png(png).unwrap())), p);
            // The other way in, the one that every program understands.
            let dib = {
                let _open = Clipboard::open(None).unwrap();
                bytes(CF_DIB.0 as u32).unwrap()
            };
            let What::Picture(s) = &p else { unreachable!() };
            let again = Shot::of_dib(&dib).unwrap();
            assert_eq!(again.pixels(99).unwrap(), s.pixels(99).unwrap());
            // From another thread, as it is done for real: the window is not of it.
            let to = owner.0 as isize;
            let worked = std::thread::spawn(move || {
                place();
                put_now(HWND(to as *mut _), &text("olá, çã"))
            });
            // Windows tells the window that what it had was taken: like the real one, it answers.
            let mut msg = MSG::default();
            while !worked.is_finished() {
                unsafe {
                    let _ = PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE);
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            assert!(worked.join().unwrap());
            assert!(matches!(look(), Some(Raw::Text(t)) if t == "olá, çã"));
            // What a password manager marks is not even looked at.
            for (mark, seen) in [
                (
                    ("ExcludeClipboardContentFromMonitorProcessing", 0u32),
                    false,
                ),
                (("CanIncludeInClipboardHistory", 0), false),
                (("CanIncludeInClipboardHistory", 1), true),
            ] {
                assert!(put_now(owner, &text("segredo inventado")));
                unsafe {
                    let _open = Clipboard::open(Some(owner)).unwrap();
                    let g = GlobalAlloc(GMEM_MOVEABLE, 4).unwrap();
                    (GlobalLock(g) as *mut u32).write(mark.1);
                    let _ = GlobalUnlock(g);
                    SetClipboardData(format(mark.0), Some(HANDLE(g.0))).unwrap();
                }
                assert_eq!(look().is_some(), seen, "{mark:?}");
            }
        })
        .join()
        .unwrap();
    }
}
