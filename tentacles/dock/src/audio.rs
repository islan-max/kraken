//! Per-app volume through the Windows audio sessions (the same ones the Volume Mixer shows).

use windows::Win32::Media::Audio::{
    IAudioSessionControl2, IAudioSessionManager2, IMMDeviceEnumerator, ISimpleAudioVolume,
    MMDeviceEnumerator, eConsole, eRender,
};
use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance};
use windows::core::Interface;

use crate::apps::{AppGroup, process_path};

/// Changes the volume of every audio session that belongs to the app by `step`
/// (for example +0.05). Returns the new level (0.0–1.0), or None if the app has no sound.
pub fn nudge(group: &AppGroup, step: f32) -> Option<f32> {
    let sessions = sessions_of(group);
    let mut level = None;
    for vol in sessions {
        unsafe {
            let Ok(cur) = vol.GetMasterVolume() else {
                continue;
            };
            let new = (cur + step).clamp(0.0, 1.0);
            if vol.SetMasterVolume(new, std::ptr::null()).is_ok() {
                level = Some(new);
            }
        }
    }
    level
}

/// Current volume of the app, if it has an audio session.
pub fn level(group: &AppGroup) -> Option<f32> {
    sessions_of(group)
        .first()
        .and_then(|v| unsafe { v.GetMasterVolume().ok() })
}

fn sessions_of(group: &AppGroup) -> Vec<ISimpleAudioVolume> {
    let mut out = Vec::new();
    unsafe {
        let Ok(enumerator) =
            CoCreateInstance::<_, IMMDeviceEnumerator>(&MMDeviceEnumerator, None, CLSCTX_ALL)
        else {
            return out;
        };
        let Ok(device) = enumerator.GetDefaultAudioEndpoint(eRender, eConsole) else {
            return out;
        };
        let Ok(manager) = device.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None) else {
            return out;
        };
        let Ok(list) = manager.GetSessionEnumerator() else {
            return out;
        };
        let count = list.GetCount().unwrap_or(0);
        for i in 0..count {
            let Ok(ctrl) = list.GetSession(i) else {
                continue;
            };
            let Ok(ctrl2) = ctrl.cast::<IAudioSessionControl2>() else {
                continue;
            };
            let Ok(pid) = ctrl2.GetProcessId() else {
                continue;
            };
            // Browsers play sound from a helper process of the same executable.
            let belongs = group.pids.contains(&pid)
                || process_path(pid).is_some_and(|p| p.eq_ignore_ascii_case(&group.exe));
            if belongs && let Ok(vol) = ctrl.cast::<ISimpleAudioVolume>() {
                out.push(vol);
            }
        }
    }
    out
}
