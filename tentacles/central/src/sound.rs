//! The volume of the sound that comes out and the mute of the microphone, for the whole of
//! Windows. Windows tells when either changes, but only while the panel is open: the callbacks
//! are registered when it opens and let go when it closes.

use std::sync::atomic::{AtomicIsize, Ordering};

use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::Media::Audio::Endpoints::{
    IAudioEndpointVolume, IAudioEndpointVolumeCallback, IAudioEndpointVolumeCallback_Impl,
};
use windows::Win32::Media::Audio::{
    AUDIO_VOLUME_NOTIFICATION_DATA, EDataFlow, IMMDeviceEnumerator, MMDeviceEnumerator, eCapture,
    eConsole, eRender,
};
use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;
use windows::core::Result;
use windows_core::implement;

use crate::{WM_MIC, WM_VOLUME};

/// The window that is told (the control window of the Central).
static TARGET: AtomicIsize = AtomicIsize::new(0);

fn tell(message: u32) {
    let h = TARGET.load(Ordering::SeqCst);
    if h != 0 {
        unsafe {
            let _ = PostMessageW(Some(HWND(h as *mut _)), message, WPARAM(0), LPARAM(0));
        }
    }
}

#[implement(IAudioEndpointVolumeCallback)]
struct OnVolume;

impl IAudioEndpointVolumeCallback_Impl for OnVolume_Impl {
    fn OnNotify(&self, _: *mut AUDIO_VOLUME_NOTIFICATION_DATA) -> Result<()> {
        tell(WM_VOLUME);
        Ok(())
    }
}

#[implement(IAudioEndpointVolumeCallback)]
struct OnMic;

impl IAudioEndpointVolumeCallback_Impl for OnMic_Impl {
    fn OnNotify(&self, _: *mut AUDIO_VOLUME_NOTIFICATION_DATA) -> Result<()> {
        tell(WM_MIC);
        Ok(())
    }
}

/// One sound device (what comes out, or what goes in).
pub struct Endpoint {
    volume: IAudioEndpointVolume,
    callback: IAudioEndpointVolumeCallback,
}

impl Endpoint {
    fn open(flow: EDataFlow, callback: IAudioEndpointVolumeCallback) -> Option<Self> {
        unsafe {
            let devices: IMMDeviceEnumerator =
                CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok()?;
            let volume = devices
                .GetDefaultAudioEndpoint(flow, eConsole)
                .and_then(|d| d.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None))
                .ok()?;
            volume.RegisterControlChangeNotify(&callback).ok()?;
            Some(Endpoint { volume, callback })
        }
    }

    /// 0 to 1.
    pub fn level(&self) -> Option<f32> {
        unsafe { self.volume.GetMasterVolumeLevelScalar().ok() }
    }

    pub fn muted(&self) -> Option<bool> {
        unsafe { self.volume.GetMute().ok().map(|m| m.as_bool()) }
    }

    /// Turning it up also takes the mute off, like the keys of the keyboard.
    pub fn set_level(&self, level: f32) {
        unsafe {
            let _ = self
                .volume
                .SetMasterVolumeLevelScalar(level.clamp(0.0, 1.0), std::ptr::null());
            if level > 0.0 && self.muted() == Some(true) {
                let _ = self.volume.SetMute(false, std::ptr::null());
            }
        }
    }

    /// The level alone: turning up a muted microphone must never open it.
    pub fn set_gain(&self, level: f32) {
        unsafe {
            let _ = self
                .volume
                .SetMasterVolumeLevelScalar(level.clamp(0.0, 1.0), std::ptr::null());
        }
    }

    pub fn set_mute(&self, mute: bool) {
        unsafe {
            let _ = self.volume.SetMute(mute, std::ptr::null());
        }
    }
}

impl Drop for Endpoint {
    fn drop(&mut self) {
        unsafe {
            let _ = self.volume.UnregisterControlChangeNotify(&self.callback);
        }
    }
}

/// The devices in use while the panel is open.
pub struct Sound {
    pub out: Option<Endpoint>,
    pub mic: Option<Endpoint>,
}

impl Sound {
    pub fn open(notify: HWND) -> Self {
        TARGET.store(notify.0 as isize, Ordering::SeqCst);
        Sound {
            out: Endpoint::open(eRender, OnVolume.into()),
            mic: Endpoint::open(eCapture, OnMic.into()),
        }
    }
}

impl Drop for Sound {
    fn drop(&mut self) {
        TARGET.store(0, Ordering::SeqCst);
    }
}
