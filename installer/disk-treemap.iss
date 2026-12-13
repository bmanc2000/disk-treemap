; Windows installer for Disk Treemap, built with Inno Setup 6 (https://jrsoftware.org/isinfo.php).
; Build: task installer   (or scripts\build-installer.ps1). Needs the release build first.
; It installs per user (no admin rights) or for all users (Program Files), asked at the start.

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
; Must match CLSID_DTM_PREVIEW in crates/dtm-preview and scripts/install.ps1.
#define PreviewClsid "{{bf230967-50fa-4a34-b3c2-db2f4529315a}"
#define PreviewShellex "{{8895b1c6-b41f-4c1c-a562-0d564250836f}"
#define PrevhostAppId "{{6d2b5079-2f0b-48dd-ab7f-97cec514d30b}"
; The same GUIDs for [Code], where braces aren't doubled.
#define PreviewClsidCode "{bf230967-50fa-4a34-b3c2-db2f4529315a}"
#define PreviewShellexCode "{8895b1c6-b41f-4c1c-a562-0d564250836f}"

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
DefaultDirName={autopf}\DiskTreemap
DefaultGroupName={#AppName}
DisableProgramGroupPage=yes
; Per user by default (no admin rights, no UAC prompt); the first page offers all users.
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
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
; Closes a running Disk Treemap (and Explorer's preview host) before replacing files.
CloseApplications=yes
ChangesAssociations=yes

[Tasks]
Name: "desktopicon"; Description: "Create a &desktop shortcut"; GroupDescription: "Shortcuts:"; Flags: unchecked
Name: "contextmenu"; Description: "Add ""Open in Disk Treemap"" to the right-click menu of folders and drives"; GroupDescription: "Explorer:"
Name: "preview"; Description: "Show a treemap in Explorer's preview pane for folders (experimental)"; GroupDescription: "Explorer:"; Flags: unchecked; Check: IsAdminInstallMode

[Files]
Source: "{#BinDir}\{#AppExe}"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#BinDir}\dtm_preview.dll"; DestDir: "{app}"; Flags: ignoreversion; Tasks: preview
Source: "..\README.md"; DestDir: "{app}"; Flags: ignoreversion isreadme
Source: "..\LICENSE"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\{#AppName}"; Filename: "{app}\{#AppExe}"
Name: "{autodesktop}\{#AppName}"; Filename: "{app}\{#AppExe}"; Tasks: desktopicon

[Registry]
; Right-click menu on folders and drives.
Root: HKA; Subkey: "Software\Classes\Directory\shell\DiskTreemap"; ValueType: string; ValueName: ""; ValueData: "Open in Disk Treemap"; Flags: uninsdeletekey; Tasks: contextmenu
Root: HKA; Subkey: "Software\Classes\Directory\shell\DiskTreemap"; ValueType: string; ValueName: "Icon"; ValueData: """{app}\{#AppExe}"",0"; Tasks: contextmenu
Root: HKA; Subkey: "Software\Classes\Directory\shell\DiskTreemap\command"; ValueType: string; ValueName: ""; ValueData: """{app}\{#AppExe}"" ""%V"""; Tasks: contextmenu
Root: HKA; Subkey: "Software\Classes\Drive\shell\DiskTreemap"; ValueType: string; ValueName: ""; ValueData: "Open in Disk Treemap"; Flags: uninsdeletekey; Tasks: contextmenu
Root: HKA; Subkey: "Software\Classes\Drive\shell\DiskTreemap"; ValueType: string; ValueName: "Icon"; ValueData: """{app}\{#AppExe}"",0"; Tasks: contextmenu
Root: HKA; Subkey: "Software\Classes\Drive\shell\DiskTreemap\command"; ValueType: string; ValueName: ""; ValueData: """{app}\{#AppExe}"" ""%V"""; Tasks: contextmenu
; Explorer preview handler (in-process COM server run by prevhost.exe).
Root: HKA; Subkey: "Software\Classes\CLSID\{#PreviewClsid}"; ValueType: string; ValueName: ""; ValueData: "Disk Treemap Preview Handler"; Flags: uninsdeletekey; Tasks: preview
Root: HKA; Subkey: "Software\Classes\CLSID\{#PreviewClsid}"; ValueType: string; ValueName: "DisplayName"; ValueData: "Disk Treemap Preview"; Tasks: preview
Root: HKA; Subkey: "Software\Classes\CLSID\{#PreviewClsid}"; ValueType: string; ValueName: "AppID"; ValueData: "{#PrevhostAppId}"; Tasks: preview
Root: HKA; Subkey: "Software\Classes\CLSID\{#PreviewClsid}\InprocServer32"; ValueType: string; ValueName: ""; ValueData: "{app}\dtm_preview.dll"; Tasks: preview
Root: HKA; Subkey: "Software\Classes\CLSID\{#PreviewClsid}\InprocServer32"; ValueType: string; ValueName: "ThreadingModel"; ValueData: "Apartment"; Tasks: preview
; The folder and drive preview slots are shared: only take one that's free (or already ours),
; and on uninstall remove only our value, so another app's preview handler is never lost.
Root: HKA; Subkey: "Software\Classes\Directory\shellex\{#PreviewShellex}"; ValueType: string; ValueName: ""; ValueData: "{#PreviewClsid}"; Flags: uninsdeletevalue; Tasks: preview; Check: PreviewSlotFree('Directory')
Root: HKA; Subkey: "Software\Classes\Drive\shellex\{#PreviewShellex}"; ValueType: string; ValueName: ""; ValueData: "{#PreviewClsid}"; Flags: uninsdeletevalue; Tasks: preview; Check: PreviewSlotFree('Drive')
Root: HKA; Subkey: "Software\Microsoft\Windows\CurrentVersion\PreviewHandlers"; ValueType: string; ValueName: "{#PreviewClsid}"; ValueData: "Disk Treemap Preview"; Flags: uninsdeletevalue; Tasks: preview

[Code]
// True if no other preview handler is registered for this type (Directory or Drive).
function PreviewSlotFree(TypeName: String): Boolean;
var
  Current: String;
begin
  Result := True;
  if RegQueryStringValue(HKA, 'Software\Classes\' + TypeName + '\shellex\{#PreviewShellexCode}', '', Current) then
    Result := (Current = '') or (CompareText(Current, '{#PreviewClsidCode}') = 0);
end;

[Run]
Filename: "{app}\{#AppExe}"; Description: "Launch {#AppName}"; Flags: nowait postinstall skipifsilent
