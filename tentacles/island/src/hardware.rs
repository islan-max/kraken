//! How busy the PC is. Only read while the page is open.

use std::time::Instant;

use windows::Win32::Foundation::FILETIME;
use windows::Win32::NetworkManagement::IpHelper::{FreeMibTable, GetIfTable2, MIB_IF_TABLE2};
use windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
use windows::Win32::System::Performance::{
    PDH_FMT_COUNTERVALUE_ITEM_W, PDH_FMT_DOUBLE, PDH_HCOUNTER, PDH_HQUERY, PdhAddEnglishCounterW,
    PdhCloseQuery, PdhCollectQueryData, PdhGetFormattedCounterArrayW, PdhOpenQueryW,
};
use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
use windows::Win32::System::Threading::GetSystemTimes;
use windows::core::w;

/// 0–1, except where it says otherwise.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Load {
    pub cpu: f32,
    pub ram: f32,
    /// GB.
    pub ram_used: f32,
    pub ram_total: f32,
    pub gpu: f32,
    pub disk: f32,
    /// Mbps.
    pub up: f32,
    pub down: f32,
}

pub struct Meter {
    times: (u64, u64),
    net: (u64, u64, Instant),
    query: PDH_HQUERY,
    gpu: Option<PDH_HCOUNTER>,
}

impl Meter {
    pub fn new() -> Self {
        let mut query = PDH_HQUERY::default();
        let mut counter = PDH_HCOUNTER::default();
        let engines = w!(r"\GPU Engine(*engtype_3D)\Utilization Percentage");
        let gpu = unsafe {
            let ok = PdhOpenQueryW(None, 0, &mut query) == 0
                && PdhAddEnglishCounterW(query, engines, 0, &mut counter) == 0;
            if ok {
                PdhCollectQueryData(query);
            }
            ok.then_some(counter)
        };
        let (up, down) = net();
        Meter {
            times: times(),
            net: (up, down, Instant::now()),
            query,
            gpu,
        }
    }

    /// What happened since the last time.
    pub fn read(&mut self) -> Load {
        let (idle, total) = times();
        let rest = idle.saturating_sub(self.times.0) as f32;
        let all = total.saturating_sub(self.times.1) as f32;
        self.times = (idle, total);
        let mut m = MEMORYSTATUSEX {
            dwLength: size_of::<MEMORYSTATUSEX>() as u32,
            ..Default::default()
        };
        let _ = unsafe { GlobalMemoryStatusEx(&mut m) };
        const GB: f32 = 1_073_741_824.0;
        let (free, space) = disk();
        let (up, down) = net();
        let secs = self.net.2.elapsed().as_secs_f32().max(0.1);
        let mbps = |now: u64, old: u64| now.saturating_sub(old) as f32 * 8.0 / 1e6 / secs;
        let part = |rest: f32, all: f32| {
            if all > 0.0 {
                (1.0 - rest / all).clamp(0.0, 1.0)
            } else {
                0.0
            }
        };
        let load = Load {
            cpu: part(rest, all),
            ram: m.dwMemoryLoad as f32 / 100.0,
            ram_used: (m.ullTotalPhys - m.ullAvailPhys) as f32 / GB,
            ram_total: m.ullTotalPhys as f32 / GB,
            gpu: self.gpu_now().unwrap_or(0.0),
            disk: part(free as f32, space as f32),
            up: mbps(up, self.net.0),
            down: mbps(down, self.net.1),
        };
        self.net = (up, down, Instant::now());
        load
    }

    /// Windows counts each program apart.
    fn gpu_now(&self) -> Option<f32> {
        let c = self.gpu?;
        unsafe {
            PdhCollectQueryData(self.query);
            let (mut bytes, mut count) = (0, 0);
            PdhGetFormattedCounterArrayW(c, PDH_FMT_DOUBLE, &mut bytes, &mut count, None);
            let each = size_of::<PDH_FMT_COUNTERVALUE_ITEM_W>();
            // The texts come after the items, in the same memory.
            let mut items: Vec<PDH_FMT_COUNTERVALUE_ITEM_W> = Vec::new();
            items.resize_with((bytes as usize).div_ceil(each).max(1), Default::default);
            let at = Some(items.as_mut_ptr());
            if PdhGetFormattedCounterArrayW(c, PDH_FMT_DOUBLE, &mut bytes, &mut count, at) != 0 {
                return None;
            }
            let value = |i: &PDH_FMT_COUNTERVALUE_ITEM_W| i.FmtValue.Anonymous.doubleValue;
            let sum: f64 = items[..count as usize].iter().map(value).sum();
            Some((sum / 100.0).clamp(0.0, 1.0) as f32)
        }
    }
}

impl Drop for Meter {
    fn drop(&mut self) {
        unsafe { PdhCloseQuery(self.query) };
    }
}

/// Time doing nothing and time of everything, since the PC was turned on.
fn times() -> (u64, u64) {
    let (mut idle, mut kernel, mut user) = Default::default();
    let _ = unsafe { GetSystemTimes(Some(&mut idle), Some(&mut kernel), Some(&mut user)) };
    let n = |t: FILETIME| ((t.dwHighDateTime as u64) << 32) | t.dwLowDateTime as u64;
    // The idle time is inside the kernel's.
    (n(idle), n(kernel) + n(user))
}

/// Bytes free and in all, on the disk of Windows.
fn disk() -> (u64, u64) {
    let (mut free, mut all) = (0, 0);
    let _ = unsafe { GetDiskFreeSpaceExW(w!("C:\\"), None, Some(&mut all), Some(&mut free)) };
    (free, all)
}

/// Bytes sent and received by the real network cards.
fn net() -> (u64, u64) {
    unsafe {
        let mut table: *mut MIB_IF_TABLE2 = std::ptr::null_mut();
        if GetIfTable2(&mut table).is_err() || table.is_null() {
            return (0, 0);
        }
        let n = (*table).NumEntries as usize;
        let rows = std::slice::from_raw_parts((&raw const (*table).Table).cast(), n);
        let sum = rows
            .iter()
            // Bit 0: there is a card behind it; the others repeat the same bytes.
            .filter(
                |r: &&windows::Win32::NetworkManagement::IpHelper::MIB_IF_ROW2| {
                    r.InterfaceAndOperStatusFlags._bitfield & 1 != 0
                },
            )
            .fold((0, 0), |(u, d), r| (u + r.OutOctets, d + r.InOctets));
        FreeMibTable(table as *const _);
        sum
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn everything_stays_in_its_range() {
        let mut m = Meter::new();
        std::thread::sleep(std::time::Duration::from_millis(200));
        let l = m.read();
        for v in [l.cpu, l.ram, l.gpu, l.disk] {
            assert!((0.0..=1.0).contains(&v), "{l:?}");
        }
        assert!(l.ram_used > 0.5 && l.ram_used < l.ram_total, "{l:?}");
        assert!(l.disk > 0.0, "{l:?}");
    }
}
