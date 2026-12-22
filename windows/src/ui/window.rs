//! 自绘窗口底座：分层窗口（WS_EX_LAYERED 与 UpdateLayeredWindow），
//! 内容全部由 gdiplus 绘制进 32 位预乘 alpha 缓冲区，故可实现真圆角、真阴影、
//! 半透明卡片，而非系统标准矩形窗口。
//!
//! 各界面实现 Screen：自行决定尺寸、绘制内容、可点区域及点击行为。
//! 本模块仅负责窗口、消息循环、命中测试、DPI 缩放、鼠标指针与关闭返回值。

#![allow(non_snake_case)]

use std::ffi::c_void;

use crate::ui::gdiplus::{self as gp, RectF, Surface};
use crate::winapi::{wide, HANDLE, LPCWSTR, LPVOID, MSG};

type HWND = HANDLE;
type HDC = HANDLE;
type WNDPROC = Option<unsafe extern "system" fn(HWND, u32, usize, isize) -> isize>;

const WS_POPUP: u32 = 0x8000_0000;
const WS_EX_LAYERED: u32 = 0x0008_0000;
const WS_EX_TOOLWINDOW: u32 = 0x0000_0080;
const WS_EX_TOPMOST: u32 = 0x0000_0008;
const WS_EX_NOACTIVATE: u32 = 0x0800_0000;

const WM_DESTROY: u32 = 0x0002;
const WM_ACTIVATE: u32 = 0x0006;
const WM_CANCELMODE: u32 = 0x001F;
const WM_CLOSE: u32 = 0x0010;
const WM_ERASEBKGND: u32 = 0x0014;
const WM_SETCURSOR: u32 = 0x0020;
const WM_MOUSEMOVE: u32 = 0x0200;
const WM_LBUTTONDOWN: u32 = 0x0201;
const WM_LBUTTONUP: u32 = 0x0202;
const WM_MOUSEWHEEL: u32 = 0x020A;
const WM_KEYDOWN: u32 = 0x0100;
const WM_TIMER: u32 = 0x0113;

const VK_ESCAPE: usize = 0x1B;

const SW_SHOW: i32 = 5;
const SW_HIDE: i32 = 0;
const SWP_NOSIZE: u32 = 0x0001;
const SWP_NOZORDER: u32 = 0x0004;
const SWP_NOACTIVATE: u32 = 0x0010;
const ULW_ALPHA: u32 = 0x0000_0002;
const AC_SRC_ALPHA: u8 = 1;
const SPI_GETWORKAREA: u32 = 0x0030;
const MONITOR_DEFAULTTONEAREST: u32 = 2;
const DIB_RGB_COLORS: u32 = 0;
const IDC_HAND: LPCWSTR = 32649 as LPCWSTR;
const IDC_ARROW: LPCWSTR = 32512 as LPCWSTR;
const IDC_SIZEALL: LPCWSTR = 32646 as LPCWSTR;
const GWLP_USERDATA: i32 = -21;

#[repr(C)]
struct WNDCLASSW {
    style: u32,
    lpfnWndProc: WNDPROC,
    cbClsExtra: i32,
    cbWndExtra: i32,
    hInstance: HANDLE,
    hIcon: HANDLE,
    hCursor: HANDLE,
    hbrBackground: HANDLE,
    lpszMenuName: LPCWSTR,
    lpszClassName: LPCWSTR,
}

#[repr(C)]
#[derive(Default, Clone, Copy)]
struct RECT {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
}

#[repr(C)]
#[derive(Default, Clone, Copy)]
struct POINT {
    x: i32,
    y: i32,
}

#[repr(C)]
#[derive(Default, Clone, Copy)]
struct SIZE {
    cx: i32,
    cy: i32,
}

#[repr(C)]
#[derive(Default, Clone, Copy)]
struct BLENDFUNCTION {
    op: u8,
    flags: u8,
    alpha: u8,
    format: u8,
}

#[repr(C)]
struct MONITORINFO {
    cb_size: u32,
    rc_monitor: RECT,
    rc_work: RECT,
    flags: u32,
}

#[repr(C)]
struct BITMAPINFOHEADER {
    size: u32,
    width: i32,
    height: i32,
    planes: u16,
    bit_count: u16,
    compression: u32,
    size_image: u32,
    x_pels: i32,
    y_pels: i32,
    clr_used: u32,
    clr_important: u32,
}

#[repr(C)]
struct BITMAPINFO {
    header: BITMAPINFOHEADER,
    colors: [u32; 3],
}

#[link(name = "user32")]
extern "system" {
    fn RegisterClassW(class: *const WNDCLASSW) -> u16;
    fn CreateWindowExW(
        ex: u32,
        class: LPCWSTR,
        name: LPCWSTR,
        style: u32,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        parent: HWND,
        menu: HANDLE,
        instance: HANDLE,
        param: LPVOID,
    ) -> HWND;
    fn DefWindowProcW(hwnd: HWND, msg: u32, wp: usize, lp: isize) -> isize;
    fn GetMessageW(msg: *mut MSG, hwnd: HWND, min: u32, max: u32) -> i32;
    fn TranslateMessage(msg: *const MSG) -> i32;
    fn DispatchMessageW(msg: *const MSG) -> isize;
    fn DestroyWindow(hwnd: HWND) -> i32;
    fn ShowWindow(hwnd: HWND, cmd: i32) -> i32;
    fn SetForegroundWindow(hwnd: HWND) -> i32;
    fn SetFocus(hwnd: HWND) -> HWND;
    fn SetTimer(hwnd: HWND, id: usize, ms: u32, proc: LPVOID) -> usize;
    fn IsWindow(hwnd: HWND) -> i32;
    fn SetCapture(hwnd: HWND) -> HWND;
    fn ReleaseCapture() -> i32;
    fn GetCursorPos(p: *mut POINT) -> i32;
    fn SetCursor(cur: HANDLE) -> HANDLE;
    fn GetCapture() -> HWND;
    fn LoadCursorW(instance: HANDLE, name: LPCWSTR) -> HANDLE;
    fn GetDpiForSystem() -> u32;
    fn GetSystemMetrics(index: i32) -> i32;
    fn MonitorFromPoint(p: POINT, flags: u32) -> HANDLE;
    fn GetMonitorInfoW(monitor: HANDLE, info: *mut MONITORINFO) -> i32;
    fn SystemParametersInfoW(action: u32, param: u32, data: *mut c_void, flags: u32) -> i32;
    fn UpdateLayeredWindow(
        hwnd: HWND,
        dst: HDC,
        dst_pt: *const POINT,
        size: *const SIZE,
        src: HDC,
        src_pt: *const POINT,
        key: u32,
        blend: *const BLENDFUNCTION,
        flags: u32,
    ) -> i32;
    fn GetDC(hwnd: HWND) -> HDC;
    fn ReleaseDC(hwnd: HWND, hdc: HDC) -> i32;
    fn SetWindowLongPtrW(hwnd: HWND, index: i32, value: isize) -> isize;
    fn GetWindowLongPtrW(hwnd: HWND, index: i32) -> isize;
    fn GetWindowRect(hwnd: HWND, r: *mut RECT) -> i32;
    fn SetWindowPos(
        hwnd: HWND,
        after: HWND,
        x: i32,
        y: i32,
        cx: i32,
        cy: i32,
        flags: u32,
    ) -> i32;
    fn GetModuleHandleW(name: LPCWSTR) -> HANDLE;
    fn SetProcessDpiAwarenessContext(ctx: isize) -> i32;
}

#[link(name = "gdi32")]
extern "system" {
    fn CreateCompatibleDC(hdc: HDC) -> HDC;
    fn DeleteDC(hdc: HDC) -> i32;
    fn CreateDIBSection(
        hdc: HDC,
        info: *const BITMAPINFO,
        usage: u32,
        bits: *mut *mut c_void,
        section: HANDLE,
        offset: u32,
    ) -> HANDLE;
    fn SelectObject(hdc: HDC, obj: HANDLE) -> HANDLE;
    fn DeleteObject(obj: HANDLE) -> i32;
}

/// 一次交互的结果
pub enum Act {
    None,
    Redraw,
    /// 隐藏窗口但不结束：计时与进程照常，之后可再用 [`Act::Show`] 顶回来
    Hide,
    /// 重新显示被隐藏的窗口
    Show,
    Close(i32),
}

/// 界面接口：仅负责绘制与响应，窗口细节由本模块处理
pub trait Screen {
    /// 内容区尺寸（逻辑像素，未乘缩放）
    fn size(&self) -> (f32, f32);
    fn paint(&mut self, s: &Surface, scale: f32);
    /// 可点区域 (id, rect)，坐标为内容坐标系
    fn hits(&self, scale: f32) -> Vec<(i32, RectF)>;
    fn hover(&mut self, _id: i32) {}
    fn click(&mut self, _id: i32) -> Act {
        Act::None
    }
    fn tick(&mut self) -> Act {
        Act::None
    }
    fn key(&mut self, _vk: usize) -> Act {
        Act::None
    }
    /// 鼠标滚轮事件：delta 为正表示向上
    fn wheel(&mut self, _delta: i32) -> Act {
        Act::None
    }
    /// 点击卡片外部，仅菜单使用
    fn outside(&mut self) -> Act {
        Act::None
    }
    /// 未命中任何区域时的鼠标移动，如面板滚动
    fn moved(&mut self, _x: f32, _y: f32) -> Act {
        Act::None
    }
    /// Esc、叉号或关闭窗口时返回的退出码
    fn close_code(&self) -> i32 {
        0
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum Anchor {
    /// 屏幕居中（依鼠标所在显示器的工作区）
    Center,
    /// 贴近鼠标右下角对齐，用于托盘菜单
    Cursor,
}

pub struct Options {
    pub anchor: Anchor,
    pub topmost: bool,
    /// 点击卡片外部即关闭，用于菜单
    pub dismiss_outside: bool,
    /// 显示时自身激活，用于需键盘操作的界面
    pub focus: bool,
    /// 定时回调间隔（毫秒），驱动重绘与动画；v1.28 起可调，安装向导用 60 ms
    pub tick_ms: u32,
}

impl Default for Options {
    fn default() -> Self {
        Options {
            anchor: Anchor::Center,
            topmost: true,
            dismiss_outside: false,
            focus: true,
            tick_ms: 1000,
        }
    }
}

pub fn init_dpi() {
    unsafe {
        // PER_MONITOR_AWARE_V2 = -4
        SetProcessDpiAwarenessContext(-4);
    }
}

pub fn scale() -> f32 {
    unsafe {
        let dpi = GetDpiForSystem();
        if dpi == 0 {
            1.0
        } else {
            dpi as f32 / 96.0
        }
    }
}

fn class_name() -> Vec<u16> {
    wide("NudgeCardWnd")
}

static mut CLASS_READY: bool = false;

unsafe fn ensure_class() {
    if CLASS_READY {
        return;
    }
    let instance = GetModuleHandleW(std::ptr::null());
    let cursor = LoadCursorW(std::ptr::null_mut(), IDC_ARROW);
    let name = class_name();
    let wc = WNDCLASSW {
        style: 0,
        lpfnWndProc: Some(wnd_proc),
        cbClsExtra: 0,
        cbWndExtra: 0,
        hInstance: instance,
        hIcon: std::ptr::null_mut(),
        hCursor: cursor,
        hbrBackground: std::ptr::null_mut(),
        lpszMenuName: std::ptr::null(),
        lpszClassName: name.as_ptr(),
    };
    RegisterClassW(&wc);
    CLASS_READY = true;
}

struct Frame {
    hwnd: HWND,
    screen: Box<dyn Screen>,
    scale: f32,
    pad: i32,
    content: (f32, f32),
    hover: i32,
    dismiss: bool,
    close_code: i32,
    /// 拖拽状态：按下时的鼠标屏幕坐标与当时的窗口左上角
    drag: bool,
    grab: POINT,
    origin: (i32, i32),
}

impl Frame {
    fn redraw(&mut self) {
        let s = self.scale;
        let (cw, ch) = self.content;
        let w = (cw * s).round() as i32 + self.pad * 2;
        let h = (ch * s).round() as i32 + self.pad * 2;
        let mut surf = match Surface::new(w, h) {
            Some(v) => v,
            None => return,
        };
        let pad = self.pad as f32;
        draw_shadow(&surf, pad, cw * s, ch * s, 18.0 * s, s);
        gp::translate(&surf, pad, pad);
        self.screen.paint(&mut surf, s);
        gp::translate_reset(&surf);
        unsafe {
            present(self.hwnd, &surf);
        }
    }

    fn hit_at(&self, x: f32, y: f32) -> i32 {
        for (id, r) in self.screen.hits(self.scale) {
            if r.contains(x, y) {
                return id;
            }
        }
        0
    }

    fn apply(&mut self, act: Act) {
        match act {
            Act::None => {}
            Act::Redraw => self.redraw(),
            Act::Hide => unsafe {
                ShowWindow(self.hwnd, SW_HIDE);
            },
            Act::Show => unsafe {
                ShowWindow(self.hwnd, SW_SHOW);
                self.redraw();
            },
            Act::Close(code) => unsafe {
                self.close_code = code;
                DestroyWindow(self.hwnd);
            },
        }
    }
}

/// 卡片下方柔和阴影：多层同心半透明圆角
fn draw_shadow(s: &Surface, pad: f32, w: f32, h: f32, radius: f32, scale: f32) {
    let steps = (pad * 0.85) as i32;
    if steps <= 0 {
        return;
    }
    for i in (0..steps).rev() {
        let grow = i as f32 + 1.0;
        let alpha = ((10.0 * (1.0 - i as f32 / steps as f32)) * 2.6) as u8;
        gp::fill_round(
            s,
            pad - grow + 1.0,
            pad - grow + 4.0 * scale,
            w + (grow - 1.0) * 2.0,
            h + (grow - 1.0) * 2.0,
            radius + grow,
            gp::rgba(0, 0, 0, alpha.min(44)),
        );
    }
}

unsafe fn present(hwnd: HWND, surf: &Surface) {
    let screen_dc = GetDC(std::ptr::null_mut());
    let mem = CreateCompatibleDC(screen_dc);
    let mut info: BITMAPINFO = std::mem::zeroed();
    info.header.size = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
    info.header.width = surf.w;
    info.header.height = -surf.h; // 自上而下
    info.header.planes = 1;
    info.header.bit_count = 32;
    let mut bits: *mut c_void = std::ptr::null_mut();
    let dib = CreateDIBSection(mem, &info, DIB_RGB_COLORS, &mut bits, std::ptr::null_mut(), 0);
    if dib.is_null() || bits.is_null() {
        DeleteDC(mem);
        ReleaseDC(std::ptr::null_mut(), screen_dc);
        return;
    }
    std::ptr::copy_nonoverlapping(
        surf.bits_ptr(),
        bits as *mut u8,
        (surf.w as usize) * (surf.h as usize) * 4,
    );
    let old = SelectObject(mem, dib);
    let size = SIZE {
        cx: surf.w,
        cy: surf.h,
    };
    let src = POINT::default();
    let blend = BLENDFUNCTION {
        op: 0,
        flags: 0,
        alpha: 255,
        format: AC_SRC_ALPHA,
    };
    UpdateLayeredWindow(
        hwnd,
        screen_dc,
        std::ptr::null(),
        &size,
        mem,
        &src,
        0,
        &blend,
        ULW_ALPHA,
    );
    SelectObject(mem, old);
    DeleteObject(dib);
    DeleteDC(mem);
    ReleaseDC(std::ptr::null_mut(), screen_dc);
}

unsafe fn frame_mut(hwnd: HWND) -> Option<&'static mut Frame> {
    let p = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut Frame;
    p.as_mut()
}

unsafe extern "system" fn wnd_proc(hwnd: HWND, msg: u32, wp: usize, lp: isize) -> isize {
    match msg {
        WM_MOUSEMOVE => {
            let Some(f) = frame_mut(hwnd) else { return 0 };
            if f.drag {
                let mut p = POINT::default();
                if GetCursorPos(&mut p) != 0 {
                    SetWindowPos(
                        hwnd,
                        std::ptr::null_mut(),
                        f.origin.0 + (p.x - f.grab.x),
                        f.origin.1 + (p.y - f.grab.y),
                        0,
                        0,
                        SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
                    );
                }
                return 0;
            }
            let x = (lp & 0xFFFF) as i16 as f32;
            let y = ((lp >> 16) & 0xFFFF) as i16 as f32;
            let cx = (x - f.pad as f32) / f.scale;
            let cy = (y - f.pad as f32) / f.scale;
            let id = f.hit_at(cx, cy);
            if id != f.hover {
                f.hover = id;
                f.screen.hover(id);
                f.redraw();
            }
            let act = f.screen.moved(cx, cy);
            f.apply(act);
            0
        }
        WM_LBUTTONDOWN => {
            let Some(f) = frame_mut(hwnd) else { return 0 };
            let x = (lp & 0xFFFF) as i16 as f32;
            let y = ((lp >> 16) & 0xFFFF) as i16 as f32;
            let inside = x >= f.pad as f32
                && y >= f.pad as f32
                && x <= f.pad as f32 + f.content.0 * f.scale
                && y <= f.pad as f32 + f.content.1 * f.scale;
            if !inside && f.dismiss {
                f.screen.outside();
                f.close_code = 0;
                DestroyWindow(hwnd);
                return 0;
            }
            // 按住卡片空白处可拖动（分层窗口无标题栏）
            if inside && !f.dismiss {
                let cx = (x - f.pad as f32) / f.scale;
                let cy = (y - f.pad as f32) / f.scale;
                if f.hit_at(cx, cy) == 0 {
                    let mut p = POINT::default();
                    let mut r = RECT::default();
                    if GetCursorPos(&mut p) != 0 && GetWindowRect(hwnd, &mut r) != 0 {
                        f.drag = true;
                        f.grab = p;
                        f.origin = (r.left, r.top);
                        SetCapture(hwnd);
                    }
                }
            }
            0
        }
        WM_LBUTTONUP => {
            let Some(f) = frame_mut(hwnd) else { return 0 };
            if f.drag {
                f.drag = false;
                ReleaseCapture();
                return 0;
            }
            let x = (lp & 0xFFFF) as i16 as f32;
            let y = ((lp >> 16) & 0xFFFF) as i16 as f32;
            let cx = (x - f.pad as f32) / f.scale;
            let cy = (y - f.pad as f32) / f.scale;
            let id = f.hit_at(cx, cy);
            if id != 0 {
                let act = f.screen.click(id);
                f.apply(act);
            }
            0
        }
        WM_MOUSEWHEEL => {
            let Some(f) = frame_mut(hwnd) else { return 0 };
            let delta = ((wp >> 16) & 0xFFFF) as i16 as i32;
            let act = f.screen.wheel(delta);
            f.apply(act);
            0
        }
        WM_KEYDOWN => {
            let Some(f) = frame_mut(hwnd) else { return 0 };
            if wp == VK_ESCAPE {
                // Esc 先交给页面：需要「收起而非关闭」的卡片可在此拦住
                let act = f.screen.key(wp);
                if !matches!(act, Act::None) {
                    f.apply(act);
                    return 0;
                }
                let code = f.screen.close_code();
                f.close_code = code;
                DestroyWindow(hwnd);
                return 0;
            }
            let act = f.screen.key(wp);
            f.apply(act);
            0
        }
        WM_TIMER => {
            let Some(f) = frame_mut(hwnd) else { return 0 };
            let act = f.screen.tick();
            f.apply(act);
            0
        }
        WM_SETCURSOR => {
            let Some(f) = frame_mut(hwnd) else {
                return DefWindowProcW(hwnd, msg, wp, lp);
            };
            let name = if f.drag {
                IDC_SIZEALL
            } else if f.hover != 0 {
                IDC_HAND
            } else {
                IDC_ARROW
            };
            SetCursor(LoadCursorW(std::ptr::null_mut(), name));
            1
        }
        WM_ACTIVATE => {
            let active = (wp & 0xFFFF) as u32;
            if active == 0 {
                if let Some(f) = frame_mut(hwnd) {
                    // 自身持有鼠标捕获时不处理：用户正按住菜单，失活为副产物
                    if f.dismiss && f.close_code == 0 && GetCapture() != hwnd {
                        f.close_code = 0;
                        DestroyWindow(hwnd);
                    }
                }
            }
            0
        }
        WM_CANCELMODE => {
            // Alt+Tab 等系统事件：同时收起菜单
            // 注：DestroyWindow 亦会发送该消息，已在关闭的窗口不得将关闭码置 0
            if let Some(f) = frame_mut(hwnd) {
                if f.dismiss && f.close_code == 0 {
                    f.close_code = 0;
                    DestroyWindow(hwnd);
                }
            }
            0
        }
        WM_ERASEBKGND => 1,
        WM_CLOSE => {
            if let Some(f) = frame_mut(hwnd) {
                f.close_code = f.screen.close_code();
            }
            DestroyWindow(hwnd);
            0
        }
        WM_DESTROY => {
            // 刻意不调用 PostQuitMessage：关闭码已存于 Frame，
            // 且随后可能立即弹出下一张卡（菜单转面板）。
            // 队列中残留 WM_QUIT 会使新卡片启动即被终止。
            0
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

/// 显示界面并运行消息循环，返回关闭码
pub fn show(screen: Box<dyn Screen>, options: Options) -> i32 {
    unsafe {
        ensure_class();
        let scale = scale();
        let (cw, ch) = screen.size();
        let pad = (22.0 * scale).round() as i32;
        let w = (cw * scale).round() as i32 + pad * 2;
        let h = (ch * scale).round() as i32 + pad * 2;

        let mut cursor = POINT::default();
        GetCursorPos(&mut cursor);
        let (x, y) = place(options.anchor, w, h, pad, cursor);

        let mut ex = WS_EX_LAYERED | WS_EX_TOOLWINDOW;
        if options.topmost {
            ex |= WS_EX_TOPMOST;
        }
        if !options.focus {
            ex |= WS_EX_NOACTIVATE;
        }
        let instance = GetModuleHandleW(std::ptr::null());
        let name = class_name();
        let title = wide("轻唤 Nudge");
        let hwnd = CreateWindowExW(
            ex,
            name.as_ptr(),
            title.as_ptr(),
            WS_POPUP,
            x,
            y,
            w,
            h,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            instance,
            std::ptr::null_mut(),
        );
        if hwnd.is_null() {
            return -1;
        }

        let frame = Box::new(Frame {
            hwnd,
            screen,
            scale,
            pad,
            content: (cw, ch),
            hover: 0,
            dismiss: options.dismiss_outside,
            close_code: 0,
            drag: false,
            grab: POINT::default(),
            origin: (x, y),
        });
        let raw = Box::into_raw(frame);
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, raw as isize);

        // 先将内容绘制进分层窗口再显示，否则会出现空框闪烁（窗口先出、内容延迟一两百毫秒）
        (*raw).redraw();
        ShowWindow(hwnd, SW_SHOW);
        if options.focus {
            SetForegroundWindow(hwnd);
            SetFocus(hwnd);
            if options.dismiss_outside {
                SetCapture(hwnd);
            }
        }
        SetTimer(hwnd, 1, options.tick_ms.max(16), std::ptr::null_mut());

        let mut msg: MSG = std::mem::zeroed();
        while IsWindow(hwnd) != 0 && GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        let result = (*raw).close_code;
        if options.dismiss_outside {
            ReleaseCapture();
        }
        drop(Box::from_raw(raw));
        result
    }
}

unsafe fn work_area(at: POINT) -> RECT {
    let monitor = MonitorFromPoint(at, MONITOR_DEFAULTTONEAREST);
    let mut info: MONITORINFO = std::mem::zeroed();
    info.cb_size = std::mem::size_of::<MONITORINFO>() as u32;
    if !monitor.is_null() && GetMonitorInfoW(monitor, &mut info) != 0 {
        return info.rc_work;
    }
    let mut r = RECT::default();
    SystemParametersInfoW(SPI_GETWORKAREA, 0, &mut r as *mut RECT as *mut c_void, 0);
    if r.right == 0 {
        r.right = GetSystemMetrics(0);
        r.bottom = GetSystemMetrics(1);
    }
    r
}

fn place(anchor: Anchor, w: i32, h: i32, pad: i32, cursor: POINT) -> (i32, i32) {
    let work = unsafe { work_area(cursor) };
    let (mut x, mut y) = match anchor {
        Anchor::Center => (
            work.left + (work.right - work.left - w) / 2,
            work.top + (work.bottom - work.top - h) / 2,
        ),
        // 卡片右下角贴合鼠标位置（需抵消阴影边距）
        Anchor::Cursor => (cursor.x - w + pad, cursor.y - h + pad),
    };
    if x + w > work.right {
        x = work.right - w;
    }
    if y + h > work.bottom {
        y = work.bottom - h;
    }
    if x < work.left {
        x = work.left;
    }
    if y < work.top {
        y = work.top;
    }
    (x, y)
}
