//! Entpacken von `.deb` und `.rpm` in ein Staging-Verzeichnis.
//!
//! Alle Aufrufe laufen ohne Shell: ein Dateiname mit `'` oder `;` bricht
//! nichts mehr. Der `ar`-Container wird in Rust gelesen, so dass weder
//! `ar` noch `binutils` noetig sind.

use super::util::{pipe, run};
use std::fs;
use std::path::{Path, PathBuf};

/// Ein Mitglied eines `ar`-Archivs (`.deb`).
#[derive(Debug, PartialEq, Eq)]
pub struct ArMember {
    pub name: String,
    pub offset: usize,
    pub size: usize,
}

/// Liest die Mitgliederliste eines `ar`-Archivs aus dem Speicher.
pub fn ar_members(data: &[u8]) -> Result<Vec<ArMember>, String> {
    if data.len() < 8 || &data[..8] != b"!<arch>\n" {
        return Err("not an ar archive".to_string());
    }
    let mut members = Vec::new();
    let mut pos = 8usize;
    while pos + 60 <= data.len() {
        let header = &data[pos..pos + 60];
        if &header[58..60] != b"`\n" {
            return Err(format!("bad ar header at byte {pos}"));
        }
        let name = String::from_utf8_lossy(&header[0..16])
            .trim_end()
            .trim_end_matches('/')
            .to_string();
        let size: usize = String::from_utf8_lossy(&header[48..58])
            .trim()
            .parse()
            .map_err(|_| format!("bad ar size at byte {pos}"))?;
        let offset = pos + 60;
        if offset + size > data.len() {
            return Err(format!("ar member '{name}' is truncated"));
        }
        members.push(ArMember { name, offset, size });
        pos = offset + size + (size % 2);
    }
    Ok(members)
}

/// Nur die Metadaten eines `.deb` (`control`-Text), ohne die Nutzdaten zu
/// entpacken. Die Vorschau nach dem Auswaehlen einer Datei braucht nur das.
pub fn read_deb_control(deb: &Path, work: &Path) -> Result<String, String> {
    let data = fs::read(deb).map_err(|e| format!("{}: {e}", deb.display()))?;
    let members = ar_members(&data)?;
    let member = members
        .iter()
        .find(|m| m.name == "control.tar" || m.name.starts_with("control.tar."))
        .ok_or("no control.tar in deb")?;
    let file = work.join(&member.name);
    fs::write(&file, &data[member.offset..member.offset + member.size])
        .map_err(|e| e.to_string())?;
    let dir = work.join("control");
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    tar_extract(&file, &dir)?;
    fs::read_to_string(dir.join("control")).map_err(|e| format!("control: {e}"))
}

/// Zeilen der `conffiles`-Datei: je ein absoluter Pfad.
pub fn parse_conffiles(text: &str) -> Vec<String> {
    text.lines()
        .map(|l| l.trim().trim_start_matches('/'))
        .filter(|l| !l.is_empty())
        .map(str::to_string)
        .collect()
}

pub struct Unpacked {
    /// Inhalt des Pakets (`data.tar.*` bzw. cpio-Nutzlast).
    pub staging: PathBuf,
    /// Nur bei `.deb`: Text der `control`-Datei.
    pub control: Option<String>,
    /// Konfigurationsdateien des Fremdpakets (deb `conffiles`), ohne fuehrenden `/`.
    pub conffiles: Vec<String>,
}

fn tar_extract(archive: &Path, dest: &Path) -> Result<(), String> {
    let archive = archive.to_string_lossy().into_owned();
    let dest_text = dest.to_string_lossy().into_owned();
    let out = run(
        "bsdtar",
        &["-xpf", &archive, "-C", &dest_text, "--no-same-owner"],
    );
    if out.ok {
        Ok(())
    } else {
        Err(format!("bsdtar: {}", out.stderr.trim()))
    }
}

/// Entpackt ein `.deb`: `control.tar.*` wird gelesen, `data.tar.*` nach
/// `staging` extrahiert.
pub fn unpack_deb(deb: &Path, work: &Path, staging: &Path) -> Result<Unpacked, String> {
    let data = fs::read(deb).map_err(|e| format!("{}: {e}", deb.display()))?;
    let members = ar_members(&data)?;
    fs::create_dir_all(staging).map_err(|e| e.to_string())?;

    let find = |prefix: &str| {
        members
            .iter()
            .find(|m| m.name == prefix || m.name.starts_with(&format!("{prefix}.")))
    };
    let control_member = find("control.tar").ok_or("no control.tar in deb")?;
    let data_member = find("data.tar").ok_or("no data.tar in deb")?;

    let control_file = work.join(&control_member.name);
    fs::write(
        &control_file,
        &data[control_member.offset..control_member.offset + control_member.size],
    )
    .map_err(|e| e.to_string())?;
    let control_dir = work.join("control");
    fs::create_dir_all(&control_dir).map_err(|e| e.to_string())?;
    tar_extract(&control_file, &control_dir)?;
    let control =
        fs::read_to_string(control_dir.join("control")).map_err(|e| format!("control: {e}"))?;

    let data_file = work.join(&data_member.name);
    fs::write(
        &data_file,
        &data[data_member.offset..data_member.offset + data_member.size],
    )
    .map_err(|e| e.to_string())?;
    tar_extract(&data_file, staging)?;
    let _ = fs::remove_file(&data_file);
    let _ = fs::remove_file(&control_file);
    let conffiles = fs::read_to_string(control_dir.join("conffiles"))
        .map(|text| parse_conffiles(&text))
        .unwrap_or_default();
    Ok(Unpacked {
        staging: staging.to_path_buf(),
        control: Some(control),
        conffiles,
    })
}

/// Entpackt ein `.rpm` ueber `rpm2cpio` und `cpio`. `bsdtar` liest nicht jede
/// RPM-Kompression, `rpm2cpio` schon.
pub fn unpack_rpm(rpm: &Path, staging: &Path) -> Result<Unpacked, String> {
    fs::create_dir_all(staging).map_err(|e| e.to_string())?;
    let file = rpm.to_string_lossy().into_owned();
    pipe(
        ("rpm2cpio", &[&file]),
        ("cpio", &["-idm", "--quiet", "--no-absolute-filenames"]),
        Some(staging),
    )?;
    Ok(Unpacked {
        staging: staging.to_path_buf(),
        control: None,
        conffiles: Vec::new(),
    })
}

/// Hilfen fuer Tests in anderen Modulen.
#[cfg(test)]
pub mod tests_support {
    use std::path::Path;
    use std::process::Command;

    /// Schreibt ein winziges, gueltiges `.deb`. `false`, wenn `ar`/`tar` fehlen.
    pub fn write_mini_deb(target: &Path) -> bool {
        let dir = target.with_extension("build");
        let _ = std::fs::remove_dir_all(&dir);
        if std::fs::create_dir_all(dir.join("ctl")).is_err()
            || std::fs::create_dir_all(dir.join("data/usr/bin")).is_err()
        {
            return false;
        }
        let write = |p: std::path::PathBuf, text: &str| std::fs::write(p, text).is_ok();
        let good = write(dir.join("debian-binary"), "2.0\n")
            && write(
                dir.join("ctl/control"),
                "Package: mini\nVersion: 1.0\nArchitecture: all\nDescription: Mini\n",
            )
            && write(dir.join("data/usr/bin/mini"), "#!/bin/sh\n");
        if !good {
            return false;
        }
        let tar = |args: &[&str]| {
            Command::new("tar")
                .args(args)
                .status()
                .map(|s| s.success())
                .unwrap_or(false)
        };
        let d = dir.to_string_lossy().into_owned();
        let made = tar(&[
            "-czf",
            &format!("{d}/control.tar.gz"),
            "-C",
            &format!("{d}/ctl"),
            ".",
        ]) && tar(&[
            "-czf",
            &format!("{d}/data.tar.gz"),
            "-C",
            &format!("{d}/data"),
            ".",
        ]);
        if !made {
            return false;
        }
        let ok = Command::new("ar")
            .current_dir(&dir)
            .args([
                "rc",
                &target.to_string_lossy(),
                "debian-binary",
                "control.tar.gz",
                "data.tar.gz",
            ])
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        let _ = std::fs::remove_dir_all(&dir);
        ok
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ar(members: &[(&str, &[u8])]) -> Vec<u8> {
        let mut out = b"!<arch>\n".to_vec();
        for (name, body) in members {
            out.extend(
                format!(
                    "{:<16}{:<12}{:<6}{:<6}{:<8}{:<10}`\n",
                    format!("{name}/"),
                    0,
                    0,
                    0,
                    "100644",
                    body.len()
                )
                .as_bytes(),
            );
            out.extend(*body);
            if body.len() % 2 == 1 {
                out.push(b'\n');
            }
        }
        out
    }

    #[test]
    fn ar_mitglieder_mit_ungerader_laenge() {
        let data = ar(&[
            ("debian-binary", b"2.0\n"),
            ("control.tar.xz", b"abc"),
            ("data.tar.zst", b"xy"),
        ]);
        let members = ar_members(&data).unwrap();
        let names: Vec<_> = members.iter().map(|m| m.name.as_str()).collect();
        assert_eq!(names, ["debian-binary", "control.tar.xz", "data.tar.zst"]);
        assert_eq!(
            &data[members[1].offset..members[1].offset + members[1].size],
            b"abc"
        );
        assert_eq!(
            &data[members[2].offset..members[2].offset + members[2].size],
            b"xy"
        );
    }

    #[test]
    fn conffiles_werden_relativ() {
        assert_eq!(
            parse_conffiles("/etc/a.conf\n\n /etc/b/c.conf \n"),
            ["etc/a.conf", "etc/b/c.conf"]
        );
    }

    #[test]
    fn kein_ar_wird_abgelehnt() {
        assert!(ar_members(b"hello world").is_err());
        let mut data = ar(&[("a", b"abcdef")]);
        data.truncate(data.len() - 3);
        assert!(ar_members(&data).is_err());
    }
}
