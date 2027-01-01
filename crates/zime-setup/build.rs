//! 把 assets/zime.ico 作为 PE 图标资源（RT_GROUP_ICON）编进 zime-settings.exe：
//! 这样设置窗口、桌面/开始菜单快捷方式、卸载项与任务栏输入法指示器
//! （注册表 LanguageProfile\IconFile 指向本 exe）都能拿到同一个图标。
//!
//! 用 Windows SDK 的 rc.exe 把 .rc 编成 .res（COFF 资源对象），再交给链接器。
//! 找不到 rc.exe 时只给出警告、跳过嵌入，不影响编译。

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
    let rc_src = assets.join("zime.rc");
    let ico = assets.join("zime.ico");
    println!("cargo:rerun-if-changed={}", rc_src.display());
    println!("cargo:rerun-if-changed={}", ico.display());
    println!("cargo:rerun-if-changed=build.rs");
    // payload.zip 变化时重编：pack.py 打好载荷后把路径经 ZIME_PAYLOAD_ZIP 传进来
    let payload_zip = std::env::var_os("ZIME_PAYLOAD_ZIP")
        .map(PathBuf::from)
        .filter(|p| p.is_file());
    if let Some(p) = &payload_zip {
        println!("cargo:rerun-if-changed={}", p.display());
    }
    println!("cargo:rerun-if-env-changed=ZIME_PAYLOAD_ZIP");

    // 只对 Windows 目标嵌入；其它平台无需图标资源
    let target_os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    if target_os != "windows" {
        return;
    }
    let Some(rc) = find_rc() else {
        println!("cargo:warning=未找到 rc.exe（Windows SDK），跳过图标资源嵌入");
        return;
    };
    let out_dir = PathBuf::from(std::env::var("OUT_DIR").unwrap());
    let res = out_dir.join("zime.res");
    let status = Command::new(&rc)
        .arg("/nologo")
        .arg("/fo")
        .arg(&res)
        .arg("zime.rc")
        .current_dir(&assets)
        .status();
    match status {
        Ok(s) if s.success() && res.is_file() => {
            // MSVC 链接器可直接接收 .res（COFF 资源对象）
            println!("cargo:rustc-link-arg={}", res.display());
        }
        _ => {
            println!("cargo:warning=rc.exe 编译图标资源失败，跳过嵌入");
        }
    }

    // 载荷资源：pack.py 经 ZIME_PAYLOAD_ZIP 传入 dist/payload-<ver>.zip，
    // 这里生成一行 .rc 把它编成 RCDATA（整数名 24，语言 en-US），
    // 与图标 .res 一起交给链接器——顺序上 payload 的 .res 必须在图标之后。
    // 缺文件时大声警告（安装包没有载荷装不上），但不让普通 dev build 失败：
    // 只有打正式包（pack.py）才设这个环境变量。
    if let Some(zip) = payload_zip {
        let payload_rc = out_dir.join("zime_payload.rc");
        let zip_disp = zip.display().to_string().replace('\\', "/");
        let body = format!("24 RCDATA \"{}\"\n", zip_disp);
        if std::fs::write(&payload_rc, body.as_bytes()).is_ok() {
            let payload_res = out_dir.join("zime_payload.res");
            let work = out_dir.clone();
            let st = Command::new(&rc)
                .arg("/nologo")
                .arg("/l")
                .arg("1033")
                .arg("/fo")
                .arg(&payload_res)
                .arg(&payload_rc)
                .current_dir(&work)
                .status();
            match st {
                Ok(s) if s.success() && payload_res.is_file() => {
                    println!("cargo:rustc-link-arg={}", payload_res.display());
                }
                _ => {
                    println!(
                        "cargo:warning=rc.exe 编译载荷资源失败（{}），安装包将缺少载荷",
                        zip.display()
                    );
                }
            }
        }
    }
}
