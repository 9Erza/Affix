# Affix – założenia i plan

[English](PLAN.md) · [**Polski**](PLAN.pl.md)

## 1. Cel
Jedna rzecz, zrobiona porządnie: użytkownik przypisuje programowi procesory logiczne (affinity albo CPU Sets),
a Affix stosuje to automatycznie przy każdym starcie programu. Poza zakresem v1: priorytety, EcoQoS,
monitoring sprzętu, aktualizator, telemetria, dostęp do sieci, usługi, sterowniki, affinity wątków, więcej niż 64 procesory.

Docelowy użytkownik: gracz lub zaawansowany użytkownik Windows 10/11 x64, np. CS2 na procesorze z kilkoma
CCD / grupami L3 albo z rdzeniami P i E.

## 2. Budżet zasobów (twardy)
| Metryka | Limit | Jak mierzyć |
|---|---|---|
| Pamięć prywatna w zasobniku | ≤ 5 MB | Menedżer zadań → Szczegóły → „Pamięć (prywatny zestaw roboczy)” po 10 min w zasobniku z 3 regułami |
| CPU w tle | ≈ 0%, < 1 s czasu CPU na godzinę | `(Get-Process affix).TotalProcessorTime` na starcie i po godzinie |
| Rozmiar `.exe` | ≤ 1 MB | `target\release\affix.exe` |
| Start do ikony | < 100 ms | czas startu w logu wersji debug |
| Otwarte okno ustawień | ≤ 15 MB, po zamknięciu powrót do budżetu tła | jak wyżej |

Przekroczenie budżetu to błąd do naprawy przed kolejnym etapem. Wyniki trafiają do dziennika projektu.

## 3. Technologia
- Rust stable, edycja 2024, cel `x86_64-pc-windows-msvc`.
- Zależności: `windows` (WinAPI), `serde` + `toml` (konfiguracja i języki).
  Planowana w etapie 3, za zgodą właściciela: `embed-resource` (tylko przy budowaniu: manifest, ikona, zasób wersji).
- Interfejs: czyste Win32 (okno, ListView, pola wyboru). Bez WebView, GPU i frameworków.
- Manifest: `asInvoker`, DPI `PerMonitorV2`, Common Controls 6, `supportedOS` Windows 10/11.
- Zasób wersji (`FileVersion`, `ProductVersion`) generowany z `version.txt` w etapie 3.

## 4. Architektura
```
affix.exe
├─ wątek główny: pętla komunikatów (ikona w zasobniku, okno ustawień na żądanie)
└─ wątek watchera: jeden cykl co scan_interval_ms, czeka na zdarzeniu stop (natychmiastowe zamknięcie)
```
Moduły (`src/`): `config` (TOML, zapis atomowy), `i18n` (języki), `safety` (twarde zasady, czysta logika),
`topology` (CPU Sets + L3), `process` (jeden uchwyt: sprawdź → zmień), `watcher`, `tray`, `ui`.
Czysta logika nie używa WinAPI i ma testy.

### Pliki
- Konfiguracja: `%APPDATA%\Affix\config.toml`. Tryb przenośny: gdy obok `.exe` leży `affix.portable`,
  konfiguracja i języki użytkownika są obok `.exe`. Przykład: `config.example.toml`.
- Zapis: `config.toml.tmp` → `ReplaceFileW`, poprzedni plik zostaje jako `config.toml.bak`. Uszkodzony plik: wczytaj
  `.bak`, uszkodzony zachowaj jako `config.toml.broken-<czas>`, pokaż `error.config_broken`.
- Języki użytkownika: `%APPDATA%\Affix\locales\*.toml` (`docs/LOCALIZATION.pl.md`).
- Log: `%LOCALAPPDATA%\Affix\affix.log`, maks. 256 KB, jedna rotacja (`.1`), tylko zmiany i błędy, ten sam
  błąd (exe, powód) maks. raz na 60 s. Komunikaty logu służą diagnostyce i są po angielsku.

### Watcher (jeden cykl)
1. `CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS)`: PID i nazwa pliku każdego procesu, jeden raz.
2. Dla każdej nazwy: wyszukanie w `HashMap<nazwa, reguły>`. Brak reguły = nic (żaden uchwyt nie jest otwierany).
3. Nowa instancja (PID spoza stanu): `OpenProcess` z prawami z `SECURITY.md`, czas utworzenia
   (`GetProcessTimes`) i ścieżka (`QueryFullProcessImageNameW`) z TEGO SAMEGO uchwytu, kontrole bezpieczeństwa,
   wybór reguły (ze ścieżką wygrywa z regułą po nazwie), zapis stanu wyjściowego, zmiana, zapis `Outcome`.
4. Instancje, których nie ma w odczycie, znikają ze stanu.
5. Co 10 s: odczyt maski / CPU Sets zastosowanych instancji. Różnica → ponowne zastosowanie, maks. 5 razy
   na instancję, potem status `status.fighting` i Affix zostawia program w spokoju.
6. Uchwyty nie są trzymane między cyklami (sprawdzanie dryfu otwiera je na nowo i weryfikuje czas utworzenia).

### Tryby
| | Affinity | CPU Sets |
|---|---|---|
| API | `SetProcessAffinityMask` | `SetProcessDefaultCpuSets` |
| Działanie | TYLKO na wybranych LP | harmonogram preferuje wybrane LP |
| Efekt uboczny | czyści CPU Sets procesu | poszerza zawężone affinity do maski systemowej |
| Domyślny w UI | nie | **tak** (bezpieczniejszy dla wydajności) |

Wyniki są uczciwe: `Applied`, `Partial(powód)`, `AccessDenied`, `IdentityMismatch`, `SkippedProtected`,
`Failed(kod)`. Jako gotowe zapamiętywane jest tylko `Applied`.

### Topologia i presety
Źródła: `GetSystemCpuSetInformation` (ID, LP, rdzeń, indeks LLC, klasa wydajności, grupa) oraz
`GetLogicalProcessorInformationEx(RelationCache)` (rozmiar L3 i maska procesorów). Presety, pokazywane tylko gdy mają sens:
`all`, `no_smt` (pierwszy LP każdego rdzenia), `p_cores` / `e_cores` (tylko procesory hybrydowe),
`llc_N` (wszystkie LP z jednym L3; tylko przy więcej niż jednym L3), `largest_l3` (LP z największym L3, np. CCD
z 3D V-Cache; tylko gdy rozmiary L3 się różnią). Więcej niż jedna grupa procesorów (> 64 LP): tylko odczyt z komunikatem.

### Uprawnienia
Affix działa jako zwykły użytkownik. Proces uruchomiony jako administrator albo chroniony przez anticheat może
odmówić dostępu: status to wtedy `status.needs_admin` albo `status.access_denied`, nigdy obejście. Opcjonalny
autostart z uprawnieniami administratora (Harmonogram zadań) to etap 5 i decyzja właściciela.

## 5. Etapy
| Etap | Zakres | Gotowe, gdy |
|---|---|---|
| 0 | Środowisko na PC, pierwszy build | `cargo build --release`, `cargo test` i `Check-Repo.ps1` przechodzą na Windows |
| 1 | Topologia + presety, `affix --topology` | testy na danych 7800X3D, 7950X3D i Intel 14700K; wynik na PC właściciela zgadza się z Menedżerem zadań |
| 2 | Silnik: `process` + `watcher`, tryb bez okna `--watch`, `--inspect <pid>` | testy ręczne 1–7 przechodzą |
| 3 | Manifest, zasób wersji, ikona, zasobnik, pojedyncza instancja, log, podłączone i18n | budżet tła spełniony i zapisany; menu po angielsku i po polsku |
| 4 | Okno ustawień (Win32) + O programie | dodanie reguły z listy procesów lub przez *Przeglądaj*, presety, statusy instancji, zmiana języka; O programie pokazuje `about.attribution`, `about.license`, wersję i linki (repo, github.com/9Erza, erza.studio, buymeacoffee.com/9erza); mieści polskie teksty |
| 5 | Autostart, *Wstrzymaj* / *Przywróć wszystko*, tryb przenośny, dopracowanie | pełny budżet spełniony, test 8 (CS2) zrobiony |
| 6 | Pierwsze wydanie `0.1.0` (albo `-beta.1`) | informacje licencyjne bibliotek w paczce, według `docs/RELEASING.pl.md`; publikuje właściciel |

## 6. Testy ręczne
1. Reguła affinity dla `notepad.exe` → Menedżer zadań → *Ustaw koligację* pokazuje wybrane LP.
2. Zamknij i otwórz Notatnik → reguła działa ponownie w ciągu jednego cyklu.
3. Reguła ze ścieżką + kopia `notepad.exe` w innym folderze → kopia NIE jest ruszana.
4. Tryb CPU Sets → `affix --inspect <pid>` pokazuje ID zestawów i pełne affinity.
5. Zmień affinity ręcznie w Menedżerze zadań → wraca w ≤ 10 s; po 5 razach Affix odpuszcza.
6. Notatnik jako administrator → `status.needs_admin`, brak awarii, wpis w logu raz na 60 s.
7. Reguła dla `explorer.exe` albo programu z `C:\Windows` → odrzucona przy zapisie i przez watcher.
8. CS2: to samo demo 3× bez i 3× z regułą, PresentMon albo CapFrameX, porównanie średnich FPS i 1% low.
   Wynik trafia do dziennika projektu; README nigdy nie obiecuje zysku.
9. (od etapu 3) Zmiana języka Windows PL ↔ EN przy `language = "auto"` → zasobnik i okno się dostosowują.
