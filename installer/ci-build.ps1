$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'

function Get-VerifiedDownload($Url, $Path, $ExpectedHash) {
    Invoke-WebRequest -Uri $Url -OutFile $Path -UseBasicParsing
    if ((Get-FileHash -LiteralPath $Path).Hash -ne $ExpectedHash) {
        throw "SHA-256 mismatch for $Url"
    }
}

$root = Split-Path -Parent $PSScriptRoot
$tools = Join-Path $env:RUNNER_TEMP 'KinetikWall-packaging'
New-Item -ItemType Directory -Path $tools -Force | Out-Null

$innoInstaller = Join-Path $tools 'innosetup.exe'
$innoUrl = 'https://github.com/jrsoftware/issrc/releases/download/is-7_1_1/innosetup-7.1.1-x64.exe'
Get-VerifiedDownload $innoUrl $innoInstaller '8a5a6711c3766a6e5fb74f280ba0e3551e719ce94538d901fdbd1f8f9920b3f0'
$inno = Join-Path $tools 'inno'
$process = Start-Process -FilePath $innoInstaller -ArgumentList @(
    '/VERYSILENT', '/NORESTART', '/CURRENTUSER', ('/DIR="{0}"' -f $inno)
) -Wait -PassThru -WindowStyle Hidden
if ($process.ExitCode -ne 0) { throw "Inno Setup installation failed: $($process.ExitCode)" }

$dxcZip = Join-Path $tools 'dxc.zip'
$dxcUrl = 'https://github.com/microsoft/DirectXShaderCompiler/releases/download/v1.10.2611/dxc_2026_11_26.zip'
Get-VerifiedDownload $dxcUrl $dxcZip 'c3a3a2ae487b80907671eb2b141749a875fe316f50de228d1bf20eb96374f113'
$dxcArchive = Join-Path $tools 'dxc-archive'
Expand-Archive -LiteralPath $dxcZip -DestinationPath $dxcArchive
$dxc = Join-Path $tools 'dxc'
New-Item -ItemType Directory -Path $dxc | Out-Null
foreach ($name in 'dxc.exe', 'dxcompiler.dll') {
    Copy-Item -LiteralPath (Join-Path $dxcArchive "bin\x64\$name") -Destination $dxc
}
foreach ($name in 'LICENCE-MIT.txt', 'LICENSE-LLVM.txt', 'LICENSE-MS.txt') {
    Copy-Item -LiteralPath (Join-Path $dxcArchive $name) -Destination $dxc
}
$notices = 'https://raw.githubusercontent.com/microsoft/DirectXShaderCompiler/v1.10.2611'
Get-VerifiedDownload "$notices/LICENSE.TXT" (Join-Path $dxc 'LICENSE.TXT') '27a49e35d1da96eba18fba54bc882667ff0ff8c0254f16f2b6e165d605ba7df8'
Get-VerifiedDownload "$notices/ThirdPartyNotices.txt" (Join-Path $dxc 'ThirdPartyNotices.txt') '19512a5d0a015ef16d167272c164da49a604614a786206212a80ad486ed0be6d'

foreach ($name in @('ronin_storm')) {
    $source = Join-Path $root "assets\shaders\$name.hlsl"
    & (Join-Path $dxc 'dxc.exe') -spirv -fvk-use-dx-layout -T ps_6_0 -E fs_main -Fo (Join-Path $tools "$name.spv") $source
    if ($LASTEXITCODE -ne 0) { throw "Shader compile failed: $name" }
}
# Also validate embedded native .kwall HLSL template with DXC SPIR-V
$kwallRs = Get-Content -Raw (Join-Path $root 'crates\daemon\src\kwall.rs')
if ($kwallRs -match '(?s)pub const NATIVE_TEXTURE_FX_HLSL: &str = r#"\r?\n(.*?)"#;') {
    $kwallHlsl = Join-Path $tools 'kwall_fx.hlsl'
    Set-Content -LiteralPath $kwallHlsl -Value $Matches[1] -Encoding utf8
    & (Join-Path $dxc 'dxc.exe') -spirv -fvk-use-dx-layout -T ps_6_0 -E fs_main -Fo (Join-Path $tools 'kwall_fx.spv') $kwallHlsl
    if ($LASTEXITCODE -ne 0) { throw "Native kwall HLSL compile failed" }
    Write-Host 'Verified NATIVE_TEXTURE_FX_HLSL compiles cleanly to SPIR-V with DXC.'
} else {
    throw 'Could not extract NATIVE_TEXTURE_FX_HLSL from crates/daemon/src/kwall.rs'
}

& (Join-Path $PSScriptRoot 'build.ps1') -DxcDirectory $dxc -InnoCompiler (Join-Path $inno 'ISCC.exe')

$dist = Join-Path $root 'dist'
$setup = Join-Path $dist 'KinetikWall-Setup.exe'
$maxSetupBytes = 13631488
$setupLength = (Get-Item -LiteralPath $setup).Length
if ($setupLength -gt $maxSetupBytes) {
    throw "KinetikWall-Setup.exe exceeds 13 MiB limit ($setupLength > $maxSetupBytes bytes)"
}
$checksum = (Get-FileHash -LiteralPath $setup).Hash.ToLowerInvariant()

$arguments = '/VERYSILENT','/SUPPRESSMSGBOXES','/NORESTART'
$install = Start-Process -FilePath $setup -ArgumentList $arguments -PassThru -WindowStyle Hidden
if (-not $install.WaitForExit(120000)) {
    Stop-Process -Id $install.Id -Force -ErrorAction SilentlyContinue
    throw 'Kinetik Wall installation timed out after 120s'
}
if ($install.ExitCode -ne 0) { throw "Kinetik Wall installation failed: $($install.ExitCode)" }

$app = Join-Path $env:LOCALAPPDATA 'Programs\KinetikWall'
$stage = Join-Path $dist 'KinetikWall-Release'
foreach ($file in Get-ChildItem -LiteralPath $stage -Recurse -File) {
    $relative = $file.FullName.Substring($stage.Length + 1)
    if ((Get-FileHash -LiteralPath (Join-Path $app $relative)).Hash -ne (Get-FileHash -LiteralPath $file.FullName).Hash) {
        throw "Installed file does not match: $relative"
    }
}

$expectedDaemon = Join-Path $app 'kinetikwall-daemon.exe'
$task = Get-ScheduledTask -TaskName 'KinetikWall' -ErrorAction SilentlyContinue
if ($task) {
    if ($task.State -eq 'Disabled' -or $task.Actions.Execute -ne $expectedDaemon -or
        $task.Settings.DisallowStartIfOnBatteries -or $task.Settings.StopIfGoingOnBatteries -or
        $task.Settings.ExecutionTimeLimit -ne 'PT0S' -or $task.Triggers[0].CimClass.CimClassName -ne 'MSFT_TaskLogonTrigger') {
        throw 'Unexpected Kinetik Wall startup task'
    }
    Write-Host 'Installed file hashes and startup scheduled task verified.'
} else {
    $runKeyPath = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run'
    $runValue = (Get-ItemProperty -Path $runKeyPath -Name 'KinetikWall' -ErrorAction SilentlyContinue).KinetikWall
    if (-not $runValue -or $runValue.Trim('"') -ne $expectedDaemon) {
        throw 'Missing Kinetik Wall startup scheduled task and HKCU Run fallback'
    }
    Write-Host 'Installed file hashes and HKCU Run startup fallback verified.'
}

$daemonExe = Join-Path $app 'kinetikwall-daemon.exe'
if (Test-Path -LiteralPath $daemonExe) {
    Start-Process -FilePath $daemonExe -ArgumentList '--exit' -WindowStyle Hidden | Out-Null
    Start-Sleep -Milliseconds 600
}
$uninstaller = Join-Path $app 'unins000.exe'
$uninstall = Start-Process -FilePath $uninstaller -ArgumentList $arguments -PassThru -WindowStyle Hidden
if (-not $uninstall.WaitForExit(120000)) {
    Stop-Process -Id $uninstall.Id -Force -ErrorAction SilentlyContinue
    throw 'Kinetik Wall uninstall timed out after 120s'
}
$remainingTask = Get-ScheduledTask -TaskName 'KinetikWall' -ErrorAction SilentlyContinue
$remainingRunValue = (Get-ItemProperty -Path 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run' -Name 'KinetikWall' -ErrorAction SilentlyContinue).KinetikWall
if ($uninstall.ExitCode -ne 0 -or $remainingTask -or $remainingRunValue -or
    (Test-Path -LiteralPath $expectedDaemon)) {
    throw 'Kinetik Wall uninstall did not remove the app and startup entry'
}
Write-Host 'Uninstall removed the application and startup entry.'

if ((Get-FileHash -LiteralPath $setup).Hash.ToLowerInvariant() -ne $checksum) {
    throw 'Setup hash changed during verification'
}
"$checksum *KinetikWall-Setup.exe" | Set-Content -LiteralPath (Join-Path $dist 'SHA256SUMS.txt') -Encoding ascii
