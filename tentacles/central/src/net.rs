//! Wi-Fi and Bluetooth: the radios, the networks that are near and the devices that are paired.
//! Windows answers these in tens or hundreds of milliseconds, so each question runs in a thread
//! of its own that tells the window when it has the answer. Nothing runs unless the person asks
//! by opening a page or touching a button.

use std::sync::Mutex;

use windows::Devices::Bluetooth::{
    BluetoothConnectionStatus, BluetoothDevice, BluetoothLEDevice, BluetoothMajorClass,
};
use windows::Devices::Enumeration::DeviceInformation;
use windows::Devices::Radios::{Radio, RadioAccessStatus, RadioKind, RadioState};
use windows::Win32::Devices::Bluetooth::{
    BLUETOOTH_ADDRESS, BLUETOOTH_DEVICE_INFO, BluetoothSetServiceState,
};
use windows::Win32::Foundation::{HANDLE, HWND, LPARAM, WPARAM};
use windows::Win32::NetworkManagement::WiFi::{
    WLAN_AVAILABLE_NETWORK_CONNECTED, WLAN_AVAILABLE_NETWORK_HAS_PROFILE,
    WLAN_AVAILABLE_NETWORK_LIST, WLAN_INTERFACE_INFO_LIST, WlanCloseHandle, WlanDisconnect,
    WlanEnumInterfaces, WlanFreeMemory, WlanGetAvailableNetworkList, WlanOpenHandle, WlanScan,
};
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;
use windows::core::GUID;

use crate::WM_NET;
use crate::join::{self, Joined, Lock, Secret};

#[derive(Clone, PartialEq, Debug)]
pub struct Net {
    pub ssid: String,
    /// The name as the bytes that the network sends, which may not be a text.
    pub raw: Vec<u8>,
    /// 0 to 100.
    pub signal: u32,
    pub lock: Lock,
    pub connected: bool,
    /// The name of the saved profile: without it Windows has to ask for a password.
    pub profile: Option<String>,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Bt {
    pub address: u64,
    pub name: String,
    pub connected: bool,
    /// Headphones, speakers, headsets: the ones that can be connected from here.
    pub audio: bool,
}

/// What the threads found, until the window takes it.
#[derive(Default)]
pub struct Found {
    /// Wi-Fi and Bluetooth: on or off, `None` if the PC has none.
    pub radios: Option<(Option<bool>, Option<bool>)>,
    pub nets: Option<Vec<Net>>,
    pub bts: Option<Vec<Bt>>,
    /// How the last try to join a network went.
    pub joined: Option<(Net, Joined)>,
}

pub static FOUND: Mutex<Found> = Mutex::new(Found {
    radios: None,
    nets: None,
    bts: None,
    joined: None,
});

pub fn take() -> Found {
    std::mem::take(&mut *FOUND.lock().unwrap_or_else(|e| e.into_inner()))
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Which {
    Wifi,
    Bluetooth,
}

pub enum Job {
    Radios,
    SetRadio(Which, bool),
    Nets,
    /// With the user (in a company) and the password that were typed, or by what Windows
    /// already knows.
    Join(Net, Option<Secret>, Option<Secret>),
    Disconnect,
    Bts,
    /// Connect (true) or let go (false) of a device by its address.
    Link(u64, bool),
}

/// Runs the job in a thread and tells the window (`notify`) when the answer is in `FOUND`.
pub fn spawn(notify: HWND, job: Job) {
    let tell = notify.0 as isize;
    let _ = std::thread::Builder::new()
        .name("central-rede".into())
        .spawn(move || {
            unsafe {
                let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            }
            let again = matches!(job, Job::Nets);
            let post = || unsafe {
                let _ = PostMessageW(Some(HWND(tell as *mut _)), WM_NET, WPARAM(0), LPARAM(0));
            };
            run(job);
            post();
            if again {
                // The scan of Windows takes a few seconds: what it found is shown when it ends.
                std::thread::sleep(std::time::Duration::from_secs(4));
                put(|f| f.nets = Some(nets(false)));
                post();
            }
            unsafe { CoUninitialize() };
        });
}

/// Reads the paired devices again and tells the window. It runs in the thread that calls it.
pub(crate) fn refresh_paired(notify: HWND) {
    // Asked before the list is locked: the window may be waiting to read something else.
    let all = paired();
    put(|f| f.bts = Some(all));
    unsafe {
        let _ = PostMessageW(Some(notify), WM_NET, WPARAM(0), LPARAM(0));
    }
}

fn put(f: impl FnOnce(&mut Found)) {
    f(&mut FOUND.lock().unwrap_or_else(|e| e.into_inner()));
}

fn run(job: Job) {
    match job {
        Job::Radios => put(|f| f.radios = Some(radios())),
        Job::SetRadio(which, on) => {
            set_radio(which, on);
            put(|f| f.radios = Some(radios()));
        }
        Job::Nets => put(|f| f.nets = Some(nets(true))),
        Job::Join(net, user, key) => {
            let how = join(&net, user.as_ref(), key.as_ref());
            put(|f| (f.joined, f.nets) = (Some((net, how)), Some(nets(false))));
        }
        Job::Disconnect => {
            disconnect();
            std::thread::sleep(std::time::Duration::from_millis(500));
            put(|f| f.nets = Some(nets(false)));
        }
        Job::Bts => {
            let all = paired();
            put(|f| f.bts = Some(all));
        }
        Job::Link(address, on) => {
            link(address, on);
            let all = paired();
            put(|f| f.bts = Some(all));
        }
    }
}

// ---------------------------------------------------------------- the radios

fn radio_list() -> Vec<Radio> {
    Radio::GetRadiosAsync()
        .and_then(|a| a.join())
        .map(|v| v.into_iter().collect())
        .unwrap_or_default()
}

pub(crate) fn radios() -> (Option<bool>, Option<bool>) {
    let (mut wifi, mut bt) = (None, None);
    for r in radio_list() {
        let on = r.State().ok().map(|s| s == RadioState::On);
        match r.Kind() {
            Ok(RadioKind::WiFi) => wifi = wifi.or(on),
            Ok(RadioKind::Bluetooth) => bt = bt.or(on),
            _ => {}
        }
    }
    (wifi, bt)
}

fn set_radio(which: Which, on: bool) {
    let allowed = Radio::RequestAccessAsync()
        .and_then(|a| a.join())
        .is_ok_and(|s| s == RadioAccessStatus::Allowed);
    if !allowed {
        return;
    }
    let kind = match which {
        Which::Wifi => RadioKind::WiFi,
        Which::Bluetooth => RadioKind::Bluetooth,
    };
    for r in radio_list() {
        if r.Kind().is_ok_and(|k| k == kind) {
            let state = if on { RadioState::On } else { RadioState::Off };
            let _ = r.SetStateAsync(state).and_then(|a| a.join());
        }
    }
}

// ---------------------------------------------------------------- Wi-Fi

pub(crate) struct Wlan(pub HANDLE);

impl Wlan {
    pub fn open() -> Option<Self> {
        let mut version = 0;
        let mut h = HANDLE::default();
        (unsafe { WlanOpenHandle(2, None, &mut version, &mut h) } == 0).then_some(Wlan(h))
    }

    /// The first Wi-Fi adapter.
    pub fn adapter(&self) -> Option<GUID> {
        unsafe {
            let mut list: *mut WLAN_INTERFACE_INFO_LIST = std::ptr::null_mut();
            if WlanEnumInterfaces(self.0, None, &mut list) != 0 || list.is_null() {
                return None;
            }
            let first =
                ((*list).dwNumberOfItems > 0).then(|| (*list).InterfaceInfo[0].InterfaceGuid);
            WlanFreeMemory(list as *const _);
            first
        }
    }
}

impl Drop for Wlan {
    fn drop(&mut self) {
        unsafe { WlanCloseHandle(self.0, None) };
    }
}

pub(crate) fn nets(scan: bool) -> Vec<Net> {
    let Some(w) = Wlan::open() else {
        return Vec::new();
    };
    let Some(guid) = w.adapter() else {
        return Vec::new();
    };
    unsafe {
        if scan {
            // The answer of a scan takes seconds; what Windows already knows is shown now and
            // the list is read again when the person comes back.
            WlanScan(w.0, &guid, None, None, None);
        }
        let mut list: *mut WLAN_AVAILABLE_NETWORK_LIST = std::ptr::null_mut();
        if WlanGetAvailableNetworkList(w.0, &guid, 0, None, &mut list) != 0 || list.is_null() {
            return Vec::new();
        }
        let count = (*list).dwNumberOfItems as usize;
        let items = std::slice::from_raw_parts((*list).Network.as_ptr(), count);
        let mut out: Vec<Net> = Vec::new();
        for n in items {
            let len = (n.dot11Ssid.uSSIDLength as usize).min(32);
            let raw = n.dot11Ssid.ucSSID[..len].to_vec();
            let ssid = String::from_utf8_lossy(&raw).into_owned();
            if ssid.is_empty() {
                continue;
            }
            let connected = n.dwFlags & WLAN_AVAILABLE_NETWORK_CONNECTED != 0;
            let profile = (n.dwFlags & WLAN_AVAILABLE_NETWORK_HAS_PROFILE != 0).then(|| {
                let end = n.strProfileName.iter().position(|c| *c == 0).unwrap_or(256);
                String::from_utf16_lossy(&n.strProfileName[..end])
            });
            let net = Net {
                ssid,
                raw,
                signal: n.wlanSignalQuality,
                lock: Lock::of(n.dot11DefaultAuthAlgorithm, n.bSecurityEnabled.as_bool()),
                connected,
                profile,
            };
            match out.iter_mut().find(|o| o.ssid == net.ssid) {
                Some(old) if net.connected || (!old.connected && net.signal > old.signal) => {
                    *old = net
                }
                Some(_) => {}
                None => out.push(net),
            }
        }
        WlanFreeMemory(list as *const _);
        out.sort_by_key(|n| (std::cmp::Reverse(n.connected), std::cmp::Reverse(n.signal)));
        out.truncate(8);
        out
    }
}

fn join(net: &Net, user: Option<&Secret>, key: Option<&Secret>) -> Joined {
    let Some(w) = Wlan::open() else {
        return Joined::No;
    };
    let Some(guid) = w.adapter() else {
        return Joined::No;
    };
    match (&net.profile, user, key) {
        (Some(p), _, None) => join::known(w.0, &guid, p),
        (_, Some(user), Some(key)) => join::company(w.0, &guid, net, user, key),
        _ => join::new(w.0, &guid, net, key),
    }
}

fn disconnect() {
    let Some(w) = Wlan::open() else { return };
    let Some(guid) = w.adapter() else { return };
    unsafe { WlanDisconnect(w.0, &guid, None) };
}

// ---------------------------------------------------------------- Bluetooth

pub(crate) fn paired() -> Vec<Bt> {
    let mut out = Vec::new();
    let _ = (|| -> windows_core::Result<()> {
        let selector = BluetoothDevice::GetDeviceSelectorFromPairingState(true)?;
        let all = DeviceInformation::FindAllAsyncAqsFilter(&selector)?.join()?;
        for info in all {
            let Ok(device) = BluetoothDevice::FromIdAsync(&info.Id()?)?.join() else {
                continue;
            };
            let audio = device
                .ClassOfDevice()
                .and_then(|c| c.MajorClass())
                .is_ok_and(|m| m == BluetoothMajorClass::AudioVideo);
            out.push(Bt {
                address: device.BluetoothAddress()?,
                name: info.Name()?.to_string_lossy(),
                connected: device
                    .ConnectionStatus()
                    .is_ok_and(|s| s == BluetoothConnectionStatus::Connected),
                audio,
            });
        }
        Ok(())
    })();
    // The newer kind: mice, keyboards and pens. Many headphones have both, and count once.
    let _ = (|| -> windows_core::Result<()> {
        let selector = BluetoothLEDevice::GetDeviceSelectorFromPairingState(true)?;
        for info in DeviceInformation::FindAllAsyncAqsFilter(&selector)?.join()? {
            let Ok(device) = BluetoothLEDevice::FromIdAsync(&info.Id()?)?.join() else {
                continue;
            };
            let (address, name) = (device.BluetoothAddress()?, info.Name()?.to_string_lossy());
            if out.iter().any(|b| b.address == address || b.name == name) {
                continue;
            }
            out.push(Bt {
                address,
                name,
                connected: device
                    .ConnectionStatus()
                    .is_ok_and(|s| s == BluetoothConnectionStatus::Connected),
                audio: false,
            });
        }
        Ok(())
    })();
    out.sort_by_key(|b| (std::cmp::Reverse(b.connected), std::cmp::Reverse(b.audio)));
    out
}

/// The sound services of a Bluetooth device: headphones (A2DP), hands-free and headset.
const AUDIO_SERVICES: [GUID; 3] = [
    GUID::from_u128(0x0000110b_0000_1000_8000_00805f9b34fb),
    GUID::from_u128(0x0000111e_0000_1000_8000_00805f9b34fb),
    GUID::from_u128(0x00001108_0000_1000_8000_00805f9b34fb),
];

/// Windows has no call to connect one device. What the programs that do this use is the switch
/// of its sound services: turning them off lets go of the device, turning them on connects it
/// again. For letting go, they are turned on again at once so that the device can still connect
/// by itself the next time.
fn link(address: u64, connect: bool) {
    let mut info = BLUETOOTH_DEVICE_INFO {
        dwSize: size_of::<BLUETOOTH_DEVICE_INFO>() as u32,
        Address: BLUETOOTH_ADDRESS {
            Anonymous: windows::Win32::Devices::Bluetooth::BLUETOOTH_ADDRESS_0 { ullLong: address },
        },
        ..Default::default()
    };
    let set = |info: &mut BLUETOOTH_DEVICE_INFO, enable: u32| {
        for g in &AUDIO_SERVICES {
            unsafe { BluetoothSetServiceState(None, info, g, enable) };
        }
    };
    set(&mut info, 0);
    std::thread::sleep(std::time::Duration::from_millis(600));
    if connect {
        set(&mut info, 1);
        // The device takes a few seconds to answer.
        std::thread::sleep(std::time::Duration::from_millis(3000));
    } else {
        // Left off for a moment so that the connection is really gone, then given back.
        std::thread::sleep(std::time::Duration::from_millis(600));
        set(&mut info, 1);
    }
}
