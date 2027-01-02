//! Who stays quiet, and until when: one app, or every notification ("não perturbe").
//!
//! The Central writes it, and the island asks before it shows each notification. Nothing watches
//! the time: an end that has passed simply does not count any more. It is kept in
//! `silenciados.txt`, so that opening kraken again does not bring the noise back.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::{Mutex, MutexGuard};
use std::time::{SystemTime, UNIX_EPOCH};

use windows::Win32::System::SystemInformation::GetLocalTime;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Until {
    /// Seconds since 1970.
    Time(u64),
    /// Until the person says otherwise.
    Always,
}

/// What can be chosen.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Span {
    Hour,
    /// Up to midnight.
    Today,
    /// Up to the next 8 in the morning.
    Morning,
    Always,
}

const DAY: u64 = 24 * 60 * 60;
const MORNING: u64 = 8 * 60 * 60;

/// Now, and how many seconds of the day are gone on the clock of the person.
#[derive(Clone, Copy)]
struct Now {
    unix: u64,
    day: u64,
}

impl Now {
    fn get() -> Self {
        let unix = SystemTime::now().duration_since(UNIX_EPOCH);
        let t = unsafe { GetLocalTime() };
        Now {
            unix: unix.map_or(0, |d| d.as_secs()),
            day: t.wHour as u64 * 3600 + t.wMinute as u64 * 60 + t.wSecond as u64,
        }
    }
}

impl Until {
    pub fn after(span: Span) -> Self {
        Self::from(span, Now::get())
    }

    fn from(span: Span, now: Now) -> Self {
        let wait = match span {
            Span::Hour => 60 * 60,
            Span::Today => DAY - now.day,
            Span::Morning if now.day < MORNING => MORNING - now.day,
            Span::Morning => DAY + MORNING - now.day,
            Span::Always => return Until::Always,
        };
        Until::Time(now.unix + wait)
    }

    fn over(self, now: u64) -> bool {
        matches!(self, Until::Time(t) if t <= now)
    }

    /// "até 15:40", "hoje", "até amanhã às 08:00" or "sempre".
    pub fn words(self) -> String {
        self.said(Now::get())
    }

    fn said(self, now: Now) -> String {
        match self.end(now) {
            None => "sempre".into(),
            Some((1, 0, 0)) => "hoje".into(),
            Some((day, h, m)) if day == 0 || self.near(now) => format!("até {h:02}:{m:02}"),
            Some((_, h, m)) => format!("até amanhã às {h:02}:{m:02}"),
        }
    }

    /// Just past midnight is still the same night: the time alone says it.
    fn near(self, now: Now) -> bool {
        matches!(self, Until::Time(t) if t.saturating_sub(now.unix) < 6 * 60 * 60)
    }

    /// The hour and the minute when it ends.
    pub fn clock(self) -> Option<(u64, u64)> {
        self.end(Now::get()).map(|(_, h, m)| (h, m))
    }

    /// In how many days, and at what time.
    fn end(self, now: Now) -> Option<(u64, u64, u64)> {
        let Until::Time(t) = self else {
            return None;
        };
        // The two clocks are not read at the very same moment: half a minute of slack.
        let minutes = (now.day + t.saturating_sub(now.unix) + 30) / 60;
        Some((minutes / 1440, minutes / 60 % 24, minutes % 60))
    }
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct App {
    /// The name that Windows knows it by.
    pub id: String,
    pub name: String,
    pub until: Until,
}

#[derive(Clone, Default, PartialEq, Eq, Debug)]
pub struct Quiet {
    /// Every notification.
    pub all: Option<Until>,
    pub apps: Vec<App>,
}

/// In the file, the line that is for every app.
const ALL: &str = "*";

impl Quiet {
    pub fn app(&self, id: &str) -> Option<&App> {
        self.apps.iter().find(|a| a.id == id)
    }

    fn hushes(&self, id: &str) -> bool {
        self.all.is_some() || self.app(id).is_some()
    }

    fn set(&mut self, id: &str, name: &str, until: Option<Until>) {
        self.apps.retain(|a| a.id != id);
        self.apps.extend(until.map(|until| App {
            id: id.into(),
            name: name.into(),
            until,
        }));
    }

    /// Without the ones whose time is over.
    fn at(mut self, now: u64) -> Self {
        self.all = self.all.filter(|u| !u.over(now));
        self.apps.retain(|a| !a.until.over(now));
        self
    }

    fn text(&self) -> String {
        let line = |until: Until, id: &str, name: &str| {
            let until = match until {
                Until::Time(t) => t.to_string(),
                Until::Always => "sempre".into(),
            };
            let one = |s: &str| s.replace(char::is_control, " ");
            format!("{until}\t{}\t{}\n", one(id), one(name))
        };
        let all = self.all.map(|u| line(u, ALL, ""));
        let apps = self.apps.iter().map(|a| line(a.until, &a.id, &a.name));
        all.into_iter().chain(apps).collect()
    }

    fn read(text: &str) -> Self {
        let mut q = Quiet::default();
        for l in text.lines() {
            let mut parts = l.splitn(3, '\t');
            let (Some(until), Some(id)) = (parts.next(), parts.next()) else {
                continue;
            };
            let until = match until {
                "sempre" => Until::Always,
                t => match t.parse() {
                    Ok(t) => Until::Time(t),
                    Err(_) => continue,
                },
            };
            match id {
                "" => {}
                ALL => q.all = Some(until),
                id => q.set(id, parts.next().unwrap_or(id), Some(until)),
            }
        }
        q
    }
}

// ---------------------------------------------------------------- what everybody sees

/// `None` until somebody asks for the first time.
static STATE: Mutex<Option<Quiet>> = Mutex::new(None);

fn file() -> PathBuf {
    crate::log::data_dir().join("silenciados.txt")
}

fn state() -> MutexGuard<'static, Option<Quiet>> {
    let mut s = STATE.lock().unwrap_or_else(|e| e.into_inner());
    if s.is_none() {
        *s = Some(Quiet::read(
            &std::fs::read_to_string(file()).unwrap_or_default(),
        ));
    }
    s
}

/// Who is quiet now.
pub fn get() -> Quiet {
    let q = state().clone().unwrap_or_default();
    q.at(Now::get().unix)
}

/// Whether a notification of this app is kept away.
pub fn hushed(id: &str) -> bool {
    get().hushes(id)
}

/// Every notification; `None` lets them in again.
pub fn set_all(until: Option<Until>) {
    change(|q| q.all = until);
}

/// One app; `None` lets it in again.
pub fn set_app(id: &str, name: &str, until: Option<Until>) {
    change(|q| q.set(id, name, until));
}

fn change(f: impl FnOnce(&mut Quiet)) {
    {
        let mut s = state();
        let mut q = s.take().unwrap_or_default().at(Now::get().unix);
        f(&mut q);
        *s = Some(q);
    }
    save();
    ring();
}

/// The screen does not wait for the disk. Each one writes what there is when its turn comes, so
/// the last one to write is always right.
fn save() {
    static TURN: Mutex<()> = Mutex::new(());
    std::thread::spawn(|| {
        let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
        let text = get().text();
        let (file, new) = (file(), file().with_extension("novo"));
        if std::fs::write(&new, text).is_err() || std::fs::rename(&new, &file).is_err() {
            crate::info!("não deu para guardar quem está silenciado");
        }
    });
}

// ---------------------------------------------------------------- who shows them

/// Who takes care of the notifications.
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub enum Shower {
    /// The island is off: nobody here can keep one away.
    #[default]
    Nobody,
    /// The island, or the balloons of Windows until the person uses the silence of kraken.
    Kraken,
    /// Windows itself is in "não perturbe", and nothing is shown.
    Nothing,
}

static SHOWER: AtomicU8 = AtomicU8::new(0);
static WAKE: AtomicBool = AtomicBool::new(false);
/// How the island hears that something changed here.
static BELL: Mutex<Option<fn()>> = Mutex::new(None);

pub fn shower() -> Shower {
    match SHOWER.load(Ordering::Relaxed) {
        1 => Shower::Kraken,
        2 => Shower::Nothing,
        _ => Shower::Nobody,
    }
}

pub fn set_shower(s: Shower) {
    let n = match s {
        Shower::Nobody => 0,
        Shower::Kraken => 1,
        Shower::Nothing => 2,
    };
    SHOWER.store(n, Ordering::Relaxed);
}

pub fn listen(bell: Option<fn()>) {
    *BELL.lock().unwrap_or_else(|e| e.into_inner()) = bell;
}

fn ring() {
    let bell = *BELL.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(b) = bell {
        b();
    }
}

/// The person wants the notifications back, also when it was Windows that kept them away.
pub fn wake() {
    WAKE.store(true, Ordering::Relaxed);
    set_all(None);
}

/// Whether [`wake`] was called since the last time.
pub fn woken() -> bool {
    WAKE.swap(false, Ordering::Relaxed)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(h: u64, m: u64) -> Now {
        Now {
            unix: 1_800_000_000,
            day: h * 3600 + m * 60,
        }
    }

    #[test]
    fn each_choice_says_when_it_ends() {
        let said = |span, now| Until::from(span, now).said(now);
        let night = at(23, 30);
        assert_eq!(said(Span::Hour, at(14, 40)), "até 15:40");
        assert_eq!(said(Span::Hour, night), "até 00:30");
        assert_eq!(said(Span::Today, at(14, 40)), "hoje");
        assert_eq!(said(Span::Today, night), "hoje");
        assert_eq!(said(Span::Morning, night), "até amanhã às 08:00");
        assert_eq!(said(Span::Morning, at(0, 40)), "até 08:00");
        assert_eq!(said(Span::Morning, at(8, 0)), "até amanhã às 08:00");
        assert_eq!(said(Span::Always, night), "sempre");
    }

    #[test]
    fn what_ended_does_not_count() {
        let mut q = Quiet::default();
        q.set("a", "A", Some(Until::Time(100)));
        q.set("b", "B", Some(Until::Always));
        q.all = Some(Until::Time(50));
        let on = |now| q.clone().at(now);
        assert!(on(49).hushes("outro"));
        assert!(!on(50).hushes("outro") && on(50).hushes("a"));
        assert!(!on(100).hushes("a") && on(100).hushes("b"));
    }

    #[test]
    fn an_app_is_there_only_once() {
        let mut q = Quiet::default();
        q.set("a", "A", Some(Until::Always));
        q.set("a", "A", Some(Until::Time(9)));
        assert_eq!(q.apps.len(), 1);
        assert_eq!(q.app("a").unwrap().until, Until::Time(9));
        q.set("a", "A", None);
        assert_eq!(q, Quiet::default());
    }

    #[test]
    fn it_comes_back_from_the_file_as_it_was() {
        let mut q = Quiet {
            all: Some(Until::Time(77)),
            apps: Vec::new(),
        };
        q.set("com.app!Um", "Bate-papo é ótimo", Some(Until::Always));
        q.set("b\tb", "nome\nem duas", Some(Until::Time(5)));
        let back = Quiet::read(&q.text());
        assert_eq!(back.all, q.all);
        assert_eq!(back.apps[0], q.apps[0]);
        assert_eq!((back.apps[1].id.as_str(), back.apps.len()), ("b b", 2));
        // A file that was damaged says nothing wrong.
        assert_eq!(Quiet::read("lixo\n\n5\nx\ty\tz\n9\t\t"), Quiet::default());
    }
}
