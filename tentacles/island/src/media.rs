//! What is playing, from the media controls of Windows (the same the volume flyout shows). A
//! thread of its own talks to them: the answers can take a while.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use kraken_core::info;
use windows::Foundation::TypedEventHandler;
use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSession as Session,
    GlobalSystemMediaTransportControlsSessionManager as Manager,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus as Status,
};
use windows::Media::MediaPlaybackAutoRepeatMode as Repeat;
use windows::Storage::Streams::DataReader;
use windows::Win32::Foundation::HWND;
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize};
use windows::Win32::System::SystemInformation::GetSystemTimeAsFileTime;
use windows::core::Result;

use crate::{WM_MEDIA, picture, post};

/// Side of the cover kept in memory, in pixels.
const COVER: u32 = 160;
/// Several events come together; read once.
const SETTLE: Duration = Duration::from_millis(60);
/// Windows counts in tenths of a microsecond.
const SECOND: f64 = 10_000_000.0;
/// Some apps give the picture a moment after the name.
const COVER_TRIES: u8 = 4;

#[derive(Clone, Debug, PartialEq)]
pub struct Cover {
    /// Changes with the picture.
    pub id: u64,
    pub size: u32,
    /// Premultiplied BGRA.
    pub px: Vec<u8>,
    /// The colour of the picture, BGR.
    pub colour: [u8; 3],
}

#[derive(Clone, Debug)]
pub struct Media {
    pub title: String,
    pub artist: String,
    /// Who plays: the id Windows knows it by.
    pub app: String,
    pub playing: bool,
    /// None when the app has no such button.
    pub shuffle: Option<bool>,
    /// None when the app has no such button; 0 off, 1 the music, 2 the whole list.
    pub repeat: Option<u8>,
    /// Seconds; 0 when the app does not say.
    pub length: f64,
    position: f64,
    read: Instant,
    pub cover: Option<Arc<Cover>>,
}

impl Media {
    pub fn position(&self) -> f64 {
        let run = if self.playing {
            self.read.elapsed().as_secs_f64()
        } else {
            0.0
        };
        (self.position + run).clamp(0.0, self.length.max(0.0))
    }
}

pub enum Order {
    Look,
    Toggle,
    Next,
    Previous,
    Shuffle,
    Repeat,
    /// Seconds.
    Seek(f64),
    Quit,
}

static NOW: Mutex<Option<Media>> = Mutex::new(None);

fn set(m: Option<Media>) {
    *NOW.lock().unwrap_or_else(|e| e.into_inner()) = m;
}

pub fn now() -> Option<Media> {
    NOW.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

pub struct Player(Sender<Order>);

impl Player {
    pub fn new(tell: HWND) -> Self {
        let (send, hear) = channel();
        let again = send.clone();
        let tell = tell.0 as isize;
        std::thread::spawn(move || unsafe {
            let com = CoInitializeEx(None, COINIT_MULTITHREADED).is_ok();
            if let Err(e) = follow(tell, &again, &hear) {
                info!("ilha: sem os controles de mídia ({e})");
            }
            if com {
                CoUninitialize();
            }
        });
        Player(send)
    }

    pub fn order(&self, o: Order) {
        let _ = self.0.send(o);
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        self.order(Order::Quit);
        set(None);
    }
}

/// A session being heard: the events stop when it goes away.
struct Heard {
    session: Session,
    tokens: [Option<i64>; 3],
}

impl Heard {
    fn new(session: Session, again: &Sender<Order>) -> Self {
        let (a, b, c) = (again.clone(), again.clone(), again.clone());
        let properties = session.MediaPropertiesChanged(&TypedEventHandler::new(move |_, _| {
            let _ = a.send(Order::Look);
            Ok(())
        }));
        let playback = session.PlaybackInfoChanged(&TypedEventHandler::new(move |_, _| {
            let _ = b.send(Order::Look);
            Ok(())
        }));
        let timeline = session.TimelinePropertiesChanged(&TypedEventHandler::new(move |_, _| {
            let _ = c.send(Order::Look);
            Ok(())
        }));
        Heard {
            session,
            tokens: [properties.ok(), playback.ok(), timeline.ok()],
        }
    }
}

impl Drop for Heard {
    fn drop(&mut self) {
        let [properties, playback, timeline] = self.tokens;
        if let Some(t) = properties {
            let _ = self.session.RemoveMediaPropertiesChanged(t);
        }
        if let Some(t) = playback {
            let _ = self.session.RemovePlaybackInfoChanged(t);
        }
        if let Some(t) = timeline {
            let _ = self.session.RemoveTimelinePropertiesChanged(t);
        }
    }
}

/// Where the line was clicked. Players take a while to say that they are there already.
struct Jump {
    to: f64,
    /// Same clock as the times that the players give.
    at: i64,
    music: String,
}

fn clock() -> i64 {
    let ft = unsafe { GetSystemTimeAsFileTime() };
    ((ft.dwHighDateTime as i64) << 32) | ft.dwLowDateTime as i64
}

/// The last music whose cover was looked for, and how many times.
type Known = Option<(String, Option<Arc<Cover>>, u8)>;

fn follow(tell: isize, again: &Sender<Order>, hear: &Receiver<Order>) -> Result<()> {
    let manager = Manager::RequestAsync()?.join()?;
    let changed = Arc::new(AtomicBool::new(true));
    let (flag, send) = (changed.clone(), again.clone());
    let token = manager.SessionsChanged(&TypedEventHandler::new(move |_, _| {
        flag.store(true, Ordering::Release);
        let _ = send.send(Order::Look);
        Ok(())
    }))?;
    let mut all: Vec<Heard> = Vec::new();
    let mut known: Known = None;
    let mut jump: Option<Jump> = None;
    let _ = again.send(Order::Look);
    'life: loop {
        let mut wait = Duration::from_secs(3600);
        let mut look = false;
        loop {
            match hear.recv_timeout(wait) {
                Ok(Order::Quit) | Err(RecvTimeoutError::Disconnected) => break 'life,
                Ok(o) => {
                    if let Some(h) = chosen(&all) {
                        let to = match o {
                            Order::Seek(to) => Some(to),
                            _ => None,
                        };
                        let obeyed = obey(&h.session, o);
                        if let (Some(to), true, Some((music, ..))) = (to, obeyed, &known) {
                            let (at, music) = (clock(), music.clone());
                            jump = Some(Jump { to, at, music });
                        }
                    }
                    look = true;
                }
                Err(RecvTimeoutError::Timeout) => break,
            }
            wait = SETTLE;
        }
        if !look {
            continue;
        }
        if changed.swap(false, Ordering::AcqRel) {
            all.clear();
            if let Ok(list) = manager.GetSessions() {
                all.extend(list.into_iter().map(|s| Heard::new(s, again)));
            }
        }
        set(chosen(&all).and_then(|h| read(&h.session, &mut known, &jump, again).ok()));
        post(tell, WM_MEDIA, 0);
    }
    let _ = manager.RemoveSessionsChanged(token);
    Ok(())
}

/// The one that is playing; if none is, the first that Windows lists.
fn chosen(all: &[Heard]) -> Option<&Heard> {
    let playing = |h: &&Heard| {
        h.session.GetPlaybackInfo().and_then(|p| p.PlaybackStatus()) == Ok(Status::Playing)
    };
    all.iter().find(playing).or(all.first())
}

/// Whether the player did it.
fn obey(s: &Session, o: Order) -> bool {
    let done = match o {
        Order::Toggle => s.TryTogglePlayPauseAsync(),
        Order::Next => s.TrySkipNextAsync(),
        Order::Previous => s.TrySkipPreviousAsync(),
        Order::Seek(to) => s.TryChangePlaybackPositionAsync((to * SECOND) as i64),
        Order::Shuffle => {
            let on = s
                .GetPlaybackInfo()
                .and_then(|p| p.IsShuffleActive())
                .and_then(|v| v.Value())
                .unwrap_or(false);
            s.TryChangeShuffleActiveAsync(!on)
        }
        Order::Repeat => {
            let now = s
                .GetPlaybackInfo()
                .and_then(|p| p.AutoRepeatMode())
                .and_then(|v| v.Value())
                .unwrap_or(Repeat::None);
            let next = match now {
                Repeat::None => Repeat::List,
                Repeat::List => Repeat::Track,
                _ => Repeat::None,
            };
            s.TryChangeAutoRepeatModeAsync(next)
        }
        Order::Look | Order::Quit => return false,
    };
    done.and_then(|d| d.join())
        .inspect_err(|e| info!("ilha: o player não obedeceu ({e})"))
        .unwrap_or(false)
}

fn read(
    s: &Session,
    known: &mut Known,
    jump: &Option<Jump>,
    again: &Sender<Order>,
) -> Result<Media> {
    let p = s.TryGetMediaPropertiesAsync()?.join()?;
    let info = s.GetPlaybackInfo()?;
    let time = s.GetTimelineProperties()?;
    let (title, artist) = (p.Title()?.to_string_lossy(), p.Artist()?.to_string_lossy());
    let app = s.SourceAppUserModelId()?.to_string_lossy();
    let playing = info.PlaybackStatus()? == Status::Playing;
    let shuffle = info.Controls()?.IsShuffleEnabled()?.then(|| {
        let on = info.IsShuffleActive().and_then(|v| v.Value());
        on.unwrap_or(false)
    });

    let repeat = info.Controls()?.IsRepeatEnabled()?.then(|| {
        match info.AutoRepeatMode().and_then(|v| v.Value()) {
            Ok(Repeat::Track) => 1,
            Ok(Repeat::List) => 2,
            _ => 0,
        }
    });

    let start = time.StartTime()?.duration;
    let length = (time.EndTime()?.duration - start) as f64 / SECOND;
    let mut position = (time.Position()?.duration - start) as f64 / SECOND;
    // Most apps only say where they are now and then.
    let mut said = time.LastUpdatedTime()?.universal_time;
    let key = format!("{app}\n{title}\n{artist}");
    // Until the player speaks again, what counts is the click.
    if let Some(j) = jump.as_ref().filter(|j| j.music == key && j.at > said) {
        (position, said) = (j.to, j.at);
    }
    let now = clock();
    if playing && said > 0 && now > said {
        position += (now - said) as f64 / SECOND;
    }

    let (mut cover, mut tries) = match known {
        Some((k, c, tries)) if *k == key => (c.clone(), *tries),
        _ => (None, 0),
    };
    if cover.is_none() && tries < COVER_TRIES {
        tries += 1;
        cover = open_cover(&p.Thumbnail()).ok();
        if cover.is_none() {
            let send = again.clone();
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(700));
                let _ = send.send(Order::Look);
            });
        }
    }
    *known = Some((key, cover.clone(), tries));
    Ok(Media {
        title,
        artist,
        app,
        playing,
        shuffle,
        repeat,
        length: length.max(0.0),
        position,
        read: Instant::now(),
        cover,
    })
}

fn open_cover(
    from: &Result<windows::Storage::Streams::IRandomAccessStreamReference>,
) -> Result<Arc<Cover>> {
    let stream = from
        .as_ref()
        .map_err(Clone::clone)?
        .OpenReadAsync()?
        .join()?;
    let size = stream.Size()? as u32;
    let reader = DataReader::CreateDataReader(&stream)?;
    reader.LoadAsync(size)?.join()?;
    let mut bytes = vec![0u8; size as usize];
    reader.ReadBytes(&mut bytes)?;
    let px = picture::square(&bytes, COVER)?;
    Ok(Arc::new(Cover {
        id: fingerprint(&px),
        size: COVER,
        colour: picture::colour(&px),
        px,
    }))
}

pub fn fingerprint(px: &[u8]) -> u64 {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut h = DefaultHasher::new();
    px.hash(&mut h);
    h.finish()
}

/// Something to draw when nothing plays.
pub fn sample() -> Media {
    let side = 64;
    let px: Vec<u8> = (0..side * side)
        .flat_map(|i| {
            let (x, y) = ((i % side) * 3, (i / side) * 3);
            [60 + x as u8 / 4, 90, 255 - y as u8 / 2, 255]
        })
        .collect();
    Media {
        title: "Uma música de nome comprido".into(),
        artist: "Quem canta".into(),
        app: "Spotify.exe".into(),
        playing: true,
        shuffle: Some(true),
        repeat: Some(2),
        length: 213.0,
        position: 72.0,
        read: Instant::now(),
        cover: Some(Arc::new(Cover {
            id: 1,
            size: side,
            colour: picture::colour(&px),
            px,
        })),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_position_runs_only_while_it_plays() {
        let mut m = Media {
            playing: false,
            length: 200.0,
            position: 50.0,
            ..sample()
        };
        assert_eq!(m.position(), 50.0);
        m.playing = true;
        m.read -= Duration::from_secs(10);
        assert!((m.position() - 60.0).abs() < 0.5);
        m.read -= Duration::from_secs(1000);
        assert_eq!(m.position(), 200.0);
    }
}
