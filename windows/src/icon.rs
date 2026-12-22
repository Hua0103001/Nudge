//! 图标：将编译进 exe 的 nudge.ico 转换为 HICON。
//!
//! 项目零第三方依赖且不使用资源编译器，图标以字节数组随 exe 携带：
//! 通过 include_bytes! 读取整个 ICO 文件，运行时解析目录并选取合适尺寸，
//! 交由 CreateIconFromResourceEx 生成 HICON。
//!
//! ICO 由 tools/logo-draft.ps1 绘制、tools/logo-export.ps1 导出（深空蓝黑渐变底
//! + 青色辉光 + 电源符号，与安卓自适应图标同源）。

#![allow(non_snake_case)]

use crate::winapi::HANDLE;

type HICON = HANDLE;

/// 生成来源：tools/logo-export.ps1
const ICO: &[u8] = include_bytes!("../assets/nudge.ico");

#[link(name = "user32")]
extern "system" {
    fn CreateIconFromResourceEx(
        bits: *const u8,
        size: u32,
        is_icon: i32,
        version: u32,
        cx: i32,
        cy: i32,
        flags: u32,
    ) -> HICON;
}

fn u16_at(b: &[u8], off: usize) -> u16 {
    u16::from_le_bytes([b[off], b[off + 1]])
}

fn u32_at(b: &[u8], off: usize) -> u32 {
    u32::from_le_bytes([b[off], b[off + 1], b[off + 2], b[off + 3]])
}

/// ICO 内每帧的边长、数据偏移与数据长度
fn entries() -> Vec<(i32, usize, usize)> {
    if ICO.len() < 6 || u16_at(ICO, 2) != 1 {
        return Vec::new();
    }
    let count = u16_at(ICO, 4) as usize;
    let mut out = Vec::with_capacity(count);
    for i in 0..count {
        let e = 6 + i * 16;
        if e + 16 > ICO.len() {
            break;
        }
        // 宽高字段 1 字节，0 表示 256
        let w = if ICO[e] == 0 { 256 } else { ICO[e] as i32 };
        let len = u32_at(ICO, e + 8) as usize;
        let off = u32_at(ICO, e + 12) as usize;
        if off + len <= ICO.len() {
            out.push((w, off, len));
        }
    }
    out
}

/// 创建指定尺寸图标；失败返回空句柄，调用方回退至系统默认图标
pub fn load(size: i32) -> HICON {
    let list = entries();
    if list.is_empty() {
        return std::ptr::null_mut();
    }
    // 优先精确匹配，否则取最接近且不小于目标的尺寸
    let best = list
        .iter()
        .min_by_key(|(w, _, _)| (*w - size).abs() * 4 + if *w < size { 1000 } else { 0 })
        .copied();
    let (w, off, len) = match best {
        Some(v) => v,
        None => return std::ptr::null_mut(),
    };
    unsafe {
        CreateIconFromResourceEx(
            ICO.as_ptr().add(off),
            len as u32,
            1,
            0x0003_0000,
            w,
            w,
            0,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ico_has_expected_sizes() {
        let sizes: Vec<i32> = entries().iter().map(|(w, _, _)| *w).collect();
        assert_eq!(
            sizes,
            vec![16, 24, 32, 48, 64, 128, 256],
            "图标应包含 16/24/32/48/64/128/256 七种尺寸"
        );
    }

    #[test]
    fn ico_entries_are_in_bounds() {
        for (w, off, len) in entries() {
            assert!(len > 40, "{}px 数据太短：{}", w, len);
            assert!(off + len <= ICO.len());
        }
    }
}
