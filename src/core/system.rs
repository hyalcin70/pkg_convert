//! Installieren und Entfernen ueber `pkexec` (Polkit). Das Programm selbst
//! sieht nie ein Passwort: die Abfrage uebernimmt der Polkit-Dialog des
//! Desktops. Ohne `pkexec` bleibt nur der Hinweis auf den manuellen Befehl.

use super::util::{have_tool, run};
use std::path::Path;

/// Ergebnis eines Aufrufs: Ok = Ausgabe, Err = Meldung.
pub type Outcome = Result<String, String>;

fn privileged(args: &[&str]) -> Outcome {
    if !have_tool("pkexec") {
        return Err("pkexec".to_string());
    }
    let mut full = vec!["pacman"];
    full.extend_from_slice(args);
    let out = run("pkexec", &full);
    if out.ok {
        Ok(out.stdout)
    } else {
        // 126/127: Dialog abgebrochen bzw. nicht autorisiert.
        let text = format!("{}{}", out.stderr, out.stdout);
        Err(text.trim().to_string())
    }
}

pub fn install(package: &Path) -> Outcome {
    let file = package.to_string_lossy().into_owned();
    privileged(&["-U", "--noconfirm", "--needed", &file])
}

pub fn uninstall(name: &str) -> Outcome {
    if !super::util::valid_package_name(name) {
        return Err(format!("invalid package name: {name}"));
    }
    privileged(&["-R", "--noconfirm", name])
}

pub fn install_repo_packages(names: &[String]) -> Outcome {
    if let Some(bad) = names.iter().find(|n| !super::util::valid_package_name(n)) {
        return Err(format!("invalid package name: {bad}"));
    }
    let mut args = vec!["-S", "--noconfirm", "--needed"];
    args.extend(names.iter().map(String::as_str));
    privileged(&args)
}

/// Ist das Paket gerade installiert? (`pacman -Q` braucht kein Root.)
pub fn is_installed(name: &str) -> bool {
    have_tool("pacman") && run("pacman", &["-Q", name]).ok
}

/// Oeffnet einen Ordner im Dateimanager des Desktops.
pub fn open_folder(dir: &Path) {
    if have_tool("xdg-open") {
        let _ = std::process::Command::new("xdg-open")
            .arg(dir)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ungueltiger_name_wird_nie_an_pacman_gereicht() {
        assert!(uninstall("--help").is_err());
        assert!(uninstall("a b").is_err());
        assert!(uninstall("").is_err());
        assert!(install_repo_packages(&["ok".into(), "-Syu".into()]).is_err());
    }

    #[test]
    fn nicht_installiertes_paket() {
        assert!(!is_installed("dieses-paket-gibt-es-nicht-xyz"));
    }
}
