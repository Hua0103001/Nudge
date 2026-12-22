# 端到端冒烟测试（Windows 端）
#
# 流程：编译 → 以 --simulate 前台启动 → 查询 / 关机 / 取消 / 抗干扰 → 结束
# 不会真实关机：进程带 --simulate，关机仅走状态机。
# 亦不触碰真实安装数据：临时将 NUDGE_DATA_DIR 指向空目录，配置与日志均写入该目录，
# 既不受已配对手机白名单影响，也不会将测试 ID 写入真实配置。
#
# 用法：pwsh -File .\tools\smoke.ps1

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent (Split-Path -Parent $MyInvocation.MyCommand.Path)
. (Join-Path $root 'tools\env.ps1')
try { [Console]::OutputEncoding = [System.Text.Encoding]::UTF8 } catch { }

$fail = 0
function Step($name, $ok, $detail) {
    if ($ok) {
        Write-Host ("  PASS  {0}{1}" -f $name, $(if ($detail) { " — $detail" } else { "" })) -ForegroundColor Green
    } else {
        Write-Host ("  FAIL  {0}{1}" -f $name, $(if ($detail) { " — $detail" } else { "" })) -ForegroundColor Red
        $script:fail++
    }
}

Write-Host '[1/6] 编译 debug 版' -ForegroundColor Cyan
Push-Location (Join-Path $root 'windows')
& cargo build --quiet
$code = $LASTEXITCODE
Pop-Location
Step 'cargo build' ($code -eq 0)
if ($code -ne 0) { exit 1 }

$exe = Join-Path $env:CARGO_TARGET_DIR 'debug\Nudge.exe'
Get-Process Nudge -ErrorAction SilentlyContinue | Stop-Process -Force
Start-Sleep -Milliseconds 300

# 隔离的运行目录（避免读取真实 config.toml 白名单，亦避免污染真实配置）
$realDataDir = $env:NUDGE_DATA_DIR
$sandbox = Join-Path ([System.IO.Path]::GetTempPath()) ('nudge-smoke-' + [guid]::NewGuid().ToString('N').Substring(0, 8))
New-Item -ItemType Directory -Force -Path $sandbox | Out-Null
$env:NUDGE_DATA_DIR = $sandbox
Remove-Item Env:NUDGE_SENDER_ID -ErrorAction SilentlyContinue

try {
    Write-Host '[2/6] 以模拟模式启动' -ForegroundColor Cyan
    $out = Join-Path $env:TEMP 'nudge-smoke.out'
    $err = Join-Path $env:TEMP 'nudge-smoke.err'
    $proc = Start-Process -FilePath $exe -ArgumentList '--console', '--simulate' `
        -RedirectStandardOutput $out -RedirectStandardError $err -PassThru -WindowStyle Hidden

    $listening = $false
    for ($i = 0; $i -lt 20; $i++) {
        Start-Sleep -Milliseconds 300
        if (Get-NetUDPEndpoint -LocalPort 39741 -ErrorAction SilentlyContinue) { $listening = $true; break }
    }
    Step '监听 39741' $listening
    if (-not $listening) {
        Get-Content $err -ErrorAction SilentlyContinue | Select-Object -Last 10
        exit 1
    }

    $py = Join-Path $root 'tools\ref_proto.py'

    Write-Host '[3/6] 查询' -ForegroundColor Cyan
    $r = & python $py probe 127.0.0.1 2>&1 | Out-String
    Step 'QUERY → INFO' ($r -match '成功') ($r -match '"state":"idle"')

    # v1.4 起「关机/取消」须携带目标 MAC（dst 全 0 将被判为 not-me），此处从回执中提取
    $mac = ''
    $m = [regex]::Match($r, 'MAC\s+([0-9A-Fa-f]{2}(?::[0-9A-Fa-f]{2}){5})')
    if ($m.Success) { $mac = $m.Groups[1].Value }
    Step '回执里拿到本机 MAC' ([bool]$mac) $mac

    Write-Host '[4/6] 关机（模拟）' -ForegroundColor Cyan
    $r = & python $py shutdown 127.0.0.1 --yes --to=$mac 2>&1 | Out-String
    Step 'SHUTDOWN → ACK ok:true' ($r -match '"ok":true')
    Start-Sleep -Milliseconds 800
    $r = & python $py probe 127.0.0.1 --to=$mac 2>&1 | Out-String
    Step '状态切到 countdown' ($r -match '"state":"countdown"')

    Write-Host '[5/6] 取消' -ForegroundColor Cyan
    $r = & python $py cancel 127.0.0.1 --to=$mac 2>&1 | Out-String
    Step 'CANCEL → CANCEL_ACK ok:true' ($r -match '"ok":true')
    $r = & python $py probe 127.0.0.1 --to=$mac 2>&1 | Out-String
    Step '状态回到 idle' ($r -match '"state":"idle"')

    Write-Host '[6/6] 抗干扰' -ForegroundColor Cyan
    & python $py fuzz 127.0.0.1 1500 | Out-Null
    $r = & python $py probe 127.0.0.1 --to=$mac 2>&1 | Out-String
    Step '1500 个随机包后仍可服务' ($r -match '成功')
} finally {
    if ($proc) { Stop-Process -Id $proc.Id -Force -ErrorAction SilentlyContinue }
    if ($null -eq $realDataDir) { Remove-Item Env:NUDGE_DATA_DIR -ErrorAction SilentlyContinue } else { $env:NUDGE_DATA_DIR = $realDataDir }
    Remove-Item $sandbox -Recurse -Force -ErrorAction SilentlyContinue
}

Write-Host ''
if ($fail -eq 0) {
    Write-Host '冒烟测试全部通过' -ForegroundColor Green
    exit 0
} else {
    Write-Host "$fail 项失败" -ForegroundColor Red
    exit 1
}
