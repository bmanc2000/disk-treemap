<#
.SYNOPSIS
  Writes <OutDir>\THIRD_PARTY_NOTICES.html, the licenses of everything compiled into a release, with
  cargo-about (about.toml, about.hbs). The installer and the portable zip carry it.
  Needs: cargo install --locked --features cli cargo-about@0.9.3
#>
param([string]$OutDir = 'target/release')
$ErrorActionPreference = 'Stop'
Set-Location (Split-Path -Parent $PSScriptRoot)

if (-not (Get-Command cargo-about -ErrorAction SilentlyContinue)) {
    throw 'cargo-about not found. Install it: cargo install --locked --features cli cargo-about@0.9.3'
}
New-Item -ItemType Directory -Force $OutDir | Out-Null
$out = Join-Path $OutDir 'THIRD_PARTY_NOTICES.html'
# Offline, so that the result depends only on Cargo.lock and the crates themselves.
cargo fetch --locked
if ($LASTEXITCODE -ne 0) { throw "cargo fetch failed (exit $LASTEXITCODE)." }
$log = cargo about generate --workspace --frozen about.hbs -o $out 2>&1 | Out-String
if ($log) { Write-Host $log }
if ($LASTEXITCODE -ne 0) { throw "cargo about failed (exit $LASTEXITCODE). Is a new license missing in about.toml?" }

# cargo-about only warns when a file named in about.toml has changed, and then leaves its text out.
if ($log -match 'failed to validate') {
    Remove-Item $out
    throw 'A license file named in about.toml has changed; see above. Look at the new file, then update its checksum.'
}
# The fonts are easy to lose: they come with a crate, under licenses of their own.
$text = Get-Content $out -Raw -Encoding utf8
foreach ($needed in 'Source Foundry Authors', 'Bitstream Vera', 'John Slegers', 'SIL Open Font License', 'UBUNTU FONT LICENCE') {
    if (-not $text.Contains($needed)) { throw "$out lacks '$needed', a license of egui's fonts. Check about.toml." }
}
Write-Host "Wrote $out"
