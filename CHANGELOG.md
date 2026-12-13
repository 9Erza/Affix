# Changelog

[**English**](CHANGELOG.md) · [Polski](CHANGELOG.pl.md)

All notable changes to Affix are documented here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and the project uses
[Semantic Versioning](https://semver.org/). How releases are made: [docs/RELEASING.md](docs/RELEASING.md).

## [Unreleased]

## [0.2.0-beta.1] - 2026-12-14

### Added

- A rules list with program icons, a small map of each rule's processors and what the rule is doing right now.
- Pause and resume from the settings window; a list of the running copies of a program with their process IDs.
- A click on a core's name selects or clears the whole core; Ctrl+S saves, Delete removes the selected rule, Shift+Space toggles a whole core.
- A Discard button, and the program's path rule as a short drop-down.

### Changed

- A new, compact two-pane window in warm colours, with Settings and About as panes of the same window.
- A new program icon; the tray icon now shows by its shape whether Affix is watching, paused or has a problem.

### Fixed

- Dark theme: the scroll bars of the lists are dark too.
- High contrast: disabled controls and unused processors can be told apart.

## [0.1.0-beta.2] - 2026-12-05

### Changed

- The download is one file, `Affix.exe`, instead of a ZIP; the licenses are inside it (`--licenses`).

## [0.1.0-beta.1] - 2026-12-05

### Added

- Per-program rules, by file name or bound to one exact path, applied to running and newly started programs as CPU Sets or affinity. Protected and Windows programs are never changed.
- A setting that a program changes is re-applied, at most five times per instance.
- Programs are checked every 3 seconds by default, so a rule applies within about that time after a start (`scan_interval_ms`).
- Tray icon with *Pause*, *Restore all* (puts running programs back to their original settings) and *Quit*, in a menu styled like the settings window, light or dark; only one instance runs at a time.
- Settings window: rules for running programs or a chosen `.exe`, live statuses, light, dark or Windows theme, and an About screen with links.
- Processor selection adapts to the CPU: combinable *Disable E cores* and *Disable HT* (Intel) or *Disable SMT* (AMD) switches per rule, for that program only, a box per L3 cache with 3D V-Cache marked, and LP-E cores labelled.
- English and Polish, chosen from Windows or by hand; more languages can be added with a user locale file.
- *Start with Windows* and *Autostart as administrator* (a separate copy in `Program Files` with its own rules), both off by default.
- Portable mode: with an empty `affix.portable` file next to `affix.exe`, the configuration and user language files stay in that folder.
- The tray tooltip stays out of the way while the menu is open, and the program picker says when no program matches the filter.
- Notifications carry the Affix icon; a configuration problem is one short sentence, details are in the log.
- A damaged configuration file is replaced by its backup; the damaged file is kept and you are told.
- Optional check for a new version, off by default: a *Check now* button and an automatic daily check. It reads one version number from GitHub; nothing is downloaded.
- Command line: `affix --topology` (processor layout), `affix --watch` (apply rules without the tray), `affix --inspect <PID>` (read-only).
- A diagnostic log in `%LOCALAPPDATA%\Affix\affix.log`, at most 256 KB plus one older file.
- One small `.exe` without a Visual C++ redistributable; DLL files placed next to it are not loaded in place of Windows ones.
- License: GNU GPL v3 with an author-attribution requirement (`NOTICE.md`); the portable package includes third-party licenses.
