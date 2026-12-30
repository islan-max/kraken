//! Where the picture goes when there is a second screen: the same as Win+P. Windows keeps the
//! choice in its display database, and `SetDisplayConfig` with a topology applies it at once.

use windows::Win32::Devices::Display::{
    DISPLAYCONFIG_MODE_INFO, DISPLAYCONFIG_PATH_INFO, DISPLAYCONFIG_TOPOLOGY_CLONE,
    DISPLAYCONFIG_TOPOLOGY_EXTEND, DISPLAYCONFIG_TOPOLOGY_EXTERNAL, DISPLAYCONFIG_TOPOLOGY_ID,
    DISPLAYCONFIG_TOPOLOGY_INTERNAL, GetDisplayConfigBufferSizes, QDC_DATABASE_CURRENT,
    QueryDisplayConfig, SDC_APPLY, SDC_TOPOLOGY_CLONE, SDC_TOPOLOGY_EXTEND, SDC_TOPOLOGY_EXTERNAL,
    SDC_TOPOLOGY_INTERNAL, SDC_VALIDATE, SET_DISPLAY_CONFIG_FLAGS, SetDisplayConfig,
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

const FLAGS: [SET_DISPLAY_CONFIG_FLAGS; 4] = [
    SDC_TOPOLOGY_INTERNAL,
    SDC_TOPOLOGY_CLONE,
    SDC_TOPOLOGY_EXTEND,
    SDC_TOPOLOGY_EXTERNAL,
];

/// Which of [`MODES`] Windows would take now. It only asks; nothing on the screens changes. With
/// a single screen on (a notebook with the lid closed counts as off) only the first one passes.
pub fn allowed() -> [bool; 4] {
    FLAGS.map(|f| unsafe { SetDisplayConfig(None, None, SDC_VALIDATE | f) } == 0)
}

/// Applies one of [`MODES`] at once; false when Windows refuses. It takes as long as the screens
/// take to change, so it is never called by the thread that draws.
pub fn set(mode: usize) -> bool {
    FLAGS
        .get(mode)
        .is_some_and(|f| unsafe { SetDisplayConfig(None, None, SDC_APPLY | *f) } == 0)
}
