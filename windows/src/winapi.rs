//! 轻唤（Nudge）· Win32 FFI 声明
//!
//! 不引入第三方 crate：全部 Win32 入口手写声明，保持零依赖、离线可构建、二进制小。
//! 仅声明本程序实际使用的函数与结构体，不做完整绑定。

#![allow(non_snake_case, non_camel_case_types, non_upper_case_globals, dead_code)]

use std::ffi::c_void;

pub type HANDLE = *mut c_void;
pub type BOOL = i32;
pub type DWORD = u32;
pub type LPCWSTR = *const u16;
pub type LPWSTR = *mut u16;
pub type LPVOID = *mut c_void;
pub type HKEY = isize;

pub const INVALID_HANDLE_VALUE: HANDLE = -1isize as HANDLE;
pub const ERROR_SUCCESS: DWORD = 0;
pub const ERROR_BUFFER_OVERFLOW: DWORD = 111;
pub const ERROR_INSUFFICIENT_BUFFER: DWORD = 122;
pub const ERROR_ALREADY_EXISTS: DWORD = 183;
pub const ERROR_ACCESS_DENIED: DWORD = 5;
pub const ERROR_PRIVILEGE_NOT_HELD: DWORD = 1314;

/// UTF-8 → NUL 结尾的 UTF-16
pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// NUL 结尾的 UTF-16 → String
pub unsafe fn from_wide(p: *const u16) -> String {
    if p.is_null() {
        return String::new();
    }
    let mut n = 0usize;
    while *p.add(n) != 0 {
        n += 1;
    }
    String::from_utf16_lossy(std::slice::from_raw_parts(p, n))
}

/// 定长字符数组（可能不以 NUL 结尾）→ String
pub fn cstr_from_bytes(b: &[i8]) -> String {
    let mut v = Vec::with_capacity(b.len());
    for &c in b {
        if c == 0 {
            break;
        }
        v.push(c as u8);
    }
    String::from_utf8_lossy(&v).to_string()
}

// ============================================================ 权限 / 关机

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct LUID {
    pub LowPart: DWORD,
    pub HighPart: i32,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct LUID_AND_ATTRIBUTES {
    pub Luid: LUID,
    pub Attributes: DWORD,
}

#[repr(C)]
pub struct TOKEN_PRIVILEGES {
    pub PrivilegeCount: DWORD,
    pub Privileges: [LUID_AND_ATTRIBUTES; 1],
}

pub const TOKEN_ADJUST_PRIVILEGES: DWORD = 0x0020;
pub const TOKEN_QUERY: DWORD = 0x0008;
pub const SE_PRIVILEGE_ENABLED: DWORD = 0x0002;

/// 关机原因码：应用加其他
pub const SHTDN_REASON_MAJOR_APPLICATION: DWORD = 0x00040000;
pub const SHTDN_REASON_MINOR_OTHER: DWORD = 0x00000000;

#[link(name = "kernel32")]
extern "system" {
    pub fn GetLastError() -> DWORD;
    pub fn CloseHandle(h: HANDLE) -> BOOL;

    pub fn GetCurrentProcess() -> HANDLE;
}

#[link(name = "advapi32")]
extern "system" {
    pub fn OpenProcessToken(process: HANDLE, access: DWORD, token: *mut HANDLE) -> BOOL;
    pub fn LookupPrivilegeValueW(system: LPCWSTR, name: LPCWSTR, luid: *mut LUID) -> BOOL;
    pub fn AdjustTokenPrivileges(
        token: HANDLE,
        disable_all: BOOL,
        new_state: *const TOKEN_PRIVILEGES,
        buffer_length: DWORD,
        prev_state: LPVOID,
        return_length: *mut DWORD,
    ) -> BOOL;

    pub fn InitiateSystemShutdownExW(
        machine: LPWSTR,
        message: LPWSTR,
        timeout: DWORD,
        force_apps_closed: BOOL,
        reboot_after: BOOL,
        reason: DWORD,
    ) -> BOOL;
    pub fn AbortSystemShutdownW(machine: LPWSTR) -> BOOL;
}

// ============================================================ 跨会话拉起进程（服务 → 用户桌面）

#[repr(C)]
pub struct STARTUPINFOW {
    pub cb: DWORD,
    pub lpReserved: LPWSTR,
    pub lpDesktop: LPWSTR,
    pub lpTitle: LPWSTR,
    pub dwX: DWORD,
    pub dwY: DWORD,
    pub dwXSize: DWORD,
    pub dwYSize: DWORD,
    pub dwXCountChars: DWORD,
    pub dwYCountChars: DWORD,
    pub dwFillAttribute: DWORD,
    pub dwFlags: DWORD,
    pub wShowWindow: u16,
    pub cbReserved2: u16,
    pub lpReserved2: *mut u8,
    pub hStdInput: HANDLE,
    pub hStdOutput: HANDLE,
    pub hStdError: HANDLE,
}

#[repr(C)]
pub struct PROCESS_INFORMATION {
    pub hProcess: HANDLE,
    pub hThread: HANDLE,
    pub dwProcessId: DWORD,
    pub dwThreadId: DWORD,
}

pub const TOKEN_ALL_ACCESS: DWORD = 0x000F_01FF;
pub const SECURITY_IMPERSONATION: u32 = 2;
pub const SECURITY_ANONYMOUS_LEVEL: u32 = 0;
pub const TOKEN_PRIMARY: u32 = 1;
pub const STARTF_USESHOWWINDOW: DWORD = 0x0000_0001;
pub const SW_HIDE: u16 = 0;
pub const INFINITE: DWORD = 0xFFFF_FFFF;
pub const WAIT_OBJECT_0: DWORD = 0;
pub const WAIT_TIMEOUT: DWORD = 258;
pub const INVALID_SESSION: DWORD = 0xFFFF_FFFF;

/// 屏幕坐标点（GetCursorPos 与 MSG.pt）
#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct POINT {
    pub x: i32,
    pub y: i32,
}

/// 消息循环消息（tray 与 ui 共用，避免同名结构体签名冲突）
#[repr(C)]
pub struct MSG {
    pub hwnd: HANDLE,
    pub message: u32,
    pub wParam: usize,
    pub lParam: isize,
    pub time: u32,
    pub pt: POINT,
}

#[link(name = "wtsapi32")]
extern "system" {
    pub fn WTSGetActiveConsoleSessionId() -> DWORD;
    pub fn WTSQueryUserToken(session_id: DWORD, token: *mut HANDLE) -> BOOL;
}

#[link(name = "advapi32")]
extern "system" {
    pub fn DuplicateTokenEx(
        existing: HANDLE,
        desired_access: DWORD,
        attrs: LPVOID,
        impersonation_level: u32,
        token_type: u32,
        new_token: *mut HANDLE,
    ) -> BOOL;
    pub fn CreateProcessAsUserW(
        token: HANDLE,
        app_name: LPCWSTR,
        command_line: LPWSTR,
        process_attrs: LPVOID,
        thread_attrs: LPVOID,
        inherit_handles: BOOL,
        creation_flags: DWORD,
        environment: LPVOID,
        current_dir: LPCWSTR,
        startup_info: *const STARTUPINFOW,
        process_info: *mut PROCESS_INFORMATION,
    ) -> BOOL;
}

#[link(name = "kernel32")]
extern "system" {
    pub fn GetModuleFileNameW(module: HANDLE, buffer: LPWSTR, size: DWORD) -> DWORD;
    pub fn WaitForSingleObject(handle: HANDLE, ms: DWORD) -> DWORD;
    pub fn GetExitCodeProcess(process: HANDLE, code: *mut DWORD) -> BOOL;
    pub fn TerminateProcess(process: HANDLE, code: u32) -> BOOL;
}


// ============================================================ 服务控制

#[repr(C)]
pub struct SERVICE_STATUS {
    pub dwServiceType: DWORD,
    pub dwCurrentState: DWORD,
    pub dwControlsAccepted: DWORD,
    pub dwWin32ExitCode: DWORD,
    pub dwServiceSpecificExitCode: DWORD,
    pub dwCheckPoint: DWORD,
    pub dwWaitHint: DWORD,
}

pub type LPSERVICE_MAIN_FUNCTIONW = Option<unsafe extern "system" fn(DWORD, *mut LPWSTR)>;
pub type LPHANDLER_FUNCTION_EX =
    Option<unsafe extern "system" fn(DWORD, DWORD, LPVOID, LPVOID) -> DWORD>;

#[repr(C)]
pub struct SERVICE_TABLE_ENTRYW {
    pub lpServiceName: LPWSTR,
    pub lpServiceProc: LPSERVICE_MAIN_FUNCTIONW,
}

pub const SERVICE_WIN32_OWN_PROCESS: DWORD = 0x00000010;
pub const SERVICE_ACCEPT_STOP: DWORD = 0x00000001;
pub const SERVICE_ACCEPT_SHUTDOWN: DWORD = 0x00000004;
pub const SERVICE_CONTROL_STOP: DWORD = 0x00000001;
pub const SERVICE_CONTROL_SHUTDOWN: DWORD = 0x00000005;
pub const SERVICE_CONTROL_INTERROGATE: DWORD = 0x00000004;
pub const SERVICE_RUNNING: DWORD = 0x00000004;
pub const SERVICE_START_PENDING: DWORD = 0x00000002;
pub const SERVICE_STOP_PENDING: DWORD = 0x00000003;
pub const SERVICE_STOPPED: DWORD = 0x00000001;
pub const NO_ERROR: DWORD = 0;

#[link(name = "advapi32")]
extern "system" {
    pub fn StartServiceCtrlDispatcherW(table: *const SERVICE_TABLE_ENTRYW) -> BOOL;
    pub fn RegisterServiceCtrlHandlerExW(
        service_name: LPCWSTR,
        handler: LPHANDLER_FUNCTION_EX,
        context: LPVOID,
    ) -> HANDLE;
    pub fn SetServiceStatus(handle: HANDLE, status: *mut SERVICE_STATUS) -> BOOL;
}

// ============================================================ 注册表

pub const HKEY_LOCAL_MACHINE: HKEY = 0x80000002u32 as i32 as isize;
pub const HKEY_CURRENT_USER: HKEY = 0x80000001u32 as i32 as isize;
pub const RRF_RT_REG_SZ: DWORD = 0x00000002;
pub const RRF_RT_REG_DWORD: DWORD = 0x00000010;
pub const REG_DWORD: DWORD = 4;
pub const KEY_SET_VALUE: DWORD = 0x0002;

#[link(name = "advapi32")]
extern "system" {
    pub fn RegGetValueW(
        key: HKEY,
        sub_key: LPCWSTR,
        value: LPCWSTR,
        flags: DWORD,
        value_type: *mut DWORD,
        data: LPVOID,
        data_size: *mut DWORD,
    ) -> i32;
    pub fn RegCreateKeyExW(
        key: HKEY,
        sub_key: LPCWSTR,
        reserved: DWORD,
        class: LPCWSTR,
        options: DWORD,
        sam: DWORD,
        sa: LPVOID,
        result: *mut HKEY,
        disposition: *mut DWORD,
    ) -> i32;
    pub fn RegSetValueExW(
        key: HKEY,
        value: LPCWSTR,
        reserved: DWORD,
        value_type: DWORD,
        data: *const u8,
        data_size: DWORD,
    ) -> i32;
    pub fn RegCloseKey(key: HKEY) -> i32;
}

/// 读取字符串值；失败返回 None
pub fn reg_string(sub_key: &str, value: &str) -> Option<String> {
    let k = wide(sub_key);
    let v = wide(value);
    let mut buf = vec![0u16; 512];
    let mut size = (buf.len() * 2) as DWORD;
    let mut typ: DWORD = 0;
    let rc = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            k.as_ptr(),
            v.as_ptr(),
            RRF_RT_REG_SZ,
            &mut typ,
            buf.as_mut_ptr() as LPVOID,
            &mut size,
        )
    };
    if rc != 0 {
        return None;
    }
    Some(unsafe { from_wide(buf.as_ptr()) })
}

/// 读取 DWORD 值；失败返回 None
pub fn reg_dword(sub_key: &str, value: &str) -> Option<u32> {
    let k = wide(sub_key);
    let v = wide(value);
    let mut data: DWORD = 0;
    let mut size: DWORD = 4;
    let mut typ: DWORD = 0;
    let rc = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            k.as_ptr(),
            v.as_ptr(),
            RRF_RT_REG_DWORD,
            &mut typ,
            &mut data as *mut DWORD as LPVOID,
            &mut size,
        )
    };
    if rc != 0 {
        return None;
    }
    Some(data)
}

/// 读当前用户下的 DWORD 值；不存在或失败返回 None
pub fn reg_dword_current_user(sub_key: &str, value: &str) -> Option<u32> {
    let k = wide(sub_key);
    let v = wide(value);
    let mut data: DWORD = 0;
    let mut size: DWORD = 4;
    let mut typ: DWORD = 0;
    let rc = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            k.as_ptr(),
            v.as_ptr(),
            RRF_RT_REG_DWORD,
            &mut typ,
            &mut data as *mut DWORD as LPVOID,
            &mut size,
        )
    };
    if rc != 0 {
        return None;
    }
    Some(data)
}

/// 写当前用户下的 DWORD 值（HKCU 不需要管理员）；成功返回 true
pub fn reg_set_dword_current_user(sub_key: &str, value: &str, data: u32) -> bool {
    let k = wide(sub_key);
    let v = wide(value);
    unsafe {
        let mut key: HKEY = 0;
        let mut disp: DWORD = 0;
        let rc = RegCreateKeyExW(
            HKEY_CURRENT_USER,
            k.as_ptr(),
            0,
            std::ptr::null(),
            0,
            KEY_SET_VALUE,
            std::ptr::null_mut(),
            &mut key,
            &mut disp,
        );
        if rc != 0 || key == 0 {
            return false;
        }
        let bytes = data.to_le_bytes();
        let wr = RegSetValueExW(key, v.as_ptr(), 0, REG_DWORD, bytes.as_ptr(), 4);
        RegCloseKey(key);
        wr == 0
    }
}

// ============================================================ 计算机名 / 时间

pub const ComputerNameDnsHostname: u32 = 1;

#[repr(C)]
pub struct SYSTEMTIME {
    pub wYear: u16,
    pub wMonth: u16,
    pub wDayOfWeek: u16,
    pub wDay: u16,
    pub wHour: u16,
    pub wMinute: u16,
    pub wSecond: u16,
    pub wMilliseconds: u16,
}

extern "system" {
    pub fn GetComputerNameExW(name_type: u32, buffer: LPWSTR, size: *mut DWORD) -> BOOL;
    pub fn GetLocalTime(t: *mut SYSTEMTIME);
    pub fn SetConsoleOutputCP(cp: u32) -> BOOL;
}

pub fn hostname() -> String {
    let mut buf = vec![0u16; 256];
    let mut size = buf.len() as DWORD;
    let ok = unsafe { GetComputerNameExW(ComputerNameDnsHostname, buf.as_mut_ptr(), &mut size) };
    if ok == 0 {
        return String::from("unknown");
    }
    unsafe { from_wide(buf.as_ptr()) }
}

/// 本地时间（年、月、日、时、分、秒）
pub fn local_time_parts() -> (u16, u16, u16, u16, u16, u16) {
    let mut st = SYSTEMTIME {
        wYear: 0,
        wMonth: 0,
        wDayOfWeek: 0,
        wDay: 0,
        wHour: 0,
        wMinute: 0,
        wSecond: 0,
        wMilliseconds: 0,
    };
    unsafe { GetLocalTime(&mut st) };
    (st.wYear, st.wMonth, st.wDay, st.wHour, st.wMinute, st.wSecond)
}

/// 本地时间字符串 2026-12-18 21:03:44
pub fn local_time_string() -> String {
    let mut st = SYSTEMTIME {
        wYear: 0,
        wMonth: 0,
        wDayOfWeek: 0,
        wDay: 0,
        wHour: 0,
        wMinute: 0,
        wSecond: 0,
        wMilliseconds: 0,
    };
    unsafe { GetLocalTime(&mut st) };
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02}",
        st.wYear, st.wMonth, st.wDay, st.wHour, st.wMinute, st.wSecond
    )
}

// ============================================================ 随机数

#[link(name = "bcrypt")]
extern "system" {
    fn BCryptGenRandom(alg: HANDLE, buf: *mut u8, len: u32, flags: u32) -> i32;
}

pub const BCRYPT_USE_SYSTEM_PREFERRED_RNG: u32 = 0x00000002;

/// 系统 CSPRNG；失败时退化为时间种子 xorshift 并记录日志
pub fn fill_random(buf: &mut [u8]) -> bool {
    let rc = unsafe {
        BCryptGenRandom(
            std::ptr::null_mut(),
            buf.as_mut_ptr(),
            buf.len() as u32,
            BCRYPT_USE_SYSTEM_PREFERRED_RNG,
        )
    };
    if rc == 0 {
        return true;
    }
    let mut x = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0x9E37_79B9_7F4A_7C15)
        ^ (std::process::id() as u64) << 32;
    for b in buf.iter_mut() {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        *b = (x >> 24) as u8;
    }
    false
}

// ============================================================ 网卡枚举

pub const MAX_ADAPTER_ADDRESS_LENGTH: usize = 8;

#[repr(C)]
pub struct IP_ADDR_STRING {
    pub Next: *mut IP_ADDR_STRING,
    pub IpAddress: [i8; 16],
    pub IpMask: [i8; 16],
    pub Context: DWORD,
}

#[repr(C)]
pub struct IP_ADAPTER_INFO {
    pub Next: *mut IP_ADAPTER_INFO,
    pub ComboIndex: DWORD,
    pub AdapterName: [i8; 260],
    pub Description: [i8; 132],
    pub AddressLength: u32,
    pub Address: [u8; MAX_ADAPTER_ADDRESS_LENGTH],
    pub Index: DWORD,
    pub Type: u32,
    pub DhcpEnabled: u32,
    pub CurrentIpAddress: *mut IP_ADDR_STRING,
    pub IpAddressList: IP_ADDR_STRING,
    pub GatewayList: IP_ADDR_STRING,
    pub DhcpServer: IP_ADDR_STRING,
    pub HaveWins: BOOL,
    pub PrimaryWinsServer: IP_ADDR_STRING,
    pub SecondaryWinsServer: IP_ADDR_STRING,
    pub LeaseObtained: i64,
    pub LeaseExpires: i64,
}

/// IF_TYPE_ETHERNET_CSMACD
pub const IF_TYPE_ETHERNET: u32 = 6;
/// IF_TYPE_IEEE80211
pub const IF_TYPE_IEEE80211: u32 = 71;

#[link(name = "iphlpapi")]
extern "system" {
    fn GetAdaptersInfo(info: *mut IP_ADAPTER_INFO, size: *mut u32) -> u32;
}

/// 返回全部适配器，深拷贝为 Rust 结构
pub fn adapters() -> Vec<AdapterRaw> {
    let mut size: u32 = 0;
    unsafe { GetAdaptersInfo(std::ptr::null_mut(), &mut size) };
    if size == 0 {
        return Vec::new();
    }
    // 用 u64 承载缓冲，保证 8 字节对齐
    let words = (size as usize + 7) / 8 + 8;
    let mut buf = vec![0u64; words];
    let p = buf.as_mut_ptr() as *mut IP_ADAPTER_INFO;
    let rc = unsafe { GetAdaptersInfo(p, &mut size) };
    if rc != 0 {
        return Vec::new();
    }

    let mut out = Vec::new();
    let mut cur = p;
    while !cur.is_null() {
        let a = unsafe { &*cur };
        let mut mac = String::new();
        let n = (a.AddressLength as usize).min(MAX_ADAPTER_ADDRESS_LENGTH);
        for i in 0..n {
            if i > 0 {
                mac.push(':');
            }
            mac.push_str(&format!("{:02X}", a.Address[i]));
        }
        let mut ip_list = Vec::new();
        let mut ipn = &a.IpAddressList as *const IP_ADDR_STRING;
        while !ipn.is_null() {
            let e = unsafe { &*ipn };
            ip_list.push(cstr_from_bytes(&e.IpAddress));
            ipn = e.Next;
        }
        out.push(AdapterRaw {
            desc: cstr_from_bytes(&a.Description),
            mac,
            ips: ip_list,
            if_type: a.Type,
        });
        cur = a.Next;
    }
    out
}

pub struct AdapterRaw {
    pub desc: String,
    pub mac: String,
    pub ips: Vec<String>,
    pub if_type: u32,
}

// ============================================================ 控制台

#[link(name = "kernel32")]
extern "system" {
    fn GetStdHandle(which: DWORD) -> HANDLE;
    fn AllocConsole() -> BOOL;
}

const STD_OUTPUT_HANDLE: DWORD = 0xFFFF_FFF5; // (DWORD)-11

/// 开发调试入口（--console）专用：无法获取标准输出时自行创建控制台窗口。
///
/// 正式程序为 GUI 子系统（#![windows_subsystem = "windows"]），登录自启与
/// 双击运行均不出现黑框；仅在显式带 --console 调试且父进程未提供
/// 可用 stdout（如从资源管理器启动）时，临时创建控制台以便查看日志。
/// 由 cmd 或 PowerShell 启动、或带输出重定向时 stdout 有效，此处不执行任何操作。
pub fn ensure_console() {
    unsafe {
        let h = GetStdHandle(STD_OUTPUT_HANDLE);
        if h.is_null() || h == INVALID_HANDLE_VALUE {
            let _ = AllocConsole();
        }
    }
}

// ============================================================ 安装器：提权、外壳调用、目录选择、注册表写入

pub const SW_SHOWNORMAL: i32 = 1;
pub const KEY_ALL_ACCESS: DWORD = 0x000F_003F;
pub const REG_SZ: DWORD = 1;

const TOKEN_ELEVATION_CLASS: u32 = 20;
const BFFM_INITIALIZED: u32 = 1;
const BFFM_SETSELECTIONW: u32 = 0x0467;
const BIF_RETURNONLYFSDIRS: u32 = 0x0001;
const BIF_NEWDIALOGSTYLE: u32 = 0x0040;
const COINIT_APARTMENTTHREADED: DWORD = 0x2;
const COINIT_DISABLE_OLE1DDE: DWORD = 0x4;

#[repr(C)]
struct TokenElevation {
    token_is_elevated: DWORD,
}

/// 目录选择对话框参数（BROWSEINFOW）
#[repr(C)]
pub struct BrowseInfoW {
    pub hwnd_owner: isize,
    pub pidl_root: *const c_void,
    pub psz_display_name: LPWSTR,
    pub lpsz_title: LPCWSTR,
    pub ul_flags: u32,
    pub lpfn: Option<unsafe extern "system" fn(isize, u32, isize, isize) -> i32>,
    pub l_param: isize,
    pub i_image: i32,
}

#[link(name = "advapi32")]
extern "system" {
    fn GetTokenInformation(
        token: HANDLE,
        class: u32,
        info: LPVOID,
        len: DWORD,
        ret_len: *mut DWORD,
    ) -> BOOL;
}

#[link(name = "shell32")]
extern "system" {
    fn ShellExecuteW(
        hwnd: HANDLE,
        op: LPCWSTR,
        file: LPCWSTR,
        params: LPCWSTR,
        dir: LPCWSTR,
        show: i32,
    ) -> isize;
    fn SHBrowseForFolderW(info: *mut BrowseInfoW) -> *const c_void;
    fn SHGetPathFromIDListW(pidl: *const c_void, path: LPWSTR) -> BOOL;
}

#[link(name = "user32")]
extern "system" {
    fn SendMessageW(hwnd: isize, msg: u32, wp: usize, lp: isize) -> isize;
}

#[link(name = "ole32")]
extern "system" {
    fn CoInitializeEx(reserved: LPVOID, coinit: DWORD) -> i32;
    fn CoUninitialize();
    fn CoTaskMemFree(p: LPVOID);
}

/// 当前进程是否已处于管理员上下文（UAC 已提权）
pub fn is_elevated() -> bool {
    unsafe {
        let mut token: HANDLE = std::ptr::null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
            return false;
        }
        let mut info = TokenElevation {
            token_is_elevated: 0,
        };
        let mut got: DWORD = 0;
        let rc = GetTokenInformation(
            token,
            TOKEN_ELEVATION_CLASS,
            &mut info as *mut TokenElevation as LPVOID,
            std::mem::size_of::<TokenElevation>() as DWORD,
            &mut got,
        );
        let _ = CloseHandle(token);
        rc != 0 && info.token_is_elevated != 0
    }
}

/// 以管理员身份重新启动自身，保持 `args`；成功返回 true。
///
/// 安装/卸载需写 Program Files、注册服务与防火墙规则，而程序本体（托盘）须以
/// 普通权限常驻，故提权不写入清单，改由此处按需触发。
pub fn relaunch_elevated(args: &[String]) -> bool {
    let Ok(exe) = std::env::current_exe() else {
        return false;
    };
    let exe = wide(&exe.to_string_lossy());
    let op = wide("runas");
    let params = wide(&args.join(" "));
    unsafe {
        let r = ShellExecuteW(
            std::ptr::null_mut(),
            op.as_ptr(),
            exe.as_ptr(),
            params.as_ptr(),
            std::ptr::null(),
            SW_SHOWNORMAL,
        );
        r > 32
    }
}

/// 弹出目录选择框；用户取消时返回 None。
pub fn pick_folder(title: &str, initial: &str) -> Option<String> {
    unsafe {
        let co_ok =
            CoInitializeEx(std::ptr::null_mut(), COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE)
                >= 0;
        let title_w = wide(title);
        let init_w = wide(initial);
        let mut name = vec![0u16; 1024];

        /// 对话框初始化完成后，把当前路径定位到用户已有的选择
        unsafe extern "system" fn on_message(hwnd: isize, msg: u32, _lp: isize, data: isize) -> i32 {
            if msg == BFFM_INITIALIZED && data != 0 {
                SendMessageW(hwnd, BFFM_SETSELECTIONW, 1, data);
            }
            0
        }

        let mut info = BrowseInfoW {
            hwnd_owner: 0,
            pidl_root: std::ptr::null(),
            psz_display_name: name.as_mut_ptr(),
            lpsz_title: title_w.as_ptr(),
            ul_flags: BIF_RETURNONLYFSDIRS | BIF_NEWDIALOGSTYLE,
            lpfn: Some(on_message),
            l_param: init_w.as_ptr() as isize,
            i_image: 0,
        };
        let pidl = SHBrowseForFolderW(&mut info);
        let mut out = None;
        if !pidl.is_null() {
            if SHGetPathFromIDListW(pidl, name.as_mut_ptr()) != 0 {
                out = Some(from_wide(name.as_ptr()));
            }
            CoTaskMemFree(pidl as LPVOID);
        }
        if co_ok {
            CoUninitialize();
        }
        out
    }
}

/// 一次写入多个字符串值，子键不存在时自动创建；任一写入失败返回 false。
pub fn reg_write_strings(root: HKEY, sub_key: &str, values: &[(&str, &str)]) -> bool {
    unsafe {
        let key = wide(sub_key);
        let mut hkey: HKEY = 0;
        let mut disposition: DWORD = 0;
        let rc = RegCreateKeyExW(
            root,
            key.as_ptr(),
            0,
            std::ptr::null(),
            0,
            KEY_ALL_ACCESS,
            std::ptr::null_mut(),
            &mut hkey,
            &mut disposition,
        );
        if rc != 0 {
            return false;
        }
        let mut ok = true;
        for (name, value) in values {
            let n = wide(name);
            let v = wide(value);
            let bytes = std::slice::from_raw_parts(v.as_ptr() as *const u8, v.len() * 2);
            let r = RegSetValueExW(
                hkey,
                n.as_ptr(),
                0,
                REG_SZ,
                bytes.as_ptr(),
                bytes.len() as DWORD,
            );
            if r != 0 {
                ok = false;
            }
        }
        RegCloseKey(hkey);
        ok
    }
}
