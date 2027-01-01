; FLighter per-user installer (Inno Setup 6+).
; Build the staged binaries first with scripts\package.ps1, then compile this file.
; Installing never enables autostart: that stays an explicit in-app toggle that
; writes the per-user HKCU Run value "FLighter".

#ifndef AppVersion
  #define AppVersion "1.0.1"
#endif
#ifndef StageDir
  #define StageDir "..\dist\stage"
#endif

[Setup]
AppId={{B4E4D0C2-5B1A-4E0D-9F3A-6C1E2A7D51F0}
AppName=FLighter
AppVersion={#AppVersion}
AppVerName=FLighter {#AppVersion}
AppPublisher=FLighter contributors
AppPublisherURL=https://github.com/Awenforever/FLighter
AppSupportURL=https://github.com/Awenforever/FLighter/issues
AppUpdatesURL=https://github.com/Awenforever/FLighter/releases
DefaultDirName={localappdata}\Programs\FLighter
DefaultGroupName=FLighter
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
OutputDir=..\dist
OutputBaseFilename=FLighter-{#AppVersion}-win64-setup
SetupIconFile=..\assets\flighter.ico
UninstallDisplayIcon={app}\flighter-ui.exe
Compression=lzma2
SolidCompression=yes
WizardStyle=modern
CloseApplications=yes
RestartApplications=no
LicenseFile={#StageDir}\LICENSE

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "Create a desktop shortcut"; GroupDescription: "Additional shortcuts:"; Flags: unchecked

[Registry]
; Remove FLighter's own HKCU Run value on uninstall; never creates it on install
; (autostart is an explicit in-app toggle). The vendor Run value is untouched.
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: none; ValueName: "FLighter"; Flags: uninsdeletevalue

[Files]
Source: "{#StageDir}\flighter-daemon.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#StageDir}\flighter-ui.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#StageDir}\flighterctl.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#StageDir}\README.md"; DestDir: "{app}"; Flags: ignoreversion isreadme
Source: "{#StageDir}\LICENSE"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#StageDir}\NOTICE.md"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{group}\FLighter"; Filename: "{app}\flighter-ui.exe"; Comment: "Open FLighter"
Name: "{group}\FLighter 诊断 (doctor)"; Filename: "{app}\flighterctl.exe"; Parameters: "doctor"; WorkingDir: "{app}"; Comment: "Check for competing lighting applications"
Name: "{autodesktop}\FLighter"; Filename: "{app}\flighter-ui.exe"; Tasks: desktopicon

[Run]
Filename: "{app}\flighter-ui.exe"; Description: "Launch FLighter"; Flags: nowait postinstall skipifsilent

; Settings under %LOCALAPPDATA%\FLighter are intentionally kept on uninstall.
