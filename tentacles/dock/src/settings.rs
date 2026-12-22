//! The user's choices as the dock uses them now.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use kraken_core::config::{Config, Motion};
use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};

thread_local! {
    static NOW: RefCell<Rc<Config>> = RefCell::new(Rc::new(Config::default()));
    static SAVING: Cell<bool> = const { Cell::new(false) };
}

pub fn reload() {
    let now = Rc::new(Config::load());
    crate::keys::set(&now.keys);
    NOW.with(|n| *n.borrow_mut() = now);
    check_power();
}

pub fn get() -> Rc<Config> {
    NOW.with(|n| n.borrow().clone())
}

/// Looks at the battery again; true if the dock now has to spend more or less.
pub fn check_power() -> bool {
    let mut s = SYSTEM_POWER_STATUS::default();
    let unplugged = unsafe { GetSystemPowerStatus(&mut s) }.is_ok() && s.ACLineStatus == 0;
    let saving = unplugged && get().power.save_on_battery;
    SAVING.replace(saving) != saving
}

pub fn blur() -> bool {
    get().power.blur && !SAVING.get()
}

pub fn motion() -> Motion {
    match get().look.motion {
        Motion::Soft if SAVING.get() => Motion::Fast,
        m => m,
    }
}

/// How much faster than normal things move.
pub fn speed() -> f32 {
    match motion() {
        Motion::Soft => 1.0,
        Motion::Fast => 1.8,
        Motion::Off => 1000.0,
    }
}

/// Height of the hop, 0 when nothing hops.
pub fn hop() -> f32 {
    if motion() == Motion::Off || SAVING.get() {
        0.0
    } else {
        get().dock.hop
    }
}
