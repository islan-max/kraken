//! The choices being made and the pages that show them. Nothing reaches kraken or Windows
//! before "Aplicar".

use std::collections::HashMap;
use std::time::{Duration, Instant};

use kraken_core::config::{
    self, Config, Hide, Motion, Rgb, Screens, Shortcut, Side, Size, Theme, Tint,
};
use kraken_core::win::WideStr;
use kraken_dock::gpu::{self, Gpu};
use kraken_dock::icons::{IconCache, Image};
use kraken_dock::monitors::{self, Monitor};
use kraken_dock::{apps, pins};
use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::Graphics::Direct2D::{
    D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC, ID2D1Bitmap1,
};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, RegisterWindowMessageW};

use crate::accent::{self, Accent};
use crate::sample::{Sample, Show};
use crate::ui::{Align, Font, Ink, Palette, Rect, Ui, id};
use crate::usage::{self, Usage};
use crate::{color, keys};
use kraken_core::names;

/// Space around the sheet, and inside it.
const EDGE: f32 = kraken_dock::glass::SHEET_EDGE;
/// Width of the menu.
const MENU: f32 = 188.0;
/// Strip at the top with the title and the window buttons.
const TOP: f32 = 40.0;
const PAD: f32 = 26.0;
pub const SHEET_RADIUS: f32 = 10.0;
/// Corners of the window itself.
pub const WINDOW_RADIUS: f32 = 25.0;

/// Corners of the sheet in a window with these corners: the same curve, `EDGE` further in.
pub fn sheet_radius(window: f32) -> f32 {
    (window - EDGE).max(SHEET_RADIUS)
}
/// Size of one square of the octopus.
const LOGO: f32 = 5.0;
const SAMPLE: f32 = 124.0;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Page {
    General,
    Look,
    Alerts,
    Keys,
    Power,
    Dock,
    Launchpad,
    About,
}

impl Page {
    const ALL: [(Page, &'static str, char); 8] = [
        (Page::General, "Geral", '\u{E713}'),
        (Page::Look, "Aparência", '\u{E790}'),
        (Page::Alerts, "Avisos", '\u{EA8F}'),
        (Page::Keys, "Atalhos", '\u{E765}'),
        (Page::Power, "Desempenho", '\u{EC4A}'),
        (Page::Dock, "Barra de tarefas", '\u{E90E}'),
        (Page::Launchpad, "Launchpad", '\u{E71D}'),
        (Page::About, "Sobre", '\u{E946}'),
    ];

    fn name(self) -> &'static str {
        Page::ALL.iter().find(|p| p.0 == self).map_or("", |p| p.1)
    }

    pub fn find(name: &str) -> Option<Page> {
        let same = |p: &&(Page, &str, char)| p.1.eq_ignore_ascii_case(name);
        Page::ALL.iter().find(same).map(|p| p.0)
    }

    fn about(self) -> &'static str {
        match self {
            Page::General => "Como o Kraken abre e guarda as suas escolhas.",
            Page::Look => "Vale para todas as partes do Kraken.",
            Page::Alerts => "O que cada cor quer dizer na barra de tarefas.",
            Page::Keys => "Clique em um atalho e aperte as teclas novas.",
            Page::Power => "Quanto o Kraken gasta e onde economizar.",
            Page::Dock => "",
            Page::Launchpad => "A tela cheia que abre com a tecla Windows.",
            Page::About => "Versões, novidades e registro de erros.",
        }
    }
}

const TABS: [&str; 5] = ["Tamanho", "Animação", "Marcas", "Comportamento", "Apps"];

/// What a colour being picked is for.
#[derive(Clone, Copy, PartialEq)]
enum Paint {
    Message,
    Action,
    Error,
    Progress,
    Dot,
    Front,
    Accent,
}

#[derive(Clone, Copy, PartialEq)]
enum Sub {
    Color(Paint),
    Muted,
    Hidden,
    Pins,
    News,
}

#[derive(Clone, Copy, PartialEq)]
enum Key {
    Panel,
    Show,
    Power,
}

/// What the window has to do once the frame is over.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum After {
    Minimize,
    Maximize,
    Close,
    Export,
    Import,
}

/// Everything that can be changed here.
#[derive(Clone, PartialEq)]
struct Choices {
    config: Config,
    pins: Vec<(String, String)>,
    accent: Accent,
}

pub struct App {
    now: Choices,
    saved: Choices,
    page: Page,
    tab: usize,
    sub: Option<Sub>,
    scroll: f32,
    /// Part of the window with the rows, and how high the rows are.
    body: Rect,
    tall: f32,
    sample: Option<Sample>,
    icons: IconCache,
    pictures: HashMap<String, ID2D1Bitmap1>,
    names: HashMap<String, String>,
    /// Programs that can be chosen in the lists.
    programs: Vec<String>,
    monitors: Vec<Monitor>,
    recent: Vec<Rgb>,
    usage: Usage,
    recording: Option<Key>,
    hsv: (f32, f32, f32),
    /// Text of the colour code while it is typed.
    typed: Option<String>,
    /// "Restaurar" and "Sair" ask again: which one, until when.
    sure: Option<(&'static str, Instant)>,
    notice: Option<(String, Instant)>,
    /// The accent colour on its way to Windows.
    painting: Option<std::thread::JoinHandle<()>>,
    pub after: Option<After>,
    /// Windows gave the window its glass.
    pub can_glass: bool,
}

/// Rows from top to bottom.
struct Flow {
    x: f32,
    w: f32,
    y: f32,
    first: bool,
}

impl Flow {
    fn row(&mut self, ui: &Ui, title: &str, about: &str) -> Rect {
        let h = if about.is_empty() { 44.0 } else { 54.0 };
        let r = Rect::new(self.x, self.y, self.w, h);
        if !std::mem::take(&mut self.first) {
            ui.fill(Rect::new(r.x, r.y, r.w, 1.0), 0.0, ui.pal.line);
        }
        if about.is_empty() {
            ui.text(r, title, Font::Body, ui.pal.text, Align::Left);
        } else {
            let top = Rect::new(r.x, r.y + 7.0, r.w, 20.0);
            let low = Rect::new(r.x, r.y + 27.0, r.w, 18.0);
            ui.text(top, title, Font::Body, ui.pal.text, Align::Left);
            ui.text(low, about, Font::Small, ui.pal.dim, Align::Left);
        }
        self.y += h;
        r
    }

    fn head(&mut self, ui: &Ui, title: &str) {
        self.y += if self.first { 0.0 } else { 16.0 };
        let r = Rect::new(self.x, self.y, self.w, 26.0);
        ui.text(r, title, Font::Strong, ui.pal.text, Align::Left);
        self.y += 28.0;
        self.first = true;
    }

    fn block(&mut self, h: f32) -> Rect {
        let r = Rect::new(self.x, self.y, self.w, h);
        self.y += h;
        r
    }
}

impl App {
    pub fn new(page: Page, tab: usize) -> Self {
        pins::load();
        let saved = Choices {
            config: Config::load(),
            pins: pins::entries(),
            accent: Accent::read(),
        };
        let mut programs: Vec<String> = pins::list();
        let monitors = monitors::list();
        for g in monitors.iter().flat_map(|m| apps::groups_on(m.handle)) {
            programs.push(g.exe);
        }
        let c = &saved.config;
        programs.extend(c.alerts.muted.iter().chain(&c.dock.hidden).cloned());
        let me = std::env::current_exe().unwrap_or_default();
        let me = me.to_string_lossy();
        let mut all: Vec<String> = Vec::new();
        for p in programs {
            if !pins::same(&p, &me) && !all.iter().any(|a| pins::same(a, &p)) {
                all.push(p);
            }
        }
        let names: HashMap<String, String> =
            all.iter().map(|p| (p.clone(), names::of(p))).collect();
        all.sort_by_key(|p| names[p].to_lowercase());
        App {
            now: saved.clone(),
            saved,
            page,
            tab: tab.min(TABS.len() - 1),
            sub: None,
            scroll: 0.0,
            body: Rect::default(),
            tall: 0.0,
            sample: None,
            icons: IconCache::default(),
            pictures: HashMap::new(),
            names,
            programs: all,
            monitors,
            recent: accent::recent(),
            usage: Usage::default(),
            recording: None,
            hsv: (0.0, 0.0, 0.0),
            typed: None,
            sure: None,
            notice: None,
            painting: None,
            after: None,
            can_glass: true,
        }
    }

    /// The graphics card was lost: what was on it has to be made again.
    pub fn forget_pictures(&mut self) {
        self.sample = None;
        self.pictures.clear();
    }

    /// A page shows numbers that change by themselves.
    pub fn is_live(&self) -> bool {
        self.page == Page::Power || self.notice.is_some() || self.sure.is_some()
    }

    pub fn tick(&mut self) {
        if self.page == Page::Power {
            self.usage.read();
        }
        let now = Instant::now();
        self.notice.take_if(|n| n.1 < now);
        self.sure.take_if(|s| s.1 < now);
    }

    /// Windows said that colours or theme changed.
    pub fn windows_changed(&mut self) {
        self.recent = accent::recent();
    }

    /// Before the program ends.
    pub fn finish(&mut self) {
        if let Some(t) = self.painting.take() {
            let _ = t.join();
        }
    }

    pub fn light(&self) -> bool {
        match self.now.config.look.theme {
            Theme::Windows => accent::apps_use_light(),
            Theme::Light => true,
            Theme::Dark => false,
        }
    }

    fn shade(&self, light: bool) -> Rgb {
        let a = &self.now.accent;
        if !a.auto && a.color != self.saved.accent.color {
            // Close to what Windows will make of it.
            let (to, by) = if light {
                (Rgb(0, 0, 0), 0.2)
            } else {
                (Rgb(255, 255, 255), 0.35)
            };
            return color::mix(a.color, to, by);
        }
        accent::shade(light)
    }

    /// Where the window can be dragged by.
    pub fn is_empty_at(&self, ui: &Ui, p: (f32, f32)) -> bool {
        !self.body.has(p) && !ui.hot.iter().any(|r| r.has(p))
    }

    /// Escape: leaves what is open on top of the page. False if there was nothing.
    pub fn back(&mut self) -> bool {
        self.typed = None;
        self.sub.take().is_some()
    }

    pub fn recorded(&mut self, key: Option<Shortcut>, cancelled: bool) {
        let Some(which) = self.recording.take() else {
            return;
        };
        if cancelled {
            return;
        }
        let k = &mut self.now.config.keys;
        // A shortcut does one thing only.
        if key.is_some() && k.panel == key {
            k.panel = None;
        }
        if key.is_some() && k.show_dock == key {
            k.show_dock = None;
        }
        if key.is_some() && k.power == key {
            k.power = None;
        }
        match which {
            Key::Panel => k.panel = key,
            Key::Show => k.show_dock = key,
            Key::Power => k.power = key,
        }
    }

    // ---- saving

    fn say(&mut self, text: &str) {
        self.notice = Some((text.into(), Instant::now() + Duration::from_secs(5)));
    }

    fn apply(&mut self) {
        self.notice = None;
        self.now.config.dock.fix();
        if let Err(e) = self.now.config.save() {
            kraken_core::error!("painel: não salvou as configurações ({e})");
            self.say("Não consegui salvar.");
            return;
        }
        if self.now.pins != self.saved.pins {
            pins::replace(&self.now.pins);
        }
        if self.now.accent != self.saved.accent {
            // Windows takes a moment to paint everything: the panel does not wait for it.
            let (new, old) = (self.now.accent.clone(), self.saved.accent.clone());
            self.painting = Some(std::thread::spawn(move || new.apply(&old)));
        }
        self.saved = self.now.clone();
        match usage::dock() {
            Some(hwnd) => unsafe {
                let m = RegisterWindowMessageW(WideStr::new(config::CHANGED).pcwstr());
                let _ = PostMessageW(Some(hwnd), m, WPARAM(0), LPARAM(0));
            },
            None => self.say("Salvo. Vale quando o Kraken abrir."),
        }
    }

    /// One file with every choice, to take to another computer.
    pub fn export(&self) -> String {
        let all = serde_json::json!({
            "kraken": kraken_core::VERSION,
            "config": self.now.config,
            "fixados": self.now.pins,
        });
        serde_json::to_string_pretty(&all).unwrap_or_default()
    }

    /// Brings the choices of such a file in; they still have to be applied.
    pub fn import(&mut self, text: &str) {
        let read = || -> Option<(Config, Vec<(String, String)>)> {
            let all: serde_json::Value = serde_json::from_str(text).ok()?;
            let c = Config::parse(&all.get("config")?.to_string()).ok()?;
            let pins = serde_json::from_value(all.get("fixados")?.clone()).ok()?;
            Some((c, pins))
        };
        match read() {
            Some((c, p)) => {
                // Programs the other computer had and this one does not.
                let here = |p: &&(String, String)| std::path::Path::new(&p.0).exists();
                self.now.pins = p.iter().filter(here).cloned().collect();
                self.now.config = c;
                self.say("Escolhas trazidas. Falta aplicar.");
            }
            None => self.say("Esse arquivo não é do Kraken."),
        }
    }

    // ---- drawing

    pub fn draw(&mut self, ui: &mut Ui, gpu: &Gpu, (w, h): (f32, f32), radius: f32, scale: f32) {
        let light = self.light();
        ui.pal = Palette::new(light, self.shade(light), self.glass());
        unsafe { ui.ctx.Clear(None) };
        let whole = Rect::new(0.0, 0.0, w, h);
        ui.fill(whole, radius, ui.pal.window);
        if radius > 0.0 {
            ui.outline(whole, radius - 0.5, ui.pal.line, 1.0);
        }

        let right = self.now.config.look.panel_side == Side::Right;
        let (side, sheet) = self.places(w, h);
        let round = sheet_radius(radius);
        ui.fill(sheet, round, ui.pal.sheet);
        ui.outline(sheet, round, ui.pal.line, 1.0);
        let title = Rect::new(0.0, 10.0, w, 22.0);
        let text = "Configurações do Kraken";
        ui.text(title, text, Font::Strong, ui.pal.text, Align::Center);
        self.sidebar(ui, side, right);
        self.sheet(ui, gpu, sheet, light, scale);
        if self.recording.is_some() && ui.input.pressed {
            // A click anywhere else gives up; the button itself starts again.
            keys::stop();
            self.recording = None;
        }
    }

    fn go(&mut self, ui: &mut Ui) {
        self.scroll = 0.0;
        self.typed = None;
        ui.restart(id("rolagem"), 0.0);
        ui.restart(id("entrada"), 0.0);
        ui.busy = true;
    }

    fn window_buttons(&mut self, ui: &mut Ui, side: Rect, right: bool) {
        let mut all = [
            (After::Minimize, 0xFFBD3E),
            (After::Maximize, 0x35C46A),
            (After::Close, 0xFF5F56),
        ];
        if !right {
            // On the left the close button is the one at the corner too.
            all.reverse();
        }
        let start = if right {
            side.right() - 14.0 - 3.0 * 22.0
        } else {
            side.x + 14.0
        };
        for (i, (what, c)) in all.into_iter().enumerate() {
            let r = Rect::new(start + 22.0 * i as f32, 10.0, 22.0, 22.0);
            let key = id(("janela", i));
            let t = ui.touch(key, r);
            let k = ui.follow(key, t.hover as u8 as f32, 0.14);
            let at = (r.x + 11.0, r.mid());
            let full = Ink::hex(c, 1.0);
            // No signs: the one under the mouse grows, with a faint light around it.
            let size = 6.5 * (1.0 + 0.2 * k);
            for step in 1..=5 {
                ui.circle(at, size + step as f32 * 0.7, full.fade(0.03 * k));
            }
            let body = Rect::new(at.0 - size, at.1 - size, 2.0 * size, 2.0 * size);
            let press = if t.held { 0.25 } else { 0.0 };
            ui.raised(body, size, full.to(Ink::hex(0x000000, 1.0), press));
            if t.clicked {
                self.after = Some(what);
            }
        }
    }

    /// The menu and the sheet, for a window of this size.
    pub fn places(&self, w: f32, h: f32) -> (Rect, Rect) {
        let (right, menu) = (self.now.config.look.panel_side == Side::Right, MENU);
        let sheet = Rect::new(
            if right { EDGE } else { menu },
            TOP,
            w - menu - EDGE,
            h - TOP - EDGE,
        );
        let side = Rect::new(if right { w - menu } else { 0.0 }, 0.0, menu, h);
        (side, sheet)
    }

    /// Live glass under the window.
    pub fn glass(&self) -> bool {
        self.now.config.power.blur && self.can_glass
    }

    fn sidebar(&mut self, ui: &mut Ui, side: Rect, right: bool) {
        self.window_buttons(ui, side, right);
        let p = ui.pal;
        octopus(
            ui,
            (side.x + side.w / 2.0 - 6.5 * LOGO).round(),
            TOP + 12.0,
            LOGO,
            p.text,
        );
        let (x, w) = (side.x + 18.0, side.w - 34.0);
        let mut y = TOP + 98.0;
        let soon = [("Barra superior", '\u{E90E}'), ("Janelas", '\u{E7C4}')];
        for (page, label, glyph) in Page::ALL {
            if matches!(page, Page::Dock | Page::About) {
                ui.fill(Rect::new(x, y + 8.0, w, 1.0), 0.0, p.line);
                y += 17.0;
            }
            let r = Rect::new(side.x + 8.0, y, side.w - 16.0, 30.0);
            let key = id(("menu", label));
            let t = ui.touch(key, r);
            let on = self.page == page;
            if t.clicked && (!on || self.sub.is_some()) {
                (self.page, self.sub) = (page, None);
                self.go(ui);
                self.tick();
            }
            let k = ui.follow(key, on as u8 as f32, 0.16);
            let h = ui.follow(id((key, 1)), t.hover as u8 as f32, 0.12);
            let rest = p.dim.to(p.text, h * 0.6);
            // Where the mouse is, and fainter, where we are.
            let under = p.text.fade((0.07 * h).max(0.04 * k));
            let bubble = Rect::new(side.x + 8.0, y + 1.0, side.w - 16.0, 28.0);
            ui.fill(bubble, 7.0, under);
            let at = Rect::new(x, y, 18.0, 30.0);
            ui.icon(at, glyph, rest.to(p.text, k), p.mark, false);
            let font = if on { Font::Strong } else { Font::Body };
            let text = Rect::new(x + 28.0, y, w - 28.0, 30.0);
            ui.text(text, label, font, rest.to(p.text, k), Align::Left);
            y += 30.0;
            if page == Page::Dock {
                for (i, (label, glyph)) in soon.into_iter().enumerate() {
                    let r = Rect::new(x, y, w, 30.0);
                    let at = Rect::new(x, y, 18.0, 30.0);
                    // The taskbar's picture upside down: a bar at the top.
                    ui.icon(at, glyph, p.off, p.mark.fade(0.45), i == 0);
                    let text = Rect::new(x + 28.0, y, w - 28.0, 30.0);
                    ui.text(text, label, Font::Body, p.off, Align::Left);
                    ui.text(r, "breve", Font::Small, p.off, Align::Right);
                    y += 30.0;
                }
            }
        }

        let at = Rect::new(side.x + 18.0, side.bottom() - 46.0, side.w - 36.0, 32.0);
        if let Some((text, _)) = &self.notice {
            let w = side.w - 28.0;
            let lines = if ui.width(text, Font::Small) > w {
                34.0
            } else {
                18.0
            };
            ui.paragraph(
                side.x + 18.0,
                at.y - lines - 4.0,
                w,
                text,
                Font::Small,
                p.dim,
            );
        }
        let changed = self.now != self.saved;
        let label = if changed { "Aplicar" } else { "Concluir" };
        if ui.primary("aplicar", at, label) {
            if changed {
                self.apply();
            } else {
                self.after = Some(After::Close);
            }
        }
    }

    fn sheet(&mut self, ui: &mut Ui, gpu: &Gpu, sheet: Rect, light: bool, scale: f32) {
        let p = ui.pal;
        // Wide windows do not stretch the rows forever.
        let w = (sheet.w - 2.0 * PAD).min(720.0);
        let x = sheet.x + (sheet.w - w) / 2.0;
        let mut y = sheet.y + 20.0;

        // Title, with the way back when something is open.
        let mut title = Rect::new(x, y, w, 30.0);
        let name = match self.sub {
            None => self.page.name(),
            Some(Sub::Color(c)) => match c {
                Paint::Message => "Cor das mensagens",
                Paint::Action => "Cor de quem pede ação",
                Paint::Error => "Cor dos erros",
                Paint::Progress => "Cor do progresso",
                Paint::Dot => "Cor dos apps abertos",
                Paint::Front => "Cor do app em foco",
                Paint::Accent => "Cor de destaque",
            },
            Some(Sub::Muted) => "Apps silenciados",
            Some(Sub::Hidden) => "Apps ocultos",
            Some(Sub::Pins) => "Apps fixados",
            Some(Sub::News) => "O que mudou",
        };
        if self.sub.is_some() {
            let r = Rect::new(x - 8.0, y, 30.0, 30.0);
            let t = ui.touch(id("voltar"), r);
            let k = ui.follow(id("voltar"), t.hover as u8 as f32, 0.12);
            ui.fill(r, 7.0, p.control.fade(k));
            ui.icon(r, '\u{E72B}', p.text, p.mark, false);
            title = Rect::new(x + 30.0, y, w - 30.0, 30.0);
            if t.clicked {
                self.sub = None;
                self.go(ui);
            }
        }
        ui.text(title, name, Font::Title, p.text, Align::Left);
        y += 32.0;

        if self.sub.is_none() && self.page == Page::Dock {
            y = self.tabs(ui, x, y + 2.0);
            if self.tab < 3 {
                let box_ = Rect::new(x, y, w, SAMPLE);
                self.dock_sample(ui, gpu, box_, light, scale);
                y += SAMPLE + 4.0;
            }
        } else {
            let about = match self.sub {
                None => self.page.about(),
                Some(Sub::Muted) => "Os marcados não pulam nem pulsam na barra de tarefas.",
                Some(Sub::Hidden) => "Os marcados não aparecem na barra de tarefas, nem abertos.",
                Some(Sub::Pins) => "Arraste para mudar a ordem.",
                _ => "",
            };
            if !about.is_empty() {
                let r = Rect::new(x, y, w, 20.0);
                ui.text(r, about, Font::Body, p.dim, Align::Left);
                y += 24.0;
            }
            y += 4.0;
        }

        // The rows, which scroll when they do not fit.
        let body = Rect::new(sheet.x, y, sheet.w, sheet.bottom() - y - 1.0);
        self.body = body;
        let most = (self.tall - body.h).max(0.0);
        if ui.input.wheel != 0.0 && ui.input.mouse.is_some_and(|m| body.has(m)) {
            self.scroll -= ui.input.wheel * 56.0;
        }
        self.scroll = self.scroll.clamp(0.0, most);
        let at = ui.follow(id("rolagem"), self.scroll, 0.16);
        let come = ui.follow(id("entrada"), 1.0, 0.22);
        ui.push_clip(body);
        ui.push_fade(body, come);
        let mut f = Flow {
            x,
            w,
            y: body.y + 2.0 - at.round() + 8.0 * (1.0 - come),
            first: true,
        };
        let top = f.y;
        match self.sub {
            Some(Sub::Color(c)) => self.pick_color(ui, &mut f, c),
            Some(Sub::Muted) => self.pick_apps(ui, &mut f, false),
            Some(Sub::Hidden) => self.pick_apps(ui, &mut f, true),
            Some(Sub::Pins) => self.arrange_pins(ui, &mut f),
            Some(Sub::News) => news(ui, &mut f),
            None => match self.page {
                Page::General => self.general(ui, &mut f),
                Page::Look => self.look(ui, &mut f),
                Page::Alerts => self.alerts(ui, &mut f),
                Page::Keys => self.keys(ui, &mut f),
                Page::Power => self.power(ui, &mut f),
                Page::Dock => self.dock(ui, &mut f),
                Page::Launchpad => self.launchpad(ui, &mut f),
                Page::About => self.about(ui, &mut f),
            },
        }
        self.tall = f.y - top + 18.0;
        ui.pop_fade();
        ui.pop_clip();
        if most > 0.0 {
            let long = (body.h / self.tall * body.h).max(30.0);
            let y = body.y + 4.0 + (body.h - long - 12.0) * (at / most).min(1.0);
            let bar = Rect::new(sheet.right() - 8.0, y, 3.0, long);
            ui.fill(bar, 1.5, p.control_hot);
        }
    }

    fn open(&mut self, ui: &mut Ui, sub: Sub) {
        self.sub = Some(sub);
        if let Sub::Color(c) = sub {
            self.hsv = color::to_hsv(self.color(c));
        }
        self.go(ui);
    }

    // ---- pages

    fn general(&mut self, ui: &mut Ui, f: &mut Flow) {
        let r = f.row(ui, "Abrir com o Windows", "");
        ui.switch("abrir", r, &mut self.now.config.start_with_windows);
        let r = f.row(ui, "Idioma", "");
        ui.note(r, "Português (Brasil)");
        let r = f.row(
            ui,
            "Levar as escolhas para outro PC",
            "Um arquivo só, com tudo deste painel e os apps fixados",
        );
        let (r, bring) = ui.button("importar", r, "Importar");
        let (_, take) = ui.button("exportar", r, "Exportar");
        if bring {
            self.after = Some(After::Import);
        } else if take {
            self.after = Some(After::Export);
        }
    }

    fn look(&mut self, ui: &mut Ui, f: &mut Flow) {
        let look = &mut self.now.config.look;
        let r = f.row(ui, "Tema", "");
        let themes = [
            (Theme::Windows, "Do Windows"),
            (Theme::Light, "Claro"),
            (Theme::Dark, "Escuro"),
        ];
        ui.choice("tema", r, &themes, &mut look.theme);
        let r = f.row(ui, "Animações", "");
        let motions = [
            (Motion::Soft, "Suaves"),
            (Motion::Fast, "Rápidas"),
            (Motion::Off, "Desligadas"),
        ];
        ui.choice("animações", r, &motions, &mut look.motion);
        let r = f.row(ui, "Menu deste painel", "Os botões da janela vão junto");
        let sides = [(Side::Left, "À esquerda"), (Side::Right, "À direita")];
        ui.choice("lado", r, &sides, &mut look.panel_side);

        f.head(ui, "Cor de destaque do Windows");
        let about = if self.now.accent.auto {
            "Tirada do papel de parede"
        } else {
            "Muda no Windows inteiro"
        };
        let r = f.row(ui, "Cor de destaque", about);
        let ways = [(true, "Automática"), (false, "Manual")];
        ui.choice("destaque", r, &ways, &mut self.now.accent.auto);
        if !self.now.accent.auto {
            let mut chosen = None;
            if !self.recent.is_empty() {
                let r = f.block(24.0);
                ui.text(r, "Recentes", Font::Small, ui.pal.dim, Align::Left);
                chosen = self.squares(ui, f, "recentes", &self.recent.clone());
            }
            let r = f.block(24.0);
            ui.text(r, "Cores do Windows", Font::Small, ui.pal.dim, Align::Left);
            let all: Vec<Rgb> = color::WINDOWS.into_iter().map(color::rgb).collect();
            chosen = self.squares(ui, f, "windows", &all).or(chosen);
            if let Some(c) = chosen {
                self.now.accent.color = c;
            }
            f.y += 6.0;
            let r = f.row(ui, "Outra cor", "");
            let c = self.now.accent.color;
            if ui.swatch("outra", r, &c.to_string(), c).1 {
                self.open(ui, Sub::Color(Paint::Accent));
            }
        }
        let a = &mut self.now.accent;
        let r = f.row(ui, "Mostrar no Iniciar e na barra de tarefas", "");
        ui.switch("no iniciar", r, &mut a.on_start);
        let r = f.row(ui, "Mostrar nas barras de título e bordas das janelas", "");
        ui.switch("nas janelas", r, &mut a.on_windows);
    }

    /// Rows of colours; returns the one clicked.
    fn squares(&self, ui: &mut Ui, f: &mut Flow, name: &str, all: &[Rgb]) -> Option<Rgb> {
        const PER_ROW: usize = 12;
        const GAP: f32 = 4.0;
        let w = (f.w - GAP * (PER_ROW - 1) as f32) / PER_ROW as f32;
        let mut found = None;
        for line in all.chunks(PER_ROW) {
            let row = f.block(30.0 + GAP);
            for (i, &c) in line.iter().enumerate() {
                let r = Rect::new(row.x + i as f32 * (w + GAP), row.y, w, 30.0);
                let key = id((name, c.to_string()));
                let t = ui.touch(key, r);
                let k = ui.follow(key, t.hover as u8 as f32, 0.12);
                ui.fill(r.grow(k), 6.0, Ink(c, 1.0));
                if self.now.accent.color == c {
                    ui.outline(r, 6.0, ui.pal.text, 2.0);
                    let white = Ink::hex(0xFFFFFF, 1.0);
                    let tick = Rect::new(r.right() - 18.0, r.y + 2.0, 16.0, 16.0);
                    ui.text(tick, "\u{E73E}", Font::IconSmall, white, Align::Center);
                }
                if t.clicked {
                    found = Some(c);
                }
            }
        }
        f.y += 4.0;
        found
    }

    fn alerts(&mut self, ui: &mut Ui, f: &mut Flow) {
        let a = self.now.config.alerts.clone();
        let mut open = None;
        for (title, about, c, what) in [
            (
                "Mensagem",
                "Alguém escreveu para você; pulsa devagar",
                a.message,
                Paint::Message,
            ),
            (
                "Pede ação",
                "Outro app chamando, ou algo em pausa",
                a.action,
                Paint::Action,
            ),
            (
                "Erro",
                "Uma tarefa falhou; pulsa rápido",
                a.error,
                Paint::Error,
            ),
            (
                "Progresso",
                "Barra de downloads e cópias",
                a.progress,
                Paint::Progress,
            ),
        ] {
            let r = f.row(ui, title, about);
            if ui.swatch(title, r, &c.to_string(), c).1 {
                open = Some(Sub::Color(what));
            }
        }
        let r = f.row(ui, "O ícone pula ao avisar", "");
        ui.switch("pula", r, &mut self.now.config.alerts.hop);
        let r = f.row(ui, "Apps silenciados", "Não pulam nem pulsam");
        if ui.button("silenciados", r, &count(a.muted.len())).1 {
            open = Some(Sub::Muted);
        }
        if let Some(s) = open {
            self.open(ui, s);
        }
    }

    fn keys(&mut self, ui: &mut Ui, f: &mut Flow) {
        let k = self.now.config.keys.clone();
        for (which, title, about, key) in [
            (Key::Panel, "Abrir este painel", "", k.panel),
            (
                Key::Show,
                "Mostrar a barra de tarefas",
                "Ela sobe por uns segundos na tela do mouse",
                k.show_dock,
            ),
            (
                Key::Power,
                "Tela de energia",
                "Suspender, hibernar, reiniciar e desligar",
                k.power,
            ),
        ] {
            let on = self.recording == Some(which);
            let about = if on {
                "Esc desiste, Backspace deixa sem atalho"
            } else {
                about
            };
            let r = f.row(ui, title, about);
            let label = match key {
                _ if on => "Aperte as teclas…".into(),
                Some(k) => keys::name(k),
                None => "Definir".into(),
            };
            if ui.button(title, r, &label).1 {
                self.recording = Some(which);
                keys::record();
            }
        }
        let r = f.row(
            ui,
            "Abrir os apps com Win + 1 a 9",
            "Na ordem da barra de tarefas; com Shift, abre mais uma janela",
        );
        ui.switch("numeros", r, &mut self.now.config.keys.numbers);
    }

    fn power(&mut self, ui: &mut Ui, f: &mut Flow) {
        let p = &mut self.now.config.power;
        let r = f.row(
            ui,
            "Vidro com desfoque",
            "Na barra de tarefas, nos menus e neste painel",
        );
        ui.switch("desfoque", r, &mut p.blur);
        let r = f.row(
            ui,
            "Economizar na bateria",
            "Fora da tomada, sem desfoque e com animações curtas",
        );
        ui.switch("bateria", r, &mut p.save_on_battery);
        f.head(ui, "Uso agora");
        let number = |v: Option<f32>, unit: &str| match v {
            Some(v) => format!("{v:.1}{unit}").replace('.', ","),
            None => "—".into(),
        };
        let r = f.row(ui, "Memória", "");
        ui.note(r, &number(self.usage.memory, " MB"));
        let r = f.row(ui, "Processador", "De um núcleo");
        ui.note(r, &number(self.usage.cpu, "%"));
    }

    fn tabs(&mut self, ui: &mut Ui, x: f32, y: f32) -> f32 {
        let mut at = x;
        for (i, label) in TABS.into_iter().enumerate() {
            let w = ui.width(label, Font::Strong);
            let r = Rect::new(at, y, w, 28.0);
            let key = id(("aba", i));
            let t = ui.touch(key, Rect::new(at - 9.0, y, w + 18.0, 28.0));
            let on = self.tab == i;
            if t.clicked && !on {
                self.tab = i;
                self.go(ui);
            }
            let k = ui.follow(key, on as u8 as f32, 0.16);
            let h = ui.follow(id((key, 1)), t.hover as u8 as f32, 0.12);
            let p = ui.pal;
            let under = Rect::new(at - 8.0, y + 1.0, w + 16.0, 23.0);
            ui.fill(under, 6.0, p.text.fade(0.07 * h));
            let font = if on { Font::Strong } else { Font::Body };
            let c = if t.hover { p.text } else { p.dim.to(p.text, k) };
            ui.text(r, label, font, c, Align::Center);
            let line = Rect::new(at + w / 2.0 * (1.0 - k), y + 26.0, w * k, 2.0);
            ui.fill(line, 1.0, p.accent.fade(k));
            at += w + 20.0;
        }
        y + 40.0
    }

    fn dock_sample(&mut self, ui: &mut Ui, gpu: &Gpu, at: Rect, light: bool, scale: f32) {
        if self.sample.is_none() {
            self.sample = Sample::new(gpu).ok();
        }
        let show = Show {
            marks: self.tab == 2,
            hopping: self.tab == 1 && ui.is_active(id(("barra", "pulo"))),
        };
        let accent = self.shade(light);
        let c = &self.now.config;
        if let Some(s) = &mut self.sample {
            s.draw(ui, c, light, accent, scale, at, show);
        }
    }

    fn launchpad(&mut self, ui: &mut Ui, f: &mut Flow) {
        use config::{Hold, Names};
        let l = &mut self.now.config.launchpad;
        f.head(ui, "Grade");
        let r = f.row(
            ui,
            "Tamanho dos ícones",
            "Em relação ao que cabe no monitor",
        );
        ui.slider(
            "lp-icone",
            r,
            config::Launchpad::ICON,
            1.0,
            "%",
            &mut l.icon,
        );
        let mut cols = l.columns as f32;
        let r = f.row(
            ui,
            "Apps por linha",
            "0 deixa o Kraken escolher pelo monitor",
        );
        ui.slider(
            "lp-colunas",
            r,
            (0.0, config::Launchpad::COLUMNS as f32),
            1.0,
            "",
            &mut cols,
        );
        l.columns = cols as u32;
        let mut rows = l.rows as f32;
        let r = f.row(
            ui,
            "Linhas por página",
            "0 deixa o Kraken escolher pelo monitor",
        );
        ui.slider(
            "lp-linhas",
            r,
            (0.0, config::Launchpad::ROWS as f32),
            1.0,
            "",
            &mut rows,
        );
        l.rows = rows as u32;
        let r = f.row(ui, "Nome dos apps", "");
        ui.choice(
            "lp-nomes",
            r,
            &[
                (Names::Focus, "Só no foco"),
                (Names::Always, "Sempre"),
                (Names::Never, "Nunca"),
            ],
            &mut l.names,
        );
        f.head(ui, "Visual");
        let r = f.row(ui, "Escurecer o fundo", "Quanto o fundo desfocado escurece");
        ui.slider("lp-veu", r, (0.0, 70.0), 1.0, "%", &mut l.veil);
        let r = f.row(ui, "Animações", "Entrada da tela e troca de página");
        ui.switch("lp-animacao", r, &mut l.animation);
        let r = f.row(ui, "Setas para mudar de página", "Aparecem nas laterais");
        ui.switch("lp-setas", r, &mut l.arrows);
        f.head(ui, "Comportamento");
        let r = f.row(ui, "Fechar ao abrir um app", "");
        ui.switch("lp-fechar", r, &mut l.close_on_open);
        let r = f.row(ui, "Segurar o botão esquerdo", "Sobre um app, sem mover");
        ui.choice(
            "lp-segurar",
            r,
            &[
                (Hold::Edit, "Modo editar"),
                (Hold::Menu, "Abre o menu"),
                (Hold::Nothing, "Nada"),
            ],
            &mut l.hold,
        );
        let r = f.row(ui, "Pastas", "Juntar apps arrastando um sobre o outro");
        ui.switch("lp-pastas", r, &mut l.folders);
        l.fix();
        f.head(ui, "Listas");
        let r = f.row(
            ui,
            "Apps escondidos",
            "Volta a mostrar os que você escondeu",
        );
        let (_, go) = ui.button("lp-escondidos", r, "Mostrar todos");
        if go {
            let _ = std::fs::remove_file(kraken_core::log::data_dir().join("launchpad.ocultos"));
        }
        let r = f.row(ui, "Organização", "Ordem e pastas voltam ao alfabeto");
        let (_, go) = ui.button("lp-ordem", r, "Desfazer");
        if go {
            let _ = std::fs::remove_file(kraken_core::log::data_dir().join("launchpad.arranjo"));
        }
        let r = f.row(
            ui,
            "Lista de apps",
            "Lê tudo de novo do Windows na próxima abertura",
        );
        let (_, go) = ui.button("lp-lista", r, "Atualizar");
        if go {
            let _ = std::fs::remove_file(kraken_core::log::data_dir().join("launchpad.lista"));
        }
    }

    fn dock(&mut self, ui: &mut Ui, f: &mut Flow) {
        let accent = self.shade(self.light());
        let d = &mut self.now.config.dock;
        let mut open = None;
        match self.tab {
            0 => {
                let r = f.row(ui, "Tamanho da barra", "");
                ui.slider("altura", r, (42.0, 130.0), 1.0, " px", &mut d.height);
                if ui.is_active(id(("barra", "altura"))) {
                    // A smaller dock brings the icons along.
                    d.icon = d.icon.min(d.height - config::Dock::FREE);
                }
                let r = f.row(ui, "Tamanho dos ícones", "");
                ui.slider("icone", r, config::Dock::ICON, 1.0, " px", &mut d.icon);
                d.fix();
                let r = f.row(ui, "Espaço entre os apps", "");
                ui.slider("espaço", r, (2.0, 40.0), 1.0, " px", &mut d.spacing);
                let r = f.row(ui, "Cantos", "");
                ui.slider("cantos", r, (0.0, 65.0), 1.0, " px", &mut d.radius);
                let r = f.row(ui, "Distância da borda", "");
                ui.slider("borda", r, (0.0, 40.0), 1.0, " px", &mut d.bottom);
                let r = f.row(ui, "Transparência do vidro", "");
                ui.slider("vidro", r, (0.0, 100.0), 1.0, "%", &mut d.clear);
            }
            1 => {
                let r = f.row(ui, "Zoom do mouse", "");
                ui.slider("zoom", r, (0.0, 48.0), 1.0, " px", &mut d.zoom);
                let r = f.row(ui, "Alcance do zoom", "Quantos apps crescem de cada lado");
                ui.slider("alcance", r, (1.0, 6.0), 0.5, "", &mut d.reach);
                let r = f.row(ui, "Altura do pulo", "Segure para ver");
                ui.slider("pulo", r, (0.0, 30.0), 1.0, " px", &mut d.hop);
                let r = f.row(ui, "Pular quando um app abre", "");
                ui.switch("pulo ao abrir", r, &mut d.hop_on_open);
                let r = f.row(ui, "Espera para aparecer", "Com o mouse na borda da tela");
                ui.slider("aparecer", r, (0.0, 1000.0), 10.0, " ms", &mut d.show_delay);
                let r = f.row(ui, "Espera para esconder", "Depois que o mouse sai");
                ui.slider("esconder", r, (0.0, 1000.0), 10.0, " ms", &mut d.hide_delay);
            }
            2 => {
                let r = f.row(
                    ui,
                    "Marcar os apps abertos",
                    "Avisos e progresso sempre aparecem",
                );
                ui.switch("marcas", r, &mut d.dots);
                let r = f.row(ui, "Tamanho", "");
                ui.slider("bolinha", r, (2.0, 10.0), 0.5, " px", &mut d.dot);
                let r = f.row(ui, "Distância do ícone", "");
                ui.slider("distancia", r, (4.0, 20.0), 0.5, " px", &mut d.dot_gap);
                let r = f.row(ui, "App em foco", "");
                let shapes = [(true, "Traço"), (false, "Bolinha")];
                ui.choice("foco", r, &shapes, &mut d.dash);
                let white = Rgb(255, 255, 255);
                for (title, usual, c, what) in [
                    (
                        "Cor dos apps abertos",
                        Tint::Theme,
                        &mut d.dot_color,
                        Paint::Dot,
                    ),
                    (
                        "Cor do app em foco",
                        Tint::Accent,
                        &mut d.front_color,
                        Paint::Front,
                    ),
                ] {
                    let before = c.unwrap_or(usual);
                    let own = match before {
                        Tint::Own(c) => c,
                        Tint::Accent => accent,
                        Tint::Theme => white,
                    };
                    let mut now = before;
                    let ways = [
                        (Tint::Theme, "Do tema"),
                        (Tint::Accent, "Do Windows"),
                        (Tint::Own(own), "Escolher"),
                    ];
                    let r = f.row(ui, title, "");
                    ui.choice(title, r, &ways, &mut now);
                    if now != before {
                        *c = Some(now);
                        if matches!(now, Tint::Own(_)) {
                            open = Some(Sub::Color(what));
                        }
                    }
                    if let Tint::Own(own) = now {
                        let r = f.row(ui, "Cor escolhida", "");
                        if ui.swatch(title, r, &own.to_string(), own).1 {
                            open = Some(Sub::Color(what));
                        }
                    }
                }
            }
            3 => {
                let r = f.row(ui, "Esconder", "Inteligente: só quando uma janela encosta");
                let ways = [
                    (Hide::Smart, "Inteligente"),
                    (Hide::Always, "Sempre"),
                    (Hide::Never, "Nunca"),
                ];
                ui.choice("esconder", r, &ways, &mut d.hide);
                let r = f.row(ui, "Mostrar em", "");
                let ways = [
                    (Screens::All, "Todos os monitores"),
                    (Screens::Primary, "Só no principal"),
                    (Screens::Chosen, "Escolher"),
                ];
                ui.choice("telas", r, &ways, &mut d.screens);
                if d.screens == Screens::Chosen {
                    let on = |d: &config::Dock, m: &Monitor| !d.screens_off.contains(&m.id);
                    for m in &self.monitors {
                        let about = format!(
                            "{} x {}{}",
                            m.size.0,
                            m.size.1,
                            if m.primary { ", principal" } else { "" }
                        );
                        let r = f.row(ui, &m.name, &about);
                        let (was, mut want) = (on(d, m), on(d, m));
                        ui.switch(&m.id, r, &mut want);
                        let alone = self.monitors.iter().filter(|o| on(d, o)).count() == 1;
                        if want && !was {
                            d.screens_off.retain(|i| *i != m.id);
                        } else if !want && was && !alone {
                            d.screens_off.push(m.id.clone());
                        }
                    }
                }
                for (title, about, v) in [
                    (
                        "Subir quando um app abre",
                        "Mesmo escondida, por uns segundos",
                        &mut d.peek,
                    ),
                    (
                        "Clicar no app em foco minimiza",
                        "",
                        &mut d.minimize_on_click,
                    ),
                    (
                        "Rolar no ícone muda o volume do app",
                        "",
                        &mut d.wheel_volume,
                    ),
                ] {
                    let r = f.row(ui, title, about);
                    ui.switch(title, r, v);
                }
            }
            _ => {
                let r = f.row(ui, "Fixados", "Ficam na barra de tarefas mesmo fechados");
                if ui.button("fixados", r, "Organizar").1 {
                    open = Some(Sub::Pins);
                }
                let r = f.row(ui, "Ocultos", "Nunca aparecem na barra de tarefas");
                if ui.button("ocultos", r, &count(d.hidden.len())).1 {
                    open = Some(Sub::Hidden);
                }
                let r = f.row(ui, "Miniaturas ao passar o mouse", "");
                ui.switch("miniaturas", r, &mut d.previews);
                if d.previews {
                    let r = f.row(ui, "Tamanho das miniaturas", "");
                    let sizes = [
                        (Size::Small, "Pequena"),
                        (Size::Medium, "Média"),
                        (Size::Large, "Grande"),
                    ];
                    ui.choice("miniatura", r, &sizes, &mut d.preview_size);
                }
            }
        }
        if let Some(s) = open {
            self.open(ui, s);
        }
    }

    fn about(&mut self, ui: &mut Ui, f: &mut Flow) {
        let r = f.row(ui, "Kraken", "");
        ui.note(r, kraken_core::VERSION);
        let r = f.row(ui, "Barra de tarefas", "");
        ui.note(r, kraken_dock::VERSION);
        let r = f.row(ui, "Painel", "");
        ui.note(r, env!("CARGO_PKG_VERSION"));
        let r = f.row(ui, "O que mudou", "");
        if ui.button("novidades", r, "Ver").1 {
            self.open(ui, Sub::News);
        }
        let r = f.row(ui, "Registro de erros", "");
        if ui.button("registro", r, "Abrir").1 {
            let log = kraken_core::log::data_dir().join("kraken.log");
            let _ = std::process::Command::new("notepad.exe").arg(log).spawn();
        }
        let r = f.row(
            ui,
            "Voltar tudo ao padrão",
            "Menos os apps fixados e a cor do Windows",
        );
        if self.ask(ui, r, "restaurar", "Restaurar") {
            self.now.config = Config::default();
            self.say("Tudo no padrão. Falta aplicar.");
        }
        let r = f.row(ui, "Sair do Kraken", "Devolve a barra do Windows");
        if self.ask(ui, r, "sair", "Sair") {
            kraken_dock::ask_running_to_quit();
        }
    }

    /// A button that wants a second click.
    fn ask(&mut self, ui: &mut Ui, r: Rect, name: &'static str, label: &str) -> bool {
        let sure = self.sure.is_some_and(|s| s.0 == name);
        let label = if sure { "Tem certeza?" } else { label };
        if !ui.button(name, r, label).1 {
            return false;
        }
        self.sure = (!sure).then(|| (name, Instant::now() + Duration::from_secs(4)));
        sure
    }

    // ---- what opens over a page

    fn color(&self, what: Paint) -> Rgb {
        let (a, d) = (&self.now.config.alerts, &self.now.config.dock);
        let own = |t: Option<Tint>| match t {
            Some(Tint::Own(c)) => c,
            _ => Rgb(255, 255, 255),
        };
        match what {
            Paint::Message => a.message,
            Paint::Action => a.action,
            Paint::Error => a.error,
            Paint::Progress => a.progress,
            Paint::Dot => own(d.dot_color),
            Paint::Front => own(d.front_color),
            Paint::Accent => self.now.accent.color,
        }
    }

    fn set_color(&mut self, what: Paint, c: Rgb) {
        let config = &mut self.now.config;
        match what {
            Paint::Message => config.alerts.message = c,
            Paint::Action => config.alerts.action = c,
            Paint::Error => config.alerts.error = c,
            Paint::Progress => config.alerts.progress = c,
            Paint::Dot => config.dock.dot_color = Some(Tint::Own(c)),
            Paint::Front => config.dock.front_color = Some(Tint::Own(c)),
            Paint::Accent => self.now.accent.color = c,
        }
    }

    fn pick_color(&mut self, ui: &mut Ui, f: &mut Flow, what: Paint) {
        let before = self.color(what);
        let (mut h, mut s, mut v) = self.hsv;
        let white = Ink::hex(0xFFFFFF, 1.0);
        let dark = Ink::hex(0x000000, 0.45);

        // Strength and light, over the chosen hue.
        f.y += 8.0;
        let area = f.block(212.0);
        let square = Rect::new(area.x, area.y, area.w, 200.0);
        let pure = Ink(color::from_hsv(h, 1.0, 1.0), 1.0);
        ui.gradient(square, 8.0, true, &[white, pure]);
        let black = Ink::hex(0x000000, 1.0);
        ui.gradient(square, 8.0, false, &[black.fade(0.0), black]);
        let t = ui.touch(id("quadro"), square);
        if t.held
            && let Some((x, y)) = ui.input.mouse
        {
            s = ((x - square.x) / square.w).clamp(0.0, 1.0);
            v = 1.0 - ((y - square.y) / square.h).clamp(0.0, 1.0);
        }
        let at = (square.x + s * square.w, square.y + (1.0 - v) * square.h);
        ui.circle(at, 8.0, dark);
        ui.circle(at, 7.0, white);
        ui.circle(at, 5.0, Ink(color::from_hsv(h, s, v), 1.0));

        // Hue.
        let r = f.block(30.0);
        let bar = Rect::new(r.x, r.y + 6.0, r.w, 12.0);
        let rainbow: Vec<Ink> = (0..=6)
            .map(|i| Ink(color::from_hsv(60.0 * i as f32, 1.0, 1.0), 1.0))
            .collect();
        ui.gradient(bar, 6.0, true, &rainbow);
        let t = ui.touch(id("matiz"), bar.grow(6.0));
        if t.held
            && let Some((x, _)) = ui.input.mouse
        {
            h = ((x - bar.x) / bar.w).clamp(0.0, 0.9999) * 360.0;
        }
        let at = (bar.x + h / 360.0 * bar.w, bar.mid());
        ui.circle(at, 9.0, dark);
        ui.circle(at, 8.0, white);
        ui.circle(at, 5.5, pure);
        self.hsv = (h, s, v);
        let dragged = ui.is_active(id("quadro")) || ui.is_active(id("matiz"));
        if dragged {
            self.typed = None;
            self.set_color(what, color::from_hsv(h, s, v));
        }

        // The code, which can be typed.
        f.first = true;
        let r = f.row(ui, "Código", "");
        let field = r.end(116.0, 30.0);
        let t = ui.touch(id("codigo"), field);
        let p = ui.pal;
        if t.clicked {
            self.typed = Some(String::new());
        } else if ui.input.pressed && !t.held {
            self.typed = None;
        }
        if let Some(text) = &mut self.typed {
            for c in std::mem::take(&mut ui.input.chars) {
                match c {
                    '\u{8}' => drop(text.pop()),
                    c if c.is_ascii_hexdigit() && text.len() < 6 => {
                        text.push(c.to_ascii_uppercase())
                    }
                    _ => {}
                }
            }
        }
        ui.fill(field, 6.0, p.control);
        if let Some(c) = self.typed.as_deref().and_then(Rgb::parse) {
            self.set_color(what, c);
            self.hsv = color::to_hsv(c);
            self.typed = None;
        }
        let shown = match &self.typed {
            Some(t) => format!("#{t}|"),
            None => self.color(what).to_string(),
        };
        if self.typed.is_some() {
            ui.outline(field, 6.0, p.accent, 1.5);
        }
        ui.circle(
            (field.x + 17.0, field.mid()),
            6.0,
            Ink(self.color(what), 1.0),
        );
        let text = Rect::new(field.x + 31.0, field.y, field.w - 31.0, field.h);
        ui.text(text, &shown, Font::Body, p.text, Align::Left);

        // And the ready-made ones.
        let r = f.block(24.0);
        ui.text(r, "Cores prontas", Font::Small, p.dim, Align::Left);
        let w = f.w / 24.0;
        for line in color::WINDOWS.chunks(24) {
            let row = f.block(w);
            for (i, &c) in line.iter().enumerate() {
                let c = color::rgb(c);
                let r = Rect::new(row.x + i as f32 * w, row.y, w, w);
                let key = id(("pronta", c.to_string()));
                let t = ui.touch(key, r);
                let k = ui.follow(key, t.hover as u8 as f32, 0.12);
                let size = (w / 2.0 - 3.0).min(11.0) + k;
                ui.circle((r.x + w / 2.0, r.mid()), size, Ink(c, 1.0));
                if t.clicked {
                    self.set_color(what, c);
                    self.hsv = color::to_hsv(c);
                    self.typed = None;
                }
            }
        }
        ui.busy |= self.color(what) != before;
    }

    /// Picture and name of a program at the left of a row.
    fn program(&mut self, ui: &Ui, r: Rect, exe: &str) {
        if !self.pictures.contains_key(exe) {
            let mut img = Image::clone(self.icons.get(exe, 48));
            gpu::premultiply(&mut img);
            if let Ok(b) = gpu::upload(&ui.ctx, img.w, img.h, &img.px) {
                self.pictures.insert(exe.into(), b);
            }
        }
        if let Some(b) = self.pictures.get(exe) {
            let to = Rect::new(r.x, r.mid() - 12.0, 24.0, 24.0).d2d();
            let how = D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC;
            unsafe { ui.ctx.DrawBitmap(b, Some(&to), 1.0, how, None, None) };
        }
        let name = self
            .names
            .entry(exe.to_string())
            .or_insert_with(|| names::of(exe));
        let text = Rect::new(r.x + 36.0, r.y, r.w - 150.0, r.h);
        ui.text(text, name, Font::Body, ui.pal.text, Align::Left);
    }

    fn pick_apps(&mut self, ui: &mut Ui, f: &mut Flow, hidden: bool) {
        for exe in self.programs.clone() {
            let r = f.row(ui, "", "");
            self.program(ui, r, &exe);
            let c = &mut self.now.config;
            let list = if hidden {
                &mut c.dock.hidden
            } else {
                &mut c.alerts.muted
            };
            let was = list.iter().any(|l| pins::same(l, &exe));
            let mut want = was;
            ui.switch(&exe, r, &mut want);
            if want && !was {
                list.push(exe);
            } else if was && !want {
                list.retain(|l| !pins::same(l, &exe));
            }
        }
    }

    fn arrange_pins(&mut self, ui: &mut Ui, f: &mut Flow) {
        if self.now.pins.is_empty() {
            let r = f.row(ui, "", "");
            let text =
                "Nenhum ainda. Na barra de tarefas, clique com o botão direito no app e em Fixar.";
            ui.text(r, text, Font::Body, ui.pal.dim, Align::Left);
        }
        let mut change = None;
        for (i, (exe, _)) in self.now.pins.clone().into_iter().enumerate() {
            let r = f.row(ui, "", "");
            let (rest, gone) = ui.button(&exe, r, "Desafixar");
            let t = ui.touch(id(("fixado", &exe)), rest);
            if t.held {
                ui.fill(
                    Rect::new(r.x - 10.0, r.y + 2.0, r.w + 20.0, 41.0),
                    8.0,
                    ui.pal.control,
                );
                let y = ui.input.mouse.map_or(r.mid(), |m| m.1);
                if y < r.y && i > 0 {
                    change = Some((i, Some(i - 1)));
                } else if y > r.bottom() && i + 1 < self.now.pins.len() {
                    change = Some((i, Some(i + 1)));
                }
            }
            if gone {
                change = Some((i, None));
            }
            self.program(ui, r, &exe);
        }
        match change {
            Some((i, Some(to))) => self.now.pins.swap(i, to),
            Some((i, None)) => drop(self.now.pins.remove(i)),
            None => return,
        }
        ui.busy = true;
    }
}

fn count(n: usize) -> String {
    match n {
        0 => "Escolher".into(),
        1 => "1 app".into(),
        n => format!("{n} apps"),
    }
}

/// The changelogs of the dock and of kraken, with only the parts people read.
fn news(ui: &Ui, f: &mut Flow) {
    const FILES: [(&str, &str); 3] = [
        ("Kraken", include_str!("../../../CHANGELOG.md")),
        (
            "Barra de tarefas",
            include_str!("../../../tentacles/dock/CHANGELOG.md"),
        ),
        ("Painel", include_str!("../CHANGELOG.md")),
    ];
    for (name, text) in FILES {
        let from = text.find("\n## ").unwrap_or(text.len());
        for line in text[from..].lines().map(|l| l.replace('`', "")) {
            if let Some(v) = line.strip_prefix("## ") {
                f.y += 12.0;
                let r = f.block(24.0);
                ui.text(
                    r,
                    &format!("{name} {v}"),
                    Font::Strong,
                    ui.pal.text,
                    Align::Left,
                );
            } else if let Some(v) = line.strip_prefix("### ") {
                let r = f.block(22.0);
                ui.text(r, v, Font::Small, ui.pal.accent, Align::Left);
            } else if let Some(v) = line.strip_prefix("- ") {
                ui.circle((f.x + 4.0, f.y + 9.0), 1.6, ui.pal.dim);
                let h = ui.paragraph(f.x + 14.0, f.y, f.w - 14.0, v, Font::Body, ui.pal.dim);
                f.y += h + 4.0;
            }
        }
        f.y += 10.0;
    }
}

fn octopus(ui: &Ui, x: f32, y: f32, dot: f32, c: Ink) {
    let Ok(b) = ui.brush(c) else { return };
    unsafe {
        use windows::Win32::Graphics::Direct2D::{
            D2D1_ANTIALIAS_MODE_ALIASED, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
        };
        ui.ctx.SetAntialiasMode(D2D1_ANTIALIAS_MODE_ALIASED);
        for (j, line) in kraken_core::OCTOPUS.iter().enumerate() {
            for (i, c) in line.bytes().enumerate() {
                if c == b'#' {
                    let r = Rect::new(x + i as f32 * dot, y + j as f32 * dot, dot, dot);
                    ui.ctx.FillRectangle(&r.d2d(), &b);
                }
            }
        }
        ui.ctx.SetAntialiasMode(D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
    }
}
