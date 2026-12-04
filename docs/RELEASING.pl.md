# Wersje i wydania

[English](RELEASING.md) · [**Polski**](RELEASING.pl.md)

## Zasady

- **Semantic Versioning.** `MAJOR.MINOR.PATCH`, wersje wstępne jako `-alpha.N`, `-beta.N`, `-rc.N`.
  Przed 1.0: MINOR = nowe funkcje, PATCH = poprawki.
- **Jedno źródło prawdy: `version.txt`.** `Cargo.toml` i `Cargo.lock` muszą się z nim zgadzać. `build.rs` przerywa
  budowanie przy niezgodności, więc nie da się zbudować pliku z błędną wersją.
- **Wersję zmienia tylko `tools/Set-Version.ps1`**, nigdy ręcznie, i tylko przy wydaniu.
  Między wydaniami `version.txt` zawiera ostatnią wydaną wersję (albo `0.1.0` przed pierwszym wydaniem).
- **Historia zmian w obu językach.** Każda zmiana widoczna dla użytkownika dodaje jedną linię w `[Unreleased]`
  w `CHANGELOG.md` i tę samą linię w `[Nieopublikowane]` w `CHANGELOG.pl.md`, w tym samym commicie.
  CI zgłasza błąd, gdy liczba wpisów się różni.
- **Opisy commitów:** [Conventional Commits](https://www.conventionalcommits.org/) — `feat:`, `fix:`, `perf:`,
  `refactor:`, `test:`, `docs:`, `ci:`, `chore:` — oraz linia `Agent: claude|codex|opencode`, gdy pisał agent.
- **Tagi** `vX.Y.Z` tworzy i wypycha tylko właściciel. Agenci nigdy nie tagują, nie wypychają i nie publikują.

## Co sprawdza automatyka

| Gdzie | Kontrola |
| --- | --- |
| Każde budowanie (`build.rs`) | `version.txt` = `Cargo.toml` |
| CI przy każdym pushu (`tools/Check-Repo.ps1`) | Cargo.lock, zgodność historii zmian EN/PL, najnowsza wersja w historii = `version.txt`, odznaki w README, każdy dokument ma połączony polski odpowiednik |
| Wydanie (tag) | tag = `v` + `version.txt`, notatki wydania EN/PL istnieją, testy, `.exe` podaje właściwą wersję |

## Jak zrobić wydanie (właściciel)

```powershell
# 1. Na czystym, aktualnym main z zielonym CI
powershell -ExecutionPolicy Bypass -File tools\Set-Version.ps1 -Version 0.2.0

# 2. Uzupełnij docs\release-notes\0.2.0.md i 0.2.0.pl.md, potem
powershell -ExecutionPolicy Bypass -File tools\Check-Repo.ps1
cargo test

# 3. Commit, tag, push
git add -A
git commit -m "chore(release): v0.2.0"
git tag -a v0.2.0 -m "Affix 0.2.0"
git push origin main v0.2.0
```

Proces **Release** buduje `Affix-0.2.0-win-x64.zip` i `SHA256SUMS.txt` i tworzy **szkic** wydania.
Otwórz go na GitHubie, przeczytaj jeszcze raz i kliknij *Publish*.

Lokalna paczka testowa bez publikowania: `powershell -ExecutionPolicy Bypass -File tools\Build-Portable.ps1`.
