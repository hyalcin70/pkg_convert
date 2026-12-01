# pkg_convert (Rust)

[English](README.md) | [Deutsch](README.de.md) | [Français](README.fr.md) | [Español](README.es.md) | [Türkçe](README.tr.md) | [Português](README.pt.md)

Convierte paquetes `.deb` y `.rpm` en paquetes instalables de **Arch Linux**
(`.pkg.tar.zst`). Port a Rust de la versión Qt/C++, con una interfaz `egui` y una
línea de comandos. Solo para distribuciones basadas en Arch.

> **Alfa.** Sin garantía. Licencia: GNU GPLv3, véase `LICENSE`.

## Diferencias con la versión Qt

- **Sin fake root, sin root para la comprobación.** El paquete terminado se
  comprueba sin instalar nada: archivo (`bsdtar`, `pacman -Qip`), dependencias
  (`pacman -U --print`, una simulación contra las bases de datos de sincronización)
  y bibliotecas (cada `DT_NEEDED` de un programa incluido debe estar incluido, ser
  aportado por una dependencia o formar parte del sistema base).
- **Sin `makepkg` ni `fakeroot`.** El paquete se escribe directamente con `bsdtar`
  (`.PKGINFO`, `.MTREE`, propietario `0:0`, lista de archivos ordenada). Dos
  ejecuciones dan los mismos bytes; se respeta `SOURCE_DATE_EPOCH`.
- **Sin shell.** Cada programa externo se inicia con una lista de argumentos, así
  que los nombres de archivo con comillas o espacios no rompen nada. Los
  contenedores `.deb` se leen en Rust, `DT_NEEDED` directamente del archivo ELF.
- Instalar y desinstalar pasan por `pkexec` (diálogo de Polkit). El programa nunca
  ve una contraseña.
- Los `conffiles` de un `.deb` se convierten en entradas `backup=`.

## Uso

    pkg_convert                         # GUI
    pkg_convert [-o DIR] [--with-sources] [--no-verify] FILE...

Requiere: `libarchive` (`bsdtar`), `pacman`, `pkgfile` (base de datos:
`sudo pkgfile -u`), `polkit`; para `.rpm`: `rpm-tools` y `cpio`.

## Compilación

Requiere `git` y una cadena de herramientas de Rust.

    git clone https://github.com/hyalcin70/pkg_convert
    cd pkg_convert
    rustup default stable
    cargo build --release
    ./target/release/pkg_convert        # inicia la interfaz

`pkg_convert` requiere Rust 1.89 o posterior. Linux Mint 22.3 (Ubuntu 24.04) incluye 1.75 y Debian 13 incluye 1.85; `rustup default stable` proporciona una cadena de herramientas suficientemente nueva. En Arch el paquete `rust` es suficientemente nuevo (`sudo pacman -S rust`); entonces se omite la línea de `rustup`.

Las pruebas llaman a herramientas externas (las indicadas en «Uso», además de `binutils`). Ejecución:

    cargo test

## Licencia

Copyright (C) 2026 Hakan Yalçın. Licencia: GNU GPLv3, véase `LICENSE`.
