# 卸载「轻唤 Nudge」Windows 服务
#
# 用法（必须管理员）：
#   powershell -ExecutionPolicy Bypass -File .\windows\scripts\uninstall.ps1
#   powershell -ExecutionPolicy Bypass -File .\windows\scripts\uninstall.ps1 -KeepData        # 先把配置备份一份再删
#   powershell -ExecutionPolicy Bypass -File .\windows\scripts\uninstall.ps1 -KeepInstallDir  # 由卸载向导调用：目录留待向导退出后删除
#   powershell -ExecutionPolicy Bypass -File .\windows\scripts\uninstall.ps1 -SkipKillProcess # 由卸载向导调用：托盘进程留待向导退出后统一结束
#
# 配置与日志均位于安装目录（C:\Program Files\Nudge），卸载将整体删除该目录；
# 旧版本的 %ProgramData%\Nudge 若仍存在，一并清理。

param(
    [switch]$KeepData,
    [switch]$KeepInstallDir,
    # 由卸载向导（Nudge.exe --uninstall）传入：向导自身位于安装目录内运行，
    # 此处不得结束进程，改由向导退出后启动的独立进程处理
    [switch]$SkipKillProcess,
    # 安装目录：常规情形留空即可；卸载向导会把安装位置传入
    [string]$InstallDir = "",
    # 卸载器据此记录全过程日志（卸载器不转述子进程输出，中文信息依赖此日志）
    [string]$Transcript = ""
)

$ErrorActionPreference = 'Stop'
try { [Console]::OutputEncoding = [System.Text.Encoding]::UTF8 } catch { }
if (-not [string]::IsNullOrWhiteSpace($Transcript)) {
    try { Start-Transcript -LiteralPath $Transcript -Force | Out-Null } catch { }
}

$ServiceName = 'Nudge'
if ([string]::IsNullOrWhiteSpace($InstallDir)) {
    $pf = $env:ProgramFiles
    if ([Environment]::Is64BitOperatingSystem -and -not [Environment]::Is64BitProcess) { $pf = $env:ProgramW6432 }
    $InstallDir = Join-Path $pf 'Nudge'
}
$LegacyDir   = Join-Path $env:ProgramData 'Nudge'
$ConfigPath  = Join-Path $InstallDir 'config.toml'

$id = [Security.Principal.WindowsIdentity]::GetCurrent()
if (-not ([Security.Principal.WindowsPrincipal]$id).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) {
    throw '需要管理员权限：请右键 PowerShell「以管理员身份运行」后重试。'
}

Write-Host "[1/5] 停止服务" -ForegroundColor Cyan
$svc = Get-Service -Name $ServiceName -ErrorAction SilentlyContinue
if ($svc) {
    if ($svc.Status -ne 'Stopped') {
        Stop-Service -Name $ServiceName -Force
        $svc.WaitForStatus('Stopped', '00:00:15')
    }
} else {
    Write-Host '      服务不存在，跳过'
}

Write-Host "[2/5] 删除服务注册" -ForegroundColor Cyan
& sc.exe delete $ServiceName 2>$null | Out-Null

Write-Host "[3/5] 删除防火墙规则" -ForegroundColor Cyan
$rules = Get-NetFirewallRule -ErrorAction SilentlyContinue | Where-Object {
    $_.DisplayName -like 'Nudge (轻唤) UDP *'
}
if ($rules) {
    $rules | Remove-NetFirewallRule
    Write-Host "      已删除 $($rules.Count) 条规则"
} else {
    Write-Host '      未找到匹配规则，跳过'
}

Write-Host "[4/5] 移出托盘自启并退出托盘" -ForegroundColor Cyan
$runKey = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run'
if (Get-ItemProperty -Path $runKey -Name 'NudgeTray' -ErrorAction SilentlyContinue) {
    Remove-ItemProperty -Path $runKey -Name 'NudgeTray'
    Write-Host '      已删除 HKCU\Run\NudgeTray'
} else {
    Write-Host '      未注册托盘自启，跳过'
}
if (-not $SkipKillProcess) {
    Get-Process Nudge -ErrorAction SilentlyContinue | Stop-Process -Force
} else {
    Write-Host '      托盘进程由卸载向导退出后统一结束（-SkipKillProcess）'
}

Write-Host "[5/5] 清理文件" -ForegroundColor Cyan
if ($KeepData -and (Test-Path -LiteralPath $ConfigPath)) {
    $backup = Join-Path (Get-Location).Path ('Nudge-config-' + (Get-Date -Format 'yyyyMMdd-HHmmss') + '.toml')
    Copy-Item -LiteralPath $ConfigPath -Destination $backup -Force
    Write-Host "      已把配置备份到 $backup（-KeepData）"
}
# 卸载项（「设置 → 应用」里那一行）
$uninstKey = 'HKLM:\Software\Microsoft\Windows\CurrentVersion\Uninstall\Nudge'
if (Test-Path $uninstKey) {
    Remove-Item -Path $uninstKey -Recurse -Force
    Write-Host '      已删除「设置 → 应用」里的卸载项'
} else {
    Write-Host '      没有卸载项，跳过'
}
if ($KeepInstallDir) {
    Write-Host "      安装目录 $InstallDir 由卸载程序自行删除（-KeepInstallDir）"
} elseif (Test-Path -LiteralPath $InstallDir) {
    Remove-Item -LiteralPath $InstallDir -Recurse -Force
    Write-Host "      已删除 $InstallDir（含配置与日志）"
}
if (Test-Path -LiteralPath $LegacyDir) {
    Remove-Item -LiteralPath $LegacyDir -Recurse -Force
    Write-Host "      已删除老数据目录 $LegacyDir"
}

Write-Host ''
Write-Host '卸载完成' -ForegroundColor Green
Write-Host '  注意：Windows 事件日志里可能还有历史关机原因记录，属正常现象。'
Write-Host '  配对密钥与已配对手机随安装目录一起删除；重新安装会生成新的密钥，手机需重新配对。'
if (-not [string]::IsNullOrWhiteSpace($Transcript)) {
    try { Stop-Transcript | Out-Null } catch { }
}
