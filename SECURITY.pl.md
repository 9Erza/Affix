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

- Bez sieci: żadnych żądań HTTP, aktualizatora ani telemetrii. (Linki w oknie O programie tylko otwierają domyślną przeglądarkę po kliknięciu.)
- Bez usług, zadań zaplanowanych i wpisów rejestru poza opcjonalnym autostartem w `HKCU\...\Run`.
- Żadnych zmian ustawień systemu (plan zasilania, poprawki rejestru, BCD, usługi).
- Log zawiera tylko nazwy plików, PID i kody błędów; ścieżki profilu skracane do `%USERPROFILE%`.
- Konfiguracja zapisywana atomowo z kopią `.bak`.

## 7. Anticheaty

Affix robi to samo co „Ustaw koligację” w Menedżerze zadań: zmienia ustawienia harmonogramu przez publiczne
API i nigdy nie dotyka pamięci gry. Nie gwarantujemy, że żaden anticheat nie zareaguje. Odmowa dostępu
oznacza status i nic więcej, nigdy próbę obejścia. Żaden tekst w aplikacji ani dokumentacji nie może
obiecywać „bezpieczne dla VAC/FACEIT” ani podobnie.
