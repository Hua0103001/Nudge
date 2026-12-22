# 开发环境变量（以 . .\tools\env.ps1 引入当前会话）
#
# 本项目工具链统一安装于 %LOCALAPPDATA%\nudge-toolchain，不修改系统 PATH。
# 注意 CARGO_TARGET_DIR：MinGW 链接器在非 ASCII 路径下无法定位 .o 文件，
# 因此构建目录须位于纯英文路径（项目目录本身亦为纯英文 Nudge）。

$tc = Join-Path $env:LOCALAPPDATA 'nudge-toolchain'

$env:NUDGE_TOOLCHAIN   = $tc
$env:NUDGE_JDK         = Join-Path $tc 'jdk-21.0.2'
$env:NUDGE_KOTLIN_LIB  = Join-Path $tc 'kotlin-lib'
$env:NUDGE_KOTLIN_HOME = Join-Path $tc 'kotlin-home'
$env:NUDGE_MINGW_BIN   = Join-Path $tc 'msys64\ucrt64\bin'
$env:NUDGE_CARGO_BIN   = Join-Path $env:USERPROFILE '.cargo\bin'

# 构建目录固定到英文路径
$env:CARGO_TARGET_DIR = Join-Path $tc 'build'

$prefix = @(
    $env:NUDGE_MINGW_BIN
    $env:NUDGE_CARGO_BIN
    (Join-Path $env:NUDGE_JDK 'bin')
) -join ';'
$env:Path = $prefix + ';' + $env:Path

if (-not (Test-Path (Join-Path $env:NUDGE_MINGW_BIN 'gcc.exe'))) { Write-Warning "MinGW 未找到：$env:NUDGE_MINGW_BIN" }
if (-not (Test-Path (Join-Path $env:NUDGE_CARGO_BIN 'cargo.exe'))) { Write-Warning "cargo 未找到：$env:NUDGE_CARGO_BIN" }
if (-not (Test-Path (Join-Path $env:NUDGE_KOTLIN_LIB 'kotlin-compiler.jar'))) { Write-Warning "Kotlin 编译器未找到：$env:NUDGE_KOTLIN_LIB" }
