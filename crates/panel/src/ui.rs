//! Small immediate-mode toolkit over Direct2D: every frame the pages draw their controls and
//! learn at once if they were used. Frames only happen when something moved. Units are DIPs.

use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};

use kraken_core::config::Rgb;
use kraken_dock::duo::{self, Duo, Glyphs};
use kraken_dock::glass::{LINE_DARK, SHEET_DARK, WINDOW_DARK, WINDOW_DARK_SOLID};
use windows::Win32::Graphics::Direct2D::Common::{D2D_RECT_F, D2D1_COLOR_F, D2D1_GRADIENT_STOP};
use windows::Win32::Graphics::Direct2D::{
    D2D1_ANTIALIAS_MODE_PER_PRIMITIVE, D2D1_DRAW_TEXT_OPTIONS_CLIP, D2D1_ELLIPSE,
    D2D1_EXTEND_MODE_CLAMP, D2D1_GAMMA_2_2, D2D1_LAYER_OPTIONS1_NONE, D2D1_LAYER_PARAMETERS1,
    D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES, D2D1_ROUNDED_RECT, D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE,
    ID2D1DeviceContext, ID2D1LinearGradientBrush, ID2D1SolidColorBrush,
};
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL,
    DWRITE_FONT_WEIGHT, DWRITE_MEASURING_MODE_NATURAL, DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
    DWRITE_PARAGRAPH_ALIGNMENT_NEAR, DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_LEADING,
    DWRITE_TEXT_ALIGNMENT_TRAILING, DWRITE_TEXT_METRICS, DWRITE_TRIMMING,
    DWRITE_TRIMMING_GRANULARITY_CHARACTER, DWRITE_WORD_WRAPPING_NO_WRAP, DWRITE_WORD_WRAPPING_WRAP,
    DWriteCreateFactory, IDWriteFactory, IDWriteTextFormat,
};
use windows::core::{Result, w};
use windows_numerics::{Matrix3x2, Vector2};

/// Size of the icons.
const ICON: f32 = 18.0;
/// Added to their lines, so that the colour has somewhere to show.
const THICKEN: f32 = 0.35;
const WHITE: Ink = Ink::hex(0xFFFFFF, 1.0);
const BLACK: Ink = Ink::hex(0x000000, 1.0);

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Rect { x, y, w, h }
    }
    pub fn right(&self) -> f32 {
        self.x + self.w
    }
    pub fn bottom(&self) -> f32 {
        self.y + self.h
    }
    pub fn mid(&self) -> f32 {
        self.y + self.h / 2.0
    }
    pub fn has(&self, p: (f32, f32)) -> bool {
        p.0 >= self.x && p.0 < self.right() && p.1 >= self.y && p.1 < self.bottom()
    }
    pub fn grow(&self, by: f32) -> Self {
        Rect::new(
            self.x - by,
            self.y - by,
            self.w + 2.0 * by,
            self.h + 2.0 * by,
        )
    }
    /// The last `w` of it, `gap` before its right edge.
    pub fn end(&self, w: f32, h: f32) -> Self {
        Rect::new(self.right() - w, self.mid() - h / 2.0, w, h)
    }
    pub fn d2d(&self) -> D2D_RECT_F {
        D2D_RECT_F {
            left: self.x,
            top: self.y,
            right: self.right(),
            bottom: self.bottom(),
        }
    }
}

/// Colour with opacity.
#[derive(Clone, Copy, PartialEq)]
pub struct Ink(pub Rgb, pub f32);

impl Ink {
    pub const fn hex(v: u32, a: f32) -> Self {
        Ink(Rgb((v >> 16) as u8, (v >> 8) as u8, v as u8), a)
    }
    pub fn fade(self, by: f32) -> Self {
        Ink(self.0, self.1 * by)
    }
    /// From this to the other, `t` 0–1.
    pub fn to(self, o: Ink, t: f32) -> Self {
        let m = |a: u8, b: u8| (a as f32 + (b as f32 - a as f32) * t).round() as u8;
        let (a, b) = (self.0, o.0);
        Ink(
            Rgb(m(a.0, b.0), m(a.1, b.1), m(a.2, b.2)),
            self.1 + (o.1 - self.1) * t,
        )
    }
    fn d2d(self) -> D2D1_COLOR_F {
        let Rgb(r, g, b) = self.0;
        D2D1_COLOR_F {
            r: r as f32 / 255.0,
            g: g as f32 / 255.0,
            b: b as f32 / 255.0,
            a: self.1,
        }
    }
}

/// Black and white, and one colour: the Windows accent.
#[derive(Clone, Copy)]
pub struct Palette {
    pub light: bool,
    /// Veil over the acrylic, and the sheet with the content.
    pub window: Ink,
    pub sheet: Ink,
    pub line: Ink,
    pub text: Ink,
    pub dim: Ink,
    pub off: Ink,
    /// Buttons, tracks and the chosen option.
    pub control: Ink,
    pub control_hot: Ink,
    pub knob: Ink,
    pub accent: Ink,
    pub on_accent: Ink,
    /// The accent in the icons, always strong enough to be seen.
    pub mark: Ink,
    /// Light on the edge of it.
    pub shine: Ink,
}

impl Palette {
    /// Over live glass the veils are thin: the one of the window covers 82% of what is behind
    /// it, and with the sheet it gets to 88%. Without it they cover everything.
    pub fn new(light: bool, accent: Rgb, glass: bool) -> Self {
        let [b, g, r] = duo::readable(accent.bgr(), light);
        let mark = Ink(Rgb(r, g, b), 1.0);
        let veil = |thin: f32| if glass { thin } else { 1.0 };
        let bright = 0.299 * accent.0 as f32 + 0.587 * accent.1 as f32 + 0.114 * accent.2 as f32;
        let on_accent = if bright > 140.0 {
            Ink::hex(0x0B0B0C, 1.0)
        } else {
            Ink::hex(0xFFFFFF, 1.0)
        };
        if light {
            Palette {
                light,
                window: Ink::hex(if glass { 0xF2F2F4 } else { 0xE4E4E7 }, veil(0.62)),
                sheet: Ink::hex(0xFFFFFF, veil(0.42)),
                line: Ink::hex(0x000000, 0.09),
                text: Ink::hex(0x111113, 1.0),
                dim: Ink::hex(0x000000, 0.58),
                off: Ink::hex(0x000000, 0.38),
                control: Ink::hex(0x000000, 0.07),
                control_hot: Ink::hex(0x000000, 0.12),
                knob: Ink::hex(0xFFFFFF, 1.0),
                accent: Ink(accent, 1.0),
                on_accent,
                mark,
                shine: Ink::hex(0xFFFFFF, 0.14),
            }
        } else {
            Palette {
                light,
                window: Ink::hex(
                    if glass {
                        WINDOW_DARK.0
                    } else {
                        WINDOW_DARK_SOLID
                    },
                    veil(WINDOW_DARK.1),
                ),
                sheet: Ink::hex(SHEET_DARK.0, veil(SHEET_DARK.1)),
                line: Ink::hex(LINE_DARK.0, LINE_DARK.1),
                text: Ink::hex(0xEDEDED, 1.0),
                dim: Ink::hex(0xFFFFFF, 0.66),
                off: Ink::hex(0xFFFFFF, 0.42),
                control: Ink::hex(0xFFFFFF, 0.1),
                control_hot: Ink::hex(0xFFFFFF, 0.15),
                knob: Ink::hex(0xEDEDED, 1.0),
                accent: Ink(accent, 1.0),
                on_accent,
                mark,
                shine: Ink::hex(0xFFFFFF, 0.035),
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum Font {
    Body,
    Strong,
    Small,
    Title,
    IconSmall,
}

#[derive(Clone, Copy, PartialEq)]
pub enum Align {
    Left,
    Center,
    Right,
}

/// What happened since the last frame.
#[derive(Default)]
pub struct Input {
    /// None when the mouse is out of the window.
    pub mouse: Option<(f32, f32)>,
    pub down: bool,
    pub pressed: bool,
    pub released: bool,
    /// Lines scrolled, up is positive.
    pub wheel: f32,
    pub chars: Vec<char>,
}

#[derive(Clone, Copy, Default)]
pub struct Touch {
    pub hover: bool,
    /// The button went down on it and is still down.
    pub held: bool,
    pub clicked: bool,
}

pub struct Ui {
    pub ctx: ID2D1DeviceContext,
    dw: IDWriteFactory,
    fonts: [IDWriteTextFormat; 5],
    glyphs: Glyphs,
    /// Icons already cut in their two colours.
    cuts: HashMap<char, Duo>,
    pub pal: Palette,
    pub input: Input,
    anims: HashMap<u64, f32>,
    /// Control that owns the mouse until the button goes up.
    active: Option<u64>,
    /// Something is still moving: another frame is needed.
    pub busy: bool,
    pub dt: f32,
    clip: Vec<Rect>,
    /// Where the controls are, so that the rest of the window can be dragged.
    pub hot: Vec<Rect>,
}

pub fn id(of: impl Hash) -> u64 {
    let mut h = DefaultHasher::new();
    of.hash(&mut h);
    h.finish()
}

impl Ui {
    pub fn new(ctx: ID2D1DeviceContext) -> Result<Self> {
        let dw: IDWriteFactory = unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)? };
        let font = |name, weight: i32, size: f32| -> Result<IDWriteTextFormat> {
            unsafe {
                let f = dw.CreateTextFormat(
                    name,
                    None,
                    DWRITE_FONT_WEIGHT(weight),
                    DWRITE_FONT_STYLE_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    size,
                    w!("pt-BR"),
                )?;
                let cut = DWRITE_TRIMMING {
                    granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                    ..Default::default()
                };
                let dots = dw.CreateEllipsisTrimmingSign(&f)?;
                f.SetTrimming(&cut, &dots)?;
                Ok(f)
            }
        };
        let (text, icons) = (w!("Segoe UI Variable Text"), w!("Segoe Fluent Icons"));
        let fonts = [
            font(text, 400, 14.0)?,
            font(text, 600, 14.0)?,
            font(text, 400, 12.5)?,
            font(w!("Segoe UI Variable Display"), 600, 22.0)?,
            font(icons, 400, 11.0)?,
        ];
        unsafe { ctx.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE) };
        Ok(Ui {
            glyphs: Glyphs::new(&ctx)?,
            cuts: HashMap::new(),
            ctx,
            dw,
            fonts,
            pal: Palette::new(false, Rgb(255, 255, 255), true),
            input: Input::default(),
            anims: HashMap::new(),
            active: None,
            busy: false,
            dt: 1.0 / 60.0,
            clip: Vec::new(),
            hot: Vec::new(),
        })
    }

    pub fn begin(&mut self, dt: f32) {
        (self.dt, self.busy) = (dt, false);
        self.hot.clear();
        self.clip.clear();
    }

    pub fn end(&mut self) {
        if self.input.released || !self.input.down {
            self.active = None;
        }
        self.input.pressed = false;
        self.input.released = false;
        self.input.wheel = 0.0;
        self.input.chars.clear();
    }

    /// Value that follows `goal`, getting there in about `secs`. Starts already there.
    pub fn follow(&mut self, key: u64, goal: f32, secs: f32) -> f32 {
        let dt = self.dt;
        let v = self.anims.entry(key).or_insert(goal);
        if (*v - goal).abs() < 0.004 {
            *v = goal;
        } else {
            *v += (goal - *v) * (1.0 - (-4.0 * dt / secs).exp());
            self.busy = true;
        }
        *v
    }

    /// Starts an animation from `from` at the next `follow`.
    pub fn restart(&mut self, key: u64, from: f32) {
        self.anims.insert(key, from);
    }

    pub fn is_active(&self, key: u64) -> bool {
        self.active == Some(key)
    }

    pub fn touch(&mut self, key: u64, r: Rect) -> Touch {
        self.hot.push(match self.clip.last() {
            Some(c) => {
                let (top, bottom) = (r.y.max(c.y), r.bottom().min(c.bottom()));
                Rect::new(r.x, top, r.w, (bottom - top).max(0.0))
            }
            None => r,
        });
        let over = self
            .input
            .mouse
            .is_some_and(|p| r.has(p) && self.clip.iter().all(|c| c.has(p)));
        if self.input.pressed && over && self.active.is_none() {
            self.active = Some(key);
        }
        let mine = self.active == Some(key);
        Touch {
            hover: over && (mine || self.active.is_none()),
            held: mine && self.input.down,
            clicked: mine && self.input.released && over,
        }
    }

    // ---- drawing

    pub fn brush(&self, c: Ink) -> Result<ID2D1SolidColorBrush> {
        unsafe { self.ctx.CreateSolidColorBrush(&c.d2d(), None) }
    }

    pub fn fill(&self, r: Rect, radius: f32, c: Ink) {
        if let Ok(b) = self.brush(c) {
            let shape = D2D1_ROUNDED_RECT {
                rect: r.d2d(),
                radiusX: radius,
                radiusY: radius,
            };
            unsafe { self.ctx.FillRoundedRectangle(&shape, &b) };
        }
    }

    pub fn outline(&self, r: Rect, radius: f32, c: Ink, width: f32) {
        if let Ok(b) = self.brush(c) {
            let shape = D2D1_ROUNDED_RECT {
                rect: r.grow(-width / 2.0).d2d(),
                radiusX: radius,
                radiusY: radius,
            };
            unsafe { self.ctx.DrawRoundedRectangle(&shape, &b, width, None) };
        }
    }

    pub fn circle(&self, at: (f32, f32), radius: f32, c: Ink) {
        if let Ok(b) = self.brush(c) {
            let shape = D2D1_ELLIPSE {
                point: Vector2 { x: at.0, y: at.1 },
                radiusX: radius,
                radiusY: radius,
            };
            unsafe { self.ctx.FillEllipse(&shape, &b) };
        }
    }

    pub fn ring(&self, at: (f32, f32), radius: f32, c: Ink, width: f32) {
        let r = Rect::new(at.0 - radius, at.1 - radius, 2.0 * radius, 2.0 * radius);
        self.outline(r, radius, c, width);
    }

    /// Rectangle painted from one point to another through evenly spaced colours.
    pub fn gradient(&self, r: Rect, radius: f32, along_x: bool, colors: &[Ink]) {
        let last = (colors.len() - 1).max(1) as f32;
        let stops: Vec<D2D1_GRADIENT_STOP> = colors
            .iter()
            .enumerate()
            .map(|(i, c)| D2D1_GRADIENT_STOP {
                position: i as f32 / last,
                color: c.d2d(),
            })
            .collect();
        let made = unsafe {
            (|| -> Result<ID2D1LinearGradientBrush> {
                let g = self.ctx.cast_target().CreateGradientStopCollection(
                    &stops,
                    D2D1_GAMMA_2_2,
                    D2D1_EXTEND_MODE_CLAMP,
                )?;
                let (from, to) = if along_x {
                    ((r.x, r.y), (r.right(), r.y))
                } else {
                    ((r.x, r.y), (r.x, r.bottom()))
                };
                let p = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                    startPoint: Vector2 {
                        x: from.0,
                        y: from.1,
                    },
                    endPoint: Vector2 { x: to.0, y: to.1 },
                };
                self.ctx.CreateLinearGradientBrush(&p, None, &g)
            })()
        };
        if let Ok(b) = made {
            let shape = D2D1_ROUNDED_RECT {
                rect: r.d2d(),
                radiusX: radius,
                radiusY: radius,
            };
            unsafe { self.ctx.FillRoundedRectangle(&shape, &b) };
        }
    }

    /// One line, centred in the height of `r`, cut with "…" when it does not fit.
    pub fn text(&self, r: Rect, s: &str, font: Font, c: Ink, align: Align) {
        let Ok(b) = self.brush(c) else { return };
        let f = &self.fonts[font as usize];
        let t: Vec<u16> = s.encode_utf16().collect();
        unsafe {
            let _ = f.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
            let _ = f.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);
            let _ = f.SetTextAlignment(match align {
                Align::Left => DWRITE_TEXT_ALIGNMENT_LEADING,
                Align::Center => DWRITE_TEXT_ALIGNMENT_CENTER,
                Align::Right => DWRITE_TEXT_ALIGNMENT_TRAILING,
            });
            self.ctx.DrawText(
                &t,
                f,
                &r.d2d(),
                &b,
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                DWRITE_MEASURING_MODE_NATURAL,
            );
        }
    }

    /// A Windows icon in two colours, in the middle of `r`.
    pub fn icon(&mut self, r: Rect, glyph: char, base: Ink, accent: Ink, upside_down: bool) {
        if !self.cuts.contains_key(&glyph)
            && let Ok(d) = self.glyphs.cut(glyph, ICON)
        {
            self.cuts.insert(glyph, d);
        }
        let (Some(d), Ok(base), Ok(accent)) =
            (self.cuts.get(&glyph), self.brush(base), self.brush(accent))
        else {
            return;
        };
        let turn = if upside_down { -1.0 } else { 1.0 };
        let at = Matrix3x2 {
            m11: turn,
            m12: 0.0,
            m21: 0.0,
            m22: turn,
            m31: r.x + r.w / 2.0,
            m32: r.mid(),
        };
        unsafe { self.ctx.SetTransform(&at) };
        d.draw(&self.ctx, &base.into(), &accent.into(), THICKEN);
        unsafe { self.ctx.SetTransform(&Matrix3x2::identity()) };
    }

    /// The body of everything that can be clicked: the shading is inside, lighter at the top and
    /// down to the colour itself at the bottom, with a light edge.
    pub fn raised(&self, r: Rect, radius: f32, c: Ink) {
        let (top, bottom) = if c.1 > 0.95 {
            (c.to(WHITE, 0.07), c.to(BLACK, 0.025))
        } else if self.pal.light {
            (c.fade(0.8), c.fade(1.12))
        } else {
            (c.fade(1.22), c.fade(0.88))
        };
        self.gradient(r, radius, false, &[top, bottom]);
        self.outline(r, radius, self.pal.shine.fade(c.1.min(0.2) * 5.0), 1.0);
    }

    pub fn width(&self, s: &str, font: Font) -> f32 {
        self.measure(s, font, f32::MAX).0
    }

    fn measure(&self, s: &str, font: Font, max: f32) -> (f32, f32) {
        let t: Vec<u16> = s.encode_utf16().collect();
        let f = &self.fonts[font as usize];
        unsafe {
            let wrap = if max < f32::MAX {
                DWRITE_WORD_WRAPPING_WRAP
            } else {
                DWRITE_WORD_WRAPPING_NO_WRAP
            };
            let _ = f.SetWordWrapping(wrap);
            let mut m = DWRITE_TEXT_METRICS::default();
            if let Ok(l) = self.dw.CreateTextLayout(&t, f, max.min(10_000.0), 10_000.0) {
                let _ = l.GetMetrics(&mut m);
            }
            (m.widthIncludingTrailingWhitespace.ceil(), m.height.ceil())
        }
    }

    /// Text that wraps from the top of `(x, y)`; returns how high it is.
    pub fn paragraph(&self, x: f32, y: f32, w: f32, s: &str, font: Font, c: Ink) -> f32 {
        let h = self.measure(s, font, w).1;
        if let Ok(b) = self.brush(c) {
            let f = &self.fonts[font as usize];
            let t: Vec<u16> = s.encode_utf16().collect();
            unsafe {
                let _ = f.SetWordWrapping(DWRITE_WORD_WRAPPING_WRAP);
                let _ = f.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_NEAR);
                let _ = f.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_LEADING);
                self.ctx.DrawText(
                    &t,
                    f,
                    &Rect::new(x, y, w, h + 2.0).d2d(),
                    &b,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    DWRITE_MEASURING_MODE_NATURAL,
                );
            }
        }
        h
    }

    pub fn push_clip(&mut self, r: Rect) {
        self.clip.push(r);
        unsafe {
            self.ctx
                .PushAxisAlignedClip(&r.d2d(), D2D1_ANTIALIAS_MODE_PER_PRIMITIVE)
        };
    }

    pub fn pop_clip(&mut self) {
        self.clip.pop();
        unsafe { self.ctx.PopAxisAlignedClip() };
    }

    /// Everything until `pop_fade` is drawn with this opacity.
    pub fn push_fade(&mut self, r: Rect, opacity: f32) {
        let all = D2D1_LAYER_PARAMETERS1 {
            contentBounds: r.d2d(),
            maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
            maskTransform: windows_numerics::Matrix3x2::identity(),
            opacity,
            layerOptions: D2D1_LAYER_OPTIONS1_NONE,
            ..Default::default()
        };
        unsafe { self.ctx.PushLayer(&all, None) };
    }

    pub fn pop_fade(&mut self) {
        unsafe { self.ctx.PopLayer() };
    }

    // ---- controls; each one goes at the right end of `r` and returns what is left of it

    pub fn switch(&mut self, name: &str, r: Rect, on: &mut bool) -> Rect {
        let at = r.end(36.0, 20.0);
        let key = id(("chave", name));
        let t = self.touch(key, at.grow(8.0));
        if t.clicked {
            *on = !*on;
        }
        let k = self.follow(key, *on as u8 as f32, 0.16);
        let p = self.pal;
        let rest = if t.hover { p.control_hot } else { p.control };
        self.raised(at, 10.0, rest.to(p.accent, k));
        let knob = p.knob.to(p.on_accent, k);
        let stretch = if t.held { 2.0 } else { 0.0 };
        let x = at.x + 2.0 + k * (16.0 - stretch);
        let shape = Rect::new(x, at.y + 2.0, 16.0 + stretch, 16.0);
        self.raised(shape, 8.0, knob);
        Rect::new(r.x, r.y, at.x - 12.0 - r.x, r.h)
    }

    /// One of a few options.
    pub fn choice<T: PartialEq + Copy>(
        &mut self,
        name: &str,
        r: Rect,
        options: &[(T, &str)],
        value: &mut T,
    ) -> Rect {
        let widths: Vec<f32> = options
            .iter()
            .map(|(_, s)| self.width(s, Font::Body) + 22.0)
            .collect();
        let total: f32 = widths.iter().sum::<f32>() + 2.0 * (options.len() - 1) as f32;
        let at = r.end(total, 27.0);
        let mut x = at.x;
        for ((v, label), w) in options.iter().zip(widths) {
            let b = Rect::new(x, at.y, w, at.h);
            let key = id(("opcao", name, *label));
            let t = self.touch(key, b);
            if t.clicked {
                *value = *v;
            }
            let k = self.follow(key, (*value == *v) as u8 as f32, 0.14);
            let p = self.pal;
            let hover = if t.hover { 0.5 } else { 0.0 };
            let by = k.max(hover * (1.0 - k));
            if by > 0.0 {
                self.raised(b, 6.0, p.control_hot.fade(by));
            }
            self.text(b, label, Font::Body, p.dim.to(p.text, k), Align::Center);
            x += w + 2.0;
        }
        Rect::new(r.x, r.y, at.x - 12.0 - r.x, r.h)
    }

    /// `step` is the smallest change; `unit` goes after the number.
    pub fn slider(
        &mut self,
        name: &str,
        r: Rect,
        range: (f32, f32),
        step: f32,
        unit: &str,
        value: &mut f32,
    ) -> Rect {
        let p = self.pal;
        let decimals = if step < 1.0 { 1 } else { 0 };
        let shown = format!("{value:.decimals$}{unit}").replace('.', ",");
        self.text(r, &shown, Font::Body, p.dim, Align::Right);
        let bar = Rect::new(r.right() - 62.0 - 170.0, r.mid() - 2.0, 170.0, 4.0);
        let key = id(("barra", name));
        let t = self.touch(key, Rect::new(bar.x - 10.0, r.mid() - 14.0, 190.0, 28.0));
        if t.held
            && let Some((x, _)) = self.input.mouse
        {
            let f = ((x - bar.x - 8.0) / (bar.w - 16.0)).clamp(0.0, 1.0);
            let v = range.0 + f * (range.1 - range.0);
            *value = ((v / step).round() * step).clamp(range.0, range.1);
        }
        let f = ((*value - range.0) / (range.1 - range.0)).clamp(0.0, 1.0);
        let x = bar.x + 8.0 + f * (bar.w - 16.0);
        self.fill(bar, 2.0, p.control_hot);
        self.fill(Rect::new(bar.x, bar.y, x - bar.x, 4.0), 2.0, p.accent);
        let grown = self.follow(id((key, 1)), (t.hover || t.held) as u8 as f32, 0.12);
        let size = 7.5 + grown;
        let knob = Rect::new(x - size, r.mid() - size, 2.0 * size, 2.0 * size);
        self.raised(knob, size, p.knob);
        if p.light {
            self.ring((x, r.mid()), 7.5 + grown, p.off, 1.0);
        }
        Rect::new(r.x, r.y, bar.x - 12.0 - r.x, r.h)
    }

    /// Returns the rest of `r` and if it was clicked.
    pub fn button(&mut self, name: &str, r: Rect, label: &str) -> (Rect, bool) {
        let w = self.width(label, Font::Body) + 28.0;
        let at = r.end(w, 28.0);
        let key = id(("botao", name));
        let t = self.touch(key, at);
        let k = self.follow(key, t.hover as u8 as f32, 0.12);
        let p = self.pal;
        let press = if t.held { 0.7 } else { 1.0 };
        self.raised(at, 6.0, p.control.to(p.control_hot, k).fade(press));
        self.text(at, label, Font::Body, p.text, Align::Center);
        (Rect::new(r.x, r.y, at.x - 8.0 - r.x, r.h), t.clicked)
    }

    /// The one button that matters in the window.
    pub fn primary(&mut self, name: &str, at: Rect, label: &str) -> bool {
        let key = id(("principal", name));
        let t = self.touch(key, at);
        let k = self.follow(key, t.hover as u8 as f32, 0.12);
        let p = self.pal;
        let white = Ink::hex(0xFFFFFF, 1.0);
        let press = if t.held { 0.8 } else { 1.0 };
        self.raised(at, 7.0, p.accent.to(white, 0.14 * k).fade(press));
        self.text(at, label, Font::Strong, p.on_accent, Align::Center);
        t.clicked
    }

    /// A colour that opens something when clicked.
    pub fn swatch(&mut self, name: &str, r: Rect, label: &str, c: Rgb) -> (Rect, bool) {
        let w = self.width(label, Font::Body) + 50.0;
        let at = r.end(w, 28.0);
        let key = id(("cor", name));
        let t = self.touch(key, at);
        let k = self.follow(key, t.hover as u8 as f32, 0.12);
        let p = self.pal;
        self.raised(at, 6.0, p.control.to(p.control_hot, k));
        self.circle((at.x + 17.0, at.mid()), 6.0, Ink(c, 1.0));
        self.ring((at.x + 17.0, at.mid()), 6.0, p.line, 1.0);
        let text = Rect::new(at.x + 31.0, at.y, at.w - 31.0, at.h);
        self.text(text, label, Font::Body, p.text, Align::Left);
        (Rect::new(r.x, r.y, at.x - 8.0 - r.x, r.h), t.clicked)
    }

    pub fn note(&mut self, r: Rect, s: &str) {
        self.text(r, s, Font::Body, self.pal.dim, Align::Right);
    }
}

/// `ID2D1RenderTarget` has the gradient maker the context hides behind a newer one.
trait AsTarget {
    fn cast_target(&self) -> &windows::Win32::Graphics::Direct2D::ID2D1RenderTarget;
}

impl AsTarget for ID2D1DeviceContext {
    fn cast_target(&self) -> &windows::Win32::Graphics::Direct2D::ID2D1RenderTarget {
        self
    }
}
