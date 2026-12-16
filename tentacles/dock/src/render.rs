//! Sizes, layout and colours of the dock (the drawing itself is in gpu.rs).
//! Sizes at rest and colours were measured on MyDockFinder as it runs on this PC (no dock skin,
//! defaultsize=60), from captures at 100%. The hover wave is ours: halfway between our first
//! one (24 px, judged too much) and MyDockFinder's (8 px, judged too dry).

use kraken_core::config::Dock;

use crate::icons::Image;
use crate::marks::Mark;

/// Sizes in physical pixels for one monitor.
#[derive(Clone, Copy)]
pub struct Metrics {
    /// One pixel of the settings (see config.rs).
    pub u: f32,
    /// Size of the picture of an icon, at rest and fully magnified.
    pub icon: usize,
    pub hover_icon: usize,
    /// Space between the pictures at rest.
    pub gap: usize,
    /// Space above the resting icons, and below them (where the dots go).
    pub pad_top: usize,
    pub pad_bottom: usize,
    pub radius: f32,
    /// How far below the icon the centre of its mark is.
    pub dot_offset: f32,
    /// Width of the thin light line around the panel.
    pub rim: f32,
    pub bottom: usize,
    /// Free space above the panel for the shadow, the zoom and the hop.
    pub headroom: usize,
    /// How far the hover wave reaches, in places to each side.
    reach: f32,
}

/// While an icon grows by one pixel its place grows by this much, to keep its neighbours away.
const PLACE: f32 = 1.25;
/// Part of the free height that goes above the icons; the rest holds the marks.
const ABOVE: f32 = 12.0 / 29.0;
/// How far the shadow spreads around the panel.
pub const SHADOW: f32 = 34.0;

impl Metrics {
    /// MyDockFinder uses the same pixels at 100% and 125%; only denser screens scale up.
    pub fn new(scale: f32, c: &Dock) -> Self {
        let u = (scale / 1.25).max(1.0);
        let px = |v: f32| (v * u).round() as usize;
        let free = c.height - c.icon;
        let top = (free * ABOVE).round();
        let height = px(c.icon) + px(top) + px(free - top);
        Metrics {
            u,
            icon: px(c.icon),
            hover_icon: px(c.icon + c.zoom),
            gap: px(c.spacing),
            pad_top: px(top),
            pad_bottom: px(free - top),
            radius: (c.radius * u).min(height as f32 / 2.0),
            dot_offset: (c.dot_gap * u).min(px(free - top) as f32 - 3.0 * u),
            rim: 1.7 * u.floor(),
            bottom: px(c.bottom),
            headroom: px(SHADOW.max(c.zoom - top + c.hop + 4.0)),
            reach: c.reach,
        }
    }

    pub fn panel_height(&self) -> usize {
        self.icon + self.pad_top + self.pad_bottom
    }

    pub fn window_height(&self) -> usize {
        self.panel_height() + self.bottom + self.headroom
    }

    /// How far the shadow spreads, in pixels.
    pub fn shadow(&self) -> usize {
        (SHADOW * self.u).round() as usize
    }

    /// Width of one icon with the space around it, at rest.
    fn place(&self) -> f32 {
        (self.icon + self.gap) as f32
    }

    /// Width of the panel at rest: the same space at the sides as above the icons.
    fn panel_width(&self, n: usize) -> f32 {
        n as f32 * self.place() - self.gap as f32 + 2.0 * self.pad_top as f32
    }

    /// How much the place under the mouse grows.
    fn grow(&self) -> f32 {
        (self.hover_icon - self.icon) as f32 * PLACE
    }

    /// The window is wide enough for the row fully magnified on either side, and the shadow.
    pub fn window_width(&self, n: usize) -> usize {
        let side = self.grow() * (self.reach + 0.5) + self.shadow() as f32;
        (self.panel_width(n) + 2.0 * side).ceil() as usize
    }

    /// Where each icon goes with the mouse at `mouse` (window x) and the wave at `zoom` (0–1).
    /// The point under the mouse stays put while the icons around it grow.
    pub fn layout(&self, n: usize, mouse: Option<f32>, zoom: f32) -> Layout {
        let w = self.window_width(n);
        let place = self.place();
        let grow = self.grow() * zoom.clamp(0.0, 1.0);
        let edge = self.pad_top as f32 - self.gap as f32 / 2.0;
        let start = (w as f32 - self.panel_width(n)) / 2.0 + edge;
        let mut left = 0.0;
        let extras: Vec<f32> = (0..n)
            .map(|i| {
                let Some(mx) = mouse else { return 0.0 };
                let x = start + i as f32 * place;
                let d = (x + place / 2.0 - mx).abs() / place;
                let extra = if d < self.reach {
                    grow * 0.5 * (1.0 + (std::f32::consts::PI * d / self.reach).cos())
                } else {
                    0.0
                };
                left += extra * ((mx - x) / place).clamp(0.0, 1.0);
                extra
            })
            .collect();

        let mut x = start - left;
        let panel_left = x - edge;
        let mut slots = Vec::with_capacity(n);
        for extra in extras {
            let art = self.icon as f32 + extra / PLACE;
            slots.push((x + (place + extra - art) / 2.0, art));
            x += place + extra;
        }
        Layout {
            w,
            panel: (panel_left, x + edge - panel_left),
            slots,
        }
    }
}

/// Result of [`Metrics::layout`], in window pixels.
pub struct Layout {
    pub w: usize,
    /// Left x and width of the panel.
    pub panel: (f32, f32),
    /// Left x and size of each icon picture.
    pub slots: Vec<(f32, f32)>,
}

/// Colours of the dock, from the Windows theme (BGR).
#[derive(Clone, Copy)]
pub struct Theme {
    /// Windows uses the light theme.
    pub light: bool,
    /// Veil over the glass (MyDockFinder uses 30%).
    pub veil: [u8; 3],
    pub veil_alpha: f32,
    /// Thin line around the panel.
    pub rim: [u8; 3],
    pub rim_alpha: f32,
    /// Panel colour when the screen behind could not be captured.
    pub solid: [u8; 3],
    /// Dot under an open app.
    pub idle: [u8; 3],
    pub idle_alpha: f32,
    /// Windows accent colour.
    pub accent: [u8; 3],
}

impl Theme {
    /// `clear` is how see-through the glass is, 0–100.
    pub fn new(light: bool, accent: [u8; 3], clear: f32) -> Self {
        let veil_alpha = 1.0 - clear / 100.0;
        if light {
            Theme {
                light: true,
                veil: [255, 255, 255],
                veil_alpha,
                rim: [255, 255, 255],
                rim_alpha: 0.05,
                solid: [236, 236, 236],
                idle: [0, 0, 0],
                idle_alpha: 0.6,
                accent,
            }
        } else {
            Theme {
                light: false,
                veil: [0, 0, 0],
                veil_alpha,
                rim: [255, 255, 255],
                rim_alpha: 0.115,
                solid: [40, 40, 40],
                idle: [255, 255, 255],
                idle_alpha: 0.745,
                accent,
            }
        }
    }
}

/// What to draw for one icon besides the picture.
pub struct IconView<'a> {
    /// What is under the icon (dot, dash, bar...).
    pub mark: Mark,
    /// Executable of the app: the key of its icon on the GPU.
    pub exe: &'a str,
    /// The icon at the magnified size; smaller sizes are scaled down from it.
    pub big: &'a Image,
    /// Flash when the mouse enters the icon (0–1).
    pub glow: f32,
    /// Being clicked, or with its menu open: drawn at half brightness.
    pub pressed: bool,
    /// How many pixels the icon is lifted (bounce when the app wants attention).
    pub lift: f32,
    /// Volume level shown while scrolling over the icon.
    pub volume: Option<f32>,
}

#[cfg(test)]
mod tests {
    use super::*;

    /// At rest, like MyDockFinder: panel of 77 px, icons of 48, one every 61.
    #[test]
    fn rest_matches_mydockfinder() {
        let m = Metrics::new(1.25, &Dock::default());
        let l = m.layout(2, None, 0.0);
        assert_eq!((m.icon, m.panel_height()), (48, 77));
        assert!((l.slots[1].0 - l.slots[0].0 - 61.0).abs() < 0.1);
        // The icons keep the same distance from the sides and from the top of the panel.
        assert!((l.slots[0].0 - l.panel.0 - m.pad_top as f32).abs() < 0.1);
        assert!((l.panel.0 * 2.0 + l.panel.1 - l.w as f32).abs() < 0.1);
    }

    /// The icon under the mouse reaches full size, the rest grow less with the distance, and
    /// nothing leaves the window.
    #[test]
    fn wave_grows_around_the_mouse() {
        let m = Metrics::new(1.0, &Dock::default());
        let rest = m.layout(9, None, 0.0);
        for i in 0..9 {
            let mouse = rest.slots[i].0 + rest.slots[i].1 / 2.0;
            let l = m.layout(9, Some(mouse), 1.0);
            let (x, size) = l.slots[i];
            assert!((size - m.hover_icon as f32).abs() < 0.1);
            assert!(
                (x + size / 2.0 - mouse).abs() < 0.1,
                "o ícone saiu de baixo do mouse"
            );
            for (a, b) in l.slots.iter().zip(&l.slots[1..]).skip(i) {
                assert!(a.1 >= b.1);
            }
            assert!(l.panel.0 >= 0.0 && l.panel.0 + l.panel.1 <= l.w as f32);
        }
    }

    /// Every size the panel allows still fits in the window.
    #[test]
    fn extremes_fit() {
        for (icon, height, spacing, zoom, reach) in
            [(24.0, 42.0, 2.0, 0.0, 1.0), (80.0, 98.0, 40.0, 48.0, 6.0)]
        {
            let mut c = Dock {
                icon,
                height,
                spacing,
                zoom,
                reach,
                ..Default::default()
            };
            c.fix();
            let m = Metrics::new(2.0, &c);
            let mid = m.window_width(3) as f32 / 2.0;
            for mouse in [None, Some(mid), Some(mid - 2.0 * m.place())] {
                let l = m.layout(3, mouse, 1.0);
                assert!(l.panel.0 >= 0.0 && l.panel.0 + l.panel.1 <= l.w as f32);
            }
            assert!(m.hover_icon <= m.icon + m.pad_top + m.headroom);
            assert!(m.dot_offset > 0.0);
        }
    }
}
