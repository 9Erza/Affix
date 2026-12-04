# Building

[**English**](BUILDING.md) · [Polski](BUILDING.pl.md)

## One-time setup (Windows 10/11 x64, PowerShell)

```powershell
# 1. Rust
winget install Rustlang.Rustup

# 2. MSVC compiler and Windows SDK (required by Rust on Windows)
winget install Microsoft.VisualStudio.2022.BuildTools --override "--quiet --wait --add Microsoft.VisualStudio.Workload.VCTools --includeRecommended"

# 3. Open a NEW PowerShell window, then in the repository:
rustup show            # installs the toolchain pinned in rust-toolchain.toml
powershell -ExecutionPolicy Bypass -File tools\check-env.ps1
```

## Everyday commands

```powershell
cargo test                       # unit tests (pure logic, locales, config)
cargo build --release            # -> target\release\affix.exe
cargo run -- --version           # debug build with a console
powershell -ExecutionPolicy Bypass -File tools\Check-Repo.ps1      # same checks as CI
powershell -ExecutionPolicy Bypass -File tools\Build-Portable.ps1  # local release package in dist\
```

Before every commit: `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test`,
`tools\Check-Repo.ps1`.

Optional for measurements: Process Explorer (Sysinternals), PresentMon or CapFrameX.
