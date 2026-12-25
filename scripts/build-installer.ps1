<#
.SYNOPSIS
  Builds the Windows installer (target\installer\disk-treemap-<version>-setup.exe) from the
  release build with Inno Setup 6. Run `cargo build --release` (or `task build:release`) first,
  put the WSL server at <BinDir>\wsl\x86_64\disk-treemap-server (`task wsl-server`), and write
  <BinDir>\THIRD_PARTY_NOTICES.html (`task notices`).
#>
param([string]$BinDir = 'target\release', [string]$OutDir = 'target\installer')
$ErrorActionPreference = 'Stop'
Set-Location (Split-Path -Parent $PSScriptRoot)

$iscc = @(
    (Get-Command iscc -ErrorAction SilentlyContinue).Source,
    "$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe",
    "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe",
    "$env:ProgramFiles\Inno Setup 6\ISCC.exe"
) | Where-Object { $_ -and (Test-Path $_) } | Select-Object -First 1
if (-not $iscc) { throw 'Inno Setup 6 not found. Install it: winget install JRSoftware.InnoSetup' }

$version = (Select-String -Path Cargo.toml -Pattern '^version\s*=\s*"([^"]+)"' |
    Select-Object -First 1).Matches[0].Groups[1].Value
foreach ($f in 'disk-treemap.exe', 'dtm_preview.dll') {
    if (-not (Test-Path (Join-Path $BinDir $f))) { throw "Missing $BinDir\$f; build the release first." }
}
if (-not (Test-Path (Join-Path $BinDir 'wsl\x86_64\disk-treemap-server'))) {
    throw "Missing $BinDir\wsl\x86_64\disk-treemap-server, the WSL server; build it with: task wsl-server"
}
if (-not (Test-Path (Join-Path $BinDir 'THIRD_PARTY_NOTICES.html'))) {
    throw "Missing $BinDir\THIRD_PARTY_NOTICES.html, the licenses of what is compiled in; write it with: task notices"
}
& $iscc /Q "/DAppVersion=$version" "/DBinDir=$(Resolve-Path $BinDir)" "/DOutDir=$((New-Item -ItemType Directory -Force $OutDir).FullName)" installer\disk-treemap.iss
if ($LASTEXITCODE -ne 0) { throw "ISCC failed (exit $LASTEXITCODE)." }
Write-Host "Built $OutDir\disk-treemap-$version-setup.exe"
