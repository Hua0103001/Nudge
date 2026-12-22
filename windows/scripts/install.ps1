# 安装「轻唤 Nudge」Windows 服务
#
# 用法（必须管理员）：
#   powershell -ExecutionPolicy Bypass -File .\windows\scripts\install.ps1
#   powershell -ExecutionPolicy Bypass -File .\windows\scripts\install.ps1 -ExePath "D:\somewhere\Nudge.exe"
#
# 流程：停止旧服务 → 复制 exe 至 Program Files → 生成或保留配置 → 注册服务（自动启动）
#       → 配置失败恢复 → 添加入站防火墙规则 → 启动并回读状态

param(
    [string]$ExePath = "",
    # 安装目录：常规情形留空即可（即 64 位 Program Files\Nudge）。
    # 安装包会传入向导中所选 $INSTDIR，以规避 32 位进程的 Program Files 重定向问题。
    [string]$InstallDir = "",
    # 安装包据此记录全过程日志，安装失败时用户可直接提供该文件
    [string]$Transcript = "",
    [switch]$SkipFirewall
)

$ErrorActionPreference = 'Stop'
# 控制台输出编码：安装器以 nsExec 抓取 stdout 时为 UTF-8（现已不使用该方式）；
# 在 Windows Terminal 与 PowerShell 7 中，UTF-8 亦可正常显示。
try { [Console]::OutputEncoding = [System.Text.Encoding]::UTF8 } catch { }
if (-not [string]::IsNullOrWhiteSpace($Transcript)) {
    try { Start-Transcript -LiteralPath $Transcript -Force | Out-Null } catch { }
}

$ServiceName = 'Nudge'
$DisplayName = '轻唤 Nudge'
if ([string]::IsNullOrWhiteSpace($InstallDir)) {
    # 32 位 PowerShell 中 $env:ProgramFiles 指向 Program Files (x86)，此处强制取 64 位路径
    $pf = $env:ProgramFiles
    if ([Environment]::Is64BitOperatingSystem -and -not [Environment]::Is64BitProcess) { $pf = $env:ProgramW6432 }
    $InstallDir = Join-Path $pf 'Nudge'
}
# 配置与日志均置于安装目录；除 Windows 强制要求项（服务、防火墙、托盘自启）外不写入其它位置
$ConfigPath  = Join-Path $InstallDir 'config.toml'
$LogPath     = Join-Path $InstallDir 'service.log'
# 旧版本（v1.9.1 及以前）的配置位置，升级时迁移并清理
$LegacyDir   = Join-Path $env:ProgramData 'Nudge'

function Assert-Admin {
    $id = [Security.Principal.WindowsIdentity]::GetCurrent()
    $ok = ([Security.Principal.WindowsPrincipal]$id).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
    if (-not $ok) {
        throw '需要管理员权限：请右键 PowerShell「以管理员身份运行」后重试。'
    }
}

Assert-Admin

if ([string]::IsNullOrWhiteSpace($ExePath)) {
    $ExePath = Join-Path (Split-Path -Parent (Split-Path -Parent $PSScriptRoot)) 'dist\Nudge.exe'
}
if (-not (Test-Path -LiteralPath $ExePath)) {
    throw "找不到 $ExePath。先运行 tools\build.ps1 构建，或用 -ExePath 指定文件。"
}

Write-Host "[1/8] 停止并删除旧服务（如果有）" -ForegroundColor Cyan
$svc = Get-Service -Name $ServiceName -ErrorAction SilentlyContinue
if ($svc) {
    if ($svc.Status -ne 'Stopped') {
        Stop-Service -Name $ServiceName -Force
        $svc.WaitForStatus('Stopped', '00:00:15')
    }
    & sc.exe delete $ServiceName | Out-Null
    Start-Sleep -Milliseconds 500
}

Write-Host "[2/8] 复制程序到 $InstallDir" -ForegroundColor Cyan
New-Item -ItemType Directory -Force -Path $InstallDir | Out-Null
$target = Join-Path $InstallDir 'Nudge.exe'
# 托盘进程运行时会占用 exe，先行结束（第 7 步将重新启动）
Get-Process Nudge -ErrorAction SilentlyContinue | Stop-Process -Force
Start-Sleep -Milliseconds 500
Copy-Item -LiteralPath $ExePath -Destination $target -Force

Write-Host "[3/8] 准备配置 $ConfigPath" -ForegroundColor Cyan
# 程序不提供面向用户的命令行；配置由服务首次启动时自动生成，此处仅输出当前状态。
# 安装包不携带配置（不得将本机密钥或配对名单打入安装包），因此不存在
# 采用安装包自带配置的通道：无配置即全新安装，由服务启动时生成新密钥。
$legacyConfig = Join-Path $LegacyDir 'config.toml'
if (-not (Test-Path -LiteralPath $ConfigPath) -and (Test-Path -LiteralPath $legacyConfig)) {
    Copy-Item -LiteralPath $legacyConfig -Destination $ConfigPath -Force
    Write-Host '      已把旧版本放在 ProgramData 里的配置搬到安装目录（密钥与已配对手机保持不变）' -ForegroundColor DarkGray
}
if (Test-Path -LiteralPath $ConfigPath) {
    Write-Host '      已有配置文件，保留原有密钥与已配对手机' -ForegroundColor DarkGray
} else {
    Write-Host '      首次安装：服务第一次启动时会自动生成配置与 8 位配对密钥' -ForegroundColor DarkGray
}
if (Test-Path -LiteralPath $LegacyDir) {
    try {
        Remove-Item -LiteralPath $LegacyDir -Recurse -Force -ErrorAction Stop
        Write-Host "      已清理旧数据目录 $LegacyDir" -ForegroundColor DarkGray
    } catch {
        Write-Host "      旧数据目录 $LegacyDir 没清掉（$($_.Exception.Message)），可以手动删除" -ForegroundColor Yellow
    }
}

Write-Host "[4/8] 注册服务" -ForegroundColor Cyan
New-Service -Name $ServiceName `
    -BinaryPathName "`"$target`" --service" `
    -DisplayName $DisplayName `
    -Description '手机遥控局域网开关机（轻唤 Nudge）：接收 UDP 指令并执行关机，回执状态查询。' `
    -StartupType Automatic | Out-Null

Write-Host "[5/8] 设置失败自动重启" -ForegroundColor Cyan
# 第 1、2 次失败后 5 秒重启，其后间隔 60 秒；失败计数每日重置
& sc.exe failure $ServiceName reset= 86400 actions= restart/5000/restart/5000/restart/60000 | Out-Null
# 声明依赖 TCP/IP 协议栈：开机时待网络栈就绪再启动，降低网卡未就绪的竞态
& sc.exe config $ServiceName depend= Tcpip | Out-Null

# 端口以配置文件为准：老装机改过 port 的话，写死 39741 会放行一个没人监听的端口
$Port = 39741
if (Test-Path -LiteralPath $ConfigPath) {
    $mp = Select-String -LiteralPath $ConfigPath -Pattern '^\s*port\s*=\s*(\d+)' | Select-Object -First 1
    if ($mp) { $Port = [int]$mp.Matches[0].Groups[1].Value }
}

if (-not $SkipFirewall) {
    Write-Host "[6/8] 添加防火墙入站规则（任意网络，含公用，UDP $Port）" -ForegroundColor Cyan
    Get-NetFirewallRule -DisplayName 'Nudge (轻唤) UDP *' -ErrorAction SilentlyContinue | Remove-NetFirewallRule
    # Profile 取 Any。Windows 会随所连网络重新判定网络位置，更换路由器后常被判为「公用」；
    # 规则若只覆盖域与专用网络，换网后即整条失效（表现为手机端持续显示离线）。
    New-NetFirewallRule -DisplayName "Nudge (轻唤) UDP $Port" `
        -Direction Inbound -Action Allow -Protocol UDP -LocalPort $Port `
        -Program $target -Profile Any `
        -Description '允许手机端的 NRP 指令进入本机' | Out-Null
} else {
    Write-Host "[6/8] 跳过防火墙规则（-SkipFirewall）" -ForegroundColor Yellow
}

Write-Host "[7/8] 注册托盘图标自启（当前用户登录时启动）" -ForegroundColor Cyan
$runKey = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run'
New-Item -Path $runKey -Force | Out-Null
Set-ItemProperty -Path $runKey -Name 'NudgeTray' -Value "`"$target`" --tray"
# 立即启动一次，无需等待下次登录
Start-Process -FilePath $target -ArgumentList '--tray' -WindowStyle Hidden
Start-Sleep -Seconds 2
# Windows 11 默认将新图标置于溢出区；将本程序 IsPromoted 置 1，使电源图标常显
try {
    Get-ChildItem 'HKCU:\Control Panel\NotifyIconSettings' -ErrorAction Stop | ForEach-Object {
        $item = Get-ItemProperty $_.PSPath
        # 按完整路径精确比对：自定义安装目录时 *\Nudge\Nudge.exe 匹配不到
        if ($item.ExecutablePath -and ($item.ExecutablePath -ieq $target)) {
            New-ItemProperty -Path $_.PSPath -Name IsPromoted -Value 1 -PropertyType DWord -Force | Out-Null
        }
    }
} catch {
    Write-Host '      （托盘常显设置跳过：系统没有 NotifyIconSettings，图标可能默认收在溢出区）' -ForegroundColor DarkGray
}
Write-Host '      托盘图标：本用户登录后自动出现（HKCU\Run\NudgeTray）' -ForegroundColor DarkGray

Write-Host "[8/8] 启动服务" -ForegroundColor Cyan
Start-Service -Name $ServiceName
Start-Sleep -Seconds 2
$svc = Get-Service -Name $ServiceName
$listen = Get-NetUDPEndpoint -LocalPort $Port -ErrorAction SilentlyContinue
# 托盘以普通用户权限运行，仍需写入日志：仅授予日志文件写权限，不改动安装目录与 exe
if (Test-Path -LiteralPath $LogPath) {
    & icacls.exe $LogPath /grant '*S-1-5-32-545:(M)' 2>$null | Out-Null
}

# 密钥由配置文件读取（服务启动时自动生成；程序本身不提供命令行）
$psk = '(请右键托盘图标查看)'
if (Test-Path -LiteralPath $ConfigPath) {
    $m = Select-String -LiteralPath $ConfigPath -Pattern '^\s*psk\s*=\s*"([^"]+)"' | Select-Object -First 1
    if ($m) { $psk = $m.Matches[0].Groups[1].Value }
}

Write-Host ''
Write-Host '安装完成' -ForegroundColor Green
Write-Host "  服务状态：$($svc.Status)"
$listenText = if ($listen) { "$Port 已在监听" } else { '未见监听，请查看日志' }
Write-Host "  监听端口：$listenText"
Write-Host "  配置文件：$ConfigPath"
Write-Host "  日志文件：$LogPath"
Write-Host ''
Write-Host "  配对密钥（8 位数字，手机端配对时输入）：" -ForegroundColor Yellow
Write-Host "    $psk" -ForegroundColor Yellow
Write-Host '  （也可右键任务栏托盘图标 →「显示配对密钥 / 配对状态」查看）' -ForegroundColor DarkGray
Write-Host ''
Write-Host '下一步：' -ForegroundColor Cyan
Write-Host '  1. 右键任务栏托盘图标 →「环境自检…」，确认没有 [X] 项'
Write-Host '  2. 手机与电脑连同一局域网，点「扫描」→ 点电脑名称 → 输入上面的 8 位密钥'

# 显式收尾：Transcript 不关，日志文件会一直被占用，向导侧也读不完整
if (-not [string]::IsNullOrWhiteSpace($Transcript)) {
    try { Stop-Transcript | Out-Null } catch { }
}
