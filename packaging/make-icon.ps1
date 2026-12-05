# Renders the app icon (a 3-key pad with a knob) to assets/icon.ico and a
# raw 64x64 RGBA copy for the window icon. Rerun after changing the design.
Add-Type -AssemblyName System.Drawing
$root = Split-Path $PSScriptRoot

function Render([int]$size) {
    $bmp = New-Object System.Drawing.Bitmap $size, $size, ([System.Drawing.Imaging.PixelFormat]::Format32bppArgb)
    $g = [System.Drawing.Graphics]::FromImage($bmp)
    $g.SmoothingMode = 'AntiAlias'
    $s = $size / 256.0
    function RoundRect($x, $y, $w, $h, $r) {
        $p = New-Object System.Drawing.Drawing2D.GraphicsPath
        $p.AddArc($x, $y, 2*$r, 2*$r, 180, 90); $p.AddArc($x+$w-2*$r, $y, 2*$r, 2*$r, 270, 90)
        $p.AddArc($x+$w-2*$r, $y+$h-2*$r, 2*$r, 2*$r, 0, 90); $p.AddArc($x, $y+$h-2*$r, 2*$r, 2*$r, 90, 90)
        $p.CloseFigure(); $p
    }
    $bg = New-Object System.Drawing.Drawing2D.LinearGradientBrush (New-Object System.Drawing.PointF 0,0), (New-Object System.Drawing.PointF 0,($size)), ([System.Drawing.Color]::FromArgb(255,44,48,56)), ([System.Drawing.Color]::FromArgb(255,22,24,28))
    $g.FillPath($bg, (RoundRect (8*$s) (40*$s) (240*$s) (176*$s) (36*$s)))
    $key = New-Object System.Drawing.SolidBrush ([System.Drawing.Color]::FromArgb(255,235,238,242))
    $accent = New-Object System.Drawing.SolidBrush ([System.Drawing.Color]::FromArgb(255,64,156,255))
    foreach ($i in 0..2) {
        $brush = if ($i -eq 1) { $accent } else { $key }
        $g.FillPath($brush, (RoundRect ((26 + $i*52)*$s) (98*$s) (44*$s) (60*$s) (10*$s)))
    }
    $g.FillEllipse($key, 186*$s - 44*$s, 128*$s - 44*$s, 88*$s, 88*$s)
    $g.FillEllipse($bg, 186*$s - 18*$s, 128*$s - 18*$s, 36*$s, 36*$s)
    $g.Dispose(); $bmp
}

$entries = foreach ($size in 16, 24, 32, 48, 64, 256) {
    $ms = New-Object System.IO.MemoryStream
    (Render $size).Save($ms, [System.Drawing.Imaging.ImageFormat]::Png)
    [pscustomobject]@{ Size = $size; Bytes = $ms.ToArray() }
}
$out = New-Object System.IO.MemoryStream
$w = New-Object System.IO.BinaryWriter $out
$w.Write([uint16]0); $w.Write([uint16]1); $w.Write([uint16]$entries.Count)
$offset = 6 + 16 * $entries.Count
foreach ($e in $entries) {
    $dim = if ($e.Size -ge 256) { 0 } else { $e.Size }
    $w.Write([byte]$dim); $w.Write([byte]$dim); $w.Write([byte]0); $w.Write([byte]0)
    $w.Write([uint16]1); $w.Write([uint16]32); $w.Write([uint32]$e.Bytes.Length); $w.Write([uint32]$offset)
    $offset += $e.Bytes.Length
}
foreach ($e in $entries) { $w.Write($e.Bytes) }
[System.IO.File]::WriteAllBytes("$root\assets\icon.ico", $out.ToArray())

$bmp = Render 64
$rgba = New-Object byte[] (64 * 64 * 4)
for ($y = 0; $y -lt 64; $y++) { for ($x = 0; $x -lt 64; $x++) {
    $c = $bmp.GetPixel($x, $y); $i = ($y * 64 + $x) * 4
    $rgba[$i] = $c.R; $rgba[$i+1] = $c.G; $rgba[$i+2] = $c.B; $rgba[$i+3] = $c.A
} }
[System.IO.File]::WriteAllBytes("$root\assets\icon-64.rgba", $rgba)
$bmp.Save("$root\assets\icon.png", [System.Drawing.Imaging.ImageFormat]::Png)
"icon written"
