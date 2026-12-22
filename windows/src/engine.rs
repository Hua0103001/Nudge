//! 协议状态机：收到数据报后判定是否回包及状态迁移。
//!
//! 与网络、服务、UI 解耦，输入输出均为字节，便于单元测试（不发送真实报文、不执行真实关机）。

use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crate::config::Config;
use crate::devices::Registry;
use crate::log;
use crate::power;
use crate::proto::{self, MsgType, ReplayGuard};
use crate::sysinfo;

/// 当前 UTC Unix 秒
pub fn unix_now() -> u32 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as u32)
        .unwrap_or(0)
}

/// DISCOVER 回包令牌上限：突发 20 个，之后每 100 毫秒补 1 个（约 10 个/秒）。
/// 以避免本机被用作反射放大来源。
const DISCOVER_BURST: u32 = 20;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {    Idle,
    /// 已发起关机，deadline 由系统侧执行
    Countdown { deadline: Instant, total: u32 },
}

pub struct Engine {
    cfg: Config,
    guard: ReplayGuard,
    state: Mutex<State>,
    /// 测试模式：不调用关机 API、不写配置文件，仅执行状态机
    simulate: bool,
    /// 上次清理去重缓存的时间
    last_prune: Instant,
    /// 本机身份（6 字节）：通常为主网卡 MAC，获取失败时随机生成
    self_id: [u8; proto::ID_LEN],
    /// self_id 是否来自真实 MAC
    self_id_is_mac: bool,
    /// DISCOVER 回包令牌，防止本机被用作放大器
    disc_tokens: u32,
    last_disc_refill: Instant,
    /// 倒计时窗口子进程句柄（0 表示未启动，使用系统兜底对话框）
    ui_proc: isize,
    /// 上次检查配置文件变更的时间，用于热重载
    last_cfg_check: Instant,
    /// 身份仍是随机值时的提示节流，避免手机每秒探测刷屏
    stale_warn: Option<Instant>,
    /// 错误密钥提示的节流：不节流时每秒几百个错密钥包就能把日志刷满磁盘
    badkey_warn: Option<Instant>,
    /// 已配对手机档案，配对卡列表数据来源
    reg: Registry,
}

impl Engine {
    pub fn new(cfg: Config, simulate: bool) -> Self {
        let (self_id, self_id_is_mac) = match sysinfo::identity_mac()
            .and_then(|m| proto::id_from_str(&m))
        {
            Some(id) => (id, true),
            None => {
                let mut id = [0u8; proto::ID_LEN];
                crate::winapi::fill_random(&mut id);
                if id == proto::ANY_ID {
                    id[0] = 1;
                }
                log::warn("网卡尚未就绪，先用随机身份；网卡起来后会自动更正");
                (id, false)
            }
        };
        let allowed_for_reg = cfg.allow_senders.clone();
        Engine {
            cfg,
            guard: ReplayGuard::new(),
            state: Mutex::new(State::Idle),
            simulate,
            last_prune: Instant::now(),
            self_id,
            self_id_is_mac,
            disc_tokens: DISCOVER_BURST,
            last_disc_refill: Instant::now(),
            ui_proc: 0,
            last_cfg_check: Instant::now(),
            stale_warn: None,
            badkey_warn: None,
            reg: if simulate {
                // 测试与模拟模式不访问磁盘
                Registry::in_memory()
            } else {
                let mut reg = Registry::open(crate::devices::path());
                // 白名单被手工修改后，档案中可能残留不应存在的手机记录
                if !allowed_for_reg.is_empty() {
                    reg.retain(|p| allowed_for_reg.contains(&p.id));
                }
                reg
            },
        }
    }

    pub fn psk(&self) -> &[u8] {
        self.cfg.psk.as_bytes()
    }

    pub fn port(&self) -> u16 {
        self.cfg.port
    }

    pub fn simulate(&self) -> bool {
        self.simulate
    }

    /// 本机身份的十六进制形式，供日志与自检输出
    pub fn self_id_hex(&self) -> String {
        self.self_id.iter().map(|b| format!("{:02X}", b)).collect()
    }

    /// 本机身份（6 字节）
    pub fn self_id(&self) -> &[u8; proto::ID_LEN] {
        &self.self_id
    }

    pub fn self_id_is_mac(&self) -> bool {
        self.self_id_is_mac
    }

    /// 运行期间尝试将随机身份纠正为真实主网卡 MAC。
    ///
    /// 服务在开机后一两秒即启动，此时网卡驱动可能尚未初始化完成，
    /// Engine::new 将退化为随机身份。若不纠正，手机端按 INFO 上报的 MAC
    /// 发送关机或取消指令将被判为 not-me，表现为服务运行但关机无响应。
    /// 返回 true 表示本次确实更换了身份。
    pub fn refresh_identity(&mut self) -> bool {
        if self.self_id_is_mac {
            return false;
        }
        let Some(id) = sysinfo::identity_mac().and_then(|m| proto::id_from_str(&m)) else {
            return false;
        };
        if id == proto::ANY_ID {
            return false;
        }
        let old = self.self_id_hex();
        self.self_id = id;
        self.self_id_is_mac = true;
        log::info(&format!(
            "网卡已就绪，本机身份由 {} 更正为 {}（主网卡 MAC）",
            old,
            self.self_id_hex()
        ));
        true
    }

    /// 周期性维护：配置热加载，以及倒计时到点或取消的处理。
    ///
    /// 由 net::serve 接收循环每秒调用一次（1 秒 recv 超时即自然节拍）。
    pub fn tick(&mut self) {
        self.reload_config_if_changed();
        self.tick_countdown();
    }

    /// 配置热加载：托盘「重新生成配对密钥」等操作改写文件后，服务在数秒内生效。
    fn reload_config_if_changed(&mut self) {
        if self.simulate {
            return;
        }
        if self.last_cfg_check.elapsed() < Duration::from_secs(2) {
            return;
        }
        self.last_cfg_check = Instant::now();
        let Some(fresh) = crate::config::load_if_exists() else {
            return;
        };

        if fresh.psk != self.cfg.psk {
            log::info("检测到配对密钥变更，已立即生效（手机端需用新密钥重新配对）");
            self.cfg.psk = fresh.psk;
            // 更换密钥等同于全部解绑，手机档案中的旧记录随之失效
            self.reg.clear();
        }
        if fresh.allow_senders != self.cfg.allow_senders {
            log::info(&format!(
                "检测到已配对手机名单变更，已立即生效（共 {} 台）",
                fresh.allow_senders.len()
            ));
            self.cfg.allow_senders = fresh.allow_senders;
            let allowed = self.cfg.allow_senders.clone();
            if !allowed.is_empty() {
                self.reg.retain(|p| allowed.contains(&p.id));
            }
        }
        if fresh.allow_cancel != self.cfg.allow_cancel {
            self.cfg.allow_cancel = fresh.allow_cancel;
        }
        if fresh.blocked_senders != self.cfg.blocked_senders {
            log::info(&format!(
                "检测到解绑名单变更，已立即生效（共 {} 台被解绑）",
                fresh.blocked_senders.len()
            ));
            self.cfg.blocked_senders = fresh.blocked_senders;
            // 同步删除档案中被解绑手机，避免其残留于配对卡列表
            let blocked = self.cfg.blocked_senders.clone();
            self.reg.retain(|p| !blocked.contains(&p.id));
        }
        if fresh.log_level != self.cfg.log_level {
            log::info("配置里的 log_level 变了，但日志级别要重启服务才生效");
            self.cfg.log_level = fresh.log_level;
        }
        if fresh.port != self.cfg.port {
            log::warn(&format!(
                "配置里的端口改成了 {}，但监听端口要重启服务才会变（当前仍为 {}）",
                fresh.port, self.cfg.port
            ));
        }
    }

    /// 倒计时推进：窗口自行按秒刷新，此处仅处理到点与用户取消
    fn tick_countdown(&mut self) {
        let (counting, remain) = self.snapshot();
        if !counting {
            return;
        }

        if self.simulate {
            if remain == 0 {
                *self.state.lock().unwrap_or_else(|e| e.into_inner()) = State::Idle;
                log::info("[模拟] 倒计时结束，本应关机（未真关机）");
            }
            return;
        }

        if self.ui_proc != 0 {
            let handle = self.ui_proc as crate::winapi::HANDLE;
            if let Some(code) = power::poll_ui(handle) {
                // 进程已退出，句柄必须自己关：poll_ui 只查询不释放
                unsafe {
                    let _ = crate::winapi::CloseHandle(handle);
                }
                self.ui_proc = 0;
                *self.state.lock().unwrap_or_else(|e| e.into_inner()) = State::Idle;
                if code == 0 {
                    log::info("倒计时结束，执行关机");
                    if let Err(e) = power::shutdown_now() {
                        log::error(&format!("关机失败，错误码 {}", e));
                    }
                } else {
                    log::info("用户在倒计时窗口点了「取消关机」，本次关机已取消");
                }
            }
            return;
        }

        // 兜底路径：倒计时由系统对话框负责，此处仅复位状态
        if remain == 0 {
            *self.state.lock().unwrap_or_else(|e| e.into_inner()) = State::Idle;
            log::info("系统倒计时已结束（兜底模式）");
        }
    }

    /// 剩余秒数（向上取整）
    fn remain_of(st: &State) -> (bool, u32) {
        match st {
            State::Idle => (false, 0),
            State::Countdown { deadline, .. } => {
                let left = deadline.saturating_duration_since(Instant::now());
                let secs = left.as_secs() + u64::from(left.subsec_nanos() > 0);
                (true, secs.min(u32::MAX as u64) as u32)
            }
        }
    }

    /// 从关机指令载荷中解析手机端指定的倒计时秒数。
    ///
    /// 载荷形如 {"delay":600}；旧版 App 未携带该字段时退回 DEFAULT_DELAY_SECS。
    /// 超出 1~MAX_DELAY_SECS 的取值一律钳制到边界，不因异常参数拒绝关机或产生极长时间倒计时。
    fn requested_delay(pkt: &proto::Packet) -> u32 {
        let text = pkt.payload_str().unwrap_or("");
        if let Some(pos) = text.find("\"delay\"") {
            let rest = &text[pos + "\"delay\"".len()..];
            if let Some(colon) = rest.find(':') {
                let tail = rest[colon + 1..].trim_start();
                let digits: String = tail.chars().take_while(|c| c.is_ascii_digit()).collect();
                if let Ok(v) = digits.parse::<u32>() {
                    return v.clamp(1, crate::config::MAX_DELAY_SECS);
                }
            }
        }
        crate::config::DEFAULT_DELAY_SECS
    }

    pub fn snapshot(&self) -> (bool, u32) {
        let st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        Self::remain_of(&st)
    }

    /// 记录一次手机活动，见 note_phone_impl
    fn note_phone(&mut self, id: &[u8; proto::ID_LEN], model: Option<&str>, src: &str, now: u32) {
        note_phone_impl(&mut self.reg, id, model, src, now);
    }

    /// 手机档案，仅用于测试；生产环境由托盘的 devices::load 读取
    #[cfg(test)]
    fn phones(&self) -> &[crate::devices::Phone] {
        self.reg.phones()
    }

    /// 处理一个数据报，返回需回给发送方的报文；None 表示静默丢弃。
    pub fn handle(&mut self, data: &[u8], src: &str) -> Option<Vec<u8>> {
        let now = unix_now();
        match proto::decode(data, self.psk(), now) {
            Ok(pkt) => self.handle_authed(pkt, src, now),
            Err(rej) => self.handle_untrusted(data, src, rej, now),
        }
    }

    /// 已通过 HMAC 校验的报文
    fn handle_authed(&mut self, pkt: proto::Packet, src: &str, now: u32) -> Option<Vec<u8>> {
        if !self.guard.accept(pkt.seq, pkt.ts) {
            log::debug(&format!("来自 {} 的重放包 seq={} 已忽略", src, pkt.seq));
            return None;
        }
        if self.last_prune.elapsed() > Duration::from_secs(30) {
            self.guard.prune(now);
            self.last_prune = Instant::now();
        }

        // 配对判定须先于白名单校验：新手机本不在名单内，
        // 否则其永远无法加入名单。
        if pkt.typ == Some(MsgType::Pair) {
            return Some(self.on_pair(src, &pkt));
        }

        // 带签名的发现请求亦按公开信息应答（正常手机配对后使用 QUERY，无需此路径）
        if pkt.typ == Some(MsgType::Discover) {
            if !self.dst_hits(&pkt.dst, true) {
                return None;
            }
            if !self.discover_answerable(src) {
                return None;
            }
            return self.take_discover_token().then(|| self.public_reply(&pkt.src, now));
        }

        // 用户已解绑的手机：报文直接丢弃，不返回任何回执（包括拒绝提示）
        if self.cfg.sender_blocked(&pkt.src) {
            log::info(&format!(
                "来自 {}（ID {}）的请求：这台手机已被解绑，直接丢弃",
                src,
                pkt.src_hex()
            ));
            return None;
        }

        // 第一道校验：发送方白名单（配置为空表示尚未配对，不限制）
        if !self.cfg.sender_allowed(&pkt.src) {
            log::info(&format!(
                "来自 {}（ID {}）的请求被 allow_senders 拒绝",
                src,
                pkt.src_hex()
            ));
            return Some(self.reply(MsgType::Reject, br#"{"ok":false,"err":"sender-denied"}"#, &pkt));
        }

        // 通过白名单后即视为已授权手机，同步记录其活跃时间与 IP 至档案
        self.note_phone(&pkt.src, None, src, now);

        // 第二道校验：指令目标是否为本机
        if !pkt.targets(&self.self_id) {
            if pkt.typ == Some(MsgType::Query) {
                // 查询为点名单机，其它机器不应应答
                if !self.self_id_is_mac {
                    // 身份还是随机值：手机按配对时记下的真 MAC 点名，本机认不出自己，
                    // 表现为电脑已进桌面、手机却连不上。这条留在 info 级并做 5 秒节流，
                    // 否则事后完全没有线索。
                    let due = self
                        .stale_warn
                        .map_or(true, |t| t.elapsed() >= Duration::from_secs(5));
                    if due {
                        self.stale_warn = Some(Instant::now());
                        log::info(&format!(
                            "本机身份尚未就绪（当前 {}），来自 {} 的查询目标是 {}，已丢弃；网卡就绪后自动恢复应答",
                            self.self_id_hex(),
                            src,
                            proto::id_to_str(&pkt.dst)
                        ));
                    }
                    return None;
                }
                log::debug(&format!(
                    "来自 {} 的查询目标是 {}，不是本机 {}，静默忽略",
                    src,
                    proto::id_to_str(&pkt.dst),
                    proto::id_to_str(&self.self_id)
                ));
                return None;
            }
            log::info(&format!(
                "来自 {}（ID {}）的 {} 目标是 {}，不是本机 {}，已拒绝执行",
                src,
                pkt.src_hex(),
                pkt.typ.map(|t| t.name()).unwrap_or("未知"),
                proto::id_to_str(&pkt.dst),
                proto::id_to_str(&self.self_id)
            ));
            return Some(self.reply(MsgType::Reject, br#"{"ok":false,"err":"not-me"}"#, &pkt));
        }

        let typ = match pkt.typ {
            Some(t) => t,
            None => {
                log::info(&format!(
                    "来自 {} 的未知类型 0x{:02X}，回 UNSUPPORTED",
                    src, pkt.type_byte
                ));
                return Some(self.reply(MsgType::Unsupported, b"", &pkt));
            }
        };

        match typ {
            MsgType::Query => {
                let payload = self.info_payload(now);
                log::debug(&format!("来自 {} 的查询，已回 INFO", src));
                Some(self.reply(MsgType::Info, payload.as_bytes(), &pkt))
            }
            MsgType::Shutdown => {
                let payload = self.on_shutdown(src, &pkt);
                Some(self.reply(MsgType::Ack, payload.as_bytes(), &pkt))
            }
            MsgType::Cancel => {
                let payload = self.on_cancel(src, &pkt);
                Some(self.reply(MsgType::CancelAck, payload.as_bytes(), &pkt))
            }
            other => {
                log::debug(&format!("来自 {} 的 {} 不需要处理", src, other.name()));
                None
            }
        }
    }

    /// 未通过 HMAC 的报文：仅 DISCOVER 与配对密钥错误两种情形需要应答。
    fn handle_untrusted(
        &mut self,
        data: &[u8],
        src: &str,
        rej: proto::Reject,
        now: u32,
    ) -> Option<Vec<u8>> {
        let Ok(h) = proto::peek(data) else {
            log::debug(&format!("{} 丢弃来自 {} 的包：{}", data.len(), src, rej.as_str()));
            return None;
        };

        match h.typ {
            Some(MsgType::Discover) => {
                if !self.dst_hits(&h.dst, true) {
                    return None;
                }
                if !self.discover_answerable(src) {
                    return None;
                }
                if !self.take_discover_token() {
                    log::debug(&format!("来自 {} 的 DISCOVER 过于频繁，本次不回", src));
                    return None;
                }
                log::debug(&format!("来自 {} 的发现请求，已回公开信息", src));
                Some(self.public_reply(&h.src, now))
            }
            Some(MsgType::Pair) if rej == proto::Reject::BadHmac => {
                // 仅密钥错误情形需要回包，手机据此提示密钥不正确，而非等待超时。
                // 回包以本机密钥签名，手机端无法验证，仅作提示使用。
                if !self.dst_hits(&h.dst, false) {
                    return None;
                }
                // 5 秒节流：正常用户错一次就能看到提示，局域网里刷包也写不满日志
                if self
                    .badkey_warn
                    .map_or(true, |t| t.elapsed() >= Duration::from_secs(5))
                {
                    self.badkey_warn = Some(Instant::now());
                    log::info(&format!("配对失败：来自 {} 的密钥不正确", src));
                }
                Some(self.reply_to(
                    &h.src,
                    MsgType::Reject,
                    br#"{"ok":false,"err":"bad-key"}"#,
                ))
            }
            _ => {
                // 无效报文仅记录 debug 级别日志，避免日志被刷写
                log::debug(&format!("{} 丢弃来自 {} 的包：{}", data.len(), src, rej.as_str()));
                None
            }
        }
    }

    /// 判定目标是否发往本机。allow_any 表示是否接受全 0（仅查询与发现类请求允许）。
    fn dst_hits(&self, dst: &[u8; proto::ID_LEN], allow_any: bool) -> bool {
        dst == &self.self_id || (allow_any && dst == &proto::ANY_ID)
    }

    /// 是否可应答 DISCOVER。
    ///
    /// 身份仍为随机值时说明未取得网卡 MAC（服务先于网卡启动的数秒内）。
    /// 此时回包 MAC 为空，手机列表中将出现一条 00:00:00:00:00:00 的
    /// 无效记录；用户对其下发指令时本机必然判为 not-me，表现为点击无响应。
    /// 为避免污染手机列表，该期间不应答，网卡就绪后自动恢复。
    fn discover_answerable(&self, src: &str) -> bool {
        if self.self_id_is_mac {
            return true;
        }
        log::debug(&format!(
            "来自 {} 的 DISCOVER 暂不回：本机网卡 MAC 还没就绪",
            src
        ));
        false
    }

    /// DISCOVER 令牌：突发 20 个，之后每 100 毫秒补 1 个。
    fn take_discover_token(&mut self) -> bool {
        let elapsed = self.last_disc_refill.elapsed();
        let refill = (elapsed.as_millis() / 100) as u32;
        if refill > 0 {
            self.disc_tokens = (self.disc_tokens + refill).min(DISCOVER_BURST);
            self.last_disc_refill += Duration::from_millis(100 * refill as u64);
        }
        if self.disc_tokens == 0 {
            return false;
        }
        self.disc_tokens -= 1;
        true
    }

    /// 配对：密钥正确（HMAC 校验通过）且目标为本机时，将手机 ID 写入 allow_senders。
    fn on_pair(&mut self, src: &str, pkt: &proto::Packet) -> Vec<u8> {
        if !self.dst_hits(&pkt.dst, false) {
            log::info(&format!(
                "来自 {} 的配对目标是 {}，不是本机，已拒绝",
                src,
                proto::id_to_str(&pkt.dst)
            ));
            return self.reply(MsgType::Reject, br#"{"ok":false,"err":"not-me"}"#, pkt);
        }

        // 已配对手机再次发起配对：目标已在名单内，直接放行（见下）
        // 已解绑手机重新配对：移出解绑名单，恢复正常状态
        if self.cfg.sender_blocked(&pkt.src) {
            self.cfg.blocked_senders.retain(|x| x != &pkt.src);
            if self.simulate {
                log::info(&format!("[模拟] 手机 {} 重新配对，已解除解绑", pkt.src_hex()));
            } else {
                match crate::config::save(&self.cfg) {
                    Ok(()) => log::info(&format!(
                        "手机 {} 重新配对，已从解绑名单移除",
                        pkt.src_hex()
                    )),
                    Err(e) => log::error(&format!("解除解绑但保存配置失败：{}", e)),
                }
            }
        }

        let already = self.cfg.allow_senders.contains(&pkt.src);
        if !already {
            self.cfg.allow_senders.push(pkt.src);
            if self.simulate {
                log::info(&format!(
                    "[模拟] 配对成功：手机 {}（未写配置文件）",
                    pkt.src_hex()
                ));
            } else {
                match crate::config::save(&self.cfg) {
                    Ok(()) => log::info(&format!(
                        "配对成功：手机 {} 已绑定，共 {} 台",
                        pkt.src_hex(),
                        self.cfg.allow_senders.len()
                    )),
                    Err(e) => log::error(&format!("配对成功但保存配置失败：{}", e)),
                }
            }
        } else {
            log::info(&format!("已配对的手机 {} 再次配对，直接放行", pkt.src_hex()));
        }

        // 手机在 PAIR 载荷中上报型号（仅新版 App），写入档案供托盘列表使用
        let model = model_of(&pkt);
        let now = unix_now();
        self.note_phone(&pkt.src, model.as_deref(), src, now);

        let payload = format!(
            "{{\"ok\":true,\"already\":{},\"name\":\"{}\",\"mac\":\"{}\",\"ver\":\"{}\"}}",
            already,
            json_escape(&sysinfo::hostname()),
            proto::id_to_str(&self.self_id),
            crate::VERSION
        );
        self.reply(MsgType::PairAck, payload.as_bytes(), pkt)
    }

    fn public_reply(&self, to: &[u8; proto::ID_LEN], now: u32) -> Vec<u8> {
        proto::encode_public(
            MsgType::DiscoverAck,
            proto::random_seq(),
            now,
            to,
            &self.self_id,
            self.public_payload().as_bytes(),
        )
    }

    fn on_shutdown(&mut self, src: &str, pkt: &proto::Packet) -> String {
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let who = pkt.src_hex();

        // 已处于倒计时：仅重发 ACK，不重置计时（协议规定：重发不改已起的计时）
        if let State::Countdown { .. } = *st {
            let (_, remain) = Self::remain_of(&st);
            log::info(&format!(
                "来自 {}（ID {}）的重复关机请求，倒计时剩 {} 秒，不回退计时",
                src, who, remain
            ));
            return format!("{{\"ok\":true,\"delay\":{},\"state\":\"countdown\"}}", remain);
        }

        let delay = Self::requested_delay(pkt);

        if self.simulate {
            *st = State::Countdown {
                deadline: Instant::now() + Duration::from_secs(delay as u64),
                total: delay,
            };
            log::info(&format!(
                "[模拟] 来自 {}（ID {}）的关机请求，{} 秒后关机（未调用系统 API）",
                src, who, delay
            ));
            return format!("{{\"ok\":true,\"delay\":{},\"state\":\"countdown\"}}", delay);
        }

        // 优先启动自有倒计时窗口（服务位于 session 0，窗口须绘制至用户桌面）
        match power::launch_countdown_ui(delay) {
            Ok(handle) => {
                self.ui_proc = handle as isize;
                *st = State::Countdown {
                    deadline: Instant::now() + Duration::from_secs(delay as u64),
                    total: delay,
                };
                log::info(&format!(
                    "来自 {}（ID {}）的关机指令已受理，{} 秒后关机（已弹出倒计时窗口）",
                    src, who, delay
                ));
                format!("{{\"ok\":true,\"delay\":{},\"state\":\"countdown\"}}", delay)
            }
            Err(why) => {
                // 无法启动自定义窗口（如无用户登录桌面）时退回系统对话框，功能不得缺失
                log::warn(&format!(
                    "自定义倒计时窗口没起来（{}），改用系统关机对话框",
                    why
                ));
                match power::shutdown_after(delay) {
                    Ok(()) => {
                        *st = State::Countdown {
                            deadline: Instant::now() + Duration::from_secs(delay as u64),
                            total: delay,
                        };
                        log::info(&format!(
                            "来自 {}（ID {}）的关机指令已受理，{} 秒后关机",
                            src, who, delay
                        ));
                        format!("{{\"ok\":true,\"delay\":{},\"state\":\"countdown\"}}", delay)
                    }
                    Err(code) => {
                        let reason = power::error_reason(code);
                        log::error(&format!(
                            "来自 {} 的关机指令执行失败：{}（错误码 {}）",
                            src, reason, code
                        ));
                        // 错误 1190（系统正在关机）之类归为 busy，其余归为 blocked
                        let err = match code {
                            1190 | 1115 => "busy",
                            _ => "blocked",
                        };
                        format!("{{\"ok\":false,\"err\":\"{}\"}}", err)
                    }
                }
            }
        }
    }

    fn on_cancel(&mut self, src: &str, pkt: &proto::Packet) -> String {
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let who = pkt.src_hex();
        if let State::Countdown { .. } = *st {
            if !self.cfg.allow_cancel {
                log::info(&format!("来自 {}（ID {}）的取消请求被配置拒绝", src, who));
                return "{\"ok\":false,\"err\":\"cancel-disabled\"}".to_string();
            }
            if self.simulate {
                *st = State::Idle;
                log::info(&format!("[模拟] 来自 {}（ID {}）的取消请求已生效", src, who));
                return "{\"ok\":true}".to_string();
            }
            // 使用自有倒计时窗口时直接关闭，系统侧无排队关机任务
            if self.ui_proc != 0 {
                power::kill_ui(self.ui_proc as crate::winapi::HANDLE);
                self.ui_proc = 0;
                *st = State::Idle;
                log::info(&format!(
                    "来自 {}（ID {}）的取消请求已生效，倒计时窗口已关闭",
                    src, who
                ));
                return "{\"ok\":true}".to_string();
            }

            match power::abort_shutdown() {
                Ok(()) => {
                    *st = State::Idle;
                    log::info(&format!(
                        "来自 {}（ID {}）的取消请求已生效，关机已中止",
                        src, who
                    ));
                    "{\"ok\":true}".to_string()
                }
                Err(code) => {
                    log::error(&format!("取消失败，错误码 {}", code));
                    "{\"ok\":false,\"err\":\"failed\"}".to_string()
                }
            }
        } else {
            log::debug(&format!("来自 {} 的取消请求：当前不在倒计时", src));
            "{\"ok\":false,\"err\":\"not-counting\"}".to_string()
        }
    }

    fn info_payload(&self, now: u32) -> String {
        let (counting, remain) = self.snapshot();
        let (mac, ip, iface_name, wol) = self.link_info();

        format!(
            "{{\"name\":\"{}\",\"mac\":\"{}\",\"ip\":\"{}\",\"iface\":\"{}\",\"wol\":{},\"ver\":\"{}\",\"os\":\"{}\",\"state\":\"{}\",\"remain\":{},\"paired\":{},\"ts\":{}}}",
            json_escape(&sysinfo::hostname()),
            json_escape(&mac),
            json_escape(&ip),
            iface_name,
            wol,
            crate::VERSION,
            json_escape(&sysinfo::os_name()),
            if counting { "countdown" } else { "idle" },
            remain,
            !self.cfg.allow_senders.is_empty(),
            now
        )
    }

    /// 公开信息：仅含主机名、MAC 与可唤醒状态，不含密钥与运行状态。
    fn public_payload(&self) -> String {
        let (mac, ip, iface_name, wol) = self.link_info();
        format!(
            "{{\"name\":\"{}\",\"mac\":\"{}\",\"ip\":\"{}\",\"iface\":\"{}\",\"wol\":{},\"ver\":\"{}\",\"os\":\"{}\",\"paired\":{}}}",
            json_escape(&sysinfo::hostname()),
            json_escape(&mac),
            json_escape(&ip),
            iface_name,
            wol,
            crate::VERSION,
            json_escape(&sysinfo::os_name()),
            !self.cfg.allow_senders.is_empty()
        )
    }

    /// 主网卡信息：MAC、IP、接口类型名、是否支持魔术包唤醒
    fn link_info(&self) -> (String, String, String, bool) {
        match sysinfo::primary_interface() {
            Some(i) => (
                i.mac.clone(),
                i.ip.clone(),
                match i.if_type {
                    crate::winapi::IF_TYPE_ETHERNET => "eth0".to_string(),
                    crate::winapi::IF_TYPE_IEEE80211 => "wlan0".to_string(),
                    _ => "other".to_string(),
                },
                i.wol(),
            ),
            None => (String::new(), "0.0.0.0".to_string(), "none".to_string(), false),
        }
    }

    fn reply(&self, typ: MsgType, payload: &[u8], to: &proto::Packet) -> Vec<u8> {
        self.reply_to(&to.src, typ, payload)
    }

    /// 回包：目标是请求方 ID，来源是本机身份。
    fn reply_to(&self, dst: &[u8; proto::ID_LEN], typ: MsgType, payload: &[u8]) -> Vec<u8> {
        proto::encode(
            typ,
            proto::random_seq(),
            unix_now(),
            dst,
            &self.self_id,
            payload,
            self.psk(),
        )
    }
}

/// 记录该手机本次通信并落盘。
///
/// 落盘节流由 crate::devices::Registry::touch 负责（last 每 30 秒推进一次），
/// 手机高频轮询不会造成安装目录频繁写入。
fn note_phone_impl(reg: &mut Registry, id: &[u8; proto::ID_LEN], model: Option<&str>, src: &str, now: u32) {
    let ip = src.rsplit_once(':').map(|(a, _)| a).unwrap_or(src);
    if reg.touch(id, model, ip, now) {
        if let Err(e) = reg.save() {
            log::warn(&format!("手机档案写入失败：{}", e));
        }
    }
}

/// 从 PAIR 载荷中提取 "model":"…"，缺失时返回 None
fn model_of(pkt: &proto::Packet) -> Option<String> {
    let text = pkt.payload_str()?;
    let key = "\"model\"";
    let pos = text.find(key)?;
    let rest = text[pos + key.len()..].trim_start();
    let rest = rest.strip_prefix(':')?.trim_start();
    let rest = rest.strip_prefix('"')?;

    let mut out = String::new();
    let mut esc = false;
    for c in rest.chars() {
        if esc {
            out.push(c);
            esc = false;
            continue;
        }
        match c {
            '\\' => esc = true,
            '"' => break,
            c => out.push(c),
        }
    }
    let s = out.trim();
    if s.is_empty() {
        return None;
    }
    // 型号仅用于显示：限制长度并去除换行，避免影响卡片排版
    Some(s.chars().filter(|c| *c != '\n' && *c != '\r').take(40).collect())
}

/// 仅转义 JSON 必需的三类字符；本程序字符串均来自系统 API，罕见字符极少
fn json_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_cfg() -> Config {
        Config {
            port: 39741,
            psk: "0123456789abcdef0123456789abcdef".into(),
            allow_cancel: true,
            log_level: crate::log::LogLevel::Off,
            allow_senders: Vec::new(),
            blocked_senders: Vec::new(),
        }
    }

    const PHONE: [u8; proto::ID_LEN] = [0xD1, 0xD2, 0xD3, 0xD4, 0xD5, 0xD6];

    /// 身份为真实 MAC 时，refresh_identity 不得做任何改动
    #[test]
    fn refresh_identity_noop_when_already_mac() {
        let mut eng = Engine::new(test_cfg(), true);
        if eng.self_id_is_mac() {
            let before = eng.self_id_hex();
            assert!(!eng.refresh_identity());
            assert_eq!(eng.self_id_hex(), before);
        }
    }

    /// 身份为随机值时，只要存在网卡，refresh_identity 应能纠正为 MAC
    #[test]
    fn refresh_identity_upgrades_random_id() {
        let mut eng = Engine::new(test_cfg(), true);
        // 人为回退为随机身份，模拟服务先于网卡启动的情形
        eng.self_id = [0x11, 0x22, 0x33, 0x44, 0x55, 0x66];
        eng.self_id_is_mac = false;
        let upgraded = eng.refresh_identity();
        // 无网卡环境（如 CI）允许失败，存在网卡时必须成功
        if crate::sysinfo::identity_mac().is_some() {
            assert!(upgraded, "有网卡却没纠正身份");
            assert!(eng.self_id_is_mac());
            assert_ne!(eng.self_id_hex(), "112233445566");
        } else {
            assert!(!upgraded);
        }
    }

    fn query_bytes(_eng: &Engine, cfg: &Config, seq: u16) -> Vec<u8> {
        proto::encode(
            MsgType::Query,
            seq,
            unix_now(),
            &proto::ANY_ID,
            &PHONE,
            b"",
            cfg.psk.as_bytes(),
        )
    }

    fn cmd_bytes(eng: &Engine, cfg: &Config, typ: MsgType, seq: u16) -> Vec<u8> {
        cmd_bytes_with(eng, cfg, typ, seq, b"")
    }

    fn cmd_bytes_with(eng: &Engine, cfg: &Config, typ: MsgType, seq: u16, payload: &[u8]) -> Vec<u8> {
        let self_id = *eng.self_id();
        proto::encode(typ, seq, unix_now(), &self_id, &PHONE, payload, cfg.psk.as_bytes())
    }

    /// 定时关机：秒数取自手机端载荷，不读配置
    #[test]
    fn shutdown_delay_comes_from_payload() {
        let cfg = test_cfg();
        let mut eng = Engine::new(cfg.clone(), true);

        let sd = cmd_bytes_with(&eng, &cfg, MsgType::Shutdown, 0x5101, br#"{"delay":600}"#);
        let resp = eng.handle(&sd, "x").expect("应回 ACK");
        let pkt = proto::decode(&resp, cfg.psk.as_bytes(), unix_now()).unwrap();
        let body = pkt.payload_str().unwrap().to_string();
        assert!(body.contains("\"delay\":600"), "ACK 应带回手机要求的 600 秒：{}", body);
        let (counting, remain) = eng.snapshot();
        assert!(counting);
        assert!(remain > 590 && remain <= 600, "倒计时应是 600 秒级，实际 {}", remain);

        // 取消后以另一取值再次下发，验证每次均以手机端载荷为准
        let ca = cmd_bytes(&eng, &cfg, MsgType::Cancel, 0x5102);
        eng.handle(&ca, "x").unwrap();
        let sd2 = cmd_bytes_with(&eng, &cfg, MsgType::Shutdown, 0x5103, br#"{"delay":30}"#);
        let r2 = eng.handle(&sd2, "x").unwrap();
        let p2 = proto::decode(&r2, cfg.psk.as_bytes(), unix_now()).unwrap();
        assert!(p2.payload_str().unwrap().contains("\"delay\":30"));
    }

    #[test]
    fn shutdown_delay_falls_back_and_clamps() {
        let cfg = test_cfg();
        let mut eng = Engine::new(cfg.clone(), true);

        // 旧版 App 未携带 delay，取兜底 10 秒
        let sd = cmd_bytes(&eng, &cfg, MsgType::Shutdown, 0x5201);
        let resp = eng.handle(&sd, "x").unwrap();
        let body = proto::decode(&resp, cfg.psk.as_bytes(), unix_now()).unwrap().payload_str().unwrap().to_string();
        assert!(body.contains("\"delay\":10"), "{}", body);
        eng.handle(&cmd_bytes(&eng, &cfg, MsgType::Cancel, 0x5202), "x").unwrap();

        // 异常取值钳制至 24 小时上限
        let sd2 = cmd_bytes_with(&eng, &cfg, MsgType::Shutdown, 0x5203, br#"{"delay":999999999}"#);
        let r2 = eng.handle(&sd2, "x").unwrap();
        let body2 = proto::decode(&r2, cfg.psk.as_bytes(), unix_now()).unwrap().payload_str().unwrap().to_string();
        assert!(body2.contains("\"delay\":86400"), "{}", body2);
    }

    #[test]
    fn query_gets_info() {
        let cfg = test_cfg();
        let mut eng = Engine::new(cfg.clone(), true);
        let req = query_bytes(&eng, &cfg, 0x1111);
        let resp = eng.handle(&req, "192.168.1.9:5000").expect("应当回 INFO");
        let pkt = proto::decode(&resp, cfg.psk.as_bytes(), unix_now()).expect("回包应能解析");
        assert_eq!(pkt.typ, Some(MsgType::Info));
        assert_eq!(pkt.dst, PHONE, "回包应发回请求方 ID");
        assert_eq!(pkt.src, *eng.self_id(), "回包来源应是本机身份");
        let s = pkt.payload_str().unwrap();
        assert!(s.contains("\"ver\":\"1.0.0\""));
        assert!(s.contains("\"state\":\"idle\""));
        assert!(s.contains("\"remain\":0"));
    }

    #[test]
    fn bad_psk_is_silent() {
        let cfg = test_cfg();
        let mut eng = Engine::new(cfg.clone(), true);
        let req = proto::encode(
            MsgType::Query,
            1,
            unix_now(),
            &proto::ANY_ID,
            &PHONE,
            b"",
            b"0000wrongkey0000",
        );
        assert!(eng.handle(&req, "x").is_none());
    }

    #[test]
    fn replay_ignored() {
        let cfg = test_cfg();
        let mut eng = Engine::new(cfg.clone(), true);
        let req = query_bytes(&eng, &cfg, 0x2222);
        assert!(eng.handle(&req, "x").is_some());
        assert!(eng.handle(&req, "x").is_none(), "同 seq+ts 第二次应忽略");
    }

    /// 目标 MAC 非本机：必须返回 not-me 且不执行
    #[test]
    fn wrong_target_rejected() {
        let cfg = test_cfg();
        let mut eng = Engine::new(cfg.clone(), true);
        let mut other = *eng.self_id();
        other[5] ^= 0xFF;
        let req = proto::encode(
            MsgType::Shutdown,
            0x2001,
            unix_now(),
            &other,
            &PHONE,
            b"",
            cfg.psk.as_bytes(),
        );
        let resp = eng.handle(&req, "x").expect("应回 REJECT");
        let pkt = proto::decode(&resp, cfg.psk.as_bytes(), unix_now()).unwrap();
        assert_eq!(pkt.typ, Some(MsgType::Reject));
        assert!(pkt.payload_str().unwrap().contains("not-me"));
        assert_eq!(eng.snapshot().0, false, "不得进入倒计时");
    }

    /// 目标为本机时正常执行
    #[test]
    fn right_target_accepted() {
        let cfg = test_cfg();
        let mut eng = Engine::new(cfg.clone(), true);
        let req = cmd_bytes(&eng, &cfg, MsgType::Shutdown, 0x2002);
        let resp = eng.handle(&req, "x").expect("应回 ACK");
        let pkt = proto::decode(&resp, cfg.psk.as_bytes(), unix_now()).unwrap();
        assert_eq!(pkt.typ, Some(MsgType::Ack));
        assert!(pkt.payload_str().unwrap().contains("\"ok\":true"));
    }

    /// 定向查询发往其它机器：静默，不返回 INFO，否则手机会收到多台回执
    #[test]
    fn wrong_target_query_silent() {
        let cfg = test_cfg();
        let mut eng = Engine::new(cfg.clone(), true);
        let mut other = *eng.self_id();
        other[0] ^= 0xAA;
        let req = proto::encode(
            MsgType::Query,
            0x2003,
            unix_now(),
            &other,
            &PHONE,
            b"",
            cfg.psk.as_bytes(),
        );
        assert!(eng.handle(&req, "x").is_none());
    }

    /// 关机指令未指定目标（dst 全 0）：必须拒绝，否则同网段所有电脑将同时关机
    #[test]
    fn any_target_shutdown_rejected() {
        let cfg = test_cfg();
        let mut eng = Engine::new(cfg.clone(), true);
        let req = proto::encode(
            MsgType::Shutdown,
            0x2005,
            unix_now(),
            &proto::ANY_ID,
            &PHONE,
            b"",
            cfg.psk.as_bytes(),
        );
        let resp = eng.handle(&req, "x").expect("应回 REJECT");
        let pkt = proto::decode(&resp, cfg.psk.as_bytes(), unix_now()).unwrap();
        assert_eq!(pkt.typ, Some(MsgType::Reject));
        assert!(
            pkt.payload_str().unwrap().contains("not-me"),
            "{}",
            pkt.payload_str().unwrap()
        );
        assert_eq!(eng.snapshot().0, false, "不得进入倒计时");
    }

    /// 目标为任意（dst 全 0）的查询仍正常返回 INFO
    #[test]
    fn any_target_query_answered() {
        let cfg = test_cfg();
        let mut eng = Engine::new(cfg.clone(), true);
        let req = proto::encode(
            MsgType::Query,
            0x2006,
            unix_now(),
            &proto::ANY_ID,
            &PHONE,
            b"",
            cfg.psk.as_bytes(),
        );
        let resp = eng.handle(&req, "x").expect("应回 INFO");
        let pkt = proto::decode(&resp, cfg.psk.as_bytes(), unix_now()).unwrap();
        assert_eq!(pkt.typ, Some(MsgType::Info));
    }

    /// 配对：密钥正确且点名本机时返回 PAIR_ACK，并将手机 ID 写入白名单
    #[test]
    fn pair_binds_sender() {
        let cfg = test_cfg();
        let mut eng = Engine::new(cfg.clone(), true);
        let dst = *eng.self_id();
        let req = proto::encode(
            MsgType::Pair,
            0x6001,
            unix_now(),
            &dst,
            &PHONE,
            br#"{"model":"Pixel-7"}"#,
            cfg.psk.as_bytes(),
        );
        let resp = eng.handle(&req, "x").expect("应回 PAIR_ACK");
        let pkt = proto::decode(&resp, cfg.psk.as_bytes(), unix_now()).unwrap();
        assert_eq!(pkt.typ, Some(MsgType::PairAck));
        assert!(pkt.payload_str().unwrap().contains("\"ok\":true"));
        assert!(pkt.payload_str().unwrap().contains("\"already\":false"));
        // 已绑定后：后续关机指令必须被受理
        let sd = cmd_bytes(&eng, &cfg, MsgType::Shutdown, 0x6002);
        let r = eng.handle(&sd, "x").expect("配对后关机应受理");
        let p = proto::decode(&r, cfg.psk.as_bytes(), unix_now()).unwrap();
        assert_eq!(p.typ, Some(MsgType::Ack));
    }

    /// 配对时上报的型号须写入档案，此后每次通信均刷新 IP 与活跃时间
    #[test]
    fn pair_records_phone_profile() {
        let cfg = test_cfg();
        let mut eng = Engine::new(cfg.clone(), true);
        let dst = *eng.self_id();
        let req = proto::encode(
            MsgType::Pair,
            0x9001,
            unix_now(),
            &dst,
            &PHONE,
            br#"{"model":"Xiaomi 14","os":"Android 14"}"#,
            cfg.psk.as_bytes(),
        );
        eng.handle(&req, "192.168.1.23:51422").expect("配对应回 PAIR_ACK");

        let phones = eng.phones();
        assert_eq!(phones.len(), 1, "配过的手机应进档案");
        assert_eq!(phones[0].id, PHONE);
        assert_eq!(phones[0].model, "Xiaomi 14");
        assert_eq!(phones[0].ip, "192.168.1.23", "应只留 IP，不带端口");
        assert_eq!(phones[0].first, phones[0].last);
    }

    /// 档案仅记录白名单内手机，被拒的陌生手机不得出现
    #[test]
    fn denied_phone_not_recorded() {
        let mut cfg = test_cfg();
        cfg.allow_senders = vec![[1, 2, 3, 4, 5, 6]];
        let mut eng = Engine::new(cfg.clone(), true);
        let req = cmd_bytes(&eng, &cfg, MsgType::Shutdown, 0x9101);
        eng.handle(&req, "192.168.1.99:5000").unwrap();
        assert!(eng.phones().is_empty());
    }

    /// PAIR 载荷中的型号：转义字符须能还原，字段缺失按无型号处理
    #[test]
    fn model_parsed_from_pair_payload() {
        let cfg = test_cfg();
        let mut eng = Engine::new(cfg.clone(), true);
        let dst = *eng.self_id();
        let req = proto::encode(
            MsgType::Pair,
            0x9201,
            unix_now(),
            &dst,
            &PHONE,
            br#"{"model":"Pixel \"7\" Pro"}"#,
            cfg.psk.as_bytes(),
        );
        let pkt = proto::decode(&req, cfg.psk.as_bytes(), unix_now()).unwrap();
        assert_eq!(model_of(&pkt).as_deref(), Some("Pixel \"7\" Pro"));

        let plain = proto::encode(
            MsgType::Pair,
            0x9202,
            unix_now(),
            &dst,
            &PHONE,
            b"",
            cfg.psk.as_bytes(),
        );
        let pkt2 = proto::decode(&plain, cfg.psk.as_bytes(), unix_now()).unwrap();
        assert_eq!(model_of(&pkt2), None, "老 App 不带型号时应为 None");

        let _ = &mut eng;
    }

    /// 已解绑手机：报文静默丢弃，不返回 REJECT
    #[test]
    fn unbonded_phone_is_dropped_silently() {
        let mut cfg = test_cfg();
        cfg.blocked_senders = vec![PHONE];
        // 白名单为空（不限制）时亦不得放行已解绑手机
        assert!(cfg.allow_senders.is_empty());
        let mut eng = Engine::new(cfg.clone(), true);

        let sd = cmd_bytes(&eng, &cfg, MsgType::Shutdown, 0x9301);
        assert!(eng.handle(&sd, "192.168.1.9:4000").is_none(), "解绑手机应被静默忽略");
        assert!(!eng.snapshot().0, "不得进入倒计时");
        assert!(eng.phones().is_empty(), "也不该把它记进手机档案");

        let q = query_bytes(&eng, &cfg, 0x9302);
        assert!(eng.handle(&q, "192.168.1.9:4000").is_none());
    }

    /// 已解绑手机重新配对（密钥正确）后移出解绑名单并恢复绑定
    #[test]
    fn rebond_clears_block() {
        let mut cfg = test_cfg();
        cfg.blocked_senders = vec![PHONE];
        let mut eng = Engine::new(cfg.clone(), true);
        let dst = *eng.self_id();
        let req = proto::encode(
            MsgType::Pair,
            0x9401,
            unix_now(),
            &dst,
            &PHONE,
            br#"{"model":"Xiaomi 14"}"#,
            cfg.psk.as_bytes(),
        );
        eng.handle(&req, "192.168.1.9:4000").expect("重新配对应成功");

        // 配对成功：加入白名单，移出解绑名单
        let after = (eng.phones().len(), eng.snapshot().0);
        assert_eq!(after.0, 1, "重新配对后应重新出现在手机档案里");
        let sd = cmd_bytes(&eng, &cfg, MsgType::Shutdown, 0x9402);
        assert!(eng.handle(&sd, "192.168.1.9:4000").is_some(), "恢复后应能再发指令");
    }

    /// 配对密钥错误：明确返回 bad-key 而非静默（手机方可提示密钥不正确）
    #[test]
    fn pair_with_wrong_key_gets_bad_key() {
        let cfg = test_cfg();
        let mut eng = Engine::new(cfg.clone(), true);
        let dst = *eng.self_id();
        let req = proto::encode(
            MsgType::Pair,
            0x6101,
            unix_now(),
            &dst,
            &PHONE,
            b"",
            b"99999999",
        );
        let resp = eng.handle(&req, "x").expect("应回 REJECT");
        let pkt = proto::decode(&resp, cfg.psk.as_bytes(), unix_now()).unwrap();
        assert_eq!(pkt.typ, Some(MsgType::Reject));
        assert!(pkt.payload_str().unwrap().contains("bad-key"));
        // 不得把对方拉进白名单
        assert_eq!(eng.cfg.allow_senders.len(), 0);
    }

    /// 不鉴权的 DISCOVER：无密钥时亦可查询主机身份，且回包不得泄露密钥
    #[test]
    fn discover_without_key_answered() {
        let cfg = test_cfg();
        let mut eng = Engine::new(cfg.clone(), true);
        // 固定为网卡已就绪，使本用例不受测试机网卡状态影响
        eng.self_id_is_mac = true;
        // 手机尚无密钥：签名位留空，目标为广播（全 0）
        let mut req =
            proto::encode_public(MsgType::DiscoverAck, 0x7001, unix_now(), &proto::ANY_ID, &PHONE, b"");
        req[5] = MsgType::Discover as u8;

        let resp = eng.handle(&req, "x").expect("应回 DISCOVER_ACK");
        let p = proto::peek(&resp).expect("回包结构应合法");
        assert_eq!(p.typ, Some(MsgType::DiscoverAck));
        let body = p.payload_str().unwrap();
        assert!(body.contains("\"name\""));
        assert!(body.contains("\"mac\""));
        assert!(body.contains("\"paired\":false"));
        assert!(!body.contains(&cfg.psk), "公开回包不能带密钥");
        // 公开回包标签必须为全 0（手机此时无密钥，无法验签）
        assert_eq!(&resp[resp.len() - proto::TAG_LEN..], &[0u8; proto::TAG_LEN]);
    }

    /// 网卡未就绪（身份为随机值）时不得应答 DISCOVER：
    /// 否则手机列表中将出现一条 MAC 全 0 的无效记录
    #[test]
    fn discover_silent_when_mac_not_ready() {
        let cfg = test_cfg();
        let mut eng = Engine::new(cfg, true);
        eng.self_id_is_mac = false; // 模拟"服务比网卡先起来"
        let mut req = proto::encode_public(
            MsgType::DiscoverAck,
            0x7101,
            unix_now(),
            &proto::ANY_ID,
            &PHONE,
            b"",
        );
        req[5] = MsgType::Discover as u8;
        assert!(eng.handle(&req, "x").is_none(), "MAC 未就绪时不应应答");
        assert!(eng.handle(&req, "x").is_none(), "再问一次仍不应答");

        // 网卡就绪后立即恢复正常应答
        eng.self_id_is_mac = true;
        assert!(eng.handle(&req, "x").is_some(), "MAC 就绪后应恢复应答");
    }

    /// DISCOVER 具令牌限流：连续 25 个请求不应全部回包
    #[test]
    fn discover_rate_limited() {
        let cfg = test_cfg();
        let mut eng = Engine::new(cfg.clone(), true);
        eng.self_id_is_mac = true;
        let mut answered = 0;
        for i in 0..25u16 {
            let mut req = proto::encode_public(
                MsgType::DiscoverAck,
                i,
                unix_now(),
                &proto::ANY_ID,
                &PHONE,
                b"",
            );
            req[5] = MsgType::Discover as u8;
            if eng.handle(&req, "x").is_some() {
                answered += 1;
            }
        }
        assert!(answered <= 20, "令牌上限 20，实际回了 {}", answered);
        assert!(answered > 0, "至少第一个应该回");
    }

    /// 已有配对手机后，陌生手机的指令必须被白名单拦截
    #[test]
    fn unknown_phone_denied_after_pairing() {
        let mut cfg = test_cfg();
        cfg.allow_senders = vec![[1, 2, 3, 4, 5, 6]];
        let mut eng = Engine::new(cfg.clone(), true);
        let req = cmd_bytes(&eng, &cfg, MsgType::Shutdown, 0x6201);
        let resp = eng.handle(&req, "x").expect("应回 REJECT");
        let pkt = proto::decode(&resp, cfg.psk.as_bytes(), unix_now()).unwrap();
        assert!(pkt.payload_str().unwrap().contains("sender-denied"));
        assert_eq!(eng.snapshot().0, false);
    }

    #[test]
    fn shutdown_then_cancel() {
        let cfg = test_cfg();
        let mut eng = Engine::new(cfg.clone(), true);

        let sd = cmd_bytes(&eng, &cfg, MsgType::Shutdown, 0x3001);
        let resp = eng.handle(&sd, "x").expect("应回 ACK");
        let pkt = proto::decode(&resp, cfg.psk.as_bytes(), unix_now()).unwrap();
        assert_eq!(pkt.typ, Some(MsgType::Ack));
        assert!(pkt.payload_str().unwrap().contains("\"ok\":true"));
        assert_eq!(eng.snapshot().0, true);

        // 重复关机：不重置计时
        let sd2 = cmd_bytes(&eng, &cfg, MsgType::Shutdown, 0x3002);
        let resp2 = eng.handle(&sd2, "x").unwrap();
        let p2 = proto::decode(&resp2, cfg.psk.as_bytes(), unix_now()).unwrap();
        assert!(p2.payload_str().unwrap().contains("\"state\":\"countdown\""));

        let ca = cmd_bytes(&eng, &cfg, MsgType::Cancel, 0x3003);
        let resp3 = eng.handle(&ca, "x").unwrap();
        let p3 = proto::decode(&resp3, cfg.psk.as_bytes(), unix_now()).unwrap();
        assert_eq!(p3.typ, Some(MsgType::CancelAck));
        assert!(p3.payload_str().unwrap().contains("\"ok\":true"));
        assert_eq!(eng.snapshot().0, false);
    }

    #[test]
    fn cancel_when_idle() {
        let cfg = test_cfg();
        let mut eng = Engine::new(cfg.clone(), true);
        let ca = cmd_bytes(&eng, &cfg, MsgType::Cancel, 0x4001);
        let resp = eng.handle(&ca, "x").unwrap();
        let p = proto::decode(&resp, cfg.psk.as_bytes(), unix_now()).unwrap();
        assert!(p.payload_str().unwrap().contains("not-counting"));
    }

    #[test]
    fn unknown_type_gets_unsupported() {
        let cfg = test_cfg();
        let mut eng = Engine::new(cfg.clone(), true);
        // 以 0x85（预留 REBOOT）构造：手工修改类型字节后重新签名
        let mut raw = cmd_bytes(&eng, &cfg, MsgType::Query, 0x5555);
        raw[5] = 0x85;
        let body_len = raw.len() - proto::TAG_LEN;
        let tag = proto::hmac_sha256(cfg.psk.as_bytes(), &raw[..body_len]);
        raw[body_len..].copy_from_slice(&tag[..proto::TAG_LEN]);

        let resp = eng.handle(&raw, "x").unwrap();
        let p = proto::decode(&resp, cfg.psk.as_bytes(), unix_now()).unwrap();
        assert_eq!(p.typ, Some(MsgType::Unsupported));
    }

    #[test]
    fn json_escape_quotes() {
        assert_eq!(json_escape("a\"b\\c"), "a\\\"b\\\\c");
    }
}
