# Kraken

Shell próprio para o Windows 11, escrito em Rust: barra de tarefas, barra superior, organização de janelas e tema, com visual de Mac e a nossa cara.

> Em alpha. A versão atual está em [`VERSION`](VERSION) e as mudanças em [`CHANGELOG.md`](CHANGELOG.md). Feito para uso pessoal.

Cada peça é um **tentáculo**: quando liga, desliga a peça nativa do Windows; quando desliga ou trava, a nativa volta.

## Instalar

Precisa do Rust (`rustup`) e das ferramentas de C++ do Visual Studio. Num PowerShell como administrador:

```
.\scripts\instalar.ps1
```

Ele abre como administrador em todo logon. Para remover: `.\scripts\desinstalar.ps1`.

As configurações abrem com **Win + Shift + I**, ou com o botão direito num espaço vazio da barra de tarefas.

| Comando | O que faz |
| --- | --- |
| `kraken --sair` | Fecha o kraken e devolve a barra do Windows |
| `kraken --restaurar` | Devolve a barra do Windows se o kraken tiver sido fechado à força |
| `kraken --versao` | Mostra a versão do kraken e a de cada tentáculo |
| `kraken --listar` | Mostra os apps e as tarefas que cada barra de tarefas exibiria |

## Desenvolvimento

Para testar só a barra de cima, sem mexer no kraken instalado: `cargo run -p kraken-topbar --example barra` (com `-- --sair` ela fecha).

Cada mudança começa em uma issue, é feita em uma branch a partir de `develop` e entra por pull request.
A `main` recebe apenas versões.

O kraken tem uma versão e cada tentáculo tem a sua. Toda mudança sobe a versão do tentáculo (no `Cargo.toml` dele) e entra no `CHANGELOG.md` dele.

## Licença

[MIT](LICENSE)
