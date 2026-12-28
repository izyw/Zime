#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""拆仓准备：把 `engine/` 组装为独立仓库树，并可选做自包含验证。

用法（在宿主仓库根或 `engine/` 均可）：
    python engine/scripts/prepare_split.py [--out <dir>] [--verify] [--data <data-dir>]
                                           [--clean-target] [--skip-cli] [--force]

做三件事：
  1. 复制 `engine/` → `<out>/`（排除 `target/`、`.git/`、`__pycache__/`、`*.pyc`、`.accept/`）；
  2. 复制文档 `docs/engine/` → `<out>/docs/`，并把文本文件中的宿主仓库相对路径
     `../docs/engine/`、`docs/engine/` 改写为 `docs/`（文档、注释、脚本内的引用在独立仓库内仍有效）；
  3. 写入独立仓库 `.gitignore`（`/target`、`__pycache__/`、`*.pyc`、`/.accept/`）。

`--verify`：在 `<out>` 里以独立目标目录离线执行
  - `cargo build --release --workspace --bins --examples`
  - 数据目录：取 `--data` 或环境变量 `ZIME_ENGINE_DATA`（完整词库数据，契约 22 项会真正运行）；
    都没有则用 `examples/minidict` 现场编译一份仅够示例/冒烟的最小数据（契约测试自动跳过）
  - `cargo test --release --workspace`
  - 运行嵌入示例 `crates/engine-core/examples/minimal.rs`（断言输出「上屏：你好」）
  - 运行 `engine-cli` 交互冒烟（`t nihao` → `s 0` → `q`）
验证产物写在 `<out>/target/`（默认保留；已在 `.gitignore` 中，不影响 `git init`/提交；`--clean-target` 可在验证后清理）。

输出目录默认 `dist/engine-repo`（位于宿主仓库根下、已被宿主 `.gitignore` 忽略）。
拆仓后续：`cd <out> && git init && git add -A && git commit -m "initial import"`。
"""
import argparse
import os
import re
import shutil
import subprocess
import sys
from pathlib import Path

SCRIPT = Path(__file__).resolve()
ENGINE_DIR = SCRIPT.parent.parent            # 宿主仓库：zime/engine；独立仓库：<root>
HOST_REPO = ENGINE_DIR.parent

EXCLUDE_DIRS = {"target", ".git", "__pycache__", ".accept"}
EXCLUDE_SUFFIX = {".pyc", ".pyo"}
TEXT_SUFFIX = {".md", ".rs", ".py", ".toml", ".tsv", ".zscript", ".json", ".yaml", ".yml"}

GITIGNORE = "/target\n**/__pycache__/\n*.pyc\n/.accept/\n"


def find_docs() -> Path:
    for p in (HOST_REPO / "docs" / "engine", ENGINE_DIR / "docs"):
        if (p / "acceptance.md").is_file():
            return p
    raise SystemExit("prepare_split: 找不到 docs/engine（需要 acceptance.md 等文档）")


def copy_tree(src: Path, dst: Path) -> int:
    n = 0
    for root, dirs, files in os.walk(src):
        dirs[:] = [d for d in dirs if d not in EXCLUDE_DIRS]
        rel = os.path.relpath(root, src)
        out_dir = dst if rel == "." else dst / rel
        out_dir.mkdir(parents=True, exist_ok=True)
        for f in files:
            if Path(f).suffix.lower() in EXCLUDE_SUFFIX:
                continue
            shutil.copy2(Path(root) / f, out_dir / f)
            n += 1
    return n


def rewrite_paths(path: Path) -> bool:
    raw = path.read_bytes()
    if b"\x00" in raw:
        return False
    try:
        s = raw.decode("utf-8")
    except UnicodeDecodeError:
        return False
    new = s.replace("../docs/engine/", "docs/").replace("docs/engine/", "docs/")
    if new != s:
        path.write_bytes(new.encode("utf-8"))
        return True
    return False


def guard_out(out: Path) -> None:
    out = out.resolve()
    if out == ENGINE_DIR.resolve() or out == HOST_REPO.resolve():
        raise SystemExit(f"拒绝输出到 {out}：会覆盖源码目录")
    if ENGINE_DIR.resolve() in out.parents:
        raise SystemExit(f"拒绝输出到 {out}：不能位于 engine/ 内部")
    if len(out.parts) <= 2:
        raise SystemExit(f"拒绝输出到 {out}：路径过浅")


def build_tree(out: Path, force: bool = False) -> dict:
    guard_out(out)
    docs = find_docs()
    if out.exists():
        if any(out.iterdir()):
            if not force:
                raise SystemExit(
                    f"输出目录已存在且非空：{out}\n"
                    "换一个 --out，或加 --force 覆盖（会先删除该目录）"
                )
            shutil.rmtree(out)
    out.mkdir(parents=True, exist_ok=True)
    n_engine = copy_tree(ENGINE_DIR, out)
    n_docs = copy_tree(docs, out / "docs")
    (out / ".gitignore").write_text(GITIGNORE, encoding="utf-8")
    changed = []
    for p in sorted(out.rglob("*")):
        if p.is_file() and p.suffix.lower() in TEXT_SUFFIX:
            if rewrite_paths(p):
                changed.append(str(p.relative_to(out)).replace("\\", "/"))
    return {"engine_files": n_engine, "docs_files": n_docs, "rewritten": changed, "docs": str(docs)}


def run(cmd, cwd: Path, env: dict, what: str, stdin_text=None, tail: int = 2500) -> str:
    shown = " ".join(str(c) for c in cmd)
    print(f"[verify] $ {shown}")
    p = subprocess.run(
        cmd, cwd=str(cwd), env=env, input=stdin_text,
        stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
        text=True, encoding="utf-8", errors="replace",
    )
    out = p.stdout or ""
    if out:
        lines = out.splitlines()
        print("\n".join(lines[-tail:]) if len(lines) > tail else out)
    if p.returncode != 0:
        raise SystemExit(f"[verify] {what} 失败（退出码 {p.returncode}）")
    return out


def verify(out: Path, data_arg: str, clean_target: bool, skip_cli: bool) -> dict:
    env = os.environ.copy()
    target = out / "target"
    env["CARGO_TARGET_DIR"] = str(target)
    exe_suffix = ".exe" if os.name == "nt" else ""

    run(["cargo", "build", "--release", "--offline", "--workspace", "--bins", "--examples"],
        out, env, "cargo build")
    compiler = target / "release" / f"engine-compiler{exe_suffix}"
    cli = target / "release" / f"engine-cli{exe_suffix}"
    example = target / "release" / "examples" / f"minimal{exe_suffix}"

    data = data_arg or os.environ.get("ZIME_ENGINE_DATA", "")
    contract = False
    if data:
        data_dir = Path(data)
        if not (data_dir / "manifest.bin").is_file():
            raise SystemExit(f"[verify] --data 目录缺少 manifest.bin：{data_dir}")
        contract = True
        print(f"[verify] 使用外部完整数据目录：{data_dir}（契约测试会真正运行）")
    else:
        data_dir = target / "minidata"
        run([str(compiler), "build", "--source", str(out / "examples" / "minidict"),
             "--out", str(data_dir)], out, env, "minidict build")
        print(f"[verify] 使用最小示例数据：{data_dir}（仅用于示例/冒烟；契约测试跳过，"
              "完整契约需 --data 提供完整词库数据）")

    test_env = env.copy()
    if contract:
        test_env["ZIME_ENGINE_DATA"] = str(data_dir)
    else:
        test_env.pop("ZIME_ENGINE_DATA", None)
    test_out = run(["cargo", "test", "--release", "--offline", "--workspace"],
                   out, test_env, "cargo test")
    suites = re.findall(r"test result: (\w+)\. (\d+) passed; (\d+) failed", test_out)
    passed = sum(int(p) for _, p, _ in suites)
    failed = sum(int(f) for _, _, f in suites)
    if contract:
        # 完整数据下契约 22 项必须真实执行（不能是“跳过”）
        if "跳过：未设置" in test_out:
            raise SystemExit("[verify] 已提供 --data 但契约测试仍被跳过")
    else:
        # 无完整数据时契约测试应跳过而不是失败；passed 只统计实际运行的测试
        pass

    ex_out = run([str(example), "--data", str(data_dir), "nihao"],
                 out, env, "minimal 示例")
    if "上屏：你好" not in ex_out:
        raise SystemExit("[verify] minimal 示例输出未包含「上屏：你好」")
    print("[verify] minimal 示例：OK（上屏：你好）")

    cli_ok = None
    if not skip_cli:
        cli_out = run([str(cli), "--data", str(data_dir)],
                      out, env, "engine-cli 交互冒烟",
                      stdin_text="t nihao\ns 0\nq\n")
        cli_ok = "你好" in cli_out and "Commit" in cli_out
        if not cli_ok:
            raise SystemExit("[verify] engine-cli 交互冒烟未产生「你好」提交")
        print("[verify] engine-cli 交互冒烟：OK")

    if clean_target:
        shutil.rmtree(target, ignore_errors=True)
        print("[verify] 已清理 <out>/target")
    else:
        print("[verify] 保留 <out>/target（已在 .gitignore；可用 --clean-target 在验证后清理）")
    return {"passed": passed, "failed": failed, "suites": len(suites), "cli": cli_ok}


def main() -> int:
    ap = argparse.ArgumentParser(description="把 engine/ 组装为独立仓库树（拆仓准备）")
    ap.add_argument("--out", default=str(HOST_REPO / "dist" / "engine-repo"),
                    help="输出目录（默认 <宿主仓库>/dist/engine-repo）")
    ap.add_argument("--verify", action="store_true", help="在独立树内离线构建、测试并运行示例")
    ap.add_argument("--data", default="", help="验证时使用的数据目录（默认取 ZIME_ENGINE_DATA 或现场编译 minidict）")
    ap.add_argument("--clean-target", action="store_true", help="验证后删除 <out>/target（默认保留，已在 .gitignore）")
    ap.add_argument("--skip-cli", action="store_true", help="跳过 engine-cli 交互冒烟")
    ap.add_argument("--force", action="store_true", help="输出目录已存在且非空时先删除再写入")
    args = ap.parse_args()

    out = Path(args.out).resolve()
    info = build_tree(out, args.force)
    print(f"独立仓库树已生成：{out}")
    print(f"  复制 engine 文件 {info['engine_files']} 个，文档 {info['docs_files']} 个（来自 {info['docs']}）")
    print(f"  改写路径引用 {len(info['rewritten'])} 个文件：" + (", ".join(info["rewritten"][:8]) + (" …" if len(info["rewritten"]) > 8 else "")))

    result = None
    if args.verify:
        result = verify(out, args.data, args.clean_target, args.skip_cli)
        print(f"[verify] 全部通过：{result['suites']} 个测试套件 {result['passed']} passed / {result['failed']} failed；"
              f"minimal 示例 OK；engine-cli {'OK' if result['cli'] else '跳过'}")

    print("\n后续拆仓步骤：")
    print(f"  cd {out}")
    print("  git init && git add -A && git commit -m \"initial import\"")
    return 0


if __name__ == "__main__":
    sys.exit(main())
