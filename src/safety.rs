// SPDX-License-Identifier: GPL-3.0-only
//! Hard safety rules (SECURITY.md). Pure functions without WinAPI, so they
//! can be tested on any system.
#![allow(dead_code)] // Stage 2: remove once wired into the watcher.

/// System processes Affix never changes
/// (extended from PCO's ProcessService.SystemProcessBlacklist).
const PROTECTED: &[&str] = &[
    "system",
    "idle",
    "registry",
    "smss",
    "csrss",
    "wininit",
    "winlogon",
    "services",
    "lsass",
    "lsaiso",
    "svchost",
    "fontdrvhost",
    "dwm",
    "audiodg",
    "spoolsv",
    "conhost",
    "explorer",
    "sihost",
    "searchhost",
    "startmenuexperiencehost",
    "runtimebroker",
    "applicationframehost",
    "shellhost",
    "wmiprvse",
    "ctfmon",
    "taskhostw",
    "securityhealthservice",
    "msmpeng",
    "nissrv",
    "memcompression",
    "secure system",
    "taskmgr",
];

/// Normalized name: lower case, without the ".exe" suffix.
pub fn normalize_exe(name: &str) -> String {
    let lower = name.trim().to_lowercase();
    lower
        .strip_suffix(".exe")
        .map(str::to_owned)
        .unwrap_or(lower)
}

pub fn is_protected_name(name: &str) -> bool {
    let n = normalize_exe(name);
    PROTECTED.contains(&n.as_str())
}

/// True when the file lives under the Windows directory (System32, SysWOW64,
/// WinSxS...). Such processes are always skipped (fail-closed). An unknown path
/// returns false, but then a rule with `path` cannot match anyway.
pub fn is_under_windows_dir(path: &str, windows_dir: &str) -> bool {
    let p = path.trim().replace('/', "\\").to_lowercase();
    let w = windows_dir
        .trim()
        .trim_end_matches(['\\', '/'])
        .replace('/', "\\")
        .to_lowercase();
    !w.is_empty() && p.starts_with(&(w + "\\"))
}

/// Mask from a processor list; None when empty or outside the known processors.
/// `known` = mask of the group-0 processors visible on this system.
pub fn mask_from_cpus(cpus: &[u32], known: u64) -> Option<u64> {
    let mut mask = 0u64;
    for &c in cpus {
        if c >= 64 {
            return None;
        }
        mask |= 1u64 << c;
    }
    (mask != 0 && mask & !known == 0).then_some(mask)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn protected_names_ignore_case_and_ext() {
        assert!(is_protected_name("LSASS.EXE"));
        assert!(is_protected_name("dwm"));
        assert!(!is_protected_name("cs2.exe"));
    }

    #[test]
    fn windows_dir_detection() {
        assert!(is_under_windows_dir(
            r"C:\Windows\System32\notepad.exe",
            r"C:\Windows\"
        ));
        assert!(!is_under_windows_dir(
            r"C:\WindowsApps\x.exe",
            r"C:\Windows"
        ));
        assert!(!is_under_windows_dir(r"D:\Steam\cs2.exe", r"C:\Windows"));
    }

    #[test]
    fn mask_validation() {
        assert_eq!(mask_from_cpus(&[0, 2], 0xFF), Some(0b101));
        assert_eq!(mask_from_cpus(&[], 0xFF), None);
        assert_eq!(mask_from_cpus(&[9], 0xFF), None);
        assert_eq!(mask_from_cpus(&[64], u64::MAX), None);
    }
}
