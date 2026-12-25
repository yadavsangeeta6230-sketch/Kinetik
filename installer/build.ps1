[CmdletBinding()]
param(
    [string]$DxcDirectory = $env:KINETIK_DXC_DIR,
    [string]$InnoCompiler = $env:KINETIK_ISCC,
    [switch]$SkipDxcBundle
)

$ErrorActionPreference = "Stop"
$ProgressPreference = "SilentlyContinue"

$maxSetupBytes = 13631488 # 13 MiB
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

function Resolve-InnoCompiler {
    param([string]$ExplicitPath)

    if ($ExplicitPath) {
        if (Test-Path -LiteralPath $ExplicitPath -PathType Leaf) {
            return (Resolve-Path -LiteralPath $ExplicitPath).Path
        }
        throw "ISCC.exe was not found at '$ExplicitPath'."
    }

    $foundCommand = Get-Command "ISCC.exe" -ErrorAction SilentlyContinue
    if ($foundCommand -and (Test-Path -LiteralPath $foundCommand.Source -PathType Leaf)) {
        return $foundCommand.Source
    }

    $candidates = New-Object System.Collections.Generic.List[string]
    foreach ($base in @(
        "C:\Program Files (x86)\Inno Setup 7",
        "C:\Program Files\Inno Setup 7",
        "C:\Program Files (x86)\Inno Setup 6",
        "C:\Program Files\Inno Setup 6"
    )) {
        $candidates.Add((Join-Path $base "ISCC.exe"))
    }
    if ($env:LOCALAPPDATA) {
        $localPrograms = Join-Path $env:LOCALAPPDATA "Programs"
        if (Test-Path -LiteralPath $localPrograms -PathType Container) {
            Get-ChildItem -LiteralPath $localPrograms -Directory -Filter "Inno Setup*" -ErrorAction SilentlyContinue |
                Sort-Object Name -Descending |
                ForEach-Object { $candidates.Add((Join-Path $_.FullName "ISCC.exe")) }
        }
    }

    foreach ($candidate in $candidates) {
        if (Test-Path -LiteralPath $candidate -PathType Leaf) {
            return $candidate
        }
    }

    throw "ISCC.exe was not found on PATH or standard Inno Setup 6/7 install paths. Pass -InnoCompiler or set KINETIK_ISCC."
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
            -not (Test-Path -LiteralPath (Join-Path $Directory "dxcompiler.dll") -PathType Leaf) -or
            -not (Test-Path -LiteralPath (Join-Path $Directory "LICENCE-MIT.txt") -PathType Leaf) -or
            -not (Test-Path -LiteralPath (Join-Path $Directory "LICENSE-LLVM.txt") -PathType Leaf) -or
            -not (Test-Path -LiteralPath (Join-Path $Directory "LICENSE-MS.txt") -PathType Leaf)) {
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
$script = Join-Path $PSScriptRoot "KinetikWall.iss"
$setupExe = Join-Path $dist "KinetikWall-Setup.exe"

if (-not $DxcDirectory) {
    $DxcDirectory = Join-Path $root "tools\dxc"
}

$InnoCompiler = Resolve-InnoCompiler -ExplicitPath $InnoCompiler
Ensure-DxcToolchain -Directory $DxcDirectory

$dxcExe = (Resolve-Path -LiteralPath (Join-Path $DxcDirectory "dxc.exe")).Path
$dxcFiles = [ordered]@{}
foreach ($name in @("dxc.exe", "dxcompiler.dll", "LICENCE-MIT.txt", "LICENSE-LLVM.txt", "LICENSE-MS.txt", "LICENSE.TXT", "ThirdPartyNotices.txt")) {
    $dxcFiles["tools\dxc\$name"] = (Resolve-Path -LiteralPath (Join-Path $DxcDirectory $name)).Path
}

$baseFiles = [ordered]@{}
foreach ($name in @("LICENSE", "THIRD-PARTY-NOTICES.txt")) {
    $baseFiles[$name] = (Resolve-Path -LiteralPath (Join-Path $root $name)).Path
}

$exampleShaders = @("ronin_storm")
foreach ($name in $exampleShaders) {
    $baseFiles["shaders\examples\$name.hlsl"] = (Resolve-Path -LiteralPath (Join-Path $root "assets\shaders\$name.hlsl")).Path
}

# Keep local source paths out of Rust panic messages in shipped executables,
# and preserve static CRT linking (CARGO_ENCODED_RUSTFLAGS overrides .cargo/config.toml).
$originalFlags = $env:CARGO_ENCODED_RUSTFLAGS
$flags = if ($originalFlags) { $originalFlags -split [char]31 } else { $env:RUSTFLAGS -split '\s+' }
try {
    $env:CARGO_ENCODED_RUSTFLAGS = (@($flags) + @(
        "-C",
        "target-feature=+crt-static",
        "--remap-path-prefix=$HOME=/home",
        "--remap-path-prefix=$root=/KinetikWall"
    ) | Where-Object { $_ }) -join [char]31
    & cargo build --manifest-path (Join-Path $root "Cargo.toml") --target-dir (Join-Path $root "target") -p kinetikwall-shared --release --locked --target $target
    if ($LASTEXITCODE -ne 0) {
        throw "Cargo shared build failed with exit code $LASTEXITCODE"
    }
    & cargo build --manifest-path (Join-Path $root "Cargo.toml") --target-dir (Join-Path $root "target") --workspace --release --locked --target $target
} finally {
    $env:CARGO_ENCODED_RUSTFLAGS = $originalFlags
}
if ($LASTEXITCODE -ne 0) {
    throw "Cargo release build failed with exit code $LASTEXITCODE"
}

# Generate branded Solar Sunset Dark + Amber Inno Setup wizard bitmaps into dist\
Add-Type -AssemblyName System.Drawing
$logoPath = Resolve-Path -LiteralPath (Join-Path $root "assets\brand\kinetik_logo_512.png")
$logoImg = [System.Drawing.Image]::FromFile($logoPath.Path)
try {
    $sideBmp = New-Object System.Drawing.Bitmap(164, 314, [System.Drawing.Imaging.PixelFormat]::Format24bppRgb)
    $g = [System.Drawing.Graphics]::FromImage($sideBmp)
    $g.SmoothingMode = [System.Drawing.Drawing2D.SmoothingMode]::HighQuality
    $g.InterpolationMode = [System.Drawing.Drawing2D.InterpolationMode]::HighQualityBicubic
    $g.TextRenderingHint = [System.Drawing.Text.TextRenderingHint]::AntiAliasGridFit
    $bgRect = New-Object System.Drawing.Rectangle(0, 0, 164, 314)
    $bgBrush = New-Object System.Drawing.Drawing2D.LinearGradientBrush(
        $bgRect,
        [System.Drawing.Color]::FromArgb(18, 13, 10),
        [System.Drawing.Color]::FromArgb(56, 30, 11),
        [System.Drawing.Drawing2D.LinearGradientMode]::Vertical
    )
    $g.FillRectangle($bgBrush, $bgRect)
    # Subtle warm amber radial glow behind emblem
    $glowPath = New-Object System.Drawing.Drawing2D.GraphicsPath
    $glowPath.AddEllipse(12, 42, 140, 140)
    $glowBrush = New-Object System.Drawing.Drawing2D.PathGradientBrush($glowPath)
    $glowBrush.CenterColor = [System.Drawing.Color]::FromArgb(95, 245, 158, 11)
    $glowBrush.SurroundColors = @([System.Drawing.Color]::FromArgb(0, 245, 158, 11))
    $g.FillPath($glowBrush, $glowPath)
    $g.DrawImage($logoImg, 34, 64, 96, 96)
    $titleFont = New-Object System.Drawing.Font("Segoe UI", 13, [System.Drawing.FontStyle]::Bold)
    $subFont = New-Object System.Drawing.Font("Segoe UI", 8.5, [System.Drawing.FontStyle]::Regular)
    $sf = New-Object System.Drawing.StringFormat
    $sf.Alignment = [System.Drawing.StringAlignment]::Center
    $amberBrush = New-Object System.Drawing.SolidBrush([System.Drawing.Color]::FromArgb(245, 180, 72))
    $whiteBrush = New-Object System.Drawing.SolidBrush([System.Drawing.Color]::FromArgb(248, 244, 238))
    $mutedBrush = New-Object System.Drawing.SolidBrush([System.Drawing.Color]::FromArgb(186, 170, 152))
    $g.DrawString("KINETIK WALL", $titleFont, $whiteBrush, (New-Object System.Drawing.RectangleF(6, 178, 152, 26)), $sf)
    $g.DrawString("Native Live Wallpapers", $subFont, $amberBrush, (New-Object System.Drawing.RectangleF(6, 204, 152, 20)), $sf)
    $g.DrawString("by Kinetik Labs", $subFont, $mutedBrush, (New-Object System.Drawing.RectangleF(6, 282, 152, 18)), $sf)
    $edgePen = New-Object System.Drawing.Pen([System.Drawing.Color]::FromArgb(245, 158, 11), 2)
    $g.DrawLine($edgePen, 163, 0, 163, 314)
    New-Item -ItemType Directory -Force -Path $dist | Out-Null
    $sideBmp.Save((Join-Path $dist "wizard_side.bmp"), [System.Drawing.Imaging.ImageFormat]::Bmp)
    $edgePen.Dispose(); $amberBrush.Dispose(); $whiteBrush.Dispose(); $mutedBrush.Dispose()
    $sf.Dispose(); $titleFont.Dispose(); $subFont.Dispose()
    $glowBrush.Dispose(); $glowPath.Dispose(); $bgBrush.Dispose(); $g.Dispose(); $sideBmp.Dispose()

    $smallBmp = New-Object System.Drawing.Bitmap(55, 55, [System.Drawing.Imaging.PixelFormat]::Format24bppRgb)
    $gs = [System.Drawing.Graphics]::FromImage($smallBmp)
    $gs.InterpolationMode = [System.Drawing.Drawing2D.InterpolationMode]::HighQualityBicubic
    $gs.Clear([System.Drawing.Color]::FromArgb(22, 16, 12))
    $gs.DrawImage($logoImg, 6, 6, 43, 43)
    $smallBmp.Save((Join-Path $dist "wizard_small.bmp"), [System.Drawing.Imaging.ImageFormat]::Bmp)
    $gs.Dispose(); $smallBmp.Dispose()
} finally {
    $logoImg.Dispose()
}

foreach ($exe in @("kinetikwall-daemon.exe", "kinetikwall-studio.exe")) {
    $baseFiles[$exe] = (Resolve-Path -LiteralPath (Join-Path $release $exe)).Path
}

$allCandidateFiles = [ordered]@{}
foreach ($k in $baseFiles.Keys) { $allCandidateFiles[$k] = $baseFiles[$k] }
foreach ($k in $dxcFiles.Keys) { $allCandidateFiles[$k] = $dxcFiles[$k] }

# Check for locked files before changing the existing release.
foreach ($name in $allCandidateFiles.Keys) {
    $dest = Join-Path $stage $name
    if ($allCandidateFiles[$name] -ne $dest -and (Test-Path -LiteralPath $dest)) {
        [IO.File]::Open($dest, 'Open', 'Write', 'None').Dispose()
    }
}

New-Item -ItemType Directory -Force -Path (Join-Path $stage "shaders\examples") | Out-Null
foreach ($name in $baseFiles.Keys) {
    $dest = Join-Path $stage $name
    if ($baseFiles[$name] -ne $dest) {
        Copy-Item -LiteralPath $baseFiles[$name] -Destination $dest -Force
    }
}

# Precompile the shipped HLSL examples to SPIR-V so Vulkan/GL work even without bundling DXC.
foreach ($name in $exampleShaders) {
    $hlslPath = Join-Path $stage "shaders\examples\$name.hlsl"
    $spvPath = Join-Path $stage "shaders\examples\$name.spv"
    & $dxcExe -spirv -fvk-use-dx-layout -T ps_6_0 -E fs_main -Fo $spvPath $hlslPath
    if ($LASTEXITCODE -ne 0) {
        throw "Shader SPIR-V precompilation failed for $name.hlsl (exit code $LASTEXITCODE)"
    }
}

# Precompile the embedded native .kwall texture-shader template so imported packs
# run at full speed on DX12, Vulkan, and GL even when DXC is not bundled.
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

$stageDxcDir = Join-Path $stage "tools\dxc"
$builtWithoutDxc = $false

if (-not $SkipDxcBundle) {
    New-Item -ItemType Directory -Force -Path $stageDxcDir | Out-Null
    foreach ($name in $dxcFiles.Keys) {
        $dest = Join-Path $stage $name
        if ($dxcFiles[$name] -ne $dest) {
            Copy-Item -LiteralPath $dxcFiles[$name] -Destination $dest -Force
        }
    }

    & $InnoCompiler "/DIncludeDxc" $script
    if ($LASTEXITCODE -ne 0) {
        throw "Inno Setup compiler failed with exit code $LASTEXITCODE"
    }

    $sizeWithDxc = (Get-Item -LiteralPath $setupExe).Length
    Write-Host ("KinetikWall-Setup.exe (with DXC bundled): {0:N0} bytes ({1:N2} MiB)" -f $sizeWithDxc, ($sizeWithDxc / 1MB))
    if ($sizeWithDxc -gt $maxSetupBytes) {
        Write-Warning ("Setup with DXC exceeds 13 MiB ({0} > {1} bytes). Rebuilding without bundling dxc.exe/dxcompiler.dll (using precompiled .spv + d3dcompiler_47 fallback)..." -f $sizeWithDxc, $maxSetupBytes)
        $builtWithoutDxc = $true
    }
} else {
    $builtWithoutDxc = $true
}

if ($builtWithoutDxc) {
    if (Test-Path -LiteralPath $stageDxcDir) {
        Remove-Item -LiteralPath $stageDxcDir -Recurse -Force
    }
    & $InnoCompiler $script
    if ($LASTEXITCODE -ne 0) {
        throw "Inno Setup compiler failed with exit code $LASTEXITCODE"
    }
}

$finalSetup = Get-Item -LiteralPath $setupExe
Write-Host ("Final KinetikWall-Setup.exe: {0:N0} bytes ({1:N2} MiB)" -f $finalSetup.Length, ($finalSetup.Length / 1MB))
if ($finalSetup.Length -gt $maxSetupBytes) {
    throw ("KinetikWall-Setup.exe exceeds 13 MiB limit: {0} bytes > {1} bytes" -f $finalSetup.Length, $maxSetupBytes)
}

$finalSetup | Select-Object FullName, Length, LastWriteTime
