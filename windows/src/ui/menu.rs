//! 托盘右键菜单：自绘替代 TrackPopupMenu，与卡片同一套视觉。
//!
//! 菜单项高 40、宽 250，悬停显示半透明高亮块；点击外部或按 Esc 关闭（返回 0）。

use crate::ui::gdiplus as gp;
use crate::ui::gdiplus::{RectF, Surface};
use crate::ui::theme::{self, Painter};
use crate::ui::window::{self, Act, Anchor, Options, Screen};

const W: f32 = 252.0;
const PAD: f32 = 8.0;
const ITEM_H: f32 = 40.0;
const SEP_H: f32 = 9.0;

pub struct Item {
    pub id: i32,
    pub icon: u8,
    pub label: String,
    /// 在该项上方绘制分隔线
    pub sep_before: bool,
}

impl Item {
    pub fn new(id: i32, icon: u8, label: &str) -> Item {
        Item {
            id,
            icon,
            label: label.to_string(),
            sep_before: false,
        }
    }

    pub fn sep(mut self) -> Item {
        self.sep_before = true;
        self
    }
}

struct Row {
    id: i32,
    icon: u8,
    label: String,
    y: f32,
}

pub struct Menu {
    rows: Vec<Row>,
    seps: Vec<f32>,
    height: f32,
    hover: i32,
}

pub fn show(items: Vec<Item>) -> i32 {
    let mut rows = Vec::new();
    let mut seps = Vec::new();
    let mut y = PAD;
    for it in items {
        if it.sep_before {
            seps.push(y + SEP_H / 2.0 - 0.5);
            y += SEP_H;
        }
        rows.push(Row {
            id: it.id,
            icon: it.icon,
            label: it.label,
            y,
        });
        y += ITEM_H;
    }
    let height = y + PAD;
    let scr = Box::new(Menu {
        rows,
        seps,
        height,
        hover: 0,
    });
    window::show(
        scr,
        Options {
            anchor: Anchor::Cursor,
            topmost: true,
            dismiss_outside: true,
            focus: true,
            tick_ms: 1000,
        },
    )
}

impl Screen for Menu {
    fn size(&self) -> (f32, f32) {
        (W, self.height)
    }

    fn paint(&mut self, s: &Surface, k: f32) {
        let p = Painter::new(s, k);
        p.card(W, self.height, 14.0);
        for &sy in &self.seps {
            p.hairline(14.0, W - 14.0, sy);
        }
        for row in &self.rows {
            let hot = row.id == self.hover;
            if hot {
                p.fill_round(
                    PAD,
                    row.y,
                    W - PAD * 2.0,
                    ITEM_H,
                    9.0,
                    theme::HOVER_FILL(),
                );
            }
            let color = if hot { theme::CYAN() } else { theme::TEXT_MUTED() };
            p.icon(row.icon, 30.0, row.y + ITEM_H / 2.0, 14.0, color);
            // 图标按行中心摆放，文字亦须在同一盒子内居中，否则出现文字偏上
            p.text_vcenter(
                &row.label,
                48.0,
                row.y,
                W - 60.0,
                ITEM_H,
                13.0,
                theme::TEXT(),
                false,
                gp::ALIGN_LEFT,
            );
        }
    }

    fn hits(&self, _k: f32) -> Vec<(i32, RectF)> {
        self.rows
            .iter()
            .map(|r| (r.id, RectF::new(PAD, r.y, W - PAD * 2.0, ITEM_H)))
            .collect()
    }

    fn hover(&mut self, id: i32) {
        self.hover = id;
    }

    fn click(&mut self, id: i32) -> Act {
        match id {
            0 => Act::None,
            _ => Act::Close(id),
        }
    }

    fn key(&mut self, vk: usize) -> Act {
        const VK_RETURN: usize = 0x0D;
        const VK_UP: usize = 0x26;
        const VK_DOWN: usize = 0x28;
        match vk {
            VK_DOWN | VK_UP => {
                let n = self.rows.len();
                if n == 0 {
                    return Act::None;
                }
                let cur = self.rows.iter().position(|r| r.id == self.hover);
                let next = match (cur, vk) {
                    (Some(i), VK_DOWN) => (i + 1) % n,
                    (Some(i), _) => (i + n - 1) % n,
                    (None, VK_DOWN) => 0,
                    (None, _) => n - 1,
                };
                self.hover = self.rows[next].id;
                Act::Redraw
            }
            VK_RETURN => match self.rows.iter().find(|r| r.id == self.hover) {
                Some(r) => Act::Close(r.id),
                None => Act::None,
            },
            _ => Act::None,
        }
    }
}
