// 包装 rustc 传给 dlltool 的 --temp-prefix：Windows 文件名不能含冒号。
use std::process::Command;

fn main() {
    let exe = std::env::current_exe().expect("current_exe");
    let real = exe.with_file_name("dlltool_real.exe");
    let mut out: Vec<String> = Vec::new();
    let mut next_is_prefix = false;
    for a in std::env::args().skip(1) {
        if a == "--temp-prefix" {
            out.push(a);
            next_is_prefix = true;
            continue;
        }
        if next_is_prefix {
            out.push(a.replace(':', "_"));
            next_is_prefix = false;
            continue;
        }
        if let Some(rest) = a.strip_prefix("--temp-prefix=") {
            out.push(format!("--temp-prefix={}", rest.replace(':', "_")));
            continue;
        }
        out.push(a);
    }
    let status = Command::new(&real)
        .args(&out)
        .status()
        .expect("spawn dlltool_real");
    std::process::exit(status.code().unwrap_or(1));
}
