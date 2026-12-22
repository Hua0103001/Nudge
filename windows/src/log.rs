//! 极简日志：写入配置文件同目录的 service.log（安装目录，通常 C:\Program Files\Nudge\service.log），
//! 1 MB 轮转，保留 2 个历史文件。
//!
//! 服务进程无控制台，日志为唯一事后线索。不记录 PSK。

use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum LogLevel {
    Off = 0,
    Error = 1,
    Info = 2,
    Debug = 3,
}

impl LogLevel {
    pub fn as_str(self) -> &'static str {
        match self {
            LogLevel::Off => "off",
            LogLevel::Error => "error",
            LogLevel::Info => "info",
            LogLevel::Debug => "debug",
        }
    }
}

struct Logger {
    path: PathBuf,
    level: LogLevel,
    /// 句柄 + 该文件已写入的字节数（用于运行期判断是否需要轮转）
    file: Mutex<Option<(File, u64)>>,
}

static LOGGER: OnceLock<Logger> = OnceLock::new();

const MAX_BYTES: u64 = 1024 * 1024;

pub fn init(path: PathBuf, level: LogLevel) {
    let _ = fs::create_dir_all(path.parent().unwrap_or(&path));
    let _ = LOGGER.set(Logger {
        path,
        level,
        file: Mutex::new(None),
    });
}

pub fn level() -> LogLevel {
    LOGGER.get().map(|l| l.level).unwrap_or(LogLevel::Off)
}

pub fn log(lv: LogLevel, msg: &str) {
    let Some(l) = LOGGER.get() else { return };
    if lv > l.level || l.level == LogLevel::Off {
        return;
    }
    let tag = match lv {
        LogLevel::Error => "ERROR",
        LogLevel::Info => "INFO ",
        LogLevel::Debug => "DEBUG",
        LogLevel::Off => return,
    };
    let line = format!("{} {} {}\n", crate::winapi::local_time_string(), tag, msg);

    let mut guard = match l.file.lock() {
        Ok(g) => g,
        Err(_) => return,
    };
    if guard.is_none() {
        rotate_if_needed(&l.path);
        let size = fs::metadata(&l.path).map(|m| m.len()).unwrap_or(0);
        *guard = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&l.path)
            .ok()
            .map(|f| (f, size));
    }
    let mut full = false;
    if let Some((f, written)) = guard.as_mut() {
        let _ = f.write_all(line.as_bytes());
        let _ = f.flush();
        *written += line.len() as u64;
        // 写满就把句柄丢掉：下次写入前会重新走 rotate_if_needed。
        // 这里必须逐次判断——服务一跑就是几天，只在首开时判断等于从不轮转。
        if *written >= MAX_BYTES {
            full = true;
        }
    }
    if full {
        *guard = None;
    }
    // 控制台模式下同步输出至 stderr，便于现场排障
    if console_echo() {
        eprint!("{}", line);
    }
}

fn rotate_if_needed(path: &PathBuf) {
    let size = fs::metadata(path).map(|m| m.len()).unwrap_or(0);
    if size < MAX_BYTES {
        return;
    }
    let mut p2 = path.clone();
    p2.set_extension("log.2");
    let mut p1 = path.clone();
    p1.set_extension("log.1");
    let _ = fs::remove_file(&p2);
    let _ = fs::rename(&p1, &p2);
    let _ = fs::rename(path, &p1);
}

static CONSOLE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// 控制台调试模式下将日志同步输出至 stderr
pub fn set_console_echo(on: bool) {
    CONSOLE.store(on, std::sync::atomic::Ordering::Relaxed);
}

fn console_echo() -> bool {
    CONSOLE.load(std::sync::atomic::Ordering::Relaxed)
}

pub fn info(msg: &str) {
    log(LogLevel::Info, msg);
}

pub fn error(msg: &str) {
    log(LogLevel::Error, msg);
}

pub fn debug(msg: &str) {
    log(LogLevel::Debug, msg);
}

pub fn warn(msg: &str) {
    log(LogLevel::Error, &format!("警告：{}", msg));
}
