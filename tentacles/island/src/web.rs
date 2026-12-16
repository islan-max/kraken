//! Reads one address of the internet, always over a checked https connection.

use std::ffi::c_void;

use kraken_core::win::WideStr;
use windows::Win32::Foundation::{E_FAIL, E_OUTOFMEMORY};
use windows::Win32::Networking::WinHttp::{
    WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_FLAG_SECURE, WinHttpCloseHandle, WinHttpConnect,
    WinHttpOpen, WinHttpOpenRequest, WinHttpReadData, WinHttpReceiveResponse, WinHttpSendRequest,
    WinHttpSetTimeouts,
};
use windows::core::{Error, PCWSTR, Result, w};

const HTTPS: u16 = 443;
/// Nothing the island reads is near this big.
const LIMIT: usize = 1 << 20;

/// Closes itself.
struct Handle(*mut c_void);

impl Handle {
    fn new(h: *mut c_void) -> Result<Self> {
        if h.is_null() {
            Err(Error::from_thread())
        } else {
            Ok(Handle(h))
        }
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        let _ = unsafe { WinHttpCloseHandle(self.0) };
    }
}

pub fn get(host: &str, path: &str) -> Result<String> {
    let (host, path) = (WideStr::new(host), WideStr::new(path));
    let none = PCWSTR::null();
    unsafe {
        let how = WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY;
        let session = Handle::new(WinHttpOpen(w!("Kraken"), how, none, none, 0))?;
        WinHttpSetTimeouts(session.0, 8000, 8000, 8000, 8000)?;
        let site = Handle::new(WinHttpConnect(session.0, host.pcwstr(), HTTPS, 0))?;
        let ask = Handle::new(WinHttpOpenRequest(
            site.0,
            w!("GET"),
            path.pcwstr(),
            none,
            none,
            std::ptr::null(),
            WINHTTP_FLAG_SECURE,
        ))?;
        WinHttpSendRequest(ask.0, None, None, 0, 0, 0)?;
        WinHttpReceiveResponse(ask.0, std::ptr::null_mut())?;
        let mut all = Vec::new();
        let mut part = [0u8; 4096];
        loop {
            let mut n = 0;
            let at = part.as_mut_ptr() as *mut c_void;
            WinHttpReadData(ask.0, at, part.len() as u32, &mut n)?;
            if n == 0 {
                break;
            }
            all.extend_from_slice(&part[..n as usize]);
            if all.len() > LIMIT {
                return Err(Error::from_hresult(E_OUTOFMEMORY));
            }
        }
        String::from_utf8(all).map_err(|_| Error::from_hresult(E_FAIL))
    }
}
