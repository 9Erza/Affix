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
        .map(|r| {
            let mode = match r.mode {
                Mode::Affinity => "mode.affinity",
                Mode::CpuSets => "mode.cpu_sets",
            };
            let program = r.path.as_deref().unwrap_or(&r.exe);
            let cpus = topology::ranges(&r.cpus);
            // Disabled rules are copied too, so they are listed too.
            let off = if r.enabled {
                String::new()
            } else {
                format!(" ({})", i18n.t("admin.rule_off"))
            };
            format!("• {program}: {}, LP {cpus}{off}", i18n.t(mode))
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
    // Before any question: this `.exe` can be renamed and another put in its
    // place while the user reads (SECURITY.md 8). Held until the copy is made.
    let own = std::env::current_exe().and_then(|exe| autostart::pinned(&exe));
    let (Some(user), Some(source)) = (user, source) else {
        return FAILED;
    };
    if !autostart::user_name().is_some_and(|own| autostart::same(&own, user)) {
        message(&system, system.t("admin.wrong_user"), MB_OK | MB_ICONERROR);
        return FAILED;
    }
    let (_pin, image) = match own {
        Ok(own) => own,
        Err(e) => return failed(&system, &e.to_string()),
    };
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
    match autostart::install(user, &text, &image) {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_copied_rule_is_listed() {
        let text = "[[rule]]\nexe = \"a.exe\"\nmode = \"affinity\"\ncpus = [0]\nenabled = false\n";
        let config = Config::parse(text).unwrap();
        let (mut i18n, _) = I18n::load(&[]);
        i18n.select("en", "");
        let mode = i18n.t("mode.affinity");
        let wanted = format!("• a.exe: {mode}, LP 0 (off)");
        assert_eq!(lines(&i18n, &config), wanted);
    }
}
