//! Sizes, layout and colours of the dock (the drawing itself is in gpu.rs).
//! The look follows MyDockFinder's "Tahoe Light" dock skin (themes/Tahoe Light/dockskin):
//! the blurred screen inside a rounded panel, a light veil over it, a brighter 2 px rim, and a
//! small dot under each open app.

use crate::icons::Image;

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
    /// Size of the dot under the icon and how far below the icon its centre is.
    pub dot: f32,
    pub dot_offset: f32,
    /// Width of the brighter rim of the panel.
    pub rim: f32,
    pub bottom: usize,
    /// Free space above the icons for the hover zoom and the attention bounce.
    pub headroom: usize,
}

/// How far the hover wave reaches, in icons to each side.
const WAVE_REACH: f32 = 1.5;

impl Metrics {
    /// `icon` is the icon size in logical pixels (60 by default); everything else follows it.
    /// Proportions measured on MyDockFinder at 1080p with the Tahoe Light skin: icon 60
    /// (magnified 70), 70 px per slot, panel 3 px above the icons and 14 px below, 18 px at the
    /// sides, corners of 28 px (the skin's 31 px at its 84 px height), 6 px off the screen edge.
    pub fn new(scale: f32, icon: f32) -> Self {
        let k = icon / 60.0;
        let px = |v: f32| (v * scale * k).round() as usize;
        let icon = px(60.0);
        let hover_icon = px(70.0);
        Metrics {
            icon,
            hover_icon,
            gap: px(10.0),
            pad: px(18.0),
            pad_top: px(3.0),
            pad_bottom: px(14.0),
            radius: 28.0 * scale * k,
            dot: 4.0 * scale * k,
            dot_offset: 8.5 * scale * k,
            rim: 2.0 * scale * k,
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
    /// Windows uses the light theme.
    pub light: bool,
    /// Veil over the blurred screen. Light: the skin's white at 58/255. Dark: measured on
    /// MyDockFinder in dark mode, a dark veil of about 16%.
    pub veil: [u8; 3],
    pub veil_alpha: f32,
    /// Rim of the panel, brighter at the bottom like in the skin (111/255 top, 157/255 bottom).
    pub rim: [u8; 3],
    pub rim_top: f32,
    pub rim_bottom: f32,
    /// Panel colour when the screen behind could not be captured.
    pub solid: [u8; 3],
    /// Dot under an open app (the skin's run.png is near-black; light on the dark theme).
    pub idle: [u8; 3],
    /// Windows accent colour.
    pub accent: [u8; 3],
}

impl Theme {
    pub fn new(light: bool, accent: [u8; 3]) -> Self {
        if light {
            Theme {
                light: true,
                veil: [255, 255, 255],
                veil_alpha: 58.0 / 255.0,
                rim: [255, 255, 255],
                rim_top: 111.0 / 255.0,
                rim_bottom: 157.0 / 255.0,
                solid: [236, 236, 236],
                idle: [15, 15, 15],
                accent,
            }
        } else {
            Theme {
                light: false,
                veil: [20, 20, 20],
                veil_alpha: 0.16,
                rim: [255, 255, 255],
                rim_top: 0.15,
                rim_bottom: 0.18,
                solid: [40, 40, 40],
                idle: [235, 235, 235],
                accent,
            }
        }
    }
}

/// What to draw for one icon besides the picture.
pub struct IconView<'a> {
    /// Executable of the app: the key of its icon on the GPU.
    pub exe: &'a str,
    /// The icon at the magnified size; smaller sizes are scaled down from it.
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
