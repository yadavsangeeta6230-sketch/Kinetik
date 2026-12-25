# Reproducible Android launcher icon generator from assets/brand/m7wall_logo_512.png.
# Run from repo root or platforms/android:
#   powershell -ExecutionPolicy Bypass -File platforms/android/generate_icons.ps1

Set-StrictMode -Version Latest
$ErrorActionPreference = "Stop"

Add-Type -AssemblyName System.Drawing

$scriptDir = Split-Path -Parent $MyInvocation.MyCommand.Path
$repoRoot = Resolve-Path (Join-Path $scriptDir "..\..")
$srcPath = Join-Path $repoRoot "assets\brand\m7wall_logo_512.png"
$resDir = Join-Path $scriptDir "app\src\main\res"
$scratchPreview = Join-Path $scriptDir "icon-preview-circle.png"

if (-not (Test-Path $srcPath)) {
    throw "Source logo missing: $srcPath"
}

$src = [System.Drawing.Bitmap]::new($srcPath)
try {
    # Sample the flat inner background color inside the rounded square frame.
    $bgPixel = $src.GetPixel(256, 62)
    $bgHex = "#{0:X2}{1:X2}{2:X2}" -f $bgPixel.R, $bgPixel.G, $bgPixel.B
    Write-Output "Sampled inner background: $bgHex (R=$($bgPixel.R) G=$($bgPixel.G) B=$($bgPixel.B))"

    # Find the tight bounding box of the M7W glyph strictly inside the dark frame
    # (skip the outer rounded grey border by searching inside x=46..466, y=96..418
    # and requiring bright glyph luminance so zero frame speckles leak in).
    $minX = $src.Width; $minY = $src.Height; $maxX = 0; $maxY = 0
    for ($y = 96; $y -lt 418; $y++) {
        for ($x = 46; $x -lt 466; $x++) {
            $p = $src.GetPixel($x, $y)
            $dr = [Math]::Abs([int]$p.R - [int]$bgPixel.R)
            $dg = [Math]::Abs([int]$p.G - [int]$bgPixel.G)
            $db = [Math]::Abs([int]$p.B - [int]$bgPixel.B)
            if (($dr + $dg + $db) -gt 120 -and $p.A -gt 40) {
                if ($x -lt $minX) { $minX = $x }
                if ($x -gt $maxX) { $maxX = $x }
                if ($y -lt $minY) { $minY = $y }
                if ($y -gt $maxY) { $maxY = $y }
            }
        }
    }
    if ($maxX -le $minX -or $maxY -le $minY) {
        throw "Could not detect M7W glyph bounds"
    }
    $glyphW = $maxX - $minX + 1
    $glyphH = $maxY - $minY + 1
    Write-Output "Glyph bbox: ($minX, $minY) -> ($maxX, $maxY) [${glyphW}x${glyphH}]"

    # Copy glyph onto transparent bitmap, removing the flat dark inner background via soft alpha keying.
    $glyphBmp = [System.Drawing.Bitmap]::new($glyphW, $glyphH, [System.Drawing.Imaging.PixelFormat]::Format32bppArgb)
    for ($y = 0; $y -lt $glyphH; $y++) {
        for ($x = 0; $x -lt $glyphW; $x++) {
            $p = $src.GetPixel($minX + $x, $minY + $y)
            $dist = [Math]::Sqrt(
                [Math]::Pow([int]$p.R - [int]$bgPixel.R, 2) +
                [Math]::Pow([int]$p.G - [int]$bgPixel.G, 2) +
                [Math]::Pow([int]$p.B - [int]$bgPixel.B, 2)
            )
            if ($dist -lt 18) {
                $glyphBmp.SetPixel($x, $y, [System.Drawing.Color]::FromArgb(0, 0, 0, 0))
            } elseif ($dist -lt 55) {
                # Smooth anti-aliased edge transition.
                $alpha = [int](($dist - 18) / (55 - 18) * 255)
                $alpha = [Math]::Min(255, [Math]::Max(0, $alpha))
                $glyphBmp.SetPixel($x, $y, [System.Drawing.Color]::FromArgb($alpha, $p.R, $p.G, $p.B))
            } else {
                $glyphBmp.SetPixel($x, $y, [System.Drawing.Color]::FromArgb($p.A, $p.R, $p.G, $p.B))
            }
        }
    }

    function Configure-Graphics($g) {
        $g.SmoothingMode = [System.Drawing.Drawing2D.SmoothingMode]::HighQuality
        $g.InterpolationMode = [System.Drawing.Drawing2D.InterpolationMode]::HighQualityBicubic
        $g.PixelOffsetMode = [System.Drawing.Drawing2D.PixelOffsetMode]::HighQuality
        $g.CompositingQuality = [System.Drawing.Drawing2D.CompositingQuality]::HighQuality
    }

    function Draw-CenteredGlyph($g, [int]$canvasSize, [double]$safeFraction) {
        $maxSide = $canvasSize * $safeFraction
        $scale = [Math]::Min($maxSide / $glyphW, $maxSide / $glyphH)
        $drawW = [single]($glyphW * $scale)
        $drawH = [single]($glyphH * $scale)
        $dx = [single](($canvasSize - $drawW) / 2.0)
        $dy = [single](($canvasSize - $drawH) / 2.0)
        $g.DrawImage($glyphBmp, $dx, $dy, $drawW, $drawH)
    }

    $densities = @(
        @{ Name = "mdpi";    Fg = 108; Legacy = 48  }
        @{ Name = "hdpi";    Fg = 162; Legacy = 72  }
        @{ Name = "xhdpi";   Fg = 216; Legacy = 96  }
        @{ Name = "xxhdpi";  Fg = 324; Legacy = 144 }
        @{ Name = "xxxhdpi"; Fg = 432; Legacy = 192 }
    )

    $bgColor = [System.Drawing.Color]::FromArgb(255, $bgPixel.R, $bgPixel.G, $bgPixel.B)
    $ringColor = [System.Drawing.Color]::FromArgb(255, 58, 56, 74)

    foreach ($d in $densities) {
        $outDir = Join-Path $resDir ("mipmap-" + $d.Name)
        New-Item -ItemType Directory -Force -Path $outDir | Out-Null

        # 1. Adaptive foreground (transparent, glyph cleanly inside 45% for generous circle/squircle padding).
        $fg = [System.Drawing.Bitmap]::new($d.Fg, $d.Fg, [System.Drawing.Imaging.PixelFormat]::Format32bppArgb)
        $g = [System.Drawing.Graphics]::FromImage($fg)
        Configure-Graphics $g
        $g.Clear([System.Drawing.Color]::Transparent)
        Draw-CenteredGlyph $g $d.Fg 0.45
        $g.Dispose()
        $fg.Save((Join-Path $outDir "ic_launcher_foreground.png"), [System.Drawing.Imaging.ImageFormat]::Png)
        $fg.Dispose()

        # 2. Legacy square/rounded icon (clean dark bg + subtle ring + centered glyph at 72%).
        $sq = [System.Drawing.Bitmap]::new($d.Legacy, $d.Legacy, [System.Drawing.Imaging.PixelFormat]::Format32bppArgb)
        $g = [System.Drawing.Graphics]::FromImage($sq)
        Configure-Graphics $g
        $g.Clear([System.Drawing.Color]::Transparent)
        $pad = [single]($d.Legacy * 0.04)
        $inner = [single]($d.Legacy - 2 * $pad)
        $rad = [single]($inner * 0.22)
        $path = [System.Drawing.Drawing2D.GraphicsPath]::new()
        $path.AddArc($pad, $pad, $rad * 2, $rad * 2, 180, 90)
        $path.AddArc($pad + $inner - $rad * 2, $pad, $rad * 2, $rad * 2, 270, 90)
        $path.AddArc($pad + $inner - $rad * 2, $pad + $inner - $rad * 2, $rad * 2, $rad * 2, 0, 90)
        $path.AddArc($pad, $pad + $inner - $rad * 2, $rad * 2, $rad * 2, 90, 90)
        $path.CloseFigure()
        $brush = [System.Drawing.SolidBrush]::new($bgColor)
        $g.FillPath($brush, $path)
        $brush.Dispose()
        $penW = [Math]::Max(1.0, $d.Legacy * 0.03)
        $pen = [System.Drawing.Pen]::new($ringColor, [single]$penW)
        $g.DrawPath($pen, $path)
        $pen.Dispose()
        $path.Dispose()
        Draw-CenteredGlyph $g $d.Legacy 0.64
        $g.Dispose()
        $sq.Save((Join-Path $outDir "ic_launcher.png"), [System.Drawing.Imaging.ImageFormat]::Png)
        $sq.Dispose()

        # 3. Legacy round icon (crisp circle + subtle ring + centered glyph at 60%).
        $rd = [System.Drawing.Bitmap]::new($d.Legacy, $d.Legacy, [System.Drawing.Imaging.PixelFormat]::Format32bppArgb)
        $g = [System.Drawing.Graphics]::FromImage($rd)
        Configure-Graphics $g
        $g.Clear([System.Drawing.Color]::Transparent)
        $pad = [single]($d.Legacy * 0.04)
        $inner = [single]($d.Legacy - 2 * $pad)
        $brush = [System.Drawing.SolidBrush]::new($bgColor)
        $g.FillEllipse($brush, $pad, $pad, $inner, $inner)
        $brush.Dispose()
        $penW = [Math]::Max(1.0, $d.Legacy * 0.03)
        $pen = [System.Drawing.Pen]::new($ringColor, [single]$penW)
        $g.DrawEllipse($pen, $pad, $pad, $inner, $inner)
        $pen.Dispose()
        Draw-CenteredGlyph $g $d.Legacy 0.60
        $g.Dispose()
        $rd.Save((Join-Path $outDir "ic_launcher_round.png"), [System.Drawing.Imaging.ImageFormat]::Png)
        $rd.Dispose()
    }

    # 4. Crisp header logo inside the app (matches Windows brand mark).
    $headerDir = Join-Path $resDir "drawable-nodpi"
    New-Item -ItemType Directory -Force -Path $headerDir | Out-Null
    Copy-Item -Force $srcPath (Join-Path $headerDir "ic_brand_logo.png")

    # 5. Temporary verification preview simulating an Android adaptive circle mask (66/108).
    $prevSize = 432
    $prev = [System.Drawing.Bitmap]::new($prevSize, $prevSize, [System.Drawing.Imaging.PixelFormat]::Format32bppArgb)
    $g = [System.Drawing.Graphics]::FromImage($prev)
    Configure-Graphics $g
    $g.Clear([System.Drawing.Color]::Transparent)
    $maskR = [single]($prevSize * (66.0 / 108.0))
    $maskOff = [single](($prevSize - $maskR) / 2.0)
    $clipPath = [System.Drawing.Drawing2D.GraphicsPath]::new()
    $clipPath.AddEllipse($maskOff, $maskOff, $maskR, $maskR)
    $g.SetClip($clipPath)
    $brush = [System.Drawing.SolidBrush]::new($bgColor)
    $g.FillRectangle($brush, 0, 0, $prevSize, $prevSize)
    $brush.Dispose()
    Draw-CenteredGlyph $g $prevSize 0.45
    $g.ResetClip()
    $clipPath.Dispose()
    $g.Dispose()
    $prev.Save($scratchPreview, [System.Drawing.Imaging.ImageFormat]::Png)
    $prev.Dispose()

    $glyphBmp.Dispose()
    Write-Output "Generated all Android icons successfully. Use m7_icon_bg=$bgHex"
} finally {
    $src.Dispose()
}
