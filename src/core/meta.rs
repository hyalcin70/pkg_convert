//! Paket-Metadaten aus `.deb` (control) und `.rpm` (rpm -qp).

use super::util::{metadata_line, run};
use std::collections::BTreeMap;
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    Deb,
    Rpm,
}

impl Format {
    pub fn from_path(path: &Path) -> Option<Self> {
        let name = path.file_name()?.to_string_lossy().to_ascii_lowercase();
        if name.ends_with(".deb") {
            Some(Format::Deb)
        } else if name.ends_with(".rpm") {
            Some(Format::Rpm)
        } else {
            None
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Format::Deb => "DEB",
            Format::Rpm => "RPM",
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct Meta {
    pub package: String,
    pub version: String,
    pub release: String,
    pub architecture: String,
    pub summary: String,
    pub url: String,
    pub license: String,
    /// Roh-Abhaengigkeiten: deb `Pre-Depends` + `Depends` (komma-getrennt),
    /// rpm `--requires` (eine pro Zeile).
    pub depends_raw: String,
}

/// Zerlegt eine Debian-`control`-Datei. Fortsetzungszeilen (beginnen mit
/// Leerzeichen oder Tab) gehoeren zum vorigen Feld. Die Qt-Fassung hat jede
/// Zeile mit `:` als eigenes Feld gelesen, auch Fortsetzungszeilen der
/// Beschreibung - ein Text wie `  Note: foo` hat dann ein Feld `Note`
/// erzeugt.
pub fn parse_control(text: &str) -> BTreeMap<String, String> {
    let mut fields: BTreeMap<String, String> = BTreeMap::new();
    let mut current: Option<String> = None;
    for line in text.lines() {
        if line.starts_with(' ') || line.starts_with('\t') {
            if let Some(key) = &current {
                if let Some(value) = fields.get_mut(key) {
                    value.push('\n');
                    value.push_str(line.trim());
                }
            }
            continue;
        }
        if line.trim().is_empty() {
            continue;
        }
        if let Some((key, value)) = line.split_once(':') {
            let key = key.trim().to_string();
            fields.insert(key.clone(), value.trim().to_string());
            current = Some(key);
        }
    }
    fields
}

pub fn from_control(text: &str) -> Meta {
    let fields = parse_control(text);
    let get = |key: &str| fields.get(key).cloned().unwrap_or_default();
    let mut depends = Vec::new();
    for key in ["Pre-Depends", "Depends"] {
        let value = get(key);
        if !value.trim().is_empty() {
            depends.push(value);
        }
    }
    let description = get("Description");
    Meta {
        package: get("Package"),
        version: get("Version"),
        release: String::new(),
        architecture: get("Architecture"),
        summary: description.lines().next().unwrap_or("").to_string(),
        url: get("Homepage"),
        license: String::new(),
        depends_raw: depends.join(", "),
    }
}

/// rpm schreibt `(none)` fuer fehlende Felder.
fn rpm_value(value: &str) -> String {
    let value = value.trim();
    if value == "(none)" {
        String::new()
    } else {
        value.to_string()
    }
}

pub fn from_rpm_query(query: &str, requires: &str) -> Meta {
    let mut lines = query.lines();
    let mut next = || rpm_value(lines.next().unwrap_or(""));
    let package = next();
    let version = next();
    let release = next();
    let architecture = next();
    let summary = next();
    let url = next();
    let license = next();
    let epoch = next();
    let version = if epoch.is_empty() || epoch == "0" {
        version
    } else {
        // Die Epoche faellt weg (pacman-Epoche waere `N:`), deshalb in die
        // Version einbauen, damit zwei Epochen unterscheidbar bleiben.
        format!("{version}.e{epoch}")
    };
    Meta {
        package,
        version,
        release,
        architecture,
        summary,
        url,
        license,
        depends_raw: requires.to_string(),
    }
}

/// Fragt die Metadaten einer `.rpm` ab. Mit eigener, leerer `--dbpath`, damit
/// weder die System-Datenbank noch deren Sperrdatei (`.rpm.lock`) gebraucht
/// wird.
pub fn read_rpm(path: &Path, scratch: &Path) -> Result<Meta, String> {
    let db = scratch.join("rpmdb");
    let _ = std::fs::create_dir_all(&db);
    let db = db.to_string_lossy().into_owned();
    let file = path.to_string_lossy().into_owned();
    let query = run(
        "rpm",
        &[
            "--dbpath",
            &db,
            "-qp",
            "--qf",
            "%{NAME}\n%{VERSION}\n%{RELEASE}\n%{ARCH}\n%{SUMMARY}\n%{URL}\n%{LICENSE}\n%{EPOCH}\n",
            &file,
        ],
    );
    if !query.ok {
        return Err(format!("rpm -qp: {}", query.stderr.trim()));
    }
    let requires = run("rpm", &["--dbpath", &db, "-qp", "--requires", &file]);
    Ok(from_rpm_query(&query.stdout, &requires.stdout))
}

/// Paketname fuer pacman: Kleinbuchstaben, nur `[a-z0-9@._+-]`.
pub fn sanitize_name(name: &str) -> String {
    let mut s: String = name
        .to_lowercase()
        .chars()
        .map(|c| {
            if c.is_ascii_lowercase() || c.is_ascii_digit() || "@._+-".contains(c) {
                c
            } else {
                '-'
            }
        })
        .collect();
    while s.contains("--") {
        s = s.replace("--", "-");
    }
    let s = s.trim_matches(|c| c == '-' || c == '.').to_string();
    if s.is_empty() {
        "converted".to_string()
    } else {
        s
    }
}

/// Version fuer pacman (`pkgver` darf weder `-` noch `:` enthalten).
///
/// Die Debian-Tilde (`1.0~rc1`, sortiert *unter* `1.0`) faellt weg, damit
/// `1.0rc1` entsteht: pacman ordnet Buchstabenfolgen direkt hinter einer Zahl
/// als Vorabversion ein (`vercmp 1.0rc1 1.0` ergibt -1). Die Qt-Fassung hat die
/// Tilde zu `_` gemacht, und `1.0_rc1` sortiert *ueber* `1.0`.
pub fn sanitize_version(version: &str) -> String {
    let mut s = version.trim().to_string();
    if let Some((epoch, rest)) = s.split_once(':') {
        if epoch.chars().all(|c| c.is_ascii_digit()) {
            s = rest.to_string();
        }
    }
    let s: String = s
        .chars()
        .filter(|c| *c != '~')
        .map(|c| {
            if c.is_ascii_alphanumeric() || "._+".contains(c) {
                c
            } else {
                '_'
            }
        })
        .collect();
    let s = s.trim_matches('_').to_string();
    if s.is_empty() {
        "1.0".to_string()
    } else {
        s
    }
}

/// `pkgrel`: fuehrende Ziffern der Release (`3.fc43` -> `3`), sonst `1`.
pub fn sanitize_release(release: &str) -> String {
    let digits: String = release
        .trim()
        .chars()
        .take_while(|c| c.is_ascii_digit())
        .collect();
    if digits.is_empty() || digits.trim_start_matches('0').is_empty() {
        "1".to_string()
    } else {
        digits
    }
}

/// Architektur auf Arch-Namen abbilden.
pub fn map_arch(arch: &str) -> String {
    match arch.trim() {
        "amd64" | "x86_64" | "x86-64" => "x86_64",
        "aarch64" | "arm64" => "aarch64",
        "armhf" | "armv7hl" => "armv7h",
        "armel" => "armv6h",
        "i386" | "i486" | "i586" | "i686" => "i686",
        "noarch" | "all" | "any" => "any",
        other => other,
    }
    .to_string()
}

/// Einzeilige, bereinigte Beschreibung (max. 200 Zeichen).
pub fn description(meta: &Meta) -> String {
    let text = if meta.summary.trim().is_empty() {
        "converted package"
    } else {
        meta.summary.as_str()
    };
    metadata_line(text.lines().next().unwrap_or(""))
        .chars()
        .take(200)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const CONTROL: &str = "Package: example-app\nVersion: 1:2.0~rc1-3\nArchitecture: amd64\nDepends: libc6 (>= 2.34), libfoo1 | libbar1\nPre-Depends: dpkg (>= 1.0)\nHomepage: https://example.invalid\nDescription: Kurzbeschreibung\n Note: das ist eine Fortsetzungszeile\n .\n Noch eine\n";

    #[test]
    fn control_fortsetzungszeilen_bilden_kein_eigenes_feld() {
        let fields = parse_control(CONTROL);
        assert!(!fields.contains_key("Note"));
        assert!(fields["Description"].contains("Fortsetzungszeile"));
        let meta = from_control(CONTROL);
        assert_eq!(meta.package, "example-app");
        assert_eq!(meta.summary, "Kurzbeschreibung");
        assert_eq!(
            meta.depends_raw,
            "dpkg (>= 1.0), libc6 (>= 2.34), libfoo1 | libbar1"
        );
    }

    #[test]
    fn rpm_none_wird_zu_leer() {
        let meta = from_rpm_query(
            "foo\n1.2\n3.fc43\nx86_64\nSummary\n(none)\nMIT\n(none)\n",
            "libc.so.6()(64bit)\n",
        );
        assert_eq!(meta.url, "");
        assert_eq!(meta.version, "1.2");
        let with_epoch = from_rpm_query("foo\n1.2\n3\nx86_64\nS\nu\nMIT\n2\n", "");
        assert_eq!(with_epoch.version, "1.2.e2");
    }

    #[test]
    fn namen_und_versionen() {
        assert_eq!(sanitize_name("Foo_Bar  Baz!"), "foo_bar-baz");
        assert_eq!(sanitize_name("---"), "converted");
        assert_eq!(sanitize_version("1:2.0-3"), "2.0_3");
        assert_eq!(sanitize_version("1.0~rc1"), "1.0rc1");
        assert_eq!(sanitize_version("1.0^git"), "1.0_git");
        assert_eq!(sanitize_release("3.fc43"), "3");
        assert_eq!(sanitize_release("fc43"), "1");
        assert_eq!(sanitize_release("0"), "1");
    }

    #[test]
    fn tilde_version_sortiert_unter_der_endversion() {
        // Gemessen mit pacman: das ist der Grund fuer die Regel oben.
        let vercmp = |a: &str, b: &str| {
            let out = run("vercmp", &[a, b]);
            out.stdout.trim().parse::<i32>().ok()
        };
        if vercmp("1", "1").is_none() {
            return; // vercmp fehlt in dieser Umgebung
        }
        assert_eq!(vercmp(&sanitize_version("1.0~rc1"), "1.0"), Some(-1));
        assert_eq!(
            vercmp(
                &sanitize_version("1.0~beta2"),
                &sanitize_version("1.0~beta10")
            ),
            Some(-1)
        );
    }

    #[test]
    fn architekturen() {
        assert_eq!(map_arch("amd64"), "x86_64");
        assert_eq!(map_arch("all"), "any");
        assert_eq!(map_arch("noarch"), "any");
        assert_eq!(map_arch("s390x"), "s390x");
    }

    #[test]
    fn format_aus_dateiname() {
        assert_eq!(Format::from_path(Path::new("/a/B.DEB")), Some(Format::Deb));
        assert_eq!(Format::from_path(Path::new("x.rpm")), Some(Format::Rpm));
        assert_eq!(Format::from_path(Path::new("x.tar")), None);
    }
}
