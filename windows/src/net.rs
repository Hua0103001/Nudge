//! 网络循环：绑定 UDP、接收报文、交由 Engine 处理、单播回包。

use std::net::{SocketAddr, UdpSocket};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use crate::engine::Engine;
use crate::log;

/// 运行收包循环，直至 stop 置位。
///
/// 返回 Err 表示绑定失败等致命错误，服务应立即停止。
pub fn serve(engine: &mut Engine, stop: &AtomicBool) -> Result<(), String> {
    let port = engine.port();
    let bind_addr = format!("0.0.0.0:{}", port);
    let sock = UdpSocket::bind(&bind_addr).map_err(|e| format!("绑定 {} 失败：{}", bind_addr, e))?;
    // 1 秒超时用于周期性检查停止标志，空闲时不占用 CPU
    sock.set_read_timeout(Some(Duration::from_millis(1000)))
        .map_err(|e| format!("设置读超时失败：{}", e))?;

    log::info(&format!(
        "已监听 {}（模拟模式：{}）",
        bind_addr,
        if engine.simulate() { "是" } else { "否" }
    ));

    let mut buf = [0u8; 2048];
    // 身份自愈节流：无需每次循环都枚举网卡
    let mut last_id_try = std::time::Instant::now();
    while !stop.load(Ordering::Relaxed) {
        // 开机初期网卡可能未就绪，身份先退化为随机值；此处每 2 秒尝试纠正一次，
        // 无论处于收包或空闲状态，均可自动恢复为真实 MAC。
        if !engine.self_id_is_mac() && last_id_try.elapsed() >= Duration::from_secs(2) {
            engine.refresh_identity();
            last_id_try = std::time::Instant::now();
        }
        // 每秒一次心跳：倒计时到点检查与配置热加载在此执行
        engine.tick();

        match sock.recv_from(&mut buf) {
            Ok((n, src)) => {
                if let Some(reply) = engine.handle(&buf[..n], &src.to_string()) {
                    if let Err(e) = sock.send_to(&reply, src) {
                        log::error(&format!("回包到 {} 失败：{}", src, e));
                    }
                }
            }
            Err(e) => match e.kind() {
                std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut => continue,
                // Windows 上 ICMP 端口不可达以 ConnectionReset 形式返回，忽略并继续监听
                std::io::ErrorKind::ConnectionReset
                | std::io::ErrorKind::ConnectionRefused
                | std::io::ErrorKind::ConnectionAborted => continue,
                _ => {
                    log::error(&format!("收包出错：{}", e));
                    // 偶发错误不退出，避免服务静默失效
                    continue;
                }
            },
        }
    }

    log::info("收包循环已退出");
    Ok(())
}

/// 绑定一次以确认端口可用（供自检），随后立即释放。
pub fn probe_port(port: u16) -> Result<(), String> {
    match UdpSocket::bind(("0.0.0.0", port)) {
        Ok(_) => Ok(()),
        Err(e) => Err(format!("{}", e)),
    }
}

/// 解析 ip:port，失败返回 None
pub fn parse_addr(s: &str) -> Option<SocketAddr> {
    s.parse::<SocketAddr>().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn occupied_port_is_detected() {
        let held = UdpSocket::bind(("0.0.0.0", 0)).unwrap();
        let p = held.local_addr().unwrap().port();
        assert!(probe_port(p).is_err(), "端口被占用时 probe 应失败");
        assert!(probe_port(0).is_ok(), "端口 0 由系统分配，必然可用");
    }

    #[test]
    fn parse_addr_roundtrip() {
        assert!(parse_addr("192.168.1.5:39741").is_some());
        assert!(parse_addr("nope").is_none());
    }
}
