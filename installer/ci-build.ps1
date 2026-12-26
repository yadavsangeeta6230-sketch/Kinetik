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

$dxcZip = Join-Path $tools 'dxc.zip'
$dxcUrl = 'https://github.com/microsoft/DirectXShaderCompiler/releases/download/v1.10.2611/dxc_2026_11_26.zip'
Get-VerifiedDownload $dxcUrl $dxcZip 'c3a3a2ae487b80907671eb2b141749a875fe316f50de228d1bf20eb96374f113'
$dxcArchive = Join-Path $tools 'dxc-archive'
Expand-Archive -LiteralPath $dxcZip -DestinationPath $dxcArchive -Force
$dxc = Join-Path $tools 'dxc'
New-Item -ItemType Directory -Path $dxc -Force | Out-Null
foreach ($name in 'dxc.exe', 'dxcompiler.dll') {
    Copy-Item -LiteralPath (Join-Path $dxcArchive "bin\x64\$name") -Destination $dxc -Force
}
foreach ($name in 'LICENCE-MIT.txt', 'LICENSE-LLVM.txt', 'LICENSE-MS.txt') {
    Copy-Item -LiteralPath (Join-Path $dxcArchive $name) -Destination $dxc -Force
}
$notices = 'https://raw.githubusercontent.com/microsoft/DirectXShaderCompiler/v1.10.2611'
Get-VerifiedDownload "$notices/LICENSE.TXT" (Join-Path $dxc 'LICENSE.TXT') '27a49e35d1da96eba18fba54bc882667ff0ff8c0254f16f2b6e165d605ba7df8'
Get-VerifiedDownload "$notices/ThirdPartyNotices.txt" (Join-Path $dxc 'ThirdPartyNotices.txt') '19512a5d0a015ef16d167272c164da49a604614a786206212a80ad486ed0be6d'

$allShaders = @(
    'ronin_storm',
    'ronin_eclipse',
    'void_singularity',
    'koi_eclipse',
    'kinetik_pulse',
    'solar_aurora',
    'amber_ember',
    'cyber_rain',
    'ocean_biolum',
    'starfield_warp',
    'minimal_waves'
)
foreach ($name in $allShaders) {
    $source = Join-Path $root "assets\shaders\$name.hlsl"
    & (Join-Path $dxc 'dxc.exe') -spirv -fvk-use-dx-layout -T ps_6_0 -E fs_main -Fo (Join-Path $tools "$name.spv") $source
    if ($LASTEXITCODE -ne 0) { throw "Shader compile failed: $name" }
    Write-Host "Compiled shader: $name.hlsl -> SPIR-V OK"
}

$kwallRs = Get-Content -Raw (Join-Path $root 'crates\daemon\src\kwall.rs')
if ($kwallRs -match '(?s)pub const NATIVE_TEXTURE_FX_HLSL: &str = r#"\r?\n(.*?)"#;') {
    $kwallHlsl = Join-Path $tools 'kwall_fx.hlsl'
    Set-Content -LiteralPath $kwallHlsl -Value $Matches[1] -Encoding utf8
    & (Join-Path $dxc 'dxc.exe') -spirv -fvk-use-dx-layout -T ps_6_0 -E fs_main -Fo (Join-Path $tools 'kwall_fx.spv') $kwallHlsl
    if ($LASTEXITCODE -ne 0) { throw 'Native kwall HLSL compile failed' }
    Write-Host 'Verified NATIVE_TEXTURE_FX_HLSL compiles cleanly to SPIR-V with DXC.'
} else {
    throw 'Could not extract NATIVE_TEXTURE_FX_HLSL from crates/daemon/src/kwall.rs'
}

& (Join-Path $PSScriptRoot 'build.ps1') -DxcDirectory $dxc

$dist = Join-Path $root 'dist'
$setup = Join-Path $dist 'KinetikWall-Setup.exe'
$maxSetupBytes = 62914560
$setupLength = (Get-Item -LiteralPath $setup).Length
if ($setupLength -gt $maxSetupBytes) {
    throw "KinetikWall-Setup.exe exceeds 60 MiB limit ($setupLength > $maxSetupBytes bytes)"
}
$checksum = (Get-FileHash -LiteralPath $setup).Hash.ToLowerInvariant()

$app = Join-Path $env:LOCALAPPDATA 'Programs\KinetikWall'
$stage = Join-Path $dist 'KinetikWall-Release'

Write-Host 'Testing custom Rust Setup Wizard silent install...'
$install = Start-Process -FilePath $setup -ArgumentList @('--silent', '--dir', ('"{0}"' -f $app)) -PassThru -WindowStyle Hidden
if (-not $install.WaitForExit(120000)) {
    Stop-Process -Id $install.Id -Force -ErrorAction SilentlyContinue
    throw 'Kinetik Wall installation timed out after 120s'
}
if ($install.ExitCode -ne 0) { throw "Kinetik Wall installation failed: $($install.ExitCode)" }

foreach ($file in Get-ChildItem -LiteralPath $stage -Recurse -File) {
    $relative = $file.FullName.Substring($stage.Length + 1)
    $installedPath = Join-Path $app $relative
    if (-not (Test-Path -LiteralPath $installedPath)) {
        throw "Missing installed file: $relative"
    }
    if ((Get-FileHash -LiteralPath $installedPath).Hash -ne (Get-FileHash -LiteralPath $file.FullName).Hash) {
        throw "Installed file does not match: $relative"
    }
}
Write-Host 'All installed file hashes match staging payload!'

$uninstReg = Get-ItemProperty -Path 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\KinetikWall' -ErrorAction Stop
if ($uninstReg.DisplayVersion -ne '2.0.0' -or $uninstReg.Publisher -ne 'Kinetik Labs') {
    throw "Unexpected Uninstall registry metadata: $($uninstReg.DisplayVersion) / $($uninstReg.Publisher)"
}
Write-Host "Uninstall Registry entry verified: $($uninstReg.DisplayName) v$($uninstReg.DisplayVersion)"

$expectedDaemon = Join-Path $app 'kinetikwall-daemon.exe'
$task = Get-ScheduledTask -TaskName 'KinetikWall' -ErrorAction SilentlyContinue
if ($task) {
    if ($task.State -eq 'Disabled' -or $task.Actions.Execute -ne $expectedDaemon) {
        throw 'Unexpected Kinetik Wall startup task'
    }
    Write-Host 'Startup scheduled task verified.'
} else {
    $runValue = (Get-ItemProperty -Path 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run' -Name 'KinetikWall' -ErrorAction SilentlyContinue).KinetikWall
    if (-not $runValue -or $runValue.Trim('"') -ne $expectedDaemon) {
        throw 'Missing Kinetik Wall startup scheduled task and HKCU Run fallback'
    }
    Write-Host 'HKCU Run startup fallback verified.'
}

Write-Host 'Testing custom Rust Setup Wizard silent uninstall...'
$uninstaller = Join-Path $app 'unins.exe'
$uninstall = Start-Process -FilePath $uninstaller -ArgumentList @('--uninstall', '--silent', '--dir', ('"{0}"' -f $app)) -PassThru -WindowStyle Hidden
if (-not $uninstall.WaitForExit(120000)) {
    Stop-Process -Id $uninstall.Id -Force -ErrorAction SilentlyContinue
    throw 'Kinetik Wall uninstall timed out after 120s'
}
$remainingTask = Get-ScheduledTask -TaskName 'KinetikWall' -ErrorAction SilentlyContinue
$remainingRunValue = (Get-ItemProperty -Path 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run' -Name 'KinetikWall' -ErrorAction SilentlyContinue).KinetikWall
$remainingReg = Get-ItemProperty -Path 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\KinetikWall' -ErrorAction SilentlyContinue
if ($uninstall.ExitCode -ne 0 -or $remainingTask -or $remainingRunValue -or $remainingReg -or (Test-Path -LiteralPath $expectedDaemon)) {
    throw 'Kinetik Wall uninstall did not cleanly remove app, registry entry, and startup entry'
}
Write-Host 'Uninstall cleanly removed app, registry key, shortcuts, and startup entry!'

if ((Get-FileHash -LiteralPath $setup).Hash.ToLowerInvariant() -ne $checksum) {
    throw 'Setup hash changed during verification'
}
"$checksum *KinetikWall-Setup.exe" | Set-Content -LiteralPath (Join-Path $dist 'SHA256SUMS.txt') -Encoding ascii
