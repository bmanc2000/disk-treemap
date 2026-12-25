; Windows installer for Disk Treemap, built with Inno Setup 6 (https://jrsoftware.org/isinfo.php).
; Build: task installer   (or scripts\build-installer.ps1). Needs the release build first.
; It installs for the current user in %LOCALAPPDATA%\Programs\DiskTreemap: no admin rights, no UAC
; prompt. (Explorer's preview pane handler, which needs Program Files, isn't part of it.)

#ifndef AppVersion
  #define AppVersion "0.0.0"
#endif
#ifndef BinDir
  #define BinDir "..\target\release"
#endif
#ifndef OutDir
  #define OutDir "..\target\installer"
#endif

#define AppName "Disk Treemap"
#define AppExe "disk-treemap.exe"
[Setup]
AppId={{6F1C2B7A-6E2D-4C8E-9C1B-3D7A2E5F8B41}
AppName={#AppName}
AppVersion={#AppVersion}
AppVerName={#AppName} {#AppVersion}
AppPublisher=Disk Treemap
AppPublisherURL=https://github.com/bmanc2000/disk-treemap
AppSupportURL=https://github.com/bmanc2000/disk-treemap/issues
AppUpdatesURL=https://github.com/bmanc2000/disk-treemap/releases
VersionInfoVersion={#AppVersion}
DefaultDirName={localappdata}\Programs\DiskTreemap
DefaultGroupName={#AppName}
DisableProgramGroupPage=yes
; Per user only: no admin rights, no UAC prompt.
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0
LicenseFile=..\LICENSE
SetupIconFile=..\assets\icon.ico
UninstallDisplayIcon={app}\{#AppExe}
UninstallDisplayName={#AppName}
WizardStyle=modern
Compression=lzma2/max
SolidCompression=yes
OutputDir={#OutDir}
OutputBaseFilename=disk-treemap-{#AppVersion}-setup
; Closes a running Disk Treemap before replacing files.
CloseApplications=yes
ChangesAssociations=yes

[Tasks]
Name: "desktopicon"; Description: "Create a &desktop shortcut"; GroupDescription: "Shortcuts:"; Flags: unchecked
Name: "contextmenu"; Description: "Add ""Open in Disk Treemap"" to the right-click menu of folders and drives"; GroupDescription: "Explorer:"

[Files]
Source: "{#BinDir}\{#AppExe}"; DestDir: "{app}"; Flags: ignoreversion
; The WSL server, which the app installs into a distro to scan it (docs/design/wsl-server.md).
Source: "{#BinDir}\wsl\x86_64\disk-treemap-server"; DestDir: "{app}\wsl\x86_64"; Flags: ignoreversion
Source: "..\README.md"; DestDir: "{app}"; Flags: ignoreversion isreadme
Source: "..\LICENSE"; DestDir: "{app}"; Flags: ignoreversion
; The licenses of what is compiled in, from scripts\build-notices.ps1.
Source: "{#BinDir}\THIRD_PARTY_NOTICES.html"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{userprograms}\{#AppName}"; Filename: "{app}\{#AppExe}"
Name: "{userdesktop}\{#AppName}"; Filename: "{app}\{#AppExe}"; Tasks: desktopicon

[Registry]
; Right-click menu on folders and drives.
Root: HKCU; Subkey: "Software\Classes\Directory\shell\DiskTreemap"; ValueType: string; ValueName: ""; ValueData: "Open in Disk Treemap"; Flags: uninsdeletekey; Tasks: contextmenu
Root: HKCU; Subkey: "Software\Classes\Directory\shell\DiskTreemap"; ValueType: string; ValueName: "Icon"; ValueData: """{app}\{#AppExe}"",0"; Tasks: contextmenu
Root: HKCU; Subkey: "Software\Classes\Directory\shell\DiskTreemap\command"; ValueType: string; ValueName: ""; ValueData: """{app}\{#AppExe}"" ""%V"""; Tasks: contextmenu
Root: HKCU; Subkey: "Software\Classes\Drive\shell\DiskTreemap"; ValueType: string; ValueName: ""; ValueData: "Open in Disk Treemap"; Flags: uninsdeletekey; Tasks: contextmenu
Root: HKCU; Subkey: "Software\Classes\Drive\shell\DiskTreemap"; ValueType: string; ValueName: "Icon"; ValueData: """{app}\{#AppExe}"",0"; Tasks: contextmenu
Root: HKCU; Subkey: "Software\Classes\Drive\shell\DiskTreemap\command"; ValueType: string; ValueName: ""; ValueData: """{app}\{#AppExe}"" ""%V"""; Tasks: contextmenu

[Run]
Filename: "{app}\{#AppExe}"; Description: "Launch {#AppName}"; Flags: nowait postinstall skipifsilent
