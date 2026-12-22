# 图标成品导出：把 docs\ui 下的 PNG 草案落成可直接使用的资源。
#
#   windows\assets\nudge.ico          多帧 ICO（16/24/32/48/64/128 用 DIB，256 用 PNG）
#   android ...\res\mipmap-*\ic_launcher.png        各密度启动图标
#   android ...\res\mipmap-*\ic_launcher_round.png  圆形版
#   android ...\res\mipmap-*\ic_launcher_foreground.png  自适应图标前景（仅符号）
#   android ...\res\drawable-nodpi\ic_launcher_background.png  自适应图标背景
#
# 依赖 tools\logo-draft.ps1 先渲染出尺寸齐全的 PNG；本脚本会先跑一遍渲染。
# 用法：pwsh -File .\tools\logo-export.ps1
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Drawing

$root = Split-Path -Parent (Split-Path -Parent $MyInvocation.MyCommand.Path)
$ui = Join-Path $root 'docs\ui'
$res = Join-Path $root 'android\app\src\main\res'

# 1) 先保证 PNG 齐全（三种尺寸都在这里生成）
& (Join-Path $root 'tools\logo-draft.ps1') | Out-Null

# 2) 单帧 DIB：BITMAPINFOHEADER + 自下而上 BGRA + 全零 AND 掩码
function Get-DibFrame([string]$path, [int]$size) {
    $bmp = New-Object System.Drawing.Bitmap($path)
    $rect = New-Object System.Drawing.Rectangle(0, 0, $size, $size)
    $data = $bmp.LockBits($rect, [System.Drawing.Imaging.ImageLockMode]::ReadOnly, [System.Drawing.Imaging.PixelFormat]::Format32bppArgb)
    $stride = $data.Stride
    $buf = New-Object byte[] ($stride * $size)
    [System.Runtime.InteropServices.Marshal]::Copy($data.Scan0, $buf, 0, $buf.Length)
    $bmp.UnlockBits($data)
    $bmp.Dispose()

    $ms = New-Object System.IO.MemoryStream
    $bw = New-Object System.IO.BinaryWriter($ms)
    $bw.Write([int]40)
    $bw.Write([int]$size)
    $bw.Write([int]($size * 2))
    $bw.Write([int16]1)
    $bw.Write([int16]32)
    $bw.Write([int]0)                      # BI_RGB
    $bw.Write([int]($size * $size * 4))
    $bw.Write([int]0); $bw.Write([int]0); $bw.Write([int]0); $bw.Write([int]0)
    for ($y = $size - 1; $y -ge 0; $y--) { $bw.Write($buf, $y * $stride, $size * 4) }
    $maskRow = [int]([math]::Floor(($size + 31) / 32) * 4)
    $bw.Write((New-Object byte[] ($maskRow * $size)))
    $bw.Flush()
    $out = $ms.ToArray()
    $bw.Dispose(); $ms.Dispose()
    return $out
}

# 3) 组装 ICO
function New-IcoFile([int[]]$sizes, [string]$pngPattern, [string]$outPath) {
    $frames = New-Object System.Collections.ArrayList
    foreach ($n in $sizes) {
        $png = $pngPattern.Replace('{n}', "$n")
        if (-not (Test-Path $png)) { throw "缺少图标源：$png" }
        # 全尺寸用 DIB：GDI+（System.Drawing）不认 ICO 里的 PNG 帧，DIB 兼容性最好
        $bytes = [byte[]](Get-DibFrame $png $n)
        [void]$frames.Add([pscustomobject]@{ N = $n; Bytes = $bytes })
    }

    $ms = New-Object System.IO.MemoryStream
    $bw = New-Object System.IO.BinaryWriter($ms)
    $bw.Write([int16]0)
    $bw.Write([int16]1)
    $bw.Write([int16]$frames.Count)
    $offset = 6 + 16 * $frames.Count
    foreach ($f in $frames) {
        $dim = if ($f.N -ge 256) { 0 } else { $f.N }
        $bw.Write([byte]$dim); $bw.Write([byte]$dim)
        $bw.Write([byte]0); $bw.Write([byte]0)
        $bw.Write([int16]1); $bw.Write([int16]32)
        $bw.Write([int]$f.Bytes.Length); $bw.Write([int]$offset)
        $offset += $f.Bytes.Length
    }
    foreach ($f in $frames) { $bw.Write($f.Bytes) }
    $bw.Flush()
    [IO.File]::WriteAllBytes($outPath, $ms.ToArray())
    $bw.Dispose(); $ms.Dispose()
}

$ico = Join-Path $root 'windows\assets\nudge.ico'
$legacy = Join-Path $ui 'nudge-legacy.ico'
if ((Test-Path $ico) -and -not (Test-Path $legacy)) { Copy-Item $ico $legacy }
New-IcoFile @(16, 24, 32, 48, 64, 128, 256) (Join-Path $ui 'logo-app-{n}.png') $ico

# 4) 逐帧回读校验
$check = @()
foreach ($n in 16, 24, 32, 48, 64, 128, 256) {
    $ic = New-Object System.Drawing.Icon($ico, $n, $n)
    $check += "$n→$($ic.Width)"
    $ic.Dispose()
}
"ICO 帧校验：" + ($check -join '  ')

# 5) 安卓资源
$dens = @(
    @{ name = 'mdpi';   icon = 48;  fg = 108 },
    @{ name = 'hdpi';   icon = 72;  fg = 162 },
    @{ name = 'xhdpi';  icon = 96;  fg = 216 },
    @{ name = 'xxhdpi'; icon = 144; fg = 324 },
    @{ name = 'xxxhdpi'; icon = 192; fg = 432 }
)

function Save-Round([string]$src, [string]$dst, [int]$size) {
    $bmp = New-Object System.Drawing.Bitmap($size, $size, [System.Drawing.Imaging.PixelFormat]::Format32bppArgb)
    $g = [System.Drawing.Graphics]::FromImage($bmp)
    $g.SmoothingMode = [System.Drawing.Drawing2D.SmoothingMode]::AntiAlias
    $g.InterpolationMode = [System.Drawing.Drawing2D.InterpolationMode]::HighQualityBicubic
    $clip = New-Object System.Drawing.Drawing2D.GraphicsPath
    $clip.AddEllipse(0, 0, $size, $size)
    $g.SetClip($clip)
    $img = [System.Drawing.Image]::FromFile($src)
    $g.DrawImage($img, (New-Object System.Drawing.RectangleF(0, 0, $size, $size)))
    $img.Dispose()
    $g.ResetClip(); $g.Dispose()
    $bmp.Save($dst, [System.Drawing.Imaging.ImageFormat]::Png)
    $bmp.Dispose()
    $clip.Dispose()
}

foreach ($d in $dens) {
    $dir = Join-Path $res ("mipmap-" + $d.name)
    New-Item -ItemType Directory -Force -Path $dir | Out-Null
    Copy-Item (Join-Path $ui "logo-app-$($d.icon).png") (Join-Path $dir 'ic_launcher.png') -Force
    Save-Round (Join-Path $ui "logo-app-$($d.icon).png") (Join-Path $dir 'ic_launcher_round.png') $d.icon
    Copy-Item (Join-Path $ui "logo-fg-$($d.fg).png") (Join-Path $dir 'ic_launcher_foreground.png') -Force
}

$nodpi = Join-Path $res 'drawable-nodpi'
New-Item -ItemType Directory -Force -Path $nodpi | Out-Null
Copy-Item (Join-Path $ui 'logo-bg-432.png') (Join-Path $nodpi 'ic_launcher_background.png') -Force

$anydpi = Join-Path $res 'mipmap-anydpi-v26'
New-Item -ItemType Directory -Force -Path $anydpi | Out-Null

$adaptive = @'
<?xml version="1.0" encoding="utf-8"?>
<!-- 自适应图标：108dp 画布，符号位于中心安全区内，由系统裁切 -->
<adaptive-icon xmlns:android="http://schemas.android.com/apk/res/android">
    <background android:drawable="@drawable/ic_launcher_background" />
    <foreground android:drawable="@mipmap/ic_launcher_foreground" />
</adaptive-icon>
'@
$utf8 = New-Object System.Text.UTF8Encoding($false)
[IO.File]::WriteAllText((Join-Path $anydpi 'ic_launcher.xml'), $adaptive, $utf8)
[IO.File]::WriteAllText((Join-Path $anydpi 'ic_launcher_round.xml'), $adaptive, $utf8)

"安卓资源：" + (($dens | ForEach-Object { $_.name }) -join ', ') + ' + anydpi-v26'
"ICO：$ico（$([math]::Round((Get-Item $ico).Length / 1KB, 1)) KB）"