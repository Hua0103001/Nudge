package com.nudge.remote

import android.app.Activity
import android.app.Dialog
import android.content.Context
import android.graphics.Color
import android.graphics.drawable.ColorDrawable
import android.graphics.drawable.GradientDrawable
import android.os.Build
import android.text.InputFilter
import android.view.Gravity
import android.view.View
import android.view.ViewGroup
import android.view.Window
import android.view.WindowInsets
import android.view.WindowInsetsController
import android.view.WindowManager
import android.widget.Button
import android.widget.EditText
import android.widget.LinearLayout
import android.widget.TextView

/**
 * 界面小工具：统一弹窗外观、状态徽标、配对窗口。
 *
 * 未引入 Material 库，圆角、渐变与遮罩均自行设置；
 * 以避免 APK 引入数百 KB 的设计库。
 */
object Ui {

    fun dp(ctx: Context, v: Float): Int =
        (v * ctx.resources.displayMetrics.density + 0.5f).toInt()

    /**
     * 使内容避开状态栏与导航栏。
     *
     * Android 15 起对 targetSdk 35 强制边到边显示，未做适配时标题会与
     * 状态栏时间及图标重叠。此处统一将系统栏高度计入根布局 padding，
     * 不引入 androidx 的 WindowInsetsControllerCompat。
     */
    fun applyBars(activity: Activity, root: View) {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            activity.window.setDecorFitsSystemWindows(false)
        } else {
            @Suppress("DEPRECATION")
            activity.window.decorView.systemUiVisibility = 0
        }
        val l = root.paddingLeft
        val t = root.paddingTop
        val r = root.paddingRight
        val b = root.paddingBottom
        root.setOnApplyWindowInsetsListener { v, insets ->
            val top: Int
            val bottom: Int
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
                val i = insets.getInsets(WindowInsets.Type.systemBars())
                top = i.top
                bottom = i.bottom
            } else {
                @Suppress("DEPRECATION")
                top = insets.systemWindowInsetTop
                @Suppress("DEPRECATION")
                bottom = insets.systemWindowInsetBottom
            }
            v.setPadding(l, t + top, r, b + bottom)
            insets
        }
        root.requestApplyInsets()
        applyBarIcons(activity)
    }

    /**
     * 状态栏 / 导航栏图标明暗：浅色主题用深色图标，深色主题用浅色图标。
     *
     * 两套主题共用系统栏底色令牌（bg_top），不再另写 flag 到 themes.xml，
     * 以免夜间资源与运行时偏好相互冲突。
     */
    private fun applyBarIcons(activity: Activity) {
        val light = Appearance.isLight(activity)
        val decor = activity.window.decorView
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            val c = activity.window.insetsController ?: return
            val mask = WindowInsetsController.APPEARANCE_LIGHT_STATUS_BARS or
                WindowInsetsController.APPEARANCE_LIGHT_NAVIGATION_BARS
            c.setSystemBarsAppearance(if (light) mask else 0, mask)
            return
        }
        var flags = decor.systemUiVisibility or View.SYSTEM_UI_FLAG_LIGHT_STATUS_BAR
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            flags = flags or View.SYSTEM_UI_FLAG_LIGHT_NAVIGATION_BAR
        }
        @Suppress("DEPRECATION")
        decor.systemUiVisibility = if (light) {
            flags
        } else {
            flags and (View.SYSTEM_UI_FLAG_LIGHT_STATUS_BAR or
                View.SYSTEM_UI_FLAG_LIGHT_NAVIGATION_BAR).inv()
        }
    }

    /** 状态徽标：null = 未知，true = 在线，false = 离线 */
    fun chip(chip: View, dot: View, label: TextView, online: Boolean?) {
        val ctx = chip.context
        chip.setBackgroundResource(
            when (online) {
                true -> R.drawable.chip_online
                false -> R.drawable.chip_offline
                null -> R.drawable.chip_unknown
            }
        )
        label.text = when (online) {
            true -> "在线"
            false -> "离线"
            null -> "未连接"
        }
        label.setTextColor(
            when (online) {
                true -> ctx.getColor(R.color.online)
                false -> ctx.getColor(R.color.offline)
                null -> ctx.getColor(R.color.text_secondary)
            }
        )
        val color = when (online) {
            true -> ctx.getColor(R.color.online)
            false -> ctx.getColor(R.color.offline)
            null -> ctx.getColor(R.color.text_tertiary)
        }
        val g = GradientDrawable()
        g.shape = GradientDrawable.OVAL
        g.setColor(color)
        dot.background = g
    }

    /** 统一样式的浮层：圆角卡片，宽度可指定 */
    fun sheet(activity: Activity, layoutId: Int): Pair<Dialog, View> {
        val view = activity.layoutInflater.inflate(layoutId, null)
        val d = Dialog(activity)
        d.requestWindowFeature(Window.FEATURE_NO_TITLE)
        d.setContentView(view)
        d.window?.let { w ->
            w.setBackgroundDrawable(ColorDrawable(Color.TRANSPARENT))
            w.addFlags(WindowManager.LayoutParams.FLAG_DIM_BEHIND)
            w.setDimAmount(0.66f)
            w.setGravity(Gravity.CENTER)
            w.setLayout(
                (activity.resources.displayMetrics.widthPixels * 0.90f).toInt(),
                ViewGroup.LayoutParams.WRAP_CONTENT
            )
        }
        d.setCanceledOnTouchOutside(true)
        return d to view
    }

    /**
     * 配对窗口：输入 8 位数字，由调用方在后台线程发送 PAIR，结果回主线程。
     *
     * @param send 入参为候选密钥与结果回调，线程切换由实现方负责
     * @param onPaired 配对成功回调，返回最终名称与所用密钥
     */
    fun pairDialog(
        activity: Activity,
        device: DeviceStore.Device,
        send: (String, (NetClient.PairResult) -> Unit) -> Unit,
        onPaired: (name: String, key: String) -> Unit
    ) {
        val (dlg, root) = sheet(activity, R.layout.dialog_pair)
        val tvName = root.findViewById<TextView>(R.id.tvPairName)
        val tvMeta = root.findViewById<TextView>(R.id.tvPairMeta)
        val et = root.findViewById<EditText>(R.id.etKey)
        val tvErr = root.findViewById<TextView>(R.id.tvPairError)
        val btnOk = root.findViewById<Button>(R.id.btnPairOk)
        val btnCancel = root.findViewById<Button>(R.id.btnPairCancel)

        tvName.text = device.name
        tvMeta.text = "${device.mac} · ${device.ip.ifEmpty { "IP 未知" }}"
        et.filters = arrayOf(InputFilter.LengthFilter(8))
        if (device.paired) et.setText(device.key)

        fun fail(msg: String) {
            tvErr.text = msg
            tvErr.visibility = View.VISIBLE
            btnOk.isEnabled = true
            btnOk.alpha = 1f
            et.isEnabled = true
        }

        btnCancel.setOnClickListener { dlg.dismiss() }
        btnOk.setOnClickListener {
            val key = et.text.toString().trim()
            if (key.length != 8 || !key.all { it.isDigit() }) {
                fail("要填 8 位纯数字，不是这个")
                return@setOnClickListener
            }
            tvErr.visibility = View.GONE
            btnOk.isEnabled = false
            btnOk.alpha = 0.55f
            et.isEnabled = false
            send(key) { r ->
                when (r) {
                    is NetClient.PairResult.Ok -> {
                        dlg.dismiss()
                        onPaired(r.name.ifEmpty { device.name }, key)
                    }
                    NetClient.PairResult.BadKey ->
                        fail("密钥不对。点电脑右下角电源图标 →「显示配对密钥」，抄那 8 位数字")
                    NetClient.PairResult.NotMe ->
                        fail("这台 IP 上的电脑 MAC 不是 ${device.mac}，IP 可能换了机器，回上一页重新扫描")
                    NetClient.PairResult.Timeout ->
                        fail("电脑没回包：确认它开着、服务在运行、手机和电脑同一个 Wi-Fi")
                }
            }
        }

        dlg.window?.setSoftInputMode(WindowManager.LayoutParams.SOFT_INPUT_STATE_VISIBLE)
        dlg.show()
        et.requestFocus()
    }

    /** 统一样式的提示条：系统 Toast 为白底黑字，与深色界面不协调 */
    fun toast(ctx: Context, text: String) {
        val tv = TextView(ctx)
        tv.text = text
        tv.textSize = 13f
        tv.setTextColor(ctx.getColor(R.color.text_primary))
        tv.setBackgroundResource(R.drawable.toast_bg)
        tv.setPadding(dp(ctx, 18f), dp(ctx, 11f), dp(ctx, 18f), dp(ctx, 11f))
        tv.maxWidth = (ctx.resources.displayMetrics.widthPixels * 0.86f).toInt()
        val t = android.widget.Toast(ctx)
        t.duration = android.widget.Toast.LENGTH_SHORT
        t.view = tv
        t.show()
    }

    /** 一行小字（设置页里给已绑定设备用） */    fun label(ctx: Context, text: String, sizeSp: Float, colorRes: Int): TextView {
        val tv = TextView(ctx)
        tv.text = text
        tv.textSize = sizeSp
        tv.setTextColor(ctx.getColor(colorRes))
        return tv
    }

    fun rowHeight(ctx: Context, v: Float): LinearLayout.LayoutParams =
        LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, dp(ctx, v))
}
