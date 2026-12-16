//! The dock shown in the panel: the real drawing code of the dock with the choices being made,
//! so what is seen here is what the dock will be.

use kraken_core::config::{Config, Motion, Rgb};
use kraken_dock::apps::AppGroup;
use kraken_dock::gpu::{self, Gpu, Painter, Scene};
use kraken_dock::icons::IconCache;
use kraken_dock::marks::{Alert, Live, State, Style};
use kraken_dock::render::{IconView, Metrics, Theme};
use kraken_dock::{apps, monitors, pins, progress};
use windows::Win32::Graphics::Direct2D::Common::D2D_SIZE_U;
use windows::Win32::Graphics::Direct2D::{
    D2D1_BITMAP_OPTIONS_TARGET, D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC, ID2D1Bitmap1,
};
use windows::core::Result;

use crate::ui::{Ink, Rect, Ui, id};

pub struct Sample {
    painter: Painter,
    target: Option<(ID2D1Bitmap1, u32, u32)>,
    icons: IconCache,
    apps: Vec<String>,
    mouse: Option<f32>,
    clock: f32,
    /// Seconds into the hop shown while its height is being chosen.
    hop: f32,
}

/// What the sample shows besides the resting dock.
#[derive(Clone, Copy, Default, PartialEq)]
pub struct Show {
    /// Every kind of mark.
    pub marks: bool,
    pub hopping: bool,
}

impl Sample {
    pub fn new(gpu: &Gpu) -> Result<Self> {
        let mut found: Vec<String> = pins::list();
        for m in monitors::list() {
            for AppGroup { exe, .. } in apps::groups_on(m.handle) {
                if !found.iter().any(|f| pins::same(f, &exe)) {
                    found.push(exe);
                }
            }
        }
        Ok(Sample {
            painter: Painter::new(gpu)?,
            target: None,
            icons: IconCache::default(),
            apps: found,
            mouse: None,
            clock: 0.0,
            hop: 0.0,
        })
    }

    #[allow(clippy::too_many_arguments)]
    pub fn draw(
        &mut self,
        ui: &mut Ui,
        c: &Config,
        light: bool,
        accent: Rgb,
        scale: f32,
        at: Rect,
        show: Show,
    ) {
        let (top, bottom) = if light {
            (0xD9DADD, 0xB4B6BB)
        } else {
            (0x4A4A4E, 0x232326)
        };
        ui.gradient(at, 8.0, false, &[Ink::hex(top, 1.0), Ink::hex(bottom, 1.0)]);
        if let Err(e) = self.paint(ui, c, light, accent, scale, at, show) {
            kraken_core::error!("painel: sem a barra de exemplo ({e})");
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn paint(
        &mut self,
        ui: &mut Ui,
        c: &Config,
        light: bool,
        accent: Rgb,
        scale: f32,
        at: Rect,
        show: Show,
    ) -> Result<()> {
        self.clock += ui.dt;
        let mut dock = c.dock.clone();
        dock.fix();
        let m = Metrics::new(scale, &dock);
        // The box is smaller than the biggest dock: that one is shown smaller.
        let need = (m.panel_height() + m.bottom + (m.hover_icon - m.icon).saturating_sub(m.pad_top))
            as f32
            / scale;
        let zoom = ((at.h - 4.0) / need).min(1.0);
        let fits = |n: &usize| {
            let l = m.layout(*n, None, 0.0);
            l.panel.1 / scale * zoom < at.w - 60.0
        };
        let n = (1..=self.apps.len().min(9)).take_while(fits).count();
        if n == 0 {
            return Ok(());
        }

        // The mouse, in pixels of the dock's own window.
        let width = m.window_width(n) as f32;
        let height = m.window_height() as f32;
        let left = at.x + at.w / 2.0 - width / scale * zoom / 2.0;
        let place = ui.touch(id("barra de exemplo"), at);
        if place.hover {
            self.mouse = ui.input.mouse.map(|(x, _)| (x - left) * scale / zoom);
        }
        let secs = match c.look.motion {
            Motion::Soft => 0.16,
            Motion::Fast => 0.09,
            Motion::Off => 0.001,
        };
        let wave = ui.follow(id("onda"), place.hover as u8 as f32, secs);

        let hopping = show.hopping && c.look.motion != Motion::Off;
        self.hop = if hopping { self.hop + ui.dt } else { 0.0 };
        let t = (self.hop / 0.78).fract();
        let lift = 4.0 * t * (1.0 - t) * dock.hop * m.u;

        let style = Style::new(c);
        let theme = Theme::new(light, accent.bgr(), dock.clear);
        let images: Vec<_> = self.apps[..n]
            .iter()
            .map(|exe| self.icons.get(exe, m.hover_icon).clone())
            .collect();
        let views: Vec<IconView> = images
            .iter()
            .enumerate()
            .map(|(i, big)| {
                let state = match i {
                    0 => State::Focused,
                    2 if show.marks => State::Alert(Alert::Message),
                    3 if show.marks => State::Alert(Alert::Action),
                    4 if show.marks => State::Progress(progress::NORMAL, 0.6),
                    5 if show.marks => State::Progress(progress::ERROR, 0.8),
                    _ => State::Open,
                };
                let mut live = Live::at(&state, &style);
                live.step(&state, &style, 10.0);
                let idle = (theme.idle, theme.idle_alpha);
                IconView {
                    exe: &self.apps[i],
                    big,
                    mark: state.mark(live, self.clock, &style, idle, theme.accent),
                    glow: 0.0,
                    pressed: false,
                    lift: if hopping && i == 1 { lift } else { 0.0 },
                    volume: None,
                }
            })
            .collect();
        let layout = m.layout(n, self.mouse, 1.0 - (1.0 - wave).powi(3));
        let (w, h) = (layout.w as u32, height as u32);
        if self.target.as_ref().is_none_or(|t| (t.1, t.2) != (w, h)) {
            let size = D2D_SIZE_U {
                width: w,
                height: h,
            };
            let props = gpu::bitmap_props(D2D1_BITMAP_OPTIONS_TARGET);
            let bmp = unsafe { ui.ctx.CreateBitmap(size, None, 0, &props)? };
            self.target = Some((bmp, w, h));
        }
        let Some((bmp, ..)) = &self.target else {
            return Ok(());
        };
        self.painter.frame(
            bmp,
            &Scene {
                m: &m,
                icons: &views,
                layout: &layout,
                theme: &theme,
                glass: true,
            },
        )?;
        let to = Rect::new(
            (left * scale).round() / scale,
            at.bottom() - height / scale * zoom,
            width / scale * zoom,
            height / scale * zoom,
        );
        ui.push_clip(at);
        unsafe {
            ui.ctx.DrawBitmap(
                bmp,
                Some(&to.d2d()),
                1.0,
                D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC,
                None,
                None,
            );
        }
        ui.pop_clip();
        ui.busy |= show.marks || hopping;
        Ok(())
    }
}
