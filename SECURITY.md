# Security

[**English**](SECURITY.md) · [Polski](SECURITY.pl.md)

Affix changes how Windows schedules other programs, so it is held to strict rules. They are binding for
every contributor and every AI agent; a deviation needs the owner's explicit approval.

## Reporting a vulnerability

Please use **GitHub private vulnerability reporting** (Security tab → *Report a vulnerability*) instead of a
public issue. You will get an answer as soon as possible; a fix is released with credit unless you prefer otherwise.

## 1. Process access

- Allowed rights: `PROCESS_QUERY_LIMITED_INFORMATION`, `PROCESS_SET_LIMITED_INFORMATION`,
  `PROCESS_SET_INFORMATION`. Nothing else.
- Forbidden: `PROCESS_VM_READ`, `PROCESS_VM_WRITE`, `PROCESS_VM_OPERATION`, `PROCESS_ALL_ACCESS`,
  `PROCESS_CREATE_THREAD`, `PROCESS_DUP_HANDLE`, enabling `SeDebugPrivilege`, reading modules or memory,
  injection, hooks, drivers, changing threads (`SetThreadAffinityMask`).
- Documented Kernel32 APIs only. No `Nt*` / `Zw*` calls.

## 2. Identity: one handle

- A PID is never enough. Identity = PID + creation time + name (+ path when the rule has one).
- Verification and change happen on the **same handle**. An open handle keeps the process object alive,
  so the PID cannot be reassigned in between.
- The path comes only from `QueryFullProcessImageNameW`. If it cannot be read, a path-bound rule does not match.
- A path-bound rule never falls back to a same-name program elsewhere.

## 3. Never changed

- PID 0 and 4, Affix itself, session-0 processes (services).
- Names on the protected list (`src/safety.rs`).
- Programs under the Windows directory (`%WINDIR%\...`), always, even manually.
- Rules are rejected when saved, and the watcher checks again (two layers).

## 4. Masks and topology

- An empty mask or a processor outside the visible ones is a validation error; nothing is changed.
- More than one processor group: read-only.
- The UI warns when a rule leaves fewer than 2 physical cores.

## 5. Behaviour over time

- Drift: at most 5 re-applies per instance, then Affix stops (it never fights a program).
- *Pause* and *Restore all* put live instances back to their original state (identity verified).
  When Affix exits, settings stay until the program ends.
- An error in one instance never stops the watcher. No panics in the loop.

## 6. System and data

- No network: no network at all, unless you enable the automatic update check or click the check button; off by
  default. No updater (nothing is downloaded or installed) and no telemetry. (Links in the About screen only open
  the default browser after a click.)
- Those two exceptions send one HTTPS GET of
  `https://raw.githubusercontent.com/9Erza/Affix/main/version.txt`, with the user agent `Affix`, no cookies, no
  sign-in and no redirects (the system proxy settings are used). The answer is only compared as a version number,
  with a size limit and timeouts. The automatic check runs at most once per start and once a day. The
  administrator copy never checks.
- No services, scheduled tasks or registry entries except the two optional autostarts, both off by default and
  switched only by the user: a value in `HKCU\...\Run`, or one scheduled task for the administrator autostart
  (section 8).
- No system settings are changed (power plan, registry tweaks, BCD, services).
- Logs contain only file names, PIDs and error codes; user-profile paths are shortened to `%USERPROFILE%`.
- Configuration is saved atomically with a `.bak` copy.

## 7. Anti-cheat

Affix does what *Set affinity* in Task Manager does: it changes scheduling settings through public APIs and
never touches game memory. We cannot guarantee that no anti-cheat will react. Access denied means a status
and nothing more, never an attempt to bypass it. No text in the app or the documentation may promise
"safe for VAC/FACEIT" or similar.

## 8. Optional administrator autostart

A task that starts with administrator rights must not run, load or trust anything that a program without those
rights can replace. Otherwise any program of the user could gain administrator rights through Affix.

- Enabling it needs one Windows (UAC) confirmation. Affix then copies `affix.exe` into `Program Files\Affix`,
  writable by administrators only, and the task *Affix elevated autostart* (at sign-in of that user, highest
  rights) runs only that copy. Paths come from Windows APIs, never from environment variables.
- The administrator copy has its **own configuration** in the same folder. It starts as a copy of your rules,
  which are listed for you to confirm in the elevated process; later changes of your normal configuration do not
  reach it. Edit its rules in its own settings window.
- The elevated copy never reads or writes the user's folders: no configuration, language files or log from
  `%APPDATA%`, `%LOCALAPPDATA%` or next to a portable copy. Its log is in `Program Files\Affix`.
- In the elevated copy *Browse* (the file picker loads other programs' extensions) and the links on the About
  screen are turned off, and so is the update check. `affix.exe --elevated` refuses to start from any other folder.
- The only message it accepts from programs without administrator rights is "show the settings window".
- The task is not available when the confirmation is given with a different account than yours.
- `affix.exe` loads libraries from the Windows system folder, not from its own, so a file planted next to the
  copy you run (e.g. in *Downloads*) is not run with administrator rights.
- The copy is made from the running `affix.exe` as it was read before your confirmation; while the question is
  open the file cannot be renamed or replaced. Rules that are switched off are listed too.
- Limit: enabling trusts the `affix.exe` you are running at that moment, like running any installer. Enable it
  only with a copy you trust. An update of Affix does not update the administrator copy: turn the switch off and
  on again.
- Everything in sections 1–7 applies to the elevated copy too. Starting Affix by hand with *Run as
  administrator* is not this mode: it uses your normal configuration, at your own decision.
