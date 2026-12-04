// SPDX-License-Identifier: GPL-3.0-only
//! Process changes. Rule #1 (SECURITY.md): one handle for the whole
//! "verify identity -> change" cycle. An open handle keeps the process object
//! alive, so its PID cannot be reused between the check and the change.
//!
//! Allowed access rights (and NOTHING else):
//!   PROCESS_QUERY_LIMITED_INFORMATION  – image path, creation time, reading masks
//!   PROCESS_SET_LIMITED_INFORMATION    – SetProcessDefaultCpuSets
//!   PROCESS_SET_INFORMATION            – SetProcessAffinityMask
//! Forbidden: PROCESS_VM_READ / VM_WRITE / VM_OPERATION, PROCESS_ALL_ACCESS,
//! CREATE_THREAD, DUP_HANDLE, SeDebugPrivilege, threads, injection, drivers.
#![allow(dead_code)]

/// Instance identity: a PID alone means nothing.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct InstanceKey {
    pub pid: u32,
    /// Creation time from GetProcessTimes (FILETIME as u64).
    pub created: u64,
}

/// Result of one operation. A partial success is never cached as done.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    Applied,
    /// Affinity set, but clearing CPU Sets failed (or the other way round).
    Partial(&'static str),
    AccessDenied,
    IdentityMismatch,
    SkippedProtected,
    Failed(u32),
}

/// State before the first change, for "Restore all".
#[derive(Debug, Clone)]
pub struct Baseline {
    pub affinity: u64,
    pub cpu_set_ids: Vec<u32>,
}
