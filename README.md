# Kraken

Shell próprio para o Windows 11, escrito em Rust, com visual de Mac e a nossa cara.

> Em alpha. A versão atual está em [`VERSION`](VERSION) e as mudanças em [`CHANGELOG.md`](CHANGELOG.md). Feito para uso pessoal.

Cada peça é um **tentáculo**: quando liga, desliga a peça nativa do Windows; quando desliga ou trava, a nativa volta.

## O que já tem

| Parte | O que faz |
| --- | --- |
| [Barra de tarefas](tentacles/dock/CHANGELOG.md) | Apps abertos e fixados com onda no mouse, miniaturas e menu próprio, que também reinicia o app. Também traz a tela de energia (Win+S): suspender, hibernar, reiniciar e desligar com a tela borrada. Uma em cada monitor, e some quando uma janela precisa do espaço |
| [Barra de cima](tentacles/topbar/CHANGELOG.md) | App em foco, Bluetooth, rede, som (parando o mouse: aparelho, volume e bateria do fone), tela, bateria e hora, mais avisos que só aparecem quando importam (microfone mudo, VPN, disco cheio, transmissão de tela e outros). O clique abre a Central com a opção piscando. Acompanha a cor da janela encostada nela |
| [Ilha](tentacles/island/CHANGELOG.md) | Hora e clima, música, chamadas, notificações dos apps e avisos de volume, brilho, Bluetooth e bateria. Abre em páginas de música, calendário, clima e hardware |
| [Central](tentacles/central/CHANGELOG.md) | Painel lateral na direita, aberto por Win + A, na tela onde está o mouse, em blocos por assunto. Conexão: Wi-Fi (com a senha de rede nova e o usuário das redes de empresa), Bluetooth (com busca e pareamento de aparelho novo), TV sem fio (procura, conecta e desconecta) e não perturbe com tempo. Som: volume geral, volume e saída de cada app, saída e entrada de som. Tela: brilho, modo escuro, luz noturna, projetar, taxa em Hz, gravar (a tela inteira ou um pedaço, com o som do PC e o microfone) e apagar a tela. PC: modo de energia, manter acordado, microfone e quem está usando ele, copiados (texto e imagem, com fixar, e copiar texto da tela), desligar ou suspender daqui a pouco. Pendrive: abrir e ejetar, só com um ligado. Apps ao fundo: clique, clique duplo e o menu do próprio app, silenciar, reiniciar, fechar, a memória de cada um e quais abrem com o Windows. Notificações do Windows por app, com tirar uma, tirar o grupo, limpar tudo e silenciar um app (1 hora, hoje ou sempre). Editar: a ordem, o tamanho e o que fica escondido, arrastando na própria tela |
| [Launchpad](tentacles/launchpad/CHANGELOG.md) | Tela cheia com o fundo desfocado (uma foto da tela de quando ele abre) e todos os apps instalados (programas e Loja) em páginas. A tecla **Windows** abre: já dá para digitar, o primeiro resultado fica em foco e o Enter abre. Os apps se arrastam para reordenar; botão direito abre as opções do app em quadrados (abrir, admin, fixar, local, copiar, editar, mover, esconder, remover); no espaço vazio, adiciona um atalho, ordena por nome ou procura apps novos; e segurar o botão esquerdo faz os apps tremerem (modo editar); pastas e outras opções ficam na página "Launchpad" do painel |
| [Painel](crates/panel/CHANGELOG.md) | Configurações, aplicadas na hora |
| [Vigia](crates/watcher/CHANGELOG.md) | Reabre o Kraken se ele cair ou travar. Na terceira queda seguida, devolve a barra do Windows |
| [Gravador](crates/recorder/CHANGELOG.md) | Grava a tela num vídeo MP4, a pedido da Central. É um programa à parte e só existe enquanto grava. Os vídeos ficam em Vídeos, na pasta Gravações de Tela |

Os próximos passos estão no [roadmap](docs/roadmap-barra-de-cima.md).

## Instalar

Precisa do Rust (`rustup`) e das ferramentas de C++ do Visual Studio. Num PowerShell como administrador:

```
.\scripts\instalar.ps1
```

Ele abre como administrador em todo logon. Para remover: `.\scripts\desinstalar.ps1`.

## Usar

| Atalho | O que faz |
| --- | --- |
| **Win + A** | Abre e fecha a Central. Um clique em rede, Bluetooth, som, tela ou bateria na barra de cima também abre. Fecha com Esc ou com um clique fora dela |
| **Windows** (sozinha) | Abre e fecha o Launchpad, no lugar do menu Iniciar. Digite para pesquisar, setas mudam o foco, **Enter** abre e **Esc** fecha. Arraste um app para reordenar (com as pastas ligadas no painel, solte sobre outro para criar uma pasta). Botão direito abre as opções do app (em **Editar** se troca o ícone e o nome); no espaço vazio, adiciona um atalho, ordena por nome ou acha apps novos. Setas nas laterais, a roda do mouse ou arrastar o fundo trocam de página. Se o Kraken fechar, a tecla volta ao menu Iniciar |
| **Win + Shift + I** | Abre as configurações. O botão direito num espaço vazio da barra de tarefas também abre |
| **Win + S** | Abre a tela de energia: suspender, hibernar, reiniciar e desligar. O botão do Windows na barra de cima também abre |
| **Ctrl + Alt + Shift + Esc** | Emergência: fecha o Kraken e devolve a barra do Windows |

Com o Kraken aberto, o **Não perturbe** do Windows fica ligado: é assim que o balão some e a notificação aparece só na ilha. Ele volta ao normal quando o Kraken fecha.

| Comando | O que faz |
| --- | --- |
| `kraken --sair` | Fecha o Kraken e devolve a barra e os balões do Windows |
| `kraken --restaurar` | Devolve a barra e os balões do Windows se o Kraken tiver sido fechado à força |
| `kraken --versao` | Mostra a versão do Kraken e a de cada tentáculo |
| `kraken --listar` | Mostra os apps e as tarefas que cada barra de tarefas exibiria |

## Desenvolvimento

Para testar só a barra de cima, sem mexer no Kraken instalado: `cargo run -p kraken-topbar --example barra` (com `-- --sair` ela fecha). Para a ilha junto: `cargo run -p kraken-island --example ilha`. Para o Launchpad sozinho: `cargo run -p kraken-launchpad --example launchpad`.

Cada mudança começa em uma issue, é feita em uma branch a partir de `develop` e entra por pull request.
A `main` recebe apenas versões. As regras completas estão no [`CLAUDE.md`](CLAUDE.md).

O Kraken tem uma versão e cada tentáculo tem a sua. Toda mudança sobe a versão do tentáculo (no `Cargo.toml` dele) e entra no `CHANGELOG.md` dele.

## Licença

[MIT](LICENSE). Os ícones da barra de cima são do [Material Symbols Rounded](https://github.com/google/material-design-icons) (Google, Apache 2.0).
