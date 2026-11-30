//! Uebersetzungen (DE/EN/FR/ES/TR/PT). Die Tabellen liegen als JSON unter
//! `assets/lang/` und werden eingebettet.

use std::collections::HashMap;
use std::sync::OnceLock;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lang {
    De,
    En,
    Fr,
    Es,
    Tr,
    Pt,
}

impl Lang {
    pub const ALL: [Lang; 6] = [Lang::De, Lang::En, Lang::Fr, Lang::Es, Lang::Tr, Lang::Pt];

    pub fn code(self) -> &'static str {
        match self {
            Lang::De => "de",
            Lang::En => "en",
            Lang::Fr => "fr",
            Lang::Es => "es",
            Lang::Tr => "tr",
            Lang::Pt => "pt",
        }
    }

    pub fn from_code(code: &str) -> Option<Lang> {
        let code = code.trim().to_ascii_lowercase();
        Lang::ALL.into_iter().find(|l| code.starts_with(l.code()))
    }

    /// Systemsprache aus `LC_ALL`, `LC_MESSAGES`, `LANG`; sonst Englisch.
    pub fn detect() -> Lang {
        for key in ["LC_ALL", "LC_MESSAGES", "LANG"] {
            if let Ok(value) = std::env::var(key) {
                let value = value.trim().to_ascii_lowercase();
                if value.is_empty() || value == "c" || value == "posix" {
                    continue;
                }
                if let Some(lang) = Lang::from_code(&value) {
                    return lang;
                }
            }
        }
        Lang::En
    }
}

type Table = HashMap<String, String>;

fn tables() -> &'static HashMap<&'static str, Table> {
    static TABLES: OnceLock<HashMap<&'static str, Table>> = OnceLock::new();
    TABLES.get_or_init(|| {
        let sources: [(&str, &str); 6] = [
            ("de", include_str!("../../assets/lang/de.json")),
            ("en", include_str!("../../assets/lang/en.json")),
            ("fr", include_str!("../../assets/lang/fr.json")),
            ("es", include_str!("../../assets/lang/es.json")),
            ("tr", include_str!("../../assets/lang/tr.json")),
            ("pt", include_str!("../../assets/lang/pt.json")),
        ];
        sources
            .into_iter()
            .map(|(code, text)| (code, serde_json::from_str(text).unwrap_or_default()))
            .collect()
    })
}

/// Text zu `key`; fehlt er, gilt Deutsch, danach der Schluessel selbst.
pub fn t(lang: Lang, key: &str) -> String {
    let all = tables();
    all.get(lang.code())
        .and_then(|table| table.get(key))
        .or_else(|| all.get("de").and_then(|table| table.get(key)))
        .cloned()
        .unwrap_or_else(|| key.to_string())
}

/// Setzt `%1`, `%2`, ... ein (Qt-Schreibweise der Vorlage). Ein Durchlauf von
/// links nach rechts: `%10` wird als Zahl 10 gelesen und nie als `%1` + `0`;
/// ein unbekannter Platzhalter bleibt unveraendert stehen.
pub fn fmt(template: &str, args: &[&str]) -> String {
    let mut out = String::with_capacity(template.len());
    let mut chars = template.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '%' {
            out.push(c);
            continue;
        }
        let mut digits = String::new();
        while let Some(d) = chars.peek().filter(|d| d.is_ascii_digit()) {
            digits.push(*d);
            chars.next();
        }
        match digits.parse::<usize>() {
            Ok(n) if n >= 1 && n <= args.len() => out.push_str(args[n - 1]),
            _ => {
                out.push('%');
                out.push_str(&digits);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    #[test]
    fn alle_sprachen_haben_dieselben_schluessel() {
        let all = tables();
        let de: BTreeSet<_> = all["de"].keys().cloned().collect();
        assert!(de.len() > 80, "de hat nur {} Schluessel", de.len());
        for lang in Lang::ALL {
            let keys: BTreeSet<_> = all[lang.code()].keys().cloned().collect();
            assert_eq!(keys, de, "Schluessel von {} weichen von de ab", lang.code());
        }
    }

    #[test]
    fn keine_leeren_texte_und_platzhalter_stimmen() {
        let all = tables();
        for lang in Lang::ALL {
            for (key, value) in &all[lang.code()] {
                assert!(!value.trim().is_empty(), "{}:{key} ist leer", lang.code());
            }
        }
        for key in ["verifyOk"] {
            let de = &all["de"][key];
            for lang in Lang::ALL {
                let text = &all[lang.code()][key];
                for n in 1..=3 {
                    let marker = format!("%{n}");
                    assert_eq!(
                        de.contains(&marker),
                        text.contains(&marker),
                        "{}:{key} Platzhalter {marker}",
                        lang.code()
                    );
                }
            }
        }
    }

    /// Typische Fehlerquelle der Vorlage: tuerkische Sonderzeichen als ASCII.
    #[test]
    fn tuerkisch_hat_sonderzeichen() {
        let title = t(Lang::Tr, "title");
        assert!(
            title.chars().any(|c| "çğıöşüÇĞİÖŞÜ".contains(c)),
            "tr title = {title}"
        );
    }

    #[test]
    fn theme_schalter_zeigt_das_ziel() {
        // Die Taste beschriftet das Ziel-Theme; `themeLight` muss "hell" heissen.
        assert!(t(Lang::De, "themeLight").to_lowercase().contains("hell"));
        assert!(t(Lang::De, "themeDark").to_lowercase().contains("dunkel"));
        assert!(t(Lang::En, "themeLight").to_lowercase().contains("light"));
    }

    #[test]
    fn fallback_und_formatierung() {
        assert_eq!(t(Lang::En, "gibt-es-nicht"), "gibt-es-nicht");
        assert_eq!(fmt("%1 von %2 (%10)", &["a", "b"]), "a von b (%10)");
        assert_eq!(fmt("100%", &["a"]), "100%");
        assert_eq!(fmt("%2%1", &["a", "b"]), "ba");
        assert_eq!(Lang::from_code("de_DE.UTF-8"), Some(Lang::De));
        assert_eq!(Lang::from_code("xx"), None);
    }
}
