; Icyteru Blood installer. Its AppId, folder and name are its own, so it installs
; beside the Tauri and Slint Icyteru apps and never replaces either one.
#ifndef AppVersion
  #define AppVersion "0.0.1"
#endif

[Setup]
AppId={{8C4F2A19-5E7B-4D31-9B6A-2E8F0C4D7A13}
AppName=Icyteru Blood
AppVersion={#AppVersion}
AppPublisher=Megumiiiiii
DefaultDirName={localappdata}\Programs\Icyteru Blood
DefaultGroupName=Icyteru Blood
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
OutputDir=..\dist
OutputBaseFilename=icyteru-blood-setup-{#AppVersion}
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
SetupIconFile=..\assets\icon.ico
UninstallDisplayName=Icyteru Blood
UninstallDisplayIcon={app}\icon.ico
CloseApplications=force

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; Flags: unchecked

[Files]
Source: "..\dist\bin\icyteru-blood.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\assets\icon.ico"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\assets\icon.png"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{group}\Icyteru Blood"; Filename: "{app}\icyteru-blood.exe"; AppUserModelID: "dev.megumii.icyteru.blood"
Name: "{userdesktop}\Icyteru Blood"; Filename: "{app}\icyteru-blood.exe"; AppUserModelID: "dev.megumii.icyteru.blood"; Tasks: desktopicon

; The app writes these itself; the uninstaller takes them away.
[Registry]
Root: HKCU; Subkey: "Software\Classes\icyteru-blood"; Flags: dontcreatekey uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\AppUserModelId\dev.megumii.icyteru.blood"; ValueType: string; ValueName: "DisplayName"; ValueData: "Icyteru Blood"; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\AppUserModelId\dev.megumii.icyteru.blood"; ValueType: string; ValueName: "IconUri"; ValueData: "{app}\icon.png"; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\*\shell\IcyteruBlood"; Flags: dontcreatekey uninsdeletekey
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: none; ValueName: "Icyteru Blood"; Flags: dontcreatekey uninsdeletevalue

[Run]
Filename: "{app}\icyteru-blood.exe"; Description: "Launch Icyteru Blood"; Flags: nowait postinstall skipifsilent
; An update that the app started brings the app back.
Filename: "{app}\icyteru-blood.exe"; Flags: nowait; Check: Relaunch

[Code]
function Relaunch: Boolean;
begin
  Result := ExpandConstant('{param:relaunch|0}') = '1';
end;
