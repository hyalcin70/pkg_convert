# pkg_convert (Rust)

[English](README.md) | [Deutsch](README.de.md) | [Français](README.fr.md) | [Español](README.es.md) | [Türkçe](README.tr.md) | [Português](README.pt.md)

Converts `.deb` and `.rpm` packages into installable **Arch Linux** packages
(`.pkg.tar.zst`). Rust port of the Qt/C++ version, with an `egui` GUI and a CLI.
Arch-based distributions only.

> **Alpha.** No warranty. License: GNU GPLv3, see `LICENSE`.

## Differences from the Qt version

- **No fake root, no root for the check.** The finished package is checked without
  installing anything: archive (`bsdtar`, `pacman -Qip`), dependencies
  (`pacman -U --print`, a dry run against the sync databases) and libraries
  (every `DT_NEEDED` of a shipped program must be shipped, provided by a
  dependency, or part of the base system).
- **No `makepkg`, no `fakeroot`.** The package is written directly with `bsdtar`
  (`.PKGINFO`, `.MTREE`, owner `0:0`, sorted file list). Two runs give the same bytes;
  `SOURCE_DATE_EPOCH` is honoured.
- **No shell.** Every external program is started with an argument list, so file
  names with quotes or spaces cannot break anything. `.deb` containers are read in Rust,
  `DT_NEEDED` is read from the ELF file directly.
- Install and uninstall go through `pkexec` (Polkit dialog). The program never sees a password.
- `conffiles` of a `.deb` become `backup=` entries.

## Usage

    pkg_convert                         # GUI
    pkg_convert [-o DIR] [--with-sources] [--no-verify] FILE...

Needs: `libarchive` (`bsdtar`), `pacman`, `pkgfile` (database: `sudo pkgfile -u`),
`polkit`; for `.rpm`: `rpm-tools` and `cpio`.

## Build

Needs `git` and a Rust toolchain.

    git clone https://github.com/hyalcin70/pkg_convert
    cd pkg_convert
    rustup default stable
    cargo build --release
    ./target/release/pkg_convert        # starts the GUI

`pkg_convert` needs Rust 1.89 or newer. Linux Mint 22.3 (Ubuntu 24.04) ships 1.75, Debian 13 ships 1.85 - `rustup default stable` provides a toolchain that is new enough. On Arch the `rust` package is new enough (`sudo pacman -S rust`); then skip the `rustup` line.

The tests call external tools (the ones listed under Usage, plus `binutils`). Run them with:

    cargo test

## License

Copyright (C) 2026 Hakan Yalçın. License: GNU GPLv3, see `LICENSE`.
