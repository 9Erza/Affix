// SPDX-License-Identifier: GPL-3.0-only
//! Localization. Every user-facing string goes through here; no UI text is
//! hard-coded anywhere else (project rule, docs/LOCALIZATION.md).
//!
//! - Built-in languages: every `locales/*.toml`, embedded at compile time by
//!   `build.rs`. Adding a language = adding one file.
//! - User languages: `%APPDATA%\Affix\locales\<code>.toml` is loaded at start.
//!   A file with the code of a built-in language overrides it key by key, so
//!   users can fix or add translations without rebuilding.
//! - Fallback chain: active language -> English -> the key itself.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use serde::Deserialize;

mod embedded {
    include!(concat!(env!("OUT_DIR"), "/locales.rs"));
}

pub const FALLBACK: &str = "en";

#[derive(Debug, Deserialize)]
struct LocaleFile {
    meta: Meta,
    strings: BTreeMap<String, String>,
}

#[derive(Debug, Deserialize)]
struct Meta {
    code: String,
    name: String,
}

/// One language: its code, native name and strings.
#[derive(Debug, Clone)]
pub struct Catalog {
    pub code: String,
    pub name: String,
    strings: HashMap<String, String>,
}

impl Catalog {
    pub fn parse(text: &str) -> Result<Self, String> {
        let file: LocaleFile = toml::from_str(text).map_err(|e| e.to_string())?;
        if file.meta.code.trim().is_empty() {
            return Err("meta.code is empty".into());
        }
        Ok(Self {
            code: file.meta.code.trim().to_lowercase(),
            name: file.meta.name,
            strings: file.strings.into_iter().collect(),
        })
    }

    pub fn get(&self, key: &str) -> Option<&str> {
        self.strings.get(key).map(String::as_str)
    }

    #[allow(dead_code)] // Tests; the settings window (stage 4).
    pub fn keys(&self) -> BTreeSet<&str> {
        self.strings.keys().map(String::as_str).collect()
    }

    /// Copies every string of `other` over this catalog (user overrides).
    fn merge(&mut self, other: Catalog) {
        if !other.name.trim().is_empty() {
            self.name = other.name;
        }
        self.strings.extend(other.strings);
    }
}

/// All languages available at runtime, plus the active one.
#[derive(Debug, Clone)]
pub struct I18n {
    catalogs: Vec<Catalog>,
    active: usize,
    fallback: usize,
}

impl I18n {
    /// Built-in languages only. `user_files` are the contents of user locale
    /// files (already read from disk); broken files are skipped and reported.
    pub fn load(user_files: &[String]) -> (Self, Vec<String>) {
        let mut catalogs: Vec<Catalog> = embedded::EMBEDDED
            .iter()
            .filter_map(|(_, text)| Catalog::parse(text).ok())
            .collect();
        let mut problems = Vec::new();
        for text in user_files {
            match Catalog::parse(text) {
                Ok(cat) => match catalogs.iter_mut().find(|c| c.code == cat.code) {
                    Some(existing) => existing.merge(cat),
                    None => catalogs.push(cat),
                },
                Err(e) => problems.push(e),
            }
        }
        let fallback = catalogs
            .iter()
            .position(|c| c.code == FALLBACK)
            .unwrap_or(0);
        (
            Self {
                catalogs,
                active: fallback,
                fallback,
            },
            problems,
        )
    }

    /// `setting` is the config value ("auto" or a code); `system` is the
    /// Windows UI language tag, e.g. "pl-PL". Unknown -> English.
    pub fn select(&mut self, setting: &str, system: &str) {
        let wanted = if setting.eq_ignore_ascii_case("auto") {
            system
        } else {
            setting
        };
        let wanted = wanted.to_lowercase();
        let primary = wanted.split(['-', '_']).next().unwrap_or("");
        self.active = self
            .catalogs
            .iter()
            .position(|c| c.code == wanted)
            .or_else(|| self.catalogs.iter().position(|c| c.code == primary))
            .unwrap_or(self.fallback);
    }

    #[allow(dead_code)] // Tests; the settings window (stage 4).
    pub fn active_code(&self) -> &str {
        &self.catalogs[self.active].code
    }

    /// (code, native name) of every available language, for the settings list.
    #[allow(dead_code)] // Tests; the settings window (stage 4).
    pub fn languages(&self) -> Vec<(&str, &str)> {
        self.catalogs
            .iter()
            .map(|c| (c.code.as_str(), c.name.as_str()))
            .collect()
    }

    pub fn t<'a>(&'a self, key: &'a str) -> &'a str {
        self.catalogs[self.active]
            .get(key)
            .or_else(|| self.catalogs[self.fallback].get(key))
            .unwrap_or(key)
    }

    /// `t` with `{name}` placeholders replaced.
    pub fn t_args(&self, key: &str, args: &[(&str, &str)]) -> String {
        let mut text = self.t(key).to_owned();
        for (name, value) in args {
            text = text.replace(&format!("{{{name}}}"), value);
        }
        text
    }
}

/// Placeholder names used in a string, e.g. "{count}" -> {"count"}.
#[allow(dead_code)] // Tests; the settings window (stage 4).
pub fn placeholders(text: &str) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    let mut rest = text;
    while let Some(start) = rest.find('{') {
        let after = &rest[start + 1..];
        match after.find('}') {
            Some(end) => {
                out.insert(after[..end].to_owned());
                rest = &after[end + 1..];
            }
            None => break,
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn builtin() -> Vec<(String, Catalog)> {
        embedded::EMBEDDED
            .iter()
            .map(|(file, text)| {
                let cat = Catalog::parse(text)
                    .unwrap_or_else(|e| panic!("locales/{file}.toml does not parse: {e}"));
                (file.to_string(), cat)
            })
            .collect()
    }

    #[test]
    fn english_and_polish_are_built_in() {
        let codes: Vec<String> = builtin().into_iter().map(|(_, c)| c.code).collect();
        assert!(codes.contains(&"en".to_string()));
        assert!(codes.contains(&"pl".to_string()));
    }

    #[test]
    fn file_name_matches_meta_code() {
        for (file, cat) in builtin() {
            assert_eq!(
                file, cat.code,
                "locales/{file}.toml has meta.code = {}",
                cat.code
            );
        }
    }

    #[test]
    fn every_locale_has_exactly_the_english_keys() {
        let all = builtin();
        let en = &all.iter().find(|(_, c)| c.code == "en").unwrap().1;
        for (file, cat) in &all {
            let missing: Vec<_> = en.keys().difference(&cat.keys()).copied().collect();
            let extra: Vec<_> = cat.keys().difference(&en.keys()).copied().collect();
            assert!(
                missing.is_empty(),
                "locales/{file}.toml is missing {missing:?}"
            );
            assert!(
                extra.is_empty(),
                "locales/{file}.toml has unknown keys {extra:?}"
            );
        }
    }

    #[test]
    fn placeholders_match_english() {
        let all = builtin();
        let en = &all.iter().find(|(_, c)| c.code == "en").unwrap().1;
        for (file, cat) in &all {
            for key in en.keys() {
                let a = placeholders(en.get(key).unwrap());
                let b = placeholders(cat.get(key).unwrap_or(""));
                assert_eq!(a, b, "locales/{file}.toml: placeholders differ for {key}");
            }
        }
    }

    #[test]
    fn auto_picks_polish_on_polish_windows_and_english_otherwise() {
        let (mut i18n, _) = I18n::load(&[]);
        i18n.select("auto", "pl-PL");
        assert_eq!(i18n.active_code(), "pl");
        i18n.select("auto", "de-DE");
        assert_eq!(i18n.active_code(), "en");
        i18n.select("en", "pl-PL");
        assert_eq!(i18n.active_code(), "en");
    }

    #[test]
    fn user_file_adds_a_language_and_falls_back_to_english() {
        let de =
            "[meta]\ncode = \"de\"\nname = \"Deutsch\"\n[strings]\n\"tray.quit\" = \"Beenden\"\n";
        let (mut i18n, problems) = I18n::load(&[de.to_string()]);
        assert!(problems.is_empty());
        i18n.select("de", "");
        assert_eq!(i18n.t("tray.quit"), "Beenden");
        assert_eq!(i18n.t("tray.settings"), "Settings");
        assert_eq!(i18n.t("no.such.key"), "no.such.key");
    }

    #[test]
    fn user_file_overrides_builtin_keys() {
        let pl = "[meta]\ncode = \"pl\"\nname = \"Polski\"\n[strings]\n\"tray.quit\" = \"Wyjdź\"\n";
        let (mut i18n, _) = I18n::load(&[pl.to_string()]);
        i18n.select("pl", "");
        assert_eq!(i18n.t("tray.quit"), "Wyjdź");
        assert_eq!(i18n.t("tray.settings"), "Ustawienia");
    }

    #[test]
    fn broken_user_file_is_reported_not_fatal() {
        let (i18n, problems) = I18n::load(&["not toml [".to_string()]);
        assert_eq!(problems.len(), 1);
        assert_eq!(i18n.t("tray.quit"), "Quit");
    }

    #[test]
    fn args_are_substituted() {
        let (i18n, _) = I18n::load(&[]);
        assert_eq!(
            i18n.t_args("tray.tooltip", &[("count", "3")]),
            "Affix: 3 rule(s) active"
        );
    }
}
