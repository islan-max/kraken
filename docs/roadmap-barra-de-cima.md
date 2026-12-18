# Roadmap: barra de cima e ilha dinâmica

Plano de 16/12/2026.

## Como vai ficar

| Lugar | O que tem | Ao clicar |
| --- | --- | --- |
| Esquerda | Símbolo do Windows e nome do app em foco | Símbolo: tela de desligar (por enquanto, um menu). Nome: nada |
| Meio | Ilha dinâmica | Mouse mostra, clique fixa aberta |
| Direita | Bluetooth, Wi-Fi com a força do sinal, som, brilho e tela, bateria sem porcentagem | Painel nosso de cada um |

- A hora e o ícone do clima ficam na ilha parada. Quando a ilha mostra outra coisa, a hora desliza para a direita.
- Clicar na data e hora abre o painel de notificações, que também abre por atalho.
- Barra um pouco mais alta que a do MyDockFinder e ícones do próprio Windows (Segoe Fluent Icons).
- Não entram: pesquisa, idioma do teclado, menus do app (Arquivo, Editar), tocador na barra, central do MyDockFinder.

## A ilha

Em ordem de prioridade: aviso passageiro, chamada ou gravação, música, hora e clima. Duas coisas ao mesmo tempo: a mais importante fica na ilha e a outra vira uma bolinha ao lado.

| O que mostra | De onde vem, sem o explorer |
| --- | --- |
| Música e vídeo: capa, controles, aleatório | Controles de mídia do Windows. Cada app decide quais botões aceita |
| Ondinhas no ritmo, na cor da capa | Nível de som do app que toca |
| Volume, brilho, silencioso | Áudio do Windows; brilho da tela do notebook e DDC/CI nos monitores |
| Fone e controle conectados, com bateria | Bluetooth do Windows. Nem todo aparelho informa a bateria |
| Print tirado, texto copiado | Área de transferência |
| Gravando a tela (bolinha vermelha) | Registro de privacidade do Windows. Nem todo gravador aparece nele: testar um por um |
| Alguém falando | Microfone para a própria voz, som do app da chamada para os outros |
| Notificações | Leitor oficial de notificações, com os avisos do Windows desligados e o estado original guardado |
| Calendário, clima, hardware | Páginas trocadas com a roda do mouse. O clima vem da internet (Open-Meteo) |

Em tela cheia só aparece o urgente: bateria fraca, chamadas e alarmes.

## Etapas

1. **Cor da janela na barra. Feita:** em 80 fotos com a cor mudando sem parar, nenhuma diferença entre barra e janela. Primeiro uma prova: mostrar na barra a faixa de cima da janela, ao vivo, pelo compositor do Windows. Se der certo, a cor e o degradê mudam junto com a janela, sem o atraso do MyDockFinder. A cor do texto é calculada à parte.
2. **Barra completa.** Altura, símbolo do Windows, ordem dos ícones, Bluetooth, Wi-Fi, brilho, modo escuro, luz noturna e bateria.
3. **Base da ilha. Feita.** Hora e clima, abrir e fixar, animações, prioridade e bolinha ao lado. Volume e brilho são os primeiros avisos.
4. **Música. Feita.** Player completo, cor da capa e ondinhas.
5. **Avisos. Feitos, menos não perturbe e controle de videogame.** Fone, controle, não perturbe, silencioso, print, gravação e voz.
6. **Notificações na ilha. Feita.** Falta o histórico, que fica na Central.
7. **Páginas. Feita.** Calendário, clima e hardware.
8. **Painéis nossos no lugar dos do Windows.** Wi-Fi (procurar, conectar com senha, esquecer), Bluetooth, som (saída e volume por app), brilho e tela.

Depois de cada etapa: medir consumo, testar em dois monitores e mostrar o resultado antes de seguir.

## Outros tentáculos

- **Central e notificações:** histórico, calendário, controles rápidos e apps em segundo plano.
- **Tela de desligar:** tela borrada com quadro no meio (desligar, suspender, hibernar, reiniciar), no estilo do YASB. Entra com o menu Iniciar.

## Pontos de atenção

- O Windows só entrega a lista de redes Wi-Fi com a localização permitida.
- A luz noturna não tem função oficial para outros programas: pode quebrar numa atualização do Windows.
- As notificações precisam ser testadas com o explorer fechado antes de ele sair.
- Cor por pessoa na chamada: o som dos outros chega misturado. No Discord existe um aviso de quem está falando, que depende de permissão deles. A testar. Teams e Meet ficam com uma cor para "os outros".

## Decidido em 16/12/2026

- Ilha solta, dentro da barra. O aviso do fone dura alguns segundos e a música volta ao lugar.
- A ilha aparece no monitor onde está o mouse.
- O símbolo do Windows abre a tela de desligar. A tecla Windows vai abrir o Launchpad, que substitui o menu Iniciar.
- Sem janela encostada, a barra mostra o papel de parede direto, sem vidro.
- Clima pela localização do PC.
- Chamadas para testar: WhatsApp, Meet e Teams. O Meet roda no navegador: o Windows informa que o Chrome usa o microfone, não qual site.

## Ideias vindas da ilha do Windhawk

Estudada em 16/12/2026 (Dynamic Island for Windows 1.4.0, licença MIT; se algum trecho for usado, o aviso da licença vai junto).

Já pedidas e com fonte conhecida: texto ou imagem copiados, com miniatura; volume e brilho; fone conectado com bateria; não perturbe; bolinha de microfone e câmera em uso; ondinhas pelo som do sistema; hardware.

Aprovadas em 16/12/2026:
- Letra da música no tempo certo. Envia título e artista para o LRCLIB.
- Gaveta de arquivos: arrastar para a ilha, guardar e soltar em outro lugar.
- Aviso de Caps Lock.

Ideias novas, também aprovadas:
- Mudo na chamada: um clique corta o microfone no Windows inteiro.
- Ações no que copiou: abrir o link, salvar a imagem, ver os últimos itens.
- Download em andamento. Falta testar se o Chrome informa o progresso.
- Quem está pesando: com o PC no limite por um tempo, mostra qual app é o culpado.

Recusada: timer de foco.

## Itens novos da barra (escolhidos em 17/12/2026, issue 54)

A barra **só mostra**. Ligar, desligar e configurar fica na Central. A ilha faz o papel de **feedback**: tudo o que der para avisar nela sem pesar, avisa.

### Regras de organização
- Esquerda é do app, direita é do PC, ilha no meio.
- O que muda o tempo todo (Wi-Fi, Bluetooth, som, bateria) fica sempre à vista, só como símbolo. Os estados mudam o próprio símbolo: nada de texto.
- O que só importa às vezes aparece **quando acontece** e some sozinho.
- No máximo 3 avisos desse tipo por vez. Passou disso, os menos urgentes viram um "+2", e o mouse em cima mostra quais são.
- Cor só em atenção (laranja) e problema (vermelho). O resto segue a cor do texto.
- Todo aviso que acende na barra também dá um aviso simples e curto na ilha.
- Tamanho: barra e ícones um pouco menores que na 0.11.0, 47 px no monitor de 27 e 45 no notebook. A ilha acompanha a barra (no monitor de 27 ficou uns 10% menor).

### O que entra
| Item | Como aparece | De onde vem | Etapa |
| --- | --- | --- | --- |
| Wi-Fi sem internet ou desligado | O próprio símbolo muda | Perfil de rede do Windows | 1 |
| Bluetooth desligado, ligado, conectado | O próprio símbolo (já existe) | Rádio e dispositivos | 1 |
| Por onde o som sai | O símbolo do volume vira fone, fone de ouvido, TV, caixa ou alto-falante, sem texto | Tipo da saída de áudio do Windows | 1 |
| Microfone mudo | Vermelho, só enquanto estiver mudo | Áudio do Windows (já existe) | 2 |
| Não perturbe | Só ligado | Modo da ilha (a sessão da ilha faz) | 2 |
| Localização em uso | Só em uso | Registro de privacidade do Windows | 2 |
| VPN | Só conectada | Conexões de rede | 2 |
| Modo de energia | Folha na economia, só quando ligado | Plano de energia | 2 |
| Algo impede o PC de dormir | Só enquanto acontece; o mouse mostra qual app | Pedidos de energia | 2 |
| Reinício pendente | Laranja, só quando houver | Registro do Windows Update | 2 |
| Disco quase cheio | Abaixo de 10% livre | Espaço livre dos discos | 2 |
| Pendrive ou disco externo | Só conectado | Dispositivos de armazenamento | 2 |
| Vai chover | Gota, só quando a previsão marca chuva próxima | Clima da ilha | 2 |
| Proteção desligada | Vermelho, só quando antivírus ou firewall estiver desligado | Central de Segurança do Windows | 2 |
| Transmissão de tela | Só em uso: sem fio (Win+K) ou por cabo, com o tipo (só a primeira tela, só a segunda, duplicar ou estender) | Configuração de telas do Windows | 3 |
| Notificação esperando | Uma bolinha perto da data e hora, sem ícone de app | Leitor de notificações da ilha | 4 |
| Bateria que ainda dura | Aparece quando o mouse passa na bateria | Bateria do Windows | 4 |
| Próximo compromisso | Só perto da hora, com cor; o tempo é escolhido por ele. Clicar: lembrar em tantos minutos ou não lembrar mais | Precisa de fonte de agenda (pergunta abaixo) | 5 |
| Bateria do fone | Feito: só o número ao lado do símbolo do som (laranja com 20% ou menos, vermelho com 10% ou menos), sem ícone de bateria. Testado com o MAX HEADSET | Bluetooth (nem todo fone informa) | 6 |

Recusados: velocidade da internet, processador e memória, internet gasta no mês, ícone de cada app com notificação.

### Etapas
1. **Estados por símbolo.** Wi-Fi, Bluetooth e saída de som.
2. **Avisos que só aparecem quando importam.** Uma fila só, com o limite de 3 e o "+N". Cada aviso tem a sua leitura, com consumo medido: o Windows avisa e nada fica perguntando de tempos em tempos. Cada um também avisa na ilha.
3. **Transmissão de tela.** Leitura por `QueryDisplayConfig`; o tipo de saída diz se é sem fio. Avisa na ilha ao trocar de modo.
4. **Bolinha de notificação e bateria no mouse.**
5. **Próximo compromisso**, depois de ele escolher a fonte da agenda.
6. **Bateria do fone**, depois de testar com o fone dele.

Depois de cada etapa: medir consumo, testar em dois monitores e mostrar o resultado.

### Situação (17/12/2026)
- **Etapa 1, feita:** Wi-Fi sem internet e símbolo do som por saída (fone de ouvido e TV; falta caixa e fone in-ear).
- **Etapa 2, feita na maior parte:** microfone mudo, atualização esperando reinício, disco, localização, VPN, economia de energia, pendrive e proteção desligada, com aviso na ilha. Chuva também está feita (previsão da próxima hora, pelo clima da ilha). Falta: algo impede o PC de dormir (precisa ler os pedidos de energia) e não perturbe (modo da ilha).
- **Etapa 3, feita:** transmissão sem fio, telas duplicadas, só a tela do PC e só a segunda tela. Só foi testado o modo estendido, que é o do dono; os outros modos ainda não foram trocados de verdade.
- **Etapa 4:** a bolinha de notificação depende de um histórico de notificações, que é da Central. A bateria que ainda dura, ao parar o mouse na bateria, está feita com a dica do Windows (o visual fica para depois). Só foi visto "carregada"; o tempo para carregar e o que resta só aparecem com o cabo solto ou carregando.
- **Etapas 5 e 6:** esperam a agenda e o teste com o fone.

### Perguntas em aberto
- Agenda: de onde vêm os compromissos? Google Agenda (precisa ligar a conta), a agenda do Windows ou só o Calendário da Samsung recriado, que ainda não existe.
- Transmissão de tela: com os dois monitores estendidos (o jeito normal dele), o ícone fica escondido? Sugestão: aparece só em duplicar, só uma tela, ou sem fio, e uma vez na ilha ao trocar.
- Fone de ouvido do tipo in-ear: o Windows não diferencia fone de fone in-ear. Sugestão: pelo nome do aparelho ("buds", "pods").
- Bolinha de notificação: sugestão é à esquerda da data e hora.
