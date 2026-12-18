//! The small notices of the bar: things that matter only while they are true (a muted microphone,
//! a VPN, a disk almost full). Each one is read cheaply, so a look every half minute costs
//! nothing; the ones Windows announces are read again at once.

use std::ffi::c_void;

use kraken_core::win::{WideStr, from_wide};
use kraken_dock::set;
use windows::Win32::Devices::Display::{
    DISPLAYCONFIG_MODE_INFO, DISPLAYCONFIG_OUTPUT_TECHNOLOGY_INTERNAL,
    DISPLAYCONFIG_OUTPUT_TECHNOLOGY_MIRACAST, DISPLAYCONFIG_PATH_INFO,
    DISPLAYCONFIG_TOPOLOGY_CLONE, DISPLAYCONFIG_TOPOLOGY_EXTERNAL, DISPLAYCONFIG_TOPOLOGY_ID,
    DISPLAYCONFIG_TOPOLOGY_INTERNAL, GetDisplayConfigBufferSizes, QDC_ALL_PATHS,
    QDC_DATABASE_CURRENT, QDC_ONLY_ACTIVE_PATHS, QUERY_DISPLAY_CONFIG_FLAGS, QueryDisplayConfig,
};
use windows::Win32::Foundation::{ERROR_SUCCESS, WIN32_ERROR};
use windows::Win32::NetworkManagement::IpHelper::{
    GAA_FLAG_SKIP_ANYCAST, GAA_FLAG_SKIP_DNS_SERVER, GAA_FLAG_SKIP_MULTICAST, GetAdaptersAddresses,
    IP_ADAPTER_ADDRESSES_LH,
};
use windows::Win32::NetworkManagement::Ndis::IfOperStatusUp;
use windows::Win32::Storage::FileSystem::{GetDiskFreeSpaceExW, GetDriveTypeW, GetLogicalDrives};
use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, RRF_RT_REG_QWORD, RegCloseKey,
    RegEnumKeyExW, RegGetValueW, RegOpenKeyExW,
};
use windows::Win32::System::SecurityCenter::{
    WSC_SECURITY_PROVIDER, WSC_SECURITY_PROVIDER_ANTIVIRUS, WSC_SECURITY_PROVIDER_FIREWALL,
    WSC_SECURITY_PROVIDER_HEALTH_POOR, WSC_SECURITY_PROVIDER_HEALTH_SNOOZE,
    WscGetSecurityProviderHealth,
};
use windows::core::PWSTR;

/// How many show at once; the rest become a "+2".
pub const SHOWN: usize = 3;

/// Most urgent first: this is also the order they show in.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum Kind {
    /// The antivirus or the firewall is off.
    Protection,
    /// The microphone is muted for the whole of Windows.
    Mic,
    /// The screen goes to a TV or a screen without a cable (Win+K).
    Cast,
    /// Both screens show the same thing.
    Mirror,
    /// Only the screen of the PC is on, with another one plugged.
    PcOnly,
    /// Only the second screen is on.
    SecondOnly,
    /// An update waits for the PC to restart.
    Restart,
    /// A disk with less than a tenth free.
    Disk,
    /// Some program is reading where the PC is.
    Location,
    Vpn,
    /// Battery saver.
    Saver,
    /// A pen drive or a card.
    Drive,
    /// The forecast says rain soon.
    Rain,
}

pub const ALL: [Kind; 13] = [
    Kind::Protection,
    Kind::Mic,
    Kind::Cast,
    Kind::Mirror,
    Kind::PcOnly,
    Kind::SecondOnly,
    Kind::Restart,
    Kind::Disk,
    Kind::Location,
    Kind::Vpn,
    Kind::Saver,
    Kind::Drive,
    Kind::Rain,
];

/// How loud a notice is: nothing special, something to look at, something wrong.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tone {
    Plain,
    Attention,
    Problem,
}

impl Kind {
    /// The picture, from Segoe Fluent Icons.
    pub fn glyph(self) -> char {
        match self {
            Kind::Protection => set::SHIELD,
            Kind::Mic => set::MIC_OFF,
            Kind::Cast => set::CAST_ON,
            Kind::Mirror => set::SCREEN_SHARE,
            Kind::PcOnly => set::COMPUTER,
            Kind::SecondOnly => set::MONITOR,
            Kind::Restart => set::RESTART,
            Kind::Disk => set::DISK,
            Kind::Location => set::LOCATION,
            Kind::Vpn => set::VPN,
            Kind::Saver => set::SAVER,
            Kind::Drive => set::USB,
            Kind::Rain => set::RAIN,
        }
    }

    pub fn tone(self) -> Tone {
        match self {
            Kind::Protection | Kind::Mic => Tone::Problem,
            Kind::Restart | Kind::Disk => Tone::Attention,
            _ => Tone::Plain,
        }
    }

    /// What the island says when it turns on (or off), in two short pieces.
    pub fn words(self, on: bool) -> (&'static str, &'static str) {
        match (self, on) {
            (Kind::Protection, _) => ("Proteção", "Desligada"),
            (Kind::Mic, true) => ("Microfone", "Mudo"),
            (Kind::Mic, false) => ("Microfone", "Ligado"),
            (Kind::Cast, _) => ("Transmitindo", "Sem fio"),
            (Kind::Mirror, _) => ("Telas", "Duplicadas"),
            (Kind::PcOnly, _) => ("Tela", "Só a do PC"),
            (Kind::SecondOnly, _) => ("Tela", "Só a segunda"),
            (Kind::Restart, _) => ("Atualização", "Reiniciar"),
            (Kind::Disk, _) => ("Disco", "Quase cheio"),
            (Kind::Location, _) => ("Localização", "Em uso"),
            (Kind::Vpn, true) => ("VPN", "Ligada"),
            (Kind::Vpn, false) => ("VPN", "Desligada"),
            (Kind::Saver, _) => ("Economia", "Ligada"),
            (Kind::Drive, _) => ("Pendrive", "Conectado"),
            (Kind::Rain, _) => ("Chuva", "Vem aí"),
        }
    }

    /// Whether the island also says when it goes away.
    pub fn tells_when_gone(self) -> bool {
        matches!(self, Kind::Mic | Kind::Vpn)
    }

    /// For the island, and for messages between threads.
    pub fn number(self) -> usize {
        self as usize
    }

    pub fn from_number(n: usize) -> Option<Kind> {
        ALL.get(n).copied()
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub struct Set(u16);

impl Set {
    pub fn bits(self) -> usize {
        self.0 as usize
    }

    pub fn from_bits(v: usize) -> Set {
        Set(v as u16 & ((1 << ALL.len()) - 1))
    }

    /// How the screens are used, as Win+P says: only the unusual ways show.
    fn with_screens(self) -> Set {
        let (layout, wireless) = screens();
        self.with(Kind::Cast, wireless)
            .with(Kind::Mirror, layout == Layout::Mirror)
            .with(Kind::PcOnly, layout == Layout::PcOnly)
            .with(Kind::SecondOnly, layout == Layout::SecondOnly)
    }

    pub fn has(self, k: Kind) -> bool {
        self.0 & (1 << k as u16) != 0
    }

    pub fn with(self, k: Kind, on: bool) -> Set {
        let bit = 1 << k as u16;
        Set(if on { self.0 | bit } else { self.0 & !bit })
    }

    /// Those that are on, most urgent first.
    pub fn on(self) -> impl Iterator<Item = Kind> {
        ALL.into_iter().filter(move |k| self.has(*k))
    }

    /// What the bar draws: the first ones, and how many are left out.
    pub fn visible(self) -> (Vec<Kind>, usize) {
        let all: Vec<Kind> = self.on().collect();
        let hidden = all.len().saturating_sub(SHOWN);
        (all.into_iter().take(SHOWN).collect(), hidden)
    }
}

/// Everything this file can read. The microphone and the rain come from elsewhere.
pub fn read() -> Set {
    Set::default()
        .with(Kind::Protection, protection_off())
        .with(Kind::Restart, restart_pending())
        .with(Kind::Disk, disk_low())
        .with(Kind::Location, location_in_use())
        .with(Kind::Vpn, vpn_up())
        .with(Kind::Saver, saver_on())
        .with(Kind::Drive, drive_plugged())
        .with_screens()
}

// ---------------------------------------------------------------- registry

fn exists(root: HKEY, path: &str) -> bool {
    unsafe {
        let mut k = HKEY::default();
        let ok = RegOpenKeyExW(root, WideStr::new(path).pcwstr(), None, KEY_READ, &mut k).is_ok();
        if ok {
            let _ = RegCloseKey(k);
        }
        ok
    }
}

fn children(root: HKEY, path: &str) -> Vec<String> {
    let mut out = Vec::new();
    unsafe {
        let mut k = HKEY::default();
        if RegOpenKeyExW(root, WideStr::new(path).pcwstr(), None, KEY_READ, &mut k).is_err() {
            return out;
        }
        let mut name = [0u16; 512];
        for i in 0.. {
            let mut len = name.len() as u32;
            let at = Some(PWSTR(name.as_mut_ptr()));
            if RegEnumKeyExW(k, i, at, &mut len, None, None, None, None) != WIN32_ERROR(0) {
                break;
            }
            out.push(String::from_utf16_lossy(&name[..len as usize]));
        }
        let _ = RegCloseKey(k);
    }
    out
}

fn qword(root: HKEY, path: &str, name: &str) -> u64 {
    let (mut v, mut size) = (0u64, size_of::<u64>() as u32);
    let r = unsafe {
        RegGetValueW(
            root,
            WideStr::new(path).pcwstr(),
            WideStr::new(name).pcwstr(),
            RRF_RT_REG_QWORD,
            None,
            Some(&mut v as *mut u64 as *mut c_void),
            Some(&mut size),
        )
    };
    if r == ERROR_SUCCESS { v } else { 0 }
}

/// Windows writes when each program started and stopped using a capability; no stop yet (or one
/// older than the start) means it is in use.
fn in_use(capability: &str) -> bool {
    let base = format!(
        r"Software\Microsoft\Windows\CurrentVersion\CapabilityAccessManager\ConsentStore\{capability}"
    );
    let mut apps = Vec::new();
    for name in children(HKEY_CURRENT_USER, &base) {
        if name == "NonPackaged" {
            for desktop in children(HKEY_CURRENT_USER, &format!(r"{base}\NonPackaged")) {
                // The weather of the island asks where the PC is; that is not news.
                if !desktop.to_lowercase().contains("kraken") {
                    apps.push(format!(r"{base}\NonPackaged\{desktop}"));
                }
            }
        } else {
            apps.push(format!(r"{base}\{name}"));
        }
    }
    apps.iter().any(|a| {
        let start = qword(HKEY_CURRENT_USER, a, "LastUsedTimeStart");
        start != 0 && start > qword(HKEY_CURRENT_USER, a, "LastUsedTimeStop")
    })
}

fn location_in_use() -> bool {
    in_use("location")
}

fn restart_pending() -> bool {
    const BASE: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion";
    [
        r"WindowsUpdate\Auto Update\RebootRequired",
        r"Component Based Servicing\RebootPending",
    ]
    .iter()
    .any(|p| exists(HKEY_LOCAL_MACHINE, &format!(r"{BASE}\{p}")))
}

// ---------------------------------------------------------------- disks

/// The letters of the drives that are of the given kind (2 removable, 3 fixed) and have something
/// in them, with what is free and the total.
fn drives(kind: u32) -> Vec<(char, u64, u64)> {
    let mut out = Vec::new();
    let mask = unsafe { GetLogicalDrives() };
    for i in 0..26u32 {
        if mask & (1 << i) == 0 {
            continue;
        }
        let letter = (b'A' + i as u8) as char;
        let root = WideStr::new(&format!(r"{letter}:\"));
        if unsafe { GetDriveTypeW(root.pcwstr()) } != kind {
            continue;
        }
        let (mut free, mut total) = (0u64, 0u64);
        let got =
            unsafe { GetDiskFreeSpaceExW(root.pcwstr(), Some(&mut free), Some(&mut total), None) };
        if got.is_ok() && total > 0 {
            out.push((letter, free, total));
        }
    }
    out
}

fn disk_low() -> bool {
    drives(3).iter().any(|(_, free, total)| free * 10 < *total)
}

fn drive_plugged() -> bool {
    // A and B are floppy disks, from another time.
    drives(2).iter().any(|(letter, ..)| *letter > 'B')
}

// ---------------------------------------------------------------- the rest

fn saver_on() -> bool {
    let mut p = SYSTEM_POWER_STATUS::default();
    unsafe { GetSystemPowerStatus(&mut p) }.is_ok() && p.SystemStatusFlag & 1 != 0
}

/// A tunnel or dial-up connection that is up, or an adapter with a name of a VPN that is up.
fn vpn_up() -> bool {
    const NAMES: [&str; 9] = [
        "vpn",
        "wireguard",
        "wintun",
        "nordlynx",
        "openvpn",
        "tap-windows",
        "warp",
        "proton",
        "tailscale",
    ];
    let mut len = 0u32;
    let flags = GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_MULTICAST | GAA_FLAG_SKIP_DNS_SERVER;
    let ask = |buf: Option<*mut IP_ADAPTER_ADDRESSES_LH>, len: &mut u32| unsafe {
        GetAdaptersAddresses(0, flags, None, buf, len)
    };
    // The first call only says how much room it needs (111: too small).
    if ask(None, &mut len) != 111 || len == 0 {
        return false;
    }
    let mut room = vec![0u64; (len as usize).div_ceil(8)];
    let first = room.as_mut_ptr() as *mut IP_ADAPTER_ADDRESSES_LH;
    if ask(Some(first), &mut len) != 0 {
        return false;
    }
    let mut at = first;
    while !at.is_null() {
        let a = unsafe { &*at };
        if a.OperStatus == IfOperStatusUp {
            let name = unsafe { from_wide_ptr(a.Description) }.to_lowercase();
            // 23 is dial-up (PPP) and 131 a tunnel.
            if a.IfType == 23 || a.IfType == 131 || NAMES.iter().any(|n| name.contains(n)) {
                return true;
            }
        }
        at = a.Next;
    }
    false
}

unsafe fn from_wide_ptr(p: PWSTR) -> String {
    if p.is_null() {
        return String::new();
    }
    let s = unsafe { std::slice::from_raw_parts(p.0, p.as_wide().len()) };
    from_wide(s)
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Layout {
    /// Extended (the usual) or a single screen: nothing to say.
    Usual,
    Mirror,
    PcOnly,
    SecondOnly,
}

/// The paths (screen to cable to screen) of one kind of look at the display settings.
fn paths(
    flags: QUERY_DISPLAY_CONFIG_FLAGS,
) -> Option<(Vec<DISPLAYCONFIG_PATH_INFO>, DISPLAYCONFIG_TOPOLOGY_ID)> {
    unsafe {
        let (mut np, mut nm) = (0u32, 0u32);
        if GetDisplayConfigBufferSizes(flags, &mut np, &mut nm) != ERROR_SUCCESS {
            return None;
        }
        let mut paths = vec![DISPLAYCONFIG_PATH_INFO::default(); np as usize];
        let mut modes = vec![DISPLAYCONFIG_MODE_INFO::default(); nm as usize];
        let mut topology = DISPLAYCONFIG_TOPOLOGY_ID::default();
        // The topology only comes with the saved settings.
        let ask = (flags == QDC_DATABASE_CURRENT).then_some(&mut topology as *mut _);
        let got = QueryDisplayConfig(
            flags,
            &mut np,
            paths.as_mut_ptr(),
            &mut nm,
            modes.as_mut_ptr(),
            ask,
        );
        (got == ERROR_SUCCESS).then(|| {
            paths.truncate(np as usize);
            (paths, topology)
        })
    }
}

/// How the screens are used, and whether one of them is wireless.
fn screens() -> (Layout, bool) {
    let wireless = paths(QDC_ONLY_ACTIVE_PATHS).is_some_and(|(p, _)| {
        p.iter()
            .any(|p| p.targetInfo.outputTechnology == DISPLAYCONFIG_OUTPUT_TECHNOLOGY_MIRACAST)
    });
    let layout = match paths(QDC_DATABASE_CURRENT) {
        Some((active, t)) if t == DISPLAYCONFIG_TOPOLOGY_CLONE && active.len() > 1 => {
            Layout::Mirror
        }
        Some((_, t)) if t == DISPLAYCONFIG_TOPOLOGY_EXTERNAL => Layout::SecondOnly,
        // Only the PC, but is there another one to use?
        Some((_, t)) if t == DISPLAYCONFIG_TOPOLOGY_INTERNAL => {
            let other = paths(QDC_ALL_PATHS).is_some_and(|(all, _)| {
                all.iter().any(|p| {
                    p.targetInfo.targetAvailable.as_bool()
                        && p.targetInfo.outputTechnology != DISPLAYCONFIG_OUTPUT_TECHNOLOGY_INTERNAL
                })
            });
            if other { Layout::PcOnly } else { Layout::Usual }
        }
        _ => Layout::Usual,
    };
    (layout, wireless)
}

/// The antivirus or the firewall that Windows watches is bad or snoozed.
fn protection_off() -> bool {
    let bad = |what: WSC_SECURITY_PROVIDER| {
        let mut health = Default::default();
        unsafe { WscGetSecurityProviderHealth(what.0 as u32, &mut health) }.is_ok()
            && (health == WSC_SECURITY_PROVIDER_HEALTH_POOR
                || health == WSC_SECURITY_PROVIDER_HEALTH_SNOOZE)
    };
    bad(WSC_SECURITY_PROVIDER_ANTIVIRUS) || bad(WSC_SECURITY_PROVIDER_FIREWALL)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_three_show_and_the_rest_count() {
        let all = ALL.iter().fold(Set::default(), |s, k| s.with(*k, true));
        let (shown, hidden) = all.visible();
        assert_eq!(shown, [Kind::Protection, Kind::Mic, Kind::Cast]);
        assert_eq!(hidden, 10);
        let two = Set::default().with(Kind::Rain, true).with(Kind::Vpn, true);
        assert_eq!(two.visible(), (vec![Kind::Vpn, Kind::Rain], 0));
        assert_eq!(Set::default().visible(), (vec![], 0));
    }

    #[test]
    fn a_number_gives_the_same_kind_back() {
        for k in ALL {
            assert_eq!(Kind::from_number(k.number()), Some(k));
        }
        assert_eq!(Kind::from_number(ALL.len()), None);
    }

    /// Not a check: shows what this PC says right now (`-- --nocapture`).
    #[test]
    fn how_long_each_read_takes() {
        let time = |name: &str, f: fn() -> bool| {
            f();
            let t = std::time::Instant::now();
            for _ in 0..20 {
                f();
            }
            println!("{name}: {:?}", t.elapsed() / 20);
        };
        time("protecao", protection_off);
        time("reinicio", restart_pending);
        time("disco", disk_low);
        time("local", location_in_use);
        time("vpn", vpn_up);
        time("economia", saver_on);
        time("pendrive", drive_plugged);
    }

    #[test]
    fn what_is_on_now() {
        let t = std::time::Instant::now();
        let now = read();
        println!(
            "agora: {:?} em {:?}; telas {:?}; discos {:?}; vpn {}; economia {}; protecao {}",
            now.on().collect::<Vec<_>>(),
            t.elapsed(),
            screens(),
            drives(3),
            vpn_up(),
            saver_on(),
            protection_off()
        );
    }
}
