# 效果图拼版：把已渲染的图标放进真实场景，供评审。
Add-Type -AssemblyName System.Drawing

$root = Split-Path -Parent $PSScriptRoot
$dir = Join-Path $root 'docs\ui'
$out = $dir

function New-Board([int]$w, [int]$h, [string]$bg) {
    $bmp = New-Object System.Drawing.Bitmap($w, $h, [System.Drawing.Imaging.PixelFormat]::Format32bppArgb)
    $g = [System.Drawing.Graphics]::FromImage($bmp)
    $g.SmoothingMode = [System.Drawing.Drawing2D.SmoothingMode]::AntiAlias
    $g.TextRenderingHint = [System.Drawing.Text.TextRenderingHint]::ClearTypeGridFit
    $g.InterpolationMode = [System.Drawing.Drawing2D.InterpolationMode]::HighQualityBicubic
    $g.Clear([System.Drawing.ColorTranslator]::FromHtml($bg))
    return @($bmp, $g)
}

function Round([System.Drawing.Graphics]$g, [float]$x, [float]$y, [float]$w, [float]$h, [float]$r, $color) {
    $p = New-Object System.Drawing.Drawing2D.GraphicsPath
    $d = 2 * $r
    $p.AddArc($x, $y, $d, $d, 180, 90)
    $p.AddArc($x + $w - $d, $y, $d, $d, 270, 90)
    $p.AddArc($x + $w - $d, $y + $h - $d, $d, $d, 0, 90)
    $p.AddArc($x, $y + $h - $d, $d, $d, 90, 90)
    $p.CloseFigure()
    $b = New-Object System.Drawing.SolidBrush($color)
    $g.FillPath($b, $p)
    $b.Dispose(); $p.Dispose()
}

function Txt([System.Drawing.Graphics]$g, [string]$s, [float]$x, [float]$y, [float]$px, $color, [string]$font = 'Microsoft YaHei UI', [string]$style = 'Regular') {
    $st = [System.Drawing.FontStyle]::$style
    $f = New-Object System.Drawing.Font($font, $px, $st, [System.Drawing.GraphicsUnit]::Pixel)
    $b = New-Object System.Drawing.SolidBrush($color)
    $g.DrawString($s, $f, $b, $x, $y)
    $b.Dispose(); $f.Dispose()
}

function Box([System.Drawing.Graphics]$g, [string]$s, [float]$x, [float]$y, [float]$px, $color) {
    $f = New-Object System.Drawing.Font('Consolas', $px, [System.Drawing.FontStyle]::Regular, [System.Drawing.GraphicsUnit]::Pixel)
    $b = New-Object System.Drawing.SolidBrush($color)
    $g.DrawString($s, $f, $b, $x, $y)
    $b.Dispose(); $f.Dispose()
}

function Icon($g, [int]$size, [float]$x, [float]$y) {
    $img = [System.Drawing.Image]::FromFile("$dir\logo-app-$size.png")
    $g.DrawImage($img, (New-Object System.Drawing.RectangleF($x, $y, $size, $size)))
    $img.Dispose()
}

function TrayIcon($g, [string]$style, [int]$size, [float]$x, [float]$y) {
    $img = [System.Drawing.Image]::FromFile("$dir\logo-tray-$style-$size.png")
    $g.DrawImage($img, (New-Object System.Drawing.RectangleF($x, $y, $size, $size)))
    $img.Dispose()
}

function Magnify($g, [string]$path, [int]$src, [int]$factor, [float]$x, [float]$y) {
    $img = [System.Drawing.Image]::FromFile($path)
    $old = $g.InterpolationMode
    $g.InterpolationMode = [System.Drawing.Drawing2D.InterpolationMode]::NearestNeighbor
    $g.PixelOffsetMode = [System.Drawing.Drawing2D.PixelOffsetMode]::Half
    $g.DrawImage($img, (New-Object System.Drawing.RectangleF($x, $y, ($src * $factor), ($src * $factor))))
    $g.InterpolationMode = $old
    $img.Dispose()
}

# ───────────── 版面一：主图标与尺寸阶梯 ─────────────
$b = New-Board 2200 1240 '#080D16'
$bm = $b[0]; $g = $b[1]

Txt $g '轻唤 Nudge' 90 70 46 ([System.Drawing.Color]::FromArgb(255, 234, 244, 255)) 'Microsoft YaHei UI' 'Bold'
Txt $g '图标方案 · 草案' 90 134 30 ([System.Drawing.Color]::FromArgb(255, 62, 217, 232))
Txt $g '电源符号为载体，圆环上端留缺口、中置短棒；深空蓝黑底 + 青色辉光，与软件现有两套主题同源。' 90 190 24 ([System.Drawing.Color]::FromArgb(255, 122, 140, 166))

$glowPath = New-Object System.Drawing.Drawing2D.GraphicsPath
$glowPath.AddEllipse(120, 300, 620, 620)
$pgb = New-Object System.Drawing.Drawing2D.PathGradientBrush($glowPath)
$pgb.CenterColor = [System.Drawing.Color]::FromArgb(52, 62, 217, 232)
$pgb.SurroundColors = @([System.Drawing.Color]::FromArgb(0, 62, 217, 232))
$g.FillPath($pgb, $glowPath)
$pgb.Dispose(); $glowPath.Dispose()
$hero = [System.Drawing.Image]::FromFile("$dir\logo-app-1024.png")
$g.DrawImage($hero, (New-Object System.Drawing.RectangleF(230, 410, 400, 400)))
$hero.Dispose()
Txt $g '1024 × 1024 主图' 340 830 22 ([System.Drawing.Color]::FromArgb(255, 122, 140, 166))

Round $g 900 280 1210 300 24 ([System.Drawing.Color]::FromArgb(255, 13, 20, 33))
Txt $g '实际尺寸（1:1）' 940 306 22 ([System.Drawing.Color]::FromArgb(255, 143, 160, 189))
$xs = 940
foreach ($n in 256, 128, 64, 48, 32, 24, 16) {
    Icon $g $n $xs (520 - $n)
    Box $g "$n" $xs 548 24 ([System.Drawing.Color]::FromArgb(255, 110, 128, 158))
    $xs += $n + 46
}

Round $g 900 610 1210 300 24 ([System.Drawing.Color]::FromArgb(255, 13, 20, 33))
Txt $g '小尺寸放大 6×（真实像素，未平滑）' 940 636 22 ([System.Drawing.Color]::FromArgb(255, 143, 160, 189))
Magnify $g "$dir\logo-app-32.png" 32 6 960 730
Magnify $g "$dir\logo-app-24.png" 24 6 1200 730
Magnify $g "$dir\logo-app-16.png" 16 6 1380 730
Box $g '32' 960 926 20 ([System.Drawing.Color]::FromArgb(255, 110, 128, 158))
Box $g '24' 1200 926 20 ([System.Drawing.Color]::FromArgb(255, 110, 128, 158))
Box $g '16' 1380 926 20 ([System.Drawing.Color]::FromArgb(255, 110, 128, 158))

Txt $g '托盘（任务栏实景）' 90 950 22 ([System.Drawing.Color]::FromArgb(255, 143, 160, 189))
Round $g 90 990 1000 90 12 ([System.Drawing.Color]::FromArgb(255, 28, 28, 30))
Txt $g '深色任务栏' 118 1016 20 ([System.Drawing.Color]::FromArgb(255, 150, 160, 175))
$xs2 = 300
foreach ($n in 16, 20, 24, 32) { TrayIcon $g 'light' $n $xs2 (1024 - $n / 2); $xs2 += $n + 46 }
Magnify $g "$dir\logo-tray-light-16.png" 16 4 620 1008

Round $g 1130 990 980 90 12 ([System.Drawing.Color]::FromArgb(255, 243, 243, 243))
Txt $g '浅色任务栏' 1158 1016 20 ([System.Drawing.Color]::FromArgb(255, 70, 80, 95))
$xs3 = 1340
foreach ($n in 16, 20, 24, 32) { TrayIcon $g 'dark' $n $xs3 (1024 - $n / 2); $xs3 += $n + 46 }
Magnify $g "$dir\logo-tray-dark-16.png" 16 4 1660 1008

$g.Dispose()
$bm.Save("$out\logo-board-1.png", [System.Drawing.Imaging.ImageFormat]::Png)
$bm.Dispose()

# ───────────── 版面二：手机桌面 / 自适应裁切 / 资源管理器 ─────────────
$b = New-Board 2200 1240 '#080D16'
$bm = $b[0]; $g = $b[1]
Txt $g '图标方案 · 场景验证' 90 70 40 ([System.Drawing.Color]::FromArgb(255, 234, 244, 255)) 'Microsoft YaHei UI' 'Bold'
Txt $g '手机桌面、Android 自适应图标裁切、Windows 资源管理器三处实际观感' 90 130 24 ([System.Drawing.Color]::FromArgb(255, 122, 140, 166))

# 手机桌面：深色壁纸 / 浅色壁纸
$phones = @(
    @{ x = 90;  title = '深色壁纸'; c1 = '#0C1626'; c2 = '#182B41'; cap = [System.Drawing.Color]::FromArgb(255, 200, 214, 236) },
    @{ x = 580; title = '浅色壁纸'; c1 = '#FFFFFF'; c2 = '#EDF1F8'; cap = [System.Drawing.Color]::FromArgb(255, 40, 52, 72) }
)
foreach ($ph in $phones) {
    $x = $ph.x
    $rect = New-Object System.Drawing.RectangleF($x, 210, 440, 560)
    $path = New-Object System.Drawing.Drawing2D.GraphicsPath
    $path.AddArc($rect.X, $rect.Y, 80, 80, 180, 90)
    $path.AddArc($rect.X + $rect.Width - 80, $rect.Y, 80, 80, 270, 90)
    $path.AddArc($rect.X + $rect.Width - 80, $rect.Y + $rect.Height - 80, 80, 80, 0, 90)
    $path.AddArc($rect.X, $rect.Y + $rect.Height - 80, 80, 80, 90, 90)
    $path.CloseFigure()
    $lg = New-Object System.Drawing.Drawing2D.LinearGradientBrush($rect, [System.Drawing.ColorTranslator]::FromHtml($ph.c1), [System.Drawing.ColorTranslator]::FromHtml($ph.c2), 90)
    $g.FillPath($lg, $path)
    $lg.Dispose(); $path.Dispose()

    Txt $g $ph.title ($x + 26) 232 20 ([System.Drawing.Color]::FromArgb(255, 130, 146, 172))
    $iy = 360
    for ($i = 0; $i -lt 4; $i++) {
        $ix = $x + 26 + $i * 100
        if ($i -eq 2) {
            Icon $g 92 $ix $iy
        } else {
            Round $g $ix $iy 92 92 21 ([System.Drawing.Color]::FromArgb(255, 46, 62, 88))
            Round $g ($ix + 26) ($iy + 30) 40 40 10 ([System.Drawing.Color]::FromArgb(255, 66, 84, 114))
        }
    }
    Txt $g '轻唤' ($x + 26 + 2 * 100) ($iy + 100) 18 $ph.cap
}

# Android 自适应图标
Txt $g 'Android 自适应图标' 1130 190 26 ([System.Drawing.Color]::FromArgb(255, 234, 244, 255)) 'Microsoft YaHei UI' 'Bold'
Txt $g '108dp 画布内，符号须落在中心 72dp 安全区；系统会裁成圆形或圆角方形。' 1130 230 20 ([System.Drawing.Color]::FromArgb(255, 122, 140, 166))

# 108 canvas + 安全区虚线
Icon $g 216 1130 290
$penS = New-Object System.Drawing.Pen([System.Drawing.Color]::FromArgb(150, 120, 236, 247), 2)
$penS.DashStyle = [System.Drawing.Drawing2D.DashStyle]::Dash
$g.DrawEllipse($penS, 1130 + 36, 290 + 36, 144, 144)
$penS.Dispose()
Txt $g '108dp 画布（虚线＝安全区）' 1130 520 17 ([System.Drawing.Color]::FromArgb(255, 122, 140, 166))

# 圆形裁切
$clip1 = New-Object System.Drawing.Drawing2D.GraphicsPath
$clip1.AddEllipse(1400, 290, 216, 216)
$g.SetClip($clip1)
Icon $g 216 1400 290
$g.ResetClip()
Txt $g '圆形裁切' 1400 520 18 ([System.Drawing.Color]::FromArgb(255, 122, 140, 166))

# 圆角方形裁切
$clip2 = New-Object System.Drawing.Drawing2D.GraphicsPath
$d = 48
$clip2.AddArc(1670, 290, $d, $d, 180, 90)
$clip2.AddArc(1670 + 216 - $d, 290, $d, $d, 270, 90)
$clip2.AddArc(1670 + 216 - $d, 290 + 216 - $d, $d, $d, 0, 90)
$clip2.AddArc(1670, 290 + 216 - $d, $d, $d, 90, 90)
$clip2.CloseFigure()
$g.SetClip($clip2)
Icon $g 216 1670 290
$g.ResetClip()
Txt $g '圆角方形裁切' 1670 520 18 ([System.Drawing.Color]::FromArgb(255, 122, 140, 166))

# 主屏图标的两种底色对比（浅色壁纸上的观感）
Txt $g '浅色底 1:1 观感' 1930 196 22 ([System.Drawing.Color]::FromArgb(255, 143, 160, 189))
Round $g 1930 232 240 300 18 ([System.Drawing.Color]::FromArgb(255, 240, 244, 250))
Icon $g 92 1954 268
Txt $g '轻唤' 1980 372 20 ([System.Drawing.Color]::FromArgb(255, 40, 52, 72))

# 资源管理器
Round $g 90 780 1560 360 20 ([System.Drawing.Color]::FromArgb(255, 17, 24, 38))
Txt $g 'Windows 资源管理器' 120 806 22 ([System.Drawing.Color]::FromArgb(255, 143, 160, 189))

Icon $g 128 160 880
Txt $g 'Nudge.exe' 172 1020 20 ([System.Drawing.Color]::FromArgb(255, 214, 226, 244))
Txt $g '大图标（256 视图）' 160 1050 17 ([System.Drawing.Color]::FromArgb(255, 110, 128, 158))

Icon $g 64 460 910
Txt $g 'Nudge.exe' 462 1000 17 ([System.Drawing.Color]::FromArgb(255, 214, 226, 244))
Txt $g '中等图标（64）' 462 1030 16 ([System.Drawing.Color]::FromArgb(255, 110, 128, 158))

Icon $g 32 700 930
Txt $g 'Nudge.exe' 742 928 15 ([System.Drawing.Color]::FromArgb(255, 214, 226, 244))
Txt $g '小图标（32）' 742 954 15 ([System.Drawing.Color]::FromArgb(255, 110, 128, 158))

Icon $g 16 1060 938
Txt $g 'Nudge.exe' 1090 928 14 ([System.Drawing.Color]::FromArgb(255, 214, 226, 244))
Txt $g '列表（16）' 1090 950 14 ([System.Drawing.Color]::FromArgb(255, 110, 128, 158))

Txt $g '单个 .ico 内含 16 / 24 / 32 / 48 / 64 / 128 / 256 七个尺寸位图，系统按显示比例自行挑选。' 120 1108 17 ([System.Drawing.Color]::FromArgb(255, 122, 140, 166))

# 现行图标对照
Round $g 1690 780 470 360 20 ([System.Drawing.Color]::FromArgb(255, 17, 24, 38))
Txt $g '现行图标（对照）' 1720 806 22 ([System.Drawing.Color]::FromArgb(255, 143, 160, 189))
$oldIco = Join-Path $root 'windows\assets\nudge.ico'
if (Test-Path $oldIco) {
    $i = New-Object System.Drawing.Icon($oldIco, 128, 128)
    $bmpOld = $i.ToBitmap()
    $g.DrawImage($bmpOld, (New-Object System.Drawing.RectangleF(1720, 880, 128, 128)))
    $bmpOld.Dispose(); $i.Dispose()
    Icon $g 48 1880 920
    Txt $g '无底色方块，符号偏细，任务栏 16px 易糊；' 1720 1040 18 ([System.Drawing.Color]::FromArgb(255, 122, 140, 166))
    Txt $g '且与手机端图标不成套。' 1720 1072 18 ([System.Drawing.Color]::FromArgb(255, 122, 140, 166))
} else {
    Txt $g '未找到原图标' 1720 900 20 ([System.Drawing.Color]::FromArgb(255, 200, 120, 120))
}

$g.Dispose()
$bm.Save("$out\logo-board-2.png", [System.Drawing.Imaging.ImageFormat]::Png)
$bm.Dispose()
"拼版完成"