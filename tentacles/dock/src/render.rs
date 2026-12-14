//! Software drawing of the dock into a premultiplied BGRA buffer (for UpdateLayeredWindow).
//! Temporary: the polished look moves to Direct2D/DirectComposition in the visual phase.

use crate::icons::{Image, resize};

/// Sizes in physical pixels for one monitor.
#[derive(Clone, Copy)]
pub struct Metrics {
    pub icon: usize,
    pub hover_icon: usize,
    pub gap: usize,
    /// Space left and right of the icons.
    pub pad: usize,
    /// Space above the icons, and below them (where the dots go).
    pub pad_top: usize,
    pub pad_bottom: usize,
    pub radius: f32,
    pub bottom: usize,
    /// Free space above the icons for the hover zoom and the attention bounce.
    pub headroom: usize,
}

/// How far the hover wave reaches, in icons to each side.
const WAVE_REACH: f32 = 1.5;

impl Metrics {
    /// `icon` is the icon size in logical pixels (60 by default); everything else follows it.
    /// Proportions measured on MyDockFinder at 1080p (icon 60, magnified 70, 70 px per slot).
    pub fn new(scale: f32, icon: f32) -> Self {
        let k = icon / 60.0;
        let px = |v: f32| (v * scale * k).round() as usize;
        let icon = px(60.0);
        let hover_icon = px(70.0);
        Metrics {
            icon,
            hover_icon,
            gap: px(10.0),
            pad: px(10.0),
            pad_top: px(4.0),
            pad_bottom: px(13.0),
            // Same radius as the rounded corners DWM gives the glass behind the panel.
            radius: 8.0 * scale,
            bottom: px(6.0),
            headroom: hover_icon - icon + px(16.0),
        }
    }

    pub fn panel_height(&self) -> usize {
        self.icon + self.pad_top + self.pad_bottom
    }

    pub fn window_height(&self) -> usize {
        self.panel_height() + self.bottom + self.headroom
    }

    fn row(&self, n: usize) -> f32 {
        let n = n.max(1) as f32;
        n * self.icon as f32 + (n - 1.0) * self.gap as f32
    }

    /// The window is wide enough for the row fully magnified on either side.
    pub fn window_width(&self, n: usize) -> usize {
        let side = (self.hover_icon - self.icon) as f32 * (WAVE_REACH + 1.0);
        (self.row(n) + 2.0 * (self.pad as f32 + side)).ceil() as usize
    }

    /// Where each icon goes with the mouse at `mouse` (window x) and the wave at `zoom` (0–1).
    /// The point under the mouse stays put while the icons around it grow.
    pub fn layout(&self, n: usize, mouse: Option<f32>, zoom: f32) -> Layout {
        let w = self.window_width(n);
        let icon = self.icon as f32;
        let step = icon + self.gap as f32;
        let base = (w as f32 - self.row(n)) / 2.0;
        let grow = (self.hover_icon - self.icon) as f32 * zoom.clamp(0.0, 1.0);
        let mut extra = vec![0.0f32; n];
        let mut left = 0.0;
        if let Some(mx) = mouse {
            for (i, e) in extra.iter_mut().enumerate() {
                let x = base + i as f32 * step;
                let d = ((x + icon / 2.0 - mx) / step).abs();
                if d < WAVE_REACH {
                    *e = grow * 0.5 * (1.0 + (std::f32::consts::PI * d / WAVE_REACH).cos());
                }
                left += *e * ((mx - x) / icon).clamp(0.0, 1.0);
            }
        }
        let mut x = base - left;
        let start = x;
        let slots: Vec<(f32, f32)> = extra
            .iter()
            .map(|e| {
                let slot = (x, icon + e);
                x += icon + e + self.gap as f32;
                slot
            })
            .collect();
        let end = x - self.gap as f32;
        Layout {
            w,
            panel: (start - self.pad as f32, end - start + 2.0 * self.pad as f32),
            slots,
        }
    }
}

/// Result of [`Metrics::layout`], in window pixels.
pub struct Layout {
    pub w: usize,
    /// Left x and width of the panel.
    pub panel: (f32, f32),
    /// Left x and size of each icon.
    pub slots: Vec<(f32, f32)>,
}

/// Colours of the dock, from the Windows theme (BGR).
#[derive(Clone, Copy)]
pub struct Theme {
    pub fill: [u8; 3],
    /// Fill over the acrylic glass: almost clear, but not zero so the panel still takes clicks.
    pub fill_alpha: f32,
    /// Fill when there is no glass.
    pub solid_alpha: f32,
    /// Tint of the acrylic glass, 0xAABBGGRR. 25% like MyDockFinder's default (blur_dock=25).
    pub tint: u32,
    pub border: [u8; 3],
    pub border_alpha: f32,
    /// Indicator of an open app that is not in front.
    pub idle: [u8; 3],
    /// Windows accent colour: indicator of the app in front.
    pub accent: [u8; 3],
}

impl Theme {
    pub fn new(light: bool, accent: [u8; 3]) -> Self {
        if light {
            Theme {
                fill: [243, 243, 243],
                fill_alpha: 0.04,
                solid_alpha: 0.72,
                tint: 0x30E0E0E0,
                border: [0, 0, 0],
                border_alpha: 0.10,
                idle: [60, 60, 60],
                accent,
            }
        } else {
            Theme {
                fill: [32, 32, 32],
                fill_alpha: 0.04,
                solid_alpha: 0.68,
                tint: 0x30404040,
                border: [255, 255, 255],
                border_alpha: 0.18,
                idle: [235, 235, 235],
                accent,
            }
        }
    }
}

pub struct Canvas {
    pub w: usize,
    pub h: usize,
    pub px: Vec<u8>,
}

/// What to draw for one icon besides the picture.
pub struct IconView<'a> {
    pub img: &'a Image,
    /// The same icon at the magnified size, scaled down for the wave.
    pub big: &'a Image,
    /// The mouse is over the icon: drawn a little brighter.
    pub hovered: bool,
    /// How many pixels the icon is lifted (bounce when the app wants attention).
    pub lift: f32,
    /// Colour of the indicator when the app wants something (attention, error...).
    pub alert: Option<[u8; 3]>,
    /// Progress 0.0–1.0 and its colour, drawn as a bar over the bottom of the icon.
    pub progress: Option<(f32, [u8; 3])>,
    /// Volume level shown while scrolling over the icon.
    pub volume: Option<f32>,
}

/// Draws the panel and icons at the positions of `layout`.
pub fn draw(m: &Metrics, icons: &[IconView], layout: &Layout, theme: &Theme) -> Canvas {
    let w = layout.w;
    let h = m.window_height();
    let mut c = Canvas {
        w,
        h,
        px: vec![0u8; w * h * 4],
    };

    let top = h - m.bottom - m.panel_height();
    let (px, pw) = layout.panel;
    rounded_rect(
        &mut c,
        px.round().max(0.0) as usize,
        top,
        pw.round() as usize,
        m.panel_height(),
        m.radius,
        theme.fill,
        theme.fill_alpha,
        theme.border,
        theme.border_alpha,
    );

    let unit = (m.icon as f32 / 48.0).max(1.0);
    let icon_bottom = (top + m.pad_top + m.icon) as f32;
    for (v, &(x, size)) in icons.iter().zip(layout.slots.iter()) {
        let s = size.round() as usize;
        let y = (icon_bottom - size - v.lift).round() as isize;
        let mut img = if s == v.img.w {
            v.img.clone()
        } else {
            resize(v.big, s)
        };
        if v.hovered {
            brighten(&mut img, 0.15);
        }
        blit(&mut c, &img, x.round() as isize, y);
        // Dot under the icon like MyDockFinder; coloured when the app wants something.
        let col = v.alert.unwrap_or(theme.idle);
        let r = 2.0 * unit;
        let cy = (top + m.panel_height()) as f32 - m.pad_bottom as f32 / 2.0;
        pill(&mut c, x + size / 2.0 - r, cy - r, 2.0 * r, 2.0 * r, col);

        let bar_w = size * 0.8;
        let bar_x = x + (size - bar_w) / 2.0;
        let bar_y = icon_bottom - v.lift - 6.0 * unit;
        if let Some((p, col)) = v.progress {
            bar(&mut c, bar_x, bar_y, bar_w, 4.0 * unit, p, col);
        }
        if let Some(vol) = v.volume {
            bar(
                &mut c,
                bar_x,
                bar_y - 6.0 * unit,
                bar_w,
                4.0 * unit,
                vol,
                [255, 255, 255],
            );
        }
    }
    c
}

/// Moves the colours a bit towards white (hover highlight).
fn brighten(img: &mut Image, amount: f32) {
    for p in img.px.as_chunks_mut::<4>().0 {
        for c in &mut p[..3] {
            *c = (*c as f32 + (255.0 - *c as f32) * amount) as u8;
        }
    }
}

/// Solid capsule with anti-aliased ends.
fn pill(c: &mut Canvas, x: f32, y: f32, w: f32, h: f32, col: [u8; 3]) {
    let r = h / 2.0;
    let (x0, x1) = ((x - 1.0).max(0.0) as usize, (x + w + 1.0) as usize);
    let (y0, y1) = ((y - 1.0).max(0.0) as usize, (y + h + 1.0) as usize);
    for py in y0..y1.min(c.h) {
        for px in x0..x1.min(c.w) {
            let fx = px as f32 + 0.5;
            let fy = py as f32 + 0.5;
            let cx = fx.clamp(x + r, x + w - r);
            let d = ((fx - cx).powi(2) + (fy - (y + r)).powi(2)).sqrt();
            let a = (r + 0.5 - d).clamp(0.0, 1.0);
            if a > 0.0 {
                put(c, px, py, col, a);
            }
        }
    }
}

/// Rounded bar: dark track with a filled part.
fn bar(c: &mut Canvas, x: f32, y: f32, w: f32, h: f32, value: f32, col: [u8; 3]) {
    let (xi, yi) = (x.max(0.0) as usize, y.max(0.0) as usize);
    let (wi, hi) = (w.round() as usize, h.round().max(2.0) as usize);
    rounded_rect(
        c,
        xi,
        yi,
        wi,
        hi,
        h / 2.0,
        [20, 20, 20],
        0.75,
        [20, 20, 20],
        0.0,
    );
    let filled = ((wi as f32) * value.clamp(0.0, 1.0)).round() as usize;
    if filled > 0 {
        rounded_rect(c, xi, yi, filled.max(hi), hi, h / 2.0, col, 1.0, col, 0.0);
    }
}

/// Filled rounded rectangle with a 1 px border, anti-aliased.
#[allow(clippy::too_many_arguments)]
fn rounded_rect(
    c: &mut Canvas,
    x: usize,
    y: usize,
    w: usize,
    h: usize,
    r: f32,
    fill: [u8; 3],
    fa: f32,
    border: [u8; 3],
    ba: f32,
) {
    for py in y..(y + h).min(c.h) {
        for px in x..(x + w).min(c.w) {
            let fx = px as f32 + 0.5 - x as f32;
            let fy = py as f32 + 0.5 - y as f32;
            let dx = (r - fx).max(fx - (w as f32 - r)).max(0.0);
            let dy = (r - fy).max(fy - (h as f32 - r)).max(0.0);
            let dist = (dx * dx + dy * dy).sqrt() - r; // < 0 inside
            let edge_dist = if dx > 0.0 && dy > 0.0 {
                dist
            } else {
                -(fx.min(fy).min(w as f32 - fx).min(h as f32 - fy))
            };
            let cover = (0.5 - edge_dist).clamp(0.0, 1.0);
            if cover <= 0.0 {
                continue;
            }
            put(c, px, py, fill, fa * cover);
            let on_border = (edge_dist + 1.0).clamp(0.0, 1.0);
            if on_border > 0.0 {
                put(c, px, py, border, ba * cover * on_border);
            }
        }
    }
}

/// Source-over of a straight-alpha colour onto the premultiplied canvas.
fn put(c: &mut Canvas, x: usize, y: usize, col: [u8; 3], a: f32) {
    let p = &mut c.px[(y * c.w + x) * 4..][..4];
    let inv = 1.0 - a;
    for i in 0..3 {
        p[i] = (col[i] as f32 * a + p[i] as f32 * inv).round() as u8;
    }
    p[3] = (255.0 * a + p[3] as f32 * inv).round() as u8;
}

fn blit(c: &mut Canvas, img: &Image, x: isize, y: isize) {
    for iy in 0..img.h {
        let cy = y + iy as isize;
        if cy < 0 || cy as usize >= c.h {
            continue;
        }
        for ix in 0..img.w {
            let cx = x + ix as isize;
            if cx < 0 || cx as usize >= c.w {
                continue;
            }
            let s = &img.px[(iy * img.w + ix) * 4..][..4];
            if s[3] == 0 {
                continue;
            }
            put(
                c,
                cx as usize,
                cy as usize,
                [s[0], s[1], s[2]],
                s[3] as f32 / 255.0,
            );
        }
    }
}
