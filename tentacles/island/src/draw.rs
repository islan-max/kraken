//! Draws the island. Everything here is in units of 100%; the scale of the screen comes in once,
//! at the start of the frame.

use std::collections::HashMap;
use std::f32::consts::PI;
use std::mem::ManuallyDrop;

use kraken_core::win::WideStr;
use kraken_dock::duo::{Duo, Glyphs};
use kraken_dock::gpu::{self, Gpu, WindowTarget, color, rect, solid};
use kraken_topbar::alerts::Tone;
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Direct2D::Common::{
    D2D_RECT_F, D2D_SIZE_F, D2D1_FIGURE_BEGIN_HOLLOW, D2D1_FIGURE_END_OPEN, D2D1_GRADIENT_STOP,
};
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::core::{Interface, Result};
use windows_numerics::{Matrix3x2, Vector2};

use crate::hardware::Load;
use crate::media::{Cover, Media};
use crate::notes::Note;
use crate::senses::Copied;
use crate::timer::{self, Timer};
use crate::weather::Weather;
use crate::{Alert, Bubble, Page, Scene, wave};

/// Room for the biggest page and its shadow.
pub const WIDTH: f32 = 420.0;
pub const HEIGHT: f32 = 200.0;
/// From the top of the screen to the island, inside the bar.
pub const TOP: f32 = 3.0;
/// At rest.
pub const REST: f32 = 26.0;
/// Between the island and the bubble beside it.
pub const BESIDE: f32 = 6.0;
const SHADOW: f32 = 12.0;
/// How much of the colour of the cover the pill of the music takes.
const TINT: f32 = 0.5;

const BLACK: [u8; 3] = [13, 11, 11];
const WHITE: [u8; 3] = [255; 3];
const GREY: [u8; 3] = [160, 154, 154];
pub const GREEN: [u8; 3] = [123, 209, 79];
const RED: [u8; 3] = [74, 70, 240];
const AMBER: [u8; 3] = [60, 170, 245];
/// The colours of the calls and of the timer; provisional until they are chosen.
const WHATSAPP: [u8; 3] = [85, 168, 31];
const PURPLE: [u8; 3] = [255, 77, 124];
const PURPLE_DARK: [u8; 3] = [150, 40, 70];
/// Instagram, from left to right.
const INSTAGRAM: [[u8; 3]; 4] = [
    [41, 133, 245],
    [123, 42, 221],
    [175, 52, 129],
    [212, 91, 81],
];
/// My voice, and the others'.
const MINE: [u8; 3] = [245, 196, 127];
const OTHERS: [u8; 3] = GREEN;

/// What can be clicked.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Act {
    Toggle,
    Next,
    Previous,
    Shuffle,
    Repeat,
    /// Where the sound comes out.
    Output,
    TimerToggle,
    TimerLap,
    TimerEnd,
    Seek,
    OpenApp,
    /// The button of an alert.
    Alert,
    Mute,
    Page(usize),
}

pub struct Hit {
    pub act: Act,
    pub at: D2D_RECT_F,
}

/// Width, height and corner.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Shape {
    pub w: f32,
    pub h: f32,
    pub r: f32,
}

pub fn shape(s: &Scene) -> Shape {
    let pill = |w: f32, h: f32| Shape { w, h, r: h / 2.0 };
    let card = |w: f32, h: f32| Shape { w, h, r: 28.0 };
    match s {
        Scene::Idle => pill(104.0, REST),
        Scene::Music => pill(156.0, REST),
        Scene::Call => pill(136.0, REST),
        Scene::Timer(false) => pill(116.0, REST),
        Scene::Timer(true) => card(300.0, 124.0),
        Scene::Alert(a) => match a {
            Alert::Volume { .. } | Alert::Brightness(_) => pill(256.0, 54.0),
            Alert::Copied(_) | Alert::Saved(_) => pill(290.0, 54.0),
            Alert::Message(_) => pill(346.0, 54.0),
            Alert::Device { .. } => pill(250.0, 36.0),
            Alert::Power { plugged: true, .. } => pill(236.0, 54.0),
            Alert::Caps(_)
            | Alert::Mic(_)
            | Alert::Power { .. }
            | Alert::Low(_)
            | Alert::Notice { .. } => pill(210.0, 36.0),
        },
        // All the same, so that the mouse stays inside when the page changes.
        Scene::Open(_) => card(346.0, 176.0),
    }
}

/// Everything the pictures need.
pub struct View<'a> {
    pub time: &'a str,
    /// Day of the week (0 = Sunday), day, month (1–12), year.
    pub date: (u32, u32, u32, i32),
    pub weather: Option<&'a Weather>,
    pub media: Option<&'a Media>,
    pub app: &'a str,
    pub bars: [f32; wave::BARS],
    pub load: Load,
    /// Mine and the others'.
    pub voices: (f32, f32),
    pub muted: bool,
    /// The colour of Windows, for when there is no cover.
    pub accent: [u8; 3],
    /// 0–1, back and forth.
    pub pulse: f32,
    /// The device that the sound comes out of.
    pub device: &'a str,
    /// The app that uses the microphone and for how many seconds, while there is a call.
    pub call: Option<(&'a str, u64)>,
    pub timer: Option<&'a Timer>,
    /// Seconds since the island started: what the lines that walk and the waves go by.
    pub secs: f32,
    pub lit: &'a HashMap<Act, f32>,
}

impl View<'_> {
    fn colour(&self) -> [u8; 3] {
        let cover = self.media.and_then(|m| m.cover.as_ref());
        cover.map_or(self.accent, |c| c.colour)
    }
}

/// One frame of the island.
pub struct Frame<'a> {
    pub shape: Shape,
    /// The scene that is there and how visible it is, after the one that is leaving.
    pub scenes: [(&'a Scene, f32); 2],
    pub bubble: Option<(Bubble, f32)>,
    /// 0 at rest inside the bar, 1 over the windows.
    pub lifted: f32,
    pub opacity: f32,
}

#[derive(Clone, Copy)]
enum Side {
    Left,
    Middle,
    Right,
}

const PLAIN: i32 = 400;
const STRONG: i32 = 600;

pub struct Canvas {
    win: Option<WindowTarget>,
    ctx: ID2D1DeviceContext,
    dw: IDWriteFactory,
    glyphs: Glyphs,
    formats: HashMap<(u32, i32, u8, bool), IDWriteTextFormat>,
    cuts: HashMap<(char, u32), Duo>,
    /// Pictures on the card, by what they show.
    pictures: HashMap<u64, ID2D1Bitmap1>,
    scale: f32,
}

impl Canvas {
    pub fn new(gpu: &Gpu, hwnd: Option<HWND>, scale: f32) -> Result<Self> {
        unsafe {
            let ctx = gpu::context(gpu)?;
            ctx.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            let size = |v: f32| (v * scale).round() as u32;
            let win = hwnd.map(|h| WindowTarget::new(gpu, h, size(WIDTH), size(HEIGHT)));
            let win = win.transpose()?;
            Ok(Canvas {
                win,
                dw: DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?,
                glyphs: Glyphs::new(&ctx)?,
                ctx,
                formats: HashMap::new(),
                cuts: HashMap::new(),
                pictures: HashMap::new(),
                scale,
            })
        }
    }

    pub fn draw(&mut self, f: &Frame, v: &View) -> Result<Vec<Hit>> {
        let Some(mut win) = self.win.take() else {
            return Ok(Vec::new());
        };
        let ctx = self.ctx.clone();
        let size = |v: f32| (v * self.scale).round() as u32;
        let (w, h) = (size(WIDTH), size(HEIGHT));
        let mut hits = Vec::new();
        let drawn = win.frame(&ctx, w, h, || {
            hits = self.paint(f, v)?;
            Ok(())
        });
        self.win = Some(win);
        drawn.map(|_| hits)
    }

    /// Draws one frame to memory: premultiplied BGRA pixels and their size.
    pub fn picture(&mut self, f: &Frame, v: &View) -> Result<(u32, u32, Vec<u8>)> {
        use windows::Win32::Graphics::Direct2D::Common::D2D_SIZE_U;
        unsafe {
            let size = D2D_SIZE_U {
                width: (WIDTH * self.scale).round() as u32,
                height: (HEIGHT * self.scale).round() as u32,
            };
            let ctx = self.ctx.clone();
            let props = gpu::bitmap_props(D2D1_BITMAP_OPTIONS_TARGET);
            let target = ctx.CreateBitmap(size, None, 0, &props)?;
            ctx.SetTarget(&target);
            ctx.BeginDraw();
            let drawn = self.paint(f, v);
            ctx.EndDraw(None, None)?;
            ctx.SetTarget(None);
            drawn?;
            let options = D2D1_BITMAP_OPTIONS_CPU_READ | D2D1_BITMAP_OPTIONS_CANNOT_DRAW;
            let read = ctx.CreateBitmap(size, None, 0, &gpu::bitmap_props(options))?;
            read.CopyFromBitmap(None, &target, None)?;
            let map = read.Map(D2D1_MAP_OPTIONS_READ)?;
            let row = size.width as usize * 4;
            let mut px = Vec::with_capacity(row * size.height as usize);
            for y in 0..size.height as usize {
                let at = map.bits.add(y * map.pitch as usize);
                px.extend_from_slice(std::slice::from_raw_parts(at, row));
            }
            read.Unmap()?;
            Ok((size.width, size.height, px))
        }
    }

    fn paint(&mut self, f: &Frame, v: &View) -> Result<Vec<Hit>> {
        let ctx = self.ctx.clone();
        let mut hits = Vec::new();
        unsafe {
            ctx.Clear(Some(&color([0; 3], 0.0)));
            if f.opacity <= 0.0 {
                return Ok(hits);
            }
            let s = f.shape;
            let left = (WIDTH - s.w) / 2.0;
            // A bubble at rest is pulled out of the island.
            if let Some((b, t)) = f.bubble {
                let x = left + s.w + BESIDE * t - REST * (1.0 - t);
                self.place(0.0, 0.0);
                let shape = rounded(x, TOP, REST, REST, REST / 2.0);
                ctx.FillRoundedRectangle(&shape, &solid(&ctx, BLACK, f.opacity * t)?);
                self.place(x, TOP);
                self.bubble(b, v, f.opacity * t)?;
            }
            self.place(left, TOP);
            if f.lifted > 0.0 {
                // Soft rings, one over the other: a shadow without any effect to pay for.
                for i in (1..=SHADOW as i32).rev() {
                    let i = i as f32;
                    let a = 0.028 * (1.0 - i / (SHADOW + 1.0)) * f.lifted * f.opacity;
                    let r = rounded(-i, -i + 3.0, s.w + 2.0 * i, s.h + 2.0 * i, s.r + i);
                    ctx.FillRoundedRectangle(&r, &solid(&ctx, [0; 3], a)?);
                }
            }
            let body = rounded(0.0, 0.0, s.w, s.h, s.r);
            // What asks for a colour paints over the black, as visible as its scene.
            for (scene, a) in f.scenes.iter().filter(|(_, a)| *a > 0.01) {
                self.ground(scene, v, &body, a * f.opacity)?;
            }
            // Over something as dark as the island, its edge can still be seen.
            let edge = rounded(0.4, 0.4, s.w - 0.8, s.h - 0.8, s.r);
            let line = solid(&ctx, WHITE, 0.07 * f.opacity)?;
            ctx.DrawRoundedRectangle(&edge, &line, 0.8, None);

            let factory: ID2D1Factory = ctx.GetFactory()?;
            let mask: ID2D1Geometry = factory.CreateRoundedRectangleGeometry(&body)?.cast()?;
            for (i, (scene, a)) in f.scenes.iter().enumerate() {
                if *a <= 0.01 {
                    continue;
                }
                let goal = shape(scene);
                // Each scene keeps its own size and stays in the middle while the island grows.
                let at = (left + (s.w - goal.w) / 2.0, TOP + (s.h - goal.h) / 2.0);
                self.place(left, TOP);
                let mut layer = D2D1_LAYER_PARAMETERS1 {
                    contentBounds: rect(0.0, 0.0, s.w, s.h),
                    geometricMask: ManuallyDrop::new(Some(mask.clone())),
                    maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                    maskTransform: Matrix3x2::identity(),
                    opacity: a * f.opacity,
                    opacityBrush: ManuallyDrop::new(None),
                    layerOptions: D2D1_LAYER_OPTIONS1_NONE,
                };
                ctx.PushLayer(&layer, None);
                self.place(at.0, at.1);
                // Each one grows into its place, or shrinks a little as it leaves.
                let k = 0.92 + 0.08 * a;
                let (cx, cy) = (goal.w / 2.0 * self.scale, goal.h / 2.0 * self.scale);
                let mut now = Matrix3x2::identity();
                ctx.GetTransform(&mut now);
                let grow = Matrix3x2 {
                    m11: k,
                    m12: 0.0,
                    m21: 0.0,
                    m22: k,
                    m31: cx * (1.0 - k),
                    m32: cy * (1.0 - k),
                };
                ctx.SetTransform(&(grow * now));
                let mut mine = Vec::new();
                let drawn = self.scene(scene, v, goal, &mut mine);
                ctx.PopLayer();
                ManuallyDrop::drop(&mut layer.geometricMask);
                drawn?;
                // Only the scene that stays can be clicked.
                if i == 1 {
                    hits = mine
                        .into_iter()
                        .map(|h| Hit {
                            act: h.act,
                            at: D2D_RECT_F {
                                left: h.at.left + at.0,
                                top: h.at.top + at.1,
                                right: h.at.right + at.0,
                                bottom: h.at.bottom + at.1,
                            },
                        })
                        .collect();
                }
            }
            ctx.SetTransform(&Matrix3x2::identity());
        }
        Ok(hits)
    }

    /// (0, 0) is here from now on.
    fn place(&self, x: f32, y: f32) {
        let s = self.scale;
        let m = Matrix3x2 {
            m11: s,
            m12: 0.0,
            m21: 0.0,
            m22: s,
            m31: (x * s).round(),
            m32: (y * s).round(),
        };
        unsafe { self.ctx.SetTransform(&m) };
    }

    fn format(
        &mut self,
        size: f32,
        weight: i32,
        side: Side,
        emoji: bool,
    ) -> Result<IDWriteTextFormat> {
        let key = ((size * 10.0) as u32, weight, side as u8, emoji);
        if let Some(f) = self.formats.get(&key) {
            return Ok(f.clone());
        }
        let family = match (emoji, size > 20.0) {
            (true, _) => "Segoe UI Emoji",
            (_, true) => "Segoe UI Variable Display",
            _ => "Segoe UI Variable Text",
        };
        unsafe {
            let f = self.dw.CreateTextFormat(
                WideStr::new(family).pcwstr(),
                None,
                DWRITE_FONT_WEIGHT(weight),
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                size,
                WideStr::new("pt-BR").pcwstr(),
            )?;
            f.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
            f.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
            f.SetTextAlignment(match side {
                Side::Left => DWRITE_TEXT_ALIGNMENT_LEADING,
                Side::Middle => DWRITE_TEXT_ALIGNMENT_CENTER,
                Side::Right => DWRITE_TEXT_ALIGNMENT_TRAILING,
            })?;
            let dots = self.dw.CreateEllipsisTrimmingSign(&f)?;
            let cut = DWRITE_TRIMMING {
                granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                ..Default::default()
            };
            f.SetTrimming(&cut, &dots)?;
            self.formats.insert(key, f.clone());
            Ok(f)
        }
    }

    /// One line of text, in the middle of the height of `r`.
    fn text(
        &mut self,
        s: &str,
        (size, weight): (f32, i32),
        side: Side,
        r: D2D_RECT_F,
        (c, a): ([u8; 3], f32),
    ) -> Result<()> {
        let f = self.format(size, weight, side, false)?;
        let wide: Vec<u16> = s.encode_utf16().collect();
        unsafe {
            let brush = solid(&self.ctx, c, a)?;
            let options = D2D1_DRAW_TEXT_OPTIONS_CLIP | D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT;
            let measure = DWRITE_MEASURING_MODE_NATURAL;
            self.ctx.DrawText(&wide, &f, &r, &brush, options, measure);
        }
        Ok(())
    }

    fn emoji(&mut self, s: &str, size: f32, r: D2D_RECT_F) -> Result<()> {
        let f = self.format(size, PLAIN, Side::Middle, true)?;
        let wide: Vec<u16> = s.encode_utf16().collect();
        unsafe {
            let brush = solid(&self.ctx, WHITE, 1.0)?;
            let options = D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT;
            let measure = DWRITE_MEASURING_MODE_NATURAL;
            self.ctx.DrawText(&wide, &f, &r, &brush, options, measure);
        }
        Ok(())
    }

    /// An icon of Windows centred at (x, y).
    fn icon(&mut self, c: char, size: f32, (x, y): (f32, f32), ink: [u8; 3], a: f32) -> Result<()> {
        let key = (c, (size * 10.0) as u32);
        if !self.cuts.contains_key(&key) {
            self.cuts.insert(key, self.glyphs.cut(c, size)?);
        }
        let ctx = self.ctx.clone();
        unsafe {
            let mut old = Matrix3x2::identity();
            ctx.GetTransform(&mut old);
            ctx.SetTransform(&(Matrix3x2::translation(x, y) * old));
            let brush = solid(&ctx, ink, a)?;
            if let Some(d) = self.cuts.get(&key) {
                d.draw(&ctx, &brush, &brush, 0.2);
            }
            ctx.SetTransform(&old);
        }
        Ok(())
    }

    fn cover(&mut self, c: &Cover, x: f32, y: f32, side: f32, r: f32, a: f32) -> Result<()> {
        let ctx = self.ctx.clone();
        unsafe {
            if !self.pictures.contains_key(&c.id) {
                // Only the last ones are kept.
                if self.pictures.len() > 4 {
                    self.pictures.clear();
                }
                let size = c.size as usize;
                let b = gpu::upload(&ctx, size, size, &c.px)?;
                self.pictures.insert(c.id, b);
            }
            let Some(b) = self.pictures.get(&c.id) else {
                return Ok(());
            };
            let k = side / c.size as f32;
            let props = D2D1_BITMAP_BRUSH_PROPERTIES1 {
                extendModeX: D2D1_EXTEND_MODE_CLAMP,
                extendModeY: D2D1_EXTEND_MODE_CLAMP,
                interpolationMode: D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC,
            };
            let look = D2D1_BRUSH_PROPERTIES {
                opacity: a,
                transform: Matrix3x2 {
                    m11: k,
                    m12: 0.0,
                    m21: 0.0,
                    m22: k,
                    m31: x,
                    m32: y,
                },
            };
            let brush = ctx.CreateBitmapBrush(b, Some(&props), Some(&look))?;
            ctx.FillRoundedRectangle(&rounded(x, y, side, side, r), &brush);
        }
        Ok(())
    }

    /// The cover, or a note when there is none.
    fn art(&mut self, v: &View, x: f32, y: f32, side: f32, r: f32, a: f32) -> Result<()> {
        if let Some(c) = v.media.and_then(|m| m.cover.clone()) {
            return self.cover(&c, x, y, side, r, a);
        }
        self.fill(rounded(x, y, side, side, r), v.accent, 0.35 * a)?;
        let at = (x + side / 2.0, y + side / 2.0);
        self.icon('\u{E8D6}', side * 0.55, at, WHITE, 0.9 * a)
    }

    fn fill(&self, r: D2D1_ROUNDED_RECT, c: [u8; 3], a: f32) -> Result<()> {
        unsafe {
            let brush = solid(&self.ctx, c, a)?;
            self.ctx.FillRoundedRectangle(&r, &brush);
        }
        Ok(())
    }

    fn dot(&self, x: f32, y: f32, r: f32, c: [u8; 3], a: f32) -> Result<()> {
        self.fill(rounded(x - r, y - r, 2.0 * r, 2.0 * r, r), c, a)
    }

    /// A track with its filled part.
    fn track(&self, x: f32, y: f32, w: f32, h: f32, value: f32, c: [u8; 3]) -> Result<()> {
        self.fill(rounded(x, y - h / 2.0, w, h, h / 2.0), WHITE, 0.16)?;
        let full = w * value.clamp(0.0, 1.0);
        if full > 0.0 {
            self.fill(rounded(x, y - h / 2.0, full.max(h), h, h / 2.0), c, 1.0)?;
        }
        Ok(())
    }

    /// A circle that closes as it fills.
    fn ring(&self, x: f32, y: f32, r: f32, thick: f32, value: f32, c: [u8; 3]) -> Result<()> {
        let ctx = &self.ctx;
        unsafe {
            let whole = D2D1_ELLIPSE {
                point: Vector2 { x, y },
                radiusX: r,
                radiusY: r,
            };
            ctx.DrawEllipse(&whole, &solid(ctx, c, 0.25)?, thick, None);
            let brush = solid(ctx, c, 1.0)?;
            if value >= 0.995 {
                ctx.DrawEllipse(&whole, &brush, thick, None);
            } else if value > 0.01 {
                let angle = 2.0 * PI * value;
                let factory: ID2D1Factory = ctx.GetFactory()?;
                let path = factory.CreatePathGeometry()?;
                let sink = path.Open()?;
                sink.BeginFigure(Vector2 { x, y: y - r }, D2D1_FIGURE_BEGIN_HOLLOW);
                sink.AddArc(&D2D1_ARC_SEGMENT {
                    point: Vector2 {
                        x: x + r * angle.sin(),
                        y: y - r * angle.cos(),
                    },
                    size: D2D_SIZE_F {
                        width: r,
                        height: r,
                    },
                    rotationAngle: 0.0,
                    sweepDirection: D2D1_SWEEP_DIRECTION_CLOCKWISE,
                    arcSize: if value > 0.5 {
                        D2D1_ARC_SIZE_LARGE
                    } else {
                        D2D1_ARC_SIZE_SMALL
                    },
                });
                sink.EndFigure(D2D1_FIGURE_END_OPEN);
                sink.Close()?;
                ctx.DrawGeometry(&path, &brush, thick, None);
            }
        }
        Ok(())
    }

    /// An icon that can be clicked, with a circle that lights up under the mouse.
    fn button(
        &mut self,
        v: &View,
        hits: &mut Vec<Hit>,
        act: Act,
        (glyph, size): (char, f32),
        (x, y): (f32, f32),
        ink: ([u8; 3], f32),
    ) -> Result<()> {
        let r = size * 0.95;
        let lit = v.lit.get(&act).copied().unwrap_or(0.0);
        if lit > 0.0 {
            self.dot(x, y, r, WHITE, 0.13 * lit)?;
        }
        self.icon(glyph, size, (x, y), ink.0, ink.1)?;
        hits.push(Hit {
            act,
            at: rect(x - r, y - r, 2.0 * r, 2.0 * r),
        });
        Ok(())
    }

    fn bubble(&mut self, b: Bubble, v: &View, a: f32) -> Result<()> {
        let c = REST / 2.0;
        match b {
            Bubble::Cover => self.art(v, 4.0, 4.0, REST - 8.0, (REST - 8.0) / 2.0, a),
            Bubble::Recording => self.dot(c, c, 4.5, RED, a * (0.4 + 0.6 * v.pulse)),
            Bubble::Camera => self.dot(c, c, 4.5, GREEN, a),
        }
    }

    fn scene(&mut self, s: &Scene, v: &View, g: Shape, hits: &mut Vec<Hit>) -> Result<()> {
        match s {
            Scene::Idle => self.idle(v, g),
            Scene::Music => self.pill_music(v, g),
            Scene::Call => self.call(v, g, hits),
            Scene::Timer(_) => self.timer(v.timer, v, g, hits),
            Scene::Alert(a) => self.alert(a, v, g, hits),
            Scene::Open(p) => {
                match p {
                    Page::Music => self.music(v, g, hits)?,
                    Page::Calendar => self.calendar(v)?,
                    Page::Weather => self.weather(v, g)?,
                    Page::Hardware => self.hardware(v)?,
                }
                self.dots(*p, v, g, hits)
            }
        }
    }

    /// The colour that a scene gives to the body of the island, if it gives one.
    fn ground(&self, scene: &Scene, v: &View, body: &D2D1_ROUNDED_RECT, a: f32) -> Result<()> {
        let ctx = &self.ctx;
        unsafe {
            match scene {
                Scene::Music => {
                    let c = mix(BLACK, v.colour(), TINT);
                    ctx.FillRoundedRectangle(body, &solid(ctx, c, a)?);
                }
                Scene::Timer(_) => {
                    ctx.FillRoundedRectangle(body, &solid(ctx, mix(BLACK, PURPLE, 0.9), a)?);
                }
                Scene::Call => match call_kind(v) {
                    Call::WhatsApp => {
                        ctx.FillRoundedRectangle(body, &solid(ctx, WHATSAPP, a)?);
                    }
                    Call::Instagram => {
                        let stops: Vec<D2D1_GRADIENT_STOP> = INSTAGRAM
                            .iter()
                            .enumerate()
                            .map(|(i, c)| D2D1_GRADIENT_STOP {
                                position: i as f32 / (INSTAGRAM.len() - 1) as f32,
                                color: color(*c, a),
                            })
                            .collect();
                        let target: ID2D1RenderTarget = ctx.cast()?;
                        let stops = target.CreateGradientStopCollection(
                            &stops,
                            D2D1_GAMMA_2_2,
                            D2D1_EXTEND_MODE_CLAMP,
                        )?;
                        let line = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                            startPoint: Vector2 { x: 0.0, y: 0.0 },
                            endPoint: Vector2 {
                                x: body.rect.right,
                                y: body.rect.bottom,
                            },
                        };
                        let brush = target.CreateLinearGradientBrush(&line, None, &stops)?;
                        ctx.FillRoundedRectangle(body, &brush);
                    }
                    Call::Other => {}
                },
                _ => {}
            }
        }
        Ok(())
    }

    /// The pill of the music: the cover, the name walking and two waves, bass and treble.
    fn pill_music(&mut self, v: &View, g: Shape) -> Result<()> {
        let y = (g.h - 18.0) / 2.0;
        self.art(v, y, y, 18.0, 7.0, 1.0)?;
        let Some(m) = v.media else { return Ok(()) };
        let room = rect(y + 18.0 + 7.0, 0.0, g.w - 44.0 - 51.0 + 14.0, g.h);
        let secs = if m.playing { v.secs } else { 0.0 };
        self.marquee(&m.title, (12.0, STRONG), room, (WHITE, 0.95), secs)?;
        let level = |a: usize, b: usize| v.bars[a].max(v.bars[b]);
        let (bass, treble) = (level(0, 1), level(3, 4));
        let live = m.playing;
        let ink = mix(v.colour(), WHITE, 0.55);
        self.waves(
            (g.w - 44.0, g.h / 2.0, 34.0, 8.0),
            (bass, treble),
            (v.secs, live),
            ink,
        )
    }

    /// One line that walks to the left when it does not fit, stops for a moment, and starts again.
    fn marquee(
        &mut self,
        s: &str,
        (size, weight): (f32, i32),
        r: D2D_RECT_F,
        ink: ([u8; 3], f32),
        secs: f32,
    ) -> Result<()> {
        const SPEED: f32 = 24.0;
        const PAUSE: f32 = 1.8;
        const GAP: f32 = 22.0;
        let f = self.format(size, weight, Side::Left, false)?;
        let wide: Vec<u16> = s.encode_utf16().collect();
        let (room, high) = (r.right - r.left, r.bottom - r.top);
        let long = unsafe {
            let layout = self.dw.CreateTextLayout(&wide, &f, 4000.0, high)?;
            let mut m = DWRITE_TEXT_METRICS::default();
            layout.GetMetrics(&mut m)?;
            m.widthIncludingTrailingWhitespace
        };
        if long <= room {
            return self.text(s, (size, weight), Side::Left, r, ink);
        }
        let period = PAUSE + (long + GAP) / SPEED;
        let t = secs % period;
        let off = if t < PAUSE { 0.0 } else { (t - PAUSE) * SPEED };
        unsafe {
            self.ctx
                .PushAxisAlignedClip(&r, D2D1_ANTIALIAS_MODE_ALIASED);
        }
        let mut drawn = Ok(());
        for x in [r.left - off, r.left - off + long + GAP] {
            if drawn.is_ok() {
                let at = rect(x, r.top, long + 4.0, high);
                drawn = self.text(s, (size, weight), Side::Left, at, ink);
            }
        }
        unsafe { self.ctx.PopAxisAlignedClip() };
        drawn
    }

    /// Two waves over each other: the slow one follows the bass, the quick one the treble.
    fn waves(
        &self,
        (x, y, w, tall): (f32, f32, f32, f32),
        (bass, treble): (f32, f32),
        (secs, live): (f32, bool),
        ink: [u8; 3],
    ) -> Result<()> {
        let ctx = &self.ctx;
        let factory: ID2D1Factory = unsafe { ctx.GetFactory()? };
        // A line at rest when nothing plays.
        let own = |level: f32| if live { 0.18 + 0.82 * level } else { 0.1 };
        for (cycles, speed, level, c, a, thick) in [
            (1.1, 3.4, own(bass), ink, 1.0, 1.7),
            (2.3, -6.2, own(treble), WHITE, 0.75, 1.3),
        ] {
            let path = unsafe { factory.CreatePathGeometry()? };
            unsafe {
                let sink = path.Open()?;
                const N: usize = 24;
                for i in 0..=N {
                    let t = i as f32 / N as f32;
                    // Thinner at both ends, so that the wave does not start at a wall.
                    let edge = (PI * t).sin().abs().powf(0.7);
                    let phase = 2.0 * PI * cycles * t + secs * if live { speed } else { 0.0 };
                    let p = Vector2 {
                        x: x + w * t,
                        y: y + phase.sin() * tall * level * edge,
                    };
                    if i == 0 {
                        sink.BeginFigure(p, D2D1_FIGURE_BEGIN_HOLLOW);
                    } else {
                        sink.AddLine(p);
                    }
                }
                sink.EndFigure(D2D1_FIGURE_END_OPEN);
                sink.Close()?;
                ctx.DrawGeometry(&path, &solid(ctx, c, a)?, thick, None);
            }
        }
        Ok(())
    }

    /// The charger just plugged in: rings go out from the battery, as on the phone.
    fn charging(&mut self, percent: u8, v: &View, g: Shape) -> Result<()> {
        let (x, y) = (30.0, g.h / 2.0);
        for i in 0..3 {
            let t = (v.secs / 1.8 + i as f32 / 3.0).fract();
            let (r, a) = (15.0 + 34.0 * t, 0.55 * (1.0 - t));
            self.dot(x, y, r, GREEN, a)?;
        }
        self.dot(x, y, 17.0, BLACK, 1.0)?;
        self.ring(x, y, 15.0, 3.0, percent as f32 / 100.0, GREEN)?;
        let flash = 0.75 + 0.25 * (v.secs * 4.0 * PI).sin();
        self.icon('\u{EA93}', 14.0, (x, y), GREEN, flash)?;
        let name = rect(58.0, 9.0, g.w - 130.0, 18.0);
        self.text("Carregando", (13.0, STRONG), Side::Left, name, (WHITE, 1.0))?;
        let hint = rect(58.0, 28.0, g.w - 130.0, 16.0);
        self.text(
            "Conectado à energia",
            (11.0, PLAIN),
            Side::Left,
            hint,
            (GREY, 1.0),
        )?;
        let at = rect(g.w - 84.0, 0.0, 68.0, g.h);
        self.text(
            &format!("{percent}%"),
            (22.0, STRONG),
            Side::Right,
            at,
            (GREEN, 1.0),
        )
    }

    fn idle(&mut self, v: &View, g: Shape) -> Result<()> {
        let Some(w) = v.weather else {
            let all = rect(0.0, 0.0, g.w, g.h);
            return self.text(v.time, (13.0, STRONG), Side::Middle, all, (WHITE, 0.95));
        };
        let half = rect(6.0, 0.0, 50.0, g.h);
        self.text(v.time, (13.0, STRONG), Side::Middle, half, (WHITE, 0.95))?;
        self.fill(rounded(62.0, 8.0, 1.0, g.h - 16.0, 0.5), WHITE, 0.18)?;
        self.emoji(w.look().0, 13.5, rect(66.0, 0.0, 32.0, g.h))
    }

    fn call(&mut self, v: &View, g: Shape, hits: &mut Vec<Hit>) -> Result<()> {
        let y = g.h / 2.0;
        let kind = call_kind(v);
        let (glyph, ink) = match (v.muted, kind) {
            (true, _) => ('\u{F781}', if kind == Call::Other { RED } else { WHITE }),
            (_, Call::Other) => ('\u{E720}', AMBER),
            _ => ('\u{E720}', WHITE),
        };
        self.icon(glyph, 13.0, (17.0, y), ink, 1.0)?;
        hits.push(Hit {
            act: Act::Mute,
            // Only the drawing: the whole island was too easy to press without meaning it.
            at: rect(0.0, 0.0, 34.0, g.h),
        });
        let secs = v.call.map_or(0, |c| c.1);
        let time = timer::format(std::time::Duration::from_secs(secs), false);
        let at = rect(32.0, 0.0, 56.0, g.h);
        self.text(&time, (12.5, STRONG), Side::Left, at, (WHITE, 0.95))?;
        // Whoever is louder gives the colour; the slow wave is the voice that is heard.
        let (mine, others) = v.voices;
        let (level, c) = if mine >= others * 0.8 && !v.muted {
            (mine, MINE)
        } else {
            (others, OTHERS)
        };
        let ink = if kind == Call::Other { c } else { WHITE };
        let slow = level * (0.75 + 0.25 * ((v.secs * 3.0) * PI).sin());
        let quick = level * (0.7 + 0.3 * ((v.secs * 5.0 + 1.3) * PI).sin());
        self.waves(
            (g.w - 46.0, y, 34.0, 8.0),
            (slow, quick),
            (v.secs, true),
            ink,
        )
    }

    /// The stopwatch or the countdown: a pill with the time, or a card with the buttons.
    fn timer(&mut self, t: Option<&Timer>, v: &View, g: Shape, hits: &mut Vec<Hit>) -> Result<()> {
        let Some(t) = t else { return Ok(()) };
        let name = match t.kind {
            timer::Kind::Stopwatch => "Cronômetro",
            timer::Kind::Countdown(_) => "Temporizador",
        };
        let glyph = if matches!(t.kind, timer::Kind::Stopwatch) {
            '\u{E916}'
        } else {
            '\u{E91A}'
        };
        let beat = if t.running() || t.finished() {
            1.0
        } else {
            0.6
        };
        if g.h <= REST + 1.0 {
            self.icon(glyph, 13.0, (17.0, g.h / 2.0), WHITE, 0.95)?;
            let time = timer::format(t.shown(), false);
            let at = rect(32.0, 0.0, g.w - 36.0, g.h);
            return self.text(&time, (13.0, STRONG), Side::Left, at, (WHITE, beat));
        }
        self.icon(glyph, 13.0, (24.0, 22.0), WHITE, 0.9)?;
        self.text(
            name,
            (12.0, STRONG),
            Side::Left,
            rect(38.0, 14.0, 130.0, 16.0),
            (WHITE, 0.85),
        )?;
        if let Some(last) = t.laps.last() {
            let word = format!("Volta {}  {}", t.laps.len(), timer::format(*last, true));
            let at = rect(g.w - 170.0, 14.0, 150.0, 16.0);
            self.text(&word, (11.0, PLAIN), Side::Right, at, (WHITE, 0.75))?;
        }
        let blink = if t.finished() {
            0.5 + 0.5 * v.pulse
        } else {
            1.0
        };
        let big = rect(20.0, 32.0, g.w - 40.0, 44.0);
        let time = timer::format(t.shown(), true);
        self.text(&time, (34.0, STRONG), Side::Left, big, (WHITE, blink))?;
        let (x, y) = (g.w / 2.0, 100.0);
        if t.kind == timer::Kind::Stopwatch {
            let ink = (WHITE, if t.running() { 0.95 } else { 0.35 });
            self.button(
                v,
                hits,
                Act::TimerLap,
                ('\u{E7C1}', 15.0),
                (x - 62.0, y),
                ink,
            )?;
        }
        self.dot(x, y, 17.0, WHITE, 0.96)?;
        let play = if t.running() { '\u{F8AE}' } else { '\u{F5B0}' };
        self.button(
            v,
            hits,
            Act::TimerToggle,
            (play, 18.0),
            (x, y),
            (PURPLE_DARK, 1.0),
        )?;
        self.button(
            v,
            hits,
            Act::TimerEnd,
            ('\u{E71A}', 15.0),
            (x + 62.0, y),
            (WHITE, 0.95),
        )
    }

    fn tile(&mut self, glyph: char, ink: [u8; 3]) -> Result<()> {
        self.fill(rounded(10.0, 9.0, 36.0, 36.0, 13.0), WHITE, 0.12)?;
        self.icon(glyph, 17.0, (28.0, 27.0), ink, 1.0)
    }

    fn level(&mut self, glyph: char, name: &str, value: f32, c: [u8; 3], g: Shape) -> Result<()> {
        self.tile(glyph, WHITE)?;
        let line = rect(56.0, 10.0, g.w - 78.0, 18.0);
        self.text(name, (12.0, PLAIN), Side::Left, line, (GREY, 1.0))?;
        let percent = format!("{}%", (value * 100.0).round());
        self.text(&percent, (12.0, STRONG), Side::Right, line, (WHITE, 0.95))?;
        self.track(56.0, 36.0, g.w - 78.0, 5.0, value, c)
    }

    /// One line: an icon, a name and what happened to it.
    fn line(&mut self, glyph: char, ink: [u8; 3], name: &str, state: &str, g: Shape) -> Result<()> {
        self.icon(glyph, 15.0, (21.0, g.h / 2.0), ink, 1.0)?;
        let r = rect(38.0, 0.0, g.w - 54.0, g.h);
        self.text(name, (13.0, STRONG), Side::Left, r, (WHITE, 0.95))?;
        self.text(state, (12.0, PLAIN), Side::Right, r, (GREY, 1.0))
    }

    fn alert(&mut self, a: &Alert, v: &View, g: Shape, hits: &mut Vec<Hit>) -> Result<()> {
        match a {
            Alert::Volume { level, muted } => {
                let glyph = match (muted, (level * 100.0).round() as u32) {
                    (true, _) => '\u{E74F}',
                    (_, 0) => '\u{E992}',
                    (_, 1..=33) => '\u{E993}',
                    (_, 34..=66) => '\u{E994}',
                    _ => '\u{E995}',
                };
                let (name, c) = if *muted {
                    ("Som desligado", GREY)
                } else {
                    ("Volume", v.accent)
                };
                self.level(glyph, name, *level, c, g)
            }
            Alert::Brightness(b) => self.level('\u{E706}', "Brilho", *b, v.accent, g),
            Alert::Caps(on) => {
                let state = if *on { "Ligado" } else { "Desligado" };
                let ink = if *on { GREEN } else { GREY };
                self.line('\u{E752}', ink, "Caps Lock", state, g)
            }
            Alert::Mic(on) => {
                let (glyph, ink, state) = if *on {
                    ('\u{E720}', GREEN, "Ligado")
                } else {
                    ('\u{F781}', RED, "Desligado")
                };
                self.line(glyph, ink, "Microfone", state, g)
            }
            Alert::Notice { kind, on } => {
                let (name, state) = kind.words(*on);
                let ink = match (on, kind.tone()) {
                    (false, _) => GREY,
                    (_, Tone::Problem) => RED,
                    (_, Tone::Attention) => AMBER,
                    (_, Tone::Plain) => WHITE,
                };
                self.line(kind.glyph(), ink, name, state, g)
            }
            Alert::Power {
                plugged: true,
                percent,
            } => self.charging(*percent, v, g),
            Alert::Power { plugged, percent } => {
                let (glyph, name) = if *plugged {
                    ('\u{EA93}', "Carregando")
                } else {
                    ('\u{E83F}', "Na bateria")
                };
                let ink = if *plugged { GREEN } else { WHITE };
                self.line(glyph, ink, name, &format!("{percent}%"), g)
            }
            Alert::Low(percent) => {
                self.line('\u{E851}', RED, "Bateria fraca", &format!("{percent}%"), g)
            }
            Alert::Device { name, on, battery } => {
                let ink = if *on { GREEN } else { GREY };
                self.icon('\u{E702}', 15.0, (21.0, g.h / 2.0), ink, 1.0)?;
                let r = rect(38.0, 0.0, g.w - 132.0, g.h);
                self.text(name, (13.0, STRONG), Side::Left, r, (ink, 1.0))?;
                let end = rect(g.w - 110.0, 0.0, 94.0, g.h);
                match battery {
                    Some(b) => {
                        let c = if *b <= 20 { RED } else { GREEN };
                        let words = rect(g.w - 92.0, 0.0, 50.0, g.h);
                        let percent = format!("{b}%");
                        self.text(&percent, (12.0, STRONG), Side::Right, words, (c, 1.0))?;
                        self.ring(g.w - 24.0, g.h / 2.0, 7.5, 3.0, *b as f32 / 100.0, c)
                    }
                    None => {
                        let state = if *on { "Conectado" } else { "Desconectado" };
                        self.text(state, (12.0, PLAIN), Side::Right, end, (GREY, 1.0))
                    }
                }
            }
            Alert::Message(n) => self.message(n, g, hits),
            Alert::Copied(what) => self.copied(what, v, g, hits),
            Alert::Saved(name) => {
                self.tile('\u{E73E}', GREEN)?;
                self.two_lines("Imagem salva", name, g.w - 148.0)?;
                self.chip(v, hits, "Abrir", g)
            }
        }
    }

    /// Who wrote and the start of it. A click anywhere opens the app.
    fn message(&mut self, n: &Note, g: Shape, hits: &mut Vec<Hit>) -> Result<()> {
        match &n.icon {
            Some(c) => self.cover(c, 12.0, 11.0, 32.0, 8.0, 1.0)?,
            None => self.tile('\u{EA8F}', WHITE)?,
        }
        let right = g.w - 22.0;
        let from = match n.count {
            0 | 1 if n.app == n.title => String::new(),
            0 | 1 => n.app.clone(),
            many => format!("{many} · {}", n.app),
        };
        let who = if from.is_empty() { right } else { 222.0 };
        let top = |l: f32, r: f32| rect(l, 9.0, r - l, 18.0);
        self.text(
            &n.title,
            (13.0, STRONG),
            Side::Left,
            top(56.0, who),
            (WHITE, 0.95),
        )?;
        let app = top(who + 8.0, right);
        self.text(&from, (11.5, PLAIN), Side::Right, app, (GREY, 1.0))?;
        let under = rect(56.0, 27.0, right - 56.0, 18.0);
        self.text(&n.text, (12.5, PLAIN), Side::Left, under, (WHITE, 0.75))?;
        hits.push(Hit {
            act: Act::Alert,
            at: rect(0.0, 0.0, g.w, g.h),
        });
        Ok(())
    }

    fn two_lines(&mut self, small: &str, big: &str, w: f32) -> Result<()> {
        let top = rect(56.0, 9.0, w, 17.0);
        self.text(small, (11.5, PLAIN), Side::Left, top, (GREY, 1.0))?;
        let under = rect(56.0, 26.0, w, 19.0);
        self.text(big, (13.5, STRONG), Side::Left, under, (WHITE, 0.95))
    }

    /// The button at the end of an alert.
    fn chip(&mut self, v: &View, hits: &mut Vec<Hit>, word: &str, g: Shape) -> Result<()> {
        let r = rect(g.w - 76.0, 13.0, 60.0, 28.0);
        let lit = v.lit.get(&Act::Alert).copied().unwrap_or(0.0);
        let shape = rounded(r.left, r.top, 60.0, 28.0, 14.0);
        self.fill(shape, WHITE, 0.14 + 0.1 * lit)?;
        hits.push(Hit {
            act: Act::Alert,
            at: r,
        });
        self.text(word, (12.0, STRONG), Side::Middle, r, (WHITE, 0.95))
    }

    fn copied(&mut self, what: &Copied, v: &View, g: Shape, hits: &mut Vec<Hit>) -> Result<()> {
        let (full, short) = (g.w - 74.0, g.w - 148.0);
        match what {
            Copied::Text(t) => {
                self.tile('\u{E8C8}', WHITE)?;
                self.two_lines("Texto copiado", t, full)
            }
            Copied::Link(l) => {
                self.tile('\u{E71B}', WHITE)?;
                let l = l.split_once("://").map_or(l.as_str(), |x| x.1);
                self.two_lines("Link copiado", l.trim_start_matches("www."), short)?;
                self.chip(v, hits, "Abrir", g)
            }
            Copied::Picture(p) => {
                match p {
                    Some(c) => self.cover(c, 10.0, 9.0, 36.0, 13.0, 1.0)?,
                    None => self.tile('\u{E8B9}', WHITE)?,
                }
                self.two_lines("Pronto para colar", "Imagem copiada", short)?;
                self.chip(v, hits, "Salvar", g)
            }
            Copied::Files(name, n) => {
                self.tile('\u{E8B7}', WHITE)?;
                let head = if *n == 1 {
                    "Arquivo copiado".to_string()
                } else {
                    format!("{n} arquivos copiados")
                };
                self.two_lines(&head, name, full)
            }
            Copied::Hidden => {
                self.tile('\u{E72E}', WHITE)?;
                self.two_lines("Pronto para colar", "Copiado", full)
            }
        }
    }

    /// Which page this is, on the right side.
    fn dots(&mut self, p: Page, v: &View, g: Shape, hits: &mut Vec<Hit>) -> Result<()> {
        const STEP: f32 = 9.0;
        let x = g.w - 12.0;
        let top = g.h / 2.0 - STEP * (Page::ALL.len() as f32 - 1.0) / 2.0;
        for (i, each) in Page::ALL.into_iter().enumerate() {
            let y = top + STEP * i as f32;
            let lit = v.lit.get(&Act::Page(i)).copied().unwrap_or(0.0);
            if each == p {
                self.fill(rounded(x - 2.0, y - 4.5, 4.0, 9.0, 2.0), WHITE, 0.95)?;
            } else {
                self.dot(x, y, 2.0, WHITE, 0.3 + 0.4 * lit)?;
            }
            hits.push(Hit {
                act: Act::Page(i),
                at: rect(x - 9.0, y - STEP / 2.0, 20.0, STEP),
            });
        }
        Ok(())
    }

    fn music(&mut self, v: &View, g: Shape, hits: &mut Vec<Hit>) -> Result<()> {
        let Some(m) = v.media else {
            self.icon('\u{E8D6}', 26.0, (g.w / 2.0, 70.0), GREY, 0.8)?;
            let r = rect(0.0, 92.0, g.w, 24.0);
            let words = "Nada tocando";
            return self.text(words, (13.5, STRONG), Side::Middle, r, (GREY, 1.0));
        };
        let c = v.colour();
        let bright = mix(c, WHITE, 0.55);
        if let Some(cover) = m.cover.clone() {
            self.backdrop(&cover, g)?;
        }
        self.art(v, 16.0, 16.0, 56.0, 14.0, 1.0)?;
        hits.push(Hit {
            act: Act::OpenApp,
            at: rect(16.0, 16.0, 56.0, 56.0),
        });
        let x0 = 84.0;
        let w = g.w - x0 - 56.0;
        let secs = if m.playing { v.secs } else { 0.0 };
        self.marquee(
            &m.title,
            (15.0, STRONG),
            rect(x0, 16.0, w, 22.0),
            (WHITE, 1.0),
            secs,
        )?;
        let artist = rect(x0, 38.0, w, 16.0);
        self.text(&m.artist, (12.5, PLAIN), Side::Left, artist, (WHITE, 0.75))?;
        // Who plays and where: the app by its first letter, as there is no picture of it.
        let initial: String = v.app.chars().take(1).flat_map(char::to_uppercase).collect();
        self.dot(x0 + 7.0, 66.0, 7.0, WHITE, 0.9)?;
        self.text(
            &initial,
            (9.0, STRONG),
            Side::Middle,
            rect(x0, 59.0, 14.0, 14.0),
            (BLACK, 1.0),
        )?;
        let line = if v.device.is_empty() {
            v.app.to_string()
        } else {
            format!("{} \u{2022} {}", v.app, v.device)
        };
        let at = rect(x0 + 20.0, 58.0, w - 20.0, 16.0);
        self.text(&line, (11.0, PLAIN), Side::Left, at, (WHITE, 0.65))?;
        // The heart is for saving in the library; Windows gives no way to ask for it.
        self.icon('\u{EB51}', 15.0, (g.w - 36.0, 28.0), WHITE, 0.3)?;
        let ink = (WHITE, 0.8);
        self.button(
            v,
            hits,
            Act::Output,
            ('\u{E767}', 15.0),
            (g.w - 36.0, 58.0),
            ink,
        )?;

        let (from, to, y) = (20.0, g.w - 32.0, 98.0);
        let at = m.position();
        let part = if m.length > 0.0 {
            (at / m.length) as f32
        } else {
            0.0
        };
        let lit = v.lit.get(&Act::Seek).copied().unwrap_or(0.0);
        self.wave_bar(
            (from, y, to - from),
            part,
            (secs, m.playing),
            2.4 + 1.2 * lit,
        )?;
        if m.length > 0.0 {
            let side = |s: f64| format!("{}:{:02}", s as u64 / 60, s as u64 % 60);
            let left = rect(from, y + 8.0, 50.0, 16.0);
            self.text(&side(at), (11.0, PLAIN), Side::Left, left, (WHITE, 0.7))?;
            let right = rect(to - 50.0, y + 8.0, 50.0, 16.0);
            self.text(
                &side(m.length),
                (11.0, PLAIN),
                Side::Right,
                right,
                (WHITE, 0.7),
            )?;
            hits.push(Hit {
                act: Act::Seek,
                at: rect(from, y - 9.0, to - from, 18.0),
            });
        }
        let (x, y) = (g.w / 2.0 - 6.0, 146.0);
        let tone = |on: bool| if on { (bright, 1.0) } else { (WHITE, 0.6) };
        if let Some(on) = m.shuffle {
            let at = (x - 108.0, y);
            self.button(v, hits, Act::Shuffle, ('\u{E8B1}', 15.0), at, tone(on))?;
        }
        let ink = (WHITE, 0.95);
        let back = ('\u{F8AC}', 19.0);
        self.button(v, hits, Act::Previous, back, (x - 56.0, y), ink)?;
        self.dot(x, y, 21.0, WHITE, 0.96)?;
        let play = if m.playing { '\u{F8AE}' } else { '\u{F5B0}' };
        self.button(v, hits, Act::Toggle, (play, 21.0), (x, y), (BLACK, 1.0))?;
        self.button(v, hits, Act::Next, ('\u{F8AD}', 19.0), (x + 56.0, y), ink)?;
        if let Some(r) = m.repeat {
            let glyph = if r == 1 { '\u{E8ED}' } else { '\u{E8EE}' };
            let at = (x + 108.0, y);
            self.button(v, hits, Act::Repeat, (glyph, 15.0), at, tone(r != 0))
        } else {
            Ok(())
        }
    }

    /// The cover very small and stretched over everything: a blur that costs nothing.
    fn backdrop(&mut self, c: &Cover, g: Shape) -> Result<()> {
        const SIDE: usize = 6;
        let key = c.id ^ 0x5bd1_e995;
        let ctx = self.ctx.clone();
        if !self.pictures.contains_key(&key) {
            if self.pictures.len() > 4 {
                self.pictures.clear();
            }
            let (n, cell) = (c.size as usize, c.size as usize / SIDE);
            let mut px = vec![0u8; SIDE * SIDE * 4];
            for i in 0..SIDE * SIDE {
                let (cx, cy) = (i % SIDE * cell, i / SIDE * cell);
                let mut sum = [0u32; 4];
                for y in cy..(cy + cell).min(n) {
                    for x in cx..(cx + cell).min(n) {
                        for (k, s) in sum.iter_mut().enumerate() {
                            *s += c.px[(y * n + x) * 4 + k] as u32;
                        }
                    }
                }
                for (k, s) in sum.iter().enumerate() {
                    px[i * 4 + k] = (s / (cell * cell) as u32) as u8;
                }
            }
            let b = gpu::upload(&ctx, SIDE, SIDE, &px)?;
            self.pictures.insert(key, b);
        }
        let Some(b) = self.pictures.get(&key) else {
            return Ok(());
        };
        unsafe {
            let all = rect(0.0, 0.0, g.w, g.h);
            ctx.DrawBitmap(
                b,
                Some(&all),
                0.8,
                D2D1_INTERPOLATION_MODE_LINEAR,
                None,
                None,
            );
            // Darker, so that the white stays easy to read.
            ctx.FillRectangle(&all, &solid(&ctx, BLACK, 0.45)?);
        }
        Ok(())
    }

    /// The line of the time: a wave where it has been played, a straight line where not yet.
    fn wave_bar(
        &self,
        (x, y, w): (f32, f32, f32),
        part: f32,
        (secs, live): (f32, bool),
        thick: f32,
    ) -> Result<()> {
        let ctx = &self.ctx;
        let played = (w * part.clamp(0.0, 1.0)).max(thick);
        self.fill(
            rounded(x + played, y - 1.0, w - played, 2.0, 1.0),
            WHITE,
            0.3,
        )?;
        let factory: ID2D1Factory = unsafe { ctx.GetFactory()? };
        let path = unsafe { factory.CreatePathGeometry()? };
        unsafe {
            let sink = path.Open()?;
            let n = (played / 2.0).ceil().max(1.0) as usize;
            for i in 0..=n {
                let px = (i as f32 * 2.0).min(played);
                let phase = px / 7.0 - if live { secs * 5.0 } else { 0.0 };
                // Flat where it starts and grows into the wave.
                let grow = (px / 10.0).min(1.0);
                let p = Vector2 {
                    x: x + px,
                    y: y + phase.sin() * 2.4 * grow,
                };
                if i == 0 {
                    sink.BeginFigure(p, D2D1_FIGURE_BEGIN_HOLLOW);
                } else {
                    sink.AddLine(p);
                }
            }
            sink.EndFigure(D2D1_FIGURE_END_OPEN);
            sink.Close()?;
            ctx.DrawGeometry(&path, &solid(ctx, WHITE, 1.0)?, thick, None);
        }
        Ok(())
    }

    fn calendar(&mut self, v: &View) -> Result<()> {
        let (week, day, month, year) = v.date;
        let c = v.accent;
        self.fill(rounded(14.0, 14.0, 92.0, 148.0, 16.0), WHITE, 0.07)?;
        let name = MONTHS[(month as usize + 11) % 12];
        let mut line = |s: &str, look, y, h, ink| {
            self.text(s, look, Side::Middle, rect(14.0, y, 92.0, h), ink)
        };
        line(name, (13.0, STRONG), 24.0, 18.0, (c, 1.0))?;
        line(&year.to_string(), (11.5, PLAIN), 41.0, 16.0, (GREY, 1.0))?;
        line(&day.to_string(), (46.0, 700), 58.0, 58.0, (WHITE, 1.0))?;
        let long = WEEK[week as usize % 7];
        line(long, (12.0, STRONG), 132.0, 18.0, (GREY, 1.0))?;

        let (left, step) = (120.0, 29.0);
        for (i, w) in WEEK.iter().enumerate() {
            let letter: String = w.chars().take(1).flat_map(char::to_uppercase).collect();
            let r = rect(left + step * i as f32, 14.0, step, 18.0);
            self.text(&letter, (11.5, STRONG), Side::Middle, r, (GREY, 0.8))?;
        }
        let first = first_weekday(week, day);
        let all = days_of(month, year);
        let rows = (first + all).div_ceil(7);
        let tall = 130.0 / rows.max(5) as f32;
        for d in 1..=all {
            let at = first + d - 1;
            let (col, row) = (at % 7, at / 7);
            let r = rect(
                left + step * col as f32,
                36.0 + tall * row as f32,
                step,
                tall,
            );
            let ink = if d == day {
                let (x, y) = ((r.left + r.right) / 2.0, (r.top + r.bottom) / 2.0);
                self.dot(x, y, 11.0, c, 1.0)?;
                // Dark over a light colour.
                let light = c.iter().map(|v| *v as u32).sum::<u32>() > 430;
                (if light { BLACK } else { WHITE }, 1.0)
            } else if col == 0 || col == 6 {
                (GREY, 0.75)
            } else {
                (WHITE, 0.92)
            };
            self.text(&d.to_string(), (12.5, STRONG), Side::Middle, r, ink)?;
        }
        Ok(())
    }

    fn weather(&mut self, v: &View, g: Shape) -> Result<()> {
        let Some(w) = v.weather else {
            let r = rect(0.0, 0.0, g.w, g.h);
            let words = "Sem o clima agora";
            return self.text(words, (13.5, STRONG), Side::Middle, r, (GREY, 1.0));
        };
        let (picture, words) = w.look();
        self.emoji(picture, 38.0, rect(16.0, 42.0, 58.0, 56.0))?;
        let degrees = rect(80.0, 40.0, 90.0, 58.0);
        let text = format!("{}°", w.degrees);
        self.text(&text, (44.0, 700), Side::Left, degrees, (WHITE, 1.0))?;
        let under = rect(22.0, 108.0, 148.0, 22.0);
        self.text(words, (14.0, STRONG), Side::Left, under, (WHITE, 0.95))?;
        let rows = [
            ("Sensação", format!("{}°", w.feels)),
            ("Umidade", format!("{}%", w.humidity)),
            ("Vento", format!("{} km/h", w.wind)),
        ];
        for (i, (name, value)) in rows.iter().enumerate() {
            let y = 14.0 + 51.0 * i as f32;
            self.fill(rounded(184.0, y, 138.0, 46.0, 14.0), WHITE, 0.07)?;
            let r = rect(198.0, y, 110.0, 46.0);
            self.text(name, (12.0, PLAIN), Side::Left, r, (GREY, 1.0))?;
            self.text(value, (13.5, STRONG), Side::Right, r, (WHITE, 0.95))?;
        }
        Ok(())
    }

    fn hardware(&mut self, v: &View) -> Result<()> {
        let l = v.load;
        let percent = |v: f32| format!("{}%", (v * 100.0).round());
        let ram = format!("{:.1} / {:.1} GB", l.ram_used, l.ram_total).replace('.', ",");
        let speed = |v: f32| format!("{v:.1} Mbps").replace('.', ",");
        let cells = [
            ('\u{EEA1}', "Processador", percent(l.cpu), Some(l.cpu)),
            ('\u{E74A}', "Enviando", speed(l.up), None),
            ('\u{E950}', "Memória", ram, Some(l.ram)),
            ('\u{E74B}', "Baixando", speed(l.down), None),
            ('\u{F211}', "Placa de vídeo", percent(l.gpu), Some(l.gpu)),
            ('\u{EDA2}', "Disco", percent(l.disk), Some(l.disk)),
        ];
        for (i, (glyph, name, value, bar)) in cells.iter().enumerate() {
            let (x, y) = (14.0 + 157.0 * (i % 2) as f32, 14.0 + 51.0 * (i / 2) as f32);
            self.fill(rounded(x, y, 151.0, 46.0, 14.0), WHITE, 0.07)?;
            let busy = bar.unwrap_or(0.0);
            let c = if busy > 0.9 {
                RED
            } else if busy > 0.75 {
                AMBER
            } else {
                v.accent
            };
            self.icon(*glyph, 15.0, (x + 18.0, y + 19.0), c, 1.0)?;
            let top = rect(x + 34.0, y + 4.0, 110.0, 15.0);
            self.text(name, (11.0, PLAIN), Side::Left, top, (GREY, 1.0))?;
            let under = rect(x + 34.0, y + 18.0, 110.0, 18.0);
            self.text(value, (13.0, STRONG), Side::Left, under, (WHITE, 0.95))?;
            if let Some(b) = bar {
                self.track(x + 34.0, y + 39.5, 106.0, 3.0, *b, c)?;
            }
        }
        Ok(())
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Call {
    WhatsApp,
    Instagram,
    Other,
}

/// By the name of the program that has the microphone.
fn call_kind(v: &View) -> Call {
    let name = v.call.map_or(String::new(), |c| c.0.to_lowercase());
    if name.contains("whatsapp") {
        Call::WhatsApp
    } else if name.contains("instagram") {
        Call::Instagram
    } else {
        Call::Other
    }
}

/// `a` towards `b`, `t` of the way.
fn mix(a: [u8; 3], b: [u8; 3], t: f32) -> [u8; 3] {
    let t = t.clamp(0.0, 1.0);
    std::array::from_fn(|i| (a[i] as f32 + (b[i] as f32 - a[i] as f32) * t).round() as u8)
}

fn rounded(x: f32, y: f32, w: f32, h: f32, r: f32) -> D2D1_ROUNDED_RECT {
    D2D1_ROUNDED_RECT {
        rect: rect(x, y, w, h),
        radiusX: r,
        radiusY: r,
    }
}

const WEEK: [&str; 7] = [
    "domingo", "segunda", "terça", "quarta", "quinta", "sexta", "sábado",
];
const MONTHS: [&str; 12] = [
    "janeiro",
    "fevereiro",
    "março",
    "abril",
    "maio",
    "junho",
    "julho",
    "agosto",
    "setembro",
    "outubro",
    "novembro",
    "dezembro",
];

/// The day of the week of the 1st, knowing the one of `day`.
fn first_weekday(week: u32, day: u32) -> u32 {
    (week + 35 - (day - 1) % 7) % 7
}

fn days_of(month: u32, year: i32) -> u32 {
    match month {
        4 | 6 | 9 | 11 => 30,
        2 if year % 4 == 0 && (year % 100 != 0 || year % 400 == 0) => 29,
        2 => 28,
        _ => 31,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_month_starts_on_the_right_day() {
        // 16 December 2026 is a Wednesday, and the 1st was a Tuesday.
        assert_eq!(first_weekday(3, 16), 2);
        assert_eq!(first_weekday(0, 1), 0);
        assert_eq!(first_weekday(1, 31), 6);
        assert_eq!((days_of(2, 2028), days_of(2, 2027)), (29, 28));
    }

    #[test]
    fn every_scene_fits_in_the_window() {
        for p in Page::ALL {
            let s = shape(&Scene::Open(p));
            assert!(s.w + 2.0 * SHADOW <= WIDTH && TOP + s.h + SHADOW + 3.0 <= HEIGHT);
        }
    }
}
