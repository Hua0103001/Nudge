//! 已配对手机档案：记录配对过的手机、型号、最近通信时间与 IP。
//!
//! 存放于安装目录的 devices.toml，与 config.toml 同级，格式极简，异常行直接跳过：
//!
//! ```text
//! [[phone]]
//! id    = "A85E45112233"
//! model = "Xiaomi 14"
//! ip    = "192.168.1.23"
//! first = 1766000000
//! last  = 1766004321
//! ```
//!
//! 本文件仅作展示记录：手机能否下发指令，只取决于 config.toml 的
//! allow_senders。删除本文件不影响安全性，仅使配对卡列表暂时为空（再次收到
//! 该手机指令后恢复）。
//!
//! 型号取自手机配对时上报的 {"model":"…"}；旧版 App 未上报时退化为
//! 「手机 A85E」（ID 前四位）形式的别名，仍可区分不同手机。

use std::fs;
use std::io;
use std::path::PathBuf;

use crate::proto::{self, ID_LEN};

/// 单台手机的记录
#[derive(Debug, Clone, PartialEq)]
pub struct Phone {
    /// 手机端生成的 6 字节发送方 ID。非网卡 MAC。
    pub id: [u8; ID_LEN],
    /// 手机上报的型号，可为空
    pub model: String,
    /// 最近一次通信的来源 IP
    pub ip: String,
    /// 首次配对时间（Unix 秒）
    pub first: u32,
    /// 最近一次通信时间（Unix 秒）
    pub last: u32,
}

impl Phone {
    /// `AA:BB:CC:DD:EE:FF`
    pub fn id_hex(&self) -> String {
        proto::id_to_str(&self.id)
    }

    /// 列表行主标题：有型号用型号，无型号则取 ID 前四位作别名
    pub fn title(&self) -> String {
        let m = self.model.trim();
        if !m.is_empty() {
            return m.to_string();
        }
        let hex: String = self.id.iter().map(|b| format!("{:02X}", b)).collect();
        format!("手机 {}", &hex[..4])
    }

    /// IP 文本，未知时显示「（未知）」
    pub fn ip_text(&self) -> &str {
        if self.ip.is_empty() {
            "（未知）"
        } else {
            self.ip.as_str()
        }
    }
}

/// 将 t 距 now 的间隔转为可读文本
pub fn ago(t: u32, now: u32) -> String {
    if t == 0 {
        return "—".to_string();
    }
    let d = now.saturating_sub(t);
    match d {
        0..=59 => "刚刚".to_string(),
        60..=3_599 => format!("{} 分钟前", d / 60),
        3_600..=86_399 => format!("{} 小时前", d / 3_600),
        _ => format!("{} 天前", d / 86_400),
    }
}

/// 与配置文件同目录的 devices.toml
pub fn path() -> PathBuf {
    crate::config::data_dir().join("devices.toml")
}

/// 读取档案；文件不存在或无法读取时返回空列表。该文件非安全数据，损坏不应阻断流程。
pub fn load() -> Vec<Phone> {
    match fs::read_to_string(path()) {
        Ok(text) => parse(&text),
        Err(_) => Vec::new(),
    }
}

/// 清空全部记录，用于重新生成配对密钥后旧手机记录失效的场景
pub fn clear_all() {
    let _ = fs::remove_file(path());
}

/// 把白名单补齐进档案列表。
///
/// 服务新装或刚升级时 devices.toml 为空，而 allow_senders 中已有手机，
/// 此时列表不应显示为无手机配对，须将该手机列出（时间与 IP 未知），
/// 待其下次发指令后补全。
pub fn merge_allowed(list: &mut Vec<Phone>, allowed: &[[u8; ID_LEN]]) {
    for id in allowed {
        if !list.iter().any(|p| &p.id == id) {
            list.push(Phone {
                id: *id,
                model: String::new(),
                ip: String::new(),
                first: 0,
                last: 0,
            });
        }
    }
}

/// 覆写整份档案，用于托盘解绑后删除对应记录
pub fn save(list: &[Phone]) -> io::Result<()> {
    let p = path();
    if let Some(dir) = p.parent() {
        let _ = fs::create_dir_all(dir);
    }
    crate::config::write_atomic(&p, &render(list))
}

/// 解析存档文本
pub fn parse(text: &str) -> Vec<Phone> {
    let mut out: Vec<Phone> = Vec::new();
    let mut cur: Option<Phone> = None;

    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line.starts_with("[[") {
            if let Some(p) = cur.take() {
                if !is_zero(&p.id) {
                    out.push(p);
                }
            }
            cur = Some(Phone {
                id: [0u8; ID_LEN],
                model: String::new(),
                ip: String::new(),
                first: 0,
                last: 0,
            });
            continue;
        }
        let Some(p) = cur.as_mut() else { continue };
        let Some((k, v)) = line.split_once('=') else {
            continue;
        };
        let key = k.trim();
        let val = v.trim().trim_matches('"').trim_matches('\'');
        match key {
            "id" => {
                if let Some(id) = proto::id_from_str(val) {
                    p.id = id;
                }
            }
            "model" => p.model = val.to_string(),
            "ip" => p.ip = val.to_string(),
            "first" => p.first = val.parse().unwrap_or(0),
            "last" => p.last = val.parse().unwrap_or(0),
            _ => {}
        }
    }
    if let Some(p) = cur.take() {
        if !is_zero(&p.id) {
            out.push(p);
        }
    }
    out
}

fn is_zero(id: &[u8; ID_LEN]) -> bool {
    id.iter().all(|b| *b == 0)
}

/// 渲染成存档文本
pub fn render(list: &[Phone]) -> String {
    let mut out = String::from(
        "# 轻唤 Nudge 已配对手机记录（程序自动维护，删掉不影响配对功能）\n\
         # 是否允许下发指令仅取决于 config.toml 中的 allow_senders，本文件仅供查看。\n",
    );
    for p in list {
        let hex: String = p.id.iter().map(|b| format!("{:02X}", b)).collect();
        out.push_str(&format!(
            "\n[[phone]]\nid    = \"{}\"\nmodel = \"{}\"\nip    = \"{}\"\nfirst = {}\nlast  = {}\n",
            hex,
            p.model.replace('"', "'"),
            p.ip,
            p.first,
            p.last
        ));
    }
    out
}

/// 服务运行时登记表：内存持有一份，变更后按需落盘。
pub struct Registry {
    /// 为 None 时仅驻留内存（测试与模拟模式，不写盘）
    file: Option<PathBuf>,
    list: Vec<Phone>,
}

impl Registry {
    /// 供测试与模拟模式使用：不访问磁盘
    pub fn in_memory() -> Registry {
        Registry {
            file: None,
            list: Vec::new(),
        }
    }

    /// 以指定文件为后端的登记表
    pub fn open(file: PathBuf) -> Registry {
        let list = fs::read_to_string(&file)
            .map(|t| parse(&t))
            .unwrap_or_default();
        Registry {
            file: Some(file),
            list,
        }
    }

    pub fn phones(&self) -> &[Phone] {
        &self.list
    }

    /// 记录一次通信：新手机新建记录，已有手机更新时间与 IP。
    ///
    /// 返回 true 表示内容已变更，由调用方决定是否落盘。
    /// last 每 30 秒推进一次：即使手机每秒轮询，也不会频繁写入安装目录。
    pub fn touch(&mut self, id: &[u8; ID_LEN], model: Option<&str>, ip: &str, now: u32) -> bool {
        for p in self.list.iter_mut() {
            if &p.id != id {
                continue;
            }
            let mut dirty = false;
            if !ip.is_empty() && p.ip != ip {
                p.ip = ip.to_string();
                dirty = true;
            }
            if let Some(m) = model {
                let m = m.trim();
                if !m.is_empty() && p.model != m {
                    p.model = m.to_string();
                    dirty = true;
                }
            }
            if p.first == 0 {
                p.first = now;
                dirty = true;
            }
            if p.last == 0 || now.saturating_sub(p.last) >= 30 {
                p.last = now.max(p.last);
                dirty = true;
            }
            return dirty;
        }
        self.list.push(Phone {
            id: *id,
            model: model.map(|m| m.trim().to_string()).unwrap_or_default(),
            ip: ip.to_string(),
            first: now,
            last: now,
        });
        true
    }

    /// 仅保留仍在白名单内的手机，用于换密钥或手工修改配置后清理残留记录
    pub fn retain(&mut self, keep: impl Fn(&Phone) -> bool) -> bool {
        let before = self.list.len();
        self.list.retain(keep);
        let changed = before != self.list.len();
        if changed {
            if let Some(f) = &self.file {
                let _ = crate::config::write_atomic(f, &render(&self.list));
            }
        }
        changed
    }

    /// 落盘；无后端文件时不执行任何操作
    pub fn save(&self) -> io::Result<()> {
        match &self.file {
            Some(f) => {
                if let Some(dir) = f.parent() {
                    let _ = fs::create_dir_all(dir);
                }
                crate::config::write_atomic(f, &render(&self.list))
            }
            None => Ok(()),
        }
    }

    /// 清空并落盘，用于重新生成密钥时
    pub fn clear(&mut self) {
        self.list.clear();
        if let Some(f) = &self.file {
            let _ = fs::remove_file(f);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn phone(id: u8, model: &str, ip: &str, first: u32, last: u32) -> Phone {
        Phone {
            id: [id, 0x5E, 0x45, 0x11, 0x22, 0x33],
            model: model.to_string(),
            ip: ip.to_string(),
            first,
            last,
        }
    }

    #[test]
    fn roundtrip_keeps_every_field() {
        let list = vec![phone(0xA8, "Xiaomi 14", "192.168.1.23", 100, 200), phone(0xB1, "", "", 0, 5)];
        let back = parse(&render(&list));
        assert_eq!(back.len(), 2);
        assert_eq!(back[0].model, "Xiaomi 14");
        assert_eq!(back[0].ip, "192.168.1.23");
        assert_eq!(back[0].first, 100);
        assert_eq!(back[0].last, 200);
        assert_eq!(back[1].id, [0xB1, 0x5E, 0x45, 0x11, 0x22, 0x33]);
    }

    #[test]
    fn broken_lines_are_skipped() {
        let text = "\
# 注释
[[phone]]
id = \"不是十六进制\"
ip = \"1.2.3.4\"

[[phone]]
id = \"A85E45112233\"
model = \"Pixel 7\"
last = 42
乱码行
";
        let list = parse(text);
        assert_eq!(list.len(), 1, "ID 非法的记录应被丢掉");
        assert_eq!(list[0].model, "Pixel 7");
        assert_eq!(list[0].last, 42);
    }

    #[test]
    fn touch_creates_then_throttles_last_seen() {
        let mut reg = Registry::in_memory();
        let id = [0xA8, 0x5E, 0x45, 0x11, 0x22, 0x33];
        assert!(reg.touch(&id, Some("Xiaomi 14"), "192.168.1.23", 1000));
        assert_eq!(reg.phones().len(), 1);
        assert_eq!(reg.phones()[0].first, 1000);

        // 5 秒后再收一包：时间戳未变，不应落盘
        assert!(!reg.touch(&id, None, "192.168.1.23", 1005));
        assert_eq!(reg.phones()[0].last, 1000);

        // 40 秒后：时间戳推进
        assert!(reg.touch(&id, None, "192.168.1.23", 1040));
        assert_eq!(reg.phones()[0].last, 1040);

        // IP 变更：立即更新
        assert!(reg.touch(&id, None, "192.168.1.99", 1041));
        assert_eq!(reg.phones()[0].ip, "192.168.1.99");

        // 旧版 App 未携带型号，已有型号不应被空值覆盖
        assert!(!reg.touch(&id, Some("   "), "192.168.1.99", 1042));
        assert_eq!(reg.phones()[0].model, "Xiaomi 14");
    }

    #[test]
    fn retain_drops_phones_not_allowed() {
        let mut reg = Registry::in_memory();
        reg.touch(&[1, 1, 1, 1, 1, 1], None, "10.0.0.2", 10);
        reg.touch(&[2, 2, 2, 2, 2, 2], None, "10.0.0.3", 10);
        assert_eq!(reg.phones().len(), 2);
        assert!(reg.retain(|p| p.id == [1, 1, 1, 1, 1, 1]));
        assert_eq!(reg.phones().len(), 1);
        assert!(!reg.retain(|_| true), "没有变化就不该报脏");
    }

    #[test]
    fn ago_reads_naturally() {
        let now = 1_000_000u32;
        assert_eq!(ago(0, now), "—");
        assert_eq!(ago(now - 10, now), "刚刚");
        assert_eq!(ago(now - 300, now), "5 分钟前");
        assert_eq!(ago(now - 7_200, now), "2 小时前");
        assert_eq!(ago(now - 3 * 86_400, now), "3 天前");
        // 时钟回拨（now < t）时不得产生异常大的间隔值
        assert_eq!(ago(now + 5_000, now), "刚刚");
    }

    #[test]
    fn merge_allowed_lists_whitelisted_phones_without_history() {
        let mut list = vec![phone(0xA8, "Xiaomi 14", "192.168.1.23", 1, 2)];
        merge_allowed(&mut list, &[[0xA8, 0x5E, 0x45, 0x11, 0x22, 0x33], [0x0C, 0x0D, 0x0E, 0x0F, 0x10, 0x11]]);
        assert_eq!(list.len(), 2, "白名单里没档案的手机也要出现");
        assert_eq!(list[1].id, [0x0C, 0x0D, 0x0E, 0x0F, 0x10, 0x11]);
        assert_eq!(list[1].last, 0);
        assert_eq!(list[1].title(), "手机 0C0D");
        // 已有记录不重复添加
        merge_allowed(&mut list, &[[0xA8, 0x5E, 0x45, 0x11, 0x22, 0x33]]);
        assert_eq!(list.len(), 2);
    }

    #[test]
    fn registry_persists_to_disk() {
        let dir = std::env::temp_dir().join(format!("nudge-dev-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let file = dir.join("devices.toml");

        let mut reg = Registry::open(file.clone());
        assert!(reg.phones().is_empty(), "文件不存在时是空档案");
        let id = [0xA8, 0x5E, 0x45, 0x11, 0x22, 0x33];
        assert!(reg.touch(&id, Some("Xiaomi 14"), "192.168.1.23", 1000));
        reg.save().expect("应能写进临时目录");

        // 重新打开文件，等价于服务重启或托盘另一进程读取
        let again = Registry::open(file.clone());
        assert_eq!(again.phones().len(), 1);
        assert_eq!(again.phones()[0].model, "Xiaomi 14");
        assert_eq!(again.phones()[0].ip, "192.168.1.23");
        assert_eq!(again.phones()[0].first, 1000);

        // clear 删除文件，下次读取结果为空
        let mut reg2 = Registry::open(file.clone());
        reg2.clear();
        assert!(!file.exists(), "clear 应删掉档案文件");
        assert!(Registry::open(file).phones().is_empty());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn title_falls_back_to_id_alias() {
        let p = phone(0xA8, "", "", 1, 2);
        assert_eq!(p.title(), "手机 A85E");
        assert_eq!(p.ip_text(), "（未知）");
        let named = phone(0xA8, "Xiaomi 14", "1.2.3.4", 1, 2);
        assert_eq!(named.title(), "Xiaomi 14");
    }
}
