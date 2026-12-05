#Requires -Version 5.1
<#
.SYNOPSIS
  Builds the release: one file, dist\Affix.exe, with the licenses inside (--licenses).
  Used by the release workflow and for local test builds. Never uploads anything.
#>
param([switch]$UpdateNotices)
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

# Notices of what is inside affix.exe, embedded into it (NOTICE.md). The crates
# are used under their MIT option. The file is committed; a release fails when
# it no longer matches the crates of the build.
$utf8 = New-Object System.Text.UTF8Encoding($false)
$meta = cargo metadata --format-version 1 --locked --filter-platform x86_64-pc-windows-msvc | ConvertFrom-Json
if ($LASTEXITCODE -ne 0) { throw "cargo metadata failed" }
$crates = cargo tree --locked --target x86_64-pc-windows-msvc -e normal --prefix none -f "{p}" |
    ForEach-Object { if ($_ -match '^(\S+) v(\S+)') { "$($Matches[1]) $($Matches[2])" } } | Sort-Object -Unique
if ($LASTEXITCODE -ne 0) { throw "cargo tree failed" }
$texts = [ordered]@{}
foreach ($crate in $crates) {
    $id, $v = $crate -split ' '
    if ($id -eq "affix") { continue }
    $package = $meta.packages | Where-Object { $_.name -eq $id -and $_.version -eq $v }
    if (-not $package) { throw "no metadata for $crate" }
    $file = @(Get-ChildItem (Split-Path $package.manifest_path) -File |
        Where-Object { $_.Name -match '^LICEN[CS]E.*MIT' })
    if ($file.Count -ne 1) { throw "$crate has no single MIT license file" }
    $body = [System.IO.File]::ReadAllText($file[0].FullName, $utf8).Replace("`r`n", "`n").Trim()
    if (-not $texts.Contains($body)) { $texts[$body] = New-Object System.Collections.Generic.List[string] }
    $texts[$body].Add($crate)
}
$out = New-Object System.Text.StringBuilder
[void]$out.Append("Third-party components of affix.exe, used under the MIT license.`n")
foreach ($body in $texts.Keys) {
    [void]$out.Append("`n" + ("=" * 72) + "`n" + ($texts[$body] -join ", ") + "`n`n" + $body + "`n")
}
[void]$out.Append("`n" + ("=" * 72) + "`nRust standard library: Copyright (c) The Rust Project Contributors, MIT license as above.`n")
[void]$out.Append("https://github.com/rust-lang/rust/blob/master/COPYRIGHT`n")
[void]$out.Append("Microsoft Visual C++ runtime, linked in: (c) Microsoft Corporation, under the Visual Studio license terms.`n")
$notices = Join-Path $root "assets\third-party.txt"
if ($UpdateNotices) {
    [System.IO.File]::WriteAllText($notices, $out.ToString(), $utf8)
    cargo build --release --locked
    if ($LASTEXITCODE -ne 0) { throw "cargo build failed" }
} elseif (-not (Test-Path $notices) -or
    [System.IO.File]::ReadAllText($notices, $utf8).Replace("`r`n", "`n") -ne $out.ToString()) {
    throw "assets\third-party.txt is out of date: run tools\Build-Portable.ps1 -UpdateNotices and commit it"
}

$dist = Join-Path $root "dist"
New-Item -ItemType Directory -Path $dist -Force | Out-Null
$target = Join-Path $dist "Affix.exe"
Copy-Item $exe $target -Force
$hash = (Get-FileHash $target -Algorithm SHA256).Hash.ToLower()
Write-Host "Built $target"
Write-Host "SHA-256 $hash"
