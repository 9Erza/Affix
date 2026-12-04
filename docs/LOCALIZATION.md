# Localization

[**English**](LOCALIZATION.md) · [Polski](LOCALIZATION.pl.md)

Affix is built in **English and Polish from the first line of UI code**. English is the base and fallback language.

## How it works

- Every user-visible string lives in `locales/<code>.toml` and is read through `i18n::I18n::t("key")`.
  **No UI text is hard-coded in Rust code.**
- All files in `locales/` are embedded into `affix.exe` at build time (`build.rs`). Adding a file adds a language.
- At start Affix also loads `%APPDATA%\Affix\locales\*.toml` (or `locales\` next to the `.exe` in portable mode).
  A user file with an existing code overrides individual strings; a new code adds a language without rebuilding.
- Language setting `auto` follows the Windows display language; anything unknown falls back to English.
- Missing string → English text → the key itself. Nothing ever crashes because of a translation.

## File format

```toml
[meta]
code = "de"          # must equal the file name
name = "Deutsch"     # native name, shown in the language list

[strings]
"tray.quit" = "Beenden"
"tray.tooltip" = "Affix: {count} Regel(n) aktiv"   # keep every {placeholder}
```

## Rules for contributors and agents

1. A new string = a new key in **every** file in `locales/` in the same commit (tests fail otherwise).
2. Placeholders (`{count}`) must be identical in every language (tested).
3. Key names: `area.what`, lower case, e.g. `status.needs_admin`.
4. Layouts must fit the longest translation; Polish is usually ~30 % longer than English.
5. Polish uses typographic quotes „…” and no anglicisms where a plain word exists.

## Adding a language

Copy `locales/en.toml` to `locales/<code>.toml`, change `[meta]`, translate the values (keys stay in English),
run `cargo test` and add the language to the README. Users can do the same without building — put the file in
`%APPDATA%\Affix\locales\` and pick the language in Settings.
