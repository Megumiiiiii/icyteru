; The Icyteru installer. AppId stays the one of the first Rust builds, so an
; update installs over them in place; fresh installs go to a folder named Icyteru.
#ifndef AppVersion
  #define AppVersion "0.0.122"
#endif

[Setup]
AppId={{3B0D6E5A-91C4-4E7F-A2D8-6F1C7B9E4A52}
AppName=Icyteru
AppVersion={#AppVersion}
AppPublisher=Megumiiiiii
DefaultDirName={localappdata}\Programs\Icyteru
DefaultGroupName=Icyteru
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
; Upgrades go to the Icyteru folder, not the old Icyteru Native one.
UsePreviousAppDir=no
OutputDir=..\dist
OutputBaseFilename=icyteru-setup-{#AppVersion}
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
SetupIconFile=..\assets\icon.ico
UninstallDisplayName=Icyteru
UninstallDisplayIcon={app}\icyteru.exe
; With the tray option the app only hides when it is asked to close.
CloseApplications=force

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; Flags: unchecked

[Files]
Source: "..\target\release\icyteru.exe"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{group}\Icyteru"; Filename: "{app}\icyteru.exe"; AppUserModelID: "dev.megumii.icyteru"
Name: "{userdesktop}\Icyteru"; Filename: "{app}\icyteru.exe"; AppUserModelID: "dev.megumii.icyteru"; Tasks: desktopicon

; The app writes these itself; the uninstaller takes them away (the old ones
; from Icyteru Native too).
[Registry]
; The old names go now, not just on uninstall, so only one app remains.
Root: HKCU; Subkey: "Software\Classes\icyteru-native"; Flags: deletekey
Root: HKCU; Subkey: "Software\Classes\AppUserModelId\dev.megumii.icyteru.native"; Flags: deletekey
Root: HKCU; Subkey: "Software\Classes\*\shell\IcyteruNative"; Flags: deletekey
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: none; ValueName: "Icyteru Native"; Flags: deletevalue
Root: HKCU; Subkey: "Software\Classes\icyteru"; Flags: dontcreatekey uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\AppUserModelId\dev.megumii.icyteru"; Flags: dontcreatekey uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\*\shell\Icyteru"; Flags: dontcreatekey uninsdeletekey
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: none; ValueName: "Icyteru"; Flags: dontcreatekey uninsdeletevalue
Root: HKCU; Subkey: "Software\Classes\icyteru-native"; Flags: dontcreatekey uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\AppUserModelId\dev.megumii.icyteru.native"; Flags: dontcreatekey uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\*\shell\IcyteruNative"; Flags: dontcreatekey uninsdeletekey
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: none; ValueName: "Icyteru Native"; Flags: dontcreatekey uninsdeletevalue

; What Icyteru Native (up to 0.0.1.72) left behind: its shortcuts and binary.
[InstallDelete]
Type: files; Name: "{userdesktop}\Icyteru Native.lnk"
Type: files; Name: "{userprograms}\Icyteru Native\Icyteru Native.lnk"
Type: files; Name: "{app}\icyteru-native.exe"

[Run]
Filename: "{app}\icyteru.exe"; Description: "Launch Icyteru"; Flags: nowait postinstall skipifsilent
; An update that the app started brings the app back.
Filename: "{app}\icyteru.exe"; Flags: nowait; Check: Relaunch

[Code]
function InitializeSetup(): Boolean;
var Code: Integer;
begin
  Exec(ExpandConstant('{cmd}'), '/C taskkill /F /IM icyteru-native.exe /IM icyteru.exe >NUL 2>&1', '', SW_HIDE, ewWaitUntilTerminated, Code);
  Result := True;
end;

procedure CurStepChanged(CurStep: TSetupStep);
var Old: String;
begin
  if CurStep = ssInstall then begin
    Old := ExpandConstant('{localappdata}\Programs\Icyteru Native');
    if CompareText(Old, ExpandConstant('{app}')) <> 0 then begin
      DelTree(Old, True, True, True);
      RemoveDir(ExpandConstant('{userprograms}\Icyteru Native'));
    end;
  end;
end;

function Relaunch: Boolean;
begin
  Result := ExpandConstant('{param:relaunch|0}') = '1';
end;
