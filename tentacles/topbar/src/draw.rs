//! Draws the bar: the Windows symbol and the app in front on the left, the status on the right.

use kraken_core::win::WideStr;
use kraken_dock::duo::{Duo, Glyphs, readable};
use kraken_dock::gpu::{self, Gpu, WindowTarget, color, rect, solid};
use windows::Win32::Graphics::Direct2D::Common::D2D1_GRADIENT_STOP;
use windows::Win32::Graphics::Direct2D::{
    D2D1_ANTIALIAS_MODE_ALIASED, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE, D2D1_DRAW_TEXT_OPTIONS_CLIP,
    D2D1_ELLIPSE, D2D1_EXTEND_MODE_CLAMP, D2D1_GAMMA_2_2, D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES,
    D2D1_ROUNDED_RECT, D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE, ID2D1DeviceContext, ID2D1RenderTarget,
};
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL,
    DWRITE_FONT_WEIGHT, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_WEIGHT_SEMI_BOLD,
    DWRITE_PARAGRAPH_ALIGNMENT_CENTER, DWRITE_TEXT_METRICS, DWRITE_WORD_WRAPPING_NO_WRAP,
    DWriteCreateFactory, IDWriteFactory, IDWriteTextFormat, IDWriteTextLayout,
};
use windows::core::Result;
use windows_numerics::{Matrix3x2, Vector2};

use crate::alerts::{self, Tone};
use crate::status::{Battery, Bluetooth, Network, Output, Volume};

/// Colour of the text on each side, 0 (white) to 1 (dark), and whether there are windows under
/// the whole bar or the wallpaper shows.
#[derive(Clone, Copy)]
pub struct Ground {
    pub ink: [f32; 2],
    pub wallpaper: bool,
}

/// Sizes at 100%.
pub const HEIGHT: f32 = 32.0;
const TEXT: f32 = 13.0;
const ICON: f32 = 14.5;
/// Space inside a piece, on each side, and between the icon and its text.
const INSET: f32 = 8.0;
const GAP: f32 = 5.0;
/// From the edge of the screen to the first piece.
const EDGE: f32 = 6.0;
const HOVER_RADIUS: f32 = 6.0;
/// One square of the Windows symbol and the space between them.
const PANE: f32 = 7.0;
const PANE_GAP: f32 = 1.0;
/// Over the bare wallpaper: just enough shade for the text, gone at the bottom.
const SHADE: f32 = 0.3;

/// The pieces of the bar.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Part {
    Symbol,
    App,
    Bluetooth,
    Network,
    Volume,
    Screen,
    Battery,
    Clock,
    /// The charge of the headset that sounds now, next to the volume.
    Headset,
    /// The small notices, which only show while they are true.
    Alert,
}

impl Part {
    /// The ones that do something when clicked.
    pub fn clickable(self) -> bool {
        !matches!(self, Part::App | Part::Clock | Part::Alert | Part::Headset)
    }
}

/// Where a piece ended up, in pixels of the window, and how lit it is (0–1).
pub struct Spot {
    pub part: Part,
    pub x: f32,
    pub w: f32,
    pub lit: f32,
}

/// What to show now.
pub struct View<'a> {
    pub app: &'a str,
    pub bluetooth: Bluetooth,
    pub network: Network,
    pub volume: Option<Volume>,
    pub headset: Option<u8>,
    pub alerts: alerts::Set,
    pub battery: Option<Battery>,
    pub day: &'a str,
    pub time: &'a str,
    /// 1: the clock is in the corner; 0: the island has it.
    pub clock: f32,
}

pub struct Canvas {
    win: WindowTarget,
    ctx: ID2D1DeviceContext,
    dw: IDWriteFactory,
    plain: IDWriteTextFormat,
    strong: IDWriteTextFormat,
    glyphs: Glyphs,
    scale: f32,
}

/// One icon: the whole shape faint behind (how far it goes) and the part that counts.
type Glyph = (Option<char>, char);

fn network_icon(n: Network) -> Glyph {
    const WHOLE: char = '\u{E701}';
    match n {
        Network::Off => (None, '\u{F384}'),
        Network::NoInternet => (None, '\u{EB5E}'),
        Network::Cable => (None, '\u{E839}'),
        Network::Wifi(4) => (None, WHOLE),
        Network::Wifi(n) => (
            Some(WHOLE),
            ['\u{E872}', '\u{E872}', '\u{E873}', '\u{E874}'][n as usize % 4],
        ),
    }
}

fn volume_icon(v: Volume) -> Glyph {
    const WHOLE: char = '\u{E995}';
    match (v.level * 100.0).round() as u32 {
        _ if v.muted => (None, '\u{E74F}'),
        _ if v.output == Output::Headphones => (None, '\u{E7F6}'),
        _ if v.output == Output::Screen => (None, '\u{E7F4}'),
        0 => (Some(WHOLE), '\u{E992}'),
        1..=33 => (Some(WHOLE), '\u{E993}'),
        34..=66 => (Some(WHOLE), '\u{E994}'),
        _ => (None, WHOLE),
    }
}

/// Windows has one picture for each tenth.
fn battery_icon(b: Battery) -> char {
    let tenth = (b.percent as u32 + 5) / 10;
    let code = match (b.plugged, tenth.min(10)) {
        (false, 10) => 0xE83F,
        (false, n) => 0xE850 + n,
        (true, 10) => 0xEA93,
        (true, 9) => 0xE83E,
        (true, n) => 0xE85A + n,
    };
    char::from_u32(code).unwrap_or('\u{E83F}')
}

impl Canvas {
    pub fn new(
        gpu: &Gpu,
        hwnd: windows::Win32::Foundation::HWND,
        (w, h): (u32, u32),
        scale: f32,
    ) -> Result<Self> {
        unsafe {
            let ctx = gpu::context(gpu)?;
            // The window is see-through: coloured text edges would look dirty.
            ctx.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            let dw: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let make = |weight: DWRITE_FONT_WEIGHT| -> Result<IDWriteTextFormat> {
                let f = dw.CreateTextFormat(
                    WideStr::new("Segoe UI Variable Text").pcwstr(),
                    None,
                    weight,
                    DWRITE_FONT_STYLE_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    TEXT * scale,
                    WideStr::new("pt-BR").pcwstr(),
                )?;
                f.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
                f.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
                Ok(f)
            };
            Ok(Canvas {
                win: WindowTarget::new(gpu, hwnd, w, h)?,
                glyphs: Glyphs::new(&ctx)?,
                plain: make(DWRITE_FONT_WEIGHT_NORMAL)?,
                strong: make(DWRITE_FONT_WEIGHT_SEMI_BOLD)?,
                dw,
                ctx,
                scale,
            })
        }
    }

    fn text(&self, s: &str, strong: bool, h: f32) -> Result<(IDWriteTextLayout, f32)> {
        let wide: Vec<u16> = s.encode_utf16().collect();
        let format = if strong { &self.strong } else { &self.plain };
        unsafe {
            let l = self.dw.CreateTextLayout(&wide, format, 4000.0, h)?;
            let mut m = DWRITE_TEXT_METRICS::default();
            l.GetMetrics(&mut m)?;
            Ok((l, m.widthIncludingTrailingWhitespace.ceil()))
        }
    }

    /// Draws everything and says where each piece is. `old` keeps how lit each one was.
    pub fn draw(
        &mut self,
        (w, h): (f32, f32),
        v: &View,
        ground: Ground,
        accent: [u8; 3],
        old: &[Spot],
    ) -> Result<Vec<Spot>> {
        let u = self.scale;
        let lit = |part: Part| old.iter().find(|s| s.part == part).map_or(0.0, |s| s.lit);
        // Right to left, so that the clock stays in the corner.
        let mut right: Vec<(Part, Option<Glyph>, Option<String>)> =
            vec![(Part::Clock, None, Some(format!("{}   {}", v.day, v.time)))];
        if let Some(b) = v.battery {
            right.push((Part::Battery, Some((None, battery_icon(b))), None));
        }
        right.push((Part::Screen, Some((None, '\u{E706}')), None));
        if let Some(vol) = v.volume {
            // Right to left: the charge goes after the symbol, on its right.
            if let Some(c) = v.headset {
                right.push((Part::Headset, None, Some(c.to_string())));
            }
            right.push((Part::Volume, Some(volume_icon(vol)), None));
        }
        right.push((Part::Network, Some(network_icon(v.network)), None));
        const BLUETOOTH: char = '\u{E702}';
        match v.bluetooth {
            Bluetooth::Missing => {}
            // Off: only its faint shape.
            Bluetooth::Off => right.push((Part::Bluetooth, Some((Some(BLUETOOTH), ' ')), None)),
            _ => right.push((Part::Bluetooth, Some((None, BLUETOOTH)), None)),
        }
        // Then the notices, one tone for each, in the same order.
        let mut tones = Vec::new();
        let (shown, hidden) = v.alerts.visible();
        for k in shown {
            right.push((Part::Alert, Some((None, k.glyph())), None));
            tones.push(k.tone());
        }
        if hidden > 0 {
            right.push((Part::Alert, None, Some(format!("+{hidden}"))));
            tones.push(Tone::Plain);
        }
        let mut tones = tones.into_iter();

        struct Piece {
            icon: Option<(Option<Duo>, Duo)>,
            text: Option<IDWriteTextLayout>,
            tone: Tone,
        }
        let (mut spots, mut pieces) = (Vec::new(), Vec::new());
        let mut x = w - EDGE * u;
        for (part, icon, text) in right {
            let text = text.map(|t| self.text(&t, false, h)).transpose()?;
            let mut pw = 2.0 * INSET * u;
            if icon.is_some() {
                pw += ICON * u;
            }
            if let Some((_, tw)) = &text {
                pw += tw + if icon.is_some() { GAP * u } else { 0.0 };
            }
            if part == Part::Clock {
                pw *= v.clock;
            }
            x -= pw;
            spots.push(Spot {
                part,
                x,
                w: pw,
                lit: lit(part),
            });
            let cut = |c: char| self.glyphs.cut(c, ICON * u);
            let tone = match part {
                Part::Alert => tones.next().unwrap_or(Tone::Plain),
                Part::Headset => match v.headset {
                    Some(0..=10) => Tone::Problem,
                    Some(11..=20) => Tone::Attention,
                    _ => Tone::Plain,
                },
                _ => Tone::Plain,
            };
            pieces.push(Piece {
                tone,
                icon: match icon {
                    Some((behind, c)) => Some((behind.map(cut).transpose()?, cut(c)?)),
                    None => None,
                },
                text: text.map(|t| t.0),
            });
        }
        // Whole pixels, or its straight edges blur.
        let pane = (PANE * u).round();
        let between = (PANE_GAP * u).round().max(1.0);
        let art = 2.0 * pane + between;
        let symbol = Spot {
            part: Part::Symbol,
            x: EDGE * u,
            w: art + 2.0 * INSET * u,
            lit: lit(Part::Symbol),
        };
        let name = self.text(v.app, true, h)?;
        let app = Spot {
            part: Part::App,
            x: symbol.x + symbol.w,
            w: name.1 + 2.0 * INSET * u,
            lit: 0.0,
        };

        let ctx = self.ctx.clone();
        self.win.frame(&ctx, w as u32, h as u32, || unsafe {
            ctx.Clear(Some(&color([0, 0, 0], 0.0)));
            let colour = |dark: f32| [(255.0 + (20.0 - 255.0) * dark) as u8; 3];
            let [left, right] = ground.ink.map(colour);
            if ground.wallpaper {
                let mean = (ground.ink[0] + ground.ink[1]) / 2.0;
                let shade = [if mean > 0.5 { 255u8 } else { 0 }; 3];
                let stops = [(0.0, SHADE), (1.0, 0.0)].map(|(position, a)| D2D1_GRADIENT_STOP {
                    position,
                    color: color(shade, a),
                });
                let target: &ID2D1RenderTarget = &ctx;
                let stops = target.CreateGradientStopCollection(
                    &stops,
                    D2D1_GAMMA_2_2,
                    D2D1_EXTEND_MODE_CLAMP,
                )?;
                let down = ctx.CreateLinearGradientBrush(
                    &D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                        startPoint: Vector2 { x: 0.0, y: 0.0 },
                        endPoint: Vector2 { x: 0.0, y: h },
                    },
                    None,
                    &stops,
                )?;
                ctx.FillRectangle(&rect(0.0, 0.0, w, h), &down);
            }
            let main = solid(&ctx, right, 0.95)?;
            let faint = solid(&ctx, right, 0.3)?;
            let main_left = solid(&ctx, left, 0.95)?;
            let dot = solid(&ctx, readable(accent, ground.ink[1] > 0.5), 1.0)?;
            // Orange for something to look at and red for something wrong (blue, green, red), readable on any bar.
            let on_light = ground.ink[1] > 0.5;
            let attention = solid(&ctx, readable([94, 181, 255], on_light), 0.95)?;
            let problem = solid(&ctx, readable([118, 125, 255], on_light), 0.95)?;
            for s in spots.iter().chain([&symbol]).filter(|s| s.lit > 0.0) {
                let r = D2D1_ROUNDED_RECT {
                    rect: rect(s.x, 2.0 * u, s.w, h - 4.0 * u),
                    radiusX: HOVER_RADIUS * u,
                    radiusY: HOVER_RADIUS * u,
                };
                let ink = if s.part == Part::Symbol { left } else { right };
                ctx.FillRoundedRectangle(&r, &solid(&ctx, ink, 0.13 * s.lit)?);
            }
            for (s, p) in spots.iter().zip(&pieces) {
                let mut x = s.x + INSET * u;
                if let Some((behind, icon)) = &p.icon {
                    let at = Vector2 {
                        x: (x + ICON * u / 2.0).round(),
                        y: (h / 2.0).round(),
                    };
                    ctx.SetTransform(&Matrix3x2::translation(at.x, at.y));
                    if let Some(b) = behind {
                        b.draw(&ctx, &faint, &faint, 0.0);
                    }
                    let brush = match p.tone {
                        Tone::Plain => &main,
                        Tone::Attention => &attention,
                        Tone::Problem => &problem,
                    };
                    icon.draw(&ctx, brush, brush, 0.25 * u);
                    if s.part == Part::Bluetooth && v.bluetooth == Bluetooth::Connected {
                        let at = Vector2 {
                            x: ICON * u * 0.42,
                            y: ICON * u * 0.36,
                        };
                        let r = 1.7 * u;
                        let e = D2D1_ELLIPSE {
                            point: at,
                            radiusX: r,
                            radiusY: r,
                        };
                        ctx.FillEllipse(&e, &dot);
                    }
                    ctx.SetTransform(&Matrix3x2::identity());
                    x += (ICON + GAP) * u;
                }
                if let Some(t) = &p.text {
                    let at = Vector2 {
                        x: x.round(),
                        y: 0.0,
                    };
                    if s.part == Part::Clock {
                        // It slides in from the edge of the screen, and fades.
                        let seen = ((v.clock - 0.4) / 0.6).clamp(0.0, 1.0);
                        let ink = solid(&ctx, right, 0.95 * seen)?;
                        ctx.DrawTextLayout(at, t, &ink, D2D1_DRAW_TEXT_OPTIONS_CLIP);
                    } else {
                        ctx.DrawTextLayout(at, t, &main, D2D1_DRAW_TEXT_OPTIONS_CLIP);
                    }
                }
            }
            let at = Vector2 {
                x: (app.x + INSET * u).round(),
                y: 0.0,
            };
            ctx.DrawTextLayout(at, &name.0, &main_left, D2D1_DRAW_TEXT_OPTIONS_CLIP);

            ctx.SetAntialiasMode(D2D1_ANTIALIAS_MODE_ALIASED);
            let x = (symbol.x + INSET * u).round();
            let y = ((h - art) / 2.0).round();
            let step = pane + between;
            for (i, j) in [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0)] {
                ctx.FillRectangle(&rect(x + i * step, y + j * step, pane, pane), &main_left);
            }
            ctx.SetAntialiasMode(D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
            Ok(())
        })?;
        spots.push(app);
        spots.push(symbol);
        Ok(spots)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_level_has_its_picture() {
        let b = |percent, plugged| battery_icon(Battery { percent, plugged }) as u32;
        assert_eq!(
            (b(0, false), b(75, false), b(100, false)),
            (0xE850, 0xE858, 0xE83F)
        );
        assert_eq!(
            (b(0, true), b(90, true), b(100, true)),
            (0xE85A, 0xE83E, 0xEA93)
        );
        let v = |level, muted| {
            volume_icon(Volume {
                level,
                muted,
                output: Output::Speakers,
            })
            .1
        };
        assert_eq!(
            (v(0.0, false), v(0.5, false), v(1.0, false)),
            ('\u{E992}', '\u{E994}', '\u{E995}')
        );
        assert_eq!(v(1.0, true), '\u{E74F}');
    }
}
