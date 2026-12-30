#![allow(non_snake_case)]
//! Where the sound of one app comes out. Windows keeps the choice by itself, by program, and it
//! is the same one that its volume mixer shows; but it has no function for it in its open part.
//! What is used here is the interface that the mixer uses, with the order of its functions taken
//! from the source of EarTrumpet, which does the same. Without it the rest works as before.

use std::ffi::c_void;

use windows::Win32::Media::Audio::{EDataFlow, ERole, eConsole, eMultimedia, eRender};
use windows::Win32::System::WinRT::RoGetActivationFactory;
use windows::core::{HRESULT, HSTRING, IUnknown};
use windows_core::interface;

/// The names before the two that are used only keep the place of each one in the table: the
/// first three are of every WinRT object.
#[interface("ab3d4648-e242-459f-b02f-541c70306324")]
unsafe trait IAudioPolicyConfigFactory: IUnknown {
    fn GetIids(&self) -> HRESULT;
    fn GetRuntimeClassName(&self) -> HRESULT;
    fn GetTrustLevel(&self) -> HRESULT;
    fn add_CtxVolumeChange(&self) -> HRESULT;
    fn remove_CtxVolumeChanged(&self) -> HRESULT;
    fn add_RingerVibrateStateChanged(&self) -> HRESULT;
    fn remove_RingerVibrateStateChange(&self) -> HRESULT;
    fn SetVolumeGroupGainForId(&self) -> HRESULT;
    fn GetVolumeGroupGainForId(&self) -> HRESULT;
    fn GetActiveVolumeGroupForEndpointId(&self) -> HRESULT;
    fn GetVolumeGroupsForEndpoint(&self) -> HRESULT;
    fn GetCurrentVolumeContext(&self) -> HRESULT;
    fn SetVolumeGroupMuteForId(&self) -> HRESULT;
    fn GetVolumeGroupMuteForId(&self) -> HRESULT;
    fn SetRingerVibrateState(&self) -> HRESULT;
    fn GetRingerVibrateState(&self) -> HRESULT;
    fn SetPreferredChatApplication(&self) -> HRESULT;
    fn ResetPreferredChatApplication(&self) -> HRESULT;
    fn GetPreferredChatApplication(&self) -> HRESULT;
    fn GetCurrentChatApplications(&self) -> HRESULT;
    fn add_ChatContextChanged(&self) -> HRESULT;
    fn remove_ChatContextChanged(&self) -> HRESULT;
    fn SetPersistedDefaultAudioEndpoint(
        &self,
        process: u32,
        flow: EDataFlow,
        role: ERole,
        device: *mut c_void,
    ) -> HRESULT;
    fn GetPersistedDefaultAudioEndpoint(
        &self,
        process: u32,
        flow: EDataFlow,
        role: ERole,
        device: *mut *mut c_void,
    ) -> HRESULT;
}

/// What comes before and after the name of a device that plays, when it is asked for this way.
const BEFORE: &str = r"\\?\SWD#MMDEVAPI#";
const AFTER: &str = "#{e6327cad-dcec-4949-ae8a-991e976a79d2}";

pub struct Routes(Option<IAudioPolicyConfigFactory>);

impl Routes {
    pub fn open() -> Self {
        let class = HSTRING::from("Windows.Media.Internal.AudioPolicyConfig");
        Routes(unsafe { RoGetActivationFactory(&class) }.ok())
    }

    pub fn works(&self) -> bool {
        self.0.is_some()
    }

    /// The device chosen for the program of this process; `None` when it follows Windows.
    pub fn get(&self, process: u32) -> Option<String> {
        let mut id = HSTRING::new();
        let at = (&raw mut id).cast::<*mut c_void>();
        let policy = self.0.as_ref()?;
        unsafe { policy.GetPersistedDefaultAudioEndpoint(process, eRender, eMultimedia, at) }
            .is_ok()
            .then(|| bare(&id.to_string_lossy()).to_string())
            .filter(|id| !id.is_empty())
    }

    /// `None` goes back to following Windows.
    pub fn set(&self, process: u32, device: Option<&str>) -> bool {
        let Some(policy) = &self.0 else { return false };
        let id = device.map_or_else(HSTRING::new, |d| {
            HSTRING::from(format!("{BEFORE}{d}{AFTER}"))
        });
        // An empty text of WinRT is a null pointer, which is how "none" is said here.
        let raw = unsafe { std::mem::transmute_copy::<HSTRING, *mut c_void>(&id) };
        [eMultimedia, eConsole].into_iter().all(|role| {
            unsafe { policy.SetPersistedDefaultAudioEndpoint(process, eRender, role, raw) }.is_ok()
        })
    }
}

/// The name of the device as the rest of the sound of Windows writes it.
fn bare(id: &str) -> &str {
    let id = id.strip_prefix(BEFORE).unwrap_or(id);
    id.strip_suffix(AFTER).unwrap_or(id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};

    #[test]
    fn the_name_of_the_device_comes_out_of_its_wrapping() {
        let id = "{0.0.0.00000000}.{aa}";
        assert_eq!(bare(&format!("{BEFORE}{id}{AFTER}")), id);
        assert_eq!(bare(id), id);
        assert_eq!(bare(""), "");
    }

    /// Chooses each device for this very test, which plays nothing, and goes back to none.
    #[test]
    #[ignore = "guarda no Windows uma saída de som para o programa do teste, e tira"]
    fn windows_keeps_the_device_of_an_app_and_gives_it_back() {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        }
        let r = Routes::open();
        assert!(r.works(), "o Windows não tem mais essa interface");
        let me = std::process::id();
        let before = r.get(me);
        let all = crate::devices::list(true);
        assert!(!all.is_empty());
        for d in &all {
            assert!(r.set(me, Some(&d.id)), "{}", d.name);
            assert_eq!(r.get(me).as_deref(), Some(d.id.as_str()), "{}", d.name);
        }
        assert!(r.set(me, None));
        assert_eq!(r.get(me), None);
        r.set(me, before.as_deref());
    }
}
