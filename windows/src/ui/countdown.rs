//! 关机倒计时卡，运行于用户会话，由服务以 --countdown <秒> 拉起。
//!
//! 取代 Windows 自带关机对话框，亦取代 v1.7 的朴素 GDI 窗口。
//! 退出码即控制信号：0 表示倒计时结束应执行关机，1 表示用户取消。
//!
//! 长定时不常驻屏幕：显示 10 秒后自动收起（进程与计时继续），剩余 10 秒时再顶回前台。
//! 收起期间取消关机的入口是托盘菜单的「取消定时关机」与手机端。

use crate::ui::gdiplus as gp;
use crate::ui::gdiplus::{RectF, Surface};
use crate::ui::theme::{self, Painter};
use crate::ui::window::{self, Act, Anchor, Options, Screen};

const W: f32 = 360.0;
const H: f32 = 356.0;
const BTN: i32 = 1;
const CLOSE: i32 = 2;
/// 首次显示的时长，也是末尾重现的时长
const PEEK_SECS: u32 = 10;

pub struct Countdown {
    total: u32,
    remain: u32,
    hover: i32,
    /// 当前是否处于收起状态
    hidden: bool,
}

/// 将秒数转为可读文本：597 → "9 分 57 秒"
pub fn human(secs: u32) -> String {
    let h = secs / 3600;
    let m = (secs % 3600) / 60;
    let s = secs % 60;
    if h > 0 {
        if m > 0 {
            format!("{} 小时 {} 分", h, m)
        } else {
            format!("{} 小时", h)
        }
    } else if m > 0 {
        if s > 0 {
            format!("{} 分 {} 秒", m, s)
        } else {
            format!("{} 分", m)
        }
    } else {
        format!("{} 秒", s)
    }
}

pub fn run(total_secs: u32) -> i32 {
    let total = total_secs.max(1);
    let scr = Box::new(Countdown {
        total,
        remain: total,
        hover: 0,
        hidden: false,
    });
    let code = window::show(
        scr,
        Options {
            anchor: Anchor::Center,
            topmost: true,
            dismiss_outside: false,
            focus: true,
            tick_ms: 1000,
        },
    );
    // 窗口创建失败（-1）按倒计时结束处理：服务照常关机，避免流程挂起
    if code < 0 {
        0
    } else {
        code
    }
}

impl Screen for Countdown {
    fn size(&self) -> (f32, f32) {
        (W, H)
    }

    fn paint(&mut self, s: &Surface, k: f32) {
        let p = Painter::new(s, k);
        p.card(W, H, 20.0);

        // 叉号，等同于取消
        let close_hover = self.hover == CLOSE;
        p.icon(
            theme::icon::CLOSE,
            W - 24.0,
            24.0,
            13.0,
            if close_hover { theme::TEXT() } else { theme::TEXT_DIM() },
        );

        p.text(
            "收到手机远程关机指令",
            0.0,
            26.0,
            W,
            18.0,
            11.5,
            theme::TEXT_MUTED(),
            false,
            gp::ALIGN_MIDDLE,
        );

        // 环形进度：自 12 点方向起，随剩余时间收缩
        let cx = W / 2.0;
        let cy = 146.0;
        let r = 68.0;
        let frac = (self.remain as f32 / self.total as f32).clamp(0.0, 1.0);
        p.ring_bg(cx, cy, r, 7.0, theme::RING_BG());
        if frac > 0.0 {
            p.arc(cx, cy, r, 7.0, theme::CYAN(), -90.0, 360.0 * frac);
            // 端点绘制小圆点作为游标
            let ang = (-90.0 + 360.0 * frac).to_radians();
            p.circle(
                cx + r * ang.cos(),
                cy + r * ang.sin(),
                3.5,
                theme::CYAN(),
            );
        }

        // 大数字
        p.text_family(
            theme::FAMILY_DIGIT,
            &self.remain.to_string(),
            0.0,
            cy - 34.0,
            W,
            80.0,
            58.0,
            theme::TEXT(),
            true,
            gp::ALIGN_MIDDLE,
        );
        p.text(
            "秒",
            0.0,
            cy + 36.0,
            W,
            16.0,
            11.5,
            theme::TEXT_MUTED(),
            false,
            gp::ALIGN_MIDDLE,
        );

        p.text(
            &format!("电脑将在 {}后关机", human(self.remain)),
            0.0,
            228.0,
            W,
            20.0,
            13.5,
            theme::TEXT(),
            false,
            gp::ALIGN_MIDDLE,
        );

        p.primary_button(36.0, 262.0, W - 72.0, 46.0, "取消关机", self.hover == BTN);

        p.text(
            if self.can_hide() {
                "10 秒后自动收起，可在托盘菜单取消"
            } else {
                "也可以在手机上点取消"
            },
            0.0,
            322.0,
            W,
            16.0,
            10.5,
            theme::TEXT_DIM(),
            false,
            gp::ALIGN_MIDDLE,
        );
    }

    fn hits(&self, _k: f32) -> Vec<(i32, RectF)> {
        vec![
            (BTN, RectF::new(36.0, 262.0, W - 72.0, 46.0)),
            (CLOSE, RectF::new(W - 36.0, 12.0, 26.0, 26.0)),
        ]
    }

    fn hover(&mut self, id: i32) {
        self.hover = id;
    }

    fn click(&mut self, id: i32) -> Act {
        match id {
            // ✕ 从"取消关机"改为"收起"：取消下放到卡片按钮与托盘菜单，避免误触丢功能
            CLOSE if self.can_hide() => {
                self.hidden = true;
                Act::Hide
            }
            BTN | CLOSE => Act::Close(1),
            _ => Act::None,
        }
    }

    fn key(&mut self, vk: usize) -> Act {
        const VK_ESCAPE: usize = 0x1B;
        if vk == VK_ESCAPE && self.can_hide() {
            self.hidden = true;
            Act::Hide
        } else {
            Act::None
        }
    }

    /// 显示 10 秒 → 收起 → 剩余 10 秒重现；收起期间只计时、不重绘
    fn tick(&mut self) -> Act {
        if self.remain == 0 {
            return Act::None;
        }
        self.remain -= 1;
        if self.remain == 0 {
            return Act::Close(0);
        }
        if self.can_hide() {
            let hide_at = self.total.saturating_sub(PEEK_SECS);
            if !self.hidden && self.remain == hide_at {
                self.hidden = true;
                return Act::Hide;
            }
            if self.hidden && self.remain == PEEK_SECS {
                self.hidden = false;
                return Act::Show;
            }
        }
        if self.hidden {
            Act::None
        } else {
            Act::Redraw
        }
    }

    fn close_code(&self) -> i32 {
        1
    }
}

impl Countdown {
    /// 定时足够长才收起：过短的定时"刚收起就要重现"，不如全程显示
    fn can_hide(&self) -> bool {
        self.total > PEEK_SECS * 2
    }
}

#[cfg(test)]
mod tests {
    use super::{human, Act, Countdown, PEEK_SECS};
    use crate::ui::window::Screen;

    #[test]
    fn human_reads_naturally() {
        assert_eq!(human(40), "40 秒");
        assert_eq!(human(60), "1 分");
        assert_eq!(human(597), "9 分 57 秒");
        assert_eq!(human(3600), "1 小时");
        assert_eq!(human(3725), "1 小时 2 分");
    }

    fn new_at(total: u32) -> Countdown {
        Countdown {
            total,
            remain: total,
            hover: 0,
            hidden: false,
        }
    }

    /// 长定时：第 10 秒收起，倒数第 10 秒重现，其余时间不重绘
    #[test]
    fn hides_early_and_returns_for_last_ten_seconds() {
        let total = 600u32;
        let mut c = new_at(total);
        let mut hide_at = None;
        let mut show_at = None;
        for i in 1..=total {
            match c.tick() {
                Act::Hide => hide_at = Some(i),
                Act::Show => show_at = Some(i),
                _ => {}
            }
        }
        assert_eq!(hide_at, Some(PEEK_SECS));
        assert_eq!(show_at, Some(total - PEEK_SECS));
    }

    /// 收起后不再重绘；重现已重绘
    #[test]
    fn stays_quiet_while_hidden() {
        let mut c = new_at(120);
        for _ in 0..PEEK_SECS {
            c.tick();
        }
        assert!(c.hidden);
        assert!(matches!(c.tick(), Act::None));
        assert!(matches!(c.tick(), Act::None));
    }

    /// 短定时不收起，且 ✕ 仍是取消
    #[test]
    fn short_timer_never_hides() {
        let mut c = new_at(PEEK_SECS * 2);
        assert!(!c.can_hide());
        assert!(matches!(c.click(2), Act::Close(1)));
        for _ in 0..PEEK_SECS * 2 {
            assert!(!matches!(c.tick(), Act::Hide));
        }
    }

    /// 长定时的 ✕ 变为收起，卡片按钮仍为取消
    #[test]
    fn close_button_collapses_on_long_timer() {
        let mut c = new_at(300);
        assert!(matches!(c.click(2), Act::Hide));
        assert!(matches!(c.click(1), Act::Close(1)));
    }
}
