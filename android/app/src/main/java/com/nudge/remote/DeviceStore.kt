package com.nudge.remote

import android.content.Context

/**
 * 本地存储：psk / 端口 / 时钟偏移 / 已发现的设备列表。
 *
 * 选用 SharedPreferences 而非 DataStore：后者需引入 androidx.datastore 与
 * kotlinx-coroutines（约 1 MB），对十余条设备记录而言开销过大。
 * 设备列表序列化为手写 JSON，存入单个字符串键。
 */
class DeviceStore(context: Context) {

    data class Device(
        val name: String,
        val mac: String,
        val ip: String,
        val iface: String,
        val wol: Boolean,
        val os: String,
        val ver: String,
        var lastSeen: Long = System.currentTimeMillis(),
        /** 配对密钥（每台电脑一组，8 位纯数字）；空表示尚未配对 */
        val key: String = ""
    ) {
        val isWired: Boolean get() = iface == "eth0"

        /** 已配对：已保存该电脑的密钥 */
        val paired: Boolean get() = key.length in 6..64
    }

    private val sp = context.getSharedPreferences("nudge", Context.MODE_PRIVATE)

    /**
     * 旧版全局密钥。自 v3 起各电脑密钥存于 Device.key，本字段仅用于
     * 读取旧版本升级数据，新代码不得写入。
     */
    @Deprecated("改用每台设备的 Device.key")
    var psk: String
        get() = sp.getString(KEY_PSK, "") ?: ""
        set(v) = sp.edit().putString(KEY_PSK, v).apply()

    var port: Int
        get() = sp.getInt(KEY_PORT, DbProto.DEFAULT_PORT)
        set(v) = sp.edit().putInt(KEY_PORT, v).apply()

    /** 与电脑的时钟偏移，单位秒；发送时 ts 取本机秒加该偏移 */
    var clockOffset: Long
        get() = sp.getLong(KEY_OFFSET, 0L)
        set(v) = sp.edit().putLong(KEY_OFFSET, v).apply()

    /**
     * 主界面当前遥控的电脑 MAC。
     *
     * 配对多台时主界面仅展示一台；解除或清空后回退为列表中首个已配对设备。
     */
    var curMac: String
        get() = sp.getString(KEY_CUR_MAC, "") ?: ""
        set(v) = sp.edit().putString(KEY_CUR_MAC, v).apply()

    @Deprecated("改用每台设备的 Device.key")
    fun pskBytes(): ByteArray = psk.toByteArray(Charsets.UTF_8)

    @Deprecated("改用每台设备的 Device.paired")
    fun hasPsk(): Boolean = psk.length in 6..64

    // ------------------------------------------------------------ 本机身份

    /**
     * 本机 6 字节发送方 ID：首次使用时随机生成并持久化。
     *
     * 该值非密钥，仅用于区分指令来源：
     * 电脑端回执会原样带回此 ID，手机据此过滤其它设备的回包；
     * 电脑端可将其用于 allow_senders 白名单（默认不限制）。
     */
    fun senderId(): ByteArray {
        val hex = sp.getString(KEY_SENDER, "") ?: ""
        val saved = DbProto.idFromString(hex)
        if (saved != null && !saved.contentEquals(DbProto.ANY_ID)) return saved

        val raw = ByteArray(DbProto.ID_LEN)
        java.security.SecureRandom().nextBytes(raw)
        if (raw.contentEquals(DbProto.ANY_ID)) raw[0] = 1
        sp.edit().putString(KEY_SENDER, DbProto.hex(raw)).apply()
        return raw
    }

    /** 发送方 ID 的十六进制形式，供用户填写白名单时抄录 */
    fun senderIdHex(): String = DbProto.hex(senderId())

    // ------------------------------------------------------------ 设备列表

    fun loadDevices(): MutableList<Device> {
        val raw = sp.getString(KEY_DEVICES, "") ?: ""
        val list = mutableListOf<Device>()
        if (raw.isBlank()) return list
        for (obj in splitObjects(raw)) {
            val m = NetClient.parseFlatJson(obj)
            val mac = m["mac"] ?: continue
            list.add(
                Device(
                    name = m["name"] ?: "未命名",
                    mac = mac,
                    ip = m["ip"] ?: "",
                    iface = m["iface"] ?: "",
                    wol = m["wol"] == "true",
                    os = m["os"] ?: "",
                    ver = m["ver"] ?: "",
                    lastSeen = (m["lastSeen"] ?: "0").toLongOrNull() ?: 0L,
                    key = m["key"] ?: ""
                )
            )
        }
        return list
    }

    fun saveDevices(list: List<Device>) {
        val sb = StringBuilder("[")
        list.forEachIndexed { idx, d ->
            if (idx > 0) sb.append(',')
            sb.append("{\"name\":\"").append(esc(d.name))
                .append("\",\"mac\":\"").append(esc(d.mac))
                .append("\",\"ip\":\"").append(esc(d.ip))
                .append("\",\"iface\":\"").append(esc(d.iface))
                .append("\",\"wol\":").append(d.wol)
                .append(",\"os\":\"").append(esc(d.os))
                .append("\",\"ver\":\"").append(esc(d.ver))
                .append("\",\"lastSeen\":").append(d.lastSeen)
                .append(",\"key\":\"").append(esc(d.key))
                .append("\"}")
        }
        sb.append(']')
        sp.edit().putString(KEY_DEVICES, sb.toString()).apply()
    }

    /** 合并扫描结果：按 MAC 覆盖，保持原有顺序（有线优先） */
    fun mergeScanned(existing: List<Device>, scanned: List<Device>): MutableList<Device> {
        val map = LinkedHashMap<String, Device>()
        for (d in existing) map[d.mac] = d
        for (d in scanned) map[d.mac] = d
        val out = map.values.toMutableList()
        out.sortWith(compareByDescending<Device> { it.isWired }.thenBy { it.name })
        return out
    }

    companion object {
        private const val KEY_PSK = "psk"
        private const val KEY_PORT = "port"
        private const val KEY_OFFSET = "clock_offset"
        private const val KEY_DEVICES = "devices"
        private const val KEY_SENDER = "sender_id"
        private const val KEY_CUR_MAC = "cur_mac"

        /** 将 [{…},{…}] 拆分为单个对象字符串，不依赖 JSON 库 */
        fun splitObjects(raw: String): List<String> {
            val out = ArrayList<String>()
            var depth = 0
            var start = -1
            var inStr = false
            var esc = false
            for ((i, c) in raw.withIndex()) {
                if (inStr) {
                    when {
                        esc -> esc = false
                        c == '\\' -> esc = true
                        c == '"' -> inStr = false
                    }
                    continue
                }
                when (c) {
                    '"' -> inStr = true
                    '{' -> {
                        if (depth == 0) start = i
                        depth++
                    }
                    '}' -> {
                        depth--
                        if (depth == 0 && start >= 0) {
                            out.add(raw.substring(start, i + 1))
                        }
                    }
                }
            }
            return out
        }

        private fun esc(s: String): String {
            val sb = StringBuilder(s.length)
            for (c in s) {
                when (c) {
                    '"' -> sb.append("\\\"")
                    '\\' -> sb.append("\\\\")
                    '\n' -> sb.append("\\n")
                    '\r' -> sb.append("\\r")
                    else -> if (c.code < 0x20) sb.append(' ') else sb.append(c)
                }
            }
            return sb.toString()
        }
    }
}
