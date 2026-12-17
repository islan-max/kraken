//! What the right side of the bar shows. Windows tells when the sound and the network change, so
//! nothing here keeps asking.

use std::sync::atomic::{AtomicIsize, Ordering};

use windows::Devices::Bluetooth::{BluetoothConnectionStatus, BluetoothDevice, BluetoothLEDevice};
use windows::Devices::Enumeration::DeviceInformation;
use windows::Devices::Radios::{Radio, RadioKind, RadioState};
use windows::Networking::Connectivity::{NetworkInformation, NetworkStatusChangedEventHandler};
use windows::Win32::Foundation::{HWND, LPARAM, PROPERTYKEY, WPARAM};
use windows::Win32::Media::Audio::Endpoints::{
    IAudioEndpointVolume, IAudioEndpointVolumeCallback, IAudioEndpointVolumeCallback_Impl,
};
use windows::Win32::Media::Audio::{
    AUDIO_VOLUME_NOTIFICATION_DATA, DEVICE_STATE, EDataFlow, ERole, IMMDeviceEnumerator,
    IMMNotificationClient, IMMNotificationClient_Impl, MMDeviceEnumerator, eConsole, eRender,
};
use windows::Win32::System::Com::{
    CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize,
};
use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};
use windows::core::{PCWSTR, Result};
use windows_core::implement;

/// The sound level or the mute changed.
pub const WM_VOLUME: u32 = WM_APP + 1;
/// Another sound device is in use.
pub const WM_DEVICE: u32 = WM_APP + 2;
/// Something about the network changed: read it again.
pub const WM_NETWORK: u32 = WM_APP + 3;
/// The network was read; wParam is [`Network::pack`].
pub const WM_NETWORK_READ: u32 = WM_APP + 4;

/// How light the bar is behind the text; see strip.rs.
pub const WM_INK: u32 = WM_APP + 5;
/// The Bluetooth was read; wParam is the [`Bluetooth`] as a number.
pub const WM_BLUETOOTH_READ: u32 = WM_APP + 6;

/// Who hears about changes.
#[derive(Clone, Copy)]
pub enum Ear {
    Bar,
    Island,
}

/// The window of each one, for any thread.
static LISTENERS: [AtomicIsize; 2] = [const { AtomicIsize::new(0) }; 2];

/// An empty window stops it.
pub fn listen(who: Ear, hwnd: HWND) {
    LISTENERS[who as usize].store(hwnd.0 as isize, Ordering::Relaxed);
}

fn tell(msg: u32, w: usize) {
    for l in &LISTENERS {
        let h = l.load(Ordering::Relaxed);
        if h != 0 {
            unsafe {
                let _ = PostMessageW(Some(HWND(h as *mut _)), msg, WPARAM(w), LPARAM(0));
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum Network {
    #[default]
    Off,
    Cable,
    /// Signal, 0–4.
    Wifi(u8),
}

impl Network {
    pub fn pack(self) -> usize {
        match self {
            Network::Off => 0,
            Network::Cable => 1,
            Network::Wifi(n) => 2 + n as usize,
        }
    }
    pub fn unpack(v: usize) -> Self {
        match v {
            0 => Network::Off,
            1 => Network::Cable,
            n => Network::Wifi((n - 2).min(4) as u8),
        }
    }
}

/// Reads the network away from the bar's thread (it can take a while) and posts the answer.
pub fn read_network() {
    std::thread::spawn(|| unsafe {
        let started = CoInitializeEx(None, COINIT_MULTITHREADED).is_ok();
        let now = (|| -> Result<Network> {
            let p = NetworkInformation::GetInternetConnectionProfile()?;
            if !p.IsWlanConnectionProfile()? {
                return Ok(Network::Cable);
            }
            // Windows counts 0–5.
            let bars = p.GetSignalBars().and_then(|b| b.Value()).unwrap_or(5);
            Ok(Network::Wifi(bars.min(4)))
        })();
        tell(WM_NETWORK_READ, now.unwrap_or_default().pack());
        if started {
            CoUninitialize();
        }
    });
}

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum Bluetooth {
    /// This PC has none.
    #[default]
    Missing,
    Off,
    On,
    /// Some device is connected.
    Connected,
}

impl Bluetooth {
    pub fn unpack(v: usize) -> Self {
        use Bluetooth::*;
        [Missing, Off, On, Connected][v.min(3)]
    }
}

/// Like [`read_network`].
pub fn read_bluetooth() {
    std::thread::spawn(|| unsafe {
        let started = CoInitializeEx(None, COINIT_MULTITHREADED).is_ok();
        let now = (|| -> Result<Bluetooth> {
            let mut state = Bluetooth::Missing;
            for r in Radio::GetRadiosAsync()?.join()? {
                if r.Kind()? == RadioKind::Bluetooth {
                    state = if r.State()? == RadioState::On {
                        Bluetooth::On
                    } else {
                        Bluetooth::Off
                    };
                }
            }
            if state != Bluetooth::On {
                return Ok(state);
            }
            for filter in [
                BluetoothDevice::GetDeviceSelectorFromConnectionStatus(
                    BluetoothConnectionStatus::Connected,
                )?,
                BluetoothLEDevice::GetDeviceSelectorFromConnectionStatus(
                    BluetoothConnectionStatus::Connected,
                )?,
            ] {
                let found = DeviceInformation::FindAllAsyncAqsFilter(&filter)?.join()?;
                if found.Size()? > 0 {
                    return Ok(Bluetooth::Connected);
                }
            }
            Ok(state)
        })();
        tell(WM_BLUETOOTH_READ, now.unwrap_or_default() as usize);
        if started {
            CoUninitialize();
        }
    });
}

/// Keeps listening to the network while it lives.
pub struct NetworkWatch(i64);

impl NetworkWatch {
    pub fn new() -> Option<Self> {
        let heard = NetworkStatusChangedEventHandler::new(|_| {
            tell(WM_NETWORK, 0);
            Ok(())
        });
        NetworkInformation::NetworkStatusChanged(&heard)
            .ok()
            .map(NetworkWatch)
    }
}

impl Drop for NetworkWatch {
    fn drop(&mut self) {
        let _ = NetworkInformation::RemoveNetworkStatusChanged(self.0);
    }
}

#[implement(IAudioEndpointVolumeCallback)]
struct OnVolume;

impl IAudioEndpointVolumeCallback_Impl for OnVolume_Impl {
    fn OnNotify(&self, _: *mut AUDIO_VOLUME_NOTIFICATION_DATA) -> Result<()> {
        tell(WM_VOLUME, 0);
        Ok(())
    }
}

#[implement(IMMNotificationClient)]
struct OnDevice;

impl IMMNotificationClient_Impl for OnDevice_Impl {
    fn OnDeviceStateChanged(&self, _: &PCWSTR, _: DEVICE_STATE) -> Result<()> {
        Ok(())
    }
    fn OnDeviceAdded(&self, _: &PCWSTR) -> Result<()> {
        Ok(())
    }
    fn OnDeviceRemoved(&self, _: &PCWSTR) -> Result<()> {
        Ok(())
    }
    fn OnDefaultDeviceChanged(&self, flow: EDataFlow, role: ERole, _: &PCWSTR) -> Result<()> {
        if flow == eRender && role == eConsole {
            tell(WM_DEVICE, 0);
        }
        Ok(())
    }
    fn OnPropertyValueChanged(&self, _: &PCWSTR, _: &PROPERTYKEY) -> Result<()> {
        Ok(())
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Volume {
    pub level: f32,
    pub muted: bool,
}

/// The sound device in use.
pub struct Audio {
    devices: IMMDeviceEnumerator,
    on_device: IMMNotificationClient,
    on_volume: IAudioEndpointVolumeCallback,
    now: Option<IAudioEndpointVolume>,
}

impl Audio {
    pub fn new() -> Result<Self> {
        unsafe {
            let devices: IMMDeviceEnumerator =
                CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
            let on_device: IMMNotificationClient = OnDevice.into();
            devices.RegisterEndpointNotificationCallback(&on_device)?;
            let mut a = Audio {
                devices,
                on_device,
                on_volume: OnVolume.into(),
                now: None,
            };
            a.reconnect();
            Ok(a)
        }
    }

    /// Follows the device Windows uses now; there may be none.
    pub fn reconnect(&mut self) {
        self.leave();
        self.now = unsafe {
            self.devices
                .GetDefaultAudioEndpoint(eRender, eConsole)
                .and_then(|d| d.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None))
                .inspect(|v| {
                    let _ = v.RegisterControlChangeNotify(&self.on_volume);
                })
                .ok()
        };
    }

    fn leave(&mut self) {
        if let Some(v) = self.now.take() {
            unsafe {
                let _ = v.UnregisterControlChangeNotify(&self.on_volume);
            }
        }
    }

    pub fn read(&self) -> Option<Volume> {
        let v = self.now.as_ref()?;
        unsafe {
            Some(Volume {
                level: v.GetMasterVolumeLevelScalar().ok()?,
                muted: v.GetMute().ok()?.as_bool(),
            })
        }
    }

    /// Turning it up also takes the mute off, like the keys of the keyboard.
    pub fn nudge(&self, step: f32) {
        if let (Some(v), Some(now)) = (&self.now, self.read()) {
            unsafe {
                let level = (now.level + step).clamp(0.0, 1.0);
                let _ = v.SetMasterVolumeLevelScalar(level, std::ptr::null());
                if step > 0.0 && now.muted {
                    let _ = v.SetMute(false, std::ptr::null());
                }
            }
        }
    }

    pub fn toggle_mute(&self) {
        if let (Some(v), Some(now)) = (&self.now, self.read()) {
            unsafe {
                let _ = v.SetMute(!now.muted, std::ptr::null());
            }
        }
    }
}

impl Drop for Audio {
    fn drop(&mut self) {
        self.leave();
        unsafe {
            let _ = self
                .devices
                .UnregisterEndpointNotificationCallback(&self.on_device);
        }
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Battery {
    pub percent: u8,
    pub plugged: bool,
}

/// None on a PC without a battery.
pub fn battery() -> Option<Battery> {
    let mut s = SYSTEM_POWER_STATUS::default();
    unsafe { GetSystemPowerStatus(&mut s) }.ok()?;
    // 128: there is no battery; 255: unknown.
    let missing = s.BatteryFlag == 255 || s.BatteryFlag & 128 != 0;
    (!missing && s.BatteryLifePercent <= 100).then_some(Battery {
        percent: s.BatteryLifePercent,
        plugged: s.ACLineStatus == 1,
    })
}

const DAYS: [&str; 7] = ["dom", "seg", "ter", "qua", "qui", "sex", "sáb"];
const MONTHS: [&str; 12] = [
    "jan", "fev", "mar", "abr", "mai", "jun", "jul", "ago", "set", "out", "nov", "dez",
];

/// "qua 16 dez", "14:32" and the milliseconds until the next minute.
pub fn clock() -> (String, String, u32) {
    let t = unsafe { GetLocalTime() };
    let day = DAYS[t.wDayOfWeek as usize % 7];
    let month = MONTHS[(t.wMonth as usize + 11) % 12];
    (
        format!("{day} {} {month}", t.wDay),
        format!("{:02}:{:02}", t.wHour, t.wMinute),
        60_000u32.saturating_sub(t.wSecond as u32 * 1000 + t.wMilliseconds as u32) + 20,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_network_survives_the_message() {
        for n in [
            Network::Off,
            Network::Cable,
            Network::Wifi(0),
            Network::Wifi(4),
        ] {
            assert_eq!(Network::unpack(n.pack()), n);
        }
    }
}
