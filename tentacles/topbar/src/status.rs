//! What the right side of the bar shows. Windows tells when something changes (see watch.rs), so
//! nothing here keeps asking.

use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};

use windows::Devices::Bluetooth::{BluetoothConnectionStatus, BluetoothDevice, BluetoothLEDevice};
use windows::Devices::Enumeration::DeviceInformation;
use windows::Devices::Radios::{Radio, RadioKind, RadioState};
use windows::Networking::Connectivity::{
    NetworkConnectivityLevel, NetworkInformation, NetworkStatusChangedEventHandler,
};
use windows::Win32::Foundation::{HWND, LPARAM, PROPERTYKEY, WPARAM};
use windows::Win32::Media::Audio::Endpoints::{
    IAudioEndpointVolume, IAudioEndpointVolumeCallback, IAudioEndpointVolumeCallback_Impl,
};
use windows::Win32::Media::Audio::{
    AUDIO_VOLUME_NOTIFICATION_DATA, DEVICE_STATE, EDataFlow, ERole, IMMDevice, IMMDeviceEnumerator,
    IMMNotificationClient, IMMNotificationClient_Impl, MMDeviceEnumerator, eCapture, eConsole,
    eRender,
};
use windows::Win32::System::Com::STGM_READ;
use windows::Win32::System::Com::StructuredStorage::{PropVariantToGUID, PropVariantToUInt32};
use windows::Win32::System::Com::{
    CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize,
};
use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};
use windows::core::{GUID, PCWSTR, Result};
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
/// The island says if rain is coming; wParam is 1 or 0.
pub const WM_RAIN: u32 = WM_APP + 8;
/// The small notices were read; wParam is the [`alerts::Set`] as bits.
pub const WM_ALERTS_READ: u32 = WM_APP + 7;
/// The charge of the headset that sounds now was read; wParam is 0..=100, or [`NO_CHARGE`].
pub const WM_HEADSET_READ: u32 = WM_APP + 9;
pub const NO_CHARGE: usize = 255;
// 10 is the strip of explorer, in lib.rs.
/// Something one of the notices comes from changed: read them again.
pub const WM_NOTICE_NEWS: u32 = WM_APP + 11;
/// The Bluetooth changed: read it again.
pub const WM_BLUETOOTH_NEWS: u32 = WM_APP + 12;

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
    LISTENERS.iter().for_each(|l| post(l, msg, w));
}

/// What the island has no use for.
pub(crate) fn tell_bar(msg: u32, w: usize) {
    #[cfg(test)]
    TOLD.lock().unwrap().push((msg - WM_APP, w));
    post(&LISTENERS[Ear::Bar as usize], msg, w);
}

/// What the bar would have been told, for the tests.
#[cfg(test)]
pub static TOLD: std::sync::Mutex<Vec<(u32, usize)>> = std::sync::Mutex::new(Vec::new());

fn post(to: &AtomicIsize, msg: u32, w: usize) {
    let h = to.load(Ordering::Relaxed);
    if h != 0 {
        unsafe {
            let _ = PostMessageW(Some(HWND(h as *mut _)), msg, WPARAM(w), LPARAM(0));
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
    /// Connected, but nothing goes out: no internet, or a page to sign in first.
    NoInternet,
}

impl Network {
    pub fn pack(self) -> usize {
        match self {
            Network::Off => 0,
            Network::Cable => 1,
            Network::Wifi(n) => 2 + n as usize,
            Network::NoInternet => 7,
        }
    }
    pub fn unpack(v: usize) -> Self {
        match v {
            0 => Network::Off,
            1 => Network::Cable,
            7 => Network::NoInternet,
            n => Network::Wifi((n - 2).min(4) as u8),
        }
    }
}

/// Reads the network away from the bar's thread (it can take a while) and posts the answer.
pub fn read_network() {
    std::thread::spawn(|| unsafe {
        let started = CoInitializeEx(None, COINIT_MULTITHREADED).is_ok();
        let now = (|| -> Result<Network> {
            let Ok(p) = NetworkInformation::GetInternetConnectionProfile() else {
                // No way out, but something may still be connected.
                let linked = NetworkInformation::GetConnectionProfiles()?
                    .into_iter()
                    .any(|p| {
                        p.GetNetworkConnectivityLevel()
                            .is_ok_and(|l| l != NetworkConnectivityLevel::None)
                    });
                return Ok(if linked {
                    Network::NoInternet
                } else {
                    Network::Off
                });
            };
            if p.GetNetworkConnectivityLevel()? != NetworkConnectivityLevel::InternetAccess {
                return Ok(Network::NoInternet);
            }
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

/// For the island, which knows the forecast.
pub fn tell_rain(on: bool) {
    tell(WM_RAIN, on as usize);
}

/// Reads the small notices away from the bar's thread, like [`read_network`].
pub fn read_alerts() {
    std::thread::spawn(|| tell(WM_ALERTS_READ, crate::alerts::read().bits()));
}

/// Windows does not tell when a disk fills up. Looking costs 0.02 ms, so it goes along with the
/// clock, which wakes up at each minute anyway.
pub fn look_at_disks() {
    static LOW: AtomicBool = AtomicBool::new(false);
    std::thread::spawn(|| {
        let now = crate::alerts::disk_low();
        if LOW.swap(now, Ordering::Relaxed) != now {
            tell_bar(WM_NOTICE_NEWS, 0);
        }
    });
}

/// The name of the device the sound comes out of.
pub fn output_name() -> Option<String> {
    const NAME: PROPERTYKEY = PROPERTYKEY {
        fmtid: windows::core::GUID::from_u128(0xa45c254e_df1c_4efd_8020_67d146a850e0),
        pid: 14,
    };
    unsafe {
        let devices: IMMDeviceEnumerator =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok()?;
        let device = devices.GetDefaultAudioEndpoint(eRender, eConsole).ok()?;
        let value = device
            .OpenPropertyStore(STGM_READ)
            .ok()?
            .GetValue(&NAME)
            .ok()?;
        let name = windows::Win32::System::Com::StructuredStorage::PropVariantToStringAlloc(&value)
            .ok()?;
        let text = name.to_string().ok();
        windows::Win32::System::Com::CoTaskMemFree(Some(name.0 as *const _));
        text
    }
}

/// What the device the sound comes out of has in common with its other parts.
pub(crate) fn output_container() -> Option<GUID> {
    const CONTAINER: PROPERTYKEY = PROPERTYKEY {
        fmtid: GUID::from_u128(0x8c7ed206_3f8a_4827_b3ab_ae9e1faefc6c),
        pid: 2,
    };
    unsafe {
        let devices: IMMDeviceEnumerator =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok()?;
        let device = devices.GetDefaultAudioEndpoint(eRender, eConsole).ok()?;
        let value = device
            .OpenPropertyStore(STGM_READ)
            .ok()?
            .GetValue(&CONTAINER)
            .ok()?;
        PropVariantToGUID(&value).ok()
    }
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

/// Where the sound comes out, as far as Windows says.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum Output {
    /// Speakers of the PC or of a box: the symbol follows the level.
    #[default]
    Speakers,
    Headphones,
    /// A screen or a TV, by HDMI or DisplayPort.
    Screen,
}

impl Output {
    /// `PKEY_AudioEndpoint_FormFactor`.
    fn of(form: u32) -> Self {
        match form {
            3 | 5 => Output::Headphones,
            9 => Output::Screen,
            _ => Output::Speakers,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Volume {
    pub level: f32,
    pub muted: bool,
    pub output: Output,
}

/// The sound device in use.
pub struct Audio {
    devices: IMMDeviceEnumerator,
    on_device: IMMNotificationClient,
    on_volume: IAudioEndpointVolumeCallback,
    now: Option<IAudioEndpointVolume>,
    /// The microphone Windows uses; its mute also tells the bar.
    mic: Option<IAudioEndpointVolume>,
    output: Output,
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
                mic: None,
                output: Output::default(),
            };
            a.reconnect();
            Ok(a)
        }
    }

    /// Follows the device Windows uses now; there may be none.
    pub fn reconnect(&mut self) {
        self.leave();
        let device = unsafe { self.devices.GetDefaultAudioEndpoint(eRender, eConsole).ok() };
        self.output = device.as_ref().map_or(Output::default(), form_factor);
        self.mic = unsafe {
            self.devices
                .GetDefaultAudioEndpoint(eCapture, eConsole)
                .and_then(|d| d.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None))
                .inspect(|v| {
                    let _ = v.RegisterControlChangeNotify(&self.on_volume);
                })
                .ok()
        };
        self.now = device.and_then(|d| unsafe {
            d.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None)
                .inspect(|v| {
                    let _ = v.RegisterControlChangeNotify(&self.on_volume);
                })
                .ok()
        });
    }

    fn leave(&mut self) {
        if let Some(v) = self.mic.take() {
            unsafe {
                let _ = v.UnregisterControlChangeNotify(&self.on_volume);
            }
        }
        if let Some(v) = self.now.take() {
            unsafe {
                let _ = v.UnregisterControlChangeNotify(&self.on_volume);
            }
        }
    }

    /// Muted for the whole of Windows; no microphone is not muted.
    pub fn mic_muted(&self) -> bool {
        let Some(v) = &self.mic else { return false };
        unsafe { v.GetMute() }.is_ok_and(|m| m.as_bool())
    }

    pub fn read(&self) -> Option<Volume> {
        let v = self.now.as_ref()?;
        unsafe {
            Some(Volume {
                level: v.GetMasterVolumeLevelScalar().ok()?,
                muted: v.GetMute().ok()?.as_bool(),
                output: self.output,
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

fn form_factor(d: &IMMDevice) -> Output {
    const KEY: PROPERTYKEY = PROPERTYKEY {
        fmtid: windows::core::GUID::from_u128(0x1da5d803_d492_4edd_8c23_e0c0ffee7f0e),
        pid: 0,
    };
    unsafe {
        let form = d
            .OpenPropertyStore(STGM_READ)
            .and_then(|s| s.GetValue(&KEY))
            .and_then(|v| PropVariantToUInt32(&v));
        form.map_or(Output::default(), Output::of)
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
            Network::NoInternet,
        ] {
            assert_eq!(Network::unpack(n.pack()), n);
        }
    }

    #[test]
    fn the_output_comes_from_the_form_factor() {
        assert_eq!(Output::of(1), Output::Speakers);
        assert_eq!(Output::of(3), Output::Headphones);
        assert_eq!(Output::of(5), Output::Headphones);
        assert_eq!(Output::of(9), Output::Screen);
        assert_eq!(Output::of(10), Output::Speakers);
    }

    /// Processor time of this program, in milliseconds.
    fn spent() -> f64 {
        use windows::Win32::Foundation::FILETIME;
        use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};
        let [mut made, mut ended, mut kernel, mut user] = [FILETIME::default(); 4];
        let me = unsafe { GetCurrentProcess() };
        unsafe { GetProcessTimes(me, &mut made, &mut ended, &mut kernel, &mut user) }.unwrap();
        let ms = |t: FILETIME| (((t.dwHighDateTime as u64) << 32) | t.dwLowDateTime as u64) as f64;
        (ms(kernel) + ms(user)) / 1e4
    }

    /// What each read of the bar costs, in processor time.
    #[test]
    #[ignore = "mede o tempo de verdade"]
    fn what_each_read_costs() {
        // As in kraken, where the island keeps one open: closing the last one drops everything.
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        let time = |name: &str, f: &dyn Fn()| {
            f();
            std::thread::sleep(std::time::Duration::from_secs(1));
            let (before, t) = (spent(), std::time::Instant::now());
            for _ in 0..10 {
                f();
            }
            let took = t.elapsed().as_secs_f64() * 100.0;
            std::thread::sleep(std::time::Duration::from_secs(1));
            let cpu = (spent() - before) / 10.0;
            println!("{name}: {cpu:.1} ms de processador, {took:.1} ms de espera");
        };
        let wait = |f: fn()| {
            f();
            std::thread::sleep(std::time::Duration::from_millis(600));
        };
        time("rede", &|| wait(read_network));
        time("bluetooth", &|| wait(read_bluetooth));
        time("avisos", &|| {
            crate::alerts::read();
        });
    }
}
