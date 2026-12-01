//! Unpacking `.deb` and `.rpm` into a staging directory.
//!
//! All invocations run without a shell: a file name containing `'` or `;` no longer breaks
//! anything. The `ar` container is read in Rust, so neither
//! `ar` nor `binutils` is needed.

use super::util::{pipe, run};
use std::fs;
use std::path::{Path, PathBuf};

/// A member of an `ar` archive (`.deb`).
#[derive(Debug, PartialEq, Eq)]
pub struct ArMember {
    pub name: String,
    pub offset: usize,
    pub size: usize,
}

/// Reads the member list of an `ar` archive from memory.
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

/// Only the metadata of a `.deb` (`control` text), without unpacking the
/// payload. The preview after selecting a file needs only that.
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

/// Lines of the `conffiles` file: one absolute path each.
pub fn parse_conffiles(text: &str) -> Vec<String> {
    text.lines()
        .map(|l| l.trim().trim_start_matches('/'))
        .filter(|l| !l.is_empty())
        .map(str::to_string)
        .collect()
}

pub struct Unpacked {
    /// Contents of the package (`data.tar.*` or cpio payload).
    pub staging: PathBuf,
    /// `.deb` only: text of the `control` file.
    pub control: Option<String>,
    /// Configuration files of the foreign package (deb `conffiles`), without leading `/`.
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

/// Unpacks a `.deb`: `control.tar.*` is read, `data.tar.*` is extracted to
/// `staging`.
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

/// Unpacks a `.rpm` via `rpm2cpio` and `cpio`. `bsdtar` does not read every
/// RPM compression, `rpm2cpio` does.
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

/// Helpers for tests in other modules.
#[cfg(test)]
pub mod tests_support {
    use std::path::Path;
    use std::process::Command;

    /// Writes a tiny, valid `.deb`. `false` if `ar`/`tar` are missing.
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
    fn ar_members_with_odd_length() {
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
    fn conffiles_become_relative() {
        assert_eq!(
            parse_conffiles("/etc/a.conf\n\n /etc/b/c.conf \n"),
            ["etc/a.conf", "etc/b/c.conf"]
        );
    }

    #[test]
    fn non_ar_input_is_rejected() {
        assert!(ar_members(b"hello world").is_err());
        let mut data = ar(&[("a", b"abcdef")]);
        data.truncate(data.len() - 3);
        assert!(ar_members(&data).is_err());
    }
}
