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
}

impl Metrics {
    pub fn for_scale(scale: f32) -> Self {
        let px = |v: f32| (v * scale).round() as usize;
        Metrics {
            icon: px(48.0),
            hover_icon: px(56.0),
            gap: px(10.0),
            pad: px(9.0),
            radius: 16.0 * scale,
            bottom: px(6.0),
        }
    }

    pub fn panel_height(&self) -> usize {
        self.icon + 2 * self.pad
    }

    pub fn window_height(&self) -> usize {
        self.hover_icon + 2 * self.pad + self.bottom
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

/// Draws the panel and icons. `hover` is the icon under the mouse.
pub fn draw(m: &Metrics, icons: &[&Image], hover: Option<usize>) -> Canvas {
    let w = m.window_width(icons.len());
    let h = m.window_height();
    let mut c = Canvas { w, h, px: vec![0u8; w * h * 4] };

    let top = h - m.bottom - m.panel_height();
    rounded_rect(&mut c, 0, top, w, m.panel_height(), m.radius, [28, 28, 30], 0.62, [255, 255, 255], 0.22);

    for (i, img) in icons.iter().enumerate() {
        let x = m.icon_x(i);
        let base_y = top + m.pad;
        if hover == Some(i) {
            let big = resize(img, m.hover_icon);
            let d = (m.hover_icon - m.icon) as isize;
            blit(&mut c, &big, x as isize - d / 2, base_y as isize - d);
        } else {
            blit(&mut c, img, x as isize, base_y as isize);
        }
    }
    c
}

/// Filled rounded rectangle with a 1 px border, anti-aliased.
#[allow(clippy::too_many_arguments)]
fn rounded_rect(c: &mut Canvas, x: usize, y: usize, w: usize, h: usize, r: f32, fill: [u8; 3], fa: f32, border: [u8; 3], ba: f32) {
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
            put(c, cx as usize, cy as usize, [s[0], s[1], s[2]], s[3] as f32 / 255.0);
        }
    }
}
