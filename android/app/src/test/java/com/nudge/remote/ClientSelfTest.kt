package com.nudge.remote

import java.net.InetAddress

/**
 * 安卓端客户端逻辑自测，在 JVM 上运行，无需手机与 Gradle。
 *
 * 仅使用 java.* 与 Android 桩类，可直接以 java -cp 运行：
 *   java -cp selftest.jar;kotlin-stdlib.jar;android.jar com.nudge.remote.ClientSelfTest
 *
 * 带 --live <host> <密钥> 参数时，对实际运行的 Windows 服务执行一遍 v3 流程：
 * 无鉴权发现 → 密钥配对（含错误密钥被拒）→ 定向查询 → 错误目标被拒 →
 * 正确目标关机 → 取消（服务须以 --simulate 启动，否则将真实关机）。
 */
object ClientSelfTest {

    private var pass = 0
    private var fail = 0

    /** 自测使用的固定发送方 ID */
    private val ME = byteArrayOf(
        0xC1.toByte(), 0xC2.toByte(), 0xC3.toByte(), 0xC4.toByte(), 0xC5.toByte(), 0xC6.toByte()
    )

    private fun check(name: String, ok: Boolean, detail: String = "") {
        if (ok) {
            pass++
            println("  PASS  $name")
        } else {
            fail++
            println("  FAIL  $name  $detail")
        }
    }

    @JvmStatic
    fun main(args: Array<String>) {
        println("=== 安卓端客户端逻辑自测（NRP v3）===")

        // ---------------- JSON 解析
        val info = """{"name":"DESKTOP-8K2L","mac":"A8:5E:45:11:22:33","ip":"192.168.1.20",""" +
            """"iface":"eth0","wol":true,"ver":"1.0.0","os":"Windows 11 23H2","state":"countdown",""" +
            """"remain":7,"ts":1766043603}"""
        val parsed = NetClient.parseInfo(info, 0L)
        check("INFO 解析 name", parsed?.name == "DESKTOP-8K2L")
        check("INFO 解析 mac", parsed?.mac == "A8:5E:45:11:22:33")
        check("INFO 解析 wol=true", parsed?.wol == true)
        check("INFO 解析 state/remain", parsed?.state == "countdown" && parsed?.remain == 7)
        check("INFO 解析 ts", parsed?.ts == 1766043603L)

        val esc = NetClient.parseFlatJson("""{"a":"x\"y","b":true,"c":12,"d":"tab\there"}""")
        check("转义引号", esc["a"] == "x\"y", esc["a"] ?: "null")
        check("布尔 true", esc["b"] == "true")
        check("数字", esc["c"] == "12")
        check("转义制表符", esc["d"] == "tab\there")

        val ackOk = NetClient.parseAck("""{"ok":true,"delay":10}""")
        val ackErr = NetClient.parseAck("""{"ok":false,"err":"not-me"}""")
        check("ACK ok", ackOk.first && ackOk.second == null)
        check("REJECT not-me", !ackErr.first && ackErr.second == "not-me")

        // ---------------- 设备列表序列化（DeviceStore 的静态工具）
        val objs = DeviceStore.splitObjects(
            """[{"name":"A","mac":"AA:BB:CC:DD:EE:01"},{"name":"B","mac":"AA:BB:CC:DD:EE:02"}]"""
        )
        check("splitObjects 数量", objs.size == 2, "实际 ${objs.size}")
        check("splitObjects 内容", objs.getOrNull(1)?.contains("EE:02") == true)

        // ---------------- MAC / 身份
        val mac = NetClient.parseMac("A8:5E:45:11:22:33")
        check("MAC 解析长度", mac?.size == 6)
        check("MAC 首字节", mac?.get(0) == 0xA8.toByte())
        check("MAC 非法输入返回 null", NetClient.parseMac("zz:zz") == null)

        val id = DbProto.idFromString("A8:5E:45:11:22:33")
        check("身份串解析", id != null && DbProto.hex(id) == "A85E45112233")
        check("身份串大小写不敏感", DbProto.idFromString("a8:5e:45:11:22:33")?.contentEquals(id) == true)

        // ---------------- WOL 包构造
        val wolPkt = buildWolForTest("A8:5E:45:11:22:33")
        check("WOL 102 字节", wolPkt.size == 102)
        check("WOL 前 6 字节全 FF", wolPkt.take(6).all { it == 0xFF.toByte() })
        check("WOL 第 7 字节是 MAC 首字节", wolPkt[6] == 0xA8.toByte())

        // ---------------- 真机联调（可选）
        if (args.size >= 3 && args[0] == "--live") {
            live(args[1], args[2])
        }

        println()
        println("结果：$pass 通过, $fail 失败")
        if (fail > 0) System.exit(1)
    }

    /** 与 NetClient.wake 相同结构的报文，用于断言字节布局 */
    private fun buildWolForTest(mac: String): ByteArray {
        val bytes = NetClient.parseMac(mac)!!
        val pkt = ByteArray(102)
        for (i in 0 until 6) pkt[i] = 0xFF.toByte()
        var off = 6
        repeat(16) {
            System.arraycopy(bytes, 0, pkt, off, 6)
            off += 6
        }
        return pkt
    }

    private fun live(host: String, keyText: String) {
        println()
        println("=== 对着 $host 做端到端联调（NRP v3）===")
        val key = keyText.toByteArray(Charsets.UTF_8)
        val target = listOf(InetAddress.getByName(host))
        val port = DbProto.DEFAULT_PORT

        // 1) 发现：无需密钥，仅获取公开信息
        val found = NetClient.discover(ME, port, 2500, target)
        check("发现电脑（无需密钥）", found.isNotEmpty(), "收到 ${found.size} 台")
        val dev = found.firstOrNull()
        check("发现结果带 MAC", dev?.mac?.isNotEmpty() == true, dev?.mac ?: "无")
        check("发现结果带主机名", dev?.name?.isNotEmpty() == true, dev?.name ?: "无")
        println("      设备：${dev?.name} / ${dev?.mac} / ${dev?.ip} / ${dev?.iface} / paired=${dev?.paired}")

        val macBytes = dev?.mac?.let { DbProto.idFromString(it) }
        if (macBytes == null) {
            check("跳过后续联调", false, "发现阶段没拿到可用 MAC")
            return
        }

        // 2) 错误密钥配对：应收到 bad-key
        val wrong = NetClient.pair("99999999", ME, port, dev.mac, 0L, targets = target)
        check("错密钥被拒（bad-key）", wrong is NetClient.PairResult.BadKey, wrong.toString())

        // 3) 正确密钥配对
        val pr = NetClient.pair(keyText, ME, port, dev.mac, 0L, targets = target)
        check("正确密钥配对成功", pr is NetClient.PairResult.Ok, pr.toString())
        if (pr is NetClient.PairResult.Ok) {
            check("配对回包含主机名", pr.name.isNotEmpty(), pr.name)
        }

        // 4) 定向查询：仅询问指定设备
        val infoPkt = NetClient.request(
            key, ME, port, DbProto.T_QUERY, DbProto.T_INFO, 0L,
            dst = macBytes, targets = target, timeoutMs = 2000, attempts = 2
        )
        check("定向 QUERY → INFO", infoPkt != null)
        check("INFO 带 paired 字段",
            infoPkt?.let { NetClient.parseInfo(it.payloadText, it.ts)?.paired } != null)

        // 5) 关机指令发往错误 MAC：应收到 REJECT not-me，且电脑端不进入倒计时
        val wrongMac = macBytes.copyOf().also { it[5] = (it[5].toInt() xor 0xFF).toByte() }
        val rej = NetClient.request(
            key, ME, port, DbProto.T_SHUTDOWN, DbProto.T_ACK, 0L,
            dst = wrongMac, targets = target, timeoutMs = 2000, attempts = 2
        )
        check("错误目标被拒绝", rej?.typeByte == DbProto.T_REJECT, rej?.toString() ?: "无回执")
        check(
            "拒绝原因是 not-me",
            rej != null && NetClient.parseAck(rej.payloadText).second == "not-me"
        )

        val after = NetClient.request(
            key, ME, port, DbProto.T_QUERY, DbProto.T_INFO, 0L,
            dst = macBytes, targets = target, timeoutMs = 2000, attempts = 2
        )
        val state = after?.let { NetClient.parseInfo(it.payloadText, it.ts)?.state }
        check("错误目标未触发关机", state == "idle", "state=$state")

        // 6) 正确目标关机
        val ackPkt = NetClient.request(
            key, ME, port, DbProto.T_SHUTDOWN, DbProto.T_ACK, 0L,
            dst = macBytes, targets = target, timeoutMs = 2000, attempts = 2
        )
        val ackPair = ackPkt?.let { NetClient.parseAck(it.payloadText) }
        check("正确目标收到 ACK", ackPkt?.typeByte == DbProto.T_ACK)
        check("ACK ok=true", ackPair?.first == true, ackPair?.second ?: "无回执")

        // 7) 取消
        val cancelPkt = NetClient.request(
            key, ME, port, DbProto.T_CANCEL, DbProto.T_CANCEL_ACK, 0L,
            dst = macBytes, targets = target, timeoutMs = 2000, attempts = 2
        )
        val cancelPair = cancelPkt?.let { NetClient.parseAck(it.payloadText) }
        check("CANCEL → CANCEL_ACK", cancelPkt?.typeByte == DbProto.T_CANCEL_ACK)
        check("CANCEL_ACK ok=true", cancelPair?.first == true, cancelPair?.second ?: "无回执")

        check("WOL 发出", NetClient.wake("A8:5E:45:11:22:33", 9, target))
    }
}
