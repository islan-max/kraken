//! Records the screen: opens `kraken-gravador`, a program of its own next to kraken, and hears
//! how it goes. Closing its input is what ends the video, so if kraken goes away the recorder
//! finishes the file by itself.

use std::io::{BufRead, BufReader};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::Mutex;
use std::time::Instant;

use kraken_core::info;
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::UI::Shell::{FOLDERID_Videos, KF_FLAG_DEFAULT, SHGetKnownFolderPath};

use crate::WM_RECORD;
use crate::pair::Tell;

const RECORDER: &str = "kraken-gravador.exe";
/// The same folder that Windows uses, so that all the recordings stay together.
const FOLDER: &str = "Gravações de Tela";
const NO_WINDOW: u32 = 0x0800_0000;

#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub enum Step {
    #[default]
    Idle,
    /// The first picture did not come yet.
    Opening,
    /// So many seconds.
    On(u64),
    /// The end of the file is being written.
    Saving,
}

/// What the page and the button show.
#[derive(Clone, PartialEq, Debug)]
pub struct Seen {
    pub step: Step,
    pub sound: bool,
    pub mic: bool,
    /// The file of the last one.
    pub last: Option<PathBuf>,
    /// Why the last one did not go to the end.
    pub why: Option<String>,
}

struct Shared {
    seen: Seen,
    since: Option<Instant>,
    /// Closed, the video ends.
    input: Option<ChildStdin>,
}

static SHARED: Mutex<Shared> = Mutex::new(Shared {
    seen: Seen::new(),
    since: None,
    input: None,
});

fn shared() -> std::sync::MutexGuard<'static, Shared> {
    SHARED.lock().unwrap_or_else(|e| e.into_inner())
}

impl Seen {
    /// The sound of the PC goes along; the microphone only if the person says so.
    pub const fn new() -> Self {
        Seen {
            step: Step::Idle,
            sound: true,
            mic: false,
            last: None,
            why: None,
        }
    }
}

/// "0:07", "1:02:03".
pub fn time(seconds: u64) -> String {
    let (h, m, s) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}

pub fn seen() -> Seen {
    let s = shared();
    let mut seen = s.seen.clone();
    if let (Step::On(_), Some(since)) = (seen.step, s.since) {
        seen.step = Step::On(since.elapsed().as_secs());
    }
    seen
}

pub fn busy() -> bool {
    shared().seen.step != Step::Idle
}

pub fn sound(on: bool) {
    shared().seen.sound = on;
}

pub fn mic(on: bool) {
    shared().seen.mic = on;
}

/// Ends the video.
pub fn stop() {
    let mut s = shared();
    if s.input.take().is_some() {
        s.seen.step = Step::Saving;
    }
}

/// Records this part of the screen, in pixels, until `stop`.
pub fn start(notify: HWND, area: RECT) {
    let (sound, mic) = {
        let mut s = shared();
        if s.seen.step != Step::Idle {
            return;
        }
        s.seen.step = Step::Opening;
        s.seen.why = None;
        (s.seen.sound, s.seen.mic)
    };
    let tell = Tell::new(notify, WM_RECORD);
    std::thread::spawn(move || {
        let (last, why) = match run(area, (sound, mic), tell) {
            Ok((file, why)) => (Some(file), why),
            Err(why) => (None, Some(why)),
        };
        if let Some(why) = &why {
            info!("central: a gravação da tela parou ({why})");
        }
        let mut s = shared();
        (s.since, s.input) = (None, None);
        s.seen.step = Step::Idle;
        s.seen.why = why;
        if last.is_some() {
            s.seen.last = last;
        }
        drop(s);
        tell.page();
    });
}

/// From the first picture to the end of the file: the file, and why it ended before being asked.
fn run(
    area: RECT,
    which: (bool, bool),
    tell: Tell,
) -> std::result::Result<(PathBuf, Option<String>), String> {
    let folder = videos().ok_or("não achei a pasta Vídeos")?.join(FOLDER);
    std::fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
    let file = folder.join(name());
    let mut child = open(area, &file, which).map_err(|e| format!("não abri o gravador: {e}"))?;
    let out = child.stdout.take();
    shared().input = child.stdin.take();
    let mut end = None;
    for line in out.into_iter().flat_map(|o| BufReader::new(o).lines()) {
        let Ok(line) = line else { break };
        if line == "gravando" {
            let mut s = shared();
            s.since = Some(Instant::now());
            if s.seen.step == Step::Opening {
                s.seen.step = Step::On(0);
            }
            drop(s);
            tell.page();
        } else {
            end = result(&line);
        }
    }
    let _ = child.wait();
    match end {
        Some(Ok(why)) => Ok((file, why)),
        Some(Err(why)) => Err(why),
        None => {
            // It fell: without its end the file does not open anywhere.
            let _ = std::fs::remove_file(&file);
            Err("o gravador fechou sozinho".into())
        }
    }
}

/// What the recorder says at the end: the file is good (perhaps cut, and why), or there is none.
fn result(line: &str) -> Option<std::result::Result<Option<String>, String>> {
    if line == "pronto" {
        return Some(Ok(None));
    }
    let (what, why) = line.split_once(' ')?;
    match what {
        "cortado" => Some(Ok(Some(why.into()))),
        "erro" => Some(Err(why.into())),
        _ => None,
    }
}

fn open(area: RECT, file: &Path, (sound, mic): (bool, bool)) -> std::io::Result<Child> {
    let exe = std::env::current_exe()?.with_file_name(RECORDER);
    let mut c = Command::new(exe);
    for side in [area.left, area.top, area.right, area.bottom] {
        c.arg(side.to_string());
    }
    c.arg(file);
    c.args(sound.then_some("--som"));
    c.args(mic.then_some("--microfone"));
    c.stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .creation_flags(NO_WINDOW)
        .spawn()
}

fn videos() -> Option<PathBuf> {
    unsafe {
        let text = SHGetKnownFolderPath(&FOLDERID_Videos, KF_FLAG_DEFAULT, None).ok()?;
        let path = text.to_string().ok().map(PathBuf::from);
        CoTaskMemFree(Some(text.0 as *const _));
        path
    }
}

/// By the day and the hour, so that they are in order and none is written over.
fn name() -> String {
    let t = unsafe { GetLocalTime() };
    format!(
        "Gravação {}-{:02}-{:02} {:02}{:02}{:02}.mp4",
        t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_time_grows_as_on_a_clock() {
        assert_eq!(time(7), "0:07");
        assert_eq!(time(754), "12:34");
        assert_eq!(time(3723), "1:02:03");
    }

    #[test]
    fn a_video_that_was_cut_is_still_a_video() {
        assert_eq!(result("pronto"), Some(Ok(None)));
        let why = "a tela mudou de tamanho";
        assert_eq!(
            result(&format!("cortado {why}")),
            Some(Ok(Some(why.into())))
        );
        assert_eq!(result("erro sem espaço"), Some(Err("sem espaço".into())));
        assert_eq!(result("gravando"), None);
    }
}
