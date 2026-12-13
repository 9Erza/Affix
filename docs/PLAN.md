# Affix – design and plan

## 1. Goal
One thing, done properly: the user assigns logical processors to a program (affinity or CPU Sets), and Affix
applies it automatically every time that program starts. Out of scope for v1: priorities, EcoQoS,
hardware monitoring, updater, telemetry, network access (one exception: see "Updates"), services, drivers, thread affinity, more than 64 processors.

Target user: a gamer or power user on Windows 10/11 x64, e.g. CS2 on a CPU with several CCDs / L3 groups
or with P- and E-cores.

## 2. Resource budget (hard)
| Metric | Limit | How to measure |
|---|---|---|
| Private memory in the tray | ≤ 5 MB | Task Manager → Details → "Memory (private working set)" after 10 min in the tray with 3 rules |
| Background CPU | ≈ 0 %: < 1 s CPU time per hour on a quiet system, ≤ 8 s per hour while processes keep starting | `(Get-Process affix).TotalProcessorTime` at start and after one hour |
| `.exe` size | ≤ 1,000,000 bytes | `target\release\affix.exe` |
| Start to tray icon | < 100 ms | start-up time in the debug log |
| Settings window open | ≤ 15 MB, back to the tray budget after closing | as above |
| Window open from the tray | < 50 ms (median) | from the "show settings" message to a visible window, on the development PC |

Exceeding the budget is a bug to fix before the next stage. Results are recorded in the project log.

## 3. Technology
- Rust stable, edition 2024, target `x86_64-pc-windows-msvc`.
- Dependencies: `windows` (WinAPI), `serde` + `toml` (config and locales), and at build time only
  `embed-resource` (manifest, icon, version resource; `assets/`).
- Release builds use `opt-level = "s"` (2026-12-05): with `3` the `.exe` was over 1 MB once the update check
  was added (1,058,816 B against 847,360 B).
- UI: plain Win32 (window, buttons, list boxes, one combo box). No WebView, no GPU, no frameworks. Controls are
  standard (keyboard, screen readers) but drawn by Affix: `draw` renders anti-aliased rounded shapes and line icons
  into an off-screen bitmap (no GDI+, no image files), GDI writes the text (Segoe UI Variable where present).
- Layout (owner decision 2026-12-13): one window of two panes. Left: the rules with the program icon, a map of
  its processors and its state. Right: the rule editor, the program list, Settings or About. A rebuild destroys
  and creates the controls; what the watcher reports updates them in place. The processor map is compacted and
  then scrolls by whole lines when the screen is too low.
- Program icons come from the `.exe` with `PrivateExtractIconsW`, at most 128 cached, only while the window is
  open; no shell extension is loaded and UNC paths are skipped. A letter stands in when there is none.
- Shortcuts: Ctrl+S saves, Delete removes the selected rule, Shift+Space toggles a whole core, Enter and Esc as in
  a dialog.
- The tray icon is drawn at run time (`src/dok.rs`) in the colours of the taskbar; watching, paused and error
  differ in shape.
- Theme (owner decision 2026-12-05): `settings.theme` = `auto` (default, follows the Windows app mode), `light`
  or `dark`. Documented calls only: own drawing (custom draw, owner draw, `WM_CTLCOLOR*`), `DWMWA_USE_IMMERSIVE_DARK_MODE`
  and, on Windows 11, `DWMWA_CAPTION_COLOR` / `DWMWA_TEXT_COLOR` for the title bar, `SetWindowTheme` with empty
  names so tooltips accept colours; the Windows app mode is read from
  `HKCU\...\Themes\Personalize\AppsUseLightTheme`. No undocumented uxtheme functions. In dark mode the list boxes and scroll bars get the theme name
  `DarkMode_Explorer` through the documented `SetWindowTheme` (the name itself is not documented; where Windows
  does not know it they stay light). The open language list and the file picker stay light.
  High contrast uses the system colours.
- Manifest: `asInvoker`, DPI `PerMonitorV2`, Common Controls 6, `supportedOS` Windows 10/11.
- Version resource (`FileVersion`, `ProductVersion`) generated from `version.txt` by `build.rs`.
- `assets/affix.ico` (16 to 256 px, hand fitted up to 32 px) and `assets/affix.png` are drawn by
  `tools/make_icon.py` (Python, standard library only).

## 4. Architecture
```
affix.exe
├─ main thread: message loop (hidden top-level window for the tray icon, settings window on demand)
└─ watcher thread: one tick every scan_interval_ms, waits on a stop event (instant exit)
```
Modules (`src/`): `config` (TOML, atomic save), `i18n` (languages), `safety` (hard rules, pure logic),
`topology` (CPU Sets + L3), `process` (one handle: verify → change), `watcher`, `tray`, `editor` (what the
settings window edits, pure), `layout` (processor map geometry, pure), `status` (what a rule is doing, pure),
`ui/` (the window: life cycle, messages, commands, panes, drawing), `theme` (colours), `draw` (shapes and icons,
pure), `dok` (tray icon, pure), `menu` (the tray menu), `flyout` (its place and keyboard order, pure).

Tray menu (owner decision 2026-12-05): an own popup drawn like the window, created on demand and destroyed
when it closes (focus loss, Esc, a command). Items are real buttons (screen readers); Up, Down, Tab, Home,
End, Enter, Space; the mouse moves the same highlight. It opens next to the anchor inside the monitor's work
area, sized by that monitor's DPI; rounded corners and shadow come from DWM on Windows 11 (square with a
border on Windows 10). No message filter is added for it (SECURITY.md 8).

The word for second threads follows the processor name: "HT" for Intel, otherwise "SMT".

The settings window is destroyed on close. *Browse* runs the Windows file picker in a short-lived
`affix.exe --browse` process: loaded in the tray process, the picker's shell libraries kept about 6 MB.
Saving reloads the watcher: changed instances get their original state back, then the new rules apply.
Language and theme are saved at once; rules only with *Save*.
Pure logic has no WinAPI and has tests.

### Files
- Config: `%APPDATA%\Affix\config.toml`. Portable mode: when `affix.portable` lies next to the `.exe`,
  config and user locales live next to the `.exe`. Example: `config.example.toml`.
- Save: `config.toml.tmp` → `ReplaceFileW`, the previous file stays as `config.toml.bak`. Damaged file: load the
  `.bak`, keep the damaged one as `config.toml.broken-<time>`, show `error.config_broken`.
- User locales: `%APPDATA%\Affix\locales\*.toml` (`docs/LOCALIZATION.md`).
- Log: `%LOCALAPPDATA%\Affix\affix.log`, max 256 KB, one rotation (`.1`), changes and errors only, the same
  (exe, reason) error at most once per 60 s. Log messages are for diagnostics and stay in English.

### Watcher (one tick)
Default `scan_interval_ms` is 3000 (owner decision 2026-12-05, was 2000): the full snapshot under process churn is
the main CPU cost, and 3 s keeps it within the budget.

1. `K32EnumProcesses`: PIDs only (cheap). `CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS)` (PID + file name of every
   process) is taken only when a PID is new or has moved in the list, and at least every 60 s; otherwise the last
   snapshot, minus exited processes, is used.
2. For each name: lookup in `HashMap<name, rules>`. No rule = nothing (no handle is opened).
3. New instance (PID not in state): `OpenProcess` with the rights from `SECURITY.md`, creation time
   (`GetProcessTimes`) and path (`QueryFullProcessImageNameW`) from THE SAME handle, safety checks, rule choice
   (path-bound beats name-only), baseline saved, change applied, `Outcome` recorded.
4. Instances missing from the snapshot leave the state.
5. Every 10 s: read the mask / CPU Sets of applied instances. Different → re-apply, at most 5 times per instance,
   then the status `status.fighting` and Affix leaves it alone.
6. Handles are not kept between ticks (drift checks reopen and re-verify the creation time).

### Modes
| | Affinity | CPU Sets |
|---|---|---|
| API | `SetProcessAffinityMask` | `SetProcessDefaultCpuSets` |
| Effect | runs ONLY on the selected LPs | scheduler prefers the selected LPs |
| Side effect | clears the process CPU Sets | widens a narrowed affinity to the system mask |
| Default in UI | no | **yes** (safer for performance) |

Outcomes are honest: `Applied`, `Partial(reason)`, `AccessDenied`, `IdentityMismatch`, `SkippedProtected`,
`Failed(code)`. Only `Applied` is cached as done.

### Topology and presets
Sources: `GetSystemCpuSetInformation` (ID, LP, core, LLC index, efficiency class, group),
`GetLogicalProcessorInformationEx(RelationCache)` (L3 size and processor mask) and the CPUID processor name.
Presets (`--topology` lists them all), only when meaningful: `all`, `no_smt` (first LP of every physical core),
`p_cores` / `e_cores` (hybrid CPUs only), `llc_N` (every LP sharing one L3; only with more than one L3),
`largest_l3` (only when L3 sizes differ). More than one processor group (> 64 LP): read-only with a message.

- Core kinds: P = highest efficiency class, E = every other class; **LP-E** = an E core that no L3 serves on a
  processor that reports L3. Without L3 data nothing is called LP-E.
- **3D V-Cache** is claimed only when the name starts with `AMD ` and contains `X3D`, and the L3 is the largest
  one and at least 64 MB (so both dies of a dual V-Cache part qualify). Otherwise nothing is claimed.
- Settings window: buttons *All processors*, *E cores* (hybrid), one box per L3 (its heading selects that cache
  when there are several; cores without L3 get their own box) and two switches, *Disable E cores* (also LP-E) and
  *Disable HT* / *Disable SMT*, each shown only when the CPU has such processors.
- The switches are **not stored**: a switch is on when the selection holds none of those processors, so grid
  clicks and presets move it. Presets replace the selection. *Disable HT/SMT* on keeps the same cores with one thread
  each, off adds the other threads of the selected cores (greyed when that changes nothing). *Disable E cores* on
  removes E cores (all P cores if nothing would be left), off adds them back; the other switch is respected.
- The sample processors in `topology.rs` tests are synthetic, except the 7800X3D.

### Updates
Owner decision 2026-12-05 (replaces "no network in v1"): the beta has an opt-in version check. The rule stays:
no network at all, unless you enable the automatic update check or click the check button; off by default.
Switch and *Check now* are on the About screen (absent in the administrator copy). `affix --check-update` is a
short-lived process (WinHTTP, delay-loaded, never in the tray's memory) that GETs `version.txt` from `main`;
`update.rs` compares versions (pure, tested). Automatic: once per start, once a day (`update.stamp` next to the
log); a newer version gives a notification, failures only a status line. Nothing is downloaded or installed.
While the repository is private the URL answers 404 ("could not check").

### Permissions
Affix runs as a normal user. A process started as administrator or protected by an anti-cheat may deny access:
the status becomes `status.needs_admin` or `status.access_denied`, never a workaround. An optional elevated
autostart (Task Scheduler) is approved (owner, 2026-12-04), off by default; see "Autostart".

### Autostart
Two switches in the rules page, both off by default.
- *Start with Windows*: value `Affix` = quoted path of the running `.exe` in
  `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`. Shown as on only when it names this `.exe`.
- *Autostart as administrator* (rules: SECURITY.md 8). The unelevated process runs itself with the `runas` verb:
  `--elevated-install <DOMAIN\user> <config file>` or `--elevated-remove`. The helper checks the user, reads the
  config once into memory, asks to confirm the listed rules, copies itself and writes that config to
  `Program Files\Affix` (admin-only), writes the task XML there and imports it with `System32\schtasks.exe`.
  `autostart.user` (the user name) marks it as on. Success turns *Start with Windows* off. The task runs
  `affix.exe --elevated`; that mode takes every file from its own folder. Removal deletes the task and the files
  (a running `.exe` stays). Pure parts (task XML, location check, folders) are tested; the live task is the
  owner's test 10.

## 5. Stages
| Stage | Scope | Done when |
|---|---|---|
| 0 | Environment on the PC, first build | `cargo build --release`, `cargo test` and `Check-Repo.ps1` pass on Windows |
| 1 | Topology + presets, `affix --topology` | tests with 7800X3D, 7950X3D and Intel 14700K data; output on the owner's PC matches Task Manager |
| 2 | Engine: `process` + `watcher`, headless `--watch`, `--inspect <pid>` | manual tests 1–7 pass |
| 3 | Manifest, version resource, icon, tray, single instance, log, i18n wired in | tray budget met and recorded; tray menu in English and Polish |
| 4 | Settings window (Win32) + About | add a rule from the process list or *Browse*, presets, instance statuses, language switch; About shows `about.attribution`, `about.license`, version and links (repo, github.com/9Erza, erza.studio, buymeacoffee.com/9erza); fits Polish text |
| 5 | Autostart, *Pause* / *Restore all*, portable mode, polish | full budget met, test 8 (CS2) done |
| 6 | First release `0.1.0` (or `-beta.1`) | third-party license notices in the package, `docs/RELEASING.md` followed; owner publishes |

## 6. Manual tests
1. Affinity rule for `notepad.exe` → Task Manager → *Set affinity* shows the selected LPs.
2. Close and reopen Notepad → the rule applies again within one tick.
3. Path-bound rule + a copy of `notepad.exe` in another folder → the copy is NOT touched.
4. CPU Sets mode → `affix --inspect <pid>` shows the set IDs and a full affinity.
5. Change the affinity by hand in Task Manager → restored within 10 s; after 5 times Affix lets go.
6. Notepad as administrator → `status.needs_admin`, no crash, logged once per 60 s.
7. A rule for `explorer.exe` or a program in `C:\Windows` → rejected on save and by the watcher.
8. CS2: the same demo 3× without and 3× with the rule, PresentMon or CapFrameX, compare average FPS and 1 % low.
   The result is recorded in the project log; the README never promises gains.
9. (from stage 3) Switch Windows display language PL ↔ EN with `language = "auto"` → tray and window follow.
10. Administrator autostart (owner only, needs UAC): turn it on, confirm the rule list; check
    `Program Files\Affix`, sign out and in, a rule applies to Notepad run as administrator; without administrator
    rights `schtasks /Change /TN "Affix elevated autostart" /DISABLE` and writing into the folder are denied; a
    second start of a normal Affix opens the elevated window; *Browse* and links are off; turning it off removes
    the task.
11. Tray menu: right-click the icon; arrows, Enter, Esc, a click outside; Shift+F10 on the focused icon; also
    with the taskbar on another edge or monitor and with other display scaling.
