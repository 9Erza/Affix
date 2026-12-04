# Budowanie

[English](BUILDING.md) · [**Polski**](BUILDING.pl.md)

## Jednorazowa konfiguracja (Windows 10/11 x64, PowerShell)

```powershell
# 1. Rust
winget install Rustlang.Rustup

# 2. Kompilator MSVC i Windows SDK (wymagane przez Rust na Windows)
winget install Microsoft.VisualStudio.2022.BuildTools --override "--quiet --wait --add Microsoft.VisualStudio.Workload.VCTools --includeRecommended"

# 3. Otwórz NOWE okno PowerShell, potem w folderze repozytorium:
rustup show            # instaluje toolchain z rust-toolchain.toml
powershell -ExecutionPolicy Bypass -File tools\check-env.ps1
```

## Codzienne komendy

```powershell
cargo test                       # testy jednostkowe (czysta logika, języki, konfiguracja)
cargo build --release            # -> target\release\affix.exe
cargo run -- --version           # wersja debug z konsolą
powershell -ExecutionPolicy Bypass -File tools\Check-Repo.ps1      # te same kontrole co CI
powershell -ExecutionPolicy Bypass -File tools\Build-Portable.ps1  # lokalna paczka w dist\
```

Przed każdym commitem: `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test`,
`tools\Check-Repo.ps1`.

Opcjonalnie do pomiarów: Process Explorer (Sysinternals), PresentMon albo CapFrameX.
