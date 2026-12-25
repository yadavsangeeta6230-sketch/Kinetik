#define AppName "Kinetik Wall"
#define AppVersion "1.1.0"
#define AppPublisher "Kinetik Labs"

[Setup]
AppId={{9F4C2A71-6D8E-4B13-A52C-3E7D8B1904F2}
AppName={#AppName}
AppVersion={#AppVersion}
AppPublisher={#AppPublisher}
DefaultDirName={localappdata}\Programs\KinetikWall
DefaultGroupName=Kinetik Wall
DisableProgramGroupPage=yes
DisableWelcomePage=yes
DisableReadyMemo=yes
DisableDirPage=yes
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
OutputDir=..\dist
OutputBaseFilename=KinetikWall-Setup
SetupIconFile=..\assets\brand\m7wall_app.ico
UninstallDisplayIcon={app}\m7wall-studio.exe
WizardStyle=modern
MinVersion=10.0.17763
Compression=lzma2
SolidCompression=yes
CloseApplications=yes
CloseApplicationsFilter=*.exe
RestartApplications=no
SetupLogging=yes
Uninstallable=yes
VersionInfoDescription=Kinetik Wall Setup
VersionInfoProductName=Kinetik Wall
VersionInfoProductVersion={#AppVersion}

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked
Name: "startup"; Description: "Start Kinetik Wall automatically with Windows"; Flags: checkedonce

[Files]
Source: "..\dist\M7Wallpaper-Release\m7wall-daemon.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\dist\M7Wallpaper-Release\m7wall-studio.exe"; DestDir: "{app}"; Flags: ignoreversion
#ifdef IncludeDxc
Source: "..\dist\M7Wallpaper-Release\tools\dxc\dxc.exe"; DestDir: "{app}\tools\dxc"; Flags: ignoreversion
Source: "..\dist\M7Wallpaper-Release\tools\dxc\dxcompiler.dll"; DestDir: "{app}\tools\dxc"; Flags: ignoreversion
Source: "..\dist\M7Wallpaper-Release\tools\dxc\LICENCE-MIT.txt"; DestDir: "{app}\tools\dxc"; Flags: ignoreversion
Source: "..\dist\M7Wallpaper-Release\tools\dxc\LICENSE-LLVM.txt"; DestDir: "{app}\tools\dxc"; Flags: ignoreversion
Source: "..\dist\M7Wallpaper-Release\tools\dxc\LICENSE-MS.txt"; DestDir: "{app}\tools\dxc"; Flags: ignoreversion
Source: "..\dist\M7Wallpaper-Release\tools\dxc\LICENSE.TXT"; DestDir: "{app}\tools\dxc"; Flags: ignoreversion
Source: "..\dist\M7Wallpaper-Release\tools\dxc\ThirdPartyNotices.txt"; DestDir: "{app}\tools\dxc"; Flags: ignoreversion
#endif
Source: "..\dist\M7Wallpaper-Release\LICENSE"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\dist\M7Wallpaper-Release\THIRD-PARTY-NOTICES.txt"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\dist\M7Wallpaper-Release\shaders\examples\ronin_storm.hlsl"; DestDir: "{app}\shaders\examples"; Flags: ignoreversion
Source: "..\dist\M7Wallpaper-Release\shaders\examples\void_singularity.hlsl"; DestDir: "{app}\shaders\examples"; Flags: ignoreversion
Source: "..\dist\M7Wallpaper-Release\shaders\examples\koi_eclipse.hlsl"; DestDir: "{app}\shaders\examples"; Flags: ignoreversion
Source: "..\dist\M7Wallpaper-Release\shaders\examples\kinetik_pulse.hlsl"; DestDir: "{app}\shaders\examples"; Flags: ignoreversion
Source: "..\dist\M7Wallpaper-Release\shaders\examples\solar_aurora.hlsl"; DestDir: "{app}\shaders\examples"; Flags: ignoreversion
Source: "..\dist\M7Wallpaper-Release\shaders\examples\*.spv"; DestDir: "{app}\shaders\examples"; Flags: ignoreversion skipifsourcedoesntexist

[Icons]
Name: "{autoprograms}\Kinetik Wall"; Filename: "{app}\m7wall-studio.exe"; WorkingDir: "{app}"
Name: "{autodesktop}\Kinetik Wall"; Filename: "{app}\m7wall-studio.exe"; WorkingDir: "{app}"; Tasks: desktopicon

[Run]
Filename: "{app}\m7wall-daemon.exe"; Parameters: "--enable-startup"; Tasks: startup; Flags: runhidden waituntilterminated
Filename: "{app}\m7wall-daemon.exe"; WorkingDir: "{app}"; Flags: nowait skipifnotsilent
Filename: "{app}\m7wall-studio.exe"; Description: "Launch Kinetik Wall"; WorkingDir: "{app}"; Flags: postinstall nowait skipifsilent
Filename: "{app}\m7wall-studio.exe"; WorkingDir: "{app}"; Flags: nowait; Check: ShouldRelaunchStudio

[UninstallRun]
Filename: "{app}\m7wall-daemon.exe"; Parameters: "--exit"; RunOnceId: "StopM7WallpaperDaemon"; Flags: runhidden waituntilterminated
Filename: "{app}\m7wall-daemon.exe"; Parameters: "--disable-startup"; RunOnceId: "RemoveM7WallpaperStartup"; Flags: runhidden waituntilterminated

[Code]
function ShouldRelaunchStudio(): Boolean;
begin
  Result := ExpandConstant('{param:RELAUNCHSTUDIO|0}') = '1';
end;

const
  WM_CLOSE = $0010;

procedure StopM7WallpaperProcesses();
var
  DaemonPath: string;
  StudioHwnd: HWND;
  ResultCode: Integer;
  Attempts: Integer;
begin
  DaemonPath := ExpandConstant('{app}\m7wall-daemon.exe');
  if CheckForMutexes('Local\KinetikWallDaemon') and FileExists(DaemonPath) then
    Exec(DaemonPath, '--exit', '', SW_HIDE, ewWaitUntilTerminated, ResultCode);

  StudioHwnd := FindWindowByWindowName('Kinetik Wall');
  if StudioHwnd <> 0 then
    PostMessage(StudioHwnd, WM_CLOSE, 0, 0);

  Attempts := 0;
  while (Attempts < 10) and (CheckForMutexes('Local\KinetikWallDaemon,Local\KinetikWallStudio') or (FindWindowByWindowName('Kinetik Wall') <> 0)) do
  begin
    Sleep(500);
    Inc(Attempts);
  end;
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
begin
  StopM7WallpaperProcesses();
  Result := '';
end;

procedure CurStepChanged(CurStep: TSetupStep);
begin
  if CurStep = ssInstall then
    StopM7WallpaperProcesses();
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
begin
  if CurUninstallStep = usUninstall then
    StopM7WallpaperProcesses();
end;
