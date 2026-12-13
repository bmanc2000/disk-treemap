<#
.SYNOPSIS
  Cuts a release of Disk Treemap in two steps. See docs\RELEASING.md.

.DESCRIPTION
  Step 1, prepare (default): from an up-to-date, clean main, creates branch release/v<Version>,
  sets the workspace version in Cargo.toml (and Cargo.lock), turns CHANGELOG.md's Unreleased
  section into "[<Version>] - <today>", runs the checks CI runs, commits, pushes and opens a
  pull request.

  Step 2, -Tag: once that pull request is merged, from an up-to-date, clean main, checks that
  Cargo.toml and CHANGELOG.md are at <Version>, then creates and pushes the annotated tag
  v<Version>. The Release workflow builds, tests and publishes the release from the tag.

.EXAMPLE
  .\scripts\release.ps1 0.2.0          # open the release pull request
  .\scripts\release.ps1 0.2.0 -Tag     # after merging it: tag and publish
#>
param(
    [Parameter(Mandatory, Position = 0)]
    [ValidatePattern('^\d+\.\d+\.\d+$')]
    [string]$Version,
    [switch]$Tag
)
$ErrorActionPreference = 'Stop'
Set-Location (Split-Path -Parent $PSScriptRoot)

function Invoke-Checked([string]$what, [scriptblock]$cmd) {
    & $cmd
    if ($LASTEXITCODE -ne 0) { throw "$what failed (exit $LASTEXITCODE)." }
}

function Get-WorkspaceVersion {
    $m = Select-String -Path Cargo.toml -Pattern '^version\s*=\s*"([^"]+)"' | Select-Object -First 1
    if (-not $m) { throw 'No version in Cargo.toml.' }
    $m.Matches[0].Groups[1].Value
}

function Assert-CleanMain {
    if ((git rev-parse --abbrev-ref HEAD) -ne 'main') { throw 'Switch to main first.' }
    if (git status --porcelain) { throw 'The working tree has changes; commit or stash them first.' }
    Invoke-Checked 'git fetch' { git fetch --quiet origin main --tags }
    if ((git rev-parse HEAD) -ne (git rev-parse origin/main)) {
        throw 'main is not the same as origin/main; pull (or push) first.'
    }
}

$tagName = "v$Version"
Assert-CleanMain
if (git tag --list $tagName) { throw "Tag $tagName already exists." }
$current = Get-WorkspaceVersion
$changelog = Get-Content CHANGELOG.md -Raw

if ($Tag) {
    if ($current -ne $Version) {
        throw "Cargo.toml is at $current, not $Version. Merge the release pull request first."
    }
    if ($changelog -notmatch "(?m)^## \[$([regex]::Escape($Version))\]") {
        throw "CHANGELOG.md has no section for $Version."
    }
    Invoke-Checked 'git tag' { git tag -a $tagName -m "Disk Treemap $tagName" }
    Invoke-Checked 'git push' { git push origin $tagName }
    Write-Host "Pushed $tagName. The Release workflow publishes it: gh run watch, or see the Actions tab."
    return
}

if ([version]$Version -le [version]$current) {
    throw "$Version is not newer than the current version, $current."
}
$unreleased = [regex]::Match($changelog, '(?ms)^## \[Unreleased\]\s*(.*?)(?=^## \[)')
if (-not $unreleased.Success -or -not $unreleased.Groups[1].Value.Trim()) {
    throw 'CHANGELOG.md has nothing under Unreleased. Describe the changes there first.'
}

$branch = "release/$tagName"
Invoke-Checked 'git switch' { git switch --quiet -c $branch }

# Version: the workspace's, which every crate inherits.
$toml = Get-Content Cargo.toml -Raw
$toml = [regex]::new('(?m)^version\s*=\s*"[^"]+"').Replace($toml, "version = `"$Version`"", 1)
Set-Content Cargo.toml $toml -NoNewline

# Changelog: Unreleased becomes this version, with a fresh, empty Unreleased above it.
$today = Get-Date -Format 'yyyy-MM-dd'
$repo = 'https://github.com/bmanc2000/disk-treemap'
$changelog = $changelog -replace '(?m)^## \[Unreleased\]', "## [Unreleased]`n`n## [$Version] - $today"
$changelog = $changelog -replace '(?m)^\[Unreleased\]: .*$',
    "[Unreleased]: $repo/compare/$tagName...HEAD`n[$Version]: $repo/compare/v$current...$tagName"
Set-Content CHANGELOG.md $changelog -NoNewline

# The checks CI runs; this also brings Cargo.lock up to the new version.
Invoke-Checked 'cargo fmt' { cargo fmt --all -- --check }
Invoke-Checked 'cargo clippy' { cargo clippy --workspace --all-targets }
Invoke-Checked 'cargo test' { cargo test --workspace }

Invoke-Checked 'git commit' { git commit --quiet -am "Release $tagName" }
Invoke-Checked 'git push' { git push --quiet -u origin $branch }
$notes = $unreleased.Groups[1].Value.Trim()
Invoke-Checked 'gh pr create' {
    gh pr create --base main --head $branch --title "Release $tagName" `
        --body "Sets the version to $Version and dates the changelog.`n`n$notes`n`nAfter merging: ``.\scripts\release.ps1 $Version -Tag``"
}
