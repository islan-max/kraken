# Mudanças da barra de tarefas

A barra de tarefas tem versão própria, separada da do Kraken. O número do meio sobe quando algo muda para quem usa, e o último quando é só correção.

## 1.6.14 (2026-12-27)

### Corrigido
- Com o Kraken aberto como administrador, o Windows barrava o ícone perto do relógio de todo app aberto depois dele (o app recebia "acesso negado"). Agora o pedido passa e segue para o Windows. O mesmo bloqueio valia para o progresso (downloads e cópias) mandado por esses apps.

### Interno
- Os ícones perto do relógio ficam guardados em `tray`, com o jeito que cada app quer ouvir um clique, para a Central usar. `examples/bandeja` testa isso sem abrir nada na tela.

## 1.6.13 (2026-12-26)

### Interno
- A lista de monitores diz qual é a tela do notebook, e desligar o PC sem perguntar virou uma função própria. As duas são para a Central usar.

## 1.6.12 (2026-12-23)

### Interno
- O vidro de dentro (`Inner`) guarda onde está e só avisa o Windows quando muda.

## 1.6.11 (2026-12-23)

### Interno
- As cores e medidas do vidro de janela inteira ficam em `glass`, para as configurações e a Central usarem as mesmas.

## 1.6.10 (2026-12-22)

### Mudado
- O gancho de teclado passou a ser dividido: quem pedir (a Central) usa a mesma thread, e ela guarda o Win+A e o Esc da Central. Nada muda para quem usa.
- O desenho ganhou um jeito de deslizar de lado (`place_at`), e `Gpu::trim` pede à placa que solte a memória de janelas já fechadas. A Central usa os dois.

## 1.6.9 (2026-12-22)

### Interno
- O vidro aceita uma imagem parada no lugar do que está atrás da janela (`Glass::freeze`), usada pelo Launchpad. Sem mudança para quem usa.

## 1.6.8 (2026-12-22)

### Interno
- O relógio das animações (`pace`) aceita um intervalo mínimo entre os passos. A barra de tarefas continua no mesmo ritmo.

## 1.6.7 (2026-12-22)

### Interno
- A parte que desenha ganhou uma camada pequena que o Windows desliza sozinho (`Slider`), usada no destaque do Launchpad. Sem mudança para quem usa.

## 1.6.6 (2026-12-22)

### Corrigido
- Os atalhos do teclado são ouvidos numa thread própria. Antes, cada tecla apertada em qualquer programa esperava a thread que desenha as barras, e uma barra ocupada podia atrasar a digitação. Os atalhos continuam os mesmos.
- O relógio das animações, que segue a velocidade do monitor, virou uma peça que as outras partes também usam (`pace`).
- Com um jogo ou vídeo em tela cheia, o mouse em movimento acorda o Kraken 4 vezes por segundo, em vez de 25.

## 1.6.5 (2026-12-22)

### Interno
- `WindowTarget::frame_part` desenha e mostra só o pedaço da janela que mudou; o Launchpad usa no cursor e no destaque.

## 1.6.4 (2026-12-21)

### Interno
- `Gpu::rest` devolve à placa de vídeo o que já foi solto; o Launchpad usa ao fechar.

## 1.6.3 (2026-12-21)

### Interno
- O painel, os quadrados, o destaque e os símbolos do menu viraram peças que o Launchpad também usa, e os símbolos que só ele tem ganharam a segunda cor.

## 1.6.2 (2026-12-21)

### Interno
- A leitura dos pixels de um ícone ficou disponível para o Launchpad.

## 1.6.1 (2026-12-21)

### Corrigido
- A janela ganhou `zoom` (zoom e fade feitos pela placa de vídeo), usado pelo Launchpad ao abrir e fechar.

## 1.6.0 (2026-12-18)

### Novo
- Tela de energia: a tela inteira fica borrada e um cartão no meio oferece suspender, hibernar, reiniciar e desligar, um botão redondo para cada. Abre com Win+S (muda nas configurações) e pelo menu do botão do Windows. Esc, clique fora ou outra janela fecham; setas e Enter também funcionam. Reiniciar e desligar perguntam antes, porque um app pode ter trabalho sem salvar. Hibernar só aparece se o PC tem hibernação.
- Exemplo `energia`, para ver a tela sem mexer no Kraken instalado.

## 1.5.0 (2026-12-18)

### Novo
- O módulo de ícones em duas cores (`duo`) lê também a fonte de ícones do Kraken (Material Symbols Rounded, Apache 2.0, só os ícones usados: cerca de 20 KB). Os caracteres do Kraken ficam numa faixa própria, e o resto continua vindo do Segoe Fluent. As cópias da fonte ficam em `%LOCALAPPDATA%\Kraken\fonts`.

## 1.4.1 (2026-12-17)

### Mudado
- A barra de cima e a ilha crescem menos em telas grandes (no máximo 17% acima da escala do Windows).

## 1.4.0 (2026-12-17)

### Mudado
- Reiniciar agora reinicia o app de verdade: depois que as janelas fecham, encerra o que sobrou dele (subprocessos, a parte perto do relógio) e abre de novo. Outros apps, mesmo os abertos por ele, continuam. O Explorer nunca é encerrado.

## 1.3.8 (2026-12-17)

### Mudado
- Mede o tamanho real de cada tela, para a barra de cima e a ilha. Nada muda na aparência.

## 1.3.7 (2026-12-17)

### Corrigido
- Os ícones dos apps abertos voltam na mesma ordem quando a barra é refeita ou o Kraken reabre.
- A barra do Windows voltava vazia quando o Kraken fechava, se ele tivesse aberto junto com o Windows.
- Se o Explorer reiniciar, ou o Windows se perder numa troca rápida de telas, não sobra mais uma faixa vazia embaixo das janelas.
- Depois de uma queda, a animação de minimizar do Windows continuava desligada, mesmo com a barra do Windows de volta.

## 1.3.6 (2026-12-17)

### Corrigido
- Com um monitor embaixo do outro, a barra não passa mais por cima do de baixo ao se esconder.
- Quando as telas mudam, a barra escondida continua escondida em vez de aparecer e descer de novo.

### Mudado
- O registro anota quando a barra é refeita por troca de tela.

## 1.3.5 (2026-12-17)

### Mudado
- A barra não fica mais perguntando ao Windows se algo mudou: espera o aviso dele e dorme quando nada acontece. O esconder e o aparecer continuam iguais.

## 1.3.4 (2026-12-17)

### Corrigido
- Tirar ou recolocar um monitor não trava mais o Kraken. A barra espera as telas assentarem e se monta uma vez só.

## 1.3.3 (2026-12-16)

### Mudado
- Peças de desenho e de abertura de programas que a ilha também usa. Nada muda na aparência.

## 1.3.2 (2026-12-16)

### Mudado
- Ajustes de animação e de economia agora valem também para a ilha. Nada muda na aparência.

## 1.3.1 (2026-12-16)

### Mudado
- O vidro, a placa de vídeo e o menu agora são divididos com a barra de cima, para as duas gastarem menos. Nada muda na aparência.

## 1.3.0 (2026-12-16)

### Adicionado
- Reiniciar, no menu do app: pede para ele fechar, em todos os monitores, e abre de novo. Nunca mata o app: se ele perguntar sobre trabalho não salvo e você cancelar, continua aberto.

## 1.2.3 (2026-12-16)

### Corrigido
- Ícones que já vêm quadrados, como o das Configurações do Windows, agora têm os cantos arredondados como os outros.

## 1.2.2 (2026-12-16)

### Mudado
- O traço dos ícones ficou no meio-termo entre o fino e o grosso.

## 1.2.1 (2026-12-16)

### Mudado
- Ícones do menu maiores e com traço mais grosso, para a cor de destaque aparecer, e letras maiores. O degradê dos botões ficou pela metade.
- O brilho de um app pulsando ficou pela metade.

## 1.2.0 (2026-12-15)

### Adicionado
- A cor das marcas pode ser a do tema, a do Windows ou uma escolhida.

### Mudado
- Os ícones do menu têm duas cores: a do texto e a de destaque do Windows, clareada ou escurecida quando falta contraste.
- O destaque do menu ficou 20% mais transparente, e os botões de cima ganharam um degradê leve por dentro.
- Gasta cerca de um quarto do processador de antes quando janelas abrem e fecham: escondida, não se redesenha mais, e em telas rápidas os pulos usam metade dos quadros.
- O nome passa a ser barra de tarefas em todos os textos.

## 1.1.0 (2026-12-15)

### Adicionado
- A barra de tarefas lê as escolhas do painel e muda na hora, sem reiniciar.
- Tamanho da barra de tarefas separado do tamanho dos ícones, espaço entre os apps, cantos, distância da borda e transparência.
- Zoom, alcance do zoom, pulo e tempos de aparecer e esconder ajustáveis.
- Marcas com tamanho, distância, formato e cores à escolha.
- Esconder sempre, nunca ou só quando uma janela encosta.
- Escolha de monitores pela identidade de cada um, que não muda com a troca de cabo ou de ordem.
- Apps ocultos e apps silenciados.
- Atalho para mostrar a barra de tarefas. Win + Shift + I abre o painel.
- Economia na bateria, desligada por padrão.

## 1.0.0 (2026-12-15)

Primeira versão completa da barra de tarefas.

### Mudado
- No menu, a seleção acende e apaga no lugar, sem deslizar entre as opções.
- A barra de tarefas fica um pouco mais perto da borda da tela.
- A marca embaixo do ícone fica um pouco mais longe da borda da barra de tarefas.

## 0.6.0 (2026-12-15)

### Corrigido
- Clicar no ícone não trazia a janela para a frente. O clique era apagado antes de ser usado, desde a 0.1.0.
- O vidro estava um terço mais escuro do que devia: ele enxergava a sombra da própria barra de tarefas.
- Arrastar ícones agora guarda a ordem nova.

### Mudado
- A barra de tarefas se recolhe devagar, com começo macio, e some aos poucos.
- O ícone de um app que abre pula duas vezes, mais devagar.
- A miniatura cresce ao aparecer, encolhe ao sumir e desliza de um ícone para o outro.
- Menus com um azul só nas ações, cinza no resto e vermelho em Finalizar tarefa. Ícones com a mesma espessura da fonte, que ficou 10% mais grossa.
- O menu entra linha por linha, e o destaque desliza entre elas.
- Saiu a linha embaixo de Fixar, Local e Admin. A outra some nas pontas.
- Menos trabalho em segundo plano: o programa de cada janela é consultado uma vez só.

## 0.5.0 (2026-12-15)
- Vidro ao vivo na barra de tarefas e nos menus, feito pelo Windows na placa de vídeo.
- A barra de tarefas escondida sobe quando um app abre.
- Marca embaixo do ícone: aberto, em foco, aviso pulsando e progresso.
- Miniatura 5% maior, com cantos 7,5% mais redondos.

## 0.4.0 (2026-12-15)
- Fixar e desafixar apps.
- Miniaturas e menus novos, zoom no meio-termo e tema claro.
- Apps abertos pela barra de tarefas não herdam mais o administrador.
- Saíram a lixeira, os separadores e o ajuste de tamanho pela lateral.

## 0.3.0 (2026-12-15)
- Desenho na placa de vídeo, fundo padrão dos ícones e menu do clique direito.
- Janela minimizada encolhe para dentro do ícone.
- Medidas, onda e vidro iguais aos do MyDockFinder.

## 0.2.0 (2026-12-14)
- Zoom em onda que acompanha o mouse, cores do tema e vidro atrás do painel.

## 0.1.0 (2026-12-14)
- Primeira versão: apps abertos, zoom, miniaturas e ocultar sozinha.
