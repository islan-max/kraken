//! What the Launchpad shows: a search field, a grid of apps in pages and the dots of the pages.
//! The window is drawn only when a key or the mouse changes something.

use std::collections::HashMap;

use kraken_core::win::WideStr;
use kraken_dock::gpu::{Gpu, WindowTarget, color, context, rect, solid, upload};
use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;
use windows::Win32::Graphics::Direct2D::{
    D2D1_DRAW_TEXT_OPTIONS_CLIP, D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC, D2D1_ROUNDED_RECT,
    ID2D1Bitmap1, ID2D1DeviceContext,
};
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL,
    DWRITE_FONT_WEIGHT_NORMAL, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, DWRITE_PARAGRAPH_ALIGNMENT_NEAR,
    DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_WORD_WRAPPING_NO_WRAP, DWRITE_WORD_WRAPPING_WRAP,
    DWriteCreateFactory, IDWriteFactory, IDWriteTextFormat,
};
use windows::core::Result;
use windows_numerics::Vector2;

use crate::apps::App;
use crate::icon;

const WHITE: [u8; 3] = [255, 255, 255];

/// Where everything goes, in pixels of the window.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Layout {
    pub cols: usize,
    pub rows: usize,
    pub tile: (f32, f32),
    pub icon: f32,
    /// Top left corner of the grid.
    pub origin: (f32, f32),
    pub search: D2D_RECT_F,
    pub dots_y: f32,
    pub scale: f32,
}

impl Layout {
    pub fn new(w: f32, h: f32, scale: f32) -> Self {
        let s = scale;
        let search_w = (380.0 * s).min(w * 0.8);
        let search = rect((w - search_w) / 2.0, 52.0 * s, search_w, 38.0 * s);
        let top = 140.0 * s;
        let bottom = h - 96.0 * s;
        let cols = ((w * 0.8 / (150.0 * s)) as usize).clamp(3, 8);
        let tile_w = (w * 0.8 / cols as f32).min(210.0 * s);
        let rows = (((bottom - top) / (148.0 * s)) as usize).clamp(1, 5);
        let tile_h = ((bottom - top) / rows as f32).min(170.0 * s);
        Layout {
            cols,
            rows,
            tile: (tile_w, tile_h),
            icon: (tile_w * 0.5).min(tile_h * 0.55).min(104.0 * s),
            origin: ((w - tile_w * cols as f32) / 2.0, top),
            search,
            dots_y: h - 56.0 * s,
            scale,
        }
    }

    pub fn per_page(&self) -> usize {
        self.cols * self.rows
    }

    /// The tile of position `n` inside its page.
    fn tile_rect(&self, n: usize) -> D2D_RECT_F {
        let (col, row) = (n % self.cols, n / self.cols);
        rect(
            self.origin.0 + col as f32 * self.tile.0,
            self.origin.1 + row as f32 * self.tile.1,
            self.tile.0,
            self.tile.1,
        )
    }

    /// Which tile of the page is under the point, if any.
    pub fn tile_at(&self, x: f32, y: f32) -> Option<usize> {
        let (dx, dy) = (x - self.origin.0, y - self.origin.1);
        if dx < 0.0 || dy < 0.0 {
            return None;
        }
        let (col, row) = ((dx / self.tile.0) as usize, (dy / self.tile.1) as usize);
        (col < self.cols && row < self.rows).then_some(row * self.cols + col)
    }

    /// Which page a click on the dots chooses.
    pub fn dot_at(&self, x: f32, y: f32, w: f32, pages: usize) -> Option<usize> {
        let gap = 24.0 * self.scale;
        if (y - self.dots_y).abs() > gap / 2.0 {
            return None;
        }
        let first = (w - gap * (pages as f32 - 1.0)) / 2.0;
        let page = ((x - first) / gap).round();
        (page >= 0.0 && (page as usize) < pages && (x - first - page * gap).abs() < gap / 2.0)
            .then_some(page as usize)
    }
}

/// What one frame shows.
pub struct View<'a> {
    pub items: &'a [&'a App],
    pub query: &'a str,
    pub focus: usize,
    pub glass: bool,
}

pub struct Canvas {
    win: Option<WindowTarget>,
    ctx: ID2D1DeviceContext,
    dw: IDWriteFactory,
    label: IDWriteTextFormat,
    field: IDWriteTextFormat,
    bitmaps: HashMap<(String, usize), ID2D1Bitmap1>,
    scale: f32,
}

impl Canvas {
    pub fn new(
        gpu: &Gpu,
        hwnd: windows::Win32::Foundation::HWND,
        w: u32,
        h: u32,
        scale: f32,
    ) -> Result<Self> {
        unsafe {
            let ctx = context(gpu)?;
            let dw: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let format = |size: f32| -> Result<IDWriteTextFormat> {
                dw.CreateTextFormat(
                    WideStr::new("Segoe UI Variable Text").pcwstr(),
                    None,
                    DWRITE_FONT_WEIGHT_NORMAL,
                    DWRITE_FONT_STYLE_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    size * scale,
                    WideStr::new("pt-BR").pcwstr(),
                )
            };
            let label = format(13.0)?;
            label.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
            label.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_NEAR)?;
            label.SetWordWrapping(DWRITE_WORD_WRAPPING_WRAP)?;
            let field = format(17.0)?;
            field.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
            field.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
            field.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
            Ok(Canvas {
                win: Some(WindowTarget::new(gpu, hwnd, w, h)?),
                ctx,
                dw,
                label,
                field,
                bitmaps: HashMap::new(),
                scale,
            })
        }
    }

    pub fn draw(&mut self, w: u32, h: u32, v: &View) -> Result<()> {
        let Some(mut win) = self.win.take() else {
            return Ok(());
        };
        let ctx = self.ctx.clone();
        let drawn = win.frame(&ctx, w, h, || self.paint(w as f32, h as f32, v));
        self.win = Some(win);
        drawn
    }

    fn bitmap(&mut self, id: &str, size: usize) -> Result<ID2D1Bitmap1> {
        let key = (id.to_string(), size);
        if let Some(b) = self.bitmaps.get(&key) {
            return Ok(b.clone());
        }
        let px = icon::load(id, size as u32)?;
        let bmp = upload(&self.ctx, size, size, &px)?;
        self.bitmaps.insert(key, bmp.clone());
        Ok(bmp)
    }

    fn text(
        &self,
        s: &str,
        f: &IDWriteTextFormat,
        at: D2D_RECT_F,
        c: [u8; 3],
        a: f32,
    ) -> Result<()> {
        let wide: Vec<u16> = s.encode_utf16().collect();
        unsafe {
            let layout =
                self.dw
                    .CreateTextLayout(&wide, f, at.right - at.left, at.bottom - at.top)?;
            self.ctx.DrawTextLayout(
                Vector2 {
                    x: at.left,
                    y: at.top,
                },
                &layout,
                &solid(&self.ctx, c, a)?,
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
            );
        }
        Ok(())
    }

    fn paint(&mut self, w: f32, h: f32, v: &View) -> Result<()> {
        let l = Layout::new(w, h, self.scale);
        let s = self.scale;
        let round = |r: D2D_RECT_F, radius: f32| D2D1_ROUNDED_RECT {
            rect: r,
            radiusX: radius,
            radiusY: radius,
        };
        unsafe {
            // A light veil over the glass, so that white text reads on any wallpaper.
            let veil = if v.glass { 0.28 } else { 0.82 };
            self.ctx.Clear(Some(&color([0, 0, 0], veil)));

            let field = l.search;
            let radius = (field.bottom - field.top) / 2.0;
            self.ctx
                .FillRoundedRectangle(&round(field, radius), &solid(&self.ctx, WHITE, 0.16)?);
            if v.query.is_empty() {
                self.text("Pesquisar", &self.field, field, WHITE, 0.6)?;
            } else {
                self.text(v.query, &self.field, field, WHITE, 1.0)?;
            }

            let per = l.per_page();
            let page = v.focus / per;
            let first = page * per;
            for n in 0..per {
                let Some(app) = v.items.get(first + n) else {
                    break;
                };
                let t = l.tile_rect(n);
                if first + n == v.focus {
                    let pad = 6.0 * s;
                    let r = rect(
                        t.left + pad,
                        t.top + pad / 2.0,
                        l.tile.0 - 2.0 * pad,
                        l.tile.1 - pad,
                    );
                    self.ctx
                        .FillRoundedRectangle(&round(r, 18.0 * s), &solid(&self.ctx, WHITE, 0.2)?);
                }
                let size = l.icon.round() as usize;
                // An app whose icon Windows cannot give is shown by its name alone.
                let bmp = self.bitmap(&app.id, size).ok();
                let (x, y) = (t.left + (l.tile.0 - size as f32) / 2.0, t.top + 14.0 * s);
                if let Some(bmp) = bmp {
                    self.ctx.DrawBitmap(
                        &bmp,
                        Some(&rect(x, y, size as f32, size as f32)),
                        1.0,
                        D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC,
                        None,
                        None,
                    );
                }
                let name = rect(
                    t.left + 8.0 * s,
                    y + size as f32 + 8.0 * s,
                    l.tile.0 - 16.0 * s,
                    38.0 * s,
                );
                self.text(&app.name, &self.label, name, WHITE, 1.0)?;
            }

            let pages = v.items.len().div_ceil(per);
            if pages > 1 {
                let gap = 24.0 * s;
                let start = (w - gap * (pages as f32 - 1.0)) / 2.0;
                for p in 0..pages {
                    let alpha = if p == page { 0.95 } else { 0.35 };
                    let r = 4.5 * s;
                    let dot = windows::Win32::Graphics::Direct2D::D2D1_ELLIPSE {
                        point: Vector2 {
                            x: start + p as f32 * gap,
                            y: l.dots_y,
                        },
                        radiusX: r,
                        radiusY: r,
                    };
                    self.ctx.FillEllipse(&dot, &solid(&self.ctx, WHITE, alpha)?);
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grid_fits_the_screen_and_hits_match() {
        for (w, h) in [(1920.0, 1080.0), (1366.0, 768.0), (3840.0, 2160.0)] {
            let scale = if w > 3000.0 { 2.0 } else { 1.0 };
            let l = Layout::new(w, h, scale);
            assert!(l.cols * l.rows >= 3);
            assert!(l.origin.0 >= 0.0);
            assert!(l.origin.1 + l.rows as f32 * l.tile.1 <= h);
            for n in 0..l.per_page() {
                let t = l.tile_rect(n);
                let hit = l.tile_at((t.left + t.right) / 2.0, (t.top + t.bottom) / 2.0);
                assert_eq!(hit, Some(n));
            }
            assert_eq!(l.tile_at(1.0, 1.0), None);
        }
    }

    #[test]
    fn dots_are_found() {
        let l = Layout::new(1920.0, 1080.0, 1.0);
        let gap = 24.0;
        let first = (1920.0 - gap * 2.0) / 2.0;
        assert_eq!(l.dot_at(first + gap, l.dots_y, 1920.0, 3), Some(1));
        assert_eq!(l.dot_at(10.0, l.dots_y, 1920.0, 3), None);
    }
}
