// SPDX-License-Identifier: GPL-3.0-only
//! User configuration (TOML). Atomic save: write `.tmp`, then replace; the
//! previous file is kept as `.bak`. A damaged file is never silently
//! overwritten: the `.bak` is loaded and the damaged file is kept aside.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// `%APPDATA%\Affix\config.toml`.
pub fn path_in(appdata: &Path) -> PathBuf {
    appdata.join("Affix").join("config.toml")
}

/// How cores are assigned. The two modes are not interchangeable (docs/PLAN.md).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    /// Hard limit: the process runs ONLY on the selected logical processors.
    /// Applying it clears the process CPU Sets.
    Affinity,
    /// Windows scheduler preference. Applying it widens a previously narrowed
    /// affinity back to the system mask, otherwise CPU Sets would have no effect.
    CpuSets,
}

/// One rule: "this program -> these logical processors".
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rule {
    /// File name, e.g. "cs2.exe". Case-insensitive.
    pub exe: String,
    /// Optional full path. When set, a different path never matches.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    pub mode: Mode,
    /// Logical processor indexes (group 0), e.g. [0, 2, 4, 6].
    pub cpus: Vec<u32>,
    #[serde(default = "default_true")]
    pub enabled: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Settings {
    /// Milliseconds between process snapshots. Clamped to 500–10000.
    #[serde(default = "default_interval")]
    pub scan_interval_ms: u32,
    /// UI language: "auto" (Windows language, English fallback) or a locale
    /// code such as "en" or "pl" (any file in locales/ or the user locales folder).
    #[serde(default = "default_lang")]
    pub language: String,
    /// "auto" (follow Windows), "light" or "dark". Anything else = "auto".
    #[serde(default = "default_lang")]
    pub theme: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Config {
    #[allow(dead_code)] // Read when a second format version exists.
    #[serde(default = "default_version")]
    pub version: u32,
    #[serde(default)]
    pub settings: Settings,
    #[serde(default, rename = "rule")]
    pub rules: Vec<Rule>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            scan_interval_ms: default_interval(),
            language: default_lang(),
            theme: default_lang(),
        }
    }
}

pub const MIN_INTERVAL_MS: u32 = 500;
pub const MAX_INTERVAL_MS: u32 = 10_000;

fn default_true() -> bool {
    true
}
fn default_interval() -> u32 {
    2_000
}
fn default_lang() -> String {
    "auto".into()
}
fn default_version() -> u32 {
    1
}

impl Default for Config {
    fn default() -> Self {
        Self {
            version: default_version(),
            settings: Settings::default(),
            rules: Vec::new(),
        }
    }
}

impl Config {
    /// The file contents. Comments of a hand-written file are not kept
    /// (the previous file stays as `.bak`).
    pub fn to_toml(&self) -> Result<String, toml::ser::Error> {
        toml::to_string(self)
    }

    pub fn parse(text: &str) -> Result<Self, toml::de::Error> {
        let mut cfg: Config = toml::from_str(text)?;
        cfg.settings.scan_interval_ms = cfg
            .settings
            .scan_interval_ms
            .clamp(MIN_INTERVAL_MS, MAX_INTERVAL_MS);
        Ok(cfg)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_example_config() {
        let text = include_str!("../config.example.toml");
        let cfg = Config::parse(text).expect("config.example.toml must parse");
        assert!(!cfg.rules.is_empty());
    }

    #[test]
    fn clamps_interval() {
        let cfg = Config::parse("[settings]\nscan_interval_ms = 1\n").unwrap();
        assert_eq!(cfg.settings.scan_interval_ms, MIN_INTERVAL_MS);
    }

    #[test]
    fn what_is_saved_reads_back() {
        let mut cfg = Config::parse(include_str!("../config.example.toml")).unwrap();
        cfg.settings.theme = "dark".into();
        assert_eq!(Config::parse(&cfg.to_toml().unwrap()).unwrap(), cfg);
        assert_eq!(Config::default().settings.theme, "auto");
    }

    #[test]
    fn language_defaults_to_auto() {
        assert_eq!(Config::parse("").unwrap().settings.language, "auto");
    }
}
