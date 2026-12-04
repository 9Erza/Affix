# Checks the environment for building Affix. Read-only, changes nothing.
$ok = $true
function Check($name, $cmd) {
    $found = Get-Command $cmd -ErrorAction SilentlyContinue
    if ($found) { Write-Host "[OK]   $name -> $($found.Source)" }
    else { Write-Host "[MISSING] $name ($cmd)"; $script:ok = $false }
}
Check "Git" "git"
Check "rustup" "rustup"
Check "cargo" "cargo"
Check "rustc" "rustc"

$vswhere = "${env:ProgramFiles(x86)}\Microsoft Visual Studio\Installer\vswhere.exe"
if (Test-Path $vswhere) {
    $vc = & $vswhere -latest -products * -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath
    if ($vc) { Write-Host "[OK]   MSVC (C++ Build Tools) -> $vc" }
    else { Write-Host "[MISSING] MSVC: install the Build Tools from docs\BUILDING.md"; $ok = $false }
} else { Write-Host "[MISSING] Visual Studio Installer / Build Tools"; $ok = $false }

if (Get-Command rustup -ErrorAction SilentlyContinue) {
    $targets = rustup target list --installed
    if ($targets -match "x86_64-pc-windows-msvc") { Write-Host "[OK]   target x86_64-pc-windows-msvc" }
    else { Write-Host "[MISSING] target x86_64-pc-windows-msvc (run: rustup show)"; $ok = $false }
}

$os = Get-CimInstance Win32_OperatingSystem
Write-Host "[INFO] $($os.Caption) build $($os.BuildNumber), logical processors: $env:NUMBER_OF_PROCESSORS"
if ($ok) { Write-Host "`nEnvironment ready." } else { Write-Host "`nInstall what is missing and run again."; exit 1 }
