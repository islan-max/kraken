//! The pages behind the main one: one subject each, from top to bottom, with a way back. A page
//! longer than the panel scrolls under its title.

use crate::net::Bt;
use crate::ui::{
    AWAKE, Act, GAP, HEADER_H, Item, Look, MIC, Model, OFF, Page, ROW_H, Rect, SLIDER_H, SUN,
    menu_of, sound_row,
};

/// Puts one thing under the other.
struct Sheet {
    out: Vec<Item>,
    x: f32,
    y: f32,
    w: f32,
    u: f32,
}

impl Sheet {
    fn new(at: Rect, u: f32, title: &'static str) -> Self {
        let r = Rect::new(at.x, at.y, at.w, HEADER_H * u);
        Sheet {
            out: vec![Item::new(r, Some(Act::Back), Look::Header(title))],
            x: at.x,
            y: at.y + (HEADER_H + GAP) * u,
            w: at.w,
            u,
        }
    }

    fn take(&mut self, h: f32) -> Rect {
        let r = Rect::new(self.x, self.y, self.w, h * self.u);
        self.y += r.h;
        r
    }

    fn space(&mut self, h: f32) {
        self.y += h * self.u;
    }

    fn note(&mut self, text: impl Into<String>) {
        let r = self.take(24.0);
        self.out.push(Item::new(r, None, Look::Note(text.into())));
    }

    fn choice(&mut self, label: impl Into<String>, act: Option<Act>, checked: bool) {
        let r = self.take(ROW_H);
        let label = label.into();
        self.out
            .push(Item::new(r, act, Look::Choice { label, checked }));
    }

    fn switch(&mut self, label: &str, sub: &str, act: Act, on: bool) {
        let r = self.take(ROW_H);
        let look = Look::Switch {
            label: label.into(),
            sub: sub.into(),
            on,
        };
        self.out.push(Item::new(r, Some(act), look));
        self.space(10.0);
    }

    fn slider(&mut self, glyph: char, label: String, level: f32, act: Act) {
        let r = self.take(SLIDER_H);
        let look = Look::Slider {
            glyph,
            label,
            level,
        };
        self.out.push(Item::new(r, Some(act), look));
        self.space(GAP);
    }

    fn pill(&mut self, text: &str, act: Act) {
        self.space(8.0);
        let w = (text.chars().count() as f32 * 7.5 + 34.0).max(110.0) * self.u;
        let r = Rect::new(self.x, self.y, w.min(self.w), 32.0 * self.u);
        self.out
            .push(Item::new(r, Some(act), Look::Pill(text.into())));
        self.space(40.0);
    }
}

/// The items of the page that is open, inside `at`, and how far it scrolls.
pub fn items(m: &Model, at: Rect, u: f32) -> (Vec<Item>, f32) {
    let s = match m.page {
        Page::Main => return (Vec::new(), 0.0),
        Page::Mic => mic(m, at, u),
        Page::Power => power(m, at, u),
        Page::Awake => awake(m, at, u),
        Page::Project => project(m, at, u),
        Page::Rate => rate(m, at, u),
        Page::Off => off(m, at, u),
        Page::Bright => bright(m, at, u),
        Page::Wifi => wifi(m, at, u),
        Page::Bluetooth => bluetooth(m, at, u),
        Page::Sound => sound(m, at, u),
        Page::Apps => apps(m, at, u),
        Page::Clip => clip(m, at, u),
    };
    let max = (s.y - at.y - at.h).max(0.0);
    let up = m.scroll.clamp(0.0, max).round();
    let head = (HEADER_H + GAP) * u;
    let list = Rect::new(at.x, at.y + head, at.w, (at.h - head).max(0.0));
    let mut out = s.out;
    for i in out.iter_mut().skip(1) {
        i.rect.y -= up;
        i.clip = Some(list);
    }
    (out, max)
}

fn mic(m: &Model, at: Rect, u: f32) -> Sheet {
    let mut s = Sheet::new(at, u, "Microfone");
    let (level, muted) = m.mic.unwrap_or_default();
    let sub = "Corta o microfone no Windows inteiro";
    s.switch("Mudo", sub, Act::Mic, muted);
    s.slider(MIC, "Volume do microfone".into(), level, Act::MicLevel);
    s.space(6.0);
    s.note("Usando o microfone agora");
    names(&mut s, &m.uses.mic);
    s.space(6.0);
    s.note("Usando a câmera agora");
    names(&mut s, &m.uses.camera);
    s
}

fn names(s: &mut Sheet, who: &[String]) {
    if who.is_empty() {
        s.choice("Nenhum app", None, false);
    }
    for n in who {
        s.choice(n.clone(), None, false);
    }
}

fn power(m: &Model, at: Rect, u: f32) -> Sheet {
    let mut s = Sheet::new(at, u, "Modo de energia");
    for (i, label) in crate::power::MODES.iter().enumerate() {
        s.choice(*label, Some(Act::Power(i)), m.power == Some(i));
    }
    s
}

fn awake(m: &Model, at: Rect, u: f32) -> Sheet {
    let mut s = Sheet::new(at, u, "Manter acordado");
    let label = "Manter o PC acordado";
    s.switch(label, "A tela não apaga", Act::Awake, m.awake.on);
    s.note("Por quanto tempo");
    for (i, label) in AWAKE.iter().enumerate() {
        s.choice(*label, Some(Act::AwakeFor(i)), m.awake.choice == i);
    }
    s
}

fn project(m: &Model, at: Rect, u: f32) -> Sheet {
    let mut s = Sheet::new(at, u, "Projetar");
    for (i, label) in crate::project::MODES.iter().enumerate() {
        if m.allowed[i] || m.project == Some(i) {
            s.choice(*label, Some(Act::Project(i)), m.project == Some(i));
        }
    }
    s.space(6.0);
    if m.refused {
        s.note("O Windows recusou essa opção agora");
    } else if m.allowed.iter().filter(|a| **a).count() <= 1 {
        s.note("Só tem uma tela ligada agora");
        s.note("Notebook com a tampa fechada não conta como tela");
    } else {
        s.note("O mesmo que o Win + P");
    }
    s
}

fn rate(m: &Model, at: Rect, u: f32) -> Sheet {
    let mut s = Sheet::new(at, u, "Taxa da tela");
    for (i, hz) in m.rates.iter().enumerate() {
        s.choice(format!("{hz} Hz"), Some(Act::Rate(i)), m.rate == Some(*hz));
    }
    s.space(6.0);
    if m.refused {
        s.note("O Windows recusou essa taxa agora");
    } else if m.rates.len() <= 1 {
        s.note("Esta tela só tem essa taxa nesta resolução");
    } else {
        s.note("Mais Hz deixa o movimento mais liso");
    }
    s
}

fn off(m: &Model, at: Rect, u: f32) -> Sheet {
    let mut s = Sheet::new(at, u, "Desligar daqui a pouco");
    if let Some(o) = &m.off {
        let what = if o.sleep { "Suspende" } else { "Desliga" };
        s.note(format!("{what} às {}", o.at));
        s.pill("Cancelar", Act::OffCancel);
    }
    for (sleep, title) in [(false, "Desligar em"), (true, "Suspender em")] {
        s.note(title);
        for (i, label) in OFF.iter().enumerate() {
            s.choice(*label, Some(Act::Off(sleep, i)), false);
        }
        s.space(10.0);
    }
    s.note("1 minuto antes a Central abre e avisa");
    s.note("Fechar o Kraken cancela");
    s
}

fn bright(m: &Model, at: Rect, u: f32) -> Sheet {
    let mut s = Sheet::new(at, u, "Brilho");
    for (i, screen) in m.screens.iter().enumerate() {
        s.slider(SUN, screen.name.clone(), screen.level, Act::Bright(i));
    }
    s
}

fn wifi(m: &Model, at: Rect, u: f32) -> Sheet {
    let mut s = Sheet::new(at, u, "Wi-Fi");
    let on = m.wifi == Some(true);
    s.switch("Wi-Fi", "Liga e desliga o adaptador", Act::Wifi, on);
    if !on {
        return s;
    }
    s.note("Redes por perto");
    for (i, n) in m.nets.iter().enumerate() {
        let tag = match (n.connected, &n.profile) {
            (true, _) => "  ·  conectada",
            (false, Some(_)) => "  ·  salva",
            (false, None) if n.secured => "  ·  pede senha",
            _ => "",
        };
        let label = format!("{}{tag}", n.ssid);
        s.choice(label, Some(Act::Network(i)), n.connected);
    }
    if m.nets.iter().any(|n| n.connected) {
        s.pill("Desconectar", Act::Disconnect);
    }
    s.space(6.0);
    s.note("Rede nova: o Windows pede a senha");
    s
}

fn device(s: &mut Sheet, i: usize, b: &Bt) {
    let tag = if b.connected { "  ·  conectado" } else { "" };
    let act = b.audio.then_some(Act::Device(i));
    s.choice(format!("{}{tag}", b.name), act, b.connected);
}

fn bluetooth(m: &Model, at: Rect, u: f32) -> Sheet {
    let mut s = Sheet::new(at, u, "Bluetooth");
    let on = m.bluetooth == Some(true);
    let sub = "Liga e desliga o adaptador";
    s.switch("Bluetooth", sub, Act::Bluetooth, on);
    if !on {
        return s;
    }
    s.note("Dispositivos pareados");
    for (i, b) in m.bts.iter().enumerate() {
        device(&mut s, i, b);
    }
    s.space(6.0);
    s.note("Toque num fone ou caixa para conectar ou soltar");
    s
}

fn sound(m: &Model, at: Rect, u: f32) -> Sheet {
    let mut s = Sheet::new(at, u, "Som");
    if !m.mix.apps.is_empty() {
        s.note("Volume de cada app");
        for (i, a) in m.mix.apps.iter().enumerate() {
            let r = s.take(38.0);
            sound_row(&mut s.out, r, i, a);
            s.space(6.0);
        }
        s.space(8.0);
    }
    s.note("Sai por");
    for (i, d) in m.outs.iter().enumerate() {
        s.choice(d.name.clone(), Some(Act::Output(i)), d.default);
    }
    s.space(10.0);
    s.note("Entra por");
    for (i, d) in m.ins.iter().enumerate() {
        s.choice(d.name.clone(), Some(Act::Input(i)), d.default);
    }
    if m.bts.iter().any(|b| b.audio) {
        s.space(10.0);
        s.note("Fones e caixas Bluetooth");
        for (i, b) in m.bts.iter().enumerate().filter(|(_, b)| b.audio) {
            device(&mut s, i, b);
        }
    }
    s
}

fn apps(m: &Model, at: Rect, u: f32) -> Sheet {
    let mut s = Sheet::new(at, u, "Apps ao fundo");
    if let Some((i, a)) = m.sel.and_then(|i| m.apps.get(i).map(|a| (i, a))) {
        for (text, act, _) in menu_of(m, a) {
            if act == Act::AppClose {
                if i > 0 {
                    s.choice("Subir na lista", Some(Act::AppUp), false);
                }
                if i + 1 < m.apps.len() {
                    s.choice("Descer na lista", Some(Act::AppDown), false);
                }
            }
            s.choice(text, Some(act), false);
        }
        s.space(6.0);
        s.note("Fechar encerra o app: o que não foi salvo se perde");
        return s;
    }
    if m.apps.is_empty() {
        s.note("Nenhum app com ícone perto do relógio");
        return s;
    }
    let total: u64 = m.apps.iter().map(|a| a.weight).sum();
    s.note(format!("Memória de todos: {}", crate::apps::weight(total)));
    for (i, a) in m.apps.iter().enumerate() {
        let r = s.take(ROW_H);
        let mut side = crate::apps::weight(a.weight);
        if !m.prefs.shown(&a.exe) {
            side = format!("escondido  ·  {side}");
        }
        let look = Look::AppRow {
            icon: a.icon.clone(),
            name: a.name.clone(),
            side,
        };
        s.out.push(Item::new(r, Some(Act::AppMenu(i)), look));
    }
    let text = if m.sure == Some(Act::CloseAll) {
        "Toque de novo para fechar todos"
    } else {
        "Fechar todos"
    };
    s.pill(text, Act::CloseAll);
    s.space(6.0);
    s.note("Fechar encerra os apps: o que não foi salvo se perde");
    s
}

fn clip(m: &Model, at: Rect, u: f32) -> Sheet {
    let mut s = Sheet::new(at, u, "Copiados");
    if m.clips.is_empty() {
        s.note("Nada copiado desde que o Kraken abriu");
    }
    for (i, c) in m.clips.iter().enumerate() {
        let line: String = c.split_whitespace().collect::<Vec<_>>().join(" ");
        let mut short: String = line.chars().take(40).collect();
        if line.chars().count() > 40 {
            short.push('…');
        }
        s.choice(short, Some(Act::Clip(i)), false);
    }
    if !m.clips.is_empty() {
        s.pill("Limpar", Act::ClipClear);
    }
    s.space(6.0);
    s.note("Fica só na memória; some ao fechar o Kraken");
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: [Page; 12] = [
        Page::Mic,
        Page::Power,
        Page::Awake,
        Page::Project,
        Page::Rate,
        Page::Off,
        Page::Bright,
        Page::Wifi,
        Page::Bluetooth,
        Page::Sound,
        Page::Apps,
        Page::Clip,
    ];

    fn at() -> Rect {
        Rect::new(10.0, 10.0, 400.0, 600.0)
    }

    #[test]
    fn every_page_has_a_way_back_that_does_not_scroll() {
        let mut m = Model::new();
        m.clips = (0..40).map(|i| format!("texto {i}")).collect();
        m.scroll = 5000.0;
        for p in ALL {
            m.page = p;
            let (all, _) = items(&m, at(), 1.0);
            assert_eq!(all[0].act, Some(Act::Back), "{p:?}");
            assert_eq!(all[0].rect.y, 10.0, "{p:?}");
        }
    }

    #[test]
    fn a_long_page_scrolls_to_its_end() {
        let mut m = Model::new();
        m.page = Page::Clip;
        m.clips = (0..40).map(|i| format!("texto {i}")).collect();
        let (_, max) = items(&m, at(), 1.0);
        assert!(max > 0.0);
        m.scroll = max;
        let (all, _) = items(&m, at(), 1.0);
        let last = all.last().unwrap().rect;
        assert!(last.y + last.h <= 611.0);
    }

    #[test]
    fn only_what_windows_takes_is_offered_and_the_reason_is_said() {
        let mut m = Model::new();
        m.page = Page::Project;
        m.project = Some(0);
        m.allowed = [true, false, false, false];
        let (all, _) = items(&m, at(), 1.0);
        let offered = |all: &[Item]| {
            let modes = all
                .iter()
                .filter(|i| matches!(i.act, Some(Act::Project(_))));
            modes.count()
        };
        assert_eq!(offered(&all), 1);
        assert!(
            all.iter()
                .any(|i| matches!(&i.look, Look::Note(t) if t.contains("uma tela")))
        );
        m.allowed = [true; 4];
        assert_eq!(offered(&items(&m, at(), 1.0).0), 4);
    }
}
