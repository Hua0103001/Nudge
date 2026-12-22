package com.nudge.remote

/**
 * DbProto 黄金向量自测（无需 JUnit）
 *
 * 目的：验证安卓端与 Windows 端对同一报文产生完全一致的字节序列。
 * 所有测试数据来自 tools/test_vectors.json（由 tools/ref_proto.py 生成，NRP v3）。
 *
 * 运行方式（不需要 Gradle / Android SDK）：
 *   pwsh -File tools\test-all.ps1
 */
object DbProtoSelfTest {

    private val PSK = "0123456789abcdef0123456789abcdef".toByteArray(Charsets.UTF_8)

    private const val V_QUERY =
        "4e554447030112346943afd0000000000000d1d2d3d4d5d6ac96a13c5a2473aa7c7bce75089ac772"
    private const val V_PAIR =
        "4e554447030303016943afdaa85e45112233d1d2d3d4d5d67b226d6f64656c223a22506978656c2d37227d1e10bebad9f0be9773455bca2f900644"
    private const val V_SHUTDOWN =
        "4e554447038100006943afd1a85e45112233d1d2d3d4d5d651e365fc6e0944419070d29d9beabffb"
    private const val V_CANCEL =
        "4e5544470383ffff6943afd2a85e45112233d1d2d3d4d5d6e4efffb4d9ce1b61fae2045e3f2aff3e"
    private const val V_INFO =
        "4e5544470302abcd6943afd3d1d2d3d4d5d6a85e451122337b226e616d65223a224445534b544f502d384b324c222c226d6163223a2241383a35453a34353a31313a32323a3333222c226970223a223139322e3136382e312e3230222c226966616365223a2265746830222c22776f6c223a747275652c22766572223a22312e302e30222c226f73223a2257696e646f77732031312032334832222c227374617465223a2269646c65222c2272656d61696e223a302c22706169726564223a66616c73652c227473223a313736363034333630337d144154b18647e27e3f9e56813f7ee341"
    private const val V_ACK =
        "4e554447038201026943afd4d1d2d3d4d5d6a85e451122337b226f6b223a747275652c2264656c6179223a31307deb54eeb8c4a9b504b6679b9f9757c342"
    private const val V_PAIR_ACK =
        "4e554447038703026943afdbd1d2d3d4d5d6a85e451122337b226f6b223a747275652c22616c7265616479223a66616c73652c226e616d65223a224445534b544f502d384b324c222c226d6163223a2241383a35453a34353a31313a32323a3333222c22766572223a22312e302e30227d790b613398ab591de25a404e30972af1"
    private const val V_REJECT =
        "4e554447038e01036943afd5d1d2d3d4d5d6a85e451122337b226f6b223a66616c73652c22657272223a226e6f742d6d65227de009826fdb7be4c6194491dfa674056d"
    private const val V_DISCOVER =
        "4e554447030404016943afdc000000000000d1d2d3d4d5d600000000000000000000000000000000"
    private const val V_DISCOVER_ACK =
        "4e554447038804026943afddd1d2d3d4d5d6a85e451122337b226e616d65223a224445534b544f502d384b324c222c226d6163223a2241383a35453a34353a31313a32323a3333222c226970223a223139322e3136382e312e3230222c226966616365223a2265746830222c22776f6c223a747275652c22766572223a22312e302e30222c226f73223a2257696e646f77732031312032334832222c22706169726564223a66616c73657d00000000000000000000000000000000"
    private const val V_TAMPERED =
        "4e554447030100006943afd1a85e45112233d1d2d3d4d5d651e365fc6e0944419070d29d9beabffb"
    private const val V_WRONGKEY =
        "4e554447038155556943afd5a85e45112233d1d2d3d4d5d61af0922d11dfda999f5afe0d57a0e267"
    private const val V_BADKEY =
        "4e554447030303036943afdea85e45112233d1d2d3d4d5d6c6718a6e1de08f25a5c9bcb32a761b74"
    private const val V_NOSENDER =
        "4e554447038166666943afd6a85e451122330000000000002a23ac87f593aa7862b9c613e95e30f7"
    private const val V_NOTME =
        "4e554447038177776943afd7001122334455d1d2d3d4d5d6e92c59418a36b79012cc8b184ca93b19"

    private const val INFO_JSON =
        "{\"name\":\"DESKTOP-8K2L\",\"mac\":\"A8:5E:45:11:22:33\",\"ip\":\"192.168.1.20\"," +
            "\"iface\":\"eth0\",\"wol\":true,\"ver\":\"1.0.0\",\"os\":\"Windows 11 23H2\"," +
            "\"state\":\"idle\",\"remain\":0,\"paired\":false,\"ts\":1766043603}"

    private const val PAIR_JSON = "{\"model\":\"Pixel-7\"}"
    private const val PAIR_ACK_JSON =
        "{\"ok\":true,\"already\":false,\"name\":\"DESKTOP-8K2L\"," +
            "\"mac\":\"A8:5E:45:11:22:33\",\"ver\":\"1.0.0\"}"

    /** 测试向量中固定的两端身份 */
    private val PC_MAC = byteArrayOf(0xA8.toByte(), 0x5E, 0x45, 0x11, 0x22, 0x33)
    private val PHONE = byteArrayOf(0xD1.toByte(), 0xD2.toByte(), 0xD3.toByte(), 0xD4.toByte(),
        0xD5.toByte(), 0xD6.toByte())

    private var passed = 0
    private var failed = 0

    private fun hex(s: String): ByteArray {
        val clean = s.filter { !it.isWhitespace() }
        val out = ByteArray(clean.length / 2)
        for (i in out.indices) {
            out[i] = ((Character.digit(clean[i * 2], 16) shl 4) or
                Character.digit(clean[i * 2 + 1], 16)).toByte()
        }
        return out
    }

    private fun toHex(b: ByteArray): String {
        val sb = StringBuilder(b.size * 2)
        for (x in b) sb.append(String.format("%02x", x))
        return sb.toString()
    }

    private fun check(name: String, cond: Boolean, detail: String = "") {
        if (cond) {
            passed++
            println("  PASS  $name")
        } else {
            failed++
            println("  FAIL  $name  $detail")
        }
    }

    @JvmStatic
    fun main(args: Array<String>) {
        println("DbProto v3 黄金向量自测 (Java ${System.getProperty("java.version")})")
        println()

        // ---- 编码：须与 Windows 端及 Python 实现完全一致 ----
        check("encode QUERY",
            toHex(DbProto.encode(DbProto.T_QUERY, 0x1234, 1766043600L,
                DbProto.ANY_ID, PHONE, ByteArray(0), PSK)) == V_QUERY)

        check("encode SHUTDOWN",
            toHex(DbProto.encode(DbProto.T_SHUTDOWN, 0x0000, 1766043601L,
                PC_MAC, PHONE, ByteArray(0), PSK)) == V_SHUTDOWN)

        check("encode CANCEL",
            toHex(DbProto.encode(DbProto.T_CANCEL, 0xFFFF, 1766043602L,
                PC_MAC, PHONE, ByteArray(0), PSK)) == V_CANCEL)

        check("encode INFO",
            toHex(DbProto.encode(DbProto.T_INFO, 0xABCD, 1766043603L,
                PHONE, PC_MAC, INFO_JSON.toByteArray(), PSK)) == V_INFO)

        check("encode ACK",
            toHex(DbProto.encode(DbProto.T_ACK, 0x0102, 1766043604L,
                PHONE, PC_MAC, "{\"ok\":true,\"delay\":10}".toByteArray(), PSK)) == V_ACK)

        check("encode REJECT",
            toHex(DbProto.encode(DbProto.T_REJECT, 0x0103, 1766043605L,
                PHONE, PC_MAC, "{\"ok\":false,\"err\":\"not-me\"}".toByteArray(), PSK)) == V_REJECT)

        check("encode PAIR",
            toHex(DbProto.encode(DbProto.T_PAIR, 0x0301, 1766043610L,
                PC_MAC, PHONE, PAIR_JSON.toByteArray(), PSK)) == V_PAIR)

        check("encode PAIR_ACK",
            toHex(DbProto.encode(DbProto.T_PAIR_ACK, 0x0302, 1766043611L,
                PHONE, PC_MAC, PAIR_ACK_JSON.toByteArray(), PSK)) == V_PAIR_ACK)

        // DISCOVER 及其回包不带签名（标签全 0），使用 encodePublic 与 peek
        check("encodePublic DISCOVER",
            toHex(DbProto.encodePublic(DbProto.T_DISCOVER, 0x0401, 1766043612L,
                DbProto.ANY_ID, PHONE, ByteArray(0))) == V_DISCOVER)

        // ---- 解码 ----
        when (val r = DbProto.decode(hex(V_SHUTDOWN), PSK, 1766043601L)) {
            is DbProto.Parsed.Ok -> {
                check("decode SHUTDOWN type", r.packet.typeByte == DbProto.T_SHUTDOWN)
                check("decode SHUTDOWN seq", r.packet.seq == 0)
                check("decode SHUTDOWN dst", r.packet.dst.contentEquals(PC_MAC))
                check("decode SHUTDOWN src", r.packet.src.contentEquals(PHONE))
                check("decode SHUTDOWN empty payload", r.packet.payload.isEmpty())
            }
            is DbProto.Parsed.Failed -> check("decode SHUTDOWN", false, r.reason.name)
        }

        when (val r = DbProto.decode(hex(V_QUERY), PSK, 1766043605L)) {
            is DbProto.Parsed.Ok -> check("decode QUERY dst=any", r.packet.dst.contentEquals(DbProto.ANY_ID))
            is DbProto.Parsed.Failed -> check("decode QUERY", false, r.reason.name)
        }

        when (val r = DbProto.decode(hex(V_INFO), PSK, 1766043605L)) {
            is DbProto.Parsed.Ok -> {
                check("decode INFO json", r.packet.payloadText == INFO_JSON)
                check("decode INFO seq", r.packet.seq == 0xABCD)
                check("decode INFO len", r.packet.payload.size == 189)
                check("decode INFO 回给手机", r.packet.toMe(PHONE))
                check("decode INFO 不是给别人的", !r.packet.toMe(PC_MAC))
            }
            is DbProto.Parsed.Failed -> check("decode INFO", false, r.reason.name)
        }

        // ---- 拒收 ----
        fun expectReject(name: String, data: ByteArray, psk: ByteArray, now: Long, want: DbProto.Reject) {
            when (val r = DbProto.decode(data, psk, now)) {
                is DbProto.Parsed.Failed -> check(name, r.reason == want, "got ${r.reason}")
                is DbProto.Parsed.Ok -> check(name, false, "accepted ${r.packet}")
            }
        }

        expectReject("reject tampered", hex(V_TAMPERED), PSK, 1766043601L, DbProto.Reject.BAD_HMAC)
        expectReject("reject wrongkey", hex(V_WRONGKEY), PSK, 1766043605L, DbProto.Reject.BAD_HMAC)
        expectReject("reject wrongkey-reverse", hex(V_SHUTDOWN), "0000wrongkey0000".toByteArray(),
            1766043601L, DbProto.Reject.BAD_HMAC)
        expectReject("reject zero sender", hex(V_NOSENDER), PSK, 1766043606L,
            DbProto.Reject.BAD_SENDER)
        expectReject("reject too short(0)", ByteArray(0), PSK, 1766043601L, DbProto.Reject.TOO_SHORT)
        expectReject("reject too short(39)", ByteArray(39), PSK, 1766043601L, DbProto.Reject.TOO_SHORT)

        val badMagic = hex(V_SHUTDOWN).also { it[0] = 'X'.code.toByte() }
        expectReject("reject bad magic", badMagic, PSK, 1766043601L, DbProto.Reject.BAD_MAGIC)

        val badVer = hex(V_SHUTDOWN).also { it[4] = 1 }
        expectReject("reject bad version(v1)", badVer, PSK, 1766043601L, DbProto.Reject.BAD_VERSION)

        // 时间窗边界 ±300
        check("accept ts +300",
            DbProto.decode(hex(V_SHUTDOWN), PSK, 1766043601L + 300) is DbProto.Parsed.Ok)
        expectReject("reject ts +301", hex(V_SHUTDOWN), PSK, 1766043601L + 301,
            DbProto.Reject.STALE_TIMESTAMP)
        expectReject("reject ts -301", hex(V_SHUTDOWN), PSK, 1766043601L - 301,
            DbProto.Reject.STALE_TIMESTAMP)

        // 超长负载
        val huge = DbProto.encode(DbProto.T_INFO, 1, 1766043601L,
            PHONE, PC_MAC, ByteArray(DbProto.MAX_PAYLOAD + 1), PSK)
        expectReject("reject oversize", huge, PSK, 1766043601L, DbProto.Reject.TOO_LARGE)

        // 目标为其它机器：结构合法可解析，但不应由本机认领
        when (val r = DbProto.decode(hex(V_NOTME), PSK, 1766043607L)) {
            is DbProto.Parsed.Ok -> check("not-me 目标不匹配", !r.packet.dst.contentEquals(PC_MAC))
            is DbProto.Parsed.Failed -> check("not-me 应可解析", false, r.reason.name)
        }

        // 预留类型：HMAC 合法即可解析，由上层返回 UNSUPPORTED
        when (val r = DbProto.decode(hex(V_CANCEL), PSK, 1766043605L)) {
            is DbProto.Parsed.Ok -> check("type byte passthrough", r.packet.typeByte == DbProto.T_CANCEL)
            is DbProto.Parsed.Failed -> check("type byte passthrough", false, r.reason.name)
        }

        // ---- DISCOVER 系列：没签名也要能读结构 ----
        when (val r = DbProto.peek(hex(V_DISCOVER))) {
            is DbProto.Parsed.Ok -> {
                check("peek DISCOVER type", r.packet.typeByte == DbProto.T_DISCOVER)
                check("peek DISCOVER dst=any", r.packet.dst.contentEquals(DbProto.ANY_ID))
                check("DISCOVER 无负载", r.packet.payload.isEmpty())
            }
            is DbProto.Parsed.Failed -> check("peek DISCOVER", false, r.reason.name)
        }

        // 带签名校验的 decode 必须拒收（标签全 0）
        expectReject("decode DISCOVER 验签失败", hex(V_DISCOVER), PSK, 1766043612L,
            DbProto.Reject.BAD_HMAC)

        when (val r = DbProto.peek(hex(V_DISCOVER_ACK))) {
            is DbProto.Parsed.Ok -> {
                val j = r.packet.payloadText
                check("peek DISCOVER_ACK name", j.contains("\"name\":\"DESKTOP-8K2L\""))
                check("peek DISCOVER_ACK mac", j.contains("\"mac\":\"A8:5E:45:11:22:33\""))
                check("peek DISCOVER_ACK paired", j.contains("\"paired\":false"))
                check("DISCOVER_ACK 不含密钥", !j.contains("psk"))
            }
            is DbProto.Parsed.Failed -> check("peek DISCOVER_ACK", false, r.reason.name)
        }

        // 错误密钥的 PAIR：结构合法（手机可读出 bad-key 提示），但验签不通过
        when (val r = DbProto.peek(hex(V_BADKEY))) {
            is DbProto.Parsed.Ok -> check("peek badkey type", r.packet.typeByte == DbProto.T_PAIR)
            is DbProto.Parsed.Failed -> check("peek badkey", false, r.reason.name)
        }
        expectReject("badkey 验签失败", hex(V_BADKEY), PSK, 1766043614L, DbProto.Reject.BAD_HMAC)

        // ---- 身份字符串 ----
        check("id 到字符串", DbProto.hex(PC_MAC) == "A85E45112233")
        check("字符串到 id", DbProto.idFromString("A8:5E:45:11:22:33")?.contentEquals(PC_MAC) == true)
        check("字符串到 id（小写短横）",
            DbProto.idFromString("a8-5e-45-11-22-33")?.contentEquals(PC_MAC) == true)
        check("非法 id 返回 null", DbProto.idFromString("A8:5E:45") == null)

        // ---- 往返 ----
        val rnd = java.util.Random(7)
        var rtOk = true
        for (len in intArrayOf(0, 1, 7, 12, 63, 64, 100, 600, 1200)) {
            val payload = ByteArray(len).also { rnd.nextBytes(it) }
            for (t in intArrayOf(DbProto.T_QUERY, DbProto.T_INFO, DbProto.T_PAIR, DbProto.T_PAIR_ACK,
                DbProto.T_SHUTDOWN, DbProto.T_ACK, DbProto.T_CANCEL, DbProto.T_CANCEL_ACK,
                DbProto.T_REJECT)) {
                val seq = rnd.nextInt(0x10000)
                val raw = DbProto.encode(t, seq, 1766043601L, PC_MAC, PHONE, payload, PSK)
                val r = DbProto.decode(raw, PSK, 1766043601L)
                if (r !is DbProto.Parsed.Ok ||
                    r.packet.typeByte != t ||
                    r.packet.seq != seq ||
                    !r.packet.payload.contentEquals(payload) ||
                    !r.packet.dst.contentEquals(PC_MAC) ||
                    !r.packet.src.contentEquals(PHONE)
                ) {
                    rtOk = false
                    println("    roundtrip failed: type=$t len=$len seq=$seq")
                }
            }
        }
        check("roundtrip all types/lengths", rtOk)

        // ---- 防重放 ----
        val g = DbProto.ReplayGuard()
        check("replay first accept", g.accept(1, 1766043601L))
        check("replay dup reject", !g.accept(1, 1766043601L))
        check("replay diff ts accept", g.accept(1, 1766043602L))
        check("replay diff seq accept", g.accept(2, 1766043601L))

        println()
        println("结果: $passed 通过, $failed 失败")
        if (failed > 0) System.exit(1)
    }
}

fun main() = DbProtoSelfTest.main(emptyArray())
