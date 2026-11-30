//! Kleine Hilfsfunktionen: Prozesse, Pipes, Namen, Verzeichnisbaeume.

use std::fs;
use std::io::Read;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// Ergebnis eines externen Prozesses.
pub struct Out {
    pub ok: bool,
    pub code: i32,
    pub stdout: String,
    pub stderr: String,
}

/// Startet ein Programm ohne Shell. Pfade mit Leerzeichen, Anfuehrungszeichen
/// oder Doppelpunkten sind dadurch unkritisch (die Qt-Fassung baute
/// `bash -c "... '%1' ..."`-Zeilen, die bei einem `'` im Pfad brachen).
pub fn run(program: &str, args: &[&str]) -> Out {
    run_in(program, args, None)
}

pub fn run_in(program: &str, args: &[&str], dir: Option<&Path>) -> Out {
    let mut cmd = Command::new(program);
    // Feste Locale: die Ausgaben werden ausgewertet (pacman, rpm) und
    // duerfen nicht von der Sprache des Anwenders abhaengen.
    cmd.args(args)
        .env("LC_ALL", "C")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Some(dir) = dir {
        cmd.current_dir(dir);
    }
    match cmd.output() {
        Ok(output) => Out {
            ok: output.status.success(),
            code: output.status.code().unwrap_or(-1),
            stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
        },
        Err(error) => Out {
            ok: false,
            code: -1,
            stdout: String::new(),
            stderr: format!("{program}: {error}"),
        },
    }
}

/// `producer | consumer` ohne Shell. Gibt die Fehlerausgabe beider Seiten
/// zurueck, wenn eine davon scheitert.
pub fn pipe(
    producer: (&str, &[&str]),
    consumer: (&str, &[&str]),
    consumer_dir: Option<&Path>,
) -> Result<(), String> {
    let mut first = Command::new(producer.0)
        .args(producer.1)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("{}: {e}", producer.0))?;
    let upstream = first.stdout.take().ok_or("no pipe")?;
    let mut second_cmd = Command::new(consumer.0);
    second_cmd
        .args(consumer.1)
        .stdin(Stdio::from(upstream))
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    if let Some(dir) = consumer_dir {
        second_cmd.current_dir(dir);
    }
    let second = second_cmd
        .spawn()
        .map_err(|e| format!("{}: {e}", consumer.0))?;
    let second_out = second
        .wait_with_output()
        .map_err(|e| format!("{}: {e}", consumer.0))?;
    let mut first_err = String::new();
    if let Some(mut err) = first.stderr.take() {
        let _ = err.read_to_string(&mut first_err);
    }
    let first_status = first.wait().map_err(|e| format!("{}: {e}", producer.0))?;
    if !first_status.success() {
        return Err(format!("{} failed: {}", producer.0, first_err.trim()));
    }
    if !second_out.status.success() {
        return Err(format!(
            "{} failed: {}",
            consumer.0,
            String::from_utf8_lossy(&second_out.stderr).trim()
        ));
    }
    Ok(())
}

/// Steht `name` im `PATH`?
pub fn have_tool(name: &str) -> bool {
    std::env::var_os("PATH")
        .map(|paths| {
            std::env::split_paths(&paths).any(|dir| {
                let candidate = dir.join(name);
                candidate.is_file()
                    && fs::metadata(&candidate)
                        .map(|m| m.permissions().mode() & 0o111 != 0)
                        .unwrap_or(false)
            })
        })
        .unwrap_or(false)
}

/// Ein Paketname darf nur Buchstaben, Ziffern, `-`, `_`, `+` und `.` enthalten
/// und nie mit `-` beginnen. (Aus git2pkg uebernommen: alles andere wird
/// verworfen, bevor es an pacman geht.)
pub fn valid_package_name(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with('-')
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "-_+.@".contains(c))
}

/// Metadatenzeile ohne Zeichen, die eine Shell, ein Heredoc oder eine
/// `.PKGINFO`-Zeile stoeren wuerden. (Idee aus git2pkg `metadata_line`.)
pub fn metadata_line(value: &str) -> String {
    value
        .chars()
        .map(|c| {
            if c == '\n' || c == '\r' || c == '\t' {
                ' '
            } else {
                c
            }
        })
        .filter(|c| !matches!(c, '\'' | '"' | '`' | '$' | '\\'))
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// Wert fuer ein PKGBUILD in einfachen Anfuehrungszeichen.
pub fn shell_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\\''"))
}

/// Fuehrt `action` aus, waehrend `dir` fuer den Besitzer beschreibbar ist, und
/// stellt danach den alten Modus wieder her. Pakete bringen Verzeichnisse mit
/// Modus 0555 mit; deren Modus muss im fertigen Paket erhalten bleiben.
pub fn with_writable<T>(dir: &Path, action: impl FnOnce() -> T) -> T {
    let old = fs::metadata(dir).map(|m| m.permissions().mode()).ok();
    if let Some(mode) = old {
        let _ = fs::set_permissions(dir, fs::Permissions::from_mode(mode | 0o700));
    }
    let result = action();
    if let Some(mode) = old {
        let _ = fs::set_permissions(dir, fs::Permissions::from_mode(mode));
    }
    result
}

/// Macht einen ganzen Baum fuer den Besitzer les-/schreibbar, damit er sich
/// loeschen laesst (Pakete bringen gern Verzeichnisse mit Modus 0555 mit).
/// Symlinks werden nicht verfolgt.
pub fn make_writable(path: &Path) {
    let Ok(meta) = fs::symlink_metadata(path) else {
        return;
    };
    if meta.file_type().is_symlink() {
        return;
    }
    let mode = meta.permissions().mode();
    let _ = fs::set_permissions(path, fs::Permissions::from_mode(mode | 0o700));
    if meta.is_dir() {
        if let Ok(entries) = fs::read_dir(path) {
            for entry in entries.flatten() {
                make_writable(&entry.path());
            }
        }
    }
}

/// Loescht einen Baum, auch wenn er schreibgeschuetzte Teile enthaelt.
pub fn remove_tree(path: &Path) {
    if fs::symlink_metadata(path).is_err() {
        return;
    }
    make_writable(path);
    let _ = fs::remove_dir_all(path);
}

/// Ein eindeutiges Arbeitsverzeichnis unter `~/.cache/pkg_convert/`.
pub fn work_dir(tag: &str) -> Result<PathBuf, String> {
    let base = cache_dir();
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let dir = base.join(format!("{tag}-{}-{stamp}", std::process::id()));
    fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    Ok(dir)
}

pub fn cache_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("XDG_CACHE_HOME") {
        return PathBuf::from(dir).join("pkg_convert");
    }
    home_dir().join(".cache/pkg_convert")
}

pub fn config_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("XDG_CONFIG_HOME") {
        return PathBuf::from(dir).join("pkg_convert");
    }
    home_dir().join(".config/pkg_convert")
}

pub fn home_dir() -> PathBuf {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
}

/// Freier Platz in Bytes fuer das Dateisystem von `path` (`df`).
pub fn free_bytes(path: &Path) -> Option<u64> {
    let target = path.to_string_lossy().into_owned();
    let out = run("df", &["-B1", "--output=avail", &target]);
    if !out.ok {
        return None;
    }
    out.stdout.lines().nth(1)?.trim().parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paketnamen_werden_geprueft() {
        assert!(valid_package_name("lib32-foo_bar+1.0"));
        assert!(!valid_package_name("-rf"));
        assert!(!valid_package_name("a b"));
        assert!(!valid_package_name("a;b"));
        assert!(!valid_package_name(""));
    }

    #[test]
    fn metadaten_zeile_ist_einzeilig_und_ohne_shell_zeichen() {
        assert_eq!(metadata_line("a 'b'\n \"c\" `d` $e \\f"), "a b c d e f");
    }

    #[test]
    fn shell_quote_maskiert_einfache_anfuehrungszeichen() {
        assert_eq!(shell_quote("it's"), "'it'\\''s'");
    }

    #[test]
    fn pipe_meldet_fehler_beider_seiten() {
        assert!(pipe(("echo", &["x"]), ("cat", &[]), None).is_ok());
        assert!(pipe(("false", &[]), ("cat", &[]), None).is_err());
        assert!(pipe(("echo", &["x"]), ("false", &[]), None).is_err());
    }

    #[test]
    fn with_writable_stellt_den_modus_wieder_her() {
        let dir = std::env::temp_dir().join(format!("pkgconv-ww-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o555)).unwrap();
        let wrote = with_writable(&dir, || fs::write(dir.join("f"), "x").is_ok());
        assert!(wrote);
        let mode = fs::metadata(&dir).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o555);
        remove_tree(&dir);
    }

    #[test]
    fn schreibgeschuetzter_baum_laesst_sich_loeschen() {
        let dir = std::env::temp_dir().join(format!("pkgconv-rm-{}", std::process::id()));
        let sub = dir.join("a/b");
        fs::create_dir_all(&sub).unwrap();
        fs::write(sub.join("f"), "x").unwrap();
        fs::set_permissions(&sub, fs::Permissions::from_mode(0o555)).unwrap();
        fs::set_permissions(dir.join("a"), fs::Permissions::from_mode(0o555)).unwrap();
        remove_tree(&dir);
        assert!(!dir.exists());
    }
}
