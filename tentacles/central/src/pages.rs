//! The pages behind the main one: one subject each, from top to bottom, with a way back. A page
//! longer than the panel scrolls under its title.

use kraken_core::quiet::Until;

use crate::cast;
use crate::clip::What;
use crate::join::Lock;
use crate::mixer::AppSound;
use crate::net::Bt;
use crate::pair::{self, Pairing};
use crate::record;
use crate::ui::{
    AWAKE, Act, Ask, BELL_OFF, EYE, EYE_OFF, GAP, HEADER_H, Item, Look, MIC, Model, OFF, Page,
    QUIET, ROW_H, Rect, SLIDER_H, SUN, Step, menu_of, sentence, sound_row,
};

/// A picture that was copied.
const SHOT_H: f32 = 76.0;
/// The button at the end of a line.
const END_W: f32 = 40.0;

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
        Page::Main | Page::Edit => return (Vec::new(), 0.0),
        Page::Mic => mic(m, at, u),
        Page::Power => power(m, at, u),
        Page::Awake => awake(m, at, u),
        Page::Project => project(m, at, u),
        Page::Rate => rate(m, at, u),
        Page::Off => off(m, at, u),
        Page::Bright => bright(m, at, u),
        Page::Wifi => wifi(m, at, u),
        Page::Bluetooth => bluetooth(m, at, u),
        Page::Cast => tv(m, at, u),
        Page::Record => recording(m, at, u),
        Page::Sound => sound(m, at, u),
        Page::Apps => apps(m, at, u),
        Page::Startup => startup(m, at, u),
        Page::Clip => clip(m, at, u),
        Page::Quiet => quiet(m, at, u),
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

fn quiet(m: &Model, at: Rect, u: f32) -> Sheet {
    let mut s = Sheet::new(at, u, "Não perturbe");
    let on = m.still();
    let sub = match m.quiet.all {
        Some(t @ Until::Time(_)) => sentence(&t.words()),
        None if on => "Ligado pelo Windows".into(),
        _ => "Nada aparece nem toca".into(),
    };
    s.switch("Não perturbe", &sub, Act::Quiet, on);
    s.note("Por quanto tempo");
    for (i, (label, _)) in QUIET.iter().enumerate() {
        s.choice(*label, Some(Act::QuietFor(i)), m.span() == Some(i));
    }
    s.space(10.0);
    s.note("Apps silenciados");
    for (i, a) in m.quiet.apps.iter().enumerate() {
        let r = s.take(ROW_H);
        let look = Look::Line {
            glyph: BELL_OFF,
            name: a.name.clone(),
            sub: sentence(&a.until.words()),
        };
        s.out.push(Item::new(r, None, look));
        let (w, h) = (90.0 * u, 30.0 * u);
        let y = (r.y + (r.h - h) / 2.0).round();
        let r = Rect::new(r.x + r.w - w - 4.0 * u, y, w, h);
        let look = Look::Pill("Desfazer".into());
        s.out.push(Item::new(r, Some(Act::Heard(i)), look));
    }
    if m.quiet.apps.is_empty() {
        s.choice("Nenhum app", None, false);
    }
    s.space(6.0);
    s.note("Para silenciar um app, passe o mouse nas notificações dele");
    s.note("O que chega em silêncio fica guardado aqui na Central");
    s
}

fn project(m: &Model, at: Rect, u: f32) -> Sheet {
    let mut s = Sheet::new(at, u, "Projetar");
    modes(&mut s, m);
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

/// How the screens are used: only what Windows takes now.
fn modes(s: &mut Sheet, m: &Model) {
    for (i, label) in crate::project::MODES.iter().enumerate() {
        if m.allowed[i] || m.project == Some(i) {
            s.choice(*label, Some(Act::Project(i)), m.project == Some(i));
        }
    }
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
    if let Some(a) = &m.ask {
        join(&mut s, a);
        return s;
    }
    s.note("Redes por perto");
    for (i, n) in m.nets.iter().enumerate() {
        let tag = match (n.connected, &n.profile) {
            (true, _) => "  ·  conectada",
            (false, Some(_)) => "  ·  salva",
            (false, None) if n.lock.company() => "  ·  pede usuário e senha",
            (false, None) if n.lock.asks() => "  ·  pede senha",
            (false, None) if n.lock == Lock::Other => "  ·  proteção sem suporte",
            (false, None) if !n.connected => "  ·  aberta",
            _ => "",
        };
        let label = format!("{}{tag}", n.ssid);
        let can = n.profile.is_some() || n.lock != Lock::Other;
        s.choice(label, can.then_some(Act::Network(i)), n.connected);
    }
    if m.nets.iter().any(|n| n.connected) {
        s.pill("Desconectar", Act::Disconnect);
    }
    s
}

/// One network: its password, and how the try is going.
fn join(s: &mut Sheet, a: &Ask) {
    let name = &a.net.ssid;
    let busy = a.step == Step::Joining;
    if a.writes() {
        if let Some(user) = &a.user {
            s.note(format!("Usuário de {name}"));
            let r = s.take(SLIDER_H);
            let look = Look::Field {
                key: user.clone(),
                show: true,
                on: a.on_user,
            };
            s.out.push(Item::new(r, Some(Act::User), look));
            s.space(4.0);
            s.note("Senha");
        } else {
            s.note(format!("Senha de {name}"));
        }
        let r = s.take(SLIDER_H);
        let look = Look::Field {
            key: a.key.clone(),
            show: a.show,
            on: !a.on_user,
        };
        s.out.push(Item::new(r, Some(Act::Key), look));
        let w = END_W * s.u;
        let eye = Rect::new(r.x + r.w - w - 4.0 * s.u, r.y, w, r.h);
        let look = Look::Spot(if a.show { EYE_OFF } else { EYE });
        s.out.push(Item::new(eye, Some(Act::KeyShow), look));
        s.space(4.0);
    }
    s.note(match a.step {
        Step::Joining => format!("Conectando em {name}…"),
        Step::Wrong if a.user.is_some() => "A rede não aceitou esse usuário e senha".into(),
        Step::Wrong => "O Windows disse que a senha não é essa".into(),
        Step::Unknown => "O certificado dessa rede não é conhecido aqui".into(),
        Step::Failed if a.net.lock.asks() => "Não conectou: confira a senha e o sinal".into(),
        Step::Failed => "Não conectou: confira o sinal".into(),
        Step::Typing if a.fits() => "Enter também conecta".into(),
        Step::Typing if a.user.is_some() => "Os que a empresa ou a escola deu".into(),
        Step::Typing => "A senha tem 8 letras ou mais".into(),
    });
    if a.step == Step::Unknown {
        s.note("Peça a quem cuida da rede para instalar ele no PC");
    }
    let ready = if a.writes() {
        a.fits()
    } else {
        a.step != Step::Typing
    };
    if !busy && ready {
        s.pill("Conectar", Act::KeyJoin);
    }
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
    if let Some(p) = &m.near.pairing {
        pairing(&mut s, p);
        s.space(6.0);
    }
    s.note("Pareados");
    if m.bts.is_empty() {
        s.choice("Nenhum ainda", None, false);
    }
    for (i, b) in m.bts.iter().enumerate() {
        device(&mut s, i, b);
    }
    if m.bts.iter().any(|b| b.audio) {
        s.note("Toque num fone ou caixa para conectar ou soltar");
    }
    s.space(10.0);
    let near = &m.near;
    s.note(if near.looking {
        "Novos por perto  ·  procurando…"
    } else {
        "Novos por perto"
    });
    let fresh = pair::fresh(&near.near, &m.bts);
    for (i, n) in &fresh {
        s.choice(n.name.clone(), Some(Act::Near(*i)), false);
    }
    match (fresh.is_empty(), near.looking) {
        (true, true) => s.note("Ponha o aparelho novo em modo de parear"),
        (true, false) => s.note("Nenhum achado: ele está em modo de parear?"),
        _ => s.note("Toque num aparelho para parear"),
    }
    if !near.looking {
        s.pill("Procurar de novo", Act::LookNear);
    }
    s
}

/// The TVs without a cable.
fn tv(m: &Model, at: Rect, u: f32) -> Sheet {
    let mut s = Sheet::new(at, u, "TV sem fio");
    let c = &m.cast;
    let mut busy = true;
    if let Some((name, step)) = &c.trying {
        match step {
            cast::Step::Joining => {
                s.note(format!("Conectando em {name}…"));
                s.note("Se a TV perguntar, aceite nela");
            }
            cast::Step::Code => {
                s.note(format!("Número que aparece em {name}"));
                let r = s.take(SLIDER_H);
                let look = Look::Field {
                    key: m.code.clone(),
                    show: true,
                    on: true,
                };
                s.out.push(Item::new(r, Some(Act::Key), look));
                s.space(4.0);
                if !m.code.text().is_empty() {
                    s.pill("Conectar", Act::TvCode);
                }
            }
            cast::Step::Leaving => s.note(format!("Desconectando de {name}…")),
            cast::Step::Failed(why) => {
                s.note(name.clone());
                s.note(*why);
                s.space(6.0);
                busy = false;
            }
        }
    } else {
        busy = false;
    }
    if busy {
        return s;
    }
    if let Some(on) = &c.on {
        s.choice(format!("{on}  ·  conectada"), None, true);
        s.space(6.0);
        s.note("Como usar a TV");
        modes(&mut s, m);
        if m.refused {
            s.note("O Windows recusou essa opção agora");
        }
        s.pill("Desconectar", Act::TvLeave);
        return s;
    }
    s.note(if c.looking {
        "Por perto  ·  procurando…"
    } else {
        "Por perto"
    });
    for (i, t) in c.tvs.iter().enumerate() {
        s.choice(t.name.clone(), Some(Act::Tv(i)), false);
    }
    match (c.tvs.is_empty(), c.looking) {
        (true, true) => s.note("Ligue a TV e abra o espelhamento de tela nela"),
        (true, false) => s.note("Nenhuma achada: o espelhamento está aberto na TV?"),
        _ => s.note("Toque numa TV para mandar a tela do PC"),
    }
    if !c.looking {
        s.pill("Procurar de novo", Act::LookTv);
    }
    s
}

/// Recording the screen.
fn recording(m: &Model, at: Rect, u: f32) -> Sheet {
    let mut s = Sheet::new(at, u, "Gravar tela");
    let r = &m.record;
    match r.step {
        record::Step::Idle => {}
        record::Step::Opening => {
            s.note("Abrindo o gravador…");
            return s;
        }
        record::Step::Saving => {
            s.note("Salvando o vídeo…");
            return s;
        }
        record::Step::On(seconds) => {
            s.note(format!("Gravando  ·  {}", record::time(seconds)));
            s.note(match (r.sound, r.mic) {
                (true, true) => "Com o som do PC e o microfone",
                (true, false) => "Com o som do PC",
                (false, true) => "Com o microfone",
                (false, false) => "Sem som",
            });
            s.pill("Parar", Act::RecordStop);
            return s;
        }
    }
    if let Some(why) = &r.why {
        s.note(format!("A gravação parou: {why}"));
        s.space(6.0);
    }
    s.choice("Gravar a tela inteira", Some(Act::Record(false)), false);
    s.choice("Escolher um pedaço", Some(Act::Record(true)), false);
    s.space(10.0);
    let sub = "O que toca no PC vai junto";
    s.switch("Som do PC", sub, Act::RecordSound, r.sound);
    let sub = "Sua voz vai junto";
    s.switch("Microfone", sub, Act::RecordMic, r.mic);
    s.note("Para parar: Win+A e toque em Parar");
    if let Some(name) = r.last.as_ref().and_then(|f| f.file_name()) {
        s.space(10.0);
        s.note("Último vídeo");
        s.choice(name.to_string_lossy(), Some(Act::RecordOpen), false);
        s.pill("Mostrar na pasta", Act::RecordFolder);
    }
    s
}

/// How the pairing goes, and what is asked of the person.
fn pairing(s: &mut Sheet, p: &Pairing) {
    let name = &p.name;
    match &p.step {
        pair::Step::Trying => s.note(format!("Pareando com {name}…")),
        pair::Step::Same(number) => {
            s.note(format!("{name} mostra este número?"));
            s.choice(number.clone(), None, false);
            s.pill("É o mesmo", Act::SameNumber(true));
            s.pill("Não é", Act::SameNumber(false));
        }
        pair::Step::Write(number) => {
            s.note(format!("Digite em {name} e aperte Enter nele"));
            s.choice(number.clone(), None, false);
        }
        pair::Step::Done => s.note(format!("{name} pareado")),
        pair::Step::Failed(why) => {
            s.note(name.clone());
            s.note(*why);
        }
    }
}

/// Where one app comes out.
fn route(s: &mut Sheet, m: &Model, a: &AppSound) {
    s.note(format!("{} sai por", a.name));
    s.choice("A saída do Windows", Some(Act::RouteTo(0)), a.to.is_none());
    for (i, d) in m.outs.iter().enumerate() {
        let chosen = a.to.as_ref() == Some(&d.id);
        s.choice(d.name.clone(), Some(Act::RouteTo(i + 1)), chosen);
    }
    s.space(6.0);
    s.note("O Windows lembra desta escolha");
    s.note("Alguns apps só mudam depois de tocar de novo");
}

fn sound(m: &Model, at: Rect, u: f32) -> Sheet {
    let mut s = Sheet::new(at, u, "Som");
    let chosen = m.route.as_ref();
    if let Some(a) = chosen.and_then(|k| m.mix.apps.iter().find(|a| a.key == *k)) {
        route(&mut s, m, a);
        return s;
    }
    if !m.mix.apps.is_empty() {
        s.note("Volume de cada app");
        for (i, a) in m.mix.apps.iter().enumerate() {
            let r = s.take(38.0);
            sound_row(&mut s.out, r, i, a);
            // The sounds of Windows always follow it, and with one way out there is no choice.
            let choice = m.mix.routes && !a.pids.is_empty();
            if choice && (m.outs.len() > 1 || a.to.is_some()) {
                let text = match &a.to {
                    None => "Sai pela saída do Windows ›".into(),
                    Some(id) => match m.outs.iter().find(|d| d.id == *id) {
                        Some(d) => format!("Sai por {} ›", d.name),
                        None => "Sai por um aparelho desligado agora ›".into(),
                    },
                };
                let r = s.take(24.0);
                let act = Some(Act::Route(i));
                s.out.push(Item::new(r, act, Look::Link(text)));
            }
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
    let page = Act::Open(Page::Startup);
    s.choice("Apps que abrem com o Windows ›", Some(page), false);
    s.space(6.0);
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

fn startup(m: &Model, at: Rect, u: f32) -> Sheet {
    let mut s = Sheet::new(at, u, "Abrem com o Windows");
    let Some(all) = &m.starts else {
        s.note("Lendo a lista…");
        return s;
    };
    if all.is_empty() {
        s.note("Nenhum app abre junto com o Windows");
        return s;
    }
    if m.refused {
        s.note("O Windows não deixou mudar: precisa de administrador");
    } else {
        s.note("Desligado não apaga nada, só não abre sozinho");
    }
    for (i, a) in all.iter().enumerate() {
        let r = s.take(ROW_H);
        let look = Look::Start {
            icon: a.icon.clone(),
            name: a.name.clone(),
            sub: a.whose().into(),
            on: a.on,
        };
        let act = (!a.fixed).then_some(Act::Start(i));
        s.out.push(Item::new(r, act, look));
        s.space(4.0);
    }
    s
}

/// The start of a text, in one line.
fn short(text: &str) -> String {
    const MOST: usize = 60;
    let mut out = String::new();
    // Only its start is looked at: a text may have tens of thousands of letters.
    for word in text.split_whitespace().take(MOST) {
        if !out.is_empty() {
            out.push(' ');
        }
        out.extend(word.chars().take(MOST));
        if out.chars().count() > MOST {
            break;
        }
    }
    out
}

fn clip(m: &Model, at: Rect, u: f32) -> Sheet {
    let mut s = Sheet::new(at, u, "Copiados");
    if let Some(how) = m.read {
        s.note(how);
    }
    s.choice("Copiar texto da tela ›", Some(Act::ScreenText), false);
    s.space(6.0);
    if m.clips.is_empty() {
        s.note("Nada copiado desde que o Kraken abriu");
    }
    for (i, c) in m.clips.iter().enumerate() {
        let (h, look) = match &c.what {
            What::Text(t) => (
                ROW_H,
                Look::Choice {
                    label: short(t),
                    checked: false,
                },
            ),
            What::Picture(p) => {
                let size = format!("Imagem  ·  {} × {}", p.w, p.h);
                (SHOT_H, Look::Shot(p.clone(), size))
            }
        };
        let r = s.take(h);
        s.out.push(Item::new(r, Some(Act::Clip(i)), look));
        let w = END_W * s.u;
        let end = Rect::new(r.x + r.w - w - 4.0 * s.u, r.y, w, r.h);
        let pin = Look::Pin(c.pinned);
        s.out.push(Item::new(end, Some(Act::ClipPin(i)), pin));
    }
    if m.clips.iter().any(|c| !c.pinned) {
        s.pill("Limpar", Act::ClipClear);
    }
    s.space(6.0);
    s.note("Os fixados ficam guardados, trancados na sua conta");
    s.note("Os outros somem ao fechar o Kraken");
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clip::Clip;
    use crate::net::Net;

    const ALL: [Page; 16] = [
        Page::Mic,
        Page::Power,
        Page::Awake,
        Page::Project,
        Page::Rate,
        Page::Off,
        Page::Bright,
        Page::Wifi,
        Page::Bluetooth,
        Page::Cast,
        Page::Record,
        Page::Sound,
        Page::Apps,
        Page::Startup,
        Page::Clip,
        Page::Quiet,
    ];

    fn clips(n: usize) -> Vec<Clip> {
        (0..n)
            .map(|i| Clip {
                what: What::Text(format!("texto {i}").as_str().into()),
                pinned: i == 0,
            })
            .collect()
    }

    fn net(lock: Lock, profile: Option<&str>) -> Net {
        Net {
            ssid: "Rede".into(),
            raw: b"Rede".to_vec(),
            signal: 50,
            lock,
            connected: false,
            profile: profile.map(Into::into),
        }
    }

    fn at() -> Rect {
        Rect::new(10.0, 10.0, 400.0, 600.0)
    }

    #[test]
    fn every_page_has_a_way_back_that_does_not_scroll() {
        let mut m = Model::new();
        m.clips = clips(40);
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
        m.clips = clips(40);
        let (_, max) = items(&m, at(), 1.0);
        assert!(max > 0.0);
        m.scroll = max;
        let (all, _) = items(&m, at(), 1.0);
        let last = all.last().unwrap().rect;
        assert!(last.y + last.h <= 611.0);
    }

    #[test]
    fn a_new_network_is_joined_only_with_a_password_that_can_be_one() {
        let mut m = Model::new();
        (m.page, m.wifi) = (Page::Wifi, Some(true));
        let has = |m: &Model, act: Act| items(m, at(), 1.0).0.iter().any(|i| i.act == Some(act));
        let mut ask = Ask::new(net(Lock::Wpa2, None));
        m.ask = Some(ask.clone());
        assert!(m.typing() && has(&m, Act::Key) && !has(&m, Act::KeyJoin));
        ask.key.extend("inventada".chars());
        m.ask = Some(ask.clone());
        assert!(has(&m, Act::KeyJoin));
        // While it is going there is nothing to press twice.
        ask.step = Step::Joining;
        m.ask = Some(ask);
        assert!(!has(&m, Act::KeyJoin));
        // The keyboard is only wanted while that page is the one open.
        m.page = Page::Main;
        assert!(!m.typing());
    }

    #[test]
    fn a_known_network_asks_for_the_password_only_when_the_kept_one_fails() {
        let mut ask = Ask::new(net(Lock::Wpa3, Some("Rede")));
        ask.step = Step::Joining;
        assert!(!ask.writes());
        ask.step = Step::Wrong;
        assert!(ask.writes());
        // An open one never has where to write.
        let mut open = Ask::new(net(Lock::Open, None));
        open.step = Step::Failed;
        assert!(!open.writes());
    }

    #[test]
    fn the_way_out_of_an_app_is_offered_only_when_there_is_a_choice() {
        let mut m = Model::new();
        m.page = Page::Sound;
        let device = |id: &str| crate::devices::Device {
            id: id.into(),
            name: id.into(),
            default: false,
        };
        let app = |key: &str, pids: Vec<u32>| AppSound {
            key: key.into(),
            name: key.into(),
            icon: None,
            level: 1.0,
            muted: false,
            playing: true,
            pids,
            to: None,
        };
        m.mix.apps = vec![app("a", vec![7]), app("", Vec::new())];
        m.mix.routes = true;
        m.outs = vec![device("x")];
        let links = |m: &Model| {
            let (all, _) = items(m, at(), 1.0);
            all.iter()
                .filter(|i| matches!(i.act, Some(Act::Route(_))))
                .count()
        };
        assert_eq!(links(&m), 0);
        m.outs.push(device("y"));
        // Not for the sounds of Windows.
        assert_eq!(links(&m), 1);
        m.mix.apps[0].to = Some("y".into());
        m.route = Some("a".into());
        let (all, _) = items(&m, at(), 1.0);
        let checked: Vec<_> = all
            .iter()
            .filter(|i| matches!(i.look, Look::Choice { checked: true, .. }))
            .map(|i| i.act)
            .collect();
        assert_eq!(checked, [Some(Act::RouteTo(2))]);
    }

    #[test]
    fn a_long_text_is_shown_by_its_start() {
        assert_eq!(short("  olá \n\t mundo "), "olá mundo");
        assert!(short(&"palavra ".repeat(9000)).chars().count() < 130);
        assert!(short(&"a".repeat(50_000)).len() <= 60);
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
