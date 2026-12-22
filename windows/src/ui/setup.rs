//! 安装 / 卸载向导（v1.28 起自绘，替代 NSIS 的库存向导）。
//!
//! 与托盘其它卡片共用同一套绘制与配色：GDI+ 画在分层窗口上，浅色 / 深色主题自动跟随。
//! 界面只做三件事：选目录、播报步骤、报告结果；真正安装卸载仍调用 `windows/scripts`
//! 下已实测过的 `install.ps1` / `uninstall.ps1`（编译期嵌入 exe，运行时释放到临时目录），
//! 避免把服务注册、防火墙、自启这些已验证的逻辑重写一遍。
//!
//! 提权策略：程序本体（托盘）必须以普通权限常驻，所以清单里不写 `requireAdministrator`，
//! 而是在进入本模块时检测令牌，未提权则以 `runas` 重启自己，子进程带着管理员身份回来。

use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};

use std::os::windows::process::CommandExt;

use crate::ui::gdiplus as gp;
use crate::ui::gdiplus::{RectF, Surface};
use crate::ui::theme::{self, Painter};
use crate::ui::window::{self, Act, Options, Screen};
use crate::winapi;

const INSTALL_PS1: &str = include_str!("../../scripts/install.ps1");
const UNINSTALL_PS1: &str = include_str!("../../scripts/uninstall.ps1");

const W: f32 = 636.0;
const H: f32 = 356.0;
const PAD: f32 = 30.0;
const VERSION: &str = env!("CARGO_PKG_VERSION");
const UNINST_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\Nudge";

const BTN_OK: i32 = 1;
const BTN_CANCEL: i32 = 2;
const BTN_PICK: i32 = 3;
const BTN_LOG: i32 = 4;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const DETACHED_PROCESS: u32 = 0x0000_0008;

/// 安装步骤（与 `install.ps1` 的 `[n/8]` 分段对应）
const STEPS_INSTALL: [&str; 5] = [
    "准备安装文件",
    "注册系统服务",
    "放行防火墙端口",
    "开机自启并启动服务",
    "登记卸载入口",
];

/// 卸载步骤（与 `uninstall.ps1` 的 `[n/5]` 分段对应）
const STEPS_UNINSTALL: [&str; 4] = ["停止服务", "删除服务与防火墙规则", "移除开机自启", "清理程序文件"];

/// 工作线程与界面之间共享的进度
struct Progress {
    /// 正在执行的步骤序号（0 起）；等于步骤总数表示全部完成
    step: usize,
    detail: String,
    done: bool,
    ok: bool,
    error: String,
    log: String,
}

impl Progress {
    fn new() -> Self {
        Progress {
            step: 0,
            detail: String::new(),
            done: false,
            ok: false,
            error: String::new(),
            log: String::new(),
        }
    }
}

#[derive(PartialEq, Clone, Copy)]
enum Phase {
    /// 选目录 / 确认卸载
    Choose,
    /// 执行中
    Run,
    /// 结果
    Done,
}

pub struct Setup {
    uninstall: bool,
    dir: String,
    phase: Phase,
    hover: i32,
    prog: Arc<Mutex<Progress>>,
    steps: Vec<&'static str>,
    /// 运行中小圆点的呼吸相位
    pulse: f32,
    /// 已安装版本（安装模式下用于提示「覆盖安装」）
    existing: Option<String>,
}

/// 安装向导入口；返回进程退出码
pub fn install() -> i32 {
    run(false)
}

/// 卸载向导入口；返回进程退出码
pub fn uninstall() -> i32 {
    run(true)
}

fn run(uninstall: bool) -> i32 {
    // 未提权则带同样的语义重启自己，由 UAC 提权
    if !winapi::is_elevated() {
        let args = vec![if uninstall { "--uninstall" } else { "--setup" }.to_string()];
        if winapi::relaunch_elevated(&args) {
            return 0;
        }
        crate::ui::message::show(
            "需要管理员权限",
            "安装与卸载要注册系统服务、放行防火墙端口、写入 Program Files，必须由管理员完成。请在弹出的用户账户控制窗口中选择「是」。",
            true,
        );
        return 2;
    }

    window::init_dpi();
    let dir = if uninstall {
        installed_dir().unwrap_or_else(default_dir)
    } else {
        installed_dir().unwrap_or_else(default_dir)
    };
    let steps: Vec<&'static str> = if uninstall {
        STEPS_UNINSTALL.to_vec()
    } else {
        STEPS_INSTALL.to_vec()
    };
    let screen = Box::new(Setup {
        uninstall,
        dir,
        phase: Phase::Choose,
        hover: 0,
        prog: Arc::new(Mutex::new(Progress::new())),
        steps,
        pulse: 0.0,
        existing: installed_version(),
    });
    let code = window::show(
        screen,
        Options {
            // 进度条要动起来，1 秒一帧太钝
            tick_ms: 60,
            ..Options::default()
        },
    );
    code
}

// ---------------------------------------------------------------- 路径与注册表

fn program_files() -> PathBuf {
    // 本程序是 64 位进程，`ProgramFiles` 就是 64 位那一份
    std::env::var("ProgramFiles")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from(r"C:\Program Files"))
}

fn default_dir() -> String {
    program_files().join("Nudge").to_string_lossy().to_string()
}

/// 已安装位置（取「设置 → 应用」里登记的 InstallLocation）
fn installed_dir() -> Option<String> {
    winapi::reg_string(UNINST_KEY, "InstallLocation").filter(|s| !s.trim().is_empty())
}

fn installed_version() -> Option<String> {
    winapi::reg_string(UNINST_KEY, "DisplayVersion").filter(|s| !s.trim().is_empty())
}

/// 目录合法性检查：必须是盘符绝对路径，不能是盘根目录
fn dir_problem(dir: &str) -> Option<String> {
    let d = dir.trim();
    if d.is_empty() {
        return Some("安装位置不能为空。".to_string());
    }
    let bytes = d.as_bytes();
    if bytes.len() < 4 || !bytes[0].is_ascii_alphabetic() || bytes[1] != b':' || bytes[2] != b'\\' {
        return Some("请填写完整路径，例如 C:\\Program Files\\Nudge。".to_string());
    }
    if d.trim_end_matches('\\').len() == 2 {
        return Some("不能直接装到盘符根目录，请再指定一个文件夹。".to_string());
    }
    // 路径最终会拼进批处理，引号与控制字符会破坏语法（也可能被用来注入命令）
    if d.chars().any(|c| c == '"' || c.is_control() || c == '|' || c == '<' || c == '>') {
        return Some("路径里不能包含引号或 < > | 等特殊字符。".to_string());
    }
    None
}

/// 6 字节随机十六进制串：临时文件名 / 目录名带上它，避免同用户下被提前占位
fn rand_suffix() -> String {
    let mut b = [0u8; 6];
    let _ = crate::winapi::fill_random(&mut b);
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// 卸载向导自身就在安装目录里运行，目录只能在本进程退出后由独立进程删除。
/// 这里在用户点「完成」时落一个清理用批处理并无窗口拉起它：先等本进程退出，
/// 结束可能残留的托盘进程，再带重试地递归删目录，最后自删。
fn cleanup_dir_async(dir: &str) {
    let dir = dir.trim_end_matches('\\');
    let bat = std::env::temp_dir().join(format!("nudge-cleanup-{}.cmd", rand_suffix()));
    let body = format!(
        "@echo off\r\n\
         timeout /t 2 /nobreak >nul\r\n\
         taskkill /f /fi \"PID ne {pid}\" /im Nudge.exe >nul 2>&1\r\n\
         for /l %%i in (1,1,20) do (\r\n\
         \x20 if not exist \"{dir}\" goto done\r\n\
         \x20 rmdir /s /q \"{dir}\" >nul 2>&1\r\n\
         \x20 timeout /t 1 /nobreak >nul\r\n\
         )\r\n\
         :done\r\n\
         del \"%~f0\" >nul 2>&1\r\n",
        pid = std::process::id(),
        dir = dir
    );
    if std::fs::write(&bat, body).is_err() {
        return;
    }
    let _ = Command::new("cmd")
        .arg("/c")
        .arg(&bat)
        .creation_flags(CREATE_NO_WINDOW | DETACHED_PROCESS)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
}

fn powershell() -> PathBuf {
    let root = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".to_string());
    PathBuf::from(root).join(r"System32\WindowsPowerShell\v1.0\powershell.exe")
}

/// 把嵌入的脚本释放到临时目录，返回脚本所在目录
fn release_scripts() -> Result<PathBuf, String> {
    // 目录名带随机串：脚本会以管理员权限执行，路径可预测就等于给同用户留了替换脚本的口子
    let dir = std::env::temp_dir().join(format!("NudgeSetup-{}-{}", std::process::id(), rand_suffix()));
    std::fs::create_dir_all(&dir).map_err(|e| format!("无法创建临时目录 {}：{e}", dir.display()))?;
    std::fs::write(dir.join("install.ps1"), INSTALL_PS1)
        .map_err(|e| format!("写入 install.ps1 失败：{e}"))?;
    std::fs::write(dir.join("uninstall.ps1"), UNINSTALL_PS1)
        .map_err(|e| format!("写入 uninstall.ps1 失败：{e}"))?;
    Ok(dir)
}

// ---------------------------------------------------------------- 工作线程

/// 解析脚本输出里的 `[n/8] 说明`，返回 (n, 说明)
fn parse_stage(line: &str) -> Option<(usize, String)> {
    let rest = line.trim_start().strip_prefix('[')?;
    let end = rest.find(']')?;
    let head = &rest[..end];
    let n = head.split('/').next()?.trim().parse::<usize>().ok()?;
    let text = rest[end + 1..].trim().to_string();
    Some((n, text))
}

fn install_step_of(n: usize) -> usize {
    match n {
        0..=3 => 0,
        4..=5 => 1,
        6 => 2,
        _ => 3,
    }
}

fn uninstall_step_of(n: usize) -> usize {
    match n {
        0..=1 => 0,
        2..=3 => 1,
        4 => 2,
        _ => 3,
    }
}

/// 跑一个 PowerShell 脚本，边读边播报进度，返回 (是否成功, 日志路径, 错误摘要)
fn run_script(
    script: &Path,
    extra: &[String],
    log: &Path,
    map: fn(usize) -> usize,
    prog: &Arc<Mutex<Progress>>,
) -> (bool, String) {
    let mut cmd = Command::new(powershell());
    cmd.arg("-NoProfile")
        .arg("-NonInteractive")
        .arg("-ExecutionPolicy")
        .arg("Bypass")
        .arg("-File")
        .arg(script);
    for a in extra {
        cmd.arg(a);
    }
    cmd.arg("-Transcript")
        .arg(log)
        .stdout(Stdio::piped())
        // stderr 必须丢弃：没人读的管道写满（约 4 KB）会让子进程阻塞，向导永久卡住
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW);

    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => return (false, format!("无法启动 PowerShell：{e}")),
    };
    if let Some(out) = child.stdout.take() {
        for line in BufReader::new(out).lines().map_while(Result::ok) {
            let text = line.trim().to_string();
            if text.is_empty() {
                continue;
            }
            let (step, detail) = match parse_stage(&text) {
                Some((n, d)) => (map(n), d),
                None => {
                    let cur = prog.lock().map(|g| g.step).unwrap_or(0);
                    (cur, text)
                }
            };
            if let Ok(mut g) = prog.lock() {
                g.step = step;
                if !detail.is_empty() {
                    g.detail = detail;
                }
            }
        }
    }
    let status = child.wait();
    match status {
        Ok(s) if s.success() => (true, String::new()),
        Ok(s) => {
            let tail = std::fs::read_to_string(log)
                .ok()
                .map(|t| {
                    t.lines()
                        .rev()
                        .find(|l| {
                            let l = l.trim();
                            !l.is_empty() && !l.starts_with("****") && !l.contains("Transcript")
                        })
                        .unwrap_or("")
                        .trim()
                        .to_string()
                })
                .unwrap_or_default();
            let code = s.code().unwrap_or(-1);
            let msg = if tail.is_empty() {
                format!("脚本返回码 {code}")
            } else {
                format!("脚本返回码 {code}：{tail}")
            };
            (false, msg)
        }
        Err(e) => (false, format!("等待脚本结束失败：{e}")),
    }
}

fn start_install(dir: String, prog: Arc<Mutex<Progress>>) {
    std::thread::spawn(move || {
        let mut result = Progress {
            step: 0,
            detail: String::new(),
            done: false,
            ok: false,
            error: String::new(),
            log: String::new(),
        };
        let outcome = (|| -> Result<(), String> {
            let temp = release_scripts()?;
            let log = temp.join("setup.log");
            result.log = log.to_string_lossy().to_string();
            let exe = std::env::current_exe().map_err(|e| format!("无法定位安装程序：{e}"))?;
            let extra = vec![
                "-ExePath".to_string(),
                exe.to_string_lossy().to_string(),
                "-InstallDir".to_string(),
                dir.clone(),
            ];
            let (ok, err) = run_script(
                &temp.join("install.ps1"),
                &extra,
                &log,
                install_step_of,
                &prog,
            );
            if !ok {
                return Err(err);
            }
            // 第 5 步：登记卸载入口（Windows「设置 → 应用」里的那一行）
            if let Ok(mut g) = prog.lock() {
                g.step = 4;
                g.detail = "写入「设置 → 应用」中的卸载项".to_string();
            }
            let uninst = format!("\"{}\\Nudge.exe\" --uninstall", dir.trim_end_matches('\\'));
            let icon = format!("{}\\Nudge.exe,0", dir.trim_end_matches('\\'));
            let ok = winapi::reg_write_strings(
                winapi::HKEY_LOCAL_MACHINE,
                UNINST_KEY,
                &[
                    ("DisplayName", "轻唤 Nudge"),
                    ("DisplayVersion", VERSION),
                    ("DisplayIcon", icon.as_str()),
                    ("Publisher", "轻唤 Nudge"),
                    ("InstallLocation", dir.as_str()),
                    ("UninstallString", uninst.as_str()),
                    ("QuietUninstallString", uninst.as_str()),
                    ("NoModify", "1"),
                    ("NoRepair", "1"),
                ],
            );
            let _ = std::fs::remove_dir_all(&temp);
            if !ok {
                return Err("程序已装好，但写入卸载项失败（设置 → 应用 里可能看不到它）。".to_string());
            }
            Ok(())
        })();

        result.done = true;
        match outcome {
            Ok(()) => {
                result.ok = true;
                result.step = 5;
                result.detail = "全部完成".to_string();
            }
            Err(e) => {
                result.ok = false;
                result.error = e;
            }
        }
        if let Ok(mut g) = prog.lock() {
            *g = result;
        }
    });
}

fn start_uninstall(dir: String, prog: Arc<Mutex<Progress>>) {
    std::thread::spawn(move || {
        let mut result = Progress {
            step: 0,
            detail: String::new(),
            done: false,
            ok: false,
            error: String::new(),
            log: String::new(),
        };
        let outcome = (|| -> Result<(), String> {
            let temp = release_scripts()?;
            let log = temp.join("uninstall.log");
            result.log = log.to_string_lossy().to_string();
            let extra = vec![
                "-InstallDir".to_string(),
                dir.clone(),
                "-KeepInstallDir".to_string(),
                "-SkipKillProcess".to_string(),
            ];
            let (ok, err) = run_script(
                &temp.join("uninstall.ps1"),
                &extra,
                &log,
                uninstall_step_of,
                &prog,
            );
            if !ok {
                return Err(err);
            }
            if let Ok(mut g) = prog.lock() {
                g.step = 4;
                g.detail = "确认后删除安装目录".to_string();
            }
            Ok(())
        })();

        result.done = true;
        match outcome {
            Ok(()) => {
                result.ok = true;
                result.step = 4;
                result.detail = "全部完成".to_string();
            }
            Err(e) => {
                result.ok = false;
                result.error = e;
            }
        }
        if let Ok(mut g) = prog.lock() {
            *g = result;
        }
    });
}

// ---------------------------------------------------------------- 界面

impl Setup {
    fn step_count(&self) -> usize {
        self.steps.len()
    }

    fn paint_header(&self, p: &Painter) {
        let title = if self.uninstall {
            "卸载 轻唤 Nudge"
        } else {
            "安装 轻唤 Nudge"
        };
        p.text(title, PAD, 26.0, W - PAD * 2.0 - 80.0, 24.0, 17.0, theme::TEXT(), true, gp::ALIGN_LEFT);
        p.text(
            &format!("v{VERSION}"),
            W - PAD - 90.0,
            30.0,
            90.0,
            18.0,
            11.5,
            theme::TEXT_DIM(),
            false,
            gp::ALIGN_RIGHT,
        );
        let sub = if self.uninstall {
            "移除服务、防火墙规则与开机自启，并删除程序与配置"
        } else {
            "局域网内用手机遥控开关机，装完即可用，无需命令行"
        };
        p.text(sub, PAD, 52.0, W - PAD * 2.0, 18.0, 11.5, theme::TEXT_DIM(), false, gp::ALIGN_LEFT);
        p.hairline(PAD, W - PAD, 80.0);
    }

    fn paint_choose(&self, s: &Surface, p: &Painter) {
        let intro = if self.uninstall {
            "以下内容会被删除，删除后无法恢复："
        } else {
            "程序、配置与日志放在同一个目录，卸载时会整目录删除。"
        };
        for (i, line) in theme::wrap(s, intro, 12.5, W - PAD * 2.0).iter().enumerate() {
            p.text(line, PAD, 94.0 + i as f32 * 19.0, W - PAD * 2.0, 19.0, 12.5, theme::TEXT_MUTED(), false, gp::ALIGN_LEFT);
        }

        // 位置框
        let bx = PAD;
        let by = 124.0;
        let bw = W - PAD * 2.0;
        let bh = 58.0;
        gp::fill_round(s, bx, by, bw, bh, 12.0, theme::TINT_FILL());
        gp::stroke_round(s, bx + 0.5, by + 0.5, bw - 1.0, bh - 1.0, 12.0, 1.0, theme::TINT_STROKE());
        p.text(
            if self.uninstall { "程序位置" } else { "安装位置（可更改）" },
            bx + 16.0,
            by + 9.0,
            bw - 32.0,
            15.0,
            10.5,
            theme::TEXT_DIM(),
            false,
            gp::ALIGN_LEFT,
        );
        let path_w = if self.uninstall { bw - 32.0 } else { bw - 32.0 - 92.0 };
        p.text(&self.dir, bx + 16.0, by + 27.0, path_w, 20.0, 12.5, theme::TEXT(), false, gp::ALIGN_LEFT);
        if !self.uninstall {
            p.ghost_button(bx + bw - 92.0, by + 13.0, 76.0, 32.0, "更改…", self.hover == BTN_PICK);
        }

        // 提示
        let mut y = 196.0;
        if self.uninstall {
            let warn = "卸载会删除配对密钥与已配对手机：重新安装后密钥会重新生成，手机需重新配对。";
            for line in theme::wrap(s, warn, 12.0, W - PAD * 2.0 - 22.0) {
                p.icon(theme::icon::WARN, PAD + 8.0, y + 8.0, 13.0, theme::AMBER());
                p.text(&line, PAD + 22.0, y, W - PAD * 2.0 - 22.0, 18.0, 12.0, theme::AMBER(), false, gp::ALIGN_LEFT);
                y += 19.0;
            }
            y += 6.0;
            for (i, line) in [
                "卸载不删除手机上的 App，重新装回电脑端后重新配对即可。",
                "只想升级到新版时不必卸载，直接运行安装包覆盖安装，密钥与配对均保留。",
            ]
            .iter()
            .enumerate()
            {
                let ly = y + i as f32 * 21.0;
                p.icon(theme::icon::DOT, PAD + 8.0, ly + 8.0, 10.0, theme::TEXT_DIM());
                p.text(
                    line,
                    PAD + 22.0,
                    ly,
                    W - PAD * 2.0 - 22.0,
                    18.0,
                    12.0,
                    theme::TEXT_MUTED(),
                    false,
                    gp::ALIGN_LEFT,
                );
            }
        } else {
            if let Some(v) = &self.existing {
                let tip = format!("检测到已安装 v{v}：继续将覆盖程序文件，密钥与已配对手机保持不变。");
                for (i, line) in theme::wrap(s, &tip, 12.0, W - PAD * 2.0 - 22.0).iter().enumerate() {
                    if i == 0 {
                        p.icon(theme::icon::CHECK, PAD + 8.0, y + 8.0, 13.0, theme::GREEN());
                    }
                    p.text(line, PAD + 22.0, y, W - PAD * 2.0 - 22.0, 18.0, 12.0, theme::GREEN(), false, gp::ALIGN_LEFT);
                    y += 19.0;
                }
                y += 6.0;
            }
            let points: Vec<&str> = if self.existing.is_some() {
                vec![
                    "需要管理员权限：注册系统服务、放行 UDP 39741、注册开机自启。",
                    "安装包不含任何密钥或配对信息，配置由程序首次启动时生成。",
                ]
            } else {
                vec![
                    "需要管理员权限：注册系统服务、放行 UDP 39741、注册开机自启。",
                    "安装包不含任何密钥或配对信息，配置由程序首次启动时生成。",
                    "装完托盘出现电源图标，手机输入 8 位配对密钥即可遥控。",
                ]
            };
            for line in points {
                p.icon(theme::icon::DOT, PAD + 8.0, y + 8.0, 10.0, theme::TEXT_DIM());
                p.text(line, PAD + 22.0, y, W - PAD * 2.0 - 22.0, 18.0, 12.0, theme::TEXT_MUTED(), false, gp::ALIGN_LEFT);
                y += 21.0;
            }
        }

        // 按钮
        let by2 = H - 74.0;
        let primary = if self.uninstall { "卸载" } else { "安装" };
        p.ghost_button(W - PAD - 150.0 - 108.0, by2, 108.0, 44.0, "取消", self.hover == BTN_CANCEL);
        if self.uninstall {
            p.danger_button(W - PAD - 150.0, by2, 150.0, 44.0, primary, self.hover == BTN_OK);
        } else {
            p.primary_button(W - PAD - 150.0, by2, 150.0, 44.0, primary, self.hover == BTN_OK);
        }
    }

    fn paint_run(&self, s: &Surface, p: &Painter) {
        let (step, detail) = match self.prog.lock() {
            Ok(g) => (g.step, g.detail.clone()),
            Err(_) => (0, String::new()),
        };
        let mut y = 100.0;
        for (i, label) in self.steps.iter().enumerate() {
            let cx = PAD + 8.0;
            let cy = y + 9.0;
            if i < step {
                p.icon(theme::icon::CHECK, cx, cy, 14.0, theme::GREEN());
                p.text(label, PAD + 24.0, y, W - PAD * 2.0 - 24.0, 20.0, 12.0, theme::TEXT_MUTED(), false, gp::ALIGN_LEFT);
            } else if i == step {
                // 呼吸：0.35~1.0 之间循环，避免死板
                let a = 0.35 + 0.65 * (0.5 + 0.5 * (self.pulse * std::f32::consts::TAU).cos());
                let color = theme::CYAN() & 0x00FF_FFFF | (((a * 255.0) as u32) << 24);
                gp::fill_circle(s, cx, cy, 4.0, color);
                p.text(label, PAD + 24.0, y, W - PAD * 2.0 - 24.0, 20.0, 12.0, theme::TEXT(), true, gp::ALIGN_LEFT);
            } else {
                gp::fill_circle(s, cx, cy, 3.0, theme::TEXT_DIM() & 0x00FF_FFFF | (0x55 << 24));
                p.text(label, PAD + 24.0, y, W - PAD * 2.0 - 24.0, 20.0, 12.0, theme::TEXT_DIM(), false, gp::ALIGN_LEFT);
            }
            y += 30.0;
        }

        // 当前动作（脚本原话，去掉分段编号）
        if !detail.is_empty() {
            let lines = theme::wrap(s, &detail, 11.5, W - PAD * 2.0);
            let mut dy = y + 6.0;
            for line in lines.iter().take(2) {
                p.text(line, PAD, dy, W - PAD * 2.0, 18.0, 11.5, theme::TEXT_DIM(), false, gp::ALIGN_LEFT);
                dy += 18.0;
            }
        }

        // 进度条
        let total = self.step_count().max(1) as f32;
        let ratio = (step as f32 / total).clamp(0.0, 1.0);
        let ty = H - 66.0;
        let tw = W - PAD * 2.0;
        gp::fill_round(s, PAD, ty, tw, 6.0, 3.0, theme::TRACK());
        if ratio > 0.0 {
            let fw = (tw * ratio).max(6.0);
            gp::fill_round_vgrad(s, PAD, ty, fw, 6.0, 3.0, theme::CYAN(), theme::BLUE());
        }
        p.text(
            if self.uninstall {
                "正在卸载，请勿关闭此窗口……"
            } else {
                "正在安装，约 15 秒，请勿关闭此窗口……"
            },
            PAD,
            H - 48.0,
            tw,
            18.0,
            11.5,
            theme::TEXT_DIM(),
            false,
            gp::ALIGN_LEFT,
        );
    }

    fn paint_done(&self, s: &Surface, p: &Painter) {
        let (ok, error, log) = match self.prog.lock() {
            Ok(g) => (g.ok, g.error.clone(), g.log.clone()),
            Err(_) => (false, "内部状态异常".to_string(), String::new()),
        };
        let (title, tone, icon) = if !ok {
            ("安装未完成", theme::RED(), theme::icon::WARN)
        } else if self.uninstall {
            ("已卸载", theme::GREEN(), theme::icon::CHECK)
        } else {
            ("安装完成", theme::GREEN(), theme::icon::CHECK)
        };
        p.icon(icon, W / 2.0, 132.0, 34.0, tone);
        p.text(title, 0.0, 162.0, W, 26.0, 16.5, theme::TEXT(), true, gp::ALIGN_MIDDLE);

        let body: Vec<String> = if !ok {
            let mut v = theme::wrap(s, &error, 12.0, W - 120.0);
            v.push(String::new());
            v.extend(theme::wrap(
                s,
                &format!("过程日志：{log}"),
                11.5,
                W - 120.0,
            ));
            v
        } else if self.uninstall {
            vec![
                "服务、防火墙规则、开机自启与卸载项均已移除。".to_string(),
                "点「完成」后安装目录连同配置、配对密钥一并删除。".to_string(),
            ]
        } else {
            let mut v = vec![
                "服务已启动，托盘已出现电源图标（下次开机自动运行）。".to_string(),
                "右键托盘图标 →「显示配对密钥」，把 8 位数字输进手机即可。".to_string(),
            ];
            v.push(format!("安装位置：{}", self.dir));
            v
        };
        let mut y = 202.0;
        for line in &body {
            p.text(line, 60.0, y, W - 120.0, 20.0, 12.0, theme::TEXT_MUTED(), false, gp::ALIGN_MIDDLE);
            y += 21.0;
        }

        let by = H - 74.0;
        if ok {
            p.primary_button((W - 160.0) / 2.0, by, 160.0, 44.0, "完成", self.hover == BTN_OK);
        } else {
            p.ghost_button(W - PAD - 150.0 - 132.0, by, 132.0, 44.0, "打开日志", self.hover == BTN_LOG);
            p.primary_button(W - PAD - 150.0, by, 150.0, 44.0, "关闭", self.hover == BTN_OK);
        }
    }
    /// 结束流程：卸载成功时先安排「本进程退出后删目录」，再关闭窗口
    fn finish(&self) -> Act {
        if self.uninstall {
            let ok = match self.prog.lock() {
                Ok(g) => g.ok,
                Err(_) => false,
            };
            if ok {
                cleanup_dir_async(&self.dir);
            }
        }
        Act::Close(0)
    }
}

impl Screen for Setup {
    fn size(&self) -> (f32, f32) {
        (W, H)
    }

    fn paint(&mut self, s: &Surface, k: f32) {
        let inner = Painter::new(s, k);
        inner.card(W, H, 20.0);
        self.paint_header(&inner);
        match self.phase {
            Phase::Choose => self.paint_choose(s, &inner),
            Phase::Run => self.paint_run(s, &inner),
            Phase::Done => self.paint_done(s, &inner),
        }
    }

    fn hits(&self, _k: f32) -> Vec<(i32, RectF)> {
        match self.phase {
            Phase::Choose => {
                let by = H - 74.0;
                let mut v = vec![(BTN_CANCEL, RectF::new(W - PAD - 258.0, by, 108.0, 44.0))];
                if self.uninstall {
                    v.push((BTN_OK, RectF::new(W - PAD - 150.0, by, 150.0, 44.0)));
                } else {
                    v.push((BTN_OK, RectF::new(W - PAD - 150.0, by, 150.0, 44.0)));
                    v.push((BTN_PICK, RectF::new(PAD + (W - PAD * 2.0) - 92.0, 124.0 + 13.0, 76.0, 32.0)));
                }
                v
            }
            Phase::Run => Vec::new(),
            Phase::Done => {
                let (ok, _) = match self.prog.lock() {
                    Ok(g) => (g.ok, ()),
                    Err(_) => (false, ()),
                };
                let by = H - 74.0;
                if ok {
                    vec![(BTN_OK, RectF::new((W - 160.0) / 2.0, by, 160.0, 44.0))]
                } else {
                    vec![
                        (BTN_LOG, RectF::new(W - PAD - 282.0, by, 132.0, 44.0)),
                        (BTN_OK, RectF::new(W - PAD - 150.0, by, 150.0, 44.0)),
                    ]
                }
            }
        }
    }

    fn hover(&mut self, id: i32) {
        self.hover = id;
    }

    fn click(&mut self, id: i32) -> Act {
        match self.phase {
            Phase::Choose => match id {
                BTN_PICK => {
                    if let Some(dir) = winapi::pick_folder("选择安装位置", &self.dir) {
                        self.dir = dir;
                    }
                    Act::Redraw
                }
                BTN_OK => {
                    if let Some(problem) = dir_problem(&self.dir) {
                        crate::ui::message::show("安装位置无效", &problem, true);
                        return Act::Redraw;
                    }
                    self.phase = Phase::Run;
                    if self.uninstall {
                        start_uninstall(self.dir.clone(), Arc::clone(&self.prog));
                    } else {
                        start_install(self.dir.clone(), Arc::clone(&self.prog));
                    }
                    Act::Redraw
                }
                BTN_CANCEL => Act::Close(0),
                _ => Act::None,
            },
            Phase::Run => Act::None,
            Phase::Done => match id {
                BTN_LOG => {
                    if let Ok(g) = self.prog.lock() {
                        let log = g.log.clone();
                        if !log.is_empty() {
                            let _ = Command::new("notepad.exe").arg(log).spawn();
                        }
                    }
                    Act::None
                }
                BTN_OK => self.finish(),
                _ => Act::None,
            },
        }
    }

    fn tick(&mut self) -> Act {
        if self.phase != Phase::Run {
            return Act::None;
        }
        self.pulse = (self.pulse + 0.02) % 1.0;
        let finished = match self.prog.lock() {
            Ok(g) => g.done,
            Err(_) => false,
        };
        if finished {
            self.phase = Phase::Done;
        }
        Act::Redraw
    }

    fn key(&mut self, vk: usize) -> Act {
        // Enter 在「选择」与「结果」页等同于点主按钮；Esc 只在选择页退出
        match self.phase {
            Phase::Choose => {
                if vk == 0x0D {
                    return self.click(BTN_OK);
                }
                if vk == 0x1B {
                    return Act::Close(0);
                }
                Act::None
            }
            Phase::Done => {
                if vk == 0x0D || vk == 0x1B {
                    self.finish()
                } else {
                    Act::None
                }
            }
            Phase::Run => Act::None,
        }
    }

    fn close_code(&self) -> i32 {
        0
    }
}
