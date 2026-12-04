# Tłumaczenia

[English](LOCALIZATION.md) · [**Polski**](LOCALIZATION.pl.md)

Affix powstaje **po angielsku i po polsku od pierwszej linii kodu interfejsu**. Angielski jest językiem bazowym i zapasowym.

## Jak to działa

- Każdy tekst widoczny dla użytkownika jest w `locales/<kod>.toml` i jest odczytywany przez `i18n::I18n::t("klucz")`.
  **Żaden tekst interfejsu nie jest wpisany na sztywno w kodzie Rust.**
- Wszystkie pliki z `locales/` są wbudowywane w `affix.exe` podczas budowania (`build.rs`). Nowy plik = nowy język.
- Przy starcie Affix wczytuje też `%APPDATA%\Affix\locales\*.toml` (albo `locales\` obok `.exe` w trybie przenośnym).
  Plik użytkownika z istniejącym kodem nadpisuje pojedyncze teksty; nowy kod dodaje język bez przebudowy.
- Ustawienie języka `auto` używa języka Windows; nieznany język oznacza angielski.
- Brak tekstu → tekst angielski → sam klucz. Tłumaczenie nigdy nie powoduje awarii.

## Format pliku

```toml
[meta]
code = "de"          # musi być taki sam jak nazwa pliku
name = "Deutsch"     # nazwa w tym języku, widoczna na liście języków

[strings]
"tray.quit" = "Beenden"
"tray.tooltip" = "Affix: {count} Regel(n) aktiv"   # zachowaj każde {pole}
```

## Zasady dla współtwórców i agentów

1. Nowy tekst = nowy klucz w **każdym** pliku w `locales/` w tym samym commicie (inaczej testy nie przejdą).
2. Pola (`{count}`) muszą być identyczne we wszystkich językach (sprawdzane testem).
3. Nazwy kluczy: `obszar.co`, małymi literami, np. `status.needs_admin`.
4. Układ okna musi zmieścić najdłuższe tłumaczenie; polski jest zwykle o ~30% dłuższy od angielskiego.
5. Po polsku: cudzysłowy „…” i bez anglicyzmów tam, gdzie jest zwykłe polskie słowo.

## Dodawanie języka

Skopiuj `locales/en.toml` do `locales/<kod>.toml`, zmień `[meta]`, przetłumacz wartości (klucze zostają po angielsku),
uruchom `cargo test` i dopisz język w README. Użytkownik może zrobić to samo bez budowania: wrzuca plik do
`%APPDATA%\Affix\locales\` i wybiera język w Ustawieniach.
