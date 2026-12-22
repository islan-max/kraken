//! Where the news of the bar come from: Windows says when the protection, the updates, the
//! location, the VPN, the Wi-Fi signal, the Bluetooth and the charge of the headset change, and
//! only then is something read. One thread sleeps until one of them happens.

use std::ffi::c_void;
use std::sync::atomic::{AtomicI32, Ordering};

use kraken_core::info;
use kraken_core::win::WideStr;
use windows::Devices::Bluetooth::{BluetoothConnectionStatus, BluetoothDevice, BluetoothLEDevice};
use windows::Devices::Enumeration::{
    DeviceInformation, DeviceInformationKind, DeviceInformationUpdate, DeviceWatcher,
};
use windows::Devices::Radios::{Radio, RadioKind};
use windows::Foundation::Collections::IIterable;
use windows::Foundation::{IPropertyValue, TypedEventHandler};
use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0};
use windows::Win32::NetworkManagement::IpHelper::{
    CancelMibChangeNotify2, MIB_IPINTERFACE_ROW, MIB_NOTIFICATION_TYPE, NotifyIpInterfaceChange,
};
use windows::Win32::NetworkManagement::WiFi::{
    L2_NOTIFICATION_DATA, WLAN_NOTIFICATION_SOURCE_MSM, WlanCloseHandle, WlanOpenHandle,
    WlanRegisterNotification, wlan_notification_msm_signal_quality_change,
};
use windows::Win32::Networking::WinSock::AF_UNSPEC;
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize};
use windows::Win32::System::Power::{
    DEVICE_NOTIFY_SUBSCRIBE_PARAMETERS, HPOWERNOTIFY, PowerSettingRegisterNotification,
    PowerSettingUnregisterNotification,
};
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_NOTIFY, REG_NOTIFY_CHANGE_LAST_SET,
    REG_NOTIFY_CHANGE_NAME, REG_NOTIFY_FILTER, RegCloseKey, RegNotifyChangeKeyValue, RegOpenKeyExW,
};
use windows::Win32::System::SecurityCenter::{WscRegisterForChanges, WscUnRegisterChanges};
use windows::Win32::System::SystemServices::GUID_POWER_SAVING_STATUS;
use windows::Win32::System::Threading::{CreateEventW, INFINITE, SetEvent, WaitForMultipleObjects};
use windows::Win32::UI::WindowsAndMessaging::DEVICE_NOTIFY_CALLBACK;
use windows::core::{GUID, HSTRING, Interface, Ref, Result};

use crate::status::{
    self, NO_CHARGE, WM_BLUETOOTH_NEWS, WM_HEADSET_READ, WM_NETWORK, WM_NOTICE_NEWS, tell_bar,
};

/// The charge of a Bluetooth device, as one of its parts keeps it.
const BATTERY: &str = "{104EA319-6EE2-4701-BD47-8DDBF425BBE5} 2";

/// Everything the bar hears about while this lives.
pub struct Watch {
    quit: HANDLE,
    output: HANDLE,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Watch {
    pub fn new() -> Option<Self> {
        let event = || unsafe { CreateEventW(None, false, false, None) }.ok();
        let (quit, output) = (event()?, event()?);
        let (q, o) = (quit.0 as isize, output.0 as isize);
        let thread = std::thread::Builder::new()
            .name("kraken-avisos".into())
            .spawn(move || listen(HANDLE(q as *mut _), HANDLE(o as *mut _)))
            .inspect_err(|e| info!("barra de cima: sem os avisos do Windows ({e})"))
            .ok()?;
        Some(Watch {
            quit,
            output,
            thread: Some(thread),
        })
    }

    /// The sound comes out of another device: another headset to hear the charge of.
    pub fn output_changed(&self) {
        let _ = unsafe { SetEvent(self.output) };
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        unsafe {
            let _ = SetEvent(self.quit);
            if let Some(t) = self.thread.take() {
                let _ = t.join();
            }
            let _ = CloseHandle(self.quit);
            let _ = CloseHandle(self.output);
        }
    }
}

fn listen(quit: HANDLE, output: HANDLE) {
    let com = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok();
    {
        let _system = System::hear();
        let _bluetooth = hear_bluetooth();
        let mut _headset = hear_headset();
        const VERSION: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion";
        const USES: &str = r"CapabilityAccessManager\ConsentStore\location";
        let mut keys: Vec<Key> = [
            // An update that waits for a restart creates a key inside one of these two.
            (HKEY_LOCAL_MACHINE, r"WindowsUpdate\Auto Update", false),
            (HKEY_LOCAL_MACHINE, "Component Based Servicing", false),
            // Who used the location, and until when.
            (HKEY_CURRENT_USER, USES, true),
        ]
        .into_iter()
        .filter_map(|(root, path, deep)| Key::hear(root, &format!(r"{VERSION}\{path}"), deep))
        .collect();
        loop {
            let mut all = vec![quit, output];
            all.extend(keys.iter().map(|k| k.changed));
            let woke = unsafe { WaitForMultipleObjects(&all, false, INFINITE) };
            match woke.0.wrapping_sub(WAIT_OBJECT_0.0) as usize {
                0 => break,
                // The old one stops first.
                1 => {
                    drop(_headset);
                    _headset = hear_headset();
                }
                n if n < all.len() => {
                    // Asked again before anyone looks, so that nothing is lost in between.
                    if !keys[n - 2].ask() {
                        keys.remove(n - 2);
                    }
                    tell_bar(WM_NOTICE_NEWS, 0);
                }
                _ => break,
            }
        }
    }
    if com {
        unsafe { CoUninitialize() };
    }
}

/// A key of the registry whose changes set an event.
struct Key {
    key: HKEY,
    changed: HANDLE,
    deep: bool,
}

impl Key {
    fn hear(root: HKEY, path: &str, deep: bool) -> Option<Self> {
        let mut key = HKEY::default();
        let path = WideStr::new(path);
        unsafe { RegOpenKeyExW(root, path.pcwstr(), None, KEY_NOTIFY, &mut key) }
            .is_ok()
            .then_some(())?;
        let k = Key {
            key,
            changed: unsafe { CreateEventW(None, false, false, None) }.unwrap_or_default(),
            deep,
        };
        (!k.changed.is_invalid() && k.ask()).then_some(k)
    }

    /// Windows tells one change for each time it is asked.
    fn ask(&self) -> bool {
        let what = if self.deep {
            REG_NOTIFY_FILTER(REG_NOTIFY_CHANGE_NAME.0 | REG_NOTIFY_CHANGE_LAST_SET.0)
        } else {
            REG_NOTIFY_CHANGE_NAME
        };
        unsafe { RegNotifyChangeKeyValue(self.key, self.deep, what, Some(self.changed), true) }
            .is_ok()
    }
}

impl Drop for Key {
    fn drop(&mut self) {
        unsafe {
            let _ = RegCloseKey(self.key);
            let _ = CloseHandle(self.changed);
        }
    }
}

// ---------------------------------------------------------------- by function

/// What Windows tells by calling a function of ours.
#[derive(Default)]
struct System {
    protection: HANDLE,
    addresses: HANDLE,
    wifi: HANDLE,
    saver: Option<HPOWERNOTIFY>,
}

impl System {
    fn hear() -> Self {
        let mut s = System::default();
        unsafe {
            let nobody = std::ptr::null_mut();
            let _ = WscRegisterForChanges(nobody, &mut s.protection, Some(on_protection), nobody);
            // A VPN that does not take over the internet only shows up here.
            let _ = NotifyIpInterfaceChange(
                AF_UNSPEC,
                Some(on_addresses),
                None,
                false.into(),
                &mut s.addresses,
            );
            let mut version = 0;
            // There may be no Wi-Fi in this PC.
            if WlanOpenHandle(2, None, &mut version, &mut s.wifi) == 0 {
                let asked = WlanRegisterNotification(
                    s.wifi,
                    WLAN_NOTIFICATION_SOURCE_MSM,
                    true,
                    Some(on_wifi),
                    None,
                    None,
                    None,
                );
                if asked != 0 {
                    info!("barra de cima: sem o sinal do Wi-Fi ({asked})");
                }
            }
            let call = DEVICE_NOTIFY_SUBSCRIBE_PARAMETERS {
                Callback: Some(on_saver),
                Context: nobody,
            };
            let mut saver = std::ptr::null_mut();
            let asked = PowerSettingRegisterNotification(
                &GUID_POWER_SAVING_STATUS,
                DEVICE_NOTIFY_CALLBACK,
                HANDLE(&call as *const _ as *mut _),
                &mut saver,
            );
            s.saver = asked.is_ok().then_some(HPOWERNOTIFY(saver as _));
        }
        s
    }
}

impl Drop for System {
    fn drop(&mut self) {
        unsafe {
            if !self.protection.is_invalid() {
                let _ = WscUnRegisterChanges(self.protection);
            }
            if !self.addresses.is_invalid() {
                let _ = CancelMibChangeNotify2(self.addresses);
            }
            if !self.wifi.is_invalid() {
                WlanCloseHandle(self.wifi, None);
            }
            if let Some(h) = self.saver {
                let _ = PowerSettingUnregisterNotification(h);
            }
        }
    }
}

unsafe extern "system" fn on_protection(_: *mut c_void) -> u32 {
    tell_bar(WM_NOTICE_NEWS, 0);
    0
}

unsafe extern "system" fn on_addresses(
    _: *const c_void,
    _: *const MIB_IPINTERFACE_ROW,
    _: MIB_NOTIFICATION_TYPE,
) {
    tell_bar(WM_NOTICE_NEWS, 0);
}

unsafe extern "system" fn on_saver(_: *const c_void, _: u32, _: *const c_void) -> u32 {
    tell_bar(WM_NOTICE_NEWS, 0);
    0
}

/// The signal, 0–100, the last time the bar was told. It trembles all the time by a point or two.
static SIGNAL: AtomicI32 = AtomicI32::new(-100);

unsafe extern "system" fn on_wifi(news: *mut L2_NOTIFICATION_DATA, _: *mut c_void) {
    let Some(n) = (unsafe { news.as_ref() }) else {
        return;
    };
    if n.NotificationCode != wlan_notification_msm_signal_quality_change.0 as u32
        || n.pData.is_null()
        || (n.dwDataSize as usize) < size_of::<u32>()
    {
        return;
    }
    let now = unsafe { *(n.pData as *const u32) } as i32;
    if (now - SIGNAL.load(Ordering::Relaxed)).abs() >= 5 {
        SIGNAL.store(now, Ordering::Relaxed);
        tell_bar(WM_NETWORK, 1);
    }
}

// ---------------------------------------------------------------- Bluetooth

/// A watcher that stops when it goes away.
struct Watcher(DeviceWatcher);

impl Drop for Watcher {
    fn drop(&mut self) {
        let _ = self.0.Stop();
    }
}

/// The radio being turned on or off, and what connects to it. A radio plugged in later is seen
/// by `WM_DEVICECHANGE`.
fn hear_bluetooth() -> (Vec<Radio>, Vec<Watcher>) {
    let radios = Radio::GetRadiosAsync()
        .and_then(|r| r.join())
        .map(|all| {
            all.into_iter()
                .filter(|r| r.Kind().is_ok_and(|k| k == RadioKind::Bluetooth))
                .inspect(|r| {
                    let _ = r.StateChanged(&TypedEventHandler::new(|_, _| {
                        tell_bar(WM_BLUETOOTH_NEWS, 0);
                        Ok(())
                    }));
                })
                .collect()
        })
        .unwrap_or_default();
    let on = BluetoothConnectionStatus::Connected;
    let watchers = [
        BluetoothDevice::GetDeviceSelectorFromConnectionStatus(on),
        BluetoothLEDevice::GetDeviceSelectorFromConnectionStatus(on),
    ]
    .into_iter()
    .flatten()
    .filter_map(|filter| connections(&filter).ok())
    .collect();
    (radios, watchers)
}

fn connections(filter: &HSTRING) -> Result<Watcher> {
    let w = DeviceInformation::CreateWatcherAqsFilter(filter)?;
    w.Added(&TypedEventHandler::new(|_, _| {
        tell_bar(WM_BLUETOOTH_NEWS, 0);
        Ok(())
    }))?;
    w.Removed(&TypedEventHandler::new(|_, _| {
        tell_bar(WM_BLUETOOTH_NEWS, 0);
        Ok(())
    }))?;
    // Without hearing updates Windows does not say who left.
    w.Updated(&TypedEventHandler::new(|_, _| Ok(())))?;
    w.Start()?;
    Ok(Watcher(w))
}

/// The charge of the Bluetooth device that sounds now, if it tells Windows. It is kept by one of
/// the device's own parts, so it is found by the container they share.
fn hear_headset() -> Option<Watcher> {
    tell_bar(WM_HEADSET_READ, NO_CHARGE);
    let container = status::output_container()?;
    // The parts of the PC itself are together in this one: hundreds, and none is a headset.
    // Looking through them cost 83 ms of processor.
    if container == GUID::from_u128(0x00000000_0000_0000_ffff_ffffffffffff) {
        return None;
    }
    headset_watcher(&container)
        .inspect_err(|e| info!("barra de cima: sem a carga do fone ({e})"))
        .ok()
}

fn headset_watcher(container: &GUID) -> Result<Watcher> {
    let filter = HSTRING::from(format!("System.Devices.ContainerId:=\"{{{container:?}}}\""));
    let wanted: IIterable<HSTRING> = vec![HSTRING::from(BATTERY)].into();
    let w = DeviceInformation::CreateWatcherWithKindAqsFilterAndAdditionalProperties(
        &filter,
        &wanted,
        DeviceInformationKind::Device,
    )?;
    w.Added(&TypedEventHandler::new(|_, d: Ref<DeviceInformation>| {
        let d = d.ok()?;
        told_charge(&d.Id()?, d.Properties()?.Lookup(&HSTRING::from(BATTERY)));
        Ok(())
    }))?;
    w.Updated(&TypedEventHandler::new(
        |_, d: Ref<DeviceInformationUpdate>| {
            let d = d.ok()?;
            told_charge(&d.Id()?, d.Properties()?.Lookup(&HSTRING::from(BATTERY)));
            Ok(())
        },
    ))?;
    w.Start()?;
    Ok(Watcher(w))
}

fn told_charge(id: &HSTRING, value: Result<windows::core::IInspectable>) {
    // Only what comes by Bluetooth.
    if !id.to_string_lossy().starts_with("BTH") {
        return;
    }
    let charge = value
        .and_then(|v| v.cast::<IPropertyValue>())
        .and_then(|v| v.GetUInt8());
    if let Ok(c) = charge {
        tell_bar(WM_HEADSET_READ, c.min(100) as usize);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Not a check: what Windows tells in a minute and a half (`--ignored --nocapture`).
    #[test]
    #[ignore = "espera o Windows avisar"]
    fn what_windows_tells() {
        let w = Watch::new().unwrap();
        for _ in 0..90 {
            std::thread::sleep(std::time::Duration::from_secs(1));
            let told = std::mem::take(&mut *status::TOLD.lock().unwrap());
            if !told.is_empty() {
                println!("{told:?}");
            }
        }
        drop(w);
    }
}
