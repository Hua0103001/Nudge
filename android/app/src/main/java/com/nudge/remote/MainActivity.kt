package com.nudge.remote

import android.app.Activity
import android.content.Context
import android.app.AlertDialog
import android.content.Intent
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import android.view.View
import android.widget.Button
import android.widget.EditText
import android.widget.FrameLayout
import android.widget.LinearLayout
import android.widget.ProgressBar
import android.widget.ScrollView
import android.widget.TextView
import java.net.InetAddress
import java.util.concurrent.ExecutorService
import java.util.concurrent.Executors

/**
 * 主界面（v1.1 重构）。
 *
 * 两种形态，互斥：
 * 1. 未绑定电脑：显示引导页，仅此处与设置页可发起扫描；
 * 2. 已绑定电脑：仅显示设备卡、电源光环与状态，不出现任何搜索入口，
 *    添加或更换电脑须经右上角齿轮进入「搜索 / 添加电脑」。
 *
 * 发送策略（无响应时不阻塞，允许连续点击）：
 * - 点关机立即发包，不等待回执即恢复可点状态；700 毫秒内的重复点击视为误触；
 * - 收到回执后才显示倒计时，倒计时为页内卡片，不遮挡操作；
 * - 点开机立即发送 WOL，同样允许连续点击；后台轮询仅更新状态文字，不锁定按钮。
 *
 * 线程模型：短任务使用 io 线程池，开机后的 90 秒轮询使用 poll 线程池，二者分离，
 * 以保证轮询期间仍可发送关机或取消指令。
 */
class MainActivity : Activity() {

    /** 应用外观偏好：在资源解析前覆盖 uiMode，深浅两套配色由此生效 */
    override fun attachBaseContext(newBase: Context) {
        super.attachBaseContext(Appearance.wrap(newBase))
    }

    companion object {
        /** 直接点光环关机：等 10 秒，留够反悔时间（电脑端不再自己定这个数） */
        const val DEFAULT_SHUTDOWN_SECS = 10

        /** 定时关机上限 23:59:59，和电脑端 MAX_DELAY_SECS 对齐 */
        const val MAX_SHUTDOWN_SECS = 86_399

        /**
         * 已确认可达地址的缓存有效期。
         *
         * 更换路由器或重连 Wi-Fi 后，电脑地址会变化，缓存仅在 60 秒内可信：
         * 有效期内走单播（一次往返，开销最小），过期后回到广播重新发现。
         */
        const val IP_CACHE_MS = 60_000L
    }

    private lateinit var store: DeviceStore
    private val io: ExecutorService = Executors.newSingleThreadExecutor()
    private val poll: ExecutorService = Executors.newSingleThreadExecutor()
    private val ui = Handler(Looper.getMainLooper())

    private var me: ByteArray = ByteArray(DbProto.ID_LEN)
    private val devices = mutableListOf<DeviceStore.Device>()
    private var cur: DeviceStore.Device? = null
    private var online: Boolean? = null

    private var wakePolling = false
    private var lastShutdownTap = 0L
    private var lastWakeTap = 0L

    private var cdTotal = 0
    private var cdRemain = 0
    private var cdRunning = false

    /** 本界面创建时用的外观模式；设置页改过主题后返回，靠它比对并重建 */
    private var appliedTheme = Appearance.FOLLOW

    /** 各电脑最近一次确认可达的地址及其确认时刻（elapsedRealtime 毫秒），键为 MAC；IO 线程与界面线程共用 */
    private val ipCache = java.util.concurrent.ConcurrentHashMap<String, Pair<String, Long>>()

    private lateinit var layoutEmpty: View
    private lateinit var scrollBound: ScrollView
    private lateinit var cardDevice: LinearLayout
    private lateinit var tvDevName: TextView
    private lateinit var tvDevMeta: TextView
    private lateinit var tvDevSub: TextView
    private lateinit var chipState: LinearLayout
    private lateinit var dotState: View
    private lateinit var tvState: TextView
    private lateinit var tvStatus: TextView
    private lateinit var tvOrbLabel: TextView
    private lateinit var orbRing: android.widget.ImageView
    private lateinit var btnShutdown: FrameLayout
    private lateinit var btnCancelShutdown: Button
    private lateinit var cardCountdown: LinearLayout
    private lateinit var pbCountdown: ProgressBar
    private lateinit var tvCdSecs: TextView

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        setContentView(R.layout.activity_main)
        Ui.applyBars(this, findViewById(R.id.root))

        store = DeviceStore(this)
        me = store.senderId()
        appliedTheme = Appearance.mode(this)

        layoutEmpty = findViewById(R.id.layoutEmpty)
        scrollBound = findViewById(R.id.scrollBound)
        cardDevice = findViewById(R.id.cardDevice)
        tvDevName = findViewById(R.id.tvDevName)
        tvDevMeta = findViewById(R.id.tvDevMeta)
        tvDevSub = findViewById(R.id.tvDevSub)
        chipState = findViewById(R.id.chipState)
        dotState = findViewById(R.id.dotState)
        tvState = findViewById(R.id.tvState)
        tvStatus = findViewById(R.id.tvStatus)
        tvOrbLabel = findViewById(R.id.tvOrbLabel)
        orbRing = findViewById(R.id.orbRing)
        btnShutdown = findViewById(R.id.btnShutdown)
        btnCancelShutdown = findViewById(R.id.btnCancelShutdown)
        cardCountdown = findViewById(R.id.cardCountdown)
        pbCountdown = findViewById(R.id.pbCountdown)
        tvCdSecs = findViewById(R.id.tvCdSecs)

        findViewById<View>(R.id.btnTimer).setOnClickListener { showTimerDialog() }
        findViewById<View>(R.id.btnSettings).setOnClickListener {
            startActivity(Intent(this, SettingsActivity::class.java))
        }
        findViewById<Button>(R.id.btnFirstScan).setOnClickListener { openScan() }

        btnShutdown.setOnClickListener { onOrbTap() }
        btnCancelShutdown.setOnClickListener { sendCancel() }
        cardDevice.setOnClickListener {
            if (bound().size > 1) showSwitchDialog() else refreshStatus()
        }
    }

    override fun onResume() {
        super.onResume()
        // 主题在设置页改过：本界面的资源与状态栏图标是创建时定的，
        // 不重建就会留着旧配色（连状态栏图标也会和内容对不上）
        if (Appearance.mode(this) != appliedTheme) {
            recreate()
            return
        }
        reload()
        renderAll()
        if (cur != null) refreshStatus()
    }

    override fun onDestroy() {
        // 先落旗标再关线程池：只要 cdRunning 还是 true，看门狗下一轮就会对已关闭的池
        // 提交任务，直接抛 RejectedExecutionException 崩掉
        cdRunning = false
        ui.removeCallbacks(cdTick)
        ui.removeCallbacks(cdWatch)
        ui.removeCallbacks(requeryAfterShutdown)
        io.shutdownNow()
        poll.shutdownNow()
        super.onDestroy()
    }

    // ------------------------------------------------------------ 状态渲染

    private fun bound(): List<DeviceStore.Device> = devices.filter { it.paired }

    private fun reload() {
        devices.clear()
        devices.addAll(store.loadDevices())
    }

    private fun openScan() {
        startActivity(Intent(this, ScanActivity::class.java))
    }

    private fun renderAll() {
        val list = bound()
        if (list.isEmpty()) {
            cur = null
            online = null
            stopCountdown()
            scrollBound.visibility = View.GONE
            layoutEmpty.visibility = View.VISIBLE
            // 还没绑定设备时没有关机对象，定时关机入口不该留着（点了只会超时）
            findViewById<View>(R.id.btnTimer).visibility = View.GONE
            return
        }
        findViewById<View>(R.id.btnTimer).visibility = View.VISIBLE
        layoutEmpty.visibility = View.GONE
        scrollBound.visibility = View.VISIBLE
        val want = list.firstOrNull { it.mac.equals(store.curMac, ignoreCase = true) } ?: list.first()
        store.curMac = want.mac
        cur = want
        renderDeviceCard()
        Ui.chip(chipState, dotState, tvState, online)
        if (tvStatus.text.isNullOrBlank() && !cdRunning) {
            status("中间这颗圆跟着电脑状态走：电脑开着就是「关机」，关掉之后自动变成「开机」")
        }
    }

    private fun renderDeviceCard() {
        val d = cur ?: return
        tvDevName.text = d.name.ifEmpty { "未命名电脑" }
        tvDevMeta.text = "${d.mac}  ·  ${d.ip.ifEmpty { "IP 未知" }}"
        val parts = mutableListOf<String>()
        parts.add(ifaceName(d.iface))
        if (d.os.isNotEmpty()) parts.add(d.os)
        parts.add(if (d.wol) "可唤醒" else "不可唤醒")
        tvDevSub.text = parts.joinToString("  ·  ")

        Ui.chip(chipState, dotState, tvState, online)
        renderOrb()
    }

    /**
     * 圆按钮文案：只看协议给出的在线状态，倒计时期间也不变。
     *
     * online = true 显示关机；online = false 显示开机（发送 WOL）；
     * online = null 表示刚启动尚未收到回包，显示检测中（点击可重新查询）。
     */
    private fun renderOrb() {
        when (online) {
            true -> {
                tvOrbLabel.text = "关机"
                orbRing.alpha = 1f
            }
            false -> {
                tvOrbLabel.text = "开机"
                orbRing.alpha = 0.42f
            }
            null -> {
                tvOrbLabel.text = "检测中"
                orbRing.alpha = 0.6f
            }
        }
    }

    /** 圆按钮只有它一个：在线就关机，离线就开机，未知就先查一次 */
    private fun onOrbTap() {
        val d = cur ?: return
        if (!d.paired) {
            openScan()
            return
        }
        when (online) {
            true -> sendShutdown()
            false -> sendWake()
            null -> {
                status("正在确认电脑状态…")
                refreshStatus()
            }
        }
    }

    private fun status(s: String) {
        tvStatus.text = s
    }

    private fun ifaceName(iface: String): String = when (iface) {
        "eth0" -> "有线"
        "wlan0" -> "无线"
        else -> iface.ifEmpty { "网卡未知" }
    }

    private fun unicastTargets(d: DeviceStore.Device): List<InetAddress> {
        val ip = bestIp(d) ?: return NetClient.broadcastTargets()
        return try {
            listOf(InetAddress.getByName(ip))
        } catch (_: Exception) {
            NetClient.broadcastTargets()
        }
    }

    /** 当前最可信的地址：有效期内的缓存优先，其次为配对时保存的地址；两者皆无则返回空 */
    private fun bestIp(d: DeviceStore.Device): String? {
        val fresh = ipCache[d.mac]?.takeIf { SystemClock.elapsedRealtime() - it.second < IP_CACHE_MS }?.first
        val ip = if (!fresh.isNullOrBlank()) fresh else d.ip
        return ip.takeIf { it.isNotBlank() && it != "0.0.0.0" }
    }

    /**
     * 查询一次这台电脑的状态，只更新界面，不锁定任何按钮。
     *
     * 寻址策略：设备身份以 MAC 为准，地址仅为可达路径，更换网络后即失效。
     * - 缓存有效：先单播，未回应再广播；
     * - 缓存过期：先广播（报文目标锁定该机 MAC，同网段其它电脑不回包），
     *   未回应再单播已保存的地址（跨网段时广播无法送达，单播仍有可能成功）。
     * 收到回执后，将回执中的实际地址写回设备卡与缓存，界面不再停留在失效地址。
     */
    private fun refreshStatus() {
        val d = cur ?: return
        if (!d.paired) return
        val psk = d.key.toByteArray(Charsets.UTF_8)
        val port = store.port
        val target = DbProto.idFromString(d.mac) ?: DbProto.ANY_ID
        val offset = store.clockOffset
        val mac = d.mac

        val fresh = ipCache[mac]?.let { SystemClock.elapsedRealtime() - it.second < IP_CACHE_MS } == true
        val stored = bestIp(d)
        val steps = ArrayList<Pair<List<InetAddress>, Long>>()
        fun addUnicast(ip: String?, windowMs: Long) {
            if (ip == null) return
            try {
                steps.add(listOf(InetAddress.getByName(ip)) to windowMs)
            } catch (_: Exception) {
            }
        }
        if (fresh) {
            addUnicast(stored, 1200)
            steps.add(NetClient.broadcastTargets() to 900)
        } else {
            steps.add(NetClient.broadcastTargets() to 1400)
            addUnicast(stored, 800)
        }

        io.execute {
            var hit = false
            for ((dest, windowMs) in steps) {
                val n = NetClient.scan(psk, me, port, windowMs, offset, dst = target, targets = dest) { info, _ ->
                    hit = true
                    if (info.ip.isNotBlank()) ipCache[mac] = info.ip to SystemClock.elapsedRealtime()
                    ui.post {
                        applyInfo(info)
                        syncCountdown(info)
                    }
                }
                if (n > 0) break
            }
            if (!hit) {
                ipCache.remove(mac)
                ui.post {
                    online = false
                    Ui.chip(chipState, dotState, tvState, online)
                    renderOrb()
                }
            }
        }
    }

    /**
     * 依据电脑回执校正本机倒计时。
     *
     * 电脑端 INFO 的 state 仅取 countdown 与 idle 两个值（早期版本误写为 counting，
     * 导致电脑端取消后手机端仍在计时）。电脑端一旦报告不在倒计时 —— 无论原因为用户
     * 取消还是关机已执行完毕 —— 手机端立即停止计时并给出明确提示。
     */
    private fun syncCountdown(info: NetClient.Info) {
        val counting = info.state == "countdown" && info.remain > 0
        if (!counting) {
            if (cdRunning) {
                stopCountdown()
                status("电脑端已取消关机，倒计时停止。电脑还在正常运行。")
            }
            return
        }
        if (!cdRunning) {
            // 其它手机或电脑托盘发起的关机，本页同步显示
            startCountdown(info.remain)
        } else if (info.remain != cdRemain) {
            // 以电脑端剩余秒数为准对齐，避免两端逐步漂移
            cdRemain = info.remain.coerceAtMost(cdTotal)
            renderCountdown()
        }
    }

    private fun applyInfo(info: NetClient.Info) {
        if (info.mac.isNotBlank() && info.ip.isNotBlank()) {
            ipCache[info.mac] = info.ip to SystemClock.elapsedRealtime()
        }
        val idx = devices.indexOfFirst { it.mac.equals(info.mac, ignoreCase = true) }
        val old = if (idx >= 0) devices[idx] else null
        val merged = DeviceStore.Device(
            name = info.name,
            mac = info.mac,
            ip = info.ip,
            iface = info.iface,
            wol = info.wol,
            os = info.os,
            ver = info.ver,
            lastSeen = System.currentTimeMillis(),
            key = old?.key ?: ""
        )
        if (idx >= 0) devices[idx] = merged else devices.add(merged)
        store.saveDevices(devices)
        if (cur != null && cur!!.mac.equals(info.mac, ignoreCase = true)) {
            cur = merged
            online = true
            renderDeviceCard()
        }
    }

    private fun showSwitchDialog() {
        val list = bound()
        if (list.size < 2) return
        val names = list.map { if (it.paired) it.name else "${it.name}（未配对）" }.toTypedArray()
        AlertDialog.Builder(this)
            .setTitle("切换要遥控的电脑")
            .setItems(names) { _, which ->
                store.curMac = list[which].mac
                online = null
                renderAll()
                refreshStatus()
            }
            .setNegativeButton(R.string.cancel, null)
            .show()
    }

    // ------------------------------------------------------------ 关机

    /**
     * 发送关机指令。倒计时秒数由本机随包下发（电脑端不再设默认值）：
     * 直接点光环取 DEFAULT_SHUTDOWN_SECS；定时关机取用户在浮层中选定的时分秒。
     */
    private fun sendShutdown(delaySecs: Int = DEFAULT_SHUTDOWN_SECS) {
        val d = cur ?: return
        if (!d.paired) {
            openScan()
            return
        }
        val now = SystemClock.elapsedRealtime()
        if (now - lastShutdownTap < 700) return
        lastShutdownTap = now

        val secs = delaySecs.coerceIn(1, MAX_SHUTDOWN_SECS)
        status(if (secs > 60) "正在发送定时关机指令（${humanSecs(secs)}后）…" else "正在发送关机指令…")
        val psk = d.key.toByteArray(Charsets.UTF_8)
        val port = store.port
        val offset = store.clockOffset
        val target = DbProto.idFromString(d.mac) ?: DbProto.ANY_ID
        val dest = unicastTargets(d)
        val payload = "{\"delay\":$secs}".toByteArray(Charsets.UTF_8)

        io.execute {
            var p = NetClient.request(
                psk, me, port, DbProto.T_SHUTDOWN, DbProto.T_ACK, offset,
                dst = target, timeoutMs = 1200, attempts = 1, payload = payload, targets = dest
            )
            if (p == null) {
                // 缓存的 IP 可能已失效（换路由器 / DHCP 换了地址）：按广播再问一次。
                // 目标仍按 MAC 点名，只有那台电脑执行，别机的 not-me 会被丢弃。
                p = NetClient.request(
                    psk, me, port, DbProto.T_SHUTDOWN, DbProto.T_ACK, offset,
                    dst = target, timeoutMs = 1500, attempts = 1, payload = payload,
                    targets = NetClient.broadcastTargets()
                )
            }
            ui.post { onShutdownReply(p, secs) }
        }
    }

    /** 可读时长：「1 小时 5 分」「45 秒」 */
    private fun humanSecs(secs: Int): String {
        val h = secs / 3600
        val m = (secs % 3600) / 60
        val s = secs % 60
        val sb = StringBuilder()
        if (h > 0) sb.append("$h 小时 ")
        if (m > 0) sb.append("$m 分 ")
        if (s > 0 || sb.isEmpty()) sb.append("$s 秒")
        return sb.toString().trim()
    }

    /**
     * 右上角时钟：手动选择时分秒，将换算后的秒数写入关机包。
     *
     * 电脑端无默认倒计时，秒数一律由此处决定；本浮层为「定时关机」的唯一入口。
     */
    private fun showTimerDialog() {
        val d = cur
        if (d == null || !d.paired) {
            openScan()
            return
        }
        val (dlg, root) = Ui.sheet(this, R.layout.dialog_timer)
        val etH = root.findViewById<EditText>(R.id.etHour)
        val etM = root.findViewById<EditText>(R.id.etMin)
        val etS = root.findViewById<EditText>(R.id.etSec)
        val tvErr = root.findViewById<TextView>(R.id.tvTimerError)
        root.findViewById<TextView>(R.id.tvTimerTarget).text =
            "电脑：${d.name.ifEmpty { "未命名电脑" }}"

        fun put(h: Int, m: Int, s: Int) {
            etH.setText("%02d".format(h))
            etM.setText("%02d".format(m))
            etS.setText("%02d".format(s))
            tvErr.visibility = View.GONE
        }
        put(0, 10, 0)

        root.findViewById<Button>(R.id.btnQuick10m).setOnClickListener { put(0, 10, 0) }
        root.findViewById<Button>(R.id.btnQuick30m).setOnClickListener { put(0, 30, 0) }
        root.findViewById<Button>(R.id.btnQuick1h).setOnClickListener { put(1, 0, 0) }
        root.findViewById<Button>(R.id.btnQuick2h).setOnClickListener { put(2, 0, 0) }
        root.findViewById<Button>(R.id.btnTimerCancel).setOnClickListener { dlg.dismiss() }
        root.findViewById<Button>(R.id.btnTimerOk).setOnClickListener {
            val h = etH.text.toString().trim().toIntOrNull() ?: 0
            val m = etM.text.toString().trim().toIntOrNull() ?: 0
            val s = etS.text.toString().trim().toIntOrNull() ?: 0
            fun bad(msg: String) {
                tvErr.text = msg
                tvErr.visibility = View.VISIBLE
            }
            if (h !in 0..23) return@setOnClickListener bad("小时填 0~23")
            if (m !in 0..59) return@setOnClickListener bad("分钟填 0~59")
            if (s !in 0..59) return@setOnClickListener bad("秒填 0~59")
            val total = h * 3600 + m * 60 + s
            if (total <= 0) return@setOnClickListener bad("时长要大于 0")
            dlg.dismiss()
            sendShutdown(total)
            status("定时关机已发出，${humanSecs(total)}后关机")
        }
        dlg.show()
    }

    private fun onShutdownReply(p: DbProto.Packet?, requested: Int = DEFAULT_SHUTDOWN_SECS) {
        if (p == null) {
            status("电脑没回音。可以再点一次；一直没反应就查电脑端服务、密钥和 Wi-Fi")
            return
        }
        val (ok, err) = NetClient.parseAck(p.payloadText)
        if (ok) {
            val delay = NetClient.parseFlatJson(p.payloadText)["delay"]?.toIntOrNull() ?: 10
            if (cdRunning) {
                // 电脑端不重置已在跑的倒计时（协议规定：重发不改已起的计时），回包里的 delay 是剩余秒数，
                // 不能当作总时长重画进度条，否则表盘会刷成满格而数字继续往下走。
                cdRemain = delay.coerceIn(0, cdTotal)
                renderCountdown()
                if (delay + 2 < requested) {
                    status("电脑已在倒计时中（剩 ${delay} 秒），这次的新时长没生效")
                }
            } else {
                startCountdown(delay)
            }
        } else {
            status(
                when (err) {
                    "blocked" -> "电脑上有程序拦住了关机（可能有没保存的文档），到电脑前处理一下"
                    "busy" -> "电脑已经在关机流程里了，可以再点一次刷新倒计时"
                    "cancel-disabled" -> "电脑端配置禁止取消关机"
                    "not-me" -> "目标对不上：这台 IP 上的电脑 MAC 不等于 ${cur?.mac ?: "?"}，请回设置里重新搜索"
                    "sender-denied" -> "这台电脑的白名单里没有本机，到电脑托盘「配对信息」里解绑后重新配一次"
                    else -> "电脑拒绝了指令：${err ?: "未知原因"}"
                }
            )
        }
    }

    private fun startCountdown(seconds: Int) {
        cdTotal = if (seconds > 0) seconds else 1
        cdRemain = cdTotal
        cdRunning = true
        cardCountdown.visibility = View.VISIBLE
        btnCancelShutdown.visibility = View.VISIBLE
        renderOrb()
        renderCountdown()
        ui.removeCallbacks(cdTick)
        ui.postDelayed(cdTick, 1000)
        // 倒计时期间每 2 秒核对一次真实状态，以防电脑端取消
        ui.removeCallbacks(cdWatch)
        ui.postDelayed(cdWatch, 2000)
    }

    /** 只查一次这台电脑的状态；没回包就给 null（机器睡了、服务停了都算没回包） */
    private fun queryOnce(timeoutMs: Int = 900, then: (NetClient.Info?) -> Unit) {
        val d = cur
        if (d == null || !d.paired) {
            then(null)
            return
        }
        val psk = d.key.toByteArray(Charsets.UTF_8)
        val port = store.port
        val offset = store.clockOffset
        val target = DbProto.idFromString(d.mac) ?: DbProto.ANY_ID
        val dest = unicastTargets(d)
        poll.execute {
            var got: NetClient.Info? = null
            try {
                NetClient.scan(psk, me, port, timeoutMs.toLong(), offset, dst = target, targets = dest) { info, _ ->
                    if (info.mac.equals(d.mac, ignoreCase = true)) got = info
                }
            } catch (_: Exception) {
                // 线程池 shutdownNow 或网络异常，均视为无回包
            }
            ui.post { then(got) }
        }
    }

    /** 倒计时看门狗：电脑上点了取消 / 已经关完机，这边 2 秒内就会停表 */
    private val cdWatch: Runnable = object : Runnable {
        override fun run() {
            if (!cdRunning) return
            queryOnce {
                if (!cdRunning) return@queryOnce
                if (it != null) syncCountdown(it)
                if (cdRunning) ui.postDelayed(cdWatch, 2000)
            }
        }
    }

    /** 秒数在倒计时卡片和上面那行说明里一起变，不两边对不上 */
    private fun renderCountdown() {
        tvCdSecs.text = "$cdRemain s"
        pbCountdown.progress = (cdRemain * 100 / cdTotal).coerceIn(0, 100)
        status("电脑已受理，$cdRemain 秒后关机")
    }

    private fun stopCountdown() {
        cdRunning = false
        ui.removeCallbacks(cdTick)
        ui.removeCallbacks(cdWatch)
        cardCountdown.visibility = View.GONE
        btnCancelShutdown.visibility = View.GONE
        renderOrb()
    }

    private val cdTick = object : Runnable {
        override fun run() {
            if (!cdRunning) return
            cdRemain -= 1
            if (cdRemain <= 0) {
                stopCountdown()
                status("电脑应该正在关机。还在运行的话，到电脑前看一眼")
                // 待关机完成后再次查询，将圆按钮切换为「开机」
                ui.removeCallbacks(requeryAfterShutdown)
                ui.postDelayed(requeryAfterShutdown, 8000)
                return
            }
            renderCountdown()
            ui.postDelayed(this, 1000)
        }
    }

    private val requeryAfterShutdown = Runnable {
        online = null
        renderOrb()
        refreshStatus()
    }

    private fun sendCancel() {
        val d = cur ?: return
        status("正在取消…")
        val psk = d.key.toByteArray(Charsets.UTF_8)
        val port = store.port
        val offset = store.clockOffset
        val target = DbProto.idFromString(d.mac) ?: DbProto.ANY_ID
        val dest = unicastTargets(d)

        io.execute {
            var p = NetClient.request(
                psk, me, port, DbProto.T_CANCEL, DbProto.T_CANCEL_ACK, offset,
                dst = target, timeoutMs = 1500, attempts = 2, targets = dest
            )
            if (p == null) {
                // 同关机：IP 缓存失效时改走广播，避免"电脑明明在却取消不了"
                p = NetClient.request(
                    psk, me, port, DbProto.T_CANCEL, DbProto.T_CANCEL_ACK, offset,
                    dst = target, timeoutMs = 1500, attempts = 1,
                    targets = NetClient.broadcastTargets()
                )
            }
            ui.post {
                if (p == null) {
                    // 无回执时先复核一次，电脑端可能已自行取消
                    status("没收到确认，正在核对电脑状态…")
                    queryOnce(1200) { info ->
                        if (info != null && !(info.state == "countdown" && info.remain > 0)) {
                            stopCountdown()
                            status("电脑端已取消关机，倒计时已停。电脑还在正常运行。")
                        } else {
                            status("没收到确认，关机可能仍会执行，到电脑前确认一下")
                        }
                    }
                    return@post
                }
                val (ok, err) = NetClient.parseAck(p.payloadText)
                if (ok) {
                    stopCountdown()
                    status("已取消关机，电脑会继续运行")
                } else {
                    when (err) {
                        // 电脑端报 idle 说明其已取消或已关机，本机计时已失效
                        "not-counting" -> {
                            stopCountdown()
                            status("电脑端已取消关机，倒计时已停。电脑还在正常运行。")
                        }
                        "not-me" -> status("目标对不上，取消指令没送到那台电脑")
                        else -> status("取消失败：${err ?: "未知原因"}")
                    }
                }
            }
        }
    }

    // ------------------------------------------------------------ 开机

    private fun sendWake() {
        val d = cur ?: return
        if (!d.paired) {
            openScan()
            return
        }
        if (!d.wol) {
            AlertDialog.Builder(this)
                .setTitle("这台电脑不能远程开机")
                .setMessage(
                    "它上报的网卡是「${ifaceName(d.iface)}」。\n\n" +
                        "魔术包唤醒要靠有线网卡：无线网卡在关机后通常整块断电，收不到唤醒包。\n" +
                        "若该机实际使用有线网络，请在电脑托盘右键 →「环境自检…」，确认「魔术包唤醒属性」是否正常。"
                )
                .setPositiveButton(R.string.ok, null)
                .show()
            return
        }
        val now = SystemClock.elapsedRealtime()
        if (now - lastWakeTap < 700) return
        lastWakeTap = now

        status("正在发送唤醒包…")
        io.execute {
            val sent = NetClient.wake(d.mac)
            ui.post {
                status(if (sent) "唤醒包已发出，等电脑启动…" else "唤醒包没发出去，检查手机网络")
                if (sent) startWakePoll(d)
            }
        }
    }

    /** 后台轮询到开机为止；不锁按钮，用户随时可以再点开机或直接点关机 */
    private fun startWakePoll(d: DeviceStore.Device) {
        if (wakePolling) return
        wakePolling = true
        val psk = d.key.toByteArray(Charsets.UTF_8)
        val port = store.port
        val target = DbProto.idFromString(d.mac) ?: DbProto.ANY_ID
        val start = System.currentTimeMillis()

        poll.execute {
            var up = false
            // 首轮单播打的是配对时或缓存里的地址，换路由器（DHCP 改了地址）必然打空，
            // 所以打空一次立即改用广播补问，不再死磕旧 IP。
            var dest = unicastTargets(d)
            var canFallback = bestIp(d) != null

            fun probe(windowMs: Long) {
                val n = NetClient.scan(psk, me, port, windowMs, store.clockOffset, dst = target, targets = dest) { info, _ ->
                    if (info.mac.equals(d.mac, ignoreCase = true)) up = true
                    ui.post { applyInfo(info) }
                }
                if (n > 0) up = true
            }

            try {
                var first = true
                while (!up && System.currentTimeMillis() - start < 90_000) {
                    // 首轮只等 1 秒：服务随系统启动并依赖 Tcpip，桌面出现时通常已在监听
                    Thread.sleep(if (first) 1000 else 2500)
                    first = false
                    probe(1200)
                    if (!up && canFallback) {
                        dest = NetClient.broadcastTargets()
                        canFallback = false
                        probe(1200)
                    }
                    val secs = ((System.currentTimeMillis() - start) / 1000).toInt()
                    ui.post {
                        if (!up) status("等电脑启动… ${secs}s（可再点开机重发）")
                    }
                }
            } catch (_: InterruptedException) {
                // 页面退出时线程池被 shutdownNow 中断，静默结束，不记为致命错误
                return@execute
            } catch (_: Exception) {
                // 轮询仅用于辅助显示，任何异常均不应导致应用崩溃
            }
            ui.post {
                wakePolling = false
                if (up) {
                    online = true
                    Ui.chip(chipState, dotState, tvState, online)
                    status("电脑已开机")
                } else {
                    status("90 秒没检测到开机。查：BIOS 的 Wake on LAN / ErP、网卡「魔术包唤醒」、快速启动、网线")
                }
            }
        }
    }

    // 保留旧调用入口，切换设备或被解除绑定时给出提示
    @Suppress("unused")
    private fun toast(s: String) {
        Ui.toast(this, s)
    }
}
