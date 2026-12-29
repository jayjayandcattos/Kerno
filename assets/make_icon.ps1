param([string]$OutDir)
# Draws the Kerno mark: a rounded square with a blue->indigo gradient and a white gauge ring.
Add-Type -AssemblyName System.Drawing
New-Item -ItemType Directory -Force $OutDir | Out-Null

function New-Mark([int]$s) {
  $bmp = New-Object Drawing.Bitmap $s, $s, ([Drawing.Imaging.PixelFormat]::Format32bppArgb)
  $g = [Drawing.Graphics]::FromImage($bmp)
  $g.SmoothingMode = 'AntiAlias'; $g.PixelOffsetMode = 'HighQuality'; $g.Clear([Drawing.Color]::Transparent)
  $pad = [Math]::Max(0.5, $s * 0.04); $w = $s - 2 * $pad; $r = $w * 0.235
  $path = New-Object Drawing.Drawing2D.GraphicsPath
  $d = 2 * $r
  $path.AddArc($pad, $pad, $d, $d, 180, 90); $path.AddArc($pad + $w - $d, $pad, $d, $d, 270, 90)
  $path.AddArc($pad + $w - $d, $pad + $w - $d, $d, $d, 0, 90); $path.AddArc($pad, $pad + $w - $d, $d, $d, 90, 90)
  $path.CloseFigure()
  $grad = New-Object Drawing.Drawing2D.LinearGradientBrush (New-Object Drawing.PointF 0, 0), (New-Object Drawing.PointF $s, $s), ([Drawing.Color]::FromArgb(255, 10, 132, 255)), ([Drawing.Color]::FromArgb(255, 94, 92, 230))
  $g.FillPath($grad, $path)
  # Gauge: faint full track + bright 3/4 arc with round caps.
  $stroke = [Math]::Max(1.6, $s * 0.105)
  $ring = $s * 0.52; $o = ($s - $ring) / 2
  $track = New-Object Drawing.Pen ([Drawing.Color]::FromArgb(70, 255, 255, 255)), $stroke
  $g.DrawEllipse($track, $o, $o, $ring, $ring)
  $pen = New-Object Drawing.Pen ([Drawing.Color]::White), $stroke
  $pen.StartCap = 'Round'; $pen.EndCap = 'Round'
  $g.DrawArc($pen, $o, $o, $ring, $ring, -90, 270)
  # Centre dot.
  $dot = $s * 0.11; $g.FillEllipse([Drawing.Brushes]::White, ($s - $dot) / 2, ($s - $dot) / 2, $dot, $dot)
  $g.Dispose(); return $bmp
}

$sizes = 16, 20, 24, 32, 40, 48, 64, 128, 256
$pngs = foreach ($s in $sizes) { $b = New-Mark $s; $ms = New-Object IO.MemoryStream; $b.Save($ms, [Drawing.Imaging.ImageFormat]::Png); if ($s -eq 256) { $b.Save("$OutDir\kerno.png", [Drawing.Imaging.ImageFormat]::Png) }; $b.Dispose(); , $ms.ToArray() }

# ICO with PNG-compressed entries (supported since Windows Vista).
$fs = [IO.File]::Create("$OutDir\kerno.ico"); $bw = New-Object IO.BinaryWriter $fs
$bw.Write([UInt16]0); $bw.Write([UInt16]1); $bw.Write([UInt16]$sizes.Count)
$offset = 6 + 16 * $sizes.Count
for ($i = 0; $i -lt $sizes.Count; $i++) {
  $s = $sizes[$i]; $dim = if ($s -ge 256) { 0 } else { $s }
  $bw.Write([byte]$dim); $bw.Write([byte]$dim); $bw.Write([byte]0); $bw.Write([byte]0)
  $bw.Write([UInt16]1); $bw.Write([UInt16]32); $bw.Write([UInt32]$pngs[$i].Length); $bw.Write([UInt32]$offset)
  $offset += $pngs[$i].Length
}
foreach ($p in $pngs) { $bw.Write($p) }
$bw.Close()

# Raw RGBA (unpremultiplied) 128x128 for the window icon and sidebar logo: no image decoder needed in the app.
$b = New-Mark 128; $raw = New-Object byte[] (128 * 128 * 4); $k = 0
for ($y = 0; $y -lt 128; $y++) { for ($x = 0; $x -lt 128; $x++) { $c = $b.GetPixel($x, $y); $raw[$k] = $c.R; $raw[$k+1] = $c.G; $raw[$k+2] = $c.B; $raw[$k+3] = $c.A; $k += 4 } }
[IO.File]::WriteAllBytes("$OutDir\kerno-128.rgba", $raw); $b.Dispose()
Get-ChildItem $OutDir | Select-Object Name, Length
