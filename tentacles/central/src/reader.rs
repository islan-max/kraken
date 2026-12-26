//! Reads the text of a picture, with the reader that Windows has inside (nothing leaves the PC).

use windows::Graphics::Imaging::{BitmapAlphaMode, BitmapPixelFormat, SoftwareBitmap};
use windows::Media::Ocr::OcrEngine;
use windows::Storage::Streams::DataWriter;
use windows::core::Result;

/// The largest side of a picture that can be read.
pub fn most() -> u32 {
    OcrEngine::MaxImageDimension().unwrap_or(2600)
}

/// The text of BGRA pixels, a line for each line. `None` when there is none, or Windows has no
/// reader for the languages of this person.
pub fn read(w: u32, h: u32, px: &[u8]) -> Option<String> {
    (|| -> Result<String> {
        let engine = OcrEngine::TryCreateFromUserProfileLanguages()?;
        let bytes = DataWriter::new()?;
        bytes.WriteBytes(px)?;
        let picture = SoftwareBitmap::CreateCopyWithAlphaFromBuffer(
            &bytes.DetachBuffer()?,
            BitmapPixelFormat::Bgra8,
            w as i32,
            h as i32,
            BitmapAlphaMode::Ignore,
        )?;
        let mut out = String::new();
        for line in engine.RecognizeAsync(&picture)?.join()?.Lines()? {
            if !out.is_empty() {
                out.push_str("\r\n");
            }
            out.push_str(&line.Text()?.to_string_lossy());
        }
        Ok(out)
    })()
    .ok()
    .filter(|t| !t.trim().is_empty())
}
