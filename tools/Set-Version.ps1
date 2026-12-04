#Requires -Version 5.1
<#
.SYNOPSIS
  Prepares a release: the ONLY supported way to change the Affix version.
.DESCRIPTION
  1. Writes version.txt (single source of truth) and Cargo.toml, refreshes Cargo.lock.
  2. Moves the [Unreleased] entries of CHANGELOG.md and CHANGELOG.pl.md under a new
     "## [X.Y.Z] - YYYY-MM-DD" heading and opens a fresh, empty [Unreleased] section.
  3. Updates the version badge in README.md and README.pl.md.
  4. Creates docs/release-notes/X.Y.Z.md and X.Y.Z.pl.md from the templates (if missing).
  Then run tools/Check-Repo.ps1, review, commit "chore(release): vX.Y.Z" and tag vX.Y.Z.
  Full procedure: docs/RELEASING.md.
.EXAMPLE
  powershell -ExecutionPolicy Bypass -File tools\Set-Version.ps1 -Version 0.2.0
.EXAMPLE
  powershell -ExecutionPolicy Bypass -File tools\Set-Version.ps1 -Version 0.3.0-beta.1
#>
param(
    [Parameter(Mandatory = $true)][string]$Version,
    [switch]$AllowEmptyChangelog
)

$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $PSScriptRoot
$utf8 = New-Object System.Text.UTF8Encoding($false)
function Read-Text([string]$rel) { [System.IO.File]::ReadAllText((Join-Path $root $rel), $utf8) }
function Write-Text([string]$rel, [string]$text) { [System.IO.File]::WriteAllText((Join-Path $root $rel), $text, $utf8) }

$semver = '^(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)(-(alpha|beta|rc)\.(0|[1-9]\d*))?$'
if ($Version -notmatch $semver) { throw "Not a supported version: '$Version'. Use X.Y.Z or X.Y.Z-alpha.N / -beta.N / -rc.N." }

$old = (Read-Text "version.txt").Trim()
if ($old -eq $Version) { throw "version.txt is already $Version." }
$date = Get-Date -Format "yyyy-MM-dd"

# --- changelogs (validate both before writing anything) ---------------------
$logs = @(
    @{ File = "CHANGELOG.md";    Unreleased = "## [Unreleased]" },
    @{ File = "CHANGELOG.pl.md"; Unreleased = "## [Nieopublikowane]" }
)
foreach ($log in $logs) {
    $text = Read-Text $log.File
    $start = $text.IndexOf($log.Unreleased)
    if ($start -lt 0) { throw "$($log.File): heading '$($log.Unreleased)' not found." }
    $bodyStart = $start + $log.Unreleased.Length
    $next = $text.IndexOf("`n## [", $bodyStart)
    $body = if ($next -lt 0) { $text.Substring($bodyStart) } else { $text.Substring($bodyStart, $next - $bodyStart) }
    $entries = ([regex]::Matches($body, '(?m)^- ')).Count
    if ($entries -eq 0 -and -not $AllowEmptyChangelog) { throw "$($log.File): [Unreleased] is empty. Add entries or pass -AllowEmptyChangelog." }
    if ($text -match [regex]::Escape("## [$Version]")) { throw "$($log.File) already has a $Version section." }
    $log.Text = $text.Substring(0, $start) + $log.Unreleased + "`n`n## [$Version] - $date" + $body + $(if ($next -lt 0) { "" } else { $text.Substring($next) })
}

# --- version.txt + Cargo.toml + Cargo.lock ---------------------------------
Write-Text "version.txt" "$Version`n"
$cargo = Read-Text "Cargo.toml"
$cargo = [regex]::Replace($cargo, '(?m)^version = "[^"]*"', "version = `"$Version`"", 1)
Write-Text "Cargo.toml" $cargo
& cargo metadata --format-version 1 --offline *> $null
if ($LASTEXITCODE -ne 0) { & cargo metadata --format-version 1 *> $null }

foreach ($log in $logs) { Write-Text $log.File $log.Text }

# --- README badges ---------------------------------------------------------
$badge = $Version -replace '-', '--'
foreach ($readme in @("README.md", "README.pl.md")) {
    $text = Read-Text $readme
    $text = [regex]::Replace($text, 'img\.shields\.io/badge/version-[^-?]+(--[^-?]+)*-', "img.shields.io/badge/version-$badge-")
    Write-Text $readme $text
}

# --- release notes from templates ------------------------------------------
foreach ($pair in @(@("TEMPLATE.md", "$Version.md"), @("TEMPLATE.pl.md", "$Version.pl.md"))) {
    $target = "docs/release-notes/$($pair[1])"
    if (-not (Test-Path (Join-Path $root $target))) {
        $text = (Read-Text "docs/release-notes/$($pair[0])").Replace("{version}", $Version).Replace("{date}", $date)
        Write-Text $target $text
    }
}

Write-Host "Version $old -> $Version"
Write-Host "Next: fill docs/release-notes/$Version.md and $Version.pl.md, run tools\Check-Repo.ps1, then commit and tag (docs/RELEASING.md)."
