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

- No network: no HTTP requests, no updater, no telemetry. (Links in the About screen only open the default browser after a click.)
- No services, scheduled tasks or registry entries except the optional autostart in `HKCU\...\Run`.
- No system settings are changed (power plan, registry tweaks, BCD, services).
- Logs contain only file names, PIDs and error codes; user-profile paths are shortened to `%USERPROFILE%`.
- Configuration is saved atomically with a `.bak` copy.

## 7. Anti-cheat

Affix does what *Set affinity* in Task Manager does: it changes scheduling settings through public APIs and
never touches game memory. We cannot guarantee that no anti-cheat will react. Access denied means a status
and nothing more, never an attempt to bypass it. No text in the app or the documentation may promise
"safe for VAC/FACEIT" or similar.
