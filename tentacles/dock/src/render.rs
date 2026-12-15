//! Sizes, layout and colours of the dock (the drawing itself is in gpu.rs).
//! Everything here was measured on MyDockFinder as it runs on this PC (no dock skin, dark
//! mode, defaultsize=60, maxsize=70), from captures at 100%: see the test at the end.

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

/// Place each app takes, at rest and fully magnified (defaultsize and maxsize).
const SLOT: f32 = 60.0;
const SLOT_MAX: f32 = 70.0;
/// Part of its place that the picture fills.
const ART: f32 = 0.8;
/// The trash picture has its own margins, so it fills the whole place.
pub const TRASH_ART: f32 = 1.0;
/// Space between places, and between a place and a separator.
const GAP: f32 = 1.0;
const SEP_GAP: f32 = 0.5;
/// Place a separator takes (the line itself is 1 px).
const SEP: f32 = 31.0;
const PAD: f32 = 6.0;
/// How far the hover wave reaches, in places to each side.
const WAVE_REACH: f32 = 4.5;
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
        self.u
            * (2.0 * PAD + SLOT + 2.0 * SEP + n * SLOT + (n - 1.0).max(0.0) * GAP + 3.0 * SEP_GAP)
    }

    /// The window is wide enough for the row fully magnified on either side, and the shadow.
    pub fn window_width(&self, n: usize) -> usize {
        let side = (SLOT_MAX - SLOT) * (WAVE_REACH + 0.5) + SHADOW;
        (self.panel_width(n) + 2.0 * side * self.u).ceil() as usize
    }

    /// Where everything goes with the mouse at `mouse` (window x) and the wave at `zoom` (0–1):
    /// trash, separator, the apps, separator. All of them grow with the wave, and the point
    /// under the mouse stays put.
    pub fn layout(&self, n: usize, mouse: Option<f32>, zoom: f32) -> Layout {
        let u = self.u;
        let w = self.window_width(n);
        // Width of each piece and the space after it.
        let mut items = vec![(SLOT, SEP_GAP), (SEP, SEP_GAP)];
        items.extend((0..n).map(|i| (SLOT, if i + 1 < n { GAP } else { SEP_GAP })));
        items.push((SEP, 0.0));

        let grow = (SLOT_MAX / SLOT - 1.0) * zoom.clamp(0.0, 1.0);
        let start = (w as f32 - self.panel_width(n)) / 2.0 + PAD * u;
        let mut widths = Vec::with_capacity(items.len());
        let (mut x, mut left) = (start, 0.0);
        for &(size, gap) in &items {
            let size = size * u;
            let mut extra = 0.0;
            if let Some(mx) = mouse {
                let d = (x + size / 2.0 - mx).abs() / ((SLOT + GAP) * u);
                if d < WAVE_REACH {
                    let wave = 0.5 * (1.0 + (std::f32::consts::PI * d / WAVE_REACH).cos());
                    extra = size * grow * wave;
                }
                left += extra * ((mx - x) / size).clamp(0.0, 1.0);
            }
            widths.push(size + extra);
            x += size + gap * u;
        }

        let mut x = start - left;
        let panel_left = x - PAD * u;
        let mut places = Vec::with_capacity(items.len());
        for (&(_, gap), &size) in items.iter().zip(&widths) {
            places.push((x, size));
            x += size + gap * u;
        }
        let picture = |(x, size): (f32, f32), part: f32| {
            let art = size * part;
            (x + (size - art) / 2.0, art)
        };
        let middle = |(x, size): (f32, f32)| x + size / 2.0;
        Layout {
            w,
            panel: (panel_left, x + PAD * u - panel_left),
            trash: picture(places[0], TRASH_ART),
            separators: [middle(places[1]), middle(places[n + 2])],
            slots: places[2..n + 2].iter().map(|&p| picture(p, ART)).collect(),
        }
    }
}

/// Result of [`Metrics::layout`], in window pixels.
pub struct Layout {
    pub w: usize,
    /// Left x and width of the panel.
    pub panel: (f32, f32),
    /// Left x and size of the trash picture.
    pub trash: (f32, f32),
    /// Centre x of the two separators.
    pub separators: [f32; 2],
    /// Left x and size of each icon picture.
    pub slots: Vec<(f32, f32)>,
}

/// Colours of the dock, from the Windows theme (BGR).
#[derive(Clone, Copy)]
pub struct Theme {
    /// Windows uses the light theme.
    pub light: bool,
    /// Veil over the blurred screen. Dark: 30% black, measured. Light: not measured yet,
    /// the white veil of the "Tahoe Light" skin.
    pub veil: [u8; 3],
    pub veil_alpha: f32,
    /// Thin line around the panel.
    pub rim: [u8; 3],
    pub rim_alpha: f32,
    /// Separators between the trash, the apps and the end of the dock.
    pub separator_alpha: f32,
    /// Panel colour when the screen behind could not be captured.
    pub solid: [u8; 3],
    /// Dot under an open app; also the colour of the separators.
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
                veil: [255, 255, 255],
                veil_alpha: 58.0 / 255.0,
                rim: [255, 255, 255],
                rim_alpha: 111.0 / 255.0,
                separator_alpha: 0.25,
                solid: [236, 236, 236],
                idle: [15, 15, 15],
                idle_alpha: 0.75,
                accent,
            }
        } else {
            Theme {
                light: false,
                veil: [0, 0, 0],
                veil_alpha: 0.3,
                rim: [255, 255, 255],
                rim_alpha: 0.115,
                separator_alpha: 0.35,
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
    /// Loose shapes go on a rounded plate (apps), or are drawn as they are (the trash).
    pub plate: bool,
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

    /// Measured on MyDockFinder at 1920x1080 with the trash and 4 apps, in pixels from the
    /// middle of the screen: centre of each app with the mouse at 0 and at +100.
    #[test]
    fn wave_matches_mydockfinder() {
        let m = Metrics::new(1.0, 60.0);
        let cases = [
            (0.0, [-71.0, -0.5, 70.0, 138.5], [-210.0, 210.0]),
            (100.0, [-81.0, -15.0, 54.5, 125.5], [-210.0, 202.5]),
        ];
        for (mouse, apps, panel) in cases {
            let mid = m.window_width(4) as f32 / 2.0;
            let l = m.layout(4, Some(mid + mouse), 1.0);
            for (&(x, size), want) in l.slots.iter().zip(apps) {
                let got = x + size / 2.0 - mid;
                assert!((got - want).abs() < 1.5, "app em {got}, MDF em {want}");
            }
            let got = [l.panel.0 - mid, l.panel.0 + l.panel.1 - mid];
            for (got, want) in got.iter().zip(panel) {
                assert!((got - want).abs() < 2.5, "painel em {got}, MDF em {want}");
            }
        }
    }

    /// At rest with 2 apps on the 2560x1440 monitor.
    #[test]
    fn rest_matches_mydockfinder() {
        let m = Metrics::new(1.25, 60.0);
        let l = m.layout(2, None, 0.0);
        assert_eq!((m.icon, m.hover_icon, m.panel_height()), (48, 56, 77));
        assert!((l.panel.1 - 256.5).abs() < 1.5, "painel {}", l.panel.1);
        assert!((l.slots[1].0 - l.slots[0].0 - 61.0).abs() < 0.1);
        assert!((l.separators[1] - l.separators[0] - 152.0).abs() < 1.5);
    }
}
