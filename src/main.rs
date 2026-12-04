// SPDX-License-Identifier: GPL-3.0-only
//! Affix: feather-light CPU affinity and CPU Sets manager for Windows.
//!
//! One .exe. Default: tray icon + watcher, no window. The settings window is
//! created only on demand and destroyed when closed.
//! Design: docs/PLAN.md · Safety rules: SECURITY.md · Languages: docs/LOCALIZATION.md.

// Release builds have no console window; debug builds keep it for logs.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod config;
mod i18n;
mod process;
mod safety;
mod topology;
mod tray;
mod ui;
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
        // Stage 1+: single instance (named mutex), load config and locales,
        // read topology, start the watcher and the tray icon. See docs/PLAN.md.
    }

    #[cfg(not(windows))]
    {
        eprintln!("Affix runs on Windows 10/11 x64 only.");
        std::process::exit(1);
    }
}
