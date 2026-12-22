//! Windows 服务外壳：向 SCM 注册控制处理器并驱动网络循环。
//!
//! 服务以 LocalSystem 运行，开机即启动且不依赖用户登录；此点与「关机后仍可被唤醒」
//! 共同构成前提：开机后停留在登录界面亦须能接收关机指令。

use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::sync::OnceLock;

use crate::engine::Engine;
use crate::log;
use crate::power;
use crate::winapi::*;
use crate::config::Config;

static STOP: AtomicBool = AtomicBool::new(false);
static STATUS_HANDLE: AtomicIsize = AtomicIsize::new(0);
static ENGINE_RUNNING: AtomicBool = AtomicBool::new(false);

/// 全局配置，由服务线程与 main 共享
static CFG: OnceLock<Config> = OnceLock::new();
static SIMULATE: AtomicBool = AtomicBool::new(false);

pub fn set_config(cfg: Config, simulate: bool) {
    let _ = CFG.set(cfg);
    SIMULATE.store(simulate, Ordering::Relaxed);
}

fn config() -> Option<&'static Config> {
    CFG.get()
}

unsafe extern "system" fn handler(
    control: DWORD,
    _event_type: DWORD,
    _event_data: LPVOID,
    _context: LPVOID,
) -> DWORD {
    match control {
        SERVICE_CONTROL_STOP | SERVICE_CONTROL_SHUTDOWN => {
            report(SERVICE_STOP_PENDING, 0);
            log::info("收到服务停止请求");
            STOP.store(true, Ordering::Relaxed);
            NO_ERROR
        }
        SERVICE_CONTROL_INTERROGATE => NO_ERROR,
        _ => NO_ERROR,
    }
}

fn report(state: DWORD, controls: DWORD) {
    let h = STATUS_HANDLE.load(Ordering::Relaxed);
    if h == 0 {
        return;
    }
    let mut st = SERVICE_STATUS {
        dwServiceType: SERVICE_WIN32_OWN_PROCESS,
        dwCurrentState: state,
        dwControlsAccepted: controls,
        dwWin32ExitCode: 0,
        dwServiceSpecificExitCode: 0,
        dwCheckPoint: 0,
        dwWaitHint: 0,
    };
    unsafe { SetServiceStatus(h as HANDLE, &mut st) };
}

unsafe extern "system" fn service_main(_argc: DWORD, _argv: *mut LPWSTR) {
    let name = wide("Nudge");
    let h = RegisterServiceCtrlHandlerExW(name.as_ptr(), Some(handler), std::ptr::null_mut());
    if h.is_null() {
        return;
    }
    STATUS_HANDLE.store(h as isize, Ordering::Relaxed);
    report(SERVICE_START_PENDING, 0);

    let Some(cfg) = config().cloned() else {
        log::error("服务启动缺少配置，直接停止");
        report(SERVICE_STOPPED, 0);
        return;
    };

    log::init(crate::config::log_path(), cfg.log_level);
    log::info(&format!("服务启动，版本 {}", crate::VERSION));

    if let Err(e) = power::enable_shutdown_privilege() {
        log::error(&format!("关机特权启用失败：{}（关机指令会失败）", e));
    }

    report(SERVICE_RUNNING, SERVICE_ACCEPT_STOP | SERVICE_ACCEPT_SHUTDOWN);

    let mut engine = Engine::new(cfg, SIMULATE.load(Ordering::Relaxed));
    log::info(&format!(
        "本机身份 {}（{}），协议 NRP v{}",
        engine.self_id_hex(),
        if engine.self_id_is_mac() {
            "主网卡 MAC"
        } else {
            "随机，网卡就绪后会自动更正"
        },
        crate::proto::VERSION
    ));
    ENGINE_RUNNING.store(true, Ordering::Relaxed);

    match crate::net::serve(&mut engine, &STOP) {
        Ok(()) => log::info("服务正常停止"),
        Err(e) => log::error(&format!("服务异常退出：{}", e)),
    }

    ENGINE_RUNNING.store(false, Ordering::Relaxed);
    report(SERVICE_STOPPED, 0);
}

/// 进入 SCM 分派循环，正常结束返回 0
pub fn run_dispatcher() -> i32 {
    let mut name = wide("Nudge");
    let table = [
        SERVICE_TABLE_ENTRYW {
            lpServiceName: name.as_mut_ptr(),
            lpServiceProc: Some(service_main),
        },
        SERVICE_TABLE_ENTRYW {
            lpServiceName: std::ptr::null_mut(),
            lpServiceProc: None,
        },
    ];
    let ok = unsafe { StartServiceCtrlDispatcherW(table.as_ptr()) };
    if ok == 0 {
        let e = unsafe { GetLastError() };
        // 1063 表示非 SCM 启动（本程序不提供面向用户的命令行，正常不会进入此处）
        if e == 1063 {
            crate::log::error("--service 只能在服务管理器里启动（1063）");
        } else {
            crate::log::error(&format!("服务分派失败，错误码 {}", e));
        }
        return 1;
    }
    0
}

/// 前台调试模式：不经 SCM，直接运行收包循环，Ctrl+C 结束
pub fn run_console(cfg: Config, simulate: bool) -> i32 {
    log::set_console_echo(true);
    log::init(crate::config::log_path(), cfg.log_level);
    log::info(&format!(
        "前台调试启动，版本 {}，模拟模式 {}",
        crate::VERSION,
        simulate
    ));

    if !simulate {
        if let Err(e) = power::enable_shutdown_privilege() {
            log::error(&format!("关机特权启用失败：{}", e));
        }
    }

    let mut engine = Engine::new(cfg, simulate);
    log::info(&format!(
        "本机身份 {}（{}），协议 NRP v{}",
        engine.self_id_hex(),
        if engine.self_id_is_mac() { "主网卡 MAC" } else { "随机，未取到 MAC" },
        crate::proto::VERSION
    ));
    match crate::net::serve(&mut engine, &STOP) {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("{}", e);
            1
        }
    }
}

/// 供外部（信号处理 / 测试）请求停止
pub fn request_stop() {
    STOP.store(true, Ordering::Relaxed);
}

pub fn is_running() -> bool {
    ENGINE_RUNNING.load(Ordering::Relaxed)
}
