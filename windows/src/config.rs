//! 配置：随程序存放的 config.toml（安装目录，通常为 C:\Program Files\Nudge\config.toml）
//!
//! 仅支持本程序所需的极简 TOML 子集：key = value、# 注释、字符串、整数、布尔。
//! 不引入 toml crate，以免为单个配置文件带入完整解析器与依赖树。
//!
//! 例外仅为 Windows 强制要求项（服务注册于 SCM、防火墙规则于 WFP、托盘自启于注册表），
//! 程序自身的配置与日志一律置于 exe 所在目录，不写入 %ProgramData% 等位置。

use std::fs;
use std::path::{Path, PathBuf};

use crate::log::LogLevel;

#[derive(Debug, Clone)]
pub struct Config {
    pub port: u16,
    pub psk: String,
    pub allow_cancel: bool,
    pub log_level: LogLevel,
    /// 允许下发指令的发送方 ID（6 字节）。为空表示不限制
    pub allow_senders: Vec<[u8; crate::proto::ID_LEN]>,
    /// 已解绑的发送方 ID：报文收到即丢弃，仅在重新配对后移出本名单
    pub blocked_senders: Vec<[u8; crate::proto::ID_LEN]>,
}

/// 手机端未携带 delay 字段（旧版 App）时的兜底秒数
pub const DEFAULT_DELAY_SECS: u32 = 10;
/// 手机端可请求的最长倒计时：24 小时（定时关机上限 23:59:59）
pub const MAX_DELAY_SECS: u32 = 86_400;

impl Default for Config {
    fn default() -> Self {
        Config {
            port: crate::proto::DEFAULT_PORT,
            psk: String::new(),
            allow_cancel: true,
            log_level: LogLevel::Info,
            allow_senders: Vec::new(),
            blocked_senders: Vec::new(),
        }
    }
}

impl Config {
    /// 发送方是否被允许。名单为空表示不限制，但已解绑者始终不放行。
    pub fn sender_allowed(&self, id: &[u8; crate::proto::ID_LEN]) -> bool {
        if self.sender_blocked(id) {
            return false;
        }
        self.allow_senders.is_empty() || self.allow_senders.iter().any(|x| x == id)
    }

    /// 是否已被用户解绑。该 ID 的报文一律丢弃，且不返回拒绝回执。
    pub fn sender_blocked(&self, id: &[u8; crate::proto::ID_LEN]) -> bool {
        self.blocked_senders.iter().any(|x| x == id)
    }
}

/// 数据目录即 exe 所在目录（安装后为 C:\Program Files\Nudge）。
///
/// 可通过环境变量 NUDGE_DATA_DIR 覆盖，仅供自动化测试作沙盒使用（如 tools\smoke.ps1）。
pub fn data_dir() -> PathBuf {
    if let Ok(p) = std::env::var("NUDGE_DATA_DIR") {
        if !p.is_empty() {
            return PathBuf::from(p);
        }
    }
    exe_dir()
}

fn exe_dir() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.to_path_buf()))
        .filter(|d| !d.as_os_str().is_empty())
        .unwrap_or_else(|| PathBuf::from(r"C:\Program Files\Nudge"))
}

/// 旧版本（v1.9.1 及以前）的数据目录，仅用于一次性迁移。
pub fn legacy_data_dir() -> PathBuf {
    match std::env::var("ProgramData") {
        Ok(p) if !p.is_empty() => PathBuf::from(p).join("Nudge"),
        _ => PathBuf::from(r"C:\ProgramData\Nudge"),
    }
}

pub fn config_path() -> PathBuf {
    data_dir().join("config.toml")
}

pub fn log_path() -> PathBuf {
    data_dir().join("service.log")
}

/// 默认 PSK：首次启动时随机生成的 8 位纯数字（见 crate::pairkey）。
///
/// 该值即配对密钥：手机端输入此串既完成配对，亦用于后续全部指令的 HMAC。
/// 其作用限于拦截随意扫描后乱发指令的情形；家庭局域网的实际威胁为物理接触，
/// 故未做抗离线穷举设计（8 位数字仅 10^8 空间，是有意为之，不是遗漏）。
pub fn new_pair_key() -> String {
    crate::pairkey::new_key()
}

/// 旧版本的随机字母数字密钥，仅在迁移旧配置时用于判定是否属于旧格式。
pub fn is_numeric_key(key: &str) -> bool {
    crate::pairkey::is_valid(key)
}

/// 解析配置文本，返回配置与告警列表。
pub fn parse(text: &str) -> (Config, Vec<String>) {
    let mut cfg = Config::default();
    let mut warns = Vec::new();

    for (idx, raw) in text.lines().enumerate() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with('[') {
            continue;
        }
        let mut parts = line.splitn(2, '=');
        let key = match parts.next() {
            Some(k) => k.trim(),
            None => continue,
        };
        let val_raw = match parts.next() {
            Some(v) => {
                // 剥离行尾注释。字符串内的 # 不作处理，本配置无含 # 的取值需求。
                match v.find('#') {
                    Some(pos) => v[..pos].trim(),
                    None => v.trim(),
                }
            }
            None => continue,
        };
        let val = val_raw.trim_matches('"').trim_matches('\'');

        match key {
            "port" => match val.parse::<u32>() {
                Ok(p) if (1..=65535).contains(&p) => cfg.port = p as u16,
                _ => warns.push(format!("第 {} 行 port 无效：{}", idx + 1, val)),
            },
            "psk" => cfg.psk = val.to_string(),
            // 自 v1.16 起废弃：倒计时由手机端随关机指令下发，旧配置中该项静默忽略
            "shutdown_delay" => {}
            "allow_cancel" => cfg.allow_cancel = val.eq_ignore_ascii_case("true"),
            "allow_senders" => {
                cfg.allow_senders.clear();
                for item in val.split(',') {
                    let item = item.trim();
                    if item.is_empty() {
                        continue;
                    }
                    match crate::proto::id_from_str(item) {
                        Some(id) => cfg.allow_senders.push(id),
                        None => warns.push(format!(
                            "第 {} 行 allow_senders 里的 \"{}\" 不是 6 字节 ID（12 位十六进制），已忽略",
                            idx + 1,
                            item
                        )),
                    }
                }
            }
            // 解绑名单：名单内手机的所有报文直接丢弃
            "blocked_senders" => {
                cfg.blocked_senders.clear();
                for item in val.split(',') {
                    let item = item.trim();
                    if item.is_empty() {
                        continue;
                    }
                    match crate::proto::id_from_str(item) {
                        Some(id) => cfg.blocked_senders.push(id),
                        None => warns.push(format!(
                            "第 {} 行 blocked_senders 里的 \"{}\" 不是 6 字节 ID，已忽略",
                            idx + 1,
                            item
                        )),
                    }
                }
            }
            "log_level" => {
                cfg.log_level = match val.to_ascii_lowercase().as_str() {
                    "off" => LogLevel::Off,
                    "error" => LogLevel::Error,
                    "debug" => LogLevel::Debug,
                    _ => LogLevel::Info,
                }
            }
            _ => warns.push(format!("第 {} 行未知配置项：{}", idx + 1, key)),
        }
    }
    (cfg, warns)
}

pub fn render(cfg: &Config) -> String {
    let senders = fmt_ids(&cfg.allow_senders);
    let blocked = fmt_ids(&cfg.blocked_senders);
    format!(
        "# 轻唤 Nudge 配置文件\n\
         # 本文件修改后由服务自动热加载（端口除外，修改端口须重启服务）。\n\
         # psk 即手机端需输入的「配对密钥」，为 8 位纯数字。如需更换，请使用托盘菜单\n\
         # 的「重新生成配对密钥…」，勿手工修改此行（手工修改后手机端无从得知）。\n\
         \n\
         port = {}\n\
         psk  = \"{}\"\n\
         allow_cancel   = {}          # 倒计时期间是否允许手机取消\n\
         log_level      = \"{}\"        # off | error | info | debug\n\
         allow_senders  = \"{}\"        # 已配对的手机 ID，逗号分隔；留空 = 尚未配对（不限制）\n\
         blocked_senders = \"{}\"        # 已解绑的手机 ID：报文一律丢弃，重新配对才恢复\n",
        cfg.port,
        cfg.psk,
        if cfg.allow_cancel { "true" } else { "false" },
        cfg.log_level.as_str(),
        senders,
        blocked
    )
}

fn fmt_ids(list: &[[u8; crate::proto::ID_LEN]]) -> String {
    list.iter()
        .map(|id| {
            id.iter()
                .map(|b| format!("{:02X}", b))
                .collect::<Vec<_>>()
                .join("")
        })
        .collect::<Vec<_>>()
        .join(",")
}

/// 只读：配置存在且 psk 有效时返回；不存在、无法读取或 psk 为空时返回 None，且不写盘。
///
/// 服务运行期间据此热重载：托盘的「重新生成密钥」改写文件后，
/// 服务在数秒内自动生效，无需重启。
pub fn load_if_exists() -> Option<Config> {
    let text = fs::read_to_string(config_path()).ok()?;
    let (cfg, warns) = parse(&text);
    if cfg.psk.is_empty() {
        return None;
    }
    for w in warns {
        crate::log::warn(&w);
    }
    Some(cfg)
}

/// 读取配置；不存在时生成（含时间派生密钥）并写入磁盘。
///
/// 若新位置尚无配置而旧版本在 %ProgramData%\Nudge 存有副本，先迁移该副本，
/// 以免升级后更换密钥并需重新配对手机。
pub fn load_or_create() -> std::io::Result<(Config, bool)> {
    let dir = data_dir();
    fs::create_dir_all(&dir)?;
    let path = config_path();

    if !path.exists() {
        if let Some(from) = migrate_legacy_config(&path) {
            crate::log::info(&format!(
                "已把配置从旧目录 {} 迁移到 {}",
                from.display(),
                path.display()
            ));
        }
    }

    if path.exists() {
        let text = fs::read_to_string(&path)?;
        let (mut cfg, warns) = parse(&text);
        if cfg.psk.is_empty() {
            cfg.psk = new_pair_key();
            // 补写 PSK，其余内容保持不变
            let new_text = append_psk(&text, &cfg.psk);
            write_atomic(&path, &new_text)?;
        }
        for w in warns {
            crate::log::warn(&w);
        }
        Ok((cfg, false))
    } else {
        let mut cfg = Config::default();
        cfg.psk = new_pair_key();
        write_atomic(&path, &render(&cfg))?;
        Ok((cfg, true))
    }
}

/// 将配置写回磁盘，用于配对成功后登记手机 ID。
pub fn save(cfg: &Config) -> std::io::Result<()> {
    fs::create_dir_all(&data_dir())?;
    write_atomic(&config_path(), &render(cfg))
}

/// 原子写：先写同目录临时文件再整体替换。
///
/// 直接 `fs::write` 是截断重写，服务写配置/档案的同时托盘或安装向导读，
/// 可能读到半截文件——配置解析失败时 psk 为空，接着就会派生一把新密钥，
/// 已配对手机全部失效。改成 tmp + rename 后读方只会看到旧的或新的完整内容。
pub fn write_atomic(path: &Path, text: &str) -> std::io::Result<()> {
    use std::io::Write;
    let tmp = path.with_extension(format!("{}.tmp", std::process::id()));
    {
        let mut f = fs::File::create(&tmp)?;
        f.write_all(text.as_bytes())?;
        f.flush()?;
    }
    // Windows 下 rename 允许覆盖已存在目标（std 内部用 MOVEFILE_REPLACE_EXISTING）
    match fs::rename(&tmp, path) {
        Ok(()) => Ok(()),
        Err(e) => {
            let _ = fs::remove_file(&tmp);
            Err(e)
        }
    }
}

/// 旧版本配置位于 %ProgramData%\Nudge\config.toml，新位置尚无配置时迁移至此。
///
/// 仅迁移 config.toml（含密钥与已配对手机），不迁移旧日志。返回迁移来源路径。
fn migrate_legacy_config(to: &Path) -> Option<PathBuf> {
    let legacy = legacy_data_dir();
    if legacy == data_dir() {
        return None;
    }
    let src = legacy.join("config.toml");
    if !src.is_file() {
        return None;
    }
    let text = fs::read_to_string(&src).ok()?;
    let (cfg, _) = parse(&text);
    if cfg.psk.is_empty() {
        return None;
    }
    fs::write(to, text).ok()?;
    Some(src)
}

fn append_psk(text: &str, psk: &str) -> String {
    let mut out = String::with_capacity(text.len() + 64);
    out.push_str(text);
    if !text.ends_with('\n') {
        out.push('\n');
    }
    out.push_str(&format!("psk = \"{}\"\n", psk));
    out
}

/// 异常时提供给用户的定位提示
pub fn describe_path(p: &Path) -> String {
    p.display().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_basic() {
        let text = "\
port = 39741
psk  = \"abc123\"
shutdown_delay = 15   # 老配置里的废弃项，应被静默忽略
allow_cancel = false
log_level = \"debug\"
";
        let (cfg, warns) = parse(text);
        assert!(warns.is_empty(), "shutdown_delay 属废弃项，不该再报警告");
        assert_eq!(cfg.port, 39741);
        assert_eq!(cfg.psk, "abc123");
        assert!(!cfg.allow_cancel);
        assert_eq!(cfg.log_level, LogLevel::Debug);
    }

    #[test]
    fn parse_clamps_and_warns() {
        let text = "\
port = 70000
unknown_key = 1
";
        let (cfg, warns) = parse(text);
        assert_eq!(cfg.port, 39741);
        assert_eq!(warns.len(), 2);
    }

    #[test]
    fn roundtrip_render_parse() {
        let cfg = Config {
            psk: "Key123".into(),
            port: 40000,
            allow_cancel: true,
            log_level: LogLevel::Error,
            allow_senders: vec![[0xA8, 0x5E, 0x45, 0x11, 0x22, 0x33]],
            blocked_senders: vec![[0x0C, 0x0D, 0x0E, 0x0F, 0x10, 0x11]],
        };
        let (back, warns) = parse(&render(&cfg));
        assert!(warns.is_empty());
        assert_eq!(back.port, 40000);
        assert_eq!(back.psk, "Key123");
        assert_eq!(back.log_level, LogLevel::Error);
        assert!(!render(&cfg).contains("shutdown_delay"), "配置文件里不再写默认倒计时");
        assert!(back.sender_allowed(&[0xA8, 0x5E, 0x45, 0x11, 0x22, 0x33]));
        assert!(!back.sender_allowed(&[1, 2, 3, 4, 5, 6]));
        assert_eq!(back.blocked_senders, cfg.blocked_senders, "解绑名单要能存回去");
    }

    /// 解绑名单优先级最高：即使白名单为空（不限制）亦不放行
    #[test]
    fn blocked_sender_always_denied() {
        let (cfg, _) = parse("blocked_senders = \"0C0D0E0F1011\"\n");
        assert!(cfg.allow_senders.is_empty());
        assert!(!cfg.sender_allowed(&[0x0C, 0x0D, 0x0E, 0x0F, 0x10, 0x11]), "解绑的手机不能被当成\"未配对所以不限制\"");
        assert!(cfg.sender_allowed(&[1, 2, 3, 4, 5, 6]));
        assert!(cfg.sender_blocked(&[0x0C, 0x0D, 0x0E, 0x0F, 0x10, 0x11]));
    }

    #[test]
    fn sender_list_parsing() {
        let (cfg, warns) = parse("allow_senders = \"a8:5e:45:11:22:33, 00112233 4455, oops\"\n");
        assert_eq!(cfg.allow_senders.len(), 1, "带空格的写法应被拒绝");
        assert!(warns.iter().any(|w| w.contains("oops")));
        assert!(cfg.sender_allowed(&[0xA8, 0x5E, 0x45, 0x11, 0x22, 0x33]));

        let (empty, _) = parse("allow_senders = \"\"\n");
        assert!(empty.sender_allowed(&[9, 9, 9, 9, 9, 9]), "空名单 = 不限制");
    }

    #[test]
    fn new_pair_key_is_8_digits() {
        let k = new_pair_key();
        assert!(crate::pairkey::is_valid(&k), "{}", k);
        assert!(is_numeric_key(&k));
        assert!(!is_numeric_key("azhw2b99"));
    }
}
