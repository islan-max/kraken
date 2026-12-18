# Mudanças da ilha

A ilha tem versão própria, separada da do Kraken. O número do meio sobe quando algo muda para quem usa, e o último quando é só correção.

## 0.10.0 (2026-12-18)

### Novo
- Ao ligar o carregador, a ilha abre maior: a bateria com o anel da carga, ondas verdes que saem dela e a porcentagem grande.

### Mudado
- Quando a ilha troca de um estado para outro, o conteúdo que sai encolhe um pouco e o que entra cresce até o tamanho certo, junto com o movimento da pílula.

## 0.9.0 (2026-12-18)

### Novo
- Durante uma ligação a pílula mostra o tempo e duas ondas com a voz. Se o programa que usa o microfone é o WhatsApp, fica verde; se é o Instagram, com o degradê dele. Os outros continuam pretos.
- Cronômetro e temporizador roxos: a pílula mostra o tempo; um clique abre o cartão com o tempo exato, volta (só no cronômetro), pausar e parar.

### Ainda não
- Nada no Kraken inicia o cronômetro ainda (o Windows não conta os do app Relógio): as funções `start_stopwatch` e `start_countdown` ficam prontas para um atalho ou comando.
- As cores são provisórias, até serem escolhidas. O símbolo do app ainda é o do microfone, sem o logo do WhatsApp ou do Instagram.

## 0.8.0 (2026-12-18)

### Novo
- Página da música no estilo da Now Bar: capa desfocada no fundo, nome rolando, artista, app e aparelho onde toca, barra de tempo em onda animada com o tempo atual e o total, e botões de embaralhar, voltar, pausar, avançar e repetir.
- O botão do alto-falante abre a escolha da saída de som do Windows.

### Mudado
- As ondas e o nome rolando passaram a ser desenhados pela própria ilha (as barrinhas movidas pelo Windows saíram).

### Custo
- Com música tocando, a ilha usa cerca de 35 a 40 ms de processador por segundo (antes 3 a 10), porque o nome rolando e as ondas são desenhados 20 vezes por segundo. Parada, continua quase zero.

### Ainda não
- Salvar na biblioteca: o coração aparece apagado, porque o Windows não deixa pedir isso aos players.

## 0.7.0 (2026-12-18)

### Mudado
- A pílula da música agora segue a Now Bar da Samsung: capa arredondada, nome da música rolando quando não cabe, duas ondas (grave e agudo) no ritmo do som e fundo na cor da capa.

## 0.6.0 (2026-12-17)

### Novo
- O clima agora também olha a próxima hora: com chuva a caminho, avisa na ilha e acende o aviso na barra.

## 0.5.0 (2026-12-17)

### Novo
- Aviso rápido quando um item da barra de cima acende, como "Disco, quase cheio". O mesmo aviso só volta depois de 10 minutos. Quando o microfone muda, o aviso é o de sempre da ilha.

### Mudado
- No monitor de 27 polegadas ficou cerca de 10% menor que na 0.4.0, para acompanhar a barra.

## 0.4.0 (2026-12-17)

### Mudado
- Ficou maior: 12% em telas de até 17 polegadas e até 30% nas de 27 ou mais. Antes só seguia a escala do Windows, que é a mesma no notebook e no monitor.

## 0.3.0 (2026-12-17)

### Novo
- As notificações dos apps aparecem na ilha por 5 segundos: ícone, quem enviou, o app e o começo do texto. Um clique abre o app.
- As do mesmo app viram uma só, com a contagem. As de apps diferentes esperam a vez.
- Enquanto a tela é compartilhada ou gravada, o texto e quem enviou não aparecem.
- O balão do Windows fica escondido pelo Não perturbe e volta quando o Kraken fecha. Ligações, lembretes e os apps marcados como prioridade no Windows continuam com o balão.
- O som é o que o app pediu, e não toca em tela cheia.

## 0.2.3 (2026-12-17)

### Mudado
- Só o desenho do microfone liga e desliga o som dele. O resto da ilha abre a página.
- Um microfone desligado pela ilha volta a ficar ligado quando a chamada termina.

### Corrigido
- As ondas da voz se ajustam a cada microfone e aparecem mesmo com sinal baixo.
- A ilha confere de 3 em 3 segundos se a chamada acabou, caso o aviso do Windows se perca.

## 0.2.2 (2026-12-17)

### Mudado
- A ilha só procura o mouse quando ele se mexe. Parada, quase não usa o processador.

## 0.2.1 (2026-12-17)

### Corrigido
- A ilha volta para o lugar, por cima da barra, quando as telas mudam.

## 0.2.0 (2026-12-16)

### Novo
- Bolinha verde enquanto algum app usa a câmera.

### Mudado
- As ondinhas da música são movidas pelo próprio Windows, sem desenhar a ilha de novo. O desenho caiu de cerca de 35 para 3 ms de processador por segundo com a ilha fechada, e de 60 para 10 com a página aberta.

### Corrigido
- Os botões Abrir (link copiado e imagem salva) e o de abrir um player escondido.
- A linha da música vai direto para o ponto clicado, sem esperar o player avisar.
- A página de som das Configurações do Windows não conta mais como microfone em uso.

## 0.1.0 (2026-12-16)

### Novo
- Ilha solta no meio da barra de cima, no monitor onde está o mouse. Some em tela cheia, menos com bateria fraca.
- Parada, mostra a hora e o clima do lugar onde o PC está. A posição vai arredondada (cerca de 10 km) para o Open-Meteo.
- Parar o mouse nela abre as páginas, a roda troca entre elas e um clique deixa aberta: música, calendário, clima e hardware.
- Música de qualquer app: capa, ondinhas pelo som, linha do tempo, aleatório, voltar, pausar, avançar e abrir o app. A cor vem da capa.
- Avisos de volume, brilho, Caps Lock, Bluetooth (com a bateria, quando o aparelho informa), carregador e bateria fraca.
- Aviso de copiado, com miniatura da imagem. Link ganha o botão Abrir, e imagem o botão Salvar. O que vem de gerenciador de senhas não é mostrado.
- Microfone em uso: uma cor para a sua voz e outra para o resto do som. Um clique corta o microfone em todos os apps. A ilha não abre o microfone: só lê o nível que o Windows já mede.
- Bolinha vermelha enquanto algum app captura a tela.
- O indicador de volume do Windows não aparece mais com as teclas de volume.

### Falta
- Notificações do Windows, não perturbe, letra da música, gaveta de arquivos, download em andamento e quem está pesando no PC.
