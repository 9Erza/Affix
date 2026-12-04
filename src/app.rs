// SPDX-License-Identifier: GPL-3.0-only
//! Start-up shared by the tray and `--watch`: folders, languages, config,
//! rules. Messages for the user are translated; details for the log are not.

use std::path::{Path, PathBuf};

use crate::config::{self, Config};
use crate::i18n::I18n;
use crate::rules::{RuleError, RuleSet};
use crate::{process, system_ui_language, topology};

/// A user locale file larger than this is not read.
const MAX_LOCALE_BYTES: u64 = 256 * 1024;

fn appdata() -> Option<PathBuf> {
    std::env::var_os("APPDATA").map(PathBuf::from)
}

/// Contents of `%APPDATA%\Affix\locales\*.toml`, in name order.
fn user_locales() -> Vec<String> {
    let Some(folder) = appdata().map(|a| a.join("Affix").join("locales")) else {
        return Vec::new();
    };
    let Ok(entries) = std::fs::read_dir(folder) else {
        return Vec::new();
    };
    let mut files: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .filter(|e| e.metadata().is_ok_and(|m| m.len() <= MAX_LOCALE_BYTES))
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "toml"))
        .collect();
    files.sort();
    files
        .iter()
        .filter_map(|p| std::fs::read_to_string(p).ok())
        .collect()
}

/// The language for `setting`, plus problems found in user locale files.
pub fn language(setting: &str) -> (I18n, Vec<String>) {
    let (mut i18n, problems) = I18n::load(&user_locales());
    i18n.select(setting, &system_ui_language());
    (i18n, problems)
}

#[derive(Debug)]
pub enum LoadError {
    NoAppdata,
    /// There is no config file (yet).
    Missing(PathBuf),
    Read(PathBuf, String),
    Invalid(PathBuf, String),
}

impl LoadError {
    pub fn message(&self, i18n: &I18n) -> String {
        let in_file = |key: &str, file: &Path, detail: &str| {
            i18n.t_args(
                key,
                &[("file", &file.display().to_string()), ("detail", detail)],
            )
        };
        match self {
            Self::NoAppdata => i18n.t("error.no_appdata").to_owned(),
            Self::Missing(file) => in_file("error.config_read", file, i18n.t("error.not_found")),
            Self::Read(file, detail) => in_file("error.config_read", file, detail),
            Self::Invalid(file, detail) => in_file("error.config_invalid", file, detail),
        }
    }
}

/// Where the config file is expected.
pub fn config_file() -> Option<PathBuf> {
    appdata().map(|a| config::path_in(&a))
}

pub fn load_config() -> Result<Config, LoadError> {
    let file = config_file().ok_or(LoadError::NoAppdata)?;
    let text = match std::fs::read_to_string(&file) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return Err(LoadError::Missing(file));
        }
        Err(e) => return Err(LoadError::Read(file, e.to_string())),
    };
    Config::parse(&text).map_err(|e| LoadError::Invalid(file, e.message().to_owned()))
}

/// Saves atomically: `.tmp`, then `ReplaceFileW`; the previous file stays as
/// `.bak`. A previous file that cannot be parsed is also kept aside.
/// Err = detail for the user.
pub fn save_config(config: &Config) -> Result<(), String> {
    let file = config_file().ok_or("APPDATA")?;
    let text = config.to_toml().map_err(|e| e.to_string())?;
    let io = |e: std::io::Error| e.to_string();
    if let Some(folder) = file.parent() {
        std::fs::create_dir_all(folder).map_err(io)?;
    }
    if let Ok(old) = std::fs::read(&file)
        && std::str::from_utf8(&old).map_or(true, |t| Config::parse(t).is_err())
    {
        let seconds = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        let broken = file.with_extension(format!("toml.broken-{seconds}"));
        std::fs::write(broken, old).map_err(io)?;
    }
    let temp = file.with_extension("toml.tmp");
    {
        use std::io::Write as _;
        let mut out = std::fs::File::create(&temp).map_err(io)?;
        out.write_all(text.as_bytes()).map_err(io)?;
        out.sync_all().map_err(io)?;
    }
    if file.exists() {
        replace(&file, &temp, &file.with_extension("toml.bak"))
    } else {
        std::fs::rename(&temp, &file).map_err(io)
    }
}

fn replace(file: &Path, with: &Path, backup: &Path) -> Result<(), String> {
    use std::os::windows::ffi::OsStrExt as _;
    use windows::Win32::Storage::FileSystem::{REPLACE_FILE_FLAGS, ReplaceFileW};
    use windows::core::PCWSTR;

    let wide = |p: &Path| -> Vec<u16> { p.as_os_str().encode_wide().chain(Some(0)).collect() };
    let (file, with, backup) = (wide(file), wide(with), wide(backup));
    // SAFETY: three NUL-terminated paths that outlive the call.
    unsafe {
        ReplaceFileW(
            PCWSTR(file.as_ptr()),
            PCWSTR(with.as_ptr()),
            PCWSTR(backup.as_ptr()),
            REPLACE_FILE_FLAGS(0),
            None,
            None,
        )
    }
    .map_err(|e| e.to_string())
}

pub struct Compiled {
    pub rules: RuleSet,
    pub errors: Vec<RuleError>,
    pub windows_dir: String,
}

#[derive(Debug)]
pub enum CompileError {
    Topology(String),
    MultiGroup,
}

impl CompileError {
    pub fn message(&self, i18n: &I18n) -> String {
        match self {
            Self::Topology(code) => i18n.t_args("error.topology", &[("code", code)]),
            Self::MultiGroup => i18n.t("topology.multi_group").to_owned(),
        }
    }
}

/// Checks the rules against this computer.
pub fn compile(config: &Config) -> Result<Compiled, CompileError> {
    let topology =
        topology::read().map_err(|e| CompileError::Topology(format!("0x{:08X}", e.code().0)))?;
    if topology.multi_group() {
        return Err(CompileError::MultiGroup);
    }
    // Without the Windows folder the "never changed" rule cannot be checked.
    let windows_dir =
        process::windows_dir().ok_or_else(|| CompileError::Topology("windir".into()))?;
    let processors: Vec<(u32, u32)> = topology
        .cpus
        .iter()
        .map(|c| (c.index, c.cpu_set_id))
        .collect();
    let (rules, errors) = RuleSet::compile(&config.rules, &processors, &windows_dir);
    Ok(Compiled {
        rules,
        errors,
        windows_dir,
    })
}

/// One rejected rule, for the user.
pub fn rule_error_line(i18n: &I18n, error: &RuleError) -> String {
    i18n.t_args(
        "rule_error.line",
        &[
            ("number", &error.number.to_string()),
            ("exe", &error.exe),
            ("problem", i18n.t(error.problem.key())),
        ],
    )
}
