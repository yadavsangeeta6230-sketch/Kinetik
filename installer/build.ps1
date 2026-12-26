[CmdletBinding()]
param(
    [string]$DxcDirectory = $env:KINETIK_DXC_DIR
)

$ErrorActionPreference = "Stop"
$ProgressPreference = "SilentlyContinue"

$maxSetupBytes = 62914560 # 60 MiB
$dxcZipUrl = "https://github.com/microsoft/DirectXShaderCompiler/releases/download/v1.10.2611/dxc_2026_11_26.zip"
$dxcZipSha256 = "C3A3A2AE487B80907671EB2B141749A875FE316F50DE228D1BF20EB96374F113"
$dxcNoticesBase = "https://raw.githubusercontent.com/microsoft/DirectXShaderCompiler/v1.10.2611"
$dxcLicenseSha256 = "27A49E35D1DA96EBA18FBA54BC882667FF0FF8C0254F16F2B6E165D605BA7DF8"
$dxcThirdPartySha256 = "19512A5D0A015EF16D167272C164DA49A604614A786206212A80AD486ED0BE6D"

function Get-VerifiedDownload {
    param(
        [string]$Url,
        [string]$DestinationPath,
        [string]$ExpectedSha256
    )
    Invoke-WebRequest -Uri $Url -OutFile $DestinationPath -UseBasicParsing
    $actual = (Get-FileHash -LiteralPath $DestinationPath -Algorithm SHA256).Hash
    if ($actual -ne $ExpectedSha256) {
        throw "SHA-256 mismatch for $Url (expected $ExpectedSha256, got $actual)"
    }
}

function Ensure-DxcToolchain {
    param([string]$Directory)

    $requiredFiles = @(
        "dxc.exe",
        "dxcompiler.dll",
        "LICENCE-MIT.txt",
        "LICENSE-LLVM.txt",
        "LICENSE-MS.txt",
        "LICENSE.TXT",
        "ThirdPartyNotices.txt"
    )
    $missing = @($requiredFiles | Where-Object {
        -not (Test-Path -LiteralPath (Join-Path $Directory $_) -PathType Leaf)
    })
    if ($missing.Count -eq 0) {
        return
    }

    New-Item -ItemType Directory -Force -Path $Directory | Out-Null
    $tempRoot = Join-Path ([System.IO.Path]::GetTempPath()) ("kinetikwall-dxc-" + [guid]::NewGuid().ToString("N"))
    New-Item -ItemType Directory -Force -Path $tempRoot | Out-Null
    try {
        if (-not (Test-Path -LiteralPath (Join-Path $Directory "dxc.exe") -PathType Leaf) -or
            -not (Test-Path -LiteralPath (Join-Path $Directory "dxcompiler.dll") -PathType Leaf)) {
            $zipPath = Join-Path $tempRoot "dxc.zip"
            $extractPath = Join-Path $tempRoot "extract"
            Write-Host "Downloading and verifying DXC v1.10.2611..."
            Get-VerifiedDownload -Url $dxcZipUrl -DestinationPath $zipPath -ExpectedSha256 $dxcZipSha256
            Expand-Archive -LiteralPath $zipPath -DestinationPath $extractPath -Force

            foreach ($name in @("dxc.exe", "dxcompiler.dll")) {
                Copy-Item -LiteralPath (Join-Path $extractPath "bin\x64\$name") -Destination (Join-Path $Directory $name) -Force
            }
            foreach ($name in @("LICENCE-MIT.txt", "LICENSE-LLVM.txt", "LICENSE-MS.txt")) {
                Copy-Item -LiteralPath (Join-Path $extractPath $name) -Destination (Join-Path $Directory $name) -Force
            }
        }
        $licenseTxt = Join-Path $Directory "LICENSE.TXT"
        if (-not (Test-Path -LiteralPath $licenseTxt -PathType Leaf)) {
            Get-VerifiedDownload -Url "$dxcNoticesBase/LICENSE.TXT" -DestinationPath $licenseTxt -ExpectedSha256 $dxcLicenseSha256
        }
        $thirdPartyTxt = Join-Path $Directory "ThirdPartyNotices.txt"
        if (-not (Test-Path -LiteralPath $thirdPartyTxt -PathType Leaf)) {
            Get-VerifiedDownload -Url "$dxcNoticesBase/ThirdPartyNotices.txt" -DestinationPath $thirdPartyTxt -ExpectedSha256 $dxcThirdPartySha256
        }
    } finally {
        Remove-Item -LiteralPath $tempRoot -Recurse -Force -ErrorAction SilentlyContinue
    }
}

$root = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path
$target = "x86_64-pc-windows-msvc"
$release = Join-Path $root "target\$target\release"
$dist = [System.IO.Path]::GetFullPath((Join-Path $root "dist"))
$stage = [System.IO.Path]::GetFullPath((Join-Path $dist "KinetikWall-Release"))
$payloadZip = [System.IO.Path]::GetFullPath((Join-Path $dist "payload.zip"))
$setupExe = [System.IO.Path]::GetFullPath((Join-Path $dist "KinetikWall-Setup.exe"))

if (-not $DxcDirectory) {
    $DxcDirectory = Join-Path $root "tools\dxc"
}
Ensure-DxcToolchain -Directory $DxcDirectory
$dxcExe = (Resolve-Path -LiteralPath (Join-Path $DxcDirectory "dxc.exe")).Path

$exampleShaders = @(
    "ronin_storm",
    "ronin_eclipse",
    "void_singularity",
    "koi_eclipse",
    "kinetik_pulse",
    "solar_aurora",
    "amber_ember",
    "cyber_rain",
    "ocean_biolum",
    "starfield_warp",
    "minimal_waves"
)
$exampleHtml = @("kinetik_constellation.html")

# Preserve static CRT linking and keep local build paths out of panic messages.
$originalFlags = $env:CARGO_ENCODED_RUSTFLAGS
$flags = if ($originalFlags) { $originalFlags -split [char]31 } else { $env:RUSTFLAGS -split '\s+' }
try {
    $env:CARGO_ENCODED_RUSTFLAGS = (@($flags) + @(
        "-C",
        "target-feature=+crt-static",
        "--remap-path-prefix=$HOME=/home",
        "--remap-path-prefix=$root=/KinetikWall"
    ) | Where-Object { $_ }) -join [char]31

    Write-Host "Building Kinetik Wall v2.0.0 daemon & studio..."
    & cargo build --manifest-path (Join-Path $root "Cargo.toml") --target-dir (Join-Path $root "target") -p kinetikwall-shared -p kinetikwall-daemon -p kinetikwall-studio --release --target $target
    if ($LASTEXITCODE -ne 0) {
        throw "Cargo release build (daemon/studio) failed with exit code $LASTEXITCODE"
    }

    if (Test-Path -LiteralPath $stage) {
        Remove-Item -LiteralPath $stage -Recurse -Force
    }
    New-Item -ItemType Directory -Force -Path (Join-Path $stage "shaders\examples") | Out-Null

    foreach ($exe in @("kinetikwall-daemon.exe", "kinetikwall-studio.exe")) {
        Copy-Item -LiteralPath (Join-Path $release $exe) -Destination (Join-Path $stage $exe) -Force
    }
    # Quietly include MIT & third-party notices inside the app folder (no click-through License screen).
    foreach ($notice in @("LICENSE", "THIRD-PARTY-NOTICES.txt")) {
        Copy-Item -LiteralPath (Join-Path $root $notice) -Destination (Join-Path $stage $notice) -Force
    }

    # Copy & precompile ALL 11 HLSL shaders to SPIR-V for zero-DXC speed on DX12/Vulkan/GL.
    foreach ($name in $exampleShaders) {
        $src = Join-Path $root "assets\shaders\$name.hlsl"
        $dstHlsl = Join-Path $stage "shaders\examples\$name.hlsl"
        $dstSpv = Join-Path $stage "shaders\examples\$name.spv"
        Copy-Item -LiteralPath $src -Destination $dstHlsl -Force
        & $dxcExe -spirv -fvk-use-dx-layout -T ps_6_0 -E fs_main -Fo $dstSpv $dstHlsl
        if ($LASTEXITCODE -ne 0) {
            throw "Shader SPIR-V precompilation failed for $name.hlsl (exit code $LASTEXITCODE)"
        }
    }
    foreach ($html in $exampleHtml) {
        Copy-Item -LiteralPath (Join-Path $root "assets\shaders\$html") -Destination (Join-Path $stage "shaders\examples\$html") -Force
    }

    # Precompile embedded native .kwall texture-shader template.
    $kwallRs = Get-Content -Raw (Join-Path $root "crates\daemon\src\kwall.rs")
    if ($kwallRs -match '(?s)pub const NATIVE_TEXTURE_FX_HLSL: &str = r#"\r?\n(.*?)"#;') {
        $kwallTmpHlsl = Join-Path ([System.IO.Path]::GetTempPath()) ("kinetikwall-kwall-" + [guid]::NewGuid().ToString("N") + ".hlsl")
        $kwallSpvPath = Join-Path $stage "shaders\kwall_fx.spv"
        try {
            Set-Content -LiteralPath $kwallTmpHlsl -Value $Matches[1] -Encoding utf8
            & $dxcExe -spirv -fvk-use-dx-layout -T ps_6_0 -E fs_main -Fo $kwallSpvPath $kwallTmpHlsl
            if ($LASTEXITCODE -ne 0) {
                throw "Native kwall SPIR-V precompilation failed (exit code $LASTEXITCODE)"
            }
        } finally {
            Remove-Item -LiteralPath $kwallTmpHlsl -Force -ErrorAction SilentlyContinue
        }
    } else {
        throw "Could not extract NATIVE_TEXTURE_FX_HLSL from crates\daemon\src\kwall.rs"
    }

    # Pack release staging folder into payload.zip embedded inside our custom native Rust Setup Wizard.
    New-Item -ItemType Directory -Force -Path $dist | Out-Null
    if (Test-Path -LiteralPath $payloadZip) {
        Remove-Item -LiteralPath $payloadZip -Force
    }
    Add-Type -AssemblyName System.IO.Compression.FileSystem
    [System.IO.Compression.ZipFile]::CreateFromDirectory($stage, $payloadZip, [System.IO.Compression.CompressionLevel]::Optimal, $false)
    Write-Host ("Packed payload.zip: {0:N0} bytes ({1:N2} MiB)" -f (Get-Item -LiteralPath $payloadZip).Length, ((Get-Item -LiteralPath $payloadZip).Length / 1MB))

    # Build custom native Rust Solar Sunset Setup Wizard with payload.zip embedded.
    $oldPayload = $env:KINETIK_PAYLOAD_ZIP
    try {
        $env:KINETIK_PAYLOAD_ZIP = $payloadZip
        Write-Host "Building custom native Rust Setup Wizard (KinetikWall-Setup.exe)..."
        & cargo build --manifest-path (Join-Path $root "Cargo.toml") --target-dir (Join-Path $root "target") -p kinetikwall-installer --release --target $target
        if ($LASTEXITCODE -ne 0) {
            throw "Cargo release build (installer) failed with exit code $LASTEXITCODE"
        }
    } finally {
        $env:KINETIK_PAYLOAD_ZIP = $oldPayload
    }

    Copy-Item -LiteralPath (Join-Path $release "kinetikwall-installer.exe") -Destination $setupExe -Force
} finally {
    $env:CARGO_ENCODED_RUSTFLAGS = $originalFlags
}

$finalSetup = Get-Item -LiteralPath $setupExe
Write-Host ("Final KinetikWall-Setup.exe: {0:N0} bytes ({1:N2} MiB)" -f $finalSetup.Length, ($finalSetup.Length / 1MB))
if ($finalSetup.Length -gt $maxSetupBytes) {
    throw ("KinetikWall-Setup.exe exceeds 60 MiB limit: {0} bytes > {1} bytes" -f $finalSetup.Length, $maxSetupBytes)
}
$finalSetup | Select-Object FullName, Length, LastWriteTime
