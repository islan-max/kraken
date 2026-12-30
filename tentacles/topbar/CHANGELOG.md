# Mudanças da barra de cima

A barra de cima tem versão própria, separada da do Kraken. O número do meio sobe quando algo muda para quem usa, e o último quando é só correção.

## 0.10.0 (2026-12-29)

### Mudou
- O clique em rede, Bluetooth, som, tela e bateria abre a Central com a opção piscando, no lugar das páginas do Windows. Clicar de novo no mesmo ícone fecha.
- A dica do mouse some ao clicar, para não ficar por cima do painel.

## 0.9.1 (2026-12-22)

### Corrigido
- Acabou a conferência de 30 em 30 segundos. O Windows avisa quando mudam a proteção, a atualização esperando reinício, a localização, a VPN, a economia de energia, o sinal do Wi-Fi, o Bluetooth e a carga do fone. O que chega junto é lido uma vez só.
- A bateria do fone era o que mais pesava (83 ms de processador por leitura), porque procurava até sem fone nenhum, entre todas as peças do PC. Agora só procura quando o som sai por um aparelho separado.
- O espaço dos discos, que o Windows não avisa, é visto junto com a virada do minuto do relógio (0,02 ms).
- A cor do texto muda quando a janela troca de lugar ou de título (outra aba do navegador). A leitura da tela sem aviso passou de 0,7 s para 5 s: só uma janela que muda de cor sozinha, sem trocar o título, demora mais para ser acompanhada.

## 0.9.0 (2026-12-18)

### Novo
- O menu do botão do Windows ganhou "Tela de energia", que abre a tela de suspender, hibernar, reiniciar e desligar.

## 0.8.0 (2026-12-18)

### Mudado
- Todos os ícones da barra e dos avisos trocaram o Segoe Fluent pelo Material Symbols Rounded: traço arredondado e uma espessura só.
- Bluetooth conectado: o símbolo inteiro fica na cor de destaque, sem o pontinho.
- A bateria passou a ter 7 níveis (formato de celular), com raio enquanto carrega.
- O Wi-Fi tem 3 níveis (antes 4).

## 0.7.1 (2026-12-18)

### Corrigido
- A dica ao parar o mouse não aparecia: faltava registrar a classe das dicas do Windows.

### Mudou
- A bateria do fone saiu da barra. Parando o mouse no ícone do som aparece o aparelho, o volume e a bateria do fone.

## 0.7.0 (2026-12-18)

### Novo
- Bateria do fone: quando o som sai por um fone ou caixa Bluetooth que diz a carga ao Windows, um número pequeno aparece ao lado do ícone do som. Fica laranja com 20% ou menos e vermelho com 10% ou menos. Só o número, sem ícone de bateria, para não se confundir com a bateria do computador.

## 0.6.0 (2026-12-17)

### Novo
- Chuva: aparece quando está chovendo ou a previsão da próxima hora marca chuva. Quem avisa é a ilha, que já tem o clima.
- Parando o mouse na bateria aparece uma dica: a carga e quanto falta para acabar ("resta 3 h 10 min") ou para carregar ("45 min para carregar"). A dica é a do Windows, só para funcionar; o visual fica para depois.

## 0.5.0 (2026-12-17)

### Novo
- Wi-Fi sem internet (ou com página de entrada) muda o próprio símbolo.
- O símbolo do som mostra a saída: fone de ouvido ou TV (HDMI e DisplayPort). Caixa e fone in-ear ainda não: o Windows não separa.
- Avisos que só aparecem enquanto valem, em ordem de urgência, até 3 de uma vez e um "+N" para o resto: proteção desligada, microfone mudo, transmissão sem fio, telas duplicadas, só a tela do PC, só a segunda tela, atualização esperando reinício, disco com menos de 10% livre, localização em uso, VPN, economia de energia, pendrive. Laranja é atenção e vermelho é problema.
- A leitura roda em segundo plano a cada 30 segundos e de novo quando o Windows avisa de uma mudança (telas, discos, rede, energia).

### Mudado
- Menor que na 0.4.0: no máximo 17% acima da escala do Windows em telas de 27 polegadas (antes 30%). Ícones um pouco menores.

## 0.4.0 (2026-12-17)

### Mudado
- Ficou maior: 12% em telas de até 17 polegadas e até 30% nas de 27 ou mais. Antes só seguia a escala do Windows, que é a mesma no notebook e no monitor.

## 0.3.6 (2026-12-17)

### Corrigido
- Passar o mouse em minimizar, maximizar ou fechar não acende mais a barra. Em cima dos três botões ela repete a cor que está ao lado deles.

## 0.3.5 (2026-12-17)

### Corrigido
- Durante o Alt+Tab a barra fica com a cor da janela, em vez de mostrar o papel de parede.
- O nome do app é conferido com a janela da frente, e não só quando o Windows avisa. Antes, um aviso perdido deixava o nome antigo.
- A barra volta sozinha se as telas sumirem por um instante.

## 0.3.4 (2026-12-17)

### Corrigido
- Janelas maximizadas ficavam por baixo da barra na tela que tem outra tela em cima. Nesse caso o explorer aceita o pedido de espaço e não reserva nada, então a barra pede direto ao Windows.

## 0.3.3 (2026-12-17)

### Mudado
- A barra espera o aviso do Windows para se esconder de jogos e acompanhar as janelas. A cor do texto só é conferida de tempo em tempo com uma janela encostada na barra.

## 0.3.2 (2026-12-17)

### Corrigido
- Ao tirar ou recolocar um monitor, a barra espera as telas assentarem e se monta uma vez só.

## 0.3.1 (2026-12-16)

### Corrigido
- Com o mouse sobre os ícones, a hora espera para entrar ou sair. Antes, girar a roda no volume tirava o ícone de baixo do mouse.
- Painéis do Windows, como a lista de Wi-Fi, não trocam mais o nome do app em foco.

## 0.3.0 (2026-12-16)

### Novo
- A hora passa para a ilha quando ela está parada, e desliza de volta para o canto quando a ilha mostra outra coisa.

### Mudado
- Barra de 30 para 32 pixels, para a ilha caber com folga.
- A cor da janela agora cobre também a linha fina que sobrava entre a barra e uma janela não maximizada.

## 0.2.0 (2026-12-16)

### Novo
- A barra copia a cor das janelas encostadas nela, com degradê e no mesmo quadro em que a janela muda. Com duas janelas lado a lado, cada metade segue a sua.
- Sem janela encostada, o papel de parede aparece direto, com uma sombra leve para o texto continuar legível. O vidro saiu.
- O texto fica preto sobre cor clara e branco sobre cor escura, cada lado da barra por conta própria.
- Bluetooth (apagado quando desligado, com uma bolinha quando tem algo conectado) e tela.

### Mudado
- O símbolo do Windows entrou no lugar do polvo.
- Barra mais alta: de 26 para 30 pixels, com texto e ícones maiores.
- A bateria não mostra mais a porcentagem.

## 0.1.0 (2026-12-16)

Esboço, antes do visual definitivo.

### Novo
- Barra fixa no topo de todos os monitores, com o vidro da barra de tarefas. As janelas maximizadas começam abaixo dela, e ela some em tela cheia.
- Esquerda: o polvo, com o menu do Kraken (configurações, gerenciador de tarefas, suspender, reiniciar e desligar), e o nome do app em foco.
- Direita: rede, som, bateria, data e hora. A roda do mouse em cima do som muda o volume, e o botão do meio tira o som.

### Falta
- Ícones da bandeja.
- Painéis próprios: por enquanto rede, som e bateria abrem os do Windows.
