// SPDX-License-Identifier: GPL-3.0-only
//! Affix: feather-light CPU affinity and CPU Sets manager for Windows.
//!
//! One .exe. Default: tray icon + watcher, no window. The settings window is
//! created only on demand and destroyed when closed.
//! Design: docs/PLAN.md · Safety rules: SECURITY.md · Languages: docs/LOCALIZATION.md.

// Release builds have no console window; debug builds keep it for logs.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[cfg(windows)]
mod app;
#[cfg_attr(not(windows), allow(dead_code))]
mod autostart;
mod config;
#[cfg_attr(not(windows), allow(dead_code))]
mod dok;
#[cfg_attr(not(windows), allow(dead_code))]
mod draw;
#[cfg_attr(not(windows), allow(dead_code))]
mod editor;
#[cfg(windows)]
mod elevated;
#[cfg_attr(not(windows), allow(dead_code))]
mod flyout;
mod i18n;
#[cfg_attr(not(windows), allow(dead_code))]
mod layout;
#[cfg_attr(not(windows), allow(dead_code))]
mod log;
#[cfg(windows)]
mod menu;
#[cfg_attr(not(windows), allow(dead_code))]
mod paths;
mod process;
mod rules;
mod safety;
#[cfg_attr(not(windows), allow(dead_code))]
mod status;
#[cfg(windows)]
mod theme;
mod topology;
#[cfg(windows)]
mod tray;
#[cfg(windows)]
mod ui;
#[cfg_attr(not(windows), allow(dead_code))]
mod update;
mod watcher;

/// Product version. Single source: version.txt (checked by build.rs).
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

fn main() {
    if std::env::args().any(|a| a == "--version") {
        println!("Affix {VERSION}");
        return;
    }

    #[cfg(windows)]
    {
        let args: Vec<String> = std::env::args().skip(1).collect();
        let has = |flag: &str| args.iter().any(|a| a == flag);
        let argument = |n: usize| args.get(n).map(String::as_str);
        // The administrator copy and its helpers (SECURITY.md 8). Decided by
        // the first argument alone, before any file is touched.
        // Not for the file picker: other programs' shell extensions load there.
        if argument(0) != Some("--browse") {
            system_libraries_only();
        }
        match argument(0) {
            Some("--elevated") => {
                let in_place = autostart::program_files()
                    .zip(autostart::current_exe())
                    .is_some_and(|(files, exe)| autostart::is_elevated_exe(&exe, &files));
                if !in_place {
                    std::process::exit(1);
                }
                app::set_elevated();
                std::process::exit(tray::run());
            }
            Some("--elevated-install") => {
                app::set_elevated();
                std::process::exit(elevated::install(argument(1), argument(2)));
            }
            Some("--elevated-remove") => {
                app::set_elevated();
                std::process::exit(elevated::remove());
            }
            _ => {}
        }
        if has("--licenses") {
            std::process::exit(print_licenses());
        }
        if has("--topology") {
            std::process::exit(print_topology());
        }
        if has("--watch") {
            std::process::exit(cli::watch());
        }
        if let Some(position) = args.iter().position(|a| a == "--inspect") {
            std::process::exit(cli::inspect(args.get(position + 1).map(String::as_str)));
        }
        // Asked for by the tray or the settings window (SECURITY.md 6).
        if argument(0) == Some("--check-update") {
            std::process::exit(update::check_process());
        }
        // Used by the settings window only.
        if let Some(position) = args.iter().position(|a| a == "--browse") {
            std::process::exit(ui::browse_process(
                args.get(position + 1).map(String::as_str),
            ));
        }
        std::process::exit(tray::run());
    }

    #[cfg(not(windows))]
    {
        eprintln!("Affix runs on Windows 10/11 x64 only.");
        std::process::exit(1);
    }
}

#[cfg(windows)]
mod cli;

/// Libraries loaded from now on, also by Windows itself, come from System32:
/// never from the folder of the `.exe`, which the UAC helper shares with
/// programs that have no administrator rights (build.rs does the imports).
#[cfg(windows)]
fn system_libraries_only() {
    use windows::Win32::System::LibraryLoader::{
        LOAD_LIBRARY_SEARCH_SYSTEM32, SetDefaultDllDirectories,
    };
    // SAFETY: no pointers.
    if unsafe { SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_SYSTEM32) }.is_err() {
        // Fail closed: nothing runs with an open search path.
        std::process::exit(1);
    }
}

/// `affix --licenses`: the single `.exe` carries its own license texts.
#[cfg(windows)]
fn print_licenses() -> i32 {
    use std::io::Write as _;

    attach_parent_console();
    let text = [
        include_str!("../NOTICE.md"),
        include_str!("../LICENSE"),
        include_str!("../assets/third-party.txt"),
    ]
    .join("\n");
    // A closed pipe is not worth a panic.
    let _ = std::io::stdout().write_all(text.as_bytes());
    0
}

/// `affix --topology`. Returns the exit code.
#[cfg(windows)]
fn print_topology() -> i32 {
    use std::io::Write as _;

    attach_parent_console();
    let (i18n, _) = app::language("auto");
    let (text, code) = match topology::read() {
        Ok(t) => (t.report(&i18n), 0),
        Err(e) => {
            let error = format!("0x{:08X}", e.code().0);
            let mut text = i18n.t_args("error.topology", &[("code", &error)]);
            text.push('\n');
            (text, 1)
        }
    };
    // A closed pipe is not worth a panic.
    let _ = std::io::stdout().write_all(text.as_bytes());
    code
}

/// Release builds have no console of their own: borrow the caller's, unless
/// the output is already redirected to a file or a pipe.
#[cfg(windows)]
fn attach_parent_console() {
    use windows::Win32::System::Console::{
        ATTACH_PARENT_PROCESS, AttachConsole, GetStdHandle, STD_OUTPUT_HANDLE,
    };

    // SAFETY: GetStdHandle takes no pointers.
    let redirected = unsafe { GetStdHandle(STD_OUTPUT_HANDLE) }.is_ok_and(|h| !h.is_invalid());
    if !redirected {
        // SAFETY: AttachConsole takes no pointers. Failure (no parent console)
        // only means there is nowhere to print.
        let _ = unsafe { AttachConsole(ATTACH_PARENT_PROCESS) };
    }
}

/// First Windows display language, e.g. "pl-PL"; empty when unknown.
#[cfg(windows)]
fn system_ui_language() -> String {
    use windows::Win32::Globalization::{GetUserPreferredUILanguages, MUI_LANGUAGE_NAME};
    use windows::core::PWSTR;

    let mut buffer = [0u16; 512];
    let mut count = 0u32;
    let mut len = buffer.len() as u32;
    // SAFETY: `len` is the capacity of `buffer` in UTF-16 units and every
    // pointer stays valid for the whole call.
    let result = unsafe {
        GetUserPreferredUILanguages(
            MUI_LANGUAGE_NAME,
            &mut count,
            Some(PWSTR(buffer.as_mut_ptr())),
            &mut len,
        )
    };
    if result.is_err() {
        return String::new();
    }
    // A list of NUL-terminated names; the first one is the preferred language.
    let first = buffer.split(|&c| c == 0).next().unwrap_or(&[]);
    String::from_utf16_lossy(first)
}
