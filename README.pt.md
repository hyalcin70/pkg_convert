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

Requer `git` e uma cadeia de ferramentas do Rust.

    git clone https://github.com/hyalcin70/pkg_convert
    cd pkg_convert
    rustup default stable
    cargo build --release
    ./target/release/pkg_convert        # inicia a interface

`pkg_convert` requer Rust 1.89 ou posterior. O Linux Mint 22.3 (Ubuntu 24.04) inclui 1.75 e o Debian 13 inclui 1.85; `rustup default stable` fornece uma cadeia de ferramentas suficientemente nova. No Arch o pacote `rust` é suficientemente novo (`sudo pacman -S rust`); então a linha do `rustup` pode ser omitida.

Os testes chamam ferramentas externas (as indicadas em «Uso», além de `binutils`). Execução:

    cargo test

## Licença

Copyright (C) 2026 Hakan Yalçın. Licença: GNU GPLv3, veja `LICENSE`.
