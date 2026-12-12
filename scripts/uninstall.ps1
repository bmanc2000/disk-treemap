<#
.SYNOPSIS
  Removes the Disk Treemap registration and installed files for the current user.
#>
$ErrorActionPreference = 'Continue'
$Clsid      = '{bf230967-50fa-4a34-b3c2-db2f4529315a}'
$PreviewKey = '{8895b1c6-b41f-4c1c-a562-0d564250836f}'

foreach ($type in 'Directory', 'Drive') {
    $k = "HKCU:\Software\Classes\$type\shellex\$PreviewKey"
    if ((Test-Path $k) -and ((Get-ItemProperty $k).'(default)' -eq $Clsid)) { Remove-Item $k -Recurse -Force }
    $v = "HKCU:\Software\Classes\$type\shell\DiskTreemap"
    if (Test-Path $v) { Remove-Item $v -Recurse -Force }
}
$cls = "HKCU:\Software\Classes\CLSID\$Clsid"
if (Test-Path $cls) { Remove-Item $cls -Recurse -Force }
Remove-ItemProperty 'HKCU:\Software\Microsoft\Windows\CurrentVersion\PreviewHandlers' -Name $Clsid -ErrorAction SilentlyContinue

Get-Process prevhost -ErrorAction SilentlyContinue | Stop-Process -Force
Start-Sleep -Milliseconds 300
foreach ($bin in (Join-Path $env:ProgramFiles 'DiskTreemap'), (Join-Path $env:LOCALAPPDATA 'DiskTreemap\bin')) {
    if (Test-Path $bin) { Remove-Item $bin -Recurse -Force }
}
Write-Host 'Disk Treemap unregistered and removed. Settings in %APPDATA%\DiskTreemap were kept.'
