# Mudanças do Launchpad

O Launchpad tem versão própria, separada da do Kraken. O número do meio sobe quando algo muda para quem usa, e o último quando é só correção.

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
