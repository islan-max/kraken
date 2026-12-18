# Mudanças da Central

A Central tem versão própria, separada da do Kraken. O número do meio sobe quando algo muda para quem usa, e o último quando é só correção.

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
