// SPDX-License-Identifier: GPL-3.0-only
//! The optional check for a newer version: the only network access of Affix
//! (SECURITY.md 6), off by default. One HTTPS GET of `version.txt`; nothing
//! is downloaded or installed. It runs in a short-lived `affix.exe
//! --check-update`, so the network libraries never stay in the tray.

/// Longest `version.txt` that is looked at.
const MAX_BYTES: usize = 64;
const DAY_SECONDS: u64 = 24 * 60 * 60;

/// Whether the automatic check may run now. The "check now" button needs no
/// switch, only a copy that is not elevated.
pub fn automatic_due(
    enabled: bool,
    elevated: bool,
    done_this_start: bool,
    seconds_since_last: Option<u64>,
) -> bool {
    enabled && !elevated && !done_this_start && seconds_since_last.is_none_or(|s| s >= DAY_SECONDS)
}

/// "1.2.3" or "1.2.3-beta.1" as something that orders like the versions:
/// alpha < beta < rc < the release itself.
fn parse(text: &str) -> Option<[u32; 5]> {
    let (core, pre) = match text.split_once('-') {
        Some((core, pre)) => (core, Some(pre)),
        None => (text, None),
    };
    let number = |s: &str| {
        s.bytes()
            .all(|b| b.is_ascii_digit())
            .then(|| s.parse::<u32>().ok())
            .flatten()
    };
    let mut parts = core.split('.').map(number);
    let mut version = [parts.next()??, parts.next()??, parts.next()??, 3, 0];
    if parts.next().is_some() {
        return None;
    }
    if let Some(pre) = pre {
        let (name, n) = pre.split_once('.')?;
        version[3] = match name {
            "alpha" => 0,
            "beta" => 1,
            "rc" => 2,
            _ => return None,
        };
        version[4] = number(n)?;
    }
    Some(version)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Status {
    /// Not checked in this run.
    Unknown,
    Checking,
    Current,
    Newer(String),
    /// No answer, or not a version (e.g. 404 while the repository is private).
    Failed,
}

/// What the answer means for the running version.
pub fn judge(answer: &str, running: &str) -> Status {
    let text = answer.trim_start_matches('\u{feff}').trim();
    if answer.len() > MAX_BYTES {
        return Status::Failed;
    }
    match (parse(text), parse(running)) {
        (Some(there), Some(here)) if there > here => Status::Newer(text.to_owned()),
        (Some(_), Some(_)) => Status::Current,
        _ => Status::Failed,
    }
}

#[cfg(windows)]
pub use win::{automatic, check, check_process, status};

#[cfg(windows)]
mod win {
    use std::io::Write as _;
    use std::os::windows::process::CommandExt as _;
    use std::process::{Command, Stdio};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Mutex, PoisonError};

    use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
    use windows::Win32::Networking::WinHttp::*;
    use windows::Win32::UI::WindowsAndMessaging::PostMessageW;
    use windows::core::{PCWSTR, w};

    use super::{MAX_BYTES, Status, automatic_due, judge};
    use crate::{VERSION, app};

    static STATUS: Mutex<Status> = Mutex::new(Status::Unknown);
    /// The automatic check of this run was made.
    static DONE: AtomicBool = AtomicBool::new(false);
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    pub fn status() -> Status {
        STATUS
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    fn set(status: Status) {
        *STATUS.lock().unwrap_or_else(PoisonError::into_inner) = status;
    }

    /// Starts a check on a thread of its own; `tell` hears when it ends.
    pub fn check(tell: Option<(HWND, u32)>) {
        // Never from the administrator copy (SECURITY.md 8).
        if app::mode().elevated() || status() == Status::Checking {
            return;
        }
        set(Status::Checking);
        let tell = tell.map(|(window, message)| (window.0 as isize, message));
        let started = std::thread::Builder::new()
            .name("update".into())
            .spawn(move || {
                let answer = std::env::current_exe()
                    .and_then(|exe| {
                        Command::new(exe)
                            .arg("--check-update")
                            .stdin(Stdio::null())
                            .stdout(Stdio::piped())
                            .creation_flags(CREATE_NO_WINDOW)
                            .spawn()?
                            .wait_with_output()
                    })
                    .ok()
                    .filter(|o| o.status.success())
                    .and_then(|o| String::from_utf8(o.stdout).ok());
                set(answer.map_or(Status::Failed, |a| judge(&a, VERSION)));
                if let Some((window, message)) = tell {
                    let window = HWND(window as *mut _);
                    // SAFETY: a message without pointers.
                    let _ = unsafe { PostMessageW(Some(window), message, WPARAM(0), LPARAM(0)) };
                }
            });
        if started.is_err() {
            set(Status::Failed);
        }
    }

    /// The automatic check, when it is switched on and due.
    pub fn automatic(enabled: bool, tell: (HWND, u32)) {
        // When it was last made: the time of an empty file next to the log.
        let stamp = app::mode()
            .log_file()
            .map(|log| log.with_file_name("update.stamp"));
        let age = stamp
            .as_ref()
            .and_then(|f| std::fs::metadata(f).ok()?.modified().ok()?.elapsed().ok())
            .map(|d| d.as_secs());
        let done = DONE.load(Ordering::Relaxed);
        if !automatic_due(enabled, app::mode().elevated(), done, age) {
            return;
        }
        DONE.store(true, Ordering::Relaxed);
        if let Some(stamp) = stamp {
            if let Some(folder) = stamp.parent() {
                let _ = std::fs::create_dir_all(folder);
            }
            let _ = std::fs::write(stamp, b"");
        }
        check(Some(tell));
    }

    /// `affix --check-update`: prints the published version. Exit code 1 for
    /// any failure.
    pub fn check_process() -> i32 {
        match fetch() {
            Some(body) => i32::from(std::io::stdout().write_all(&body).is_err()),
            None => 1,
        }
    }

    struct Handle(*mut core::ffi::c_void);

    impl Handle {
        fn new(raw: *mut core::ffi::c_void) -> Option<Self> {
            (!raw.is_null()).then_some(Self(raw))
        }
    }

    impl Drop for Handle {
        fn drop(&mut self) {
            // SAFETY: a handle WinHTTP gave us, closed once.
            let _ = unsafe { WinHttpCloseHandle(self.0) };
        }
    }

    /// One GET over HTTPS. No cookies, no sign-in, no redirects; the user
    /// agent is just the program name. At most `MAX_BYTES + 1` bytes are read.
    fn fetch() -> Option<Vec<u8>> {
        // SAFETY: constant strings; every handle is checked and closed by
        // `Handle`, children before parents (reverse order of declaration).
        unsafe {
            let session = Handle::new(WinHttpOpen(
                w!("Affix"),
                WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
                PCWSTR::null(),
                PCWSTR::null(),
                0,
            ))?;
            WinHttpSetTimeouts(session.0, 5000, 5000, 5000, 5000).ok()?;
            let server = Handle::new(WinHttpConnect(
                session.0,
                w!("raw.githubusercontent.com"),
                INTERNET_DEFAULT_HTTPS_PORT,
                0,
            ))?;
            let request = Handle::new(WinHttpOpenRequest(
                server.0,
                w!("GET"),
                w!("/9Erza/Affix/main/version.txt"),
                PCWSTR::null(),
                PCWSTR::null(),
                std::ptr::null(),
                WINHTTP_FLAG_SECURE,
            ))?;
            let off = (WINHTTP_DISABLE_COOKIES
                | WINHTTP_DISABLE_AUTHENTICATION
                | WINHTTP_DISABLE_REDIRECTS)
                .to_ne_bytes();
            WinHttpSetOption(Some(request.0), WINHTTP_OPTION_DISABLE_FEATURE, Some(&off)).ok()?;
            WinHttpSendRequest(request.0, None, None, 0, 0, 0).ok()?;
            WinHttpReceiveResponse(request.0, std::ptr::null_mut()).ok()?;
            let mut code = 0u32;
            let mut size = size_of::<u32>() as u32;
            WinHttpQueryHeaders(
                request.0,
                WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
                PCWSTR::null(),
                Some((&raw mut code).cast()),
                &mut size,
                std::ptr::null_mut(),
            )
            .ok()?;
            if code != 200 {
                return None;
            }
            let mut body = [0u8; MAX_BYTES + 1];
            let mut length = 0;
            while length < body.len() {
                let mut read = 0u32;
                let rest = &mut body[length..];
                WinHttpReadData(
                    request.0,
                    rest.as_mut_ptr().cast(),
                    rest.len() as u32,
                    &mut read,
                )
                .ok()?;
                if read == 0 {
                    break;
                }
                length += read as usize;
            }
            Some(body[..length].to_vec())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_happens_unless_switched_on() {
        // Off (the default): never, whatever else is true.
        for done in [false, true] {
            for age in [None, Some(0), Some(u64::MAX)] {
                assert!(!automatic_due(false, false, done, age));
            }
        }
        assert!(!crate::config::Config::default().settings.check_updates);
        let config = crate::config::Config::parse("[settings]\n").unwrap();
        assert!(!config.settings.check_updates);
        // On: once per start, once a day, never elevated.
        assert!(automatic_due(true, false, false, None));
        assert!(automatic_due(true, false, false, Some(DAY_SECONDS)));
        assert!(!automatic_due(true, false, false, Some(DAY_SECONDS - 1)));
        assert!(!automatic_due(true, false, true, None));
        assert!(!automatic_due(true, true, false, None));
    }

    #[test]
    fn versions_are_compared_with_pre_releases() {
        let ordered = [
            "0.1.0-alpha.1",
            "0.1.0-beta.1",
            "0.1.0-beta.2",
            "0.1.0-beta.10",
            "0.1.0-rc.1",
            "0.1.0",
            "0.1.1",
            "0.2.0-beta.1",
            "0.10.0",
            "1.0.0",
        ];
        for pair in ordered.windows(2) {
            assert_eq!(judge(pair[1], pair[0]), Status::Newer(pair[1].into()));
            assert_eq!(judge(pair[0], pair[1]), Status::Current);
        }
        assert_eq!(judge("\u{feff}0.1.0\r\n", "0.1.0"), Status::Current);
    }

    #[test]
    fn anything_else_is_a_failure() {
        let long = "9".repeat(MAX_BYTES + 1);
        for answer in [
            "",
            "404: Not Found",
            "<html>",
            "1.2",
            "1.2.3.4",
            "1.2.+3",
            "1.2.3-x.1",
            "1.2.3-beta",
            long.as_str(),
        ] {
            assert_eq!(judge(answer, "0.1.0"), Status::Failed, "{answer}");
        }
    }
}
