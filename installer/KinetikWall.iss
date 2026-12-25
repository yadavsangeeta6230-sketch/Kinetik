#define AppName "Kinetik Wall"
#define AppVersion "1.1.3"
#define AppPublisher "Kinetik Labs"

[Setup]
AppId={{9F4C2A71-6D8E-4B13-A52C-3E7D8B1904F2}
AppName={#AppName}
AppVersion={#AppVersion}
AppPublisher={#AppPublisher}
DefaultDirName={localappdata}\Programs\KinetikWall
DefaultGroupName=Kinetik Wall
DisableProgramGroupPage=no
DisableWelcomePage=no
DisableReadyMemo=no
DisableDirPage=no
UsePreviousAppDir=yes
DirExistsWarning=auto
AllowNoIcons=yes
LicenseFile=..\LICENSE
WizardImageFile=..\dist\wizard_side.bmp
WizardSmallImageFile=..\dist\wizard_small.bmp
WizardImageStretch=yes
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
OutputDir=..\dist
OutputBaseFilename=KinetikWall-Setup
SetupIconFile=..\assets\brand\kinetik_app.ico
UninstallDisplayIcon={app}\kinetikwall-studio.exe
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

[Messages]
WelcomeLabel1=Welcome to Kinetik Wall
WelcomeLabel2=This wizard installs [name/ver] by Kinetik Labs — a lightweight, pure-native Windows live wallpaper engine.%n%nYou will be able to review the license, choose your exact installation folder, Start Menu group, and startup options.%n%nClick Next to continue, or Cancel to exit Setup.
FinishedHeadingLabel=Kinetik Wall is ready
FinishedLabel=Kinetik Wall has been installed on your computer. Click Finish to launch Studio and customize your desktop.

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: checkedonce
Name: "startup"; Description: "Start Kinetik Wall automatically with Windows"; GroupDescription: "Startup options:"; Flags: checkedonce

[Files]
Source: "..\dist\KinetikWall-Release\kinetikwall-daemon.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\dist\KinetikWall-Release\kinetikwall-studio.exe"; DestDir: "{app}"; Flags: ignoreversion
#ifdef IncludeDxc
Source: "..\dist\KinetikWall-Release\tools\dxc\dxc.exe"; DestDir: "{app}\tools\dxc"; Flags: ignoreversion
Source: "..\dist\KinetikWall-Release\tools\dxc\dxcompiler.dll"; DestDir: "{app}\tools\dxc"; Flags: ignoreversion
Source: "..\dist\KinetikWall-Release\tools\dxc\LICENCE-MIT.txt"; DestDir: "{app}\tools\dxc"; Flags: ignoreversion
Source: "..\dist\KinetikWall-Release\tools\dxc\LICENSE-LLVM.txt"; DestDir: "{app}\tools\dxc"; Flags: ignoreversion
Source: "..\dist\KinetikWall-Release\tools\dxc\LICENSE-MS.txt"; DestDir: "{app}\tools\dxc"; Flags: ignoreversion
Source: "..\dist\KinetikWall-Release\tools\dxc\LICENSE.TXT"; DestDir: "{app}\tools\dxc"; Flags: ignoreversion
Source: "..\dist\KinetikWall-Release\tools\dxc\ThirdPartyNotices.txt"; DestDir: "{app}\tools\dxc"; Flags: ignoreversion
#endif
Source: "..\dist\KinetikWall-Release\LICENSE"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\dist\KinetikWall-Release\THIRD-PARTY-NOTICES.txt"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\dist\KinetikWall-Release\shaders\kwall_fx.spv"; DestDir: "{app}\shaders"; Flags: ignoreversion
Source: "..\dist\KinetikWall-Release\shaders\examples\ronin_storm.hlsl"; DestDir: "{app}\shaders\examples"; Flags: ignoreversion
Source: "..\dist\KinetikWall-Release\shaders\examples\*.spv"; DestDir: "{app}\shaders\examples"; Flags: ignoreversion skipifsourcedoesntexist

[Icons]
Name: "{autoprograms}\Kinetik Wall"; Filename: "{app}\kinetikwall-studio.exe"; WorkingDir: "{app}"
Name: "{autodesktop}\Kinetik Wall"; Filename: "{app}\kinetikwall-studio.exe"; WorkingDir: "{app}"; Tasks: desktopicon

[Run]
Filename: "{app}\kinetikwall-daemon.exe"; Parameters: "--enable-startup"; Tasks: startup; Flags: runhidden waituntilterminated
Filename: "{app}\kinetikwall-daemon.exe"; WorkingDir: "{app}"; Flags: nowait skipifnotsilent
Filename: "{app}\kinetikwall-studio.exe"; Description: "Launch Kinetik Wall"; WorkingDir: "{app}"; Flags: postinstall nowait skipifsilent
Filename: "{app}\kinetikwall-studio.exe"; WorkingDir: "{app}"; Flags: nowait; Check: ShouldRelaunchStudio

[UninstallRun]
Filename: "{app}\kinetikwall-daemon.exe"; Parameters: "--exit"; RunOnceId: "StopKinetikWallDaemon"; Flags: runhidden waituntilterminated
Filename: "{app}\kinetikwall-daemon.exe"; Parameters: "--disable-startup"; RunOnceId: "RemoveKinetikWallStartup"; Flags: runhidden waituntilterminated

[Code]
function ShouldRelaunchStudio(): Boolean;
begin
  Result := ExpandConstant('{param:RELAUNCHSTUDIO|0}') = '1';
end;

const
  WM_CLOSE = $0010;

procedure StopKinetikWallProcesses();
var
  DaemonPath: string;
  StudioHwnd: HWND;
  ResultCode: Integer;
  Attempts: Integer;
begin
  DaemonPath := ExpandConstant('{app}\kinetikwall-daemon.exe');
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
  StopKinetikWallProcesses();
  Result := '';
end;

procedure CurStepChanged(CurStep: TSetupStep);
begin
  if CurStep = ssInstall then
    StopKinetikWallProcesses();
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
begin
  if CurUninstallStep = usUninstall then
    StopKinetikWallProcesses();
end;
