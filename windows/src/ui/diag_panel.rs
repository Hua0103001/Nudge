//! 托盘「环境自检…」：一体化面板，取代此前多窗口 PowerShell 与纯文本输出的形式。
//!
//! 检查在后台线程执行，面板先显示「正在检查」，结果返回后逐行点亮。

use std::sync::mpsc::{channel, Receiver, TryRecvError};

use crate::diag::{self, Check, Level};
use crate::ui::gdiplus as gp;
use crate::ui::gdiplus::{RectF, Surface};
use crate::ui::theme::{self, Painter};
use crate::ui::window::{self, Act, Options, Screen};

const W: f32 = 560.0;
const H: f32 = 700.0;
const HEAD: f32 = 88.0;
/// 单条最小高度（标题一行 + 说明一行 + 行距）
const ROW: f32 = 50.0;
/// 说明文字折行后的行距
const LINE_H: f32 = 15.0;
const FOOT: f32 = 66.0;
const CLOSE: i32 = 1;

pub struct Panel {
    rx: Option<Receiver<Vec<Check>>>,
    checks: Vec<Check>,
    /// 每条说明按可用宽度折好的行（结果到达后算一次，之后复用）
    rows: Vec<Vec<String>>,
    loading: bool,
    dots: usize,
    scroll: f32,
    hover: i32,
}

pub fn show() -> i32 {
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        let list = diag::checks();
        let _ = tx.send(list);
    });
    let scr = Box::new(Panel {
        rx: Some(rx),
        checks: Vec::new(),
        rows: Vec::new(),
        loading: true,
        dots: 1,
        scroll: 0.0,
        hover: 0,
    });
    window::show(scr, Options::default())
}

fn level_color(level: Level) -> u32 {
    match level {
        Level::Ok => theme::GREEN(),
        Level::Warn => theme::AMBER(),
        Level::Bad => theme::RED(),
    }
}

/// 一条结果占的总高度：一行说明按 ROW 算，多折一行加一行行距
fn row_height(lines: usize) -> f32 {
    ROW + (lines.saturating_sub(1)) as f32 * LINE_H
}

/// 结果列表的总内容高度（折行前按单行估，估偏了下一帧就纠正）
fn content_height(n: usize, rows: &[Vec<String>]) -> f32 {
    let mut h = 8.0;
    for i in 0..n {
        let lines = rows.get(i).map(|v| v.len().max(1)).unwrap_or(1);
        h += row_height(lines);
    }
    h
}

impl Screen for Panel {
    fn size(&self) -> (f32, f32) {
        (W, H)
    }

    fn paint(&mut self, s: &Surface, k: f32) {
        let p = Painter::new(s, k);
        p.card(W, H, 20.0);

        p.text("环境自检", 26.0, 20.0, 200.0, 26.0, 18.0, theme::TEXT(), true, gp::ALIGN_LEFT);

        // 右上角摘要
        if !self.loading {
            let ok = self.checks.iter().filter(|c| c.level == Level::Ok).count();
            let warn = self.checks.iter().filter(|c| c.level == Level::Warn).count();
            let bad = self.checks.iter().filter(|c| c.level == Level::Bad).count();
            let mut parts = vec![format!("{} 项正常", ok)];
            if warn > 0 {
                parts.push(format!("{} 项建议处理", warn));
            }
            if bad > 0 {
                parts.push(format!("{} 项异常", bad));
            }
            let summary = parts.join(" · ");
            let color = if bad > 0 {
                theme::RED()
            } else if warn > 0 {
                theme::AMBER()
            } else {
                theme::GREEN()
            };
            p.text(
                &summary,
                W - 286.0,
                22.0,
                260.0,
                22.0,
                11.5,
                color,
                false,
                gp::ALIGN_RIGHT,
            );
        }

        let sub = match diag::machine_summary() {
            Some(t) => t,
            None => String::new(),
        };
        if !sub.is_empty() {
            p.text(&sub, 26.0, 50.0, W - 52.0, 18.0, 11.0, theme::TEXT_DIM(), false, gp::ALIGN_LEFT);
        }
        p.hairline(22.0, W - 22.0, HEAD - 8.0);

        let view = H - HEAD - FOOT;
        if self.loading {
            let dots = "·".repeat(self.dots);
            p.text(
                &format!("正在检查 {}", dots),
                0.0,
                view / 2.0 + HEAD - 34.0,
                W,
                30.0,
                13.0,
                theme::TEXT_MUTED(),
                false,
                gp::ALIGN_MIDDLE,
            );
            p.text(
                "会读取服务状态、防火墙规则、端口占用与快速启动设置",
                0.0,
                view / 2.0 + HEAD - 4.0,
                W,
                20.0,
                10.5,
                theme::TEXT_DIM(),
                false,
                gp::ALIGN_MIDDLE,
            );
        } else {
            // 说明文字按可用宽度折行，行数变了就重排一次（结果到达后只算一次）
            if self.rows.len() != self.checks.len() {
                self.rows = self
                    .checks
                    .iter()
                    .map(|c| p.wrap(&c.detail, 11.0, W - 96.0))
                    .collect();
            }

            p.clip(6.0, HEAD, W - 12.0, view);
            let mut y = HEAD + 4.0 - self.scroll;
            for (i, c) in self.checks.iter().enumerate() {
                let color = level_color(c.level);
                p.circle(34.0, y + 19.0, 4.5, color);
                p.text(
                    &c.name,
                    48.0,
                    y + 6.0,
                    W - 90.0,
                    20.0,
                    13.0,
                    theme::TEXT(),
                    false,
                    gp::ALIGN_LEFT,
                );
                let detail_color = if c.level == Level::Ok {
                    theme::TEXT_MUTED()
                } else {
                    color
                };
                let lines = self.rows.get(i).map(|v| v.as_slice()).unwrap_or(&[]);
                for (j, line) in lines.iter().enumerate() {
                    p.text(
                        line,
                        48.0,
                        y + 27.0 + j as f32 * LINE_H,
                        W - 90.0,
                        18.0,
                        11.0,
                        detail_color,
                        false,
                        gp::ALIGN_LEFT,
                    );
                }
                y += row_height(lines.len());
            }
            p.clip_reset();

            // 滚动条
            let content = content_height(self.checks.len(), &self.rows);
            if content > view {
                let track_h = view - 8.0;
                let frac = (view / content).clamp(0.12, 1.0);
                let bar_h = track_h * frac;
                let max_scroll = (content - view).max(1.0);
                let pos = (self.scroll / max_scroll).clamp(0.0, 1.0);
                let bar_y = HEAD + 4.0 + pos * (track_h - bar_h);
                p.fill_round(W - 10.0, HEAD + 4.0, 3.0, track_h, 1.5, theme::TRACK());
                p.fill_round(W - 10.0, bar_y, 3.0, bar_h, 1.5, theme::THUMB());
            }
        }

        let by = H - FOOT + 10.0;
        p.ghost_button((W - 148.0) / 2.0, by, 148.0, 40.0, "关闭", self.hover == CLOSE);
    }

    fn hits(&self, _k: f32) -> Vec<(i32, RectF)> {
        vec![(CLOSE, RectF::new((W - 148.0) / 2.0, H - FOOT + 10.0, 148.0, 40.0))]
    }

    fn hover(&mut self, id: i32) {
        self.hover = id;
    }

    fn click(&mut self, id: i32) -> Act {
        match id {
            CLOSE => Act::Close(0),
            _ => Act::None,
        }
    }

    fn tick(&mut self) -> Act {
        let mut act = Act::None;
        if self.loading {
            self.dots = self.dots % 3 + 1;
            act = Act::Redraw;
            let mut got = None;
            if let Some(rx) = &self.rx {
                match rx.try_recv() {
                    Ok(list) => got = Some(list),
                    Err(TryRecvError::Empty) => {}
                    Err(TryRecvError::Disconnected) => got = Some(Vec::new()),
                }
            }
            if let Some(list) = got {
                self.checks = list;
                self.loading = false;
                self.rx = None;
                act = Act::Redraw;
            }
        }
        act
    }

    fn wheel(&mut self, delta: i32) -> Act {
        let view = H - HEAD - FOOT;
        let content = content_height(self.checks.len(), &self.rows);
        let max = (content - view).max(0.0);
        self.scroll = (self.scroll - delta as f32 * 0.5).clamp(0.0, max);
        Act::Redraw
    }

    fn key(&mut self, vk: usize) -> Act {
        if vk == 0x0D || vk == 0x20 {
            Act::Close(0)
        } else {
            Act::None
        }
    }
}
