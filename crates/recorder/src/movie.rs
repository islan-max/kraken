//! The video file: H.264 and AAC in an MP4, which every program opens. Windows turns the colours
//! and compresses, in the graphics card when it can.

use std::path::Path;

use kraken_core::win::WideStr;
use windows::Graphics::Capture::Direct3D11CaptureFrame;
use windows::Win32::Graphics::Direct3D11::{
    D3D11_BIND_RENDER_TARGET, D3D11_BIND_SHADER_RESOURCE, ID3D11Texture2D,
};
use windows::Win32::Media::MediaFoundation::*;
use windows::core::{GUID, Interface, Result};

use crate::screen::Screen;
use crate::sound::{CHANNELS, RATE};
use crate::{FPS, SECOND};

const AAC_BYTES: u32 = 24_000;
/// How many pictures may be on their way to the encoder. Past it, one is skipped.
const ON_THE_WAY: u32 = 12;

pub struct Movie {
    writer: IMFSinkWriter,
    video: u32,
    audio: Option<u32>,
    pictures: IMFVideoSampleAllocatorEx,
    /// The last picture that went in, kept to be repeated, and when it was.
    kept: Option<IMFSample>,
    last: i64,
}

fn attributes(n: u32) -> Result<IMFAttributes> {
    let mut a = None;
    unsafe { MFCreateAttributes(&mut a, n)? };
    Ok(a.unwrap())
}

fn pair(high: u32, low: u32) -> u64 {
    (high as u64) << 32 | low as u64
}

fn media(kind: &GUID, sub: &GUID) -> Result<IMFMediaType> {
    unsafe {
        let t = MFCreateMediaType()?;
        t.SetGUID(&MF_MT_MAJOR_TYPE, kind)?;
        t.SetGUID(&MF_MT_SUBTYPE, sub)?;
        Ok(t)
    }
}

fn picture_type(sub: &GUID, (w, h): (u32, u32)) -> Result<IMFMediaType> {
    let t = media(&MFMediaType_Video, sub)?;
    unsafe {
        t.SetUINT64(&MF_MT_FRAME_SIZE, pair(w, h))?;
        t.SetUINT64(&MF_MT_FRAME_RATE, pair(FPS as u32, 1))?;
        t.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, pair(1, 1))?;
        t.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
    }
    Ok(t)
}

fn sound_type(sub: &GUID, bytes: u32) -> Result<IMFMediaType> {
    let t = media(&MFMediaType_Audio, sub)?;
    unsafe {
        t.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16)?;
        t.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, RATE)?;
        t.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, CHANNELS)?;
        t.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, bytes)?;
    }
    Ok(t)
}

/// The smallest side that the encoders of the cards take: 128 on AMD, where a smaller one brings
/// the driver down with a division by zero (seen on a Radeon), and 145 on NVIDIA.
const CARD_SIDE: u32 = 160;

pub fn card_takes((w, h): (u32, u32)) -> bool {
    w.min(h) >= CARD_SIDE
}

/// Bits a second while things move: letters stay sharp with this, and a minute of a common
/// screen is about 65 MB. What stands still takes much less.
fn bits((w, h): (u32, u32)) -> u32 {
    let all = w as u64 * h as u64 * FPS as u64;
    (all * 7 / 100).clamp(2_000_000, 40_000_000) as u32
}

impl Movie {
    pub fn new(file: &Path, screen: &Screen, sound: bool, hardware: bool) -> Result<Self> {
        let size = screen.size();
        unsafe {
            let (mut token, mut manager) = (0, None);
            MFCreateDXGIDeviceManager(&mut token, &mut manager)?;
            let manager = manager.unwrap();
            manager.ResetDevice(&screen.device, token)?;

            let how = attributes(3)?;
            how.SetUnknown(&MF_SINK_WRITER_D3D_MANAGER, &manager)?;
            how.SetUINT32(&MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, hardware as u32)?;
            // The sound and the pictures come at the pace of the clock already.
            how.SetUINT32(&MF_SINK_WRITER_DISABLE_THROTTLING, 1)?;
            let name = WideStr::new(&file.to_string_lossy());
            let writer = MFCreateSinkWriterFromURL(name.pcwstr(), None, &how)?;

            let out = picture_type(&MFVideoFormat_H264, size)?;
            out.SetUINT32(&MF_MT_AVG_BITRATE, bits(size))?;
            out.SetUINT32(&MF_MT_MPEG2_PROFILE, eAVEncH264VProfile_High.0 as u32)?;
            out.SetUINT32(&MF_MT_YUV_MATRIX, MFVideoTransferMatrix_BT709.0 as u32)?;
            out.SetUINT32(&MF_MT_VIDEO_PRIMARIES, MFVideoPrimaries_BT709.0 as u32)?;
            out.SetUINT32(&MF_MT_TRANSFER_FUNCTION, MFVideoTransFunc_709.0 as u32)?;
            out.SetUINT32(&MF_MT_VIDEO_NOMINAL_RANGE, MFNominalRange_16_235.0 as u32)?;
            let video = writer.AddStream(&out)?;
            let input = picture_type(&MFVideoFormat_ARGB32, size)?;
            input.SetUINT32(&MF_MT_VIDEO_NOMINAL_RANGE, MFNominalRange_0_255.0 as u32)?;
            // Without this the encoder of the card spends twice what was asked.
            let pace = attributes(3)?;
            let mode = eAVEncCommonRateControlMode_PeakConstrainedVBR.0 as u32;
            pace.SetUINT32(&CODECAPI_AVEncCommonRateControlMode, mode)?;
            pace.SetUINT32(&CODECAPI_AVEncCommonMeanBitRate, bits(size))?;
            pace.SetUINT32(&CODECAPI_AVEncCommonMaxBitRate, bits(size) / 2 * 3)?;
            writer.SetInputMediaType(video, &input, &pace)?;

            let audio = if sound {
                let id = writer.AddStream(&sound_type(&MFAudioFormat_AAC, AAC_BYTES)?)?;
                let input = sound_type(&MFAudioFormat_PCM, RATE * CHANNELS * 2)?;
                input.SetUINT32(&MF_MT_AUDIO_BLOCK_ALIGNMENT, CHANNELS * 2)?;
                writer.SetInputMediaType(id, &input, None)?;
                Some(id)
            } else {
                None
            };

            let mut pictures = std::ptr::null_mut();
            MFCreateVideoSampleAllocatorEx(&IMFVideoSampleAllocatorEx::IID, &mut pictures)?;
            let pictures = IMFVideoSampleAllocatorEx::from_raw(pictures);
            pictures.SetDirectXManager(&manager)?;
            let what = attributes(1)?;
            let used = D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_SHADER_RESOURCE.0;
            what.SetUINT32(&MF_SA_D3D11_BINDFLAGS, used as u32)?;
            pictures.InitializeSampleAllocatorEx(3, ON_THE_WAY, &what, &input)?;

            writer.BeginWriting()?;
            Ok(Movie {
                writer,
                video,
                audio,
                pictures,
                kept: None,
                last: -1,
            })
        }
    }

    /// When the last picture was, from the first one.
    pub fn last(&self) -> i64 {
        self.last
    }

    pub fn picture(
        &mut self,
        screen: &Screen,
        from: &Direct3D11CaptureFrame,
        at: i64,
    ) -> Result<()> {
        // The encoder is behind: this one is lost, the next one may not be.
        let Ok(sample) = (unsafe { self.pictures.AllocateSample() }) else {
            return Ok(());
        };
        unsafe {
            let buffer = sample.GetBufferByIndex(0)?;
            let dxgi: IMFDXGIBuffer = buffer.cast()?;
            let mut to = std::ptr::null_mut();
            dxgi.GetResource(&ID3D11Texture2D::IID, &mut to)?;
            let to = ID3D11Texture2D::from_raw(to);
            screen.copy(from, &to, dxgi.GetSubresourceIndex()?)?;
            // Windows would take it for an empty one.
            buffer.SetCurrentLength(buffer.GetMaxLength()?)?;
        }
        self.write(&sample, at)?;
        self.kept = Some(sample);
        Ok(())
    }

    /// The last picture again, at another time.
    pub fn again(&mut self, at: i64) -> Result<()> {
        let Some(kept) = &self.kept else {
            return Ok(());
        };
        let sample = unsafe {
            let sample = MFCreateSample()?;
            sample.AddBuffer(&kept.GetBufferByIndex(0)?)?;
            sample
        };
        self.write(&sample, at)
    }

    fn write(&mut self, sample: &IMFSample, at: i64) -> Result<()> {
        // Two at the same time are not accepted.
        let at = at.max(self.last + 1);
        unsafe {
            sample.SetSampleTime(at)?;
            sample.SetSampleDuration(SECOND / FPS)?;
            self.writer.WriteSample(self.video, sample)?;
        }
        self.last = at;
        Ok(())
    }

    /// Sound, from the sample `first` on.
    pub fn sound(&mut self, first: i64, all: &[i16]) -> Result<()> {
        let Some(audio) = self.audio.filter(|_| !all.is_empty()) else {
            return Ok(());
        };
        let bytes = size_of_val(all) as u32;
        let time = |samples: i64| samples * SECOND / RATE as i64;
        unsafe {
            let buffer = MFCreateMemoryBuffer(bytes)?;
            let mut to = std::ptr::null_mut();
            buffer.Lock(&mut to, None, None)?;
            std::ptr::copy_nonoverlapping(all.as_ptr().cast::<u8>(), to, bytes as usize);
            buffer.Unlock()?;
            buffer.SetCurrentLength(bytes)?;
            let sample = MFCreateSample()?;
            sample.AddBuffer(&buffer)?;
            sample.SetSampleTime(time(first))?;
            sample.SetSampleDuration(time(all.len() as i64 / CHANNELS as i64))?;
            self.writer.WriteSample(audio, &sample)
        }
    }

    pub fn finish(self) -> Result<()> {
        unsafe { self.writer.Finalize() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_big_screen_gets_more_bits_up_to_a_limit() {
        assert_eq!(bits((300, 200)), 2_000_000);
        assert_eq!(bits((1920, 1080)), 8_709_120);
        assert_eq!(bits((7680, 4320)), 40_000_000);
    }
}
