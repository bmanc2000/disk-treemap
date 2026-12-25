<#
.SYNOPSIS
  Installs Disk Treemap for the current user, without admin rights. (The installer,
  disk-treemap-<version>-setup.exe, is the easier way; this script is for the portable zip and
  for development.)

.DESCRIPTION
  Copies disk-treemap.exe and dtm_preview.dll from target\<Profile> to -InstallDir
  (default %LOCALAPPDATA%\DiskTreemap\bin, no admin rights needed), then registers:
    * the Explorer preview handler for folders (Directory) and drives (Drive)
    * an "Open in Disk Treemap" context-menu entry on folders and drives
  Restarts prevhost.exe so Explorer picks up the new DLL.

.PARAMETER Profile
  Cargo profile folder to install from: release (default) or debug.
#>
param(
    [ValidateSet('release', 'debug')]
    [string]$Profile = 'release',
    # Where the binaries go. Explorer's preview host only activates handlers whose DLL is in a
    # folder ordinary users can't write to: for the (experimental) preview, pass
    # -InstallDir "$env:ProgramFiles\DiskTreemap" from an elevated shell.
    [string]$InstallDir = (Join-Path $env:LOCALAPPDATA 'DiskTreemap\bin')
)
$ErrorActionPreference = 'Stop'

$Clsid        = '{bf230967-50fa-4a34-b3c2-db2f4529315a}'   # must match CLSID_DTM_PREVIEW in dtm-preview
$PreviewKey   = '{8895b1c6-b41f-4c1c-a562-0d564250836f}'   # shell's preview-handler shellex key
$PrevhostApp  = '{6d2b5079-2f0b-48dd-ab7f-97cec514d30b}'   # 64-bit prevhost.exe surrogate

$root   = Split-Path -Parent $PSScriptRoot
$src    = Join-Path $root "target\$Profile"
$bin    = $InstallDir
$dllSrc = Join-Path $src 'dtm_preview.dll'
$exeSrc = Join-Path $src 'disk-treemap.exe'

if (-not (Test-Path $dllSrc)) { throw "Missing $dllSrc. Build first: cargo build --$Profile" }

# Explorer's preview host keeps the DLL loaded; stop it so the file can be replaced.
Get-Process prevhost -ErrorAction SilentlyContinue | Stop-Process -Force
Start-Sleep -Milliseconds 300

New-Item -ItemType Directory -Force $bin | Out-Null
Copy-Item $dllSrc $bin -Force
$dll = Join-Path $bin 'dtm_preview.dll'
$exe = $null
if (Test-Path $exeSrc) {
    Copy-Item $exeSrc $bin -Force
    $exe = Join-Path $bin 'disk-treemap.exe'
}
# The WSL server, which the app installs into a distro to scan it.
$wslSrc = Join-Path $src 'wsl'
if (Test-Path $wslSrc) { Copy-Item $wslSrc $bin -Recurse -Force }

# The licenses: beside the scripts' folder in the portable zip, in target\<Profile> in a checkout.
foreach ($f in (Join-Path $root 'LICENSE'), (Join-Path $root 'THIRD_PARTY_NOTICES.html'), (Join-Path $src 'THIRD_PARTY_NOTICES.html')) {
    if (Test-Path $f) { Copy-Item $f $bin -Force }
}

function Set-Default([string]$Path, [string]$Value) {
    New-Item -Path $Path -Force | Out-Null
    Set-ItemProperty -Path $Path -Name '(default)' -Value $Value
}

$cls = "HKCU:\Software\Classes\CLSID\$Clsid"
Set-Default $cls 'Disk Treemap Preview Handler'
Set-ItemProperty $cls -Name 'DisplayName' -Value 'Disk Treemap Preview'
Set-ItemProperty $cls -Name 'AppID' -Value $PrevhostApp
# No DisableLowILProcessIsolation: a per-user (HKCU) opt-out is not honoured, the handler
# runs sandboxed in prevhost.exe like PowerToys' handlers. Let sandboxed processes read the DLL.
Remove-ItemProperty $cls -Name 'DisableLowILProcessIsolation' -ErrorAction SilentlyContinue
icacls $bin /grant '*S-1-15-2-1:(OI)(CI)RX' /T | Out-Null
Set-Default "$cls\InprocServer32" $dll
Set-ItemProperty "$cls\InprocServer32" -Name 'ThreadingModel' -Value 'Apartment'

foreach ($type in 'Directory', 'Drive') {
    Set-Default "HKCU:\Software\Classes\$type\shellex\$PreviewKey" $Clsid
}

$handlers = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\PreviewHandlers'
New-Item -Path $handlers -Force | Out-Null
Set-ItemProperty $handlers -Name $Clsid -Value 'Disk Treemap Preview'

if ($exe) {
    foreach ($type in 'Directory', 'Drive') {
        $verb = "HKCU:\Software\Classes\$type\shell\DiskTreemap"
        Set-Default $verb 'Open in Disk Treemap'
        Set-ItemProperty $verb -Name 'Icon' -Value "`"$exe`",0"
        Set-Default "$verb\command" "`"$exe`" `"%V`""
    }
}

Write-Host "Installed to $bin"
Write-Host "Preview handler registered for folders and drives ($Clsid)."
if ($exe) { Write-Host "Context menu: right-click a folder > Open in Disk Treemap (Windows 11: Show more options)." }
else { Write-Host "disk-treemap.exe not built yet; context menu not registered." }
Write-Host "In Explorer, press Alt+P to show the preview pane, then select a folder."
