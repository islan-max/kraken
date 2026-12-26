//! The notifications that Windows keeps, read for the panel. A thread exists only while the panel
//! is open: it reads the list once, then sleeps until Windows says that the list changed (the
//! same inner channel that the island follows), reads again and tells the window. Nothing is
//! kept: the list of Windows is the history. Taking one away asks Windows to do it.

use std::collections::HashMap;
use std::ffi::{CString, c_void};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use kraken_core::info;
use kraken_core::win::WideStr;
use windows::UI::Notifications::Management::{
    UserNotificationListener, UserNotificationListenerAccessStatus,
};
use windows::UI::Notifications::{NotificationKinds, UserNotification};
use windows::Win32::Foundation::{FILETIME, HMODULE, HWND, LPARAM, SIZE, SYSTEMTIME, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAP, BITMAPINFO, BITMAPINFOHEADER, DIB_RGB_COLORS, DeleteObject, GetDC, GetDIBits,
    GetObjectW, HGDIOBJ, ReleaseDC,
};
use windows::Win32::Storage::FileSystem::FileTimeToLocalFileTime;
use windows::Win32::System::Com::{
    CLSCTX_LOCAL_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize,
};
use windows::Win32::System::LibraryLoader::{
    GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW,
};
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_READ, RRF_RT_REG_QWORD, RegCloseKey, RegEnumKeyExW, RegGetValueW,
    RegOpenKeyExW,
};
use windows::Win32::System::Time::FileTimeToSystemTime;
use windows::Win32::UI::Shell::{
    AO_NONE, ApplicationActivationManager, IApplicationActivationManager, IShellItemImageFactory,
    SHCreateItemFromParsingName, SIIGBF_BIGGERSIZEOK, SIIGBF_ICONONLY,
};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;
use windows::core::{PCSTR, PWSTR};
use windows_core::{HRESULT, Result};

use crate::WM_NOTES;

/// What the app draws as its icon, and how much of the panel it takes.
pub const ICON: u32 = 96;

/// BGRA, premultiplied, as the drawing wants it.
pub struct Icon {
    pub px: Vec<u8>,
    pub id: u64,
}

impl PartialEq for Icon {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
    }
}

impl std::fmt::Debug for Icon {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Icon({:x})", self.id)
    }
}

#[derive(Clone, PartialEq, Debug)]
pub struct Note {
    /// The number that Windows gives it; the way to take it away.
    pub id: u32,
    pub title: String,
    pub text: String,
    /// "14:05", or the day when it is not from today.
    pub time: String,
    /// When it came, to sort.
    pub when: i64,
}

/// One app and what it sent, the newest first.
#[derive(Clone, PartialEq, Debug)]
pub struct Group {
    /// The name that Windows knows the app by: it opens the app.
    pub aumid: String,
    pub app: String,
    /// BGR.
    pub colour: [u8; 3],
    pub icon: Option<Arc<Icon>>,
    pub notes: Vec<Note>,
}

enum Order {
    /// Windows says that the list changed, or the panel asks to read it.
    Read,
    Remove(Vec<u32>),
    Open(String),
    Quit,
}

/// Static, because a late call of Windows may come after the panel is gone.
static BELL: Mutex<Option<Sender<Order>>> = Mutex::new(None);
/// Which opening owns the bell.
static OPENING: AtomicU64 = AtomicU64::new(0);

const PUBLISHED: u64 = 0x0D83_063E_A3BD_0035;
const LIST: u64 = 0x0D83_063E_A3BC_1035;

type Heard =
    unsafe extern "system" fn(u64, u32, *const c_void, *const c_void, *const c_void, u32) -> i32;
type Subscribe = unsafe extern "system" fn(
    *mut *mut c_void,
    u64,
    u32,
    Heard,
    *const c_void,
    *const c_void,
    u32,
    u32,
) -> i32;
type Unsubscribe = unsafe extern "system" fn(*mut c_void) -> i32;

unsafe extern "system" fn heard(
    _: u64,
    _: u32,
    _: *const c_void,
    _: *const c_void,
    _: *const c_void,
    _: u32,
) -> i32 {
    if let Some(b) = &*BELL.lock().unwrap_or_else(|e| e.into_inner()) {
        let _ = b.send(Order::Read);
    }
    0
}

/// The thread, as the window sees it.
pub struct Notify {
    orders: Sender<Order>,
    opening: u64,
    pub found: Arc<Mutex<Option<Vec<Group>>>>,
}

impl Notify {
    pub fn start(notify: HWND) -> Self {
        let (orders, inbox) = channel();
        let opening = OPENING.fetch_add(1, Ordering::SeqCst) + 1;
        *BELL.lock().unwrap_or_else(|e| e.into_inner()) = Some(orders.clone());
        let found = Arc::new(Mutex::new(None));
        let (shared, tell) = (found.clone(), notify.0 as isize);
        let _ = std::thread::Builder::new()
            .name("central-notificacoes".into())
            .spawn(move || {
                unsafe {
                    let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
                }
                if let Err(e) = follow(&inbox, &shared, tell) {
                    info!("central: sem as notificações ({e})");
                }
                unsafe { CoUninitialize() };
            });
        let _ = orders.send(Order::Read);
        Notify {
            orders,
            opening,
            found,
        }
    }

    pub fn remove(&self, ids: Vec<u32>) {
        let _ = self.orders.send(Order::Remove(ids));
    }

    /// Opens the app, by the name that Windows knows it by.
    pub fn open(&self, aumid: &str) {
        let _ = self.orders.send(Order::Open(aumid.to_string()));
    }
}

impl Drop for Notify {
    fn drop(&mut self) {
        let _ = self.orders.send(Order::Quit);
        // Only if it is still ours: a quick reopening has put another one there.
        if OPENING.load(Ordering::SeqCst) == self.opening {
            *BELL.lock().unwrap_or_else(|e| e.into_inner()) = None;
        }
    }
}

fn library(name: &str) -> Option<HMODULE> {
    let name = WideStr::new(name);
    unsafe { LoadLibraryExW(name.pcwstr(), None, LOAD_LIBRARY_SEARCH_SYSTEM32) }.ok()
}

/// A function by its name; `T` has to be its type.
unsafe fn function<T: Copy>(lib: HMODULE, name: &str) -> Option<T> {
    const { assert!(size_of::<T>() == size_of::<usize>()) };
    let name = CString::new(name).ok()?;
    unsafe {
        let f = GetProcAddress(lib, PCSTR(name.as_ptr() as *const u8))?;
        Some(std::mem::transmute_copy(&f))
    }
}

struct Channel(Vec<*mut c_void>, Unsubscribe);

impl Channel {
    fn open() -> Option<Self> {
        unsafe {
            let ntdll = library("ntdll.dll")?;
            let add: Subscribe = function(ntdll, "RtlSubscribeWnfStateChangeNotification")?;
            let gone: Unsubscribe = function(ntdll, "RtlUnsubscribeWnfStateChangeNotification")?;
            let mut all = Channel(Vec::new(), gone);
            for name in [PUBLISHED, LIST] {
                let mut s = std::ptr::null_mut();
                let nothing = std::ptr::null();
                if add(&mut s, name, 0, heard, nothing, nothing, 0, 0) < 0 {
                    return None;
                }
                all.0.push(s);
            }
            Some(all)
        }
    }
}

impl Drop for Channel {
    fn drop(&mut self) {
        for s in &self.0 {
            unsafe { (self.1)(*s) };
        }
    }
}

/// Several words come together for each notification.
const SETTLE: Duration = Duration::from_millis(40);

fn follow(inbox: &Receiver<Order>, found: &Mutex<Option<Vec<Group>>>, tell: isize) -> Result<()> {
    let listener = UserNotificationListener::Current()?;
    if listener.GetAccessStatus()? != UserNotificationListenerAccessStatus::Allowed
        && listener.RequestAccessAsync()?.join()? != UserNotificationListenerAccessStatus::Allowed
    {
        info!("central: o Windows não deixou ler as notificações");
        *found.lock().unwrap_or_else(|e| e.into_inner()) = Some(Vec::new());
        return Ok(());
    }
    // Asked for before the first reading, so that nothing is lost in between.
    let _channel = Channel::open();
    if _channel.is_none() {
        info!("central: este Windows não avisa das notificações; só lê ao abrir");
    }
    let mut icons: HashMap<String, Option<Arc<Icon>>> = HashMap::new();
    loop {
        // Blocks until there is something to do: no clock.
        let Ok(mut order) = inbox.recv() else {
            return Ok(());
        };
        let mut read = false;
        loop {
            match order {
                Order::Read => read = true,
                Order::Remove(ids) => {
                    for id in ids {
                        let _ = listener.RemoveNotification(id);
                    }
                    read = true;
                }
                Order::Open(aumid) => activate(&aumid),
                Order::Quit => return Ok(()),
            }
            match inbox.recv_timeout(SETTLE) {
                Ok(next) => order = next,
                Err(RecvTimeoutError::Timeout) => break,
                Err(RecvTimeoutError::Disconnected) => return Ok(()),
            }
        }
        if read {
            let groups = list(&listener, &mut icons)?;
            *found.lock().unwrap_or_else(|e| e.into_inner()) = Some(groups);
            unsafe {
                let _ = PostMessageW(Some(HWND(tell as *mut _)), WM_NOTES, WPARAM(0), LPARAM(0));
            }
        }
    }
}

fn activate(aumid: &str) {
    unsafe {
        let Ok(manager) = CoCreateInstance::<_, IApplicationActivationManager>(
            &ApplicationActivationManager,
            None,
            CLSCTX_LOCAL_SERVER,
        ) else {
            return;
        };
        let id = WideStr::new(aumid);
        let _ = manager.ActivateApplication(id.pcwstr(), windows::core::PCWSTR::null(), AO_NONE);
    }
}

fn list(
    listener: &UserNotificationListener,
    icons: &mut HashMap<String, Option<Arc<Icon>>>,
) -> Result<Vec<Group>> {
    let all = listener
        .GetNotificationsAsync(NotificationKinds::Toast)?
        .join()?;
    let mut groups: Vec<Group> = Vec::new();
    for n in all {
        let Ok((aumid, app, note)) = read(&n) else {
            continue;
        };
        match groups.iter_mut().find(|g| g.aumid == aumid) {
            Some(g) => g.notes.push(note),
            None => {
                let icon = icons
                    .entry(aumid.clone())
                    .or_insert_with(|| icon(&aumid).ok())
                    .clone();
                let colour = icon.as_ref().map_or(FALLBACK, |i| colour(&i.px));
                groups.push(Group {
                    aumid,
                    app,
                    colour,
                    icon,
                    notes: vec![note],
                });
            }
        }
    }
    for g in &mut groups {
        g.notes.sort_by_key(|n| std::cmp::Reverse(n.when));
    }
    groups.sort_by_key(|g| std::cmp::Reverse(g.notes[0].when));
    Ok(groups)
}

fn read(n: &UserNotification) -> Result<(String, String, Note)> {
    let app = n.AppInfo()?;
    let aumid = app.AppUserModelId()?.to_string_lossy();
    let name = app.DisplayInfo()?.DisplayName()?.to_string_lossy();
    let mut lines = Vec::new();
    for b in n.Notification()?.Visual()?.Bindings()? {
        for t in b.GetTextElements()? {
            let line = one_line(&t.Text()?.to_string_lossy());
            if !line.is_empty() {
                lines.push(line);
            }
        }
        if !lines.is_empty() {
            break;
        }
    }
    let title = if lines.is_empty() {
        name.clone()
    } else {
        lines.remove(0)
    };
    let when = n.CreationTime()?.universal_time;
    Ok((
        aumid,
        name,
        Note {
            id: n.Id()?,
            title,
            text: lines.join(" "),
            time: clock(when),
            when,
        },
    ))
}

fn one_line(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// "14:05" for today, "17/12" for another day. `utc` is a FILETIME.
fn clock(utc: i64) -> String {
    let split = |t: i64| -> Option<SYSTEMTIME> {
        let from = FILETIME {
            dwLowDateTime: t as u32,
            dwHighDateTime: (t >> 32) as u32,
        };
        let mut local = FILETIME::default();
        let mut out = SYSTEMTIME::default();
        unsafe {
            FileTimeToLocalFileTime(&from, &mut local).ok()?;
            FileTimeToSystemTime(&local, &mut out).ok()?;
        }
        Some(out)
    };
    let now = unsafe { windows::Win32::System::SystemInformation::GetSystemTimeAsFileTime() };
    let now = (now.dwHighDateTime as i64) << 32 | now.dwLowDateTime as i64;
    let (Some(then), Some(today)) = (split(utc), split(now)) else {
        return String::new();
    };
    if (then.wYear, then.wMonth, then.wDay) == (today.wYear, today.wMonth, today.wDay) {
        format!("{:02}:{:02}", then.wHour, then.wMinute)
    } else {
        format!("{:02}/{:02}", then.wDay, then.wMonth)
    }
}

// ---------------------------------------------------------------- the icon and its colour

/// For an app that has no icon: the grey of the panel.
const FALLBACK: [u8; 3] = [0x70, 0x70, 0x70];

/// The same icon that the app has in the start menu.
pub(crate) fn icon(aumid: &str) -> Result<Arc<Icon>> {
    unsafe {
        let path = WideStr::new(&format!(r"shell:AppsFolder\{aumid}"));
        let item: IShellItemImageFactory = SHCreateItemFromParsingName(path.pcwstr(), None)?;
        let side = SIZE {
            cx: ICON as i32,
            cy: ICON as i32,
        };
        let bitmap = item.GetImage(side, SIIGBF_ICONONLY | SIIGBF_BIGGERSIZEOK)?;
        let px = pixels(bitmap);
        let _ = DeleteObject(HGDIOBJ(bitmap.0));
        let (px, _) = px.ok_or_else(|| windows_core::Error::from(HRESULT(-1)))?;
        let id = px.iter().fold(0xcbf2_9ce4_8422_2325u64, |h, b| {
            (h ^ *b as u64).wrapping_mul(0x100_0000_01b3)
        });
        Ok(Arc::new(Icon { px, id }))
    }
}

/// The pixels of a bitmap of the shell, BGRA, as it is: the shell makes them premultiplied.
/// Only the size of `ICON` square is used; others are cut or filled by the caller.
pub(crate) unsafe fn pixels(
    bitmap: windows::Win32::Graphics::Gdi::HBITMAP,
) -> Option<(Vec<u8>, u32)> {
    unsafe {
        let mut info = BITMAP::default();
        if GetObjectW(
            HGDIOBJ(bitmap.0),
            size_of::<BITMAP>() as i32,
            Some(&mut info as *mut _ as *mut _),
        ) == 0
        {
            return None;
        }
        let (w, h) = (info.bmWidth, info.bmHeight);
        if w != ICON as i32 || h != ICON as i32 {
            return None;
        }
        let mut header = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                // Negative: from the top.
                biHeight: -h,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut px = vec![0u8; (w * h * 4) as usize];
        let dc = GetDC(None);
        let got = GetDIBits(
            dc,
            bitmap,
            0,
            h as u32,
            Some(px.as_mut_ptr() as *mut _),
            &mut header,
            DIB_RGB_COLORS,
        );
        ReleaseDC(None, dc);
        (got != 0).then_some((px, w as u32))
    }
}

/// The colour of an app: the average of the icon, where the most vivid and bright pixels weigh
/// more, so that a white background or a black outline does not decide. Never made stronger.
/// BGR.
pub fn colour(px: &[u8]) -> [u8; 3] {
    let mut sum = [0.0f32; 3];
    let mut total = 0.0;
    for p in px.as_chunks::<4>().0.iter().step_by(3) {
        if p[3] < 128 {
            continue;
        }
        let hi = p[0].max(p[1]).max(p[2]) as f32;
        let lo = p[0].min(p[1]).min(p[2]) as f32;
        let vivid = (hi - lo) / 255.0;
        let weight = vivid * vivid * (hi / 255.0) + 0.0005;
        for (s, c) in sum.iter_mut().zip(p) {
            *s += *c as f32 * weight;
        }
        total += weight;
    }
    if total <= 0.0 {
        return FALLBACK;
    }
    sum.map(|s| (s / total) as u8)
}

// ---------------------------------------------------------------- who is looking at the screen

const STORE: &str =
    r"Software\Microsoft\Windows\CurrentVersion\CapabilityAccessManager\ConsentStore";

pub(crate) fn children(key: HKEY, path: &str) -> Vec<String> {
    let mut out = Vec::new();
    unsafe {
        let mut k = HKEY::default();
        if RegOpenKeyExW(key, WideStr::new(path).pcwstr(), None, KEY_READ, &mut k).is_err() {
            return out;
        }
        let mut name = [0u16; 512];
        for i in 0.. {
            let mut len = name.len() as u32;
            let at = Some(PWSTR(name.as_mut_ptr()));
            if RegEnumKeyExW(k, i, at, &mut len, None, None, None, None).0 != 0 {
                break;
            }
            out.push(String::from_utf16_lossy(&name[..len as usize]));
        }
        let _ = RegCloseKey(k);
    }
    out
}

fn moment(key: HKEY, path: &str, value: &str) -> Option<u64> {
    let (mut v, mut size) = (0u64, 8u32);
    unsafe {
        RegGetValueW(
            key,
            WideStr::new(path).pcwstr(),
            WideStr::new(value).pcwstr(),
            RRF_RT_REG_QWORD,
            None,
            Some(&mut v as *mut _ as *mut _),
            Some(&mut size),
        )
    }
    .is_ok()
    .then_some(v)
}

/// Some program is capturing the screen now (a call, a recording, a share). Windows writes it in
/// the same place that shows the capture icon: a program that began and did not stop. Asked
/// when the list is shown, never by a clock. It can say yes for a program that crashed while
/// capturing, which only hides the text: the safe side.
pub fn screen_shared() -> bool {
    let mut store = HKEY::default();
    unsafe {
        if RegOpenKeyExW(
            HKEY_CURRENT_USER,
            WideStr::new(STORE).pcwstr(),
            None,
            KEY_READ,
            &mut store,
        )
        .is_err()
        {
            return false;
        }
    }
    let using = |path: &str| {
        moment(store, path, "LastUsedTimeStop") == Some(0)
            && moment(store, path, "LastUsedTimeStart").is_some_and(|t| t > 0)
    };
    let mut yes = false;
    for what in [
        "graphicsCaptureProgrammatic",
        "graphicsCaptureWithoutBorder",
    ] {
        let common = format!(r"{what}\NonPackaged");
        yes |= children(store, &common)
            .iter()
            .any(|n| using(&format!(r"{common}\{n}")));
        yes |= children(store, what)
            .iter()
            .any(|n| n != "NonPackaged" && using(&format!(r"{what}\{n}")));
    }
    unsafe {
        let _ = RegCloseKey(store);
    }
    yes
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flat(b: u8, g: u8, r: u8, a: u8) -> Vec<u8> {
        [b, g, r, a].repeat(100)
    }

    #[test]
    fn the_colour_of_a_flat_icon_is_that_colour() {
        assert_eq!(colour(&flat(200, 100, 50, 255)), [200, 100, 50]);
    }

    #[test]
    fn a_vivid_part_weighs_more_than_a_white_background() {
        let mut px = flat(255, 255, 255, 255);
        px.extend(flat(20, 200, 40, 255).repeat(2));
        let c = colour(&px);
        assert!(c[1] > c[0] && c[1] > c[2], "{c:?}");
    }

    #[test]
    fn nothing_visible_gives_the_grey() {
        assert_eq!(colour(&flat(0, 0, 0, 0)), FALLBACK);
    }
}
