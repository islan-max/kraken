//! Where the picture goes when there is a second screen: the same as Win+P. Windows keeps the
//! choice in its display database, and `SetDisplayConfig` with a topology applies it at once.

use windows::Win32::Devices::Display::{
    DISPLAYCONFIG_MODE_INFO, DISPLAYCONFIG_PATH_INFO, DISPLAYCONFIG_TOPOLOGY_CLONE,
    DISPLAYCONFIG_TOPOLOGY_EXTEND, DISPLAYCONFIG_TOPOLOGY_EXTERNAL, DISPLAYCONFIG_TOPOLOGY_ID,
    DISPLAYCONFIG_TOPOLOGY_INTERNAL, GetDisplayConfigBufferSizes, QDC_DATABASE_CURRENT,
    QueryDisplayConfig, SDC_APPLY, SDC_TOPOLOGY_CLONE, SDC_TOPOLOGY_EXTEND, SDC_TOPOLOGY_EXTERNAL,
    SDC_TOPOLOGY_INTERNAL, SET_DISPLAY_CONFIG_FLAGS, SetDisplayConfig,
};

pub const MODES: [&str; 4] = [
    "Só a tela do PC",
    "Duplicar",
    "Estender",
    "Só a segunda tela",
];

/// Index in [`MODES`] of how the screens are used now.
pub fn read() -> Option<usize> {
    let (mut paths, mut modes) = (0u32, 0u32);
    unsafe {
        if GetDisplayConfigBufferSizes(QDC_DATABASE_CURRENT, &mut paths, &mut modes).0 != 0 {
            return None;
        }
        let mut p = vec![DISPLAYCONFIG_PATH_INFO::default(); paths as usize];
        let mut m = vec![DISPLAYCONFIG_MODE_INFO::default(); modes as usize];
        let mut topology = DISPLAYCONFIG_TOPOLOGY_ID::default();
        let got = QueryDisplayConfig(
            QDC_DATABASE_CURRENT,
            &mut paths,
            p.as_mut_ptr(),
            &mut modes,
            m.as_mut_ptr(),
            Some(&mut topology),
        );
        if got.0 != 0 {
            return None;
        }
        [
            DISPLAYCONFIG_TOPOLOGY_INTERNAL,
            DISPLAYCONFIG_TOPOLOGY_CLONE,
            DISPLAYCONFIG_TOPOLOGY_EXTEND,
            DISPLAYCONFIG_TOPOLOGY_EXTERNAL,
        ]
        .iter()
        .position(|t| *t == topology)
    }
}

/// Applies one of [`MODES`] at once; false when Windows refuses (for example "only the second
/// screen" with no second screen).
pub fn set(mode: usize) -> bool {
    let flag: SET_DISPLAY_CONFIG_FLAGS = match mode {
        0 => SDC_TOPOLOGY_INTERNAL,
        1 => SDC_TOPOLOGY_CLONE,
        2 => SDC_TOPOLOGY_EXTEND,
        3 => SDC_TOPOLOGY_EXTERNAL,
        _ => return false,
    };
    unsafe { SetDisplayConfig(None, None, SDC_APPLY | flag) == 0 }
}
