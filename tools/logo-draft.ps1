# 图标草案渲染：同一套几何出「应用图标」「托盘亮/暗两版」，供评审。
# 仅用于出效果图，不参与构建。
Add-Type -AssemblyName System.Drawing

function New-Canvas([int]$size, [int]$scale) {
    $s = $size * $scale
    $bmp = New-Object System.Drawing.Bitmap($s, $s, [System.Drawing.Imaging.PixelFormat]::Format32bppArgb)
    $g = [System.Drawing.Graphics]::FromImage($bmp)
    $g.SmoothingMode = [System.Drawing.Drawing2D.SmoothingMode]::AntiAlias
    $g.CompositingQuality = [System.Drawing.Drawing2D.CompositingQuality]::HighQuality
    $g.InterpolationMode = [System.Drawing.Drawing2D.InterpolationMode]::HighQualityBicubic
    $g.Clear([System.Drawing.Color]::Transparent)
    return @($bmp, $g, $s)
}

function New-RoundPath([float]$x, [float]$y, [float]$w, [float]$h, [float]$r) {
    $p = New-Object System.Drawing.Drawing2D.GraphicsPath
    $d = 2 * $r
    $p.AddArc($x, $y, $d, $d, 180, 90)
    $p.AddArc($x + $w - $d, $y, $d, $d, 270, 90)
    $p.AddArc($x + $w - $d, $y + $h - $d, $d, $d, 0, 90)
    $p.AddArc($x, $y + $h - $d, $d, $d, 90, 90)
    $p.CloseFigure()
    return $p
}

# 电源符号：缺口朝上的圆环 + 竖直短棒。返回路径与棒的两端点（按 0~1 归一化坐标）
# 圆心固定在画布正中（0.5）—— 早前细化版用 0.545，符号整体下坠约 3.6%，
# 在自适应图标里环底几乎贴到裁切边，看着"往下掉"。
function Get-PowerGeometry([float]$size, [switch]$Simple) {
    $cx = 0.5 * $size
    if ($Simple) {
        $cy = 0.5 * $size
        $r = 0.256 * $size
        $stroke = 0.128 * $size
        $gap = 112
        $barTop = $cy - $r - 0.028 * $size
        $barBottom = $cy - 0.055 * $size
    } else {
        $cy = 0.5 * $size
        $r = 0.245 * $size
        $stroke = 0.088 * $size
        $gap = 64
        $barTop = $cy - $r - 0.015 * $size
        $barBottom = $cy - 0.03 * $size
    }
    $rect = New-Object System.Drawing.RectangleF(($cx - $r), ($cy - $r), (2 * $r), (2 * $r))
    $ring = New-Object System.Drawing.Drawing2D.GraphicsPath
    # 缺口居中于正上方
    $start = 270 + ($gap / 2)
    $ring.AddArc($rect, $start, (360 - $gap))
    return @{
        Ring     = $ring
        Stroke   = $stroke
        BarFrom  = New-Object System.Drawing.PointF($cx, $barTop)
        BarTo    = New-Object System.Drawing.PointF($cx, $barBottom)
        Center   = New-Object System.Drawing.PointF($cx, $cy)
        Radius   = $r
        Size     = $size
    }
}

function Add-AppTile([System.Drawing.Graphics]$g, [float]$s) {
    $tile = New-RoundPath 0 0 $s $s (0.225 * $s)
    $rect = New-Object System.Drawing.RectangleF(0, 0, $s, $s)
    $grad = New-Object System.Drawing.Drawing2D.LinearGradientBrush(
        $rect,
        [System.Drawing.Color]::FromArgb(255, 10, 21, 36),
        [System.Drawing.Color]::FromArgb(255, 19, 42, 61),
        [System.Drawing.Drawing2D.LinearGradientMode]::ForwardDiagonal)
    $g.FillPath($grad, $tile)
    $grad.Dispose()

    # 中心青辉：以径向渐变模拟，中心偏上
    $glowRect = New-Object System.Drawing.RectangleF((0.08 * $s), (0.05 * $s), (0.84 * $s), (0.9 * $s))
    $glow = New-Object System.Drawing.Drawing2D.GraphicsPath
    $glow.AddEllipse($glowRect)
    $pgb = New-Object System.Drawing.Drawing2D.PathGradientBrush($glow)
    $pgb.CenterColor = [System.Drawing.Color]::FromArgb(78, 62, 217, 232)
    $pgb.SurroundColors = @([System.Drawing.Color]::FromArgb(0, 62, 217, 232))
    $g.FillPath($pgb, $glow)
    $pgb.Dispose(); $glow.Dispose()
    return $tile
}

function Draw-Glyph([System.Drawing.Graphics]$g, [float]$s, [string]$style, [switch]$Simple) {
    $geo = Get-PowerGeometry $s -Simple:$Simple
    $pen = $null
    if ($style -eq 'gradient' -and -not $Simple) {
        $bounds = New-Object System.Drawing.RectangleF(0, 0, $s, $s)
        $brush = New-Object System.Drawing.Drawing2D.LinearGradientBrush(
            $bounds,
            [System.Drawing.Color]::FromArgb(255, 143, 248, 253),
            [System.Drawing.Color]::FromArgb(255, 26, 154, 184),
            [System.Drawing.Drawing2D.LinearGradientMode]::ForwardDiagonal)
        $pen = New-Object System.Drawing.Pen($brush, $geo.Stroke)
        $pen.StartCap = [System.Drawing.Drawing2D.LineCap]::Round
        $pen.EndCap = [System.Drawing.Drawing2D.LineCap]::Round
        $g.DrawPath($pen, $geo.Ring)
        $g.DrawLine($pen, $geo.BarFrom, $geo.BarTo)
        $pen.Dispose(); $brush.Dispose()
    } else {
        $color = if ($style -eq 'dark') {
            [System.Drawing.Color]::FromArgb(255, 11, 22, 38)
        } else {
            [System.Drawing.Color]::FromArgb(255, 240, 250, 255)
        }
        $pen = New-Object System.Drawing.Pen($color, $geo.Stroke)
        $pen.StartCap = [System.Drawing.Drawing2D.LineCap]::Round
        $pen.EndCap = [System.Drawing.Drawing2D.LineCap]::Round
        $g.DrawPath($pen, $geo.Ring)
        $g.DrawLine($pen, $geo.BarFrom, $geo.BarTo)
        $pen.Dispose()
    }
    $geo.Ring.Dispose()
}

function Add-Halo([System.Drawing.Graphics]$g, [float]$s) {
    $geo = Get-PowerGeometry $s
    $c = $geo.Center
    $r = $geo.Radius * 1.42
    $rect = New-Object System.Drawing.RectangleF(($c.X - $r), ($c.Y - $r), (2 * $r), (2 * $r))
    $pen = New-Object System.Drawing.Pen([System.Drawing.Color]::FromArgb(46, 120, 236, 247), (0.012 * $s))
    $g.DrawEllipse($pen, $rect)
    $pen.Dispose()
    $geo.Ring.Dispose()
}

function Save-Downscaled([System.Drawing.Bitmap]$src, [int]$size, [string]$path) {
    $dst = New-Object System.Drawing.Bitmap($size, $size, [System.Drawing.Imaging.PixelFormat]::Format32bppArgb)
    $g2 = [System.Drawing.Graphics]::FromImage($dst)
    $g2.SmoothingMode = [System.Drawing.Drawing2D.SmoothingMode]::AntiAlias
    $g2.InterpolationMode = [System.Drawing.Drawing2D.InterpolationMode]::HighQualityBicubic
    $g2.PixelOffsetMode = [System.Drawing.Drawing2D.PixelOffsetMode]::HighQuality
    $g2.DrawImage($src, (New-Object System.Drawing.Rectangle(0, 0, $size, $size)))
    $g2.Dispose()
    $dst.Save($path, [System.Drawing.Imaging.ImageFormat]::Png)
    $dst.Dispose()
}

# 应用图标（含底色圆角方块）
function New-AppIcon([int]$size, [string]$path) {
    $scale = if ($size -le 32) { 1 } elseif ($size -le 128) { 4 } else { 2 }
    $c = New-Canvas $size $scale
    $bmp = $c[0]; $g = $c[1]; $s = $c[2]
    $tile = Add-AppTile $g $s
    if ($size -ge 48) { Add-Halo $g $s }
    Draw-Glyph $g $s 'gradient' -Simple:($size -le 32)
    $g.Dispose()
    Save-Downscaled $bmp $size $path
    $bmp.Dispose()
}

# 托盘图标（无底色，仅符号）
function New-TrayIcon([int]$size, [string]$style, [string]$path) {
    $scale = if ($size -le 32) { 1 } else { 4 }
    $c = New-Canvas $size $scale
    $bmp = $c[0]; $g = $c[1]; $s = $c[2]
    Draw-Glyph $g $s $style -Simple:($size -le 32)
    $g.Dispose()
    Save-Downscaled $bmp $size $path
    $bmp.Dispose()
}

$root = Split-Path -Parent $PSScriptRoot
$out = Join-Path $root 'docs\ui'
if (-not (Test-Path $out)) { New-Item -ItemType Directory -Path $out | Out-Null }

New-AppIcon 1024 "$out\logo-app-1024.png"
foreach ($n in 256, 216, 192, 144, 128, 96, 92, 72, 64, 48, 32, 24, 16) { New-AppIcon $n "$out\logo-app-$n.png" }
foreach ($n in 32, 24, 20, 16) {
    New-TrayIcon $n 'light' "$out\logo-tray-light-$n.png"
    New-TrayIcon $n 'dark' "$out\logo-tray-dark-$n.png"
}
# 安卓自适应图标用的前景（仅符号、透明底）与背景（满幅渐变）
function New-GlyphOnly([int]$size, [string]$path) {
    $scale = if ($size -le 128) { 4 } else { 2 }
    $c = New-Canvas $size $scale
    $bmp = $c[0]; $g = $c[1]; $s = $c[2]
    Draw-Glyph $g $s 'gradient'
    $g.Dispose()
    Save-Downscaled $bmp $size $path
    $bmp.Dispose()
}

function New-Backdrop([int]$size, [string]$path) {
    $c = New-Canvas $size 1
    $bmp = $c[0]; $g = $c[1]; $s = $c[2]
    $rect = New-Object System.Drawing.RectangleF(0, 0, $s, $s)
    $grad = New-Object System.Drawing.Drawing2D.LinearGradientBrush(
        $rect,
        [System.Drawing.Color]::FromArgb(255, 10, 21, 36),
        [System.Drawing.Color]::FromArgb(255, 19, 42, 61),
        [System.Drawing.Drawing2D.LinearGradientMode]::ForwardDiagonal)
    $g.FillRectangle($grad, $rect)
    $grad.Dispose()
    $glow = New-Object System.Drawing.Drawing2D.GraphicsPath
    $glow.AddEllipse(0.08 * $s, 0.05 * $s, 0.84 * $s, 0.9 * $s)
    $pgb = New-Object System.Drawing.Drawing2D.PathGradientBrush($glow)
    $pgb.CenterColor = [System.Drawing.Color]::FromArgb(78, 62, 217, 232)
    $pgb.SurroundColors = @([System.Drawing.Color]::FromArgb(0, 62, 217, 232))
    $g.FillPath($pgb, $glow)
    $pgb.Dispose(); $glow.Dispose()
    $g.Dispose()
    $bmp.Save($path, [System.Drawing.Imaging.ImageFormat]::Png)
    $bmp.Dispose()
}

foreach ($n in 432, 324, 216, 162, 108) { New-GlyphOnly $n "$out\logo-fg-$n.png" }
New-Backdrop 432 "$out\logo-bg-432.png"

"完成"
Get-ChildItem $out -Filter 'logo-*.png' | Select-Object Name, Length