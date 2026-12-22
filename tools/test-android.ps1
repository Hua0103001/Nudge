# 安卓端客户端逻辑测试（在 JVM 上运行，无需手机、模拟器与 Gradle）
#
# 覆盖：INFO JSON 解析、ACK 解析、设备列表序列化、MAC 解析、WOL 报文布局；
# 以及可选的端到端联调（无鉴权发现 → 配对（含错误密钥）→ QUERY / SHUTDOWN / CANCEL）。
# 联调时服务以 --simulate 启动，不会真实关机。
#
# 用法：pwsh -File .\tools\test-android.ps1

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent (Split-Path -Parent $MyInvocation.MyCommand.Path)
. (Join-Path $root 'tools\env.ps1')
try { [Console]::OutputEncoding = [System.Text.Encoding]::UTF8 } catch { }

$build = Join-Path $env:TEMP 'nudge-android-test'
New-Item -ItemType Directory -Force -Path $build | Out-Null
$jar = Join-Path $build 'clientselftest.jar'
Remove-Item -Force $jar -ErrorAction SilentlyContinue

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

$androidJar = Join-Path $env:NUDGE_TOOLCHAIN 'android-sdk\plat\android-35\android.jar'
$hasAndroid = Test-Path $androidJar

$srcMain = Join-Path $root 'android\app\src\main\java\com\nudge\remote'
$srcTest = Join-Path $root 'android\app\src\test\java\com\nudge\remote'
$sources = @(
    (Join-Path $srcMain 'DbProto.kt')
    (Join-Path $srcMain 'NetClient.kt')
    (Join-Path $srcMain 'DeviceStore.kt')
    (Join-Path $srcTest 'ClientSelfTest.kt')
)

# DeviceStore 依赖 android.content.Context，仅编译期需要该符号
$compileClasspath = if ($hasAndroid) { $androidJar } else { "" }
if (-not $hasAndroid) {
    Write-Host '提示：未找到 android.jar，跳过依赖 Android 的部分（先跑 tools\setup-android-sdk.ps1）' -ForegroundColor Yellow
}

Write-Host '编译客户端自测…' -ForegroundColor Cyan
& java '-Dstdout.encoding=UTF-8' '-Dstderr.encoding=UTF-8' -cp $compileCp org.jetbrains.kotlin.cli.jvm.K2JVMCompiler `
    -kotlin-home $env:NUDGE_KOTLIN_HOME `
    -nowarn -d $jar `
    -classpath $compileClasspath `
    @sources
if ($LASTEXITCODE -ne 0) { throw 'Kotlin 编译失败' }

# 启动模拟模式服务，供端到端联调
# 使用临时 NUDGE_DATA_DIR，测试中的配对仅写入沙盒，不污染本机真实配置
$exe = Join-Path $env:CARGO_TARGET_DIR 'debug\Nudge.exe'
$realDataDir = $env:NUDGE_DATA_DIR
$sandbox = Join-Path ([System.IO.Path]::GetTempPath()) ('nudge-android-' + [guid]::NewGuid().ToString('N').Substring(0, 8))
$started = $null
$key = ""
if (Test-Path $exe) {
    Get-Process Nudge -ErrorAction SilentlyContinue | Stop-Process -Force
    Start-Sleep -Milliseconds 300
    New-Item -ItemType Directory -Force -Path $sandbox | Out-Null
    $env:NUDGE_DATA_DIR = $sandbox
    $started = Start-Process -FilePath $exe -ArgumentList '--console', '--simulate' `
        -RedirectStandardOutput (Join-Path $build 'svc.out') `
        -RedirectStandardError (Join-Path $build 'svc.err') -PassThru -WindowStyle Hidden
    for ($i = 0; $i -lt 20; $i++) {
        Start-Sleep -Milliseconds 250
        if (Get-NetUDPEndpoint -LocalPort 39741 -ErrorAction SilentlyContinue) { break }
    }
    $cfg = Join-Path $sandbox 'config.toml'
    if (Test-Path $cfg) {
        $line = Get-Content $cfg -Encoding UTF8 | Where-Object { $_ -match '^\s*psk\s*=' } | Select-Object -First 1
        if ($line) { $key = ($line -split '=', 2)[1].Split('#')[0].Trim().Trim('"') }
    }
}

try {
    Write-Host ''
    if ($started -and $key) {
        Write-Host "跑自测 + 端到端联调（服务 PID $($started.Id)）" -ForegroundColor Cyan
        & java '-Dstdout.encoding=UTF-8' '-Dstderr.encoding=UTF-8' -cp "$jar;$(Join-Path $lib 'kotlin-stdlib.jar');$androidJar" `
            com.nudge.remote.ClientSelfTest --live 127.0.0.1 $key
    } else {
        Write-Host '服务未启动或未读到配对密钥，只跑纯逻辑部分' -ForegroundColor Yellow
        & java '-Dstdout.encoding=UTF-8' '-Dstderr.encoding=UTF-8' -cp "$jar;$(Join-Path $lib 'kotlin-stdlib.jar');$androidJar" `
            com.nudge.remote.ClientSelfTest
    }
    $code = $LASTEXITCODE
} finally {
    if ($started) { Stop-Process -Id $started.Id -Force -ErrorAction SilentlyContinue }
    if ($null -eq $realDataDir) { Remove-Item Env:NUDGE_DATA_DIR -ErrorAction SilentlyContinue } else { $env:NUDGE_DATA_DIR = $realDataDir }
    Remove-Item $sandbox -Recurse -Force -ErrorAction SilentlyContinue
}

if ($code -ne 0) {
    Write-Host '客户端自测失败' -ForegroundColor Red
    exit 1
}
Write-Host '客户端自测通过' -ForegroundColor Green
