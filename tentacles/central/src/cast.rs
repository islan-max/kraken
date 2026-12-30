//! TVs without a cable (Miracast): the ones that are near, joining one and letting it go. Windows
//! does the transmission; what is ours is the list, which it otherwise shows in a window of its
//! own. It looks for them only while the page is open, because that takes the Wi-Fi radio.

use std::sync::Mutex;
use std::sync::mpsc::{Sender, channel};
use std::time::{Duration, Instant};

use kraken_core::info;
use kraken_core::win::from_wide;
use windows::Devices::Enumeration::{
    DeviceInformation, DeviceInformationKind, DevicePairingKinds, DevicePairingRequestedEventArgs,
    DevicePairingResultStatus,
};
use windows::Foundation::TypedEventHandler;
use windows::UI::ViewManagement::ProjectionManager;
use windows::Win32::Devices::Display::{
    DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_BASE_TYPE, DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME,
    DISPLAYCONFIG_DEVICE_INFO_HEADER, DISPLAYCONFIG_DEVICE_INFO_TYPE, DISPLAYCONFIG_MODE_INFO,
    DISPLAYCONFIG_OUTPUT_TECHNOLOGY_MIRACAST, DISPLAYCONFIG_PATH_INFO,
    DISPLAYCONFIG_TARGET_BASE_TYPE, DISPLAYCONFIG_TARGET_DEVICE_NAME, DisplayConfigGetDeviceInfo,
    GetDisplayConfigBufferSizes, QDC_ONLY_ACTIVE_PATHS, QueryDisplayConfig, SDC_ALLOW_CHANGES,
    SDC_APPLY, SDC_TOPOLOGY_INTERNAL, SDC_USE_SUPPLIED_DISPLAY_CONFIG, SetDisplayConfig,
};
use windows::Win32::Foundation::HWND;
use windows::core::{HSTRING, Ref};

use crate::WM_CAST;
use crate::pair::{self, Tell};

/// How long the person has to write the number that the TV shows.
const ANSWER: Duration = Duration::from_secs(60);
/// The picture takes a while to come out on the TV after it says yes.
const PICTURE: Duration = Duration::from_secs(25);

#[derive(Clone, PartialEq, Debug)]
pub struct Tv {
    pub id: String,
    pub name: String,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Step {
    Joining,
    /// The TV shows a number, to be written here.
    Code,
    Leaving,
    Failed(&'static str),
}

/// What the page shows.
#[derive(Clone, Default, PartialEq, Debug)]
pub struct Seen {
    pub tvs: Vec<Tv>,
    pub looking: bool,
    /// The TV that is showing this PC now.
    pub on: Option<String>,
    /// The one of the last tap, and how it goes.
    pub trying: Option<(String, Step)>,
}

struct Shared {
    /// What comes late from an old search or an old try is not used.
    turn: u32,
    found: Vec<DeviceInformation>,
    looking: bool,
    on: Option<String>,
    trying: Option<(String, Step)>,
    stop: Option<Sender<bool>>,
    /// Takes the number of the TV; dropped, the person gave up.
    code: Option<Sender<String>>,
}

static SHARED: Mutex<Shared> = Mutex::new(Shared {
    turn: 0,
    found: Vec::new(),
    looking: false,
    on: None,
    trying: None,
    stop: None,
    code: None,
});

fn shared() -> std::sync::MutexGuard<'static, Shared> {
    SHARED.lock().unwrap_or_else(|e| e.into_inner())
}

pub fn seen() -> Seen {
    let s = shared();
    let mut tvs: Vec<Tv> = Vec::new();
    for d in &s.found {
        // The search of Windows also brings the monitors on a cable, as another kind of thing.
        if d.Kind() != Ok(DeviceInformationKind::AssociationEndpoint) {
            continue;
        }
        let (Ok(id), Ok(name)) = (d.Id(), d.Name()) else {
            continue;
        };
        let name = name.to_string_lossy();
        if pair::named(&name) && s.on.as_ref() != Some(&name) {
            tvs.push(Tv {
                id: id.to_string_lossy(),
                name,
            });
        }
    }
    Seen {
        tvs,
        looking: s.looking,
        on: s.on.clone(),
        trying: s.trying.clone(),
    }
}

/// Ends the search and forgets the list. A TV that is joining goes on, without the page.
pub fn stop() {
    let mut s = shared();
    s.turn += 1;
    s.found.clear();
    s.looking = false;
    s.trying = None;
    s.code = None;
    if let Some(end) = s.stop.take() {
        let _ = end.send(true);
    }
}

/// Looks for the TVs that are near, from zero.
pub fn look(notify: HWND) {
    stop();
    let tell = Tell::new(notify, WM_CAST);
    let (end, ended) = channel();
    let turn = {
        let mut s = shared();
        s.looking = true;
        s.stop = Some(end.clone());
        s.turn
    };
    pair::apart("central-tv", move || {
        let on = connected();
        let mut s = shared();
        if s.turn != turn {
            return;
        }
        // The search would take the radio from the picture that is going to the TV.
        let sending = on.is_some();
        s.looking = !sending;
        s.on = on;
        drop(s);
        tell.page();
        if sending {
            return;
        }
        let which: Vec<HSTRING> = ProjectionManager::GetDeviceSelector().into_iter().collect();
        pair::search(&which, &end, &ended, move |f| {
            let mut s = shared();
            if s.turn == turn {
                f(&mut s.found);
                drop(s);
                tell.page();
            }
        });
        let mut s = shared();
        if s.turn == turn {
            s.looking = false;
            s.stop = None;
            drop(s);
            tell.page();
        }
    });
}

/// Something of ours is half way with a TV.
fn busy(s: &Shared) -> bool {
    let step = s.trying.as_ref().map(|t| t.1);
    step.is_some_and(|s| !matches!(s, Step::Failed(_)))
}

fn say(turn: u32, tell: Tell, step: Option<Step>) {
    let mut s = shared();
    if s.turn != turn {
        return;
    }
    match step {
        Some(step) => {
            if let Some(t) = s.trying.as_mut() {
                t.1 = step;
            }
        }
        None => s.trying = None,
    }
    drop(s);
    tell.page();
}

const WHY: &str = "Não conectou: a TV está ligada e com o espelhamento aberto?";

/// Sends the picture of the PC to a TV of the list.
pub fn join(notify: HWND, tv: &Tv) {
    let tell = Tell::new(notify, WM_CAST);
    let (turn, device) = {
        let mut s = shared();
        if busy(&s) {
            return;
        }
        let same = |d: &&DeviceInformation| d.Id().is_ok_and(|i| i.to_string_lossy() == tv.id);
        let Some(device) = s.found.iter().find(same).cloned() else {
            return;
        };
        // The search and the transmission use the same radio.
        if let Some(end) = s.stop.take() {
            let _ = end.send(true);
        }
        s.trying = Some((tv.name.clone(), Step::Joining));
        (s.turn, device)
    };
    tell.page();
    pair::apart("central-tv", move || {
        let refused = pairing(&device, turn, tell).unwrap_or_default();
        if let Some(why) = refused {
            return say(turn, tell, Some(Step::Failed(why)));
        }
        // It is made for a window of a store app. We have none and give no number of one:
        // Windows joins the TV all the same, and may say at the end that there is no window.
        let how = ProjectionManager::StartProjectingWithDeviceInfoAsync(0, 0, &device)
            .and_then(|a| a.join());
        if let Err(e) = how {
            info!("central: a TV sem fio respondeu ({e})");
        }
        // Only while the page says "conectando": the picture comes after the answer.
        let end = Instant::now() + PICTURE;
        let mut on = connected();
        while on.is_none() && Instant::now() < end && shared().turn == turn {
            std::thread::sleep(Duration::from_millis(500));
            on = connected();
        }
        let took = on.is_some();
        shared().on = on;
        say(turn, tell, (!took).then_some(Step::Failed(WHY)));
    });
}

/// The first time with a TV: it may ask on its own screen, or show a number to be written here.
/// `Some` says why it did not work. A TV that is known, or that Windows pairs by itself, passes.
fn pairing(
    device: &DeviceInformation,
    turn: u32,
    tell: Tell,
) -> windows::core::Result<Option<&'static str>> {
    type Kinds = DevicePairingKinds;
    let p = device.Pairing()?;
    if p.IsPaired()? || !p.CanPair()? {
        return Ok(None);
    }
    let custom = p.Custom()?;
    let token = custom.PairingRequested(&TypedEventHandler::new(
        move |_, a: Ref<DevicePairingRequestedEventArgs>| {
            let a = a.ok()?;
            match a.PairingKind()? {
                // The tap on the name was the yes.
                Kinds::ConfirmOnly => a.Accept()?,
                Kinds::ProvidePin => {
                    let (give, code) = channel();
                    {
                        let mut s = shared();
                        if s.turn != turn {
                            return Ok(());
                        }
                        s.code = Some(give);
                    }
                    say(turn, tell, Some(Step::Code));
                    if let Ok(code) = code.recv_timeout(ANSWER) {
                        say(turn, tell, Some(Step::Joining));
                        a.AcceptWithPin(&HSTRING::from(code))?;
                    }
                }
                _ => {}
            }
            Ok(())
        },
    ))?;
    let how = custom
        .PairAsync(Kinds::ConfirmOnly | Kinds::ProvidePin)
        .and_then(|a| a.join())
        .and_then(|r| r.Status());
    let _ = custom.RemovePairingRequested(token);
    use DevicePairingResultStatus as R;
    let how = how?;
    info!("central: pareamento com a TV sem fio: {}", how.0);
    Ok(match how {
        R::RejectedByHandler | R::PairingCanceled => Some("Cancelado"),
        R::AuthenticationFailure | R::InvalidCeremonyData => Some("A TV não aceitou o número"),
        R::AuthenticationTimeout => Some("A TV cansou de esperar"),
        // The rest is for the transmission itself to say.
        _ => None,
    })
}

/// The number that the TV shows.
pub fn code(text: &str) {
    if let Some(c) = shared().code.take() {
        let _ = c.send(text.into());
    }
}

/// Lets the TV go.
pub fn leave(notify: HWND) {
    let tell = Tell::new(notify, WM_CAST);
    let turn = {
        let mut s = shared();
        let Some(on) = s.on.clone().filter(|_| !busy(&s)) else {
            return;
        };
        s.trying = Some((on, Step::Leaving));
        s.turn
    };
    tell.page();
    pair::apart("central-tv", move || {
        let stopped = ProjectionManager::StopProjectingAsync(0, 0).and_then(|a| a.join());
        if stopped.is_err() || connected().is_some() {
            drop_picture();
        }
        let end = Instant::now() + Duration::from_secs(5);
        let mut on = connected();
        while on.is_some() && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(300));
            on = connected();
        }
        let stays = on.is_some();
        shared().on = on;
        let why = "O Windows não soltou a TV: desligue o espelhamento nela";
        say(turn, tell, stays.then_some(Step::Failed(why)));
    });
}

// ---------------------------------------------------------------- the screens

type Paths = (Vec<DISPLAYCONFIG_PATH_INFO>, Vec<DISPLAYCONFIG_MODE_INFO>);

fn active() -> Option<Paths> {
    let (mut n, mut k) = (0, 0);
    unsafe {
        if GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut n, &mut k).0 != 0 {
            return None;
        }
        let mut paths = vec![DISPLAYCONFIG_PATH_INFO::default(); n as usize];
        let mut modes = vec![DISPLAYCONFIG_MODE_INFO::default(); k as usize];
        let got = QueryDisplayConfig(
            QDC_ONLY_ACTIVE_PATHS,
            &mut n,
            paths.as_mut_ptr(),
            &mut k,
            modes.as_mut_ptr(),
            None,
        );
        paths.truncate(n as usize);
        modes.truncate(k as usize);
        (got.0 == 0).then_some((paths, modes))
    }
}

fn header<T>(
    what: DISPLAYCONFIG_DEVICE_INFO_TYPE,
    p: &DISPLAYCONFIG_PATH_INFO,
) -> DISPLAYCONFIG_DEVICE_INFO_HEADER {
    DISPLAYCONFIG_DEVICE_INFO_HEADER {
        r#type: what,
        size: size_of::<T>() as u32,
        adapterId: p.targetInfo.adapterId,
        id: p.targetInfo.id,
    }
}

/// This screen is a TV without a cable.
fn wireless(p: &DISPLAYCONFIG_PATH_INFO) -> bool {
    let mut base = DISPLAYCONFIG_TARGET_BASE_TYPE {
        header: header::<DISPLAYCONFIG_TARGET_BASE_TYPE>(
            DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_BASE_TYPE,
            p,
        ),
        ..Default::default()
    };
    let told = unsafe { DisplayConfigGetDeviceInfo(&mut base.header) } == 0;
    p.targetInfo.outputTechnology == DISPLAYCONFIG_OUTPUT_TECHNOLOGY_MIRACAST
        || told && base.baseOutputTechnology == DISPLAYCONFIG_OUTPUT_TECHNOLOGY_MIRACAST
}

/// The name of the TV that shows this PC now.
pub fn connected() -> Option<String> {
    let (paths, _) = active()?;
    let p = paths.iter().find(|p| wireless(p))?;
    let mut name = DISPLAYCONFIG_TARGET_DEVICE_NAME {
        header: header::<DISPLAYCONFIG_TARGET_DEVICE_NAME>(
            DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME,
            p,
        ),
        ..Default::default()
    };
    unsafe { DisplayConfigGetDeviceInfo(&mut name.header) };
    let name = from_wide(&name.monitorFriendlyDeviceName);
    Some(if name.is_empty() { "TV".into() } else { name })
}

/// Takes the TV out of the screens of the PC and leaves the others as they are; without a
/// picture to send, Windows ends the transmission.
fn drop_picture() {
    let Some((paths, modes)) = active() else {
        return;
    };
    let others: Vec<_> = paths.iter().filter(|p| !wireless(p)).copied().collect();
    let how = unsafe {
        if others.is_empty() {
            // Only the TV was on: the screen of the PC comes back.
            SetDisplayConfig(None, None, SDC_APPLY | SDC_TOPOLOGY_INTERNAL)
        } else {
            let flags = SDC_APPLY | SDC_USE_SUPPLIED_DISPLAY_CONFIG | SDC_ALLOW_CHANGES;
            SetDisplayConfig(Some(&others), Some(&modes), flags)
        }
    };
    if how != 0 {
        info!("central: não consegui tirar a TV das telas (erro {how})");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `cargo test -p kraken-central -- --ignored --nocapture tvs`: how many TVs are near and
    /// how long the search takes. Joins none and says no names.
    #[test]
    #[ignore = "usa o Wi-Fi deste PC"]
    fn near_tvs_are_found_and_the_search_ends() {
        let at = Instant::now();
        println!("transmitindo agora: {}", connected().is_some());
        look(HWND::default());
        let mut last = (0, 0);
        while shared().looking && at.elapsed() < Duration::from_secs(50) {
            std::thread::sleep(Duration::from_millis(200));
            let now = (seen().tvs.len(), shared().found.len());
            if now != last {
                println!("{:?}: {} TVs, {} achados", at.elapsed(), now.0, now.1);
                last = now;
            }
        }
        println!("acabou em {:?}", at.elapsed());
        assert!(!shared().looking);
        for d in &shared().found {
            let p = d.Pairing().unwrap();
            println!(
                "tipo {:?}, pareado {:?}, dá para parear {:?}",
                d.Kind(),
                p.IsPaired(),
                p.CanPair()
            );
        }
        stop();
        assert_eq!(seen().tvs, []);
    }

    /// The page is closed and opened again with the search half way: the old one says no more,
    /// and nothing of it is left.
    #[test]
    #[ignore = "usa o Wi-Fi deste PC"]
    fn leaving_the_tvs_in_the_middle_is_safe() {
        for i in 0..6 {
            look(HWND::default());
            std::thread::sleep(Duration::from_millis(1200));
            assert!(seen().looking, "volta {i}");
            stop();
            assert_eq!(seen(), Seen::default(), "volta {i}");
            std::thread::sleep(Duration::from_millis(300));
            assert_eq!(seen(), Seen::default(), "volta {i}");
        }
    }
}
