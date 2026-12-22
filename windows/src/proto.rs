//! NRP v3 协议实现（轻唤 Nudge Windows 端）
//!
//! 与 android/app/src/main/java/com/nudge/remote/DbProto.kt 为同一份字节规范的
//! 两份实现。任一侧修改须同步另一侧，并提升 VERSION。
//!
//! 相对 v2（头部携带发送方与目标标识），v3 仅新增两种类型，报文结构不变：
//! - 0x04 DISCOVER / 0x88 DISCOVER_ACK：不鉴权的主机名与 MAC 查询，
//!   供手机在未持有密钥时枚举局域网电脑；
//! - 0x03 PAIR / 0x87 PAIR_ACK：手机以候选密钥签名的配对请求，校验通过即绑定。
//!
//! 报文结构：
//! ```text
//! 偏移  长度  内容
//! 0     4     "NUDG" (0x4E 0x55 0x44 0x47)
//! 4     1     协议版本 = 0x03
//! 5     1     类型
//! 6     2     序号 seq (uint16 BE)
//! 8     4     时间戳 (unix 秒, uint32 BE)
//! 12    6     目标 MAC（全 00 = 任意设备，仅 QUERY 允许）
//! 18    6     发送方 ID（6 字节随机标识，不得全 00）
//! 24    n     负载 (UTF-8 JSON)
//! 24+n  16    HMAC-SHA256(PSK, bytes[0..24+n)) 取前 16 字节（DISCOVER_ACK 除外，见下）
//! ```
//!
//! 为满足零外部依赖、离线可构建、二进制最小化的要求，本模块自带 SHA-256 与 HMAC-SHA256
//! 实现，并以 FIPS 180-4 与 RFC 4231 官方测试向量验证正确性（见文件末尾测试）。

// ============================================================ SHA-256

const K: [u32; 64] = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
    0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
    0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
    0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
    0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
    0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
    0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
    0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
];

const H0: [u32; 8] = [
    0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19,
];

struct Sha256 {
    state: [u32; 8],
    buf: [u8; 64],
    buf_len: usize,
    total: u64,
}

impl Sha256 {
    fn new() -> Self {
        Sha256 { state: H0, buf: [0u8; 64], buf_len: 0, total: 0 }
    }

    fn compress(state: &mut [u32; 8], block: &[u8]) {
        debug_assert_eq!(block.len(), 64);
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                block[i * 4],
                block[i * 4 + 1],
                block[i * 4 + 2],
                block[i * 4 + 3],
            ]);
        }
        for i in 16..64 {
            let x = w[i - 15];
            let y = w[i - 2];
            let s0 = x.rotate_right(7) ^ x.rotate_right(18) ^ (x >> 3);
            let s1 = y.rotate_right(17) ^ y.rotate_right(19) ^ (y >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }

        let (mut a, mut b, mut c, mut d) = (state[0], state[1], state[2], state[3]);
        let (mut e, mut f, mut g, mut h) = (state[4], state[5], state[6], state[7]);

        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let t1 = h
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let t2 = s0.wrapping_add(maj);

            h = g;
            g = f;
            f = e;
            e = d.wrapping_add(t1);
            d = c;
            c = b;
            b = a;
            a = t1.wrapping_add(t2);
        }

        state[0] = state[0].wrapping_add(a);
        state[1] = state[1].wrapping_add(b);
        state[2] = state[2].wrapping_add(c);
        state[3] = state[3].wrapping_add(d);
        state[4] = state[4].wrapping_add(e);
        state[5] = state[5].wrapping_add(f);
        state[6] = state[6].wrapping_add(g);
        state[7] = state[7].wrapping_add(h);
    }

    fn update(&mut self, mut data: &[u8]) {
        self.total = self.total.wrapping_add(data.len() as u64);

        if self.buf_len > 0 {
            let need = 64 - self.buf_len;
            let take = need.min(data.len());
            self.buf[self.buf_len..self.buf_len + take].copy_from_slice(&data[..take]);
            self.buf_len += take;
            data = &data[take..];
            if self.buf_len == 64 {
                let block = self.buf;
                Self::compress(&mut self.state, &block);
                self.buf_len = 0;
            }
        }

        while data.len() >= 64 {
            let (block, rest) = data.split_at(64);
            Self::compress(&mut self.state, block);
            data = rest;
        }

        if !data.is_empty() {
            self.buf[..data.len()].copy_from_slice(data);
            self.buf_len = data.len();
        }
    }

    fn finish(mut self) -> [u8; 32] {
        let bit_len = self.total.wrapping_mul(8);
        self.update(&[0x80]);
        while self.buf_len != 56 {
            self.update(&[0x00]);
        }
        self.update(&bit_len.to_be_bytes());

        let mut out = [0u8; 32];
        for i in 0..8 {
            out[i * 4..i * 4 + 4].copy_from_slice(&self.state[i].to_be_bytes());
        }
        out
    }
}

/// 计算 SHA-256 摘要。
pub fn sha256(data: &[u8]) -> [u8; 32] {
    let mut h = Sha256::new();
    h.update(data);
    h.finish()
}

/// 计算完整 HMAC-SHA256（32 字节）。
pub fn hmac_sha256(key: &[u8], msg: &[u8]) -> [u8; 32] {
    let mut k = [0u8; 64];
    if key.len() > 64 {
        k[..32].copy_from_slice(&sha256(key));
    } else {
        k[..key.len()].copy_from_slice(key);
    }

    let mut ipad = [0x36u8; 64];
    let mut opad = [0x5cu8; 64];
    for i in 0..64 {
        ipad[i] ^= k[i];
        opad[i] ^= k[i];
    }

    let mut inner = Sha256::new();
    inner.update(&ipad);
    inner.update(msg);
    let inner_hash = inner.finish();

    let mut outer = Sha256::new();
    outer.update(&opad);
    outer.update(&inner_hash);
    outer.finish()
}

// ============================================================ 协议常量

/// 魔数 NUDG
pub const MAGIC: [u8; 4] = [0x4E, 0x55, 0x44, 0x47];
/// 协议版本
pub const VERSION: u8 = 3;
/// 固定头长度
pub const HEADER_LEN: usize = 24;
/// HMAC 截断长度
pub const TAG_LEN: usize = 16;
/// 最小合法报文长度（无负载）
pub const MIN_PACKET_LEN: usize = HEADER_LEN + TAG_LEN;
/// MAC / 设备 ID 长度
pub const ID_LEN: usize = 6;
/// 表示任意设备的目标地址，仅 QUERY 允许
pub const ANY_ID: [u8; 6] = [0u8; 6];
/// 默认 UDP 端口
pub const DEFAULT_PORT: u16 = 39741;
/// 时间窗，单位秒
pub const TIME_WINDOW: i64 = 300;
/// 最大可用负载，避免 UDP 分片，单包控制在 MTU 内
pub const MAX_PAYLOAD: usize = 1200;

/// 消息类型
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum MsgType {
    Query = 0x01,
    Info = 0x02,
    /// 配对请求：手机以候选密钥签名，电脑验证通过即绑定该手机 ID
    Pair = 0x03,
    /// 不鉴权的主机查询，用于手机未知密钥时枚举局域网电脑
    Discover = 0x04,
    Shutdown = 0x81,
    Ack = 0x82,
    Cancel = 0x83,
    CancelAck = 0x84,
    /// 配对成功回执，含电脑名称与 MAC
    PairAck = 0x87,
    /// 发现回执，不鉴权，内容仅含公开信息
    DiscoverAck = 0x88,
    /// 明确拒绝：目标非本机、发送方不在允许名单或配对密钥错误
    Reject = 0x8E,
    Unsupported = 0x8F,
}

impl MsgType {
    pub fn from_u8(v: u8) -> Option<MsgType> {
        match v {
            0x01 => Some(MsgType::Query),
            0x02 => Some(MsgType::Info),
            0x03 => Some(MsgType::Pair),
            0x04 => Some(MsgType::Discover),
            0x81 => Some(MsgType::Shutdown),
            0x82 => Some(MsgType::Ack),
            0x83 => Some(MsgType::Cancel),
            0x84 => Some(MsgType::CancelAck),
            0x87 => Some(MsgType::PairAck),
            0x88 => Some(MsgType::DiscoverAck),
            0x8E => Some(MsgType::Reject),
            0x8F => Some(MsgType::Unsupported),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            MsgType::Query => "QUERY",
            MsgType::Info => "INFO",
            MsgType::Pair => "PAIR",
            MsgType::Discover => "DISCOVER",
            MsgType::Shutdown => "SHUTDOWN",
            MsgType::Ack => "ACK",
            MsgType::Cancel => "CANCEL",
            MsgType::CancelAck => "CANCEL_ACK",
            MsgType::PairAck => "PAIR_ACK",
            MsgType::DiscoverAck => "DISCOVER_ACK",
            MsgType::Reject => "REJECT",
            MsgType::Unsupported => "UNSUPPORTED",
        }
    }

    /// 判定该类型是否可不校验 HMAC 处理（仅公开信息，不涉及状态变更）
    pub fn is_unauthenticated(self) -> bool {
        matches!(self, MsgType::Discover)
    }
}

/// 拒收原因
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reject {
    /// 长度不足
    TooShort,
    /// 魔数不匹配
    BadMagic,
    /// 版本不支持
    BadVersion,
    /// 负载过大
    TooLarge,
    /// HMAC 校验失败（含密钥错误、被篡改）
    BadHmac,
    /// 发送方 ID 全 0（协议要求每条指令携带来源标识）
    BadSender,
    /// 时间戳超出窗口，已过期或时钟异常
    StaleTimestamp,
}

impl Reject {
    pub fn as_str(self) -> &'static str {
        match self {
            Reject::TooShort => "too-short",
            Reject::BadMagic => "bad-magic",
            Reject::BadVersion => "bad-version",
            Reject::TooLarge => "too-large",
            Reject::BadHmac => "bad-hmac",
            Reject::BadSender => "bad-sender",
            Reject::StaleTimestamp => "stale-timestamp",
        }
    }
}

/// 解析成功后的报文视图（借用输入缓冲，零拷贝）
#[derive(Debug)]
pub struct Packet<'a> {
    /// 原始类型字节；未知类型时 typ 为 None，但 HMAC 已通过
    pub type_byte: u8,
    pub typ: Option<MsgType>,
    pub seq: u16,
    pub ts: u32,
    /// 目标 MAC，全 0 表示任意设备
    pub dst: [u8; ID_LEN],
    /// 发送方 ID，保证非全 0
    pub src: [u8; ID_LEN],
    pub payload: &'a [u8],
}

impl<'a> Packet<'a> {
    pub fn payload_str(&self) -> Option<&'a str> {
        core::str::from_utf8(self.payload).ok()
    }

    /// 判定该指令是否发往本机。
    ///
    /// 目标 MAC 等于本机时命中。目标为全 00（任意）时仅 QUERY 视为命中：
    /// 查询为在线枚举广播，关机与取消必须点名单机，否则多台机器将同时关机。
    pub fn targets(&self, self_id: &[u8; ID_LEN]) -> bool {
        if &self.dst == self_id {
            return true;
        }
        self.dst == ANY_ID && self.typ == Some(MsgType::Query)
    }

    /// 发送方 ID 的十六进制形式，用于日志
    pub fn src_hex(&self) -> String {
        self.src.iter().map(|b| format!("{:02x}", b)).collect()
    }
}

// ============================================================ 编解码

/// 构造报文。
///
/// dst 全 0 表示任意设备（仅 QUERY 使用）；src 为发送方 6 字节标识，
/// 不得全 0，decode 将拒收全 0 报文。
pub fn encode(
    typ: MsgType,
    seq: u16,
    ts: u32,
    dst: &[u8; ID_LEN],
    src: &[u8; ID_LEN],
    payload: &[u8],
    psk: &[u8],
) -> Vec<u8> {
    let mut out = Vec::with_capacity(HEADER_LEN + payload.len() + TAG_LEN);
    out.extend_from_slice(&MAGIC);
    out.push(VERSION);
    out.push(typ as u8);
    out.extend_from_slice(&seq.to_be_bytes());
    out.extend_from_slice(&ts.to_be_bytes());
    out.extend_from_slice(dst);
    out.extend_from_slice(src);
    out.extend_from_slice(payload);

    let tag = hmac_sha256(psk, &out);
    out.extend_from_slice(&tag[..TAG_LEN]);
    out
}

/// 校验并解析报文。
///
/// 校验顺序：长度 → 魔数 → 版本 → 发送方非零 → 长度上限 → HMAC → 时间窗。
/// 该顺序为有意设计：低开销检查在前，HMAC 在后，避免无效报文耗尽 CPU。
pub fn decode<'a>(data: &'a [u8], psk: &[u8], now: u32) -> Result<Packet<'a>, Reject> {
    let p = peek(data)?;
    let body_len = data.len() - TAG_LEN;

    let expect = hmac_sha256(psk, &data[..body_len]);
    if !ct_eq(&expect[..TAG_LEN], &data[body_len..]) {
        return Err(Reject::BadHmac);
    }

    if (now as i64 - p.ts as i64).abs() > TIME_WINDOW {
        return Err(Reject::StaleTimestamp);
    }

    Ok(Packet {
        type_byte: p.type_byte,
        typ: p.typ,
        seq: p.seq,
        ts: p.ts,
        dst: p.dst,
        src: p.src,
        payload: p.payload,
    })
}

/// 仅做结构校验（不校验 HMAC 与时间窗）的报文视图。
///
/// 两种情形需要该视图：
/// - DISCOVER：手机尚无密钥，无法签名，仅能校验结构；
/// - PAIR 的 HMAC 失败：需返回 bad-key 以提示密钥错误，
///   而非像其它类型那样静默丢弃，否则手机端只能看到超时。
#[derive(Debug)]
pub struct Peek<'a> {
    pub type_byte: u8,
    pub typ: Option<MsgType>,
    pub seq: u16,
    pub ts: u32,
    pub dst: [u8; ID_LEN],
    pub src: [u8; ID_LEN],
    pub payload: &'a [u8],
}

impl<'a> Peek<'a> {
    pub fn payload_str(&self) -> Option<&'a str> {
        core::str::from_utf8(self.payload).ok()
    }
}

/// 结构校验：长度 / 魔数 / 版本 / 发送方非零 / 负载上限。不含任何密码学校验。
pub fn peek(data: &[u8]) -> Result<Peek<'_>, Reject> {
    if data.len() < MIN_PACKET_LEN {
        return Err(Reject::TooShort);
    }
    if data[0..4] != MAGIC {
        return Err(Reject::BadMagic);
    }
    if data[4] != VERSION {
        return Err(Reject::BadVersion);
    }

    let body_len = data.len() - TAG_LEN;
    let payload_len = body_len - HEADER_LEN;
    if payload_len > MAX_PAYLOAD {
        return Err(Reject::TooLarge);
    }

    let mut dst = [0u8; ID_LEN];
    dst.copy_from_slice(&data[12..18]);
    let mut src = [0u8; ID_LEN];
    src.copy_from_slice(&data[18..24]);
    if src == ANY_ID {
        return Err(Reject::BadSender);
    }

    Ok(Peek {
        type_byte: data[5],
        typ: MsgType::from_u8(data[5]),
        seq: u16::from_be_bytes([data[6], data[7]]),
        ts: u32::from_be_bytes([data[8], data[9], data[10], data[11]]),
        dst,
        src,
        payload: &data[HEADER_LEN..body_len],
    })
}

/// 构造不签名的报文：标签 16 字节全 0。
///
/// 仅允许用于 DISCOVER_ACK（纯公开信息：主机名、MAC、IP、可唤醒状态）。
/// 接收方亦须按公开报文解析，不得据此执行任何动作。
pub fn encode_public(
    typ: MsgType,
    seq: u16,
    ts: u32,
    dst: &[u8; ID_LEN],
    src: &[u8; ID_LEN],
    payload: &[u8],
) -> Vec<u8> {
    debug_assert_eq!(typ, MsgType::DiscoverAck);
    let mut out = Vec::with_capacity(HEADER_LEN + payload.len() + TAG_LEN);
    out.extend_from_slice(&MAGIC);
    out.push(VERSION);
    out.push(typ as u8);
    out.extend_from_slice(&seq.to_be_bytes());
    out.extend_from_slice(&ts.to_be_bytes());
    out.extend_from_slice(dst);
    out.extend_from_slice(src);
    out.extend_from_slice(payload);
    out.extend_from_slice(&[0u8; TAG_LEN]);
    out
}

/// AA:BB:CC:DD:EE:FF、AA-BB-… 或 aabbccddeeff → 6 字节
pub fn id_from_str(s: &str) -> Option<[u8; ID_LEN]> {
    let hex: String = s.chars().filter(|c| *c != ':' && *c != '-').collect();
    if hex.len() != ID_LEN * 2 || !hex.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let mut out = [0u8; ID_LEN];
    for i in 0..ID_LEN {
        out[i] = u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).ok()?;
    }
    Some(out)
}

/// 6 字节 → AA:BB:CC:DD:EE:FF（大写，与 INFO 格式一致）
pub fn id_to_str(id: &[u8; ID_LEN]) -> String {
    id.iter()
        .map(|b| format!("{:02X}", b))
        .collect::<Vec<_>>()
        .join(":")
}

/// 常量时间比较，防时序侧信道。
fn ct_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for i in 0..a.len() {
        diff |= a[i] ^ b[i];
    }
    diff == 0
}

/// 生成一个随机 seq。
///
/// 该值不承担安全职责：防重放依赖一次性 (seq, ts) 组合入缓存与时间窗，
/// 而非 seq 的不可预测性。此处使用系统 CSPRNG，失败时退化为时间戳低位。
pub fn random_seq() -> u16 {
    let mut b = [0u8; 2];
    crate::winapi::fill_random(&mut b);
    u16::from_be_bytes(b)
}

// ============================================================ 防重放

/// 环形去重缓存：保存最近 CAP 组 (seq, ts)，命中即判定为重放。
#[derive(Debug)]
pub struct ReplayGuard {
    entries: [(u16, u32); Self::CAP],
    len: usize,
    head: usize,
}

impl ReplayGuard {
    pub const CAP: usize = 512;

    pub fn new() -> Self {
        ReplayGuard { entries: [(0, 0); Self::CAP], len: 0, head: 0 }
    }

    /// 返回 true 表示首次出现可接受，false 表示重复应丢弃。
    pub fn accept(&mut self, seq: u16, ts: u32) -> bool {
        for i in 0..self.len {
            if self.entries[i] == (seq, ts) {
                return false;
            }
        }
        self.entries[self.head] = (seq, ts);
        self.head = (self.head + 1) % Self::CAP;
        if self.len < Self::CAP {
            self.len += 1;
        }
        true
    }

    /// 清理超出时间窗的陈旧条目，避免缓存长期占位。
    pub fn prune(&mut self, now: u32) {
        let mut keep = [(0u16, 0u32); Self::CAP];
        let mut n = 0;
        for i in 0..self.len {
            if (now as i64 - self.entries[i].1 as i64).abs() <= TIME_WINDOW {
                keep[n] = self.entries[i];
                n += 1;
            }
        }
        self.entries = keep;
        self.len = n;
        self.head = n % Self::CAP;
    }
}

impl Default for ReplayGuard {
    fn default() -> Self {
        Self::new()
    }
}

// ============================================================ 测试

#[cfg(test)]
mod tests {
    use super::*;

    /// 测试用固定密钥（与 tools/ref_proto.py 中 TEST_PSK 一致）
    const PSK: &[u8] = b"0123456789abcdef0123456789abcdef";

    fn hex(s: &str) -> Vec<u8> {
        let s: String = s.chars().filter(|c| !c.is_whitespace()).collect();
        (0..s.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
            .collect()
    }

    fn to_hex(b: &[u8]) -> String {
        b.iter().map(|x| format!("{:02x}", x)).collect()
    }

    // ---------------- SHA-256 / HMAC 正确性 ----------------

    #[test]
    fn sha256_fips180_vectors() {
        assert_eq!(
            to_hex(&sha256(b"")),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            to_hex(&sha256(b"abc")),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(
            to_hex(&sha256(
                b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"
            )),
            "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
        );
        // 55 / 56 / 63 / 64 / 65 / 127 / 128 / 1000 字节，覆盖 padding 与多块边界。
        // 期望值由 Python hashlib 生成，见 tools/sha_vectors.txt
        let cases: [(usize, &str); 8] = [
            (55, "9f4390f8d30c2dd92ec9f095b65e2b9ae9b0a925a5258e241c9f1e910f734318"),
            (56, "b35439a4ac6f0948b6d6f9e3c6af0f5f590ce20f1bde7090ef7970686ec6738a"),
            (63, "7d3e74a05d7db15bce4ad9ec0658ea98e3f06eeecf16b4c6fff2da457ddc2f34"),
            (64, "ffe054fe7ae0cb6dc65c3af9b61d5209f439851db43d0ba5997337df154668eb"),
            (65, "635361c48bb9eab14198e76ea8ab7f1a41685d6ad62aa9146d301d4f17eb0ae0"),
            (127, "c57e9278af78fa3cab38667bef4ce29d783787a2f731d4e12200270f0c32320a"),
            (128, "6836cf13bac400e9105071cd6af47084dfacad4e5e302c94bfed24e013afb73e"),
            (1000, "41edece42d63e8d9bf515a9ba6932e1c20cbc9f5a5d134645adb5db1b9737ea3"),
        ];
        for (n, expect) in cases {
            let data = vec![0x61u8; n];
            assert_eq!(to_hex(&sha256(&data)), expect, "length {}", n);
        }
    }

    #[test]
    fn hmac_rfc4231_case2() {
        // RFC 4231 Test Case 2: key="Jefe", data="what do ya want for nothing?"
        assert_eq!(
            to_hex(&hmac_sha256(b"Jefe", b"what do ya want for nothing?")),
            "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843"
        );
    }

    #[test]
    fn hmac_long_key() {
        // RFC 4231 Test Case 6: 131 字节 key（超过块长，走 hash 分支）
        let key = vec![0xaau8; 131];
        let data = b"Test Using Larger Than Block-Size Key - Hash Key First";
        assert_eq!(
            to_hex(&hmac_sha256(&key, data)),
            "60e431591ee0b67f0d8a26aacbf5b77f8e0bc6213728c5140546040f0ee37f54"
        );
    }

    // ---------------- 黄金向量（与 tools/ref_proto.py 输出一致） ----------------

    const V_QUERY: &str = "4e554447030112346943afd0000000000000d1d2d3d4d5d6ac96a13c5a2473aa7c7bce75089ac772";
    const V_PAIR: &str = "4e554447030303016943afdaa85e45112233d1d2d3d4d5d67b226d6f64656c223a22506978656c2d37227d1e10bebad9f0be9773455bca2f900644";
    const V_SHUTDOWN: &str = "4e554447038100006943afd1a85e45112233d1d2d3d4d5d651e365fc6e0944419070d29d9beabffb";
    const V_CANCEL: &str = "4e5544470383ffff6943afd2a85e45112233d1d2d3d4d5d6e4efffb4d9ce1b61fae2045e3f2aff3e";
    const V_INFO: &str = "4e5544470302abcd6943afd3d1d2d3d4d5d6a85e451122337b226e616d65223a224445534b544f502d384b324c222c226d6163223a2241383a35453a34353a31313a32323a3333222c226970223a223139322e3136382e312e3230222c226966616365223a2265746830222c22776f6c223a747275652c22766572223a22312e302e30222c226f73223a2257696e646f77732031312032334832222c227374617465223a2269646c65222c2272656d61696e223a302c22706169726564223a66616c73652c227473223a313736363034333630337d144154b18647e27e3f9e56813f7ee341";
    const V_ACK: &str = "4e554447038201026943afd4d1d2d3d4d5d6a85e451122337b226f6b223a747275652c2264656c6179223a31307deb54eeb8c4a9b504b6679b9f9757c342";
    const V_PAIR_ACK: &str = "4e554447038703026943afdbd1d2d3d4d5d6a85e451122337b226f6b223a747275652c22616c7265616479223a66616c73652c226e616d65223a224445534b544f502d384b324c222c226d6163223a2241383a35453a34353a31313a32323a3333222c22766572223a22312e302e30227d790b613398ab591de25a404e30972af1";
    const V_REJECT: &str = "4e554447038e01036943afd5d1d2d3d4d5d6a85e451122337b226f6b223a66616c73652c22657272223a226e6f742d6d65227de009826fdb7be4c6194491dfa674056d";
    const V_TAMPERED: &str = "4e554447030100006943afd1a85e45112233d1d2d3d4d5d651e365fc6e0944419070d29d9beabffb";
    const V_WRONGKEY: &str = "4e554447038155556943afd5a85e45112233d1d2d3d4d5d61af0922d11dfda999f5afe0d57a0e267";
    const V_BADKEY: &str = "4e554447030303036943afdea85e45112233d1d2d3d4d5d6c6718a6e1de08f25a5c9bcb32a761b74";
    const V_NOSENDER: &str = "4e554447038166666943afd6a85e451122330000000000002a23ac87f593aa7862b9c613e95e30f7";
    const V_NOTME: &str = "4e554447038177776943afd7001122334455d1d2d3d4d5d6e92c59418a36b79012cc8b184ca93b19";
    /// 不鉴权的发现请求 / 回执（标签全 0）
    const V_DISCOVER: &str = "4e554447030404016943afdc000000000000d1d2d3d4d5d600000000000000000000000000000000";
    const V_DISCOVER_ACK: &str = "4e554447038804026943afddd1d2d3d4d5d6a85e451122337b226e616d65223a224445534b544f502d384b324c222c226d6163223a2241383a35453a34353a31313a32323a3333222c226970223a223139322e3136382e312e3230222c226966616365223a2265746830222c22776f6c223a747275652c22766572223a22312e302e30222c226f73223a2257696e646f77732031312032334832222c22706169726564223a66616c73657d00000000000000000000000000000000";

    /// 向量中固定的两端身份
    const PC_MAC: [u8; ID_LEN] = [0xA8, 0x5E, 0x45, 0x11, 0x22, 0x33];
    const PHONE: [u8; ID_LEN] = [0xD1, 0xD2, 0xD3, 0xD4, 0xD5, 0xD6];

    #[test]
    fn golden_encode_query() {
        let got = encode(MsgType::Query, 0x1234, 1766043600, &ANY_ID, &PHONE, b"", PSK);
        assert_eq!(to_hex(&got), V_QUERY);
        assert_eq!(got.len(), 40);
    }

    #[test]
    fn golden_encode_pair() {
        let payload = r#"{"model":"Pixel-7"}"#;
        assert_eq!(
            to_hex(&encode(MsgType::Pair, 0x0301, 1766043610, &PC_MAC, &PHONE, payload.as_bytes(), PSK)),
            V_PAIR
        );
    }

    #[test]
    fn golden_encode_shutdown() {
        assert_eq!(
            to_hex(&encode(MsgType::Shutdown, 0x0000, 1766043601, &PC_MAC, &PHONE, b"", PSK)),
            V_SHUTDOWN
        );
    }

    #[test]
    fn golden_encode_cancel() {
        assert_eq!(
            to_hex(&encode(MsgType::Cancel, 0xFFFF, 1766043602, &PC_MAC, &PHONE, b"", PSK)),
            V_CANCEL
        );
    }

    #[test]
    fn golden_encode_info() {
        let payload = r#"{"name":"DESKTOP-8K2L","mac":"A8:5E:45:11:22:33","ip":"192.168.1.20","iface":"eth0","wol":true,"ver":"1.0.0","os":"Windows 11 23H2","state":"idle","remain":0,"paired":false,"ts":1766043603}"#;
        assert_eq!(
            to_hex(&encode(MsgType::Info, 0xABCD, 1766043603, &PHONE, &PC_MAC, payload.as_bytes(), PSK)),
            V_INFO
        );
    }

    #[test]
    fn golden_encode_pair_ack() {
        let payload = r#"{"ok":true,"already":false,"name":"DESKTOP-8K2L","mac":"A8:5E:45:11:22:33","ver":"1.0.0"}"#;
        assert_eq!(
            to_hex(&encode(MsgType::PairAck, 0x0302, 1766043611, &PHONE, &PC_MAC, payload.as_bytes(), PSK)),
            V_PAIR_ACK
        );
    }

    #[test]
    fn golden_encode_discover_public() {
        // 不鉴权：标签必须是全 0
        let got = encode_public(MsgType::DiscoverAck, 0x0402, 1766043613, &PHONE, &PC_MAC, b"");
        assert_eq!(&got[got.len() - TAG_LEN..], &[0u8; TAG_LEN]);
        assert_eq!(got.len(), HEADER_LEN + TAG_LEN);
    }

    #[test]
    fn golden_decode_discover_and_ack() {
        // 两条公开报文：结构校验通过，HMAC 必然失败（设计如此：手机此时尚无密钥）
        let d = hex(V_DISCOVER);
        let p = peek(&d).expect("发现请求结构应合法");
        assert_eq!(p.typ, Some(MsgType::Discover));
        assert_eq!(p.dst, ANY_ID);
        assert!(decode(&d, PSK, 1766043612).is_err());

        let a = hex(V_DISCOVER_ACK);
        let p = peek(&a).expect("发现回执结构应合法");
        assert_eq!(p.typ, Some(MsgType::DiscoverAck));
        assert_eq!(p.src, PC_MAC);
        assert!(p.payload_str().unwrap().contains("\"name\":\"DESKTOP-8K2L\""));
        assert!(p.payload_str().unwrap().contains("\"paired\":false"));
    }

    #[test]
    fn golden_badkey_is_structurally_ok() {
        // 密钥错误：HMAC 失败但结构合法，引擎据此返回 bad-key
        let bad = hex(V_BADKEY);
        assert_eq!(decode(&bad, PSK, 1766043614).unwrap_err(), Reject::BadHmac);
        let p = peek(&bad).expect("结构应合法");
        assert_eq!(p.typ, Some(MsgType::Pair));
        assert_eq!(p.dst, PC_MAC);
    }

    #[test]
    fn golden_encode_ack() {
        let payload = r#"{"ok":true,"delay":10}"#;
        assert_eq!(
            to_hex(&encode(MsgType::Ack, 0x0102, 1766043604, &PHONE, &PC_MAC, payload.as_bytes(), PSK)),
            V_ACK
        );
    }

    #[test]
    fn golden_encode_reject() {
        let payload = r#"{"ok":false,"err":"not-me"}"#;
        assert_eq!(
            to_hex(&encode(MsgType::Reject, 0x0103, 1766043605, &PHONE, &PC_MAC, payload.as_bytes(), PSK)),
            V_REJECT
        );
    }

    #[test]
    fn golden_decode_all() {
        let now = 1766043605u32;

        let raw = hex(V_QUERY);
        let p = decode(&raw, PSK, now).expect("query");
        assert_eq!(p.typ, Some(MsgType::Query));
        assert_eq!(p.seq, 0x1234);
        assert_eq!(p.ts, 1766043600);
        assert_eq!(p.dst, ANY_ID);
        assert_eq!(p.src, PHONE);
        assert!(p.payload.is_empty());

        let raw = hex(V_PAIR);
        let p = decode(&raw, PSK, 1766043610).expect("pair");
        assert_eq!(p.typ, Some(MsgType::Pair));
        assert_eq!(p.dst, PC_MAC);
        assert!(p.targets(&PC_MAC), "配对必须点名到本机");
        assert!(!p.targets(&[0u8; 6]), "配对不接受全 0 目标");

        let raw = hex(V_SHUTDOWN);
        let p = decode(&raw, PSK, now).expect("shutdown");
        assert_eq!(p.typ, Some(MsgType::Shutdown));
        assert_eq!(p.seq, 0);
        assert_eq!(p.dst, PC_MAC);
        assert!(p.targets(&PC_MAC), "目标是本机，应命中");
        assert!(!p.targets(&PHONE), "目标不是手机，不应命中");

        let raw = hex(V_INFO);
        let p = decode(&raw, PSK, now).expect("info");
        assert_eq!(p.typ, Some(MsgType::Info));
        assert_eq!(p.dst, PHONE);
        assert_eq!(p.src, PC_MAC);
        assert!(p.payload_str().unwrap().contains("\"name\":\"DESKTOP-8K2L\""));

        let raw = hex(V_REJECT);
        let p = decode(&raw, PSK, now).expect("reject");
        assert_eq!(p.typ, Some(MsgType::Reject));
        assert!(p.payload_str().unwrap().contains("not-me"));
    }

    #[test]
    fn golden_reject_tampered() {
        // 类型字节被修改（SHUTDOWN → QUERY），HMAC 不再匹配
        assert_eq!(
            decode(&hex(V_TAMPERED), PSK, 1766043601).unwrap_err(),
            Reject::BadHmac
        );
    }

    #[test]
    fn golden_reject_wrong_key() {
        assert_eq!(
            decode(&hex(V_WRONGKEY), PSK, 1766043605).unwrap_err(),
            Reject::BadHmac
        );
        assert_eq!(
            decode(&hex(V_SHUTDOWN), b"0000wrongkey0000", 1766043601).unwrap_err(),
            Reject::BadHmac
        );
    }

    #[test]
    fn golden_reject_zero_sender() {
        // 发送方 ID 全 0：即使 HMAC 正确亦须拒收
        assert_eq!(
            decode(&hex(V_NOSENDER), PSK, 1766043606).unwrap_err(),
            Reject::BadSender
        );
    }

    #[test]
    fn golden_not_me_still_parses() {
        // 目标为其它 MAC：结构合法可解析，但 targets() 应为 false，由引擎返回 REJECT
        let raw = hex(V_NOTME);
        let p = decode(&raw, PSK, 1766043607).expect("结构合法");
        assert_eq!(p.dst, [0x00, 0x11, 0x22, 0x33, 0x44, 0x55]);
        assert!(!p.targets(&PC_MAC));
    }

    #[test]
    fn id_str_roundtrip() {
        assert_eq!(id_to_str(&PC_MAC), "A8:5E:45:11:22:33");
        assert_eq!(id_from_str("A8:5E:45:11:22:33"), Some(PC_MAC));
        assert_eq!(id_from_str("a8-5e-45-11-22-33"), Some(PC_MAC));
        assert_eq!(id_from_str("a85e45112233"), Some(PC_MAC));
        assert_eq!(id_from_str("A8:5E:45"), None);
        assert_eq!(id_from_str("ZZ:5E:45:11:22:33"), None);
    }

    // ---------------- 边界与异常 ----------------

    #[test]
    fn reject_too_short() {
        for n in 0..MIN_PACKET_LEN {
            assert_eq!(decode(&vec![0u8; n], PSK, 1766043601).unwrap_err(), Reject::TooShort);
        }
    }

    #[test]
    fn reject_bad_magic() {
        let mut d = hex(V_SHUTDOWN);
        d[0] = b'X';
        assert_eq!(decode(&d, PSK, 1766043601).unwrap_err(), Reject::BadMagic);
    }

    #[test]
    fn reject_bad_version() {
        // 版本位在 HMAC 覆盖范围内；改为 v1（已停用）后应被版本检查拦截
        let mut d = hex(V_SHUTDOWN);
        d[4] = 1;
        assert_eq!(decode(&d, PSK, 1766043601).unwrap_err(), Reject::BadVersion);
    }

    #[test]
    fn reject_stale_timestamp() {
        // 时间窗 ±300 秒
        assert!(decode(&hex(V_SHUTDOWN), PSK, 1766043601).is_ok());
        assert!(decode(&hex(V_SHUTDOWN), PSK, 1766043601 + 300).is_ok());
        assert_eq!(
            decode(&hex(V_SHUTDOWN), PSK, 1766043601 + 301).unwrap_err(),
            Reject::StaleTimestamp
        );
        assert_eq!(
            decode(&hex(V_SHUTDOWN), PSK, 1766043601 - 301).unwrap_err(),
            Reject::StaleTimestamp
        );
    }

    #[test]
    fn reject_oversized_payload() {
        let payload = vec![b'a'; MAX_PAYLOAD + 1];
        let raw = encode(MsgType::Info, 1, 1766043601, &PHONE, &PC_MAC, &payload, PSK);
        assert_eq!(
            decode(&raw, PSK, 1766043601).unwrap_err(),
            Reject::TooLarge
        );
    }

    #[test]
    fn unknown_type_still_authenticated() {
        // 预留类型 0x85（REBOOT）：HMAC 合法时应可读取 type_byte，由上层返回 UNSUPPORTED
        let raw = {
            let mut head = Vec::new();
            head.extend_from_slice(&MAGIC);
            head.push(VERSION);
            head.push(0x85);
            head.extend_from_slice(&7u16.to_be_bytes());
            head.extend_from_slice(&1766043601u32.to_be_bytes());
            head.extend_from_slice(&PC_MAC);
            head.extend_from_slice(&PHONE);
            let tag = hmac_sha256(PSK, &head);
            head.extend_from_slice(&tag[..TAG_LEN]);
            head
        };
        let p = decode(&raw, PSK, 1766043601).expect("reserved type");
        assert_eq!(p.type_byte, 0x85);
        assert_eq!(p.typ, None);
    }

    #[test]
    fn random_noise_rarely_accepted() {
        // 随机字节流被接受的概率应趋近于 0，此处断言 1000 个样本全部拒收
        let mut seed = 0x12345678u32;
        for _ in 0..1000 {
            let mut blob = [0u8; 40];
            for b in blob.iter_mut() {
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                *b = (seed >> 24) as u8;
            }
            assert!(decode(&blob, PSK, 1766043601).is_err());
        }
    }

    /// 头部全部正确、仅 HMAC 错误的报文（最需防范的伪造类型）
    #[test]
    fn forged_header_with_bad_tag() {
        let mut d = hex(V_SHUTDOWN);
        let n = d.len();
        d[n - 1] ^= 0x01;
        assert_eq!(decode(&d, PSK, 1766043601).unwrap_err(), Reject::BadHmac);
    }

    // ---------------- 防重放 ----------------

    #[test]
    fn replay_guard_dedup() {
        let mut g = ReplayGuard::new();
        assert!(g.accept(1, 1766043601));
        assert!(!g.accept(1, 1766043601));
        assert!(g.accept(1, 1766043602)); // seq 同、时间不同 -> 不同包
        assert!(g.accept(2, 1766043601));
    }

    #[test]
    fn replay_guard_capacity() {
        let mut g = ReplayGuard::new();
        // 填满后插入一条，最早条目应被挤出
        for i in 0..=ReplayGuard::CAP as u32 {
            assert!(g.accept(i as u16, 1766043600 + i), "insert {}", i);
        }
        assert_eq!(g.len, ReplayGuard::CAP);
        // 最后一条仍在缓存中，判为重复
        assert!(!g.accept(ReplayGuard::CAP as u16, 1766043600 + ReplayGuard::CAP as u32));
        // 第 0 条已被挤出，视为新报文
        assert!(g.accept(0, 1766043600));
    }

    #[test]
    fn replay_guard_prune() {
        let mut g = ReplayGuard::new();
        g.accept(1, 1766043000);
        g.accept(2, 1766043601);
        g.prune(1766043601);
        assert_eq!(g.len, 1);
        // 清理后同 seq 再次出现视为新报文（已过时间窗，理论上不会再被 decode 放行）
        assert!(g.accept(1, 1766043000));
    }

    // ---------------- 编解码往返 ----------------

    #[test]
    fn roundtrip_fuzz() {
        let mut seed = 0xDEADBEEFu32;
        for payload_len in [0usize, 1, 7, 12, 63, 64, 100, 600, 1200] {
            let mut payload = vec![0u8; payload_len];
            for b in payload.iter_mut() {
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                *b = (seed >> 16) as u8;
            }
            let ts = 1766043601u32;
            for typ in [
                MsgType::Query,
                MsgType::Info,
                MsgType::Pair,
                MsgType::PairAck,
                MsgType::Shutdown,
                MsgType::Ack,
                MsgType::Cancel,
                MsgType::CancelAck,
            ] {
                let raw = encode(typ, 0xBEEF, ts, &PC_MAC, &PHONE, &payload, PSK);
                let p = decode(&raw, PSK, ts).expect("roundtrip");
                assert_eq!(p.typ, Some(typ));
                assert_eq!(p.seq, 0xBEEF);
                assert_eq!(p.ts, ts);
                assert_eq!(p.dst, PC_MAC);
                assert_eq!(p.src, PHONE);
                assert_eq!(p.payload, &payload[..]);
            }
        }
    }
}
