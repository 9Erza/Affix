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

use crate::i18n::I18n;

/// Instance identity: a PID alone means nothing.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct InstanceKey {
    pub pid: u32,
    /// Creation time from GetProcessTimes (FILETIME as u64).
    pub created: u64,
}

/// Result of one operation. A partial success is never cached as done.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Outcome {
    Applied,
    /// One half of a mode was applied; the value is the i18n key of the reason.
    Partial(&'static str),
    AccessDenied,
    /// The process may be queried but not changed (typically run as administrator).
    NeedsAdmin,
    IdentityMismatch,
    SkippedProtected,
    Failed(u32),
}

impl Outcome {
    /// Status text shown to the user.
    pub fn status(&self, i18n: &I18n) -> String {
        match self {
            Self::Applied => i18n.t("status.applied").into(),
            Self::Partial(reason) => i18n.t_args("status.partial", &[("reason", i18n.t(reason))]),
            Self::AccessDenied => i18n.t("status.access_denied").into(),
            Self::NeedsAdmin => i18n.t("status.needs_admin").into(),
            Self::IdentityMismatch => i18n.t("status.identity_mismatch").into(),
            Self::SkippedProtected => i18n.t("status.protected").into(),
            Self::Failed(code) => i18n.t_args("status.failed", &[("code", &code.to_string())]),
        }
    }
}

/// State before the first change, for "Restore all".
#[derive(Debug, Clone)]
pub struct Baseline {
    pub affinity: u64,
    pub cpu_set_ids: Vec<u32>,
}

/// What `--inspect` shows.
#[derive(Debug)]
pub struct Inspection {
    pub path: Option<String>,
    pub affinity: u64,
    pub system_affinity: u64,
    pub cpu_set_ids: Vec<u32>,
}

#[cfg(windows)]
pub use win::{WindowsBackend, image_path, inspect, pids, programs, snapshot, windows_dir};

#[cfg(windows)]
mod win {
    use windows::Win32::Foundation::{
        CloseHandle, ERROR_ACCESS_DENIED, ERROR_INSUFFICIENT_BUFFER, ERROR_INVALID_PARAMETER,
        ERROR_NO_MORE_FILES, FILETIME, HANDLE,
    };
    use windows::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
        TH32CS_SNAPPROCESS,
    };
    use windows::Win32::System::ProcessStatus::K32EnumProcesses;
    use windows::Win32::System::RemoteDesktop::ProcessIdToSessionId;
    use windows::Win32::System::SystemInformation::GetSystemWindowsDirectoryW;
    use windows::Win32::System::Threading::{
        GetProcessAffinityMask, GetProcessDefaultCpuSets, GetProcessTimes, OpenProcess,
        PROCESS_ACCESS_RIGHTS, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
        PROCESS_SET_INFORMATION, PROCESS_SET_LIMITED_INFORMATION, QueryFullProcessImageNameW,
        SetProcessAffinityMask, SetProcessDefaultCpuSets,
    };
    use windows::core::{Error, PWSTR, Result};

    use super::{Baseline, Inspection, InstanceKey, Outcome};
    use crate::config::Mode;
    use crate::rules::{CompiledRule, RuleSet, file_name};
    use crate::safety;
    use crate::watcher::{Backend, Drift, Report};

    /// Win32 error code inside an HRESULT.
    fn code(error: &Error) -> u32 {
        (error.code().0 & 0xFFFF) as u32
    }

    fn is(error: &Error, win32: windows::Win32::Foundation::WIN32_ERROR) -> bool {
        error.code() == win32.to_hresult()
    }

    /// Closes the handle when dropped. No handle outlives one operation.
    struct Handle(HANDLE);

    impl Drop for Handle {
        fn drop(&mut self) {
            // SAFETY: the handle is owned by this value and closed once.
            let _ = unsafe { CloseHandle(self.0) };
        }
    }

    impl Handle {
        fn open(pid: u32, rights: PROCESS_ACCESS_RIGHTS) -> Result<Self> {
            // SAFETY: OpenProcess takes no pointers.
            unsafe { OpenProcess(rights, false, pid) }.map(Self)
        }

        fn created(&self) -> Result<u64> {
            let mut times = [FILETIME::default(); 4];
            let [created, exited, kernel, user] = &mut times;
            // SAFETY: the handle is open and the four pointers are writable.
            unsafe { GetProcessTimes(self.0, created, exited, kernel, user)? };
            Ok((u64::from(times[0].dwHighDateTime) << 32) | u64::from(times[0].dwLowDateTime))
        }

        fn path(&self) -> Option<String> {
            let mut buffer = vec![0u16; 32_768];
            let mut len = buffer.len() as u32;
            // SAFETY: `len` is the capacity of `buffer`; both outlive the call.
            unsafe {
                QueryFullProcessImageNameW(
                    self.0,
                    PROCESS_NAME_WIN32,
                    PWSTR(buffer.as_mut_ptr()),
                    &mut len,
                )
            }
            .ok()?;
            buffer.get(..len as usize).map(String::from_utf16_lossy)
        }

        /// (process mask, system mask).
        fn affinity(&self) -> Result<(u64, u64)> {
            let (mut process, mut system) = (0usize, 0usize);
            // SAFETY: the handle is open and both pointers are writable.
            unsafe { GetProcessAffinityMask(self.0, &mut process, &mut system)? };
            Ok((process as u64, system as u64))
        }

        /// Default CPU Set IDs, ascending; empty = none assigned.
        fn cpu_sets(&self) -> Result<Vec<u32>> {
            let mut needed = 0u32;
            // SAFETY: no buffer, only the required count is written.
            let ok = unsafe { GetProcessDefaultCpuSets(self.0, None, &mut needed) };
            if ok.as_bool() {
                return Ok(Vec::new());
            }
            let error = Error::from_thread();
            if !is(&error, ERROR_INSUFFICIENT_BUFFER) {
                return Err(error);
            }
            let mut ids = vec![0u32; needed as usize];
            // SAFETY: the slice carries its own length.
            unsafe { GetProcessDefaultCpuSets(self.0, Some(&mut ids), &mut needed) }.ok()?;
            ids.truncate(needed as usize);
            ids.sort_unstable();
            Ok(ids)
        }

        fn set_affinity(&self, mask: u64) -> Result<()> {
            // SAFETY: the handle is open; the mask is a plain value.
            unsafe { SetProcessAffinityMask(self.0, mask as usize) }
        }

        /// None removes the assignment.
        fn set_cpu_sets(&self, ids: Option<&[u32]>) -> Result<()> {
            // SAFETY: the handle is open; the slice carries its own length.
            unsafe { SetProcessDefaultCpuSets(self.0, ids) }.ok()
        }
    }

    /// PIDs of every process, in the system's order; no process is opened.
    /// None when they cannot be listed.
    pub fn pids() -> Option<Vec<u32>> {
        let mut ids = vec![0u32; 1024];
        loop {
            let size = u32::try_from(size_of_val(ids.as_slice())).ok()?;
            let mut written = 0u32;
            // SAFETY: `size` is the byte length of `ids`; `written` is writable.
            unsafe { K32EnumProcesses(ids.as_mut_ptr(), size, &mut written) }
                .ok()
                .ok()?;
            // A full buffer may mean there are more.
            if written < size {
                ids.truncate(written as usize / size_of::<u32>());
                return Some(ids);
            }
            ids.resize(ids.len() * 2, 0);
        }
    }

    /// PID and file name of every process.
    pub fn snapshot() -> std::result::Result<Vec<(u32, String)>, u32> {
        // SAFETY: no pointers; the handle is closed by `Handle`.
        let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }
            .map(Handle)
            .map_err(|e| code(&e))?;
        let mut entry = PROCESSENTRY32W {
            dwSize: size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut out = Vec::new();
        // SAFETY: `entry` is writable and dwSize is set.
        let mut next = unsafe { Process32FirstW(snapshot.0, &mut entry) };
        loop {
            match next {
                Ok(()) => {}
                Err(e) if is(&e, ERROR_NO_MORE_FILES) => return Ok(out),
                Err(e) => return Err(code(&e)),
            }
            let name = entry.szExeFile.split(|&c| c == 0).next().unwrap_or(&[]);
            out.push((entry.th32ProcessID, String::from_utf16_lossy(name)));
            // SAFETY: same structure as above.
            next = unsafe { Process32NextW(snapshot.0, &mut entry) };
        }
    }

    /// The real Windows directory; None when it cannot be read.
    pub fn windows_dir() -> Option<String> {
        let mut buffer = [0u16; 512];
        // SAFETY: the slice carries its own length.
        let len = unsafe { GetSystemWindowsDirectoryW(Some(&mut buffer)) } as usize;
        if len == 0 {
            return None;
        }
        buffer.get(..len).map(String::from_utf16_lossy)
    }

    /// Session of a process whose handle is held, so the PID is stable.
    fn session_of(pid: u32) -> Option<u32> {
        let mut session = 0u32;
        // SAFETY: `session` is writable.
        unsafe { ProcessIdToSessionId(pid, &mut session) }
            .ok()
            .map(|()| session)
    }

    pub struct WindowsBackend {
        windows_dir: String,
    }

    impl WindowsBackend {
        pub fn new(windows_dir: String) -> Self {
            Self { windows_dir }
        }
    }

    fn done(created: Option<u64>, rule: Option<&CompiledRule>, outcome: Outcome) -> Report {
        Report::Done {
            created,
            rule: rule.cloned(),
            outcome,
            baseline: None,
        }
    }

    fn failed(error: Error) -> Outcome {
        if is(&error, ERROR_ACCESS_DENIED) {
            Outcome::AccessDenied
        } else {
            Outcome::Failed(code(&error))
        }
    }

    /// Changes the process behind `handle` according to the rule's mode.
    fn change(handle: &Handle, rule: &CompiledRule, system: u64, current: u64) -> Outcome {
        match rule.mode {
            // Hard limit first; leftover CPU Sets are then removed.
            Mode::Affinity => match handle.set_affinity(rule.mask) {
                Err(e) => failed(e),
                Ok(()) => match handle.set_cpu_sets(None) {
                    Ok(()) => Outcome::Applied,
                    Err(_) => Outcome::Partial("reason.cpu_sets_not_cleared"),
                },
            },
            // A narrowed affinity would override the preference: widen it.
            Mode::CpuSets => match handle.set_cpu_sets(Some(&rule.cpu_set_ids)) {
                Err(e) => failed(e),
                Ok(()) if current == system => Outcome::Applied,
                Ok(()) => match handle.set_affinity(system) {
                    Ok(()) => Outcome::Applied,
                    Err(_) => Outcome::Partial("reason.affinity_not_widened"),
                },
            },
        }
    }

    impl Backend for WindowsBackend {
        fn apply(&mut self, pid: u32, exe: &str, rules: &RuleSet, expected: Option<u64>) -> Report {
            // PID 0, PID 4 and Affix itself are never even opened.
            if safety::is_protected_pid(pid, std::process::id()) {
                return done(None, None, Outcome::SkippedProtected);
            }
            let rights = PROCESS_QUERY_LIMITED_INFORMATION
                | PROCESS_SET_LIMITED_INFORMATION
                | PROCESS_SET_INFORMATION;
            // Without the right to change it, a query-only handle still tells
            // whether a rule matches and which status is honest.
            let (opened, can_set) = match Handle::open(pid, rights) {
                Err(e) if is(&e, ERROR_ACCESS_DENIED) => {
                    (Handle::open(pid, PROCESS_QUERY_LIMITED_INFORMATION), false)
                }
                other => (other, true),
            };
            let handle = match opened {
                Ok(handle) => handle,
                // The PID no longer exists.
                Err(e) if is(&e, ERROR_INVALID_PARAMETER) => return Report::Gone,
                Err(e) => {
                    // Without a path only a name-only rule can be meant.
                    if rules.select(exe, None).is_none() {
                        return Report::NoRule { created: 0 };
                    }
                    let outcome = if is(&e, ERROR_ACCESS_DENIED) {
                        Outcome::AccessDenied
                    } else {
                        Outcome::Failed(code(&e))
                    };
                    return done(None, None, outcome);
                }
            };

            let created = match handle.created() {
                Ok(created) => created,
                Err(e) => return done(None, None, Outcome::Failed(code(&e))),
            };
            if expected.is_some_and(|expected| expected != created) {
                return done(Some(created), None, Outcome::IdentityMismatch);
            }
            let path = handle.path();
            // The snapshot name must still be this process's name.
            if path
                .as_deref()
                .is_some_and(|p| safety::normalize_exe(file_name(p)) != safety::normalize_exe(exe))
            {
                return done(Some(created), None, Outcome::IdentityMismatch);
            }
            let Some(rule) = rules.select(exe, path.as_deref()) else {
                return Report::NoRule { created };
            };
            if safety::is_refused(exe, path.as_deref(), session_of(pid), &self.windows_dir) {
                return done(Some(created), Some(rule), Outcome::SkippedProtected);
            }
            if !can_set {
                return done(Some(created), Some(rule), Outcome::NeedsAdmin);
            }

            // No baseline, no change.
            let before = handle
                .affinity()
                .and_then(|masks| Ok((masks, handle.cpu_sets()?)));
            let ((current, system), cpu_set_ids) = match before {
                Ok(before) => before,
                Err(e) => return done(Some(created), Some(rule), Outcome::Failed(code(&e))),
            };
            Report::Done {
                created: Some(created),
                rule: Some(rule.clone()),
                outcome: change(&handle, rule, system, current),
                baseline: Some(Baseline {
                    affinity: current,
                    cpu_set_ids,
                }),
            }
        }

        fn restore(
            &mut self,
            key: &InstanceKey,
            exe: &str,
            baseline: &Baseline,
        ) -> Option<Outcome> {
            if safety::is_protected_pid(key.pid, std::process::id()) {
                return Some(Outcome::SkippedProtected);
            }
            let rights = PROCESS_QUERY_LIMITED_INFORMATION
                | PROCESS_SET_LIMITED_INFORMATION
                | PROCESS_SET_INFORMATION;
            let handle = match Handle::open(key.pid, rights) {
                Ok(handle) => handle,
                Err(e) if is(&e, ERROR_INVALID_PARAMETER) => return None,
                Err(e) => return Some(failed(e)),
            };
            // Same handle for the identity check and the change.
            match handle.created() {
                Ok(created) if created == key.created => {}
                Ok(_) => return None,
                Err(e) => return Some(failed(e)),
            }
            let path = handle.path();
            if safety::is_refused(exe, path.as_deref(), session_of(key.pid), &self.windows_dir) {
                return Some(Outcome::SkippedProtected);
            }
            // Affinity first: setting it can clear the CPU Sets.
            if let Err(e) = handle.set_affinity(baseline.affinity) {
                return Some(failed(e));
            }
            let ids = &baseline.cpu_set_ids;
            Some(
                match handle.set_cpu_sets((!ids.is_empty()).then_some(ids.as_slice())) {
                    Ok(()) => Outcome::Applied,
                    Err(e) => failed(e),
                },
            )
        }

        fn check(&mut self, key: &InstanceKey, rule: &CompiledRule) -> Drift {
            // Reading needs no right to change; a re-apply verifies again.
            let handle = match Handle::open(key.pid, PROCESS_QUERY_LIMITED_INFORMATION) {
                Ok(handle) => handle,
                Err(e) if is(&e, ERROR_INVALID_PARAMETER) => return Drift::Gone,
                Err(_) => return Drift::Unreadable,
            };
            match handle.created() {
                Ok(created) if created == key.created => {}
                Ok(_) => return Drift::Gone,
                Err(_) => return Drift::Unreadable,
            }
            let (Ok((affinity, system)), Ok(ids)) = (handle.affinity(), handle.cpu_sets()) else {
                return Drift::Unreadable;
            };
            let in_place = match rule.mode {
                Mode::Affinity => affinity == rule.mask && ids.is_empty(),
                Mode::CpuSets => affinity == system && ids == rule.cpu_set_ids,
            };
            if in_place {
                Drift::InPlace
            } else {
                Drift::Drifted
            }
        }
    }

    /// A running program offered in the settings window.
    pub fn programs(windows_dir: &str) -> Vec<(String, Option<String>)> {
        let own = std::process::id();
        let mut out: Vec<(String, Option<String>)> = snapshot()
            .unwrap_or_default()
            .into_iter()
            .filter(|(pid, name)| {
                // Services (session 0) and protected programs are never offered.
                !safety::is_protected_pid(*pid, own)
                    && !safety::is_protected_name(name)
                    && session_of(*pid).is_some_and(|s| s != 0)
            })
            .filter_map(|(pid, name)| {
                // Query-only: the name and the path, nothing else.
                let path = Handle::open(pid, PROCESS_QUERY_LIMITED_INFORMATION)
                    .ok()
                    .and_then(|h| h.path());
                let windows = path
                    .as_deref()
                    .is_some_and(|p| safety::is_under_windows_dir(p, windows_dir));
                (!windows).then_some((name, path))
            })
            .collect();
        out.sort_by_cached_key(|(name, path)| (name.to_lowercase(), path.clone()));
        out.dedup();
        out
    }

    /// The full path of a running program, through a query-only handle. For
    /// its icon, and only for instances a rule already covers.
    pub fn image_path(pid: u32) -> Option<String> {
        Handle::open(pid, PROCESS_QUERY_LIMITED_INFORMATION)
            .ok()
            .and_then(|h| h.path())
    }

    /// Read-only look at one process. Err = Win32 error code.
    pub fn inspect(pid: u32) -> std::result::Result<Inspection, u32> {
        let handle = Handle::open(pid, PROCESS_QUERY_LIMITED_INFORMATION).map_err(|e| code(&e))?;
        let (affinity, system_affinity) = handle.affinity().map_err(|e| code(&e))?;
        Ok(Inspection {
            path: handle.path(),
            affinity,
            system_affinity,
            cpu_set_ids: handle.cpu_sets().map_err(|e| code(&e))?,
        })
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn snapshot_contains_this_process() {
            let list = snapshot().expect("snapshot");
            assert!(list.iter().any(|(pid, _)| *pid == std::process::id()));
        }

        #[test]
        fn the_pid_list_contains_this_process() {
            let list = pids().expect("pids");
            assert!(list.contains(&std::process::id()));
        }

        #[test]
        fn this_process_can_be_inspected() {
            let seen = inspect(std::process::id()).expect("inspect");
            assert!(seen.path.is_some() && seen.affinity != 0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_status_is_translated() {
        let (mut i18n, _) = I18n::load(&[]);
        for lang in ["en", "pl"] {
            i18n.select(lang, "");
            for outcome in [
                Outcome::Applied,
                Outcome::Partial("reason.cpu_sets_not_cleared"),
                Outcome::Partial("reason.affinity_not_widened"),
                Outcome::AccessDenied,
                Outcome::NeedsAdmin,
                Outcome::IdentityMismatch,
                Outcome::SkippedProtected,
                Outcome::Failed(5),
            ] {
                let text = outcome.status(&i18n);
                assert!(!text.contains("status.") && !text.contains("reason."));
                assert!(!text.contains('{'));
            }
        }
    }
}
