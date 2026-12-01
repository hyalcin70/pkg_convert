# pkg_convert (Rust)

[English](README.md) | [Deutsch](README.de.md) | [Français](README.fr.md) | [Español](README.es.md) | [Türkçe](README.tr.md) | [Português](README.pt.md)

Wandelt `.deb`- und `.rpm`-Pakete in installierbare **Arch-Linux**-Pakete
(`.pkg.tar.zst`) um. Rust-Portierung der Qt/C++-Fassung, mit einer `egui`-Oberfläche
und einer Kommandozeile. Nur für Arch-basierte Distributionen.

> **Alpha.** Keine Gewährleistung. Lizenz: GNU GPLv3, siehe `LICENSE`.

## Unterschiede zur Qt-Fassung

- **Kein Fake Root, kein Root für die Prüfung.** Das fertige Paket wird geprüft,
  ohne etwas zu installieren: Archiv (`bsdtar`, `pacman -Qip`), Abhängigkeiten
  (`pacman -U --print`, ein Trockenlauf gegen die Sync-Datenbanken) und Bibliotheken
  (jede `DT_NEEDED`-Bibliothek eines mitgelieferten Programms muss mitgeliefert,
  von einer Abhängigkeit bereitgestellt oder Teil des Basissystems sein).
- **Kein `makepkg`, kein `fakeroot`.** Das Paket wird direkt mit `bsdtar` geschrieben
  (`.PKGINFO`, `.MTREE`, Besitzer `0:0`, sortierte Dateiliste). Zwei Läufe ergeben
  dieselben Bytes; `SOURCE_DATE_EPOCH` wird beachtet.
- **Keine Shell.** Jedes externe Programm wird mit einer Argumentliste gestartet,
  deshalb können Dateinamen mit Anführungszeichen oder Leerzeichen nichts kaputt
  machen. `.deb`-Container werden in Rust gelesen, `DT_NEEDED` direkt aus der
  ELF-Datei.
- Installieren und Entfernen laufen über `pkexec` (Polkit-Dialog). Das Programm
  sieht nie ein Passwort.
- `conffiles` eines `.deb` werden zu `backup=`-Einträgen.

## Benutzung

    pkg_convert                         # GUI
    pkg_convert [-o DIR] [--with-sources] [--no-verify] FILE...

Benötigt: `libarchive` (`bsdtar`), `pacman`, `pkgfile` (Datenbank: `sudo pkgfile -u`),
`polkit`; für `.rpm`: `rpm-tools` und `cpio`.

## Bauen

Benötigt `git` und eine Rust-Werkzeugkette.

    git clone https://github.com/hyalcin70/pkg_convert
    cd pkg_convert
    rustup default stable
    cargo build --release
    ./target/release/pkg_convert        # startet die Oberfläche

`pkg_convert` braucht Rust 1.89 oder neuer. Linux Mint 22.3 (Ubuntu 24.04) liefert 1.75, Debian 13 liefert 1.85 - `rustup default stable` sorgt für eine ausreichend neue Toolchain. Unter Arch ist das Paket `rust` neu genug (`sudo pacman -S rust`); dann entfällt die `rustup`-Zeile.

Die Tests rufen externe Werkzeuge auf (die unter „Benutzung“ genannten, dazu `binutils`). Aufruf:

    cargo test

## Lizenz

Copyright (C) 2026 Hakan Yalçın. Lizenz: GNU GPLv3, siehe `LICENSE`.
