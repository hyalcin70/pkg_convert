//! Abhaengigkeiten: aus den ELF-Dateien (DT_NEEDED) und aus den Metadaten
//! des Fremdpakets auf Arch-Abhaengigkeiten abbilden.
//!
//! Regeln:
//! * Eine Soname wird zuerst als `libfoo.so=N-64` gegen die `provides` der
//!   Sync-Datenbanken geprueft (so schreibt makepkg seine Abhaengigkeiten).
//!   Das Paket traegt dann die Soname als `depend`, nicht einen Paketnamen:
//!   pacman prueft die ABI, und eine Umbenennung des Pakets schadet nicht.
//! * Ohne passenden `provides` entscheidet der exakte Dateipfad
//!   (`/usr/lib/<soname>`) per `pkgfile`; dann steht der Paketname im `depend`.
//! * Was sich nicht aufloesen laesst, steht nur im Bericht, **nie** im
//!   `.PKGINFO`: pacman wuerde die Installation sonst verweigern.

use super::elf;
use super::meta::{Format, Meta};
use super::util::{have_tool, run};
use serde::Deserialize;
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::Path;

/// Namenstabellen (`assets/dep_names.json`).
#[derive(Debug, Default, Deserialize)]
pub struct Tables {
    #[serde(default)]
    pub common: BTreeMap<String, String>,
    #[serde(default)]
    pub deb: BTreeMap<String, String>,
    #[serde(default)]
    pub rpm: BTreeMap<String, String>,
    /// Fremde Pakete ohne Arch-Gegenstueck (werden still ignoriert).
    #[serde(default)]
    pub no_equivalent: Vec<String>,
}

impl Tables {
    pub fn builtin() -> Self {
        serde_json::from_str(include_str!("../../assets/dep_names.json")).unwrap_or_default()
    }

    fn lookup(&self, format: Format, name: &str) -> Option<&String> {
        let specific = match format {
            Format::Deb => &self.deb,
            Format::Rpm => &self.rpm,
        };
        specific.get(name).or_else(|| self.common.get(name))
    }
}

/// Fragen an die Paketdatenbanken. Als Trait, damit die Logik ohne System
/// testbar ist.
pub trait Repo {
    /// Name des Pakets, das `target` (Paketname oder `provides`) liefert.
    fn provider(&self, target: &str) -> Option<String>;
    /// Pakete (`repo/name`), die genau diese Datei enthalten (Regex auf den Pfad).
    fn file_owners(&self, path_regex: &str) -> Vec<String>;
    fn is_installed(&self, name: &str) -> bool;
}

/// Echte Abfragen ueber `pacman` und `pkgfile` (mit Zwischenspeicher).
#[derive(Default)]
pub struct SystemRepo {
    providers: RefCell<HashMap<String, Option<String>>>,
    owners: RefCell<HashMap<String, Vec<String>>>,
    installed: RefCell<HashMap<String, bool>>,
}

impl Repo for SystemRepo {
    fn provider(&self, target: &str) -> Option<String> {
        if let Some(hit) = self.providers.borrow().get(target) {
            return hit.clone();
        }
        let out = run(
            "pacman",
            &["-Sddp", "--print-format", "%n", "--noconfirm", target],
        );
        let value = if out.ok {
            out.stdout
                .lines()
                .map(str::trim)
                .find(|l| !l.is_empty())
                .map(str::to_string)
        } else {
            None
        };
        self.providers
            .borrow_mut()
            .insert(target.to_string(), value.clone());
        value
    }

    fn file_owners(&self, path_regex: &str) -> Vec<String> {
        if !have_tool("pkgfile") {
            return Vec::new();
        }
        if let Some(hit) = self.owners.borrow().get(path_regex) {
            return hit.clone();
        }
        let out = run("pkgfile", &["-r", path_regex]);
        let list: Vec<String> = out
            .stdout
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .map(str::to_string)
            .collect();
        self.owners
            .borrow_mut()
            .insert(path_regex.to_string(), list.clone());
        list
    }

    fn is_installed(&self, name: &str) -> bool {
        if let Some(hit) = self.installed.borrow().get(name) {
            return *hit;
        }
        let value = run("pacman", &["-Qq", name]).ok;
        self.installed.borrow_mut().insert(name.to_string(), value);
        value
    }
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Dep {
    /// Eintrag fuer `depend =` im `.PKGINFO`.
    pub spec: String,
    /// Paket, das ihn erfuellt (zur Anzeige und fuer `--asdeps`).
    pub package: String,
}

impl Dep {
    pub fn label(&self) -> String {
        if self.spec == self.package {
            self.package.clone()
        } else {
            format!("{} ({})", self.spec, self.package)
        }
    }
}

#[derive(Debug, Default)]
pub struct Resolution {
    pub depends: Vec<Dep>,
    /// Sonamen, die kein Repo-Paket liefert (exakte Version fehlt).
    pub unresolved_libs: Vec<String>,
    /// Fremde Paketnamen ohne Arch-Gegenstueck, die keine Bibliothek sind.
    pub extra_packages: Vec<String>,
}

/// Basispakete, die jede Arch-Installation hat und die nie in `depends` stehen.
const BASE_PACKAGES: [&str; 2] = ["glibc", "gcc-libs"];

fn is_base(package: &str) -> bool {
    BASE_PACKAGES.contains(&package)
}

/// `libfoo.so.1` -> `libfoo.so=1-64`. Ohne Versionssuffix gibt es keinen
/// `provides`-Eintrag (`None`).
pub fn soname_spec(soname: &str, wide: bool) -> Option<String> {
    let (base, version) = soname.split_once(".so.")?;
    if base.is_empty() || version.is_empty() {
        return None;
    }
    Some(format!(
        "{base}.so={version}-{}",
        if wide { 64 } else { 32 }
    ))
}

/// Regex fuer pkgfile: genau diese Datei im Standard-Bibliotheksordner.
/// `lib32`-Pakete gehoeren nur zu 32-Bit-Binaries.
pub fn soname_path_regex(soname: &str, wide: bool) -> String {
    let mut escaped = String::new();
    for c in soname.chars() {
        if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
            escaped.push(c);
        } else {
            escaped.push('\\');
            escaped.push(c);
        }
    }
    format!("^/usr/{}/{escaped}$", if wide { "lib" } else { "lib32" })
}

/// Vergleichszahl: wie gut passt ein Paketname zu einer Soname?
fn name_score(package: &str, soname: &str) -> i32 {
    fn norm(text: &str) -> String {
        let mut s = text.to_string();
        if let Some(i) = s.find(".so") {
            s.truncate(i);
        }
        if s.starts_with("lib") && s.len() > 4 {
            s = s[3..].to_string();
        }
        s.to_lowercase()
            .chars()
            .filter(|c| c.is_ascii_alphanumeric())
            .collect()
    }
    fn tokens(text: &str) -> Vec<String> {
        let mut s = text.to_string();
        if let Some(i) = s.find(".so") {
            s.truncate(i);
        }
        if s.starts_with("lib") && s.len() > 4 {
            s = s[3..].to_string();
        }
        s.to_lowercase()
            .split(|c: char| !c.is_ascii_alphanumeric())
            .filter(|t| !t.is_empty())
            .map(str::to_string)
            .collect()
    }
    let (p, l) = (norm(package), norm(soname));
    if p.is_empty() || l.is_empty() {
        return 0;
    }
    let mut score = 0;
    if p == l {
        score += 1000;
    } else if p.contains(&l) {
        score += 500;
    } else if l.contains(&p) {
        score += 300;
    }
    let package_tokens = tokens(package);
    score += tokens(soname)
        .iter()
        .filter(|t| package_tokens.contains(t))
        .count() as i32
        * 100;
    score
}

fn repo_rank(repo: &str) -> i32 {
    match repo {
        "core" | "cachyos-core-v3" | "cachyos-core-v4" => 0,
        "extra" | "cachyos-extra-v3" | "cachyos-extra-v4" => 1,
        "multilib" => 2,
        _ => 3,
    }
}

/// Waehlt aus `repo/name`-Zeilen den besten Eigentuemer. Gleichstand:
/// bereits installiertes Paket, dann Repo-Rang, dann Name.
fn best_owner(owners: &[String], soname: &str, repo: &dyn Repo) -> Option<String> {
    owners
        .iter()
        .filter_map(|line| {
            let (repo_name, name) = line.split_once('/')?;
            if name.starts_with("lib32-") {
                return None;
            }
            Some((repo_name.to_string(), name.to_string()))
        })
        .max_by(|(ra, na), (rb, nb)| {
            let a = (
                name_score(na, soname),
                repo.is_installed(na),
                -repo_rank(ra),
                std::cmp::Reverse(na.clone()),
            );
            let b = (
                name_score(nb, soname),
                repo.is_installed(nb),
                -repo_rank(rb),
                std::cmp::Reverse(nb.clone()),
            );
            a.cmp(&b)
        })
        .map(|(_, name)| name)
}

/// Eine Soname ist in keinem Repository zu finden.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unresolved;

/// Eine Soname aufloesen. `Ok(None)` = Basispaket (ignorieren),
/// `Err(Unresolved)` = nicht aufloesbar.
pub fn resolve_soname(
    soname: &str,
    wide: bool,
    repo: &dyn Repo,
) -> Result<Option<Dep>, Unresolved> {
    let spec = soname_spec(soname, wide);
    let provided = spec.as_ref().and_then(|s| repo.provider(s));
    let owners = repo.file_owners(&soname_path_regex(soname, wide));
    let owner = best_owner(&owners, soname, repo);

    if let Some(spec) = spec.filter(|_| provided.is_some()) {
        // `provides` stimmt: die Soname ist der Eintrag, das Paket nur Anzeige.
        let package = owner.or(provided).unwrap_or_default();
        if is_base(&package) {
            return Ok(None);
        }
        return Ok(Some(Dep { spec, package }));
    }
    match owner {
        Some(package) if is_base(&package) => Ok(None),
        Some(package) => Ok(Some(Dep {
            spec: package.clone(),
            package,
        })),
        None => Err(Unresolved),
    }
}

/// Alle echten Dateien (und Symlinks) unterhalb von `root`.
pub fn walk_files(root: &Path) -> Vec<std::path::PathBuf> {
    let mut out = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let Ok(file_type) = entry.file_type() else {
                continue;
            };
            if file_type.is_dir() {
                stack.push(path);
            } else if file_type.is_file() || file_type.is_symlink() {
                out.push(path);
            }
        }
    }
    out.sort();
    out
}

/// Namen der mitgelieferten Bibliotheken (`*.so*`); sie sind keine externe
/// Abhaengigkeit.
pub fn shipped_libs(files: &[std::path::PathBuf]) -> BTreeSet<String> {
    files
        .iter()
        .filter_map(|p| p.file_name()?.to_str().map(str::to_string))
        .filter(|n| n.contains(".so"))
        .collect()
}

/// Fremde Abhaengigkeiten aus den Metadaten in Einzelnamen zerlegen.
/// Rueckgabe: (Sonamen, Paketnamen).
pub fn split_foreign(raw: &str, format: Format) -> (Vec<String>, Vec<String>) {
    let items: Vec<&str> = match format {
        Format::Deb => raw.split(',').collect(),
        Format::Rpm => raw.lines().collect(),
    };
    let mut sonames = Vec::new();
    let mut names = Vec::new();
    for item in items {
        let item = item.trim();
        if item.is_empty() {
            continue;
        }
        if format == Format::Rpm
            && (item.starts_with("rpmlib")
                || item.starts_with("rtld(")
                || item.starts_with('/')
                || item.starts_with("config("))
        {
            continue;
        }
        // RPM-Boolesche Ausdruecke `(a or b)` und Debian-Alternativen `a | b`.
        let inner = item.trim_start_matches('(').trim_end_matches(')');
        for alternative in inner.split(" or ").flat_map(|a| a.split('|')) {
            let mut alt = alternative.trim();
            // Erst Version/Architektur-Klammern abschneiden, dann den ersten Token.
            if let Some(i) = alt.find(['<', '>', '=', '!', '[', '(']) {
                alt = alt[..i].trim();
            }
            let alt = alt.split_whitespace().next().unwrap_or("");
            let alt = if format == Format::Deb {
                alt.split(':').next().unwrap_or("")
            } else {
                alt
            };
            if alt.is_empty() {
                continue;
            }
            if alt.contains(".so") {
                sonames.push(alt.to_string());
            } else {
                names.push(alt.to_string());
            }
        }
    }
    (sonames, names)
}

/// Gesamtanalyse.
pub fn analyse(
    staging: &Path,
    meta: &Meta,
    package_name: &str,
    format: Format,
    tables: &Tables,
    repo: &dyn Repo,
) -> Resolution {
    let files = walk_files(staging);
    let shipped = shipped_libs(&files);
    let mut result = Resolution::default();
    let mut specs: BTreeSet<String> = BTreeSet::new();
    let mut unresolved: BTreeSet<String> = BTreeSet::new();

    let mut add = |dep: Dep, result: &mut Resolution| {
        if specs.insert(dep.spec.clone()) {
            result.depends.push(dep);
        }
    };

    // 1. ELF-Dateien lesen (Symlinks nicht doppelt zaehlen).
    let mut needed: BTreeMap<(String, bool), ()> = BTreeMap::new();
    for path in &files {
        let is_link = std::fs::symlink_metadata(path)
            .map(|m| m.file_type().is_symlink())
            .unwrap_or(true);
        if is_link || !elf::is_elf(path) {
            continue;
        }
        if let Some(found) = elf::needed(path) {
            for name in found.names {
                needed.insert((name, found.wide), ());
            }
        }
    }
    for ((soname, wide), _) in needed {
        if shipped.contains(&soname) {
            continue;
        }
        match resolve_soname(&soname, wide, repo) {
            Ok(Some(dep)) => add(dep, &mut result),
            Ok(None) => {}
            Err(Unresolved) => {
                unresolved.insert(soname);
            }
        }
    }

    // 2. Metadaten: Bibliotheken, die erst zur Laufzeit per dlopen geladen
    //    werden, stehen nicht in DT_NEEDED, wohl aber in den Abhaengigkeiten.
    let (foreign_sonames, foreign_names) = split_foreign(&meta.depends_raw, format);
    for raw in foreign_sonames {
        // `libfoo.so.1()(64bit)` -> `libfoo.so.1`
        let soname = raw.split('(').next().unwrap_or(&raw).to_string();
        if soname.is_empty() || shipped.contains(&soname) {
            continue;
        }
        match resolve_soname(&soname, true, repo) {
            Ok(Some(dep)) => add(dep, &mut result),
            Ok(None) => {}
            Err(Unresolved) => {
                unresolved.insert(soname);
            }
        }
    }
    let mut extra: BTreeSet<String> = BTreeSet::new();
    for name in foreign_names {
        if name == package_name || tables.no_equivalent.contains(&name) {
            continue;
        }
        let mapped = tables
            .lookup(format, &name)
            .cloned()
            .unwrap_or_else(|| name.to_lowercase());
        if mapped.is_empty() || is_base(&mapped) {
            continue;
        }
        if let Some(package) = repo.provider(&mapped) {
            if !is_base(&package) {
                add(
                    Dep {
                        spec: package.clone(),
                        package,
                    },
                    &mut result,
                );
            }
            continue;
        }
        // Bibliothekspakete deckt der ELF-Scan ab; alles andere ist ein
        // Zusatzpaket (`*-data`, Schriften, ...), das der Anwender kennen muss.
        if !name.starts_with("lib") {
            extra.insert(name);
        }
    }
    result.depends.sort();
    result.unresolved_libs = unresolved.into_iter().collect();
    result.extra_packages = extra.into_iter().collect();
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct Fake {
        provides: HashMap<String, String>,
        owners: HashMap<String, Vec<String>>,
        installed: Vec<String>,
    }

    impl Repo for Fake {
        fn provider(&self, target: &str) -> Option<String> {
            self.provides.get(target).cloned()
        }
        fn file_owners(&self, regex: &str) -> Vec<String> {
            self.owners.get(regex).cloned().unwrap_or_default()
        }
        fn is_installed(&self, name: &str) -> bool {
            self.installed.iter().any(|n| n == name)
        }
    }

    #[test]
    fn soname_zu_provides_eintrag() {
        assert_eq!(
            soname_spec("libz.so.1", true).as_deref(),
            Some("libz.so=1-64")
        );
        assert_eq!(
            soname_spec("libstdc++.so.6", true).as_deref(),
            Some("libstdc++.so=6-64")
        );
        assert_eq!(
            soname_spec("libfoo.so.1.2", false).as_deref(),
            Some("libfoo.so=1.2-32")
        );
        assert_eq!(soname_spec("libGL.so", true), None);
    }

    #[test]
    fn pfad_regex_ist_exakt_und_maskiert() {
        assert_eq!(
            soname_path_regex("libstdc++.so.6", true),
            "^/usr/lib/libstdc\\+\\+\\.so\\.6$"
        );
        assert!(soname_path_regex("libz.so.1", false).contains("lib32"));
    }

    #[test]
    fn provides_gewinnt_und_traegt_die_soname() {
        let mut repo = Fake::default();
        repo.provides
            .insert("libz.so=1-64".into(), "zlib-ng-compat".into());
        repo.owners.insert(
            soname_path_regex("libz.so.1", true),
            vec!["extra/zlib-ng-compat".into(), "core/zlib".into()],
        );
        let dep = resolve_soname("libz.so.1", true, &repo).unwrap().unwrap();
        assert_eq!(dep.spec, "libz.so=1-64");
        // Name passt zu beiden gleich gut; Repo-Rang entscheidet (core vor extra).
        assert_eq!(dep.package, "zlib");
    }

    #[test]
    fn installiertes_paket_gewinnt_bei_gleichem_rang() {
        let mut repo = Fake::default();
        repo.installed.push("zlib-ng-compat".into());
        repo.provides
            .insert("libz.so=1-64".into(), "zlib-ng-compat".into());
        repo.owners.insert(
            soname_path_regex("libz.so.1", true),
            vec!["extra/zlib".into(), "extra/zlib-ng-compat".into()],
        );
        let dep = resolve_soname("libz.so.1", true, &repo).unwrap().unwrap();
        // `zlib` und `libz` zaehlen beim Namensabgleich nicht als gleich (Score 0
        // fuer beide), also entscheidet das installierte Paket.
        assert_eq!(dep.package, "zlib-ng-compat");
        // Der Eintrag selbst ist unabhaengig davon die Soname.
        assert_eq!(dep.spec, "libz.so=1-64");
    }

    #[test]
    fn ohne_provides_faellt_auf_den_paketnamen_zurueck() {
        let mut repo = Fake::default();
        repo.owners.insert(
            soname_path_regex("libfoo.so.2", true),
            vec!["extra/foo".into()],
        );
        let dep = resolve_soname("libfoo.so.2", true, &repo).unwrap().unwrap();
        assert_eq!(dep.spec, "foo");
    }

    #[test]
    fn unbekannte_soname_ist_nicht_aufloesbar() {
        let repo = Fake::default();
        assert!(resolve_soname("librecode.so.0", true, &repo).is_err());
    }

    #[test]
    fn basispakete_werden_ausgelassen() {
        let mut repo = Fake::default();
        repo.provides.insert("libc.so=6-64".into(), "glibc".into());
        repo.owners.insert(
            soname_path_regex("libc.so.6", true),
            vec!["core/glibc".into()],
        );
        assert_eq!(resolve_soname("libc.so.6", true, &repo), Ok(None));
    }

    #[test]
    fn lib32_pakete_sind_fuer_64_bit_falsch() {
        let mut repo = Fake::default();
        repo.owners.insert(
            soname_path_regex("libfoo.so.1", true),
            vec!["multilib/lib32-foo".into()],
        );
        assert!(resolve_soname("libfoo.so.1", true, &repo).is_err());
    }

    #[test]
    fn metadaten_zerlegung_deb_und_rpm() {
        let (so, names) = split_foreign(
            "libc6 (>= 2.34), libfoo1 | libbar1, debian-data:all (= 1.0)",
            Format::Deb,
        );
        assert!(so.is_empty());
        assert_eq!(names, ["libc6", "libfoo1", "libbar1", "debian-data"]);
        let (so, names) = split_foreign(
            "libxkbcommon.so.0()(64bit)\nrpmlib(CompressedFileNames) <= 3.0.4-1\n/bin/sh\nrtld(GNU_HASH)\n(foo or bar)\nconfig(x) = 1\nmesa-libGL >= 20\n",
            Format::Rpm,
        );
        assert_eq!(so, ["libxkbcommon.so.0"]);
        assert_eq!(names, ["foo", "bar", "mesa-libGL"]);
    }

    #[test]
    fn zusatzpakete_und_tabellen() {
        let dir = std::env::temp_dir().join(format!("pkgconv-deps-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let meta = Meta {
            depends_raw: "libc6, example-data, libfoo1, curl, dpkg".into(),
            ..Meta::default()
        };
        let mut repo = Fake::default();
        repo.provides.insert("curl".into(), "curl".into());
        let tables = Tables::builtin();
        let res = analyse(&dir, &meta, "example", Format::Deb, &tables, &repo);
        assert_eq!(res.extra_packages, ["example-data"]);
        assert_eq!(
            res.depends
                .iter()
                .map(|d| d.spec.as_str())
                .collect::<Vec<_>>(),
            ["curl"]
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn mitgelieferte_bibliothek_ist_keine_abhaengigkeit() {
        let files = vec![std::path::PathBuf::from("/x/opt/app/lib/libown.so.3")];
        assert!(shipped_libs(&files).contains("libown.so.3"));
    }
}
