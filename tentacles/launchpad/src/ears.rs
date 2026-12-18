//! Windows says when the list of apps changes, so nobody has to look: the Start menu folders
//! tell when a shortcut comes or goes, and the package catalog tells when a Store app is
//! installed, updated or removed. Either deletes the file with the list (see `apps.rs`).
//!
//! The folders are heard by one thread that sleeps until Windows wakes it.

use std::thread::JoinHandle;

use kraken_core::info;
use kraken_core::win::WideStr;
use windows::ApplicationModel::{
    PackageCatalog, PackageInstallingEventArgs, PackageUninstallingEventArgs,
    PackageUpdatingEventArgs,
};
use windows::Foundation::TypedEventHandler;
use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0};
use windows::Win32::Storage::FileSystem::{
    FILE_NOTIFY_CHANGE_DIR_NAME, FILE_NOTIFY_CHANGE_FILE_NAME, FindCloseChangeNotification,
    FindFirstChangeNotificationW, FindNextChangeNotification,
};
use windows::Win32::System::Threading::{CreateEventW, INFINITE, SetEvent, WaitForMultipleObjects};

use crate::apps;

pub struct Ears {
    stop: HANDLE,
    thread: Option<JoinHandle<()>>,
    catalog: Option<(PackageCatalog, [i64; 3])>,
}

// The handle is only used to wake the thread.
unsafe impl Send for Ears {}

/// The list is out of date: it is read from Windows at the next opening.
fn forget() {
    let _ = std::fs::remove_file(apps::cache_path());
}

fn start_menus() -> Vec<String> {
    ["ProgramData", "APPDATA"]
        .iter()
        .filter_map(|v| std::env::var(v).ok())
        .map(|base| format!(r"{base}\Microsoft\Windows\Start Menu\Programs"))
        .collect()
}

impl Ears {
    pub fn new() -> windows::core::Result<Self> {
        // Whatever changed while kraken was closed is not known: start from Windows' list.
        forget();
        let stop = unsafe { CreateEventW(None, true, false, None)? };
        let wake = stop.0 as usize;
        let thread = std::thread::Builder::new()
            .name("launchpad-ouvidos".into())
            .stack_size(64 * 1024)
            .spawn(move || listen(HANDLE(wake as *mut _)))
            .ok();
        Ok(Ears {
            stop,
            thread,
            catalog: catalog()
                .inspect_err(|e| info!("launchpad: sem aviso da Loja ({e})"))
                .ok(),
        })
    }
}

/// Waits on the folders until `stop` is set.
fn listen(stop: HANDLE) {
    let mut folders: Vec<HANDLE> = Vec::new();
    for dir in start_menus() {
        let path = WideStr::new(&dir);
        let h = unsafe {
            FindFirstChangeNotificationW(
                path.pcwstr(),
                true,
                FILE_NOTIFY_CHANGE_FILE_NAME | FILE_NOTIFY_CHANGE_DIR_NAME,
            )
        };
        match h {
            Ok(h) => folders.push(h),
            Err(e) => info!("launchpad: sem aviso da pasta {dir} ({e})"),
        }
    }
    let mut all = vec![stop];
    all.extend(&folders);
    loop {
        let woke = unsafe { WaitForMultipleObjects(&all, false, INFINITE) };
        let n = woke.0.wrapping_sub(WAIT_OBJECT_0.0) as usize;
        if n == 0 || n >= all.len() {
            break;
        }
        forget();
        let _ = unsafe { FindNextChangeNotification(all[n]) };
    }
    for h in folders {
        let _ = unsafe { FindCloseChangeNotification(h) };
    }
}

/// Store apps: hears the catalog of the packages of this user.
fn catalog() -> windows::core::Result<(PackageCatalog, [i64; 3])> {
    let c = PackageCatalog::OpenForCurrentUser()?;
    // Each message comes many times while it goes on; only the end changes the list.
    let installed = c.PackageInstalling(&TypedEventHandler::new(
        |_, a: windows_core::Ref<PackageInstallingEventArgs>| {
            if a.as_ref().is_some_and(|a| a.IsComplete().unwrap_or(false)) {
                forget();
            }
            Ok(())
        },
    ))?;
    let removed = c.PackageUninstalling(&TypedEventHandler::new(
        |_, a: windows_core::Ref<PackageUninstallingEventArgs>| {
            if a.as_ref().is_some_and(|a| a.IsComplete().unwrap_or(false)) {
                forget();
            }
            Ok(())
        },
    ))?;
    let updated = c.PackageUpdating(&TypedEventHandler::new(
        |_, a: windows_core::Ref<PackageUpdatingEventArgs>| {
            if a.as_ref().is_some_and(|a| a.IsComplete().unwrap_or(false)) {
                forget();
            }
            Ok(())
        },
    ))?;
    Ok((c, [installed, removed, updated]))
}

impl Drop for Ears {
    fn drop(&mut self) {
        if let Some((c, t)) = self.catalog.take() {
            let _ = c.RemovePackageInstalling(t[0]);
            let _ = c.RemovePackageUninstalling(t[1]);
            let _ = c.RemovePackageUpdating(t[2]);
        }
        unsafe {
            let _ = SetEvent(self.stop);
        }
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
        unsafe {
            let _ = CloseHandle(self.stop);
        }
    }
}
