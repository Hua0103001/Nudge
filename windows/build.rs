// 将 assets/nudge.rc（图标与版本信息）编译为 COFF 目标文件并链接进 exe。
//
// windres 属 MinGW 工具链，位于 %LOCALAPPDATA%\nudge-toolchain\msys64\ucrt64\bin。
// 查找顺序：NUDGE_WINDRES → WINDRES → PATH → 工具链固定位置。
// 未找到时仅告警、不中断构建，使无 MinGW 的纯测试环境仍可执行 cargo test。

use std::path::PathBuf;
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=assets/nudge.rc");
    println!("cargo:rerun-if-changed=assets/nudge.ico");
    println!("cargo:rerun-if-env-changed=NUDGE_WINDRES");
    println!("cargo:rerun-if-env-changed=WINDRES");
    println!("cargo:rerun-if-env-changed=NUDGE_TOOLCHAIN");

    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }

    let out_dir = PathBuf::from(std::env::var("OUT_DIR").expect("OUT_DIR"));
    let obj = out_dir.join("nudge-res.o");

    let mut candidates: Vec<String> = Vec::new();
    for key in ["NUDGE_WINDRES", "WINDRES"] {
        if let Ok(v) = std::env::var(key) {
            if !v.trim().is_empty() {
                candidates.push(v);
            }
        }
    }
    candidates.push("windres".to_string());
    if let Ok(tc) = std::env::var("NUDGE_TOOLCHAIN") {
        candidates.push(format!(r"{tc}\msys64\ucrt64\bin\windres.exe"));
    }

    let mut errors: Vec<String> = Vec::new();
    for exe in &candidates {
        let output = Command::new(exe)
            .args(["--codepage=65001", "-I", "assets", "-O", "coff", "-o"])
            .arg(&obj)
            .arg("assets/nudge.rc")
            .output();
        match output {
            Ok(o) if o.status.success() => {
                // 路径含空格时直接传给 link.exe/ld 会被截断，故提前告警
                if obj.to_string_lossy().contains(' ') {
                    println!(
                        "cargo:warning=资源目标文件路径含空格，可能链接失败：{}",
                        obj.display()
                    );
                }
                println!("cargo:rustc-link-arg-bins={}", obj.display());
                return;
            }
            Ok(o) => errors.push(format!(
                "{exe}: {}",
                String::from_utf8_lossy(&o.stderr).trim()
            )),
            Err(e) => errors.push(format!("{exe}: {e}")),
        }
    }

    for e in &errors {
        println!("cargo:warning=windres 尝试失败 —— {e}");
    }
    println!("cargo:warning=未找到可用的 windres，Nudge.exe 将不带图标与版本信息");
}
