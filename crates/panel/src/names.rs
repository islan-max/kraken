//! The name of a program as people know it, from the details of its file.

use kraken_core::win::WideStr;
use windows::Win32::Storage::FileSystem::{
    GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW,
};

pub fn of(exe: &str) -> String {
    let file = std::path::Path::new(exe)
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| exe.into());
    description(exe).unwrap_or(file)
}

fn description(exe: &str) -> Option<String> {
    let path = WideStr::new(exe);
    unsafe {
        let size = GetFileVersionInfoSizeW(path.pcwstr(), None);
        if size == 0 {
            return None;
        }
        let mut data = vec![0u8; size as usize];
        GetFileVersionInfoW(path.pcwstr(), None, size, data.as_mut_ptr() as *mut _).ok()?;
        let query = |what: &str| -> Option<(*const u16, usize)> {
            let (mut at, mut len) = (std::ptr::null_mut(), 0u32);
            let what = WideStr::new(what);
            VerQueryValueW(data.as_ptr() as *const _, what.pcwstr(), &mut at, &mut len)
                .as_bool()
                .then_some((at as *const u16, len as usize))
                .filter(|v| v.1 > 0)
        };
        // The file says in which language its texts are.
        let (lang, _) = query(r"\VarFileInfo\Translation")?;
        let (a, b) = (*lang, *lang.add(1));
        let (text, len) = query(&format!(r"\StringFileInfo\{a:04x}{b:04x}\FileDescription"))?;
        let text = String::from_utf16_lossy(std::slice::from_raw_parts(text, len));
        let text = text.trim_matches(['\0', ' ']).to_string();
        (!text.is_empty()).then_some(text)
    }
}
