//! 电脑端界面表现层（自 v1.19 起整体重做）。
//!
//! 四个界面 + 一个通用消息卡 + 安装向导：
//! - countdown 收到关机指令后的倒计时卡（环形进度、大数字、取消按钮）
//! - [`info`]      托盘「显示配对密钥 / 配对状态」
//! - diag_panel 托盘「环境自检…」
//! - menu      托盘右键菜单（自绘，不使用系统菜单）
//! - message   通用提示卡，替代 MessageBoxW
//! - [`setup`]     安装 / 卸载向导（v1.28 起替代 NSIS 库存界面，支持自定义安装位置）
//! 全部以 GDI+ 绘制于分层窗口，零第三方依赖；窗口能力见 window 模块。

pub mod countdown;
pub mod diag_panel;
pub mod gdiplus;
pub mod info;
pub mod menu;
pub mod message;
pub mod setup;
pub mod theme;
pub mod window;

pub use window::{Act, Anchor, Options, Screen};
