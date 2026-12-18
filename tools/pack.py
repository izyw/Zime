#!/usr/bin/env python3
"""Zime 安装包打包脚本。

流程：
  1. cargo build --release（可 --no-build 跳过）
  2. 收集运行所需文件到 dist/stage
  3. 用 zipfile(deflate) 压成 dist/payload-<ver>.zip
  4. 生成单文件安装包：setup.exe + payload + [magic][len]
     （尾部格式见 crates/zime-setup/src/main.rs 的 MAGIC / TRAILER）

用法：
  python tools/pack.py                 # 默认 release
  python tools/pack.py --profile debug # 用 debug 产物（调试安装流程用）
  python tools/pack.py --no-build
  python tools/pack.py --rime-dir <目录>   # 指定 rime/{shared,user} 来源
"""
import argparse
import os
import pathlib
import shutil
import subprocess
import sys
import time
import zipfile

ROOT = pathlib.Path(__file__).resolve().parent.parent
MAGIC = b"ZIMEPAYLOAD1"
DIST = ROOT / "dist"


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


def collect(stage: pathlib.Path, profile: str, rime_dir: pathlib.Path):
    tdir = ROOT / "target" / profile
    files = {
        "zime_tsf_probe.dll": tdir / "zime_tsf_probe.dll",
        "zime-server.exe": tdir / "zime-server.exe",
        "zime-settings.exe": tdir / "zime-settings.exe",
        "zime-ctl.exe": tdir / "zime-ctl.exe",
        "rime.dll": ROOT / "vendor" / "msvc" / "dist" / "bin" / "rime.dll",
        "README.md": ROOT / "README.md",
    }
    lic = ROOT / "LICENSE"
    if lic.is_file():
        files["LICENSE"] = lic

    for name, src in files.items():
        if not src.is_file():
            sys.exit(f"缺少文件：{src}")
        shutil.copy2(src, stage / name)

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

    # rime 数据（shared 含预编译 build，省掉用户首次编译）
    shared = rime_dir / "shared"
    if not shared.is_dir():
        sys.exit(f"缺少 rime shared 目录：{shared}")
    dst_shared = stage / "rime" / "shared"
    shutil.copytree(
        shared,
        dst_shared,
        ignore=shutil.ignore_patterns("AGENTS.md", "*.log", "*.tmp"),
    )
    # 简繁转换（rime_ice traditionalize → s2t.json）：OpenCC 配置与词典随仓库 tools/rime_opencc 提供。
    # 缺了它们 librime 的 simplifier 会静默不转换（繁体开关看似生效、候选仍全是简体）。
    ocdir = dst_shared / "opencc"
    ocdir.mkdir(parents=True, exist_ok=True)
    src_oc = ROOT / "tools" / "rime_opencc"
    for f in sorted(src_oc.iterdir()):
        if f.is_file():
            shutil.copy2(f, ocdir / f.name)
    # user 目录给干净的（不带开发期的用户词库）
    (stage / "rime" / "user").mkdir(parents=True, exist_ok=True)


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
                zi = zipfile.ZipInfo(rel.as_posix() + "/")
                zi.external_attr = 0x10
                z.writestr(zi, b"")
            else:
                z.write(full, rel.as_posix())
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
    ap.add_argument("--rime-dir", default=None)
    args = ap.parse_args()

    ver_raw = workspace_version()
    # 与 zime-reg::display_version_of 同一规则：patch 为 0 时省略 .0（1.0.0 → 1.0），
    # 这样产物名 Zime-1.0-setup.exe 与界面上的 V1.0 一致。
    core, _, pre = ver_raw.partition("-")
    parts = core.split(".")
    if len(parts) == 3 and parts[2] == "0":
        core = f"{parts[0]}.{parts[1]}"
    ver = core + (f"-{pre}" if pre else "")
    if args.rime_dir:
        rime_dir = pathlib.Path(args.rime_dir)
    else:
        local = pathlib.Path(os.environ.get("LOCALAPPDATA", pathlib.Path.home() / "AppData/Local"))
        rime_dir = local / "Zime" / "dev" / "rime"
        # 开发目录被清理过时，退回本机安装目录自带的 rime（来源相同：rime-ice shared）
        if not (rime_dir / "shared").is_dir():
            pf = pathlib.Path(os.environ.get("ProgramFiles", r"C:\Program Files")) / "Zime" / "rime"
            if (pf / "shared").is_dir():
                rime_dir = pf
                print(f"[rime] 开发目录缺少 shared，改用 {rime_dir}")

    if not args.no_build:
        build(args.profile)

    stage = DIST / "stage"
    if stage.exists():
        for _ in range(5):
            try:
                shutil.rmtree(stage)
                break
            except OSError:
                time.sleep(0.3)
    stage.mkdir(parents=True)

    print("[stage] 收集文件…")
    collect(stage, args.profile, rime_dir)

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
