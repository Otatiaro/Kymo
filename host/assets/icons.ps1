# Kymo's icon at each size it is shown: kymo-small.svg (thick bars) at 16, 24
# and 32 px, kymo.svg (rails, bars, cursor) from 48 px on, each size drawn as
# those SVGs do. Writes icons/<size>.png, the images a Linux desktop installs
# (hicolor) and kymo-ui shows on X11 and macOS, and kymo.ico, the same images
# for Windows: the executable's and the window's.
# Windows only (System.Drawing). Keep the shapes below and the SVGs alike.
Add-Type -AssemblyName System.Drawing

function RoundRect($g, $hex, $x, $y, $w, $h, $r) {
    $brush = New-Object System.Drawing.SolidBrush ([System.Drawing.ColorTranslator]::FromHtml($hex))
    $p = New-Object System.Drawing.Drawing2D.GraphicsPath
    $d = 2 * $r
    $p.AddArc($x, $y, $d, $d, 180, 90)
    $p.AddArc($x + $w - $d, $y, $d, $d, 270, 90)
    $p.AddArc($x + $w - $d, $y + $h - $d, $d, $d, 0, 90)
    $p.AddArc($x, $y + $h - $d, $d, $d, 90, 90)
    $p.CloseFigure()
    $g.FillPath($brush, $p)
}

function Draw([int]$size) {
    $bitmap = New-Object System.Drawing.Bitmap $size, $size
    $g = [System.Drawing.Graphics]::FromImage($bitmap)
    $g.SmoothingMode = 'AntiAlias'
    $g.PixelOffsetMode = 'HighQuality'
    $g.Clear([System.Drawing.Color]::Transparent)
    $g.ScaleTransform($size / 256, $size / 256)
    RoundRect $g '#1d1e23' 0 0 256 256 52
    if ($size -le 32) {
        RoundRect $g '#f0a24a' 28 40 84 48 12
        RoundRect $g '#f0a24a' 176 40 52 48 12
        RoundRect $g '#7cc4fa' 100 104 92 48 12
        RoundRect $g '#c9a6f5' 148 168 80 48 12
        RoundRect $g '#c9a6f5' 28 168 56 48 12
    } else {
        foreach ($y in 62, 110, 158) { RoundRect $g '#2a2c33' 32 $y 192 36 8 }
        RoundRect $g '#f0a24a' 32 62 52 36 8
        RoundRect $g '#f0a24a' 150 62 28 36 8
        RoundRect $g '#7cc4fa' 84 110 66 36 8
        RoundRect $g '#c9a6f5' 178 158 46 36 8
        RoundRect $g '#3fb6c9' 116 40 6 176 3
    }
    $stream = New-Object System.IO.MemoryStream
    $bitmap.Save($stream, [System.Drawing.Imaging.ImageFormat]::Png)
    , $stream.ToArray()
}

$sizes = 16, 24, 32, 48, 64, 128, 256
$images = foreach ($size in $sizes) { , (Draw $size) }
$icons = Join-Path $PSScriptRoot 'icons'
New-Item -ItemType Directory -Force $icons | Out-Null
for ($n = 0; $n -lt $sizes.Count; $n++) {
    [System.IO.File]::WriteAllBytes((Join-Path $icons "$($sizes[$n]).png"), $images[$n])
}
$Out = Join-Path $PSScriptRoot 'kymo.ico'
$file = New-Object System.IO.MemoryStream
$w = New-Object System.IO.BinaryWriter $file
$w.Write([uint16]0); $w.Write([uint16]1); $w.Write([uint16]$sizes.Count)
$offset = 6 + 16 * $sizes.Count
for ($n = 0; $n -lt $sizes.Count; $n++) {
    $side = if ($sizes[$n] -ge 256) { 0 } else { $sizes[$n] }
    $w.Write([byte]$side); $w.Write([byte]$side); $w.Write([byte]0); $w.Write([byte]0)
    $w.Write([uint16]1); $w.Write([uint16]32)
    $w.Write([uint32]$images[$n].Length); $w.Write([uint32]$offset)
    $offset += $images[$n].Length
}
foreach ($image in $images) { $w.Write([byte[]]$image) }
$w.Flush()
[System.IO.File]::WriteAllBytes($Out, $file.ToArray())
"$Out $($file.Length) bytes"
