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
Copy-Item SECURITY.md, SECURITY.pl.md -Destination $stage
New-Item -ItemType Directory -Path (Join-Path $stage "docs") | Out-Null
Copy-Item docs\PLAN.md, docs\BUILDING.md, docs\LOCALIZATION.md, docs\RELEASING.md -Destination (Join-Path $stage "docs")

# Licenses of what is inside affix.exe (NOTICE.md): the crates of this build,
# taken from their own packages, and the Rust standard library.
$utf8 = New-Object System.Text.UTF8Encoding($false)
$meta = cargo metadata --format-version 1 --locked --filter-platform x86_64-pc-windows-msvc | ConvertFrom-Json
if ($LASTEXITCODE -ne 0) { throw "cargo metadata failed" }
$crates = cargo tree --locked --target x86_64-pc-windows-msvc -e normal --prefix none -f "{p}" |
    ForEach-Object { if ($_ -match '^(\S+) v(\S+)') { "$($Matches[1]) $($Matches[2])" } } | Sort-Object -Unique
if ($LASTEXITCODE -ne 0) { throw "cargo tree failed" }
$text = New-Object System.Text.StringBuilder
[void]$text.AppendLine("Third-party components of affix.exe $version")
foreach ($crate in $crates) {
    $id, $v = $crate -split ' '
    if ($id -eq "affix") { continue }
    $package = $meta.packages | Where-Object { $_.name -eq $id -and $_.version -eq $v }
    if (-not $package) { throw "no metadata for $crate" }
    $files = @(Get-ChildItem (Split-Path $package.manifest_path) -File |
        Where-Object { $_.Name -match '^(LICEN[CS]E|COPYING|COPYRIGHT|NOTICE|UNLICENSE)' } | Sort-Object Name)
    if ($files.Count -eq 0) { throw "$crate has no license file" }
    [void]$text.AppendLine().AppendLine(("=" * 72)).AppendLine("$crate ($($package.license))")
    foreach ($file in $files) {
        [void]$text.AppendLine().AppendLine("--- $($file.Name)").AppendLine([System.IO.File]::ReadAllText($file.FullName, $utf8))
    }
}
[void]$text.AppendLine(("=" * 72)).AppendLine("Rust standard library (MIT OR Apache-2.0): see RUST-LIBRARY-COPYRIGHT.html")
[void]$text.AppendLine("Microsoft Visual C++ runtime, linked in: (c) Microsoft Corporation, under the Visual Studio license terms.")
[System.IO.File]::WriteAllText((Join-Path $stage "THIRD-PARTY-LICENSES.txt"), $text.ToString(), $utf8)
$rust = Join-Path (rustc --print sysroot) "share\doc\rust\COPYRIGHT-library.html"
if (-not (Test-Path $rust)) { throw "$rust is missing" }
Copy-Item $rust -Destination (Join-Path $stage "RUST-LIBRARY-COPYRIGHT.html")

# Every relative link of a packaged document must lead somewhere in the package.
$broken = foreach ($doc in Get-ChildItem $stage -Recurse -Filter *.md) {
    foreach ($m in [regex]::Matches([System.IO.File]::ReadAllText($doc.FullName, $utf8), '\]\((?!https?:|mailto:|#)([^)#\s]+)')) {
        $target = $m.Groups[1].Value
        if (-not (Test-Path (Join-Path $doc.DirectoryName $target))) { "$($doc.Name) -> $target" }
    }
}
if ($broken) { throw "broken links in the package: $($broken -join '; ')" }

$zip = Join-Path $dist "$name.zip"
if (Test-Path $zip) { Remove-Item $zip -Force }
Compress-Archive -Path (Join-Path $stage "*") -DestinationPath $zip
$hash = (Get-FileHash $zip -Algorithm SHA256).Hash.ToLower()
"$hash  $name.zip" | Set-Content (Join-Path $dist "SHA256SUMS.txt") -Encoding ascii
Write-Host "Built $zip"
Write-Host "SHA-256 $hash"
