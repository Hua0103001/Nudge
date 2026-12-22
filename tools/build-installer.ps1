# 构建 Windows 安装包：dist\NudgeSetup-<版本>.exe
#
# 用法：pwsh -File .\tools\build-installer.ps1
#
# 流程：先构建 dist\Nudge.exe，再复制并改名为 dist\NudgeSetup-<版本>.exe。
#
# 自 v1.28 起安装包不再由 NSIS 封装：安装 / 卸载向导由程序自绘
# （windows\src\ui\setup.rs），故打包仅需为同一份二进制更换文件名。
# 程序依据文件名是否包含 setup 判定自身为安装包，双击即进入安装向导。
#
# 约定（v1.12 起）：安装包不携带任何配置文件。程序本体与
# install.ps1 / uninstall.ps1 均在编译期嵌入 exe，包内不含 config.toml、
# 不含密钥、不含已配对手机名单，也不含任何本机信息（计算机名、MAC、IP 均不入包）。
# 配置由程序安装后首次启动时自行生成，因此「卸载后重装」等价于全新安装：
# 新密钥、手机需重新配对：密钥只在首次启动时生成一次，此后不变，除非卸载重装或主动换钥。

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent (Split-Path -Parent $MyInvocation.MyCommand.Path)
. (Join-Path $root 'tools\env.ps1')

$dist = Join-Path $root 'dist'
New-Item -ItemType Directory -Force -Path $dist | Out-Null

& (Join-Path $root 'tools\build.ps1')
if ($LASTEXITCODE -ne 0) { throw '构建 Nudge.exe 失败' }

$exe = Join-Path $dist 'Nudge.exe'
if (-not (Test-Path -LiteralPath $exe)) { throw "构建产物缺失：$exe" }

# 清理旧版本遗留的本机配置备份，避免任何形式的误带
$stale = Join-Path $dist '_current-config.toml'
if (Test-Path -LiteralPath $stale) {
    Remove-Item -LiteralPath $stale -Force
    Write-Host '  已删除遗留的 dist\_current-config.toml（安装包不再携带配置）' -ForegroundColor DarkGray
}

$version = (Get-Item -LiteralPath $exe).VersionInfo.ProductVersion
if ([string]::IsNullOrWhiteSpace($version)) { $version = '1.0.0' }
# 版本资源为四段式（1.0.0.0），文件名仅保留前三段，与 README 里的版本口径一致
$version = (($version -split '-')[0] -split '\.' | Select-Object -First 3) -join '.'

$setup = Join-Path $dist "NudgeSetup-$version.exe"
Copy-Item -LiteralPath $exe -Destination $setup -Force

$mb = [math]::Round((Get-Item -LiteralPath $setup).Length / 1MB, 2)
Write-Host "  产物: dist\NudgeSetup-$version.exe  ($mb MB)" -ForegroundColor Green
$vi = (Get-Item -LiteralPath $setup).VersionInfo
Write-Host "  版本信息: $($vi.ProductName) $($vi.ProductVersion) / $($vi.CompanyName)" -ForegroundColor Green
Write-Host '  载荷: 程序与两个安装脚本均已编译进 exe（无配置文件、无密钥、无本机信息）' -ForegroundColor Green
