# Versioning and releases

## Rules

- **Semantic Versioning.** `MAJOR.MINOR.PATCH`, pre-releases as `-alpha.N`, `-beta.N`, `-rc.N`.
  Before 1.0: MINOR = new features, PATCH = fixes.
- **One source of truth: `version.txt`.** `Cargo.toml` and `Cargo.lock` follow it. `build.rs` stops the build
  when they disagree, so a binary with the wrong version cannot be produced.
- **Change the version only with `tools/Set-Version.ps1`**, never by hand, and only as part of a release.
  Between releases `version.txt` keeps the last released version (or `0.1.0` before the first release).
- **Changelogs in both languages.** Every user-visible change adds one line under `[Unreleased]` in
  `CHANGELOG.md` and the same line under `[Nieopublikowane]` in `CHANGELOG.pl.md`, in the same commit.
  CI fails when the number of entries differs.
- **Commit messages:** [Conventional Commits](https://www.conventionalcommits.org/) — `feat:`, `fix:`, `perf:`,
  `refactor:`, `test:`, `docs:`, `ci:`, `chore:` — and the trailer `Agent: claude|codex|opencode` when an agent wrote it.
- **Tags** `vX.Y.Z` are created and pushed by the owner only. Agents never tag, push or publish.

## What the automation checks

| Where | Check |
| --- | --- |
| Every build (`build.rs`) | `version.txt` = `Cargo.toml` |
| CI on every push (`tools/Check-Repo.ps1`) | Cargo.lock, changelogs EN/PL in sync, newest changelog version = `version.txt`, README badges, user documents have a linked Polish twin, contributor documents are English only |
| Release workflow (tag) | tag = `v` + `version.txt`, release notes EN/PL exist, tests, the `.exe` reports the right version |

## Making a release (owner)

```powershell
# 1. On a clean, up-to-date main with green CI
powershell -ExecutionPolicy Bypass -File tools\Set-Version.ps1 -Version 0.2.0

# 2. Fill docs\release-notes\0.2.0.md and 0.2.0.pl.md, check the README "early development" and
#    "Download" texts, then
powershell -ExecutionPolicy Bypass -File tools\Check-Repo.ps1
cargo test

# 3. Commit, tag, push
git add -A
git commit -m "chore(release): v0.2.0"
git tag -a v0.2.0 -m "Affix 0.2.0"
git push origin main v0.2.0
```

The **Release** workflow builds `Affix-0.2.0-win-x64.zip` and `SHA256SUMS.txt` and creates a **draft** release
whose text is the English notes followed by the Polish ones.
Open it on GitHub, read it once more and press *Publish*.

A local test package without publishing: `powershell -ExecutionPolicy Bypass -File tools\Build-Portable.ps1`.
