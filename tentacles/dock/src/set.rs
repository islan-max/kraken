//! The icons of Kraken: Material Symbols Rounded (Google, Apache 2.0), cut to what is used.
//! Each one is a private-use character that only `Glyphs` knows: the outline one, and the filled one
//! with [`filled`]. Names are the ones of the font.

/// First character of the range that belongs to these icons.
pub const FIRST: u32 = 0x10_0000;
/// The distance between an outline icon and its filled twin.
pub const FILL_AT: u32 = 0x2000;

const fn at(code: u32) -> char {
    match char::from_u32(FIRST + code - 0xE000) {
        Some(c) => c,
        None => panic!("outside the range"),
    }
}

/// The filled twin of an outline icon.
pub fn filled(c: char) -> char {
    char::from_u32(c as u32 + FILL_AT).unwrap_or(c)
}

/// `bluetooth`
pub const BLUETOOTH: char = at(0xe1a7);
/// `wifi`
pub const WIFI: char = at(0xe63e);
/// `wifi_1_bar`
pub const WIFI_1: char = at(0xe4ca);
/// `wifi_2_bar`
pub const WIFI_2: char = at(0xe4d9);
/// `wifi_off`
pub const WIFI_OFF: char = at(0xe648);
/// `signal_wifi_bad`
pub const WIFI_BAD: char = at(0xf063);
/// `lan`
pub const LAN: char = at(0xeb2f);
/// `volume_off`
pub const VOL_OFF: char = at(0xe04f);
/// `volume_mute`
pub const VOL_MUTE: char = at(0xe04e);
/// `volume_down`
pub const VOL_DOWN: char = at(0xe04d);
/// `volume_up`
pub const VOL_UP: char = at(0xe050);
/// `headphones`
pub const HEADPHONES: char = at(0xe310);
/// `tv`
pub const TV: char = at(0xe333);
/// `speaker`
pub const SPEAKER: char = at(0xe32d);
/// `light_mode`
pub const SUN: char = at(0xe518);
/// `battery_android_0`
pub const BATT_0: char = at(0xf30d);
/// `battery_android_1`
pub const BATT_1: char = at(0xf30c);
/// `battery_android_2`
pub const BATT_2: char = at(0xf30b);
/// `battery_android_3`
pub const BATT_3: char = at(0xf30a);
/// `battery_android_4`
pub const BATT_4: char = at(0xf309);
/// `battery_android_5`
pub const BATT_5: char = at(0xf308);
/// `battery_android_6`
pub const BATT_6: char = at(0xf307);
/// `battery_android_full`
pub const BATT_FULL: char = at(0xf304);
/// `battery_android_bolt`
pub const BATT_BOLT: char = at(0xf305);
/// `shield`
pub const SHIELD: char = at(0xe75b);
/// `mic_off`
pub const MIC_OFF: char = at(0xe02b);
/// `cast`
pub const CAST: char = at(0xe307);
/// `cast_connected`
pub const CAST_ON: char = at(0xe308);
/// `screen_share`
pub const SCREEN_SHARE: char = at(0xe0e2);
/// `computer`
pub const COMPUTER: char = at(0xe30a);
/// `monitor`
pub const MONITOR: char = at(0xef5b);
/// `restart_alt`
pub const RESTART: char = at(0xf053);
/// `hard_drive`
pub const DISK: char = at(0xf80e);
/// `usb`
pub const USB: char = at(0xe1e0);
/// `pin_drop`
pub const LOCATION: char = at(0xe55e);
/// `vpn_lock`
pub const VPN: char = at(0xe62f);
/// `battery_saver`
pub const SAVER: char = at(0xefde);
/// `rainy`
pub const RAIN: char = at(0xf176);
/// `do_not_disturb_on`
pub const QUIET: char = at(0xe15c);
/// `power_settings_new`
pub const POWER: char = at(0xe8ac);
/// `bedtime`
pub const MOON: char = at(0xe1f9);
/// `lock`
pub const LOCK: char = at(0xe88d);
/// `logout`
pub const LOGOUT: char = at(0xe9ba);
/// `mode_standby`
pub const STANDBY: char = at(0xf037);
/// `settings`
pub const SETTINGS: char = at(0xe8b8);
/// `notifications`
pub const NOTIFY: char = at(0xe7f4);
/// `warning`
pub const WARNING: char = at(0xe002);
/// `keyboard_capslock`
pub const CAPS: char = at(0xe318);
/// `sd_card`
pub const SD: char = at(0xe1c2);
