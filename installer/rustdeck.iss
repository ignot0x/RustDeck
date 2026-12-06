; RustDeck installer (Inno Setup 6). Build with installer\build.ps1.
; Per-user install like ConsoleDeck: no admin rights needed.
; Settings and profiles live in %APPDATA%\RustDeck and survive updates and uninstall.

#ifndef AppVersion
  #define AppVersion "0.1.0"
#endif

[Setup]
AppId={{6C1B7E52-4D0A-4B8E-9C61-3F2A9D7E5B10}
AppName=RustDeck
AppVersion={#AppVersion}
AppPublisher=ignot0x
AppPublisherURL=https://github.com/ignot0x/RustDeck
DefaultDirName={localappdata}\Programs\RustDeck
DefaultGroupName=RustDeck
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
OutputDir=..\target\installer
OutputBaseFilename=RustDeck-Setup-{#AppVersion}
SetupIconFile=rustdeck.ico
UninstallDisplayIcon={app}\RustDeck.exe
UninstallDisplayName=RustDeck
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern
CloseApplications=no

[Languages]
Name: "de"; MessagesFile: "compiler:Languages\German.isl"
Name: "en"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "autostart"; Description: "Mit Windows starten (im Tray)"
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked

[Files]
Source: "..\target\release\rustdeck.exe"; DestDir: "{app}"; DestName: "RustDeck.exe"; Flags: ignoreversion

[Icons]
Name: "{group}\RustDeck"; Filename: "{app}\RustDeck.exe"
Name: "{autodesktop}\RustDeck"; Filename: "{app}\RustDeck.exe"; Tasks: desktopicon

[Registry]
; Same value the app's own autostart switch writes, so both stay in sync.
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: string; ValueName: "RustDeck"; ValueData: """{app}\RustDeck.exe"" --silent"; Tasks: autostart; Flags: uninsdeletevalue

[Run]
Filename: "{app}\RustDeck.exe"; Description: "{cm:LaunchProgram,RustDeck}"; Flags: nowait postinstall skipifsilent

[Code]
// RustDeck keeps running in the tray, so stop it before files are replaced or removed.
procedure StopRustDeck();
var
  ResultCode: Integer;
begin
  Exec(ExpandConstant('{sys}\taskkill.exe'), '/F /IM RustDeck.exe', '', SW_HIDE, ewWaitUntilTerminated, ResultCode);
  Sleep(300);
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
begin
  StopRustDeck();
  Result := '';
end;

function InitializeUninstall(): Boolean;
begin
  StopRustDeck();
  Result := True;
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
begin
  // The app's own autostart switch may have written the value without the task.
  if CurUninstallStep = usPostUninstall then
    RegDeleteValue(HKCU, 'Software\Microsoft\Windows\CurrentVersion\Run', 'RustDeck');
end;
