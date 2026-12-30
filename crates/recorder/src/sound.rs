//! What the PC plays and what the microphone hears, mixed in one track. Windows only sends the
//! sound of the PC while something plays, so the silence between is put here, by the clock.

use std::collections::VecDeque;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::thread::JoinHandle;
use std::time::Duration;

use windows::Win32::Media::Audio::{
    AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM,
    AUDCLNT_STREAMFLAGS_LOOPBACK, AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY, IAudioCaptureClient,
    IAudioClient, IMMDeviceEnumerator, MMDeviceEnumerator, WAVE_FORMAT_PCM, WAVEFORMATEX, eCapture,
    eConsole, eRender,
};
use windows::Win32::System::Com::{
    CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
};
use windows::core::Result;

use crate::{Msg, SECOND, now};

pub const RATE: u32 = 48_000;
pub const CHANNELS: u32 = 2;
/// How often it is read, and only while it records: Windows keeps 200 ms.
const PACE: Duration = Duration::from_millis(20);
const ROOM: i64 = SECOND / 5;
/// Sound this far back has already come from every device.
const LATE: i64 = SECOND / 8;
/// Less than this between two pieces is the clock, not a silence (samples: 20 ms).
const SLACK: i64 = RATE as i64 / 50;
/// A device that is gone (the headphones were pulled out) is looked for again after this many.
const AGAIN: u32 = 50;

fn samples(time: i64) -> i64 {
    time * RATE as i64 / SECOND
}

/// The sound that is still to go, by its place from the start.
#[derive(Default)]
struct Mixer {
    first: i64,
    all: VecDeque<[i32; 2]>,
}

impl Mixer {
    /// Adds to what is already there. What comes before the start, or too late, is cut.
    fn add(&mut self, at: i64, piece: &[[i16; 2]]) {
        let skip = (self.first - at).clamp(0, piece.len() as i64);
        let from = (at + skip - self.first).max(0) as usize;
        let piece = &piece[skip as usize..];
        if self.all.len() < from + piece.len() {
            self.all.resize(from + piece.len(), [0; 2]);
        }
        for (to, s) in self.all.range_mut(from..).zip(piece) {
            to[0] += s[0] as i32;
            to[1] += s[1] as i32;
        }
    }

    /// Takes everything before `end`, with silence where nothing came.
    fn take(&mut self, end: i64) -> (i64, Vec<i16>) {
        let (at, n) = (self.first, (end - self.first).max(0) as usize);
        if self.all.len() < n {
            self.all.resize(n, [0; 2]);
        }
        let fit = |v: i32| v.clamp(i16::MIN as i32, i16::MAX as i32) as i16;
        let out = self.all.drain(..n).flatten().map(fit).collect();
        self.first += n as i64;
        (at, out)
    }
}

/// One device being heard.
struct Source {
    client: IAudioClient,
    from: IAudioCaptureClient,
    /// Where the next piece goes if there was no silence.
    next: i64,
}

impl Source {
    /// What the PC plays (true) or the microphone, of the device that Windows uses now.
    fn open(playing: bool) -> Result<Self> {
        let format = WAVEFORMATEX {
            wFormatTag: WAVE_FORMAT_PCM as u16,
            nChannels: CHANNELS as u16,
            nSamplesPerSec: RATE,
            nAvgBytesPerSec: RATE * CHANNELS * 2,
            nBlockAlign: CHANNELS as u16 * 2,
            wBitsPerSample: 16,
            cbSize: 0,
        };
        let mut flags =
            AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY;
        if playing {
            flags |= AUDCLNT_STREAMFLAGS_LOOPBACK;
        }
        unsafe {
            let all: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
            let which = if playing { eRender } else { eCapture };
            let device = all.GetDefaultAudioEndpoint(which, eConsole)?;
            let client: IAudioClient = device.Activate(CLSCTX_ALL, None)?;
            client.Initialize(AUDCLNT_SHAREMODE_SHARED, flags, ROOM, 0, &format, None)?;
            let from = client.GetService()?;
            client.Start()?;
            Ok(Source {
                client,
                from,
                next: i64::MIN,
            })
        }
    }

    /// Everything that came since the last time.
    fn read(&mut self, zero: i64, mixer: &mut Mixer) -> Result<()> {
        unsafe {
            while self.from.GetNextPacketSize()? > 0 {
                let (mut data, mut n, mut flags, mut at) = (std::ptr::null_mut(), 0, 0, 0);
                self.from
                    .GetBuffer(&mut data, &mut n, &mut flags, None, Some(&mut at))?;
                let place = samples(at as i64 - zero);
                if (place - self.next).abs() > SLACK {
                    self.next = place;
                }
                // Silence needs nothing: it is what the mixer has where nothing came.
                if flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 == 0 && !data.is_null() {
                    let piece = std::slice::from_raw_parts(data.cast::<[i16; 2]>(), n as usize);
                    mixer.add(self.next, piece);
                }
                self.next += n as i64;
                self.from.ReleaseBuffer(n)?;
            }
        }
        Ok(())
    }
}

impl Drop for Source {
    fn drop(&mut self) {
        unsafe {
            let _ = self.client.Stop();
        }
    }
}

/// The thread that hears, while it records.
pub struct Running {
    stop: Sender<()>,
    thread: Option<JoinHandle<()>>,
}

impl Running {
    /// `which`: what the PC plays, and the microphone. `zero` is the time of the first picture.
    pub fn start(which: (bool, bool), zero: i64, out: Sender<Msg>) -> Self {
        let (stop, stopped) = channel();
        let wanted: Vec<bool> = [(which.0, true), (which.1, false)]
            .iter()
            .filter(|w| w.0)
            .map(|w| w.1)
            .collect();
        let thread = (!wanted.is_empty())
            .then(|| std::thread::spawn(move || hear(&wanted, zero, &out, &stopped)));
        Running { stop, thread }
    }

    /// Sends what is left and ends.
    pub fn end(self) {
        let _ = self.stop.send(());
        if let Some(t) = self.thread {
            let _ = t.join();
        }
    }
}

fn hear(wanted: &[bool], zero: i64, out: &Sender<Msg>, stopped: &Receiver<()>) {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }
    let mut mixer = Mixer::default();
    let mut sources: Vec<Option<Source>> = wanted.iter().map(|_| None).collect();
    for turn in 0u32.. {
        for (s, playing) in sources.iter_mut().zip(wanted) {
            if s.is_none() && turn % AGAIN == 0 {
                *s = Source::open(*playing).ok();
            }
            if s.as_mut()
                .is_some_and(|s| s.read(zero, &mut mixer).is_err())
            {
                *s = None;
            }
        }
        let over = stopped.recv_timeout(PACE) != Err(RecvTimeoutError::Timeout);
        let end = now() - zero - if over { 0 } else { LATE };
        let (at, all) = mixer.take(samples(end));
        let _ = out.send(Msg::Sound(at, all));
        if over {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_sounds_at_the_same_time_become_one() {
        let mut m = Mixer::default();
        m.add(0, &[[10, 20]; 3]);
        m.add(1, &[[1, 2]; 3]);
        assert_eq!(m.take(5), (0, vec![10, 20, 11, 22, 11, 22, 1, 2, 0, 0]));
        // Loud plus loud does not turn around.
        m.add(5, &[[i16::MAX, i16::MIN]]);
        m.add(5, &[[i16::MAX, i16::MIN]]);
        assert_eq!(m.take(6), (5, vec![i16::MAX, i16::MIN]));
    }

    #[test]
    fn silence_is_put_between_and_what_is_late_is_cut() {
        let mut m = Mixer::default();
        // It began before the first picture.
        m.add(-2, &[[7, 7]; 3]);
        m.add(3, &[[9, 9]]);
        assert_eq!(m.take(4), (0, vec![7, 7, 0, 0, 0, 0, 9, 9]));
        m.add(0, &[[5, 5]; 2]);
        m.add(3, &[[5, 5]; 2]);
        assert_eq!(m.take(6), (4, vec![5, 5, 0, 0]));
        assert_eq!(m.take(6), (6, vec![]));
    }
}
