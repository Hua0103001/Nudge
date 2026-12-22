package com.nudge.remote

import java.nio.ByteBuffer
import java.security.MessageDigest
import javax.crypto.Mac
import javax.crypto.spec.SecretKeySpec

/**
 * NRP v3 协议实现（轻唤 Nudge 安卓端）
 *
 * 与 `windows/src/proto.rs` 是同一份字节规范的两种实现，任何一侧改动必须同步另一侧。
 *
 * 与 windows/src/proto.rs 为同一字节规范的两份实现，任一侧修改须同步另一侧。
 * - `0x04 DISCOVER` / `0x88 DISCOVER_ACK`：**不鉴权**，还不知道密钥时也能列出电脑；
 * 相对 v2（头部携带发送方与目标标识），v3 仅新增两种类型，报文结构不变：
 * - 0x04 DISCOVER / 0x88 DISCOVER_ACK：不鉴权，未持有密钥时亦可枚举局域网电脑；
 * - 0x03 PAIR / 0x87 PAIR_ACK：以候选密钥签名的配对请求，校验通过即完成绑定。
 * ```
 * 偏移  长度  内容
 * 0     4     "NUDG"
 * 4     1     版本 = 3
 * 5     1     类型
 * 6     2     seq (BE)
 * 8     4     ts  (unix 秒, BE)
 * 12    6     目标 MAC（全 00 = 任意设备，仅 QUERY / DISCOVER 允许）
 * 18    6     发送方 ID（本机随机标识，不得全 00）
 * 24    n     负载（UTF-8 JSON）
 * 24+n  16    HMAC-SHA256(PSK, bytes[0..24+n)) 的前 16 字节（DISCOVER_ACK 为全 0）
 * ```
 *
 * 本文件不依赖 Android SDK 与第三方库，仅使用 java.* 与 javax.crypto，
 * 故可在 JVM 上直接以 kotlinc + java 运行黄金向量测试。
 */
object DbProto {

    val MAGIC = byteArrayOf(0x4E, 0x55, 0x44, 0x47) // "NUDG"

    const val VERSION = 3
    const val HEADER_LEN = 24
    const val TAG_LEN = 16
    const val ID_LEN = 6
    const val MIN_PACKET_LEN = HEADER_LEN + TAG_LEN
    const val DEFAULT_PORT = 39741
    const val MAX_PAYLOAD = 1200

    /** 时间窗，单位秒 */
    const val TIME_WINDOW = 300L

    /** 目标为任意设备，仅 QUERY / DISCOVER 允许使用 */
    val ANY_ID = ByteArray(ID_LEN)

    // ---------------------------------------------------------------- 消息类型

    const val T_QUERY = 0x01
    const val T_INFO = 0x02
    const val T_PAIR = 0x03
    const val T_DISCOVER = 0x04
    const val T_SHUTDOWN = 0x81
    const val T_ACK = 0x82
    const val T_CANCEL = 0x83
    const val T_CANCEL_ACK = 0x84
    const val T_REBOOT = 0x85 // 预留
    const val T_SLEEP = 0x86 // 预留
    const val T_PAIR_ACK = 0x87
    const val T_DISCOVER_ACK = 0x88
    const val T_REJECT = 0x8E // 明确拒绝：目标不是本机 / 发送方不在允许名单 / 配对密钥不对
    const val T_UNSUPPORTED = 0x8F

    fun typeName(t: Int): String = when (t) {
        T_QUERY -> "QUERY"
        T_INFO -> "INFO"
        T_PAIR -> "PAIR"
        T_DISCOVER -> "DISCOVER"
        T_SHUTDOWN -> "SHUTDOWN"
        T_ACK -> "ACK"
        T_CANCEL -> "CANCEL"
        T_CANCEL_ACK -> "CANCEL_ACK"
        T_PAIR_ACK -> "PAIR_ACK"
        T_DISCOVER_ACK -> "DISCOVER_ACK"
        T_REJECT -> "REJECT"
        T_UNSUPPORTED -> "UNSUPPORTED"
        else -> "0x" + Integer.toHexString(t)
    }

    // ---------------------------------------------------------------- 数据结构

    class Packet(
        val typeByte: Int,
        val seq: Int,
        val ts: Long,
        val dst: ByteArray,
        val src: ByteArray,
        val payload: ByteArray
    ) {
        val payloadText: String get() = String(payload, Charsets.UTF_8)

        /** 判断回包是否发往本机 */
        fun toMe(me: ByteArray): Boolean = dst.contentEquals(ANY_ID) || dst.contentEquals(me)

        val srcHex: String get() = hex(src)

        override fun toString(): String =
            "Packet(${typeName(typeByte)}, seq=$seq, ts=$ts, dst=${hex(dst)}, src=${hex(src)}, ${payload.size}B)"
    }

    enum class Reject {
        TOO_SHORT, BAD_MAGIC, BAD_VERSION, TOO_LARGE, BAD_HMAC, BAD_SENDER, STALE_TIMESTAMP
    }

    sealed class Parsed {
        class Ok(val packet: Packet) : Parsed()
        class Failed(val reason: Reject) : Parsed()
    }

    // ---------------------------------------------------------------- 编码

    /** 当前 UTC 秒。为兼容 minSdk 24，不使用 java.time。 */
    fun nowSeconds(): Long = System.currentTimeMillis() / 1000L

    /**
     * 构造报文。
     * @param dst 目标 MAC，全 0 表示任意设备（仅 QUERY）
     * @param src 本机的 6 字节发送方 ID，不得全 0
     * @param ts UTC 秒，安卓端须叠加与电脑的时钟偏移
     */
    fun encode(
        type: Int,
        seq: Int,
        ts: Long,
        dst: ByteArray,
        src: ByteArray,
        payload: ByteArray,
        psk: ByteArray
    ): ByteArray {
        require(dst.size == ID_LEN && src.size == ID_LEN) { "目标/来源必须是 6 字节" }
        val buf = ByteBuffer.allocate(HEADER_LEN + payload.size + TAG_LEN)
        buf.put(MAGIC)
        buf.put(VERSION.toByte())
        buf.put(type.toByte())
        buf.putShort((seq and 0xFFFF).toShort())
        buf.putInt((ts and 0xFFFFFFFFL).toInt())
        buf.put(dst)
        buf.put(src)
        buf.put(payload)
        val head = buf.array()
        val headLen = HEADER_LEN + payload.size

        val tag = hmac(psk, head, 0, headLen)
        System.arraycopy(tag, 0, head, headLen, TAG_LEN)
        return head
    }

    // ---------------------------------------------------------------- 解码

    /**
     * 校验并解析报文。
     * 校验顺序：长度 → 魔数 → 版本 → 发送方非零 → 长度上限 → HMAC → 时间窗。
     */
    fun decode(data: ByteArray, psk: ByteArray, now: Long = nowSeconds()): Parsed {
        val parsed = peek(data)
        if (parsed !is Parsed.Ok) return parsed
        val p = parsed.packet

        val bodyLen = data.size - TAG_LEN
        val expect = hmac(psk, data, 0, bodyLen)
        // 仅比较前 TAG_LEN 字节，并采用常量时间比较
        if (!MessageDigest.isEqual(expect.copyOfRange(0, TAG_LEN), data.copyOfRange(bodyLen, data.size))) {
            return Parsed.Failed(Reject.BAD_HMAC)
        }
        if (Math.abs(now - p.ts) > TIME_WINDOW) return Parsed.Failed(Reject.STALE_TIMESTAMP)
        return parsed
    }

    /**
     * 仅做结构校验，不验证 HMAC 与时间窗。
     *
     * 适用于三种情形：DISCOVER_ACK（对端尚无密钥，无法签名）、配对失败返回
     * bad-key（本端密钥错误，同样无法验证签名）、以及内部 decode 的前半段。
     */
    fun peek(data: ByteArray): Parsed {
        if (data.size < MIN_PACKET_LEN) return Parsed.Failed(Reject.TOO_SHORT)
        for (i in 0 until 4) {
            if (data[i] != MAGIC[i]) return Parsed.Failed(Reject.BAD_MAGIC)
        }
        if (data[4].toInt() and 0xFF != VERSION) return Parsed.Failed(Reject.BAD_VERSION)

        val bodyLen = data.size - TAG_LEN
        val payloadLen = bodyLen - HEADER_LEN
        if (payloadLen > MAX_PAYLOAD) return Parsed.Failed(Reject.TOO_LARGE)

        val dst = data.copyOfRange(12, 18)
        val src = data.copyOfRange(18, 24)
        if (src.contentEquals(ANY_ID)) return Parsed.Failed(Reject.BAD_SENDER)

        val bb = ByteBuffer.wrap(data)
        val typeByte = data[5].toInt() and 0xFF
        val seq = bb.getShort(6).toInt() and 0xFFFF
        val ts = bb.getInt(8).toLong() and 0xFFFFFFFFL
        val payload = data.copyOfRange(HEADER_LEN, bodyLen)
        return Parsed.Ok(Packet(typeByte, seq, ts, dst, src, payload))
    }

    /**
     * 构造不签名的报文（标签置全 0），仅限 DISCOVER 使用：
     * 此时手机尚未持有密钥，只能发送此类自述性请求。
     */
    fun encodePublic(type: Int, seq: Int, ts: Long, dst: ByteArray, src: ByteArray, payload: ByteArray): ByteArray {
        require(dst.size == ID_LEN && src.size == ID_LEN) { "目标/来源必须是 6 字节" }
        require(type == T_DISCOVER) { "只有 DISCOVER 可以不签名" }
        val buf = ByteBuffer.allocate(HEADER_LEN + payload.size + TAG_LEN)
        buf.put(MAGIC)
        buf.put(VERSION.toByte())
        buf.put(type.toByte())
        buf.putShort((seq and 0xFFFF).toShort())
        buf.putInt((ts and 0xFFFFFFFFL).toInt())
        buf.put(dst)
        buf.put(src)
        buf.put(payload)
        buf.put(ByteArray(TAG_LEN))
        return buf.array()
    }

    // ---------------------------------------------------------------- 工具

    private fun hmac(key: ByteArray, data: ByteArray, offset: Int, length: Int): ByteArray {
        val mac = Mac.getInstance("HmacSHA256")
        mac.init(SecretKeySpec(key, "HmacSHA256"))
        mac.update(data, offset, length)
        return mac.doFinal()
    }

    /** 生成 0~65535 的随机序号 */
    fun randomSeq(rnd: java.util.Random): Int = rnd.nextInt(0x10000)

    fun hex(b: ByteArray): String {
        val sb = StringBuilder(b.size * 2)
        for (x in b) sb.append(String.format("%02X", x.toInt() and 0xFF))
        return sb.toString()
    }

    /** 将 A8:5E:45:11:22:33、a8-5e-… 或 12 位十六进制串解析为 6 字节 */
    fun idFromString(s: String): ByteArray? {
        val h = s.replace(":", "").replace("-", "").trim()
        if (h.length != ID_LEN * 2) return null
        val out = ByteArray(ID_LEN)
        for (i in 0 until ID_LEN) {
            out[i] = try {
                h.substring(i * 2, i * 2 + 2).toInt(16).toByte()
            } catch (_: NumberFormatException) {
                return null
            }
        }
        return out
    }

    /**
     * 环形去重缓存：保存最近 CAP 组 (seq, ts)，命中即判定为重放。
     * 与 Windows 端 ReplayGuard 语义一致。
     */
    class ReplayGuard(private val cap: Int = CAP) {
        companion object {
            const val CAP = 512
        }

        private val seen = LinkedHashSet<Long>(cap * 2)

        @Synchronized
        fun accept(seq: Int, ts: Long): Boolean {
            val key = (ts shl 16) or (seq.toLong() and 0xFFFF)
            return if (seen.contains(key)) {
                false
            } else {
                seen.add(key)
                if (seen.size > cap) {
                    val it = seen.iterator()
                    it.next()
                    it.remove()
                }
                true
            }
        }

        @Synchronized
        fun prune(now: Long) {
            val it = seen.iterator()
            while (it.hasNext()) {
                val ts = it.next() ushr 16
                if (Math.abs(now - ts) > TIME_WINDOW) it.remove()
            }
        }

        @Synchronized
        fun clear() = seen.clear()
    }
}
