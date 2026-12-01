//! Dependencies: map the ELF files (DT_NEEDED) and the metadata
//! of the foreign package to Arch dependencies.
//!
//! Regeln:
//! * A soname is first checked as `libfoo.so=N-64` against the `provides` of the
//!   sync databases (this is how makepkg writes its dependencies).
//!   The package then carries the soname as `depend`, not a package name:
//!   pacman checks the ABI, and a rename of the package does no harm.
//! * Without a matching `provides`, the exact file path decides
//!   (`/usr/lib/<soname>`) via `pkgfile`; then the package name goes into `depend`.
//! * Whatever cannot be resolved appears only in the report, **never** in the
//!   `.PKGINFO`: pacman would otherwise refuse the installation.

use super::elf;
use super::meta::{Format, Meta};
use super::util::{have_tool, run};
use serde::Deserialize;
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::Path;

/// Name tables (`assets/dep_names.json`).
#[derive(Debug, Default, Deserialize)]
pub struct Tables {
    #[serde(default)]
    pub common: BTreeMap<String, String>,
    #[serde(default)]
    pub deb: BTreeMap<String, String>,
    #[serde(default)]
    pub rpm: BTreeMap<String, String>,
    /// Foreign packages without an Arch counterpart (silently ignored).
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

/// Queries against the package databases. A trait so that the logic is
/// testable without a system.
pub trait Repo {
    /// Name of the package that provides `target` (package name or `provides`).
    fn provider(&self, target: &str) -> Option<String>;
    /// Packages (`repo/name`) that contain exactly this file (regex on the path).
    fn file_owners(&self, path_regex: &str) -> Vec<String>;
    fn is_installed(&self, name: &str) -> bool;
}

/// A name that cannot be mistaken for a pacman option or a list of targets.
fn is_plain_target(target: &str) -> bool {
    !target.is_empty() && !target.starts_with('-') && !target.chars().any(char::is_whitespace)
}

/// The one package name in pacman's output. A package group prints all its
/// members: that is not a single provider, so it counts as no match.
fn single_name(stdout: &str) -> Option<String> {
    let mut names = stdout.lines().map(str::trim).filter(|l| !l.is_empty());
    let first = names.next()?;
    names.next().is_none().then(|| first.to_string())
}

/// Real queries via `pacman` and `pkgfile` (with a cache).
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
        let value = if is_plain_target(target) {
            let out = run(
                "pacman",
                &["-Sddp", "--print-format", "%n", "--noconfirm", target],
            );
            if out.ok {
                single_name(&out.stdout)
            } else {
                None
            }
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
    /// Entry for `depend =` in the `.PKGINFO`.
    pub spec: String,
    /// Package that satisfies it (for display and for `--asdeps`).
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
    /// Sonames that no repo package provides (exact version missing).
    pub unresolved_libs: Vec<String>,
    /// Foreign package names without an Arch counterpart that are not a library.
    pub extra_packages: Vec<String>,
}

/// Base packages that every Arch installation has and that never appear in `depends`.
const BASE_PACKAGES: [&str; 2] = ["glibc", "gcc-libs"];

fn is_base(package: &str) -> bool {
    BASE_PACKAGES.contains(&package)
}

/// `libfoo.so.1` -> `libfoo.so=1-64`. Without a version suffix there is no
/// `provides` entry (`None`).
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

/// Regex for pkgfile: exactly this file in the standard library directory.
/// `lib32` packages belong only to 32-bit binaries.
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

/// Score: how well does a package name match a soname?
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

/// Picks the best owner from `repo/name` lines. Tie-break:
/// already installed package, then repo rank, then name.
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

/// A soname cannot be found in any repository.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unresolved;

/// Resolve a soname. `Ok(None)` = base package (ignore),
/// `Err(Unresolved)` = not resolvable.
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
        // `provides` matches: the soname is the entry, the package is display only.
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

/// All real files (and symlinks) below `root`.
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

/// Names of the bundled libraries (`*.so*`); they are not an external
/// dependency.
pub fn shipped_libs(files: &[std::path::PathBuf]) -> BTreeSet<String> {
    files
        .iter()
        .filter_map(|p| p.file_name()?.to_str().map(str::to_string))
        .filter(|n| n.contains(".so"))
        .collect()
}

/// Split foreign dependencies from the metadata into individual names.
/// Returns: (sonames, package names).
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
        // RPM boolean expressions `(a or b)` and Debian alternatives `a | b`.
        let inner = item.trim_start_matches('(').trim_end_matches(')');
        for alternative in inner.split(" or ").flat_map(|a| a.split('|')) {
            let mut alt = alternative.trim();
            // First strip version/architecture parentheses, then take the first token.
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

/// Overall analysis.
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

    // 1. Read ELF files (do not count symlinks twice).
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

    // 2. Metadata: libraries that are only loaded at runtime via dlopen
    //    do not appear in DT_NEEDED, but do appear in the dependencies.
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
        // Library packages are covered by the ELF scan; everything else is an
        // extra package (`*-data`, fonts, ...) that the user needs to know about.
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
    fn options_and_groups_are_no_provider() {
        assert!(!is_plain_target("--help"));
        assert!(!is_plain_target("a b"));
        assert!(!is_plain_target(""));
        assert!(is_plain_target("libz.so=1-64"));
        assert_eq!(single_name("zlib\n").as_deref(), Some("zlib"));
        assert_eq!(single_name("baobab\nepiphany\n"), None);
        assert_eq!(single_name(""), None);
    }

    #[test]
    fn soname_maps_to_provides_entry() {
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
    fn path_regex_is_exact_and_escaped() {
        assert_eq!(
            soname_path_regex("libstdc++.so.6", true),
            "^/usr/lib/libstdc\\+\\+\\.so\\.6$"
        );
        assert!(soname_path_regex("libz.so.1", false).contains("lib32"));
    }

    #[test]
    fn provides_wins_and_carries_the_soname() {
        let mut repo = Fake::default();
        repo.provides
            .insert("libz.so=1-64".into(), "zlib-ng-compat".into());
        repo.owners.insert(
            soname_path_regex("libz.so.1", true),
            vec!["extra/zlib-ng-compat".into(), "core/zlib".into()],
        );
        let dep = resolve_soname("libz.so.1", true, &repo).unwrap().unwrap();
        assert_eq!(dep.spec, "libz.so=1-64");
        // Both names match equally well; repo rank decides (core before extra).
        assert_eq!(dep.package, "zlib");
    }

    #[test]
    fn installed_package_wins_on_equal_rank() {
        let mut repo = Fake::default();
        repo.installed.push("zlib-ng-compat".into());
        repo.provides
            .insert("libz.so=1-64".into(), "zlib-ng-compat".into());
        repo.owners.insert(
            soname_path_regex("libz.so.1", true),
            vec!["extra/zlib".into(), "extra/zlib-ng-compat".into()],
        );
        let dep = resolve_soname("libz.so.1", true, &repo).unwrap().unwrap();
        // `zlib` and `libz` do not count as equal in name matching (score 0
        // for both), so the installed package decides.
        assert_eq!(dep.package, "zlib-ng-compat");
        // The entry itself is the soname regardless.
        assert_eq!(dep.spec, "libz.so=1-64");
    }

    #[test]
    fn without_provides_falls_back_to_package_name() {
        let mut repo = Fake::default();
        repo.owners.insert(
            soname_path_regex("libfoo.so.2", true),
            vec!["extra/foo".into()],
        );
        let dep = resolve_soname("libfoo.so.2", true, &repo).unwrap().unwrap();
        assert_eq!(dep.spec, "foo");
    }

    #[test]
    fn unknown_soname_is_unresolvable() {
        let repo = Fake::default();
        assert!(resolve_soname("librecode.so.0", true, &repo).is_err());
    }

    #[test]
    fn base_packages_are_skipped() {
        let mut repo = Fake::default();
        repo.provides.insert("libc.so=6-64".into(), "glibc".into());
        repo.owners.insert(
            soname_path_regex("libc.so.6", true),
            vec!["core/glibc".into()],
        );
        assert_eq!(resolve_soname("libc.so.6", true, &repo), Ok(None));
    }

    #[test]
    fn lib32_packages_are_wrong_for_64_bit() {
        let mut repo = Fake::default();
        repo.owners.insert(
            soname_path_regex("libfoo.so.1", true),
            vec!["multilib/lib32-foo".into()],
        );
        assert!(resolve_soname("libfoo.so.1", true, &repo).is_err());
    }

    #[test]
    fn metadata_splitting_deb_and_rpm() {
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
    fn extra_packages_and_tables() {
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
    fn bundled_library_is_not_a_dependency() {
        let files = vec![std::path::PathBuf::from("/x/opt/app/lib/libown.so.3")];
        assert!(shipped_libs(&files).contains("libown.so.3"));
    }
}
