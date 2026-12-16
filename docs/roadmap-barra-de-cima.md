# Roadmap: barra de cima e ilha dinâmica

Plano de 16/12/2026. O que está em **A decidir** espera resposta antes de virar código.

## Como vai ficar

| Lugar | O que tem | Ao clicar |
| --- | --- | --- |
| Esquerda | Símbolo do Windows e nome do app em foco | Símbolo: a decidir. Nome: nada |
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

1. **Cor da janela na barra.** Primeiro uma prova: mostrar na barra a faixa de cima da janela, ao vivo, pelo compositor do Windows. Se der certo, a cor e o degradê mudam junto com a janela, sem o atraso do MyDockFinder. A cor do texto é calculada à parte.
2. **Barra completa.** Altura, símbolo do Windows, ordem dos ícones, Bluetooth, Wi-Fi, brilho, modo escuro, luz noturna e bateria.
3. **Base da ilha.** Hora e clima, abrir e fixar, animações, prioridade e bolinha ao lado. Volume e brilho são os primeiros avisos.
4. **Música.** Player completo, cor da capa e ondinhas.
5. **Avisos.** Fone, controle, não perturbe, silencioso, print, gravação e voz.
6. **Notificações na ilha.**
7. **Páginas.** Calendário, clima e hardware.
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

## A decidir

- Formato da ilha: solta ou colada no topo.
- Para que serve o símbolo do Windows.
- Cor da barra quando a janela em foco não está maximizada.
- Em dois monitores, se a ilha aparece nos dois.
- Cidade do clima: fixa ou pela localização.
