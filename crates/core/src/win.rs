//! Small Win32 helpers shared by tentacles.

use windows::core::PCWSTR;

/// Null-terminated UTF-16 buffer for Win32 calls. Keep it alive while the pointer is used.
pub struct WideStr(Vec<u16>);

impl WideStr {
    pub fn new(s: &str) -> Self {
        WideStr(s.encode_utf16().chain(std::iter::once(0)).collect())
    }
    pub fn pcwstr(&self) -> PCWSTR {
        PCWSTR(self.0.as_ptr())
    }
}

/// Converts a UTF-16 buffer (possibly null-terminated) into a String.
pub fn from_wide(buf: &[u16]) -> String {
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..end])
}
