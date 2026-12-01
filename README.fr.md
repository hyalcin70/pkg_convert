# pkg_convert (Rust)

[English](README.md) | [Deutsch](README.de.md) | [Français](README.fr.md) | [Español](README.es.md) | [Türkçe](README.tr.md) | [Português](README.pt.md)

Convertit les paquets `.deb` et `.rpm` en paquets **Arch Linux** installables
(`.pkg.tar.zst`). Portage en Rust de la version Qt/C++, avec une interface `egui`
et une ligne de commande. Uniquement pour les distributions basées sur Arch.

> **Alpha.** Aucune garantie. Licence : GNU GPLv3, voir `LICENSE`.

## Différences avec la version Qt

- **Pas de fake root, pas de root pour la vérification.** Le paquet terminé est
  vérifié sans rien installer : archive (`bsdtar`, `pacman -Qip`), dépendances
  (`pacman -U --print`, une simulation sur les bases de synchronisation) et
  bibliothèques (chaque `DT_NEEDED` d'un programme livré doit être livré, fourni par
  une dépendance ou faire partie du système de base).
- **Ni `makepkg`, ni `fakeroot`.** Le paquet est écrit directement avec `bsdtar`
  (`.PKGINFO`, `.MTREE`, propriétaire `0:0`, liste de fichiers triée). Deux
  exécutions donnent les mêmes octets ; `SOURCE_DATE_EPOCH` est pris en compte.
- **Pas de shell.** Chaque programme externe est lancé avec une liste d'arguments :
  des noms de fichiers contenant des guillemets ou des espaces ne cassent rien. Les
  conteneurs `.deb` sont lus en Rust, `DT_NEEDED` directement dans le fichier ELF.
- L'installation et la suppression passent par `pkexec` (boîte de dialogue Polkit).
  Le programme ne voit jamais de mot de passe.
- Les `conffiles` d'un `.deb` deviennent des entrées `backup=`.

## Utilisation

    pkg_convert                         # GUI
    pkg_convert [-o DIR] [--with-sources] [--no-verify] FILE...

Nécessite : `libarchive` (`bsdtar`), `pacman`, `pkgfile` (base de données :
`sudo pkgfile -u`), `polkit` ; pour `.rpm` : `rpm-tools` et `cpio`.

## Compilation

Nécessite `git` et une chaîne d'outils Rust.

    git clone https://github.com/hyalcin70/pkg_convert
    cd pkg_convert
    rustup default stable
    cargo build --release
    ./target/release/pkg_convert        # lance l'interface

`pkg_convert` nécessite Rust 1.89 ou plus récent. Linux Mint 22.3 (Ubuntu 24.04) fournit 1.75 et Debian 13 fournit 1.85 ; `rustup default stable` apporte une chaîne d'outils assez récente. Sous Arch, le paquet `rust` est assez récent (`sudo pacman -S rust`) ; la ligne `rustup` est alors inutile.

Les tests appellent des outils externes (ceux indiqués sous « Utilisation », plus `binutils`). Lancement :

    cargo test

## Licence

Copyright (C) 2026 Hakan Yalçın. Licence : GNU GPLv3, voir `LICENSE`.
