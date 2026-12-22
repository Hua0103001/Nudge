//! 轻唤（Nudge）· 局域网遥控开关机 · Windows 端
//!
//! 模块划分：
//! - `proto`   协议编解码 + HMAC + 防重放（M1，已完成）
//! - `winapi`  Win32 FFI（零依赖）
//! - `config`  安装目录里的 `config.toml`（exe 旁边）
//! - `devices` 已配对手机的档案（安装目录里的 `devices.toml`，给配对卡列表用）
//! - devices 已配对手机档案（安装目录里的 devices.toml，供配对卡列表）
//! - `log`     文件日志 + 轮转
//! - `sysinfo` 主机名 / 网卡 / 系统版本（带 60 秒缓存）
//! - `power`   关机与取消（需要 SeShutdownPrivilege）
//! - `engine`  协议状态机（与网络、SCM 解耦，可单测）
//! - `net`     UDP 收包循环
//! - `service` SCM 注册与控制处理器
//! - `tray`    任务栏小图标（登录后运行，显示配对密钥）
//! - ui      关机倒计时窗口（由服务在用户桌面拉起，含取消按钮）
//! - `icon`    编译进 exe 的托盘图标（nudge.ico）
//! - diag    自检报告

pub mod config;
pub mod devices;
pub mod diag;
pub mod engine;
pub mod icon;
pub mod log;
pub mod net;
pub mod pairkey;
pub mod power;
pub mod proto;
pub mod service;
pub mod sysinfo;
pub mod tray;
pub mod ui;
pub mod winapi;

pub const VERSION: &str = "1.0.0";

/// 服务名（SCM 里看到的名字）
pub const SERVICE_NAME: &str = "Nudge";
/// 服务显示名
pub const SERVICE_DISPLAY: &str = "轻唤 Nudge";
