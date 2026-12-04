#Requires -Version 5.1
<#
.SYNOPSIS
  Repository consistency checks. Runs in CI on every push and before every release.
.DESCRIPTION
  - version.txt is valid SemVer and equals Cargo.toml and Cargo.lock
  - CHANGELOG.md / CHANGELOG.pl.md: same released versions, same number of
    [Unreleased] entries, newest released version = version.txt
  - README badges show version.txt
  - user documents (README, CHANGELOG, SECURITY, NOTICE, release notes) have a Polish
    twin (*.pl.md) and both link to each other; all other documents are English only
  - no private agent file (AGENTS*.md, CLAUDE.md, .ai/, .claude/, .codex/, .opencode/) is tracked
  - en and pl locales exist
  - with -Tag: the tag equals "v" + version.txt and release notes exist in both languages
#>
param([string]$Tag = "")

$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $PSScriptRoot
$utf8 = New-Object System.Text.UTF8Encoding($false)
function Read-Text([string]$rel) { [System.IO.File]::ReadAllText((Join-Path $root $rel), $utf8) }
$failures = New-Object System.Collections.Generic.List[string]
function Check([string]$name, [scriptblock]$body) {
    try { $d = & $body; Write-Host "PASS  $name $d" -ForegroundColor Green }
    catch { $failures.Add($name); Write-Host "FAIL  $name -- $($_.Exception.Message)" -ForegroundColor Red }
}

$version = (Read-Text "version.txt").Trim()

Check "version.txt is SemVer" {
    if ($version -notmatch '^(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)(-(alpha|beta|rc)\.(0|[1-9]\d*))?$') { throw "'$version'" }
    "($version)"
}
Check "Cargo.toml version = version.txt" {
    $m = [regex]::Match((Read-Text "Cargo.toml"), '(?m)^version = "([^"]*)"')
    if ($m.Groups[1].Value -ne $version) { throw "Cargo.toml has $($m.Groups[1].Value)" }
}
Check "Cargo.lock version = version.txt" {
    if ((Read-Text "Cargo.lock") -notmatch "name = `"affix`"\r?\nversion = `"$([regex]::Escape($version))`"") { throw "run cargo build" }
}

function Get-Log([string]$file, [string]$unreleased) {
    $text = Read-Text $file
    $start = $text.IndexOf($unreleased)
    if ($start -lt 0) { throw "$file has no '$unreleased' heading" }
    $after = $start + $unreleased.Length
    $next = $text.IndexOf("`n## [", $after)
    $body = if ($next -lt 0) { $text.Substring($after) } else { $text.Substring($after, $next - $after) }
    @{
        Entries  = ([regex]::Matches($body, '(?m)^- ')).Count
        Versions = @([regex]::Matches($text, '(?m)^## \[(\d+\.\d+\.\d+[^\]]*)\]') | ForEach-Object { $_.Groups[1].Value })
    }
}
Check "changelogs are in sync (EN/PL)" {
    $en = Get-Log "CHANGELOG.md" "## [Unreleased]"
    $pl = Get-Log "CHANGELOG.pl.md" "## [Nieopublikowane]"
    if (($en.Versions -join ",") -ne ($pl.Versions -join ",")) { throw "released versions differ: EN [$($en.Versions -join ', ')] PL [$($pl.Versions -join ', ')]" }
    if ($en.Entries -ne $pl.Entries) { throw "[Unreleased] has $($en.Entries) entries in EN and $($pl.Entries) in PL" }
    if ($en.Versions.Count -gt 0 -and $en.Versions[0] -ne $version) { throw "newest changelog version $($en.Versions[0]) != version.txt $version" }
    "($($en.Entries) unreleased entries)"
}
Check "README badges show version.txt" {
    $badge = $version -replace '-', '--'
    foreach ($f in @("README.md", "README.pl.md")) {
        if ((Read-Text $f) -notmatch [regex]::Escape("img.shields.io/badge/version-$badge-")) { throw "$f badge is not $version" }
    }
}
Check "user documents have a Polish twin, other documents are English only" {
    # Only files tracked by git: private agent files are ignored and never checked.
    $userDoc = '^((README|CHANGELOG|SECURITY|NOTICE)(\.pl)?\.md$|docs/release-notes/)'
    $tracked = @(git -C $root ls-files -- "*.md" | Where-Object { $_ -notlike ".github/*" })
    $bad = @($tracked | Where-Object { $_ -like "*.pl.md" -and $_ -notmatch $userDoc } | ForEach-Object { "${_}: contributor documents are English only" })
    $docs = @($tracked | Where-Object { $_ -match $userDoc -and $_ -notlike "*.pl.md" } |
        ForEach-Object { Get-Item (Join-Path $root $_) })
    foreach ($d in $docs) {
        $pl = Join-Path $d.DirectoryName ($d.BaseName + ".pl.md")
        if (-not (Test-Path $pl)) { $bad += "$($d.Name): no $($d.BaseName).pl.md"; continue }
        if ((Get-Content $d.FullName -Raw -Encoding UTF8) -notmatch [regex]::Escape("$($d.BaseName).pl.md")) { $bad += "$($d.Name) does not link to the Polish version" }
        if ((Get-Content $pl -Raw -Encoding UTF8) -notmatch [regex]::Escape("$($d.BaseName).md")) { $bad += "$($d.BaseName).pl.md does not link to the English version" }
    }
    if ($bad.Count -gt 0) { throw ($bad -join "; ") }
    "($($docs.Count) pairs)"
}
Check "no private agent files are tracked" {
    $private = @(git -C $root ls-files | Where-Object { $_ -match '^(AGENTS(\.pl)?\.md|CLAUDE\.md|\.ai/|\.claude/|\.codex/|\.opencode/)' })
    if ($private.Count -gt 0) { throw "remove from git (git rm --cached): $($private -join ', ')" }
}
Check "en and pl locales exist" {
    foreach ($l in @("en", "pl")) { if (-not (Test-Path (Join-Path $root "locales/$l.toml"))) { throw "locales/$l.toml missing" } }
}
if ($Tag) {
    Check "tag matches version.txt" { if ($Tag -ne "v$version") { throw "tag $Tag, version.txt $version" } }
    Check "release notes exist (EN/PL)" {
        foreach ($f in @("docs/release-notes/$version.md", "docs/release-notes/$version.pl.md")) { if (-not (Test-Path (Join-Path $root $f))) { throw "$f missing" } }
    }
}

if ($failures.Count -gt 0) { Write-Host "`n$($failures.Count) check(s) failed." -ForegroundColor Red; exit 1 }
Write-Host "`nAll checks passed." -ForegroundColor Green
