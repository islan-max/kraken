//! The bars that dance with the sound. Windows gives a copy of what is being played; each bar is
//! one range of it, from bass to treble. The thread only exists while somebody looks at them.

use std::f32::consts::PI;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::Duration;

use windows::Win32::Media::Audio::{
    AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_LOOPBACK,
    IAudioCaptureClient, IAudioClient, IMMDevice, IMMDeviceEnumerator, MMDeviceEnumerator,
    eConsole, eRender,
};
use windows::Win32::System::Com::{
    CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree,
    CoUninitialize,
};
use windows::core::{HSTRING, Result};

pub const BARS: usize = 5;
const SAMPLES: usize = 1024;
const EVERY: Duration = Duration::from_millis(25);
/// Where each bar ends, in Hz; the first starts at 50.
const ENDS: [f32; BARS] = [140.0, 380.0, 1000.0, 2800.0, 8000.0];

/// Softer than this is silence: the bars do not stretch it.
const QUIET: f32 = 0.0002;

static LEVELS: [AtomicU32; BARS] = [const { AtomicU32::new(0) }; BARS];
static WANTED: AtomicBool = AtomicBool::new(false);
static RUNNING: AtomicBool = AtomicBool::new(false);

/// How high each bar is, 0–1.
pub fn levels() -> [f32; BARS] {
    std::array::from_fn(|i| f32::from_bits(LEVELS[i].load(Ordering::Relaxed)))
}

pub fn listen(on: bool) {
    WANTED.store(on, Ordering::Release);
    if !on || RUNNING.swap(true, Ordering::AcqRel) {
        return;
    }
    std::thread::spawn(|| unsafe {
        let com = CoInitializeEx(None, COINIT_MULTITHREADED).is_ok();
        while WANTED.load(Ordering::Acquire) {
            // Comes back when the sound device changes.
            if hear().is_err() {
                std::thread::sleep(Duration::from_millis(500));
            }
        }
        for l in &LEVELS {
            l.store(0, Ordering::Relaxed);
        }
        if com {
            CoUninitialize();
        }
        RUNNING.store(false, Ordering::Release);
        // Somebody may have asked again in the meantime.
        if WANTED.load(Ordering::Acquire) {
            listen(true);
        }
    });
}

fn output(devices: &IMMDeviceEnumerator) -> Result<(IMMDevice, HSTRING)> {
    unsafe {
        let device = devices.GetDefaultAudioEndpoint(eRender, eConsole)?;
        let id = device.GetId()?;
        let name = id.to_hstring();
        CoTaskMemFree(Some(id.0 as *const _));
        Ok((device, name))
    }
}

fn hear() -> Result<()> {
    unsafe {
        let devices: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        let (device, name) = output(&devices)?;
        let client: IAudioClient = device.Activate(CLSCTX_ALL, None)?;
        let format = client.GetMixFormat()?;
        let rate = (*format).nSamplesPerSec as f32;
        let channels = (*format).nChannels.max(1) as usize;
        let bits = (*format).wBitsPerSample;
        let opened = client.Initialize(
            AUDCLNT_SHAREMODE_SHARED,
            AUDCLNT_STREAMFLAGS_LOOPBACK,
            2_000_000,
            0,
            format,
            None,
        );
        CoTaskMemFree(Some(format as *const _));
        opened?;
        let capture: IAudioCaptureClient = client.GetService()?;
        client.Start()?;
        let mut ring = vec![0.0f32; SAMPLES];
        let (mut now, mut peak) = ([0.0f32; BARS], QUIET);
        let mut turn = 0u32;
        while WANTED.load(Ordering::Acquire) {
            std::thread::sleep(EVERY);
            let mut heard = 0;
            while capture.GetNextPacketSize()? > 0 {
                let (mut data, mut frames, mut flags) = (std::ptr::null_mut(), 0, 0);
                capture.GetBuffer(&mut data, &mut frames, &mut flags, None, None)?;
                let silent = flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0;
                // Windows mixes in 32-bit floating point.
                if !silent && bits == 32 && !data.is_null() {
                    let all =
                        std::slice::from_raw_parts(data as *const f32, frames as usize * channels);
                    let mono = |f: &[f32]| f.iter().sum::<f32>() / channels as f32;
                    ring.extend(all.chunks_exact(channels).map(mono));
                } else {
                    ring.resize(ring.len() + frames as usize, 0.0);
                }
                heard += frames;
                capture.ReleaseBuffer(frames)?;
            }
            // While nothing plays Windows sends nothing at all.
            if heard == 0 {
                ring.resize(ring.len() + SAMPLES / 2, 0.0);
            }
            ring.drain(..ring.len() - SAMPLES);
            let raw = bands(&ring, rate);
            // The tallest of the last seconds is the top, so quiet music also dances.
            let top = raw.iter().copied().fold(0.0, f32::max);
            peak = top.max(peak * 0.995).max(QUIET);
            for i in 0..BARS {
                let goal = (raw[i] / peak).sqrt().min(1.0);
                let speed = if goal > now[i] { 0.7 } else { 0.28 };
                now[i] += (goal - now[i]) * speed;
                LEVELS[i].store(now[i].to_bits(), Ordering::Relaxed);
            }
            turn += 1;
            if turn.is_multiple_of(40) && output(&devices)?.1 != name {
                break;
            }
        }
        client.Stop()
    }
}

/// How strong each range is.
fn bands(samples: &[f32], rate: f32) -> [f32; BARS] {
    let n = samples.len();
    let window = |i: usize| 0.5 - 0.5 * (2.0 * PI * i as f32 / n as f32).cos();
    let mut re: Vec<f32> = samples
        .iter()
        .enumerate()
        .map(|(i, s)| s * window(i))
        .collect();
    let mut im = vec![0.0; n];
    fft(&mut re, &mut im);
    let bin = rate / n as f32;
    let mut out = [0.0f32; BARS];
    let mut from = 50.0f32;
    for (o, to) in out.iter_mut().zip(ENDS) {
        let a = ((from / bin).round() as usize).max(1);
        let b = ((to / bin).round() as usize).clamp(a + 1, n / 2);
        let power: f32 = (a..b).map(|k| re[k] * re[k] + im[k] * im[k]).sum();
        // Treble is always weaker: lift it.
        *o = (power / (b - a) as f32).sqrt() / n as f32 * (from / 50.0).sqrt() * 4.0;
        from = to;
    }
    out
}

/// In place; the length is a power of two.
fn fft(re: &mut [f32], im: &mut [f32]) {
    let n = re.len();
    let mut j = 0;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j |= bit;
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }
    let mut len = 2;
    while len <= n {
        let angle = -2.0 * PI / len as f32;
        for k in 0..len / 2 {
            let (s, c) = (angle * k as f32).sin_cos();
            for start in (0..n).step_by(len) {
                let (a, b) = (start + k, start + k + len / 2);
                let (x, y) = (re[b] * c - im[b] * s, re[b] * s + im[b] * c);
                (re[b], im[b]) = (re[a] - x, im[a] - y);
                re[a] += x;
                im[a] += y;
            }
        }
        len <<= 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What the bars do with the sound that is playing now.
    #[test]
    #[ignore = "precisa de som tocando"]
    fn watch_the_bars() {
        listen(true);
        for _ in 0..60 {
            std::thread::sleep(Duration::from_millis(50));
            println!("{:.2?}", levels());
        }
        listen(false);
    }

    #[test]
    fn each_tone_lifts_its_own_bar() {
        for (i, hz) in [95.0, 250.0, 700.0, 1800.0, 5000.0].into_iter().enumerate() {
            let tone: Vec<f32> = (0..SAMPLES)
                .map(|n| (2.0 * PI * hz * n as f32 / 48000.0).sin())
                .collect();
            let b = bands(&tone, 48000.0);
            let top = (0..BARS).max_by(|&x, &y| b[x].total_cmp(&b[y]));
            assert_eq!(top, Some(i), "{hz} Hz: {b:?}");
        }
    }
}
