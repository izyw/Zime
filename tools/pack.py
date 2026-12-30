#!/usr/bin/env python3
"""Zime 安装包打包脚本。

流程：
  1. cargo build --release（可 --no-build 跳过）
  2. 收集运行所需文件到 dist/stage
  3. 用 zipfile(deflate) 压成 dist/payload-<ver>.zip
  4. 生成单文件安装包：setup.exe + payload + [magic][len]
     （尾部格式见 crates/zime-setup/src/main.rs 的 MAGIC / TRAILER）

关于「自引用」：README 随载荷分发，而 README 里写着安装包自身的大小与 SHA-256。
文件不可能内嵌自己的哈希，所以载荷里的 README 去掉这两项自引用数字、改为指向发布页
的 manifest.txt（sanitize_readme），仓库 README 仍写终包的真实数值；同时 zip 条目用
固定时间戳与属性，同输入重复打包字节完全一致——先 pack 得到大小/SHA 填进文档，再
pack 一次产物不变，数值与包永远对得上。

用法：
  python tools/pack.py                 # 默认 release
  python tools/pack.py --profile debug # 用 debug 产物（调试安装流程用）
  python tools/pack.py --no-build
  python tools/pack.py --engine-data <目录>  # 指定引擎数据目录（含 manifest.bin 等）
"""
import argparse
import os
import pathlib
import re
import shutil
import subprocess
import sys
import time
import zipfile

ROOT = pathlib.Path(__file__).resolve().parent.parent
MAGIC = b"ZIMEPAYLOAD1"
DIST = ROOT / "dist"
# 引擎数据默认位置：环境变量 ZIME_ENGINE_DATA，否则开发机固定产物目录
DEFAULT_ENGINE_DATA = pathlib.Path(os.environ.get("ZIME_ENGINE_DATA") or r"E:\test\engine\data")
# 宿主词频/单字表（correct.rs 后台加载），从引擎数据同级 host 目录取
HOST_DICTS = ("base.dict.yaml", "8105.dict.yaml")
# 载荷 zip 的固定时间戳：让同输入打包出的字节完全一致（可复现），也让补填文档后重打不改变包
ZIP_DATE = (2026, 1, 1, 0, 0, 0)

# README 里安装包自身的自引用信息（`Zime-<ver>-setup.exe，N 字节` / 大小行 / SHA-256 行）
_SELF_SIZE_BULLET = re.compile(r"（`(Zime-[^`]+?-setup\.exe)`，\d+ 字节）")
_SELF_SIZE_LINE = re.compile(r"^   - 大小：`\d+` 字节$", re.M)
_SELF_SHA_LINE = re.compile(r"^   - SHA-256：`[0-9a-fA-F]{64}`$\n?", re.M)
_README_NOTE = (
    "   - 大小与 SHA-256：见发布页附件 `manifest.txt`"
    "（本 README 随安装包分发，无法内嵌安装包自身的校验值）"
)


def sanitize_readme(text: str) -> str:
    """去掉 README 中安装包自身的大小 / SHA-256（自引用），换成指向发布页 manifest.txt 的说明。

    仓库 README 保留真实的终包数值；只有进载荷的这份做替换。格式变了会报错中止，避免
    悄悄把过时数字打进包里。
    """
    out, n1 = _SELF_SIZE_BULLET.subn(r"（`\1`，大小与 SHA-256 见发布页 manifest.txt）", text)
    out, n2 = _SELF_SIZE_LINE.subn(lambda _m: _README_NOTE, out)
    out, n3 = _SELF_SHA_LINE.subn("", out)
    if (n1, n2, n3) != (1, 1, 1):
        sys.exit(
            "README 自引用段落格式已变化，请更新 tools/pack.py 的 sanitize_readme"
            f"（命中 {n1}/{n2}/{n3}，期望 1/1/1）"
        )
    if re.search(r"\b[0-9a-fA-F]{64}\b", out):
        sys.exit("载荷 README 仍含 64 位十六进制串（疑似自引用哈希），已中止打包")
    return out


def workspace_version() -> str:
    for line in (ROOT / "Cargo.toml").read_text(encoding="utf-8").splitlines():
        line = line.strip()
        if line.startswith("version") and '"' in line:
            return line.split('"')[1]
    return "0.0.0"


def build(profile: str):
    cmd = ["cargo", "build", "--workspace"]
    if profile == "release":
        cmd.append("--release")
    cmd += [
        "-p", "zime-tsf-probe",
        "-p", "zime-server",
        "-p", "zime-settings",
        "-p", "zime-ctl",
        "-p", "zime-setup",
    ]
    print("[build]", " ".join(cmd))
    r = subprocess.run(cmd, cwd=str(ROOT))
    if r.returncode != 0:
        sys.exit("编译失败")
    # 32 位 TSF DLL（32 位 WPS / Office 等宿主加载）：需要 rustup target add i686-pc-windows-msvc
    x86 = ["cargo", "build", "--target", "i686-pc-windows-msvc", "-p", "zime-tsf-probe"]
    if profile == "release":
        x86.insert(2, "--release")
    print("[build]", " ".join(x86))
    r = subprocess.run(x86, cwd=str(ROOT))
    if r.returncode != 0:
        sys.exit("32 位 DLL 编译失败（先执行 rustup target add i686-pc-windows-msvc）")


def _clean_stage(stage: pathlib.Path):
    """清理上次的 stage 目录：Windows 优先移入回收站（不硬删），失败再 rmtree。"""
    if not stage.exists():
        return
    if os.name == "nt":
        try:
            sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
            import rm_recycle  # tools/rm_recycle.py
            if rm_recycle.recycle(str(stage)):
                return
        except Exception as e:
            print("[stage] 回收站清理失败，回退为递归删除:", e)
    for _ in range(5):
        try:
            shutil.rmtree(stage)
            return
        except OSError:
            time.sleep(0.3)


def collect(stage: pathlib.Path, profile: str, engine_data: pathlib.Path):
    tdir = ROOT / "target" / profile
    files = {
        "zime_tsf_probe.dll": tdir / "zime_tsf_probe.dll",
        "zime-server.exe": tdir / "zime-server.exe",
        "zime-settings.exe": tdir / "zime-settings.exe",
        "zime-ctl.exe": tdir / "zime-ctl.exe",
    }
    lic = ROOT / "LICENSE"
    if lic.is_file():
        files["LICENSE"] = lic

    for name, src in files.items():
        if not src.is_file():
            sys.exit(f"缺少文件：{src}")
        shutil.copy2(src, stage / name)

    # 32 位 TSF DLL 放载荷的 x86/ 子目录（安装器一并解压并按 32 位视图注册）
    x86_dll = ROOT / "target" / "i686-pc-windows-msvc" / profile / "zime_tsf_probe.dll"
    if not x86_dll.is_file():
        sys.exit(f"缺少 32 位 DLL：{x86_dll}")
    (stage / "x86").mkdir(parents=True, exist_ok=True)
    shutil.copy2(x86_dll, stage / "x86" / "zime_tsf_probe.dll")

    # README 进载荷前做自引用脱敏（见 sanitize_readme），统一 LF 换行保证可复现
    readme = ROOT / "README.md"
    if not readme.is_file():
        sys.exit(f"缺少文件：{readme}")
    sanitized = sanitize_readme(readme.read_text(encoding="utf-8"))
    (stage / "README.md").write_text(sanitized, encoding="utf-8", newline="\n")

    # 语音运行库（zime-voice 运行时从 exe 同目录动态加载）与 silero-vad 模型。
    # 离线语音模型本身不随包分发，由用户在 设置 → 语音 导入语音包。
    sherpa = ROOT / "target" / "voice_dl" / "sherpa" / "sherpa-onnx-v2.0.4-win-x64-shared-MD-Release-no-tts"
    for sub, name in (
        ("lib/sherpa-onnx-c-api.dll", "sherpa-onnx-c-api.dll"),
        ("lib/onnxruntime.dll", "onnxruntime.dll"),
        ("lib/onnxruntime_providers_shared.dll", "onnxruntime_providers_shared.dll"),
    ):
        src = sherpa / sub
        if not src.is_file():
            sys.exit(f"缺少语音运行库：{src}")
        shutil.copy2(src, stage / name)
    vad = ROOT / "target" / "voice_dl" / "silero_vad.onnx"
    if not vad.is_file():
        sys.exit(f"缺少 VAD 模型：{vad}")
    shutil.copy2(vad, stage / "silero_vad.onnx")

    # 自研引擎数据（manifest.bin + 词库/符号/表情等二进制），布局与运行时一致：<安装目录>\engine\data
    if not (engine_data / "manifest.bin").is_file():
        sys.exit(f"缺少引擎数据目录（没有 manifest.bin）：{engine_data}")
    dst_data = stage / "engine" / "data"
    shutil.copytree(
        engine_data,
        dst_data,
        ignore=shutil.ignore_patterns("*.log", "*.tmp", "AGENTS.md"),
    )
    # 宿主词频/读音辅助表：<安装目录>\engine\host\{base,8105}.dict.yaml
    host_dir = engine_data.parent / "host"
    dst_host = stage / "engine" / "host"
    dst_host.mkdir(parents=True, exist_ok=True)
    for name in HOST_DICTS:
        src = host_dir / name
        if not src.is_file():
            sys.exit(f"缺少宿主词表：{src}")
        shutil.copy2(src, dst_host / name)


def make_zip(stage: pathlib.Path, zpath: pathlib.Path):
    base = stage
    entries = []
    for dirpath, dirnames, filenames in os.walk(stage):
        dirnames.sort()
        filenames.sort()
        rel_dir = pathlib.Path(dirpath).relative_to(base)
        if not filenames and not dirnames and str(rel_dir) != ".":
            entries.append((pathlib.PurePosixPath(*rel_dir.parts), True, None))
        for f in filenames:
            full = pathlib.Path(dirpath) / f
            rel = pathlib.PurePosixPath(*full.relative_to(base).parts)
            entries.append((rel, False, full))

    with zipfile.ZipFile(zpath, "w", zipfile.ZIP_DEFLATED, compresslevel=9) as z:
        for rel, is_dir, full in entries:
            if is_dir:
                zi = zipfile.ZipInfo(rel.as_posix() + "/", date_time=ZIP_DATE)
                zi.create_system = 3
                zi.external_attr = 0x10
                z.writestr(zi, b"")
            else:
                # 不写磁盘 mtime / 宿主权限位：固定时间戳与属性，同输入打包字节可复现
                zi = zipfile.ZipInfo(rel.as_posix(), date_time=ZIP_DATE)
                zi.create_system = 3
                zi.external_attr = 0o100644 << 16
                zi.compress_type = zipfile.ZIP_DEFLATED
                z.writestr(zi, full.read_bytes(), compress_type=zipfile.ZIP_DEFLATED, compresslevel=9)
    return sum(e[2].stat().st_size for e in entries if e[2] is not None)


def assemble(setup_exe: pathlib.Path, payload: pathlib.Path, out: pathlib.Path):
    data = setup_exe.read_bytes()
    pz = payload.read_bytes()
    tail = MAGIC + len(pz).to_bytes(8, "little")
    out.write_bytes(data + pz + tail)
    return len(data), len(pz)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--profile", choices=["debug", "release"], default="release")
    ap.add_argument("--no-build", action="store_true")
    ap.add_argument("--engine-data", default=None)
    args = ap.parse_args()

    ver_raw = workspace_version()
    # 与 zime-reg::display_version_of 同一规则：patch 为 0 时省略 .0（1.0.0 → 1.0），
    # 这样产物名 Zime-1.0-setup.exe 与界面上的 V1.0 一致。
    core, _, pre = ver_raw.partition("-")
    parts = core.split(".")
    if len(parts) == 3 and parts[2] == "0":
        core = f"{parts[0]}.{parts[1]}"
    ver = core + (f"-{pre}" if pre else "")
    engine_data = pathlib.Path(args.engine_data) if args.engine_data else DEFAULT_ENGINE_DATA
    if not (engine_data / "manifest.bin").is_file():
        sys.exit(f"缺少引擎数据（--engine-data 或 ZIME_ENGINE_DATA）：{engine_data}")

    if not args.no_build:
        build(args.profile)

    stage = DIST / "stage"
    _clean_stage(stage)
    stage.mkdir(parents=True)

    print("[stage] 收集文件…")
    collect(stage, args.profile, engine_data)

    payload = DIST / f"payload-{ver}.zip"
    print("[zip] 压缩载荷…")
    total = make_zip(stage, payload)
    print(f"      原始 {total / 1048576:.1f} MB → 压缩后 {payload.stat().st_size / 1048576:.1f} MB")

    setup_exe = ROOT / "target" / args.profile / "zime-setup.exe"
    out = DIST / f"Zime-{ver}-setup.exe"
    print("[pack] 生成单文件安装包…")
    n_exe, n_zip = assemble(setup_exe, payload, out)
    print(f"      安装器 {n_exe / 1048576:.2f} MB + 载荷 {n_zip / 1048576:.1f} MB")
    print(f"完成：{out}（{out.stat().st_size / 1048576:.1f} MB）")


if __name__ == "__main__":
    main()
