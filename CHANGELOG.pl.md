# Historia zmian

[English](CHANGELOG.md) · [**Polski**](CHANGELOG.pl.md)

Wszystkie istotne zmiany w Affix. Format według
[Keep a Changelog](https://keepachangelog.com/pl/1.1.0/), wersje według
[Semantic Versioning](https://semver.org/lang/pl/). Jak powstają wydania: [docs/RELEASING.md](docs/RELEASING.md).

## [Nieopublikowane]

### Dodano

- Wybór procesorów dopasowany do CPU: łączone przełączniki *Bez rdzeni E* i *Bez HT/SMT* w każdej regule, ramka dla każdej pamięci L3 z oznaczeniem 3D V-Cache, opisane rdzenie LP-E i nazwa procesora w `affix --topology`.
- Opcjonalne sprawdzanie nowej wersji („O programie”), domyślnie wyłączone: przycisk *Sprawdź teraz* i automatyczne sprawdzanie raz dziennie. Odczytuje z GitHuba numer wersji i proponuje otwarcie strony wydań; nic nie pobiera.
- Nowy wygląd okna ustawień: spokojniejszy układ i zaokrąglone kontrolki; jeden przycisk motywu (jak w Windows, jasny, ciemny) i przycisk w rogu z linkami do wsparcia projektu, GitHuba i erza.studio.
- Okno ustawień: reguły dla działających programów lub wskazanego pliku `.exe`, siatka procesorów z gotowymi zestawami, statusy na żywo, wybór języka i motywu (jasny/ciemny), informacje o programie; nowa ikona.
- Szkielet projektu: crate w Ruście, zasady bezpieczeństwa, format konfiguracji, testy czystej logiki.
- Angielski i polski od pierwszego dnia: wbudowane `locales/*.toml`, pliki języków użytkownika, automatyczny wybór języka.
- Kontrola wersji: `version.txt` jako jedyne źródło wersji, blokada niezgodnej wersji przy budowaniu,
  `Set-Version.ps1`, `Check-Repo.ps1`, CI i proces tworzenia szkicu wydania.
- Licencja: GNU GPL v3 z wymogiem oznaczenia autora (`NOTICE.pl.md`).
- `affix --topology`: lista procesorów logicznych, rdzeni, pamięci L3, klas wydajności i zestawów dostępnych na tym procesorze.
- `affix --watch`: stosuje reguły z `config.toml` do działających i nowo uruchamianych programów (affinity albo CPU Sets), do pięciu razy przywraca zmienione ustawienia i nigdy nie rusza programów chronionych ani z folderu Windows.
- `affix --inspect <PID>`: pokazuje ścieżkę, affinity i CPU Sets procesu, niczego nie zmieniając.
- `affix --watch` zużywa znacznie mniej procesora, gdy nie startują żadne programy: pełną listę procesów odczytuje tylko po pojawieniu się nowego procesu oraz raz na minutę.
- Uruchomienie `affix.exe` dodaje teraz ikonę w zasobniku (menu: Ustawienia, Wstrzymaj, Przywróć wszystko, Zamknij; dymek ze stanem) i stosuje reguły w tle; działa tylko jedna kopia programu. Okna ustawień jeszcze nie ma.
- *Wstrzymaj* i *Przywróć wszystko* przywracają działającym programom pierwotne ustawienia.
- Dziennik diagnostyczny w `%LOCALAPPDATA%\Affix\affix.log` (najwyżej 256 KB i jeden starszy plik); wczytywane są teraz pliki języków użytkownika z `%APPDATA%\Affix\locales`.
- `affix.exe` ma ikonę (tymczasową) i informacje o wersji we właściwościach pliku oraz jest ostry na ekranach o wysokim DPI.
- Przełącznik *Uruchamiaj z Windows* w oknie ustawień (domyślnie wyłączony).
- Opcjonalny *Autostart jako administrator* (domyślnie wyłączony, jedno potwierdzenie Windows): osobna kopia w `Program Files` z własnymi regułami, dla programów uruchamianych jako administrator.
- Tryb przenośny: gdy obok `affix.exe` leży pusty plik `affix.portable`, konfiguracja i własne pliki językowe zostają w tym folderze.
- Uszkodzony plik konfiguracji jest zastępowany kopią zapasową; uszkodzony plik zostaje zachowany, a program o tym informuje.
- `affix.exe` nie wymaga pakietu Visual C++ Redistributable; pliki DLL położone obok niego nie są wczytywane zamiast tych z Windows.
- Paczka przenośna zawiera licencje składników innych autorów i dokumenty, do których prowadzi README.
