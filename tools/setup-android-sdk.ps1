# 下载并解压构建安卓端所需的最小 SDK（仅需 aapt2 / d8 / zipalign / apksigner / android.jar）
#
# 不安装 Android Studio、Gradle 与模拟器：约 120 MB，通常十余秒至一分钟。
# 下载到 %LOCALAPPDATA%\nudge-toolchain\android-sdk。
#
# 用法：pwsh -File .\tools\setup-android-sdk.ps1

$ErrorActionPreference = 'Stop'
$tc = Join-Path $env:LOCALAPPDATA 'nudge-toolchain'
$dl = Join-Path $tc 'android-sdk'
New-Item -ItemType Directory -Force -Path $dl | Out-Null

$pkgs = @(
    @{ name = 'build-tools'; url = 'https://dl.google.com/android/repository/build-tools_r35_windows.zip'; dir = 'bt' },
    @{ name = 'platform-35'; url = 'https://dl.google.com/android/repository/platform-35_r02.zip';       dir = 'plat' }
)

foreach ($p in $pkgs) {
    $zip = Join-Path $dl "$($p.name).zip"
    $target = Join-Path $dl $p.dir
    if ((Test-Path (Join-Path $target '*'))) {
        Write-Host "[$($p.name)] 已存在，跳过" -ForegroundColor DarkGray
        continue
    }
    Write-Host "[$($p.name)] 下载 $($p.url)" -ForegroundColor Cyan
    & curl.exe -s --max-time 600 -o $zip $p.url
    if ($LASTEXITCODE -ne 0) { throw "下载失败：$($p.url)" }
    Write-Host ("            {0:N1} MB，解压…" -f ((Get-Item $zip).Length / 1MB))
    Expand-Archive -LiteralPath $zip -DestinationPath $target -Force
}

$bt = Get-ChildItem (Join-Path $dl 'bt') -Directory | Select-Object -First 1
$plat = Get-ChildItem (Join-Path $dl 'plat') -Directory | Select-Object -First 1
$aapt2 = Join-Path $bt.FullName 'aapt2.exe'
$jar = Join-Path $plat.FullName 'android.jar'

Write-Host ''
if ((Test-Path $aapt2) -and (Test-Path $jar)) {
    Write-Host 'SDK 就绪：' -ForegroundColor Green
    Write-Host "  build-tools: $($bt.Name)"
    Write-Host "  platform   : $($plat.Name)"
    Write-Host '接下来运行：pwsh -File .\tools\build-apk.ps1'
} else {
    throw '解压后没有找到 aapt2.exe 或 android.jar，请检查压缩包结构是否变化'
}
