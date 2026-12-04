#Requires -Version 5.1
<#
.SYNOPSIS
  Builds the portable release: dist\Affix-<version>-win-x64.zip + SHA256SUMS.txt.
  Used by the release workflow and for local test builds. Never uploads anything.
#>
$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $PSScriptRoot
Set-Location $root
$version = (Get-Content version.txt -Raw).Trim()

cargo build --release --locked
if ($LASTEXITCODE -ne 0) { throw "cargo build failed" }
$exe = Join-Path $root "target\release\affix.exe"

# The binary must report the same version (catches stale builds).
$out = Join-Path $env:TEMP "affix-version.txt"
Start-Process -FilePath $exe -ArgumentList "--version" -RedirectStandardOutput $out -Wait -NoNewWindow
$reported = (Get-Content $out -Raw).Trim()
if ($reported -ne "Affix $version") { throw "affix.exe reports '$reported', expected 'Affix $version'" }

# The version resource must match too (shown in Explorer file properties).
$info = (Get-Item $exe).VersionInfo
foreach ($field in "FileVersion", "ProductVersion") {
    if ($info.$field -ne $version) { throw "affix.exe $field is '$($info.$field)', expected '$version'" }
}

$name = "Affix-$version-win-x64"
$dist = Join-Path $root "dist"
$stage = Join-Path $dist $name
if (Test-Path $stage) { Remove-Item $stage -Recurse -Force }
New-Item -ItemType Directory -Path $stage | Out-Null
Copy-Item $exe, LICENSE, NOTICE.md, NOTICE.pl.md, README.md, README.pl.md, CHANGELOG.md, CHANGELOG.pl.md, config.example.toml -Destination $stage
Copy-Item locales -Destination (Join-Path $stage "locales") -Recurse

$zip = Join-Path $dist "$name.zip"
if (Test-Path $zip) { Remove-Item $zip -Force }
Compress-Archive -Path (Join-Path $stage "*") -DestinationPath $zip
$hash = (Get-FileHash $zip -Algorithm SHA256).Hash.ToLower()
"$hash  $name.zip" | Set-Content (Join-Path $dist "SHA256SUMS.txt") -Encoding ascii
Write-Host "Built $zip"
Write-Host "SHA-256 $hash"
