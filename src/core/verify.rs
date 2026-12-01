//! Verification of a built package without root, without downloads and
//! without installation (replaces the fake root of the Qt version).
//!
//! 1. Archive: `bsdtar -t` and `pacman -Qip` must be able to read it; `.PKGINFO`
//!    and `.MTREE` must be present, and there must be payload files.
//! 2. Dependencies: `pacman -U --print` (dry run) must be able to resolve the
//!    dependencies against the sync databases.
//! 3. ELF: every `DT_NEEDED` soname of a shipped program must be in the
//!    package, be provided by the system, or come from a declared
//!    dependency.

use super::deps::{soname_path_regex, soname_spec, Repo};
use super::elf;
use super::util::{have_tool, run};
use std::collections::BTreeSet;
use std::path::Path;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Status {
    Ok,
    Warn,
    Fail,
    /// Not checked (tool missing).
    Skipped,
}

/// A translatable part of a check message: key in `assets/lang/*.json`
/// plus values for `%1`, `%2`, ... The English `detail` stays for CLI and logs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Note {
    pub key: &'static str,
    pub args: Vec<String>,
}

impl Note {
    fn new(key: &'static str, args: &[&str]) -> Note {
        Note {
            key,
            args: args.iter().map(|a| a.to_string()).collect(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct Check {
    pub name: &'static str,
    pub status: Status,
    pub detail: String,
    /// Translatable version of `detail`; empty if the message is only
    /// tool output.
    pub notes: Vec<Note>,
}

#[derive(Debug, Clone, Default)]
pub struct Report {
    pub checks: Vec<Check>,
    /// Packages that `pacman -U` would additionally install.
    pub would_install: Vec<String>,
}

impl Report {
    pub fn passed(&self) -> bool {
        self.checks.iter().all(|c| c.status != Status::Fail)
    }
}

/// Splits `bsdtar -tf` output (one path per line) into paths without directories.
pub fn archive_files(listing: &str) -> Vec<String> {
    listing
        .lines()
        .map(str::trim_end)
        .filter(|l| !l.is_empty() && !l.ends_with('/'))
        .map(str::to_string)
        .collect()
}

pub fn check_archive(pkg: &Path) -> (Check, Vec<String>) {
    let file = pkg.to_string_lossy().into_owned();
    let listing = run("bsdtar", &["-tf", &file]);
    if !listing.ok {
        return (
            Check {
                name: "archive",
                status: Status::Fail,
                detail: format!("bsdtar: {}", listing.stderr.trim()),
                notes: vec![Note::new("vToolError", &["bsdtar", listing.stderr.trim()])],
            },
            Vec::new(),
        );
    }
    let files = archive_files(&listing.stdout);
    let payload = files.iter().filter(|f| !f.starts_with('.')).count();
    let mut problems = Vec::new();
    let mut notes = Vec::new();
    for required in [".PKGINFO", ".MTREE"] {
        if !files.iter().any(|f| f == required) {
            problems.push(format!("{required} is missing"));
            notes.push(Note::new("vFileMissing", &[required]));
        }
    }
    if payload == 0 {
        problems.push("the package contains no files".to_string());
        notes.push(Note::new("vNoFiles", &[]));
    }
    if have_tool("pacman") {
        let info = run("pacman", &["-Qip", &file]);
        // A warning counts too: it points to an unreadable field.
        if !info.ok || info.stderr.to_lowercase().contains("warning") {
            problems.push(format!("pacman -Qip: {}", info.stderr.trim()));
            notes.push(Note::new(
                "vToolError",
                &["pacman -Qip", info.stderr.trim()],
            ));
        }
    }
    if problems.is_empty() {
        (
            Check {
                name: "archive",
                status: Status::Ok,
                detail: format!("{payload} files"),
                notes: vec![Note::new("vArchiveOk", &[&payload.to_string()])],
            },
            files,
        )
    } else {
        (
            Check {
                name: "archive",
                status: Status::Fail,
                detail: problems.join("; "),
                notes,
            },
            files,
        )
    }
}

/// Zeilen `pacman -U --print --print-format %n` -> Paketnamen.
pub fn print_names(stdout: &str) -> Vec<String> {
    stdout
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with("error") && !l.starts_with("::"))
        .map(str::to_string)
        .collect()
}

pub fn check_dependencies(pkg: &Path, own_name: &str) -> (Check, Vec<String>) {
    if !have_tool("pacman") {
        return (
            Check {
                name: "dependencies",
                status: Status::Skipped,
                detail: "pacman not found".to_string(),
                notes: vec![Note::new("vNoPacman", &[])],
            },
            Vec::new(),
        );
    }
    let file = pkg.to_string_lossy().into_owned();
    let out = run(
        "pacman",
        &[
            "-U",
            "--print",
            "--print-format",
            "%n",
            "--noconfirm",
            &file,
        ],
    );
    if out.ok {
        let names: Vec<String> = print_names(&out.stdout)
            .into_iter()
            .filter(|n| n != own_name)
            .collect();
        return (
            Check {
                name: "dependencies",
                status: Status::Ok,
                detail: if names.is_empty() {
                    "all satisfied".to_string()
                } else {
                    format!("would also install: {}", names.join(", "))
                },
                notes: vec![if names.is_empty() {
                    Note::new("vAllSatisfied", &[])
                } else {
                    Note::new("vWouldInstall", &[&names.join(", ")])
                }],
            },
            names,
        );
    }
    let text = format!("{}{}", out.stderr, out.stdout);
    let lines: Vec<&str> = text
        .lines()
        .filter(|l| l.contains("unable to satisfy") || l.contains("conflict"))
        .collect();
    let detail = if lines.is_empty() {
        text.lines().last().unwrap_or("pacman failed").to_string()
    } else {
        lines.join("; ")
    };
    (
        Check {
            name: "dependencies",
            status: Status::Fail,
            detail,
            notes: Vec::new(),
        },
        Vec::new(),
    )
}

/// Check 3. `depends` are the package's `depend =` entries,
/// `staging` is the content the package was built from.
pub fn check_elf(staging: &Path, depends: &[String], repo: &dyn Repo) -> Check {
    let files = super::deps::walk_files(staging);
    let shipped = super::deps::shipped_libs(&files);
    let covered: BTreeSet<String> = depends.iter().cloned().collect();
    let mut checked = 0usize;
    let mut missing: BTreeSet<String> = BTreeSet::new();
    for path in &files {
        if std::fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_symlink()) {
            continue;
        }
        if !elf::is_elf(path) {
            continue;
        }
        let Some(found) = elf::needed(path) else {
            continue;
        };
        checked += 1;
        for soname in found.names {
            if shipped.contains(&soname) {
                continue;
            }
            // Is there a `libfoo.so=N-64` entry in the dependencies?
            let by_spec = soname_spec(&soname, found.wide).is_some_and(|s| covered.contains(&s));
            if by_spec {
                continue;
            }
            // Otherwise: does a declared dependency provide the file?
            let owners = repo.file_owners(&soname_path_regex(&soname, found.wide));
            let by_package = owners.iter().any(|o| {
                let name = o.rsplit('/').next().unwrap_or(o);
                covered.contains(name)
            });
            // Basisbibliothek (glibc, gcc-libs): immer vorhanden, nie eingetragen.
            let base = owners.iter().any(|o| {
                let name = o.rsplit('/').next().unwrap_or(o);
                name == "glibc" || name == "gcc-libs"
            });
            if !by_package && !base {
                missing.insert(soname);
            }
        }
    }
    if checked == 0 {
        return Check {
            name: "elf",
            status: Status::Ok,
            detail: "no programs to check".to_string(),
            notes: vec![Note::new("vElfNone", &[])],
        };
    }
    if missing.is_empty() {
        Check {
            name: "elf",
            status: Status::Ok,
            detail: format!("{checked} programs, all libraries accounted for"),
            notes: vec![Note::new("vElfOk", &[&checked.to_string()])],
        }
    } else {
        Check {
            name: "elf",
            status: Status::Warn,
            detail: format!(
                "not provided by the package or its dependencies: {}",
                missing.iter().cloned().collect::<Vec<_>>().join(", ")
            ),
            notes: vec![Note::new(
                "vElfMissing",
                &[&missing.iter().cloned().collect::<Vec<_>>().join(", ")],
            )],
        }
    }
}

pub fn verify(
    pkg: &Path,
    own_name: &str,
    staging: &Path,
    depends: &[String],
    repo: &dyn Repo,
) -> Report {
    let mut report = Report::default();
    let (archive, _) = check_archive(pkg);
    let archive_ok = archive.status != Status::Fail;
    report.checks.push(archive);
    if archive_ok {
        let (deps, names) = check_dependencies(pkg, own_name);
        report.would_install = names;
        report.checks.push(deps);
    }
    report.checks.push(check_elf(staging, depends, repo));
    report
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    #[derive(Default)]
    struct Fake(HashMap<String, Vec<String>>);
    impl Repo for Fake {
        fn provider(&self, _t: &str) -> Option<String> {
            None
        }
        fn file_owners(&self, regex: &str) -> Vec<String> {
            self.0.get(regex).cloned().unwrap_or_default()
        }
        fn is_installed(&self, _n: &str) -> bool {
            false
        }
    }

    #[test]
    fn listing_is_split() {
        let files = archive_files("a/\n.PKGINFO\nusr/bin/x\nusr/bin/has space\n");
        assert_eq!(files, [".PKGINFO", "usr/bin/x", "usr/bin/has space"]);
        assert_eq!(print_names("kt\ncowsay\n"), ["kt", "cowsay"]);
        assert!(print_names("error: failed\n:: unable\n").is_empty());
    }

    #[test]
    fn elf_check_finds_missing_dependency() {
        let dir = std::env::temp_dir().join(format!("pkgconv-vfy-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("usr/bin")).unwrap();
        // A real dynamic program as the test subject.
        let Some(real) = ["/usr/bin/true", "/bin/true"]
            .iter()
            .find(|p| std::path::Path::new(p).exists())
        else {
            return;
        };
        std::fs::copy(real, dir.join("usr/bin/prog")).unwrap();
        let sonames = elf::needed(&dir.join("usr/bin/prog")).unwrap();
        if sonames.names.is_empty() {
            return;
        }
        // Nobody provides the library -> warning with the name.
        let none = check_elf(&dir, &[], &Fake::default());
        assert_eq!(none.status, Status::Warn, "{none:?}");
        assert!(none.detail.contains(&sonames.names[0]));
        // With the owner in the dependencies -> OK.
        let mut owned = Fake::default();
        for name in &sonames.names {
            owned.0.insert(
                soname_path_regex(name, sonames.wide),
                vec!["extra/provider".into()],
            );
        }
        let ok = check_elf(&dir, &["provider".to_string()], &owned);
        assert_eq!(ok.status, Status::Ok, "{ok:?}");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn archive_check_rejects_corrupt_file() {
        let path =
            std::env::temp_dir().join(format!("pkgconv-bad-{}.pkg.tar.zst", std::process::id()));
        std::fs::write(&path, "not an archive").unwrap();
        let (check, _) = check_archive(&path);
        assert_eq!(check.status, Status::Fail);
        let _ = std::fs::remove_file(path);
    }
}

#[cfg(test)]
mod real_check {
    use super::*;
    use crate::core::deps::SystemRepo;

    /// Cross-check with the real pacman/pkgfile: a program whose library
    /// nobody declares must be flagged; with the right dependency it must not.
    #[test]
    fn program_without_declared_library_is_flagged() {
        if !have_tool("pkgfile") || !have_tool("pacman") || !Path::new("/usr/bin/ls").exists() {
            return;
        }
        let dir = std::env::temp_dir().join(format!("pkgconv-neg-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("usr/bin")).unwrap();
        std::fs::copy("/usr/bin/ls", dir.join("usr/bin/lsx")).unwrap();
        let needed = elf::needed(&dir.join("usr/bin/lsx")).unwrap();
        let repo = SystemRepo::default();
        // `ls` needs libcap and libc. libc is base; libcap is not declared.
        let without = check_elf(&dir, &[], &repo);
        let with_cap = check_elf(&dir, &["libcap".to_string()], &repo);
        if needed.names.iter().any(|n| n.starts_with("libcap.so")) {
            assert_eq!(without.status, Status::Warn, "{without:?}");
            assert!(without.detail.contains("libcap.so"), "{without:?}");
            assert_eq!(with_cap.status, Status::Ok, "{with_cap:?}");
        }
        let _ = std::fs::remove_dir_all(dir);
    }
}
