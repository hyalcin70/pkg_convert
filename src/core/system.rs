//! Installing and removing via `pkexec` (Polkit). The program itself
//! never sees a password: the prompt is handled by the desktop's Polkit
//! dialog. Without `pkexec` only a hint about the manual command remains.

use super::util::{have_tool, run};
use std::path::Path;

/// Result of a call: Ok = output, Err = message.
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
        // 126/127: dialog cancelled or not authorized.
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

/// Is the package currently installed? (`pacman -Q` needs no root.)
pub fn is_installed(name: &str) -> bool {
    have_tool("pacman") && run("pacman", &["-Q", name]).ok
}

/// Opens a folder in the desktop's file manager.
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
    fn invalid_name_is_never_passed_to_pacman() {
        assert!(uninstall("--help").is_err());
        assert!(uninstall("a b").is_err());
        assert!(uninstall("").is_err());
        assert!(install_repo_packages(&["ok".into(), "-Syu".into()]).is_err());
    }

    #[test]
    fn package_not_installed() {
        assert!(!is_installed("this-package-does-not-exist-xyz"));
    }
}
