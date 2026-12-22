# 构建 release 产物到 dist/
#
# 用法：pwsh -File .\tools\build.ps1

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent (Split-Path -Parent $MyInvocation.MyCommand.Path)
. (Join-Path $root 'tools\env.ps1')

$dist = Join-Path $root 'dist'
New-Item -ItemType Directory -Force -Path $dist | Out-Null

Write-Host '[windows] cargo build --release ...' -ForegroundColor Cyan
Push-Location (Join-Path $root 'windows')
& cargo build --release
if ($LASTEXITCODE -ne 0) { Pop-Location; throw 'Rust 构建失败' }
Pop-Location

$exe = Join-Path $env:CARGO_TARGET_DIR 'release\Nudge.exe'
Copy-Item $exe (Join-Path $dist 'Nudge.exe') -Force
$kb = [math]::Round((Get-Item $exe).Length / 1KB, 1)
Write-Host "  产物: dist\Nudge.exe  ($kb KB)" -ForegroundColor Green

# 与体积预算对比（预算：不超过 2 MB）
if ($kb -gt 2048) {
    Write-Warning "exe 体积 $kb KB 已超过 2 MB 预算"
}
