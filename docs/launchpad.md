# Launchpad

> Pronto: a versão 1.0.0 saiu em 22/12/2026. Este é o pedido original, guardado como registro. O que existe hoje está no [CHANGELOG](../tentacles/launchpad/CHANGELOG.md).

Pedido do usuário em 18/12/2026, para quem fosse construir.

## O que é

Uma tela que cobre o monitor inteiro com desfoque e mostra os apps. Substitui o menu Iniciar: no roadmap está decidido que a tecla Windows abre o Launchpad ([roadmap](roadmap-barra-de-cima.md)).

## Como deve funcionar

- Mostra **todos os apps e programas instalados**: apps da Loja e programas comuns, como a lista do menu Iniciar.
- **Abre com a pesquisa já selecionada**, como o menu Iniciar do Windows: a pessoa começa a digitar sem clicar em nada.
- Digitar o nome filtra os apps. O primeiro resultado fica em foco, destacado.
- **Enter abre o app em foco.** As setas mudam o foco, e Esc fecha.
- A referência é o Windows para a pesquisa e o foco, e o Launchpad do MyDockFinder para o visual.

## Referência visual

O visual é o do Launchpad do MyDockFinder, que o usuário já está acostumado a usar. O usuário disse que **não precisa abrir o programa**: a melhor forma é estudar **como o código faz**. Vale a regra de copiar visual: medir e comparar lado a lado antes de dizer que ficou pronto. Se mesmo assim for preciso ver o MyDockFinder rodando, pode, mas **avisar antes de abrir e fechar depois**, porque ele briga com as barras do Kraken.

Onde estudar, tudo em `Projetos\Kraken\refs`, só leitura:

- `MyDockFinder`: o programa é o `Mydock.exe`, a pasta `launchpad` tem ícones e cache, e `padconfig.xml` guarda a configuração. Só estudo: não copiar código nem arquivos para o Kraken.
- `WacOS` (`WacOS-build-70.zip` e a pasta `x`): também tem um Launchpad. Só estudo.
- `FluidWin` e `komorebi`: referências de janelas e desfoque.
- O próprio Windows: como ele faz a pesquisa já selecionada, o foco no primeiro resultado e a lista de apps instalados (pasta do menu Iniciar, apps da Loja). Conferir na documentação da Microsoft, sem supor.

## O que perguntar ao usuário

Seguindo o `CLAUDE.md`, explicar cada opção em palavras simples e deixar ele escolher:

- Se é uma parte nova do Kraken (um tentáculo) ou um programa separado, e o que cada um pesa na memória.
- Como a lista de apps é lida e guardada, para abrir rápido e sem gastar parado.
- Se os apps ficam em ordem alfabética, por uso ou em páginas e pastas como no MyDockFinder.
- Quais atalhos abrem o Launchpad além da tecla Windows.

## Regras do projeto que valem aqui

- Parado, o Kraken usa no máximo 30 MB de memória e 0,1% de CPU. O Launchpad só gasta enquanto está aberto, e a lista de apps não é lida de tempos em tempos: se o Windows avisa quando um app é instalado, usar o aviso.
- Janela e desfoque pelo compositor do Windows, e desenho só quando algo muda.
- Win32 e Direct2D, sem WebView.
- Se travar, a tecla Windows e o menu Iniciar do Windows voltam.
- Fluxo normal: issue, branch a partir de `origin/develop` numa pasta de cópia sua, pull request, versão e CHANGELOG, e README se mudar o que a pessoa usa.
- Não instalar nem fechar o Kraken instalado sem avisar. A instalação pede o administrador do usuário e é feita uma vez só, com tudo junto.
