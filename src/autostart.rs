// SPDX-License-Identifier: GPL-3.0-only
//! The two optional autostarts (docs/PLAN.md "Autostart"): a value in
//! `HKCU\...\Run`, and the administrator task (SECURITY.md 8). The text
//! pieces and checks are pure; the Windows part is below.

use crate::config::Rule;

pub const TASK_NAME: &str = "Affix elevated autostart";
/// In the administrator folder; holds the user the task starts for.
pub const MARKER: &str = "autostart.user";

/// The Run value for this `.exe`.
pub fn run_value(exe: &str) -> String {
    format!("\"{exe}\"")
}

/// Case-insensitive: Windows paths and account names are.
pub fn same(a: &str, b: &str) -> bool {
    a.to_lowercase() == b.to_lowercase()
}

/// The only place the administrator copy may run from.
pub fn elevated_folder(program_files: &str) -> String {
    format!("{}\\Affix", program_files.trim_end_matches('\\'))
}

pub fn is_elevated_exe(exe: &str, program_files: &str) -> bool {
    !program_files.is_empty()
        && same(
            exe,
            &format!("{}\\affix.exe", elevated_folder(program_files)),
        )
}

/// Longer names or paths would push the rest of the confirmation out of sight.
const MAX_SHOWN: usize = 512;

/// Characters that could disguise what the confirmation dialog shows.
pub fn disguised(rules: &[Rule]) -> bool {
    let bad = |c: char| {
        c.is_control()
            || matches!(c, '\u{061c}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{feff}')
    };
    let hides = |text: &str| text.chars().count() > MAX_SHOWN || text.chars().any(bad);
    rules
        .iter()
        .any(|r| hides(&r.exe) || r.path.as_deref().is_some_and(hides))
}

fn xml(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// Task Scheduler definition: at sign-in of `user`, highest rights, only the
/// `.exe` in `folder`.
pub fn task_xml(user: &str, folder: &str) -> String {
    let (user, folder) = (xml(user), xml(folder));
    format!(
        r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <Triggers>
    <LogonTrigger>
      <Enabled>true</Enabled>
      <UserId>{user}</UserId>
    </LogonTrigger>
  </Triggers>
  <Principals>
    <Principal id="Author">
      <UserId>{user}</UserId>
      <LogonType>InteractiveToken</LogonType>
      <RunLevel>HighestAvailable</RunLevel>
    </Principal>
  </Principals>
  <Settings>
    <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>
    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>
    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>
    <ExecutionTimeLimit>PT0S</ExecutionTimeLimit>
    <Priority>5</Priority>
  </Settings>
  <Actions Context="Author">
    <Exec>
      <Command>{folder}\affix.exe</Command>
      <Arguments>--elevated</Arguments>
      <WorkingDirectory>{folder}</WorkingDirectory>
    </Exec>
  </Actions>
</Task>
"#
    )
}

/// UTF-16 with a byte order mark, as `schtasks /XML` expects.
pub fn utf16_file(text: &str) -> Vec<u8> {
    std::iter::once(0xFEFF)
        .chain(text.encode_utf16())
        .flat_map(u16::to_le_bytes)
        .collect()
}

#[cfg(windows)]
pub use win::*;

#[cfg(windows)]
mod win {
    use std::os::windows::ffi::OsStrExt as _;
    use std::os::windows::process::CommandExt as _;
    use std::path::{Path, PathBuf};
    use std::process::Command;

    use windows::Win32::Foundation::{CloseHandle, ERROR_FILE_NOT_FOUND, HWND, MAX_PATH};
    use windows::Win32::Security::Authentication::Identity::{GetUserNameExW, NameSamCompatible};
    use windows::Win32::System::Registry::{
        HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_SZ, RegDeleteKeyValueW, RegGetValueW, RegSetKeyValueW,
    };
    use windows::Win32::System::SystemInformation::GetSystemDirectoryW;
    use windows::Win32::System::Threading::{GetExitCodeProcess, INFINITE, WaitForSingleObject};
    use windows::Win32::UI::Shell::{
        CSIDL_PROGRAM_FILES, SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW,
        SHGetFolderPathW, ShellExecuteExW,
    };
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    use windows::core::{PCWSTR, PWSTR, w};

    use super::{MARKER, TASK_NAME, elevated_folder, same, task_xml, utf16_file};

    const RUN_KEY: PCWSTR = w!(r"Software\Microsoft\Windows\CurrentVersion\Run");
    const RUN_NAME: PCWSTR = w!("Affix");
    /// No console window for `schtasks`.
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    fn wide(text: &std::ffi::OsStr) -> Vec<u16> {
        text.encode_wide().chain(Some(0)).collect()
    }

    fn text_until_nul(buffer: &[u16]) -> String {
        let len = buffer.iter().position(|&c| c == 0).unwrap_or(buffer.len());
        String::from_utf16_lossy(&buffer[..len])
    }

    pub fn current_exe() -> Option<String> {
        std::env::current_exe()
            .ok()?
            .into_os_string()
            .into_string()
            .ok()
    }

    fn run_entry() -> Option<String> {
        let mut buffer = [0u16; 1024];
        let mut bytes = size_of_val(&buffer) as u32;
        // SAFETY: `bytes` is the size of `buffer`; the type is restricted to a
        // string, which the call always terminates.
        let status = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                RUN_KEY,
                RUN_NAME,
                RRF_RT_REG_SZ,
                None,
                Some(buffer.as_mut_ptr().cast()),
                Some(&mut bytes),
            )
        };
        status.is_ok().then(|| text_until_nul(&buffer))
    }

    /// "Start with Windows" is on for this `.exe`.
    pub fn run_enabled() -> bool {
        match (run_entry(), current_exe()) {
            (Some(entry), Some(exe)) => same(&entry, &super::run_value(&exe)),
            _ => false,
        }
    }

    /// Err = Windows error code.
    pub fn set_run(on: bool) -> Result<(), String> {
        let status = if on {
            let exe = current_exe().ok_or("GetModuleFileNameW")?;
            let value: Vec<u16> = super::run_value(&exe)
                .encode_utf16()
                .chain(Some(0))
                .collect();
            // SAFETY: the size is that of the NUL-terminated value.
            unsafe {
                RegSetKeyValueW(
                    HKEY_CURRENT_USER,
                    RUN_KEY,
                    RUN_NAME,
                    REG_SZ.0,
                    Some(value.as_ptr().cast()),
                    (value.len() * 2) as u32,
                )
            }
        } else {
            // SAFETY: constant strings.
            let status = unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN_KEY, RUN_NAME) };
            if status == ERROR_FILE_NOT_FOUND {
                return Ok(());
            }
            status
        };
        status.ok().map_err(|e| format!("0x{:08X}", e.code().0))
    }

    /// From Windows, not from `%ProgramFiles%`.
    pub fn program_files() -> Option<String> {
        let mut buffer = [0u16; MAX_PATH as usize];
        // SAFETY: the buffer has the MAX_PATH units the call requires.
        unsafe { SHGetFolderPathW(None, CSIDL_PROGRAM_FILES as i32, None, 0, &mut buffer) }.ok()?;
        Some(text_until_nul(&buffer))
    }

    /// `DOMAIN\user` of this process.
    pub fn user_name() -> Option<String> {
        let mut buffer = [0u16; 512];
        let mut len = buffer.len() as u32;
        // SAFETY: `len` is the capacity of `buffer`.
        let ok = unsafe {
            GetUserNameExW(
                NameSamCompatible,
                Some(PWSTR(buffer.as_mut_ptr())),
                &mut len,
            )
        };
        if ok == 0 {
            return None;
        }
        Some(text_until_nul(&buffer))
    }

    /// The administrator autostart is set up for this user.
    pub fn elevated_enabled() -> bool {
        let (Some(files), Some(user)) = (program_files(), user_name()) else {
            return false;
        };
        std::fs::read_to_string(Path::new(&elevated_folder(&files)).join(MARKER))
            .is_ok_and(|saved| same(saved.trim(), &user))
    }

    fn schtasks(args: &[&std::ffi::OsStr]) -> Result<(), String> {
        let mut buffer = [0u16; MAX_PATH as usize];
        // SAFETY: the slice carries its own length.
        let len = unsafe { GetSystemDirectoryW(Some(&mut buffer)) } as usize;
        if len == 0 || len >= buffer.len() {
            return Err("GetSystemDirectoryW".into());
        }
        let exe = Path::new(&String::from_utf16_lossy(&buffer[..len])).join("schtasks.exe");
        let status = Command::new(exe)
            .args(args)
            .creation_flags(CREATE_NO_WINDOW)
            .status()
            .map_err(|e| e.to_string())?;
        if status.success() {
            Ok(())
        } else {
            Err(format!("schtasks: {status}"))
        }
    }

    fn admin_folder() -> Result<PathBuf, String> {
        let files = program_files().ok_or("SHGetFolderPathW")?;
        Ok(PathBuf::from(elevated_folder(&files)))
    }

    /// The contents of a file, which stays unwritable and cannot be renamed or
    /// deleted while the returned handle lives.
    pub fn pinned(file: &Path) -> std::io::Result<(std::fs::File, Vec<u8>)> {
        use std::io::Read as _;
        use std::os::windows::fs::OpenOptionsExt as _;

        const FILE_SHARE_READ: u32 = 1;
        let mut handle = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(FILE_SHARE_READ)
            .open(file)?;
        let mut bytes = Vec::new();
        handle.read_to_end(&mut bytes)?;
        Ok((handle, bytes))
    }

    /// Runs in the elevated helper: writes `image` (this `.exe`, read before the
    /// confirmation) and the confirmed config, then registers the task.
    /// Nothing is read from a user folder here.
    pub fn install(user: &str, config: &str, image: &[u8]) -> Result<(), String> {
        let folder = admin_folder()?;
        let io = |e: std::io::Error| e.to_string();
        std::fs::create_dir_all(&folder).map_err(io)?;
        let target = folder.join("affix.exe");
        if !current_exe().is_some_and(|e| same(&e, &target.to_string_lossy())) {
            std::fs::write(&target, image).map_err(io)?;
        }
        std::fs::write(folder.join("config.toml"), config).map_err(io)?;
        // In the administrator folder, so nobody can swap it before the import.
        let definition = folder.join("task.xml");
        let xml = task_xml(user, &folder.to_string_lossy());
        std::fs::write(&definition, utf16_file(&xml)).map_err(io)?;
        let created = schtasks(&[
            "/Create".as_ref(),
            "/TN".as_ref(),
            TASK_NAME.as_ref(),
            "/XML".as_ref(),
            definition.as_os_str(),
            "/F".as_ref(),
        ]);
        let _ = std::fs::remove_file(&definition);
        created?;
        std::fs::write(folder.join(MARKER), user).map_err(io)
    }

    /// Runs elevated: removes the task and the administrator files. The `.exe`
    /// stays when it is the one running.
    pub fn remove() -> Result<(), String> {
        let folder = admin_folder()?;
        let task: &std::ffi::OsStr = TASK_NAME.as_ref();
        let deleted = schtasks(&["/Delete".as_ref(), "/TN".as_ref(), task, "/F".as_ref()]);
        // A failure only matters while the task is still there.
        if let Err(e) = deleted
            && schtasks(&["/Query".as_ref(), "/TN".as_ref(), task]).is_ok()
        {
            return Err(e);
        }
        for name in [MARKER, "config.toml", "config.toml.bak", "affix.exe"] {
            let _ = std::fs::remove_file(folder.join(name));
        }
        Ok(())
    }

    /// Starts this `.exe` again with a UAC prompt and waits for it. Blocks:
    /// call it from a thread. Ok = its exit code; Err = nothing was started.
    pub fn run_elevated(owner: isize, parameters: &str) -> Result<u32, String> {
        let exe = wide(
            std::env::current_exe()
                .map_err(|e| e.to_string())?
                .as_os_str(),
        );
        let parameters = wide(parameters.as_ref());
        let mut info = SHELLEXECUTEINFOW {
            cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
            fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC,
            hwnd: HWND(owner as *mut _),
            lpVerb: w!("runas"),
            lpFile: PCWSTR(exe.as_ptr()),
            lpParameters: PCWSTR(parameters.as_ptr()),
            nShow: SW_SHOWNORMAL.0,
            ..Default::default()
        };
        // SAFETY: the structure is complete and its strings outlive the call.
        unsafe { ShellExecuteExW(&mut info) }.map_err(|e| format!("0x{:08X}", e.code().0))?;
        let process = info.hProcess;
        if process.is_invalid() {
            return Err("ShellExecuteExW".into());
        }
        let mut code = 1;
        // SAFETY: a process handle this function owns and closes once.
        unsafe {
            WaitForSingleObject(process, INFINITE);
            let _ = GetExitCodeProcess(process, &mut code);
            let _ = CloseHandle(process);
        }
        Ok(code)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Mode;

    #[test]
    fn only_program_files_holds_the_administrator_copy() {
        let files = r"C:\Program Files";
        assert!(is_elevated_exe(r"c:\program files\Affix\AFFIX.exe", files));
        for other in [
            r"C:\Users\a\Downloads\affix.exe",
            r"C:\Program Files\Affix\sub\affix.exe",
            r"C:\Program Files (x86)\Affix\affix.exe",
            r"C:\Program Files\Affix2\affix.exe",
        ] {
            assert!(!is_elevated_exe(other, files), "{other}");
        }
        assert!(!is_elevated_exe(r"\Affix\affix.exe", ""));
    }

    #[test]
    fn the_task_runs_only_the_copy_with_highest_rights() {
        let xml = task_xml(r"PC\A & <B>", r"C:\Program Files\Affix");
        assert!(xml.contains(r"<UserId>PC\A &amp; &lt;B&gt;</UserId>"));
        assert!(xml.contains(r"<Command>C:\Program Files\Affix\affix.exe</Command>"));
        assert!(xml.contains("<Arguments>--elevated</Arguments>"));
        assert!(xml.contains("<RunLevel>HighestAvailable</RunLevel>"));
        assert!(xml.contains("<ExecutionTimeLimit>PT0S</ExecutionTimeLimit>"));
        assert_eq!(&utf16_file("<")[..], [0xFF, 0xFE, b'<', 0]);
        assert_eq!(run_value(r"D:\a b\affix.exe"), r#""D:\a b\affix.exe""#);
    }

    #[cfg(windows)]
    #[test]
    fn a_pinned_file_cannot_be_swapped() {
        let folder = std::env::temp_dir().join(format!("affix-pin-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let file = folder.join("affix.exe");
        std::fs::write(&file, b"first").unwrap();
        let (handle, bytes) = pinned(&file).unwrap();
        assert_eq!(bytes, b"first");
        assert!(std::fs::rename(&file, folder.join("old.exe")).is_err());
        assert!(std::fs::write(&file, b"other").is_err());
        assert!(std::fs::remove_file(&file).is_err());
        assert!(std::fs::rename(&folder, folder.with_extension("moved")).is_err());
        drop(handle);
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn disguising_characters_are_found() {
        let rule = |exe: &str, path: Option<&str>| Rule {
            exe: exe.into(),
            path: path.map(str::to_owned),
            mode: Mode::Affinity,
            cpus: vec![0],
            enabled: true,
        };
        assert!(!disguised(&[rule("gra ą.exe", Some(r"D:\gry\gra ą.exe"))]));
        assert!(disguised(&[rule("a\nb.exe", None)]));
        assert!(disguised(&[rule(&" ".repeat(513), None)]));
        assert!(disguised(&[rule("a.exe", Some("D:\\\u{202e}a.exe"))]));
    }
}
