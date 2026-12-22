//! 极简 GDI+ 绑定，以及可交由 UpdateLayeredWindow 使用的 32 位缓冲区。
//!
//! 不使用 GDI 的 Rectangle/RoundRect 的原因：其无抗锯齿、无半透明、无
//! 渐变，渲染效果明显落后。GDI+ 为系统自带组件（gdiplus.dll，
//! 自 XP 起内置），不引入第三方库即可获得抗锯齿圆角、逐像素 alpha、渐变与 TrueType
//! 排版，用以实现与手机 App 一致的视觉。
//!
//! 关键点：位图使用 PARGB（预乘 alpha）格式。UpdateLayeredWindow 要求
//! 预乘 alpha，GDI+ 在 PARGB 表面上绘制时自动预乘颜色，两者口径一致；
//! 使用普通 ARGB 缓冲会导致边缘发灰或发黑。

#![allow(non_snake_case, non_upper_case_globals, dead_code)]

use std::ffi::c_void;
use std::sync::Once;

type Graphics = *mut c_void;
type Bitmap = *mut c_void;
type Brush = *mut c_void;
type Pen = *mut c_void;
type Path = *mut c_void;
type FontFamily = *mut c_void;
type Font = *mut c_void;
type StringFormat = *mut c_void;

const PIXEL_FORMAT_32BPP_PARGB: i32 = 0x000E_200B;
const UNIT_PIXEL: i32 = 2;
const FILL_MODE_WINDING: i32 = 1;
const SMOOTHING_HIGH_QUALITY: i32 = 4;
const TEXT_HINT_ANTIALIAS: i32 = 3;
/// GDI+ PixelOffsetMode：2 表示 HighQuality（像素中心落在像素正中）。
/// 先前误用 3（None）时，1px 高填充条仅覆盖半行，叠加出 75% 不透明度，是卡片发灰的根因。
const PIXEL_OFFSET_HIGH_QUALITY: i32 = 2;
const LINE_CAP_ROUND: i32 = 2;
const FONT_STYLE_REGULAR: i32 = 0;
const FONT_STYLE_BOLD: i32 = 1;
const ALIGN_NEAR: i32 = 0;
const ALIGN_CENTER: i32 = 1;
const ALIGN_FAR: i32 = 2;
const FLAG_NO_WRAP: i32 = 0x0000_1000;
const FLAG_NO_CLIP: i32 = 0x0001_0000;
const COMBINE_INTERSECT: i32 = 1;

#[repr(C)]
struct StartupInput {
    version: u32,
    callback: *mut c_void,
    suppress_bg: i32,
    suppress_codecs: i32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct RectF {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl RectF {
    pub fn new(x: f32, y: f32, w: f32, h: f32) -> RectF {
        RectF { x, y, w, h }
    }
    pub fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.x && x <= self.x + self.w && y >= self.y && y <= self.y + self.h
    }
    pub fn inset(&self, d: f32) -> RectF {
        RectF::new(self.x + d, self.y + d, (self.w - 2.0 * d).max(0.0), (self.h - 2.0 * d).max(0.0))
    }
}

#[link(name = "gdiplus")]
extern "system" {
    fn GdiplusStartup(token: *mut usize, input: *const StartupInput, output: *mut c_void) -> i32;
    fn GdipCreateBitmapFromScan0(
        width: i32,
        height: i32,
        stride: i32,
        format: i32,
        scan0: *mut u8,
        bitmap: *mut Bitmap,
    ) -> i32;
    fn GdipGetImageGraphicsContext(image: Bitmap, graphics: *mut Graphics) -> i32;
    fn GdipDeleteGraphics(g: Graphics) -> i32;
    fn GdipDisposeImage(image: Bitmap) -> i32;
    fn GdipSetSmoothingMode(g: Graphics, mode: i32) -> i32;
    fn GdipSetTextRenderingHint(g: Graphics, hint: i32) -> i32;
    fn GdipSetPixelOffsetMode(g: Graphics, mode: i32) -> i32;
    fn GdipSetCompositingQuality(g: Graphics, mode: i32) -> i32;
    fn GdipCreateSolidFill(color: u32, brush: *mut Brush) -> i32;
    fn GdipSetSolidFillColor(brush: Brush, color: u32) -> i32;
    fn GdipDeleteBrush(brush: Brush) -> i32;
    fn GdipCreatePen1(color: u32, width: f32, unit: i32, pen: *mut Pen) -> i32;
    fn GdipSetPenLineCap197819(pen: Pen, start: i32, end: i32, dash: i32) -> i32;
    fn GdipDeletePen(pen: Pen) -> i32;
    fn GdipCreatePath(fill: i32, path: *mut Path) -> i32;
    fn GdipAddPathArc(path: Path, x: f32, y: f32, w: f32, h: f32, start: f32, sweep: f32) -> i32;
    fn GdipAddPathLine(path: Path, x1: f32, y1: f32, x2: f32, y2: f32) -> i32;
    fn GdipClosePathFigure(path: Path) -> i32;
    fn GdipFillPath(g: Graphics, brush: Brush, path: Path) -> i32;
    fn GdipDrawPath(g: Graphics, pen: Pen, path: Path) -> i32;
    fn GdipDeletePath(path: Path) -> i32;
    fn GdipDrawArc(
        g: Graphics,
        pen: Pen,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        start: f32,
        sweep: f32,
    ) -> i32;
    fn GdipFillRectangle(g: Graphics, brush: Brush, x: f32, y: f32, w: f32, h: f32) -> i32;
    fn GdipFillEllipse(g: Graphics, brush: Brush, x: f32, y: f32, w: f32, h: f32) -> i32;
    fn GdipSetClipRect(
        g: Graphics,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        combine: i32,
    ) -> i32;
    fn GdipResetClip(g: Graphics) -> i32;
    fn GdipSetClipPath(g: Graphics, path: Path, combine: i32) -> i32;
    fn GdipTranslateWorldTransform(g: Graphics, dx: f32, dy: f32, order: i32) -> i32;
    fn GdipResetWorldTransform(g: Graphics) -> i32;
    fn GdipCreateFontFamilyFromName(
        name: *const u16,
        collection: *mut c_void,
        family: *mut FontFamily,
    ) -> i32;
    fn GdipDeleteFontFamily(family: FontFamily) -> i32;
    fn GdipCreateFont(family: FontFamily, em: f32, style: i32, unit: i32, font: *mut Font) -> i32;
    fn GdipDeleteFont(font: Font) -> i32;
    fn GdipCreateStringFormat(format: i32, lang: i16, fmt: *mut StringFormat) -> i32;
    fn GdipDeleteStringFormat(fmt: StringFormat) -> i32;
    fn GdipSetStringFormatAlign(fmt: StringFormat, align: i32) -> i32;
    fn GdipSetStringFormatLineAlign(fmt: StringFormat, align: i32) -> i32;
    fn GdipSetStringFormatFlags(fmt: StringFormat, flags: i32) -> i32;
    fn GdipDrawString(
        g: Graphics,
        s: *const u16,
        len: i32,
        font: Font,
        rect: *const RectF,
        fmt: StringFormat,
        brush: Brush,
    ) -> i32;
    fn GdipMeasureString(
        g: Graphics,
        s: *const u16,
        len: i32,
        font: Font,
        rect: *const RectF,
        fmt: StringFormat,
        bounds: *mut RectF,
        chars: *mut i32,
        lines: *mut i32,
    ) -> i32;
}

static INIT: Once = Once::new();
static mut TOKEN: usize = 0;

fn init() {
    INIT.call_once(|| unsafe {
        let input = StartupInput {
            version: 1,
            callback: std::ptr::null_mut(),
            suppress_bg: 0,
            suppress_codecs: 0,
        };
        let mut token: usize = 0;
        GdiplusStartup(&mut token, &input, std::ptr::null_mut());
        TOKEN = token;
    });
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// 32 位预乘 alpha 画布；bits 可直接传入 UpdateLayeredWindow
pub struct Surface {
    pub w: i32,
    pub h: i32,
    buf: Vec<u32>,
    g: Graphics,
    bmp: Bitmap,
    /// 当前画布平移量（translate 累加，translate_reset 归零）。
    /// 直接写像素的绘制（抖动渐变）据此对齐 GDI+ 坐标系。
    ox: std::cell::Cell<f32>,
    oy: std::cell::Cell<f32>,
}

impl Surface {
    pub fn new(w: i32, h: i32) -> Option<Surface> {
        if w <= 0 || h <= 0 {
            return None;
        }
        init();
        let mut buf = vec![0u32; (w as usize) * (h as usize)];
        let mut bmp: Bitmap = std::ptr::null_mut();
        let status = unsafe {
            GdipCreateBitmapFromScan0(
                w,
                h,
                w * 4,
                PIXEL_FORMAT_32BPP_PARGB,
                buf.as_mut_ptr() as *mut u8,
                &mut bmp,
            )
        };
        if status != 0 || bmp.is_null() {
            return None;
        }
        let mut g: Graphics = std::ptr::null_mut();
        if unsafe { GdipGetImageGraphicsContext(bmp, &mut g) } != 0 || g.is_null() {
            unsafe {
                GdipDisposeImage(bmp);
            }
            return None;
        }
        unsafe {
            GdipSetSmoothingMode(g, SMOOTHING_HIGH_QUALITY);
            GdipSetTextRenderingHint(g, TEXT_HINT_ANTIALIAS);
            GdipSetPixelOffsetMode(g, PIXEL_OFFSET_HIGH_QUALITY);
            GdipSetCompositingQuality(g, 2);
        }
        Some(Surface {
            w,
            h,
            buf,
            g,
            bmp,
            ox: std::cell::Cell::new(0.0),
            oy: std::cell::Cell::new(0.0),
        })
    }

    pub fn bits_ptr(&self) -> *mut u8 {
        self.buf.as_ptr() as *mut u8
    }

    pub fn g(&self) -> Graphics {
        self.g
    }

    /// 整块清成全透明
    pub fn clear(&mut self) {
        self.buf.iter_mut().for_each(|p| *p = 0);
    }
}

impl Drop for Surface {
    fn drop(&mut self) {
        unsafe {
            GdipDeleteGraphics(self.g);
            GdipDisposeImage(self.bmp);
        }
    }
}

// ------------------------------------------------------------------ 颜色

/// 颜色值格式：0xAARRGGBB
pub fn rgba(r: u8, g: u8, b: u8, a: u8) -> u32 {
    ((a as u32) << 24) | ((r as u32) << 16) | ((g as u32) << 8) | b as u32
}

/// 在 0xAARRGGBB 上叠加白色或黑色，用于 hover 提亮
pub fn lighten(color: u32, amount: f32) -> u32 {
    let a = (color >> 24) & 0xFF;
    let r = (color >> 16) & 0xFF;
    let g = (color >> 8) & 0xFF;
    let b = color & 0xFF;
    let lift = |v: u32| {
        let f = v as f32 + (255.0 - v as f32) * amount;
        f.round().clamp(0.0, 255.0) as u32
    };
    (a << 24) | (lift(r) << 16) | (lift(g) << 8) | lift(b)
}

fn mix(a: u32, b: u32, t: f32) -> u32 {
    let ch = |shift: u32| {
        let av = ((a >> shift) & 0xFF) as f32;
        let bv = ((b >> shift) & 0xFF) as f32;
        ((av + (bv - av) * t).round() as u32) & 0xFF
    };
    (ch(24) << 24) | (ch(16) << 16) | (ch(8) << 8) | ch(0)
}

// ------------------------------------------------------------------ 图元

unsafe fn brush(color: u32) -> Option<Brush> {
    let mut b: Brush = std::ptr::null_mut();
    if GdipCreateSolidFill(color, &mut b) != 0 || b.is_null() {
        None
    } else {
        Some(b)
    }
}

unsafe fn pen(color: u32, width: f32) -> Option<Pen> {
    let mut p: Pen = std::ptr::null_mut();
    if GdipCreatePen1(color, width, UNIT_PIXEL, &mut p) != 0 || p.is_null() {
        None
    } else {
        GdipSetPenLineCap197819(p, LINE_CAP_ROUND, LINE_CAP_ROUND, 0);
        Some(p)
    }
}

unsafe fn round_path(x: f32, y: f32, w: f32, h: f32, r: f32) -> Option<Path> {
    let mut p: Path = std::ptr::null_mut();
    if GdipCreatePath(FILL_MODE_WINDING, &mut p) != 0 || p.is_null() {
        return None;
    }
    let r = r.min(w / 2.0).min(h / 2.0).max(0.0);
    if r <= 0.5 {
        GdipAddPathLine(p, x, y, x + w, y);
        GdipAddPathLine(p, x + w, y, x + w, y + h);
        GdipAddPathLine(p, x + w, y + h, x, y + h);
        GdipAddPathLine(p, x, y + h, x, y);
    } else {
        let d = r * 2.0;
        GdipAddPathArc(p, x, y, d, d, 180.0, 90.0);
        GdipAddPathArc(p, x + w - d, y, d, d, 270.0, 90.0);
        GdipAddPathArc(p, x + w - d, y + h - d, d, d, 0.0, 90.0);
        GdipAddPathArc(p, x, y + h - d, d, d, 90.0, 90.0);
    }
    GdipClosePathFigure(p);
    Some(p)
}

pub fn fill_rect(s: &Surface, x: f32, y: f32, w: f32, h: f32, color: u32) {
    unsafe {
        if let Some(b) = brush(color) {
            GdipFillRectangle(s.g, b, x, y, w, h);
            GdipDeleteBrush(b);
        }
    }
}

pub fn fill_round(s: &Surface, x: f32, y: f32, w: f32, h: f32, r: f32, color: u32) {
    unsafe {
        let (Some(p), Some(b)) = (round_path(x, y, w, h, r), brush(color)) else {
            return;
        };
        GdipFillPath(s.g, b, p);
        GdipDeleteBrush(b);
        GdipDeletePath(p);
    }
}

/// 竖向渐变（自上而下），裁剪至圆角内
pub fn fill_round_vgrad(
    s: &Surface,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    r: f32,
    top: u32,
    bottom: u32,
) {
    unsafe {
        let Some(p) = round_path(x, y, w, h, r) else {
            return;
        };
        GdipSetClipPath(s.g, p, COMBINE_INTERSECT);
        let Some(b) = brush(top) else {
            GdipResetClip(s.g);
            GdipDeletePath(p);
            return;
        };
        let steps = h.max(1.0).round() as i32;
        let mut last = top;
        // 逐行填充：行数即像素高度，精度足够，较调整 LineBrush 角度更可靠
        for i in 0..steps {
            let t = if steps <= 1 {
                0.0
            } else {
                i as f32 / (steps - 1) as f32
            };
            let c = mix(top, bottom, t);
            if c != last {
                GdipSetSolidFillColor(b, c);
                last = c;
            }
            GdipFillRectangle(s.g, b, x, y + i as f32, w, 1.0);
        }
        GdipDeleteBrush(b);
        GdipResetClip(s.g);
        GdipDeletePath(p);
    }
}

/// 8x8 Bayer 阈值矩阵，用于将渐变的取整误差摊铺为细网点
const BAYER8: [[u8; 8]; 8] = [
    [0, 32, 8, 40, 2, 34, 10, 42],
    [48, 16, 56, 24, 50, 18, 58, 26],
    [12, 44, 4, 36, 14, 46, 6, 38],
    [60, 28, 52, 20, 62, 30, 54, 22],
    [3, 35, 11, 43, 1, 33, 9, 41],
    [51, 19, 59, 27, 49, 17, 57, 25],
    [15, 47, 7, 39, 13, 45, 5, 37],
    [63, 31, 55, 23, 61, 29, 53, 21],
];

fn grad_rgb(stops: &[(f32, u32)], t: f32) -> (f32, f32, f32) {
    let rgb = |c: u32| {
        (
            ((c >> 16) & 0xFF) as f32,
            ((c >> 8) & 0xFF) as f32,
            (c & 0xFF) as f32,
        )
    };
    if t <= stops[0].0 {
        return rgb(stops[0].1);
    }
    for i in 1..stops.len() {
        let (t1, c1) = stops[i];
        if t <= t1 {
            let (t0, c0) = stops[i - 1];
            let k = ((t - t0) / (t1 - t0).max(1e-6)).clamp(0.0, 1.0);
            let a = rgb(c0);
            let b = rgb(c1);
            return (
                a.0 + (b.0 - a.0) * k,
                a.1 + (b.1 - a.1) * k,
                a.2 + (b.2 - a.2) * k,
            );
        }
    }
    rgb(stops[stops.len() - 1].1)
}

/// 竖向多段渐变（带抖动），圆角抗锯齿，直接写入像素缓冲区。
///
/// 上述 fill_round_vgrad 为逐行纯色填充：8 位色深下多数相邻行颜色相同，
/// 跨越台阶时整行跳变（叠加两层可跳 3~4 个色阶），大卡片上形成横向条纹。
/// 此处按 Bayer 矩阵逐像素决定是否进位，使过渡呈连续效果。
///
/// stops 形如 [(0.0, 顶部色), (0.55, 中间色), (1.0, 底部色)]，色值为 0xAARRGGBB。
/// 自动计入当前画布平移（Painter 的 DPI 偏移）。
#[allow(clippy::too_many_arguments)]
pub fn fill_round_vgrad_dither(
    s: &Surface,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    r: f32,
    stops: &[(f32, u32)],
) {
    if stops.is_empty() || w <= 0.0 || h <= 0.0 {
        return;
    }
    let (ox, oy) = (s.ox.get(), s.oy.get());
    let (x, y) = (x + ox, y + oy);
    let r = r.min(w / 2.0).min(h / 2.0).max(0.0);
    let (hw, hh) = (w / 2.0, h / 2.0);
    let (ccx, ccy) = (x + hw, y + hh);
    let px0 = (x - 1.0).floor().max(0.0) as i32;
    let px1 = ((x + w + 1.0).ceil() as i32).min(s.w);
    let py0 = (y - 1.0).floor().max(0.0) as i32;
    let py1 = ((y + h + 1.0).ceil() as i32).min(s.h);
    if px1 <= px0 || py1 <= py0 {
        return;
    }
    let stride = s.w as usize;
    let bits = s.bits_ptr() as *mut u32;
    for py in py0..py1 {
        for px in px0..px1 {
            let fx = px as f32 + 0.5;
            let fy = py as f32 + 0.5;
            // 圆角矩形有符号距离场：内部为负值
            let qx = (fx - ccx).abs() - hw + r;
            let qy = (fy - ccy).abs() - hh + r;
            let outside = if qx > 0.0 && qy > 0.0 {
                (qx * qx + qy * qy).sqrt()
            } else {
                qx.max(qy).max(0.0)
            };
            let cov = (0.5 - (outside - r)).clamp(0.0, 1.0);
            if cov <= 0.0 {
                continue;
            }
            let t = ((fy - y) / h).clamp(0.0, 1.0);
            let (cr, cg, cb) = grad_rgb(stops, t);
            let th = BAYER8[(py as usize) & 7][(px as usize) & 7] as f32 / 63.0;
            let dith = |v: f32| -> u32 {
                let base = v.floor();
                let lift = if v - base > th { 1.0 } else { 0.0 };
                (base + lift).clamp(0.0, 255.0) as u32
            };
            let (sr, sg, sb) = (dith(cr), dith(cg), dith(cb));
            let idx = py as usize * stride + px as usize;
            let dst = unsafe { *bits.add(idx) };
            let out = if cov >= 0.999 {
                (0xFF << 24) | (sr << 16) | (sg << 8) | sb
            } else {
                // 边缘处理：按覆盖率将预乘色叠加到已有像素
                let sa = (cov * 255.0).round() as u32;
                let inv = 255 - sa;
                let da = (dst >> 24) & 0xFF;
                let dr = (dst >> 16) & 0xFF;
                let dg = (dst >> 8) & 0xFF;
                let db = dst & 0xFF;
                let oa = sa + da * inv / 255;
                let or = sr * sa / 255 + dr * inv / 255;
                let og = sg * sa / 255 + dg * inv / 255;
                let ob = sb * sa / 255 + db * inv / 255;
                ((oa.min(255)) << 24) | (or.min(255) << 16) | (og.min(255) << 8) | ob.min(255)
            };
            unsafe {
                *bits.add(idx) = out;
            }
        }
    }
}

pub fn stroke_round(s: &Surface, x: f32, y: f32, w: f32, h: f32, r: f32, width: f32, color: u32) {
    unsafe {
        let (Some(p), Some(pe)) = (round_path(x, y, w, h, r), pen(color, width)) else {
            return;
        };
        GdipDrawPath(s.g, pe, p);
        GdipDeletePen(pe);
        GdipDeletePath(p);
    }
}

pub fn fill_circle(s: &Surface, cx: f32, cy: f32, rad: f32, color: u32) {
    unsafe {
        if let Some(b) = brush(color) {
            GdipFillEllipse(s.g, b, cx - rad, cy - rad, rad * 2.0, rad * 2.0);
            GdipDeleteBrush(b);
        }
    }
}

pub fn stroke_circle(s: &Surface, cx: f32, cy: f32, rad: f32, width: f32, color: u32, alpha: u8) {
    unsafe {
        let c = (color & 0x00FF_FFFF) | ((alpha as u32) << 24);
        if let Some(pe) = pen(c, width) {
            let mut p: Path = std::ptr::null_mut();
            if GdipCreatePath(FILL_MODE_WINDING, &mut p) == 0 && !p.is_null() {
                GdipAddPathArc(
                    p,
                    cx - rad,
                    cy - rad,
                    rad * 2.0,
                    rad * 2.0,
                    0.0,
                    359.99,
                );
                GdipDrawPath(s.g, pe, p);
                GdipDeletePath(p);
            }
            GdipDeletePen(pe);
        }
    }
}

/// 圆弧（角度以三点钟方向为 0°，顺时针为正；自 12 点起算时传 -90）
pub fn arc(s: &Surface, cx: f32, cy: f32, rad: f32, width: f32, color: u32, start: f32, sweep: f32) {
    unsafe {
        if sweep.abs() < 0.01 {
            return;
        }
        if let Some(pe) = pen(color, width) {
            GdipDrawArc(
                s.g,
                pe,
                cx - rad,
                cy - rad,
                rad * 2.0,
                rad * 2.0,
                start,
                sweep,
            );
            GdipDeletePen(pe);
        }
    }
}

pub fn line(s: &Surface, x1: f32, y1: f32, x2: f32, y2: f32, width: f32, color: u32) {
    unsafe {
        let Some(pe) = pen(color, width) else {
            return;
        };
        let mut p: Path = std::ptr::null_mut();
        if GdipCreatePath(FILL_MODE_WINDING, &mut p) == 0 && !p.is_null() {
            GdipAddPathLine(p, x1, y1, x2, y2);
            GdipDrawPath(s.g, pe, p);
            GdipDeletePath(p);
        }
        GdipDeletePen(pe);
    }
}

/// 多段折线，用于对勾、箭头等小图标
pub fn polyline(s: &Surface, pts: &[(f32, f32)], width: f32, color: u32) {
    if pts.len() < 2 {
        return;
    }
    unsafe {
        let Some(pe) = pen(color, width) else {
            return;
        };
        let mut p: Path = std::ptr::null_mut();
        if GdipCreatePath(FILL_MODE_WINDING, &mut p) == 0 && !p.is_null() {
            GdipAddPathLine(p, pts[0].0, pts[0].1, pts[1].0, pts[1].1);
            for w in pts.windows(2).skip(1) {
                GdipAddPathLine(p, w[0].0, w[0].1, w[1].0, w[1].1);
            }
            GdipDrawPath(s.g, pe, p);
            GdipDeletePath(p);
        }
        GdipDeletePen(pe);
    }
}

pub fn clip_rect(s: &Surface, x: f32, y: f32, w: f32, h: f32) {
    unsafe {
        GdipSetClipRect(s.g, x, y, w, h, COMBINE_INTERSECT);
    }
}

pub fn clip_reset(s: &Surface) {
    unsafe {
        GdipResetClip(s.g);
    }
}

/// 整体位移（画布预留阴影边距，内容按 padding 平移绘制）
pub fn translate(s: &Surface, dx: f32, dy: f32) {
    unsafe {
        GdipTranslateWorldTransform(s.g, dx, dy, 0);
    }
    s.ox.set(s.ox.get() + dx);
    s.oy.set(s.oy.get() + dy);
}

pub fn translate_reset(s: &Surface) {
    unsafe {
        GdipResetWorldTransform(s.g);
    }
    s.ox.set(0.0);
    s.oy.set(0.0);
}

// ------------------------------------------------------------------ 文字

pub const FAMILY_UI: &str = "Microsoft YaHei UI";
pub const FAMILY_DIGIT: &str = "Bahnschrift";
pub const FAMILY_MONO: &str = "Consolas";

/// 常规字重的加厚开关：浅色主题下深字压白底会显"发虚"，叠一层半像素错位的同一行字
/// 等效 500 字重。加粗文本本身够厚，不参与，避免糊成一片。
static WEIGHT_BOOST: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn set_weight_boost(on: bool) {
    WEIGHT_BOOST.store(on, std::sync::atomic::Ordering::Relaxed);
}

fn weight_boost() -> bool {
    WEIGHT_BOOST.load(std::sync::atomic::Ordering::Relaxed)
}

fn make_font(family: &str, px: f32, bold: bool) -> Option<Font> {    unsafe {
        let name = wide(family);
        let mut fam: FontFamily = std::ptr::null_mut();
        if GdipCreateFontFamilyFromName(name.as_ptr(), std::ptr::null_mut(), &mut fam) != 0
            || fam.is_null()
        {
            return None;
        }
        let mut f: Font = std::ptr::null_mut();
        let style = if bold { FONT_STYLE_BOLD } else { FONT_STYLE_REGULAR };
        let ok = GdipCreateFont(fam, px, style, UNIT_PIXEL, &mut f);
        GdipDeleteFontFamily(fam);
        if ok != 0 || f.is_null() {
            None
        } else {
            Some(f)
        }
    }
}

fn make_format(align: i32, no_wrap: bool) -> Option<StringFormat> {
    make_format_ex(align, 0, no_wrap)
}

/// line_align：0 表示贴近盒子顶部绘制，1 表示在盒内竖直居中。
/// 图标按中心对齐、文字按盒子顶部对齐的菜单行须使用 1 方可对齐。
fn make_format_ex(align: i32, line_align: i32, no_wrap: bool) -> Option<StringFormat> {
    unsafe {
        let mut f: StringFormat = std::ptr::null_mut();
        if GdipCreateStringFormat(0, 0, &mut f) != 0 || f.is_null() {
            return None;
        }
        GdipSetStringFormatAlign(f, align);
        GdipSetStringFormatLineAlign(f, line_align);
        let mut flags = FLAG_NO_CLIP;
        if no_wrap {
            flags |= FLAG_NO_WRAP;
        }
        GdipSetStringFormatFlags(f, flags);
        Some(f)
    }
}

/// 在 (x, y, w) 横条内绘制一行文字；h 仅用于排版高度
#[allow(clippy::too_many_arguments)]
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
    text_family(s, FAMILY_UI, content, x, y, w, h, px, color, bold, align);
}

#[allow(clippy::too_many_arguments)]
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
    draw_line(s, family, content, x, y, w, h, px, color, bold, align, false);
}

/// 在整个盒子内竖直居中绘制一行文字。图标按中心对齐的菜单行须使用该函数，
/// 否则文字按盒子顶部计算，将高于图标 2~3px，呈现文字偏上的效果。
///
/// GDI+ 的 LineAlign=Center 居中的是行高盒子（ascent + descent + 行距），汉字墨迹
/// 位于盒子偏上位置，实测仍差 1.5px（13px 字号）。此处补偿一个与字号成正比的
/// 视觉修正量，使墨迹中心对齐盒子中心（已用像素测量验证）。
#[allow(clippy::too_many_arguments)]
pub fn text_vcenter(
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
    const OPTICAL_SHIFT: f32 = 0.115;
    draw_line(
        s,
        FAMILY_UI,
        content,
        x,
        y + px * OPTICAL_SHIFT,
        w,
        h,
        px,
        color,
        bold,
        align,
        true,
    );
}

#[allow(clippy::too_many_arguments)]
fn draw_line(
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
    line_center: bool,
) {
    unsafe {
        let (Some(font), Some(fmt), Some(b)) = (
            make_font(family, px, bold),
            make_format_ex(align, if line_center { 1 } else { 0 }, true),
            brush(color),
        ) else {
            return;
        };
        let code: Vec<u16> = content.encode_utf16().collect();
        let rect = RectF::new(x, y, w, h);
        GdipDrawString(
            s.g,
            code.as_ptr(),
            code.len() as i32,
            font,
            &rect,
            fmt,
            b,
        );
        if !bold && weight_boost() {
            // 只补一层很淡的错位笔迹：够压掉白底上的"发虚"，又不会看出重影
            let off = (px * 0.026).clamp(0.24, 0.38);
            let a = ((color >> 24) & 0xFF) as f32 * 0.82;
            let soft = (color & 0x00FF_FFFF) | ((a as u32) << 24);
            if let Some(b2) = brush(soft) {
                let thick = RectF::new(x + off, y, w, h);
                GdipDrawString(
                    s.g,
                    code.as_ptr(),
                    code.len() as i32,
                    font,
                    &thick,
                    fmt,
                    b2,
                );
                GdipDeleteBrush(b2);
            }
        }
        GdipDeleteBrush(b);
        GdipDeleteStringFormat(fmt);
        GdipDeleteFont(font);
    }
}

/// 字距加宽的一行文字，用于密钥等需逐位辨认的场景
#[allow(clippy::too_many_arguments)]
pub fn text_tracked(
    s: &Surface,
    family: &str,
    content: &str,
    x: f32,
    y: f32,
    w: f32,
    px: f32,
    color: u32,
    bold: bool,
    tracking: f32,
) -> f32 {
    if content.is_empty() {
        return 0.0;
    }
    let n = content.chars().count() as f32;
    // 逐字符单独测量偏大（GDI+ 单字符布局框会多量一段），整串测量更准。
    // 故以整串宽度除以字符数作为字距步进，等宽字体（密钥、倒计时）足够准确。
    let cw = measure(s, family, content, px, bold).0 / n;
    let total = cw * n + tracking * (n - 1.0);
    let mut cx = x + (w - total) / 2.0;
    let mut buf = [0u8; 4];
    for ch in content.chars() {
        text_family(
            s,
            family,
            ch.encode_utf8(&mut buf),
            cx,
            y,
            cw + 4.0,
            px * 1.6,
            px,
            color,
            bold,
            ALIGN_NEAR,
        );
        cx += cw + tracking;
    }
    total
}

/// 量一行文字的宽高
pub fn measure(s: &Surface, family: &str, content: &str, px: f32, bold: bool) -> (f32, f32) {
    unsafe {
        let (Some(font), Some(fmt)) = (make_font(family, px, bold), make_format(ALIGN_NEAR, true))
        else {
            return (0.0, px);
        };
        let code: Vec<u16> = content.encode_utf16().collect();
        let layout = RectF::new(0.0, 0.0, 4000.0, px * 3.0);
        let mut bounds = RectF::default();
        let mut chars = 0i32;
        let mut lines = 0i32;
        let st = GdipMeasureString(
            s.g,
            code.as_ptr(),
            code.len() as i32,
            font,
            &layout,
            fmt,
            &mut bounds,
            &mut chars,
            &mut lines,
        );
        GdipDeleteStringFormat(fmt);
        GdipDeleteFont(font);
        if st != 0 {
            return (0.0, px);
        }
        (bounds.w, bounds.h)
    }
}

pub const ALIGN_LEFT: i32 = ALIGN_NEAR;
pub const ALIGN_MIDDLE: i32 = ALIGN_CENTER;
pub const ALIGN_RIGHT: i32 = ALIGN_FAR;

#[cfg(test)]
mod tracked_tests {
    use super::*;

    /// 8 位数字一行的密钥须位于给定宽度正中。
    /// 曾按单字符测量宽度（GDI+ 单字结果偏大），导致整串右移。
    #[test]
    fn tracked_line_is_horizontally_centered() {
        let s = Surface::new(404, 200).expect("surface");
        let total = text_tracked(
            &s,
            FAMILY_MONO,
            "49610520",
            24.0,
            20.0,
            356.0,
            32.0,
            0xFF22_D3EE,
            true,
            3.0,
        );
        let ptr = s.bits_ptr() as *const u32;
        let (mut x0, mut x1) = (9999i32, -1i32);
        for y in 0..200usize {
            for x in 0..404usize {
                let p = unsafe { *ptr.add(y * 404 + x) };
                let (r, g, b) = ((p >> 16) & 0xFF, (p >> 8) & 0xFF, p & 0xFF);
                if b > 170 && g > 150 && r < 120 {
                    if (x as i32) < x0 {
                        x0 = x as i32;
                    }
                    if (x as i32) > x1 {
                        x1 = x as i32;
                    }
                }
            }
        }
        assert!(x1 > x0, "没画出字来");
        let ink_center = (x0 + x1) as f32 / 2.0;
        let want = 24.0 + 356.0 / 2.0;
        assert!(
            (ink_center - want).abs() <= 4.0,
            "密钥跑偏了：字面中心 {ink_center}，目标 {want}，总宽 {total}，包围盒 {x0}..{x1}"
        );
    }
}


#[cfg(test)]
mod dither_tests {
    use super::*;

    /// 直接写像素的渐变须随画布平移，否则卡片底整体偏移至左上角。
    #[test]
    fn dithered_fill_follows_translate() {
        let s = Surface::new(100, 100).expect("surface");
        translate(&s, 20.0, 20.0);
        fill_round_vgrad_dither(
            &s,
            0.0,
            0.0,
            40.0,
            40.0,
            8.0,
            &[(0.0, 0xFF20_3040), (1.0, 0xFF10_1820)],
        );
        let ptr = s.bits_ptr() as *const u32;
        let at = |x: usize, y: usize| unsafe { *ptr.add(y * 100 + x) };
        assert_eq!(at(5, 5) >> 24, 0, "左上角应该还是透明的");
        assert_eq!(at(40, 40) >> 24, 0xFF, "内容区应该被填满");
        assert_eq!(at(45, 45) >> 24, 0xFF, "中间应该被填满");
        assert_eq!(at(75, 75) >> 24, 0, "超出卡片应该还是透明的");
    }
}
