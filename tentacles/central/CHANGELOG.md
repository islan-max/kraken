# Mudanças da Central

A Central tem versão própria, separada da do Kraken. O número do meio sobe quando algo muda para quem usa, e o último quando é só correção.

## 0.16.0 (2027-01-02)

### Novo
- Editar o painel: o botão Editar, no bloco PC, abre a própria tela principal em edição. Botões e blocos mudam de lugar arrastando, e um botão pode ir para outro bloco. O resto abre espaço na hora.
- Tamanho: um toque num botão troca entre redondo e largo, com o estado escrito ao lado do nome. Conexão, Barras, Tela e PC podem ter meia largura ou a linha inteira.
- Esconder: no menos de cada um, ou arrastando para Escondidos, embaixo. Dali tudo volta com um toque ou arrastando. Padrão desfaz tudo, e pergunta antes.
- O que foi escondido não some da barra de cima: o clique nela abre a página dele.

O botão Editar não dá para esconder, e as notificações ficam sempre no fim, com o espaço que sobrar. Quem não editar nada vê o painel igual ao de antes, só com o botão novo no lugar que estava vazio.

## 0.15.1 (2027-01-01)

### Corrigido
- Sempre e Desfazer ficam no mesmo lugar, e um clique duplo num fazia também o outro. Agora só o primeiro clique vale.
- Silenciar por 1 hora tarde da noite diz "até 00:30", e não mais "até amanhã às 00:30".

## 0.15.0 (2027-01-01)

### Novo
- Silenciar um app: com o mouse nas notificações dele aparece uma setinha, que abre 1 hora, Hoje (até meia-noite) e Sempre. Quem está silenciado mostra um sino riscado o tempo todo, e Desfazer traz o app de volta.
- Não perturbe, no bloco Conexão: um toque liga até a pessoa desligar. A página dele tem 1 hora e até as 8h da manhã, e a lista dos apps silenciados, também dos que não têm notificação na hora.
- O que chega em silêncio não aparece na ilha nem toca, mas fica guardado nas notificações da Central. A escolha continua valendo depois de reiniciar o PC.
- Se o não perturbe foi ligado no próprio Windows, o botão aparece aceso e também desliga ele.

Os dois precisam da ilha ligada: é ela que mostra as notificações. Com ela desligada, os botões não aparecem.

### Corrigido
- A lista dos apps ao fundo podia derrubar o Kraken ao ler os ícones, se outra parte terminasse de usar o mesmo recurso do Windows naquele instante. Visto nos testes, não no uso.

## 0.14.0 (2026-12-29)

### Novo
- Aberta por um clique na barra de cima, ela mostra a tela principal e pisca três vezes por cima do que foi clicado: Wi-Fi, Bluetooth, volume, brilho ou Energia. O que o PC não tem faz piscar o bloco inteiro.
- Com ela aberta, clicar em outro ícone da barra só muda o que pisca, e clicar no mesmo fecha. Se a barra clicada é a do outro monitor, o painel vai para lá.

## 0.13.0 (2026-12-29)

### Novo
- TV sem fio tem página própria: procura as TVs por perto enquanto está aberta, conecta com um toque, pede o número quando a TV mostra um, e depois deixa escolher como usar a TV (duplicar, estender) e desconectar.
- Gravar tela é da própria Central: a tela inteira ou um pedaço, com o som do PC e, se a pessoa ligar, o microfone. Enquanto grava, o botão vira Parar com o tempo, e o painel não aparece no vídeo. Os vídeos ficam em Vídeos, na pasta Gravações de Tela.
- Wi-Fi de empresa e de escola: o usuário e a senha são escritos no painel. O certificado da rede continua sendo conferido antes de a senha sair do PC; se ele não é conhecido, a Central diz isso em vez de seguir.

### Mudado
- Nada na Central abre mais uma tela do Windows. Uma rede com proteção antiga demais aparece na lista como sem suporte.

## 0.11.0 (2026-12-27)

### Novo
- Apps ao fundo de verdade: um clique é o clique no ícone que o app tem perto do relógio, e o clique duplo também. O painel fecha quando o app vem para a frente; se o app não faz nada com um clique, ele fica aberto para o segundo. No botão direito entrou Menu do app, que abre o menu do próprio app. Um app sem ícone conhecido continua abrindo como antes.
- Bluetooth novo: a página procura os aparelhos por perto enquanto está aberta e pareia com um toque. Quando o aparelho mostra um número, a Central pergunta se é o mesmo; quando é para digitar nele, ela mostra o número. A busca dura uns 30 segundos e para ao sair da página.

### Corrigido
- O botão da luz noturna mudava a escolha sem dizer quando, e o Windows ignorava. Agora a hora da mudança vai junto.
- Mouses, teclados e canetas do Bluetooth mais novo (LE) não apareciam entre os pareados.

## 0.10.1 (2026-12-26)

### Mudado
- Copiar texto da tela usa um recorte da própria Central: a tela escurece, a pessoa arrasta em volta do texto e ele é copiado ao soltar. Esc ou o botão direito desistem. O recorte do Windows pedia um toque a mais quando o lápis dele estava ligado, e deixava uma foto entre os copiados.

### Corrigido
- Gravar tela abria só a janela comum da Ferramenta de Captura. Agora abre direto no modo de vídeo, como o Win + Shift + R do Windows.
- Se outro app estiver segurando a área de transferência, a Central avisa que leu o texto e deixa ele na lista para copiar.

## 0.10.0 (2026-12-26)

### Novo
- Wi-Fi novo: a senha é escrita na própria Central. Dá para mostrar, colar e conectar com Enter. Se não conectar, ela diz se o Windows recusou a senha e não deixa a rede guardada pela metade. Redes de empresa (usuário e certificado) continuam abrindo na tela do Windows.
- Pendrive: com um ligado aparece um bloco com o nome e o espaço livre. Um clique abre a pasta e Ejetar solta ele. "Pode tirar do PC" só aparece depois que o Windows confirma.
- Apps que abrem com o Windows: lista com liga e desliga, em Apps ao fundo. Desligar não apaga nada.
- Copiados guardam imagens, e o alfinete fixa um item no topo. Os fixados ficam num arquivo que só a conta da pessoa no Windows abre; o resto continua só na memória. As imagens usam no máximo 6 MB.
- Copiar texto da tela, em Copiados: a pessoa marca um pedaço da tela e o texto dele vai para a área de transferência. Quem lê é o leitor do próprio Windows, sem internet.
- Saída de som de cada app, na página Som, quando há mais de uma. A escolha fica guardada no Windows.

### Mudado
- O volume de cada app olha todas as saídas de som, e não só a padrão.
- O que um programa marca para não entrar no histórico do Windows (gerenciadores de senha) também não entra em Copiados.

### Corrigido
- Tocar num texto copiado muito longo colava só o começo. Agora volta inteiro, até 50 mil letras; acima disso ele não é guardado.
- Fechar a Central solta as imagens da lista e a senha que ficou pela metade.

## 0.9.2 (2026-12-26)

### Corrigido
- O destaque fica sempre embaixo do mouse. Ao trocar de página ou fechar um app, ele parava num item qualquer até o mouse se mexer.

## 0.9.1 (2026-12-26)

### Corrigido
- Arrastar uma barra enquanto o painel muda (um aviso novo, um app que começa a tocar) continua mexendo só nela.

## 0.9.0 (2026-12-26)

### Novo
- O painel virou blocos por assunto: Conexão, Som, Tela, PC, Apps ao fundo e Notificações. O volume e o brilho são duas barras em pé, ao lado da Conexão.
- Volume de cada app, com mudo no ícone. Os três primeiros ficam no painel e o resto na página Som. O Windows avisa quando um app começa a tocar ou muda de volume.
- Página do microfone: mudo, volume, e quem está usando o microfone e a câmera agora.
- TV sem fio: abre a lista de telas sem fio do Windows.
- Gravar tela: abre o gravador do Windows, que pede o pedaço da tela.
- Taxa da tela: troca os Hz do monitor onde o painel está.
- Apagar tela: desliga só a imagem, e o PC segue ligado.
- Desligar ou suspender daqui a 30 minutos, 1 hora ou 2 horas. Um minuto antes o painel abre, com som, e deixa cancelar ou adiar 30 minutos. Se o PC dormiu e a hora passou, não desliga.
- Apps ao fundo com bloco próprio: um clique abre, o botão direito mostra o menu (abrir, mudo, local do arquivo, reiniciar, esconder e fechar). A página mostra a memória de cada um e tem Fechar todos. Reiniciar e fechar pedem dois toques.

### Corrigido
- Projetar mostra só os modos que o Windows aceita com as telas ligadas agora, e diz quando ele recusa. Antes o toque não fazia nada e não dizia por quê.
- Abrir um app pela Central não abre mais ele como administrador.
- O brilho do painel é o da tela onde ele está. A tela do notebook com a tampa fechada não aparece mais.

### Tirado
- Calendário (a ilha já tem um), a página Mais, capturar a tela e bloquear o PC.

## 0.8.1 (2026-12-23)

### Mudado
- O vidro das configurações aparece em volta e entre as seções. A parte escura, com o desfoque mais forte, fica só dentro de cada uma: Controles, Notificações e Calendário.
- Os controles ganharam uma seção própria, como as outras duas.

## 0.8.0 (2026-12-23)

### Mudado
- O painel usa o mesmo vidro vivo das configurações: um véu mais fino na janela e uma folha por dentro, com o desfoque mais forte. Antes ele era quase todo opaco.

## 0.7.1 (2026-12-22)

### Mudado
- A animação de deslizar segue a velocidade do monitor (144 Hz no do dono), em vez de um relógio fixo de 8 ms. A duração é a mesma, só fica mais lisa. Parada ou fechada, nada muda: o relógio só existe enquanto o painel desliza.
- Win+A e Esc usam o gancho único de teclado da barra de tarefas, que roda numa thread própria. A Central não instala mais um segundo gancho, então digitar nunca espera o desenho dela.
- O gancho do mouse (clique fora e roda) passou para uma thread própria e só existe com o painel aberto.

## 0.7.0 (2026-12-18)

### Novo
- Mais, "Apps ao fundo": lista os programas que têm ícone perto do relógio e estão abertos. Um toque abre o menu do app: abrir, esconder da lista, subir, descer e fechar. A ordem e os escondidos ficam num arquivo pequeno (`central-apps.txt`).
- Fechar encerra o processo, então pede dois toques e avisa que o que não foi salvo se perde. Nunca aparece para o Windows, o Explorer, o Kraken e o Claude.
- Mais, "Copiados": os últimos 10 textos copiados. Um toque devolve o texto para a área de transferência. Fica só na memória (nada vai para arquivo) e some ao fechar o Kraken; o que um gerenciador de senhas marca como secreto não entra.
- O Windows avisa por mensagem quando algo é copiado, sem ficar conferindo.

## 0.6.0 (2026-12-18)

### Novo
- Página de Wi-Fi: liga e desliga o adaptador, mostra as redes por perto (as 8 mais fortes) com a conectada marcada, conecta numa rede já salva e tem o botão Desconectar. Rede nova abre a tela do Windows, que pede a senha.
- Página de Bluetooth: liga e desliga o adaptador e lista os dispositivos pareados. Fone e caixa de som conectam ou soltam com um toque.
- O botão do Wi-Fi e o do Bluetooth ligam e desligam direto; a seta abre a página.
- A pergunta ao Windows roda numa thread só quando há um toque ou a página abre. O resultado volta por mensagem; a lista de redes é lida de novo depois de uns 4 segundos, quando a busca termina.

## 0.5.0 (2026-12-18)

### Novo
- Botões de modo escuro (troca o tema de apps e do sistema e avisa as janelas abertas) e de luz noturna.
- A seta do volume abre a página de som: escolher por onde sai e por onde entra o som, e conectar ou soltar fones e caixas Bluetooth.

### Como funciona
- A troca da saída de som não tem função aberta no Windows: usa `IPolicyConfig`, a mesma interface das configurações de som do Windows. Vale para som, jogos e chamadas.
- A luz noturna também não tem função: o estado é um bloco pequeno no registro que as configurações do Windows alteram (43 bytes ligado, 41 desligado). Só mexe se o bloco tem um desses dois formatos; senão o botão nem aparece. Não confirmei com os olhos que a tela esquenta ou esfria: o capturador de tela não registra esse filtro.
- Conectar um fone liga os serviços de áudio dele (`BluetoothSetServiceState`); soltar desliga e religa em seguida, para ele poder conectar sozinho depois.

## 0.4.0 (2026-12-18)

### Novo
- Calendário do mês embaixo, com o dia de hoje marcado e um ponto nos feriados nacionais. Setas passam o mês. Não tem lista de eventos: o lugar fica pronto para o widget do calendário.
- Os feriados são calculados no PC (fixos mais a Sexta-feira Santa, pela data da Páscoa; 20 de novembro vale a partir de 2024). Carnaval e Corpus Christi são ponto facultativo e não são marcados. Nada vem da internet.
- Continua aparecendo só com no máximo 2 notificações.

## 0.3.0 (2026-12-18)

### Novo
- Notificações no meio do painel: um bloco por app, na cor do app, com o ícone, o nome, quantas são e um X que tira o grupo. Dentro, cada uma com quem enviou, o começo do texto e a hora, e um X que tira só ela.
- Limpar tudo, no alto da seção. A roda do mouse rola a lista quando ela passa do tamanho.
- Tocar numa notificação abre o app dela e tira a notificação. O Windows não deixa outro programa apertar os botões da notificação, então não há resposta rápida.
- Enquanto uma tela é compartilhada ou gravada, o texto some: aparece só o nome do app e "Nova notificação".
- O calendário (ainda só o lugar reservado) aparece embaixo quando há no máximo 2 notificações no total e some com mais.

### Como funciona
- A cor do app é a média do ícone dele, com mais peso para os pontos vivos e claros; fundo branco ou contorno preto não decidem. A cor não é reforçada, e entra a 15% sobre o cinza do painel.
- Lê a lista do Windows quando o painel abre e atualiza pelo aviso interno do Windows (o mesmo que a ilha usa) enquanto ele está aberto. Fechado, não há thread nem leitura. Nada é guardado: a lista do Windows é o histórico.
- Tirar uma notificação pede ao Windows (`RemoveNotification`); limpar tudo tira uma por uma, porque o `ClearNotifications` não funciona para apps de desktop.
- Abrir o app usa o nome que o Windows conhece (AUMID), o mesmo que a ilha lê.

### Medido (exemplo sozinho, release)
- Depois de abrir e fechar, a memória fica em cerca de 60 MB físicos e 21 MB privados (antes de ler as notificações eram 33 e 14). Os componentes de notificação do Windows ficam carregados e a mais seis threads ficam vivas. Estável em 10 ciclos, sem crescer.

## 0.2.0 (2026-12-18)

### Novo
- Controles que funcionam: volume e brilho em barras que se arrastam; microfone mudo (vale para o Windows inteiro); modo de energia (Economia, Equilibrado, Desempenho); manter acordado (até desligar, 30 minutos, 1 hora ou 3 horas); projetar (só a tela do PC, duplicar, estender, só a segunda tela).
- Cada botão tem uma seta que abre uma página de detalhes dentro do painel, com botão de voltar. O brilho só ganha seta quando há mais de uma tela.
- Botão Mais, que abre uma página com capturar a tela e bloquear o PC. As notificações e o calendário somem nela e voltam ao sair.
- O brilho do notebook e o dos monitores externos são lidos e mudados de formas diferentes (driver de vídeo e DDC/CI); só aparecem as telas que respondem.

### Como funciona
- O que o painel mostra vem do Windows quando ele abre e é atualizado por aviso do próprio Windows (volume, microfone e modo de energia). Nada é conferido por relógio. Fechada, a Central continua sem janela, sem timer e sem leitura.
- O DDC/CI é lento, então roda numa thread que só existe com o painel aberto.
- Manter acordado continua valendo com o painel fechado; o fim do tempo é um único alarme, não um relógio que confere.

## 0.1.1 (2026-12-18)

### Corrigido
- Ao fechar, a memória de vídeo do painel volta para a placa: de 10,6 MB para 1,1 MB (a imagem do painel só era solta quando a placa precisava). Antes ficava presa até o Kraken fechar.
- Abrir e fechar 40 vezes não faz a memória crescer: ela sobe na primeira abertura e fica estável (sem vazamento).

### Medido (exemplo sozinho, release, sem administrador)
- Primeira abertura: +20 MB físicos e +11,6 MB privados, que são a placa de vídeo, o vidro e as bibliotecas de desenho carregadas. Com a placa e o vidro já criados antes, como dentro do Kraken, sobram +8 MB físicos e +6,5 MB privados.
- Esse resto não volta ao fechar: são as bibliotecas do driver da placa e as threads do compositor, que o Windows mantém. Dentro do Kraken as outras peças já as carregam.

## 0.1.0 (2026-12-18)

### Novo
- Painel lateral na direita, de cima abaixo, aberto e fechado por Win+A. Também fecha com Esc e com um clique fora dele.
- Abre na tela onde está o mouse e sobe pela direita. Fechado, não desenha nada e não gasta CPU.
- Com jogo em tela cheia ou apresentação na frente, o Win+A não abre a Central.
- Vidro ao vivo só no painel, cantos arredondados de 25 px e a cor de destaque do Windows.
- Por enquanto vazio: só os rótulos provisórios Controles, Notificações e Calendário, para ver a divisão.

### Consumo medido (versão de release, sem administrador, Windows 11)
- Fechada: sem janela, sem timer e sem desenho; 0 ms de CPU em 10 s. Só fica o aviso de teclado.
- Aberta e parada: 0 ms de CPU em 10 s. O deslize é a placa de vídeo movendo uma imagem pronta (0,3 s).
- Memória do programa de teste sozinho: 9,5 MB antes da primeira abertura e cerca de 29 MB (14 MB privados) depois. Isso inclui a placa de vídeo e o vidro, que ficam guardados depois de fechar. Dentro do Kraken a placa e o vidro já existem por causa das outras peças, então o custo real da Central ainda será medido lá.
