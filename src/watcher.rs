// SPDX-License-Identifier: GPL-3.0-only
//! Watcher: ONE process snapshot per tick (CreateToolhelp32Snapshot), name
//! lookup in a HashMap, changes only for new instances. Drift check every
//! 10 s, at most 5 re-applies per instance, then stop with the "program keeps
//! changing its own settings" status. Stage 2.
#![allow(dead_code)]

pub const DRIFT_CHECK_SECS: u64 = 10;
pub const MAX_DRIFT_REAPPLIES: u32 = 5;
