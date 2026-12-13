# Historia zmian

[English](CHANGELOG.md) · [**Polski**](CHANGELOG.pl.md)

Wszystkie istotne zmiany w Affix. Format według
[Keep a Changelog](https://keepachangelog.com/pl/1.1.0/), wersje według
[Semantic Versioning](https://semver.org/lang/pl/). Jak powstają wydania: [docs/RELEASING.md](docs/RELEASING.md).

## [Nieopublikowane]

## [0.2.0-beta.1] - 2026-12-14

### Dodano

- Lista reguł z ikonami programów, małą mapą procesorów każdej reguły i tym, co reguła robi w tej chwili.
- Wstrzymywanie i wznawianie z okna ustawień; lista działających kopii programu z numerami PID.
- Kliknięcie nazwy rdzenia zaznacza albo odznacza cały rdzeń; Ctrl+S zapisuje, Delete usuwa wybraną regułę, Shift+Spacja przełącza cały rdzeń.
- Przycisk Odrzuć oraz wybór dopasowania po ścieżce jako krótka lista rozwijana.

### Zmieniono

- Nowe, zwarte okno z dwoma panelami w ciepłych kolorach; Ustawienia i O programie to panele tego samego okna.
- Nowa ikona programu; ikona w zasobniku pokazuje teraz kształtem, czy Affix czuwa, jest wstrzymany, czy ma problem.

### Naprawiono

- Ciemny motyw: paski przewijania list też są ciemne.
- Wysoki kontrast: nieaktywne kontrolki i nieużywane procesory da się odróżnić.

## [0.1.0-beta.2] - 2026-12-05

### Zmienione

- Do pobrania jest jeden plik `Affix.exe` zamiast archiwum ZIP; licencje są w środku (`--licenses`).

## [0.1.0-beta.1] - 2026-12-05

### Dodano

- Reguły dla programów, po nazwie pliku albo przypięte do jednej ścieżki, stosowane do działających i nowo uruchamianych programów jako CPU Sets lub affinity. Programy chronione i systemowe nigdy nie są zmieniane.
- Ustawienie zmienione przez program jest przywracane, najwyżej pięć razy dla każdego uruchomienia.
- Programy są domyślnie sprawdzane co 3 sekundy, więc reguła zaczyna działać mniej więcej w tym czasie po ich uruchomieniu (`scan_interval_ms`).
- Ikona w zasobniku z poleceniami *Wstrzymaj*, *Przywróć wszystko* (pierwotne ustawienia działających programów) i *Zamknij*, w menu o wyglądzie okna ustawień, jasnym albo ciemnym; działa tylko jedna kopia programu.
- Okno ustawień: reguły dla działających programów lub wskazanego pliku `.exe`, statusy na żywo, motyw jasny, ciemny albo zgodny z Windows oraz ekran „O programie” z linkami.
- Wybór procesorów dopasowany do CPU: łączone przełączniki *Wyłącz rdzenie E* i *Wyłącz HT* (Intel) albo *Wyłącz SMT* (AMD) w każdej regule, tylko dla tego programu, ramka dla każdej pamięci L3 z oznaczeniem 3D V-Cache i opisane rdzenie LP-E.
- Polski i angielski, wybierane według Windows albo ręcznie; kolejny język można dodać własnym plikiem.
- *Uruchamiaj z Windows* i *Autostart jako administrator* (osobna kopia w `Program Files` z własnymi regułami), oba domyślnie wyłączone.
- Tryb przenośny: gdy obok `affix.exe` leży pusty plik `affix.portable`, konfiguracja i własne pliki językowe zostają w tym folderze.
- Dymek ikony w zasobniku nie zasłania otwartego menu, a lista programów informuje, gdy żaden nie pasuje do filtra.
- Powiadomienia mają ikonę Affix; problem z konfiguracją to jedno krótkie zdanie, szczegóły są w dzienniku.
- Uszkodzony plik konfiguracji jest zastępowany kopią zapasową; uszkodzony plik zostaje zachowany, a program o tym informuje.
- Opcjonalne sprawdzanie nowej wersji, domyślnie wyłączone: przycisk *Sprawdź teraz* i automatyczne sprawdzanie raz dziennie. Odczytuje z GitHuba numer wersji; nic nie pobiera.
- Wiersz poleceń: `affix --topology` (układ procesora), `affix --watch` (reguły bez ikony w zasobniku), `affix --inspect <PID>` (tylko odczyt).
- Dziennik diagnostyczny w `%LOCALAPPDATA%\Affix\affix.log`, najwyżej 256 KB i jeden starszy plik.
- Jeden mały plik `.exe` bez pakietu Visual C++ Redistributable; pliki DLL położone obok niego nie są wczytywane zamiast tych z Windows.
- Licencja: GNU GPL v3 z wymogiem oznaczenia autora (`NOTICE.pl.md`); paczka przenośna zawiera licencje składników innych autorów.
