//! 视觉规范：颜色、字号、圆角、按钮与图标。四个界面共用，避免各自实现。
//!
//! 配色分两套，同一套版式：暗色为深空蓝黑 + 青色高光，浅色为瓷白 + 墨青。
//! 界面里只引用令牌函数（[`TEXT`]、[`CYAN`] 等），不写死色值，换主题不必改界面代码。
//! 当前生效的是哪一套由 [`set_light`] 决定，托盘菜单切换后即时生效。

#![allow(non_snake_case)]

use std::sync::atomic::{AtomicU8, Ordering};

use crate::ui::gdiplus as gp;
use crate::ui::gdiplus::{RectF, Surface};

/// 一套配色的全部令牌
pub struct Palette {
    /// 卡片底：三段竖向渐变
    pub card_stops: [(f32, u32); 3],
    pub card_stroke: u32,
    pub text: u32,
    pub text_muted: u32,
    pub text_dim: u32,
    pub cyan: u32,
    pub blue: u32,
    pub green: u32,
    pub amber: u32,
    pub red: u32,
    pub hairline: u32,
    /// 卡片内的浅色块（MAC/IP 框、列表行）
    pub tint_fill: u32,
    pub tint_stroke: u32,
    /// 菜单项、列表行悬停
    pub hover_fill: u32,
    /// 倒计时圆环底
    pub ring_bg: u32,
    /// 滚动条槽与滑块
    pub track: u32,
    pub thumb: u32,
    pub ghost_text: u32,
    pub ghost_bg: u32,
    pub ghost_bg_hot: u32,
    pub ghost_stroke: u32,
    pub ghost_stroke_hot: u32,
    /// 主按钮顶部的内描边提亮
    pub btn_hi: u32,
    pub btn_hi_hot: u32,
}

/// 暗色：深空蓝黑，青色高光
pub static DARK: Palette = Palette {
    card_stops: [
        (0.0, 0xFF1A_2539),
        (0.55, 0xFF12_1B2E),
        (1.0, 0xFF0A_1020),
    ],
    card_stroke: 0x1AFF_FFFF,
    text: 0xFFEA_F2FF,
    text_muted: 0xFF93_A4C0,
    text_dim: 0xFF6B_7C99,
    cyan: 0xFF22_D3EE,
    blue: 0xFF2F_6FED,
    green: 0xFF3D_DC97,
    amber: 0xFFF5_A524,
    red: 0xFFFF_6B6B,
    hairline: 0x12FF_FFFF,
    tint_fill: 0x0AFF_FFFF,
    tint_stroke: 0x12FF_FFFF,
    hover_fill: 0x10FF_FFFF,
    ring_bg: 0x14FF_FFFF,
    track: 0x0CFF_FFFF,
    thumb: 0x3CFF_FFFF,
    ghost_text: 0xFFD9_E4F5,
    ghost_bg: 0x0AFF_FFFF,
    ghost_bg_hot: 0x16FF_FFFF,
    ghost_stroke: 0x26FF_FFFF,
    ghost_stroke_hot: 0x3CFF_FFFF,
    btn_hi: 0x1EFF_FFFF,
    btn_hi_hot: 0x2EFF_FFFF,
};

/// 浅色：瓷白卡面，墨青文字，强调色整体压深以保证白底上的对比度
pub static LIGHT: Palette = Palette {
    card_stops: [
        (0.0, 0xFFFF_FFFF),
        (0.55, 0xFFFB_FCFE),
        (1.0, 0xFFEF_F3FA),
    ],
    card_stroke: 0x1A0B_1F3A,
    text: 0xFF15_2137,
    text_muted: 0xFF42_4F66,
    text_dim: 0xFF5C_6879,
    cyan: 0xFF0A_7D90,
    blue: 0xFF25_63EB,
    green: 0xFF12_935B,
    amber: 0xFFB2_6A05,
    red: 0xFFD2_453F,
    hairline: 0x1A0B_1F3A,
    tint_fill: 0x0D0B_1F3A,
    tint_stroke: 0x1A0B_1F3A,
    hover_fill: 0x0F0B_1F3A,
    ring_bg: 0x140B_1F3A,
    track: 0x0C0B_1F3A,
    thumb: 0x330B_1F3A,
    ghost_text: 0xFF31_405A,
    ghost_bg: 0x0A0B_1F3A,
    ghost_bg_hot: 0x140B_1F3A,
    ghost_stroke: 0x1F0B_1F3A,
    ghost_stroke_hot: 0x330B_1F3A,
    btn_hi: 0x1EFF_FFFF,
    btn_hi_hot: 0x2EFF_FFFF,
};

static LIGHT_ON: AtomicU8 = AtomicU8::new(0);

/// 切换当前配色（true = 浅色）
pub fn set_light(on: bool) {
    LIGHT_ON.store(u8::from(on), Ordering::Relaxed);
    // 浅色主题常规字重在白底上偏细，叠半像素补厚；深色主题无需补偿
    crate::ui::gdiplus::set_weight_boost(on);
}

// 强调色
pub fn is_light() -> bool {
    LIGHT_ON.load(Ordering::Relaxed) == 1
}

fn pal() -> &'static Palette {
    if is_light() {
        &LIGHT
    } else {
        &DARK
    }
}

/// 偏好存放位置：HKCU 下自建键，普通用户可写，不影响安装目录
const REG_SUB: &str = "Software\\Nudge";
const REG_VALUE: &str = "Theme";
const REG_SYSTEM_PERSONALIZE: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize";

/// 每个界面进程启动时调用：有用户偏好用偏好，没有则跟随系统
pub fn init() {
    match crate::winapi::reg_dword_current_user(REG_SUB, REG_VALUE) {
        Some(v) => set_light(v != 0),
        // 缺省跟随系统「应用模式」；读不到按暗色处理
        None => set_light(system_prefers_light()),
    }
}

/// 记住用户的手动选择，下次启动不再跟随系统
pub fn remember(light: bool) {
    let _ = crate::winapi::reg_set_dword_current_user(REG_SUB, REG_VALUE, u32::from(light));
}

fn system_prefers_light() -> bool {
    crate::winapi::reg_dword_current_user(REG_SYSTEM_PERSONALIZE, "AppsUseLightTheme")
        .map(|v| v != 0)
        .unwrap_or(false)
}

/// 给令牌色套一个透明度，用于光晕、底色块
pub fn with_alpha(color: u32, alpha: u8) -> u32 {
    (color & 0x00FF_FFFF) | ((alpha as u32) << 24)
}

// ---------------------------------------------------------------- 颜色令牌
// 文字
// 命名保持常量风格，界面里写作 `theme::TEXT()`，一眼能看出是取色而非状态。

pub fn CARD_STOPS() -> &'static [(f32, u32); 3] {
    &pal().card_stops
}
pub fn CARD_STROKE() -> u32 {
    pal().card_stroke
}
pub fn TEXT() -> u32 {
    pal().text
}
pub fn TEXT_MUTED() -> u32 {
    pal().text_muted
}
pub fn TEXT_DIM() -> u32 {
    pal().text_dim
}
pub fn CYAN() -> u32 {
    pal().cyan
}
pub fn BLUE() -> u32 {
    pal().blue
}
pub fn GREEN() -> u32 {
    pal().green
}
pub fn AMBER() -> u32 {
    pal().amber
}
pub fn RED() -> u32 {
    pal().red
}
pub fn HAIRLINE() -> u32 {
    pal().hairline
}
pub fn TINT_FILL() -> u32 {
    pal().tint_fill
}
pub fn TINT_STROKE() -> u32 {
    pal().tint_stroke
}
pub fn HOVER_FILL() -> u32 {
    pal().hover_fill
}
pub fn RING_BG() -> u32 {
    pal().ring_bg
}
pub fn TRACK() -> u32 {
    pal().track
}
pub fn THUMB() -> u32 {
    pal().thumb
}

pub const FAMILY: &str = gp::FAMILY_UI;
pub const FAMILY_DIGIT: &str = gp::FAMILY_DIGIT;
pub const FAMILY_MONO: &str = gp::FAMILY_MONO;

/// 整卡底色：圆角渐变加 1px 描边
pub fn card(s: &Surface, w: f32, h: f32, radius: f32) {
    gp::fill_round_vgrad_dither(s, 0.0, 0.0, w, h, radius, CARD_STOPS());
    gp::stroke_round(s, 0.5, 0.5, w - 1.0, h - 1.0, radius, 1.0, CARD_STROKE());
}

pub fn text(
    s: &Surface,
    content: &str,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    px: f32,
    color: u32,
    bold: bool,
    align: i32,
) {
    gp::text(s, content, x, y, w, h, px, color, bold, align);
}

pub fn text_family(
    s: &Surface,
    family: &str,
    content: &str,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    px: f32,
    color: u32,
    bold: bool,
    align: i32,
) {
    gp::text_family(s, family, content, x, y, w, h, px, color, bold, align);
}

/// 胶囊标签：小圆点与文字，底色为低透明度强调色
pub fn pill(s: &Surface, r: RectF, label: &str, color: u32) {
    let bg = (color & 0x00FF_FFFF) | (0x26 << 24);
    gp::fill_round(s, r.x, r.y, r.w, r.h, r.h / 2.0, bg);
    gp::stroke_round(s, r.x + 0.5, r.y + 0.5, r.w - 1.0, r.h - 1.0, r.h / 2.0, 1.0, (color & 0x00FF_FFFF) | (0x40 << 24));
    let cy = r.y + r.h / 2.0;
    gp::fill_circle(s, r.x + 11.0, cy, 2.6, color);
    text(s, label, r.x + 19.0, r.y + (r.h - 15.0) / 2.0 - 0.5, r.w - 24.0, 16.0, 11.5, color, false, gp::ALIGN_LEFT);
}

/// 主按钮：蓝色渐变胶囊
pub fn primary_button(s: &Surface, r: RectF, label: &str, hover: bool) {
    let p = pal();
    let top = if hover { 0xFF4F_8BFF } else { 0xFF3A_7BF5 };
    let bottom = if hover { 0xFF2F_6FED } else { 0xFF24_5BD8 };
    gp::fill_round_vgrad(s, r.x, r.y, r.w, r.h, r.h / 2.0, top, bottom);
    // 顶部内描边提亮
    gp::stroke_round(
        s,
        r.x + 1.0,
        r.y + 1.0,
        r.w - 2.0,
        r.h - 2.0,
        r.h / 2.0,
        1.0,
        if hover { p.btn_hi_hot } else { p.btn_hi },
    );
    text(
        s,
        label,
        r.x,
        r.y + (r.h - 19.0) / 2.0 - 0.5,
        r.w,
        20.0,
        14.0,
        0xFFFF_FFFF,
        true,
        gp::ALIGN_MIDDLE,
    );
}

/// 次按钮：透明底加细描边
pub fn ghost_button(s: &Surface, r: RectF, label: &str, hover: bool) {
    let p = pal();
    gp::fill_round(
        s,
        r.x,
        r.y,
        r.w,
        r.h,
        r.h / 2.0,
        if hover { p.ghost_bg_hot } else { p.ghost_bg },
    );
    gp::stroke_round(
        s,
        r.x + 0.5,
        r.y + 0.5,
        r.w - 1.0,
        r.h - 1.0,
        r.h / 2.0,
        1.0,
        if hover { p.ghost_stroke_hot } else { p.ghost_stroke },
    );
    text(
        s,
        label,
        r.x,
        r.y + (r.h - 18.0) / 2.0 - 0.5,
        r.w,
        18.0,
        13.0,
        if hover { p.text } else { p.ghost_text },
        false,
        gp::ALIGN_MIDDLE,
    );
}

/// 危险按钮：红色描边，用于倒计时卡的「取消关机」
pub fn danger_button(s: &Surface, r: RectF, label: &str, hover: bool) {
    let p = pal();
    let bg = with_alpha(p.red, if hover { 40 } else { 18 });
    gp::fill_round(s, r.x, r.y, r.w, r.h, r.h / 2.0, bg);
    gp::stroke_round(
        s,
        r.x + 0.5,
        r.y + 0.5,
        r.w - 1.0,
        r.h - 1.0,
        r.h / 2.0,
        1.0,
        with_alpha(p.red, if hover { 150 } else { 90 }),
    );
    text(
        s,
        label,
        r.x,
        r.y + (r.h - 18.0) / 2.0 - 0.5,
        r.w,
        18.0,
        13.5,
        p.red,
        true,
        gp::ALIGN_MIDDLE,
    );
}

pub fn hairline(s: &Surface, x1: f32, x2: f32, y: f32) {
    gp::line(s, x1, y, x2, y, 1.0, HAIRLINE());
}

/// 按像素宽度折行（中文按字断行，英文按空格断行）
pub fn wrap(s: &Surface, content: &str, px: f32, max_w: f32) -> Vec<String> {
    /// 优先在这些字符之后断行（不取英文句点，免得把 config.toml 这类名字劈开）
    const BREAK_AT: &str = " ，。、；：;:!?）)|\\/";
    let mut out = Vec::new();
    for para in content.split('\n') {
        let para = para.trim_end_matches('\r');
        if para.is_empty() {
            out.push(String::new());
            continue;
        }
        let mut cur: Vec<char> = Vec::new();
        // 上一个可断行位置（字符数，含该字符本身）
        let mut brk: Option<usize> = None;
        for ch in para.chars() {
            let mut probe: String = cur.iter().collect();
            probe.push(ch);
            if !cur.is_empty() && gp::measure(s, FAMILY, &probe, px, false).0 > max_w {
                if ch == ' ' {
                    continue;
                }
                // 断点太靠前就硬断，否则回退到断点，把余下的词带到下一行
                if let Some(i) = brk {
                    if i >= 6 {
                        let head: String = cur[..i].iter().collect();
                        let tail: String = cur[i..].iter().collect();
                        out.push(head.trim_end().to_string());
                        cur = tail.trim_start().chars().collect();
                        cur.push(ch);
                        brk = None;
                        continue;
                    }
                }
                out.push(cur.iter().collect::<String>().trim_end().to_string());
                cur.clear();
                cur.push(ch);
                brk = None;
                continue;
            }
            cur.push(ch);
            if BREAK_AT.contains(ch) {
                brk = Some(cur.len());
            }
        }
        if !cur.is_empty() {
            out.push(cur.iter().collect::<String>().trim_end().to_string());
        }
    }
    out
}

/// 线性小图标（16px 网格），kind 取值见模块内常量
pub mod icon {
    use crate::ui::gdiplus as gp;
    use crate::ui::gdiplus::Surface;

    pub const INFO: u8 = 1;
    pub const KEY: u8 = 2;
    pub const GAUGE: u8 = 3;
    pub const POWER: u8 = 4;
    pub const CLOSE: u8 = 5;
    pub const CHECK: u8 = 6;
    pub const WARN: u8 = 7;
    pub const DOT: u8 = 8;
    /// 明暗对比：主题切换项
    pub const CONTRAST: u8 = 9;
    /// 钟表：定时关机相关项
    pub const CLOCK: u8 = 10;

    /// (cx, cy) 为图标中心，size 为图标边长
    pub fn draw(s: &Surface, kind: u8, cx: f32, cy: f32, size: f32, color: u32) {
        let r = size / 2.0;
        let w = (size / 11.0).max(1.0);
        match kind {
            INFO => {
                gp::stroke_circle(s, cx, cy, r - w / 2.0, w, color, 255);
                gp::fill_circle(s, cx, cy - r * 0.42, w * 0.62, color);
                gp::line(s, cx, cy - r * 0.10, cx, cy + r * 0.52, w, color);
            }
            KEY => {
                let kr = r * 0.42;
                gp::stroke_circle(s, cx - r * 0.48, cy, kr, w, color, 255);
                let start = cx - r * 0.48 + kr;
                gp::line(s, start, cy, cx + r * 0.86, cy, w, color);
                gp::line(s, cx + r * 0.50, cy, cx + r * 0.50, cy + r * 0.46, w, color);
                gp::line(s, cx + r * 0.82, cy, cx + r * 0.82, cy + r * 0.30, w, color);
            }
            GAUGE => {
                // 下部带缺口的圆环加指针
                gp::arc(s, cx, cy + r * 0.18, r * 0.82, w, color, 155.0, 250.0);
                gp::line(
                    s,
                    cx - r * 0.30,
                    cy + r * 0.26,
                    cx + r * 0.34,
                    cy - r * 0.30,
                    w,
                    color,
                );
            }
            POWER => {
                gp::arc(s, cx, cy + r * 0.10, r * 0.74, w, color, 130.0, 280.0);
                gp::line(s, cx, cy - r * 0.92, cx, cy - r * 0.12, w, color);
            }
            CLOSE => {
                let d = r * 0.62;
                gp::line(s, cx - d, cy - d, cx + d, cy + d, w, color);
                gp::line(s, cx - d, cy + d, cx + d, cy - d, w, color);
            }
            CHECK => {
                gp::polyline(
                    s,
                    &[
                        (cx - r * 0.72, cy + r * 0.02),
                        (cx - r * 0.16, cy + r * 0.58),
                        (cx + r * 0.76, cy - r * 0.56),
                    ],
                    w,
                    color,
                );
            }
            WARN => {
                gp::stroke_circle(s, cx, cy, r - w / 2.0, w, color, 255);
                gp::line(s, cx, cy - r * 0.46, cx, cy + r * 0.10, w, color);
                gp::fill_circle(s, cx, cy + r * 0.44, w * 0.62, color);
            }
            CONTRAST => {
                // 圆内左半实心，表示明暗对比
                gp::stroke_circle(s, cx, cy, r - w / 2.0, w, color, 255);
                gp::fill_circle(s, cx - r * 0.24, cy, r * 0.42, color);
            }
            CLOCK => {
                // 表盘 + 时针分针
                gp::stroke_circle(s, cx, cy, r - w / 2.0, w, color, 255);
                gp::line(s, cx, cy, cx, cy - r * 0.50, w, color);
                gp::line(s, cx, cy, cx + r * 0.44, cy + r * 0.10, w, color);
            }
            _ => {
                gp::fill_circle(s, cx, cy, r * 0.42, color);
            }
        }
    }
}

// ------------------------------------------------------------------ 画布封装
//
// 界面坐标一律采用逻辑像素（96 DPI 下的尺寸），此处统一乘以缩放系数，
// 屏幕缩放 125% / 150% 时布局不变形、字号不失真。

pub struct Painter<'a> {
    pub s: &'a Surface,
    pub k: f32,
}

impl<'a> Painter<'a> {
    pub fn new(s: &'a Surface, k: f32) -> Painter<'a> {
        Painter { s, k }
    }

    pub fn card(&self, w: f32, h: f32, radius: f32) {
        card(self.s, w * self.k, h * self.k, radius * self.k);
    }

    #[allow(clippy::too_many_arguments)]
    pub fn text(
        &self,
        content: &str,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        px: f32,
        color: u32,
        bold: bool,
        align: i32,
    ) {
        text(
            self.s,
            content,
            x * self.k,
            y * self.k,
            w * self.k,
            h * self.k,
            px * self.k,
            color,
            bold,
            align,
        );
    }

    #[allow(clippy::too_many_arguments)]
    pub fn text_family(
        &self,
        family: &str,
        content: &str,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        px: f32,
        color: u32,
        bold: bool,
        align: i32,
    ) {
        text_family(
            self.s,
            family,
            content,
            x * self.k,
            y * self.k,
            w * self.k,
            h * self.k,
            px * self.k,
            color,
            bold,
            align,
        );
    }

    #[allow(clippy::too_many_arguments)]
    pub fn text_vcenter(
        &self,
        content: &str,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        px: f32,
        color: u32,
        bold: bool,
        align: i32,
    ) {
        gp::text_vcenter(
            self.s,
            content,
            x * self.k,
            y * self.k,
            w * self.k,
            h * self.k,
            px * self.k,
            color,
            bold,
            align,
        );
    }

    pub fn pill(&self, x: f32, y: f32, w: f32, h: f32, label: &str, color: u32) {
        pill(
            self.s,
            RectF::new(x * self.k, y * self.k, w * self.k, h * self.k),
            label,
            color,
        );
    }

    pub fn primary_button(&self, x: f32, y: f32, w: f32, h: f32, label: &str, hover: bool) {
        primary_button(
            self.s,
            RectF::new(x * self.k, y * self.k, w * self.k, h * self.k),
            label,
            hover,
        );
    }

    pub fn ghost_button(&self, x: f32, y: f32, w: f32, h: f32, label: &str, hover: bool) {
        ghost_button(
            self.s,
            RectF::new(x * self.k, y * self.k, w * self.k, h * self.k),
            label,
            hover,
        );
    }

    pub fn danger_button(&self, x: f32, y: f32, w: f32, h: f32, label: &str, hover: bool) {
        danger_button(
            self.s,
            RectF::new(x * self.k, y * self.k, w * self.k, h * self.k),
            label,
            hover,
        );
    }

    pub fn hairline(&self, x1: f32, x2: f32, y: f32) {
        hairline(self.s, x1 * self.k, x2 * self.k, y * self.k);
    }

    pub fn icon(&self, kind: u8, cx: f32, cy: f32, size: f32, color: u32) {
        icon::draw(self.s, kind, cx * self.k, cy * self.k, size * self.k, color);
    }

    pub fn line(&self, x1: f32, y1: f32, x2: f32, y2: f32, width: f32, color: u32) {
        gp::line(
            self.s,
            x1 * self.k,
            y1 * self.k,
            x2 * self.k,
            y2 * self.k,
            width * self.k,
            color,
        );
    }

    pub fn circle(&self, cx: f32, cy: f32, r: f32, color: u32) {
        gp::fill_circle(self.s, cx * self.k, cy * self.k, r * self.k, color);
    }

    pub fn fill_round(&self, x: f32, y: f32, w: f32, h: f32, r: f32, color: u32) {
        gp::fill_round(self.s, x * self.k, y * self.k, w * self.k, h * self.k, r * self.k, color);
    }

    pub fn stroke_round(&self, x: f32, y: f32, w: f32, h: f32, r: f32, width: f32, color: u32) {
        gp::stroke_round(
            self.s,
            x * self.k,
            y * self.k,
            w * self.k,
            h * self.k,
            r * self.k,
            width * self.k,
            color,
        );
    }

    pub fn arc(&self, cx: f32, cy: f32, r: f32, width: f32, color: u32, start: f32, sweep: f32) {
        gp::arc(
            self.s,
            cx * self.k,
            cy * self.k,
            r * self.k,
            width * self.k,
            color,
            start,
            sweep,
        );
    }

    pub fn ring_bg(&self, cx: f32, cy: f32, r: f32, width: f32, color: u32) {
        gp::stroke_circle(
            self.s,
            cx * self.k,
            cy * self.k,
            r * self.k,
            width * self.k,
            color,
            255,
        );
    }

    pub fn clip(&self, x: f32, y: f32, w: f32, h: f32) {
        gp::clip_rect(self.s, x * self.k, y * self.k, w * self.k, h * self.k);
    }

    pub fn clip_reset(&self) {
        gp::clip_reset(self.s);
    }

    pub fn measure(&self, content: &str, px: f32, bold: bool) -> (f32, f32) {
        let (w, h) = gp::measure(self.s, FAMILY, content, px * self.k, bold);
        (w / self.k, h / self.k)
    }

    pub fn measure_family(&self, family: &str, content: &str, px: f32, bold: bool) -> (f32, f32) {
        let (w, h) = gp::measure(self.s, family, content, px * self.k, bold);
        (w / self.k, h / self.k)
    }

    pub fn wrap(&self, content: &str, px: f32, max_w: f32) -> Vec<String> {
        wrap(self.s, content, px * self.k, max_w * self.k)
    }

    /// 字距加宽的等宽数字（密钥、倒计时）
    pub fn tracked(
        &self,
        family: &str,
        content: &str,
        x: f32,
        y: f32,
        w: f32,
        px: f32,
        color: u32,
        bold: bool,
        tracking: f32,
    ) {
        gp::text_tracked(
            self.s,
            family,
            content,
            x * self.k,
            y * self.k,
            w * self.k,
            px * self.k,
            color,
            bold,
            tracking * self.k,
        );
    }
}


#[cfg(test)]
mod wrap_tests {
    use super::{wrap, FAMILY};
    use crate::ui::gdiplus::{self as gp, Surface};

    /// 真实长度的一批说明文字：长路径、防火墙规则、显卡/BIOS 提示
    const CASES: [&str; 3] = [
        "C:\\Program Files\\Nudge\\config.toml（端口 39741，倒计时由手机端随指令下发，允许取消：是）",
        "已放行：Nudge（轻唤）|UDP|39741|Inbound|Allow|True ; nudge.exe|Inbound|Allow|True",
        "开机按 Del/F2 进 BIOS，确认 Wake on LAN / PCIe Power On 已启用、ErP（EuP）已关闭，判定标准：关机后网卡指示灯仍亮",
    ];

    #[test]
    fn every_line_fits_the_width() {
        let s = Surface::new(600, 200).expect("surface");
        for c in CASES {
            for line in wrap(&s, c, 11.0, 464.0) {
                let w = gp::measure(&s, FAMILY, &line, 11.0, false).0;
                assert!(w <= 465.0, "折行后仍超宽（{w}）：{line}");
            }
        }
    }

    #[test]
    fn file_names_stay_whole() {
        let s = Surface::new(600, 200).expect("surface");
        let lines = wrap(&s, CASES[0], 11.0, 464.0);
        assert!(
            lines.iter().any(|l| l.contains("config.toml")),
            "文件名被劈开了：{lines:?}"
        );
    }
}
