//! Records the screen, or a piece of it, to a video file. It is a program of its own, which the
//! Central opens and which only lives while it records: the encoder is of the graphics card, and
//! a fall of its driver must not take the bars with it.
//!
//! `kraken-gravador <left> <top> <right> <bottom> <file> [--som] [--microfone]`. It says
//! "gravando" when the first picture is in, and at the end "pronto", "cortado <why>" (it ended
//! before being told, and what was recorded is good) or "erro <why>". It stops when its input
//! closes, which also happens if kraken goes away: the video is never lost.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod movie;
mod screen;
mod sound;

use std::io::{Read, Write};
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::Duration;

use movie::Movie;
use screen::Screen;
use windows::Win32::Foundation::{E_ABORT, RECT};
use windows::Win32::Media::MediaFoundation::{MF_VERSION, MFSTARTUP_LITE, MFShutdown, MFStartup};
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};
use windows::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
};

/// Windows counts the time of the pictures and of the sound in tenths of microseconds.
pub const SECOND: i64 = 10_000_000;
pub const FPS: i64 = 60;
const FRAME: i64 = SECOND / FPS;
/// A screen where nothing moves sends no pictures: the last one goes again after this long, or
/// the players would get lost when someone jumps to the middle of the video.
const STILL: i64 = SECOND;

pub enum Msg {
    /// There is a new picture to take.
    Picture,
    /// Sound, from this sample on: left, right, left, right…
    Sound(i64, Vec<i16>),
    Stop,
}

struct Order {
    area: RECT,
    file: PathBuf,
    sound: bool,
    mic: bool,
}

fn order(args: &[String]) -> Option<Order> {
    let side = |i: usize| args.get(i)?.parse::<i32>().ok();
    let area = RECT {
        left: side(0)?,
        top: side(1)?,
        right: side(2)?,
        bottom: side(3)?,
    };
    let file = PathBuf::from(args.get(4)?);
    let extra = &args[5..];
    let has = |what: &str| extra.iter().any(|a| a == what);
    let known = extra.iter().all(|a| a == "--som" || a == "--microfone");
    (known && area.right > area.left && area.bottom > area.top).then(|| Order {
        area,
        file,
        sound: has("--som"),
        mic: has("--microfone"),
    })
}

/// Now, in the same clock as the pictures and the sound.
pub fn now() -> i64 {
    let (mut at, mut per_second) = (0, 1);
    unsafe {
        let _ = QueryPerformanceCounter(&mut at);
        let _ = QueryPerformanceFrequency(&mut per_second);
    }
    (at as i128 * SECOND as i128 / per_second.max(1) as i128) as i64
}

fn say(what: &str) {
    let mut out = std::io::stdout();
    let _ = writeln!(out, "{what}");
    let _ = out.flush();
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(order) = order(&args) else {
        say("erro uso: <esquerda> <topo> <direita> <base> <arquivo.mp4> [--som] [--microfone]");
        return ExitCode::from(2);
    };
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        if let Err(e) = MFStartup(MF_VERSION, MFSTARTUP_LITE) {
            say(&format!("erro {e}"));
            return ExitCode::FAILURE;
        }
    }
    let how = record(&order);
    unsafe {
        let _ = MFShutdown();
    }
    match how {
        Ok(why) => {
            match why {
                Some(why) => say(&format!("cortado {why}")),
                None => say("pronto"),
            }
            ExitCode::SUCCESS
        }
        Err(e) => {
            // Half a video does not open anywhere.
            let _ = std::fs::remove_file(&order.file);
            say(&format!("erro {e}"));
            ExitCode::FAILURE
        }
    }
}

/// The card first; if its encoder does not take this size, the one of Windows.
fn begin(order: &Order, screen: &Screen) -> windows::core::Result<Movie> {
    let sound = order.sound || order.mic;
    let new = |hardware| Movie::new(&order.file, screen, sound, hardware);
    if movie::card_takes(screen.size())
        && let Ok(m) = new(true)
    {
        return Ok(m);
    }
    new(false)
}

/// The video is good; `Some` says why it ended before being told.
fn record(order: &Order) -> windows::core::Result<Option<String>> {
    let (tell, inbox) = channel();
    let stop = tell.clone();
    std::thread::spawn(move || {
        // Closed by the Central, or by the end of kraken.
        let _ = std::io::stdin().read(&mut [0u8; 16]);
        let _ = stop.send(Msg::Stop);
    });
    let mut screen = Screen::open(order.area, tell.clone())?;
    let mut movie = begin(order, &screen)?;
    screen.start()?;
    let how = pictures(order, &mut screen, &mut movie, &inbox, tell);
    screen.close();
    // Without a picture there is nothing to finish. With one, whatever stopped it (the disk is
    // full), what is there is worth an end.
    if movie.last() < 0 {
        how?;
        return Err(windows::core::Error::new(E_ABORT, "nada foi gravado"));
    }
    movie.finish()?;
    Ok(how.unwrap_or_else(|e| Some(e.to_string())))
}

/// Takes the pictures and the sound until it is told to stop, or says what stopped it.
fn pictures(
    order: &Order,
    screen: &mut Screen,
    movie: &mut Movie,
    inbox: &Receiver<Msg>,
    tell: Sender<Msg>,
) -> windows::core::Result<Option<String>> {
    let mut why = None;
    let mut first: Option<i64> = None;
    let mut sound: Option<sound::Running> = None;
    let mut due = 0;
    loop {
        // One picture may be waiting for its turn: a screen of 144 Hz sends more than 60.
        let wait = if screen.waiting() { FRAME } else { STILL };
        match inbox.recv_timeout(Duration::from_nanos(wait as u64 * 100)) {
            Ok(Msg::Picture) => {
                if !screen.take() {
                    // What was recorded is kept.
                    why = Some("a tela mudou de tamanho".into());
                    break;
                }
            }
            Ok(Msg::Sound(at, all)) => movie.sound(at, &all)?,
            Ok(Msg::Stop) | Err(RecvTimeoutError::Disconnected) => break,
            Err(RecvTimeoutError::Timeout) => {}
        }
        let now = now();
        if now >= due
            && let Some((picture, at)) = screen.next()
        {
            let zero = *first.get_or_insert(at);
            movie.picture(screen, &picture, at - zero)?;
            // At the pace of the video, without running after what was lost.
            due = (due + FRAME).max(now - FRAME);
            if sound.is_none() {
                say("gravando");
                let which = (order.sound, order.mic);
                sound = Some(sound::Running::start(which, zero, tell.clone()));
            }
        }
        if let Some(zero) = first
            && now - zero - movie.last() > STILL
        {
            movie.again(now - zero)?;
        }
    }
    let Some(zero) = first else {
        return Ok(why);
    };
    let end = now() - zero;
    if let Some(s) = sound {
        s.end();
    }
    while let Ok(m) = inbox.try_recv() {
        if let Msg::Sound(at, all) = m {
            movie.sound(at, &all)?;
        }
    }
    movie.again(end)?;
    Ok(why)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(all: &[&str]) -> Vec<String> {
        all.iter().map(|a| a.to_string()).collect()
    }

    #[test]
    fn an_order_has_an_area_and_a_file() {
        let o = order(&args(&["-10", "0", "300", "200", "a b.mp4", "--som"])).unwrap();
        assert_eq!((o.area.left, o.area.right), (-10, 300));
        assert!(o.sound && !o.mic);
        for bad in [
            &["0", "0", "300", "200"][..],
            &["0", "0", "0", "200", "a.mp4"],
            &["0", "0", "x", "200", "a.mp4"],
            &["0", "0", "300", "200", "a.mp4", "--musica"],
        ] {
            assert!(order(&args(bad)).is_none(), "{bad:?}");
        }
    }
}
