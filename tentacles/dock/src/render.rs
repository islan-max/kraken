//! Sizes, layout and colours of the dock (the drawing itself is in gpu.rs).
//! Sizes at rest and colours were measured on MyDockFinder as it runs on this PC (no dock skin,
//! defaultsize=60), from captures at 100%. The hover wave is ours: halfway between our first
//! one (24 px, judged too much) and MyDockFinder's (8 px, judged too dry).

use crate::icons::Image;

/// Sizes in physical pixels for one monitor.
#[derive(Clone, Copy)]
pub struct Metrics {
    /// One MyDockFinder pixel.
    u: f32,
    /// Size of the picture of an icon, at rest and fully magnified.
    pub icon: usize,
    pub hover_icon: usize,
    pub gap: usize,
    /// Space above the resting icons, and below them (where the dots go).
    pub pad_top: usize,
    pub pad_bottom: usize,
    pub radius: f32,
    /// Size of the dot under the icon and how far below the icon its centre is.
    pub dot: f32,
    pub dot_offset: f32,
    /// Width of the thin light line around the panel.
    pub rim: f32,
    pub bottom: usize,
    /// Free space above the panel for the shadow and the attention bounce.
    pub headroom: usize,
}

/// Place each app takes, at rest and fully magnified.
const SLOT: f32 = 60.0;
const SLOT_MAX: f32 = 80.0;
/// Part of its place that the picture fills.
const ART: f32 = 0.8;
/// Space between places.
const GAP: f32 = 1.0;
const PAD: f32 = 6.0;
/// How far the hover wave reaches, in places to each side.
const WAVE_REACH: f32 = 3.5;
/// How far the shadow spreads around the panel.
pub const SHADOW: f32 = 34.0;

impl Metrics {
    /// `icon` is the size of one place (60 by default); everything else follows it.
    /// MyDockFinder uses the same pixels at 100% and 125%; only denser screens scale up.
    pub fn new(scale: f32, icon: f32) -> Self {
        let u = icon / SLOT * (scale / 1.25).max(1.0);
        let px = |v: f32| (v * u).round() as usize;
        Metrics {
            u,
            icon: px(SLOT * ART),
            hover_icon: px(SLOT_MAX * ART),
            gap: px(SLOT * (1.0 - ART) + GAP),
            pad_top: px(12.0),
            pad_bottom: px(17.0),
            radius: 24.0 * u,
            dot: 5.0 * u,
            dot_offset: 11.5 * u,
            rim: 1.7 * u.max(1.0).floor(),
            bottom: px(6.0),
            headroom: px(SHADOW),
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

    /// Width of the panel at rest.
    fn panel_width(&self, n: usize) -> f32 {
        let n = n as f32;
        self.u * (2.0 * PAD + n * SLOT + (n - 1.0).max(0.0) * GAP)
    }

    /// The window is wide enough for the row fully magnified on either side, and the shadow.
    pub fn window_width(&self, n: usize) -> usize {
        let side = (SLOT_MAX - SLOT) * (WAVE_REACH + 0.5) + SHADOW;
        (self.panel_width(n) + 2.0 * side * self.u).ceil() as usize
    }

    /// Where each icon goes with the mouse at `mouse` (window x) and the wave at `zoom` (0–1).
    /// The point under the mouse stays put while the icons around it grow.
    pub fn layout(&self, n: usize, mouse: Option<f32>, zoom: f32) -> Layout {
        let u = self.u;
        let w = self.window_width(n);
        let (slot, gap) = (SLOT * u, GAP * u);
        let grow = slot * (SLOT_MAX / SLOT - 1.0) * zoom.clamp(0.0, 1.0);
        let start = (w as f32 - self.panel_width(n)) / 2.0 + PAD * u;
        let mut left = 0.0;
        let sizes: Vec<f32> = (0..n)
            .map(|i| {
                let Some(mx) = mouse else { return slot };
                let x = start + i as f32 * (slot + gap);
                let d = (x + slot / 2.0 - mx).abs() / (slot + gap);
                let extra = if d < WAVE_REACH {
                    grow * 0.5 * (1.0 + (std::f32::consts::PI * d / WAVE_REACH).cos())
                } else {
                    0.0
                };
                left += extra * ((mx - x) / slot).clamp(0.0, 1.0);
                slot + extra
            })
            .collect();

        let mut x = start - left;
        let panel_left = x - PAD * u;
        let mut slots = Vec::with_capacity(n);
        for size in sizes {
            let art = size * ART;
            slots.push((x + (size - art) / 2.0, art));
            x += size + gap;
        }
        Layout {
            w,
            panel: (panel_left, x - gap + PAD * u - panel_left),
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
    /// Veil over the blurred screen, measured: 30% black, or 36% light grey on the light theme.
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
    pub fn new(light: bool, accent: [u8; 3]) -> Self {
        if light {
            Theme {
                light: true,
                veil: [209, 209, 209],
                veil_alpha: 0.365,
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
                veil_alpha: 0.3,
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
    /// Has windows on this monitor: gets the dot (a pinned app that is closed does not).
    pub open: bool,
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
    /// Colour of the indicator when the app wants something (attention, error...).
    pub alert: Option<[u8; 3]>,
    /// Progress 0.0–1.0 and its colour, drawn as a bar over the bottom of the icon.
    pub progress: Option<(f32, [u8; 3])>,
    /// Volume level shown while scrolling over the icon.
    pub volume: Option<f32>,
}

#[cfg(test)]
mod tests {
    use super::*;

    /// At rest, like MyDockFinder: panel of 77 px, icons of 48, one every 61.
    #[test]
    fn rest_matches_mydockfinder() {
        let m = Metrics::new(1.25, 60.0);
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
        let m = Metrics::new(1.0, 60.0);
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
}
