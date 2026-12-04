# Historia zmian

[English](CHANGELOG.md) · [**Polski**](CHANGELOG.pl.md)

Wszystkie istotne zmiany w Affix. Format według
[Keep a Changelog](https://keepachangelog.com/pl/1.1.0/), wersje według
[Semantic Versioning](https://semver.org/lang/pl/). Jak powstają wydania: [docs/RELEASING.md](docs/RELEASING.md).

## [Nieopublikowane]

### Dodano

- Szkielet projektu: crate w Ruście, zasady bezpieczeństwa, format konfiguracji, testy czystej logiki.
- Angielski i polski od pierwszego dnia: wbudowane `locales/*.toml`, pliki języków użytkownika, automatyczny wybór języka.
- Kontrola wersji: `version.txt` jako jedyne źródło wersji, blokada niezgodnej wersji przy budowaniu,
  `Set-Version.ps1`, `Check-Repo.ps1`, CI i proces tworzenia szkicu wydania.
- Licencja: GNU GPL v3 z wymogiem oznaczenia autora (`NOTICE.pl.md`).
- `affix --topology`: lista procesorów logicznych, rdzeni, pamięci L3, klas wydajności i zestawów dostępnych na tym procesorze.
