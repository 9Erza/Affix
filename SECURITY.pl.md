# Bezpieczeństwo

[English](SECURITY.md) · [**Polski**](SECURITY.pl.md)

Affix zmienia sposób, w jaki Windows przydziela rdzenie innym programom, więc obowiązują go ścisłe zasady.
Wiążą każdego współtwórcę i każdego agenta AI; odstępstwo wymaga wyraźnej zgody właściciela.

## Zgłaszanie podatności

Użyj **prywatnego zgłaszania podatności na GitHubie** (zakładka Security → *Report a vulnerability*),
a nie publicznego zgłoszenia. Odpowiedź przyjdzie jak najszybciej; poprawka wyjdzie z podziękowaniem,
chyba że wolisz inaczej.

## 1. Dostęp do procesów

- Dozwolone prawa: `PROCESS_QUERY_LIMITED_INFORMATION`, `PROCESS_SET_LIMITED_INFORMATION`,
  `PROCESS_SET_INFORMATION`. Nic więcej.
- Zakazane: `PROCESS_VM_READ`, `PROCESS_VM_WRITE`, `PROCESS_VM_OPERATION`, `PROCESS_ALL_ACCESS`,
  `PROCESS_CREATE_THREAD`, `PROCESS_DUP_HANDLE`, włączanie `SeDebugPrivilege`, czytanie modułów lub pamięci,
  wstrzykiwanie, hooki, sterowniki, zmiany wątków (`SetThreadAffinityMask`).
- Tylko udokumentowane API Kernel32. Żadnych wywołań `Nt*` / `Zw*`.

## 2. Tożsamość: jeden uchwyt

- Sam PID nigdy nie wystarcza. Tożsamość = PID + czas utworzenia + nazwa (+ ścieżka, gdy reguła ją ma).
- Sprawdzenie i zmiana odbywają się na **tym samym uchwycie**. Otwarty uchwyt utrzymuje obiekt procesu,
  więc PID nie może w międzyczasie trafić do innego programu.
- Ścieżka pochodzi tylko z `QueryFullProcessImageNameW`. Jeśli nie da się jej odczytać, reguła ze ścieżką się nie dopasuje.
- Reguła ze ścieżką nigdy nie przechodzi na program o tej samej nazwie w innym miejscu.

## 3. Nigdy nie zmieniane

- PID 0 i 4, sam Affix, procesy z sesji 0 (usługi).
- Nazwy z listy chronionej (`src/safety.rs`).
- Programy z katalogu Windows (`%WINDIR%\...`), zawsze, także ręcznie.
- Reguły są odrzucane przy zapisie, a watcher sprawdza je ponownie (dwie warstwy).

## 4. Maski i topologia

- Pusta maska albo procesor spoza widocznych to błąd walidacji; nic nie jest zmieniane.
- Więcej niż jedna grupa procesorów: tylko odczyt.
- Interfejs ostrzega, gdy reguła zostawia mniej niż 2 rdzenie fizyczne.

## 5. Zachowanie w czasie

- Dryf: maksymalnie 5 ponownych zastosowań na instancję, potem Affix przestaje (nigdy nie walczy z programem).
- *Wstrzymaj* i *Przywróć wszystko* przywracają działające instancje do stanu wyjściowego (po sprawdzeniu tożsamości).
  Po zamknięciu Affix ustawienia zostają do końca działania programu.
- Błąd jednej instancji nigdy nie zatrzymuje watchera. Żadnych panik w pętli.

## 6. System i dane

- Bez sieci: program w ogóle nie łączy się z siecią, chyba że włączysz automatyczne sprawdzanie aktualizacji albo
  klikniesz przycisk sprawdzania; domyślnie jest ono wyłączone. Nie ma aktualizatora (nic nie jest pobierane ani
  instalowane) ani telemetrii. (Linki w oknie O programie tylko otwierają domyślną przeglądarkę po kliknięciu.)
- Te dwa wyjątki wysyłają jedno żądanie HTTPS GET o
  `https://raw.githubusercontent.com/9Erza/Affix/main/version.txt`, z identyfikatorem klienta `Affix`, bez
  ciasteczek, logowania i przekierowań (z systemowymi ustawieniami proxy). Odpowiedź jest tylko porównywana jako
  numer wersji, z limitem rozmiaru i czasu. Automatyczne sprawdzanie działa najwyżej raz na uruchomienie i raz
  dziennie. Kopia administratora nigdy nie sprawdza.
- Bez usług, zadań zaplanowanych i wpisów rejestru poza dwoma opcjonalnymi autostartami, domyślnie wyłączonymi
  i przełączanymi tylko przez użytkownika: wartością w `HKCU\...\Run` albo jednym zadaniem zaplanowanym dla
  autostartu jako administrator (punkt 8).
- Żadnych zmian ustawień systemu (plan zasilania, poprawki rejestru, BCD, usługi).
- Log zawiera tylko nazwy plików, PID i kody błędów; ścieżki profilu skracane do `%USERPROFILE%`.
- Konfiguracja zapisywana atomowo z kopią `.bak`.

## 7. Anticheaty

Affix robi to samo co „Ustaw koligację” w Menedżerze zadań: zmienia ustawienia harmonogramu przez publiczne
API i nigdy nie dotyka pamięci gry. Nie gwarantujemy, że żaden anticheat nie zareaguje. Odmowa dostępu
oznacza status i nic więcej, nigdy próbę obejścia. Żaden tekst w aplikacji ani dokumentacji nie może
obiecywać „bezpieczne dla VAC/FACEIT” ani podobnie.

## 8. Opcjonalny autostart jako administrator

Zadanie startujące z prawami administratora nie może uruchamiać, wczytywać ani uznawać za zaufane niczego, co
potrafi podmienić program bez tych praw. W przeciwnym razie dowolny program użytkownika zdobyłby przez Affix
prawa administratora.

- Włączenie wymaga jednego potwierdzenia Windows (UAC). Affix kopiuje wtedy `affix.exe` do `Program Files\Affix`,
  gdzie zapisywać mogą tylko administratorzy, a zadanie *Affix elevated autostart* (przy logowaniu tego
  użytkownika, z najwyższymi uprawnieniami) uruchamia wyłącznie tę kopię. Ścieżki pochodzą z API Windows, nigdy
  ze zmiennych środowiskowych.
- Kopia administratora ma **własną konfigurację** w tym samym folderze. Powstaje jako kopia Twoich reguł, które
  proces z uprawnieniami pokazuje Ci do potwierdzenia; późniejsze zmiany zwykłej konfiguracji do niej nie
  trafiają. Jej reguły zmieniasz w jej własnym oknie ustawień.
- Kopia z uprawnieniami nigdy nie czyta ani nie zapisuje folderów użytkownika: żadnej konfiguracji, plików
  językowych ani logu z `%APPDATA%`, `%LOCALAPPDATA%` czy obok kopii przenośnej. Jej log leży w
  `Program Files\Affix`.
- W kopii z uprawnieniami wyłączone są *Przeglądaj* (okno wyboru pliku wczytuje rozszerzenia innych programów)
  i linki na ekranie O programie, a także sprawdzanie aktualizacji. `affix.exe --elevated` nie uruchomi się z żadnego innego folderu.
- Od programów bez praw administratora przyjmuje tylko jeden komunikat: „pokaż okno ustawień”.
- Zadania nie da się utworzyć, gdy potwierdzasz kontem innym niż własne.
- `affix.exe` wczytuje biblioteki z folderu systemowego Windows, a nie ze swojego, więc plik podrzucony obok
  uruchamianej kopii (np. w *Pobranych*) nie zostanie wykonany z prawami administratora.
- Kopia powstaje z działającego `affix.exe` odczytanego przed Twoim potwierdzeniem; dopóki pytanie jest otwarte,
  tego pliku nie da się przemianować ani podmienić. Reguły wyłączone także są wymienione.
- Ograniczenie: włączając, ufasz temu `affix.exe`, który właśnie działa, tak jak przy każdym instalatorze. Włączaj
  tylko z kopii, której ufasz. Aktualizacja Affix nie aktualizuje kopii administratora: wyłącz i włącz
  przełącznik ponownie.
- Punkty 1–7 obowiązują także kopię z uprawnieniami. Ręczne *Uruchom jako administrator* to nie ten tryb: używa
  zwykłej konfiguracji, na Twoją decyzję.
