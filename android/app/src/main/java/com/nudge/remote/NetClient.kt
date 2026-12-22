package com.nudge.remote

import android.os.Build
import java.net.DatagramPacket
import java.net.DatagramSocket
import java.net.Inet4Address
import java.net.InetAddress
import java.net.NetworkInterface
import java.util.Random

/**
 * 网络层：广播扫描、发指令等回执、发 WOL 魔术包。
 *
 * 全部为阻塞调用，须在后台线程执行（MainActivity 使用单线程 Executor）。
 * 不使用协程与第三方库，以免引入 coroutines 依赖。
 */
object NetClient {

    /** 电脑状态，来源为 INFO 或 DISCOVER_ACK */
    data class Info(
        val name: String,
        val mac: String,
        val ip: String,
        val iface: String,
        val wol: Boolean,
        val ver: String,
        val os: String,
        val state: String,
        val remain: Int,
        val ts: Long,
        /** 电脑端是否已与至少一台手机配对（DISCOVER_ACK 携带的公开状态） */
        val paired: Boolean = false
    )

    /** 配对结果 */
    sealed class PairResult {
        /** 成功：返回电脑名称；already 表示本机已在白名单内 */
        data class Ok(val name: String, val already: Boolean) : PairResult()
        /** 密钥错误（电脑端返回 bad-key） */
        object BadKey : PairResult()
        /** 目标 MAC 不匹配（IP 指向其它设备或选择错误） */
        object NotMe : PairResult()
        /** 无回包 */
        object Timeout : PairResult()
    }

    private val rnd = Random()

    /**
     * 收包去重：已签名的 ACK / CANCEL_ACK / INFO 被重放时直接丢弃。
     *
     * 协议里 seq + ts 就是干这个用的，Windows 端一直有；安卓端此前只在自测里用过，
     * 实际收包路径没有调用，等于把重放窗口完全敞开。
     */
    private val rxGuard = DbProto.ReplayGuard()

    /** 对端时间 = 本机时间 + 与电脑的偏移；验签必须用它，否则两端时钟差超 300 秒全被判过期 */
    private fun peerNow(offset: Long): Long = DbProto.nowSeconds() + offset

    /**
     * 广播目标：255.255.255.255 + 各网卡子网定向广播。
     *
     * 同时发送两种广播：部分路由器与部分定制 ROM 会丢弃受限广播，定向广播通常可送达。
     * Android 上枚举网卡可能受限，获取失败时仅保留 255.255.255.255。
     */
    fun broadcastTargets(): List<InetAddress> {
        val set = LinkedHashSet<InetAddress>()
        try {
            set.add(InetAddress.getByName("255.255.255.255"))
        } catch (_: Exception) {
        }
        try {
            for (nif in NetworkInterface.getNetworkInterfaces()) {
                if (!nif.isUp || nif.isLoopback) continue
                for (ia in nif.interfaceAddresses) {
                    if (ia.address !is Inet4Address) continue
                    val b = ia.broadcast ?: continue
                    set.add(b)
                }
            }
        } catch (_: Exception) {
        }
        return set.toList()
    }

    /**
     * 无密钥发现：广播 DISCOVER，接收 DISCOVER_ACK。
     *
     * 这是首次安装且尚未获得密钥时的唯一入口：电脑端对 DISCOVER 不做鉴权，
     * 仅返回主机名、MAC、IP 与可唤醒状态等公开信息，绝不返回密钥。
     *
     * @return 本次发现的设备列表，按 MAC 去重
     */
    fun discover(
        me: ByteArray,
        port: Int,
        windowMs: Long = 3000,
        targets: List<InetAddress> = broadcastTargets(),
        onInfo: (Info, String) -> Unit = { _, _ -> }
    ): List<Info> {
        val out = ArrayList<Info>()
        val seen = HashSet<String>()

        DatagramSocket().use { sock ->
            sock.broadcast = true
            sock.soTimeout = 300
            val deadline = System.currentTimeMillis() + windowMs
            var lastSend = 0L

            while (System.currentTimeMillis() < deadline) {
                val now = System.currentTimeMillis()
                if (now - lastSend > 1200) {
                    val pkt = DbProto.encodePublic(
                        DbProto.T_DISCOVER, DbProto.randomSeq(rnd), DbProto.nowSeconds(),
                        DbProto.ANY_ID, me, ByteArray(0)
                    )
                    for (t in targets) {
                        try {
                            sock.send(DatagramPacket(pkt, pkt.size, t, port))
                        } catch (_: Exception) {
                        }
                    }
                    lastSend = now
                }

                val buf = ByteArray(2048)
                val dp = DatagramPacket(buf, buf.size)
                try {
                    sock.receive(dp)
                } catch (_: Exception) {
                    continue
                }
                val data = buf.copyOfRange(0, dp.length)
                // 公开回包不带签名，仅校验结构
                val parsed = DbProto.peek(data)
                if (parsed !is DbProto.Parsed.Ok) continue
                val p = parsed.packet
                if (p.typeByte != DbProto.T_DISCOVER_ACK) continue
                if (!p.toMe(me)) continue
                val info = parseInfo(p.payloadText, p.ts) ?: continue
                val key = if (info.mac.isNotEmpty()) info.mac else info.ip
                if (!seen.add(key)) continue
                out.add(info)
                onInfo(info, dp.address.hostAddress ?: "")
            }
        }
        return out
    }

    /**
     * 配对：以候选密钥签名 PAIR 报文，电脑端校验通过后将本机 ID 写入白名单。
     *
     * 三种结果均有明确返回：成功、密钥错误（电脑端返回 bad-key）、无回包。
     */
    fun pair(
        key: String,
        me: ByteArray,
        port: Int,
        mac: String,
        offset: Long = 0L,
        timeoutMs: Long = 2500,
        attempts: Int = 3,
        targets: List<InetAddress> = broadcastTargets()
    ): PairResult {
        val psk = key.toByteArray(Charsets.UTF_8)
        val dst = parseMac(mac) ?: return PairResult.NotMe

        repeat(attempts) {
            DatagramSocket().use { sock ->
                sock.broadcast = true
                sock.soTimeout = timeoutMs.toInt()
                // PAIR 负载带 model：电脑端只写日志（能认出是哪台手机）
                val pairPayload = ("{\"model\":\"" + Build.MODEL.replace("\\", "").replace("\"", "") + "\"}")
                    .toByteArray(Charsets.UTF_8)
                val pkt = DbProto.encode(
                    DbProto.T_PAIR, DbProto.randomSeq(rnd), DbProto.nowSeconds() + offset,
                    dst, me, pairPayload, psk
                )
                for (t in targets) {
                    try {
                        sock.send(DatagramPacket(pkt, pkt.size, t, port))
                    } catch (_: Exception) {
                    }
                }

                val deadline = System.currentTimeMillis() + timeoutMs
                while (System.currentTimeMillis() < deadline) {
                    val buf = ByteArray(2048)
                    val dp = DatagramPacket(buf, buf.size)
                    try {
                        sock.receive(dp)
                    } catch (_: Exception) {
                        break
                    }
                    val data = buf.copyOfRange(0, dp.length)

                    // 密钥正确时，回包可用同一密钥验签
                    val parsed = DbProto.decode(data, psk, peerNow(offset))
                    if (parsed is DbProto.Parsed.Ok) {
                        val p = parsed.packet
                        if (!p.toMe(me)) continue
                        if (!rxGuard.accept(p.seq, p.ts)) continue
                        if (p.typeByte == DbProto.T_PAIR_ACK) {
                            val m = parseFlatJson(p.payloadText)
                            return PairResult.Ok(
                                name = m["name"] ?: "",
                                already = m["already"] == "true"
                            )
                        }
                        continue
                    }

                    // 密钥错误时电脑端返回 bad-key，其签名使用电脑自身密钥，无法验证：
                    // 仅作提示处理，即使被伪造也只会导致用户重新输入一次。
                    val lenient = DbProto.peek(data)
                    if (lenient is DbProto.Parsed.Ok) {
                        val p = lenient.packet
                        if (!p.toMe(me)) continue
                        if (p.typeByte == DbProto.T_REJECT) {
                            when (parseFlatJson(p.payloadText)["err"]) {
                                "bad-key" -> return PairResult.BadKey
                                "not-me" -> return PairResult.NotMe
                            }
                        }
                    }
                }
            }
        }
        return PairResult.Timeout
    }

    /**
     * 广播 QUERY，对 windowMs 内收到的 INFO 逐条回调。
     *
     * @param me 本机 6 字节发送方 ID，用于判定回执是否发往本机
     * @param offset 与电脑的时钟偏移，单位秒，确保 ts 落在对端 ±300 秒窗口内
     * @param dst 仅查询指定 MAC 的设备；默认 ANY 表示查询全网段
     * @return 收到的设备数量
     */
    fun scan(
        psk: ByteArray,
        me: ByteArray,
        port: Int,
        windowMs: Long = 3000,
        offset: Long = 0L,
        dst: ByteArray = DbProto.ANY_ID,
        targets: List<InetAddress> = broadcastTargets(),
        onInfo: (Info, String) -> Unit
    ): Int {
        var found = 0
        val seen = HashSet<String>()

        DatagramSocket().use { sock ->
            sock.broadcast = true
            sock.soTimeout = 300
            val deadline = System.currentTimeMillis() + windowMs
            var lastSend = 0L

            while (System.currentTimeMillis() < deadline) {
                val now = System.currentTimeMillis()
                // 每 1.2 秒补发一次，在丢包与广播风暴之间折中
                if (now - lastSend > 1200) {
                    val ts = DbProto.nowSeconds() + offset
                    val pkt = DbProto.encode(
                        DbProto.T_QUERY, DbProto.randomSeq(rnd), ts, dst, me, ByteArray(0), psk
                    )
                    for (t in targets) {
                        try {
                            sock.send(DatagramPacket(pkt, pkt.size, t, port))
                        } catch (_: Exception) {
                        }
                    }
                    lastSend = now
                }

                val buf = ByteArray(2048)
                val dp = DatagramPacket(buf, buf.size)
                try {
                    sock.receive(dp)
                } catch (_: Exception) {
                    continue
                }
                val data = buf.copyOfRange(0, dp.length)
                val parsed = DbProto.decode(data, psk, peerNow(offset))
                if (parsed !is DbProto.Parsed.Ok) continue
                val p = parsed.packet
                if (p.typeByte != DbProto.T_INFO) continue
                if (!rxGuard.accept(p.seq, p.ts)) continue
                if (!p.toMe(me)) continue                    // 不是回给我的（别的手机的回执）
                if (!dst.contentEquals(DbProto.ANY_ID) && !p.src.contentEquals(dst)) continue
                val info = parseInfo(p.payloadText, p.ts) ?: continue
                val key = if (info.mac.isNotEmpty()) info.mac else info.ip
                if (!seen.add(key)) continue
                found++
                onInfo(info, dp.address.hostAddress ?: "")
            }
        }
        return found
    }

    /**
     * 发送指令并等待指定类型的回执，失败时重试。
     *
     * 仅接受目标为本机且来源为指定电脑的回执；同网段其它电脑的回包一律忽略，
     * 以避免多台设备之间相互干扰。
     *
     * @return 回执报文（含显式 REJECT）；超时返回 null
     */
    fun request(
        psk: ByteArray,
        me: ByteArray,
        port: Int,
        type: Int,
        expect: Int,
        offset: Long = 0L,
        dst: ByteArray = DbProto.ANY_ID,
        timeoutMs: Long = 3000,
        attempts: Int = 3,
        payload: ByteArray = ByteArray(0),
        targets: List<InetAddress> = broadcastTargets()
    ): DbProto.Packet? {
        repeat(attempts) {
            DatagramSocket().use { sock ->
                sock.broadcast = true
                sock.soTimeout = timeoutMs.toInt()
                val ts = DbProto.nowSeconds() + offset
                val pkt = DbProto.encode(type, DbProto.randomSeq(rnd), ts, dst, me, payload, psk)
                for (t in targets) {
                    try {
                        sock.send(DatagramPacket(pkt, pkt.size, t, port))
                    } catch (_: Exception) {
                    }
                }
                val deadline = System.currentTimeMillis() + timeoutMs
                while (System.currentTimeMillis() < deadline) {
                    val buf = ByteArray(2048)
                    val dp = DatagramPacket(buf, buf.size)
                    try {
                        sock.receive(dp)
                    } catch (_: Exception) {
                        break
                    }
                    val parsed = DbProto.decode(
                        buf.copyOfRange(0, dp.length), psk, peerNow(offset)
                    )
                    if (parsed !is DbProto.Parsed.Ok) continue
                    val p = parsed.packet
                    if (!p.toMe(me)) continue
                    if (!rxGuard.accept(p.seq, p.ts)) continue
                    // 点名了某台电脑时，别机的 not-me / bad-key 也不能当成目标机的结果
                    if (!dst.contentEquals(DbProto.ANY_ID) && !p.src.contentEquals(dst)) continue
                    if (p.typeByte == DbProto.T_REJECT) return p
                    if (p.typeByte != expect) continue
                    return p
                }
            }
        }
        return null
    }

    /** WOL 魔术包：6 个 0xFF 后接 16 次 MAC，UDP 端口 9 */
    fun wake(mac: String, port: Int = 9, targets: List<InetAddress> = broadcastTargets()): Boolean {
        val bytes = parseMac(mac) ?: return false
        val pkt = ByteArray(6 + 16 * 6)
        for (i in 0 until 6) pkt[i] = 0xFF.toByte()
        var off = 6
        repeat(16) {
            System.arraycopy(bytes, 0, pkt, off, 6)
            off += 6
        }
        var ok = false
        DatagramSocket().use { sock ->
            sock.broadcast = true
            for (t in targets) {
                try {
                    sock.send(DatagramPacket(pkt, pkt.size, t, port))
                    ok = true
                } catch (_: Exception) {
                }
            }
        }
        return ok
    }

    fun parseMac(mac: String): ByteArray? {
        val parts = mac.trim().split(':', '-')
        if (parts.size != 6) return null
        val out = ByteArray(6)
        for (i in 0 until 6) {
            out[i] = try {
                parts[i].toInt(16).toByte()
            } catch (_: NumberFormatException) {
                return null
            }
        }
        return out
    }

    // ------------------------------------------------------------ JSON 解析 (INFO)

    fun parseInfo(json: String, ts: Long): Info? {
        val m = parseFlatJson(json)
        val name = m["name"] ?: return null
        return Info(
            name = name,
            mac = m["mac"] ?: "",
            ip = m["ip"] ?: "",
            iface = m["iface"] ?: "",
            wol = m["wol"] == "true",
            ver = m["ver"] ?: "",
            os = m["os"] ?: "",
            state = m["state"] ?: "idle",
            remain = (m["remain"] ?: "0").toIntOrNull() ?: 0,
            ts = (m["ts"] ?: ts.toString()).toLongOrNull() ?: ts,
            paired = m["paired"] == "true"
        )
    }

    /**
     * 仅解析扁平对象：值为字符串、数字或布尔，不含嵌套。
     * 手写实现以省去 gson 依赖。
     */
    fun parseFlatJson(s: String): Map<String, String> {
        val out = HashMap<String, String>()
        var i = s.indexOf('{')
        if (i < 0) return out
        i++
        val n = s.length
        while (i < n) {
            while (i < n && (s[i] == ',' || s[i] == ' ' || s[i] == '\n' || s[i] == '\r' || s[i] == '\t')) i++
            if (i >= n || s[i] == '}') break
            if (s[i] != '"') break
            val keyEnd = s.indexOf('"', i + 1)
            if (keyEnd < 0) break
            val key = s.substring(i + 1, keyEnd)
            i = keyEnd + 1
            while (i < n && (s[i] == ' ' || s[i] == ':')) i++
            if (i >= n) break
            if (s[i] == '"') {
                val sb = StringBuilder()
                i++
                while (i < n && s[i] != '"') {
                    if (s[i] == '\\' && i + 1 < n) {
                        i++
                        when (s[i]) {
                            'n' -> sb.append('\n')
                            'r' -> sb.append('\r')
                            't' -> sb.append('\t')
                            'u' -> {
                                if (i + 4 < n) {
                                    val hex = s.substring(i + 1, i + 5)
                                    // 非法 \uXXXX 不能抛：这条链路在扫描线程里跑，抛出去整条线程就没了
                                    hex.toIntOrNull(16)?.let { sb.append(it.toChar()) }
                                    i += 4
                                }
                            }
                            else -> sb.append(s[i])
                        }
                    } else {
                        sb.append(s[i])
                    }
                    i++
                }
                i++
                out[key] = sb.toString()
            } else {
                val start = i
                while (i < n && s[i] != ',' && s[i] != '}') i++
                out[key] = s.substring(start, i).trim()
            }
        }
        return out
    }

    /** ACK / CANCEL_ACK 中的 ok 与 err 字段 */
    fun parseAck(json: String): Pair<Boolean, String?> {
        val m = parseFlatJson(json)
        return (m["ok"] == "true") to m["err"]
    }
}
