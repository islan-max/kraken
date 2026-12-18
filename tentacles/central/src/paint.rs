//! What the panel looks like: measures and colours of the plan (central-plano3), at 100% and
//! multiplied by the scale of the screen.

use kraken_core::win::WideStr;
use kraken_dock::gpu::{self, WindowTarget, color, rect, solid, upload};
use windows::Win32::Graphics::Direct2D::{
    D2D1_DRAW_TEXT_OPTIONS_CLIP, D2D1_ELLIPSE, D2D1_INTERPOLATION_MODE_LINEAR, D2D1_ROUNDED_RECT,
    D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE, ID2D1DeviceContext,
};
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL,
    DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, DWRITE_WORD_WRAPPING_NO_WRAP,
    DWriteCreateFactory, IDWriteFactory,
};
use windows::core::Result;
use windows_numerics::Vector2;

use crate::{MARGIN, WIDTH};

const RADIUS: f32 = 22.0;
const PAD: f32 = 14.0;
const GAP: f32 = 10.0;
/// The areas inside, like the tiles of the plan.
const AREA_RADIUS: f32 = 15.0;
const CONTROLS: f32 = 264.0;
const CALENDAR: f32 = 250.0;
const NOTES_MIN: f32 = 60.0;
const TITLE: f32 = 17.0;
const DOT: f32 = 4.0;
/// How much the shadow picture is shrunk before it is made (the card stretches it back).
const SHADOW_SHRINK: f32 = 4.0;

/// #17181a over the glass; the plan's panel is 92% of it.
const VEIL: [u8; 3] = [0x17, 0x18, 0x1a];
const VEIL_ALPHA: f32 = 0.92;
/// Windows asks for more of the colour behind when there is no glass.
const AREA_ALPHA: f32 = 16.0 / 255.0;
const RIM_ALPHA: f32 = 29.0 / 255.0;
const INK: [u8; 3] = [0xf1, 0xf1, 0xf2];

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
    /// Controls, notifications and calendar: x, y, w, h.
    pub areas: [(f32, f32, f32, f32); 3],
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
        let (pad, gap) = ((PAD * u).round(), (GAP * u).round());
        let inner = panel.h - 2.0 * pad - 2.0 * gap;
        let controls = (CONTROLS * u).round().min(inner * 0.4);
        let calendar = (CALENDAR * u).round().min(inner * 0.35);
        let notes = (inner - controls - calendar).max(NOTES_MIN * u);
        let (x, aw) = (panel.x + pad, pw - 2.0 * pad);
        let y0 = panel.y + pad;
        let areas = [
            (x, y0, aw, controls),
            (x, y0 + controls + gap, aw, notes),
            (x, y0 + controls + gap + notes + gap, aw, calendar),
        ];
        Layout {
            u,
            w,
            h,
            margin,
            panel,
            areas,
            slide: w,
        }
    }
}

fn rounded(x: f32, y: f32, w: f32, h: f32, r: f32) -> D2D1_ROUNDED_RECT {
    D2D1_ROUNDED_RECT {
        rect: rect(x, y, w, h),
        radiusX: r,
        radiusY: r,
    }
}

/// Draws the panel once; moving it is the compositor's job.
pub fn draw(
    win: &mut WindowTarget,
    ctx: &ID2D1DeviceContext,
    l: &Layout,
    accent: [u8; 3],
    glass: bool,
    _light: bool,
) -> Result<()> {
    let u = l.u;
    let small = |v: f32| (v / SHADOW_SHRINK).round().max(1.0) as usize;
    let (sw, sh) = (small(l.w), small(l.h));
    let px = gpu::shadow_pixels(sw, sh, small(l.margin), l.panel.radius / SHADOW_SHRINK);
    let shadow = upload(ctx, sw, sh, &px)?;
    let dw: IDWriteFactory = unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)? };
    let title = unsafe {
        let f = dw.CreateTextFormat(
            WideStr::new("Segoe UI Variable Text").pcwstr(),
            None,
            DWRITE_FONT_WEIGHT_SEMI_BOLD,
            DWRITE_FONT_STYLE_NORMAL,
            DWRITE_FONT_STRETCH_NORMAL,
            TITLE * u,
            WideStr::new("pt-BR").pcwstr(),
        )?;
        f.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
        f.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
        f
    };
    let names = ["Controles", "Notificações", "Calendário"];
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
        let veil = if glass { VEIL_ALPHA } else { 1.0 };
        ctx.FillRoundedRectangle(
            &rounded(p.x, p.y, p.w, p.h, p.radius),
            &solid(ctx, VEIL, veil)?,
        );
        let line = u.round().max(1.0);
        let half = line / 2.0;
        ctx.DrawRoundedRectangle(
            &rounded(
                p.x + half,
                p.y + half,
                p.w - line,
                p.h - line,
                p.radius - half,
            ),
            &solid(ctx, [255, 255, 255], RIM_ALPHA)?,
            line,
            None,
        );
        let tile = solid(ctx, [255, 255, 255], AREA_ALPHA)?;
        let ink = solid(ctx, INK, 1.0)?;
        let dot = solid(ctx, accent, 1.0)?;
        for (&(x, y, aw, ah), name) in l.areas.iter().zip(names) {
            ctx.FillRoundedRectangle(&rounded(x, y, aw, ah, AREA_RADIUS * u), &tile);
            // Same height as the 34 px title line of the plan, 14 px from the edge.
            let (tx, ty, th) = (x + PAD * u, y + 4.0 * u, 34.0 * u);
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
            let wide: Vec<u16> = name.encode_utf16().collect();
            let layout = dw.CreateTextLayout(&wide, &title, aw - 2.0 * PAD * u, th)?;
            ctx.DrawTextLayout(
                Vector2 {
                    x: tx + 2.0 * r + 8.0 * u,
                    y: ty,
                },
                &layout,
                &ink,
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
            );
        }
        Ok(())
    })
}
