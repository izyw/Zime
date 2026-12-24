//! 把 assets/zime-server.manifest 作为 PE 清单资源（RT_MANIFEST）编进 zime-server.exe：
//! 激活 Common Controls v6 —— 状态栏悬停提示用的 tooltips_class32 在 v5 下
//! TTM_ADDTOOLW 恒返回 FALSE（Win11 26100 实测），v6 才正常工作；
//! 顺带让菜单、消息框、另存为对话框用上系统主题样式。
//!
//! 用 Windows SDK 的 rc.exe 把 .rc 编成 .res（COFF 资源对象），再交给链接器。
//! 找不到 rc.exe 时只给出警告、跳过嵌入，不影响编译（此时 tooltip 不显示）。

use std::path::{Path, PathBuf};
use std::process::Command;

fn find_rc() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("RC_EXE") {
        let p = PathBuf::from(p);
        if p.is_file() {
            return Some(p);
        }
    }
    // Windows Kits\10\bin\<版本>\x64\rc.exe（取版本号最大的那个）
    let kits = Path::new(r"C:\Program Files (x86)\Windows Kits\10\bin");
    let mut best: Option<(Vec<u32>, PathBuf)> = None;
    if let Ok(rd) = std::fs::read_dir(kits) {
        for e in rd.flatten() {
            let cand = e.path().join("x64").join("rc.exe");
            if !cand.is_file() {
                continue;
            }
            let ver: Vec<u32> = e
                .file_name()
                .to_string_lossy()
                .split('.')
                .filter_map(|x| x.parse().ok())
                .collect();
            if best.as_ref().map(|(v, _)| ver > *v).unwrap_or(true) {
                best = Some((ver, cand));
            }
        }
    }
    if let Some((_, p)) = best {
        return Some(p);
    }
    // PATH 里的 rc.exe
    let path = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path) {
        let cand = dir.join("rc.exe");
        if cand.is_file() {
            return Some(cand);
        }
    }
    None
}

fn main() {
    let manifest = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    let assets = manifest.join("assets");
    let rc_src = assets.join("zime-server.rc");
    let xml = assets.join("zime-server.manifest");
    println!("cargo:rerun-if-changed={}", rc_src.display());
    println!("cargo:rerun-if-changed={}", xml.display());
    println!("cargo:rerun-if-changed=build.rs");

    // 只对 Windows 目标嵌入；其它平台无需清单资源
    let target_os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    if target_os != "windows" {
        return;
    }
    let Some(rc) = find_rc() else {
        println!("cargo:warning=未找到 rc.exe（Windows SDK），跳过清单资源嵌入（状态栏悬停提示将不可用）");
        return;
    };
    let out_dir = PathBuf::from(std::env::var("OUT_DIR").unwrap());
    let res = out_dir.join("zime-server.res");
    let status = Command::new(&rc)
        .arg("/nologo")
        .arg("/fo")
        .arg(&res)
        .arg("zime-server.rc")
        .current_dir(&assets)
        .status();
    match status {
        Ok(s) if s.success() && res.is_file() => {
            // MSVC 链接器可直接接收 .res（COFF 资源对象）
            println!("cargo:rustc-link-arg-bins={}", res.display());
        }
        _ => {
            println!("cargo:warning=rc.exe 编译清单资源失败，跳过嵌入（状态栏悬停提示将不可用）");
        }
    }
}
