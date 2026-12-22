//! What the Launchpad shows: a search field, a grid of apps in pages and the dots of the pages.
//! The window is drawn only when a key or the mouse changes something.

use std::collections::{HashMap, HashSet};

use kraken_core::win::WideStr;
use kraken_dock::gpu::{
    Gpu, Slider, WindowTarget, color, context, rect, shadow_pixels, solid, upload,
};
use kraken_dock::menu::{self, Tiles};
use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;
use windows::Win32::Graphics::Direct2D::{
    CLSID_D2D1GaussianBlur, D2D1_BITMAP_PROPERTIES1, D2D1_DRAW_TEXT_OPTIONS_CLIP, D2D1_ELLIPSE,
    D2D1_EXTEND_MODE_CLAMP, D2D1_GAUSSIANBLUR_PROP_STANDARD_DEVIATION, D2D1_IMAGE_BRUSH_PROPERTIES,
    D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC, D2D1_INTERPOLATION_MODE_LINEAR,
    D2D1_PRIMITIVE_BLEND_COPY, D2D1_PRIMITIVE_BLEND_SOURCE_OVER, D2D1_PROPERTY_TYPE_FLOAT,
    D2D1_ROUNDED_RECT, ID2D1Bitmap1, ID2D1DeviceContext,
};
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL,
    DWRITE_FONT_WEIGHT_NORMAL, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, DWRITE_PARAGRAPH_ALIGNMENT_NEAR,
    DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_WORD_WRAPPING_NO_WRAP,
    DWRITE_WORD_WRAPPING_WRAP, DWriteCreateFactory, IDWriteFactory, IDWriteTextFormat,
};
use windows::core::Result;
use windows_numerics::{Matrix3x2, Vector2};

use crate::apps::App;
use crate::loader::Ready;
use kraken_core::config::{Launchpad as Prefs, Names};

const WHITE: [u8; 3] = [255, 255, 255];
/// How far the line around the app in focus is from its icon.
const HALO: f32 = 7.0;
/// Empty pixels around that line in its picture, for its soft edge.
const HALO_SPARE: f32 = 1.0;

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
    pub fn new(w: f32, h: f32, scale: f32, cfg: &Prefs) -> Self {
        let s = scale;
        let search_w = (280.0 * s).min(w * 0.8);
        let search = rect((w - search_w) / 2.0, 30.0 * s, search_w, 36.0 * s);
        let top = 120.0 * s;
        let bottom = h - 96.0 * s;
        // The icon follows the height of the monitor, so the same look fits a small screen and
        // a big one; the grid takes the room that is left.
        let icon = (h * 0.058 * cfg.icon / 100.0).clamp(24.0 * s, 150.0 * s);
        let cols = match cfg.columns {
            0 => ((w * 0.8 / (icon * 2.1)) as usize).clamp(3, 7),
            n => n as usize,
        };
        let tile_w = (w * 0.8 / cols as f32).min(icon * 2.9);
        let rows = match cfg.rows {
            0 => (((bottom - top) / (icon + 70.0 * s)) as usize).clamp(1, 5),
            n => n as usize,
        };
        let tile_h = ((bottom - top) / rows as f32).min(icon * 1.3 + 70.0 * s);
        Layout {
            cols,
            rows,
            tile: (tile_w, tile_h),
            icon,
            origin: ((w - tile_w * cols as f32) / 2.0, top),
            search,
            dots_y: h - 56.0 * s,
            scale,
        }
    }

    pub fn per_page(&self) -> usize {
        self.cols * self.rows
    }

    /// Where the icon of tile `n` is (top left corner).
    pub fn icon_at(&self, n: usize) -> (f32, f32) {
        let t = self.tile_rect(n);
        (
            t.left + (self.tile.0 - self.icon) / 2.0,
            t.top + 14.0 * self.scale,
        )
    }

    /// The round button that hides an app in the edit mode, over the corner of its icon.
    pub fn badge_center(&self, n: usize) -> (f32, f32) {
        let (x, y) = self.icon_at(n);
        // The corner of the plate (7% in from the edge of the picture).
        let k = self.icon * 0.07;
        (x + k, y + k)
    }

    pub fn badge_at(&self, x: f32, y: f32, n: usize) -> bool {
        let c = self.badge_center(n);
        (x - c.0).hypot(y - c.1) <= 15.0 * self.scale
    }

    /// The middle of the arrow of a side (-1 left, 1 right).
    pub fn arrow_center(&self, side: i8, w: f32) -> (f32, f32) {
        let x = if side < 0 {
            44.0 * self.scale
        } else {
            w - 44.0 * self.scale
        };
        (x, self.origin.1 + self.rows as f32 * self.tile.1 / 2.0)
    }

    pub fn arrow_at(&self, x: f32, y: f32, w: f32) -> Option<i8> {
        [-1i8, 1].into_iter().find(|&side| {
            let c = self.arrow_center(side, w);
            (x - c.0).hypot(y - c.1) <= 30.0 * self.scale
        })
    }

    /// The tile of position `n` inside its page.
    pub fn tile_rect(&self, n: usize) -> D2D_RECT_F {
        let (col, row) = (n % self.cols, n / self.cols);
        rect(
            self.origin.0 + col as f32 * self.tile.0,
            self.origin.1 + row as f32 * self.tile.1,
            self.tile.0,
            self.tile.1,
        )
    }

    /// Everything that is different when the tile `n` of a page is in focus: the line around the
    /// icon and the name under it (with a little to spare).
    pub fn lit(&self, n: usize) -> D2D_RECT_F {
        let t = self.tile_rect(n);
        let (_, y) = self.icon_at(n);
        let spare = 10.0 * self.scale;
        D2D_RECT_F {
            left: t.left - spare,
            top: t.top.min(y) - spare,
            right: t.right + spare,
            bottom: t.bottom.max(y + self.icon + 46.0 * self.scale) + spare,
        }
    }

    /// Where the picture of the line around the icon of the tile `n` goes: whole pixels, so that
    /// the line stays sharp.
    pub fn halo_at(&self, n: usize) -> (f32, f32) {
        let (x, y) = self.icon_at(n);
        let out = HALO * self.scale;
        (
            (x - out).round() - HALO_SPARE,
            (y - out).round() - HALO_SPARE,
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

/// What a place of the grid shows.
pub enum Tile<'a> {
    App(&'a App),
    Folder { name: &'a str, apps: Vec<&'a App> },
}

impl Tile<'_> {
    pub fn name(&self) -> &str {
        match self {
            Tile::App(a) => &a.name,
            Tile::Folder { name, .. } => name,
        }
    }
}

/// Where a dragged app would land on the tile under it.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Drop {
    /// Into it (or together, making a folder).
    Merge,
    Before,
    After,
}

/// What is being dragged.
pub struct Drag<'a> {
    pub ghost: Tile<'a>,
    pub at: (f32, f32),
    /// The tile it came from, shown faint.
    pub hole: Option<usize>,
    /// The tile of the page under it and what would happen.
    pub target: Option<(usize, Drop)>,
}

/// The folder that is open over the grid.
pub struct FolderView<'a> {
    pub name: &'a str,
    pub apps: Vec<&'a App>,
    pub focus: usize,
    pub hole: Option<usize>,
}

/// Where the open folder and its apps are.
#[derive(Clone, Copy)]
pub struct FolderLayout {
    pub panel: D2D_RECT_F,
    pub title: D2D_RECT_F,
    cols: usize,
    tile: (f32, f32),
    origin: (f32, f32),
    pub icon: f32,
    /// How many apps one page of the folder holds: the rows that fit on the screen.
    per: usize,
}

impl FolderLayout {
    pub fn new(w: f32, h: f32, scale: f32, n: usize) -> Self {
        let s = scale;
        let cols = if w < 900.0 * s { 3 } else { 4 };
        let tile = (150.0 * s, 136.0 * s);
        let pad = 30.0 * s;
        let head = 84.0 * s;
        // What does not fit goes to more pages: the panel never leaves the screen.
        let fit = (((h * 0.94 - head - pad) / tile.1) as usize).max(1);
        let rows = n.div_ceil(cols).clamp(1, fit);
        let (pw, ph) = (
            cols as f32 * tile.0 + 2.0 * pad,
            rows as f32 * tile.1 + head + pad,
        );
        let (px, py) = ((w - pw) / 2.0, ((h - ph) / 2.0).max(10.0 * s));
        FolderLayout {
            panel: rect(px, py, pw, ph),
            title: rect(px + pad, py + 22.0 * s, pw - 2.0 * pad, 44.0 * s),
            cols,
            tile,
            origin: (px + pad, py + head),
            icon: 64.0 * s,
            per: cols * rows,
        }
    }

    /// The place of app `n` inside its page.
    pub fn tile_rect(&self, n: usize) -> D2D_RECT_F {
        let n = n % self.per;
        let (col, row) = (n % self.cols, n / self.cols);
        rect(
            self.origin.0 + col as f32 * self.tile.0,
            self.origin.1 + row as f32 * self.tile.1,
            self.tile.0,
            self.tile.1,
        )
    }

    /// The app under the point, among `n`, when the folder shows page `page`.
    pub fn tile_at(&self, x: f32, y: f32, n: usize, page: usize) -> Option<usize> {
        let (dx, dy) = (x - self.origin.0, y - self.origin.1);
        if dx < 0.0 || dy < 0.0 {
            return None;
        }
        let (col, row) = ((dx / self.tile.0) as usize, (dy / self.tile.1) as usize);
        let i = page * self.per + row * self.cols + col;
        (col < self.cols && row * self.cols + col < self.per && i < n).then_some(i)
    }

    pub fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.panel.left
            && x <= self.panel.right
            && y >= self.panel.top
            && y <= self.panel.bottom
    }

    pub fn cols(&self) -> usize {
        self.cols
    }

    pub fn per_page(&self) -> usize {
        self.per
    }
}

/// A page is being turned: the one the screen leaves, and how far (0 to 1, eased) it has gone.
#[derive(Clone, Copy)]
pub struct Slide {
    pub from: usize,
    pub t: f32,
}

/// One option of the menu of an app: a symbol and its name, in a square on top (the quick ones)
/// or in a line of the list.
/// The unit of the menu: the one of the menu of the taskbar, 35% bigger. The Launchpad takes the
/// whole screen and its icons are big; at the size of the taskbar the menu looked lost in it.
pub fn menu_unit(scale: f32) -> f32 {
    (scale / 1.25).max(1.0) * 1.35
}

pub struct MenuEntry {
    pub glyph: char,
    pub label: &'static str,
    /// Red: it can lose the user's work.
    pub danger: bool,
    pub at: D2D_RECT_F,
}

/// The options, open over the grid. The geometry is worked out by the Launchpad.
pub struct MenuView {
    pub panel: D2D_RECT_F,
    pub entries: Vec<MenuEntry>,
    pub hover: Option<usize>,
    /// The new name being typed: the panel is a field.
    pub naming: Option<String>,
    /// The options of an app: that app stays sharp over the dark.
    pub over_tile: bool,
}

pub struct View<'a> {
    pub tiles: &'a [Tile<'a>],
    pub query: &'a str,
    /// What the empty search field says instead of "Pesquisar".
    pub notice: Option<&'a str>,
    pub focus: usize,
    pub slide: Option<Slide>,
    /// The arrow the mouse is over (-1 left, 1 right).
    pub arrow: Option<i8>,
    /// The side of the screen the mouse is near: the arrow of that side shows.
    pub edge: Option<i8>,
    /// The apps are shaking (the edit mode): seconds since it began.
    pub jiggle: Option<f32>,
    pub menu: Option<MenuView>,
    /// The caret of the search field is in its visible half of the blink.
    pub caret: bool,
    pub cfg: &'a Prefs,
    pub glass: bool,
    pub drag: Option<Drag<'a>>,
    pub folder: Option<FolderView<'a>>,
}

/// The smallest rectangle with both inside.
pub fn both(a: D2D_RECT_F, b: D2D_RECT_F) -> D2D_RECT_F {
    D2D_RECT_F {
        left: a.left.min(b.left),
        top: a.top.min(b.top),
        right: a.right.max(b.right),
        bottom: a.bottom.max(b.bottom),
    }
}

fn touch(a: &D2D_RECT_F, b: &D2D_RECT_F) -> bool {
    a.left < b.right && b.left < a.right && a.top < b.bottom && b.top < a.bottom
}

pub struct Canvas {
    win: Option<WindowTarget>,
    /// The line around the app in focus.
    halo: Option<Slider>,
    ctx: ID2D1DeviceContext,
    dw: IDWriteFactory,
    label: IDWriteTextFormat,
    field: IDWriteTextFormat,
    hint: IDWriteTextFormat,
    /// The squares of the menu of the taskbar.
    tiles: Option<Tiles>,
    /// The shadow of the menu, for the size it has.
    shadow: Option<((usize, usize), ID2D1Bitmap1)>,
    /// The part of the picture that is being drawn, when it is not all of it.
    only: Option<D2D_RECT_F>,
    /// A copy of the picture, to blur what is under the menu.
    behind: Option<ID2D1Bitmap1>,
    title: IDWriteTextFormat,
    bitmaps: HashMap<(String, usize), ID2D1Bitmap1>,
    /// Asked of the thread of the icons and not here yet.
    pending: HashSet<(String, usize)>,
    /// What was asked since the last time it was sent, the first drawn first.
    wish: Vec<(String, usize)>,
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
            // The Launchpad is dark on both themes.
            let look = menu::Look::new(false, kraken_dock::read_theme().accent);
            let tiles = Tiles::new(&ctx, look, menu_unit(scale)).ok();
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
            field.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_LEADING)?;
            field.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
            field.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
            // What is in the field before anything is typed: in the middle of it.
            let hint = format(17.0)?;
            hint.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
            hint.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
            hint.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
            let title = format(22.0)?;
            title.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
            title.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
            title.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
            Ok(Canvas {
                halo: None,
                win: Some(WindowTarget::new(gpu, hwnd, w, h)?),
                ctx,
                dw,
                label,
                field,
                hint,
                tiles,
                shadow: None,
                only: None,
                behind: None,
                title,
                bitmaps: HashMap::new(),
                pending: HashSet::new(),
                wish: Vec::new(),
                scale,
            })
        }
    }

    /// Zooms, fades and blurs the whole picture, without drawing it again: the graphics card
    /// does it.
    pub fn zoom(&self, opacity: f32, scale: f32, blur: f32, centre: (f32, f32)) {
        if let Some(win) = &self.win {
            win.zoom(opacity, scale, blur, centre);
        }
    }

    /// `part`: only what is inside it changed since the last picture (`None`: anything may have).
    pub fn draw(&mut self, w: u32, h: u32, v: &View, part: Option<D2D_RECT_F>) -> Result<()> {
        let Some(mut win) = self.win.take() else {
            return Ok(());
        };
        let ctx = self.ctx.clone();
        let (fw, fh) = (w as f32, h as f32);
        let drawn = match part {
            Some(part) => win.frame_part(&ctx, part, |only| {
                self.only = only;
                let drawn = self.paint(fw, fh, v);
                self.only = None;
                drawn
            }),
            None => win.frame(&ctx, w, h, || self.paint(fw, fh, v)),
        };
        self.win = Some(win);
        drawn
    }

    /// The icon if it is here; if not, it is asked of the thread of the icons (the screen does
    /// not wait) and the app shows an empty plate until it comes.
    fn bitmap(&mut self, id: &str, size: usize) -> Option<ID2D1Bitmap1> {
        let key = (id.to_string(), size);
        if let Some(b) = self.bitmaps.get(&key) {
            return Some(b.clone());
        }
        if self.pending.insert(key.clone()) {
            self.wish.push(key);
        }
        None
    }

    /// Lets go of the icon of `id`: it changed.
    pub fn forget_icon(&mut self, id: &str) {
        self.bitmaps.retain(|(i, _), _| i != id);
        self.pending.retain(|(i, _)| i != id);
    }

    /// An icon the thread made. False if there was nothing to show with it.
    pub fn receive(&mut self, r: Ready) -> bool {
        let key = (r.id, r.size);
        let Some(img) = r.img else {
            return false;
        };
        match upload(&self.ctx, img.w, img.h, &img.px) {
            Ok(bmp) => {
                self.pending.remove(&key);
                self.bitmaps.insert(key, bmp);
                true
            }
            Err(_) => false,
        }
    }

    /// What was asked while drawing, to be sent to the thread of the icons.
    pub fn take_wish(&mut self) -> Vec<(String, usize)> {
        std::mem::take(&mut self.wish)
    }

    /// Asks for icons that are not on the screen yet, if they are not here nor asked.
    pub fn ask_more(&mut self, ids: &[&str], size: usize) -> Vec<(String, usize)> {
        let mut out = Vec::new();
        for id in ids {
            let key = (id.to_string(), size);
            if !self.bitmaps.contains_key(&key) && self.pending.insert(key.clone()) {
                out.push(key);
            }
        }
        out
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

    /// A thin light line on the edge, like the one of the taskbar.
    fn rim(&self, r: D2D_RECT_F, radius: f32, a: f32) -> Result<()> {
        let shape = D2D1_ROUNDED_RECT {
            rect: rect(
                r.left + 0.5,
                r.top + 0.5,
                r.right - r.left - 1.0,
                r.bottom - r.top - 1.0,
            ),
            radiusX: radius - 0.5,
            radiusY: radius - 0.5,
        };
        unsafe {
            self.ctx
                .DrawRoundedRectangle(&shape, &solid(&self.ctx, WHITE, a)?, 1.0, None)
        };
        Ok(())
    }

    fn round(&self, r: D2D_RECT_F, radius: f32, c: [u8; 3], a: f32) -> Result<()> {
        let shape = D2D1_ROUNDED_RECT {
            rect: r,
            radiusX: radius,
            radiusY: radius,
        };
        unsafe {
            self.ctx
                .FillRoundedRectangle(&shape, &solid(&self.ctx, c, a)?)
        };
        Ok(())
    }

    fn picture(&mut self, app: &App, x: f32, y: f32, size: f32, alpha: f32) -> Result<()> {
        // An app whose icon Windows cannot give is shown by its name alone.
        let px = size.round() as usize;
        if let Some(bmp) = self.bitmap(&app.id, px) {
            unsafe {
                self.ctx.DrawBitmap(
                    &bmp,
                    Some(&rect(x, y, size, size)),
                    alpha,
                    D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC,
                    None,
                    None,
                );
            }
        } else if self.pending.contains(&(app.id.clone(), px)) {
            // Not here yet: an empty plate where it will be.
            self.round(rect(x, y, size, size), size * 0.225, WHITE, 0.05 * alpha)?;
        }
        Ok(())
    }

    /// The icon of a tile at (x, y): the app's own, or a square with the first apps inside.
    fn icon_of(&mut self, t: &Tile, x: f32, y: f32, size: f32, alpha: f32) -> Result<()> {
        match t {
            Tile::App(a) => self.picture(a, x, y, size, alpha),
            Tile::Folder { apps, .. } => {
                self.round(rect(x, y, size, size), size * 0.22, WHITE, 0.22 * alpha)?;
                let (pad, gap) = (size * 0.1, size * 0.06);
                let small = (size - 2.0 * pad - gap) / 2.0;
                for (i, a) in apps.iter().take(4).enumerate() {
                    let (cx, cy) = (
                        x + pad + (i % 2) as f32 * (small + gap),
                        y + pad + (i / 2) as f32 * (small + gap),
                    );
                    self.picture(a, cx, cy, small, alpha)?;
                }
                Ok(())
            }
        }
    }

    /// One page of the grid, `dx` pixels to the side.
    fn page_at(&mut self, l: &Layout, v: &View, page: usize, dx: f32) -> Result<()> {
        let s = self.scale;
        let per = l.per_page();
        unsafe {
            self.ctx.SetTransform(&Matrix3x2::translation(dx, 0.0));
        }
        let first = page * per;
        let hole = v.drag.as_ref().and_then(|d| d.hole);
        for n in 0..per {
            let Some(tile) = v.tiles.get(first + n) else {
                break;
            };
            let t = l.tile_rect(n);
            if !self.shows(l.lit(n)) {
                continue;
            }
            let faint = hole == Some(first + n);
            let pad = 6.0 * s;
            let around = rect(
                t.left + pad,
                t.top + pad / 2.0,
                l.tile.0 - 2.0 * pad,
                (l.icon + 70.0 * s).min(l.tile.1 - pad),
            );
            if let Some((target, Drop::Merge)) = v.drag.as_ref().and_then(|d| d.target)
                && target == n
            {
                self.round(around, 18.0 * s, WHITE, 0.34)?;
            }
            let size = l.icon;
            let (x, y) = l.icon_at(n);
            let a = if faint { 0.25 } else { 1.0 };
            if let Some(time) = v.jiggle {
                // Each app shakes a little, out of step with the others, like on the iPhone.
                let phase = (first + n) as f32 * 1.7;
                let angle = 2.3 * (time * 36.0 + phase).sin();
                let lift = 0.8 * s * (time * 29.0 + phase * 1.3).sin();
                let centre = Vector2 {
                    x: x + size / 2.0,
                    y: y + size / 2.0,
                };
                unsafe {
                    self.ctx.SetTransform(
                        &(Matrix3x2::rotation_around(angle, centre)
                            * Matrix3x2::translation(dx, lift)),
                    );
                }
            }
            self.icon_of(tile, x, y, size, a)?;
            if v.jiggle.is_some() && matches!(tile, Tile::App(_)) && !faint {
                self.badge(l.badge_center(n))?;
            }
            let name = rect(
                t.left + 8.0 * s,
                y + size + 8.0 * s,
                l.tile.0 - 16.0 * s,
                38.0 * s,
            );
            let shown = match v.cfg.names {
                Names::Always => true,
                Names::Focus => first + n == v.focus,
                Names::Never => false,
            };
            if shown {
                self.text(tile.name(), &self.label, name, WHITE, a)?;
            }
            if let Some((target, mark)) = v.drag.as_ref().and_then(|d| d.target)
                && target == n
                && mark != Drop::Merge
            {
                // One bar for one place: the edge between two tiles is the same whether it is
                // the end of the first or the start of the next.
                let bar = 4.0 * s;
                let at = if mark == Drop::Before {
                    t.left
                } else {
                    t.right
                };
                self.round(rect(at - bar / 2.0, y, bar, size), bar / 2.0, WHITE, 0.95)?;
            }
            if v.jiggle.is_some() {
                unsafe {
                    self.ctx.SetTransform(&Matrix3x2::translation(dx, 0.0));
                }
            }
        }

        unsafe {
            self.ctx.SetTransform(&Matrix3x2::identity());
        }
        Ok(())
    }

    /// The round button of the edit mode: a minus on dark grey.
    /// The button that takes an app away while they shake: a round, dark glass button with a
    /// cross, at the corner of the plate (like the close button of a window of the Mac).
    fn badge(&self, c: (f32, f32)) -> Result<()> {
        let s = self.scale;
        let r = 12.5 * s;
        let shade = rect(
            c.0 - r - 2.0 * s,
            c.1 - r,
            2.0 * (r + 2.0 * s),
            2.0 * (r + 2.0 * s),
        );
        self.round(shade, r + 2.0 * s, [0, 0, 0], 0.22)?;
        let disc = rect(c.0 - r, c.1 - r, 2.0 * r, 2.0 * r);
        self.round(disc, r, [48, 59, 255], 1.0)?;
        self.rim(disc, r, 0.35)?;
        // The minus of the iPhone: a short white bar with round ends.
        let arm = 4.6 * s;
        let thick = 2.6 * s;
        self.round(
            rect(c.0 - arm, c.1 - thick / 2.0, 2.0 * arm, thick),
            thick / 2.0,
            WHITE,
            1.0,
        )?;
        Ok(())
    }

    /// Draws, once, the line around the app in focus. It is a picture of its own over the grid:
    /// Windows slides it, and the grid is not drawn again on the way.
    ///
    /// Only with the window already on the screen: two pictures shown in a hidden window wait for
    /// each other, and the Launchpad takes 10 to 30 ms more to open.
    fn make_halo(&self, icon: f32) -> Option<Slider> {
        let win = self.win.as_ref()?;
        let gpu = Gpu::shared().ok()?;
        let side = icon + 2.0 * HALO * self.scale;
        let radius = icon * 0.225 + HALO * self.scale;
        let size = side.ceil() as u32 + 2 * HALO_SPARE as u32;
        Slider::new(&gpu, win, &self.ctx, (size, size), || {
            let r = rect(HALO_SPARE, HALO_SPARE, side, side);
            self.round(r, radius, WHITE, 0.035)?;
            self.rim(r, radius, 0.24)
        })
        .ok()
    }

    /// Puts the line around the tile `n` of the page, sliding for `secs` from the one it leaves,
    /// or takes it away.
    pub fn light(&mut self, l: &Layout, n: Option<usize>, secs: f32) {
        if n.is_some() && self.halo.is_none() {
            self.halo = self.make_halo(l.icon);
        }
        let Some(halo) = &mut self.halo else {
            return;
        };
        match n {
            Some(n) => {
                let _ = halo.go(l.halo_at(n), secs);
            }
            None => halo.hide(),
        }
    }

    /// Is any of this inside the part that is being drawn?
    fn shows(&self, r: D2D_RECT_F) -> bool {
        self.only.is_none_or(|o| touch(&r, &o))
    }

    /// How wide each square of the menu is for these names.
    pub fn menu_cell(&self, names: &[&str], columns: usize) -> f32 {
        self.tiles.as_ref().map_or(0.0, |t| t.width(names, columns))
    }

    /// Everything but the app that was chosen goes dark, and the options open next to it: the
    /// panel and the squares are the ones of the menu of the taskbar, drawn by its own code.
    fn menu(&mut self, m: &MenuView, w: f32, h: f32) -> Result<()> {
        let Some(mut tiles) = self.tiles.take() else {
            return Ok(());
        };
        let drawn = self.menu_with(&mut tiles, m, w, h);
        self.tiles = Some(tiles);
        drawn
    }

    fn menu_with(&mut self, tiles: &mut Tiles, m: &MenuView, w: f32, h: f32) -> Result<()> {
        let u = tiles.unit();
        let radius = menu::RADIUS * u;
        // The glass shows what was there before everything went dark.
        self.snapshot()?;
        self.round(rect(0.0, 0.0, w, h), 0.0, [0, 0, 0], 0.55)?;
        self.menu_shadow(m.panel, u)?;
        self.frost(m.panel, radius)?;
        let ctx = self.ctx.clone();
        tiles.panel(&ctx, m.panel)?;
        if let Some(name) = &m.naming {
            let pad = menu::PAD * u;
            let field = rect(
                m.panel.left + pad,
                m.panel.top + pad,
                m.panel.right - m.panel.left - 2.0 * pad,
                m.panel.bottom - m.panel.top - 2.0 * pad,
            );
            self.round(field, radius - pad, WHITE, 0.08)?;
            tiles.line(&ctx, field, &format!("{name}|"))?;
            return Ok(());
        }
        for (i, e) in m.entries.iter().enumerate() {
            let lit = if m.hover == Some(i) { 1.0 } else { 0.0 };
            tiles.tile(&ctx, e.at, e.glyph, e.label, e.danger, lit)?;
        }
        Ok(())
    }

    /// The soft shadow of the menu of the taskbar, made once for each size of panel.
    fn menu_shadow(&mut self, panel: D2D_RECT_F, u: f32) -> Result<()> {
        // It is blurred anyway: made smaller and stretched.
        const SHRINK: f32 = 4.0;
        let margin = menu::SHADOW * u;
        let (w, h) = (
            panel.right - panel.left + 2.0 * margin,
            panel.bottom - panel.top + 2.0 * margin,
        );
        let small = |v: f32| (v / SHRINK).round().max(1.0) as usize;
        let size = (small(w), small(h));
        if self.shadow.as_ref().is_none_or(|(s, _)| *s != size) {
            let px = shadow_pixels(size.0, size.1, small(margin), menu::RADIUS * u / SHRINK);
            self.shadow = Some((size, upload(&self.ctx, size.0, size.1, &px)?));
        }
        if let Some((_, bmp)) = &self.shadow {
            unsafe {
                self.ctx.DrawBitmap(
                    bmp,
                    Some(&rect(panel.left - margin, panel.top - margin, w, h)),
                    1.0,
                    D2D1_INTERPOLATION_MODE_LINEAR,
                    None,
                    None,
                );
            }
        }
        Ok(())
    }

    /// Keeps a copy of the picture as it is now, for `frost`.
    fn snapshot(&mut self) -> Result<()> {
        unsafe {
            let size = self.ctx.GetPixelSize();
            if self
                .behind
                .as_ref()
                .is_none_or(|b| b.GetPixelSize() != size)
            {
                let props = D2D1_BITMAP_PROPERTIES1 {
                    pixelFormat: self.ctx.GetPixelFormat(),
                    dpiX: 96.0,
                    dpiY: 96.0,
                    ..Default::default()
                };
                self.behind = Some(self.ctx.CreateBitmap(size, None, 0, &props)?);
            }
            if let Some(behind) = &self.behind {
                behind.CopyFromRenderTarget(None, &self.ctx, None)?;
            }
        }
        Ok(())
    }

    /// Puts the copy of the picture, blurred by the graphics card, inside the rounded rectangle.
    fn frost(&mut self, panel: D2D_RECT_F, radius: f32) -> Result<()> {
        let Some(behind) = self.behind.clone() else {
            return Ok(());
        };
        unsafe {
            let size = behind.GetPixelSize();
            let blur = self.ctx.CreateEffect(&CLSID_D2D1GaussianBlur)?;
            blur.SetInput(0, &behind, true);
            blur.SetValue(
                D2D1_GAUSSIANBLUR_PROP_STANDARD_DEVIATION.0 as u32,
                D2D1_PROPERTY_TYPE_FLOAT,
                &(16.0 * self.scale).to_le_bytes(),
            )?;
            let output = blur.GetOutput()?;
            let brush = self.ctx.CreateImageBrush(
                &output,
                &D2D1_IMAGE_BRUSH_PROPERTIES {
                    sourceRectangle: rect(0.0, 0.0, size.width as f32, size.height as f32),
                    extendModeX: D2D1_EXTEND_MODE_CLAMP,
                    extendModeY: D2D1_EXTEND_MODE_CLAMP,
                    interpolationMode: D2D1_INTERPOLATION_MODE_LINEAR,
                },
                None,
            )?;
            let shape = D2D1_ROUNDED_RECT {
                rect: panel,
                radiusX: radius,
                radiusY: radius,
            };
            // In place of what is there, not over it: nothing sharp shows through.
            self.ctx.SetPrimitiveBlend(D2D1_PRIMITIVE_BLEND_COPY);
            self.ctx.FillRoundedRectangle(&shape, &brush);
            self.ctx.SetPrimitiveBlend(D2D1_PRIMITIVE_BLEND_SOURCE_OVER);
        }
        Ok(())
    }

    /// The arrows at the sides, for the pages that exist there.
    fn arrows(&mut self, l: &Layout, v: &View, w: f32, page: usize, pages: usize) -> Result<()> {
        if !v.cfg.arrows || v.folder.is_some() {
            return Ok(());
        }
        let s = self.scale;
        for side in [-1i8, 1] {
            let there = if side < 0 { page > 0 } else { page + 1 < pages };
            // Only when the mouse comes near that edge.
            if !there || (v.edge != Some(side) && v.arrow != Some(side)) {
                continue;
            }
            let c = l.arrow_center(side, w);
            let lit = if v.arrow == Some(side) { 1.0 } else { 0.0 };
            let r = (25.0 + 2.0 * lit) * s;
            // A soft dark halo, then a glass disc: it reads on a light or a dark wallpaper.
            let halo = rect(
                c.0 - r - 4.0 * s,
                c.1 - r - 4.0 * s,
                2.0 * (r + 4.0 * s),
                2.0 * (r + 4.0 * s),
            );
            self.round(halo, r + 4.0 * s, [0, 0, 0], 0.16)?;
            let disc = rect(c.0 - r, c.1 - r, 2.0 * r, 2.0 * r);
            self.round(disc, r, WHITE, 0.14 + 0.14 * lit)?;
            self.rim(disc, r, 0.16 + 0.18 * lit)?;
            // The chevron has round ends: its two tips and its corner are dots.
            let thick = 3.0 * s;
            let (dx, dy) = (4.5 * s * side as f32, 8.5 * s);
            let corner = (c.0 + dx, c.1);
            let ends = [(c.0 - dx, c.1 - dy), (c.0 - dx, c.1 + dy)];
            let brush = solid(&self.ctx, WHITE, 0.92)?;
            unsafe {
                for e in ends {
                    self.ctx.DrawLine(
                        Vector2 {
                            x: corner.0,
                            y: corner.1,
                        },
                        Vector2 { x: e.0, y: e.1 },
                        &brush,
                        thick,
                        None,
                    );
                }
            }
            for p in [corner, ends[0], ends[1]] {
                self.round(
                    rect(p.0 - thick / 2.0, p.1 - thick / 2.0, thick, thick),
                    thick / 2.0,
                    WHITE,
                    0.92,
                )?;
            }
        }
        Ok(())
    }

    fn search(&self, l: &Layout, v: &View) -> Result<()> {
        let s = self.scale;
        let field = l.search;
        let radius = (field.bottom - field.top) / 2.0;
        // Clear glass: the line and the fill let the screen behind show through.
        const LINE: f32 = 0.30;
        self.round(field, radius, [0, 0, 0], 0.22)?;
        self.round(field, radius, WHITE, 0.05)?;
        self.rim(field, radius, LINE)?;
        // The magnifier and the text are one group, in the middle of the field; it is as clear as
        // the line (the magnifier a little more) and the text goes away when typing begins.
        let mid = (field.top + field.bottom) / 2.0;
        let lens = 7.0 * s;
        let shown = if v.query.is_empty() {
            v.notice.unwrap_or("Pesquisar")
        } else {
            v.query
        };
        let format = if v.query.is_empty() {
            &self.hint
        } else {
            &self.field
        };
        let wide: Vec<u16> = shown.encode_utf16().collect();
        let mut text_w = 0.0f32;
        unsafe {
            if let Ok(layout) = self.dw.CreateTextLayout(&wide, format, 4000.0, 100.0) {
                let mut m = Default::default();
                if layout.GetMetrics(&mut m).is_ok() {
                    text_w = m.widthIncludingTrailingWhitespace;
                }
            }
        }
        let typing = !v.query.is_empty();
        // The magnifier goes away with the hint when typing begins.
        let (pad, icon_w, gap) = if typing {
            (18.0 * s, 0.0, 0.0)
        } else {
            (18.0 * s, 2.0 * lens + 4.5 * s, 10.0 * s)
        };
        let room = field.right - field.left - 2.0 * pad - icon_w - gap;
        let text_w = text_w.min(room);
        let group = icon_w + gap + text_w;
        let start = (field.left + (field.right - field.left - group) / 2.0).max(field.left + pad);
        let (cx, cy) = (start + lens, mid - 1.5 * s);
        unsafe {
            if typing {
                // No magnifier.
            } else {
                let brush = solid(&self.ctx, WHITE, LINE + 0.18)?;
                let ring = D2D1_ELLIPSE {
                    point: Vector2 { x: cx, y: cy },
                    radiusX: lens,
                    radiusY: lens,
                };
                self.ctx.DrawEllipse(&ring, &brush, 1.7 * s, None);
                let handle = lens * 0.72;
                self.ctx.DrawLine(
                    Vector2 {
                        x: cx + handle,
                        y: cy + handle,
                    },
                    Vector2 {
                        x: cx + lens + 4.5 * s,
                        y: cy + lens + 4.5 * s,
                    },
                    &brush,
                    1.9 * s,
                    None,
                );
            }
        }
        let text = rect(
            start + icon_w + gap,
            field.top,
            text_w + 4.0 * s,
            field.bottom - field.top,
        );
        if v.query.is_empty() {
            self.text(shown, &self.hint, text, WHITE, LINE + 0.05)?;
        } else {
            self.text(shown, &self.field, text, WHITE, 1.0)?;
        }
        if v.caret {
            let half = 10.0 * s;
            let caret_x = if v.query.is_empty() {
                text.left - 4.0 * s
            } else {
                text.left + text_w
            };
            self.round(
                rect(caret_x + 1.0 * s, mid - half, 1.6 * s, 2.0 * half),
                0.8 * s,
                WHITE,
                0.95,
            )?;
        }
        Ok(())
    }

    fn paint(&mut self, w: f32, h: f32, v: &View) -> Result<()> {
        let l = Layout::new(w, h, self.scale, v.cfg);
        let s = self.scale;
        unsafe {
            // A light veil over the glass, so that white text reads on any wallpaper.
            let veil = if v.glass { v.cfg.veil / 100.0 } else { 0.82 };
            self.ctx.Clear(Some(&color([0, 0, 0], veil)));
        }
        if self.shows(l.search) {
            self.search(&l, v)?;
        }

        let per = l.per_page();
        let page = v.focus / per;
        match v.slide {
            Some(sl) if sl.from != page => {
                // Both pages move: the old one leaves while the new one comes in.
                let dir = if page > sl.from { 1.0 } else { -1.0 };
                self.page_at(&l, v, sl.from, -dir * sl.t * w)?;
                self.page_at(&l, v, page, dir * (1.0 - sl.t) * w)?;
            }
            _ => self.page_at(&l, v, page, 0.0)?,
        }
        self.arrows(&l, v, w, page, v.tiles.len().div_ceil(per))?;
        if let Some(m) = &v.menu {
            self.menu(m, w, h)?;
            if let Some(tile) = v.tiles.get(v.focus).filter(|_| m.over_tile) {
                let (x, y) = l.icon_at(v.focus % per);
                self.icon_of(tile, x, y, l.icon, 1.0)?;
                let t = l.tile_rect(v.focus % per);
                let name = rect(
                    t.left + 8.0 * s,
                    y + l.icon + 8.0 * s,
                    l.tile.0 - 16.0 * s,
                    38.0 * s,
                );
                self.text(tile.name(), &self.label, name, WHITE, 1.0)?;
            }
        }

        let pages = v.tiles.len().div_ceil(per);
        if pages > 1 {
            let gap = 24.0 * s;
            let start = (w - gap * (pages as f32 - 1.0)) / 2.0;
            for p in 0..pages {
                let alpha = if p == page { 0.95 } else { 0.35 };
                let r = 4.5 * s;
                let dot = D2D1_ELLIPSE {
                    point: Vector2 {
                        x: start + p as f32 * gap,
                        y: l.dots_y,
                    },
                    radiusX: r,
                    radiusY: r,
                };
                unsafe {
                    self.ctx.FillEllipse(&dot, &solid(&self.ctx, WHITE, alpha)?);
                }
            }
        }

        if let Some(f) = &v.folder {
            self.paint_folder(w, h, f, v.drag.as_ref())?;
        }
        if let Some(d) = &v.drag {
            let size = l.icon;
            self.icon_of(
                &d.ghost,
                d.at.0 - size / 2.0,
                d.at.1 - size / 2.0,
                size,
                0.9,
            )?;
        }
        Ok(())
    }

    fn paint_folder(&mut self, w: f32, h: f32, f: &FolderView, drag: Option<&Drag>) -> Result<()> {
        let fl = FolderLayout::new(w, h, self.scale, f.apps.len());
        let s = self.scale;
        // Dims the grid behind, then the panel.
        self.round(rect(0.0, 0.0, w, h), 0.0, [0, 0, 0], 0.35)?;
        self.round(fl.panel, 26.0 * s, [34, 34, 38], 0.92)?;
        if f.name.is_empty() {
            self.text("Nome da pasta", &self.title, fl.title, WHITE, 0.45)?;
        } else {
            self.text(f.name, &self.title, fl.title, WHITE, 1.0)?;
        }
        let page = f.focus / fl.per_page();
        let first = page * fl.per_page();
        for (i, app) in f.apps.iter().enumerate().skip(first).take(fl.per_page()) {
            let t = fl.tile_rect(i);
            if i == f.focus {
                let pad = 6.0 * s;
                self.round(
                    rect(
                        t.left + pad,
                        t.top + pad / 2.0,
                        150.0 * s - 2.0 * pad,
                        136.0 * s - pad,
                    ),
                    16.0 * s,
                    WHITE,
                    0.2,
                )?;
            }
            let a = if f.hole == Some(i) && drag.is_some() {
                0.25
            } else {
                1.0
            };
            let (x, y) = (t.left + (150.0 * s - fl.icon) / 2.0, t.top + 12.0 * s);
            self.picture(app, x, y, fl.icon, a)?;
            let name = rect(
                t.left + 6.0 * s,
                y + fl.icon + 8.0 * s,
                150.0 * s - 12.0 * s,
                38.0 * s,
            );
            self.text(&app.name, &self.label, name, WHITE, a)?;
        }
        let pages = f.apps.len().div_ceil(fl.per_page());
        if pages > 1 {
            let gap = 18.0 * s;
            let start = (fl.panel.left + fl.panel.right - gap * (pages as f32 - 1.0)) / 2.0;
            for p in 0..pages {
                let alpha = if p == page { 0.95 } else { 0.35 };
                let dot = D2D1_ELLIPSE {
                    point: Vector2 {
                        x: start + p as f32 * gap,
                        y: fl.panel.bottom - 16.0 * s,
                    },
                    radiusX: 3.5 * s,
                    radiusY: 3.5 * s,
                };
                unsafe {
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

    /// What is drawn again when the focus changes has to have the whole line and the whole name
    /// inside, or a piece of them would stay on the screen.
    #[test]
    fn the_part_drawn_again_has_all_of_the_highlight() {
        for scale in [1.0, 1.25, 2.0] {
            let cfg = Prefs::default();
            let l = Layout::new(2560.0, 1440.0, scale, &cfg);
            for n in 0..l.per_page() {
                let (x, y) = l.icon_at(n);
                let grow = 9.0 * scale;
                let part = l.lit(n);
                assert!(part.left <= x - grow && part.top <= y - grow);
                assert!(part.right >= x + l.icon + grow);
                assert!(part.bottom >= y + l.icon + 46.0 * scale);
            }
        }
    }

    /// The picture of the line rests on whole pixels, around the icon and inside the part that is
    /// drawn again.
    #[test]
    fn the_line_around_the_app_stays_sharp_and_close() {
        for scale in [1.0, 1.25, 1.5, 2.0] {
            let l = Layout::new(2560.0, 1440.0, scale, &Prefs::default());
            for n in 0..l.per_page() {
                let ((hx, hy), (x, y)) = (l.halo_at(n), l.icon_at(n));
                assert_eq!((hx.fract(), hy.fract()), (0.0, 0.0));
                for d in [x - hx, y - hy] {
                    assert!((d - HALO * scale - HALO_SPARE).abs() <= 0.5);
                }
            }
        }
    }

    #[test]
    fn parts_that_do_not_touch_are_left_alone() {
        let a = rect(0.0, 0.0, 10.0, 10.0);
        assert!(touch(&a, &rect(9.0, 9.0, 5.0, 5.0)));
        assert!(!touch(&a, &rect(10.0, 0.0, 5.0, 5.0)));
        let b = both(a, rect(20.0, 5.0, 5.0, 30.0));
        assert_eq!((b.left, b.top, b.right, b.bottom), (0.0, 0.0, 25.0, 35.0));
    }

    #[test]
    fn grid_fits_the_screen_and_hits_match() {
        for (w, h) in [(1920.0, 1080.0), (1366.0, 768.0), (3840.0, 2160.0)] {
            let scale = if w > 3000.0 { 2.0 } else { 1.0 };
            let l = Layout::new(w, h, scale, &Prefs::default());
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
    fn folder_tiles_are_found_inside_the_panel() {
        for n in [2, 5, 9, 20, 60] {
            let f = FolderLayout::new(1920.0, 1080.0, 1.0, n);
            for i in 0..n {
                let t = f.tile_rect(i);
                let page = i / f.per_page();
                let hit = f.tile_at((t.left + t.right) / 2.0, (t.top + t.bottom) / 2.0, n, page);
                assert_eq!(hit, Some(i), "{n} apps, tile {i}");
                assert!(f.contains(t.left + 1.0, t.top + 1.0));
            }
            assert!(!f.contains(1.0, 1.0));
        }
    }

    #[test]
    fn big_folders_fit_the_screen_in_pages() {
        // A low screen at a high scale, and a folder with many apps.
        for (w, h, scale) in [
            (1366.0, 768.0, 2.0),
            (1920.0, 1080.0, 1.0),
            (800.0, 600.0, 1.5),
        ] {
            let f = FolderLayout::new(w, h, scale, 40);
            assert!(f.panel.top >= 0.0 && f.panel.bottom <= h, "{w}x{h}");
            assert!(f.per_page() >= 1);
            // Every app is on some page, and the last page's apps are inside the panel.
            let last = 39;
            let t = f.tile_rect(last);
            assert!(
                t.bottom <= f.panel.bottom + 0.5,
                "{w}x{h}: last app below the panel"
            );
        }
    }

    #[test]
    fn dots_are_found() {
        let l = Layout::new(1920.0, 1080.0, 1.0, &Prefs::default());
        let gap = 24.0;
        let first = (1920.0 - gap * 2.0) / 2.0;
        assert_eq!(l.dot_at(first + gap, l.dots_y, 1920.0, 3), Some(1));
        assert_eq!(l.dot_at(10.0, l.dots_y, 1920.0, 3), None);
    }
}
