//! The volume of each app that has sound: the audio sessions of Windows, the same ones that its
//! volume mixer shows. A thread lives only while the panel is open. It reads the list once, then
//! sleeps until Windows says that something changed (a new app with sound, a volume, another
//! device) or until the panel asks for a change.

use std::collections::HashMap;
use std::collections::hash_map::Entry;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};

use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
use windows::Win32::Foundation::{HWND, LPARAM, PROPERTYKEY, S_OK, WPARAM};
use windows::Win32::Media::Audio::{
    AudioSessionDisconnectReason, AudioSessionState, AudioSessionStateActive,
    AudioSessionStateExpired, DEVICE_STATE, EDataFlow, ERole, IAudioSessionControl,
    IAudioSessionControl2, IAudioSessionEvents, IAudioSessionEvents_Impl, IAudioSessionManager2,
    IAudioSessionNotification, IAudioSessionNotification_Impl, IMMDeviceEnumerator,
    IMMNotificationClient, IMMNotificationClient_Impl, ISimpleAudioVolume, MMDeviceEnumerator,
    eConsole, eRender,
};
use windows::Win32::System::Com::{
    CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize, STGM_READ,
};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;
use windows::core::{BOOL, GUID, Interface, PCWSTR, Ref, Result};
use windows_core::implement;

use crate::notify::Icon;
use crate::{WM_DEVICE, WM_MIXER};

#[derive(Clone, PartialEq, Debug)]
pub struct AppSound {
    /// The whole path of the program in lower case; empty for the sounds of Windows.
    pub key: String,
    pub name: String,
    pub icon: Option<Arc<Icon>>,
    /// 0 to 1.
    pub level: f32,
    pub muted: bool,
    /// It has a sound open right now.
    pub playing: bool,
}

#[derive(Clone, PartialEq, Debug, Default)]
pub struct Mix {
    /// Where the sound comes out.
    pub out: String,
    pub apps: Vec<AppSound>,
}

enum Order {
    Read,
    /// The default device is another one.
    Device,
    Level(String, f32),
    Mute(String, bool),
    Quit,
}

#[implement(IAudioSessionNotification)]
struct OnNew(Sender<Order>);

impl IAudioSessionNotification_Impl for OnNew_Impl {
    fn OnSessionCreated(&self, _: Ref<IAudioSessionControl>) -> Result<()> {
        let _ = self.0.send(Order::Read);
        Ok(())
    }
}

#[implement(IAudioSessionEvents)]
struct OnChange(Sender<Order>);

impl IAudioSessionEvents_Impl for OnChange_Impl {
    fn OnDisplayNameChanged(&self, _: &PCWSTR, _: *const GUID) -> Result<()> {
        Ok(())
    }
    fn OnIconPathChanged(&self, _: &PCWSTR, _: *const GUID) -> Result<()> {
        Ok(())
    }
    fn OnSimpleVolumeChanged(&self, _: f32, _: BOOL, _: *const GUID) -> Result<()> {
        let _ = self.0.send(Order::Read);
        Ok(())
    }
    fn OnChannelVolumeChanged(&self, _: u32, _: *const f32, _: u32, _: *const GUID) -> Result<()> {
        Ok(())
    }
    fn OnGroupingParamChanged(&self, _: *const GUID, _: *const GUID) -> Result<()> {
        Ok(())
    }
    fn OnStateChanged(&self, _: AudioSessionState) -> Result<()> {
        let _ = self.0.send(Order::Read);
        Ok(())
    }
    fn OnSessionDisconnected(&self, _: AudioSessionDisconnectReason) -> Result<()> {
        let _ = self.0.send(Order::Read);
        Ok(())
    }
}

#[implement(IMMNotificationClient)]
struct OnDevice(Sender<Order>);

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
    fn OnDefaultDeviceChanged(&self, _: EDataFlow, role: ERole, _: &PCWSTR) -> Result<()> {
        if role == eConsole {
            let _ = self.0.send(Order::Device);
        }
        Ok(())
    }
    fn OnPropertyValueChanged(&self, _: &PCWSTR, _: &PROPERTYKEY) -> Result<()> {
        Ok(())
    }
}

/// The thread, as the window sees it.
pub struct Mixer {
    orders: Sender<Order>,
    pub found: Arc<Mutex<Option<Mix>>>,
}

impl Mixer {
    pub fn start(notify: HWND) -> Self {
        let (orders, inbox) = channel();
        let found = Arc::new(Mutex::new(None));
        let (me, shared, notify) = (orders.clone(), found.clone(), notify.0 as isize);
        let _ = std::thread::Builder::new()
            .name("central-som".into())
            .spawn(move || work(inbox, me, shared, notify));
        Mixer { orders, found }
    }

    pub fn take(&self) -> Option<Mix> {
        self.found.lock().unwrap_or_else(|e| e.into_inner()).take()
    }

    pub fn level(&self, key: &str, level: f32) {
        let _ = self.orders.send(Order::Level(key.into(), level));
    }

    pub fn mute(&self, key: &str, mute: bool) {
        let _ = self.orders.send(Order::Mute(key.into(), mute));
    }
}

impl Drop for Mixer {
    fn drop(&mut self) {
        let _ = self.orders.send(Order::Quit);
    }
}

/// The device in use, and what Windows was asked to tell about it.
struct Device {
    manager: IAudioSessionManager2,
    made: IAudioSessionNotification,
    name: String,
    /// The sessions already heard, by the name that Windows gives to each one.
    heard: HashMap<String, (IAudioSessionControl, IAudioSessionEvents)>,
    /// The volumes of each app, to change them.
    volumes: HashMap<String, Vec<ISimpleAudioVolume>>,
}

impl Device {
    fn open(all: &IMMDeviceEnumerator, me: &Sender<Order>) -> Result<Self> {
        unsafe {
            let device = all.GetDefaultAudioEndpoint(eRender, eConsole)?;
            let name = device
                .OpenPropertyStore(STGM_READ)
                .and_then(|p| p.GetValue(&PKEY_Device_FriendlyName))
                .map(|v| v.to_string())
                .unwrap_or_default();
            let manager = device.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None)?;
            let made: IAudioSessionNotification = OnNew(me.clone()).into();
            manager.RegisterSessionNotification(&made)?;
            Ok(Device {
                manager,
                made,
                name,
                heard: HashMap::new(),
                volumes: HashMap::new(),
            })
        }
    }

    fn read(
        &mut self,
        me: &Sender<Order>,
        icons: &mut HashMap<String, Option<Arc<Icon>>>,
    ) -> Vec<AppSound> {
        let mut apps: Vec<AppSound> = Vec::new();
        self.volumes.clear();
        let mine = std::process::id();
        let _ = (|| -> Result<()> {
            unsafe {
                let list = self.manager.GetSessionEnumerator()?;
                for i in 0..list.GetCount()? {
                    let Ok(control) = list.GetSession(i) else {
                        continue;
                    };
                    let state = control.GetState().unwrap_or(AudioSessionStateExpired);
                    if state == AudioSessionStateExpired {
                        continue;
                    }
                    let more: IAudioSessionControl2 = control.cast()?;
                    let volume: ISimpleAudioVolume = control.cast()?;
                    let system = more.IsSystemSoundsSession() == S_OK;
                    let pid = more.GetProcessId().unwrap_or(0);
                    if pid == mine {
                        continue;
                    }
                    let path = if system {
                        String::new()
                    } else {
                        match kraken_dock::apps::process_path(pid) {
                            Some(p) => p,
                            None => continue,
                        }
                    };
                    if let Ok(id) = more.GetSessionInstanceIdentifier()
                        && let Entry::Vacant(new) = self.heard.entry(crate::own(id))
                    {
                        let events: IAudioSessionEvents = OnChange(me.clone()).into();
                        if control.RegisterAudioSessionNotification(&events).is_ok() {
                            new.insert((control.clone(), events));
                        }
                    }
                    let level = volume.GetMasterVolume().unwrap_or(1.0);
                    let muted = volume.GetMute().is_ok_and(|m| m.as_bool());
                    let playing = state == AudioSessionStateActive;
                    let key = path.to_lowercase();
                    self.volumes.entry(key.clone()).or_default().push(volume);
                    match apps.iter_mut().find(|a| a.key == key) {
                        // What plays is what is heard: its numbers are the ones shown.
                        Some(a) if playing && !a.playing => {
                            (a.level, a.muted, a.playing) = (level, muted, true);
                        }
                        Some(_) => {}
                        None => apps.push(AppSound {
                            name: if system {
                                "Sons do Windows".into()
                            } else {
                                kraken_core::names::of(&path)
                            },
                            icon: if system {
                                None
                            } else {
                                icons
                                    .entry(key.clone())
                                    .or_insert_with(|| crate::apps::icon(&path))
                                    .clone()
                            },
                            key,
                            level,
                            muted,
                            playing,
                        }),
                    }
                }
            }
            Ok(())
        })();
        sort(&mut apps);
        apps
    }
}

impl Drop for Device {
    fn drop(&mut self) {
        unsafe {
            let _ = self.manager.UnregisterSessionNotification(&self.made);
            for (control, events) in self.heard.values() {
                let _ = control.UnregisterAudioSessionNotification(events);
            }
        }
    }
}

/// What plays comes first; the sounds of Windows are always the last.
fn sort(apps: &mut [AppSound]) {
    apps.sort_by_key(|a| (a.key.is_empty(), !a.playing, a.name.to_lowercase()));
}

fn work(inbox: Receiver<Order>, me: Sender<Order>, found: Arc<Mutex<Option<Mix>>>, notify: isize) {
    let tell = |message: u32| unsafe {
        let _ = PostMessageW(Some(HWND(notify as *mut _)), message, WPARAM(0), LPARAM(0));
    };
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }
    let _ = (|| -> Result<()> {
        let all: IMMDeviceEnumerator =
            unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)? };
        let watch: IMMNotificationClient = OnDevice(me.clone()).into();
        unsafe {
            let _ = all.RegisterEndpointNotificationCallback(&watch);
        }
        let mut device = Device::open(&all, &me).ok();
        let mut icons = HashMap::new();
        let mut read = true;
        loop {
            if std::mem::take(&mut read) {
                let mix = device.as_mut().map_or_else(Mix::default, |d| Mix {
                    apps: d.read(&me, &mut icons),
                    out: d.name.clone(),
                });
                *found.lock().unwrap_or_else(|e| e.into_inner()) = Some(mix);
                tell(WM_MIXER);
            }
            let Ok(first) = inbox.recv() else { break };
            // A drag sends many at once: only the last value of each app is applied.
            let mut levels: HashMap<String, f32> = HashMap::new();
            let (mut quit, mut other) = (false, false);
            for order in std::iter::once(first).chain(inbox.try_iter()) {
                match order {
                    Order::Read => read = true,
                    Order::Device => other = true,
                    Order::Level(key, v) => {
                        levels.insert(key, v);
                    }
                    Order::Mute(key, mute) => {
                        for v in device.iter().filter_map(|d| d.volumes.get(&key)).flatten() {
                            unsafe {
                                let _ = v.SetMute(mute, std::ptr::null());
                            }
                        }
                    }
                    Order::Quit => quit = true,
                }
            }
            for (key, level) in levels {
                for v in device.iter().filter_map(|d| d.volumes.get(&key)).flatten() {
                    unsafe {
                        let _ = v.SetMasterVolume(level.clamp(0.0, 1.0), std::ptr::null());
                    }
                }
            }
            if quit {
                break;
            }
            if other {
                // The old one is let go before the new one is asked for.
                drop(device.take());
                device = Device::open(&all, &me).ok();
                read = true;
                tell(WM_DEVICE);
            }
        }
        drop(device);
        unsafe {
            let _ = all.UnregisterEndpointNotificationCallback(&watch);
        }
        Ok(())
    })();
    unsafe { CoUninitialize() };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_plays_comes_first_and_windows_last() {
        let mk = |key: &str, playing: bool| AppSound {
            key: key.into(),
            name: key.into(),
            icon: None,
            level: 1.0,
            muted: false,
            playing,
        };
        let mut all = vec![mk("", true), mk("a", false), mk("c", true), mk("b", true)];
        sort(&mut all);
        let keys: Vec<_> = all.iter().map(|a| a.key.as_str()).collect();
        assert_eq!(keys, ["b", "c", "a", ""]);
    }
    /// Turns the sounds of Windows down a little and puts them back as they were.
    #[test]
    #[ignore = "mexe no volume dos sons do Windows"]
    fn windows_takes_a_volume_and_tells_it_back() {
        let mixer = Mixer::start(HWND::default());
        let wait = |wanted: &dyn Fn(&AppSound) -> bool| {
            for _ in 0..40 {
                std::thread::sleep(std::time::Duration::from_millis(50));
                let mix = mixer.take().unwrap_or_default();
                if let Some(a) = mix.apps.into_iter().find(|a| a.key.is_empty() && wanted(a)) {
                    return Some(a);
                }
            }
            None
        };
        let before = wait(&|_| true).expect("os sons do Windows não estão na lista");
        let other = if before.level > 0.5 {
            before.level - 0.2
        } else {
            before.level + 0.2
        };
        mixer.level("", other);
        let changed = wait(&|a| (a.level - other).abs() < 0.01);
        mixer.mute("", !before.muted);
        let muted = wait(&|a| a.muted != before.muted);
        mixer.level("", before.level);
        mixer.mute("", before.muted);
        let back = wait(&|a| (a.level - before.level).abs() < 0.01 && a.muted == before.muted);
        assert!(changed.is_some() && muted.is_some() && back.is_some());
    }
}
