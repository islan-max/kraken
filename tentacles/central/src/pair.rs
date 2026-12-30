//! Bluetooth devices that are near and that this PC does not know yet. Windows looks for them
//! only while the page is open (it takes the radio) and tells of each one it finds; a tap pairs.
//! Most just pair; the others show a number, which the person compares or writes on the device.

use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Mutex, Once};
use std::time::Duration;

use windows::Devices::Bluetooth::{BluetoothDevice, BluetoothLEDevice};
use windows::Devices::Enumeration::{
    DeviceInformation, DeviceInformationUpdate, DevicePairingKinds,
    DevicePairingRequestedEventArgs, DevicePairingResultStatus, DeviceWatcher,
};
use windows::Foundation::TypedEventHandler;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::Com::CoIncrementMTAUsage;
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;
use windows::core::{HSTRING, Ref};

use crate::{WM_PAIR, net};

/// How long the person has to compare the number: the device gives up at about the same time.
const ANSWER: Duration = Duration::from_secs(30);
/// What the old devices without keys or a screen use, when they ask for one.
const OLD_PIN: &str = "0000";

#[derive(Clone, PartialEq, Debug)]
pub struct Near {
    pub id: String,
    pub name: String,
}

impl Near {
    /// Found by the newer kind of Bluetooth. Many headphones answer by both, with one name.
    fn newer(&self) -> bool {
        self.id.starts_with("BluetoothLE#")
    }
}

/// The devices worth showing, with their place in the list: the second answer of one that is
/// already there, or already paired, stays out. Two of the same kind with one name are really
/// two, like a pair of controllers.
pub fn fresh<'a>(near: &'a [Near], paired: &[net::Bt]) -> Vec<(usize, &'a Near)> {
    let twice = |n: &Near| {
        paired.iter().any(|b| b.name == n.name)
            || near.iter().any(|o| !o.newer() && o.name == n.name)
    };
    let all = near.iter().enumerate();
    all.filter(|(_, n)| !(n.newer() && twice(n))).collect()
}

#[derive(Clone, PartialEq, Debug)]
pub enum Step {
    Trying,
    /// The device shows a number too: is it the same?
    Same(String),
    /// The person writes this number on the device.
    Write(String),
    Done,
    Failed(&'static str),
}

#[derive(Clone, PartialEq, Debug)]
pub struct Pairing {
    pub name: String,
    pub step: Step,
}

/// What the page shows.
#[derive(Clone, Default, PartialEq, Debug)]
pub struct Seen {
    pub near: Vec<Near>,
    pub looking: bool,
    pub pairing: Option<Pairing>,
}

struct Shared {
    /// Each search and each pairing is a new turn: what comes late from an old one is not used.
    turn: u32,
    found: Vec<DeviceInformation>,
    looking: bool,
    pairing: Option<Pairing>,
    /// Ends the search (true). The watchers use the same way to say that they are done (false).
    stop: Option<Sender<bool>>,
    /// Takes the answer of the person; dropped, it is a no.
    answer: Option<Sender<bool>>,
}

static SHARED: Mutex<Shared> = Mutex::new(Shared {
    turn: 0,
    found: Vec::new(),
    looking: false,
    pairing: None,
    stop: None,
    answer: None,
});

fn shared() -> std::sync::MutexGuard<'static, Shared> {
    SHARED.lock().unwrap_or_else(|e| e.into_inner())
}

/// A device that does not say its name is of no use in a list: nobody could tell which it is.
pub(crate) fn named(name: &str) -> bool {
    let mac = |s: &str| s.len() == 17 && s.bytes().filter(|b| *b == b':').count() == 5;
    let last = name.rsplit(' ').next().unwrap_or_default();
    !name.trim().is_empty() && !mac(last)
}

pub fn seen() -> Seen {
    let s = shared();
    let mut near: Vec<Near> = Vec::new();
    for d in &s.found {
        let (Ok(id), Ok(name)) = (d.Id(), d.Name()) else {
            continue;
        };
        let name = name.to_string_lossy();
        if named(&name) {
            near.push(Near {
                id: id.to_string_lossy(),
                name,
            });
        }
    }
    Seen {
        near,
        looking: s.looking,
        pairing: s.pairing.clone(),
    }
}

/// The window that shows the page, and the message that says that there is something new.
#[derive(Clone, Copy)]
pub(crate) struct Tell(isize, u32);

impl Tell {
    pub fn new(window: HWND, msg: u32) -> Self {
        Tell(window.0 as isize, msg)
    }

    fn window(self) -> HWND {
        HWND(self.0 as *mut _)
    }

    pub fn page(self) {
        unsafe {
            let _ = PostMessageW(Some(self.window()), self.1, WPARAM(0), LPARAM(0));
        }
    }
}

/// Runs in a thread of its own, with what the calls of Windows need. What a search finds is read
/// after its thread is gone, and Windows still calls back for a moment: were COM let go with the
/// thread, the program would fall (seen on 2026-12-27), so from the first search on it stays.
pub(crate) fn apart(name: &str, f: impl FnOnce() + Send + 'static) {
    static STAY: Once = Once::new();
    STAY.call_once(|| unsafe {
        let _ = CoIncrementMTAUsage();
    });
    let _ = std::thread::Builder::new().name(name.into()).spawn(f);
}

/// Ends the search, and says no to a device that waits for an answer.
pub fn stop() {
    let mut s = shared();
    s.turn += 1;
    s.found.clear();
    s.looking = false;
    s.pairing = None;
    s.answer = None;
    if let Some(end) = s.stop.take() {
        let _ = end.send(true);
    }
}

/// Looks for what is near, from zero.
pub fn look(notify: HWND) {
    stop();
    let tell = Tell::new(notify, WM_PAIR);
    let (end, ended) = channel();
    let turn = {
        let mut s = shared();
        s.looking = true;
        s.stop = Some(end.clone());
        s.turn
    };
    apart("central-bluetooth", move || {
        let which: Vec<HSTRING> = [
            BluetoothDevice::GetDeviceSelectorFromPairingState(false),
            BluetoothLEDevice::GetDeviceSelectorFromPairingState(false),
        ]
        .into_iter()
        .flatten()
        .collect();
        search(&which, &end, &ended, move |f| {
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

/// What Windows found, or what became of it, in the list of a search.
pub(crate) type Change<'a> = &'a dyn Fn(&mut Vec<DeviceInformation>);

/// Looks for devices until Windows has gone through everything, or until `ended` hears a true.
/// `change` gets each thing that is new and applies it, if its search is still the one wanted.
pub(crate) fn search(
    which: &[HSTRING],
    end: &Sender<bool>,
    ended: &Receiver<bool>,
    change: impl Fn(Change) + Clone + Send + Sync + 'static,
) {
    let started: Vec<DeviceWatcher> = which
        .iter()
        .filter_map(|w| watch(w, end.clone(), change.clone()).ok())
        .collect();
    // Each says when it has gone through everything; from then on it only costs radio.
    let mut left = started.len();
    while left > 0 && ended.recv() == Ok(false) {
        left -= 1;
    }
    for w in &started {
        let _ = w.Stop();
    }
}

fn watch(
    which: &HSTRING,
    done: Sender<bool>,
    change: impl Fn(Change) + Clone + Send + Sync + 'static,
) -> windows::core::Result<DeviceWatcher> {
    let w = DeviceInformation::CreateWatcherAqsFilter(which)?;
    let tell = change.clone();
    w.Added(&TypedEventHandler::new(
        move |_, d: Ref<DeviceInformation>| {
            let d = d.ok()?;
            tell(&|all| all.push(d.clone()));
            Ok(())
        },
    ))?;
    // The name often comes after the device.
    let tell = change.clone();
    w.Updated(&TypedEventHandler::new(
        move |_, u: Ref<DeviceInformationUpdate>| {
            let u = u.ok()?;
            let id = u.Id()?;
            tell(&|all| {
                if let Some(d) = all.iter().find(|d| d.Id().is_ok_and(|i| i == id)) {
                    let _ = d.Update(u);
                }
            });
            Ok(())
        },
    ))?;
    w.Removed(&TypedEventHandler::new(
        move |_, u: Ref<DeviceInformationUpdate>| {
            let id = u.ok()?.Id()?;
            change(&|all| all.retain(|d| d.Id().is_ok_and(|i| i != id)));
            Ok(())
        },
    ))?;
    w.EnumerationCompleted(&TypedEventHandler::new(move |_, _| {
        let _ = done.send(false);
        Ok(())
    }))?;
    w.Start()?;
    Ok(w)
}

/// Says how the pairing goes, if it is still the one on the page.
fn say(turn: u32, tell: Tell, step: Step) {
    let mut s = shared();
    if s.turn == turn
        && let Some(p) = s.pairing.as_mut()
    {
        p.step = step;
        drop(s);
        tell.page();
    }
}

/// Pairs with a device of the list.
pub fn pair(notify: HWND, near: &Near) {
    let tell = Tell::new(notify, WM_PAIR);
    let (turn, device) = {
        let mut s = shared();
        let busy = |p: &Pairing| !matches!(p.step, Step::Done | Step::Failed(_));
        if s.pairing.as_ref().is_some_and(busy) {
            return;
        }
        let same = |d: &&DeviceInformation| d.Id().is_ok_and(|i| i.to_string_lossy() == near.id);
        let Some(device) = s.found.iter().find(same).cloned() else {
            return;
        };
        s.pairing = Some(Pairing {
            name: near.name.clone(),
            step: Step::Trying,
        });
        (s.turn, device)
    };
    let id = near.id.clone();
    apart("central-parear", move || {
        let how = ask(&device, turn, tell);
        let took = matches!(
            how,
            Ok(DevicePairingResultStatus::Paired | DevicePairingResultStatus::AlreadyPaired)
        );
        if took {
            let mut s = shared();
            if s.turn == turn {
                s.found
                    .retain(|d| d.Id().is_ok_and(|i| i.to_string_lossy() != id));
            }
        }
        say(turn, tell, how.map_or(Step::Failed(WHY), result));
        if took {
            // Windows still sets it up and connects it: the list says so when it is over.
            net::refresh_paired(tell.window());
            std::thread::sleep(Duration::from_secs(4));
            net::refresh_paired(tell.window());
        }
    });
}

const WHY: &str = "Não pareou: deixe o aparelho perto e em modo de parear";

fn result(r: DevicePairingResultStatus) -> Step {
    use DevicePairingResultStatus as R;
    match r {
        R::Paired | R::AlreadyPaired => Step::Done,
        R::RejectedByHandler | R::PairingCanceled => Step::Failed("Cancelado"),
        R::AuthenticationFailure | R::InvalidCeremonyData => {
            Step::Failed("O aparelho não aceitou o número")
        }
        R::AuthenticationTimeout => Step::Failed("O aparelho cansou de esperar"),
        R::AccessDenied => Step::Failed("O Windows não deixou parear"),
        _ => Step::Failed(WHY),
    }
}

fn ask(
    device: &DeviceInformation,
    turn: u32,
    tell: Tell,
) -> windows::core::Result<DevicePairingResultStatus> {
    type Kinds = DevicePairingKinds;
    let custom = device.Pairing()?.Custom()?;
    let token = custom.PairingRequested(&TypedEventHandler::new(
        move |_, a: Ref<DevicePairingRequestedEventArgs>| {
            let a = a.ok()?;
            match a.PairingKind()? {
                // The tap on the name was the yes.
                Kinds::ConfirmOnly => a.Accept()?,
                Kinds::DisplayPin => {
                    say(turn, tell, Step::Write(a.Pin()?.to_string_lossy()));
                    a.Accept()?;
                }
                Kinds::ConfirmPinMatch => {
                    let (yes, answer) = channel();
                    {
                        let mut s = shared();
                        if s.turn != turn {
                            return Ok(());
                        }
                        s.answer = Some(yes);
                    }
                    say(turn, tell, Step::Same(a.Pin()?.to_string_lossy()));
                    if answer.recv_timeout(ANSWER) == Ok(true) {
                        say(turn, tell, Step::Trying);
                        a.Accept()?;
                    }
                }
                Kinds::ProvidePin => a.AcceptWithPin(&HSTRING::from(OLD_PIN))?,
                _ => {}
            }
            Ok(())
        },
    ))?;
    let kinds = Kinds::ConfirmOnly | Kinds::DisplayPin | Kinds::ConfirmPinMatch | Kinds::ProvidePin;
    let how = custom
        .PairAsync(kinds)
        .and_then(|a| a.join())
        .and_then(|r| r.Status());
    let _ = custom.RemovePairingRequested(token);
    how
}

/// The number is the same (true) or not.
pub fn answer(same: bool) {
    if let Some(a) = shared().answer.take() {
        let _ = a.send(same);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_device_without_a_name_stays_out() {
        assert!(named("Caixa JBL"));
        assert!(named("Mouse 2.4"));
        for n in ["", "  ", "Bluetooth 4c:5b:b3:00:11:22", "4c:5b:b3:00:11:22"] {
            assert!(!named(n), "{n}");
        }
    }

    #[test]
    fn a_device_shows_once_but_two_controllers_are_two() {
        let mk = |id: &str, name: &str| Near {
            id: id.into(),
            name: name.into(),
        };
        let near = [
            mk("BluetoothLE#1", "Fone"),
            mk("BluetoothLE#2", "Caixa"),
            mk("Bluetooth#3", "Caixa"),
            mk("Bluetooth#4", "Controle"),
            mk("Bluetooth#5", "Controle"),
            mk("BluetoothLE#6", "Mouse"),
        ];
        let paired = ["Fone", "Controle"].map(|n| net::Bt {
            address: 0,
            name: n.into(),
            connected: false,
            audio: false,
        });
        let shown: Vec<usize> = fresh(&near, &paired).iter().map(|(i, _)| *i).collect();
        assert_eq!(shown, [2, 3, 4, 5]);
    }

    #[test]
    fn what_windows_says_becomes_words() {
        use DevicePairingResultStatus as R;
        assert_eq!(result(R::Paired), Step::Done);
        assert_eq!(result(R::RejectedByHandler), Step::Failed("Cancelado"));
        assert_eq!(result(R::Failed), Step::Failed(WHY));
    }

    /// `cargo test -p kraken-central -- --ignored --nocapture near`: how many answer, and how
    /// long the search takes. Pairs with nothing and says no names.
    #[test]
    #[ignore = "usa o Bluetooth deste PC"]
    fn near_devices_are_found_and_the_search_ends() {
        let at = std::time::Instant::now();
        look(HWND::default());
        let mut last = (0, 0);
        while shared().looking && at.elapsed() < Duration::from_secs(60) {
            std::thread::sleep(Duration::from_millis(200));
            let now = (seen().near.len(), shared().found.len());
            if now != last {
                println!("{:?}: {} com nome de {}", at.elapsed(), now.0, now.1);
                last = now;
            }
        }
        println!("acabou em {:?}", at.elapsed());
        assert!(!shared().looking);
    }

    /// `cargo test -p kraken-central -- --ignored leaving`: the page is closed and opened again
    /// with the search half way, and the list is still read after the thread is gone.
    #[test]
    #[ignore = "usa o Bluetooth deste PC"]
    fn leaving_in_the_middle_of_a_search_is_safe() {
        for i in 0..6 {
            look(HWND::default());
            std::thread::sleep(Duration::from_millis(1500));
            let end = shared().stop.take();
            let _ = end.map(|e| e.send(true));
            std::thread::sleep(Duration::from_millis(700));
            assert!(!shared().looking, "volta {i}");
            for _ in 0..50 {
                let _ = seen();
            }
            stop();
        }
    }
}
