//! 通用提示卡：替代 MessageBoxW，用于端口被占用、密钥已重新生成等提示。

use crate::ui::gdiplus as gp;
use crate::ui::gdiplus::{RectF, Surface};
use crate::ui::theme::{self, Painter};
use crate::ui::window::{self, Act, Options, Screen};

const W: f32 = 372.0;
const OK: i32 = 1;
const LINE_H: f32 = 20.0;

pub struct Message {
    title: String,
    lines: Vec<String>,
    error: bool,
    hover: i32,
    height: f32,
}

/// 单行标题、正文自动折行、单个「知道了」按钮。
pub fn show(title: &str, body: &str, error: bool) -> i32 {
    let lines = wrap_body(body);
    let height = (108.0 + lines.len() as f32 * LINE_H + 66.0).max(196.0);
    let scr = Box::new(Message {
        title: title.to_string(),
        lines,
        error,
        hover: 0,
        height,
    });
    window::show(scr, Options::default())
}

fn wrap_body(body: &str) -> Vec<String> {
    let Some(s) = Surface::new(1, 1) else {
        return vec![body.to_string()];
    };
    let mut out = Vec::new();
    for para in body.split('\n') {
        if para.is_empty() {
            out.push(String::new());
        } else {
            out.extend(theme::wrap(&s, para, 12.5, W - 56.0));
        }
    }
    out
}

impl Screen for Message {
    fn size(&self) -> (f32, f32) {
        (W, self.height)
    }

    fn paint(&mut self, s: &Surface, k: f32) {
        let p = Painter::new(s, k);
        p.card(W, self.height, 20.0);
        let tone = if self.error { theme::RED() } else { theme::AMBER() };
        p.icon(theme::icon::WARN, 40.0, 44.0, 18.0, tone);
        p.text(&self.title, 62.0, 33.0, W - 88.0, 22.0, 14.0, theme::TEXT(), true, gp::ALIGN_LEFT);
        let mut y = 66.0;
        for line in &self.lines {
            p.text(
                line,
                28.0,
                y,
                W - 56.0,
                LINE_H,
                12.5,
                theme::TEXT_MUTED(),
                false,
                gp::ALIGN_LEFT,
            );
            y += LINE_H;
        }
        let by = self.height - 62.0;
        p.primary_button((W - 132.0) / 2.0, by, 132.0, 42.0, "知道了", self.hover == OK);
    }

    fn hits(&self, _k: f32) -> Vec<(i32, RectF)> {
        vec![(OK, RectF::new((W - 132.0) / 2.0, self.height - 62.0, 132.0, 42.0))]
    }

    fn hover(&mut self, id: i32) {
        self.hover = id;
    }

    fn click(&mut self, id: i32) -> Act {
        match id {
            OK => Act::Close(0),
            _ => Act::None,
        }
    }

    fn key(&mut self, vk: usize) -> Act {
        if vk == 0x0D || vk == 0x20 {
            Act::Close(0)
        } else {
            Act::None
        }
    }
}

/// 二次确认卡：两个按钮，「确定」位于右侧。
///
/// 返回 `true` = 点了确定（或按 Enter），`false` = 取消 / Esc / 关窗。
pub struct Confirm {
    title: String,
    lines: Vec<String>,
    danger: bool,
    ok_label: String,
    hover: i32,
    height: f32,
}

const CANCEL: i32 = 2;

pub fn ask(title: &str, body: &str, ok_label: &str, danger: bool) -> bool {
    let lines = wrap_body(body);
    let height = (108.0 + lines.len() as f32 * LINE_H + 66.0).max(196.0);
    let scr = Box::new(Confirm {
        title: title.to_string(),
        lines,
        danger,
        ok_label: ok_label.to_string(),
        hover: 0,
        height,
    });
    window::show(scr, Options::default()) == OK
}

impl Screen for Confirm {
    fn size(&self) -> (f32, f32) {
        (W, self.height)
    }

    fn paint(&mut self, s: &Surface, k: f32) {
        let p = Painter::new(s, k);
        p.card(W, self.height, 20.0);
        let tone = if self.danger { theme::AMBER() } else { theme::CYAN() };
        p.icon(theme::icon::WARN, 40.0, 44.0, 18.0, tone);
        p.text(&self.title, 62.0, 33.0, W - 88.0, 22.0, 14.0, theme::TEXT(), true, gp::ALIGN_LEFT);
        let mut y = 66.0;
        for line in &self.lines {
            p.text(line, 28.0, y, W - 56.0, LINE_H, 12.5, theme::TEXT_MUTED(), false, gp::ALIGN_LEFT);
            y += LINE_H;
        }
        let by = self.height - 62.0;
        let bw = 118.0;
        let gap = 12.0;
        // 两个按钮整体居中，左侧「取消」，右侧「确定」
        let x2 = (W - (bw * 2.0 + gap)) / 2.0;
        p.ghost_button(x2, by, bw, 42.0, "取消", self.hover == CANCEL);
        if self.danger {
            p.danger_button(x2 + bw + gap, by, bw, 42.0, &self.ok_label, self.hover == OK);
        } else {
            p.primary_button(x2 + bw + gap, by, bw, 42.0, &self.ok_label, self.hover == OK);
        }
    }

    fn hits(&self, _k: f32) -> Vec<(i32, RectF)> {
        let by = self.height - 62.0;
        let bw = 118.0;
        let gap = 12.0;
        let x2 = (W - (bw * 2.0 + gap)) / 2.0;
        vec![
            (CANCEL, RectF::new(x2, by, bw, 42.0)),
            (OK, RectF::new(x2 + bw + gap, by, bw, 42.0)),
        ]
    }

    fn hover(&mut self, id: i32) {
        self.hover = id;
    }

    fn click(&mut self, id: i32) -> Act {
        match id {
            OK => Act::Close(OK),
            CANCEL => Act::Close(0),
            _ => Act::None,
        }
    }

    fn key(&mut self, vk: usize) -> Act {
        if vk == 0x0D {
            Act::Close(OK)
        } else {
            Act::None
        }
    }
}
