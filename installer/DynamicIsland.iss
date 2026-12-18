#ifndef AppVersion
  #error Pass the package version with /DAppVersion=X.Y.Z
#endif
#ifndef AppBinary
  #define AppBinary "..\target\release\DynamicIsland.exe"
#endif
#ifndef Repository
  #define Repository "fiksofficial/DynamicIsland"
#endif

[Setup]
AppId={{B6671718-78D8-4A61-A48B-150E188D8EF3}
AppName=Dynamic Island
AppVersion={#AppVersion}
AppVerName=Dynamic Island {#AppVersion}
AppPublisher=Dynamic Island contributors
AppPublisherURL=https://github.com/{#Repository}
AppSupportURL=https://github.com/{#Repository}/issues
AppUpdatesURL=https://github.com/{#Repository}/releases
VersionInfoVersion={#AppVersion}.0
VersionInfoDescription=Dynamic Island Setup
DefaultDirName={localappdata}\Programs\Dynamic Island
DisableProgramGroupPage=yes
DefaultGroupName=Dynamic Island
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0.19041
UninstallDisplayIcon={app}\DynamicIsland.exe
SetupIconFile=Island.ico
OutputDir=..\target\installer
OutputBaseFilename=DynamicIsland-Setup
WizardStyle=modern
Compression=lzma2
SolidCompression=yes
CloseApplications=no
RestartApplications=no
ChangesAssociations=no

[Languages]
Name: "ru"; MessagesFile: "compiler:Languages\Russian.isl"
Name: "en"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked

[Files]
Source: "{#AppBinary}"; DestDir: "{app}"; DestName: "DynamicIsland.exe"; Flags: ignoreversion
Source: "..\docs\privacy.md"; DestDir: "{app}\docs"; Flags: ignoreversion
Source: "..\docs\development.md"; DestDir: "{app}\docs"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\Dynamic Island"; Filename: "{app}\DynamicIsland.exe"
Name: "{autodesktop}\Dynamic Island"; Filename: "{app}\DynamicIsland.exe"; Tasks: desktopicon

[Run]
Filename: "{app}\DynamicIsland.exe"; Description: "{cm:LaunchProgram,Dynamic Island}"; Flags: nowait postinstall skipifsilent unchecked

[Code]
function PrepareToInstall(var NeedsRestart: Boolean): String;
begin
  Result := '';
  if FileExists(ExpandConstant('{app}\DynamicIsland.exe')) and
     CheckForMutexes('DynamicIsland.SingleInstance') then
    Result := FmtMessage(SetupMessage(msgSetupAppRunningError), ['Dynamic Island']);
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
var
  RunKey, Value, Installed: String;
begin
  if CurUninstallStep <> usPostUninstall then exit;
  RunKey := 'Software\Microsoft\Windows\CurrentVersion\Run';
  Installed := ExpandConstant('{app}\DynamicIsland.exe');
  if RegQueryStringValue(HKCU, RunKey, 'DynamicIsland', Value) then
    if (CompareText(Value, '"' + Installed + '"') = 0) or
       (CompareText(Value, Installed) = 0) then
      RegDeleteValue(HKCU, RunKey, 'DynamicIsland');
end;
