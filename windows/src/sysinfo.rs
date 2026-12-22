//! 系统信息：主机名、网卡（MAC / IP / 类型）、Windows 版本。
//!
//! 结果缓存 60 秒：INFO 回执中的 IP 与 MAC 无需秒级更新，但不应长期过期
//! （笔记本插拔网线、DHCP 变更地址时须能反映）。

use std::sync::Mutex;
use std::time::{Duration, Instant};

use crate::winapi::{self, AdapterRaw, IF_TYPE_ETHERNET, IF_TYPE_IEEE80211};

#[derive(Debug, Clone)]
pub struct Iface {
    pub desc: String,
    pub mac: String,
    pub ip: String,
    pub if_type: u32,
}

impl Iface {
    /// 仅以太网视为 WOL 可用（无线唤醒依赖 WoWLAN，S5 状态下基本不可用）
    pub fn wol(&self) -> bool {
        self.if_type == IF_TYPE_ETHERNET
    }

    pub fn kind(&self) -> &'static str {
        match self.if_type {
            IF_TYPE_ETHERNET => "有线",
            IF_TYPE_IEEE80211 => "无线",
            _ => "其他",
        }
    }
}

struct Cache {
    at: Instant,
    list: Vec<Iface>,
}

static CACHE: Mutex<Option<Cache>> = Mutex::new(None);
const TTL: Duration = Duration::from_secs(60);

fn is_usable_ip(ip: &str) -> bool {
    !ip.is_empty() && ip != "0.0.0.0" && !ip.starts_with("127.") && !ip.starts_with("169.254.")
}

fn to_iface(a: &AdapterRaw) -> Option<Iface> {
    if a.mac.is_empty() || a.mac == "00:00:00:00:00:00" {
        return None;
    }
    let ip = a
        .ips
        .iter()
        .find(|s| is_usable_ip(s))
        .or_else(|| a.ips.first())
        .cloned()
        .unwrap_or_default();
    if !is_usable_ip(&ip) {
        return None;
    }
    Some(Iface {
        desc: a.desc.clone(),
        mac: a.mac.clone(),
        ip,
        if_type: a.if_type,
    })
}

/// 当前可用网卡列表，有线优先
pub fn interfaces() -> Vec<Iface> {
    {
        let g = CACHE.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(c) = g.as_ref() {
            if c.at.elapsed() < TTL {
                return c.list.clone();
            }
        }
    }
    let mut list: Vec<Iface> = winapi::adapters().iter().filter_map(to_iface).collect();
    // 有线网卡在前：安卓端优先采用第一条带 MAC 的记录
    list.sort_by_key(|i| if i.wol() { 0 } else { 1 });
    // 空列表不写缓存：开机时服务常比 DHCP 先起，此刻枚举不到带可用 IP 的网卡，
    // 若把空结果也缓存 60 秒，身份自愈会被这份空缓存卡住整分钟。
    if !list.is_empty() {
        let mut g = CACHE.lock().unwrap_or_else(|e| e.into_inner());
        *g = Some(Cache {
            at: Instant::now(),
            list: list.clone(),
        });
    }
    list
}

/// 主网卡，即 INFO 上报的网卡
pub fn primary_interface() -> Option<Iface> {
    interfaces().into_iter().next()
}

/// 虚拟网卡或隧道网卡的描述关键词，这些 MAC 不能作为本机身份
fn looks_virtual(desc: &str) -> bool {
    let d = desc.to_ascii_lowercase();
    const BAD: [&str; 13] = [
        "virtual",
        "vmware",
        "hyper-v",
        "vbox",
        "tap-",
        "vpn",
        "loopback",
        "bluetooth",
        "wan miniport",
        "teredo",
        "isatap",
        "wi-fi direct",
        "pseudo",
    ];
    BAD.iter().any(|k| d.contains(k)) || desc.contains("虚拟")
}

/// 只用于确定身份的网卡 MAC，不要求网卡已经拿到 IPv4。
///
/// 开机瞬间服务常比 DHCP 先起，`interfaces()` 会因为没有可用 IP 把整块网卡过滤掉，
/// 而身份只需要 MAC，链路一起来就有。缺了这条退路，服务会先用随机身份空等十几秒，
/// 这期间手机按真 MAC 发出的查询全部被判为不是本机。
///
/// 排序：已拿到可用 IP 的网卡最可信（等同于 `primary_interface`），其次是能读到 MAC 的
/// 有线网卡，再到其它物理网卡，最后才是虚拟网卡。同一块网卡在 DHCP 前后 MAC 不变，
/// 因此身份不会在拿到地址后跳变。
pub fn identity_mac() -> Option<String> {
    if let Some(i) = primary_interface() {
        return Some(i.mac);
    }
    let mut best: Option<(u8, String)> = None;
    for a in winapi::adapters() {
        if a.mac.is_empty() || a.mac == "00:00:00:00:00:00" {
            continue;
        }
        let rank = if looks_virtual(&a.desc) {
            2
        } else if a.if_type == IF_TYPE_ETHERNET {
            0
        } else {
            1
        };
        if best.as_ref().map_or(true, |(r, _)| rank < *r) {
            best = Some((rank, a.mac));
        }
    }
    best.map(|(_, mac)| mac)
}

pub fn hostname() -> String {
    winapi::hostname()
}

/// `Windows 11 23H2` 这一类字符串
pub fn os_name() -> String {
    let build = winapi::reg_string(
        r"SOFTWARE\Microsoft\Windows NT\CurrentVersion",
        "CurrentBuildNumber",
    )
    .and_then(|s| s.parse::<u32>().ok())
    .unwrap_or(0);
    let product = winapi::reg_string(
        r"SOFTWARE\Microsoft\Windows NT\CurrentVersion",
        "ProductName",
    )
    .unwrap_or_else(|| "Windows".to_string());
    let display = winapi::reg_string(
        r"SOFTWARE\Microsoft\Windows NT\CurrentVersion",
        "DisplayVersion",
    )
    .unwrap_or_default();

    // Windows 11 注册表仍记为 "Windows 10 ..."，只能依据内部版本号判断
    let family = if build >= 22000 {
        "Windows 11".to_string()
    } else if product.starts_with("Windows 10") {
        "Windows 10".to_string()
    } else {
        product
    };
    if display.is_empty() {
        family
    } else {
        format!("{} {}", family, display)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn usable_ip_filter() {
        assert!(!is_usable_ip(""));
        assert!(!is_usable_ip("0.0.0.0"));
        assert!(!is_usable_ip("127.0.0.1"));
        assert!(!is_usable_ip("169.254.3.4"));
        assert!(is_usable_ip("192.168.1.20"));
    }

    #[test]
    fn os_name_not_empty() {
        assert!(!os_name().is_empty());
    }

    #[test]
    fn wired_only_for_wol() {
        let wired = Iface {
            desc: "Intel".into(),
            mac: "AA:BB:CC:DD:EE:FF".into(),
            ip: "192.168.1.2".into(),
            if_type: IF_TYPE_ETHERNET,
        };
        let wifi = Iface {
            if_type: IF_TYPE_IEEE80211,
            ..wired.clone()
        };
        assert!(wired.wol());
        assert!(!wifi.wol());
    }

    /// 虚拟网卡的描述必须能被识别，避免身份落到 VMware 或 Hyper-V 的 MAC 上
    #[test]
    fn virtual_desc_detected() {
        assert!(looks_virtual("VMware Virtual Ethernet Adapter for VMnet8"));
        assert!(looks_virtual("Hyper-V Virtual Ethernet Adapter"));
        assert!(looks_virtual("TAP-Windows Adapter V9"));
        assert!(looks_virtual("Microsoft 虚拟 WiFi 适配器"));
        assert!(!looks_virtual("Realtek PCIe GbE Family Controller"));
        assert!(!looks_virtual("Intel(R) Wi-Fi 6E AX211 160MHz"));
    }

    /// 身份只要求 MAC：只要机器上有能读出 MAC 的网卡，就必须拿得到身份
    #[test]
    fn identity_mac_available_without_ip() {
        let has_mac = winapi::adapters()
            .iter()
            .any(|a| !a.mac.is_empty() && a.mac != "00:00:00:00:00:00");
        if has_mac {
            assert!(identity_mac().is_some(), "有网卡 MAC 却没取到身份");
        }
    }
}
