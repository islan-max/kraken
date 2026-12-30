//! Joining a Wi-Fi network, with a password when it asks for one: the profile is handed to
//! Windows, which keeps the password from then on, and Windows says by itself how it went. A
//! password that did not work leaves nothing behind. It is never written to the log or to a file
//! of ours, and it is wiped from the memory as soon as it is let go.

use std::ffi::c_void;
use std::fmt::Write;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use kraken_core::info;
use kraken_core::win::WideStr;
use windows::Win32::Foundation::HANDLE;
use windows::Win32::NetworkManagement::WiFi::{
    DOT11_AUTH_ALGO_80211_OPEN, DOT11_AUTH_ALGO_OWE, DOT11_AUTH_ALGO_RSNA,
    DOT11_AUTH_ALGO_RSNA_PSK, DOT11_AUTH_ALGO_WPA3_ENT, DOT11_AUTH_ALGO_WPA3_SAE,
    DOT11_AUTH_ALGORITHM, L2_NOTIFICATION_DATA, ONEX_EAP_FAILURE_RECEIVED,
    ONEX_PROFILE_EXPIRED_EXPLICIT_CREDENTIALS, ONEX_REASON_CODE, ONEX_UI_CANCELLED,
    ONEX_UI_DISABLED, ONEX_UI_FAILURE, ONEX_UI_NOT_PERMITTED, WLAN_CONNECTION_NOTIFICATION_DATA,
    WLAN_CONNECTION_PARAMETERS, WLAN_NOTIFICATION_SOURCE_ACM, WLAN_NOTIFICATION_SOURCE_NONE,
    WLAN_REASON_CODE_KEY_MISMATCH, WLAN_REASON_CODE_MSMSEC_PSK_MISMATCH_SUSPECTED,
    WLAN_REASON_CODE_SUCCESS, WLAN_SET_EAPHOST_FLAGS, WlanConnect, WlanDeleteProfile,
    WlanFreeMemory, WlanGetProfile, WlanRegisterNotification, WlanSetProfile,
    WlanSetProfileEapXmlUserData, dot11_BSS_type_any, wlan_connection_mode_profile,
    wlan_notification_acm_connection_attempt_fail, wlan_notification_acm_connection_complete,
};
use windows::core::{GUID, PCWSTR, PWSTR};

use crate::net::Net;

/// The longest key there is: 64 digits. A password goes up to 63.
const LONGEST: usize = 64;
/// Of a user and of its password, in the network of a company.
const LONGEST_LOGIN: usize = 255;
const SHORTEST: usize = 8;
/// Windows gives up by itself well before this.
const PATIENCE: Duration = Duration::from_secs(25);

/// A password being typed. It does not show in any log, and is wiped when it is let go.
#[derive(PartialEq)]
pub struct Secret {
    text: String,
    /// Of a login: any letter, and no smallest size.
    login: bool,
}

impl Secret {
    pub fn new() -> Self {
        // All the room at once: growing would leave pieces of it in the memory.
        Secret {
            text: String::with_capacity(LONGEST),
            login: false,
        }
    }

    pub fn login() -> Self {
        Secret {
            text: String::with_capacity(LONGEST_LOGIN * 4),
            login: true,
        }
    }

    /// Only what a Wi-Fi password can have: the letters and signs of ASCII. A login has the
    /// ones of any language.
    fn push(&mut self, c: char) {
        let fits = if self.login {
            !c.is_control() && self.text.chars().count() < LONGEST_LOGIN
        } else {
            (' '..='~').contains(&c) && self.text.len() < LONGEST
        };
        if fits {
            self.text.push(c);
        }
    }

    pub fn extend(&mut self, all: impl IntoIterator<Item = char>) {
        all.into_iter().for_each(|c| self.push(c));
    }

    pub fn pop(&mut self) {
        self.text.pop();
    }

    pub fn clear(&mut self) {
        wipe(unsafe { self.text.as_bytes_mut() });
        self.text.clear();
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    /// 8 to 63 letters, or the 64 digits of the key itself. Of a login, anything.
    pub fn fits(&self) -> bool {
        let n = self.text.len();
        if self.login {
            return n > 0;
        }
        (SHORTEST..LONGEST).contains(&n) || self.is_raw()
    }

    fn is_raw(&self) -> bool {
        self.text.len() == LONGEST && self.text.bytes().all(|b| b.is_ascii_hexdigit())
    }
}

impl Clone for Secret {
    fn clone(&self) -> Self {
        let mut s = if self.login {
            Secret::login()
        } else {
            Secret::new()
        };
        s.text.push_str(&self.text);
        s
    }
}

impl std::fmt::Debug for Secret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Secret(…)")
    }
}

impl Drop for Secret {
    fn drop(&mut self) {
        self.clear();
    }
}

/// Zeros that the compiler may not skip, even with the memory about to be let go.
fn wipe<T: Copy + Default>(all: &mut [T]) {
    for v in all {
        unsafe { std::ptr::write_volatile(v, T::default()) };
    }
}

/// What a network asks for.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Lock {
    Open,
    /// Open to anyone, but what goes through it is closed.
    Owe,
    Wpa2,
    Wpa3,
    /// Of a company or a school: a user and a password. True when it is of WPA3.
    Company(bool),
    /// Too old, or something that only who takes care of the network can set up in the PC.
    Other,
}

impl Lock {
    pub fn of(auth: DOT11_AUTH_ALGORITHM, secured: bool) -> Self {
        match auth {
            DOT11_AUTH_ALGO_80211_OPEN if !secured => Lock::Open,
            DOT11_AUTH_ALGO_OWE => Lock::Owe,
            DOT11_AUTH_ALGO_RSNA_PSK => Lock::Wpa2,
            DOT11_AUTH_ALGO_WPA3_SAE => Lock::Wpa3,
            DOT11_AUTH_ALGO_RSNA => Lock::Company(false),
            DOT11_AUTH_ALGO_WPA3_ENT => Lock::Company(true),
            _ => Lock::Other,
        }
    }

    pub fn asks(self) -> bool {
        matches!(self, Lock::Wpa2 | Lock::Wpa3) || self.company()
    }

    pub fn company(self) -> bool {
        matches!(self, Lock::Company(_))
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Joined {
    Yes,
    /// Windows says that the password is not the one of the network, or the network refuses the
    /// user.
    Wrong,
    /// The certificate of the network of a company is not known here. Going on without looking
    /// at it would give the password to anyone with a network of the same name.
    Unknown,
    No,
}

fn escape(out: &mut String, text: &str) {
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            // Not allowed in XML at all.
            c if c.is_control() => out.push(' '),
            c => out.push(c),
        }
    }
}

/// The profile of the network, as Windows wants it. The name goes as its bytes, which is how the
/// networks with strange letters are still found.
fn profile(name: &str, ssid: &[u8], lock: Lock, key: Option<&Secret>) -> Option<Page> {
    let (auth, cipher) = match lock {
        Lock::Open => ("open", "none"),
        Lock::Owe => ("OWE", "AES"),
        Lock::Wpa2 => ("WPA2PSK", "AES"),
        Lock::Wpa3 => ("WPA3SAE", "AES"),
        Lock::Company(false) => ("WPA2", "AES"),
        Lock::Company(true) => ("WPA3ENT", "AES"),
        Lock::Other => return None,
    };
    // All the room at once, for the same reason as in `Secret`.
    let mut x = String::with_capacity(4096);
    x.push_str(concat!(
        r#"<?xml version="1.0"?>"#,
        r#"<WLANProfile xmlns="http://www.microsoft.com/networking/WLAN/profile/v1"><name>"#
    ));
    escape(&mut x, name);
    x.push_str("</name><SSIDConfig><SSID><hex>");
    for b in ssid {
        let _ = write!(x, "{b:02X}");
    }
    let company = lock.company();
    let _ = write!(
        x,
        "</hex></SSID></SSIDConfig><connectionType>ESS</connectionType>\
         <connectionMode>auto</connectionMode><MSM><security><authEncryption>\
         <authentication>{auth}</authentication><encryption>{cipher}</encryption>\
         <useOneX>{company}</useOneX>"
    );
    if lock == Lock::Wpa3 {
        // The same network may also have older points that only know WPA2.
        x.push_str(concat!(
            r#"<transitionMode xmlns="http://www.microsoft.com/networking/WLAN/profile/v4">"#,
            "true</transitionMode>"
        ));
    }
    x.push_str("</authEncryption>");
    if company {
        // The user and the password go apart, in `login`.
        x.push_str(PEAP);
    } else if lock.asks() {
        let key = key.filter(|k| k.fits())?;
        let kind = if key.is_raw() {
            "networkKey"
        } else {
            "passPhrase"
        };
        let _ = write!(
            x,
            "<sharedKey><keyType>{kind}</keyType><protected>false</protected><keyMaterial>"
        );
        escape(&mut x, key.text());
        x.push_str("</keyMaterial></sharedKey>");
    }
    x.push_str("</security></MSM></WLANProfile>");
    Some(Page::new(x))
}

/// How the networks of companies and schools check a user and a password (PEAP with
/// MS-CHAPv2): the password only leaves the PC after the certificate of the network is checked.
const PEAP: &str = concat!(
    r#"<OneX xmlns="http://www.microsoft.com/networking/OneX/v1">"#,
    "<authMode>user</authMode><EAPConfig>",
    r#"<EapHostConfig xmlns="http://www.microsoft.com/provisioning/EapHostConfig">"#,
    r#"<EapMethod><Type xmlns="http://www.microsoft.com/provisioning/EapCommon">25</Type>"#,
    r#"<VendorId xmlns="http://www.microsoft.com/provisioning/EapCommon">0</VendorId>"#,
    r#"<VendorType xmlns="http://www.microsoft.com/provisioning/EapCommon">0</VendorType>"#,
    r#"<AuthorId xmlns="http://www.microsoft.com/provisioning/EapCommon">0</AuthorId>"#,
    r#"</EapMethod><Config xmlns="http://www.microsoft.com/provisioning/EapHostConfig">"#,
    r#"<Eap xmlns="http://www.microsoft.com/provisioning/BaseEapConnectionPropertiesV1">"#,
    "<Type>25</Type>",
    r#"<EapType xmlns="http://www.microsoft.com/provisioning/MsPeapConnectionPropertiesV1">"#,
    "<ServerValidation>",
    "<DisableUserPromptForServerValidation>false</DisableUserPromptForServerValidation>",
    "<ServerNames></ServerNames></ServerValidation>",
    "<FastReconnect>true</FastReconnect><InnerEapOptional>false</InnerEapOptional>",
    r#"<Eap xmlns="http://www.microsoft.com/provisioning/BaseEapConnectionPropertiesV1">"#,
    "<Type>26</Type>",
    r#"<EapType xmlns="http://www.microsoft.com/provisioning/MsChapV2ConnectionPropertiesV1">"#,
    "<UseWinLogonCredentials>false</UseWinLogonCredentials></EapType></Eap>",
    "<EnableQuarantineChecks>false</EnableQuarantineChecks>",
    "<RequireCryptoBinding>false</RequireCryptoBinding>",
    "</EapType></Eap></Config></EapHostConfig></EAPConfig></OneX>"
);

/// The user and the password for a profile like that one.
fn login(user: &Secret, key: &Secret) -> Page {
    // "EMPRESA\\ana" has the domain before; "ana@empresa.com" goes whole.
    let (domain, user) = user.text().split_once('\\').unwrap_or(("", user.text()));
    let mut x = String::with_capacity(8192);
    x.push_str(concat!(
        r#"<?xml version="1.0"?><EapHostUserCredentials "#,
        r#"xmlns="http://www.microsoft.com/provisioning/EapHostUserCredentials" "#,
        r#"xmlns:eapCommon="http://www.microsoft.com/provisioning/EapCommon" "#,
        r#"xmlns:baseEap="http://www.microsoft.com/provisioning/BaseEapMethodUserCredentials">"#,
        "<EapMethod><eapCommon:Type>25</eapCommon:Type>",
        "<eapCommon:AuthorId>0</eapCommon:AuthorId></EapMethod><Credentials ",
        r#"xmlns:eapUser="http://www.microsoft.com/provisioning/EapUserPropertiesV1" "#,
        r#"xmlns:baseEap="http://www.microsoft.com/provisioning/BaseEapUserPropertiesV1" "#,
        r#"xmlns:MsPeap="http://www.microsoft.com/provisioning/MsPeapUserPropertiesV1" "#,
        r#"xmlns:MsChapV2="http://www.microsoft.com/provisioning/MsChapV2UserPropertiesV1">"#,
        "<baseEap:Eap><baseEap:Type>25</baseEap:Type><MsPeap:EapType>",
        "<MsPeap:RoutingIdentity></MsPeap:RoutingIdentity>",
        "<baseEap:Eap><baseEap:Type>26</baseEap:Type><MsChapV2:EapType><MsChapV2:Username>"
    ));
    escape(&mut x, user);
    x.push_str("</MsChapV2:Username><MsChapV2:Password>");
    escape(&mut x, key.text());
    x.push_str("</MsChapV2:Password><MsChapV2:LogonDomain>");
    escape(&mut x, domain);
    x.push_str(concat!(
        "</MsChapV2:LogonDomain></MsChapV2:EapType></baseEap:Eap></MsPeap:EapType>",
        "</baseEap:Eap></Credentials></EapHostUserCredentials>"
    ));
    Page::new(x)
}

/// The text of a profile, with the password in it: wiped like the password.
struct Page(Vec<u16>);

impl Page {
    fn new(mut text: String) -> Self {
        let page = Page(text.encode_utf16().chain(Some(0)).collect());
        wipe(unsafe { text.as_bytes_mut() });
        page
    }
}

impl Drop for Page {
    fn drop(&mut self) {
        wipe(&mut self.0);
    }
}

/// Joins a network that Windows does not know yet, or whose password changed.
pub fn new(wlan: HANDLE, adapter: &GUID, net: &Net, key: Option<&Secret>) -> Joined {
    let name = net.profile.as_deref().unwrap_or(&net.ssid);
    let Some(page) = profile(name, &net.raw, net.lock, key) else {
        return Joined::No;
    };
    // A profile that was there is put back if this does not work: it may have been right.
    let before = net.profile.as_deref().and_then(|p| read(wlan, adapter, p));
    if !write(wlan, adapter, &page) {
        return Joined::No;
    }
    drop(page);
    let how = known(wlan, adapter, name);
    if how != Joined::Yes {
        match before {
            Some(old) => {
                write(wlan, adapter, &old);
            }
            None => forget(wlan, adapter, name),
        }
    }
    how
}

/// Joins the network of a company or a school. A profile that is there stays as it is, since who
/// takes care of the network may have made it: only the user and the password change.
pub fn company(wlan: HANDLE, adapter: &GUID, net: &Net, user: &Secret, key: &Secret) -> Joined {
    let name = net.profile.as_deref().unwrap_or(&net.ssid);
    let fresh = net.profile.is_none();
    if fresh && !profile(name, &net.raw, net.lock, None).is_some_and(|p| write(wlan, adapter, &p)) {
        return Joined::No;
    }
    let how = if sign(wlan, adapter, name, &login(user, key)) {
        known(wlan, adapter, name)
    } else {
        Joined::No
    };
    if fresh && how != Joined::Yes {
        forget(wlan, adapter, name);
    }
    how
}

/// Hands Windows the user and the password of a profile. It keeps them locked, for this user.
fn sign(wlan: HANDLE, adapter: &GUID, name: &str, login: &Page) -> bool {
    let name = WideStr::new(name);
    let text = PCWSTR(login.0.as_ptr());
    let mine = WLAN_SET_EAPHOST_FLAGS(0);
    let got =
        unsafe { WlanSetProfileEapXmlUserData(wlan, adapter, name.pcwstr(), mine, text, None) };
    if got != 0 {
        info!("central: o Windows recusou o usuário do Wi-Fi (erro {got})");
    }
    got == 0
}

/// Joins a network by the profile that Windows already has, and waits for the answer.
pub fn known(wlan: HANDLE, adapter: &GUID, profile: &str) -> Joined {
    let (send, hear) = channel();
    let heard_by = Box::new(send);
    let context: *const Sender<Heard> = &*heard_by;
    let all = |source, call| unsafe {
        WlanRegisterNotification(
            wlan,
            source,
            false,
            call,
            Some(context as *const c_void),
            None,
            None,
        )
    };
    if all(WLAN_NOTIFICATION_SOURCE_ACM, Some(heard)) != 0 {
        return Joined::No;
    }
    let name = WideStr::new(profile);
    let params = WLAN_CONNECTION_PARAMETERS {
        wlanConnectionMode: wlan_connection_mode_profile,
        strProfile: name.pcwstr(),
        pDot11Ssid: std::ptr::null_mut(),
        pDesiredBssidList: std::ptr::null_mut(),
        dot11BssType: dot11_BSS_type_any,
        dwFlags: 0,
    };
    let asked = unsafe { WlanConnect(wlan, adapter, &params, None) } == 0;
    let how = if asked {
        wait(&hear, profile)
    } else {
        Joined::No
    };
    // Windows ends a call that is half way before this comes back: after it, nobody uses the box.
    all(WLAN_NOTIFICATION_SOURCE_NONE, None);
    drop(heard_by);
    how
}

/// What Windows said about a try to connect: whether it is over, why, and of which profile.
struct Heard {
    over: bool,
    reason: u32,
    profile: String,
}

unsafe extern "system" fn heard(data: *mut L2_NOTIFICATION_DATA, context: *mut c_void) {
    if data.is_null() || context.is_null() {
        return;
    }
    let d = unsafe { &*data };
    let over = d.NotificationCode == wlan_notification_acm_connection_complete.0 as u32;
    let failed = d.NotificationCode == wlan_notification_acm_connection_attempt_fail.0 as u32;
    // The text at its end may be short: only what comes before it has to be there.
    let needed = std::mem::offset_of!(WLAN_CONNECTION_NOTIFICATION_DATA, dwFlags);
    if d.NotificationSource != WLAN_NOTIFICATION_SOURCE_ACM
        || !(over || failed)
        || d.pData.is_null()
        || (d.dwDataSize as usize) < needed
    {
        return;
    }
    let about = d.pData as *const WLAN_CONNECTION_NOTIFICATION_DATA;
    let (reason, name) = unsafe {
        (
            (&raw const (*about).wlanReasonCode).read_unaligned(),
            (&raw const (*about).strProfileName).read_unaligned(),
        )
    };
    let send = unsafe { &*(context as *const Sender<Heard>) };
    let _ = send.send(Heard {
        over,
        reason,
        profile: kraken_core::win::from_wide(&name),
    });
}

/// Sleeps until Windows says how it went.
fn wait(hear: &Receiver<Heard>, profile: &str) -> Joined {
    let end = Instant::now() + PATIENCE;
    let mut why = Joined::No;
    while let Ok(h) = hear.recv_timeout(end.saturating_duration_since(Instant::now())) {
        if h.profile != profile {
            continue;
        }
        why = meaning(h.reason).unwrap_or(why);
        if h.over {
            if h.reason == WLAN_REASON_CODE_SUCCESS {
                return Joined::Yes;
            }
            break;
        }
    }
    why
}

/// The reasons of Windows that say something to the person.
fn meaning(reason: u32) -> Option<Joined> {
    if matches!(
        reason,
        WLAN_REASON_CODE_KEY_MISMATCH | WLAN_REASON_CODE_MSMSEC_PSK_MISMATCH_SUSPECTED
    ) {
        return Some(Joined::Wrong);
    }
    match ONEX_REASON_CODE(reason as i32) {
        ONEX_EAP_FAILURE_RECEIVED | ONEX_PROFILE_EXPIRED_EXPLICIT_CREDENTIALS => {
            Some(Joined::Wrong)
        }
        // It wanted to ask the person about the certificate.
        ONEX_UI_DISABLED | ONEX_UI_FAILURE | ONEX_UI_CANCELLED | ONEX_UI_NOT_PERMITTED => {
            Some(Joined::Unknown)
        }
        _ => None,
    }
}

fn write(wlan: HANDLE, adapter: &GUID, page: &Page) -> bool {
    let mut why = 0;
    let text = PCWSTR(page.0.as_ptr());
    let got =
        unsafe { WlanSetProfile(wlan, adapter, 0, text, PCWSTR::null(), true, None, &mut why) };
    if got != 0 {
        info!("central: o Windows recusou o perfil do Wi-Fi (erro {got}, motivo {why:#x})");
    }
    got == 0
}

/// The profile as Windows keeps it: the password comes locked, and only this PC can use it.
fn read(wlan: HANDLE, adapter: &GUID, name: &str) -> Option<Page> {
    let mut text = PWSTR::null();
    unsafe {
        let name = WideStr::new(name);
        if WlanGetProfile(wlan, adapter, name.pcwstr(), None, &mut text, None, None) != 0
            || text.is_null()
        {
            return None;
        }
        let page = Page(text.as_wide().iter().copied().chain(Some(0)).collect());
        WlanFreeMemory(text.0 as *const _);
        Some(page)
    }
}

fn forget(wlan: HANDLE, adapter: &GUID, name: &str) {
    unsafe { WlanDeleteProfile(wlan, adapter, WideStr::new(name).pcwstr(), None) };
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::NetworkManagement::WiFi::{
        DOT11_AUTH_CIPHER_PAIR, WLAN_AUTH_CIPHER_PAIR_LIST, WlanQueryInterface,
        wlan_intf_opcode_supported_infrastructure_auth_cipher_pairs,
    };

    fn secret(text: &str) -> Secret {
        let mut s = Secret::new();
        s.extend(text.chars());
        s
    }

    fn page(lock: Lock, key: Option<&Secret>) -> Option<String> {
        let p = profile("Casa & <Cia>", "Café".as_bytes(), lock, key)?;
        Some(String::from_utf16_lossy(&p.0))
    }

    #[test]
    fn a_password_has_8_to_63_letters_or_is_the_key_itself() {
        assert!(!secret("1234567").fits());
        assert!(secret("12345678").fits());
        assert!(secret(&"a".repeat(63)).fits());
        assert!(secret(&"a".repeat(64)).fits());
        assert!(!secret(&"z".repeat(64)).fits());
        // What does not belong in one does not get in, and neither does a letter too many.
        assert_eq!(secret("ab\u{8}ç\ncd").text(), "abcd");
        assert_eq!(secret(&"a".repeat(80)).text().len(), LONGEST);
    }

    #[test]
    fn a_password_never_shows_in_a_log() {
        let s = secret("inventada-123");
        assert!(!format!("{s:?}").contains("inventada"));
    }

    #[test]
    fn the_profile_keeps_strange_letters_whole() {
        let x = page(Lock::Wpa2, Some(&secret(r#"a&b<c>"d'e"#))).unwrap();
        assert!(x.contains("<name>Casa &amp; &lt;Cia&gt;</name>"));
        assert!(x.contains("<hex>436166C3A9</hex>"));
        assert!(x.contains("<keyMaterial>a&amp;b&lt;c&gt;&quot;d&apos;e</keyMaterial>"));
        assert!(x.contains("<authentication>WPA2PSK</authentication>"));
        assert!(!x.contains("transitionMode"));
    }

    #[test]
    fn no_password_no_profile_and_an_open_network_has_none() {
        assert!(page(Lock::Wpa3, None).is_none());
        assert!(page(Lock::Wpa3, Some(&secret("curta"))).is_none());
        assert!(page(Lock::Other, Some(&secret("12345678"))).is_none());
        assert!(!page(Lock::Open, None).unwrap().contains("sharedKey"));
    }

    #[test]
    fn the_network_of_a_company_keeps_the_login_apart_and_checks_the_certificate() {
        let x = page(Lock::Company(false), None).unwrap();
        assert!(x.contains("<useOneX>true</useOneX>") && !x.contains("sharedKey"));
        assert!(!x.contains("PerformServerValidation"));
        let mut user = Secret::login();
        user.extend(r"EMPRESA\joão&cia".chars());
        let mut key = Secret::login();
        key.extend("çé<1>".chars());
        assert!(key.fits());
        let x = String::from_utf16_lossy(&login(&user, &key).0);
        assert!(x.contains("Username>joão&amp;cia</"));
        assert!(x.contains("Password>çé&lt;1&gt;</"));
        assert!(x.contains("LogonDomain>EMPRESA</"));
    }

    #[test]
    fn the_reasons_of_windows_say_what_to_look_at() {
        let of = |r: ONEX_REASON_CODE| meaning(r.0 as u32);
        assert_eq!(of(ONEX_EAP_FAILURE_RECEIVED), Some(Joined::Wrong));
        assert_eq!(of(ONEX_UI_DISABLED), Some(Joined::Unknown));
        assert_eq!(meaning(WLAN_REASON_CODE_KEY_MISMATCH), Some(Joined::Wrong));
        assert_eq!(meaning(WLAN_REASON_CODE_SUCCESS), None);
    }

    /// The kinds of network that the adapter knows.
    fn pairs(wlan: HANDLE, adapter: &GUID) -> Vec<DOT11_AUTH_ALGORITHM> {
        let (mut size, mut data) = (0, std::ptr::null_mut());
        let what = wlan_intf_opcode_supported_infrastructure_auth_cipher_pairs;
        unsafe {
            let got = WlanQueryInterface(wlan, adapter, what, None, &mut size, &mut data, None);
            assert_eq!(got, 0);
            let list = data as *const WLAN_AUTH_CIPHER_PAIR_LIST;
            let first = (&raw const (*list).pAuthCipherPairList).cast::<DOT11_AUTH_CIPHER_PAIR>();
            let all = std::slice::from_raw_parts(first, (*list).dwNumberOfItems as usize)
                .iter()
                .map(|p| p.AuthAlgoId)
                .collect();
            WlanFreeMemory(data);
            all
        }
    }

    /// Hands Windows a profile of a network that does not exist, for each kind, and takes it
    /// away: it says whether the text is one that it accepts.
    #[test]
    #[ignore = "guarda e apaga perfis de Wi-Fi inventados"]
    fn windows_accepts_every_kind_of_profile() {
        let w = crate::net::Wlan::open().expect("sem Wi-Fi");
        let adapter = w.adapter().expect("sem adaptador de Wi-Fi");
        let key = secret("inventada-123");
        let digits = secret(&"0a".repeat(32));
        for (lock, key) in [
            (Lock::Open, None),
            (Lock::Owe, None),
            (Lock::Wpa2, Some(&key)),
            (Lock::Wpa2, Some(&digits)),
            (Lock::Wpa3, Some(&key)),
            (Lock::Company(false), None),
            (Lock::Company(true), None),
        ] {
            let name = "kraken teste & <inventado>";
            assert!(read(w.0, &adapter, name).is_none(), "já existia");
            let page = profile(name, name.as_bytes(), lock, key).unwrap();
            let took = write(w.0, &adapter, &page);
            if took && lock.company() {
                let mut user = Secret::login();
                user.extend(r"INVENTADA\joão".chars());
                let ok = sign(w.0, &adapter, name, &login(&user, &secret("inventada-123")));
                println!("{lock:?}: usuário e senha aceitos {ok}");
                if !ok {
                    forget(w.0, &adapter, name);
                }
                assert!(ok);
            }
            let kept = read(w.0, &adapter, name);
            // What Windows gives back can be handed to it again.
            let again = kept.as_ref().is_some_and(|k| write(w.0, &adapter, k));
            forget(w.0, &adapter, name);
            // An adapter that does not know this kind has it refused, whatever the text says.
            let kind = match lock {
                Lock::Owe => Some(DOT11_AUTH_ALGO_OWE),
                Lock::Company(true) => Some(DOT11_AUTH_ALGO_WPA3_ENT),
                _ => None,
            };
            let knows = kind.is_none_or(|k| pairs(w.0, &adapter).contains(&k));
            println!("{lock:?}: a placa conhece {knows}, aceito {took}");
            assert_eq!(took, knows, "{lock:?}");
            assert_eq!(again, knows, "{lock:?}");
            assert!(read(w.0, &adapter, name).is_none(), "ficou para trás");
        }
    }

    /// A network that is not there: Windows has to say no, and nothing may stay behind.
    #[test]
    #[ignore = "tenta conectar numa rede inventada: derruba o Wi-Fi por um instante"]
    fn a_network_that_is_not_there_is_refused_and_leaves_nothing() {
        let w = crate::net::Wlan::open().expect("sem Wi-Fi");
        let adapter = w.adapter().expect("sem adaptador de Wi-Fi");
        let name = "kraken rede inventada";
        let net = Net {
            ssid: name.into(),
            raw: name.as_bytes().to_vec(),
            signal: 0,
            lock: Lock::Wpa2,
            connected: false,
            profile: None,
        };
        let how = new(w.0, &adapter, &net, Some(&secret("inventada-123")));
        assert_ne!(how, Joined::Yes);
        assert!(read(w.0, &adapter, name).is_none());
    }
}
