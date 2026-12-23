//! What the panel looks like: measures and colours of the plan (central-plano3), at 100% and
//! multiplied by the scale of the screen.

use kraken_core::win::WideStr;
use kraken_dock::glass::{LINE_DARK, SHEET_DARK, SHEET_EDGE, WINDOW_DARK, WINDOW_DARK_SOLID};
use kraken_dock::gpu::{self, WindowTarget, color, rect, solid, upload};
use windows::Win32::Graphics::Direct2D::{
    D2D1_ANTIALIAS_MODE_ALIASED, D2D1_DRAW_TEXT_OPTIONS_CLIP, D2D1_ELLIPSE,
    D2D1_INTERPOLATION_MODE_LINEAR, D2D1_ROUNDED_RECT, D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE,
    ID2D1DeviceContext,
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
use windows_numerics::Vector2;

use crate::ui::{self, Item, Look, Rect};
use crate::{MARGIN, WIDTH};

const RADIUS: f32 = 25.0;
const PAD: f32 = 14.0;
const GAP: f32 = 10.0;
/// The areas inside, like the tiles of the plan.
const AREA_RADIUS: f32 = 25.0;
/// The controls and the buttons inside them.
const TILE_RADIUS: f32 = 15.0;
const CALENDAR: f32 = 250.0;
const TITLE: f32 = 17.0;
const DOT: f32 = 4.0;
/// How much the shadow picture is shrunk before it is made (the card stretches it back).
const SHADOW_SHRINK: f32 = 4.0;

/// The tiles are white at 6%, the round part of a button 9%, the filled part of a bar 17%.
const AREA_ALPHA: f32 = 16.0 / 255.0;
const ROUND_ALPHA: f32 = 23.0 / 255.0;
const FILL_ALPHA: f32 = 43.0 / 255.0;
const HOVER_ALPHA: f32 = 18.0 / 255.0;
const SWITCH_OFF: f32 = 38.0 / 255.0;
const INK: [u8; 3] = [0xf1, 0xf1, 0xf2];
const DIM: [u8; 3] = [0xb6, 0xb9, 0xbc];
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

    /// Controls, notifications and calendar: the first takes what it needs; with `alone` it
    /// takes all and the other two are hidden.
    /// The sheet inside the panel and its corners: the same curve, `SHEET_EDGE` further in.
    pub fn sheet(&self) -> (Rect, f32) {
        let (p, edge) = (&self.panel, (SHEET_EDGE * self.u).round());
        let sheet = Rect {
            x: p.x + edge,
            y: p.y + edge,
            w: p.w - 2.0 * edge,
            h: p.h - 2.0 * edge,
        };
        (sheet, p.radius - edge)
    }

    pub fn areas(&self, controls: f32, alone: bool, calendar: bool) -> [Rect; 3] {
        let u = self.u;
        let p = &self.panel;
        let (pad, gap) = ((PAD * u).round(), (GAP * u).round());
        let (x, w) = (p.x + pad, p.w - 2.0 * pad);
        let y0 = p.y + pad;
        let inner = p.h - 2.0 * pad;
        if alone {
            let all = Rect {
                x,
                y: y0,
                w,
                h: inner,
            };
            let none = Rect {
                x,
                y: y0 + inner,
                w,
                h: 0.0,
            };
            return [all, none, none];
        }
        if !calendar {
            let notes = (inner - controls - gap).max(0.0);
            let none = Rect {
                x,
                y: y0 + inner,
                w,
                h: 0.0,
            };
            return [
                Rect {
                    x,
                    y: y0,
                    w,
                    h: controls,
                },
                Rect {
                    x,
                    y: y0 + controls + gap,
                    w,
                    h: notes,
                },
                none,
            ];
        }
        let rest = inner - controls - 2.0 * gap;
        let calendar = (CALENDAR * u).round().min(rest * 0.45);
        let notes = (rest - calendar).max(0.0);
        [
            Rect {
                x,
                y: y0,
                w,
                h: controls,
            },
            Rect {
                x,
                y: y0 + controls + gap,
                w,
                h: notes,
            },
            Rect {
                x,
                y: y0 + controls + gap + notes + gap,
                w,
                h: calendar,
            },
        ]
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
    small: IDWriteTextFormat,
    small_center: IDWriteTextFormat,
    small_right: IDWriteTextFormat,
    /// Two lines, cut with dots.
    body: IDWriteTextFormat,
    note: IDWriteTextFormat,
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
            small: make(TEXT, DWRITE_FONT_WEIGHT_NORMAL, 12.0, left)?,
            small_center: make(TEXT, DWRITE_FONT_WEIGHT_NORMAL, 13.0, center)?,
            small_right: make(TEXT, DWRITE_FONT_WEIGHT_NORMAL, 12.0, right)?,
            body: {
                let f = make(TEXT, DWRITE_FONT_WEIGHT_NORMAL, 13.5, left)?;
                unsafe {
                    f.SetWordWrapping(DWRITE_WORD_WRAPPING_WRAP)?;
                    f.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_NEAR)?;
                    let sign = dw.CreateEllipsisTrimmingSign(&f)?;
                    f.SetTrimming(
                        &DWRITE_TRIMMING {
                            granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                            ..Default::default()
                        },
                        &sign,
                    )?;
                }
                f
            },
            note: make(TEXT, DWRITE_FONT_WEIGHT_NORMAL, 13.0, left)?,
            percent: make(TEXT, DWRITE_FONT_WEIGHT_NORMAL, 14.0, right)?,
            icon: make(ICONS, DWRITE_FONT_WEIGHT_NORMAL, 17.0, center)?,
            icon_small: make(ICONS, DWRITE_FONT_WEIGHT_NORMAL, 13.0, center)?,
        })
    }
}

/// What changes from one drawing to the next.
pub struct View<'a> {
    pub items: &'a [Item],
    pub hover: Option<usize>,
    /// The controls take the whole panel (a page other than the main one).
    pub alone: bool,
    pub areas: [Rect; 3],
}

/// Draws the panel; moving it is the compositor's job.
pub fn draw(
    win: &mut WindowTarget,
    ctx: &ID2D1DeviceContext,
    l: &Layout,
    accent: [u8; 3],
    glass: bool,
    view: &View,
) -> Result<()> {
    let u = l.u;
    let small = |v: f32| (v / SHADOW_SHRINK).round().max(1.0) as usize;
    let (sw, sh) = (small(l.w), small(l.h));
    let px = gpu::shadow_pixels(sw, sh, small(l.margin), l.panel.radius / SHADOW_SHRINK);
    let shadow = upload(ctx, sw, sh, &px)?;
    let fonts = Fonts::new(u)?;
    let (w, h) = (l.w as u32, l.h as u32);
    win.frame(ctx, w, h, || unsafe {
        // The window is see-through: coloured text edges would look dirty.
        ctx.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
        ctx.Clear(Some(&color([0, 0, 0], 0.0)));
        ctx.DrawBitmap(
            &shadow,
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
        // The same glass as the settings: a veil over the window and a sheet inside it.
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
        let (sheet, round) = l.sheet();
        let veil = if glass { SHEET_DARK.1 } else { 1.0 };
        ctx.FillRoundedRectangle(
            &rounded(&sheet, round),
            &solid(ctx, rgb(SHEET_DARK.0), veil)?,
        );
        ctx.DrawRoundedRectangle(
            &rounded(&sheet, round),
            &solid(ctx, rgb(LINE_DARK.0), LINE_DARK.1)?,
            line,
            None,
        );
        if !view.alone {
            // Not made yet: only their names, so that the division can be seen.
            let tile = solid(ctx, [255, 255, 255], AREA_ALPHA)?;
            let ink = solid(ctx, INK, 1.0)?;
            let dot = solid(ctx, accent, 1.0)?;
            for (a, name) in view.areas[1..].iter().zip(["Notificações", "Calendário"]) {
                if a.h <= 0.0 {
                    continue;
                }
                ctx.FillRoundedRectangle(&rounded(a, AREA_RADIUS * u), &tile);
                let (tx, ty, th) = (a.x + PAD * u, a.y + 4.0 * u, 34.0 * u);
                let r = DOT * u;
                ctx.FillEllipse(
                    &D2D1_ELLIPSE {
                        point: Vector2 {
                            x: tx + r,
                            y: ty + th / 2.0,
                        },
                        radiusX: r,
                        radiusY: r,
                    },
                    &dot,
                );
                let at = Rect {
                    x: tx + 2.0 * r + 8.0 * u,
                    y: ty,
                    w: a.w - 2.0 * PAD * u,
                    h: th,
                };
                text(ctx, name, &fonts.title, &at, &ink);
            }
        }
        for (i, item) in view.items.iter().enumerate() {
            let hot = view.hover == Some(i) && item.act.is_some();
            if let Some(c) = &item.clip {
                ctx.PushAxisAlignedClip(&rect(c.x, c.y, c.w, c.h), D2D1_ANTIALIAS_MODE_ALIASED);
            }
            let drawn = item_draw(ctx, &fonts, item, hot, accent, u);
            if item.clip.is_some() {
                ctx.PopAxisAlignedClip();
            }
            drawn?;
        }
        Ok(())
    })
}

fn text(
    ctx: &ID2D1DeviceContext,
    s: &str,
    f: &IDWriteTextFormat,
    at: &Rect,
    brush: &windows::Win32::Graphics::Direct2D::ID2D1SolidColorBrush,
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
    brush: &windows::Win32::Graphics::Direct2D::ID2D1SolidColorBrush,
) {
    let mut b = [0u8; 4];
    let format = if small { &f.icon_small } else { &f.icon };
    text(ctx, c.encode_utf8(&mut b), format, at, brush);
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
    let white = |a: f32| solid(ctx, [255, 255, 255], a);
    let ink = solid(ctx, INK, 1.0)?;
    let dim = solid(ctx, DIM, 1.0)?;
    unsafe {
        match &item.look {
            Look::Header { title, back } => {
                if *back {
                    let g = Rect {
                        x: r.x,
                        y: r.y,
                        w: 24.0 * u,
                        h: r.h,
                    };
                    glyph(ctx, f, ui::BACK, &g, true, &ink);
                    let t = Rect {
                        x: r.x + 28.0 * u,
                        y: r.y,
                        w: r.w - 28.0 * u,
                        h: r.h,
                    };
                    text(ctx, title, &f.title, &t, &ink);
                } else {
                    text(ctx, title, &f.title, r, &ink);
                }
            }
            Look::Pill(label) => {
                let a = if hot { 0.14 } else { 0.08 };
                ctx.FillRoundedRectangle(&rounded(r, 10.0 * u), &white(a)?);
                let t = Rect {
                    x: r.x + 14.0 * u,
                    y: r.y,
                    w: r.w - 30.0 * u,
                    h: r.h,
                };
                if *label == "Mais" {
                    text(ctx, label, &f.strong, &t, &ink);
                    let g = Rect {
                        x: r.x + r.w - 24.0 * u,
                        y: r.y,
                        w: 16.0 * u,
                        h: r.h,
                    };
                    glyph(ctx, f, ui::GO, &g, true, &ink);
                } else {
                    let t = Rect {
                        x: r.x,
                        w: r.w,
                        ..t
                    };
                    text(ctx, label, &f.small_center, &t, &ink);
                }
            }
            Look::Tile {
                glyph: c,
                title,
                sub,
                on,
            } => {
                let a = AREA_ALPHA + if hot { 0.04 } else { 0.0 };
                ctx.FillRoundedRectangle(&rounded(r, TILE_RADIUS * u), &white(a)?);
                let cx = r.x + 10.0 * u + 18.0 * u;
                let cy = r.y + r.h / 2.0;
                let round = if *on {
                    solid(ctx, accent, 1.0)?
                } else {
                    white(ROUND_ALPHA)?
                };
                ctx.FillEllipse(
                    &D2D1_ELLIPSE {
                        point: Vector2 { x: cx, y: cy },
                        radiusX: 18.0 * u,
                        radiusY: 18.0 * u,
                    },
                    &round,
                );
                let g = Rect {
                    x: cx - 18.0 * u,
                    y: cy - 18.0 * u,
                    w: 36.0 * u,
                    h: 36.0 * u,
                };
                let on_ink = solid(ctx, ON_ACCENT, 1.0)?;
                glyph(ctx, f, *c, &g, false, if *on { &on_ink } else { &ink });
                let tx = r.x + 55.0 * u;
                let tw = r.w - 55.0 * u - 34.0 * u;
                let tw = if tw < 20.0 * u {
                    r.w - 55.0 * u - 6.0 * u
                } else {
                    tw
                };
                text(
                    ctx,
                    title,
                    &f.strong,
                    &Rect {
                        x: tx,
                        y: r.y + 9.0 * u,
                        w: tw,
                        h: 20.0 * u,
                    },
                    &ink,
                );
                text(
                    ctx,
                    sub,
                    &f.small,
                    &Rect {
                        x: tx,
                        y: r.y + 29.0 * u,
                        w: tw,
                        h: 18.0 * u,
                    },
                    &dim,
                );
            }
            Look::Arrow => {
                if hot {
                    ctx.FillRoundedRectangle(&rounded(r, TILE_RADIUS * u), &white(0.06)?);
                }
                let faint = solid(ctx, INK, 0.65)?;
                glyph(ctx, f, ui::GO, r, true, &faint);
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
                text(
                    ctx,
                    &format!("{}%", (level * 100.0).round() as i32),
                    &f.percent,
                    &pc,
                    &ink,
                );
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
                let tw = r.w - 70.0 * u;
                text(
                    ctx,
                    label,
                    &f.row,
                    &Rect {
                        x: r.x + 8.0 * u,
                        y: r.y + 4.0 * u,
                        w: tw,
                        h: 22.0 * u,
                    },
                    &ink,
                );
                text(
                    ctx,
                    sub,
                    &f.note,
                    &Rect {
                        x: r.x + 8.0 * u,
                        y: r.y + 24.0 * u,
                        w: tw,
                        h: 20.0 * u,
                    },
                    &dim,
                );
                let (sw, sh) = (42.0 * u, 24.0 * u);
                let at = Rect {
                    x: r.x + r.w - sw - 8.0 * u,
                    y: r.y + (r.h - sh) / 2.0,
                    w: sw,
                    h: sh,
                };
                let body = if *on {
                    solid(ctx, accent, 1.0)?
                } else {
                    white(SWITCH_OFF)?
                };
                ctx.FillRoundedRectangle(&rounded(&at, sh / 2.0), &body);
                let knob = if *on {
                    solid(ctx, ON_ACCENT, 1.0)?
                } else {
                    solid(ctx, [255, 255, 255], 1.0)?
                };
                let kx = if *on {
                    at.x + sw - 12.0 * u
                } else {
                    at.x + 12.0 * u
                };
                ctx.FillEllipse(
                    &D2D1_ELLIPSE {
                        point: Vector2 {
                            x: kx,
                            y: at.y + sh / 2.0,
                        },
                        radiusX: 9.0 * u,
                        radiusY: 9.0 * u,
                    },
                    &knob,
                );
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
                    let n = crate::notify::ICON as usize;
                    if let Ok(bitmap) = upload(ctx, n, n, &i.px) {
                        ctx.DrawBitmap(
                            &bitmap,
                            Some(&rect(at.x, at.y, at.w, at.h)),
                            1.0,
                            D2D1_INTERPOLATION_MODE_LINEAR,
                            None,
                            None,
                        );
                    }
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
            Look::Cross => {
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
                glyph(ctx, f, '\u{E711}', r, true, &faint);
            }
            Look::Empty(s) => {
                text(ctx, s, &f.small_center, r, &dim);
            }
            Look::Chevron(left) => {
                if hot {
                    ctx.FillRoundedRectangle(&rounded(r, 10.0 * u), &white(0.1)?);
                }
                glyph(
                    ctx,
                    f,
                    if *left { '\u{E76B}' } else { ui::GO },
                    r,
                    true,
                    &ink,
                );
            }
            Look::Month {
                year,
                month,
                today,
                holidays,
            } => {
                let cal = crate::calendar::MONTHS;
                let label = format!("{} {}", cal[*month as usize - 1], year);
                // The name of the month sits at the right of the title, left of the arrows.
                let head = Rect {
                    x: r.x,
                    y: r.y - 38.0 * u,
                    w: r.w - 78.0 * u,
                    h: 30.0 * u,
                };
                text(ctx, &label, &f.small_right, &head, &dim);
                let cw = r.w / 7.0;
                let first = crate::calendar::weekday(*year, *month, 1) as f32;
                let total = crate::calendar::days_in(*year, *month);
                let rows = ((first as u32 + total).div_ceil(7)) as f32;
                let rh = ((r.h - 22.0 * u) / rows.max(5.0)).min(32.0 * u);
                for (i, d) in ["D", "S", "T", "Q", "Q", "S", "S"].iter().enumerate() {
                    let c = Rect {
                        x: r.x + i as f32 * cw,
                        y: r.y,
                        w: cw,
                        h: 22.0 * u,
                    };
                    text(ctx, d, &f.small_center, &c, &dim);
                }
                let accent_brush = solid(ctx, accent, 1.0)?;
                let on_accent = solid(ctx, ON_ACCENT, 1.0)?;
                let holiday = solid(ctx, accent, 1.0)?;
                for day in 1..=total {
                    let slot = first as u32 + day - 1;
                    let (col, row) = ((slot % 7) as f32, (slot / 7) as f32);
                    let c = Rect {
                        x: r.x + col * cw,
                        y: r.y + 22.0 * u + row * rh,
                        w: cw,
                        h: rh,
                    };
                    let is_today = *today == Some(day);
                    if is_today {
                        ctx.FillEllipse(
                            &D2D1_ELLIPSE {
                                point: Vector2 {
                                    x: c.x + cw / 2.0,
                                    y: c.y + rh / 2.0,
                                },
                                radiusX: (rh / 2.0 - 1.0 * u).min(cw / 2.0),
                                radiusY: rh / 2.0 - 1.0 * u,
                            },
                            &accent_brush,
                        );
                    }
                    let dim_day = solid(ctx, INK, 0.9)?;
                    let brush = if is_today { &on_accent } else { &dim_day };
                    text(ctx, &day.to_string(), &f.small_center, &c, brush);
                    if holidays.contains(&day) {
                        // A small dot under the number, in the colour of the accent.
                        let (px, py) = (c.x + cw / 2.0, c.y + rh - 4.0 * u);
                        let dot = if is_today { &on_accent } else { &holiday };
                        ctx.FillEllipse(
                            &D2D1_ELLIPSE {
                                point: Vector2 { x: px, y: py },
                                radiusX: 2.0 * u,
                                radiusY: 2.0 * u,
                            },
                            dot,
                        );
                    }
                }
            }
            Look::Note(s) => text(
                ctx,
                s,
                &f.note,
                &Rect {
                    x: r.x + 2.0 * u,
                    ..*r
                },
                &dim,
            ),
        }
    }
    Ok(())
}
