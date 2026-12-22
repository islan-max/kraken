//! Icons in two colours, like the ones of the Explorer menu: the glyphs of the Windows icon font
//! cut in two, one part in the colour of the text and the other in the accent colour.

use windows::Win32::Foundation::E_FAIL;
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_FIGURE_BEGIN_FILLED, D2D1_FIGURE_END_CLOSED,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1_COMBINE_MODE_EXCLUDE, D2D1_COMBINE_MODE_INTERSECT, ID2D1Brush, ID2D1DeviceContext,
    ID2D1Factory, ID2D1PathGeometry,
};
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_FACE_TYPE_TRUETYPE, DWRITE_FONT_SIMULATIONS_NONE,
    DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT_NORMAL,
    DWRITE_GLYPH_OFFSET, DWriteCreateFactory, IDWriteFactory, IDWriteFontFace,
};
use windows::core::{HSTRING, Result, w};
use windows_numerics::Vector2;

/// The part of each glyph that gets the accent colour: a polygon in parts of its square, from
/// the top left. Glyphs that are not here keep one colour.
fn accent_part(c: char) -> &'static [(f32, f32)] {
    const ALL: [(f32, f32); 4] = [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)];
    match c {
        // Settings: the hub of the gear.
        '\u{E713}' => &[(0.28, 0.28), (0.72, 0.28), (0.72, 0.72), (0.28, 0.72)],
        // Palette: the paint.
        '\u{E790}' => &[
            (0.40, 0.16),
            (0.55, 0.16),
            (0.74, 0.24),
            (0.86, 0.38),
            (0.86, 0.68),
            (0.72, 0.82),
            (0.58, 0.82),
            (0.58, 0.67),
            (0.70, 0.55),
            (0.70, 0.45),
            (0.60, 0.37),
            (0.40, 0.30),
        ],
        // Bell: the clapper.
        '\u{EA8F}' => &[(0.3, 0.812), (0.7, 0.812), (0.7, 1.0), (0.3, 1.0)],
        // Keyboard: the keys.
        '\u{E765}' => &[(0.12, 0.25), (0.86, 0.25), (0.86, 0.72), (0.12, 0.72)],
        // Gauge: the needle.
        '\u{EC4A}' => &[
            (0.34, 0.62),
            (0.69, 0.18),
            (0.80, 0.18),
            (0.80, 0.24),
            (0.60, 0.82),
            (0.34, 0.82),
        ],
        // Window with a bar at the bottom: the bar.
        '\u{E90E}' => &[(0.0, 0.56), (1.0, 0.56), (1.0, 1.0), (0.0, 1.0)],
        // Information: the letter.
        '\u{E946}' => &[(0.38, 0.2), (0.56, 0.2), (0.56, 0.72), (0.38, 0.72)],
        // Windows: the one in front.
        '\u{E7C4}' => &[(0.25, 0.06), (1.0, 0.06), (1.0, 0.685), (0.25, 0.685)],
        // Pin: the head; the needle stays.
        '\u{E718}' => &[(0.0, 0.45), (0.55, 1.0), (1.0, 1.0), (1.0, 0.0), (0.0, 0.0)],
        // Unpin: the stroke across.
        '\u{E77A}' => &[
            (0.0, 0.0),
            (0.05, 0.0),
            (1.0, 0.95),
            (1.0, 1.0),
            (0.95, 1.0),
            (0.0, 0.05),
        ],
        // Folder: the flap.
        '\u{E838}' => &[
            (0.075, 0.80),
            (0.15, 0.36),
            (0.20, 0.305),
            (1.0, 0.305),
            (1.0, 1.0),
            (0.12, 1.0),
            (0.10, 0.86),
        ],
        // Shield: one half.
        '\u{EA18}' => &[(0.5, 0.0), (1.0, 0.0), (1.0, 1.0), (0.5, 1.0)],
        // Open: the arrow.
        '\u{E8A7}' => &[
            (0.49, 0.0),
            (1.0, 0.0),
            (1.0, 0.53),
            (0.80, 0.53),
            (0.50, 0.62),
            (0.40, 0.53),
        ],
        // Task manager: the pulse.
        '\u{E9D9}' => &[(0.12, 0.2), (0.88, 0.2), (0.88, 0.82), (0.12, 0.82)],
        // Restart: the arrow at the end of the circle.
        '\u{E72C}' => &[(0.6, 0.0), (1.0, 0.0), (1.0, 0.42), (0.6, 0.42)],
        // Close.
        '\u{E711}' => &ALL,
        // Copy: the sheet in front.
        '\u{E8C8}' => &[(0.36, 0.0), (1.0, 0.0), (1.0, 0.78), (0.36, 0.78)],
        // Pencil: the end.
        '\u{E70F}' => &[(0.535, 0.0), (1.0, 0.0), (1.0, 0.465)],
        // Move: the arrows to the sides.
        '\u{E7C2}' => &[
            (0.0, 0.27),
            (0.38, 0.27),
            (0.38, 0.46),
            (0.56, 0.46),
            (0.56, 0.27),
            (1.0, 0.27),
            (1.0, 0.67),
            (0.56, 0.67),
            (0.56, 0.47),
            (0.38, 0.47),
            (0.38, 0.67),
            (0.0, 0.67),
        ],
        // Hide: the stroke across.
        '\u{ED1A}' => &[
            (0.0, 0.0),
            (0.05, 0.0),
            (1.0, 0.95),
            (1.0, 1.0),
            (0.95, 1.0),
            (0.0, 0.05),
        ],
        // Picture: the sun and the hill.
        '\u{E91B}' => &[
            (0.2, 0.2),
            (0.8, 0.2),
            (0.86, 0.8),
            (0.82, 0.87),
            (0.18, 0.87),
            (0.14, 0.8),
        ],
        // Rename: the caret.
        '\u{E8AC}' => &[
            (0.48, 0.0),
            (0.84, 0.0),
            (0.84, 0.08),
            (0.72, 0.08),
            (0.72, 0.92),
            (0.84, 0.92),
            (0.84, 1.0),
            (0.48, 1.0),
            (0.48, 0.92),
            (0.59, 0.92),
            (0.59, 0.08),
            (0.48, 0.08),
        ],
        // Add: the bar that stands.
        '\u{E710}' => &[(0.42, 0.0), (0.52, 0.0), (0.52, 1.0), (0.42, 1.0)],
        // Sort: the arrow down.
        '\u{E8CB}' => &[
            (0.60, 0.0),
            (1.0, 0.0),
            (1.0, 1.0),
            (0.42, 1.0),
            (0.42, 0.5),
            (0.60, 0.5),
        ],
        // Search: the handle.
        '\u{E721}' => &[(0.30, 1.0), (1.0, 0.30), (1.0, 1.0)],
        _ => &[],
    }
}

/// A glyph centred on (0, 0), cut in its two parts.
pub struct Duo {
    base: ID2D1PathGeometry,
    accent: Option<ID2D1PathGeometry>,
}

impl Duo {
    /// Fills both parts; `thicken` adds that much to the lines.
    pub fn draw(
        &self,
        ctx: &ID2D1DeviceContext,
        base: &ID2D1Brush,
        accent: &ID2D1Brush,
        thicken: f32,
    ) {
        let parts = [(Some(&self.base), base), (self.accent.as_ref(), accent)];
        for (shape, brush) in parts {
            let Some(shape) = shape else { continue };
            unsafe {
                ctx.FillGeometry(shape, brush, None);
                if thicken > 0.0 {
                    ctx.DrawGeometry(shape, brush, thicken, None);
                }
            }
        }
    }
}

/// The fonts of Kraken's own icons (see [`crate::set`]): outline, and filled.
const OUTLINE: &[u8] = include_bytes!("../assets/kraken-icons.ttf");
const FILLED: &[u8] = include_bytes!("../assets/kraken-icons-fill.ttf");

/// A font that lives inside the program, opened from a copy kept next to the settings.
fn own_face(dw: &IDWriteFactory, bytes: &[u8], name: &str) -> Option<IDWriteFontFace> {
    let dir = std::path::PathBuf::from(std::env::var_os("LOCALAPPDATA")?)
        .join("Kraken")
        .join("fonts");
    let path = dir.join(name);
    if std::fs::read(&path).ok().as_deref() != Some(bytes) {
        std::fs::create_dir_all(&dir).ok()?;
        std::fs::write(&path, bytes).ok()?;
    }
    unsafe {
        let file = dw
            .CreateFontFileReference(&HSTRING::from(path.as_os_str()), None)
            .ok()?;
        dw.CreateFontFace(
            DWRITE_FONT_FACE_TYPE_TRUETYPE,
            &[Some(file)],
            0,
            DWRITE_FONT_SIMULATIONS_NONE,
        )
        .ok()
    }
}

/// The icon font of Windows 11, as shapes, and the icons of Kraken.
pub struct Glyphs {
    face: IDWriteFontFace,
    /// Outline and filled; without them everything falls back to the Windows font.
    own: Option<(IDWriteFontFace, IDWriteFontFace)>,
    factory: ID2D1Factory,
}

impl Glyphs {
    pub fn new(ctx: &ID2D1DeviceContext) -> Result<Self> {
        unsafe {
            let dw: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let mut fonts = None;
            dw.GetSystemFontCollection(&mut fonts, false)?;
            let fonts = fonts.ok_or(E_FAIL)?;
            let (mut at, mut found) = (0, false.into());
            fonts.FindFamilyName(w!("Segoe Fluent Icons"), &mut at, &mut found)?;
            let face = fonts
                .GetFontFamily(at)?
                .GetFirstMatchingFont(
                    DWRITE_FONT_WEIGHT_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    DWRITE_FONT_STYLE_NORMAL,
                )?
                .CreateFontFace()?;
            let own = own_face(&dw, OUTLINE, "kraken-icons.ttf").zip(own_face(
                &dw,
                FILLED,
                "kraken-icons-fill.ttf",
            ));
            Ok(Glyphs {
                face,
                own,
                factory: ctx.GetFactory()?,
            })
        }
    }

    pub fn cut(&self, c: char, size: f32) -> Result<Duo> {
        unsafe {
            // The characters of Kraken's icons name the font and the icon inside it.
            let (face, code) = match (&self.own, (c as u32).checked_sub(crate::set::FIRST)) {
                (Some((outline, filled)), Some(n)) if n < 2 * crate::set::FILL_AT => {
                    let (face, n) = match n.checked_sub(crate::set::FILL_AT) {
                        Some(n) => (filled, n),
                        None => (outline, n),
                    };
                    (face, 0xE000 + n)
                }
                _ => (&self.face, c as u32),
            };
            let mut index = 0u16;
            face.GetGlyphIndices(&code, 1, &mut index)?;
            let whole = self.factory.CreatePathGeometry()?;
            let sink = whole.Open()?;
            // The icons fill their square, standing on the base line.
            let centre = DWRITE_GLYPH_OFFSET {
                advanceOffset: -size / 2.0,
                ascenderOffset: -size / 2.0,
            };
            face.GetGlyphRunOutline(size, &index, None, Some(&centre), 1, false, false, &sink)?;
            sink.Close()?;

            let part = accent_part(c);
            if part.is_empty() {
                return Ok(Duo {
                    base: whole,
                    accent: None,
                });
            }
            let area = self.factory.CreatePathGeometry()?;
            let sink = area.Open()?;
            let at = |&(x, y): &(f32, f32)| Vector2 {
                x: (x - 0.5) * size,
                y: (y - 0.5) * size,
            };
            let points: Vec<Vector2> = part.iter().map(at).collect();
            sink.BeginFigure(points[0], D2D1_FIGURE_BEGIN_FILLED);
            sink.AddLines(&points[1..]);
            sink.EndFigure(D2D1_FIGURE_END_CLOSED);
            sink.Close()?;

            let keep = |mode| -> Result<ID2D1PathGeometry> {
                let out = self.factory.CreatePathGeometry()?;
                let sink = out.Open()?;
                // Finer than one pixel even on the densest screens.
                whole.CombineWithGeometry(&area, mode, None, 0.02, &sink)?;
                sink.Close()?;
                Ok(out)
            };
            Ok(Duo {
                base: keep(D2D1_COMBINE_MODE_EXCLUDE)?,
                accent: Some(keep(D2D1_COMBINE_MODE_INTERSECT)?),
            })
        }
    }
}

/// The colour, moved towards white (or black on the light theme) only as much as it takes to be
/// read over the glass. White stays white. The order of the channels does not matter much here:
/// BGR is expected.
pub fn readable(c: [u8; 3], light: bool) -> [u8; 3] {
    const ENOUGH: f32 = 4.5;
    let ground = if light { [238u8; 3] } else { [32u8; 3] };
    let goal = if light { 0.0 } else { 255.0 };
    let mut now = c;
    for step in 1..=20 {
        if contrast(now, ground) >= ENOUGH {
            break;
        }
        let t = step as f32 / 20.0;
        now = c.map(|v| (v as f32 + (goal - v as f32) * t).round() as u8);
    }
    now
}

/// How far apart two colours are to the eye, 1–21 (WCAG).
fn contrast(a: [u8; 3], b: [u8; 3]) -> f32 {
    let light = |c: [u8; 3]| {
        let [b, g, r] = c.map(|v| {
            let v = v as f32 / 255.0;
            if v <= 0.04045 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        });
        0.2126 * r + 0.7152 * g + 0.0722 * b
    };
    let (a, b) = (light(a), light(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_colours_that_disappear_change() {
        let (white, blue, night) = ([255; 3], [255, 200, 142], [90, 20, 10]);
        assert_eq!(readable(white, false), white);
        assert_eq!(readable(blue, false), blue);
        for light in [false, true] {
            for c in [white, blue, night, [0; 3], [120; 3]] {
                let ground = if light { [238; 3] } else { [32; 3] };
                assert!(contrast(readable(c, light), ground) >= 4.5);
            }
        }
    }
}
