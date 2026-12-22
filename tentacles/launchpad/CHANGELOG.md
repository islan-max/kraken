# Mudanças do Launchpad

O Launchpad tem versão própria, separada da do Kraken. O número do meio sobe quando algo muda para quem usa, e o último quando é só correção.

## 1.0.0 (2026-12-22)

Primeira versão completa do Launchpad, aprovada no uso pelo dono do projeto. O código é o da 0.13.0.

O que ele faz:
- A tecla Windows abre e fecha, no lugar do menu Iniciar. A pesquisa já vem pronta para digitar, e o Enter abre o primeiro resultado.
- Mostra os programas e os apps da Loja, em páginas, e ouve o aviso do Windows quando algo é instalado ou removido.
- Arrastar muda a ordem. As pastas são opcionais.
- Botão direito no app: abrir, admin, fixar, local, copiar, editar (ícone e nome), mover, esconder e remover. No espaço vazio: adicionar atalho, ordenar por nome e achar apps novos.
- Segurar o botão esquerdo liga o modo editar.

Quanto pesa, medido no Kraken completo com a 0.13.0 (monitor de 144 Hz):
- Abre em 5 a 7 ms (a primeira vez, sozinho, em uns 300 ms).
- Parado, depois de usar: 0% de processador e 28,4 MB de memória física privada no Kraken inteiro (teto de 30).

## 0.13.0 (2026-12-22)

### Mudou
- O fundo desfocado fica congelado enquanto o Launchpad está aberto: é uma foto da tela de quando ele abre, com o mesmo desfoque e as mesmas cores do vidro do Windows (diferença média de 1,5 em 255). O vidro ao vivo refazia o desfoque da tela inteira a cada quadro do que se mexesse atrás. Medido com uma imagem animada atrás e o Launchpad parado: o compositor do Windows cai de 1.700 para 90 ms a cada 5 s, o mesmo que com ele fechado. A abertura continua em 7 ms, porque a foto é feita em outra thread, e a memória depois de fechar é a mesma.
- Se o Windows não deixar ler a tela, o vidro continua ao vivo.

## 0.12.2 (2026-12-22)

### Mudou
- No modo editar os ícones tremem a uns 30 passos por segundo, em vez de 72, em qualquer monitor. Medido: o processador cai de uns 2,1% para 1% do PC enquanto o modo está aberto.

## 0.12.1 (2026-12-22)

### Mudou
- O destaque em volta do app é uma camada própria, desenhada uma vez, que o Windows desliza na velocidade do monitor. Antes, cada passo do caminho redesenhava um pedaço da tela. Mesmo visual e mesma duração. Medido em 144 Hz, com o mouse trocando de app sem parar: o processador cai de uns 0,85% para 0,09% do PC (na 0.11.3 eram de 0,2 a 0,4%), e a placa de vídeo, no Launchpad, de uns 530 para 125 ms em 9,5 s.
- Trocar de app no meio do caminho continua de onde o destaque está, em vez de pular.
- No modo editar os ícones tremem com metade dos passos em monitor rápido (72 por segundo em 144 Hz): o processador cai de 3,4% para 2% do PC.

## 0.12.0 (2026-12-22)

### Mudou
- As animações (abrir, fechar, destaque, troca de página e modo editar) seguem a velocidade do monitor, com as mesmas durações. Num monitor de 144 Hz são 144 passos por segundo, em vez de uns 60. Gasta mais enquanto algo se move: com o mouse trocando de app sem parar, o processador vai de uns 0,4% para 0,9% do PC. Parado, continua em zero.

### Corrigido
- A animação de abrir quase não aparecia (1 passo): cada ícone que chegava redesenhava a tela inteira e passava na frente. Os ícones que chegam juntos agora saem num desenho só, e a animação conta do primeiro passo (32 a 39 passos).
- Depois de fechar sobra menos memória: a placa de vídeo é avisada de novo 1,5 s mais tarde, quando já terminou de usar o que foi solto. Medido com o Launchpad sozinho: de 15 para 11 MB. Mais 100 aberturas não fazem a memória crescer.

## 0.11.3 (2026-12-22)

### Corrigido
- O Kraken caía ("RefCell already mutably borrowed") quando o mouse se mexia enquanto um app era aberto como administrador pelo menu: o Windows entrega mensagens no meio dessa chamada. Os programas agora são abertos com o estado livre, e uma mensagem que chega no meio do trabalho espera a vez (#84).

### Mudou
- O cursor da pesquisa e o destaque redesenham só o pedaço deles, com o mesmo visual (#86). Medido: com o mouse trocando de app, o processador cai uns 40% e a placa de vídeo uns 35%; com só o cursor piscando, a placa de vídeo cai uns 60%.

## 0.11.2 (2026-12-21)

### Corrigido
- Ao fechar, a memória da placa de vídeo volta na hora. Medido com o Launchpad sozinho, depois de 11 aberturas: de 47 para 5 MB de vídeo, e a sobra no compositor do Windows de uns 47 para 17 MB. A abertura continua em 6 a 10 ms.

## 0.11.1 (2026-12-21)

### Mudou
- Os menus do botão direito são 35% maiores que o da barra de tarefas, na mesma proporção.

## 0.11.0 (2026-12-21)

### Mudou
- Placa dos ícones: cinza-escura, mais clara no topo, com as cores do próprio ícone bem desfocadas por cima. Um ícone cinza (Calculadora, Configurações) fica numa placa cinza, em vez de azul, e as cores fortes (Attack Shark, Blender) ficam escuras.
- O ícone fica 25% mais longe da borda da placa.
- Os menus do botão direito usam o mesmo código do menu da barra de tarefas: tamanho, letra, traço, sombra e destaque iguais, vermelho em "Remover". O brilho em forma de pílula saiu, e todos os símbolos têm duas cores.
- O vidro do menu mostra o que estava atrás antes de a tela escurecer.

### Corrigido
- Ícones que chegam até a borda (Chrome, Calculadora, Bloco de Notas) não têm mais as laterais e os cantos cortados.

## 0.10.0 (2026-12-21)

### Novo
- O menu do botão direito vira uma grade de quadrados 3 por 3, sobre vidro com o que está atrás desfocado.
- "Editar": trocar o ícone por uma imagem sua, renomear o app e voltar ao original.
- Botão direito no espaço vazio: adicionar um atalho (`.lnk`), ordenar por nome e achar apps novos (lê de novo a lista do Windows; os escondidos continuam escondidos).
- Quando o Windows entrega um ícone de 48 px e o programa tem um maior (Cloudflare, Blood Strike, Play Games, entre outros), o maior é usado, se for o mesmo desenho.

## 0.9.1 (2026-12-21)

### Corrigido
- A placa dos ícones deixa de ser translúcida: é um degradê opaco da cor do ícone, e o brilho da borda caiu pela metade.
- Abrir e fechar levam o mesmo tempo e a mesma curva.
- O botão de remover do modo editar é vermelho, com "−", como o do iPhone.
- A lupa some junto com a palavra "Pesquisar" quando se digita; sem resultado, nenhuma bolha de seleção fica na tela.
- A pasta de ícones volta a se chamar `icones` (o estilo vai no nome dos arquivos; os de estilos antigos são apagados).
- O fim da tecla Windows manda o sinalizador de tecla estendida, como o FluidWin faz (ainda não verificado com teclado de verdade).

## 0.9.0 (2026-12-21)

### Novo
- Ícones sobre uma placa de vidro translúcida com sombra por dentro e por fora, ícones maiores (tamanho padrão 134); o cache passa para a pasta `icones-2` e a antiga é apagada.
- Abrir e fechar com zoom e fade, centralizados (fecha crescendo e sumindo); com animações desligadas, só abre e fecha.
- O botão de remover do modo editar é um disco escuro com ×, no canto da placa.
- O menu do botão direito segue o da barra de tarefas: vidro escuro, quadrados de ações rápidas e lista, símbolos em duas cores com o destaque do Windows. Fixar, Local e Copiar caminho agora acham o programa também de apps fora da Loja.
- Borda do campo de pesquisa mais escura e discreta.

## 0.8.0 (2026-12-21)

### Novo
- Os ícones são feitos por uma thread própria e guardados já prontos em `%LOCALAPPDATA%\kraken\icones`. A tela abre na hora com uma placa vazia no lugar de cada ícone, e eles aparecem conforme ficam prontos; da segunda abertura em diante só se leem arquivos. Medido: o Windows leva cerca de 50 ms por ícone (107 apps em 5 s), e isso travava a abertura e a troca de página. Uns 25 s depois de o Kraken ligar, uma thread de baixa prioridade já deixa todos prontos. Arquivos com mais de 30 dias são refeitos.
- Setas novas: disco de vidro com sombra suave e seta de pontas redondas.
- A pesquisa mostra a lupa e o texto juntos, no meio do campo.

### Corrigido
- Ícones pequenos da Loja (48 px, como Forza, Blood Strike e Cloudflare) eram desenhados minúsculos com um contorno branco: o contorno some, o quadrado maior vira ícone cheio e a forma solta vai numa placa.
- Destaque do app em foco mais leve (borda e fundo mais fracos) e o deslize entre apps mais curto.
- A tecla Windows apertada uma segunda vez enquanto o Launchpad ainda estava abrindo chegava ao menu Iniciar; agora, desde a primeira vez, ela já conta como Launchpad aberto.

## 0.7.0 (2026-12-21)

### Novo
- Ícones 18% maiores. Todos ganham a mesma forma: o recorte quadrado e a moldura que o Windows deixa dentro de alguns ícones da Loja (Forza, Cloudflare, Claude) saem, e o fundo dos ícones soltos tem a mesma escuridão, com a cor tirada da parte colorida do ícone.
- O destaque do app em foco é uma linha fina e transparente colada no ícone, e desliza de um app para o outro.
- Pesquisa mais transparente, com "Pesquisar" no meio; a lupa fica fixa e o texto some ao digitar.
- As setas só aparecem quando o mouse chega perto da borda. Os ícones das páginas vizinhas são carregados antes, então a troca de página não trava.
- O fundo fica 10 pontos mais escuro e o menu escurece o resto da tela.
- Menu do botão direito com símbolos, como o da barra de tarefas: Abrir, Admin, Local e Copiar em quadrados em cima; Fixar na barra de tarefas, Reorganizar, Esconder e Desinstalar numa lista.
- Esconder tira o app da tela na hora, sem fechar o Launchpad.
- Segurar o botão esquerdo num app faz todos tremerem (modo editar), com um botão de menos em cada um que tira o app da lista. Arrastar muda a ordem; Esc ou um clique no fundo termina.

### Corrigido
- A tecla Windows apertada de novo com o Launchpad aberto fecha ele sem abrir o menu Iniciar (com ele aberto, a tecla sozinha não chega mais ao Windows).
- Ao arrastar, a barra que mostra onde o app vai ficar é uma só.

## 0.6.0 (2026-12-20)

### Novo
- O nome do app só aparece no app em foco (dá para escolher "Sempre" ou "Nunca" no painel).
- Setas nas laterais (só quando existe outra página daquele lado) e animação de deslizar ao trocar de página. Arrastar o fundo para o lado também troca de página.
- Botão direito (ou segurar o esquerdo, sem mexer) abre as opções do app: Abrir, Abrir como administrador, Abrir local do arquivo e Copiar caminho (quando o Windows informa o arquivo), Esconder da lista e Desinstalar. O app escolhido fica nítido e o resto escurece. Segurar pode ser desligado no painel.
- Opções no painel: tamanho dos ícones, apps por linha, linhas por página, escurecer o fundo, animações, setas, fechar ao abrir, pastas.
- As pastas ficam desligadas até a pessoa ligar nas opções; desligadas, os apps que estavam em pastas aparecem soltos (a organização guardada não é apagada).

## 0.5.1 (2026-12-20)

### Novo
- O campo de pesquisa aparece ativo desde a abertura (borda e fundo mais claros) e tem um cursor que pisca enquanto o Launchpad está na tela.

## 0.5.0 (2026-12-20)

### Consertado
- O menu Iniciar do Windows podia abrir junto com o Launchpad, ou depois dele, e ficar na tela. A tecla Windows agora: (1) tem o gancho numa thread de prioridade alta; (2) só engole o soltar da tecla se o toque de máscara realmente foi enviado (programa de administrador na frente bloqueia, e aí o Windows deixava a tecla "presa"); (3) confere o estado real das teclas para não ficar preso se um soltar se perder; (4) puxa o Launchpad para a frente mesmo com o menu Iniciar em foco.

### Mudado
- O tamanho dos ícones e da grade acompanha a altura do monitor (menores que antes).
- Os ícones ganham a mesma placa de cor da barra de tarefas, todos com o mesmo tamanho e formato.
- A pesquisa ganhou lupa, borda clara e fundo translúcido.
- O destaque do app em foco é mais suave, acompanha o mouse e desliza de um app para o outro.

## 0.4.1 (2026-12-20)

### Mudado
- Visual mais perto do MyDockFinder: 7 colunas com mais espaço entre os apps, campo de pesquisa menor e mais discreto, e fundo menos escuro.

## 0.4.0 (2026-12-18)

### Novo
- Ao abrir, a tela entra em cerca de 0,2 s, esmaecendo e subindo um pouco. Quem faz isso é a placa de vídeo, e o relógio só roda enquanto a animação dura: depois, o Launchpad volta a não gastar nada.

## 0.3.1 (2026-12-18)

### Consertado
- Pasta com mais apps do que cabem na tela (muitos apps, ou tela baixa com escala alta) ganha páginas, com bolinhas, PageUp, PageDown e a roda do mouse. Antes os últimos ficavam fora da tela e não dava para abrir.

## 0.3.0 (2026-12-18)

### Novo
- Arraste um app para mudar a ordem. Solte no começo ou no fim de outro para colocar antes ou depois, e no meio dele para juntar os dois numa pasta.
- A pasta abre ao clicar. Dentro dela o nome se edita digitando, e arrastar um app para fora do painel tira ele da pasta. Pasta com um app só vira o app.
- Segurar um app na borda da tela vira a página.
- A organização fica guardada e os apps novos entram no fim. Enquanto nada for movido, a ordem continua alfabética.
- Durante a pesquisa a lista é plana e não dá para arrastar.

### Mudado
- O clique abre o app ao soltar o botão (antes era ao apertar), para o arrastar não abrir nada.

## 0.2.0 (2026-12-18)

### Novo
- A lista é a mesma do menu Iniciar do Windows: programas e apps da Loja, com os nomes em português e os ícones que o Windows usa.
- A lista fica guardada num arquivo e só é lida de novo quando o Windows avisa que um app foi instalado, atualizado ou removido. Nada é conferido de tempos em tempos.

### Mudado
- Desinstaladores, arquivos de ajuda e documentação saem da lista.

### Consertado
- A tecla Windows é ouvida por uma parte própria, que não espera a tela nem a lista. Antes, se a lista demorasse, o Windows podia desligar a tecla.

## 0.1.0 (2026-12-18)

### Novo
- A tecla Windows abre uma tela cheia com o fundo desfocado e os apps do menu Iniciar em ordem alfabética, em páginas.
- Ao abrir, a pesquisa já está pronta: é só digitar. O primeiro resultado fica em foco e o Enter abre. As setas mudam o foco, Esc fecha.
- Parado, o Launchpad não guarda a lista nem os ícones na memória e não usa o processador.
