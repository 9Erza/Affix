// SPDX-License-Identifier: GPL-3.0-only
//! The helpers that run with a UAC prompt (SECURITY.md 8):
//! `--elevated-install <DOMAIN\user> <config file>` and `--elevated-remove`.
//! They use embedded languages only and write no log.

use std::path::Path;

use windows::Win32::UI::WindowsAndMessaging::{
    IDOK, MB_DEFBUTTON2, MB_ICONERROR, MB_ICONWARNING, MB_OK, MB_OKCANCEL, MB_SETFOREGROUND,
    MESSAGEBOX_STYLE, MessageBoxW,
};
use windows::core::PCWSTR;

use crate::config::{Config, Mode};
use crate::i18n::I18n;
use crate::{app, autostart, topology};

/// Exit codes the settings window understands.
pub const DONE: i32 = 0;
pub const FAILED: i32 = 1;
pub const CANCELLED: i32 = 2;

/// A confirmation longer than this would leave the screen.
const MAX_RULES: usize = 30;

fn message(i18n: &I18n, text: &str, style: MESSAGEBOX_STYLE) -> i32 {
    let wide = |t: &str| -> Vec<u16> { t.encode_utf16().chain(Some(0)).collect() };
    let (text, title) = (wide(text), wide(i18n.t("app.name")));
    // SAFETY: two NUL-terminated strings.
    unsafe {
        MessageBoxW(
            None,
            PCWSTR(text.as_ptr()),
            PCWSTR(title.as_ptr()),
            style | MB_SETFOREGROUND,
        )
    }
    .0
}

fn failed(i18n: &I18n, detail: &str) -> i32 {
    let text = i18n.t_args("admin.failed", &[("detail", detail)]);
    message(i18n, &text, MB_OK | MB_ICONERROR);
    FAILED
}

/// One line per rule, as the confirmation shows it.
fn lines(i18n: &I18n, config: &Config) -> String {
    let rules: Vec<String> = config
        .rules
        .iter()
        .filter(|r| r.enabled)
        .map(|r| {
            let mode = match r.mode {
                Mode::Affinity => "mode.affinity",
                Mode::CpuSets => "mode.cpu_sets",
            };
            let program = r.path.as_deref().unwrap_or(&r.exe);
            let cpus = topology::ranges(&r.cpus);
            format!("• {program}: {}, LP {cpus}", i18n.t(mode))
        })
        .collect();
    if rules.is_empty() {
        i18n.t("admin.no_rules").to_owned()
    } else {
        rules.join("\n")
    }
}

pub fn install(user: Option<&str>, source: Option<&str>) -> i32 {
    let system = app::language("auto").0;
    let (Some(user), Some(source)) = (user, source) else {
        return FAILED;
    };
    if !autostart::user_name().is_some_and(|own| autostart::same(&own, user)) {
        message(&system, system.t("admin.wrong_user"), MB_OK | MB_ICONERROR);
        return FAILED;
    }
    // Read once: what is confirmed is exactly what is written.
    let config = match std::fs::read_to_string(Path::new(source)) {
        Ok(text) => match Config::parse(&text) {
            Ok(config) => config,
            Err(e) => return failed(&system, e.message()),
        },
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Config::default(),
        Err(e) => return failed(&system, &e.to_string()),
    };
    let i18n = app::language(&config.settings.language).0;
    if autostart::disguised(&config.rules) || config.rules.len() > MAX_RULES {
        message(&i18n, i18n.t("admin.unsafe_rules"), MB_OK | MB_ICONERROR);
        return FAILED;
    }
    let question = i18n.t_args("admin.confirm", &[("rules", &lines(&i18n, &config))]);
    let style = MB_OKCANCEL | MB_ICONWARNING | MB_DEFBUTTON2;
    if message(&i18n, &question, style) != IDOK.0 {
        return CANCELLED;
    }
    let text = match config.to_toml() {
        Ok(text) => text,
        Err(e) => return failed(&i18n, &e.to_string()),
    };
    match autostart::install(user, &text) {
        Ok(()) => DONE,
        Err(detail) => failed(&i18n, &detail),
    }
}

pub fn remove() -> i32 {
    match autostart::remove() {
        Ok(()) => DONE,
        Err(detail) => failed(&app::language("auto").0, &detail),
    }
}
