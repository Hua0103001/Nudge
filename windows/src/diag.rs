//! 自检：一次性排查无法开机或无法关机的常见原因，输出中文报告。
//!
//! 仅检查软件层可获取项；BIOS 中的 WOL 与 ErP 无法从系统内读取，仅提供操作引导。
//! 报告以字符串返回，由托盘菜单「环境自检…」面板展示（本程序不提供面向用户的命令行）。

use std::os::windows::process::CommandExt;
use std::process::{Command, Stdio};

use crate::config;
use crate::net;
use crate::sysinfo;
use crate::winapi;

/// CREATE_NO_WINDOW：本程序为 GUI 子系统且无控制台，直接启动 powershell 会使
/// Windows 为每个子进程分配新控制台窗口；自检需执行多条命令，屏幕上将
/// 连续闪现黑框。使用该标志可使子进程不创建窗口。
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// 一项检查的结果
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Level {
    Ok,
    Warn,
    Bad,
}

/// 结构化检查结果行，供托盘自检面板直接渲染
pub struct Check {
    pub name: String,
    pub detail: String,
    pub level: Level,
}

fn mark(v: Level) -> &'static str {
    match v {
        Level::Ok => "[OK]  ",
        Level::Warn => "[!]   ",
        Level::Bad => "[X]   ",
    }
}

fn run_ps(script: &str) -> Option<String> {
    // 子进程为 Windows PowerShell，默认按 OEM 代码页输出中文，读取后为乱码。
    // 先将其输出编码改为 UTF-8，再执行实际脚本。
    let full = format!(
        "[Console]::OutputEncoding=[System.Text.Encoding]::UTF8; {}",
        script
    );
    let out = Command::new("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", &full])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        // CREATE_NO_WINDOW：不分配控制台，避免黑框闪现
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if s.is_empty() {
        None
    } else {
        Some(s)
    }
}

/// 自检需向系统查询的三项：端口占用、魔术包属性、防火墙规则。
///
/// 合并为一次 PowerShell 调用：单次启动约 1 秒，分三次调用需等待 3 秒以上，
/// 且本程序为 GUI 程序，窗口创建会阻塞菜单点击响应。
struct Probe {
    /// P|<进程名>|<PID>；None 表示查询失败（非无进程监听）
    port: Option<(String, String)>,
    /// M|<网卡名>|<注册表值> 列表；None 表示命令执行失败
    magic: Option<Vec<(String, String)>>,
    /// `F|<规则名>|<方向>|<动作>|<是否启用>` 列表
    firewall: Option<Vec<String>>,
}

fn probe(port: u16) -> Probe {
    // END 为脚本执行完毕标记；缺失时说明 PowerShell 中途失败，不得将空结果视为结论。
    let script = format!(
        "$ErrorActionPreference='SilentlyContinue'; \
         $e = Get-NetUDPEndpoint -LocalPort {p} | Select-Object -First 1; \
         if ($e) {{ $pr = Get-Process -Id $e.OwningProcess; \"P|$($pr.ProcessName)|$($e.OwningProcess)\" }} else {{ \"P|none|0\" }}; \
         Get-NetAdapter -Physical | ForEach-Object {{ $n=$_.Name; $k=(Get-NetAdapterAdvancedProperty -Name $n -RegistryKeyword '*WakeOnMagicPacket').RegistryValue; if ($null -ne $k) {{ \"M|$n|$k\" }} }}; \
         Get-NetFirewallApplicationFilter | Where-Object {{ $_.Program -like '*Nudge.exe' }} | ForEach-Object {{ $r = $_ | Get-NetFirewallRule; \"F|$($r.DisplayName)|$($r.Direction)|$($r.Action)|$($r.Enabled)\" }}; \
         'END'",
        p = port
    );
    let text = match run_ps(&script) {
        Some(t) => t,
        None => {
            return Probe {
                port: None,
                magic: None,
                firewall: None,
            }
        }
    };
    if !text.lines().any(|l| l.trim() == "END") {
        return Probe {
            port: None,
            magic: None,
            firewall: None,
        };
    }

    let mut probe = Probe {
        port: None,
        magic: Some(Vec::new()),
        firewall: Some(Vec::new()),
    };
    for line in text.lines() {
        let line = line.trim();
        let mut parts = line.split('|');
        match parts.next().unwrap_or("") {
            "P" => {
                let name = parts.next().unwrap_or("").trim().to_string();
                let pid = parts.next().unwrap_or("").trim().to_string();
                if !name.is_empty() {
                    probe.port = Some((name, pid));
                }
            }
            "M" => {
                let name = parts.next().unwrap_or("").trim().to_string();
                let val = parts.next().unwrap_or("").trim().to_string();
                if !name.is_empty() {
                    if let Some(list) = probe.magic.as_mut() {
                        list.push((name, val));
                    }
                }
            }
            "F" => {
                let rest = parts.collect::<Vec<_>>().join("|");
                if let Some(list) = probe.firewall.as_mut() {
                    list.push(rest);
                }
            }
            _ => {}
        }
    }
    probe
}

pub fn run() -> i32 {
    let (_, bad) = report();
    if bad > 0 {
        1
    } else {
        0
    }
}

/// 执行一次自检，返回结构化结果，由托盘自检面板直接渲染。
///
/// 仅检查软件层可获取项；BIOS 中的 WOL 与 ErP 无法读取，仅提供引导。
pub fn checks() -> Vec<Check> {
    let mut items: Vec<Check> = Vec::new();

    // ---------- 1. 配置
    // 读失败只报一条红项；以前失败后仍会补一条绿的「配置文件」，结论自相矛盾
    let mut cfg = config::Config::default();
    match config::load_or_create() {
        Ok((loaded, created)) => {
            items.push(Check {
                name: "配置文件".into(),
                level: Level::Ok,
                detail: format!(
                    "{}{}",
                    config::describe_path(&config::config_path()),
                    if created { "（本次新建）" } else { "" }
                ),
            });
            cfg = loaded;
        }
        Err(e) => {
            items.push(Check {
                name: "配置文件".into(),
                level: Level::Bad,
                detail: format!("无法读写 {}：{}", config::describe_path(&config::config_path()), e),
            });
        }
    }

    // ---------- 2. 端口与占用进程
    let pr = probe(cfg.port);
    match &pr.port {
        Some((name, pid)) => {
            if name.eq_ignore_ascii_case("nudge") {
                items.push(Check {
                    name: format!("端口 {}", cfg.port),
                    level: Level::Ok,
                    detail: format!("正在监听（进程 {}，PID {}）", name, if pid.is_empty() { "?" } else { pid }),
                });
            } else if name == "none" {
                items.push(Check {
                    name: format!("端口 {}", cfg.port),
                    level: Level::Bad,
                    detail: "没有任何进程监听该端口，说明服务没有运行。用管理员 PowerShell 执行 Start-Service Nudge，或先跑 install.ps1".into(),
                });
            } else {
                items.push(Check {
                    name: format!("端口 {}", cfg.port),
                    level: Level::Bad,
                    detail: format!("被其它进程占用：{}（PID {}），服务无法绑定。请结束该进程或改配置里的 port", name, if pid.is_empty() { "?" } else { pid }),
                });
            }
        }
        None => items.push(Check {
            name: format!("端口 {}", cfg.port),
            level: Level::Warn,
            detail: format!("无法查询端口占用（{}）", net::probe_port(cfg.port).err().unwrap_or_default()),
        }),
    }

    // ---------- 3. 快速启动
    // 仅当注册表开关开启且休眠文件存在时，快速启动才实际生效；
    // 关闭休眠（powercfg /h off）后 HiberbootEnabled 仍可能为 1，但不生效。
    let hiber_enabled = winapi::reg_dword(r"SYSTEM\CurrentControlSet\Control\Power", "HibernateEnabled");
    match (winapi::reg_dword(
        r"SYSTEM\CurrentControlSet\Control\Session Manager\Power",
        "HiberbootEnabled",
    ), hiber_enabled) {
        (Some(1), Some(0)) => items.push(Check {
            name: "快速启动".into(),
            level: Level::Warn,
            detail: "注册表已启用，但休眠文件未启用，快速启动实际不生效（对 WOL 无害）。若以后执行 powercfg /h on，它会随之生效并可能导致关机后网卡断电".into(),
        }),
        (Some(1), _) => items.push(Check {
            name: "快速启动".into(),
            level: Level::Bad,
            detail: "已开启，关机后网卡可能断电，导致 WOL 失效。建议关闭：控制面板 → 电源选项 → 选择电源按钮功能 → 取消勾选「启用快速启动」".into(),
        }),
        (Some(_), _) => items.push(Check {
            name: "快速启动".into(),
            level: Level::Ok,
            detail: "已关闭（状态正确）".into(),
        }),
        (None, _) => items.push(Check {
            name: "快速启动".into(),
            level: Level::Warn,
            detail: "未读到该注册表项，通常表示快速启动本就不可用（例如纯 UEFI + 无休眠）".into(),
        }),
    }

    // ---------- 4. 网卡
    let ifaces = sysinfo::interfaces();
    if ifaces.is_empty() {
        items.push(Check {
            name: "网卡".into(),
            level: Level::Bad,
            detail: "未找到带 IPv4 的网卡，检查是否已联网".into(),
        });
    } else {
        for i in &ifaces {
            items.push(Check {
                name: format!("网卡（{}）", i.kind()),
                level: if i.wol() { Level::Ok } else { Level::Warn },
                detail: format!(
                    "{} | MAC {} | IP {}{}",
                    i.desc,
                    i.mac,
                    i.ip,
                    if i.wol() {
                        ""
                    } else {
                        " | 无线网卡无法在关机状态下收魔术包，开机功能不可用"
                    }
                ),
            });
        }
    }

    // ---------- 5. 魔术包唤醒属性
    match &pr.magic {
        Some(rows) => {
            let enabled: Vec<&(String, String)> = rows
                .iter()
                .filter(|(_, v)| v == "1" || v.eq_ignore_ascii_case("true") || v.eq_ignore_ascii_case("enabled"))
                .collect();
            let shown = rows
                .iter()
                .map(|(n, v)| format!("{}={}", n, v))
                .collect::<Vec<_>>()
                .join(" ; ");
            items.push(Check {
                name: "魔术包唤醒属性".into(),
                level: if !enabled.is_empty() { Level::Ok } else { Level::Bad },
                detail: if enabled.is_empty() {
                    format!(
                        "没有任何网卡的 WakeOnMagicPacket 处于开启状态，关机后收不到魔术包。请在网卡高级属性里把 Wake on Magic Packet 设为 Enabled。当前：{}",
                        shown
                    )
                } else {
                    format!("已开启：{}", shown)
                },
            });
        }
        None => items.push(Check {
            name: "魔术包唤醒属性".into(),
            level: Level::Warn,
            detail: "该网卡驱动未暴露 WakeOnMagicPacket 属性，可能是指令集不支持或由 BIOS 独占控制".into(),
        }),
    }

    // ---------- 6. 防火墙
    match &pr.firewall {
        Some(rows) => {
            let good = rows.iter().any(|l| {
                let f: Vec<&str> = l.split('|').collect();
                f.len() >= 4 && f[1].eq_ignore_ascii_case("Inbound") && f[2].eq_ignore_ascii_case("Allow") && f[3].eq_ignore_ascii_case("True")
            });
            // 原始行为 netsh 的竖线分隔字段，直接呈现难以阅读，改为间隔点分隔
            let joined = rows
                .iter()
                .map(|l| l.replace('|', " · "))
                .collect::<Vec<_>>()
                .join(" ; ");
            items.push(Check {
                name: "防火墙入站规则".into(),
                level: if good { Level::Ok } else { Level::Bad },
                detail: if good {
                    format!("已放行：{}", joined)
                } else {
                    format!(
                        "没有找到已启用的入站放行规则，手机可能收不到回执。运行 install.ps1 会自动创建；当前匹配到：{}",
                        joined
                    )
                },
            });
        }
        None => items.push(Check {
            name: "防火墙入站规则".into(),
            level: Level::Warn,
            detail: "未找到针对 Nudge.exe 的规则（安装脚本会创建，或在首次运行时允许 Windows 防火墙弹窗）".into(),
        }),
    }

    // ---------- 7. BIOS 层（只能人工确认）
    items.push(Check {
        name: "BIOS 设置（需人工确认）".into(),
        level: Level::Warn,
        detail: "开机按 Del/F2 进 BIOS，确认 Wake on LAN / PCIe Power On 已启用、ErP（EuP）已关闭。判定标准：关机后网卡指示灯仍亮".into(),
    });

    items
}

/// 纯文本报告，供 --diagnose 内部回退路径使用，不写入控制台
pub fn report() -> (String, usize) {
    let items = checks();
    let mut s = String::new();
    s.push_str(&format!("轻唤 Nudge {} · 环境自检\r\n\r\n", crate::VERSION));
    s.push_str(&format!(
        "主机：{}   系统：{}\r\n",
        sysinfo::hostname(),
        sysinfo::os_name()
    ));
    s.push_str(&format!(
        "配置文件：{}\r\n日志文件：{}\r\n\r\n",
        config::describe_path(&config::config_path()),
        config::describe_path(&config::log_path())
    ));

    let mut bad = 0;
    let mut warn = 0;
    for it in &items {
        match it.level {
            Level::Bad => bad += 1,
            Level::Warn => warn += 1,
            Level::Ok => {}
        }
        s.push_str(&format!("{} {}\r\n", mark(it.level), it.name));
        for line in wrap(&it.detail, 46) {
            s.push_str(&format!("      {}\r\n", line));
        }
    }

    s.push_str(&format!(
        "\r\n结论：{} 项正常，{} 项需注意，{} 项会直接导致功能不可用。",
        items.len() - bad - warn,
        warn,
        bad
    ));
    if bad > 0 {
        s.push_str("\r\n\r\n先处理 [X] 项，再测试开关机。");
    }
    (s, bad)
}

/// 面板副标题：WIN-XXX · Windows 11 26H2
pub fn machine_summary() -> Option<String> {
    let host = sysinfo::hostname();
    if host.is_empty() {
        return None;
    }
    let os = sysinfo::os_name();
    if os.is_empty() {
        Some(host)
    } else {
        Some(format!("{} · {}", host, os))
    }
}

/// 按字符数强制折行：中文长句依赖自动换行可读性差，先行断开
fn wrap(text: &str, width: usize) -> Vec<String> {
    let chars: Vec<char> = text.chars().collect();
    if chars.len() <= width {
        return vec![text.to_string()];
    }
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut n = 0;
    for c in chars {
        cur.push(c);
        n += 1;
        let at_break = matches!(c, '，' | '。' | '；' | '：' | '、' | ' ' | '|');
        if n >= width && at_break {
            out.push(cur.trim_end().to_string());
            cur.clear();
            n = 0;
        } else if n >= width + 8 {
            out.push(cur.trim_end().to_string());
            cur.clear();
            n = 0;
        }
    }
    if !cur.trim().is_empty() {
        out.push(cur.trim_end().to_string());
    }
    out
}
