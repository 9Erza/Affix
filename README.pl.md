<div align="center">

<img src="assets/affix.png" alt="Affix" width="160">

# Affix

**Lekki jak piórko menedżer affinity CPU dla Windows.**

Przypisz programowi wybrane rdzenie raz. Affix to zapamięta i ustawi przy każdym starcie programu,
a sam nie zużywa prawie nic.

[English](README.md) · [**Polski**](README.pl.md)

![Windows](https://img.shields.io/badge/Windows-10%20%7C%2011-0078D4?style=flat-square)
![Rust](https://img.shields.io/badge/Rust-stable-B7410E?style=flat-square)
[![CI](https://github.com/9Erza/Affix/actions/workflows/ci.yml/badge.svg)](https://github.com/9Erza/Affix/actions/workflows/ci.yml)
[![Licencja](https://img.shields.io/badge/licencja-GPL--3.0-2EA44F?style=flat-square)](NOTICE.pl.md)
![Wersja](https://img.shields.io/badge/version-0.2.0--beta.1-EAB45D?style=flat-square)

[Strona](https://erza.studio/affix/) · [Pobieranie](#pobieranie) · [Funkcje](#funkcje) · [Bezpieczeństwo](#bezpieczeństwo-i-anticheaty) · [Budowanie](#budowanie-ze-źródeł) · [Wesprzyj projekt](https://buymeacoffee.com/9erza)

</div>

> [!NOTE]
> **Affix jest w wersji beta.** To wersja testowa: mogą się trafić błędy,
> [zgłoś je](https://github.com/9Erza/Affix/issues).

<p align="center">
  <img src="docs/images/settings-pl-dark.png" alt="Okno ustawień Affix, ciemny motyw" width="48%">
  <img src="docs/images/settings-pl-light.png" alt="Okno ustawień Affix, jasny motyw" width="48%">
</p>

---

## Czym jest Affix?

Windows sam decyduje, na których rdzeniach działa program. Zwykle robi to dobrze, ale na procesorach
z kilkoma typami rdzeni albo grupami cache (Intel z rdzeniami P i E, Ryzen z kilkoma CCD lub 3D V-Cache)
gra może trafić na „złe” rdzenie. Menedżer zadań pozwala to zmienić, ale zapomina o tym po zamknięciu programu.

**Affix to zapamiętuje.** Tworzysz jedną regułę, *ten program → te rdzenie*, a Affix stosuje ją
automatycznie przy każdym starcie programu. Potem znowu śpi.

Chodzi o wagę: narzędzie do CPU, które samo obciąża CPU, przeczy sobie. Affix to jeden natywny plik
wykonywalny w Ruście, bez środowiska uruchomieniowego, usług i sterowników. Nie łączy się
z siecią wcale, chyba że włączysz automatyczne sprawdzanie aktualizacji albo klikniesz przycisk sprawdzania;
domyślnie jest ono wyłączone.

## Dlaczego taki lekki

| Cel | Budżet | Zmierzone w 0.2.0-beta.1 |
| --- | --- | --- |
| Pamięć w zasobniku (prywatny zestaw roboczy) | **≤ 5 MB** | 1,4 MB |
| Pamięć z otwartym oknem ustawień | **≤ 15 MB** | 2,1 MB |
| CPU w tle | **≈ 0%**: poniżej 1 s czasu procesora na godzinę w spokojnym systemie, najwyżej 8 s, gdy wciąż startują programy | 1,3 s w godzinę na używanym komputerze |
| Rozmiar pliku .exe | **≤ 1 MB** | 0,95 MB |
| Od startu do ikony w zasobniku | **< 100 ms** | 16 ms |
| Okno ustawień z zasobnika | **< 50 ms** | 27 ms |

To twarde limity: każde wydanie jest z nimi porównywane. Pomiary pochodzą z jednego komputera
(Ryzen 7 7800X3D, Windows 11) z trzema regułami; u Ciebie będą inne.

## Funkcje

- **Reguły dla programów**: po nazwie pliku (`cs2.exe`) albo z dokładną ścieżką, więc inna kopia nie zostanie ruszona.
- **Dwa tryby, uczciwie opisane**
  - **CPU Sets** (domyślny): preferencja harmonogramu, Windows nadal może się dostosować pod obciążeniem.
  - **Affinity**: twardy limit, program działa *tylko* na wybranych rdzeniach.
- **Dopasowanie do procesora**: przełączniki *Wyłącz rdzenie E* i *Wyłącz HT* (Intel) albo *Wyłącz SMT* (AMD)
  w każdej regule, działające tylko na ten program, ramka dla każdej pamięci L3 (CCD), która jednym kliknięciem wybiera jej rdzenie, oraz oznaczenia 3D V-Cache i rdzeni LP-E, gdy da
  się je rozpoznać. Widzisz tylko to, co ma Twój procesor. [Przyślij nam jego układ](#pomóż-sprawdzić-procesory).
- **Samonaprawa**: jeśli gra sama zmieni swoje ustawienia, Affix je przywróci (maksymalnie 5 razy, potem odpuszcza).
- **Przywracanie jednym kliknięciem**: wstrzymaj Affix albo przywróć wszystkie programy do stanu sprzed zmian.
- **Zwarte okno**: po lewej reguły z ikoną programu, mapą jego procesorów i stanem; po prawej procesory jako
  rdzenie z wątkami. Dodaj działający program albo wskaż plik `.exe`. Motyw jasny, ciemny, zgodny z Windows
  oraz wysoki kontrast.
- **Czytelny stan**: *Czeka na start*, *Zastosowano* (z numerami PID każdej kopii), *Wstrzymany*, *Odmowa
  dostępu*. Ikona w zasobniku zmienia kształt, gdy Affix jest wstrzymany albo ma problem.
- **Klawiatura**: Ctrl+S zapisuje, Delete usuwa regułę, Shift+Spacja bierze cały rdzeń.
- **Autostart**: opcjonalny, domyślnie wyłączony: razem z Windows albo jako administrator dla programów
  uruchamianych z podniesionymi uprawnieniami ([jak pozostaje bezpieczny](SECURITY.pl.md)).
- **Angielski i polski**: wybierane automatycznie według Windows, do zmiany w ustawieniach. Możesz też
  [dodać własny język](docs/LOCALIZATION.md) jednym plikiem.
- **Tryb przenośny**: konfiguracja w `%APPDATA%\Affix` albo obok pliku `.exe`, gdy leży tam plik `affix.portable`.

Celowo poza zakresem: priorytety, „przyspieszacze FPS”, monitoring sprzętu, usługi w tle, telemetria.

## Affinity a CPU Sets

| | **CPU Sets** (domyślnie) | **Affinity** |
| --- | --- | --- |
| API Windows | `SetProcessDefaultCpuSets` | `SetProcessAffinityMask` |
| Ścisłość | Preferencja, harmonogram nadal może zdecydować | Twarda, działa **tylko** na wybranych rdzeniach |
| Efekt uboczny | Poszerza wcześniej zawężone affinity | Czyści CPU Sets |
| Do czego | Codzienne użycie, procesory hybrydowe | Ścisłe, powtarzalne testy |

Zysk zależy od gry i procesora. **Affix nigdy nie obiecuje więcej FPS**: zmierz swoje 1% low przed i po.

## Bezpieczeństwo i anticheaty

Affix robi dokładnie to samo co „Ustaw koligację” w Menedżerze zadań, przez publiczne API Windows:

- nie czyta ani nie zmienia pamięci gry, nie wstrzykuje kodu, nie instaluje sterowników ani usług;
- otwiera procesy z **minimalnymi uprawnieniami** do zmiany harmonogramu, nigdy z dostępem do pamięci;
- sprawdza tożsamość procesu (PID, czas startu, nazwa, ścieżka) na tym samym uchwycie, którym go zmienia,
  więc nigdy nie ruszy programu, który dostał numer PID po innym;
- procesy systemowe i wszystko w `C:\Windows` są zawsze pomijane;
- nie łączy się z siecią wcale, chyba że włączysz automatyczne sprawdzanie aktualizacji albo klikniesz przycisk
  sprawdzania; domyślnie jest ono wyłączone. Sprawdzanie odczytuje z GitHuba numer wersji i nic nie pobiera.

Jeśli gra albo anticheat odmówi dostępu, Affix to pokaże i odpuści, nigdy nie próbuje tego obejść.
Żadne narzędzie nie zagwarantuje, że każdy anticheat to zaakceptuje. Szczegóły: [SECURITY.pl.md](SECURITY.pl.md).

## Pobieranie

Pobierz **`Affix.exe`** z najnowszego wydania na [stronie wydań](https://github.com/9Erza/Affix/releases) i uruchom. To cały program:
jeden plik, bez instalacji i rozpakowywania. Ikona pojawi się w zasobniku obok zegara.
Plik nie jest podpisany cyfrowo, więc Windows SmartScreen może ostrzegać. Sumę SHA-256 znajdziesz w opisie wydania,
a licencje pokaże `.\Affix.exe --licenses | Out-File licenses.txt`. Wymagania: **Windows 10 lub 11, 64-bit**.

## Pomóż sprawdzić procesory

Affix był sprawdzony tylko na jednym procesorze (AMD Ryzen 7 7800X3D), na którym autor używał go też
z Counter-Strike 2. Jeśli uruchamiasz go na innym, zwłaszcza
Intelu z rdzeniami P i E albo AMD z dwoma CCD, przyślij układ procesora, także gdy wszystko działa.
W PowerShellu, w folderze z `Affix.exe`:

```powershell
.\Affix.exe --topology | Out-File cpu.txt -Encoding utf8
notepad cpu.txt
```

Zawartość `cpu.txt` dołącz do
[zgłoszenia o procesorze](https://github.com/9Erza/Affix/issues/new?template=cpu-topology.yml). Plik zawiera wersję
Affix, nazwę procesora oraz jego rdzenie i pamięci podręczne.

## Budowanie ze źródeł

```powershell
git clone https://github.com/9Erza/Affix.git
cd Affix
cargo build --release   # -> target\release\affix.exe
```

Wymagania i kontrole: [docs/BUILDING.md](docs/BUILDING.md). Wydania i wersje:
[docs/RELEASING.md](docs/RELEASING.md).

## Dokumentacja

| | |
| --- | --- |
| [Historia zmian](CHANGELOG.pl.md) | Co się zmieniło w każdej wersji |
| [Plan](docs/PLAN.md) | Założenia, budżet zasobów i etapy |
| [Bezpieczeństwo](SECURITY.pl.md) | Model bezpieczeństwa, anticheaty, zgłaszanie podatności |
| [Tłumaczenia](docs/LOCALIZATION.md) | Jak działają języki i jak dodać nowy |
| [Budowanie](docs/BUILDING.md) · [Wydania](docs/RELEASING.md) | Dla współtwórców |

Dokumenty dla współtwórców (plan, budowanie, tłumaczenia, wydania) są tylko po angielsku.

Wersja angielska (podstawowa): [README.md](README.md).

## Powiązane projekty

- **[Process Core Optimizer](https://github.com/9Erza/ProcessCoreOptimizer)**: pełne narzędzie do sterowania
  procesami i CPU, z którego wyrósł Affix.
- **[FrameHub](https://github.com/9Erza/FrameHub)**: sterowanie wydajnością w grach, z benchmarkami i profilami gier.

## Autor i wsparcie

Autor: **[Eryk / 9Erza](https://github.com/9Erza)** · **[erza.studio](https://erza.studio)**

- Kod źródłowy: <https://github.com/9Erza/Affix>
- Autor na GitHubie: <https://github.com/9Erza>
- Strona: <https://erza.studio>
- Strona Affix: <https://erza.studio/affix/>
- Wsparcie (dobrowolne): <https://buymeacoffee.com/9erza>

Jeśli Affix dał Ci kilka klatek więcej, kawa pomoże go rozwijać. ☕

## Licencja

Affix jest wolnym i otwartym oprogramowaniem na licencji **[GNU GPL v3](LICENSE)** z wymogiem oznaczenia autora
([NOTICE.pl.md](NOTICE.pl.md)). W skrócie: możesz go używać, poznawać, zmieniać i udostępniać; każda udostępniona
wersja musi pozostać otwarta na tej samej licencji, być oznaczona jako zmieniona i zachować dopisek
*„Based on Affix by Erza — https://github.com/9Erza/Affix — https://erza.studio”* w oknie O programie i w README.

© 2026 Erza
