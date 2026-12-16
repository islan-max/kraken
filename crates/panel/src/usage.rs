//! What the running kraken spends, read again every second.

use std::time::Instant;

use windows::Win32::Foundation::{CloseHandle, FILETIME, HANDLE, HWND};
use windows::Win32::System::ProcessStatus::{
    GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX2,
};
use windows::Win32::System::Threading::{
    GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::WindowsAndMessaging::{FindWindowW, GetWindowThreadProcessId};
use windows::core::w;

#[derive(Default)]
pub struct Usage {
    last: Option<(u32, Instant, u64)>,
    /// Megabytes, as the Task Manager counts them; None while kraken is closed.
    pub memory: Option<f32>,
    /// Part of one core, 0–100; needs two readings.
    pub cpu: Option<f32>,
}

/// Any window of the running dock.
pub fn dock() -> Option<HWND> {
    unsafe { FindWindowW(w!("KrakenDock"), None) }.ok()
}

impl Usage {
    pub fn read(&mut self) {
        (self.memory, self.cpu) = (None, None);
        let Some(hwnd) = dock() else {
            self.last = None;
            return;
        };
        unsafe {
            let mut pid = 0;
            GetWindowThreadProcessId(hwnd, Some(&mut pid));
            let Ok(p) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
                return;
            };
            let mut m = PROCESS_MEMORY_COUNTERS_EX2::default();
            let size = std::mem::size_of_val(&m) as u32;
            m.cb = size;
            if GetProcessMemoryInfo(p, &mut m as *mut _ as *mut PROCESS_MEMORY_COUNTERS, size)
                .is_ok()
            {
                self.memory = Some(m.PrivateWorkingSetSize as f32 / 1_048_576.0);
            }
            if let Some(spent) = cpu_time(p) {
                let now = Instant::now();
                if let Some((old_pid, t, before)) = self.last
                    && old_pid == pid
                {
                    let secs = now.duration_since(t).as_secs_f64().max(0.001);
                    // Times come in units of 100 ns.
                    let used = spent.saturating_sub(before) as f64 / 1e7;
                    self.cpu = Some((used / secs * 100.0) as f32);
                }
                self.last = Some((pid, now, spent));
            }
            let _ = CloseHandle(p);
        }
    }
}

fn cpu_time(p: HANDLE) -> Option<u64> {
    let mut t = [FILETIME::default(); 4];
    let [a, b, k, u] = &mut t;
    unsafe { GetProcessTimes(p, a, b, k, u) }.ok()?;
    let n = |f: &FILETIME| (f.dwHighDateTime as u64) << 32 | f.dwLowDateTime as u64;
    Some(n(&t[2]) + n(&t[3]))
}
