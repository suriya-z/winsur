# Draws the Winsur mark (a monoline W of two mitred zig-zag strokes) on a dark tile and writes
# every icon file the app and README use. The geometry is in a 100-unit box, mark width 100,
# centred on (0, 0); every diagonal runs at one angle (slope 2.1).
Add-Type -AssemblyName System.Drawing
$root = Resolve-Path (Join-Path $PSScriptRoot "..")
$assetsDir = Join-Path $root "assets\icons"
$buildDir = Join-Path $root "build"
New-Item -ItemType Directory -Force -Path $assetsDir | Out-Null
New-Item -ItemType Directory -Force -Path $buildDir | Out-Null

$strokeA = @(@(-5.666, -30.325), @(-18.355, -3.678), @(-31.294, -30.85), @(-47.789, -30.85),
    @(-19.44, 28.682), @(2.262, -16.891), @(9.777, -1.108))
$strokeB = @(@(-0.666, 4.821), @(6.979, 20.876), @(31.611, -30.85), @(47.789, -30.85),
    @(18.028, 31.646))
$strokeW = 2.793

function Make-WinsurBitmap([int]$size) {
    $bmp = New-Object System.Drawing.Bitmap($size, $size, [System.Drawing.Imaging.PixelFormat]::Format32bppArgb)
    $g = [System.Drawing.Graphics]::FromImage($bmp)
    $g.SmoothingMode = [System.Drawing.Drawing2D.SmoothingMode]::AntiAlias
    $g.PixelOffsetMode = [System.Drawing.Drawing2D.PixelOffsetMode]::HighQuality
    $g.Clear([System.Drawing.Color]::Transparent)

    # Tile: the notch panel's near-black, with a faint edge so it holds on a dark taskbar.
    $r = [float]($size * 0.225)
    $d = $r * 2
    $e = [float]0.5
    $s = [float]($size - 1)
    $tile = New-Object System.Drawing.Drawing2D.GraphicsPath
    $tile.AddArc($e, $e, $d, $d, 180, 90)
    $tile.AddArc($s - $d + $e, $e, $d, $d, 270, 90)
    $tile.AddArc($s - $d + $e, $s - $d + $e, $d, $d, 0, 90)
    $tile.AddArc($e, $s - $d + $e, $d, $d, 90, 90)
    $tile.CloseFigure()
    $fill = New-Object System.Drawing.SolidBrush([System.Drawing.Color]::FromArgb(255, 10, 10, 10))
    $g.FillPath($fill, $tile)
    if ($size -ge 24) {
        $edge = New-Object System.Drawing.Pen([System.Drawing.Color]::FromArgb(36, 255, 255, 255), 1.0)
        $g.DrawPath($edge, $tile)
        $edge.Dispose()
    }

    # Mark: larger and with a thicker stroke at small sizes, so it stays legible.
    $markW = if ($size -le 32) { $size * 0.78 } elseif ($size -le 64) { $size * 0.7 } else { $size * 0.64 }
    $k = $markW / 100.0
    $minPen = if ($size -le 24) { 1.3 } else { 1.6 }
    $penW = [Math]::Max($strokeW * $k, $minPen)
    $pen = New-Object System.Drawing.Pen([System.Drawing.Color]::FromArgb(255, 255, 255, 255), [float]$penW)
    $pen.LineJoin = [System.Drawing.Drawing2D.LineJoin]::Miter
    $pen.MiterLimit = 12
    $pen.StartCap = [System.Drawing.Drawing2D.LineCap]::Flat
    $pen.EndCap = [System.Drawing.Drawing2D.LineCap]::Flat
    $c = $size / 2.0
    foreach ($stroke in @($strokeA, $strokeB)) {
        $pts = foreach ($p in $stroke) { New-Object System.Drawing.PointF([float]($c + $p[0] * $k), [float]($c + $p[1] * $k)) }
        $g.DrawLines($pen, [System.Drawing.PointF[]]$pts)
    }

    $pen.Dispose()
    $fill.Dispose()
    $tile.Dispose()
    $g.Dispose()
    return $bmp
}

foreach ($entry in @(
    @{ Name = "32x32.png"; Size = 32 },
    @{ Name = "128x128.png"; Size = 128 },
    @{ Name = "128x128@2x.png"; Size = 256 },
    @{ Name = "icon.png"; Size = 256 }
)) {
    $b = Make-WinsurBitmap $entry.Size
    $p = Join-Path $assetsDir $entry.Name
    $b.Save($p, [System.Drawing.Imaging.ImageFormat]::Png)
    $b.Dispose()
}

$bBuild = Make-WinsurBitmap 256
$outPng = Join-Path $buildDir "icon.png"
$bBuild.Save($outPng, [System.Drawing.Imaging.ImageFormat]::Png)
$bBuild.Dispose()

# Every size Windows asks for: tray and title bar at 100-200% scale, Explorer, Start.
$icoSizes = @(16, 20, 24, 32, 40, 48, 64, 256)
$pngBlobs = @()
foreach ($sz in $icoSizes) {
    $b = Make-WinsurBitmap $sz
    $ms = New-Object System.IO.MemoryStream
    $b.Save($ms, [System.Drawing.Imaging.ImageFormat]::Png)
    $pngBlobs += ,($ms.ToArray())
    $ms.Dispose()
    $b.Dispose()
}

foreach ($icoPath in @((Join-Path $assetsDir "icon.ico"), (Join-Path $buildDir "icon.ico"))) {
    $fs = [System.IO.File]::Open($icoPath, [System.IO.FileMode]::Create)
    $bw = New-Object System.IO.BinaryWriter($fs)
    $bw.Write([uint16]0)
    $bw.Write([uint16]1)
    $bw.Write([uint16]$icoSizes.Count)
    $offset = 6 + (16 * $icoSizes.Count)
    for ($i = 0; $i -lt $icoSizes.Count; $i++) {
        $sz = $icoSizes[$i]
        $blob = $pngBlobs[$i]
        $wByte = if ($sz -ge 256) { [byte]0 } else { [byte]$sz }
        $bw.Write($wByte)
        $bw.Write($wByte)
        $bw.Write([byte]0)
        $bw.Write([byte]0)
        $bw.Write([uint16]1)
        $bw.Write([uint16]32)
        $bw.Write([uint32]$blob.Length)
        $bw.Write([uint32]$offset)
        $offset += $blob.Length
    }
    for ($i = 0; $i -lt $icoSizes.Count; $i++) {
        $bw.Write($pngBlobs[$i])
    }
    $bw.Flush()
    $bw.Close()
    $fs.Close()
}
Write-Host "Wrote $outPng and icons"
