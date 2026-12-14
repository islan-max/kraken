//! Software drawing of the dock into a premultiplied BGRA buffer (for UpdateLayeredWindow).
//! Temporary: the polished look moves to Direct2D/DirectComposition in the visual phase.

use crate::icons::{Image, resize};

/// Sizes in physical pixels for one monitor.
#[derive(Clone, Copy)]
pub struct Metrics {
    pub icon: usize,
    pub hover_icon: usize,
    pub gap: usize,
    pub pad: usize,
    pub radius: f32,
    pub bottom: usize,
    /// Free space above the icons for the hover zoom and the attention bounce.
    pub headroom: usize,
}

impl Metrics {
    /// `icon` is the icon size in logical pixels (48 by default); everything else follows it.
    pub fn new(scale: f32, icon: f32) -> Self {
        let k = icon / 48.0;
        let px = |v: f32| (v * scale * k).round() as usize;
        Metrics {
            icon: px(48.0),
            hover_icon: px(56.0),
            gap: px(10.0),
            pad: px(9.0),
            radius: 16.0 * scale * k,
            bottom: px(6.0),
            headroom: px(18.0),
        }
    }

    pub fn panel_height(&self) -> usize {
        self.icon + 2 * self.pad
    }

    pub fn window_height(&self) -> usize {
        self.icon + 2 * self.pad + self.bottom + self.headroom
    }

    pub fn window_width(&self, count: usize) -> usize {
        let n = count.max(1);
        2 * self.pad + n * self.icon + (n - 1) * self.gap + (self.hover_icon - self.icon)
    }

    /// Left x of icon `i` inside the window.
    pub fn icon_x(&self, i: usize) -> usize {
        self.pad + (self.hover_icon - self.icon) / 2 + i * (self.icon + self.gap)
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
    /// How many pixels the icon is lifted (bounce when the app wants attention).
    pub lift: f32,
    /// Coloured dot under the icon (attention, error...).
    pub dot: Option<[u8; 3]>,
    /// Progress 0.0–1.0 and its colour, drawn as a bar over the bottom of the icon.
    pub progress: Option<(f32, [u8; 3])>,
    /// Volume level shown while scrolling over the icon.
    pub volume: Option<f32>,
}

/// Draws the panel and icons. `hover` is the icon under the mouse.
pub fn draw(m: &Metrics, icons: &[IconView], hover: Option<usize>) -> Canvas {
    let w = m.window_width(icons.len());
    let h = m.window_height();
    let mut c = Canvas {
        w,
        h,
        px: vec![0u8; w * h * 4],
    };

    let top = h - m.bottom - m.panel_height();
    rounded_rect(
        &mut c,
        0,
        top,
        w,
        m.panel_height(),
        m.radius,
        [28, 28, 30],
        0.62,
        [255, 255, 255],
        0.22,
    );

    for (i, v) in icons.iter().enumerate() {
        let x = m.icon_x(i);
        let base_y = (top + m.pad) as isize - v.lift.round() as isize;
        if hover == Some(i) {
            let big = resize(v.img, m.hover_icon);
            let d = (m.hover_icon - m.icon) as isize;
            blit(&mut c, &big, x as isize - d / 2, base_y - d);
        } else {
            blit(&mut c, v.img, x as isize, base_y);
        }
        let unit = (m.icon as f32 / 48.0).max(1.0);
        if let Some(col) = v.dot {
            let r = 2.5 * unit;
            let cx = x as f32 + m.icon as f32 / 2.0;
            let cy = (top + m.panel_height()) as f32 - m.pad as f32 / 2.0;
            circle(&mut c, cx, cy, r, col);
        }
        let bar_w = m.icon as f32 * 0.8;
        let bar_x = x as f32 + (m.icon as f32 - bar_w) / 2.0;
        let bar_y = (top + m.pad + m.icon) as f32 - 6.0 * unit;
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

fn circle(c: &mut Canvas, cx: f32, cy: f32, r: f32, col: [u8; 3]) {
    let (x0, x1) = ((cx - r - 1.0).max(0.0) as usize, (cx + r + 1.0) as usize);
    let (y0, y1) = ((cy - r - 1.0).max(0.0) as usize, (cy + r + 1.0) as usize);
    for y in y0..y1.min(c.h) {
        for x in x0..x1.min(c.w) {
            let d = ((x as f32 + 0.5 - cx).powi(2) + (y as f32 + 0.5 - cy).powi(2)).sqrt();
            let a = (r + 0.5 - d).clamp(0.0, 1.0);
            if a > 0.0 {
                put(c, x, y, col, a);
            }
        }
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
