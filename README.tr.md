# pkg_convert (Rust)

[English](README.md) | [Deutsch](README.de.md) | [Français](README.fr.md) | [Español](README.es.md) | [Türkçe](README.tr.md) | [Português](README.pt.md)

`.deb` ve `.rpm` paketlerini kurulabilir **Arch Linux** paketlerine
(`.pkg.tar.zst`) dönüştürür. Qt/C++ sürümünün Rust'a taşınmış hâlidir; `egui`
arayüzü ve komut satırı vardır. Yalnızca Arch tabanlı dağıtımlar içindir.

> **Alfa.** Garanti yoktur. Lisans: GNU GPLv3, bkz. `LICENSE`.

## Qt sürümünden farklar

- **Sahte root yok, denetim için root gerekmez.** Bitmiş paket hiçbir şey
  kurulmadan denetlenir: arşiv (`bsdtar`, `pacman -Qip`), bağımlılıklar
  (`pacman -U --print`, eşitleme veritabanlarına karşı bir deneme çalıştırması) ve
  kütüphaneler (pakete dahil bir programın her `DT_NEEDED` girdisi pakette
  bulunmalı, bir bağımlılık tarafından sağlanmalı ya da temel sistemin parçası
  olmalıdır).
- **`makepkg` yok, `fakeroot` yok.** Paket doğrudan `bsdtar` ile yazılır
  (`.PKGINFO`, `.MTREE`, sahip `0:0`, sıralı dosya listesi). İki çalıştırma aynı
  baytları üretir; `SOURCE_DATE_EPOCH` dikkate alınır.
- **Kabuk yok.** Her harici program bir argüman listesiyle başlatılır; bu yüzden
  tırnak veya boşluk içeren dosya adları hiçbir şeyi bozmaz. `.deb` kapsayıcıları
  Rust'ta okunur, `DT_NEEDED` doğrudan ELF dosyasından okunur.
- Kurma ve kaldırma `pkexec` (Polkit penceresi) üzerinden yapılır. Program hiçbir
  zaman parola görmez.
- Bir `.deb` paketinin `conffiles` girdileri `backup=` girdilerine dönüşür.

## Kullanım

    pkg_convert                         # GUI
    pkg_convert [-o DIR] [--with-sources] [--no-verify] FILE...

Gerekenler: `libarchive` (`bsdtar`), `pacman`, `pkgfile` (veritabanı:
`sudo pkgfile -u`), `polkit`; `.rpm` için: `rpm-tools` ve `cpio`.

## Derleme

    cargo build --release
    cargo test

## Lisans

Copyright (C) 2026 Hakan Yalçın. Lisans: GNU GPLv3, bkz. `LICENSE`.
