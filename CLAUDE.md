# Regras do Kraken

## Fluxo no GitHub
- Toda mudança começa em uma issue, vai para uma branch criada da `develop` (`feat/`, `fix/` ou `docs/` + número da issue + nome curto) e entra na `develop` por pull request.
- A `main` só recebe versões já testadas no uso, por pull request da `develop`.
- Commits pequenos, em português, com o número da issue.
- Sem coautor e sem rodapé automático em commits, issues e pull requests.
- Commit só depois de tudo passar: ligar os comandos com `&&` ou ler o resultado antes. Com `;` o commit sai mesmo com teste falhando.
- Antes do push, conferir a mensagem do commit: sem coautor, mesmo que a ferramenta sugira.
- Pull requests empilhados: mesclar o de baixo, mudar a base do próximo para `develop` e só depois apagar a branch.
- A versão fica em 0.x.

## GitHub sempre limpo
Uma tarefa só termina com o GitHub em ordem:
- **Branch:** apagada assim que o pull request entra (`gh pr merge <número> --merge --delete-branch`). Ficam só `main`, `develop` e o que está em andamento. Nunca apagar `main` nem `develop`, e nunca usar `--delete-branch` no pull request da `develop` para a `main`.
- **Antes de apagar uma branch:** conferir que ela já entrou na `develop` e que nenhum pull request aberto usa ela como base. Se usar, mudar a base antes.
- **Issue:** fechada à mão quando o pull request entra na `develop`, com o número dele. O GitHub só fecha sozinho o que chega na `main`.
- **Pull request:** nenhum parado. Se outro já levou os mesmos commits, conferir que ele fechou.
- **No PC:** quando a branch entra, remover a pasta de cópia dela (`git worktree remove <pasta>`, só depois de conferir que está limpa e que o código já está na `develop`) e a branch local (`git branch -d`). A pasta `target` de uma cópia chega a vários GB e só se apaga com a cópia.
- **Release e tag:** não criar nem apagar sem o dono do projeto pedir.

## README sempre atualizado
- Mudou algo que a pessoa vê ou usa (parte nova, atalho, comando, instalação, comportamento do Windows)? O `README.md` muda no mesmo pull request.
- O README conta o que existe hoje. Planos ficam em `docs/`, e mudanças ficam nos `CHANGELOG.md`.
- A página do repositório mostra o README da `main`: ele só aparece atualizado depois que a versão entra lá.

## Desempenho e arquitetura
Vieram de uma pesquisa (Google AI e Reddit) e das decisões do dono do projeto. Pesquisa de IA é hipótese: o que não está confirmado na documentação do Windows ou numa medição não vira regra. Os tetos do Kraken parado são 30 MB de memória física, 0,1% de CPU parado e 1,5% com música.

1. **Sem polling: o Windows avisa.** Parado, o Kraken tem de ficar em 0% de CPU. Antes de escrever um laço com `sleep` ou um timer que repete, procurar o aviso do Windows para aquilo: `SetWinEventHook`, WNF, mensagens de janela, `RegNotifyChangeKeyValue`, `RegisterPowerSettingNotification`, eventos de mídia (`GlobalSystemMediaTransportControls`) e callbacks de áudio e de rede. Timer só enquanto algo anima ou aparece na tela.
2. **Conferir de tempos em tempos só com prova.** Uma rede de segurança contra aviso perdido só entra se o aviso foi visto falhando de verdade. Ela precisa de um comentário com o caso, ser lenta e parar quando nada está em uso. Exemplo que existe: a ilha confere a cada 3 s se a chamada acabou, e só enquanto algo usa microfone, câmera ou tela.
3. **Desenho sob demanda.** A tela só é desenhada com animação ativa ou mouse em cima. Parada, pausa. O desfoque e o vidro vêm do compositor do Windows. Exceção: numa tela cheia, uma foto pequena, desfocada **uma vez** em outra thread, no lugar do vidro ao vivo.
4. **Sem alocação no caminho quente.** Nos tratadores de mouse e no desenho, evitar `format!`, `to_string` e `Vec::new` a cada vez. Reaproveitar buffers e usar `&str`.
5. **Thread da tela separada.** A thread que desenha nunca espera disco, registro, rede ou áudio. Quem ouve o sistema roda em outra thread e manda uma mensagem leve para a tela.
6. **Laço de mensagens que dorme.** Usar `GetMessageW` ou `MsgWaitForMultipleObjects`. `PeekMessageW` só para esvaziar a fila depois de acordar.
7. **Tela cheia e espaço.** Reservar o espaço das barras com `SHAppBarMessage` e esconder ou pausar em jogo e tela cheia (`SHQueryUserNotificationState`).
8. **Medir sem custo.** Para CPU, rede e disco, sem WMI nem contadores lentos: chamadas diretas, com intervalo curto só enquanto a ilha está aberta. Prioridade de processo reage a eventos de foco, nunca varre a lista de processos.
9. **Só Win32 e Direct2D.** Nada de WebView, Electron ou Tauri: só o motor web já custa 150 MB ou mais.
10. **Processos.** Barras e ilha ficam no mesmo processo e precisam ser leves e nunca travar. O vigia e o painel são processos separados. Um widget ou plugin que possa travar ou vazar memória não entra no processo das barras.
11. **Segurança.** Todo tentáculo devolve a peça nativa do Windows ao desligar ou travar. O atalho Ctrl+Alt+Shift+Esc e o vigia nunca podem deixar de funcionar.
12. **Bandeja.** Os ícones perto do relógio usam `Shell_NotifyIcon` e também as formas novas do Windows 11. O suporte tem de estar completo antes de o Explorer sair.
13. **Otimizar com medida.** Qualquer ideia (`mimalloc`, `opt-level = "z"`, trocar de biblioteca) só entra com medição antes e depois, no mesmo PC. O perfil de release atual é `opt-level = 3`, `lto`, `codegen-units = 1`, `panic = "abort"` e `strip`.
14. **O que só se move, o Windows move.** Usar animação do DirectComposition em vez de redesenhar a cada quadro.
15. **Vidro ao vivo em tela cheia, não.** Ele refaz o desfoque a cada quadro do que se mexe atrás. Usar a foto da regra 3.
16. **Juntar os redesenhos.** O que chega em sequência (ícones, avisos) sai num desenho só, no próximo quadro.
17. **Ao fechar uma tela grande, avisar a placa de vídeo duas vezes:** na hora e 1,5 s depois (`Gpu::rest`).
18. **Não chamar o Windows com o estado emprestado (`RefCell`).** Funções como `ShellExecuteW` entregam mensagens no meio da chamada. Soltar o estado antes, ou deixar a mensagem na fila.
19. **Gancho de teclado sempre em thread própria**, que só decide e avisa.

## Medir direito
- **Depois de otimizar uma coisa, medir as outras de novo:** abertura, memória, processador, placa de vídeo e visual.
- **Versão final, mesmo PC, duas rodadas alternadas** (antiga, nova, antiga, nova), guardando o executável antigo.
- **Memória é a física privada** (`WorkingSetPrivate`). A total inclui arquivos do Windows e do driver.
- **Conferir se a rodada vale:** ninguém mexeu no PC, a janela continuou aberta e nada animado atrás.
- **Vazamento é o que não para de crescer.** Testar com 60 aberturas ou mais e esperar 20 s no fim.
- **O teto vale para o Kraken completo.** Medir a parte sozinha serve para achar a causa, não para aprovar.

## Antes de dizer que está pronto
- **Usar de verdade cada botão e atalho novo na versão instalada**, e os vizinhos que a mudança pode ter quebrado.
- **Testar nas duas telas:** a do notebook e a de 27 polegadas, cada uma com a sua escala, e ligar e desligar o segundo monitor com o Kraken aberto.
- **Testar com janela maximizada, tela cheia e jogo.** Nada do Kraken fica por cima.
- **Peça nativa substituída sai por inteiro.** Conferir por todos os caminhos (tecla, clique, segundo monitor) que a do Windows não abre junto.
- **Janela que recebe mensagem de outros programas libera cada mensagem** (`ChangeWindowMessageFilterEx`), porque o Kraken roda como administrador e o Windows bloqueia o resto. O teste sai de um programa sem administrador.
- **A prévia aprovada é a que se entrega:** o mesmo código e os mesmos valores.

## Dizer só o que foi conferido
- **Antes de dizer que algo falta, sumiu ou quebrou, olhar todas as fontes:** listas de ocultos, configuração, registro e uma segunda leitura.
- **Separar "vi funcionando" de "o teste passou" e de "deve funcionar".**
- **Uma causa só é causa depois do teste que a isola.** Até lá é suspeita, e se escreve assim.

## Decisões com o dono do projeto
- Antes de escolher um caminho que muda como algo funciona, explicar em palavras simples o que cada opção representa e deixar a pessoa escolher. Escolher só o caminho mais rápido de programar não vale.
- Perguntar o porquê das decisões de arquitetura, em vez de supor.
- **Avisar antes de cada teste que mexe na tela**, no mouse ou no teclado: o que vai acontecer e por quanto tempo. Vale para cada teste, mesmo que o anterior tenha sido avisado.
- **Mensagem longa vira lista.** Separar cada pedido e, no fim, dizer de cada um: feito, não feito ou não testado.
- **"Igual ao da barra de tarefas" é usar o mesmo código**, não imitar o visual.
- **Copiar um visual é medir a referência** (cor, distância, tempo), não ajustar no olho.
- **Escolha de visual se decide vendo.** Mostrar 2 ou 3 modelos desenhados antes de programar.
- **Mostrar o custo antes da escolha.** Se a opção pesa no PC, os números vão junto da pergunta.
- **Quando a pessoa pedir pesquisa, pesquisar.** Não responder de memória.
- **Ordem de uma parte nova:** funcionar, visual aprovado, peso medido, uso no PC, aprovação do dono e só então 1.0.
- **Instalar:** compilar antes, avisar do pedido de administrador e, no fim, conferir se o arquivo instalado é igual ao compilado. Não mexer na pasta enquanto o instalador compila.

## Versões
- Cada parte tem a própria versão no `Cargo.toml` e o próprio `CHANGELOG.md`.
- Toda mudança no código sobe a versão da parte e a do Kraken: `VERSION`, `Cargo.toml` da raiz e a tabela do `CHANGELOG.md` da raiz.

## Escrita e código
- Código e nomes em inglês. Telas, documentos, registros e mudanças em português.
- O nome é sempre "barra de tarefas", nunca "dock", nos textos para quem usa.
- Scripts em Python: `encoding='utf8'` sempre, também na saída. O padrão deste Windows estraga os acentos.
- Antes do pull request: `cargo fmt --all`, `cargo clippy --workspace --all-targets` sem avisos e `cargo test --workspace`.
