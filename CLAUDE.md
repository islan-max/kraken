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

## Versões
- Cada parte tem a própria versão no `Cargo.toml` e o próprio `CHANGELOG.md`.
- Toda mudança no código sobe a versão da parte e a do Kraken: `VERSION`, `Cargo.toml` da raiz e a tabela do `CHANGELOG.md` da raiz.

## Escrita e código
- Código e nomes em inglês. Telas, documentos, registros e mudanças em português.
- O nome é sempre "barra de tarefas", nunca "dock", nos textos para quem usa.
- Antes do pull request: `cargo fmt --all`, `cargo clippy --workspace --all-targets` sem avisos e `cargo test --workspace`.
