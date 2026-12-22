//! 轻唤（Nudge）· Windows 端入口
//!
//! 本程序不提供面向用户的命令行，全部操作入口位于任务栏托盘图标：
//! 显示配对密钥 / 配对状态、重新生成密钥、环境自检、退出。
//!
//! 下列开关为程序内部入口，不列入用户文档：
//!   --service            由 SCM 启动（服务模式）
//!   --tray               任务栏小图标（HKCU\Run 登录自启）
//!   --countdown <秒>      关机倒计时窗（服务在用户桌面拉起）
//!   --setup              安装向导（安装包为本程序改名，未提权时自行拉起 UAC）
//!   --uninstall          卸载向导（「设置 → 应用」的卸载项指向此分支）
//!   --new-key            重新生成密钥（托盘提权后调用；普通用户写不了安装目录里的配置）
//!   --console [--simulate] 开发调试：前台跑收包循环；--simulate 不真正关机
//!
//! 本程序为 GUI 程序（#![windows_subsystem = "windows"]），双击启动与登录自启
//! 均不出现控制台窗口。

#![windows_subsystem = "windows"]

use nudge::{config, pairkey, service, tray, ui, winapi};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let first = args.first().map(|s| s.as_str()).unwrap_or("");
    let simulate = args.iter().any(|a| a == "--simulate");

    // 外观偏好（HKCU，缺省跟随系统）；纯读注册表，不产生窗口
    ui::theme::init();

    match first {
        "--service" => {
            let (cfg, created) = load_config_or_exit();
            if created {
                nudge::log::info(&format!(
                    "首次运行，已生成配置文件（密钥 {}）",
                    cfg.psk
                ));
            }
            service::set_config(cfg, false);
            std::process::exit(service::run_dispatcher());
        }
        "--tray" => {
            std::process::exit(tray::run());
        }
        "--countdown" => {
            // 秒数由服务计算并传入（1~86400）；此处仅做兜底，不采用旧版默认的 120 秒
            let secs = args
                .get(1)
                .and_then(|s| s.parse::<u32>().ok())
                .unwrap_or(nudge::config::DEFAULT_DELAY_SECS)
                .clamp(1, nudge::config::MAX_DELAY_SECS);
            ui::window::init_dpi();
            std::process::exit(ui::countdown::run(secs));
        }
        // 托盘「重新生成配对密钥」无法写入配置时，以提权方式执行此分支
        "--new-key" => std::process::exit(new_key()),
        // 托盘「解绑手机」无法写入配置时，以提权方式执行此分支：--unbind <12 位十六进制>
        "--unbind" => std::process::exit(unbind(args.get(1))),
        // 界面预览（开发自检用，不对用户公开）：--preview info|list|diag|menu|message|countdown
        "--preview" => {
            ui::window::init_dpi();
            std::process::exit(preview(args.get(1).map(|s| s.as_str()).unwrap_or("")));
        }
        "--console" => {
            winapi::ensure_console();
            let (cfg, created) = load_config_or_exit();
            if created {
                nudge::log::info(&format!("首次运行，已生成配置文件，密钥 {}", cfg.psk));
            }
            std::process::exit(service::run_console(cfg, simulate));
        }
        // 安装向导与卸载向导：界面与流程见 ui::setup
        "--setup" => std::process::exit(ui::setup::install()),
        "--uninstall" => std::process::exit(ui::setup::uninstall()),
        // 双击 exe 或参数错误：提示用户使用托盘，不创建任何窗口
        _ => {
            // 安装包与程序为同一份二进制，安装包仅改名分发（NudgeSetup-x.y.z.exe），
            // 故以文件名区分：名称含 setup 者按安装包处理，直接进入安装向导；
            // 其余情形视为用户想直接运行程序，提示改用托盘后退出。
            if looks_like_setup() {
                std::process::exit(ui::setup::install());
            }
            tray::hint();
            std::process::exit(0);
        }
    }
}

/// 当前可执行文件是否为安装包形态（文件名含 setup）
fn looks_like_setup() -> bool {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.file_stem().map(|s| s.to_string_lossy().to_lowercase()))
        .map(|s| s.contains("setup"))
        .unwrap_or(false)
}

fn new_key() -> i32 {
    let mut cfg = match config::load_or_create() {
        Ok((c, _)) => c,
        Err(e) => {
            tray::alert("重新生成配对密钥失败", &format!("读取配置失败：{}", e), true);
            return 1;
        }
    };
    cfg.psk = pairkey::new_key();
    cfg.allow_senders.clear();
    match config::save(&cfg) {
        Ok(()) => {
            nudge::log::info(&format!("配对密钥已重新生成：{}", cfg.psk));
            // 更换密钥等同于全部解绑，手机档案一并清空
            nudge::devices::clear_all();
            0
        }
        Err(e) => {
            tray::alert("重新生成配对密钥失败", &format!("写入配置失败：{}", e), true);
            1
        }
    }
}

/// 托盘「解绑手机」的提权分支：--unbind <12 位十六进制 ID>
fn unbind(arg: Option<&String>) -> i32 {
    let Some(hex) = arg else {
        tray::alert("解绑失败", "缺少手机 ID 参数。", true);
        return 1;
    };
    let Some(id) = nudge::proto::id_from_str(hex) else {
        tray::alert("解绑失败", &format!("手机 ID 不合法：{}", hex), true);
        return 1;
    };
    let mut cfg = match config::load_or_create() {
        Ok((c, _)) => c,
        Err(e) => {
            tray::alert("解绑失败", &format!("读取配置失败：{}", e), true);
            return 1;
        }
    };
    cfg.allow_senders.retain(|x| x != &id);
    if !cfg.blocked_senders.contains(&id) {
        cfg.blocked_senders.push(id);
    }
    match config::save(&cfg) {
        Ok(()) => {
            nudge::log::info(&format!("已解绑手机 {}（解绑名单已生效）", nudge::proto::id_to_str(&id)));
            0
        }
        Err(e) => {
            tray::alert("解绑失败", &format!("写入配置失败：{}", e), true);
            1
        }
    }
}

/// 界面预览：用示例数据把某一张卡片单独打开，供改版时逐张核对外观。
/// 仅开发自检使用，不写日志、不读配置、不产生任何副作用。
fn preview(kind: &str) -> i32 {
    use nudge::devices::Phone;
    use nudge::ui::{countdown, diag_panel, info, menu, message};

    let phones = vec![
        Phone {
            id: [0xA1; 6],
            model: "Pixel 8".to_string(),
            ip: "192.168.1.23".to_string(),
            first: 1_765_000_000,
            last: 1_766_240_000,
        },
        Phone {
            id: [0xB2; 6],
            model: "Redmi K70".to_string(),
            ip: "192.168.1.24".to_string(),
            first: 1_765_500_000,
            last: 1_765_900_000,
        },
    ];
    let unbind: info::UnbindFn = Box::new(|_| Ok(()));

    match kind {
        "info" => {
            info::show(
                "WIN-SAMPLE-PC",
                "AA:BB:CC:11:22:33",
                "192.168.1.21",
                "49610520",
                phones.len(),
                phones,
                unbind,
            );
        }
        "diag" => {
            diag_panel::show();
        }
        "menu" => {
            menu::show(tray::menu_items(false));
        }
        "menu-countdown" => {
            menu::show(tray::menu_items(true));
        }
        "message" => {
            message::show(
                "轻唤 Nudge · 关机",
                "这台电脑将在 10 秒后关机。\n期间可在托盘或手机上取消。",
                false,
            );
        }
        _ => {
            countdown::run(600);
        }
    }
    0
}

fn load_config_or_exit() -> (config::Config, bool) {    match config::load_or_create() {        Ok(v) => v,
        Err(e) => {
            nudge::log::error(&format!("读取配置失败：{}", e));
            tray::alert(
                "轻唤 Nudge · 启动失败",
                &format!(
                    "读取配置失败：{}\r\n路径：{}",
                    e,
                    config::describe_path(&config::config_path())
                ),
                true,
            );
            std::process::exit(1);
        }
    }
}
