//! Persistent settings (`~/.config/pkg_convert/settings.json`).

use super::util::config_dir;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// `light` | `dark`; empty = system default.
    pub theme: String,
    /// Language code; empty = taken from the locale.
    pub lang: String,
    pub auto_verify: bool,
    pub last_src_dir: Option<PathBuf>,
    pub last_out_dir: Option<PathBuf>,
    /// Names of the packages installed through the program.
    pub installed: Vec<String>,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            theme: String::new(),
            lang: String::new(),
            auto_verify: true,
            last_src_dir: None,
            last_out_dir: None,
            installed: Vec::new(),
        }
    }
}

impl Settings {
    pub fn path() -> PathBuf {
        config_dir().join("settings.json")
    }

    pub fn load_from(path: &Path) -> Self {
        fs::read_to_string(path)
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default()
    }

    /// Writes atomically (temp file + `rename`) so that a crash in the middle of
    /// writing does not leave the file half-written.
    pub fn save_to(&self, path: &Path) -> bool {
        let Some(parent) = path.parent() else {
            return false;
        };
        if fs::create_dir_all(parent).is_err() {
            return false;
        }
        let Ok(json) = serde_json::to_string_pretty(self) else {
            return false;
        };
        let tmp = path.with_extension("json.tmp");
        fs::write(&tmp, json).is_ok() && fs::rename(&tmp, path).is_ok()
    }

    pub fn load() -> Self {
        Self::load_from(&Self::path())
    }

    pub fn save(&self) {
        let _ = self.save_to(&Self::path());
    }

    pub fn remember_installed(&mut self, name: &str) {
        if !self.installed.iter().any(|n| n == name) {
            self.installed.push(name.to_string());
        }
    }

    pub fn forget_installed(&mut self, name: &str) {
        self.installed.retain(|n| n != name);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!("pkgconv-set-{name}-{}.json", std::process::id()))
    }

    #[test]
    fn speichern_und_laden() {
        let path = tmp("rt");
        let mut s = Settings {
            theme: "dark".into(),
            lang: "tr".into(),
            ..Settings::default()
        };
        s.remember_installed("example-app");
        s.remember_installed("example-app");
        assert_eq!(s.installed, ["example-app"]);
        assert!(s.save_to(&path));
        assert_eq!(Settings::load_from(&path), s);
        s.forget_installed("example-app");
        assert!(s.installed.is_empty());
        let _ = fs::remove_file(path);
    }

    #[test]
    fn broken_or_missing_file_gives_defaults() {
        let path = tmp("bad");
        let _ = fs::remove_file(&path);
        assert_eq!(Settings::load_from(&path), Settings::default());
        fs::write(&path, "{ not json").unwrap();
        assert_eq!(Settings::load_from(&path), Settings::default());
        // Unknown and missing fields are not an error.
        fs::write(&path, r#"{"theme":"dark","new":1}"#).unwrap();
        let loaded = Settings::load_from(&path);
        assert_eq!(loaded.theme, "dark");
        assert!(loaded.auto_verify);
        let _ = fs::remove_file(path);
    }
}
