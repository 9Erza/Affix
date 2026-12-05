// SPDX-License-Identifier: GPL-3.0-only
//! Start-up shared by the tray and `--watch`: folders, languages, config,
//! rules. Messages for the user are translated; details for the log are not.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use crate::config::{self, Config, Loaded, ReadError};
use crate::i18n::I18n;
use crate::paths::{self, Mode};
use crate::rules::{RuleError, RuleSet};
use crate::{process, system_ui_language, topology};

/// A user locale file larger than this is not read.
const MAX_LOCALE_BYTES: u64 = 256 * 1024;

static MODE: OnceLock<Mode> = OnceLock::new();

fn detect(elevated: bool) -> Mode {
    let exe = std::env::current_exe().ok();
    let var = |name| std::env::var_os(name).map(PathBuf::from);
    paths::detect(
        elevated,
        exe.as_deref().and_then(Path::parent),
        var("APPDATA"),
        var("LOCALAPPDATA"),
    )
}

/// Which folders this process uses; decided once.
pub fn mode() -> &'static Mode {
    MODE.get_or_init(|| detect(false))
}

/// For the administrator copy and its helpers; call before anything else.
pub fn set_elevated() {
    let _ = MODE.set(detect(true));
}

/// Contents of the user's `locales\*.toml`, in name order.
fn user_locales() -> Vec<String> {
    let Some(folder) = mode().locales_dir() else {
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

/// A path as the user is shown it.
fn shown(file: &Path) -> String {
    let var = |name| std::env::var(name).ok();
    paths::short(
        file,
        &[
            ("APPDATA", var("APPDATA")),
            ("USERPROFILE", var("USERPROFILE")),
        ],
    )
}

impl LoadError {
    /// The notification: one short sentence. The detail goes to the log.
    pub fn notice(&self, i18n: &I18n) -> String {
        let say = |key: &str, file: &Path| i18n.t_args(key, &[("file", &shown(file))]);
        match self {
            Self::NoAppdata => self.message(i18n),
            Self::Missing(file) | Self::Read(file, _) => say("notice.config_read", file),
            Self::Invalid(file, _) => say("notice.config_invalid", file),
        }
    }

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
    mode().config_file()
}

fn seconds() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// The config; a damaged file is replaced by its backup.
pub fn load_config() -> Result<Loaded, LoadError> {
    let file = config_file().ok_or(LoadError::NoAppdata)?;
    config::read(&file, seconds()).map_err(|e| match e {
        ReadError::Missing => LoadError::Missing(file),
        ReadError::Read(detail) => LoadError::Read(file, detail),
        ReadError::Invalid(detail) => LoadError::Invalid(file, detail),
    })
}

/// `error.config_broken` for a recovery.
pub fn recovered_message(i18n: &I18n, broken: &Path) -> String {
    i18n.t_args("error.config_broken", &[("file", &shown(broken))])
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
        let broken = config::broken_name(&file, seconds());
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
