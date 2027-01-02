# Mudanças do Kraken

Aqui fica a versão do sistema inteiro. Cada tentáculo tem a própria versão e o próprio histórico.

| Parte | Versão | Histórico |
| --- | --- | --- |
| Central | 0.16.0 | [tentacles/central/CHANGELOG.md](tentacles/central/CHANGELOG.md) |
| Ilha | 0.6.1 | [tentacles/island/CHANGELOG.md](tentacles/island/CHANGELOG.md) |
| Launchpad | 1.0.0 | [tentacles/launchpad/CHANGELOG.md](tentacles/launchpad/CHANGELOG.md) |
| Barra de cima | 0.10.0 | [tentacles/topbar/CHANGELOG.md](tentacles/topbar/CHANGELOG.md) |
| Barra de tarefas | 1.6.14 | [tentacles/dock/CHANGELOG.md](tentacles/dock/CHANGELOG.md) |
| Painel | 0.5.1 | [crates/panel/CHANGELOG.md](crates/panel/CHANGELOG.md) |
| Vigia | 0.1.0 | [crates/watcher/CHANGELOG.md](crates/watcher/CHANGELOG.md) |
| Gravador | 0.1.0 | [crates/recorder/CHANGELOG.md](crates/recorder/CHANGELOG.md) |

## 0.40.0-alpha (2027-01-02)
- Central 0.16.0: editar o painel, arrastando na própria tela. Dá para mudar a ordem, o tamanho e esconder o que não usa.

## 0.39.1-alpha (2027-01-01)
- Central 0.15.1: um clique duplo em Desfazer não silencia mais o app para sempre.

## 0.39.0-alpha (2027-01-01)
- Central 0.15.0: silenciar um app pela setinha das notificações dele, não perturbe com tempo e uma queda rara corrigida na lista dos apps ao fundo.
- Ilha 0.6.1: não mostra nem toca o que está silenciado na Central.

## 0.38.0-alpha (2026-12-29)
- Barra de cima 0.10.0: o clique em rede, Bluetooth, som, tela e bateria abre a Central, e não mais uma página do Windows.
- Central 0.14.0: pisca por cima da opção clicada na barra de cima.

## 0.37.0-alpha (2026-12-29)
- Central 0.13.0: TV sem fio, gravar a tela e Wi-Fi de empresa ficam no próprio painel. Nada nela abre mais uma tela do Windows.
- Gravador 0.1.0: parte nova, um programa separado que só existe enquanto a tela é gravada.

## 0.35.0-alpha (2026-12-27)
- Central 0.11.0: clique, clique duplo e menu do próprio app nos apps ao fundo, busca e pareamento de Bluetooth novo, e a luz noturna corrigida.
- Barra de tarefas 1.6.14: apps abertos depois do Kraken voltam a conseguir pôr o ícone perto do relógio.

## 0.34.1-alpha (2026-12-26)
- Central 0.10.1: copiar texto da tela é só arrastar em volta dele, e Gravar tela abre direto no gravador.

## 0.34.0-alpha (2026-12-26)
- Central 0.10.0: senha de Wi-Fi novo no próprio painel, ejetar pendrive, apps que abrem com o Windows, copiados com imagem e fixados, copiar texto da tela e a saída de som de cada app.

## 0.33.2-alpha (2026-12-26)
- Central 0.9.2: o destaque fica sempre embaixo do mouse, mesmo quando a página muda.

## 0.33.1-alpha (2026-12-26)
- Central 0.9.1: arrastar uma barra enquanto o painel muda continua mexendo só nela.

## 0.33.0-alpha (2026-12-26)
- Central 0.9.0: painel em blocos por assunto, volume de cada app, página do microfone, TV sem fio, gravar, taxa da tela, apagar a tela e desligar daqui a pouco. Saíram o calendário, a página Mais, capturar a tela e bloquear o PC.
- Barra de tarefas 1.6.13: diz qual é a tela do notebook, sem mudança para quem usa.

## 0.32.1-alpha (2026-12-23)
- Central 0.8.1: o vidro das configurações aparece em volta, e a parte escura fica só nas seções.
- Barra de tarefas 1.6.12: o vidro de dentro só é reposicionado quando muda de lugar, sem mudança para quem usa.

## 0.32.0-alpha (2026-12-23)
- Central 0.8.0: o painel usa o mesmo vidro vivo das configurações.
- Barra de tarefas 1.6.11 e painel 0.5.1: as medidas desse vidro ficam num lugar só, sem mudança para quem usa.

## 0.31.0-alpha (2026-12-22)
- Junta a `develop` (Launchpad 1.0.0) na Central. Central 0.7.1 e barra de tarefas 1.6.10: o gancho de teclado dividido e o deslizar de lado seguem como antes.

## 0.30.0-alpha (2026-12-22)
- Launchpad 1.0.0: primeira versão completa, aprovada no uso.

## 0.29.0-alpha (2026-12-22)
- Launchpad 0.13.0: o fundo desfocado é uma foto da tela de quando ele abre. Um vídeo ou uma animação atrás não gasta mais a placa de vídeo.
- Barra de tarefas 1.6.9: o vidro aceita uma imagem parada no lugar do que está atrás, sem mudança para quem usa a barra.

## 0.28.2-alpha (2026-12-22)
- Launchpad 0.12.2: no modo editar os ícones tremem a uns 30 passos por segundo, com metade do processador.
- Barra de tarefas 1.6.8: o relógio das animações aceita um ritmo escolhido por quem usa, sem mudança para quem usa a barra.

## 0.28.1-alpha (2026-12-22)
- Launchpad 0.12.1: o destaque do app é deslizado pelo próprio Windows, e o mouse trocando de app gasta uns 90% menos processador.
- Barra de tarefas 1.6.7: a parte que desenha ganhou essa camada que desliza, sem mudança para quem usa.

## 0.28.0-alpha (2026-12-22)
- Launchpad 0.12.0: as animações seguem a velocidade do monitor, a de abrir aparece inteira, e sobra menos memória depois de fechar.
- Barra de cima 0.9.1: espera os avisos do Windows em vez de conferir a cada 30 s.
- Barra de tarefas 1.6.6: ouve o teclado numa thread própria e trabalha menos durante jogos.

## 0.27.3-alpha (2026-12-22)
- Launchpad 0.11.3: "Admin" no menu não derruba mais o Kraken; o cursor e o destaque redesenham só o pedaço deles.
- Barra de tarefas 1.6.5: a parte que desenha sabe mostrar só um pedaço da janela.

## 0.27.2-alpha (2026-12-21)
- Launchpad 0.11.2: ao fechar, a memória da placa de vídeo é devolvida na hora.
- Barra de tarefas 1.6.4: a parte que desenha ganhou a função que devolve essa memória.

## 0.27.1-alpha (2026-12-21)
- Launchpad 0.11.1: menus do botão direito 35% maiores.

## 0.27.0-alpha (2026-12-21)
- Launchpad 0.11.0: a placa dos ícones é cinza-escura com as cores do próprio ícone desfocadas, os ícones ficam mais longe da borda, e os menus do botão direito são desenhados pelo mesmo código do menu da barra de tarefas.
- Barra de tarefas 1.6.3: o desenho do menu virou peças que o Launchpad também usa, sem mudança para quem usa.

## 0.26.0-alpha (2026-12-21)
- Launchpad 0.10.0: menu do botão direito em quadrados sobre vidro desfocado, com "Editar" (trocar ícone, renomear, original); menu no espaço vazio (adicionar atalho, ordenar por nome, achar apps novos); ícones grandes tirados do próprio programa quando o Windows entrega um de 48 px.
- Barra de tarefas 1.6.2: a leitura de ícones fica disponível para o Launchpad, sem mudança para quem usa.

## 0.25.1-alpha (2026-12-21)
- Launchpad 0.9.1: placa dos ícones opaca com degradê da cor do ícone (como no MyDockFinder), brilho da borda da placa pela metade, abrir e fechar com o mesmo tempo, botão de remover vermelho com "−" (como no iPhone), a lupa some junto com o texto ao digitar, sem bolha de seleção quando a pesquisa não acha nada, pasta de ícones volta a se chamar `icones`.

## 0.25.0-alpha (2026-12-21)
- Launchpad 0.9.0: placas de vidro translúcidas e sombras nos ícones (estilo MyDockFinder), abrir e fechar com zoom e fade no centro da tela, botão de remover redondo com ×, menu do botão direito com o visual da barra de tarefas e símbolos em duas cores, caminho do app encontrado também para programas fora da Loja, campo de pesquisa mais escuro.
- Barra de tarefas 1.6.1: nova função de zoom e fade da janela (usada pelo Launchpad).

## 0.24.0-alpha (2026-12-21)
- Launchpad 0.8.0: os ícones são feitos fora da tela e guardados em arquivos, então o Launchpad abre na hora e a troca de página não trava; ícones pequenos da Loja (Forza, Cloudflare, Blood Strike) e a moldura branca do contorno saem; destaque e pesquisa mais suaves; setas novas; a tecla Windows apertada de novo enquanto o Launchpad ainda abre não chega mais ao menu Iniciar.

## 0.23.0-alpha (2026-12-21)
- Launchpad 0.7.0: ícones 18% maiores e todos com a mesma forma (sem moldura quadrada por dentro); destaque fino e transparente junto do ícone que desliza entre os apps; pesquisa mais transparente com o texto no meio; setas só perto da borda; troca de página sem travar; fundo mais escuro; menu do botão direito com símbolos (inclui fixar na barra de tarefas, copiar caminho e reorganizar); esconder some na hora; segurar o botão esquerdo faz os apps tremerem como no iPhone, com botão para tirar da lista; a tecla Windows fecha o Launchpad sem abrir o menu Iniciar; uma barra só ao arrastar.
- Painel 0.5.0: "Segurar o botão esquerdo" ganha "Modo editar".

## 0.22.0-alpha (2026-12-20)
- Launchpad 0.6.0: menu de opções do app (botão direito ou segurar), nome do app só no foco, setas e animação para trocar de página, arrastar o fundo para o lado vira a página, pastas viram opção (desligadas por padrão) e tudo isso tem página própria no painel.
- Painel 0.4.0: página "Launchpad" com todas as opções.

## 0.21.1-alpha (2026-12-20)
- Launchpad 0.5.1: o campo de pesquisa mostra que está ativo (borda e fundo mais claros) e tem cursor piscando.

## 0.21.0-alpha (2026-12-20)
- Launchpad 0.5.0: a tecla Windows não deixa mais o menu Iniciar abrir junto; ícones menores que acompanham o tamanho do monitor, com a placa colorida da barra de tarefas; pesquisa com lupa e borda; destaque suave que acompanha o mouse.

## 0.20.1-alpha (2026-12-20)
- Launchpad 0.4.1: visual mais perto do MyDockFinder (7 colunas, campo de pesquisa menor, fundo mais claro).

## 0.20.0-alpha (2026-12-20)
- Launchpad 0.4.0: a tela entra suavemente, esmaecendo e subindo um pouco.

## 0.19.0-alpha (2026-12-20)
- Launchpad 0.3.1: dá para arrastar os apps para mudar a ordem, juntar dois apps numa pasta e virar a página arrastando até a borda; pasta grande ganha páginas e o painel cabe na tela. A organização fica guardada.

## 0.18.0-alpha (2026-12-20)
- Launchpad 0.2.0: mostra também os apps da Loja, com os nomes em português, e guarda a lista num arquivo para abrir mais rápido.

## 0.21.0-alpha (2026-12-22)
- Central 0.7.1: a animação segue a velocidade do monitor; Win+A e Esc usam o gancho único de teclado e o gancho do mouse tem thread própria. Medido no exemplo, parado: 0,00% de processador antes e depois; memória física com o painel aberto 68 MB antes e 59 MB depois, fechado 62 e 56 MB.
- Barra de tarefas 1.6.3: o gancho de teclado pode ser dividido com a Central.

## 0.20.0-alpha (2026-12-20)
- Junta a Central (Win+A) com a `develop`. Nesta branch ela passou pelas versões 0.13 a 0.19; o resumo de cada passo:
- Central 0.7.0: na página Mais, apps em segundo plano (abrir, esconder, ordem, fechar) e histórico do copiado.
- Central 0.6.0: páginas de Wi-Fi e de Bluetooth na Central: ligar e desligar o adaptador, redes por perto, conectar numa rede salva e dispositivos pareados.
- Central 0.5.0: botões de modo escuro e luz noturna, e na página de som a escolha da saída e da entrada e conectar ou soltar um fone Bluetooth.
- Central 0.4.0: calendário do mês no lugar reservado, com o dia de hoje marcado e os feriados nacionais, calculados no PC. Só aparece com no máximo 2 notificações.
- Central 0.3.0: as notificações do Windows aparecem no painel, num bloco por app e na cor do app. Dá para tirar uma, tirar as de um app ou limpar tudo, e tocar numa abre o app.
- Central 0.2.0: controles de verdade na Central. Volume e brilho em barras, microfone mudo, modo de energia, manter acordado e projetar, cada um com uma seta para a página de detalhes. O botão Mais abre capturar a tela e bloquear o PC.
- Central 0.1.1: ao fechar, devolve à placa de vídeo a memória do painel (cerca de 10 MB).
- Central 0.1.0: painel lateral na direita, aberto por Win+A. Por enquanto vazio, só com a divisão em Controles, Notificações e Calendário.
- Barra de tarefas 1.6.1: nada muda para quem usa; o desenho ganhou um jeito de deslizar de lado e de soltar a memória da placa, usados pela Central.

## 0.17.0-alpha (2026-12-20)
- Junta a `develop` (Launchpad 0.1.0) com a barra de cima nova: a barra de cima 0.9.0 e a ilha 0.6.0 passam a ir na versão instalada. A 0.19.0 da Central saiu de uma `develop` anterior a elas.

## 0.16.0-alpha (2026-12-18)
- Barra de tarefas 1.6.0: tela de energia (suspender, hibernar, reiniciar e desligar) com a tela borrada e um cartão no meio, aberta por Win+S.
- Barra de cima 0.9.0: o menu do botão do Windows ganhou "Tela de energia".
- Painel 0.3.0: atalho da tela de energia nas configurações de teclas.

## 0.15.0-alpha (2026-12-18)
- Barra de cima 0.8.0: ícones novos, mais arredondados (Material Symbols Rounded); Bluetooth conectado ganha a cor de destaque no lugar do pontinho; bateria em 7 níveis.
- Barra de tarefas 1.5.0: o módulo de ícones compartilhado passou a ler também a fonte de ícones do Kraken, além da do Windows.

## 0.14.1-alpha (2026-12-18)
- Barra de cima 0.7.1: a dica ao parar o mouse passou a aparecer de verdade; o som mostra aparelho, volume e bateria do fone, e o número da bateria saiu da barra.

## 0.14.0-alpha (2026-12-18)
- Barra de cima 0.7.0: a bateria do fone Bluetooth aparece ao lado do som.

## 0.13.0-alpha (2026-12-17)
- Barra de cima 0.6.0: parando o mouse na bateria, aparece quanto falta para ela acabar ou para carregar; aviso de chuva.
- Ilha 0.6.0: o clima olha a próxima hora e avisa quando vem chuva.

## 0.12.0-alpha (2026-12-17)
- Barra de cima 0.5.0: menor que na 0.11 e com ícones menores; o Wi-Fi mostra quando está sem internet; o som mostra a saída (fone ou TV); avisos novos que só aparecem enquanto valem (chuva, microfone mudo, atualização esperando reinício, disco quase cheio, localização em uso, VPN, economia de energia, pendrive, proteção desligada, transmissão e modo das telas).
- Ilha 0.5.0: avisa quando um desses itens da barra acende.
- Barra de tarefas 1.4.1: o tamanho da barra de cima em telas grandes diminuiu.

## 0.12.0-alpha, entrada do Launchpad (2026-12-18)
- Launchpad 0.1.0: tela cheia com desfoque e os apps do menu Iniciar. A tecla Windows abre, a pesquisa já vem pronta, o primeiro resultado fica em foco e o Enter abre.

## 0.11.1-alpha (2026-12-17)
- Barra de tarefas 1.4.0: Reiniciar encerra também o que sobra do app antes de abrir de novo.
- Painel 0.2.5: a folha de dentro acompanha o canto da janela.

## 0.11.0-alpha (2026-12-17)
- Barra de cima 0.4.0 e ilha 0.4.0: maiores, e mais ainda em monitores grandes.
- Barra de tarefas 1.3.8: mede o tamanho real de cada tela para as outras peças. Nada muda nela.

## 0.10.0-alpha (2026-12-17)
- Ilha 0.3.0: as notificações dos apps aparecem na ilha, no lugar do balão do Windows.

## 0.9.3-alpha (2026-12-17)
- Barra de cima 0.3.6: o destaque dos botões da janela não aparece mais atrás dos ícones.

## 0.9.2-alpha (2026-12-17)
- Junta os consertos das duas telas, o vigia e a barra de cima em uma versão só.
- Barra de tarefas 1.3.7: os ícones voltam na mesma ordem quando o Kraken reabre, e a barra do Windows não volta mais vazia.

## 0.9.1-alpha (2026-12-17)
- Barra de cima 0.3.5: cor certa durante o Alt+Tab e nome do app sempre conferido.
- Ilha 0.2.3: as ondas aparecem em microfones de sinal baixo, e só o desenho do microfone deixa mudo.

## 0.9.0-alpha (2026-12-17)
- Vigia 0.1.0: reabre o Kraken se ele cair ou travar, e devolve a barra do Windows se isso se repetir.
- Ctrl+Alt+Shift+Esc fecha o Kraken e devolve a barra do Windows.

## 0.8.5-alpha (2026-12-17)
- Barra de tarefas 1.3.6: não invade mais o monitor de baixo e não fica aparecendo quando as telas mudam.

## 0.8.4-alpha (2026-12-17)
- Barra de cima 0.3.4: com uma tela em cima da outra, as janelas maximizadas não ficam mais por baixo da barra.

## 0.8.3-alpha (2026-12-17)
- Consumo parado menor: de 60 para cerca de 11 a 18 trocas de contexto por segundo (medido com duas telas).
- Corrigido: aberto junto com o Windows, o Kraken ficava com prioridade baixa de processador, disco e memória.
- Ilha 0.2.2, barra de cima 0.3.3 e barra de tarefas 1.3.5.

## 0.8.2-alpha (2026-12-17)
- Corrigido: o Kraken travava ao tirar ou recolocar um monitor.
- Ilha 0.2.1, barra de cima 0.3.2 e barra de tarefas 1.3.4.

## 0.8.1-alpha (2026-12-16)
- Ilha 0.2.0: câmera em uso, consertos e consumo menor com música.
- Barra de cima 0.3.1: ícones parados sob o mouse e nome certo do app.
- Barra de tarefas 1.3.3: peças divididas com a ilha.
- Corrigido: o Windows anotava uma falha quando o Kraken fechava, e isso podia impedir a instalação de uma versão nova.
- O instalador espera o Kraken fechar antes de trocar os arquivos.

## 0.8.0-alpha (2026-12-16)
- Tentáculo novo: ilha 0.1.0.
- Barra de cima 0.3.0: divide a hora com a ilha.
- Barra de tarefas 1.3.2: divide os ajustes de animação com a ilha.

## 0.7.0-alpha (2026-12-16)
- Barra de cima 0.2.0: copia a cor da janela ao vivo, ganhou o símbolo do Windows, Bluetooth e tela.

## 0.6.0-alpha (2026-12-16)
- Tentáculo novo: barra de cima 0.1.0, ainda um esboço.
- Barra de tarefas 1.3.1: divide o vidro, a placa de vídeo e o menu com a barra de cima.

## 0.5.6-alpha (2026-12-16)
- Barra de tarefas 1.3.0: Reiniciar no menu do app.

## 0.5.5-alpha (2026-12-16)
- Painel 0.2.4: borda da janela com cantos de 25 px.

## 0.5.4-alpha (2026-12-16)
- Barra de tarefas 1.2.3: ícones quadrados com cantos arredondados.

## 0.5.3-alpha (2026-12-16)
- Painel 0.2.3 e barra de tarefas 1.2.2: ícones com traço de espessura média.

## 0.5.2-alpha (2026-12-16)
- Painel 0.2.2: a folha de dentro deixa passar mais do desfoque.

## 0.5.1-alpha (2026-12-16)
- Painel 0.2.1 e barra de tarefas 1.2.1, com acabamento dos ícones, botões e brilhos.

## 0.5.0-alpha (2026-12-15)
- Painel 0.2.0, com vidro duplo e ícones em duas cores.
- Barra de tarefas 1.2.0.

## 0.4.0-alpha (2026-12-15)
- Painel de configurações, num programa separado que só gasta memória aberto.
- Todas as escolhas em um arquivo só (`config.json`).
- Barra de tarefas 1.1.0.

## 0.3.0-alpha (2026-12-15)
- Barra de tarefas 1.0.0.

## 0.2.0-alpha (2026-12-15)
- Barra de tarefas da 0.1.0 para a 0.6.0.
- Cada tentáculo passa a ter versão própria, escrita no registro ao abrir.
- Comando `kraken --versao`.

## 0.1.0-alpha (2026-12-14)
- Base do projeto: cabeça, tentáculos, instalador e a primeira barra de tarefas.
