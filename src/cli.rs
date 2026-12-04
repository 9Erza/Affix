// SPDX-License-Identifier: GPL-3.0-only
//! Headless commands: `--watch` and `--inspect <pid>`. All text through i18n.

use std::io::Write as _;
use std::sync::Arc;
use std::sync::atomic::{AtomicPtr, Ordering};
use std::time::Duration;

use windows::Win32::Foundation::HANDLE;
use windows::Win32::System::Console::SetConsoleCtrlHandler;
use windows::Win32::System::Threading::SetEvent;
use windows::core::BOOL;

use crate::i18n::I18n;
use crate::process::{self, Outcome, WindowsBackend};
use crate::watcher::{self, Control, Engine, Event, EventKind, MAX_DRIFT_REAPPLIES};
use crate::{app, attach_parent_console, topology};

/// A closed pipe is not worth a panic.
fn print(line: &str) {
    let _ = writeln!(std::io::stdout(), "{line}");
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
    let (system, _) = app::language("auto");
    let loaded = app::load_config().map_err(|e| e.message(&system))?;
    let config = loaded.config;
    let (i18n, _) = app::language(&config.settings.language);

    if let Some(broken) = &loaded.recovered_from {
        print(&app::recovered_message(&i18n, broken));
    }
    let compiled = app::compile(&config).map_err(|e| e.message(&i18n))?;
    for error in &compiled.errors {
        print(&app::rule_error_line(&i18n, error));
    }
    let rules = compiled.rules;
    if rules.is_empty() {
        let shown = app::config_file().map(|f| f.display().to_string());
        return Err(i18n.t_args("watch.no_rules", &[("file", &shown.unwrap_or_default())]));
    }

    let start_error = |detail: String| i18n.t_args("error.start", &[("detail", &detail)]);
    let control =
        Arc::new(Control::new().map_err(|e| start_error(format!("0x{:08X}", e.code().0)))?);
    stop_on_ctrl_c(&control);
    print(&i18n.t_args("watch.started", &[("count", &rules.len().to_string())]));

    let interval = Duration::from_millis(config.settings.scan_interval_ms.into());
    let strings = i18n.clone();
    let thread = watcher::spawn(
        Engine::new(rules, interval),
        WindowsBackend::new(compiled.windows_dir),
        Arc::clone(&control),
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
        EventKind::Restored(Outcome::Applied) => i18n.t("status.restored").to_owned(),
        EventKind::Restored(outcome) => outcome.status(i18n),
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

fn stop_on_ctrl_c(control: &Control) {
    CTRL_EVENT.store(control.stop_handle().0, Ordering::SeqCst);
    // SAFETY: the handler is a plain function that lives as long as the program.
    // Without it Ctrl+C simply ends the process, which is also safe.
    let _ = unsafe { SetConsoleCtrlHandler(Some(on_console_event), true) };
}

/// `affix --inspect <pid>`: read-only. Returns the exit code.
pub fn inspect(argument: Option<&str>) -> i32 {
    attach_parent_console();
    let (i18n, _) = app::language("auto");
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
