// SPDX-License-Identifier: GPL-3.0-only
//! Headless commands: `--watch` and `--inspect <pid>`. All text through i18n.

use std::io::Write as _;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicPtr, Ordering};
use std::time::Duration;

use windows::Win32::Foundation::HANDLE;
use windows::Win32::System::Console::SetConsoleCtrlHandler;
use windows::Win32::System::Threading::SetEvent;
use windows::core::BOOL;

use crate::config::{self, Config};
use crate::i18n::I18n;
use crate::process::{self, WindowsBackend};
use crate::rules::RuleSet;
use crate::watcher::{self, Engine, Event, EventKind, MAX_DRIFT_REAPPLIES, StopEvent};
use crate::{attach_parent_console, system_ui_language, topology};

/// A closed pipe is not worth a panic.
fn print(line: &str) {
    let _ = writeln!(std::io::stdout(), "{line}");
}

fn language(setting: &str) -> I18n {
    let (mut i18n, _) = I18n::load(&[]);
    i18n.select(setting, &system_ui_language());
    i18n
}

fn hresult(error: &windows::core::Error) -> String {
    format!("0x{:08X}", error.code().0)
}

/// `affix --watch`. Returns the exit code.
pub fn watch() -> i32 {
    attach_parent_console();
    match start_watching() {
        Ok(()) => 0,
        Err(message) => {
            print(&message);
            1
        }
    }
}

/// Err = translated message for the user.
fn start_watching() -> Result<(), String> {
    let i18n = language("auto");
    let appdata =
        std::env::var_os("APPDATA").ok_or_else(|| i18n.t("error.no_appdata").to_owned())?;
    let file: PathBuf = config::path_in(appdata.as_ref());
    let shown = file.display().to_string();
    let in_file = |key: &str, i18n: &I18n, detail: String| {
        i18n.t_args(key, &[("file", &shown), ("detail", &detail)])
    };
    let text = std::fs::read_to_string(&file)
        .map_err(|e| in_file("error.config_read", &i18n, e.to_string()))?;
    let config =
        Config::parse(&text).map_err(|e| in_file("error.config_invalid", &i18n, e.to_string()))?;
    let i18n = language(&config.settings.language);

    let topology_error = |code: String| i18n.t_args("error.topology", &[("code", &code)]);
    let topology = topology::read().map_err(|e| topology_error(hresult(&e)))?;
    if topology.multi_group() {
        return Err(i18n.t("topology.multi_group").to_owned());
    }
    // Without the Windows folder the "never changed" rule cannot be checked.
    let windows_dir = process::windows_dir().ok_or_else(|| topology_error("windir".into()))?;
    let processors: Vec<(u32, u32)> = topology
        .cpus
        .iter()
        .map(|c| (c.index, c.cpu_set_id))
        .collect();
    let (rules, errors) = RuleSet::compile(&config.rules, &processors, &windows_dir);
    for error in errors {
        print(&i18n.t_args(
            "rule_error.line",
            &[
                ("number", &error.number.to_string()),
                ("exe", &error.exe),
                ("problem", i18n.t(error.problem.key())),
            ],
        ));
    }
    if rules.is_empty() {
        return Err(i18n.t_args("watch.no_rules", &[("file", &shown)]));
    }

    let start_error = |detail: String| i18n.t_args("error.start", &[("detail", &detail)]);
    let stop = Arc::new(StopEvent::new().map_err(|e| start_error(hresult(&e)))?);
    stop_on_ctrl_c(&stop);
    print(&i18n.t_args("watch.started", &[("count", &rules.len().to_string())]));

    let interval = Duration::from_millis(config.settings.scan_interval_ms.into());
    let strings = i18n.clone();
    let thread = watcher::spawn(
        Engine::new(rules, interval),
        WindowsBackend::new(windows_dir),
        Arc::clone(&stop),
        move |event| print(&line(&strings, event)),
    )
    .map_err(|e| start_error(e.to_string()))?;
    // A panic aborts the process in release builds; nothing else to report.
    let _ = thread.join();
    CTRL_EVENT.store(std::ptr::null_mut(), Ordering::SeqCst);
    print(i18n.t("watch.stopped"));
    Ok(())
}

fn line(i18n: &I18n, event: Result<Event, u32>) -> String {
    let event = match event {
        Ok(event) => event,
        Err(code) => return i18n.t_args("error.snapshot", &[("code", &code.to_string())]),
    };
    let status = match event.kind {
        EventKind::Status(outcome) => outcome.status(i18n),
        EventKind::Reapply(count) => i18n.t_args(
            "watch.reapply",
            &[
                ("count", &count.to_string()),
                ("max", &MAX_DRIFT_REAPPLIES.to_string()),
            ],
        ),
        EventKind::Fighting => i18n.t("status.fighting").to_owned(),
    };
    i18n.t_args(
        "watch.line",
        &[
            ("exe", &event.exe),
            ("pid", &event.pid.to_string()),
            ("status", &status),
        ],
    )
}

/// The stop event, for the console control handler.
static CTRL_EVENT: AtomicPtr<core::ffi::c_void> = AtomicPtr::new(std::ptr::null_mut());

unsafe extern "system" fn on_console_event(_: u32) -> BOOL {
    let raw = CTRL_EVENT.load(Ordering::SeqCst);
    if raw.is_null() {
        return false.into();
    }
    // SAFETY: the pointer is cleared before the event handle is closed.
    let _ = unsafe { SetEvent(HANDLE(raw)) };
    true.into()
}

fn stop_on_ctrl_c(stop: &StopEvent) {
    CTRL_EVENT.store(stop.raw().0, Ordering::SeqCst);
    // SAFETY: the handler is a plain function that lives as long as the program.
    // Without it Ctrl+C simply ends the process, which is also safe.
    let _ = unsafe { SetConsoleCtrlHandler(Some(on_console_event), true) };
}

/// `affix --inspect <pid>`: read-only. Returns the exit code.
pub fn inspect(argument: Option<&str>) -> i32 {
    attach_parent_console();
    let i18n = language("auto");
    let Some(pid) = argument.and_then(|a| a.parse::<u32>().ok()) else {
        print(i18n.t("error.inspect_usage"));
        return 2;
    };
    let pid_text = pid.to_string();
    let seen = match process::inspect(pid) {
        Ok(seen) => seen,
        Err(code) => {
            print(&i18n.t_args(
                "error.inspect",
                &[("pid", &pid_text), ("code", &code.to_string())],
            ));
            return 1;
        }
    };
    let mask_line = |key: &str, mask: u64| {
        i18n.t_args(
            key,
            &[
                ("cpus", &topology::ranges(&topology::bits(mask))),
                ("mask", &format!("0x{mask:X}")),
            ],
        )
    };
    let ids = if seen.cpu_set_ids.is_empty() {
        i18n.t("inspect.none").to_owned()
    } else {
        let ids: Vec<String> = seen.cpu_set_ids.iter().map(u32::to_string).collect();
        ids.join(", ")
    };
    let path = seen
        .path
        .unwrap_or_else(|| i18n.t("inspect.unknown").to_owned());
    print(&i18n.t_args("inspect.pid", &[("pid", &pid_text)]));
    print(&i18n.t_args("inspect.path", &[("path", &path)]));
    print(&mask_line("inspect.affinity", seen.affinity));
    print(&mask_line("inspect.system", seen.system_affinity));
    print(&i18n.t_args("inspect.cpu_sets", &[("ids", &ids)]));
    0
}
