//! 关机 / 取消关机 / 拉起倒计时窗口。
//!
//! 需 SeShutdownPrivilege：服务以 LocalSystem 运行天然持有该权限，但须显式
//! 启用，否则 InitiateSystemShutdownExW 返回 ERROR_PRIVILEGE_NOT_HELD。
//!
//! 倒计时界面为自绘窗口（ui.rs），由服务跨会话拉起到用户桌面；
//! 系统灰色对话框仅作兜底，仅在无法拉起窗口时使用。

use crate::log;
use crate::winapi::*;

/// 启用关机特权，成功返回 Ok
pub fn enable_shutdown_privilege() -> Result<(), String> {
    unsafe {
        let mut token: HANDLE = std::ptr::null_mut();
        if OpenProcessToken(
            GetCurrentProcess(),
            TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY,
            &mut token,
        ) == 0
        {
            return Err(format!("OpenProcessToken 失败：{}", GetLastError()));
        }

        let name = wide("SeShutdownPrivilege");
        let mut luid = LUID::default();
        if LookupPrivilegeValueW(std::ptr::null(), name.as_ptr(), &mut luid) == 0 {
            let e = GetLastError();
            CloseHandle(token);
            return Err(format!("LookupPrivilegeValue 失败：{}", e));
        }

        let tp = TOKEN_PRIVILEGES {
            PrivilegeCount: 1,
            Privileges: [LUID_AND_ATTRIBUTES {
                Luid: luid,
                Attributes: SE_PRIVILEGE_ENABLED,
            }],
        };
        let ok = AdjustTokenPrivileges(token, 0, &tp, 0, std::ptr::null_mut(), std::ptr::null_mut());
        let err = GetLastError();
        CloseHandle(token);
        if ok == 0 || err != ERROR_SUCCESS {
            return Err(format!("AdjustTokenPrivileges 失败：{}", err));
        }
        Ok(())
    }
}

/// 立即关机，不触发系统自带倒计时框。
pub fn shutdown_now() -> Result<(), u32> {
    unsafe {
        let ok = InitiateSystemShutdownExW(
            std::ptr::null_mut(),
            std::ptr::null_mut(), // 不传提示语：系统就不会再弹窗
            0,                    // 立刻
            0,                    // force_apps_closed = false
            0,                    // reboot_after = false
            SHTDN_REASON_MAJOR_APPLICATION | SHTDN_REASON_MINOR_OTHER,
        );
        if ok == 0 {
            let e = GetLastError();
            log::error(&format!("InitiateSystemShutdownExW(立即) 失败，错误码 {}", e));
            return Err(e);
        }
    }
    Ok(())
}

/// 发起关机，delay 秒后执行。force=false 时若有未保存文档，系统将拒绝执行。
///
/// 仅在无法拉起自定义窗口时作兜底，此时用户看到系统自带对话框。
pub fn shutdown_after(delay: u32) -> Result<(), u32> {
    let msg = wide("轻唤 Nudge：收到手机远程关机指令");
    unsafe {
        let ok = InitiateSystemShutdownExW(
            std::ptr::null_mut(),
            msg.as_ptr() as LPWSTR,
            delay,
            0, // force_apps_closed = false
            0, // reboot_after = false
            SHTDN_REASON_MAJOR_APPLICATION | SHTDN_REASON_MINOR_OTHER,
        );
        if ok == 0 {
            let e = GetLastError();
            log::error(&format!("InitiateSystemShutdownExW 失败，错误码 {}", e));
            return Err(e);
        }
    }
    Ok(())
}

/// 取消倒计时
pub fn abort_shutdown() -> Result<(), u32> {
    unsafe {
        if AbortSystemShutdownW(std::ptr::null_mut()) == 0 {
            let e = GetLastError();
            log::error(&format!("AbortSystemShutdownW 失败，错误码 {}", e));
            return Err(e);
        }
    }
    Ok(())
}

/// 错误码转换：返回给手机端的原因
pub fn error_reason(code: u32) -> &'static str {
    match code {
        ERROR_ACCESS_DENIED => "denied",
        ERROR_PRIVILEGE_NOT_HELD => "privilege",
        _ => "failed",
    }
}

// ============================================================ 倒计时窗口进程

fn exe_path() -> Option<String> {
    let mut buf = vec![0u16; 1024];
    unsafe {
        let n = GetModuleFileNameW(std::ptr::null_mut(), buf.as_mut_ptr(), buf.len() as DWORD);
        if n == 0 || n as usize >= buf.len() {
            return None;
        }
        Some(String::from_utf16_lossy(&buf[..n as usize]))
    }
}

/// 在当前活动控制台会话中启动 Nudge.exe --countdown <secs>。
///
/// 服务运行于 session 0，该会话绘制的窗口用户不可见，故须在
/// winsta0\default 另行启动一份。返回子进程句柄，由调用方负责等待、结束与关闭。
pub fn launch_countdown_ui(secs: u32) -> Result<HANDLE, String> {
    let exe = exe_path().ok_or_else(|| "取不到自身路径".to_string())?;

    unsafe {
        let session = WTSGetActiveConsoleSessionId();
        if session == INVALID_SESSION {
            return Err("当前没有活动控制台会话（用户未登录）".to_string());
        }

        let mut user_token: HANDLE = std::ptr::null_mut();
        if WTSQueryUserToken(session, &mut user_token) == 0 {
            return Err(format!(
                "WTSQueryUserToken 失败（会话 {}）：{}",
                session,
                GetLastError()
            ));
        }

        let mut primary: HANDLE = std::ptr::null_mut();
        let dup = DuplicateTokenEx(
            user_token,
            TOKEN_ALL_ACCESS,
            std::ptr::null_mut(),
            SECURITY_IMPERSONATION,
            TOKEN_PRIMARY,
            &mut primary,
        );
        CloseHandle(user_token);
        if dup == 0 {
            return Err(format!("DuplicateTokenEx 失败：{}", GetLastError()));
        }

        // 命令行须为可写缓冲区
        let mut cmd = wide(&format!("\"{}\" --countdown {}", exe, secs));
        let desktop = wide("winsta0\\default");

        let mut si: STARTUPINFOW = std::mem::zeroed();
        si.cb = std::mem::size_of::<STARTUPINFOW>() as DWORD;
        si.lpDesktop = desktop.as_ptr() as LPWSTR;
        si.dwFlags = STARTF_USESHOWWINDOW;
        si.wShowWindow = SW_HIDE;
        let mut pi: PROCESS_INFORMATION = std::mem::zeroed();

        let ok = CreateProcessAsUserW(
            primary,
            std::ptr::null(),
            cmd.as_mut_ptr(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            0,
            0,
            std::ptr::null_mut(),
            std::ptr::null(),
            &si,
            &mut pi,
        );
        CloseHandle(primary);
        if ok == 0 {
            return Err(format!("CreateProcessAsUserW 失败：{}", GetLastError()));
        }
        CloseHandle(pi.hThread);

        log::info(&format!(
            "已拉起倒计时窗口：PID {}（会话 {}，{} 秒）",
            pi.dwProcessId, session, secs
        ));
        Ok(pi.hProcess)
    }
}

/// 查询子进程是否退出；已退出时返回退出码（0 为倒计时结束，1 为用户取消）
pub fn poll_ui(handle: HANDLE) -> Option<u32> {
    if handle.is_null() {
        return None;
    }
    unsafe {
        match WaitForSingleObject(handle, 0) {
            WAIT_TIMEOUT => None,
            _ => {
                let mut code: DWORD = 0;
                if GetExitCodeProcess(handle, &mut code) == 0 {
                    // 无法取回时按用户取消处理，避免误执行关机
                    return Some(1);
                }
                Some(code)
            }
        }
    }
}

/// 结束倒计时窗口，用于用户从手机端取消
pub fn kill_ui(handle: HANDLE) {
    if handle.is_null() {
        return;
    }
    unsafe {
        TerminateProcess(handle, 1);
        CloseHandle(handle);
    }
}
