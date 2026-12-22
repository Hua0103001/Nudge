//! 配对密钥：首次启动时由系统 CSPRNG 随机生成 8 位纯数字。
//!
//! 规则：
//! 1. 取 32 bit 系统随机数（`advapi32!SystemFunction036`，即 RtlGenRandom，
//!    BCryptGenRandom 的用户态快速路径，无需管理员、无需第三方库）；
//! 2. 对 `100_000_000` 取模得到 0–99999999，补零成 8 位；`00000000` 丢弃重取。
//!
//! 密钥仅在首次启动或用户主动换钥时生成一次并写入 config.toml 的 psk，
//! 此后重启、升级都不变；卸载重装或托盘「重新生成配对密钥…」才会换。
//!
//! 历史（v1.9–v1.12）：曾按「月+日+时+分」× 9764 取乘积前 4 + 后 4 位做时间派生。
//! 该做法的两个毛病：同一分钟内安装、重装或连点两次换钥会得到同一把（两台电脑极易撞钥）；
//! 且时间可猜、候选只有几十万个，等于把密钥空间压到能枚举。
//! 现改为随机生成，下面的派生公式与测试保留作历史说明，不再参与生成。
//!
//! 密钥即 psk 的原因：手机持有该密钥即可计算正确的 HMAC，
//! 因此配对校验与后续指令鉴权为同一机制，无需第二套凭据。

/// 历史派生用的固定乘数（v1.9–v1.12，现仅注释、测试与文档引用）
pub const MULTIPLIER: u64 = 9764;

#[link(name = "advapi32")]
extern "system" {
    /// `SystemFunction036` / `RtlGenRandom`：用随机字节填满缓冲区，成功返回非 0。
    #[link_name = "SystemFunction036"]
    fn rtl_gen_random(buf: *mut u8, len: u32) -> u8;
}

/// 生成 8 位随机数字密钥，取值 00000001–99999999。
pub fn new_key() -> String {
    loop {
        let mut buf = [0u8; 4];
        let ok = unsafe { rtl_gen_random(buf.as_mut_ptr(), buf.len() as u32) };
        if ok == 0 {
            // 系统随机源失败属异常，退化成时间纳秒低位，至少别把密钥生成卡死
            let ns = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.subsec_nanos())
                .unwrap_or(1);
            let n = ns % 100_000_000;
            return format!("{:08}", if n == 0 { 1 } else { n });
        }
        let n = u32::from_le_bytes(buf) % 100_000_000;
        if n != 0 {
            return format!("{:08}", n);
        }
    }
}

/// 校验密钥合法性：须为 8 位 ASCII 数字。
pub fn is_valid(key: &str) -> bool {
    key.len() == 8 && key.bytes().all(|b| b.is_ascii_digit())
}

// ---------------- 以下是 v1.9–v1.12 的时间派生实现，仅供对照历史 ----------------

/// 由「月、日、时、分」派生 8 位密钥（历史实现，已停用）。
#[allow(dead_code)]
pub fn derive(month: u32, day: u32, hour: u32, minute: u32) -> String {
    let n = (month as u64) * 1_000_000
        + (day as u64) * 10_000
        + (hour as u64) * 100
        + (minute as u64);
    from_stamp(n)
}

/// 由 8 位 `MMDDHHMM` 数字派生 8 位密钥（历史实现，已停用）。
#[allow(dead_code)]
pub fn from_stamp(stamp: u64) -> String {
    let s = (stamp * MULTIPLIER).to_string();
    if s.len() <= 8 {
        // 兜底分支：正常输入（最小 01010101）乘得 10 位数，不会进入此处
        let mut t = s;
        while t.len() < 8 {
            t.insert(0, '0');
        }
        return t;
    }
    format!("{}{}", &s[..4], &s[s.len() - 4..])
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 随机生成：形状合法、不会全 0、重复率可忽略
    #[test]
    fn random_keys_are_valid_and_unique() {
        let mut seen = std::collections::HashSet::new();
        for _ in 0..10_000 {
            let k = new_key();
            assert!(is_valid(&k), "{k}");
            assert_ne!(k, "00000000");
            seen.insert(k);
        }
        // 均匀分布下 1 万次抽取的碰撞期望只有 0.5 个，留足余量
        assert!(seen.len() >= 9_990, "重复过多：仅 {} 个不同值", seen.len());
    }

    /// 历史示例：2026-12-19 20:38 安装（时间派生，已停用，仅保留对照）
    #[test]
    fn legacy_time_derived_example() {
        assert_eq!(derive(12, 19, 20, 38), "11909032");
        assert_eq!(from_stamp(12_19_20_38), "11909032");
        assert_eq!(12_192_038u64 * MULTIPLIER, 119_043_059_032u64);
    }

    #[test]
    fn rejects_obvious_junk() {
        assert!(!is_valid(""));
        assert!(!is_valid("1190903"));
        assert!(!is_valid("119090321"));
        assert!(!is_valid("1190903a"));
        assert!(!is_valid("1190 932"));
    }
}
