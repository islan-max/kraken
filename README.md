# Kraken

Shell próprio para o Windows 11, escrito em Rust: dock, barra superior, organização de janelas e tema, com visual de Mac e a nossa cara.

> Em alpha. A versão atual está em [`VERSION`](VERSION). Feito para uso pessoal.

Cada peça é um **tentáculo**: quando liga, desliga a peça nativa do Windows; quando desliga ou trava, a nativa volta.

## Instalar

Precisa do Rust (`rustup`) e das ferramentas de C++ do Visual Studio. Num PowerShell como administrador:

```
.\scripts\instalar.ps1
```

Ele abre como administrador em todo logon. Para remover: `.\scripts\desinstalar.ps1`.

| Comando | O que faz |
| --- | --- |
| `kraken --sair` | Fecha o kraken e devolve a barra do Windows |
| `kraken --restaurar` | Devolve a barra do Windows se o kraken tiver sido fechado à força |
| `kraken --listar` | Mostra os apps e as tarefas que cada dock exibiria |

## Desenvolvimento

Cada mudança começa em uma issue, é feita em uma branch a partir de `develop` e entra por pull request.
A `main` recebe apenas versões.

## Licença

[MIT](LICENSE)
