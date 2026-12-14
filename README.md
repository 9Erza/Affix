<div align="center">

<img src="assets/affix.png" alt="Affix" width="160">

# Affix

**Feather-light CPU affinity manager for Windows.**

Pin a program to the cores you choose — once. Affix remembers it and applies it every time the program starts,
while using almost nothing itself.

[**English**](README.md) · [Polski](README.pl.md)

![Windows](https://img.shields.io/badge/Windows-10%20%7C%2011-0078D4?style=flat-square)
![Rust](https://img.shields.io/badge/Rust-stable-B7410E?style=flat-square)
[![CI](https://github.com/9Erza/Affix/actions/workflows/ci.yml/badge.svg)](https://github.com/9Erza/Affix/actions/workflows/ci.yml)
[![License](https://img.shields.io/badge/license-GPL--3.0-2EA44F?style=flat-square)](NOTICE.md)
![Version](https://img.shields.io/badge/version-0.2.0--beta.1-EAB45D?style=flat-square)

[Website](https://erza.studio/affix/) · [Download](#download) · [Features](#features) · [Safety](#safety-and-anti-cheat) · [Build](#build-from-source) · [Support the project](https://buymeacoffee.com/9erza)

</div>

> [!NOTE]
> **Affix is in beta.** This is a test version: expect bugs and
> [report them](https://github.com/9Erza/Affix/issues).

<p align="center">
  <img src="docs/images/settings-en-dark.png" alt="Affix settings window, dark theme" width="48%">
  <img src="docs/images/settings-en-light.png" alt="Affix settings window, light theme" width="48%">
</p>

---

## What is Affix?

Windows decides on its own which CPU cores a program runs on. Usually that is fine — but on processors
with several core types or cache groups (Intel P-cores and E-cores, AMD Ryzen with multiple CCDs or 3D V-Cache),
a game can end up on the "wrong" cores. Task Manager lets you change that, but it forgets the moment the
program closes.

**Affix makes it stick.** You create one rule — *this program → these cores* — and Affix applies it
automatically every time the program starts. Then it goes back to sleep.

The whole point is weight: a CPU tool that slows the CPU down defeats itself. Affix is a single native
executable written in Rust, with no runtime, no services and no drivers. It uses
no network at all, unless you enable the automatic update check or click the check button; off by default.

## Why so light

| Target | Budget | Measured in 0.2.0-beta.1 |
| --- | --- | --- |
| Memory in the tray (private working set) | **≤ 5 MB** | 1.4 MB |
| Memory with the settings window open | **≤ 15 MB** | 2.1 MB |
| CPU in the background | **≈ 0 %** — under 1 s of CPU time per hour on a quiet system, at most 8 s while programs keep starting | 1.3 s in an hour with the PC in use |
| Executable size | **≤ 1 MB** | 0.95 MB |
| Start to tray icon | **< 100 ms** | 16 ms |
| Settings window from the tray | **< 50 ms** | 27 ms |

These are hard limits: every release is measured against them. The measurements are from one PC
(Ryzen 7 7800X3D, Windows 11) with three rules; yours will differ.

## Features

- **Per-program rules** — by file name (`cs2.exe`) or bound to an exact path, so another copy is never touched.
- **Two modes, honestly explained**
  - **CPU Sets** (default) — a scheduling preference; Windows can still adapt under load.
  - **Affinity** — a hard limit; the program runs *only* on the selected cores.
- **Adapts to your CPU** — per-rule switches *Disable E cores* and *Disable HT* (Intel) or *Disable SMT* (AMD) that
  affect only that program, a box for every L3 cache (CCD) that selects its cores with one click, 3D V-Cache and LP-E cores labelled when they can be told apart. You only see
  what your processor has. [Send us your layout](#help-test-processors).
- **Self-healing** — if a game resets its own settings, Affix re-applies them (at most 5 times, then it backs off).
- **One-click restore** — pause Affix or put every running program back exactly as it was.
- **A compact window** — your rules on the left with the program's icon, a map of its processors and its state;
  on the right the processors as cores with their threads. Add a running program or pick an `.exe`. Light, dark
  or following Windows, and high contrast.
- **A state you can read** — *Waiting for start*, *Applied* (with the process IDs of every copy), *Paused*,
  *Access denied*. The tray icon changes its shape when Affix is paused or has a problem.
- **Keyboard** — Ctrl+S saves, Delete removes a rule, Shift+Space takes a whole core.
- **Autostart** — optional, off by default: with Windows, or as administrator for programs that run elevated
  ([how that stays safe](SECURITY.md)).
- **English and Polish** — chosen automatically from Windows, switchable, and you can
  [add your own language](docs/LOCALIZATION.md) with a single file.
- **Portable mode** — config in `%APPDATA%\Affix`, or next to the `.exe` when an `affix.portable` file lies there.

Out of scope on purpose: priorities, "FPS boosters", hardware monitoring, background services, telemetry.

## Affinity vs CPU Sets

| | **CPU Sets** (default) | **Affinity** |
| --- | --- | --- |
| Windows API | `SetProcessDefaultCpuSets` | `SetProcessAffinityMask` |
| Strictness | Preference — the scheduler may still decide | Hard — runs **only** on the selected cores |
| Side effect | Widens a previously narrowed affinity | Clears CPU Sets |
| Good for | Everyday use, hybrid CPUs | Strict, reproducible tests |

Gains depend on the game and the processor. **Affix never promises more FPS** — measure your own
1 % lows before and after.

## Safety and anti-cheat

Affix does exactly what *Set affinity* in Task Manager does, through public Windows APIs:

- it never reads or writes game memory, injects code, installs drivers or services;
- it opens processes with the **minimum rights** needed to change scheduling, never memory access;
- it verifies the process identity (PID + start time + name + path) on the same handle it changes, so a
  recycled PID is never touched;
- system processes and everything under `C:\Windows` are always skipped;
- no network at all, unless you enable the automatic update check or click the check button; off by default.
  The check reads one version number from GitHub and downloads nothing else.

If a game or anti-cheat refuses access, Affix reports it and stops — it never tries to work around it.
No tool can guarantee that every anti-cheat accepts this. Full details: [SECURITY.md](SECURITY.md).

## Download

Download **`Affix.exe`** from the newest release on [GitHub Releases](https://github.com/9Erza/Affix/releases) and run it. That is the whole
program: one file, nothing to install or unpack. Its icon appears in the tray next to the clock.
The file is not code-signed, so Windows SmartScreen may warn. The release text lists its SHA-256, and
`.\Affix.exe --licenses | Out-File licenses.txt` shows the licenses. Requirements: **Windows 10 or 11, 64-bit**.

## Help test processors

Affix has been tried on one processor only (AMD Ryzen 7 7800X3D), where the author also used it with
Counter-Strike 2. If you run it on another one, especially an Intel
processor with P and E cores or an AMD processor with two CCDs, please send its layout, also when everything works.
In PowerShell, in the folder with `Affix.exe`:

```powershell
.\Affix.exe --topology | Out-File cpu.txt -Encoding utf8
notepad cpu.txt
```

Attach the contents of `cpu.txt` to a
[processor report](https://github.com/9Erza/Affix/issues/new?template=cpu-topology.yml). The file holds the Affix
version, the processor name and its cores and caches.

## Build from source

```powershell
git clone https://github.com/9Erza/Affix.git
cd Affix
cargo build --release   # -> target\release\affix.exe
```

Prerequisites and checks: [docs/BUILDING.md](docs/BUILDING.md). Releases and versioning:
[docs/RELEASING.md](docs/RELEASING.md).

## Documentation

| | |
| --- | --- |
| [Changelog](CHANGELOG.md) | What changed in every version |
| [Plan](docs/PLAN.md) | Design, resource budget and stages |
| [Security](SECURITY.md) | Safety model, anti-cheat stance, reporting a vulnerability |
| [Localization](docs/LOCALIZATION.md) | How languages work and how to add one |
| [Building](docs/BUILDING.md) · [Releasing](docs/RELEASING.md) | For contributors |

User documents (README, changelog, security, notice, release notes) are also available in Polish — look for
the *Polski* link at the top. Contributor documents are English only.

## Related projects

- **[Process Core Optimizer](https://github.com/9Erza/ProcessCoreOptimizer)** — the full-featured process and CPU
  control tool Affix was distilled from.
- **[FrameHub](https://github.com/9Erza/FrameHub)** — gaming and performance control with benchmarks and per-game profiles.

## Author & support

Made by **[Eryk / 9Erza](https://github.com/9Erza)** · **[erza.studio](https://erza.studio)**

- Source code: <https://github.com/9Erza/Affix>
- Developer: <https://github.com/9Erza>
- Website: <https://erza.studio>
- Affix page: <https://erza.studio/affix/>
- Support development (voluntary): <https://buymeacoffee.com/9erza>

If Affix saves you a few frames, a coffee keeps it going. ☕

## License

Affix is free and open source under the **[GNU GPL v3](LICENSE)** with an attribution requirement
([NOTICE.md](NOTICE.md)). In short: you may use, study, change and share it; every shared version must stay
open source under the same license, be marked as modified, and keep the credit
*"Based on Affix by Erza — https://github.com/9Erza/Affix — https://erza.studio"* in its About screen and README.

© 2026 Erza
