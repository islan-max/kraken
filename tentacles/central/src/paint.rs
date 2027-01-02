//! What the panel looks like: measures and colours of the plan (central-plano4), at 100% and
//! multiplied by the scale of the screen.

use kraken_core::win::WideStr;
use kraken_dock::glass::{LINE_DARK, SHEET_DARK, SHEET_EDGE, WINDOW_DARK, WINDOW_DARK_SOLID};
use kraken_dock::gpu::{self, WindowTarget, color, rect, solid, upload};
use windows::Win32::Graphics::Direct2D::Common::D2D_SIZE_U;
use windows::Win32::Graphics::Direct2D::{
    D2D1_ANTIALIAS_MODE_ALIASED, D2D1_BITMAP_OPTIONS_CANNOT_DRAW, D2D1_BITMAP_OPTIONS_CPU_READ,
    D2D1_BITMAP_OPTIONS_TARGET, D2D1_DASH_STYLE_DASH, D2D1_DRAW_TEXT_OPTIONS_CLIP, D2D1_ELLIPSE,
    D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC, D2D1_INTERPOLATION_MODE_LINEAR,
    D2D1_MAP_OPTIONS_READ, D2D1_ROUNDED_RECT, D2D1_STROKE_STYLE_PROPERTIES,
    D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE, ID2D1Bitmap1, ID2D1DeviceContext, ID2D1Factory,
    ID2D1SolidColorBrush,
};
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL,
    DWRITE_FONT_WEIGHT, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_WEIGHT_SEMI_BOLD,
    DWRITE_MEASURING_MODE_NATURAL, DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
    DWRITE_PARAGRAPH_ALIGNMENT_NEAR, DWRITE_TEXT_ALIGNMENT, DWRITE_TEXT_ALIGNMENT_CENTER,
    DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_TEXT_ALIGNMENT_TRAILING, DWRITE_TRIMMING,
    DWRITE_TRIMMING_GRANULARITY_CHARACTER, DWRITE_WORD_WRAPPING_NO_WRAP, DWRITE_WORD_WRAPPING_WRAP,
    DWriteCreateFactory, IDWriteFactory, IDWriteTextFormat,
};
use windows::core::Result;
use windows_numerics::{Matrix3x2, Vector2};

use crate::notify::Icon;
use crate::ui::{self, Item, Look, Mark, Rect};
use crate::{MARGIN, WIDTH};

const RADIUS: f32 = 25.0;
/// The blocks, as round as the panel.
pub const AREA_RADIUS: f32 = 25.0;
/// The controls and the buttons inside them.
pub const TILE_RADIUS: f32 = 15.0;
const TITLE: f32 = 16.0;
/// How much the shadow picture is shrunk before it is made (the card stretches it back).
const SHADOW_SHRINK: f32 = 4.0;

/// The tiles are white at 6%, the round part of a button 9%, the filled part of a bar 17%.
const AREA_ALPHA: f32 = 16.0 / 255.0;
const ROUND_ALPHA: f32 = 23.0 / 255.0;
const FILL_ALPHA: f32 = 43.0 / 255.0;
/// The filled part of the two bars that stand, a little stronger.
const PILLAR_ALPHA: f32 = 62.0 / 255.0;
const HOVER_ALPHA: f32 = 18.0 / 255.0;
const SWITCH_OFF: f32 = 38.0 / 255.0;
const INK: [u8; 3] = [0xf1, 0xf1, 0xf2];
const DIM: [u8; 3] = [0xb6, 0xb9, 0xbc];
const DANGER: [u8; 3] = [0xa0, 0xab, 0xff];
/// How many letters of a password are shown at once.
const SEEN: usize = 30;
/// What is written on the accent colour.
const ON_ACCENT: [u8; 3] = [0x0f, 0x1b, 0x21];

pub struct Panel {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub radius: f32,
}

/// Where everything is, in pixels of the window.
pub struct Layout {
    pub u: f32,
    pub w: f32,
    pub h: f32,
    pub margin: f32,
    pub panel: Panel,
    /// How far the picture goes to be out of the window.
    pub slide: f32,
}

impl Layout {
    /// `work` is the size of the free part of the screen.
    pub fn new(u: f32, work: (i32, i32)) -> Self {
        let margin = (MARGIN * u).round();
        let pw = (WIDTH * u).round();
        let (w, h) = (pw + 2.0 * margin, work.1 as f32);
        let panel = Panel {
            x: margin,
            y: margin,
            w: pw,
            h: (h - 2.0 * margin).max(1.0),
            radius: RADIUS * u,
        };
        Layout {
            u,
            w,
            h,
            margin,
            panel,
            slide: w,
        }
    }

    /// Where the blocks go. The glass of the window shows around them, as in the settings.
    pub fn inside(&self) -> Rect {
        let p = &self.panel;
        Rect::new(p.x, p.y, p.w, p.h).inset((SHEET_EDGE * self.u).round())
    }
}

fn rgb(hex: u32) -> [u8; 3] {
    let [_, r, g, b] = hex.to_be_bytes();
    [r, g, b]
}

fn rounded(r: &Rect, radius: f32) -> D2D1_ROUNDED_RECT {
    D2D1_ROUNDED_RECT {
        rect: rect(r.x, r.y, r.w, r.h),
        radiusX: radius,
        radiusY: radius,
    }
}

/// The text formats of one drawing.
struct Fonts {
    title: IDWriteTextFormat,
    strong: IDWriteTextFormat,
    row: IDWriteTextFormat,
    /// Under a round button, and under an app.
    tag: IDWriteTextFormat,
    tiny: IDWriteTextFormat,
    /// A number inside a round button.
    number: IDWriteTextFormat,
    small_center: IDWriteTextFormat,
    small_right: IDWriteTextFormat,
    /// Two lines, cut with dots.
    body: IDWriteTextFormat,
    note: IDWriteTextFormat,
    /// Under the name of a wide button.
    sub: IDWriteTextFormat,
    percent: IDWriteTextFormat,
    icon: IDWriteTextFormat,
    icon_small: IDWriteTextFormat,
}

impl Fonts {
    fn new(u: f32) -> Result<Self> {
        let dw: IDWriteFactory = unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)? };
        let make = |font: &str,
                    weight: DWRITE_FONT_WEIGHT,
                    size: f32,
                    align: DWRITE_TEXT_ALIGNMENT|
         -> Result<IDWriteTextFormat> {
            unsafe {
                let f = dw.CreateTextFormat(
                    WideStr::new(font).pcwstr(),
                    None,
                    weight,
                    DWRITE_FONT_STYLE_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    size * u,
                    WideStr::new("pt-BR").pcwstr(),
                )?;
                f.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
                f.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
                f.SetTextAlignment(align)?;
                dots(&dw, &f)?;
                Ok(f)
            }
        };
        const TEXT: &str = "Segoe UI Variable Text";
        const ICONS: &str = "Segoe Fluent Icons";
        let (left, center, right) = (
            DWRITE_TEXT_ALIGNMENT_LEADING,
            DWRITE_TEXT_ALIGNMENT_CENTER,
            DWRITE_TEXT_ALIGNMENT_TRAILING,
        );
        Ok(Fonts {
            title: make(TEXT, DWRITE_FONT_WEIGHT_SEMI_BOLD, TITLE, left)?,
            strong: make(TEXT, DWRITE_FONT_WEIGHT_SEMI_BOLD, 14.0, left)?,
            row: make(TEXT, DWRITE_FONT_WEIGHT_NORMAL, 15.0, left)?,
            tag: make(TEXT, DWRITE_FONT_WEIGHT_NORMAL, 12.5, center)?,
            tiny: make(TEXT, DWRITE_FONT_WEIGHT_NORMAL, 11.0, center)?,
            number: make(TEXT, DWRITE_FONT_WEIGHT_SEMI_BOLD, 14.0, center)?,
            small_center: make(TEXT, DWRITE_FONT_WEIGHT_NORMAL, 13.0, center)?,
            small_right: make(TEXT, DWRITE_FONT_WEIGHT_NORMAL, 12.0, right)?,
            body: {
                let f = make(TEXT, DWRITE_FONT_WEIGHT_NORMAL, 13.5, left)?;
                unsafe {
                    f.SetWordWrapping(DWRITE_WORD_WRAPPING_WRAP)?;
                    f.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_NEAR)?;
                    dots(&dw, &f)?;
                }
                f
            },
            note: make(TEXT, DWRITE_FONT_WEIGHT_NORMAL, 13.0, left)?,
            sub: make(TEXT, DWRITE_FONT_WEIGHT_NORMAL, 11.5, left)?,
            percent: make(TEXT, DWRITE_FONT_WEIGHT_NORMAL, 14.0, right)?,
            icon: make(ICONS, DWRITE_FONT_WEIGHT_NORMAL, 17.0, center)?,
            icon_small: make(ICONS, DWRITE_FONT_WEIGHT_NORMAL, 13.0, center)?,
        })
    }
}

/// How much darker the screen gets while a piece of it is chosen, and the line around the piece.
const CHOOSING_ALPHA: f32 = 0.45;
pub const EDGE: f32 = 2.0;
/// The size of the words that explain it.
pub const HINT: (f32, f32) = (330.0, 44.0);

/// The screen while a piece of it is chosen: all of it darker, except the piece.
pub fn choosing(
    ctx: &ID2D1DeviceContext,
    u: f32,
    accent: [u8; 3],
    piece: Option<&Rect>,
    hint: Option<&Rect>,
    words: &str,
) -> Result<()> {
    unsafe {
        ctx.Clear(Some(&color([0, 0, 0], CHOOSING_ALPHA)));
        if let Some(p) = piece {
            let edge = (EDGE * u).round();
            let around = p.inset(-edge);
            let line = solid(ctx, accent, 1.0)?;
            ctx.FillRectangle(&rect(around.x, around.y, around.w, around.h), &line);
            let inside = rect(p.x, p.y, p.w, p.h);
            ctx.PushAxisAlignedClip(&inside, D2D1_ANTIALIAS_MODE_ALIASED);
            ctx.Clear(Some(&color([0, 0, 0], 0.0)));
            ctx.PopAxisAlignedClip();
        }
        if let Some(h) = hint {
            ctx.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            let pill = rounded(h, h.h / 2.0);
            ctx.FillRoundedRectangle(&pill, &solid(ctx, rgb(WINDOW_DARK_SOLID), 1.0)?);
            let ink = solid(ctx, INK, 1.0)?;
            text(ctx, words, &Fonts::new(u)?.small_center, h, &ink);
        }
    }
    Ok(())
}

/// What is the same in all the drawings of an open panel: made once, when it opens.
pub struct Kit {
    fonts: Fonts,
    shadow: ID2D1Bitmap1,
}

impl Kit {
    pub fn new(ctx: &ID2D1DeviceContext, l: &Layout) -> Result<Self> {
        let small = |v: f32| (v / SHADOW_SHRINK).round().max(1.0) as usize;
        let (w, h) = (small(l.w), small(l.h));
        let px = gpu::shadow_pixels(w, h, small(l.margin), l.panel.radius / SHADOW_SHRINK);
        Ok(Kit {
            fonts: Fonts::new(l.u)?,
            shadow: upload(ctx, w, h, &px)?,
        })
    }
}

/// What changes from one drawing to the next.
pub struct View<'a> {
    pub items: &'a [Item],
    pub hover: Option<usize>,
    pub areas: &'a [Rect],
    pub light: Option<Spotlight>,
    pub ghost: Option<&'a Ghost>,
}

/// What the person drags: over everything, a little bigger and away from where it was.
pub struct Ghost {
    pub sheet: Rect,
    pub radius: f32,
    pub items: Vec<Item>,
    pub by: (f32, f32),
}

const GHOST_SIZE: f32 = 1.04;
const GHOST_ALPHA: f32 = 0.9;
/// What is only to be seen, while the panel is arranged.
const FAINT: f32 = 0.45;
/// The small button over another.
const BADGE: [u8; 3] = [0xe9, 0xe9, 0xe9];

/// The light that blinks over what the person asked for in the top bar.
pub struct Spotlight {
    pub rect: Rect,
    pub radius: f32,
    /// 0 (nothing) to 1.
    pub level: f32,
}

/// The inside and the line of that light, at their strongest.
const LIGHT_ALPHA: f32 = 0.34;
const LIGHT_LINE: f32 = 2.0;

/// Text cut with dots at the end of its line.
fn dots(dw: &IDWriteFactory, f: &IDWriteTextFormat) -> Result<()> {
    unsafe {
        let sign = dw.CreateEllipsisTrimmingSign(f)?;
        f.SetTrimming(
            &DWRITE_TRIMMING {
                granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                ..Default::default()
            },
            &sign,
        )
    }
}

/// Draws the panel; moving it is the compositor's job.
pub fn draw(
    win: &mut WindowTarget,
    ctx: &ID2D1DeviceContext,
    (l, kit): (&Layout, &Kit),
    accent: [u8; 3],
    glass: bool,
    view: &View,
) -> Result<()> {
    win.frame(ctx, l.w as u32, l.h as u32, || {
        scene(ctx, (l, kit), accent, glass, view)
    })
}

/// The picture itself, on whatever `ctx` is drawing to.
pub fn scene(
    ctx: &ID2D1DeviceContext,
    (l, kit): (&Layout, &Kit),
    accent: [u8; 3],
    glass: bool,
    view: &View,
) -> Result<()> {
    let u = l.u;
    let fonts = &kit.fonts;
    unsafe {
        // The window is see-through: coloured text edges would look dirty.
        ctx.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
        ctx.Clear(Some(&color([0, 0, 0], 0.0)));
        ctx.DrawBitmap(
            &kit.shadow,
            Some(&rect(0.0, 0.0, l.w, l.h)),
            1.0,
            D2D1_INTERPOLATION_MODE_LINEAR,
            None,
            None,
        );
        let p = &l.panel;
        gpu::erase(ctx, rect(p.x, p.y, p.w, p.h), p.radius)?;
        let whole = Rect {
            x: p.x,
            y: p.y,
            w: p.w,
            h: p.h,
        };
        // The same glass as the settings, seen around the sections.
        let window = if glass {
            WINDOW_DARK.0
        } else {
            WINDOW_DARK_SOLID
        };
        let veil = if glass { WINDOW_DARK.1 } else { 1.0 };
        ctx.FillRoundedRectangle(&rounded(&whole, p.radius), &solid(ctx, rgb(window), veil)?);
        let line = u.round().max(1.0);
        let half = line / 2.0;
        let edge = Rect {
            x: p.x + half,
            y: p.y + half,
            w: p.w - line,
            h: p.h - line,
        };
        ctx.DrawRoundedRectangle(
            &rounded(&edge, p.radius - half),
            &solid(ctx, rgb(LINE_DARK.0), LINE_DARK.1)?,
            line,
            None,
        );
        // Each section is a sheet like the one of the settings: darker, and blurred once more.
        let veil = if glass { SHEET_DARK.1 } else { 1.0 };
        let dark = solid(ctx, rgb(SHEET_DARK.0), veil)?;
        let rim = solid(ctx, rgb(LINE_DARK.0), LINE_DARK.1)?;
        for a in view.areas.iter().filter(|a| a.h > 0.0) {
            ctx.FillRoundedRectangle(&rounded(a, AREA_RADIUS * u), &dark);
            let edge = Rect {
                x: a.x + half,
                y: a.y + half,
                w: a.w - line,
                h: a.h - line,
            };
            ctx.DrawRoundedRectangle(&rounded(&edge, AREA_RADIUS * u - half), &rim, line, None);
        }
        for (i, item) in view.items.iter().enumerate() {
            let hot = view.hover == Some(i) && item.act.is_some();
            if let Some(c) = &item.clip {
                ctx.PushAxisAlignedClip(&rect(c.x, c.y, c.w, c.h), D2D1_ANTIALIAS_MODE_ALIASED);
            }
            let drawn = item_draw(ctx, fonts, item, hot, accent, u);
            if item.clip.is_some() {
                ctx.PopAxisAlignedClip();
            }
            drawn?;
        }
        if let Some(s) = view.light.as_ref().filter(|s| s.level > 0.0) {
            let w = LIGHT_LINE * u;
            let shape = rounded(&s.rect.inset(w / 2.0), s.radius - w / 2.0);
            let fill = solid(ctx, accent, LIGHT_ALPHA * s.level)?;
            ctx.FillRoundedRectangle(&shape, &fill);
            ctx.DrawRoundedRectangle(&shape, &solid(ctx, accent, s.level)?, w, None);
        }
        if let Some(g) = view.ghost {
            let r = &g.sheet;
            let middle = Vector2 {
                x: r.x + r.w / 2.0,
                y: r.y + r.h / 2.0,
            };
            // It does not go out of the panel.
            let edge = rect(p.x, p.y, p.w, p.h);
            ctx.PushAxisAlignedClip(&edge, D2D1_ANTIALIAS_MODE_ALIASED);
            let grow = Matrix3x2::scale_around(GHOST_SIZE, GHOST_SIZE, middle);
            ctx.SetTransform(&(grow * Matrix3x2::translation(g.by.0, g.by.1)));
            let shape = rounded(r, g.radius * u);
            ctx.FillRoundedRectangle(&shape, &solid(ctx, rgb(WINDOW_DARK_SOLID), GHOST_ALPHA)?);
            ctx.DrawRoundedRectangle(&shape, &rim, line, None);
            let mut all = g.items.iter();
            let drawn = all.try_for_each(|i| item_draw(ctx, fonts, i, false, accent, u));
            ctx.SetTransform(&Matrix3x2::identity());
            ctx.PopAxisAlignedClip();
            drawn?;
        }
        Ok(())
    }
}

fn text(
    ctx: &ID2D1DeviceContext,
    s: &str,
    f: &IDWriteTextFormat,
    at: &Rect,
    brush: &ID2D1SolidColorBrush,
) {
    let wide: Vec<u16> = s.encode_utf16().collect();
    unsafe {
        ctx.DrawText(
            &wide,
            f,
            &rect(at.x, at.y, at.w, at.h),
            brush,
            D2D1_DRAW_TEXT_OPTIONS_CLIP,
            DWRITE_MEASURING_MODE_NATURAL,
        );
    }
}

fn glyph(
    ctx: &ID2D1DeviceContext,
    f: &Fonts,
    c: char,
    at: &Rect,
    small: bool,
    brush: &ID2D1SolidColorBrush,
) {
    let mut b = [0u8; 4];
    let format = if small { &f.icon_small } else { &f.icon };
    text(ctx, c.encode_utf8(&mut b), format, at, brush);
}

fn circle(r: &Rect, radius: f32) -> D2D1_ELLIPSE {
    D2D1_ELLIPSE {
        point: Vector2 {
            x: r.x + r.w / 2.0,
            y: r.y + r.h / 2.0,
        },
        radiusX: radius,
        radiusY: radius,
    }
}

fn lighter(c: u8) -> u8 {
    c + (255 - c) / 5
}

/// A name with a smaller line under it, `left` and `right` away from the ends of the row.
fn two_lines(
    ctx: &ID2D1DeviceContext,
    f: &Fonts,
    (name, sub): (&str, &str),
    r: &Rect,
    (left, right): (f32, f32),
    u: f32,
    (ink, dim): (&ID2D1SolidColorBrush, &ID2D1SolidColorBrush),
) {
    let line = |y: f32, h: f32| Rect::new(r.x + left, r.y + y * u, r.w - left - right, h * u);
    text(ctx, name, &f.row, &line(4.0, 22.0), ink);
    text(ctx, sub, &f.note, &line(24.0, 20.0), dim);
}

/// The switch at the right end of a row.
fn toggle(ctx: &ID2D1DeviceContext, r: &Rect, on: bool, accent: [u8; 3], u: f32) -> Result<()> {
    let (w, h) = (42.0 * u, 24.0 * u);
    let at = Rect::new(r.x + r.w - w - 8.0 * u, r.y + (r.h - h) / 2.0, w, h);
    let (body, knob, x) = if on {
        let body = solid(ctx, accent, 1.0)?;
        (body, solid(ctx, ON_ACCENT, 1.0)?, w - 12.0 * u)
    } else {
        let body = solid(ctx, [255, 255, 255], SWITCH_OFF)?;
        (body, solid(ctx, [255, 255, 255], 1.0)?, 12.0 * u)
    };
    let side = Rect::new(at.x + x - 9.0 * u, at.y, 18.0 * u, h);
    unsafe {
        ctx.FillRoundedRectangle(&rounded(&at, h / 2.0), &body);
        ctx.FillEllipse(&circle(&side, 9.0 * u), &knob);
    }
    Ok(())
}

/// The icon of an app in the middle of `at`.
fn picture(ctx: &ID2D1DeviceContext, icon: &Icon, at: &Rect, side: f32, alpha: f32) {
    let n = crate::notify::ICON as usize;
    let Ok(bitmap) = upload(ctx, n, n, &icon.px) else {
        return;
    };
    let (x, y) = (at.x + (at.w - side) / 2.0, at.y + (at.h - side) / 2.0);
    unsafe {
        ctx.DrawBitmap(
            &bitmap,
            Some(&rect(x, y, side, side)),
            alpha,
            D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC,
            None,
            None,
        );
    }
}

/// Draws the panel in memory instead of on a window, over a ground of one colour: BGRA, with its
/// width and height. For the example that takes its picture, so that the look can be checked
/// without anything on the screen.
pub fn photo(
    gpu: &gpu::Gpu,
    l: &Layout,
    accent: [u8; 3],
    view: &View,
) -> Result<(u32, u32, Vec<u8>)> {
    let ctx = gpu::context(gpu)?;
    let kit = Kit::new(&ctx, l)?;
    let (w, h) = (l.w as u32, l.h as u32);
    let size = D2D_SIZE_U {
        width: w,
        height: h,
    };
    unsafe {
        let make = |o| ctx.CreateBitmap(size, None, 0, &gpu::bitmap_props(o));
        let target = make(D2D1_BITMAP_OPTIONS_TARGET)?;
        ctx.SetTarget(&target);
        ctx.BeginDraw();
        let drawn = scene(&ctx, (l, &kit), accent, false, view);
        ctx.EndDraw(None, None)?;
        ctx.SetTarget(None);
        drawn?;
        let copy = make(D2D1_BITMAP_OPTIONS_CPU_READ | D2D1_BITMAP_OPTIONS_CANNOT_DRAW)?;
        copy.CopyFromBitmap(None, &target, None)?;
        let map = copy.Map(D2D1_MAP_OPTIONS_READ)?;
        let mut px = Vec::with_capacity((w * h * 4) as usize);
        for y in 0..h as usize {
            let line = map.bits.add(y * map.pitch as usize);
            px.extend_from_slice(std::slice::from_raw_parts(line, w as usize * 4));
        }
        copy.Unmap()?;
        Ok((w, h, px))
    }
}

fn item_draw(
    ctx: &ID2D1DeviceContext,
    f: &Fonts,
    item: &Item,
    hot: bool,
    accent: [u8; 3],
    u: f32,
) -> Result<()> {
    let r = &item.rect;
    // What is only to be seen is weaker, all of it alike.
    let full = if item.faint { FAINT } else { 1.0 };
    let solid = |ctx: &ID2D1DeviceContext, c: [u8; 3], a: f32| gpu::solid(ctx, c, a * full);
    let white = |a: f32| solid(ctx, [255, 255, 255], a);
    let ink = solid(ctx, INK, 1.0)?;
    let dim = solid(ctx, DIM, 1.0)?;
    unsafe {
        match &item.look {
            Look::Header(title) => {
                if hot {
                    let r = Rect::new(r.x, r.y, r.w * 0.6, r.h);
                    ctx.FillRoundedRectangle(&rounded(&r, 12.0 * u), &white(0.06)?);
                }
                let g = Rect::new(r.x + 4.0 * u, r.y, 24.0 * u, r.h);
                glyph(ctx, f, ui::BACK, &g, true, &ink);
                let t = Rect::new(r.x + 34.0 * u, r.y, r.w - 34.0 * u, r.h);
                text(ctx, title, &f.title, &t, &ink);
            }
            Look::Title(title) => text(ctx, title, &f.title, r, &ink),
            Look::Pill(label) => {
                let a = if hot { 0.14 } else { 0.08 };
                ctx.FillRoundedRectangle(&rounded(r, r.h / 2.0), &white(a)?);
                let t = Rect::new(r.x + 8.0 * u, r.y, r.w - 16.0 * u, r.h);
                text(ctx, label, &f.small_center, &t, &ink);
            }
            Look::Round { mark, on } => {
                let round = match (*on, hot) {
                    (true, false) => solid(ctx, accent, 1.0)?,
                    (true, true) => solid(ctx, accent.map(lighter), 1.0)?,
                    (false, _) => white(ROUND_ALPHA + if hot { 0.07 } else { 0.0 })?,
                };
                ctx.FillEllipse(&circle(r, r.w / 2.0), &round);
                let on_ink = solid(ctx, ON_ACCENT, 1.0)?;
                let brush = if *on { &on_ink } else { &ink };
                match mark {
                    Mark::Glyph(c) => glyph(ctx, f, *c, r, false, brush),
                    Mark::Text(t) => text(ctx, t, &f.number, r, brush),
                }
            }
            Look::Tag(t) => {
                if hot {
                    ctx.FillRoundedRectangle(&rounded(r, r.h / 2.0), &white(0.08)?);
                }
                text(ctx, t, &f.tag, r, &ink);
            }
            Look::Wide { name, sub } => {
                let a = AREA_ALPHA + if hot { 0.05 } else { 0.0 };
                ctx.FillRoundedRectangle(&rounded(r, r.h / 2.0), &white(a)?);
                let line = |y: f32, h: f32| {
                    let x = r.h + 8.0 * u;
                    Rect::new(r.x + x, r.y + y * u, r.w - x - 10.0 * u, h * u)
                };
                text(ctx, name, &f.note, &line(5.0, 19.0), &ink);
                text(ctx, sub, &f.sub, &line(23.0, 17.0), &dim);
            }
            Look::Handle => {
                if hot {
                    ctx.FillRoundedRectangle(&rounded(r, AREA_RADIUS * u), &white(0.03)?);
                }
            }
            Look::Badge(more) => {
                let c = circle(r, 10.0 * u);
                let ground = if hot { [255; 3] } else { BADGE };
                ctx.FillEllipse(&c, &solid(ctx, ground, 1.0)?);
                let sign = solid(ctx, ON_ACCENT, 1.0)?;
                let (x, y, half) = (c.point.x, c.point.y, 4.5 * u);
                let at = |x, y| Vector2 { x, y };
                ctx.DrawLine(at(x - half, y), at(x + half, y), &sign, 1.8 * u, None);
                if *more {
                    ctx.DrawLine(at(x, y - half), at(x, y + half), &sign, 1.8 * u, None);
                }
            }
            Look::Slot(radius) => {
                let factory: ID2D1Factory = ctx.GetFactory()?;
                let dashes = D2D1_STROKE_STYLE_PROPERTIES {
                    dashStyle: D2D1_DASH_STYLE_DASH,
                    ..Default::default()
                };
                let dashes = factory.CreateStrokeStyle(&dashes, None)?;
                let line = (1.2 * u).max(1.0);
                let shape = rounded(&r.inset(line / 2.0), radius * u - line / 2.0);
                ctx.DrawRoundedRectangle(&shape, &white(0.28)?, line, &dashes);
            }
            Look::Go(label) => {
                let ground = if hot { accent.map(lighter) } else { accent };
                let shape = rounded(r, r.h / 2.0);
                ctx.FillRoundedRectangle(&shape, &solid(ctx, ground, 1.0)?);
                text(ctx, label, &f.small_center, r, &solid(ctx, ON_ACCENT, 1.0)?);
            }
            Look::Pillar { level, label } => {
                let shape = rounded(r, AREA_RADIUS * u);
                let up = r.h * level.clamp(0.0, 1.0);
                let part = rect(r.x, r.y + r.h - up, r.w, up);
                ctx.PushAxisAlignedClip(&part, D2D1_ANTIALIAS_MODE_ALIASED);
                ctx.FillRoundedRectangle(&shape, &white(PILLAR_ALPHA)?);
                ctx.PopAxisAlignedClip();
                let t = Rect::new(r.x, r.y + 14.0 * u, r.w, 22.0 * u);
                text(ctx, label, &f.number, &t, &ink);
            }
            Look::Spot(c) => {
                if hot {
                    ctx.FillEllipse(&circle(r, r.h.min(r.w) / 2.0 - 2.0 * u), &white(0.12)?);
                }
                if *c != ' ' {
                    glyph(ctx, f, *c, r, false, &ink);
                }
            }
            Look::Sound {
                icon,
                name,
                level,
                muted,
            } => {
                let shape = rounded(r, TILE_RADIUS * u);
                ctx.FillRoundedRectangle(&shape, &white(AREA_ALPHA)?);
                if !muted {
                    let part = rect(r.x, r.y, r.w * level.clamp(0.0, 1.0), r.h);
                    ctx.PushAxisAlignedClip(&part, D2D1_ANTIALIAS_MODE_ALIASED);
                    ctx.FillRoundedRectangle(&shape, &white(FILL_ALPHA)?);
                    ctx.PopAxisAlignedClip();
                }
                let g = Rect::new(r.x, r.y, r.h * 1.1, r.h);
                match icon {
                    _ if *muted => glyph(ctx, f, ui::VOLUME_OFF, &g, true, &ink),
                    Some(i) => picture(ctx, i, &g, 22.0 * u, full),
                    None => glyph(ctx, f, ui::VOLUME, &g, true, &ink),
                }
                let t = Rect::new(r.x + g.w + 6.0 * u, r.y, r.w - g.w - 72.0 * u, r.h);
                text(ctx, name, &f.row, &t, if *muted { &dim } else { &ink });
                let side = if *muted {
                    "Mudo".into()
                } else {
                    ui::percent(*level)
                };
                let pc = Rect::new(r.x + r.w - 70.0 * u, r.y, 56.0 * u, r.h);
                text(ctx, &side, &f.percent, &pc, &ink);
            }
            Look::AppIcon { icon, name, open } => {
                if hot || *open {
                    let a = if *open { 0.11 } else { 0.06 };
                    ctx.FillRoundedRectangle(&rounded(r, 12.0 * u), &white(a)?);
                }
                let g = Rect::new(r.x, r.y + 5.0 * u, r.w, 36.0 * u);
                match icon {
                    Some(i) => picture(ctx, i, &g, 34.0 * u, full),
                    None => glyph(ctx, f, ui::APP, &g, false, &ink),
                }
                let t = Rect::new(r.x + 2.0 * u, r.y + 43.0 * u, r.w - 4.0 * u, 16.0 * u);
                text(ctx, name, &f.tiny, &t, &ink);
            }
            Look::Tray => {
                ctx.FillRoundedRectangle(&rounded(r, 14.0 * u), &white(AREA_ALPHA)?);
            }
            Look::Cell { text: t, danger } => {
                let a = if hot { 0.13 } else { 0.05 };
                ctx.FillRoundedRectangle(&rounded(r, 9.0 * u), &white(a)?);
                let red = solid(ctx, DANGER, 1.0)?;
                let at = Rect::new(r.x + 10.0 * u, r.y, r.w - 20.0 * u, r.h);
                text(ctx, t, &f.note, &at, if *danger { &red } else { &ink });
            }
            Look::AppRow { icon, name, side } => {
                if hot {
                    ctx.FillRoundedRectangle(&rounded(r, 12.0 * u), &white(HOVER_ALPHA)?);
                }
                if let Some(i) = icon {
                    let g = Rect::new(r.x + 6.0 * u, r.y, 28.0 * u, r.h);
                    picture(ctx, i, &g, 26.0 * u, full);
                }
                let sw = if side.len() > 12 { 170.0 } else { 80.0 } * u;
                let t = Rect::new(r.x + 44.0 * u, r.y, r.w - 52.0 * u - sw, r.h);
                text(ctx, name, &f.row, &t, &ink);
                let s = Rect::new(r.x + r.w - sw - 8.0 * u, r.y, sw, r.h);
                text(ctx, side, &f.small_right, &s, &dim);
            }
            Look::Slider {
                glyph: c,
                label,
                level,
            } => {
                let shape = rounded(r, TILE_RADIUS * u);
                ctx.FillRoundedRectangle(&shape, &white(AREA_ALPHA)?);
                // The filled part is the same shape, cut at the level.
                let cut = rect(r.x, r.y, r.w * level.clamp(0.0, 1.0), r.h);
                ctx.PushAxisAlignedClip(&cut, D2D1_ANTIALIAS_MODE_ALIASED);
                ctx.FillRoundedRectangle(&shape, &white(FILL_ALPHA)?);
                ctx.PopAxisAlignedClip();
                let g = Rect {
                    x: r.x + 10.0 * u,
                    y: r.y,
                    w: 24.0 * u,
                    h: r.h,
                };
                glyph(ctx, f, *c, &g, false, &ink);
                let t = Rect {
                    x: r.x + 44.0 * u,
                    y: r.y,
                    w: r.w - 110.0 * u,
                    h: r.h,
                };
                text(ctx, label, &f.row, &t, &ink);
                let pc = Rect {
                    x: r.x + r.w - 70.0 * u,
                    y: r.y,
                    w: 56.0 * u,
                    h: r.h,
                };
                text(ctx, &ui::percent(*level), &f.percent, &pc, &ink);
            }
            Look::Choice { label, checked } => {
                if hot {
                    ctx.FillRoundedRectangle(&rounded(r, 12.0 * u), &white(HOVER_ALPHA)?);
                }
                text(
                    ctx,
                    label,
                    &f.row,
                    &Rect {
                        x: r.x + 8.0 * u,
                        w: r.w - 48.0 * u,
                        ..*r
                    },
                    &ink,
                );
                if *checked {
                    let acc = solid(ctx, accent, 1.0)?;
                    let g = Rect {
                        x: r.x + r.w - 36.0 * u,
                        w: 28.0 * u,
                        ..*r
                    };
                    glyph(ctx, f, ui::CHECK, &g, false, &acc);
                }
            }
            Look::Switch { label, sub, on } => {
                if hot {
                    ctx.FillRoundedRectangle(&rounded(r, 12.0 * u), &white(HOVER_ALPHA)?);
                }
                two_lines(
                    ctx,
                    f,
                    (label, sub),
                    r,
                    (8.0 * u, 70.0 * u),
                    u,
                    (&ink, &dim),
                );
                toggle(ctx, r, *on, accent, u)?;
            }
            Look::Start {
                icon,
                name,
                sub,
                on,
            } => {
                if hot {
                    ctx.FillRoundedRectangle(&rounded(r, 12.0 * u), &white(HOVER_ALPHA)?);
                }
                let g = Rect::new(r.x + 6.0 * u, r.y, 28.0 * u, r.h);
                match icon {
                    Some(i) => picture(ctx, i, &g, 26.0 * u, full),
                    None => glyph(ctx, f, ui::APP, &g, false, &dim),
                }
                two_lines(
                    ctx,
                    f,
                    (name, sub),
                    r,
                    (44.0 * u, 66.0 * u),
                    u,
                    (&ink, &dim),
                );
                toggle(ctx, r, *on, accent, u)?;
            }
            Look::Line {
                glyph: c,
                name,
                sub,
            } => {
                if hot {
                    ctx.FillRoundedRectangle(&rounded(r, 12.0 * u), &white(HOVER_ALPHA)?);
                }
                let g = Rect::new(r.x + 6.0 * u, r.y, 28.0 * u, r.h);
                glyph(ctx, f, *c, &g, false, &ink);
                two_lines(
                    ctx,
                    f,
                    (name, sub),
                    r,
                    (44.0 * u, 96.0 * u),
                    u,
                    (&ink, &dim),
                );
            }
            Look::Link(t) => {
                if hot {
                    ctx.FillRoundedRectangle(&rounded(r, r.h / 2.0), &white(0.08)?);
                }
                let at = Rect::new(r.x + 10.0 * u, r.y, r.w - 20.0 * u, r.h);
                text(ctx, t, &f.note, &at, if hot { &ink } else { &dim });
            }
            Look::Field { key, show, on } => {
                let shape = rounded(r, TILE_RADIUS * u);
                ctx.FillRoundedRectangle(&shape, &white(AREA_ALPHA + 0.03)?);
                let line = Rect::new(r.x + 0.5, r.y + 0.5, r.w - 1.0, r.h - 1.0);
                let rim = solid(ctx, accent, if *on { 0.55 } else { 0.15 })?;
                ctx.DrawRoundedRectangle(&rounded(&line, TILE_RADIUS * u), &rim, 1.0, None);
                // The end of it, which is where the person is writing, and the mark of where.
                let all = key.text().chars().count();
                let mut end = String::with_capacity(SEEN * 4 + 1);
                if *show {
                    end.extend(key.text().chars().skip(all.saturating_sub(SEEN)));
                } else {
                    end.extend(std::iter::repeat_n('•', all.min(SEEN)));
                }
                if *on {
                    end.push('|');
                }
                let at = Rect::new(r.x + 14.0 * u, r.y, r.w - 62.0 * u, r.h);
                text(ctx, &end, &f.row, &at, &ink);
            }
            Look::Shot(shot, size) => {
                if hot {
                    ctx.FillRoundedRectangle(&rounded(r, 12.0 * u), &white(HOVER_ALPHA)?);
                }
                let room = Rect::new(r.x + 8.0 * u, r.y + 6.0 * u, 114.0 * u, r.h - 12.0 * u);
                let (sw, sh) = (shot.sw as f32, shot.sh as f32);
                let by = (room.w / sw).min(room.h / sh).min(u.max(1.0));
                let (w, h) = ((sw * by).round(), (sh * by).round());
                let at = Rect::new(room.x, (room.y + (room.h - h) / 2.0).round(), w, h);
                if let Ok(b) = upload(ctx, shot.sw as usize, shot.sh as usize, &shot.small) {
                    ctx.DrawBitmap(
                        &b,
                        Some(&rect(at.x, at.y, at.w, at.h)),
                        1.0,
                        D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC,
                        None,
                        None,
                    );
                }
                let t = Rect::new(r.x + 134.0 * u, r.y, r.w - 182.0 * u, r.h);
                text(ctx, size, &f.note, &t, &dim);
            }
            Look::Pin(on) => {
                if hot {
                    ctx.FillEllipse(&circle(r, 16.0 * u), &white(0.12)?);
                }
                let (c, brush) = if *on {
                    (ui::PINNED, solid(ctx, accent, 1.0)?)
                } else {
                    (ui::PIN, solid(ctx, DIM, if hot { 1.0 } else { 0.6 })?)
                };
                glyph(ctx, f, c, r, true, &brush);
            }
            Look::Block(c) => {
                // 15% of the colour of the app over the grey of the panel (#1b1c1e).
                let mix = |ground: u8, v: u8| (ground as f32 * 0.85 + v as f32 * 0.15) as u8;
                let tint = [mix(0x1e, c[0]), mix(0x1c, c[1]), mix(0x1b, c[2])];
                ctx.FillRoundedRectangle(&rounded(r, 16.0 * u), &solid(ctx, tint, 1.0)?);
            }
            Look::Group { app, count, icon } => {
                let side = 22.0 * u;
                let at = Rect {
                    x: r.x + 10.0 * u,
                    y: r.y + 7.0 * u,
                    w: side,
                    h: side,
                };
                if let Some(i) = icon {
                    picture(ctx, i, &at, side, full);
                }
                let name = Rect {
                    x: at.x + side + 8.0 * u,
                    y: r.y + 4.0 * u,
                    w: r.w - 90.0 * u,
                    h: 28.0 * u,
                };
                text(ctx, app, &f.strong, &name, &ink);
                let faint = solid(ctx, INK, 0.7)?;
                let n = Rect {
                    x: r.x + r.w - 76.0 * u,
                    w: 40.0 * u,
                    ..name
                };
                text(ctx, &count.to_string(), &f.small_right, &n, &faint);
            }
            Look::Message {
                title,
                text: body,
                time,
            } => {
                if hot {
                    ctx.FillRoundedRectangle(&rounded(r, 10.0 * u), &white(0.05)?);
                }
                // The line over each notification.
                ctx.FillRectangle(&rect(r.x, r.y, r.w, 1.0), &white(0.07)?);
                let right = 34.0 * u;
                let t = Rect {
                    x: r.x,
                    y: r.y + 6.0 * u,
                    w: r.w - right - 46.0 * u,
                    h: 20.0 * u,
                };
                text(ctx, title, &f.strong, &t, &ink);
                let when = Rect {
                    x: r.x + r.w - right - 46.0 * u,
                    w: 46.0 * u,
                    ..t
                };
                text(ctx, time, &f.small_right, &when, &dim);
                if !body.is_empty() {
                    let b = Rect {
                        x: r.x,
                        y: r.y + 26.0 * u,
                        w: r.w - right,
                        h: 36.0 * u,
                    };
                    let soft = solid(ctx, [0xdc, 0xda, 0xd9], 1.0)?;
                    let wide: Vec<u16> = body.encode_utf16().collect();
                    ctx.DrawText(
                        &wide,
                        &f.body,
                        &rect(b.x, b.y, b.w, b.h),
                        &soft,
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                        DWRITE_MEASURING_MODE_NATURAL,
                    );
                }
            }
            Look::Cross | Look::Tiny(_) => {
                if hot {
                    ctx.FillEllipse(
                        &D2D1_ELLIPSE {
                            point: Vector2 {
                                x: r.x + r.w / 2.0,
                                y: r.y + r.h / 2.0,
                            },
                            radiusX: r.w / 2.0 - 2.0 * u,
                            radiusY: r.w / 2.0 - 2.0 * u,
                        },
                        &white(0.12)?,
                    );
                }
                let faint = solid(ctx, INK, 0.6)?;
                let c = match &item.look {
                    Look::Tiny(c) => *c,
                    _ => '\u{E711}',
                };
                glyph(ctx, f, c, r, true, &faint);
            }
            Look::Empty(s) => {
                text(ctx, s, &f.small_center, r, &dim);
            }
            Look::Note(s) => {
                let at = Rect::new(r.x + 2.0 * u, r.y, r.w - 4.0 * u, r.h);
                text(ctx, s, &f.note, &at, &dim);
            }
        }
    }
    Ok(())
}
