<#
.SYNOPSIS
  Draws the app icon: a small treemap of four rounded tiles on a dark rounded square, in the
  Vivid tile colours. Writes assets\icon.png (256 px) and assets\icon.ico (16 to 256 px).
  Run again after changing the design; the outputs are committed.
#>
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Drawing
$root = Split-Path -Parent $PSScriptRoot
$assets = Join-Path $root 'assets'
New-Item -ItemType Directory -Force $assets | Out-Null

function New-RoundRect([single]$x, [single]$y, [single]$w, [single]$h, [single]$r) {
    $p = New-Object System.Drawing.Drawing2D.GraphicsPath
    $d = [Math]::Min($r * 2, [Math]::Min($w, $h))
    $p.AddArc($x, $y, $d, $d, 180, 90)
    $p.AddArc($x + $w - $d, $y, $d, $d, 270, 90)
    $p.AddArc($x + $w - $d, $y + $h - $d, $d, $d, 0, 90)
    $p.AddArc($x, $y + $h - $d, $d, $d, 90, 90)
    $p.CloseFigure()
    $p
}

function New-Icon([int]$size) {
    $bmp = New-Object System.Drawing.Bitmap $size, $size, ([System.Drawing.Imaging.PixelFormat]::Format32bppArgb)
    $g = [System.Drawing.Graphics]::FromImage($bmp)
    $g.SmoothingMode = 'AntiAlias'
    $g.Clear([System.Drawing.Color]::Transparent)
    $s = $size / 256.0
    # Background: a dark rounded square.
    $bg = New-RoundRect (8 * $s) (8 * $s) (240 * $s) (240 * $s) (52 * $s)
    $g.FillPath((New-Object System.Drawing.SolidBrush ([System.Drawing.Color]::FromArgb(255, 0x1B, 0x23, 0x33))), $bg)
    # Tiles: (x, y, w, h, colour) on a 256 grid. Gaps widen at small sizes so they stay visible.
    $gap = [Math]::Max(10 * $s, 1.5)
    $x0 = 36 * $s; $y0 = 36 * $s; $w = 184 * $s; $h = 184 * $s
    $leftW = $w * 0.56
    $rightX = $x0 + $leftW + $gap; $rightW = $w - $leftW - $gap
    $topH = $h * 0.58
    $botY = $y0 + $topH + $gap; $botH = $h - $topH - $gap
    $halfW = ($rightW - $gap) * 0.55
    $tiles = @(
        @($x0, $y0, $leftW, $h, 0x4C8DF6),                                  # blue
        @($rightX, $y0, $rightW, $topH, 0xF59E3B),                          # orange
        @($rightX, $botY, $halfW, $botH, 0x34C38F),                         # green
        @(($rightX + $halfW + $gap), $botY, ($rightW - $halfW - $gap), $botH, 0xE9578B)  # pink
    )
    $radius = [Math]::Max(14 * $s, 1)
    foreach ($t in $tiles) {
        $c = [System.Drawing.Color]::FromArgb(255, ($t[4] -shr 16) -band 255, ($t[4] -shr 8) -band 255, $t[4] -band 255)
        $r = [Math]::Min($radius, [Math]::Min($t[2], $t[3]) * 0.2)
        $g.FillPath((New-Object System.Drawing.SolidBrush $c), (New-RoundRect $t[0] $t[1] $t[2] $t[3] $r))
    }
    $g.Dispose()
    $bmp
}

function Get-PngBytes($bmp) {
    $ms = New-Object System.IO.MemoryStream
    $bmp.Save($ms, [System.Drawing.Imaging.ImageFormat]::Png)
    $ms.ToArray()
}

$big = New-Icon 256
$big.Save((Join-Path $assets 'icon.png'), [System.Drawing.Imaging.ImageFormat]::Png)

# A 32-bit DIB icon image: BITMAPINFOHEADER, bottom-up BGRA rows, then an all-zero AND mask.
function Get-DibBytes($bmp) {
    $n = $bmp.Width
    $ms = New-Object System.IO.MemoryStream
    $bw = New-Object System.IO.BinaryWriter $ms
    $bw.Write([uint32]40); $bw.Write([int32]$n); $bw.Write([int32]($n * 2))
    $bw.Write([uint16]1); $bw.Write([uint16]32); $bw.Write([uint32]0)
    $maskStride = [int]([Math]::Ceiling($n / 32.0) * 4)
    $bw.Write([uint32]($n * $n * 4 + $maskStride * $n))
    $bw.Write([int32]0); $bw.Write([int32]0); $bw.Write([uint32]0); $bw.Write([uint32]0)
    for ($y = $n - 1; $y -ge 0; $y--) {
        for ($x = 0; $x -lt $n; $x++) {
            $c = $bmp.GetPixel($x, $y)
            $bw.Write([byte]$c.B); $bw.Write([byte]$c.G); $bw.Write([byte]$c.R); $bw.Write([byte]$c.A)
        }
    }
    $bw.Write((New-Object byte[] ($maskStride * $n)))
    $bw.Flush()
    $ms.ToArray()
}

# .ico: classic 32-bit images up to 128 px, which every reader handles, and PNG at 256 px.
$sizes = 16, 20, 24, 32, 40, 48, 64, 128, 256
$images = New-Object 'System.Collections.Generic.List[byte[]]'
foreach ($n in $sizes) {
    $bmp = New-Icon $n
    if ($n -ge 256) { $images.Add([byte[]](Get-PngBytes $bmp)) } else { $images.Add([byte[]](Get-DibBytes $bmp)) }
}
$out = New-Object System.IO.MemoryStream
$w = New-Object System.IO.BinaryWriter $out
$w.Write([uint16]0); $w.Write([uint16]1); $w.Write([uint16]$sizes.Count)
$offset = 6 + 16 * $sizes.Count
for ($i = 0; $i -lt $sizes.Count; $i++) {
    $n = $sizes[$i]; $len = $images[$i].Length
    $w.Write([byte]($n % 256)); $w.Write([byte]($n % 256)); $w.Write([byte]0); $w.Write([byte]0)
    $w.Write([uint16]1); $w.Write([uint16]32); $w.Write([uint32]$len); $w.Write([uint32]$offset)
    $offset += $len
}
foreach ($img in $images) { $w.Write($img) }
$w.Flush()
[System.IO.File]::WriteAllBytes((Join-Path $assets 'icon.ico'), $out.ToArray())
Write-Host "Wrote assets\icon.png and assets\icon.ico"
