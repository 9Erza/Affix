// SPDX-License-Identifier: GPL-3.0-only
//! Where Affix keeps its files (docs/PLAN.md "Files", SECURITY.md 8). Pure.

use std::path::{Path, PathBuf};

/// Next to the `.exe`, this file switches portable mode on.
pub const PORTABLE_MARKER: &str = "affix.portable";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Mode {
    /// `%APPDATA%` and `%LOCALAPPDATA%`.
    Installed {
        appdata: Option<PathBuf>,
        local: Option<PathBuf>,
    },
    /// Config and user locales next to the `.exe`; the log stays local.
    Portable {
        folder: PathBuf,
        local: Option<PathBuf>,
    },
    /// The administrator copy: its own folder only, never the user's.
    Elevated { folder: PathBuf },
}

impl Mode {
    pub fn config_file(&self) -> Option<PathBuf> {
        match self {
            Self::Installed { appdata, .. } => appdata.as_deref().map(crate::config::path_in),
            Self::Portable { folder, .. } | Self::Elevated { folder } => {
                Some(folder.join("config.toml"))
            }
        }
    }

    /// Folder of user language files; none for the administrator copy.
    pub fn locales_dir(&self) -> Option<PathBuf> {
        match self {
            Self::Installed { appdata, .. } => {
                appdata.as_deref().map(|a| a.join("Affix").join("locales"))
            }
            Self::Portable { folder, .. } => Some(folder.join("locales")),
            Self::Elevated { .. } => None,
        }
    }

    pub fn log_file(&self) -> Option<PathBuf> {
        match self {
            Self::Installed { local, .. } | Self::Portable { local, .. } => {
                local.as_deref().map(|l| l.join("Affix").join("affix.log"))
            }
            Self::Elevated { folder } => Some(folder.join("affix.log")),
        }
    }

    pub fn elevated(&self) -> bool {
        matches!(self, Self::Elevated { .. })
    }
}

/// `path` for a message to the user: a folder in `known` (name, value) that it
/// starts with is written as `%NAME%`, ignoring ASCII case. The first one wins.
pub fn short(path: &Path, known: &[(&str, Option<String>)]) -> String {
    let full = path.display().to_string();
    for (name, folder) in known {
        let Some(folder) = folder.as_deref().map(|f| f.trim_end_matches('\\')) else {
            continue;
        };
        let rest = full.get(folder.len()..);
        let same = full
            .get(..folder.len())
            .is_some_and(|start| start.eq_ignore_ascii_case(folder));
        if let Some(rest) = rest.filter(|r| same && !folder.is_empty() && r.starts_with('\\')) {
            return format!("%{name}%{rest}");
        }
    }
    full
}

/// `exe_dir` = folder of the running `.exe`.
pub fn detect(
    elevated: bool,
    exe_dir: Option<&Path>,
    appdata: Option<PathBuf>,
    local: Option<PathBuf>,
) -> Mode {
    match exe_dir {
        Some(folder) if elevated => Mode::Elevated {
            folder: folder.to_owned(),
        },
        Some(folder) if folder.join(PORTABLE_MARKER).is_file() => Mode::Portable {
            folder: folder.to_owned(),
            local,
        },
        // Elevated without a known folder: no files at all.
        _ if elevated => Mode::Installed {
            appdata: None,
            local: None,
        },
        _ => Mode::Installed { appdata, local },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn user() -> (Option<PathBuf>, Option<PathBuf>) {
        (Some("roaming".into()), Some("local".into()))
    }

    #[test]
    fn user_folders_are_not_spelled_out() {
        let known = [
            ("APPDATA", Some(r"C:\Users\Ann\AppData\Roaming".to_owned())),
            ("USERPROFILE", Some(r"C:\Users\Ann".to_owned())),
        ];
        let show = |p: &str| short(Path::new(p), &known);
        assert_eq!(
            show(r"c:\users\ann\appdata\roaming\Affix\config.toml"),
            r"%APPDATA%\Affix\config.toml"
        );
        assert_eq!(show(r"C:\Users\Ann\a.toml"), r"%USERPROFILE%\a.toml");
        assert_eq!(show(r"C:\Users\Annabel\a.toml"), r"C:\Users\Annabel\a.toml");
        assert_eq!(show(r"D:\Zażółć\a.toml"), r"D:\Zażółć\a.toml");
    }

    #[test]
    fn installed_portable_and_elevated_folders() {
        let folder = std::env::temp_dir().join(format!("affix-paths-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let (a, l) = user();
        let installed = detect(false, Some(&folder), a.clone(), l.clone());
        assert_eq!(
            installed.config_file().unwrap(),
            Path::new("roaming").join("Affix").join("config.toml")
        );

        std::fs::write(folder.join(PORTABLE_MARKER), "").unwrap();
        let portable = detect(false, Some(&folder), a.clone(), l.clone());
        assert_eq!(portable.config_file().unwrap(), folder.join("config.toml"));
        assert_eq!(portable.locales_dir().unwrap(), folder.join("locales"));
        assert!(portable.log_file().unwrap().starts_with("local"));

        // The marker means nothing to the administrator copy.
        let elevated = detect(true, Some(&folder), a.clone(), l.clone());
        assert!(elevated.elevated());
        assert_eq!(elevated.locales_dir(), None);
        for file in [elevated.config_file(), elevated.log_file()] {
            assert!(file.unwrap().starts_with(&folder));
        }
        assert_eq!(detect(true, None, a, l).config_file(), None);
        let _ = std::fs::remove_dir_all(folder);
    }
}
