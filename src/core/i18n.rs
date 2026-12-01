//! Translations (DE/EN/FR/ES/TR/PT). The tables are stored as JSON under
//! `assets/lang/` and are embedded into the binary.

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

    /// System language from `LC_ALL`, `LC_MESSAGES`, `LANG`; otherwise English.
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

/// Text for `key`; if missing, German is used, then the key itself.
pub fn t(lang: Lang, key: &str) -> String {
    let all = tables();
    all.get(lang.code())
        .and_then(|table| table.get(key))
        .or_else(|| all.get("de").and_then(|table| table.get(key)))
        .cloned()
        .unwrap_or_else(|| key.to_string())
}

/// Substitutes `%1`, `%2`, ... (Qt notation of the template). Single pass from
/// left to right: `%10` is read as the number 10 and never as `%1` + `0`;
/// an unknown placeholder is left unchanged.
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
    fn all_languages_have_the_same_keys() {
        let all = tables();
        let de: BTreeSet<_> = all["de"].keys().cloned().collect();
        assert!(de.len() > 80, "de has only {} keys", de.len());
        for lang in Lang::ALL {
            let keys: BTreeSet<_> = all[lang.code()].keys().cloned().collect();
            assert_eq!(keys, de, "keys of {} differ from de", lang.code());
        }
    }

    #[test]
    fn no_empty_texts_and_placeholders_match() {
        let all = tables();
        for lang in Lang::ALL {
            for (key, value) in &all[lang.code()] {
                assert!(!value.trim().is_empty(), "{}:{key} is empty", lang.code());
            }
        }
        // Every placeholder `%N` and every line break of the German template must
        // appear in every language, otherwise a value is missing at runtime.
        let placeholders = |text: &str| -> Vec<String> {
            let mut found: Vec<String> = text
                .match_indices('%')
                .filter_map(|(i, _)| {
                    let digits: String = text[i + 1..]
                        .chars()
                        .take_while(|c| c.is_ascii_digit())
                        .collect();
                    (!digits.is_empty()).then(|| format!("%{digits}"))
                })
                .collect();
            found.sort();
            found
        };
        for (key, de) in &all["de"] {
            for lang in Lang::ALL {
                let text = &all[lang.code()][key];
                assert_eq!(
                    placeholders(de),
                    placeholders(text),
                    "{}:{key} placeholders",
                    lang.code()
                );
                assert_eq!(
                    de.matches('\n').count(),
                    text.matches('\n').count(),
                    "{}:{key} line breaks",
                    lang.code()
                );
            }
        }
    }

    /// Typical source of errors in the template: Turkish special characters as ASCII.
    #[test]
    fn turkish_has_special_characters() {
        let title = t(Lang::Tr, "title");
        assert!(
            title.chars().any(|c| "çğıöşüÇĞİÖŞÜ".contains(c)),
            "tr title = {title}"
        );
    }

    #[test]
    fn theme_toggle_shows_the_target() {
        // The button labels the target theme; `themeLight` must read "hell".
        assert!(t(Lang::De, "themeLight").to_lowercase().contains("hell"));
        assert!(t(Lang::De, "themeDark").to_lowercase().contains("dunkel"));
        assert!(t(Lang::En, "themeLight").to_lowercase().contains("light"));
    }

    #[test]
    fn fallback_and_formatting() {
        assert_eq!(t(Lang::En, "does-not-exist"), "does-not-exist");
        assert_eq!(fmt("%1 of %2 (%10)", &["a", "b"]), "a of b (%10)");
        assert_eq!(fmt("100%", &["a"]), "100%");
        assert_eq!(fmt("%2%1", &["a", "b"]), "ba");
        assert_eq!(Lang::from_code("de_DE.UTF-8"), Some(Lang::De));
        assert_eq!(Lang::from_code("xx"), None);
    }
}
