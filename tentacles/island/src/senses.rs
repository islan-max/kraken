//! What happens around the PC that deserves a notice: something copied, a device that came or
//! left, a program using the microphone or recording the screen. Windows tells; nothing here asks
//! over and over.

use std::cell::Cell;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use kraken_core::names;
use kraken_core::win::{WideStr, from_wide};
use windows::Devices::Bluetooth::{BluetoothConnectionStatus, BluetoothDevice, BluetoothLEDevice};
use windows::Devices::Enumeration::{
    DeviceInformation, DeviceInformationKind, DeviceInformationUpdate, DeviceWatcher,
};
use windows::Foundation::{IPropertyValue, TypedEventHandler};
use windows::Win32::Foundation::{
    CloseHandle, HANDLE, HGLOBAL, HWND, WAIT_OBJECT_0, WAIT_TIMEOUT, WIN32_ERROR,
};
use windows::Win32::Graphics::Gdi::HBITMAP;
use windows::Win32::Media::Audio::Endpoints::{IAudioEndpointVolume, IAudioMeterInformation};
use windows::Win32::Media::Audio::{
    IMMDeviceEnumerator, MMDeviceEnumerator, eCapture, eCommunications, eConsole, eRender,
};
use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance};
use windows::Win32::System::DataExchange::{
    CloseClipboard, GetClipboardData, IsClipboardFormatAvailable, OpenClipboard,
    RegisterClipboardFormatW,
};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_NOTIFY, KEY_READ, REG_NOTIFY_CHANGE_LAST_SET,
    REG_NOTIFY_CHANGE_NAME, RRF_RT_REG_QWORD, RegCloseKey, RegEnumKeyExW, RegGetValueW,
    RegNotifyChangeKeyValue, RegOpenKeyExW,
};
use windows::Win32::System::Threading::{CreateEventW, INFINITE, SetEvent, WaitForMultipleObjects};
use windows::Win32::UI::Shell::{DragQueryFileW, HDROP};
use windows::core::{GUID, HSTRING, Interface, PWSTR, Result};
use windows_collections::IIterable;

use crate::media::{Cover, fingerprint};
use crate::{Alert, WM_ALERT, WM_USES, picture, post};

/// Alerts made by other threads, waiting for the island.
static WAITING: Mutex<Vec<Alert>> = Mutex::new(Vec::new());

pub fn take_alerts() -> Vec<Alert> {
    std::mem::take(&mut WAITING.lock().unwrap_or_else(|e| e.into_inner()))
}

pub fn alert(tell: isize, a: Alert) {
    let mut w = WAITING.lock().unwrap_or_else(|e| e.into_inner());
    w.push(a);
    drop(w);
    post(tell, WM_ALERT, 0);
}

// ---------------------------------------------------------------- clipboard

const CF_TEXT: u32 = 13;
const CF_BITMAP: u32 = 2;
const CF_FILES: u32 = 15;

#[derive(Clone, Debug, PartialEq)]
pub enum Copied {
    Text(String),
    Link(String),
    Picture(Option<Arc<Cover>>),
    /// The first name and how many there are.
    Files(String, usize),
    /// Programs that keep passwords ask for what they copy not to be shown.
    Hidden,
}

/// Closes the clipboard when it goes away.
struct Clipboard;

impl Clipboard {
    fn open(owner: HWND) -> Option<Self> {
        for _ in 0..5 {
            if unsafe { OpenClipboard(Some(owner)) }.is_ok() {
                return Some(Clipboard);
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        None
    }
}

impl Drop for Clipboard {
    fn drop(&mut self) {
        let _ = unsafe { CloseClipboard() };
    }
}

fn has(format: u32) -> bool {
    unsafe { IsClipboardFormatAvailable(format) }.is_ok()
}

pub fn copied(owner: HWND) -> Option<Copied> {
    let secret = [
        "ExcludeClipboardContentFromMonitorProcessing",
        "Clipboard Viewer Ignore",
    ];
    let format = |name: &str| unsafe { RegisterClipboardFormatW(WideStr::new(name).pcwstr()) };
    if secret.iter().any(|n| has(format(n))) {
        return Some(Copied::Hidden);
    }
    let _open = Clipboard::open(owner)?;
    unsafe {
        if has(CF_FILES) {
            let h = HDROP(GetClipboardData(CF_FILES).ok()?.0);
            let n = DragQueryFileW(h, u32::MAX, None) as usize;
            let mut path = [0u16; 1024];
            DragQueryFileW(h, 0, Some(&mut path));
            let path = from_wide(&path);
            let name = path.rsplit('\\').next().unwrap_or_default().to_string();
            return Some(Copied::Files(name, n));
        }
        // Office also leaves a picture of the text: the text wins.
        if has(CF_TEXT) {
            let h = HGLOBAL(GetClipboardData(CF_TEXT).ok()?.0);
            let at = GlobalLock(h) as *const u16;
            if at.is_null() {
                return None;
            }
            // Only the beginning is shown, however long it is.
            let n = (GlobalSize(h) / 2).min(600);
            let text = from_wide(std::slice::from_raw_parts(at, n));
            let _ = GlobalUnlock(h);
            return Some(text_of(&text));
        }
        if has(CF_BITMAP) {
            let b = HBITMAP(GetClipboardData(CF_BITMAP).ok()?.0);
            let cover = picture::square_of(b, 96).ok().map(|px| {
                Arc::new(Cover {
                    id: fingerprint(&px),
                    size: 96,
                    colour: [255; 3],
                    px,
                })
            });
            return Some(Copied::Picture(cover));
        }
    }
    None
}

fn text_of(text: &str) -> Copied {
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let link = !line.contains(' ')
        && line.len() < 500
        && (line.starts_with("https://") || line.starts_with("http://"));
    if link {
        Copied::Link(line)
    } else {
        Copied::Text(line.chars().take(120).collect())
    }
}

/// Saves the copied picture in the Pictures folder and says where.
pub fn save_picture(owner: HWND) -> Option<std::path::PathBuf> {
    let folder = std::path::PathBuf::from(std::env::var_os("USERPROFILE")?)
        .join("Pictures")
        .join("Kraken");
    std::fs::create_dir_all(&folder).ok()?;
    let now = SystemTime::now().duration_since(UNIX_EPOCH).ok()?;
    let path = folder.join(format!("copiado-{}.png", now.as_secs()));
    let _open = Clipboard::open(owner)?;
    let b = unsafe { GetClipboardData(CF_BITMAP) }.ok()?;
    picture::save(HBITMAP(b.0), &path).ok()?;
    Some(path)
}

// ---------------------------------------------------------------- who is listening or looking

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Uses {
    /// The program using each one.
    pub mic: Option<String>,
    pub camera: Option<String>,
    pub screen: Option<String>,
}

static USES: Mutex<Uses> = Mutex::new(Uses {
    mic: None,
    camera: None,
    screen: None,
});

pub fn uses() -> Uses {
    USES.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

const STORE: &str =
    r"Software\Microsoft\Windows\CurrentVersion\CapabilityAccessManager\ConsentStore";

/// While something is in use, how often to look again: a lost warning would leave the island
/// showing a call that is over.
const AGAIN_MS: u32 = 3000;

/// Windows writes down who uses the microphone, the camera and the screen, and when they stop.
pub struct Privacy {
    quit: HANDLE,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Privacy {
    pub fn new(tell: HWND) -> Option<Self> {
        let quit = unsafe { CreateEventW(None, true, false, None) }.ok()?;
        let (tell, stop) = (tell.0 as isize, quit.0 as isize);
        let thread = std::thread::spawn(move || watch(tell, HANDLE(stop as *mut _)));
        Some(Privacy {
            quit,
            thread: Some(thread),
        })
    }
}

impl Drop for Privacy {
    fn drop(&mut self) {
        unsafe {
            let _ = SetEvent(self.quit);
            if let Some(t) = self.thread.take() {
                let _ = t.join();
            }
            let _ = CloseHandle(self.quit);
        }
    }
}

fn watch(tell: isize, quit: HANDLE) {
    unsafe {
        let mut key = HKEY::default();
        let path = WideStr::new(STORE);
        let rights = KEY_NOTIFY | KEY_READ;
        if RegOpenKeyExW(HKEY_CURRENT_USER, path.pcwstr(), None, rights, &mut key).is_err() {
            return;
        }
        let Ok(changed) = CreateEventW(None, false, false, None) else {
            return;
        };
        let mut ask = true;
        loop {
            // Asked before looking, so that nothing is lost in between.
            let what = REG_NOTIFY_CHANGE_LAST_SET | REG_NOTIFY_CHANGE_NAME;
            if ask && RegNotifyChangeKeyValue(key, true, what, Some(changed), true).is_err() {
                break;
            }
            let now = Uses {
                mic: user_of(key, "microphone"),
                camera: user_of(key, "webcam"),
                screen: user_of(key, "graphicsCaptureProgrammatic")
                    .or_else(|| user_of(key, "graphicsCaptureWithoutBorder")),
            };
            let old = std::mem::replace(
                &mut *USES.lock().unwrap_or_else(|e| e.into_inner()),
                now.clone(),
            );
            if old != now {
                post(tell, WM_USES, 0);
            }
            let wait = if now == Uses::default() {
                INFINITE
            } else {
                AGAIN_MS
            };
            match WaitForMultipleObjects(&[quit, changed], false, wait) {
                WAIT_OBJECT_0 => break,
                // What was asked still counts.
                heard => ask = heard != WAIT_TIMEOUT,
            }
        }
        let _ = CloseHandle(changed);
        let _ = RegCloseKey(key);
    }
}

fn children(key: HKEY, path: &str) -> Vec<String> {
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
            if RegEnumKeyExW(k, i, at, &mut len, None, None, None, None) != WIN32_ERROR(0) {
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

fn user_of(key: HKEY, what: &str) -> Option<String> {
    let using = |path: &str| {
        moment(key, path, "LastUsedTimeStop") == Some(0)
            && moment(key, path, "LastUsedTimeStart").is_some_and(|t| t > 0)
    };
    let common = format!(r"{what}\NonPackaged");
    for name in children(key, &common) {
        if using(&format!(r"{common}\{name}")) {
            let exe = name.replace('#', "\\");
            // A program that crashed never says that it stopped.
            if runs(&exe) {
                return Some(names::of(&exe));
            }
        }
    }
    for name in children(key, what) {
        // The sound page of Settings opens the microphone only to show its level.
        let settings = name.starts_with("windows.immersivecontrolpanel");
        if name != "NonPackaged" && !settings && using(&format!(r"{what}\{name}")) {
            // "Microsoft.WindowsCamera_8wekyb3d8bbwe".
            let short = name.split('_').next().unwrap_or(&name);
            return Some(short.rsplit('.').next().unwrap_or(short).to_string());
        }
    }
    None
}

/// Whether some program with this file name is running.
fn runs(exe: &str) -> bool {
    let file = exe.rsplit('\\').next().unwrap_or(exe);
    unsafe {
        let Ok(all) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return true;
        };
        let mut p = PROCESSENTRY32W {
            dwSize: size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut more = Process32FirstW(all, &mut p).is_ok();
        let mut found = false;
        while more && !found {
            found = from_wide(&p.szExeFile).eq_ignore_ascii_case(file);
            more = Process32NextW(all, &mut p).is_ok();
        }
        let _ = CloseHandle(all);
        found
    }
}

// ---------------------------------------------------------------- voices

/// Learns the noise of the room and how loud the voice gets in this microphone, because each one
/// gives its own numbers: in some of them a voice is not much more than nothing.
#[derive(Clone, Copy)]
struct Tune {
    floor: f32,
    top: f32,
}

impl Tune {
    const NEW: Tune = Tune {
        floor: 0.02,
        top: 0.0,
    };

    /// 0–1, for one reading.
    fn hear(&mut self, v: f32) -> f32 {
        // Goes down at once and up slowly, so that a long sentence does not count as noise.
        if v < self.floor {
            self.floor = v;
        } else {
            self.floor += (v - self.floor) * 0.0015;
        }
        let noise = self.floor * 3.5;
        self.top = v.max(self.top * 0.998).max(noise * 2.0).max(0.004);
        ((v - noise) / (self.top - noise)).clamp(0.0, 1.0)
    }
}

/// How loud the microphone and the rest of the PC are. It only reads what Windows already
/// measures for whoever is recording: the island never opens the microphone.
pub struct Voices {
    mic: IAudioMeterInformation,
    volume: IAudioEndpointVolume,
    others: Option<IAudioMeterInformation>,
    tune: Cell<Tune>,
}

impl Voices {
    pub fn new() -> Result<Self> {
        unsafe {
            let all: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
            let mic = all.GetDefaultAudioEndpoint(eCapture, eCommunications)?;
            let out = all.GetDefaultAudioEndpoint(eRender, eConsole);
            Ok(Voices {
                mic: mic.Activate(CLSCTX_ALL, None)?,
                volume: mic.Activate(CLSCTX_ALL, None)?,
                others: out.and_then(|d| d.Activate(CLSCTX_ALL, None)).ok(),
                tune: Cell::new(Tune::NEW),
            })
        }
    }

    /// Mine and the others', 0–1.
    pub fn levels(&self) -> (f32, f32) {
        unsafe {
            let mine = if self.muted() {
                0.0
            } else {
                let mut tune = self.tune.get();
                let heard = tune.hear(self.mic.GetPeakValue().unwrap_or(0.0));
                self.tune.set(tune);
                heard
            };
            let others = self.others.as_ref().and_then(|o| o.GetPeakValue().ok());
            // The ear hears the difference between soft sounds much better than the numbers show.
            (mine.sqrt(), others.unwrap_or(0.0).sqrt())
        }
    }

    pub fn muted(&self) -> bool {
        unsafe { self.volume.GetMute() }.is_ok_and(|m| m.as_bool())
    }

    /// For every program at once. Says how it is now.
    pub fn toggle_mute(&self) -> bool {
        let now = !self.muted();
        let _ = unsafe { self.volume.SetMute(now, std::ptr::null()) };
        self.muted()
    }
}

// ---------------------------------------------------------------- Bluetooth

const CONTAINER: &str = "System.Devices.Aep.ContainerId";
const BATTERY: &str = "{104EA319-6EE2-4701-BD47-8DDBF425BBE5} 2";

/// Says when a Bluetooth device connects or disconnects.
pub struct Devices(Vec<DeviceWatcher>);

/// Devices connected now, by id: the name and whether it was already there at the start.
type Present = Arc<Mutex<HashMap<String, String>>>;

impl Devices {
    pub fn new(tell: HWND) -> Self {
        let on = BluetoothConnectionStatus::Connected;
        let filters = [
            BluetoothDevice::GetDeviceSelectorFromConnectionStatus(on),
            BluetoothLEDevice::GetDeviceSelectorFromConnectionStatus(on),
        ];
        let tell = tell.0 as isize;
        let start = |f: HSTRING| device_watcher(tell, &f).ok();
        Devices(filters.into_iter().flatten().filter_map(start).collect())
    }
}

impl Drop for Devices {
    fn drop(&mut self) {
        for w in &self.0 {
            let _ = w.Stop();
        }
    }
}

fn strings(all: &[&str]) -> IIterable<HSTRING> {
    let v: Vec<HSTRING> = all.iter().map(|s| HSTRING::from(*s)).collect();
    v.into()
}

fn device_watcher(tell: isize, filter: &HSTRING) -> Result<DeviceWatcher> {
    let w = DeviceInformation::CreateWatcherWithKindAqsFilterAndAdditionalProperties(
        filter,
        &strings(&[CONTAINER]),
        DeviceInformationKind::AssociationEndpoint,
    )?;
    let here: Present = Arc::default();
    let ready = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let order = std::sync::atomic::Ordering::Relaxed;

    let (all, now) = (here.clone(), ready.clone());
    w.Added(&TypedEventHandler::new(
        move |_, d: windows::core::Ref<DeviceInformation>| {
            let d = d.ok()?;
            let name = d.Name()?.to_string_lossy();
            let mut all = all.lock().unwrap_or_else(|e| e.into_inner());
            all.insert(d.Id()?.to_string_lossy(), name.clone());
            // The ones that were already connected are not news.
            if now.load(order) && !name.is_empty() {
                let battery = container_of(d).and_then(|c| battery_of(&c));
                let on = true;
                alert(tell, Alert::Device { name, on, battery });
            }
            Ok(())
        },
    ))?;
    let all = here.clone();
    w.Removed(&TypedEventHandler::new(
        move |_, d: windows::core::Ref<DeviceInformationUpdate>| {
            let id = d.ok()?.Id()?.to_string_lossy();
            let name = all.lock().unwrap_or_else(|e| e.into_inner()).remove(&id);
            if let Some(name) = name.filter(|n| !n.is_empty()) {
                let (on, battery) = (false, None);
                alert(tell, Alert::Device { name, on, battery });
            }
            Ok(())
        },
    ))?;
    // Without hearing updates Windows does not say who left.
    w.Updated(&TypedEventHandler::new(|_, _| Ok(())))?;
    w.EnumerationCompleted(&TypedEventHandler::new(move |_, _| {
        ready.store(true, order);
        Ok(())
    }))?;
    w.Start()?;
    Ok(w)
}

fn container_of(d: &DeviceInformation) -> Option<GUID> {
    let p = d
        .Properties()
        .ok()?
        .Lookup(&HSTRING::from(CONTAINER))
        .ok()?;
    p.cast::<IPropertyValue>().ok()?.GetGuid().ok()
}

/// The charge, if the device tells it to Windows. It takes a moment after connecting.
fn battery_of(container: &GUID) -> Option<u8> {
    let filter = HSTRING::from(format!("System.Devices.ContainerId:=\"{{{container:?}}}\""));
    for wait in [600, 1500] {
        std::thread::sleep(Duration::from_millis(wait));
        let found = DeviceInformation::FindAllAsyncWithKindAqsFilterAndAdditionalProperties(
            &filter,
            &strings(&[BATTERY]),
            DeviceInformationKind::Device,
        )
        .and_then(|f| f.join());
        for d in found.ok()? {
            let charge = d
                .Properties()
                .and_then(|p| p.Lookup(&HSTRING::from(BATTERY)))
                .and_then(|v| v.cast::<IPropertyValue>())
                .and_then(|v| v.GetUInt8());
            if let Ok(c) = charge {
                return Some(c.min(100));
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Who is using each thing now.
    #[test]
    #[ignore = "depende do que estiver aberto"]
    fn who_is_using() {
        let mut key = HKEY::default();
        let path = WideStr::new(STORE);
        unsafe {
            let _ = RegOpenKeyExW(HKEY_CURRENT_USER, path.pcwstr(), None, KEY_READ, &mut key);
        }
        for what in ["microphone", "webcam", "graphicsCaptureProgrammatic"] {
            println!("{what}: {:?}", user_of(key, what));
        }
        for n in children(key, r"microphone\NonPackaged") {
            let at = format!(r"microphone\NonPackaged\{n}");
            println!("  {n} {:?}", moment(key, &at, "LastUsedTimeStop"));
        }
    }

    #[test]
    fn links_are_told_from_texts() {
        assert_eq!(
            text_of("  https://exemplo.com/a\r\n"),
            Copied::Link("https://exemplo.com/a".into())
        );
        assert_eq!(
            text_of("veja\r\n https://exemplo.com"),
            Copied::Text("veja https://exemplo.com".into())
        );
    }

    #[test]
    fn a_program_that_runs_is_found() {
        let me = std::env::current_exe().unwrap();
        assert!(runs(&me.to_string_lossy()));
        assert!(!runs(r"C:\nada\nao-existe-mesmo.exe"));
    }

    #[test]
    fn a_weak_microphone_still_shows_the_voice() {
        let mut t = Tune::NEW;
        // The room, as measured in a notebook: only noise.
        let room = [0.014, 0.034, 0.026, 0.048, 0.02, 0.039];
        for v in room.iter().cycle().take(600) {
            t.hear(*v);
        }
        assert!(room.iter().all(|v| t.hear(*v) < 0.1));
        assert!(t.hear(0.15) > 0.8);
        // Silence between words, and a long sentence that does not become noise.
        for i in 0..900 {
            t.hear(if i % 30 < 24 { 0.15 } else { 0.02 });
        }
        assert!(t.hear(0.15) > 0.8);
        assert!(t.hear(0.0) == 0.0);
    }
}
