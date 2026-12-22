package com.nudge.remote

import android.app.Activity
import android.content.Context
import android.content.Intent
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.view.View
import android.view.ViewGroup
import android.widget.BaseAdapter
import android.widget.Button
import android.widget.ImageButton
import android.widget.ImageView
import android.widget.LinearLayout
import android.widget.ListView
import android.widget.TextView
import java.net.InetAddress
import java.util.concurrent.ExecutorService
import java.util.concurrent.Executors

/**
 * 扫描页（v1.1 新增）。
 *
 * 入口有二：① 未绑定电脑时主界面的引导按钮；② 设置中的「搜索 / 添加电脑」。
 * 主界面完成绑定后不再出现搜索入口。
 *
 * 扫描使用不鉴权的 DISCOVER，先列出电脑名、MAC 与 IP，选中后再输入 8 位密钥配对。
 */
class ScanActivity : Activity() {

    /** 应用外观偏好：在资源解析前覆盖 uiMode，深浅两套配色由此生效 */
    override fun attachBaseContext(newBase: Context) {
        super.attachBaseContext(Appearance.wrap(newBase))
    }

    private lateinit var store: DeviceStore
    private val io: ExecutorService = Executors.newSingleThreadExecutor()
    private val ui = Handler(Looper.getMainLooper())

    private var me: ByteArray = ByteArray(DbProto.ID_LEN)
    private val rows = mutableListOf<DeviceStore.Device>()
    private lateinit var adapter: ScanAdapter
    private lateinit var listScan: ListView
    private lateinit var stateScan: View
    private lateinit var tvScanState: TextView
    private lateinit var tvScanHint: TextView
    private lateinit var btnRescan: TextView
    private var scanning = false

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        setContentView(R.layout.activity_scan)
        Ui.applyBars(this, findViewById(R.id.root))

        store = DeviceStore(this)
        me = store.senderId()

        listScan = findViewById(R.id.listScan)
        stateScan = findViewById(R.id.stateScan)
        tvScanState = findViewById(R.id.tvScanState)
        tvScanHint = findViewById(R.id.tvScanHint)
        btnRescan = findViewById(R.id.btnRescan)

        adapter = ScanAdapter()
        listScan.adapter = adapter
        listScan.setOnItemClickListener { _, _, position, _ -> onPick(rows[position]) }

        findViewById<ImageButton>(R.id.btnBack).setOnClickListener { finish() }
        btnRescan.setOnClickListener { startScan() }

        startScan()
    }

    override fun onDestroy() {
        io.shutdownNow()
        super.onDestroy()
    }

    private fun startScan() {
        if (scanning) return
        scanning = true
        rows.clear()
        adapter.notifyDataSetChanged()
        stateScan.visibility = View.VISIBLE
        tvScanState.text = "正在扫描…\n（广播发出去，等电脑应答，最多 3 秒）"
        btnRescan.alpha = 0.5f

        val port = store.port
        io.execute {
            val found = NetClient.discover(me, port, 3200)
            ui.post {
                scanning = false
                btnRescan.alpha = 1f
                // 保留已保存的密钥：同一台电脑重新扫描后仍视为已绑定
                val saved = store.loadDevices()
                for (info in found) {
                    val old = saved.firstOrNull { it.mac.equals(info.mac, ignoreCase = true) }
                    rows.add(
                        DeviceStore.Device(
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
                    )
                }
                rows.sortWith(compareByDescending<DeviceStore.Device> { it.isWired }.thenBy { it.name })
                adapter.notifyDataSetChanged()
                if (rows.isEmpty()) {
                    stateScan.visibility = View.VISIBLE
                    tvScanState.text = "没找到电脑。\n\n① 电脑端服务在运行吗\n② 手机和电脑是不是同一个 Wi-Fi\n③ 访客网络 / AP 隔离会挡广播\n④ 防火墙要放行 UDP $port"
                } else {
                    stateScan.visibility = View.GONE
                    tvScanHint.text = "发现 ${rows.size} 台电脑。点一台，输入它托盘图标里的 8 位密钥就能绑定。"
                }
            }
        }
    }

    private fun onPick(d: DeviceStore.Device) {
        Ui.pairDialog(
            this, d,
            send = { key, cb ->
                io.execute {
                    val r = NetClient.pair(
                        key, me, store.port, d.mac, store.clockOffset,
                        targets = unicastTargets(d)
                    )
                    ui.post { cb(r) }
                }
            },
            onPaired = { name, key -> savePaired(d, name, key) }
        )
    }

    private fun savePaired(d: DeviceStore.Device, name: String, key: String) {
        val list = store.loadDevices()
        val idx = list.indexOfFirst { it.mac.equals(d.mac, ignoreCase = true) }
        val merged = DeviceStore.Device(
            name = name,
            mac = d.mac,
            ip = d.ip,
            iface = d.iface,
            wol = d.wol,
            os = d.os,
            ver = d.ver,
            lastSeen = System.currentTimeMillis(),
            key = key
        )
        if (idx >= 0) list[idx] = merged else list.add(merged)
        store.saveDevices(list)
        store.curMac = d.mac
        Ui.toast(this, "「$name」已绑定")

        // 同时校准一次时钟，确保后续指令落在对端 ±300 秒窗口内
        val psk = key.toByteArray(Charsets.UTF_8)
        val dst = DbProto.idFromString(d.mac) ?: DbProto.ANY_ID
        val port = store.port
        val dest = unicastTargets(d)
        io.execute {
            NetClient.scan(psk, me, port, 1200, store.clockOffset, dst = dst, targets = dest) { info, _ ->
                val off = info.ts - DbProto.nowSeconds()
                if (Math.abs(off - store.clockOffset) > 2) store.clockOffset = off
            }
            ui.post { finish() }
        }
    }

    private fun unicastTargets(d: DeviceStore.Device): List<InetAddress> {
        if (d.ip.isBlank() || d.ip == "0.0.0.0") return NetClient.broadcastTargets()
        return try {
            listOf(InetAddress.getByName(d.ip))
        } catch (_: Exception) {
            NetClient.broadcastTargets()
        }
    }

    private inner class ScanAdapter : BaseAdapter() {
        override fun getCount(): Int = rows.size
        override fun getItem(position: Int): Any = rows[position]
        override fun getItemId(position: Int): Long = position.toLong()

        override fun getView(position: Int, convertView: View?, parent: ViewGroup?): View {
            val view = convertView ?: layoutInflater.inflate(R.layout.item_scan, parent, false)
            val d = rows[position]
            view.findViewById<TextView>(R.id.tvName).text = d.name
            view.findViewById<TextView>(R.id.tvSub).text =
                "${d.mac}   ${d.ip.ifEmpty { "IP 未知" }}"

            val parts = mutableListOf<String>()
            if (d.os.isNotEmpty()) parts.add(d.os)
            parts.add(
                when (d.iface) {
                    "eth0" -> "有线"
                    "wlan0" -> "无线"
                    else -> d.iface.ifEmpty { "网卡未知" }
                }
            )
            parts.add(if (d.wol) "可唤醒" else "不可唤醒")
            view.findViewById<TextView>(R.id.tvMeta).text = parts.joinToString("  ·  ")

            view.findViewById<TextView>(R.id.tvBadge).visibility =
                if (d.paired) View.VISIBLE else View.GONE
            return view
        }
    }
}
