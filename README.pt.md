# pkg_convert (Rust)

[English](README.md) | [Deutsch](README.de.md) | [Français](README.fr.md) | [Español](README.es.md) | [Türkçe](README.tr.md) | [Português](README.pt.md)

Converte pacotes `.deb` e `.rpm` em pacotes instaláveis do **Arch Linux**
(`.pkg.tar.zst`). Port em Rust da versão Qt/C++, com uma interface `egui` e uma
linha de comandos. Apenas para distribuições baseadas no Arch.

> **Alfa.** Sem garantia. Licença: GNU GPLv3, veja `LICENSE`.

## Diferenças em relação à versão Qt

- **Sem fake root, sem root para a verificação.** O pacote pronto é verificado
  sem instalar nada: arquivo (`bsdtar`, `pacman -Qip`), dependências
  (`pacman -U --print`, uma simulação contra os bancos de dados de sincronização) e
  bibliotecas (cada `DT_NEEDED` de um programa incluído deve estar incluído, ser
  fornecido por uma dependência ou fazer parte do sistema base).
- **Sem `makepkg` nem `fakeroot`.** O pacote é escrito diretamente com `bsdtar`
  (`.PKGINFO`, `.MTREE`, proprietário `0:0`, lista de arquivos ordenada). Duas
  execuções dão os mesmos bytes; `SOURCE_DATE_EPOCH` é respeitado.
- **Sem shell.** Cada programa externo é iniciado com uma lista de argumentos,
  portanto nomes de arquivo com aspas ou espaços não quebram nada. Os contêineres
  `.deb` são lidos em Rust, `DT_NEEDED` diretamente do arquivo ELF.
- Instalar e desinstalar passam por `pkexec` (diálogo do Polkit). O programa nunca
  vê uma senha.
- Os `conffiles` de um `.deb` viram entradas `backup=`.

## Uso

    pkg_convert                         # GUI
    pkg_convert [-o DIR] [--with-sources] [--no-verify] FILE...

Requer: `libarchive` (`bsdtar`), `pacman`, `pkgfile` (banco de dados:
`sudo pkgfile -u`), `polkit`; para `.rpm`: `rpm-tools` e `cpio`.

## Compilação

Requer `git` e a cadeia de ferramentas do Rust (1.89 ou posterior: `sudo pacman -S rust`, ou `rustup` e depois `rustup default stable`).

    git clone https://github.com/hyalcin70/pkg_convert
    cd pkg_convert
    cargo build --release
    ./target/release/pkg_convert        # inicia a interface

Os testes chamam ferramentas externas (as indicadas em «Uso», além de `binutils`). Execução:

    cargo test

## Licença

Copyright (C) 2026 Hakan Yalçın. Licença: GNU GPLv3, veja `LICENSE`.
