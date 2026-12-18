# Regras do Kraken

## Fluxo no GitHub
- Toda mudança começa em uma issue, vai para uma branch criada da `develop` (`feat/`, `fix/` ou `docs/` + número da issue + nome curto) e entra na `develop` por pull request.
- A `main` só recebe versões já testadas no uso, por pull request da `develop`.
- Commits pequenos, em português, com o número da issue.
- Sem coautor e sem rodapé automático em commits, issues e pull requests.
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
3. **Desenho sob demanda.** A tela só é desenhada com animação ativa ou mouse em cima. Parada, pausa. O desfoque e o vidro vêm do compositor do Windows, nunca de cálculo na CPU.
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

## Decisões com o dono do projeto
- Antes de escolher um caminho que muda como algo funciona, explicar em palavras simples o que cada opção representa e deixar a pessoa escolher. Escolher só o caminho mais rápido de programar não vale.
- Perguntar o porquê das decisões de arquitetura, em vez de supor.

## Cantos arredondados
- Janelas principais e as seções de baixo delas (bordas inferiores) usam canto de 25 px a 100% de escala, multiplicado pela escala da tela. Vale para toda peça nova, para padronizar.

## Versões
- Cada parte tem a própria versão no `Cargo.toml` e o próprio `CHANGELOG.md`.
- Toda mudança no código sobe a versão da parte e a do Kraken: `VERSION`, `Cargo.toml` da raiz e a tabela do `CHANGELOG.md` da raiz.

## Escrita e código
- Código e nomes em inglês. Telas, documentos, registros e mudanças em português.
- O nome é sempre "barra de tarefas", nunca "dock", nos textos para quem usa.
- Antes do pull request: `cargo fmt --all`, `cargo clippy --workspace --all-targets` sem avisos e `cargo test --workspace`.
