package com.nudge.remote

import android.content.Context
import android.content.res.Configuration

/**
 * 外观偏好：跟随系统 / 深色 / 浅色。
 *
 * 两套配色分别置于 `res/values`（浅色）与 `res/values-night`（深色），令牌名一一对应；
 * 切换时仅改写 uiMode 并重建页面，不引入 AppCompat，避免为换肤引入整个 androidx 依赖。
 */
object Appearance {

    /** 跟随系统 */
    const val FOLLOW = 0

    /** 固定深色 */
    const val DARK = 1

    /** 固定浅色 */
    const val LIGHT = 2

    private const val PREFS = "nudge_ui"
    private const val KEY = "appearance"

    fun mode(ctx: Context): Int =
        ctx.getSharedPreferences(PREFS, Context.MODE_PRIVATE).getInt(KEY, FOLLOW)

    fun setMode(ctx: Context, mode: Int) {
        ctx.getSharedPreferences(PREFS, Context.MODE_PRIVATE)
            .edit().putInt(KEY, mode).apply()
    }

    fun label(mode: Int): String = when (mode) {
        LIGHT -> "浅色"
        DARK -> "深色"
        else -> "跟随系统"
    }

    /**
     * 按偏好覆盖 uiMode，使资源按对应配色解析。
     *
     * 须在 `attachBaseContext` 中调用，晚于此时 `getResources()` 已缓存旧配置。
     */
    fun wrap(base: Context): Context {
        val mode = mode(base)
        if (mode == FOLLOW) return base
        val cfg = Configuration(base.resources.configuration)
        val night = if (mode == LIGHT) {
            Configuration.UI_MODE_NIGHT_NO
        } else {
            Configuration.UI_MODE_NIGHT_YES
        }
        cfg.uiMode = (cfg.uiMode and Configuration.UI_MODE_NIGHT_MASK.inv()) or night
        return base.createConfigurationContext(cfg)
    }

    /** 当前是否浅色（状态栏图标需取反，浅底用深色图标） */
    fun isLight(ctx: Context): Boolean =
        (ctx.resources.configuration.uiMode and Configuration.UI_MODE_NIGHT_MASK) !=
            Configuration.UI_MODE_NIGHT_YES
}
