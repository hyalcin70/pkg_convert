//! Pruefung eines gebauten Pakets ohne Root, ohne Download und ohne
//! Installation (ersetzt den Fake-Root der Qt-Fassung).
//!
//! 1. Archiv: `bsdtar -t` und `pacman -Qip` muessen es lesen; `.PKGINFO` und
//!    `.MTREE` muessen vorhanden sein, es muss Nutzdateien geben.
//! 2. Abhaengigkeiten: `pacman -U --print` (Trockenlauf) muss die
//!    Abhaengigkeiten gegen die Sync-Datenbanken aufloesen koennen.
//! 3. ELF: jede `DT_NEEDED`-Soname eines mitgelieferten Programms muss im
//!    Paket liegen, vom System geliefert werden oder von einer
//!    eingetragenen Abhaengigkeit stammen.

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
    /// Nicht geprueft (Werkzeug fehlt).
    Skipped,
}

/// Ein uebersetzbarer Teil einer Pruefmeldung: Schluessel in `assets/lang/*.json`
/// plus Werte fuer `%1`, `%2`, ... Der englische `detail` bleibt fuer CLI und Logs.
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
    /// Uebersetzbare Fassung von `detail`; leer, wenn die Meldung nur
    /// Werkzeugausgabe ist.
    pub notes: Vec<Note>,
}

#[derive(Debug, Clone, Default)]
pub struct Report {
    pub checks: Vec<Check>,
    /// Pakete, die `pacman -U` zusaetzlich installieren wuerde.
    pub would_install: Vec<String>,
}

impl Report {
    pub fn passed(&self) -> bool {
        self.checks.iter().all(|c| c.status != Status::Fail)
    }
}

/// Zerlegt `bsdtar -tf` (ein Pfad pro Zeile) in Pfade ohne Verzeichnisse.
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
        // Auch eine Warnung zaehlt: sie weist auf ein unlesbares Feld hin.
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

/// Pruefung 3. `depends` sind die `depend =`-Eintraege des Pakets,
/// `staging` der Inhalt, aus dem das Paket gebaut wurde.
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
            // Eintrag `libfoo.so=N-64` in den Abhaengigkeiten?
            let by_spec = soname_spec(&soname, found.wide).is_some_and(|s| covered.contains(&s));
            if by_spec {
                continue;
            }
            // Sonst: liefert eine eingetragene Abhaengigkeit die Datei?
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
    fn listen_zerlegung() {
        let files = archive_files("a/\n.PKGINFO\nusr/bin/x\nusr/bin/has space\n");
        assert_eq!(files, [".PKGINFO", "usr/bin/x", "usr/bin/has space"]);
        assert_eq!(print_names("kt\ncowsay\n"), ["kt", "cowsay"]);
        assert!(print_names("error: failed\n:: unable\n").is_empty());
    }

    #[test]
    fn elf_pruefung_findet_fehlende_abhaengigkeit() {
        let dir = std::env::temp_dir().join(format!("pkgconv-vfy-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("usr/bin")).unwrap();
        // Ein echtes dynamisches Programm als Prueflinge.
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
        // Niemand liefert die Bibliothek -> Warnung mit dem Namen.
        let none = check_elf(&dir, &[], &Fake::default());
        assert_eq!(none.status, Status::Warn, "{none:?}");
        assert!(none.detail.contains(&sonames.names[0]));
        // Mit Eigentuemer in den Abhaengigkeiten -> in Ordnung.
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
    fn archiv_pruefung_lehnt_kaputte_datei_ab() {
        let path =
            std::env::temp_dir().join(format!("pkgconv-bad-{}.pkg.tar.zst", std::process::id()));
        std::fs::write(&path, "kein archiv").unwrap();
        let (check, _) = check_archive(&path);
        assert_eq!(check.status, Status::Fail);
        let _ = std::fs::remove_file(path);
    }
}

#[cfg(test)]
mod echte_pruefung {
    use super::*;
    use crate::core::deps::SystemRepo;

    /// Gegenprobe mit dem echten pacman/pkgfile: ein Programm, dessen Bibliothek
    /// niemand eintraegt, muss auffallen; mit der richtigen Abhaengigkeit nicht.
    #[test]
    fn programm_ohne_eingetragene_bibliothek_faellt_auf() {
        if !have_tool("pkgfile") || !have_tool("pacman") || !Path::new("/usr/bin/ls").exists() {
            return;
        }
        let dir = std::env::temp_dir().join(format!("pkgconv-neg-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("usr/bin")).unwrap();
        std::fs::copy("/usr/bin/ls", dir.join("usr/bin/lsx")).unwrap();
        let needed = elf::needed(&dir.join("usr/bin/lsx")).unwrap();
        let repo = SystemRepo::default();
        // `ls` braucht libcap und libc. libc ist Basis; libcap ist nicht eingetragen.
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
