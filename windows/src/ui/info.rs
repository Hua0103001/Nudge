//! 托盘「显示配对密钥 / 配对状态」：深色信息卡，以密钥为视觉主体。
//!
//! 右上角绿色胶囊（已配对 N 台手机）可点击进入二级页，列出已配对手机，
//! 含型号（新版 App 上报）、ID、最近 IP、首次配对与最近活跃时间。

use std::cell::Cell;

use crate::devices::{self, Phone};
use crate::proto::ID_LEN;
use crate::ui::gdiplus as gp;
use crate::ui::gdiplus::{RectF, Surface};
use crate::ui::{message, theme};
use crate::ui::theme::Painter;
use crate::ui::window::{self, Act, Options, Screen};

const W: f32 = 404.0;
const H: f32 = 370.0;

const OK: i32 = 1;
const BADGE: i32 = 2;
const BACK: i32 = 3;
/// 列表各行「解绑」按钮的控件 ID：1000 加行号
const UNBIND_BASE: i32 = 1000;

/// 二级页最大显示条数；卡片高度固定，超出部分仅以「共 N 台」一行标注
const ROWS: usize = 3;

const PAGE_INFO: i32 = 0;
const PAGE_PHONES: i32 = 1;

/// 列表页点红 × 后执行解绑，实现由 tray 提供（改配置并删档案）
pub type UnbindFn = Box<dyn Fn(&[u8; ID_LEN]) -> Result<(), String>>;

pub struct Info {
    host: String,
    mac: String,
    ip: String,
    key: String,
    paired: usize,
    hover: i32,
    page: i32,
    phones: Vec<Phone>,
    unbind: UnbindFn,
    /// 胶囊实际位置与宽度（paint 中测得，供 hits 使用）
    badge_x: Cell<f32>,
    badge_w: Cell<f32>,
}

pub fn show(
    host: &str,
    mac: &str,
    ip: &str,
    key: &str,
    paired: usize,
    phones: Vec<Phone>,
    unbind: UnbindFn,
) -> i32 {
    let mut list = phones;
    // 最近活跃者优先排序：用户通常需要确认当前在用的设备
    list.sort_by(|a, b| b.last.cmp(&a.last).then(b.first.cmp(&a.first)));
    let scr = Box::new(Info {
        host: host.to_string(),
        mac: mac.to_string(),
        ip: ip.to_string(),
        key: if key.is_empty() {
            "读不到配置".to_string()
        } else {
            key.to_string()
        },
        paired,
        hover: 0,
        page: PAGE_INFO,
        phones: list,
        unbind,
        badge_x: Cell::new(0.0),
        badge_w: Cell::new(0.0),
    });
    window::show(scr, Options::default())
}

impl Info {
    /// 解绑二次确认 → 修改配置 → 从列表移除该行
    fn ask_unbind(&mut self, idx: usize) -> Act {
        let Some(phone) = self.phones.get(idx) else {
            return Act::None;
        };
        let who = format!("{}（{}）", phone.id_hex(), phone.title());
        let body = format!("{}\n\n解绑后需重新绑定才能使用。", who);
        if !message::ask("解绑这台手机？", &body, "解绑", true) {
            return Act::None;
        }
        self.do_unbind(idx)
    }

    /// 确认后的实际动作，单独拆分以便测试中免弹窗验证
    fn do_unbind(&mut self, idx: usize) -> Act {
        let Some(phone) = self.phones.get(idx) else {
            return Act::None;
        };
        let id = phone.id;
        match (self.unbind)(&id) {
            Ok(()) => {
                self.phones.retain(|p| p.id != id);
                self.paired = self.paired.saturating_sub(1);
                Act::Redraw
            }
            Err(e) => {
                message::show("解绑失败", &format!("{}\n\n这台手机仍然可以控制电脑。", e), true);
                Act::None
            }
        }
    }

    fn paint_head(&self, p: &Painter, left: &str) {
        p.text(
            left,
            24.0,
            22.0,
            200.0,
            18.0,
            11.5,
            theme::TEXT_MUTED(),
            false,
            gp::ALIGN_LEFT,
        );
    }

    /// 一级页：密钥与 MAC / IP
    fn paint_info(&self, p: &Painter) {
        self.paint_head(p, "轻唤 · 配对");

        let (badge, badge_color) = if self.paired == 0 {
            ("未配对".to_string(), theme::TEXT_MUTED())
        } else {
            (format!("已配对 {} 台手机 ›", self.paired), theme::GREEN())
        };
        let bw = p.measure(&badge, 11.0, false).0 + 34.0;
        let bx = W - 24.0 - bw;
        self.badge_x.set(bx);
        self.badge_w.set(bw);
        p.pill(bx, 16.0, bw, 24.0, &badge, badge_color);
        // 可点击提示：悬停时添加亮边
        if self.paired > 0 && self.hover == BADGE {
            p.stroke_round(
                bx + 0.5,
                16.5,
                bw - 1.0,
                23.0,
                12.0,
                1.0,
                theme::with_alpha(theme::GREEN(), 150),
            );
        }

        p.text(
            &self.host,
            0.0,
            56.0,
            W,
            30.0,
            20.0,
            theme::TEXT(),
            true,
            gp::ALIGN_MIDDLE,
        );

        // 分隔线中段开口放置「配对密钥」标签
        let label = "配对密钥";
        let lw = p.measure(label, 10.0, false).0 + 20.0;
        p.hairline(24.0, (W - lw) / 2.0, 100.0);
        p.hairline((W + lw) / 2.0, W - 24.0, 100.0);
        p.text(
            label,
            (W - lw) / 2.0,
            91.0,
            lw,
            16.0,
            10.0,
            theme::TEXT_DIM(),
            false,
            gp::ALIGN_MIDDLE,
        );

        // 主体：8 位数字
        p.tracked(
            theme::FAMILY_MONO,
            &self.key,
            24.0,
            114.0,
            W - 48.0,
            32.0,
            theme::CYAN(),
            true,
            3.0,
        );

        let note = if self.paired == 0 {
            "手机端点「扫描」→ 选中这台电脑 → 输入上面这串数字"
        } else {
            "密钥保持不变，新手机也可以用它配对"
        };
        p.text(
            note,
            20.0,
            164.0,
            W - 40.0,
            18.0,
            11.0,
            theme::TEXT_MUTED(),
            false,
            gp::ALIGN_MIDDLE,
        );

        // MAC 与 IP 两块并排
        let col = (W - 48.0 - 12.0) / 2.0;
        for (i, (label, value)) in [("MAC", &self.mac), ("IP", &self.ip)].iter().enumerate() {
            let x = 24.0 + i as f32 * (col + 12.0);
            p.fill_round(x, 194.0, col, 74.0, 12.0, theme::TINT_FILL());
            p.stroke_round(
                x + 0.5,
                194.5,
                col - 1.0,
                73.0,
                12.0,
                1.0,
                theme::TINT_STROKE(),
            );
            p.text(
                label,
                x,
                200.0,
                col,
                16.0,
                12.5,
                theme::TEXT_DIM(),
                false,
                gp::ALIGN_MIDDLE,
            );
            p.text_family(
                theme::FAMILY_MONO,
                value,
                x + 2.0,
                223.0,
                col - 4.0,
                24.0,
                15.0,
                theme::TEXT(),
                false,
                gp::ALIGN_MIDDLE,
            );
        }

        p.text(
            &format!("协议 NRP v{} · 程序 {}", crate::proto::VERSION, crate::VERSION),
            0.0,
            274.0,
            W,
            16.0,
            10.0,
            theme::TEXT_DIM(),
            false,
            gp::ALIGN_MIDDLE,
        );

        p.primary_button(24.0, 300.0, W - 48.0, 46.0, "知道了", self.hover == OK);
    }

    /// 二级页：已配对手机列表
    fn paint_phones(&self, p: &Painter) {
        p.text(
            "已配对手机",
            24.0,
            20.0,
            180.0,
            22.0,
            15.0,
            theme::TEXT(),
            true,
            gp::ALIGN_LEFT,
        );
        p.text(
            &format!("共 {} 台", self.phones.len()),
            W - 124.0,
            23.0,
            100.0,
            18.0,
            10.5,
            theme::TEXT_DIM(),
            false,
            gp::ALIGN_RIGHT,
        );
        p.hairline(24.0, W - 24.0, 54.0);

        if self.phones.is_empty() {
            p.text(
                "还没有手机配对",
                24.0,
                150.0,
                W - 48.0,
                22.0,
                14.0,
                theme::TEXT_MUTED(),
                false,
                gp::ALIGN_MIDDLE,
            );
            p.text(
                "手机 App → 扫描 → 选中这台电脑 → 输入配对密钥",
                24.0,
                178.0,
                W - 48.0,
                18.0,
                11.0,
                theme::TEXT_DIM(),
                false,
                gp::ALIGN_MIDDLE,
            );
        } else {
            let now = crate::engine::unix_now();
            let shown = self.phones.len().min(ROWS);
            let row_w = W - 48.0;
            for (i, phone) in self.phones.iter().take(shown).enumerate() {
                let y = 68.0 + i as f32 * 70.0;
                p.fill_round(24.0, y, row_w, 62.0, 12.0, theme::TINT_FILL());
                p.stroke_round(
                    24.5,
                    y + 0.5,
                    row_w - 1.0,
                    61.0,
                    12.0,
                    1.0,
                    theme::TINT_STROKE(),
                );

                // 第一行：ID（型号）。型号来自配对时上报，旧版 App 仅显示别名
                let id_text = phone.id_hex();
                let id_w = p.measure_family(theme::FAMILY_MONO, &id_text, 11.5, false).0;
                p.text_family(
                    theme::FAMILY_MONO,
                    &id_text,
                    24.0 + 14.0,
                    y + 11.0,
                    id_w + 4.0,
                    16.0,
                    11.5,
                    theme::TEXT_MUTED(),
                    false,
                    gp::ALIGN_LEFT,
                );
                p.text(
                    &format!("（{}）", phone.title()),
                    24.0 + 14.0 + id_w + 1.0,
                    y + 10.0,
                    row_w - 28.0 - id_w - 44.0,
                    18.0,
                    11.5,
                    theme::TEXT(),
                    false,
                    gp::ALIGN_LEFT,
                );

                // 第二行：IP · 首次配对
                let foot = if phone.first == 0 {
                    format!("IP {} · 还没有收到过这台手机的指令", phone.ip_text())
                } else {
                    format!(
                        "IP {} · 首次配对 {}",
                        phone.ip_text(),
                        devices::ago(phone.first, now)
                    )
                };
                p.text(
                    &foot,
                    24.0 + 14.0,
                    y + 32.0,
                    row_w - 28.0 - 44.0,
                    16.0,
                    10.5,
                    theme::TEXT_DIM(),
                    false,
                    gp::ALIGN_LEFT,
                );

                // 右上：最近活跃时间，近期活跃显示为绿色，从未活跃则不显示
                if phone.last != 0 {
                    let fresh = now.saturating_sub(phone.last) <= 120;
                    p.text(
                        &devices::ago(phone.last, now),
                        24.0,
                        y + 9.0,
                        row_w - 14.0 - 42.0,
                        16.0,
                        10.5,
                        if fresh { theme::GREEN() } else { theme::TEXT_DIM() },
                        false,
                        gp::ALIGN_RIGHT,
                    );
                }

                // 右侧红 ×：解绑该手机
                let cx = 24.0 + row_w - 26.0;
                let cy = y + 31.0;
                if self.hover == UNBIND_BASE + i as i32 {
                    p.circle(cx, cy, 13.0, theme::with_alpha(theme::RED(), 38));
                }
                p.icon(theme::icon::CLOSE, cx, cy, 12.0, theme::RED());
            }

            if self.phones.len() > shown {
                p.text(
                    &format!("只显示最近活跃的 {} 台，共 {} 台", shown, self.phones.len()),
                    24.0,
                    68.0 + shown as f32 * 70.0 - 4.0,
                    W - 48.0,
                    16.0,
                    10.0,
                    theme::TEXT_DIM(),
                    false,
                    gp::ALIGN_MIDDLE,
                );
            }
        }

        p.primary_button(24.0, 300.0, W - 48.0, 46.0, "返回", self.hover == BACK);
    }
}

impl Screen for Info {
    fn size(&self) -> (f32, f32) {
        (W, H)
    }

    fn paint(&mut self, s: &Surface, k: f32) {
        let p = Painter::new(s, k);
        p.card(W, H, 20.0);
        if self.page == PAGE_PHONES {
            self.paint_phones(&p);
        } else {
            self.paint_info(&p);
        }
    }

    fn hits(&self, _k: f32) -> Vec<(i32, RectF)> {
        let button = if self.page == PAGE_PHONES {
            (BACK, RectF::new(24.0, 300.0, W - 48.0, 46.0))
        } else {
            (OK, RectF::new(24.0, 300.0, W - 48.0, 46.0))
        };
        let mut out = vec![button];
        if self.page == PAGE_INFO && self.paired > 0 {
            let bw = self.badge_w.get();
            if bw > 0.0 {
                out.push((BADGE, RectF::new(self.badge_x.get(), 16.0, bw, 24.0)));
            }
        }
        if self.page == PAGE_PHONES {
            let row_w = W - 48.0;
            for i in 0..self.phones.len().min(ROWS) {
                let y = 68.0 + i as f32 * 70.0;
                out.push((
                    UNBIND_BASE + i as i32,
                    RectF::new(24.0 + row_w - 39.0, y + 18.0, 26.0, 26.0),
                ));
            }
        }
        out
    }

    fn hover(&mut self, id: i32) {
        self.hover = id;
    }

    fn click(&mut self, id: i32) -> Act {
        // 列表行红 ×：先二次确认，再执行解绑
        if id >= UNBIND_BASE && self.page == PAGE_PHONES {
            return self.ask_unbind((id - UNBIND_BASE) as usize);
        }
        match id {
            OK | BACK if self.page == PAGE_INFO => Act::Close(0),
            OK if self.page == PAGE_PHONES => {
                self.page = PAGE_INFO;
                Act::Redraw
            }
            BACK => {
                self.page = PAGE_INFO;
                Act::Redraw
            }
            BADGE if self.page == PAGE_INFO && self.paired > 0 => {
                self.page = PAGE_PHONES;
                Act::Redraw
            }
            _ => Act::None,
        }
    }

    fn key(&mut self, vk: usize) -> Act {
        // Enter / 空格：列表页先退回密钥页，再次按下才关闭
        if vk == 0x0D || vk == 0x20 {
            if self.page == PAGE_PHONES {
                self.page = PAGE_INFO;
                return Act::Redraw;
            }
            Act::Close(0)
        } else {
            Act::None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn card(paired: usize, phones: Vec<Phone>) -> Info {
        Info {
            host: "PC".into(),
            mac: "AA:BB:CC:11:22:33".into(),
            ip: "192.168.1.21".into(),
            key: "49610520".into(),
            paired,
            hover: 0,
            page: PAGE_INFO,
            phones,
            unbind: Box::new(|_| Ok(())),
            badge_x: Cell::new(0.0),
            badge_w: Cell::new(0.0),
        }
    }

    /// 胶囊点击区须完整位于卡片内，且不得覆盖底部按钮
    #[test]
    fn badge_hit_fits_in_card() {
        let c = card(2, Vec::new());
        c.badge_x.set(W - 24.0 - 120.0);
        c.badge_w.set(120.0);
        let hits = c.hits(1.0);
        let (_, badge) = hits.iter().find(|(id, _)| *id == BADGE).expect("有配对时胶囊应可点");
        assert!(
            badge.x >= 0.0 && badge.x + badge.w <= W - 23.0,
            "胶囊超出卡片：x={} w={}",
            badge.x,
            badge.w
        );
        assert!(badge.y + badge.h < 60.0, "胶囊在标题行，不该压到正文");
    }

    /// 未配对时胶囊不作为按钮
    #[test]
    fn no_badge_hit_when_unpaired() {
        let c = card(0, Vec::new());
        assert!(c.hits(1.0).iter().all(|(id, _)| *id != BADGE));
    }

    /// 列表页各行均含红 ×，点击区位于行内且不覆盖左侧文字
    #[test]
    fn each_row_has_unbind_button_inside_row() {
        let phones = vec![
            Phone {
                id: [0x91, 0x36, 0x8C, 0x2B, 0x6D, 0xAF],
                model: "Xiaomi 14 Pro".into(),
                ip: "192.168.1.23".into(),
                first: 1,
                last: 2,
            },
            Phone {
                id: [0x56, 0xA6, 0x76, 0x3E, 0xEA, 0x7D],
                model: String::new(),
                ip: String::new(),
                first: 0,
                last: 0,
            },
        ];
        let mut c = card(2, phones);
        c.page = PAGE_PHONES;
        let hits = c.hits(1.0);

        for i in 0..2 {
            let (_, r) = hits
                .iter()
                .find(|(id, _)| *id == UNBIND_BASE + i)
                .expect("每行都要有解绑按钮");
            let row_y = 68.0 + i as f32 * 70.0;
            assert!(r.x >= W - 48.0 - 24.0, "× 应在行右端：x={}", r.x);
            assert!(r.x + r.w <= W - 24.0, "× 不能出卡片右边缘：{}", r.x + r.w);
            assert!(r.y >= row_y && r.y + r.h <= row_y + 62.0, "× 要落在这一行内");
        }

        // 列表为空时无可解绑行
        let mut empty = card(0, Vec::new());
        empty.page = PAGE_PHONES;
        assert!(empty.hits(1.0).iter().all(|(id, _)| *id < UNBIND_BASE));
    }

    /// 解绑成功后：该行消失、配对数量减一、界面重绘
    #[test]
    fn do_unbind_removes_row_on_success() {
        let id = [0x91, 0x36, 0x8C, 0x2B, 0x6D, 0xAF];
        let phones = vec![Phone {
            id,
            model: "Xiaomi 14 Pro".into(),
            ip: "192.168.1.23".into(),
            first: 1,
            last: 2,
        }];
        let mut c = card(1, phones);
        c.page = PAGE_PHONES;
        match c.do_unbind(0) {
            Act::Redraw => {}
            _ => panic!("解绑成功应重绘列表"),
        }
        assert!(c.phones.is_empty());
        assert_eq!(c.paired, 0);
        assert!(c.hits(1.0).iter().all(|(i, _)| *i < UNBIND_BASE), "行没了，× 也就没了");
    }

    /// 列表页仅含「返回」按钮，点击后回密钥页而非关闭窗口
    #[test]
    fn list_page_back_returns_to_info_page() {
        let mut c = card(2, Vec::new());
        c.page = PAGE_PHONES;
        let hits = c.hits(1.0);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].0, BACK);
        match c.click(BACK) {
            Act::Redraw => {}
            _ => panic!("返回应重绘成密钥页"),
        }
        assert_eq!(c.page, PAGE_INFO);
        // 返回密钥页后，再次点击主按钮才关闭窗口
        match c.click(OK) {
            Act::Close(0) => {}
            _ => panic!("密钥页的「知道了」应关闭窗口"),
        }
    }
}
