# 三端协议一致性测试：Python 向量 → Rust → Kotlin
#
# 用法：powershell -ExecutionPolicy Bypass -File .\tools\test-all.ps1
# 任一方失败均以非 0 状态退出。

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent (Split-Path -Parent $MyInvocation.MyCommand.Path)
. (Join-Path $root 'tools\env.ps1')

try { [Console]::OutputEncoding = [System.Text.Encoding]::UTF8 } catch { }

$fail = 0

Write-Host ''
Write-Host '=== [1/3] Python 参考实现：生成测试向量 ===' -ForegroundColor Cyan
& python (Join-Path $root 'tools\ref_proto.py') vectors
if ($LASTEXITCODE -ne 0) { $fail++ }

Write-Host ''
Write-Host '=== [2/3] Rust：cargo test ===' -ForegroundColor Cyan
Push-Location (Join-Path $root 'windows')
& cargo test --lib --quiet
if ($LASTEXITCODE -ne 0) { $fail++; Write-Host 'Rust 测试失败' -ForegroundColor Red }
Pop-Location

Write-Host ''
Write-Host '=== [3/3] Kotlin：黄金向量自测 ===' -ForegroundColor Cyan
$build = Join-Path $env:TEMP 'nudge-build'
New-Item -ItemType Directory -Force -Path $build | Out-Null
Remove-Item (Join-Path $build 'selftest.jar') -Force -ErrorAction SilentlyContinue

$lib = $env:NUDGE_KOTLIN_LIB
$cp = @(
    (Join-Path $lib 'kotlin-compiler.jar')
    (Join-Path $lib 'kotlin-stdlib.jar')
    (Join-Path $lib 'kotlin-reflect-2.0.21.jar')
    (Join-Path $lib 'kotlin-script-runtime-2.0.21.jar')
    (Join-Path $lib 'kotlinx-coroutines-core-jvm-1.8.0.jar')
    (Join-Path $lib 'trove4j-1.0.20200330.jar')
    (Join-Path $lib 'annotations-24.1.0.jar')
) -join ';'

$ktMain = Join-Path $root 'android\app\src\main\java\com\nudge\remote\DbProto.kt'
$ktTest = Join-Path $root 'android\app\src\test\java\com\nudge\remote\DbProtoSelfTest.kt'

& java -cp $cp org.jetbrains.kotlin.cli.jvm.K2JVMCompiler `
    -kotlin-home $env:NUDGE_KOTLIN_HOME `
    -d (Join-Path $build 'selftest.jar') -nowarn $ktMain $ktTest
if ($LASTEXITCODE -ne 0) {
    $fail++
    Write-Host 'Kotlin 编译失败' -ForegroundColor Red
} else {
    & java -cp "$(Join-Path $build 'selftest.jar');$(Join-Path $lib 'kotlin-stdlib.jar')" com.nudge.remote.DbProtoSelfTest
    if ($LASTEXITCODE -ne 0) { $fail++; Write-Host 'Kotlin 测试失败' -ForegroundColor Red }
}

Write-Host ''
if ($fail -eq 0) {
    Write-Host '全部通过：三端字节级一致' -ForegroundColor Green
    exit 0
} else {
    Write-Host "$fail 个环节失败" -ForegroundColor Red
    exit 1
}
