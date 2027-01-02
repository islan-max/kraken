//! The notifications of Windows, shown by the island instead of the native balloon.
//!
//! Windows tells its own pieces about each new one through an inner channel (WNF); the island
//! listens there, reads the text through the public listener and keeps the balloon away with the
//! focus mode that Windows already has. Everything else stays with Windows: who may notify, the
//! list of what was not seen yet, calls and reminders.

use std::collections::{HashMap, HashSet};
use std::ffi::{CString, c_void};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use kraken_core::info;
use kraken_core::quiet::{self, Shower};
use kraken_core::win::WideStr;
use windows::UI::Notifications::Management::{
    UserNotificationListener, UserNotificationListenerAccessStatus,
};
use windows::UI::Notifications::{NotificationKinds, UserNotification};
use windows::Win32::Foundation::{HMODULE, HWND, SIZE};
use windows::Win32::Graphics::Gdi::{DeleteObject, HGDIOBJ};
use windows::Win32::Media::Audio::{PlaySoundW, SND_ALIAS, SND_ASYNC, SND_NODEFAULT};
use windows::Win32::System::Com::{
    CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree,
    CoUninitialize,
};
use windows::Win32::System::LibraryLoader::{
    GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW,
};
use windows::Win32::UI::Shell::{
    IShellItemImageFactory, QUNS_BUSY, QUNS_PRESENTATION_MODE, QUNS_RUNNING_D3D_FULL_SCREEN,
    SHCreateItemFromParsingName, SHQueryUserNotificationState, SIIGBF_BIGGERSIZEOK,
    SIIGBF_ICONONLY,
};
use windows::core::PCSTR;
use windows_core::{GUID, HRESULT, IUnknown, PCWSTR, PWSTR, Result, interface};

use crate::media::{Cover, fingerprint};
use crate::senses::alert;
use crate::{Alert, picture};

#[derive(Clone, PartialEq, Debug)]
pub struct Note {
    /// Who Windows says it came from.
    pub id: String,
    pub app: String,
    pub title: String,
    pub text: String,
    /// How many came from the same app while it was on the screen.
    pub count: u32,
    pub icon: Option<Arc<Cover>>,
}

impl Note {
    /// Another one of the same app takes its place and is counted.
    pub fn join(&mut self, new: Note) {
        let count = self.count + new.count;
        *self = Note { count, ..new };
    }

    /// Who is seeing the screen does not need to read it.
    pub fn conceal(&mut self) {
        self.title = self.app.clone();
        self.text = "Nova notificação".into();
    }
}

// ---------------------------------------------------------------- the inner channel

const PUBLISHED: u64 = 0x0D83_063E_A3BD_0035;
const LIST: u64 = 0x0D83_063E_A3BC_1035;
const FOCUS: u64 = 0x0D83_063E_A3BF_1C75;

enum Word {
    /// Something changed in the notifications.
    Rang,
    /// The focus mode changed, by Windows, by the user or by us.
    Focus,
    /// The person changed who stays quiet, in the Central.
    Quiet,
    Quit,
}

/// Static, because a late call of Windows may come after the island is gone.
static BELL: Mutex<Option<Sender<Word>>> = Mutex::new(None);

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
    name: u64,
    _: u32,
    _: *const c_void,
    _: *const c_void,
    _: *const c_void,
    _: u32,
) -> i32 {
    if let Some(b) = &*BELL.lock().unwrap_or_else(|e| e.into_inner()) {
        let _ = b.send(if name == FOCUS {
            Word::Focus
        } else {
            Word::Rang
        });
    }
    0
}

fn quiet_changed() {
    if let Some(b) = &*BELL.lock().unwrap_or_else(|e| e.into_inner()) {
        let _ = b.send(Word::Quiet);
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
            for name in [PUBLISHED, LIST, FOCUS] {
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

// ---------------------------------------------------------------- the focus mode

const FREE: &str = "Microsoft.QuietHoursProfile.Unrestricted";
/// No balloons, except for calls, reminders and the apps chosen in the settings of Windows.
const QUIET: &str = "Microsoft.QuietHoursProfile.PriorityOnly";

const SETTINGS: GUID = GUID::from_u128(0xf53321fa_34f8_4b7f_b9a3_361877cb94cf);

#[interface("6bff4732-81ec-4ffb-ae67-b6c1bc29631f")]
unsafe trait IQuietHoursSettings: IUnknown {
    fn profile(&self, out: *mut PWSTR) -> HRESULT;
    fn set_profile(&self, id: PCWSTR) -> HRESULT;
}

fn settings() -> Result<IQuietHoursSettings> {
    unsafe { CoCreateInstance(&SETTINGS, None, CLSCTX_ALL) }
}

fn focus() -> Result<String> {
    unsafe {
        let mut p = PWSTR::null();
        settings()?.profile(&mut p).ok()?;
        let s = p.to_string().unwrap_or_default();
        CoTaskMemFree(Some(p.0 as *const _));
        Ok(s)
    }
}

fn set_focus(id: &str) -> Result<()> {
    unsafe { settings()?.set_profile(WideStr::new(id).pcwstr()).ok() }
}

/// It is there while the balloons are away because of us.
fn mark() -> std::path::PathBuf {
    kraken_core::log::data_dir().join("baloes.txt")
}

fn give_back() {
    if mark().exists() && set_focus(FREE).is_ok() {
        let _ = std::fs::remove_file(mark());
    }
}

/// Gives the balloons of Windows back, also after a crash.
pub fn restore() {
    if mark().exists() {
        let _ = std::thread::spawn(|| with_com(give_back)).join();
    }
}

fn with_com(f: impl FnOnce()) {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        f();
        CoUninitialize();
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Mode {
    /// The island shows them.
    Island,
    /// The user asked for silence in the settings of Windows.
    Silence,
    /// The balloons of Windows show them.
    Windows,
}

impl Mode {
    fn shower(self) -> Shower {
        match self {
            Mode::Island | Mode::Windows => Shower::Kraken,
            Mode::Silence => Shower::Nothing,
        }
    }
}

/// Who shows the notifications after the focus mode changed to `now`.
fn turn(mode: Mode, now: &str) -> Mode {
    match (mode, now) {
        (Mode::Island, QUIET) => Mode::Island,
        // Somebody turned ours off: they want the balloons.
        (Mode::Island, FREE) => Mode::Windows,
        (Mode::Silence, FREE) => Mode::Island,
        (Mode::Windows, FREE) => Mode::Windows,
        _ => Mode::Silence,
    }
}

/// Puts the balloons away. They stay if that cannot be undone later.
fn take() -> Mode {
    let done = std::fs::write(mark(), "").is_ok() && set_focus(QUIET).is_ok();
    if done {
        return Mode::Island;
    }
    let _ = std::fs::remove_file(mark());
    info!("ilha: não deu para esconder o balão do Windows");
    Mode::Windows
}

// ---------------------------------------------------------------- following

pub struct Notes(Option<std::thread::JoinHandle<()>>);

impl Notes {
    pub fn new(tell: HWND) -> Self {
        let (bell, hear) = channel();
        *BELL.lock().unwrap_or_else(|e| e.into_inner()) = Some(bell);
        quiet::listen(Some(quiet_changed));
        let tell = tell.0 as isize;
        Notes(Some(std::thread::spawn(move || {
            with_com(|| {
                if let Err(e) = follow(tell, &hear) {
                    info!("ilha: sem as notificações ({e})");
                }
                quiet::set_shower(Shower::Nobody);
                give_back();
            })
        })))
    }
}

impl Drop for Notes {
    fn drop(&mut self) {
        quiet::listen(None);
        let bell = BELL.lock().unwrap_or_else(|e| e.into_inner()).take();
        if let Some(b) = bell {
            let _ = b.send(Word::Quit);
        }
        if let Some(t) = self.0.take() {
            let _ = t.join();
        }
    }
}

/// Several words come together for each notification.
const SETTLE: Duration = Duration::from_millis(40);
/// How often to make sure that the inner channel still works; an update of Windows may change it.
const CHECK: Duration = Duration::from_secs(60);

fn follow(tell: isize, hear: &Receiver<Word>) -> Result<()> {
    let listener = UserNotificationListener::Current()?;
    if listener.GetAccessStatus()? != UserNotificationListenerAccessStatus::Allowed
        && listener.RequestAccessAsync()?.join()? != UserNotificationListenerAccessStatus::Allowed
    {
        info!("ilha: o Windows não deixou ler as notificações");
        return Ok(());
    }
    let mut known = HashSet::new();
    fresh(&listener, &mut known)?;
    let Some(_channel) = Channel::open() else {
        info!("ilha: este Windows não avisa das notificações");
        return Ok(());
    };
    // With the mark, the quiet there is ours, from a time when we could not give it back.
    let mut mode = match focus()?.as_str() {
        FREE => take(),
        _ if mark().exists() => take(),
        _ => Mode::Silence,
    };
    info!("ilha: notificações ligadas ({mode:?})");
    quiet::set_shower(mode.shower());
    let mut icons = HashMap::new();
    loop {
        let (mut rang, mut changed, mut asked) = (false, false, false);
        match hear.recv_timeout(CHECK) {
            Ok(Word::Rang) => rang = true,
            Ok(Word::Focus) => changed = true,
            Ok(Word::Quiet) => asked = true,
            Err(RecvTimeoutError::Timeout) => {}
            Ok(Word::Quit) | Err(RecvTimeoutError::Disconnected) => return Ok(()),
        }
        while let Ok(w) = hear.recv_timeout(SETTLE) {
            match w {
                Word::Rang => rang = true,
                Word::Focus => changed = true,
                Word::Quiet => asked = true,
                Word::Quit => return Ok(()),
            }
        }
        if changed {
            let now = turn(mode, &focus()?);
            if now != mode {
                if mode == Mode::Island {
                    let _ = std::fs::remove_file(mark());
                }
                mode = if now == Mode::Island { take() } else { now };
                info!("ilha: notificações agora em {mode:?}");
            }
        }
        if asked {
            match mode {
                // Who uses the silence of kraken wants the island, not the balloons.
                Mode::Windows => mode = take(),
                // The answer of Windows comes as a change of the focus mode.
                Mode::Silence if quiet::woken() => {
                    let _ = set_focus(FREE);
                }
                _ => {
                    quiet::woken();
                }
            }
        }
        quiet::set_shower(mode.shower());
        let new = fresh(&listener, &mut known)?;
        if mode == Mode::Island {
            let mut loud = None;
            for n in &new {
                let id = app_of(n).unwrap_or_default();
                if quiet::hushed(&id) {
                    continue;
                }
                if let Ok(note) = read(n, &mut icons) {
                    alert(tell, Alert::Message(note));
                }
                loud = Some(n);
            }
            if let Some(n) = loud {
                ring(n.Id()?);
            }
        }
        if !new.is_empty() && !rang && !changed {
            match hear.recv_timeout(Duration::from_secs(1)) {
                Ok(Word::Quit) => return Ok(()),
                // It was on the way.
                Ok(_) => {}
                Err(_) => {
                    info!("ilha: o Windows parou de avisar, o balão dele volta");
                    return Ok(());
                }
            }
        }
    }
}

/// The ones that were not there the last time.
fn fresh(
    listener: &UserNotificationListener,
    known: &mut HashSet<(u32, i64)>,
) -> Result<Vec<UserNotification>> {
    let all = listener
        .GetNotificationsAsync(NotificationKinds::Toast)?
        .join()?;
    let mut now = HashSet::new();
    let mut new = Vec::new();
    for n in all {
        let key = (n.Id()?, n.CreationTime()?.universal_time);
        if !known.contains(&key) {
            new.push((key.1, n));
        }
        now.insert(key);
    }
    *known = now;
    new.sort_by_key(|(when, _)| *when);
    Ok(new.into_iter().map(|(_, n)| n).collect())
}

type Icons = HashMap<String, Option<Arc<Cover>>>;

fn app_of(n: &UserNotification) -> Result<String> {
    Ok(n.AppInfo()?.AppUserModelId()?.to_string_lossy())
}

fn read(n: &UserNotification, icons: &mut Icons) -> Result<Note> {
    let app = n.AppInfo()?;
    let id = app_of(n)?;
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
    let icon = icons
        .entry(id.clone())
        .or_insert_with(|| icon(&id).ok())
        .clone();
    Ok(Note {
        id,
        app: name,
        title,
        text: lines.join(" "),
        count: 1,
        icon,
    })
}

fn one_line(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

const ICON: u32 = 96;

/// The same icon that the app has in the start menu.
fn icon(id: &str) -> Result<Arc<Cover>> {
    unsafe {
        let path = WideStr::new(&format!(r"shell:AppsFolder\{id}"));
        let item: IShellItemImageFactory = SHCreateItemFromParsingName(path.pcwstr(), None)?;
        let side = SIZE {
            cx: ICON as i32,
            cy: ICON as i32,
        };
        let b = item.GetImage(side, SIIGBF_ICONONLY | SIIGBF_BIGGERSIZEOK)?;
        let px = picture::icon_of(b, ICON);
        let _ = DeleteObject(HGDIOBJ(b.0));
        let px = px?;
        Ok(Arc::new(Cover {
            id: fingerprint(&px),
            size: ICON,
            colour: picture::colour(&px),
            px,
        }))
    }
}

// ---------------------------------------------------------------- the sound

/// Without the balloon Windows is silent too, so the sound is ours.
fn ring(id: u32) {
    let playing = unsafe { SHQueryUserNotificationState() };
    if matches!(
        playing,
        Ok(QUNS_BUSY | QUNS_RUNNING_D3D_FULL_SCREEN | QUNS_PRESENTATION_MODE)
    ) {
        return;
    }
    let asked = payload(id).unwrap_or_default();
    if let Some(s) = sound(&asked) {
        let name = WideStr::new(&s);
        let how = SND_ALIAS | SND_ASYNC | SND_NODEFAULT;
        let _ = unsafe { PlaySoundW(name.pcwstr(), None, how) };
    }
}

/// The sound that a notification asks for. Apps that play their own say that it is silent.
fn sound(payload: &str) -> Option<String> {
    let default = || Some("Notification.Default".to_string());
    let Some((_, audio)) = payload.split_once("<audio") else {
        return default();
    };
    let audio = audio.split('>').next()?;
    let value = |name: &str| {
        let after = audio.split_once(name)?.1.trim_start();
        let after = after.strip_prefix('=')?.trim_start();
        let quote = after.chars().next()?;
        after[1..].split(quote).next()
    };
    if matches!(value(" silent"), Some("true" | "1")) {
        return None;
    }
    match value(" src").and_then(|s| s.strip_prefix("ms-winsoundevent:")) {
        Some(s) => Some(s.to_string()),
        None => default(),
    }
}

/// What the app sent, as Windows keeps it. Only opened to read.
fn payload(id: u32) -> Option<String> {
    type Ptr = *mut c_void;
    type Open = unsafe extern "system" fn(*const i8, *mut Ptr, i32, *const i8) -> i32;
    type Prepare = unsafe extern "system" fn(Ptr, *const i8, i32, *mut Ptr, *mut *const i8) -> i32;
    type One = unsafe extern "system" fn(Ptr) -> i32;
    type Blob = unsafe extern "system" fn(Ptr, i32) -> *const u8;
    type Bytes = unsafe extern "system" fn(Ptr, i32) -> i32;
    const READ_ONLY: i32 = 1;
    const ROW: i32 = 100;

    let local = std::env::var("LOCALAPPDATA").ok()?;
    let file = format!(r"{local}\Microsoft\Windows\Notifications\wpndatabase.db");
    let file = CString::new(file).ok()?;
    let ask = format!("select Payload from Notification where Id={id}");
    let ask = CString::new(ask).ok()?;
    unsafe {
        let lib = library("winsqlite3.dll")?;
        let open: Open = function(lib, "sqlite3_open_v2")?;
        let prepare: Prepare = function(lib, "sqlite3_prepare_v2")?;
        let step: One = function(lib, "sqlite3_step")?;
        let blob: Blob = function(lib, "sqlite3_column_blob")?;
        let bytes: Bytes = function(lib, "sqlite3_column_bytes")?;
        let finalize: One = function(lib, "sqlite3_finalize")?;
        let close: One = function(lib, "sqlite3_close")?;

        let (mut db, mut row) = (std::ptr::null_mut(), std::ptr::null_mut());
        let mut out = None;
        let opened = open(file.as_ptr(), &mut db, READ_ONLY, std::ptr::null());
        let rest = std::ptr::null_mut();
        if opened == 0 && prepare(db, ask.as_ptr(), -1, &mut row, rest) == 0 && step(row) == ROW {
            let (p, n) = (blob(row, 0), bytes(row, 0));
            if !p.is_null() && n > 0 {
                let all = std::slice::from_raw_parts(p, n as usize);
                out = Some(String::from_utf8_lossy(all).into_owned());
            }
        }
        finalize(row);
        close(db);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_sound_is_the_one_asked_for() {
        let s = |x: &str| sound(x);
        let default = Some("Notification.Default".to_string());
        assert_eq!(s(""), default);
        assert_eq!(s("<toast><visual/></toast>"), default);
        assert_eq!(s(r#"<toast><audio silent="true"/></toast>"#), None);
        assert_eq!(s("<toast><audio silent='true' /></toast>"), None);
        let im = r#"<audio src="ms-winsoundevent:Notification.IM" loop="false"/>"#;
        assert_eq!(s(im), Some("Notification.IM".into()));
        assert_eq!(s(r#"<audio src="ms-appx:///a.wav"/>"#), default);
    }

    /// What it costs to ask Windows for the notifications.
    #[test]
    #[ignore = "mede o tempo de verdade"]
    fn what_asking_costs() {
        with_com(|| {
            let listener = UserNotificationListener::Current().unwrap();
            let mut known = HashSet::new();
            let new = fresh(&listener, &mut known).unwrap().len();
            let t = std::time::Instant::now();
            for _ in 0..50 {
                fresh(&listener, &mut known).unwrap();
            }
            println!("{new} notificações: {:?} cada", t.elapsed() / 50);
        });
    }

    #[test]
    fn who_turned_the_quiet_on_decides() {
        assert_eq!(turn(Mode::Island, QUIET), Mode::Island);
        assert_eq!(turn(Mode::Island, FREE), Mode::Windows);
        assert_eq!(turn(Mode::Windows, QUIET), Mode::Silence);
        assert_eq!(turn(Mode::Silence, FREE), Mode::Island);
        let alarms = "Microsoft.QuietHoursProfile.AlarmsOnly";
        assert_eq!(turn(Mode::Island, alarms), Mode::Silence);
    }

    #[test]
    fn notes_of_the_same_app_are_counted() {
        let note = |text: &str| Note {
            id: "a".into(),
            app: "App".into(),
            title: "Ana".into(),
            text: text.into(),
            count: 1,
            icon: None,
        };
        let mut n = note("um");
        n.join(note("dois"));
        n.join(note("três"));
        assert_eq!((n.count, n.text.as_str()), (3, "três"));
        n.conceal();
        assert!(!format!("{n:?}").contains("Ana") && !format!("{n:?}").contains("três"));
    }
}
