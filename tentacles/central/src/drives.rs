//! What can be pulled out of the PC: pen drives, memory cards and external disks. Ejecting is
//! asked to Windows the same way that its icon near the clock asks, and "it can be taken out" is
//! only said once Windows agreed. Everything runs in a thread: a sleeping disk takes seconds.

use std::path::PathBuf;
use std::sync::Mutex;
use std::time::Duration;

use kraken_core::info;
use kraken_core::win::{WideStr, from_wide};
use windows::Win32::Devices::DeviceAndDriverInstallation::{
    CM_DEVCAP_REMOVABLE, CM_GET_DEVICE_INTERFACE_LIST_PRESENT, CM_Get_DevNode_PropertyW,
    CM_Get_Device_Interface_List_SizeW, CM_Get_Device_Interface_ListW,
    CM_Get_Device_Interface_PropertyW, CM_Get_Parent, CM_LOCATE_DEVNODE_NORMAL, CM_Locate_DevNodeW,
    CM_Request_Device_EjectW, CR_SUCCESS, PNP_VETO_TYPE,
};
use windows::Win32::Devices::Properties::{
    DEVPKEY_Device_Capabilities, DEVPKEY_Device_InstanceId, DEVPROPTYPE,
};
use windows::Win32::Foundation::{
    CloseHandle, GENERIC_READ, GENERIC_WRITE, HANDLE, HWND, LPARAM, WPARAM,
};
use windows::Win32::Storage::FileSystem::{
    BusTypeUsb, CreateFileW, FILE_FLAGS_AND_ATTRIBUTES, FILE_SHARE_READ, FILE_SHARE_WRITE,
    GetDiskFreeSpaceExW, GetDriveTypeW, GetLogicalDrives, GetVolumeInformationW, OPEN_EXISTING,
};
use windows::Win32::System::Diagnostics::Debug::{SEM_FAILCRITICALERRORS, SetThreadErrorMode};
use windows::Win32::System::IO::DeviceIoControl;
use windows::Win32::System::Ioctl::{
    FSCTL_DISMOUNT_VOLUME, FSCTL_LOCK_VOLUME, GUID_DEVINTERFACE_DISK, IOCTL_STORAGE_EJECT_MEDIA,
    IOCTL_STORAGE_GET_DEVICE_NUMBER, IOCTL_STORAGE_QUERY_PROPERTY, STORAGE_DEVICE_DESCRIPTOR,
    STORAGE_DEVICE_NUMBER, STORAGE_PROPERTY_QUERY,
};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;
use windows::core::PCWSTR;

use crate::WM_DRIVES;

/// `GetDriveTypeW` gives plain numbers.
const REMOVABLE: u32 = 2;
const FIXED: u32 = 3;
/// Explorer or the antivirus may still be looking at it: it is asked a few times.
const TRIES: u32 = 4;
const BETWEEN: Duration = Duration::from_millis(400);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum How {
    Here,
    Leaving,
    /// Some program has a file of it open.
    Busy,
    /// Out: it can be pulled.
    Safe,
}

/// One thing that can be pulled out, with all its letters.
#[derive(Clone, PartialEq, Debug)]
pub struct Drive {
    /// The number of the disk in Windows.
    pub disk: u32,
    pub letters: Vec<char>,
    pub name: String,
    pub free: u64,
    pub how: How,
}

/// "12 GB livres".
pub fn room(bytes: u64) -> String {
    let gb = bytes as f64 / (1024.0 * 1024.0 * 1024.0);
    if gb < 1.0 {
        format!("{:.0} MB livres", gb * 1024.0)
    } else if gb < 10.0 {
        format!("{gb:.1} GB livres").replace('.', ",")
    } else {
        format!("{gb:.0} GB livres")
    }
}

/// What the thread found, until the window takes it.
static FOUND: Mutex<Option<Vec<Drive>>> = Mutex::new(None);

pub fn take() -> Option<Vec<Drive>> {
    FOUND.lock().unwrap_or_else(|e| e.into_inner()).take()
}

/// Reads what is plugged in, after ejecting `out` when it is given.
pub fn spawn(notify: HWND, out: Option<Drive>) {
    let tell = notify.0 as isize;
    let _ = std::thread::Builder::new()
        .name("central-pendrive".into())
        .spawn(move || {
            // An empty card reader must not make Windows ask for a card.
            unsafe {
                let _ = SetThreadErrorMode(SEM_FAILCRITICALERRORS, None);
            }
            let asked = out.map(|mut d| {
                d.how = if eject(&d) { How::Safe } else { How::Busy };
                d
            });
            let mut all = list();
            if let Some(d) = asked {
                // What left is no longer in the list, but the person has to see that it did.
                match all.iter_mut().find(|a| a.disk == d.disk) {
                    Some(a) => a.how = d.how,
                    None => all.push(d),
                }
            }
            *FOUND.lock().unwrap_or_else(|e| e.into_inner()) = Some(all);
            unsafe {
                let _ = PostMessageW(Some(HWND(tell as *mut _)), WM_DRIVES, WPARAM(0), LPARAM(0));
            }
        });
}

/// The new list over the old one: what left stays there, saying so, until the panel closes or
/// another one takes its place; and what is still leaving did not come back only because
/// something else was plugged in.
pub fn merge(old: Vec<Drive>, mut new: Vec<Drive>) -> Vec<Drive> {
    for o in old {
        match new.iter_mut().find(|n| n.disk == o.disk) {
            Some(n) if n.how == How::Here && o.how == How::Leaving => n.how = o.how,
            Some(_) => {}
            None if matches!(o.how, How::Leaving | How::Safe) => new.push(o),
            None => {}
        }
    }
    new
}

pub fn list() -> Vec<Drive> {
    let mut out: Vec<Drive> = Vec::new();
    let letters = unsafe { GetLogicalDrives() };
    let system = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into());
    for i in 0..26u8 {
        let letter = (b'A' + i) as char;
        if letters & (1 << i) == 0 || system.starts_with(letter) {
            continue;
        }
        let root = WideStr::new(&format!(r"{letter}:\"));
        let kind = unsafe { GetDriveTypeW(root.pcwstr()) };
        if kind != REMOVABLE && kind != FIXED {
            continue;
        }
        let Some(volume) = Handle::open(&format!(r"\\.\{letter}:"), 0) else {
            continue;
        };
        if kind == FIXED && !volume.is_usb() {
            continue;
        }
        let Some(disk) = volume.number() else {
            continue;
        };
        let mut label = [0u16; 64];
        let got = unsafe {
            GetVolumeInformationW(root.pcwstr(), Some(&mut label), None, None, None, None)
        };
        // A card reader with no card has a letter but nothing in it.
        if got.is_err() {
            continue;
        }
        let mut free = 0;
        unsafe {
            let _ = GetDiskFreeSpaceExW(root.pcwstr(), None, None, Some(&mut free));
        }
        match out.iter_mut().find(|d| d.disk == disk) {
            Some(d) => {
                d.letters.push(letter);
                d.free += free;
            }
            None => {
                let name = from_wide(&label);
                out.push(Drive {
                    disk,
                    letters: vec![letter],
                    name: if name.is_empty() {
                        "Disco removível".into()
                    } else {
                        name
                    },
                    free,
                    how: How::Here,
                });
            }
        }
    }
    out
}

/// The folder that opens for it.
pub fn folder(d: &Drive) -> Option<PathBuf> {
    d.letters.first().map(|l| format!(r"{l}:\").into())
}

struct Handle(HANDLE);

impl Drop for Handle {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

impl Handle {
    /// With no right at all it still answers what it is, and that needs no administrator.
    fn open(path: &str, rights: u32) -> Option<Self> {
        unsafe {
            CreateFileW(
                WideStr::new(path).pcwstr(),
                rights,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                None,
                OPEN_EXISTING,
                FILE_FLAGS_AND_ATTRIBUTES(0),
                None,
            )
        }
        .ok()
        .map(Handle)
    }

    fn ask<I, O: Default>(&self, code: u32, input: Option<&I>) -> Option<O> {
        let mut out = O::default();
        unsafe {
            DeviceIoControl(
                self.0,
                code,
                input.map(|i| (i as *const I).cast()),
                input.map_or(0, |_| size_of::<I>() as u32),
                Some((&raw mut out).cast()),
                size_of::<O>() as u32,
                None,
                None,
            )
        }
        .is_ok()
        .then_some(out)
    }

    fn order(&self, code: u32) -> bool {
        unsafe { DeviceIoControl(self.0, code, None, 0, None, 0, None, None) }.is_ok()
    }

    fn number(&self) -> Option<u32> {
        let n: STORAGE_DEVICE_NUMBER = self.ask(IOCTL_STORAGE_GET_DEVICE_NUMBER, None::<&()>)?;
        Some(n.DeviceNumber)
    }

    fn is_usb(&self) -> bool {
        // All zeros asks for what the device is (StorageDeviceProperty, PropertyStandardQuery).
        let what = STORAGE_PROPERTY_QUERY::default();
        self.ask::<_, STORAGE_DEVICE_DESCRIPTOR>(IOCTL_STORAGE_QUERY_PROPERTY, Some(&what))
            .is_some_and(|d| d.BusType == BusTypeUsb)
    }
}

/// The disk with this number, in the tree of devices of Windows.
fn node(disk: u32) -> Option<u32> {
    let class = GUID_DEVINTERFACE_DISK;
    let mut len = 0;
    let mut names = Vec::new();
    unsafe {
        let present = CM_GET_DEVICE_INTERFACE_LIST_PRESENT;
        if CM_Get_Device_Interface_List_SizeW(&mut len, &class, PCWSTR::null(), present)
            == CR_SUCCESS
        {
            names.resize(len as usize, 0u16);
            if CM_Get_Device_Interface_ListW(&class, PCWSTR::null(), &mut names, present)
                != CR_SUCCESS
            {
                return None;
            }
        }
    }
    let path = names
        .split(|c| *c == 0)
        .filter(|n| !n.is_empty())
        .map(String::from_utf16_lossy)
        .find(|p| Handle::open(p, 0).and_then(|h| h.number()) == Some(disk))?;
    let mut id = [0u16; 400];
    let mut size = size_of_val(&id) as u32;
    let mut kind = DEVPROPTYPE::default();
    let mut found = 0;
    unsafe {
        let got = CM_Get_Device_Interface_PropertyW(
            WideStr::new(&path).pcwstr(),
            &DEVPKEY_Device_InstanceId,
            &mut kind,
            Some(id.as_mut_ptr().cast()),
            &mut size,
            0,
        );
        (got == CR_SUCCESS
            && CM_Locate_DevNodeW(&mut found, PCWSTR(id.as_ptr()), CM_LOCATE_DEVNODE_NORMAL)
                == CR_SUCCESS)
            .then_some(found)
    }
}

fn can_leave(node: u32) -> bool {
    let (mut caps, mut size, mut kind) = (0u32, 4u32, DEVPROPTYPE::default());
    let got = unsafe {
        CM_Get_DevNode_PropertyW(
            node,
            &DEVPKEY_Device_Capabilities,
            &mut kind,
            Some((&raw mut caps).cast()),
            &mut size,
            0,
        )
    };
    got == CR_SUCCESS && caps & CM_DEVCAP_REMOVABLE.0 != 0
}

/// What leaves when this disk is pulled: the pen drive itself is the parent of its disk.
fn leaves_with(disk: u32) -> Option<u32> {
    let disk = node(disk)?;
    let mut parent = 0;
    let has = unsafe { CM_Get_Parent(&mut parent, disk, 0) } == CR_SUCCESS;
    [has.then_some(parent), Some(disk)]
        .into_iter()
        .flatten()
        .find(|n| can_leave(*n))
}

fn eject(d: &Drive) -> bool {
    for i in 0..TRIES {
        if i > 0 {
            std::thread::sleep(BETWEEN);
        }
        // A card in a reader of the PC itself: the card leaves, the reader stays.
        let out = match leaves_with(d.disk) {
            Some(n) => pull(n),
            None => d.letters.iter().all(|l| media(*l)),
        };
        if out {
            return true;
        }
    }
    info!(
        "central: o Windows não deixou ejetar agora (disco {})",
        d.disk
    );
    false
}

/// With somewhere to write why not, Windows does not open a window of its own to say it.
fn pull(node: u32) -> bool {
    let mut why = PNP_VETO_TYPE::default();
    let mut who = [0u16; 260];
    let got = unsafe { CM_Request_Device_EjectW(node, Some(&mut why), Some(&mut who), 0) };
    got == CR_SUCCESS && why == PNP_VETO_TYPE::default()
}

fn media(letter: char) -> bool {
    let rights = GENERIC_READ.0 | GENERIC_WRITE.0;
    // The lock is only given when nobody has a file open; it is let go with the handle.
    Handle::open(&format!(r"\\.\{letter}:"), rights).is_some_and(|v| {
        v.order(FSCTL_LOCK_VOLUME)
            && v.order(FSCTL_DISMOUNT_VOLUME)
            && v.order(IOCTL_STORAGE_EJECT_MEDIA)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_room_left_is_short_to_read() {
        assert_eq!(room(500 * 1024 * 1024), "500 MB livres");
        assert_eq!(room(3 * 1024 * 1024 * 1024 / 2), "1,5 GB livres");
        assert_eq!(room(12 * 1024 * 1024 * 1024), "12 GB livres");
    }

    #[test]
    fn what_left_says_so_until_another_takes_its_place() {
        let drive = |disk: u32, how: How| Drive {
            disk,
            letters: vec!['E'],
            name: String::new(),
            free: 0,
            how,
        };
        let how = |all: Vec<Drive>| all.iter().map(|d| (d.disk, d.how)).collect::<Vec<_>>();
        use How::*;
        // Pulled without asking: gone. Ejected: stays, saying that it is safe.
        assert_eq!(how(merge(vec![drive(1, Here)], vec![])), []);
        assert_eq!(how(merge(vec![drive(1, Safe)], vec![])), [(1, Safe)]);
        // The answer of the ejecting wins over what the screen said meanwhile.
        let leaving = || vec![drive(1, Leaving)];
        assert_eq!(how(merge(leaving(), vec![drive(1, Busy)])), [(1, Busy)]);
        assert_eq!(how(merge(leaving(), vec![drive(1, Safe)])), [(1, Safe)]);
        assert_eq!(how(merge(leaving(), vec![drive(1, Here)])), [(1, Leaving)]);
        assert_eq!(
            how(merge(vec![drive(1, Safe)], vec![drive(1, Here)])),
            [(1, Here)]
        );
    }

    /// Only reads: the disk of Windows is found in the tree, is not offered and cannot leave.
    #[test]
    fn the_disk_of_windows_is_found_and_is_never_offered() {
        let system = std::env::var("SystemDrive").unwrap();
        let letter = system.chars().next().unwrap();
        assert!(list().iter().all(|d| !d.letters.contains(&letter)));
        let Some(disk) = Handle::open(&format!(r"\\.\{system}"), 0).and_then(|h| h.number()) else {
            return;
        };
        assert!(node(disk).is_some());
        assert!(leaves_with(disk).is_none());
    }
}
