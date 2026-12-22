package com.nudge.remote

import android.app.Activity
import android.content.Context
import android.app.AlertDialog
import android.content.Intent
import android.os.Bundle
import android.view.Gravity
import android.view.View
import android.widget.Button
import android.widget.EditText
import android.widget.ImageButton
import android.widget.LinearLayout
import android.widget.TextView

/**
 * 设置页（v1.1）：搜索入口迁至此处，另含端口与关于。
 *
 * 主界面绑定后不再显示「搜索」，添加或更换电脑均由此进入。
 */
class SettingsActivity : Activity() {

    /** 应用外观偏好：在资源解析前覆盖 uiMode，深浅两套配色由此生效 */
    override fun attachBaseContext(newBase: Context) {
        super.attachBaseContext(Appearance.wrap(newBase))
    }

    private lateinit var store: DeviceStore
    private lateinit var listBound: LinearLayout
    private lateinit var etPort: EditText
    private lateinit var tvVersion: TextView

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        setContentView(R.layout.activity_settings)
        Ui.applyBars(this, findViewById(R.id.root))

        store = DeviceStore(this)
        listBound = findViewById(R.id.listBound)
        etPort = findViewById(R.id.etPort)
        tvVersion = findViewById(R.id.tvVersion)

        findViewById<ImageButton>(R.id.btnBack).setOnClickListener { finish() }
        findViewById<View>(R.id.rowSearch).setOnClickListener {
            startActivity(Intent(this, ScanActivity::class.java))
        }
        findViewById<View>(R.id.rowAppearance).setOnClickListener { pickAppearance() }
        renderAppearance()

        etPort.setText(store.port.toString())
        tvVersion.text = "版本 ${AppInfo.VERSION}  ·  ${AppInfo.PROTO}\n本机 ID  ${store.senderIdHex()}\n端口  ${store.port}"
        tvVersion.setTextIsSelectable(true)

        findViewById<Button>(R.id.btnSave).setOnClickListener {
            val port = etPort.text.toString().trim().toIntOrNull()
            if (port == null || port !in 1..65535) {
                Ui.toast(this, "端口无效：应为 1~65535")
                return@setOnClickListener
            }
            store.port = port
            tvVersion.text = "版本 ${AppInfo.VERSION}  ·  ${AppInfo.PROTO}\n本机 ID  ${store.senderIdHex()}\n端口  $port"
            Ui.toast(this, "已保存")
            finish()
        }
    }

    override fun onResume() {
        super.onResume()
        etPort.setText(store.port.toString())
        rebuildBound()
    }

    /** 外观行的当前取值 */
    private fun renderAppearance() {
        findViewById<TextView>(R.id.tvAppearance).text =
            Appearance.label(Appearance.mode(this))
    }

    /**
     * 选择外观：跟随系统 / 深色 / 浅色。
     *
     * 选择后写入偏好并重建本页；返回上一层时其余页面按新配置重新创建。
     */
    private fun pickAppearance() {
        val mode = Appearance.mode(this)
        val items = arrayOf(
            Appearance.label(Appearance.FOLLOW),
            Appearance.label(Appearance.DARK),
            Appearance.label(Appearance.LIGHT)
        )
        val checked = when (mode) {
            Appearance.DARK -> 1
            Appearance.LIGHT -> 2
            else -> 0
        }
        AlertDialog.Builder(this)
            .setTitle("主题")
            .setSingleChoiceItems(items, checked) { d, which ->
                val next = when (which) {
                    1 -> Appearance.DARK
                    2 -> Appearance.LIGHT
                    else -> Appearance.FOLLOW
                }
                d.dismiss()
                if (next == mode) return@setSingleChoiceItems
                Appearance.setMode(this, next)
                recreate()
            }
            .setNegativeButton(R.string.cancel, null)
            .show()
    }

    /** 已绑定设备行：名称、MAC 与「解除」操作 */
    private fun rebuildBound() {
        listBound.removeAllViews()
        val bound = store.loadDevices().filter { it.paired }
        if (bound.isEmpty()) {
            val tv = TextView(this)
            tv.text = "还没有绑定电脑，点上面「搜索 / 添加电脑」"
            tv.textSize = 12f
            tv.setTextColor(getColor(R.color.text_tertiary))
            tv.setPadding(0, Ui.dp(this, 12f), 0, Ui.dp(this, 12f))
            listBound.addView(tv)
            return
        }
        for (d in bound) {
            val row = LinearLayout(this)
            row.orientation = LinearLayout.HORIZONTAL
            row.gravity = Gravity.CENTER_VERTICAL
            row.setPadding(0, Ui.dp(this, 10f), 0, Ui.dp(this, 10f))

            val col = LinearLayout(this)
            col.orientation = LinearLayout.VERTICAL
            col.layoutParams = LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.WRAP_CONTENT, 1f)

            val name = TextView(this)
            name.text = if (d.mac.equals(store.curMac, ignoreCase = true)) "${d.name}  ·  使用中" else d.name
            name.textSize = 14f
            name.setTextColor(getColor(R.color.text_primary))
            col.addView(name)

            val mac = TextView(this)
            mac.text = "${d.mac}  ·  ${d.ip.ifEmpty { "IP 未知" }}"
            mac.textSize = 10.5f
            mac.setPadding(0, Ui.dp(this, 3f), 0, 0)
            mac.setTextColor(getColor(R.color.text_tertiary))
            col.addView(mac)
            row.addView(col)

            val btn = TextView(this)
            btn.text = "解除"
            btn.textSize = 12f
            btn.setTextColor(getColor(R.color.offline))
            btn.setBackgroundResource(R.drawable.pill_danger)
            btn.setPadding(
                Ui.dp(this, 14f), Ui.dp(this, 7f),
                Ui.dp(this, 14f), Ui.dp(this, 7f)
            )
            btn.setOnClickListener { confirmUnpair(d) }
            row.addView(btn)
            listBound.addView(row)
        }
    }

    private fun confirmUnpair(d: DeviceStore.Device) {
        AlertDialog.Builder(this)
            .setTitle("解除「${d.name}」")
            .setMessage(
                "只删手机这边存的密钥。\n" +
                    "电脑端白名单里的这台手机还在；要连电脑那边一起清掉，到电脑托盘的「配对信息」里点这台手机后面的红×。"
            )
            .setNegativeButton(R.string.cancel, null)
            .setPositiveButton("解除") { _, _ ->
                val list = store.loadDevices()
                val idx = list.indexOfFirst { it.mac.equals(d.mac, ignoreCase = true) }
                if (idx >= 0) {
                    list[idx] = list[idx].copy(key = "")
                    store.saveDevices(list)
                }
                if (store.curMac.equals(d.mac, ignoreCase = true)) store.curMac = ""
                rebuildBound()
                Ui.toast(this, "已解除")
            }
            .show()
    }
}
