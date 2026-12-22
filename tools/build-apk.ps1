# 构建安卓 APK（不依赖 Gradle 与 Android Studio）
#
# 以 aapt2 + kotlinc + javac + d8 + zipalign + apksigner 手工串联。
# 优点：无需下载 Gradle 与 Maven 依赖（通常数百 MB），构建速度显著更快。
# 代价：未执行 R8 压缩，APK 体积大于 Gradle release 版（Kotlin stdlib 未裁剪）。
#
# 用法：
#   pwsh -File .\tools\build-apk.ps1              → dist\Nudge-debug.apk（debug 签名，可直装，带可调试标记）
#   pwsh -File .\tools\build-apk.ps1 -Release     → dist\Nudge-1.0.0.apk（release 签名，无调试标记，可发布）
#
# release 签名需要两样东西（均放在工具链目录，不入库）：
#   %LOCALAPPDATA%\nudge-toolchain\nudge-release.keystore   自己的密钥库，必须备份
#   %LOCALAPPDATA%\nudge-toolchain\nudge-release.pass       keystore 口令（单行纯文本）
# 换用别的位置时用环境变量 NUDGE_RELEASE_KEYSTORE / NUDGE_RELEASE_PASS 覆盖。

param([switch]$Release)

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent (Split-Path -Parent $MyInvocation.MyCommand.Path)
. (Join-Path $root 'tools\env.ps1')
try { [Console]::OutputEncoding = [System.Text.Encoding]::UTF8 } catch { }

$sdk      = Join-Path $env:NUDGE_TOOLCHAIN 'android-sdk'
$bt       = Join-Path $sdk 'bt\android-15'
$androidJar = Join-Path $sdk 'plat\android-35\android.jar'
$aapt2    = Join-Path $bt 'aapt2.exe'
$zipalign = Join-Path $bt 'zipalign.exe'
$d8       = Join-Path $bt 'd8.bat'
$apksigner= Join-Path $bt 'apksigner.bat'

foreach ($p in @($aapt2, $androidJar, $zipalign, $d8, $apksigner)) {
    if (-not (Test-Path $p)) { throw "缺少构建工具：$p（先运行 tools\setup-android-sdk.ps1）" }
}

$appDir = Join-Path $root 'android\app'
$srcMain = Join-Path $appDir 'src\main'
$work = Join-Path $env:NUDGE_TOOLCHAIN 'build-apk'
$dist = Join-Path $root 'dist'
New-Item -ItemType Directory -Force -Path $work, $dist | Out-Null

$resZip   = Join-Path $work 'res.zip'
$baseApk  = Join-Path $work 'base.apk'
$genDir   = Join-Path $work 'gen'
$classes  = Join-Path $work 'classes'
$dexDir   = Join-Path $work 'dex'
$aligned  = Join-Path $work 'aligned.apk'
$final    = Join-Path $dist $(if ($Release) { 'Nudge-1.0.0.apk' } else { 'Nudge-debug.apk' })

Remove-Item -Recurse -Force $genDir, $classes, $dexDir -ErrorAction SilentlyContinue
Remove-Item -Force $resZip, $baseApk, $aligned, $final -ErrorAction SilentlyContinue
New-Item -ItemType Directory -Force -Path $genDir, $classes, $dexDir | Out-Null

Write-Host '[1/7] aapt2 compile 资源' -ForegroundColor Cyan
& $aapt2 compile --dir (Join-Path $srcMain 'res') -o $resZip
if ($LASTEXITCODE -ne 0) { throw 'aapt2 compile 失败' }

Write-Host '[2/7] aapt2 link 生成基础 APK 与 R.java' -ForegroundColor Cyan
$linkArgs = @(
    '-o', $baseApk,
    '-I', $androidJar,
    '--manifest', (Join-Path $srcMain 'AndroidManifest.xml'),
    '-R', $resZip,
    '--java', $genDir,
    '--min-sdk-version', '24', '--target-sdk-version', '35',
    '--version-code', '1', '--version-name', '1.0.0',
    '--auto-add-overlay'
)
# --debug-mode 会往清单里写 application-debuggable，release 包不能带
if (-not $Release) { $linkArgs += '--debug-mode' }
& $aapt2 link @linkArgs
if ($LASTEXITCODE -ne 0) { throw 'aapt2 link 失败' }

Write-Host '[3/7] javac 编译 R.java' -ForegroundColor Cyan
$rJava = Get-ChildItem $genDir -Recurse -Filter 'R.java' | Select-Object -First 1
if (-not $rJava) { throw '未生成 R.java' }
& javac -encoding UTF-8 -source 11 -target 11 -classpath $androidJar -d $classes $rJava.FullName 2>&1 |
    Where-Object { $_ -notmatch 'bootstrap class path|source value 11|target value 11|警告|warning' }
if ($LASTEXITCODE -ne 0) { throw 'javac 编译 R.java 失败' }

Write-Host '[4/7] kotlinc 编译 Kotlin' -ForegroundColor Cyan
$lib = $env:NUDGE_KOTLIN_LIB
$compileCp = @(
    (Join-Path $lib 'kotlin-compiler.jar')
    (Join-Path $lib 'kotlin-stdlib.jar')
    (Join-Path $lib 'kotlin-reflect-2.0.21.jar')
    (Join-Path $lib 'kotlin-script-runtime-2.0.21.jar')
    (Join-Path $lib 'kotlinx-coroutines-core-jvm-1.8.0.jar')
    (Join-Path $lib 'trove4j-1.0.20200330.jar')
    (Join-Path $lib 'annotations-24.1.0.jar')
) -join ';'

$ktSources = Get-ChildItem (Join-Path $srcMain 'java') -Recurse -Filter '*.kt' | ForEach-Object { $_.FullName }
& java -cp $compileCp org.jetbrains.kotlin.cli.jvm.K2JVMCompiler `
    -kotlin-home $env:NUDGE_KOTLIN_HOME `
    -jvm-target 11 -nowarn `
    -classpath "$androidJar;$classes" `
    -d $classes @ktSources
if ($LASTEXITCODE -ne 0) { throw 'kotlinc 编译失败' }

Write-Host '[5/7] d8 转 dex（含 Kotlin 标准库）' -ForegroundColor Cyan
$classesJar = Join-Path $work 'classes.jar'
Remove-Item -Force $classesJar -ErrorAction SilentlyContinue
Compress-Archive -Path (Join-Path $classes '*') -DestinationPath $classesJar -Force
& cmd /c "`"$d8`" --release --lib `"$androidJar`" --min-api 24 --output `"$dexDir`" `"$classesJar`" `"$(Join-Path $lib 'kotlin-stdlib.jar')`""
if ($LASTEXITCODE -ne 0) { throw 'd8 失败' }
$dex = Get-ChildItem $dexDir -Filter 'classes*.dex'
"      dex: " + (($dex | ForEach-Object { "$($_.Name) $([math]::Round($_.Length/1KB,1)) KB" }) -join ', ')

Write-Host '[6/7] 打包 dex 并 zipalign' -ForegroundColor Cyan
Add-Type -AssemblyName System.IO.Compression.FileSystem
Copy-Item $baseApk $aligned -Force
$zip = [System.IO.Compression.ZipFile]::Open($aligned, 'Update')
foreach ($d in $dex) {
    $entry = $zip.GetEntry($d.Name)
    if ($entry) { $entry.Delete() }
    [System.IO.Compression.ZipFileExtensions]::CreateEntryFromFile($zip, $d.FullName, $d.Name, 'Optimal') | Out-Null
}
$zip.Dispose()

$aligned2 = Join-Path $work 'aligned2.apk'
& $zipalign -p -f 4 $aligned $aligned2
if ($LASTEXITCODE -ne 0) { throw 'zipalign 失败' }

Write-Host '[7/7] 签名' -ForegroundColor Cyan
if ($Release) {
    $ks = if ($env:NUDGE_RELEASE_KEYSTORE) { $env:NUDGE_RELEASE_KEYSTORE }
          else { Join-Path $env:NUDGE_TOOLCHAIN 'nudge-release.keystore' }
    $passFile = if ($env:NUDGE_RELEASE_PASS) { $env:NUDGE_RELEASE_PASS }
                else { Join-Path $env:NUDGE_TOOLCHAIN 'nudge-release.pass' }
    if (-not (Test-Path $ks)) { throw "缺少 release 密钥库：$ks（用 keytool -genkeypair 生成后务必备份）" }
    if (-not (Test-Path $passFile)) { throw "缺少 release 密钥口令文件：$passFile" }
    $ksPass = (Get-Content -LiteralPath $passFile -Raw).Trim()
    if ([string]::IsNullOrEmpty($ksPass)) { throw "密钥口令文件为空：$passFile" }
} else {
    $ks = Join-Path $env:NUDGE_TOOLCHAIN 'nudge-debug.keystore'
    if (-not (Test-Path $ks)) {
        & keytool -genkeypair -v -keystore $ks -storepass android -keypass android `
            -alias nudge -keyalg RSA -keysize 2048 -validity 10000 `
            -dname "CN=Nudge Debug, OU=Dev, O=Nudge, L=Local, S=Local, C=CN" 2>&1 | Out-Null
        if ($LASTEXITCODE -ne 0) { throw 'keytool 生成调试密钥库失败' }
    }
    $ksPass = 'android'
}
& cmd /c "`"$apksigner`" sign --ks `"$ks`" --ks-pass pass:$ksPass --key-pass pass:$ksPass --out `"$final`" `"$aligned2`""
if ($LASTEXITCODE -ne 0) { throw 'apksigner 签名失败' }
& cmd /c "`"$apksigner`" verify --print-certs `"$final`"" | Select-Object -First 4

$kb = [math]::Round((Get-Item $final).Length / 1KB, 1)
Write-Host ''
Write-Host "产物：dist\$(Split-Path -Leaf $final)（$kb KB）" -ForegroundColor Green
if ($Release) {
    Write-Host '注意：release 签名已用，升级安装必须保持同一密钥库，密钥库丢失即无法覆盖升级。'
    Write-Host '另：未跑 R8，体积会比 Gradle release 版大（Kotlin stdlib 未裁剪）。'
} else {
    Write-Host '注意：这是 debug 签名、带可调试标记、未跑 R8 的版本，仅供本机调试安装。'
}
