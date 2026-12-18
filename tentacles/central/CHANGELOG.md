# Mudanças da Central

A Central tem versão própria, separada da do Kraken. O número do meio sobe quando algo muda para quem usa, e o último quando é só correção.

## 0.1.0 (2026-12-18)

### Novo
- Painel lateral na direita, de cima abaixo, aberto e fechado por Win+A. Também fecha com Esc e com um clique fora dele.
- Abre na tela onde está o mouse e sobe pela direita. Fechado, não desenha nada e não gasta CPU.
- Com jogo, vídeo em tela cheia ou apresentação na frente, o Win+A não abre a Central.
- Vidro ao vivo só no painel, cantos arredondados de 25 px e a cor de destaque do Windows.
- Por enquanto vazio: só os rótulos provisórios Controles, Notificações e Calendário, para ver a divisão.

### Consumo medido (versão de release, sem administrador, Windows 11)
- Fechada: sem janela, sem timer e sem desenho; 0 ms de CPU em 10 s. Só fica o aviso de teclado.
- Aberta e parada: 0 ms de CPU em 10 s. O deslize é a placa de vídeo movendo uma imagem pronta (0,3 s).
- Memória do programa de teste sozinho: 9,5 MB antes da primeira abertura e cerca de 29 MB (14 MB privados) depois. Isso inclui a placa de vídeo e o vidro, que ficam guardados depois de fechar. Dentro do Kraken a placa e o vidro já existem por causa das outras peças, então o custo real da Central ainda será medido lá.
