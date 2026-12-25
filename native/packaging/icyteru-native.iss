; Icyteru Native installer. Its AppId, folder and name are its own, so it installs
; beside the main Icyteru app and never replaces it.
#ifndef AppVersion
  #define AppVersion "0.0.1"
#endif

[Setup]
AppId={{3B0D6E5A-91C4-4E7F-A2D8-6F1C7B9E4A52}
AppName=Icyteru Native
AppVersion={#AppVersion}
AppPublisher=Megumiiiiii
DefaultDirName={localappdata}\Programs\Icyteru Native
DefaultGroupName=Icyteru Native
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
OutputDir=..\dist
OutputBaseFilename=icyteru-native-setup-{#AppVersion}
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
SetupIconFile=..\assets\icon.ico
UninstallDisplayName=Icyteru Native
UninstallDisplayIcon={app}\icyteru-native.exe
CloseApplications=yes

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; Flags: unchecked

[Files]
Source: "..\target\release\icyteru-native.exe"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{group}\Icyteru Native"; Filename: "{app}\icyteru-native.exe"
Name: "{userdesktop}\Icyteru Native"; Filename: "{app}\icyteru-native.exe"; Tasks: desktopicon

[Run]
Filename: "{app}\icyteru-native.exe"; Description: "Launch Icyteru Native"; Flags: nowait postinstall skipifsilent
