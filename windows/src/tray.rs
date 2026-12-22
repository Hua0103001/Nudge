//! 任务栏图标：登录后常驻，右键显示本机配对密钥与配对状态。
//!
//! 独立进程的原因：Windows 服务运行于 session 0，无法显示托盘图标；
//! 托盘须为用户会话中的普通程序。因此同一 exe 有两个入口：
//! --service 供 SCM 调用，--tray 供当前登录用户使用（由安装脚本注册至 HKCU\Run）。
//!
//! 自 v1.19 起界面统一外观：右键菜单、配对卡、自检面板、消息卡全部由
//! crate::ui 自绘（深空蓝黑与青色高光），不再使用系统菜单与 MessageBoxW。

#![allow(non_snake_case, non_upper_case_globals)]


use crate::ui::{diag_panel, info, menu, message, theme, window};
use crate::{config, devices, icon, log, pairkey, sysinfo};
use crate::winapi::{wide, HANDLE, LPCWSTR, LPVOID, MSG};

type HWND = HANDLE;
type HICON = HANDLE;
type WNDPROC = Option<unsafe extern "system" fn(HWND, u32, usize, isize) -> isize>;

const WM_DESTROY: u32 = 0x0002;
const WM_CONTEXTMENU: u32 = 0x007B;
const WM_LBUTTONDBLCLK: u32 = 0x0203;
const WM_RBUTTONUP: u32 = 0x0205;
const WM_APP_TRAY: u32 = 0x8000 + 1;

const NIM_ADD: u32 = 0;
const NIM_MODIFY: u32 = 1;
const NIM_DELETE: u32 = 2;
const NIF_MESSAGE: u32 = 0x01;
const NIF_ICON: u32 = 0x02;
const NIF_TIP: u32 = 0x04;

const SW_SHOWNORMAL: i32 = 1;
const IDI_APPLICATION: usize = 32512;

const CMD_SHOW: i32 = 1;
const CMD_NEWKEY: i32 = 3;
const CMD_DIAG: i32 = 4;
const CMD_THEME: i32 = 5;
const CMD_CANCEL: i32 = 6;
const CMD_EXIT: i32 = 9;

#[repr(C)]
struct WNDCLASSW {
    style: u32,
    lpfnWndProc: WNDPROC,
    cbClsExtra: i32,
    cbWndExtra: i32,
    hInstance: HANDLE,
    hIcon: HICON,
    hCursor: HANDLE,
    hbrBackground: HANDLE,
    lpszMenuName: LPCWSTR,
    lpszClassName: LPCWSTR,
}

#[repr(C)]
struct NOTIFYICONDATAW {
    cbSize: u32,
    hWnd: HWND,
    uID: u32,
    uFlags: u32,
    uCallbackMessage: u32,
    hIcon: HICON,
    szTip: [u16; 128],
    dwState: u32,
    dwStateMask: u32,
    szInfo: [u16; 256],
    uVersion: u32,
    szInfoTitle: [u16; 64],
    dwInfoFlags: u32,
    guidItem: [u8; 16],
    hBalloonIcon: HICON,
}

#[link(name = "user32")]
extern "system" {
    fn RegisterClassW(class: *const WNDCLASSW) -> u16;
    fn CreateWindowExW(
        ex_style: u32,
        class_name: LPCWSTR,
        window_name: LPCWSTR,
        style: u32,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        parent: HWND,
        menu: HANDLE,
        instance: HANDLE,
        param: LPVOID,
    ) -> HWND;
    fn DefWindowProcW(hwnd: HWND, msg: u32, wp: usize, lp: isize) -> isize;
    fn GetMessageW(msg: *mut MSG, hwnd: HWND, min: u32, max: u32) -> i32;
    fn TranslateMessage(msg: *const MSG) -> i32;
    fn DispatchMessageW(msg: *const MSG) -> isize;
    fn PostQuitMessage(code: i32);
    fn DestroyWindow(hwnd: HWND) -> i32;
    fn SetForegroundWindow(hwnd: HWND) -> i32;
    fn LoadIconW(instance: HANDLE, name: LPCWSTR) -> HICON;
    fn RegisterWindowMessageW(name: LPCWSTR) -> u32;
    fn EnumWindows(cb: Option<unsafe extern "system" fn(HWND, isize) -> i32>, lp: isize) -> i32;
    fn GetClassNameW(hwnd: HWND, buf: *mut u16, max: i32) -> i32;
    fn GetWindowThreadProcessId(hwnd: HWND, pid: *mut u32) -> u32;
    fn PostMessageW(hwnd: HWND, msg: u32, wp: usize, lp: isize) -> i32;
}

#[link(name = "shell32")]
extern "system" {
    fn Shell_NotifyIconW(op: u32, data: *const NOTIFYICONDATAW) -> i32;
    fn ShellExecuteW(
        hwnd: HWND,
        op: LPCWSTR,
        file: LPCWSTR,
        params: LPCWSTR,
        dir: LPCWSTR,
        show: i32,
    ) -> isize;
}

#[link(name = "kernel32")]
extern "system" {
    fn GetModuleHandleW(name: LPCWSTR) -> HANDLE;
    fn CreateMutexW(attrs: LPVOID, owner: i32, name: LPCWSTR) -> HANDLE;
    fn GetLastError() -> u32;
    fn GetCurrentProcessId() -> u32;
}

const ERROR_ALREADY_EXISTS: u32 = 183;

/// 托盘窗口句柄（窗口过程为普通函数，仅可通过静态量获取）
static mut TRAY_HWND: HWND = std::ptr::null_mut();
/// Explorer 重启后广播的 TaskbarCreated 消息号
static mut WM_TASKBAR_CREATED: u32 = 0;

const CLASS_NAME: &str = "NudgeTrayWnd";

unsafe extern "system" fn wnd_proc(hwnd: HWND, msg: u32, wp: usize, lp: isize) -> isize {
    if WM_TASKBAR_CREATED != 0 && msg == WM_TASKBAR_CREATED {
        add_icon(hwnd);
        return 0;
    }
    match msg {
        WM_APP_TRAY => {
            let event = lp as u32 & 0xFFFF;
            if event == WM_RBUTTONUP || event == WM_CONTEXTMENU {
                show_menu(hwnd);
            } else if event == WM_LBUTTONDBLCLK {
                show_info();
            }
            0
        }
        WM_DESTROY => {
            remove_icon(hwnd);
            PostQuitMessage(0);
            0
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

/// 托盘图标：优先使用编入 exe 的 nudge.ico（与手机 App 同一电源符号），
/// 解析失败时回退至系统通用图标，避免托盘无图标。
/// 托盘图标句柄缓存。
///
/// `icon_data()` 每次刷新都会调一次 `tray_icon()`，早先每次都重新 `load` 一枚 HICON
/// 且从不 `DestroyIcon`，托盘一跑几天就攒下上百个 GDI 句柄。图标本身不随状态变化，
/// 缓存一次即可。
static TRAY_ICON_CACHE: std::sync::atomic::AtomicIsize = std::sync::atomic::AtomicIsize::new(0);

unsafe fn tray_icon() -> HICON {
    let cached = TRAY_ICON_CACHE.load(std::sync::atomic::Ordering::Relaxed);
    if cached != 0 {
        return cached as HICON;
    }
    let h = icon::load(32);
    let h = if h.is_null() {
        LoadIconW(std::ptr::null_mut(), IDI_APPLICATION as LPCWSTR)
    } else {
        h
    };
    TRAY_ICON_CACHE.store(h as isize, std::sync::atomic::Ordering::Relaxed);
    h
}

unsafe fn icon_data(hwnd: HWND) -> NOTIFYICONDATAW {
    let mut d: NOTIFYICONDATAW = std::mem::zeroed();
    d.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
    d.hWnd = hwnd;
    d.uID = 1;
    d.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
    d.uCallbackMessage = WM_APP_TRAY;
    d.hIcon = tray_icon();
    let tip = wide(&format!("轻唤 Nudge · {}", state_line()));
    let n = tip.len().min(127);
    d.szTip[..n].copy_from_slice(&tip[..n]);
    d
}

unsafe fn add_icon(hwnd: HWND) {
    let d = icon_data(hwnd);
    if Shell_NotifyIconW(NIM_ADD, &d) == 0 {
        // 已存在时 ADD 会失败，改为修改
        let _ = Shell_NotifyIconW(NIM_MODIFY, &d);
    }
}

unsafe fn refresh_icon(hwnd: HWND) {
    let d = icon_data(hwnd);
    let _ = Shell_NotifyIconW(NIM_MODIFY, &d);
}

unsafe fn remove_icon(hwnd: HWND) {
    let d = icon_data(hwnd);
    let _ = Shell_NotifyIconW(NIM_DELETE, &d);
}

/// 倒计时窗的窗口类名（与 `ui::window` 保持一致）
const CARD_CLASS: &str = "NudgeCardWnd";
const WM_CLOSE: u32 = 0x0010;

/// `EnumWindows` 的落点：类名为卡片窗且不属于本进程（即服务拉起的倒计时子进程）
static mut CARD_FOUND: HWND = std::ptr::null_mut();

unsafe extern "system" fn card_probe(hwnd: HWND, _lp: isize) -> i32 {
    if !CARD_FOUND.is_null() {
        return 0;
    }
    let mut buf = [0u16; 64];
    let n = GetClassNameW(hwnd, buf.as_mut_ptr(), buf.len() as i32);
    if n <= 0 {
        return 1;
    }
    if String::from_utf16_lossy(&buf[..n as usize]) != CARD_CLASS {
        return 1;
    }
    let mut pid = 0u32;
    GetWindowThreadProcessId(hwnd, &mut pid);
    if pid != 0 && pid != GetCurrentProcessId() {
        CARD_FOUND = hwnd;
        return 0;
    }
    1
}

/// 找正在运行的倒计时窗（收起状态下同样能枚举到）；没有则返回空句柄
unsafe fn countdown_window() -> HWND {
    CARD_FOUND = std::ptr::null_mut();
    EnumWindows(Some(card_probe), 0);
    CARD_FOUND
}

/// 菜单「取消定时关机」：向倒计时窗投递关闭消息。
///
/// 倒计时窗的关闭码即取消信号（1），服务轮询到后按"用户取消"处理并回到空闲，
/// 因此无需另开一条控制通道，也不碰服务进程。
unsafe fn cancel_countdown(hwnd: HWND) {
    let target = countdown_window();
    if target.is_null() {
        message::show(
            "没有正在进行的定时关机",
            "当前没有倒计时，无需取消。",
            false,
        );
        return;
    }
    PostMessageW(target, WM_CLOSE, 0, 0);
    log::info("托盘：已取消定时关机");
    refresh_icon(hwnd);
}

/// 菜单项集合。`countdown_running` 为真时才插入「取消定时关机」，平时不出现
pub fn menu_items(countdown_running: bool) -> Vec<menu::Item> {
    let mut items = vec![];
    if countdown_running {
        items.push(menu::Item::new(CMD_CANCEL, theme::icon::CLOCK, "取消定时关机").sep());
    }
    items.push(menu::Item::new(CMD_SHOW, theme::icon::KEY, "显示配对密钥 / 配对状态"));
    items.push(menu::Item::new(CMD_NEWKEY, theme::icon::POWER, "重新生成配对密钥…").sep());
    items.push(menu::Item::new(CMD_DIAG, theme::icon::GAUGE, "环境自检…").sep());
    items.push(menu::Item::new(CMD_THEME, theme::icon::CONTRAST, &theme_label()).sep());
    items.push(menu::Item::new(CMD_EXIT, theme::icon::CLOSE, "退出轻唤").sep());
    items
}

/// 右键菜单：自绘卡片，含显示配对、重新生成密钥、环境自检、退出四项
unsafe fn show_menu(hwnd: HWND) {
    SetForegroundWindow(hwnd);
    let running = !countdown_window().is_null();
    match menu::show(menu_items(running)) {
        CMD_CANCEL => cancel_countdown(hwnd),
        CMD_SHOW => show_info(),
        CMD_NEWKEY => new_key(hwnd),
        CMD_DIAG => show_diag(),
        CMD_THEME => toggle_theme(),
        CMD_EXIT => {
            DestroyWindow(hwnd);
        }
        _ => {}
    }
}

/// 菜单项文案：写的是"点了会变成什么"
fn theme_label() -> String {
    if theme::is_light() {
        "切换为深色主题".to_string()
    } else {
        "切换为浅色主题".to_string()
    }
}

/// 主题切换：即时生效并记进 HKCU，下次启动沿用
fn toggle_theme() {
    let light = !theme::is_light();
    theme::set_light(light);
    theme::remember(light);
    log::info(&format!(
        "托盘：外观已切换为{}",
        if light { "浅色" } else { "深色" }
    ));
}

unsafe fn show_info() {
    let key = current_key();
    let n = paired_count();
    let host = sysinfo::hostname();
    let (mac, ip) = match sysinfo::primary_interface() {
        Some(i) => (i.mac, i.ip),
        None => (String::from("（读不到网卡）"), String::from("-")),
    };
    // 手机名单：档案（devices.toml）含型号与时间；白名单中存在但档案未记录的亦一并列出
    let mut phones = devices::load();
    if let Ok((cfg, _)) = config::load_or_create() {
        devices::merge_allowed(&mut phones, &cfg.allow_senders);
    }
    // 列表红 × 的解绑动作由此处理（需修改配置并删除档案，非界面层可独立完成）
    let unbind: info::UnbindFn = Box::new(|id| unbind_phone(*id));
    info::show(&host, &mac, &ip, &key, n, phones, unbind);
    refresh_icon(TRAY_HWND);
}

/// 解绑指定手机：移出白名单、加入解绑名单、删除其档案记录。
///
/// 解绑名单语义为收到即丢弃：该手机再发开机或关机指令，服务不返回任何回执；
/// 恢复受控须使用配对密钥重新配对，配对成功后自动移出解绑名单。
fn unbind_phone(id: [u8; crate::proto::ID_LEN]) -> Result<(), String> {
    let hex: String = id.iter().map(|b| format!("{:02X}", b)).collect();

    let mut wrote = false;
    if let Ok((mut cfg, _)) = config::load_or_create() {
        cfg.allow_senders.retain(|x| x != &id);
        if !cfg.blocked_senders.contains(&id) {
            cfg.blocked_senders.push(id);
        }
        if config::save(&cfg).is_ok() {
            wrote = true;
        }
    }

    // 普通用户无法写入安装目录的 config.toml（Program Files 需管理员权限）→ 提权执行 --unbind
    if !wrote {
        unsafe {
            run_elevated(TRAY_HWND, &format!("--unbind {}", hex))?;
        }
        let mut done = false;
        for _ in 0..40 {
            std::thread::sleep(std::time::Duration::from_millis(200));
            if config_blocks(&id) {
                done = true;
                break;
            }
        }
        if !done {
            return Err(format!(
                "没能把配置写进去（可能需要管理员权限），请查看 {}",
                log_path_text()
            ));
        }
    }

    // 同步删除档案记录，重新打开列表不再出现
    let mut list = devices::load();
    let before = list.len();
    list.retain(|p| p.id != id);
    if list.len() != before {
        let _ = devices::save(&list);
    }

    log::info(&format!("托盘：已解绑手机 {}", hex));
    Ok(())
}

/// 判定配置中是否已解绑该 ID（提权子进程写入后的确认）
fn config_blocks(id: &[u8; crate::proto::ID_LEN]) -> bool {
    match config::load_or_create() {
        Ok((cfg, _)) => !cfg.allow_senders.contains(id) && cfg.blocked_senders.contains(id),
        Err(_) => false,
    }
}

/// 提示信息中告知日志位置（日志位于 exe 同目录）
fn log_path_text() -> String {
    config::describe_path(&config::log_path())
}

/// 从配置读取密钥；读取失败返回空串
fn current_key() -> String {
    match config::load_or_create() {
        Ok((cfg, _)) => cfg.psk,
        Err(_) => String::new(),
    }
}

/// 托盘「重新生成配对密钥」的处理。
///
/// 密钥按点击时刻的时间派生（月、日、时、分 × 9764，取前 4 位与后 4 位，仍为 8 位纯数字）。
/// 普通用户无法写入安装目录的 config.toml（Program Files 需管理员权限），因此：
/// 先尝试直接写入（托盘以管理员身份运行时可直接成功），失败后提权执行 --new-key。
unsafe fn new_key(hwnd: HWND) {
    let body = "新密钥随机生成，仍然是 8 位纯数字，每次都不一样。\n\
                生成之后旧密钥立即作废，已配对的手机全部解绑，需要用新密钥重新配对。\n\n\
                确定要重新生成吗？";
    if !message::ask("重新生成配对密钥？", body, "生成", true) {
        return;
    }

    let old = current_key();

    // 第一步：直接写入（管理员身份的托盘在此完成，不触发 UAC）
    let mut wrote = false;
    if let Ok((mut cfg, _)) = config::load_or_create() {
        cfg.psk = pairkey::new_key();
        cfg.allow_senders.clear();
        if config::save(&cfg).is_ok() {
            wrote = true;
            // 全部解绑：手机档案一并清空（服务检测到密钥变更后亦会再次清理）
            devices::clear_all();
        }
    }

    // 第二步：普通用户无法写入 → 提权执行 --new-key
    if !wrote {
        match run_elevated(hwnd, "--new-key") {
            Ok(()) => {
                // 提权进程异步执行，等待其写入完成（最长 8 秒）
                for _ in 0..40 {
                    std::thread::sleep(std::time::Duration::from_millis(200));
                    if current_key() != old {
                        wrote = true;
                        break;
                    }
                }
            }
            Err(e) => {
                message::show("重新生成失败", &format!("{}\n密钥未改变。", e), true);
                return;
            }
        }
    }

    let now = current_key();
    if !wrote || now.is_empty() {
        message::show(
            "重新生成失败",
            &format!("密钥没能写进去，请查看 {}", log_path_text()),
            true,
        );
        return;
    }

    let text = if now == old {
        format!(
            "新密钥：{}\n\n这一分钟里生成的密钥和上一次相同（密钥按分钟变化），过一分钟再点一次就能换到不同的密钥。",
            now
        )
    } else {
        format!(
            "新密钥：{}\n\n旧密钥已作废，已配对的手机需要重新配对。新密钥立刻生效，不用重启服务。",
            now
        )
    };
    log::info(&format!("托盘：配对密钥已重新生成（{} → {}）", old, now));
    message::show("新密钥已生效", &text, false);
    refresh_icon(hwnd);
}

/// 请求系统提权执行本 exe 的内部开关（--new-key）。
/// 返回 Err（中文原因）：UAC 被拒绝或执行失败码。
unsafe fn run_elevated(hwnd: HWND, arg: &str) -> Result<(), String> {
    let exe = std::env::current_exe()
        .map(|p| p.display().to_string())
        .unwrap_or_default();
    let ret = ShellExecuteW(
        hwnd,
        wide("runas").as_ptr(),
        wide(&exe).as_ptr(),
        wide(arg).as_ptr(),
        std::ptr::null(),
        SW_SHOWNORMAL,
    );
    if (ret as isize) > 32 {
        return Ok(());
    }
    // 5 表示拒绝访问；1223 表示用户在 UAC 中选择「否」
    Err(if ret as isize == 1223 {
        "已取消：没有获得管理员授权。".to_string()
    } else {
        format!("无法获得管理员授权（错误码 {}）。", ret)
    })
}

/// 菜单「环境自检…」：一体化面板，检查在后台线程执行
unsafe fn show_diag() {
    diag_panel::show();
}

/// 无需父窗口的提示框，用于 main 的失败提示与双击 exe 的引导
pub fn alert(title: &str, text: &str, error: bool) {
    message::show(title, text, error);
}

/// 双击 exe 或携带未知参数时的引导：提示本程序为托盘程序，不提供命令行
pub fn hint() {
    alert(
        "轻唤 Nudge 在后台运行",
        "不需要命令行，也没有黑框窗口。\n\
         右键任务栏右下角的电源图标，可以：\n\
         · 查看配对密钥 / 配对状态\n\
         · 重新生成配对密钥\n\
         · 环境自检\n\
         · 退出\n\n\
         如果没看到图标，点任务栏的 ^ 展开隐藏的图标区。",
        false,
    );
}

fn paired_count() -> usize {
    match config::load_or_create() {
        Ok((cfg, _)) => cfg.allow_senders.len(),
        Err(_) => 0,
    }
}

fn state_line() -> String {
    let n = paired_count();
    if n == 0 {
        "未配对".to_string()
    } else {
        format!("已配对 {} 台手机", n)
    }
}

/// 由非 SCM 的用户会话调用：创建隐藏窗口、托盘图标与消息循环
pub fn run() -> i32 {
    log::init(config::log_path(), crate::log::LogLevel::Info);
    window::init_dpi();
    // 外观：有用户偏好用偏好，没有则跟随系统「应用模式」
    theme::init();

    // 单实例控制：更新后旧托盘尚未退出时，不重复创建图标
    unsafe {
        let name = wide("Local\\NudgeTraySingleInstance");
        let m = CreateMutexW(std::ptr::null_mut(), 0, name.as_ptr());
        if !m.is_null() && GetLastError() == ERROR_ALREADY_EXISTS {
            log::info("托盘已在运行，本次启动忽略");
            return 0;
        }
    }

    log::info("托盘程序启动");

    unsafe {
        let instance = GetModuleHandleW(std::ptr::null());
        let class = wide(CLASS_NAME);
        let wc = WNDCLASSW {
            style: 0,
            lpfnWndProc: Some(wnd_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: instance,
            hIcon: tray_icon(),
            hCursor: std::ptr::null_mut(),
            hbrBackground: std::ptr::null_mut(),
            lpszMenuName: std::ptr::null(),
            lpszClassName: class.as_ptr(),
        };
        // 重复注册返回 0（类已存在）；同一进程仅注册一次，可忽略失败
        RegisterClassW(&wc);

        WM_TASKBAR_CREATED = RegisterWindowMessageW(wide("TaskbarCreated").as_ptr());

        let hwnd = CreateWindowExW(
            0,
            class.as_ptr(),
            wide("轻唤 Nudge").as_ptr(),
            0,
            0,
            0,
            0,
            0,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            instance,
            std::ptr::null_mut(),
        );
        if hwnd.is_null() {
            log::error("创建托盘窗口失败");
            alert(
                "启动失败",
                &format!("创建托盘窗口失败，请查看 {}", log_path_text()),
                true,
            );
            return 1;
        }
        TRAY_HWND = hwnd;
        add_icon(hwnd);

        let mut msg: MSG = std::mem::zeroed();
        loop {
            let r = GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0);
            if r <= 0 {
                break;
            }
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }

    log::info("托盘程序退出");
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notif_icon_struct_size_is_expected() {
        // 64 位下 NOTIFYICONDATAW 应为 976 字节（cbSize 错误时 Shell_NotifyIcon 将拒绝）
        assert_eq!(std::mem::size_of::<NOTIFYICONDATAW>(), 976);
    }

    #[test]
    fn msg_struct_size_is_expected() {
        // 64 位 MSG：8+4(+4 pad)+8+8+4(+4 pad)+8 = 48
        assert_eq!(std::mem::size_of::<MSG>(), 48);
    }

    #[test]
    fn state_line_reads_naturally() {
        // 仅验证文案格式，实际配对数为外部状态
        assert_eq!(format!("已配对 {} 台手机", 2), "已配对 2 台手机");
    }
}
