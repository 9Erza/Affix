# Changelog

[**English**](CHANGELOG.md) · [Polski](CHANGELOG.pl.md)

All notable changes to Affix are documented here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and the project uses
[Semantic Versioning](https://semver.org/). How releases are made: [docs/RELEASING.md](docs/RELEASING.md).

## [Unreleased]

### Added

- Processor selection adapts to the CPU: combinable *No E cores* and *No HT/SMT* switches per rule, a box per L3 cache with 3D V-Cache marked, LP-E cores labelled, and the processor name in `affix --topology`.
- Optional check for a new version (About screen), off by default: a *Check now* button and an automatic daily check. It reads one version number from GitHub and offers to open the releases page; nothing is downloaded.
- Redesigned settings window with a calmer layout and rounded controls; one theme button (follow Windows, light, dark) and a corner button that shows links to support the project, GitHub and erza.studio.
- Settings window: rules for running programs or a chosen `.exe`, processor grid with presets, live statuses, language and light/dark theme, About; new program icon.
- Project skeleton: Rust crate, safety rules, configuration format, pure-logic tests.
- English and Polish from day one: embedded `locales/*.toml`, user locale files, automatic language selection.
- Version control: `version.txt` as the single source of truth, build-time version guard,
  `Set-Version.ps1`, `Check-Repo.ps1`, CI and a draft-release workflow.
- License: GNU GPL v3 with an author-attribution requirement (`NOTICE.md`).
- `affix --topology`: lists logical processors, cores, L3 caches, efficiency classes and the presets available on this CPU.
- `affix --watch`: applies the rules from `config.toml` to running and newly started programs (affinity or CPU Sets), re-applies changed settings up to five times and never touches protected or Windows programs.
- `affix --inspect <PID>`: shows a process path, affinity and CPU Sets without changing anything.
- `affix --watch` uses far less CPU while no programs are starting: the full process list is read only when a new process appears, and once a minute.
- Running `affix.exe` now puts an icon in the tray (menu: Settings, Pause, Restore all, Quit; tooltip with the state) and applies the rules in the background; only one instance runs at a time. The settings window is not there yet.
- *Pause* and *Restore all* put running programs back to their original settings.
- A diagnostic log in `%LOCALAPPDATA%\Affix\affix.log` (at most 256 KB plus one older file); user language files in `%APPDATA%\Affix\locales` are now loaded.
- `affix.exe` has an icon (temporary), version information in its file properties, and is sharp on high-DPI screens.
- *Start with Windows* switch in the settings window (off by default).
- Optional *Autostart as administrator* (off by default, one Windows confirmation): a separate copy in `Program Files` with its own rules, for programs that run as administrator.
- Portable mode: with an empty `affix.portable` file next to `affix.exe`, the configuration and user language files stay in that folder.
- A damaged configuration file is replaced by its backup; the damaged file is kept and you are told.
- `affix.exe` needs no Visual C++ redistributable; DLL files placed next to it are not loaded in place of Windows ones.
- The portable package includes the third-party licenses and the documents its README links to.
