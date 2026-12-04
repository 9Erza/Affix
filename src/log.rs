// SPDX-License-Identifier: GPL-3.0-only
//! Diagnostic log (docs/PLAN.md "Files", SECURITY.md 6): changes and errors
//! only, English, at most 256 KB plus one older file (`.1`). The user profile
//! folder is shortened to `%USERPROFILE%`. A failed write is ignored.

use std::fs;
use std::io::Write as _;
use std::path::PathBuf;
use std::sync::{Mutex, PoisonError};

pub const MAX_BYTES: u64 = 256 * 1024;

pub struct Log {
    file: PathBuf,
    profile: Option<String>,
    lock: Mutex<()>,
}

impl Log {
    pub fn new(file: PathBuf, profile: Option<String>) -> Self {
        Self {
            file,
            profile: profile.filter(|p| !p.is_empty()),
            lock: Mutex::new(()),
        }
    }

    /// `stamp` is the local time, already formatted.
    pub fn write(&self, stamp: &str, message: &str) {
        let message = shorten(message, self.profile.as_deref()).replace(['\r', '\n'], " ");
        let line = format!("{stamp} {message}\n");
        let _guard = self.lock.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(folder) = self.file.parent() {
            let _ = fs::create_dir_all(folder);
        }
        let size = fs::metadata(&self.file).map_or(0, |m| m.len());
        if size > 0 && size + line.len() as u64 > MAX_BYTES {
            let mut old = self.file.clone().into_os_string();
            old.push(".1");
            // Replaces the previous `.1`.
            let _ = fs::rename(&self.file, old);
        }
        if let Ok(mut file) = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.file)
        {
            let _ = file.write_all(line.as_bytes());
        }
    }
}

/// Replaces the profile folder, whatever its letter case.
fn shorten(text: &str, profile: Option<&str>) -> String {
    let Some(profile) = profile else {
        return text.to_owned();
    };
    // ASCII lowering keeps byte positions, so they are valid in `text` too.
    let haystack = text.to_ascii_lowercase();
    let needle = profile.to_ascii_lowercase();
    let mut out = String::new();
    let mut from = 0;
    for (at, _) in haystack.match_indices(&needle) {
        out.push_str(&text[from..at]);
        out.push_str("%USERPROFILE%");
        from = at + needle.len();
    }
    out.push_str(&text[from..]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_profile_folder_is_shortened() {
        let text = shorten(r"read c:\users\ANN\a.toml", Some(r"C:\Users\Ann"));
        assert_eq!(text, r"read %USERPROFILE%\a.toml");
    }

    #[test]
    fn the_log_rotates_once() {
        let folder = std::env::temp_dir().join(format!("affix-log-{}", std::process::id()));
        let file = folder.join("affix.log");
        let log = Log::new(file.clone(), None);
        let long = "x".repeat(1000);
        for _ in 0..600 {
            log.write("t", &long);
        }
        let old = folder.join("affix.log.1");
        assert!(fs::metadata(&file).unwrap().len() <= MAX_BYTES);
        assert!(fs::metadata(&old).unwrap().len() <= MAX_BYTES);
        assert_eq!(fs::read_dir(&folder).unwrap().count(), 2);
        let _ = fs::remove_dir_all(folder);
    }
}
